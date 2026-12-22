//! The membership plans as anyone may read them (a website's pricing table), the form people leave their email with to
//! hear about a plan, and how many wait for which one. The Website portal shows the plans too: it hears the whole list
//! after each change and when it starts.

use crate::people::{self, Caller};
use crate::plan_letters;
use crate::routes::{one, str_of};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::tenancy;
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const PLANS: &str = "membership-plans";
const BENEFITS: &str = "membership-benefits";
const SUBSCRIBERS: &str = "membership-subscribers";
/// The public list of one organization. Without an organization on the event itself, so it is in no audit log and starts
/// nothing: the change it follows did.
pub const PRICING: &str = "admin.pricing.snapshot";
/// Who asks for the lists when it starts.
pub const READER: &str = "website";
const READS: Limit = Limit::per_minute(120, 12_000);
const SIGN_UPS: Limit = Limit::per_minute(5, 300);
/// What a plan shows to anyone.
const SHOWN: [&str; 10] = [
    "key",
    "name",
    "tagline",
    "priceLabel",
    "priceNote",
    "price",
    "billing",
    "badgeLabel",
    "accentColor",
    "ctaLabel",
];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/plan-interest", get(interest_route))
        .route("/o/{org}/admin/plan-interest/tell", post(tell_route))
}

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/p/{org}/plans", get(plans_route))
        .route("/p/{org}/plan-subscribers", post(subscribe_route))
}

/// The active records of a module, in their order.
async fn active(records: &Records, org: &str, module: &str) -> ApiResult<Vec<RecordView>> {
    let matching = Map::from_iter([("active".to_owned(), json!(true))]);
    let mut rows = records.all(org, module, &matching).await?;
    let order = |r: &RecordView| r.values.get("sortOrder").and_then(Value::as_f64);
    rows.sort_by(|a, b| {
        order(a)
            .unwrap_or_default()
            .total_cmp(&order(b).unwrap_or_default())
    });
    Ok(rows)
}

fn only(values: &Map<String, Value>, keys: &[&str]) -> Map<String, Value> {
    let get = |k: &str| values.get(k).cloned().unwrap_or(Value::Null);
    keys.iter().map(|k| ((*k).to_owned(), get(k))).collect()
}

/// The active plans and what each gives: `{ currency, plans, benefits: [{ label, group, cells }] }`, the cells by the
/// key of the plan.
pub async fn pricing(records: &Records, org: &str) -> ApiResult<Value> {
    let plans: Vec<Value> = active(records, org, PLANS)
        .await?
        .iter()
        .map(|p| Value::Object(only(&p.values, &SHOWN)))
        .collect();
    let benefits: Vec<Value> = active(records, org, BENEFITS)
        .await?
        .iter()
        .map(|b| {
            let mut cells: Map<String, Value> =
                serde_json::from_str(str_of(&b.values, "cells")).unwrap_or_default();
            cells.retain(|key, _| plans.iter().any(|p| p["key"] == key.as_str()));
            let mut out = only(&b.values, &["label", "group"]);
            out.insert("cells".into(), Value::Object(cells));
            Value::Object(out)
        })
        .collect();
    Ok(json!({ "currency": records.currency(org), "plans": plans, "benefits": benefits }))
}

/// The changes after which the list is said again.
pub fn bindings() -> [String; 2] {
    [PLANS, BENEFITS].map(|m| format!("admin.{m}.*"))
}

/// Tells the list of one organization.
pub async fn tell(records: &Records, org: &str) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    // From before it is read: a change made meanwhile is newer than this.
    let at = DateTime::now().try_to_rfc3339_string().unwrap_or_default();
    let list = pricing(records, org).await?;
    let data =
        json!({ "org": org, "at": at, "plans": list["plans"], "benefits": list["benefits"] });
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(Envelope::new(PRICING, "admin", "", "", 0, data).outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// Tells the list of every organization that has plans.
pub async fn tell_all(records: &Records) -> ApiResult<()> {
    let orgs = records
        .coll(PLANS)
        .distinct("orgId", doc! { "deletedAt": Bson::Null })
        .await?;
    for org in orgs.iter().filter_map(Bson::as_str) {
        tell(records, org).await?;
    }
    Ok(())
}

async fn plans_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-plans", ip.as_deref(), &org, READS)?;
    known(&state.records, &org).await?;
    Ok(Json(pricing(&state.records, &org).await?))
}

