//! Who was signed out before their sign-in ran out (README "Sign-in (SSO)"). A portal checks a sign-in with the public
//! key alone, so one that was ended would go on until it expires, up to 12 hours. The super-admin says who was signed
//! out (`superadmin.sessions.revoked`); a portal keeps that in `_revoked` and in memory, where [`crate::auth`] asks for
//! every request without touching the database.
//!
//! What is kept only ever grows (a time moves forward, a session is added), so the order of events and their repeats
//! do not matter. With several replicas one of them gets the event: it tells the others through the live relay, and each
//! reads the newest rows every half minute in case that was missed.

use crate::events::Envelope;
use crate::records::Records;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::{Database, IndexModel, options::IndexOptions};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;

pub const REVOKED: &str = "_revoked";
pub const EVENT: &str = "superadmin.sessions.revoked";
/// The longest life of a sign-in (core/portal/server/platform/sso.ts) and an hour to spare: after that the sign-in is
/// refused as expired and nobody needs to remember that it was ended.
const KEEP_MS: i64 = 13 * 3_600_000;
/// A removed membership is remembered longer: an older event about it may come back from the dead-letter queue.
const KEEP_MEMBER_MS: i64 = 90 * 86_400_000;
const RELOAD: Duration = Duration::from_secs(30);
/// How far back a reload looks, well over the time between two.
const RELOAD_BACK_MS: i64 = 5 * 60_000;

/// What was ended of one person. Times are seconds, as in the tokens.
#[derive(Debug, Default, PartialEq)]
struct Ended {
    /// Every sign-in made until then.
    all: i64,
    /// Every sign-in made until then but those of one session.
    except: HashMap<String, i64>,
    /// These sessions, and when.
    only: HashMap<String, i64>,
}

/// A sign-in, as its token describes it.
#[derive(Debug, Clone, Copy)]
pub struct SignIn<'a> {
    pub user: &'a str,
    pub email: &'a str,
    pub session: Option<&'a str>,
    /// When the token was made, in seconds.
    pub made: i64,
}

/// The ended sign-ins of everybody, by account id and by email address.
#[derive(Debug, Default)]
pub struct Revoked(RwLock<HashMap<String, Ended>>);

/// One row of `_revoked`.
struct Rule {
    user: String,
    email: String,
    kind: &'static str,
    session: String,
    before: i64,
}

impl Rule {
    fn of(data: &Value) -> Result<Self, String> {
        let text = |key: &str| data[key].as_str().unwrap_or_default().trim().to_owned();
        let (user, email) = (text("user"), text("email").to_lowercase());
        if user.is_empty() && email.is_empty() {
            return Err("user and email are missing".into());
        }
        let before = data["before"].as_i64().ok_or("before is missing")?;
        let (kind, session) = match (text("session"), text("except")) {
            (s, _) if !s.is_empty() => ("only", s),
            (_, s) if !s.is_empty() => ("except", s),
            _ => ("all", String::new()),
        };
        Ok(Self {
            user,
            email,
            kind,
            session,
            before,
        })
    }

    fn read(d: &Document) -> Option<Self> {
        let text = |key: &str| d.get_str(key).unwrap_or_default().to_owned();
        let kind = d.get_str("kind").ok()?;
        Some(Self {
            user: text("user"),
            email: text("email"),
            kind: ["all", "except", "only"].into_iter().find(|k| *k == kind)?,
            session: text("session"),
            before: d.get_i64("before").ok()?,
        })
    }

    fn id(&self) -> String {
        format!(
            "{}|{}|{}|{}",
            self.user, self.email, self.kind, self.session
        )
    }
}

impl Revoked {
    fn read(&self) -> RwLockReadGuard<'_, HashMap<String, Ended>> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, HashMap<String, Ended>> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// Was this sign-in ended? A token of the same second as the sign-out counts as ended: the person's browser gets a
    /// new one from the super-admin, if it is still signed in there.
    pub fn ended(&self, who: SignIn<'_>) -> bool {
        let people = self.read();
        let ended = |key: &str| {
            people.get(key).is_some_and(|e| {
                who.made <= e.all
                    || who.session.is_some_and(|s| e.only.contains_key(s))
                    || e.except
                        .iter()
                        .any(|(kept, before)| who.made <= *before && who.session != Some(kept))
            })
        };
        !people.is_empty() && (ended(who.user) || ended(who.email))
    }

    fn add(&self, rule: &Rule) {
        let mut people = self.write();
        for key in [&rule.user, &rule.email] {
            if key.is_empty() {
                continue;
            }
            let e = people.entry(key.clone()).or_default();
            let at = match rule.kind {
                "all" => &mut e.all,
                "except" => e.except.entry(rule.session.clone()).or_default(),
                _ => e.only.entry(rule.session.clone()).or_default(),
            };
            *at = rule.before.max(*at);
        }
    }

    /// Forgets what no valid sign-in can be about any more.
    fn forget(&self, now_ms: i64) {
        let oldest = (now_ms - KEEP_MS) / 1000;
        self.write().retain(|_, e| {
            e.except.retain(|_, at| *at > oldest);
            e.only.retain(|_, at| *at > oldest);
            e.all > oldest || !e.except.is_empty() || !e.only.is_empty()
        });
    }

    /// Reads what was stored since `since` (everything with `None`).
    pub(crate) async fn load(
        &self,
        db: &Database,
        since: Option<DateTime>,
    ) -> Result<(), mongodb::error::Error> {
        let mut wanted = doc! { "kind": { "$ne": "member" } };
        if let Some(since) = since {
            wanted.insert("at", doc! { "$gte": since });
        }
        let mut rows = db.collection::<Document>(REVOKED).find(wanted).await?;
        while let Some(row) = rows.try_next().await? {
            if let Some(rule) = Rule::read(&row) {
                self.add(&rule);
            }
        }
        self.forget(DateTime::now().timestamp_millis());
        Ok(())
    }

