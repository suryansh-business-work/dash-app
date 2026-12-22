//! Badges people hold: given by hand, or by the badge's own rule once someone meets it, and taken back with a reason.
//! Admin measures what it knows itself (the profile, the days since someone joined, their custom roles); a badge for
//! work in other portals is given by hand.

use crate::access;
use crate::people::{self, Caller};
use crate::routes::{answer, invalid, live, one, save, str_of, today};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::schedule::{self, Schedule};
use portal_engine::tenancy;
use portal_engine::values::{days_from_civil, parse_date};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::time::Duration;

const BADGES: &str = "badges";
const AWARDS: &str = "badge-awards";
/// What makes a profile complete.
const COMPLETE: [&str; 6] = ["name", "phone", "dateOfBirth", "city", "bio", "photo"];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/badge-awards", post(give_route))
        .route("/o/{org}/admin/badge-awards/check", post(check_route))
        .route("/o/{org}/admin/badge-awards/progress", get(progress_route))
        .route(
            "/o/{org}/admin/badge-awards/{id}/revoke",
            post(revoke_route),
        )
}

/// Every six hours: gives each organization's badges to the people who met their rule since.
pub fn schedules() -> Vec<Schedule> {
    let every = Duration::from_secs(6 * 3600);
    let run = |records: Records| async move {
        for org in schedule::orgs(&records).await? {
            check(&records, &org).await.map_err(|e| e.message)?;
        }
        Ok(())
    };
    vec![Schedule::every("admin.badges", every, run)]
}

// ---- The rules ----

fn day(text: &str) -> Option<i64> {
    parse_date(text).map(|(y, m, d)| days_from_civil(y, m, d))
}

/// How far someone is with a badge: what they have and what it takes. `None` when only a person can tell. `roles` are
/// the keys of the custom roles by record id.
fn measure(
    badge: &Map<String, Value>,
    profile: &Map<String, Value>,
    roles: &HashMap<String, String>,
    on: &str,
) -> Option<(i64, i64)> {
    match str_of(badge, "condition") {
        "profile-complete" => {
            let filled = |key: &str| match profile.get(key) {
                None | Some(Value::Null) => false,
                Some(Value::String(s)) => !s.trim().is_empty(),
                Some(_) => true,
            };
            let has = COMPLETE.into_iter().filter(|k| filled(k)).count();
            Some((has as i64, COMPLETE.len() as i64))
        }
        "tenure-days" => {
            let since = day(str_of(profile, "joinedOn")).zip(day(on));
            let days = since.map_or(0, |(from, to)| (to - from).max(0));
            let needed = badge.get("threshold").and_then(Value::as_f64);
            Some((days, needed.map_or(1, |n| (n as i64).max(1))))
        }
        "role-granted" => {
            let key = roles.get(str_of(badge, "role"))?;
            let held = people::strings(profile.get("roles")).contains(key);
            Some((i64::from(held), 1))
        }
        _ => None,
    }
}

/// What the rules need of one organization, read once.
struct Book {
    badges: Vec<RecordView>,
    awards: Vec<RecordView>,
    profiles: HashMap<String, Map<String, Value>>,
    roles: HashMap<String, String>,
}

impl Book {
    async fn load(records: &Records, org: &str) -> ApiResult<Self> {
        let on = Map::from_iter([("active".to_owned(), json!(true))]);
        let all = Map::new();
        let profiles = records.all(org, people::PROFILES, &all).await?;
        let roles = records.all(org, "roles", &all).await?;
        Ok(Self {
            badges: records.all(org, BADGES, &on).await?,
            awards: records.all(org, AWARDS, &all).await?,
            profiles: profiles
                .into_iter()
                .map(|p| (str_of(&p.values, "email").to_owned(), p.values))
                .collect(),
            roles: roles
                .into_iter()
                .map(|r| (r.id, str_of(&r.values, "key").to_owned()))
                .collect(),
        })
    }

    /// The newest time someone got this badge, held still or taken back.
    fn award(&self, badge: &str, email: &str) -> Option<&RecordView> {
        self.awards
            .iter()
            .rev()
            .find(|a| str_of(&a.values, "badge") == badge && str_of(&a.values, "email") == email)
    }

    fn measure(&self, badge: &RecordView, email: &str, on: &str) -> Option<(i64, i64)> {
        let none = Map::new();
        let profile = self.profiles.get(email).unwrap_or(&none);
        measure(&badge.values, profile, &self.roles, on)
    }
}

fn held(award: &RecordView) -> bool {
    str_of(&award.values, "status") == "held"
}

/// Gives every badge whose rule someone now meets, except where it was taken back from them. Answers how many.
pub async fn check(records: &Records, org: &str) -> ApiResult<usize> {
    let book = Book::load(records, org).await?;
    let members = tenancy::members(&records.db, org).await?;
    let (on, by) = (today(), people::address(""));
    let mut given = 0;
    for badge in &book.badges {
        for m in &members {
            let met = book
                .measure(badge, &m.email, &on)
                .is_some_and(|(has, needs)| has >= needs);
            if !met || book.award(&badge.id, &m.email).is_some() {
                continue;
            }
            let values = Map::from_iter([
                ("email".to_owned(), json!(m.email)),
                ("badge".to_owned(), json!(badge.id)),
                ("status".to_owned(), json!("held")),
                ("given".to_owned(), json!("rule")),
                ("givenBy".to_owned(), json!(by)),
            ]);
            records
                .create(org, AWARDS, &values, None, &Actor::person(&by))
                .await?;
            given += 1;
        }
    }
    Ok(given)
}

