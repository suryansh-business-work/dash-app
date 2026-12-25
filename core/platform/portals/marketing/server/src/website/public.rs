//! What the organization's website calls from a visitor's browser: the script itself, what to show, what happened, and
//! the form. Nobody is signed in, so everything is rate limited, checked against what is live, and kept as little as
//! possible: a visitor is a random number the script made, and none when the browser asks not to be followed.

use super::results::{Lead, PEOPLE, SITE, STATS, tell};
use super::{WebCampaign, all, safety};
use crate::api_public::{client_ip, header_str, visitor_key};
use crate::common::fields;
use crate::store::{self, Row};
use crate::util::{DAY_MS, MINUTE_MS, day_key, email_key, instant, now_ms};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get, routing::post};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{Actor, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};

const SCRIPT: &str = include_str!("site.js");
const READS: Limit = Limit::per_minute(120, 30_000);
const EVENTS: Limit = Limit::per_minute(60, 20_000);
const FORMS: Limit = Limit::per_minute(6, 600);
/// Things one call may report.
const MAX_EVENTS: usize = 20;
/// Pages counted one by one per campaign.
const MAX_PAGES: u64 = 200;
const MAX_MESSAGE: usize = 2000;
const WHO: &str = "website@marketing";

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/p/{org}/site.js", get(script))
        .route("/p/{org}/web-campaigns", get(on_now))
        .route("/p/{org}/web-events", post(happened))
        .route("/p/{org}/web-leads", post(form))
}

async fn script() -> Response {
    let kind = [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")];
    (kind, SCRIPT).into_response()
}

async fn live(records: &Records, org: &str) -> ApiResult<Vec<Row<WebCampaign>>> {
    if safety(records, org).await?.off {
        return Ok(Vec::new());
    }
    let now = now_ms();
    let mut rows = all(records, org).await?;
    rows.retain(|r| r.data.state(now) == "live");
    rows.sort_by_key(|r| -r.data.priority);
    Ok(rows)
}

/// What is live now, the most important first. Names, dates and drafts stay here.
async fn on_now(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&h);
    st.limiter
        .check("marketing-web-shown", ip.as_deref(), &org, READS)?;
    let rows = live(&st.records, &org).await?;
    let items: Vec<Value> = rows.iter().map(for_visitors).collect();
    if !rows.is_empty() {
        seen(&st.records, &org, header_str(&h, "origin")).await?;
    }
    let max = safety(&st.records, &org).await?.max_per_visit;
    Ok(Json(json!({ "maxPerVisit": max, "items": items })))
}

fn for_visitors(r: &Row<WebCampaign>) -> Value {
    let c = &r.data;
    let mut variants = c.variants.clone();
    if !c.winner.is_empty() {
        variants.retain(|v| v.id == c.winner);
    }
    json!({
        "id": r.id, "kind": c.kind, "pages": c.pages, "exceptPages": c.except_pages, "device": c.device, "trigger": c.trigger,
        "triggerValue": c.trigger_value, "againHours": c.again_hours,
        "maxViews": c.max_views, "onceDone": c.once_done, "variants": variants, "form": c.form, "accent": c.accent,
        "place": c.place, "effect": c.effect, "logo": c.logo,
        "until": c.countdown.then(|| c.days(now_ms()).1.map(instant)).flatten(),
    })
}