    /// Reads what other replicas stored a moment ago.
    pub(crate) async fn refresh(&self, db: &Database) {
        let since = DateTime::now().timestamp_millis() - RELOAD_BACK_MS;
        if let Err(e) = self.load(db, Some(DateTime::from_millis(since))).await {
            tracing::warn!(error = %e, "reading who was signed out failed");
        }
    }
}

pub(crate) async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let expire = IndexOptions::builder().expire_after(Duration::ZERO).build();
    db.collection::<Document>(REVOKED)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "until": 1 })
                .options(expire)
                .build(),
            IndexModel::builder().keys(doc! { "at": 1 }).build(),
        ])
        .await
        .map(|_| ())
}

/// `superadmin.sessions.revoked`: in memory first, so it counts here even while the database is down.
pub(crate) async fn apply(records: &Records, data: &Value) -> Result<(), String> {
    let rule = Rule::of(data)?;
    records.live.revoked.add(&rule);
    let now = DateTime::now();
    let row = doc! {
        "$set": { "user": &rule.user, "email": &rule.email, "kind": rule.kind, "session": &rule.session, "at": now },
        "$max": { "before": rule.before, "until": DateTime::from_millis(rule.before.saturating_mul(1000).saturating_add(KEEP_MS)) },
    };
    let stored = records
        .db
        .collection::<Document>(REVOKED)
        .update_one(doc! { "_id": rule.id() }, row)
        .upsert(true)
        .await;
    records.live.look_again("", &rule.email).await;
    stored.map(|_| ()).map_err(|e| e.to_string())
}

fn member_id(org: &str, email: &str) -> String {
    format!("member|{org}|{}", email.to_lowercase())
}

/// Remembers when a person left an organization, so that an older event does not bring them back.
pub(crate) async fn member_left(
    db: &Database,
    org: &str,
    email: &str,
    at: DateTime,
) -> Result<(), mongodb::error::Error> {
    let until = DateTime::from_millis(at.timestamp_millis() + KEEP_MEMBER_MS);
    db.collection::<Document>(REVOKED)
        .update_one(
            doc! { "_id": member_id(org, email) },
            doc! { "$set": { "kind": "member", "org": org, "email": email.to_lowercase() }, "$max": { "at": at, "until": until } },
        )
        .upsert(true)
        .await
        .map(|_| ())
}

/// Did the person leave the organization after `told`?
pub(crate) async fn left_since(
    records: &Records,
    ev: &Envelope,
    told: DateTime,
) -> Result<bool, String> {
    let text = |key: &str| ev.data[key].as_str().unwrap_or_default();
    let id = member_id(text("org"), text("email"));
    records
        .db
        .collection::<Document>(REVOKED)
        .find_one(doc! { "_id": id, "at": { "$gt": told } })
        .await
        .map(|d| d.is_some())
        .map_err(|e| e.to_string())
}

/// Reads what other replicas heard, for as long as the portal runs.
pub(crate) async fn watch(records: Records) {
    let mut every = tokio::time::interval(RELOAD);
    loop {
        every.tick().await;
        records.live.revoked.refresh(&records.db).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule(data: Value) -> Rule {
        let mut v =
            json!({ "user": "u1", "email": "Asha@acme.com", "session": null, "except": null });
        v.as_object_mut()
            .unwrap()
            .extend(data.as_object().unwrap().clone());
        Rule::of(&v).unwrap()
    }

    fn sign_in(session: &str, made: i64) -> SignIn<'_> {
        SignIn {
            user: "u1",
            email: "asha@acme.com",
            session: (!session.is_empty()).then_some(session),
            made,
        }
    }

    #[test]
    fn what_was_ended_is_refused_in_any_order() {
        let rules = [
            json!({ "before": 100 }),
            json!({ "before": 200, "except": "s2" }),
            json!({ "before": 150, "session": "s3" }),
            json!({ "before": 50 }),
            json!({ "before": 200, "except": "s2" }),
        ];
        let turned: Vec<_> = rules.iter().rev().collect();
        for order in [rules.iter().collect::<Vec<_>>(), turned] {
            let r = Revoked::default();
            assert!(!r.ended(sign_in("s1", 1)), "nobody was signed out yet");
            for data in order {
                r.add(&rule(data.clone()));
            }
            for (session, made, ended) in [
                ("s1", 100, true),
                ("s2", 100, true),
                ("s2", 101, false),
                ("s1", 200, true),
                ("", 200, true),
                ("s1", 201, false),
                ("s3", 999, true),
                ("", 201, false),
            ] {
                assert_eq!(r.ended(sign_in(session, made)), ended, "{session} {made}");
            }
            let other = SignIn {
                user: "u2",
                email: "ravi@acme.com",
                session: Some("s1"),
                made: 1,
            };
            assert!(!r.ended(other));
        }
    }

    #[test]
    fn forgets_after_the_longest_life_of_a_sign_in() {
        let r = Revoked::default();
        r.add(&rule(json!({ "before": 1_000 })));
        r.add(&rule(json!({ "before": 2_000, "session": "s1" })));
        r.forget(1_500_000 + KEEP_MS);
        assert!(r.ended(sign_in("s1", 2_000)));
        r.forget(2_500_000 + KEEP_MS);
        assert!(r.read().is_empty());
    }

    #[test]
    fn an_event_must_name_someone_and_a_time() {
        for bad in [
            json!({ "before": 1 }),
            json!({ "email": "a@x.io" }),
            json!({ "email": "a@x.io", "before": "now" }),
        ] {
            assert!(Rule::of(&bad).is_err(), "{bad}");
        }
    }
}
