//! The page behind a review link or its QR code (`/r/{org}/{code}`), without an account. Every guest sees the same: the
//! link to the business's Google page is always there, whatever stars they choose (Google forbids asking only the happy
//! ones), and whoever wants can tell the business privately instead.
//!
//! How often a page was opened is counted per link and day, apart from the records, so a busy QR code makes no events.

use super::complaints::{self, Told};
use super::{ReviewRules, google_link, up_to};
use crate::kit::{Get, find, invalid, missing, must, now_ms, stamp};
use crate::people;
use crate::public::{Answer, LOOK};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::customer::{contact, open};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::kit::rules_of;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub const COUNTS: &str = "_customers_review_counts";
const COUNT: (&str, Limit) = ("customers.review-count", Limit::per_minute(60, 6000));
const TELL: (&str, Limit) = ("customers.review-tell", Limit::per_minute(5, 300));
/// What is counted.
const COUNTED: [&str; 4] = ["scans", "stars", "google", "private"];

type St = State<AppState>;
type At = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/customers/{{org}}/reviews/{{code}}{path}");
    Router::new()
        .route(&at(""), get(page))
        .route(&at("/count"), post(count))
        .route(&at("/private"), post(tell))
}

/// The link of a code and its place, while both are in use.
async fn behind(records: &Records, org: &str, code: &str) -> ApiResult<(RecordView, RecordView)> {
    let gone = || missing("This page");
    let mut links = find(records, org, "review-links", json!({ "code": code })).await?;
    let link = links.pop().filter(|l| l.yes("active")).ok_or_else(gone)?;
    let place = must(records, org, "places", link.s("place"))
        .await
        .map_err(|_| gone())?;
    Ok((link, place))
}

async fn page(State(st): St, h: HeaderMap, Path((org, code)): At) -> Answer {
    open(&st, &h, &org, LOOK).await?;
    let (_, place) = behind(&st.records, &org, &code).await?;
    let business = portal_engine::tenancy::org_name(&st.records.db, &org).await?;
    Ok(Json(json!({
        "business": business, "place": place.s("name"), "city": place.s("city"), "google": google_link(&place),
    })))
}

/// Adds one to what happened on a link today.
async fn add(records: &Records, org: &str, link: &str, what: &str) -> ApiResult<()> {
    let day = &stamp(now_ms())[..10];
    let row = doc! { "_id": format!("{org}:{link}:{day}") };
    let change =
        doc! { "$inc": { what: 1 }, "$setOnInsert": { "orgId": org, "link": link, "day": day } };
    let counts = records.db.collection::<Document>(COUNTS);
    counts.update_one(row, change).upsert(true).await?;
    Ok(())
}

#[derive(Deserialize)]
struct Happened {
    /// scans, stars or google.
    what: String,
}

async fn count(
    State(st): St,
    h: HeaderMap,
    Path((org, code)): At,
    Json(c): Json<Happened>,
) -> Answer {
    open(&st, &h, &org, COUNT).await?;
    let (link, _) = behind(&st.records, &org, &code).await?;
    if !COUNTED[..3].contains(&c.what.as_str()) {
        return Err(invalid("what", "Choose from the list."));
    }
    add(&st.records, &org, &link.id, &c.what).await?;
    Ok(Json(json!({ "counted": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Private {
    #[serde(default)]
    stars: Option<u32>,
    text: String,
    #[serde(default)]
    name: String,
    /// A phone number or an email, for an answer.
    #[serde(default)]
    contact: String,
}

async fn tell(
    State(st): St,
    h: HeaderMap,
    Path((org, code)): At,
    Json(p): Json<Private>,
) -> Answer {
    open(&st, &h, &org, TELL).await?;
    let records = &st.records;
    let (link, place) = behind(records, &org, &code).await?;
    if p.stars.is_some_and(|s| !(1..=5).contains(&s)) {
        return Err(invalid("stars", "Choose 1 to 5."));
    }
    if p.text.trim().is_empty() {
        return Err(invalid("text", "Tell us what happened."));
    }
    up_to("text", &p.text, 2000)?;
    up_to("name", &p.name, 100)?;
    let (mut phone, mut email) = (String::new(), String::new());
    if !p.contact.trim().is_empty() {
        match contact(&p.contact)? {
            ("phone", number) => phone = number,
            (_, address) => email = address,
        }
    }
    let customer = match people::phone_key(&phone) {
        Some(key) => people::by_key(records, &org, &key).await?.map(|c| c.id),
        None => None,
    };
    let rules: ReviewRules = rules_of(records, &org).await?;
    let told = Told {
        origin: "guest",
        stars: p.stars,
        text: p.text.trim().to_owned(),
        name: p.name.trim().to_owned(),
        phone,
        email,
        customer,
        link: Some(link.id.clone()),
        review: None,
    };
    complaints::open(
        records,
        &org,
        &place,
        told,
        &rules,
        &Actor::person("guest@customers"),
    )
    .await?;
    add(records, &org, &link.id, "private").await?;
    Ok(Json(json!({ "thanks": true })))
}

/// What happened on each link so far.
pub async fn totals(records: &Records, org: &str) -> ApiResult<HashMap<String, Value>> {
    let mut sums = doc! { "_id": "$link" };
    for what in COUNTED {
        sums.insert(what, doc! { "$sum": format!("${what}") });
    }
    let mut rows = records
        .db
        .collection::<Document>(COUNTS)
        .aggregate([doc! { "$match": { "orgId": org } }, doc! { "$group": sums }])
        .await?;
    let mut out = HashMap::new();
    while rows.advance().await? {
        let row = rows.deserialize_current()?;
        let n = |what: &str| row.get(what).and_then(number).unwrap_or(0);
        let counts: Map<String, Value> = COUNTED
            .iter()
            .map(|w| ((*w).to_owned(), json!(n(w))))
            .collect();
        let link = row.get_str("_id").unwrap_or_default();
        out.insert(link.to_owned(), json!(counts));
    }
    Ok(out)
}

fn number(b: &mongodb::bson::Bson) -> Option<i64> {
    b.as_i64().or_else(|| b.as_i32().map(i64::from))
}
