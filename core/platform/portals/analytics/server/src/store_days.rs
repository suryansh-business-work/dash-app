//! The daily reading of the app stores: once a day every organization that wrote its apps under "Choose what is read"
//! has its reviews read through Integrations. The stars, the day and the version of each review are kept (`_store_stars`),
//! so a store that tells only the last week (Google Play) still has a longer past; its text and its author are not kept.
//! Every reading is written down (`_store_pulls`) with what it brought or why it failed.

use crate::outside::{self, Outside};
use crate::period::{DAY_MS, iso, parse_instant};
use crate::store::{self, coll, int, s};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

const STARS: &str = "_store_stars";
const PULLS: &str = "_store_pulls";
/// Stars are kept two years, so that a year can be compared with the one before.
const KEEP_STARS: i64 = 730 * DAY_MS;
const KEEP_PULLS: Duration = Duration::from_secs(90 * 24 * 60 * 60);
/// A day's reading asks again for the last days: an answer or a changed rating arrives late.
const LOOK_BACK: i64 = 30 * DAY_MS;
const LISTED: i64 = 60;

/// One app in one store: `store`, its name for people, what Integrations is asked, and with which connection.
pub struct App<'a> {
    pub store: &'static str,
    pub name: &'static str,
    kind: &'static str,
    arg: &'static str,
    app: &'a str,
    connection: &'a str,
}

/// The apps the settings name.
pub fn apps(set: &Outside) -> Vec<App<'_>> {
    let all = [
        App {
            store: "apple",
            name: "App Store",
            kind: "applestats.reviews",
            arg: "appId",
            app: &set.apple_app_id,
            connection: &set.apple_connection,
        },
        App {
            store: "play",
            name: "Google Play",
            kind: "playstats.reviews",
            arg: "package",
            app: &set.play_package,
            connection: &set.play_connection,
        },
    ];
    all.into_iter().filter(|a| !a.app.is_empty()).collect()
}

/// Reads the reviews of one app since an instant, and keeps their stars. Returns them, and how many were new.
pub async fn read(
    records: &Records,
    org: &str,
    by: &str,
    app: &App<'_>,
    since: i64,
    fresh: bool,
) -> ApiResult<(Vec<Value>, u64)> {
    let mut args = json!({ "since": iso(since) });
    args[app.arg] = json!(app.app);
    let ask = (app.kind, app.connection, args);
    let answer = outside::asked(records, org, by, ask, fresh).await?;
    let found = answer["reviews"].as_array().cloned().unwrap_or_default();
    let reviews: Vec<Value> = found
        .iter()
        .map(|r| outside::review(app.store, r))
        .collect();
    let mut new = 0;
    for r in &reviews {
        new += u64::from(keep(&records.db, org, app, r).await?);
    }
    Ok((reviews, new))
}

/// A review is told apart by who wrote it when, as the stores' own ids are not told; only a hash of that is kept. Google
/// Play moves the time of a review that is changed, so a changed one counts as a new rating.
fn key_of(org: &str, app: &App<'_>, r: &Value) -> String {
    let word = |k: &str| r[k].as_str().unwrap_or_default();
    let (author, at) = (word("author"), word("at"));
    let text = format!("{org}|{}|{}|{author}|{at}", app.store, app.app);
    hex::encode(&Sha256::digest(text)[..16])
}

/// True for a review that was not kept yet. One without stars or a time is left out.
async fn keep(db: &Database, org: &str, app: &App<'_>, r: &Value) -> ApiResult<bool> {
    let (Some(stars), Some(at)) = (
        r["rating"].as_f64(),
        r["at"].as_str().and_then(parse_instant),
    ) else {
        return Ok(false);
    };
    let row = doc! {
        "orgId": org, "store": app.store, "app": app.app, "rating": stars, "at": DateTime::from_millis(at),
        "version": r["version"].as_str().unwrap_or_default(), "replied": r["replied"] == true,
        "endsAt": DateTime::from_millis(at + KEEP_STARS),
    };
    let done = coll(db, STARS)
        .replace_one(doc! { "_id": key_of(org, app, r) }, row)
        .upsert(true)
        .await?;
    Ok(done.upserted_id.is_some())
}

