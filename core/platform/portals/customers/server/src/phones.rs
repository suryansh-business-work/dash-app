//! The phones that take a push. After the sign-in an app hands over the token Apple or Google gave it; whoever sends a push
//! for a customer reads the list here ([`of`], or `GET /api/o/{org}/customers/people/{id}/phones`).
//!
//! A token belongs to one sign-in, by the fingerprint of its key. It goes when that sign-in ends, whoever ended it: the
//! customer, the team, or the end of the account. It is no record, so no page, event or change log keeps a copy of it.

use crate::kit::{Get, find, invalid, now_ms, stamp};
use crate::public::{Answer, WRITE, customer, key_hash, short};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::put;
use axum::{Json, Router};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::customer::fingerprint;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

const PHONES: &str = "_customers_phones";
/// An app hands its token over at every start: one that was not heard of for so long is gone from the phone.
const KEPT_MS: i64 = 90 * 86_400_000;
const TOKEN: std::ops::RangeInclusive<usize> = 32..=4096;

fn rows(records: &Records) -> Collection<Document> {
    records.db.collection(PHONES)
}

pub async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let over = IndexOptions::builder().expire_after(Duration::ZERO).build();
    let ends = IndexModel::builder()
        .keys(doc! { "expireAt": 1 })
        .options(over)
        .build();
    let of_one = IndexModel::builder()
        .keys(doc! { "orgId": 1, "keyHash": 1 })
        .build();
    rows(records).create_indexes([ends, of_one]).await?;
    Ok(())
}

pub fn router() -> Router<AppState> {
    let at = "/public/customers/{org}/me/push";
    Router::new().route(at, put(register).delete(unregister))
}

#[derive(Deserialize)]
struct Phone {
    token: String,
    platform: String,
    /// The app's code at the Mobile Apps portal: which app's keys a push needs.
    #[serde(default)]
    app: String,
}

/// A phone where the customer is signed in, as a sender needs it.
#[derive(Debug, PartialEq, Serialize)]
pub struct Reached {
    pub token: String,
    /// `android` (Firebase) or `ios` (Apple).
    pub platform: String,
    pub app: String,
    pub at: String,
}

async fn register(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Phone>,
) -> Answer {
    customer(&st, &h, &org, WRITE).await?;
    let token = p.token.trim();
    if !TOKEN.contains(&token.len()) || !token.chars().all(|c| c.is_ascii_graphic()) {
        return Err(invalid("token", "This is no push token."));
    }
    if !["android", "ios"].contains(&p.platform.as_str()) {
        return Err(invalid("platform", "Choose android or ios."));
    }
    let (key, at) = (key_hash(&h), now_ms());
    // The phone's token before this one, and the same phone when somebody else used it, are the past.
    let id = fingerprint(&format!("{org}/{token}"));
    let past = doc! { "orgId": &org, "keyHash": &key, "_id": { "$ne": &id } };
    rows(&st.records).delete_many(past).await?;
    let row = doc! {
        "orgId": &org, "keyHash": key, "token": token, "platform": p.platform, "app": short(&p.app), "at": at,
        "expireAt": DateTime::from_millis(at + KEPT_MS),
    };
    rows(&st.records)
        .replace_one(doc! { "_id": id }, row)
        .upsert(true)
        .await?;
    Ok(Json(json!({ "registered": true })))
}

async fn unregister(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    customer(&st, &h, &org, WRITE).await?;
    forget(&st.records, &org, &key_hash(&h)).await?;
    Ok(Json(json!({ "registered": false })))
}

/// The sign-in with this fingerprint ended, or its phone wants no push.
pub async fn forget(records: &Records, org: &str, key_hash: &str) -> ApiResult<()> {
    let of_it = doc! { "orgId": org, "keyHash": key_hash };
    rows(records).delete_many(of_it).await?;
    Ok(())
}