/// Every active badge with how far `email` is (empty: the caller). People see their own; owners and admins see
/// everyone's.
pub async fn progress(records: &Records, org: &str, who: &Caller, email: &str) -> ApiResult<Value> {
    let own = who.email.to_lowercase();
    let email = match email.trim().to_lowercase() {
        e if e.is_empty() => own.clone(),
        e => e,
    };
    if email != own {
        who.must_manage()?;
        who.must_see(records, org, &email).await?;
    }
    let book = Book::load(records, org).await?;
    let on = today();
    let items: Vec<Value> = book
        .badges
        .iter()
        .map(|b| {
            let award = book.award(&b.id, &email);
            let measured = book.measure(b, &email, &on);
            let v = |k: &str| b.values.get(k);
            json!({
                "badge": { "id": b.id, "title": v("title"), "description": v("description"), "image": v("image"),
                    "condition": v("condition") },
                "held": award.is_some_and(held),
                "revoked": award.is_some_and(|a| !held(a)),
                "award": award.map(|a| json!({ "id": a.id, "at": a.created_at, "reason": a.values.get("reason"),
                    "given": a.values.get("given") })),
                "has": measured.map(|(has, needs)| has.min(needs)),
                "needs": measured.map(|(_, needs)| needs),
            })
        })
        .collect();
    Ok(json!({ "email": email, "items": items }))
}

// ---- By hand ----

#[derive(Debug, Deserialize)]
pub struct Give {
    pub badge: String,
    pub email: String,
    #[serde(default)]
    pub reason: String,
}

/// Gives someone a badge. Nobody gives one to themselves while someone else could.
pub async fn give(
    records: &Records,
    org: &str,
    who: &Caller,
    input: &Give,
) -> ApiResult<RecordView> {
    who.must_manage()?;
    let email = input.email.trim().to_lowercase();
    let reason = access::reason(&input.reason).map_err(invalid)?;
    let what = "give yourself a badge";
    tenancy::not_your_own(&records.db, org, &who.email, &email, what).await?;
    let badge = live(records, org, BADGES, &input.badge)
        .await
        .map_err(|_| one("badge", "Choose a badge from the list."))?;
    if badge.values.get("active").and_then(Value::as_bool) == Some(false) {
        return Err(one("badge", "This badge is off: members cannot earn it."));
    }
    let members = tenancy::members(&records.db, org).await?;
    if !members.iter().any(|m| m.email == email) {
        return Err(one("email", "Choose someone of the organization."));
    }
    let mut values = Map::from_iter([
        ("email".to_owned(), json!(email)),
        ("badge".to_owned(), json!(badge.id)),
        ("status".to_owned(), json!("held")),
    ]);
    if !records.all(org, AWARDS, &values).await?.is_empty() {
        return Err(one("email", "They hold this badge already."));
    }
    values.insert("given".into(), json!("hand"));
    values.insert("reason".into(), json!(reason));
    values.insert("givenBy".into(), json!(people::address(&who.email)));
    records
        .create(org, AWARDS, &values, None, &Actor::person(&who.email))
        .await
}

/// Takes a badge back. Its rule does not give it to them again; a person still can.
pub async fn revoke(
    records: &Records,
    org: &str,
    who: &Caller,
    id: &str,
    reason: &str,
) -> ApiResult<RecordView> {
    who.must_manage()?;
    let reason = access::reason(reason).map_err(invalid)?;
    let current = live(records, org, AWARDS, id).await?;
    if !held(&current) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This badge was taken back already.",
        ));
    }
    let set = Map::from_iter([
        ("status".to_owned(), json!("revoked")),
        ("revokedBy".to_owned(), json!(people::address(&who.email))),
        ("revokedReason".to_owned(), json!(reason)),
    ]);
    let version = current.version;
    save(records, org, AWARDS, &current, set, version, &who.email).await
}

// ---- Routes ----

async fn give_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Give>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let records = &state.records;
    let view = give(records, &org, &who, &input).await?;
    let out = answer(records, &org, AWARDS, view).await?;
    Ok((StatusCode::CREATED, Json(out)))
}

#[derive(Deserialize)]
struct Why {
    #[serde(default)]
    reason: String,
}

async fn revoke_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Why>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let records = &state.records;
    let view = revoke(records, &org, &who, &id, &input.reason).await?;
    Ok(Json(answer(records, &org, AWARDS, view).await?))
}

async fn check_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    who.must_manage()?;
    Ok(Json(json!({ "given": check(&state.records, &org).await? })))
}

#[derive(Deserialize)]
struct Whose {
    #[serde(default)]
    email: String,
}

async fn progress_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Whose>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(progress(&state.records, &org, &who, &q.email).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn measures_what_admin_knows() {
        let roles = HashMap::from([("r1".to_owned(), "lead".to_owned())]);
        let profile = map(
            json!({ "name": "Asha", "phone": "98", "city": "", "bio": null, "photo": { "id": "f1" },
            "joinedOn": "2026-12-01", "roles": ["lead"] }),
        );
        let go = |badge: Value, profile: &Map<String, Value>| {
            measure(&map(badge), profile, &roles, "2026-12-31")
        };
        let profiled = json!({ "condition": "profile-complete" });
        assert_eq!(go(profiled, &profile), Some((3, 6)));
        let year = json!({ "condition": "tenure-days", "threshold": 365 });
        assert_eq!(go(year.clone(), &profile), Some((30, 365)));
        assert_eq!(go(year, &Map::new()), Some((0, 365)), "no joining day");
        let lead = json!({ "condition": "role-granted", "role": "r1" });
        assert_eq!(go(lead, &profile), Some((1, 1)));
        let gone = json!({ "condition": "role-granted", "role": "r9" });
        assert_eq!(go(gone, &profile), None);
        assert_eq!(go(json!({ "condition": "manual" }), &profile), None);
        let work = json!({ "condition": "records-created", "threshold": 5 });
        assert_eq!(go(work, &profile), None);
    }
}
