//! What a supplier uses at `/s/{org}` (`/api/public/inventory/{org}/…`), without a DashApp account: a sign-in with a code from
//! an email, their own purchase orders and invoices. The key of the session is in a cookie that pages cannot read.

use crate::buying;
use crate::contacts::{self, DAYS, Signed, app, cookie_name, signed_in};
use crate::invoices::{self, NewInvoice};
use crate::kit::{Get, conflict, find, invalid, locked, missing, must, now_ms, patch, stamp, vals};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::calendar::day_number;
use portal_engine::customer::open;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

const LOOK: (&str, Limit) = ("inventory.supplier.look", Limit::per_minute(120, 3000));
const SEND: (&str, Limit) = ("inventory.supplier.code", Limit::per_minute(5, 120));
const WRITE: (&str, Limit) = ("inventory.supplier.write", Limit::per_minute(30, 600));
/// How many orders and invoices the first page shows.
const ROWS: usize = 200;

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/inventory/{{org}}{path}");
    Router::new()
        .route(&at(""), get(business))
        .route(&at("/code"), post(send_code))
        .route(&at("/verify"), post(verify))
        .route(&at("/logout"), post(logout))
        .route(&at("/me"), get(me))
        .route(&at("/orders/{id}"), get(order))
        .route(&at("/orders/{id}/confirm"), post(confirm))
        .route(&at("/invoices/{id}/file"), get(download))
}

/// The one route that takes a file, inside its JSON.
pub fn uploads() -> Router<AppState> {
    Router::new().route("/public/inventory/{org}/orders/{id}/invoices", post(file))
}

async fn supplier(
    st: &AppState,
    h: &HeaderMap,
    org: &str,
    limit: (&str, Limit),
) -> ApiResult<Signed> {
    open(st, h, org, limit).await?;
    signed_in(st, h, org).await
}

async fn business(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    open(&st, &h, &org, LOOK).await?;
    let name = portal_engine::tenancy::org_name(&st.records.db, &org).await?;
    Ok(Json(json!({ "name": name })))
}

#[derive(Deserialize)]
struct Ask {
    email: String,
}

async fn send_code(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<Ask>,
) -> Answer {
    open(&st, &h, &org, SEND).await?;
    contacts::send_code(&st.records, &org, &a.email).await?;
    Ok(Json(json!({ "sent": true })))
}

/// The answer with the session's cookie, or with one that ends it.
fn with_cookie(org: &str, key: &str, seconds: i64) -> ApiResult<Response> {
    let line = format!(
        "{}={key}; Path=/api/public/inventory/{org}; Max-Age={seconds}; HttpOnly; Secure; SameSite=Strict",
        cookie_name(org)
    );
    let value = HeaderValue::from_str(&line).map_err(|e| ApiError::internal(&e))?;
    Ok(([(header::SET_COOKIE, value)], Json(json!({ "ok": true }))).into_response())
}

#[derive(Deserialize)]
struct Verify {
    email: String,
    code: String,
}

async fn verify(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(v): Json<Verify>,
) -> ApiResult<Response> {
    open(&st, &h, &org, WRITE).await?;
    let key = contacts::sign_in(&st.records, &org, &v.email, &v.code).await?;
    with_cookie(&org, &key, DAYS * 86_400)
}

async fn logout(State(st): St, h: HeaderMap, Path(org): Path<String>) -> ApiResult<Response> {
    open(&st, &h, &org, WRITE).await?;
    contacts::sign_out(&st.records, &h, &org).await?;
    with_cookie(&org, "", 0)
}

/// Some values of a record, with its id: a supplier sees nothing else of it.
fn some(r: &RecordView, keys: &[&str]) -> Value {
    let mut out = json!({ "id": r.id });
    for k in keys {
        out[k] = r.values.get(*k).cloned().unwrap_or(Value::Null);
    }
    out
}

fn short(records: &Records, org: &str, o: &RecordView) -> Value {
    let keys = [
        "number",
        "status",
        "total",
        "currency",
        "expectedOn",
        "sentAt",
        "confirmedAt",
        "promisedOn",
    ];
    let mut out = some(o, &keys);
    out["currency"] = json!(buying::currency_in(records, org, o));
    out
}

fn invoice(i: &RecordView) -> Value {
    let keys = [
        "number",
        "label",
        "order",
        "status",
        "amount",
        "tax",
        "currency",
        "date",
        "dueOn",
        "sentAt",
        "reason",
        "paidOn",
        "reference",
    ];
    let mut out = some(i, &keys);
    out["file"] = i
        .values
        .get("file")
        .map_or(Value::Null, |f| f["name"].clone());
    out
}

/// The newest records of `module` that belong to the supplier.
async fn theirs(
    records: &Records,
    org: &str,
    module: &str,
    supplier: &str,
) -> ApiResult<Vec<RecordView>> {
    let mut all = find(records, org, module, json!({ "supplier": supplier })).await?;
    all.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(all)
}