/// The phones where this customer is signed in now, the latest first.
pub async fn of(records: &Records, org: &str, customer: &str) -> ApiResult<Vec<Reached>> {
    let active = json!({ "customer": customer, "status": "active" });
    let now = stamp(now_ms());
    let keys: Vec<String> = find(records, org, "sign-ins", active)
        .await?
        .iter()
        .filter(|s| s.s("until") > now.as_str())
        .map(|s| s.s("keyHash").to_owned())
        .collect();
    let theirs = doc! { "orgId": org, "keyHash": { "$in": keys } };
    let mut found = rows(records).find(theirs).sort(doc! { "at": -1 }).await?;
    let mut out = vec![];
    while found.advance().await? {
        let d = found.deserialize_current()?;
        let text = |key: &str| d.get_str(key).unwrap_or_default().to_owned();
        out.push(Reached {
            token: text("token"),
            platform: text("platform"),
            app: text("app"),
            at: stamp(d.get_i64("at").unwrap_or_default()),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{of, rows};
    use crate::kit::Get;
    use crate::leaving::MODULE;
    use crate::tests::{BOSS, ORG, World, ok};
    use axum::http::Method;
    use mongodb::bson::doc;
    use portal_engine::records::Actor;
    use serde_json::{Value, json};

    const IDA: &str = "9876543210";
    const AT: &str = "/me/push";

    impl World {
        async fn phone(&self, number: &str, name: &str) -> String {
            let v = self.sign_in(number, name).await;
            v["session"].as_str().unwrap().to_owned()
        }

        async fn hands_over(&self, key: &str, token: &str) -> (u16, Value) {
            let body = json!({ "token": token, "platform": "android", "app": "shop1" });
            let (s, v) = self.app(Method::PUT, AT, body, key).await;
            (s.as_u16(), v)
        }

        async fn person(&self, name: &str) -> String {
            let all = self.all("customers").await;
            all.iter().find(|c| c.s("name") == name).unwrap().id.clone()
        }

        async fn tokens(&self, name: &str) -> Vec<String> {
            let id = self.person(name).await;
            let all = of(&self.h.records, ORG, &id).await.unwrap();
            all.into_iter().map(|p| p.token).collect()
        }
    }

    fn token(letter: &str) -> String {
        letter.repeat(40)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_phone_is_on_the_list_until_its_sign_in_ends() {
        let w = World::new().await;
        let (one, other) = (w.phone(IDA, "Ida").await, w.phone(IDA, "").await);
        assert_eq!(w.hands_over(&one, &token("a")).await.0, 200);
        assert_eq!(w.hands_over(&other, &token("b")).await.0, 200);
        assert_eq!(w.tokens("Ida").await, [token("b"), token("a")]);

        // Google gave the phone a new token; the old one goes.
        assert_eq!(w.hands_over(&one, &token("c")).await.0, 200);
        assert_eq!(w.tokens("Ida").await, [token("c"), token("b")]);

        // What a sender reads: owners and admins only.
        let path = format!("people/{}/phones", w.person("Ida").await);
        let list = ok(w.get(BOSS, &path).await);
        let first = &list["items"][0];
        assert_eq!(
            (&first["platform"], &first["app"]),
            (&json!("android"), &json!("shop1"))
        );
        assert_eq!(w.get("desk@acme.test", &path).await.0, 403);
        assert_eq!(w.get(BOSS, "people/nobody/phones").await.0, 404);

        // No push here; then signed out there.
        ok(w.app(Method::DELETE, AT, json!({}), &one).await);
        assert_eq!(w.tokens("Ida").await, [token("b")]);
        ok(w.app(Method::POST, "/me/logout", json!({}), &other).await);
        assert!(w.tokens("Ida").await.is_empty());
        let left = rows(&w.h.records).count_documents(doc! {}).await.unwrap();
        assert_eq!(left, 0);
        w.h.drop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_phone_is_one_persons_at_a_time_and_wrong_ones_are_refused() {
        let w = World::new().await;
        let ida = w.phone(IDA, "Ida").await;
        let ben = w.phone("9000000001", "Ben").await;
        w.hands_over(&ida, &token("a")).await;
        w.hands_over(&ben, &token("a")).await;
        assert!(w.tokens("Ida").await.is_empty());
        assert_eq!(w.tokens("Ben").await, [token("a")]);

        for wrong in ["short".to_owned(), "ü".repeat(40), "a".repeat(5000)] {
            assert_eq!(w.hands_over(&ida, &wrong).await.0, 422);
        }
        let odd = json!({ "token": token("a"), "platform": "web" });
        assert_eq!(w.app(Method::PUT, AT, odd, &ida).await.0, 422);
        assert_eq!(w.hands_over("x", &token("a")).await.0, 401);
        assert_eq!(w.app(Method::DELETE, AT, json!({}), "x").await.0, 401);
        w.h.drop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_deleted_account_has_no_phones() {
        let w = World::new().await;
        let ida = w.phone(IDA, "Ida").await;
        w.hands_over(&ida, &token("a")).await;
        let wish = json!({ "name": "Ida", "customer": w.person("Ida").await, "phone": IDA, "status": "waiting" });
        let values = crate::kit::vals(wish);
        let by = Actor::person("app@customers");
        let made = w.h.records.create(ORG, MODULE, &values, None, &by).await;
        let source = format!("customers.account-deletions:{}", made.unwrap().id);
        let data = json!({ "id": "t1", "title": IDA, "values": { "status": "completed" }, "changed": [], "source": source });
        let kind = "tech.deletion-requests.updated";
        let done = portal_engine::events::Envelope::new(kind, "tech", ORG, "system", 1, data);
        w.h.send(done).await;
        let left = rows(&w.h.records).count_documents(doc! {}).await.unwrap();
        assert_eq!(left, 0);
        w.h.drop().await;
    }
}