/// The kept stars of an app from `from` on, in the shape of a review.
pub async fn kept(db: &Database, org: &str, app: &App<'_>, from: i64) -> ApiResult<Vec<Value>> {
    let since = doc! { "$gte": DateTime::from_millis(from) };
    let rows: Vec<Document> = coll(db, STARS)
        .find(doc! { "orgId": org, "store": app.store, "app": app.app, "at": since })
        .limit(store::MAX_ROWS)
        .await?
        .try_collect()
        .await?;
    let one = |d: &Document| {
        json!({ "store": app.store, "rating": d.get_f64("rating").ok(), "at": iso(store::ms(d, "at")),
            "version": s(d, "version"), "replied": d.get_bool("replied").unwrap_or_default() })
    };
    Ok(rows.iter().map(one).collect())
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    coll(db, STARS)
        .create_indexes([
            store::index(doc! { "orgId": 1, "store": 1, "app": 1, "at": 1 }, false),
            store::gone_after("endsAt", Duration::ZERO),
        ])
        .await?;
    coll(db, PULLS)
        .create_indexes([
            store::index(doc! { "orgId": 1, "at": -1 }, false),
            store::gone_after("at", KEEP_PULLS),
        ])
        .await
        .map(|_| ())
}

/// Reads the stores of one organization and writes down what came of each. Returns how many worked and how many failed.
async fn pull(records: &Records, org: &str, set: &Outside) -> ApiResult<(usize, usize)> {
    let (mut worked, mut failed) = (0, 0);
    for app in apps(set) {
        let done = read(records, org, "", &app, store::now() - LOOK_BACK, true).await;
        let (read, new, error) = match done {
            Ok((reviews, new)) => (reviews.len(), new, String::new()),
            Err(e) => (0, 0, e.message),
        };
        if error.is_empty() {
            worked += 1;
        } else {
            failed += 1;
        }
        coll(&records.db, PULLS)
            .insert_one(doc! {
                "_id": store::uuid_like(), "orgId": org, "store": app.store, "name": app.name, "at": DateTime::now(),
                "read": i64::try_from(read).unwrap_or(i64::MAX), "new": i64::try_from(new).unwrap_or(i64::MAX), "error": error,
            })
            .await?;
    }
    Ok((worked, failed))
}

/// The job: every organization that still exists and named an app. A store that refuses fails its own line, not the run.
pub async fn pull_all(records: &Records) -> Result<String, String> {
    let (mut worked, mut failed) = (0, 0);
    for org in portal_engine::schedule::orgs(records).await? {
        let set = outside::load(&records.db, &org)
            .await
            .map_err(|e| e.message)?;
        let (w, f) = pull(records, &org, &set).await.map_err(|e| e.message)?;
        worked += w;
        failed += f;
    }
    Ok(format!("{worked} stores read, {failed} refused."))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/analytics/outside/stores/log", get(log))
}

async fn log(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(log_of(&state.records.db, &org).await?))
}

/// The newest readings of the stores.
pub async fn log_of(db: &Database, org: &str) -> ApiResult<Value> {
    let rows: Vec<Document> = coll(db, PULLS)
        .find(doc! { "orgId": org })
        .sort(doc! { "at": -1, "store": 1 })
        .limit(LISTED)
        .await?
        .try_collect()
        .await?;
    let one = |d: &Document| {
        json!({ "id": s(d, "_id"), "store": s(d, "name"), "at": iso(store::ms(d, "at")), "read": int(d, "read"),
            "new": int(d, "new"), "error": s(d, "error") })
    };
    Ok(
        json!({ "pulls": rows.iter().map(one).collect::<Vec<_>>(), "keptDays": KEEP_PULLS.as_secs() / 86_400 }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_review_is_known_again() {
        let set = Outside {
            apple_app_id: "123456".into(),
            play_package: "com.acme.shop".into(),
            ..Outside::default()
        };
        let both = apps(&set);
        assert_eq!(both.len(), 2);
        assert!(apps(&Outside::default()).is_empty());
        let r = |author: &str, at: &str| json!({ "author": author, "at": at });
        let (apple, play) = (&both[0], &both[1]);
        let kim = key_of("a", play, &r("kim", "1"));
        assert_eq!(kim, key_of("a", play, &r("kim", "1")));
        for other in [
            key_of("a", play, &r("kim", "2")),
            key_of("a", play, &r("lee", "1")),
            key_of("a", apple, &r("kim", "1")),
            key_of("b", play, &r("kim", "1")),
        ] {
            assert_ne!(kim, other);
        }
    }
}