/// Notes that the script runs on a website, once a minute at most.
async fn seen(records: &Records, org: &str, origin: Option<&str>) -> ApiResult<()> {
    let host = origin
        .and_then(|o| url::Url::parse(o).ok())
        .and_then(|u| u.host_str().map(str::to_owned));
    let Some(host) = host else {
        return Ok(());
    };
    let (id, now) = (format!("{org}:{SITE}:seen"), now_ms());
    let coll = records.db.collection::<Document>(STATS);
    let known = coll.find_one(doc! { "_id": &id }).await?;
    if known.is_some_and(|d| d.get_i64("at").is_ok_and(|at| now - at < MINUTE_MS)) {
        return Ok(());
    }
    let set =
        doc! { "$set": { "orgId": org, "campaign": SITE, "day": "", "host": host, "at": now } };
    coll.update_one(doc! { "_id": id }, set)
        .upsert(true)
        .await?;
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Happened {
    /// The script's random number for this browser; none when it asked not to be followed.
    visitor: String,
    page: String,
    events: Vec<Event>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Event {
    campaign: String,
    variant: String,
    /// view, click or close; error for something wrong in the script.
    kind: String,
}

/// Adds one to a counter of a campaign, version, day and page.
async fn count(records: &Records, org: &str, key: [&str; 4], what: &str) -> ApiResult<()> {
    let [campaign, variant, day, page] = key;
    let mut inc = Document::new();
    inc.insert(what, 1_i64);
    let set =
        doc! { "orgId": org, "campaign": campaign, "variant": variant, "day": day, "page": page };
    records
        .db
        .collection::<Document>(STATS)
        .update_one(
            doc! { "_id": format!("{org}:{campaign}:{variant}:{day}:{page}") },
            doc! { "$inc": inc, "$set": set },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// The path of a page without what follows ? and #, and never more than 200 characters.
pub fn path_of(page: &str) -> String {
    let path = page.split(['?', '#']).next().unwrap_or_default();
    if path.starts_with('/') {
        path.chars().take(200).collect()
    } else {
        String::new()
    }
}

/// Where something happened.
struct Place<'a> {
    org: &'a str,
    campaign: &'a str,
    variant: &'a str,
    page: &'a str,
}

/// Counts something that happened with a live campaign: for the day, and for the page while there is room.
async fn tally(records: &Records, at: &Place<'_>, what: &str) -> ApiResult<()> {
    let offset = crate::api_planner::clock(records, at.org).await?;
    let day = day_key(now_ms(), offset);
    let key = [at.campaign, at.variant, &day, ""];
    count(records, at.org, key, what).await?;
    if at.page.is_empty() {
        return Ok(());
    }
    let coll = records.db.collection::<Document>(STATS);
    let pages = doc! { "orgId": at.org, "campaign": at.campaign, "day": "" };
    let mut this = pages.clone();
    this.insert("page", at.page);
    let known = coll.find_one(this).await?.is_some();
    if known || coll.count_documents(pages).await? < MAX_PAGES {
        count(records, at.org, [at.campaign, "", "", at.page], what).await?;
    }
    Ok(())
}

/// Whether this visitor sees the campaign for the first time in half a year.
async fn first_time(records: &Records, org: &str, campaign: &str, who: &str) -> ApiResult<bool> {
    let until = DateTime::from_millis(now_ms() + 180 * DAY_MS);
    let set = doc! { "$setOnInsert": { "orgId": org, "campaign": campaign, "expireAt": until } };
    let done = records
        .db
        .collection::<Document>(PEOPLE)
        .update_one(doc! { "_id": format!("{org}:{campaign}:{who}") }, set)
        .upsert(true)
        .await?;
    Ok(done.upserted_id.is_some())
}

async fn happened(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Happened>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&h);
    st.limiter
        .check("marketing-web-events", ip.as_deref(), &org, EVENTS)?;
    let records = &st.records;
    let visitor = visitor_key(Some(&i.visitor));
    let page = path_of(&i.page);
    let rows = live(records, &org).await?;
    let mut kept = 0;
    for e in i.events.iter().take(MAX_EVENTS) {
        if e.kind == "error" && !rows.is_empty() {
            let day = day_key(now_ms(), 0);
            count(records, &org, [SITE, "", &day, ""], "error").await?;
            kept += 1;
            continue;
        }
        let there = rows
            .iter()
            .find(|r| r.id == e.campaign)
            .is_some_and(|r| r.data.variants.iter().any(|v| v.id == e.variant));
        if !there || !["view", "click", "close"].contains(&e.kind.as_str()) {
            continue;
        }
        kept += 1;
        let at = Place {
            org: &org,
            campaign: &e.campaign,
            variant: &e.variant,
            page: &page,
        };
        tally(records, &at, &e.kind).await?;
        if e.kind == "view"
            && let Some(v) = &visitor
            && first_time(records, &org, &e.campaign, v).await?
        {
            tally(records, &at, "people").await?;
        }
    }
    Ok(Json(json!({ "kept": kept })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Sent {
    campaign: String,
    variant: String,
    name: String,
    email: String,
    phone: String,
    message: String,
    /// They ticked what the form asks them to agree to.
    consent: bool,
    page: String,
    /// A field people do not see; only a machine fills it.
    website: String,
}

/// What is wrong with a form that was sent.
fn wrong(ask: &super::Form, i: &Sent, email: &str) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    if !portal_engine::values::is_email(email) || email.len() > 200 {
        out.push(("email", "Give your email address"));
    }
    if ask.ask_name && !(1..=120).contains(&i.name.trim().chars().count()) {
        out.push(("name", "Give your name"));
    }
    let digits = i.phone.chars().filter(char::is_ascii_digit).count();
    if ask.ask_phone && (!(7..=15).contains(&digits) || i.phone.len() > 30) {
        out.push(("phone", "Give your phone number"));
    }
    if ask.ask_message && i.message.trim().chars().count() > MAX_MESSAGE {
        out.push(("message", "Keep your message under 2,000 characters"));
    }
    if !i.consent {
        out.push(("consent", "Tick the box to send this"));
    }
    out
}

/// A form sent from a pop-up or corner card: kept as a lead, with a contact in the audience.
async fn form(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Sent>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&h);
    st.limiter
        .check("marketing-web-leads", ip.as_deref(), &org, FORMS)?;
    let records = &st.records;
    let mut rows = live(records, &org).await?;
    rows.retain(|r| r.id == i.campaign && r.data.form.on);
    let Some(row) = rows.into_iter().next() else {
        return Err(ApiError::not_found("This form is closed."));
    };
    let ask = &row.data.form;
    let done = Json(json!({ "thanks": ask.thanks }));
    if !i.website.trim().is_empty() {
        return Ok(done);
    }
    let email = email_key(&i.email);
    let problems = wrong(ask, &i, &email);
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let variants = &row.data.variants;
    let shown = variants.iter().find(|v| v.id == i.variant);
    let typed = |on: bool, t: &str| {
        if on {
            t.trim().to_owned()
        } else {
            String::new()
        }
    };
    let lead = Lead {
        campaign: row.id.clone(),
        campaign_name: row.data.name.clone(),
        variant: shown.map_or_else(|| variants[0].id.clone(), |v| v.id.clone()),
        name: typed(ask.ask_name, &i.name),
        email,
        phone: typed(ask.ask_phone, &i.phone),
        message: typed(ask.ask_message, &i.message),
        page: path_of(&i.page),
        consent: ask.consent.clone(),
        contact: String::new(),
        handled: false,
        times: 1,
    };
    let same = doc! { "data.campaign": &row.id, "data.email": &lead.email };
    let before: Vec<Row<Lead>> = store::find(records, &org, same).await?;
    if let Some(mut old) = before.into_iter().next() {
        // The same person again: their latest words, and once more on the list to deal with.
        old.data = Lead {
            contact: old.data.contact.clone(),
            times: old.data.times + 1,
            ..lead
        };
        let old = store::put(records, &old).await?;
        tell(records, &old, "updated").await?;
        return Ok(done);
    }
    let at = Place {
        org: &org,
        campaign: &row.id,
        variant: &lead.variant.clone(),
        page: &lead.page.clone(),
    };
    let note = format!("From the website campaign “{}”.", lead.campaign_name);
    let person = [&lead.name, &lead.email, &lead.phone].map(String::as_str);
    let contact = contact_of(records, &org, person, &note).await?;
    let row = store::add(records, &org, Lead { contact, ..lead }, WHO).await?;
    tell(records, &row, "created").await?;
    tally(records, &at, "submit").await?;
    Ok(done)
}

/// The contact with this email, made when there is none. One who opted out of marketing mail stays so.
pub async fn contact_of(
    records: &Records,
    org: &str,
    [name, email, phone]: [&str; 3],
    note: &str,
) -> ApiResult<String> {
    let mut values = Map::new();
    values.insert("email".into(), json!(email));
    if let Some(c) = records.all(org, "contacts", &values).await?.first() {
        return Ok(c.id.clone());
    }
    let name = if name.is_empty() { email } else { name };
    for (k, v) in [("name", name), ("stage", "new"), ("notes", note)] {
        values.insert(k.into(), json!(v));
    }
    let by = Actor::person(WHO);
    let mut full = values.clone();
    full.insert("origin".into(), json!("website"));
    if !phone.is_empty() {
        full.insert("phone".into(), json!(phone));
    }
    if let Ok(c) = records.create(org, "contacts", &full, None, &by).await {
        return Ok(c.id);
    }
    // The organization changed its list of sources, or the number is no phone number: keep the person anyway.
    let c = records.create(org, "contacts", &values, None, &by).await?;
    Ok(c.id)
}