pub async fn known(records: &Records, org: &str) -> ApiResult<()> {
    if tenancy::members(&records.db, org).await?.is_empty() {
        return Err(ApiError::not_found("There is no such organization."));
    }
    Ok(())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SignUp {
    email: String,
    name: String,
    /// The key of the plan they want to hear about.
    plan: String,
    /// website or app.
    channel: String,
    /// A field people never see: only a robot fills it in.
    website: String,
}

/// Puts someone on the list of a plan. It answers the same whether they were on it or not, so nobody can find out who
/// is. Someone who became a member stays one.
async fn subscribe(records: &Records, org: &str, input: &SignUp) -> ApiResult<()> {
    let email = input.email.trim().to_lowercase();
    if !is_email(&email) {
        return Err(one(
            "email",
            "Enter an email address like name@example.com.",
        ));
    }
    let name = input.name.trim();
    if name.chars().count() > 120 {
        return Err(one("name", "Use at most 120 characters."));
    }
    let channel = match input.channel.as_str() {
        "" | "website" => "website",
        "app" => "app",
        _ => return Err(one("channel", "Use website or app.")),
    };
    let mut values = Map::from_iter([
        ("email".to_owned(), json!(email)),
        ("status".to_owned(), json!("subscribed")),
        ("channel".to_owned(), json!(channel)),
    ]);
    if !name.is_empty() {
        values.insert("name".into(), json!(name));
    }
    let wanted = input.plan.trim();
    if !wanted.is_empty() {
        let plans = active(records, org, PLANS).await?;
        let plan = plans
            .iter()
            .find(|p| str_of(&p.values, "key") == wanted)
            .ok_or_else(|| one("plan", "This plan is not offered."))?;
        values.insert("plan".into(), json!(plan.id));
    }
    if !input.website.trim().is_empty() {
        return Ok(());
    }
    let actor = Actor::person(&people::address(""));
    let matching = Map::from_iter([("email".to_owned(), json!(email))]);
    let known = records.all(org, SUBSCRIBERS, &matching).await?;
    let Some(row) = known.first() else {
        records
            .create(org, SUBSCRIBERS, &values, None, &actor)
            .await?;
        return Ok(());
    };
    let mut next = row.values.clone();
    next.extend(values);
    if str_of(&row.values, "status") == "member" || next == row.values {
        return Ok(());
    }
    let saved = records.update(org, SUBSCRIBERS, &row.id, &next, row.version, &actor);
    match saved.await? {
        Outcome::Done(_) => Ok(()),
        _ => Err(ApiError::new(
            StatusCode::CONFLICT,
            "Something changed meanwhile. Please try again.",
        )),
    }
}

async fn subscribe_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SignUp>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-plan-subscribers", ip.as_deref(), &org, SIGN_UPS)?;
    known(&state.records, &org).await?;
    subscribe(&state.records, &org, &input).await?;
    Ok(Json(json!({ "ok": true })))
}

/// How many people wait to hear about each plan, and what became of them. The line without a plan counts those who
/// chose none. A plan's line also has its `id`, how many were `told` that it is open and how many are `toTell`. For
/// owners and admins.
pub async fn interest(records: &Records, org: &str, who: &Caller) -> ApiResult<Value> {
    who.must_manage()?;
    let rows = records.all(org, SUBSCRIBERS, &Map::new()).await?;
    let plans = records.all(org, PLANS, &Map::new()).await?;
    let line = |plan: Option<&str>, name: Value| {
        let count = |status: &str| {
            rows.iter()
                .filter(|r| plan.is_none_or(|p| str_of(&r.values, "plan") == p))
                .filter(|r| str_of(&r.values, "status") == status)
                .count()
        };
        json!({ "plan": name, "subscribed": count("subscribed"), "members": count("member"),
            "unsubscribed": count("unsubscribed") })
    };
    let told = plan_letters::told(records, org).await?;
    let mut by_plan = Vec::new();
    for p in &plans {
        let mut one = line(Some(&p.id), json!(str_of(&p.values, "name")));
        let (sent, missed) = told.get(&p.id).copied().unwrap_or_default();
        one["id"] = json!(p.id);
        one["told"] = json!(sent);
        one["notReached"] = json!(missed);
        one["toTell"] = json!(plan_letters::to_tell(records, org, &p.id).await?);
        by_plan.push(one);
    }
    by_plan.push(line(Some(""), Value::Null));
    Ok(json!({ "total": line(None, Value::Null), "plans": by_plan }))
}

async fn tell_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<plan_letters::Tell>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(
        plan_letters::tell(&state.records, &org, &who, &input).await?,
    ))
}

async fn interest_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(interest(&state.records, &org, &who).await?))
}