/// A draft is not theirs to see yet, and neither is one that was called off before it was sent.
fn told(o: &RecordView) -> bool {
    !o.s("sentAt").is_empty()
}

async fn me(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let s = supplier(&st, &h, &org, LOOK).await?;
    let orders = theirs(&st.records, &org, "purchase-orders", &s.supplier.id).await?;
    let sent = theirs(&st.records, &org, invoices::MODULE, &s.supplier.id).await?;
    let orders: Vec<Value> = orders
        .iter()
        .filter(|o| told(o))
        .take(ROWS)
        .map(|o| short(&st.records, &org, o))
        .collect();
    let sent: Vec<Value> = sent.iter().take(ROWS).map(invoice).collect();
    Ok(Json(json!({
        "name": s.contact.s("name"), "email": s.contact.s("email"), "supplier": s.supplier.s("name"), "orders": orders, "invoices": sent,
    })))
}

/// An order that was sent to this supplier; another one is not found.
async fn mine(records: &Records, org: &str, s: &Signed, id: &str) -> ApiResult<RecordView> {
    let o = must(records, org, "purchase-orders", id).await?;
    if o.s("supplier") == s.supplier.id && told(&o) {
        Ok(o)
    } else {
        Err(missing("The purchase order"))
    }
}

async fn page(records: &Records, org: &str, o: &RecordView) -> Answer {
    let store = records.get(org, "stores", o.s("store")).await?;
    let place = store.map_or_else(String::new, |s| {
        let parts = [s.s("name"), s.s("address")];
        let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(", ")
    });
    let lines = buying::lines(records, org, &o.id).await?;
    let keys = [
        "label", "unit", "quantity", "received", "price", "tax", "total",
    ];
    let lines: Vec<Value> = lines.iter().map(|l| some(l, &keys)).collect();
    let sent = invoices::of_order(records, org, &o.id).await?;
    let sent: Vec<Value> = sent.iter().map(invoice).collect();
    let mut order = short(records, org, o);
    for k in ["tax", "note", "confirmedBy", "supplierNote"] {
        order[k] = o.values.get(k).cloned().unwrap_or(Value::Null);
    }
    order["place"] = json!(place);
    Ok(Json(
        json!({ "order": order, "lines": lines, "invoices": sent }),
    ))
}

async fn order(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let s = supplier(&st, &h, &org, LOOK).await?;
    let o = mine(&st.records, &org, &s, &id).await?;
    page(&st.records, &org, &o).await
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct Yes {
    /// The day the supplier expects to deliver; empty when it stays as asked.
    expected_on: String,
    note: String,
}

/// The supplier takes the order. Until all of it came they may say it again with another day.
async fn confirm(State(st): St, h: HeaderMap, Path((org, id)): One, Json(y): Json<Yes>) -> Answer {
    let s = supplier(&st, &h, &org, WRITE).await?;
    let records = &st.records;
    if y.note.chars().count() > 2000 {
        return Err(invalid("note", "Use up to 2000 letters."));
    }
    let today = day_number(&records.today(&org).await);
    if !y.expected_on.is_empty() && day_number(&y.expected_on).is_none_or(|d| Some(d) < today) {
        return Err(invalid("expectedOn", "Choose today or a later day."));
    }
    mine(records, &org, &s, &id).await?;
    let after = locked(records, &org, &buying::key(&id), async {
        let o = must(records, &org, "purchase-orders", &id).await?;
        if !["sent", "partly"].contains(&o.s("status")) {
            return Err(conflict("This order is over."));
        }
        let day = if y.expected_on.is_empty() { Value::Null } else { json!(y.expected_on) };
        let v = json!({ "confirmedAt": stamp(now_ms()), "confirmedBy": s.who(), "promisedOn": day, "supplierNote": y.note.trim() });
        patch(records, &org, "purchase-orders", &id, &vals(v), &app()).await
    })
    .await?;
    page(records, &org, &after).await
}

async fn file(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): One,
    Json(n): Json<NewInvoice>,
) -> Answer {
    let s = supplier(&st, &h, &org, WRITE).await?;
    let o = mine(&st.records, &org, &s, &id).await?;
    invoices::file(&st.records, &org, &s, &id, &n).await?;
    page(&st.records, &org, &o).await
}

async fn download(State(st): St, h: HeaderMap, Path((org, id)): One) -> ApiResult<Response> {
    let s = supplier(&st, &h, &org, LOOK).await?;
    let i = must(&st.records, &org, invoices::MODULE, &id).await?;
    let gone = || missing("The file");
    if i.s("supplier") != s.supplier.id {
        return Err(gone());
    }
    let file = i
        .values
        .get("file")
        .and_then(|f| f["id"].as_str())
        .unwrap_or_default();
    let (meta, bytes) = files::bytes(&st.records.db, &org, file)
        .await?
        .ok_or_else(gone)?;
    Ok(files::made(&meta.name, &meta.mime, bytes))
}
