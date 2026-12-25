//! The Finance API (under /api, behind the engine's write guard). Reading is open to every member of the portal;
//! every decision that moves money, and every setting, needs an owner or admin of the organization.

use crate::Finance;
use crate::accounts::{self, Account};
use crate::bank;
use crate::billing::{major, minor};
use crate::dashboard;
use crate::ledger::LedgerQuery;
use crate::money::{self, ProfitInputs, round2};
use crate::payees;
use crate::rules::{
    self, LedgerInput, LedgerRefund, RefundInput, ReleaseReview, TransferInput, WithdrawalDecision,
    flag, number, text,
};
use crate::startup::{self, Constants, Pay, Spend};
use crate::tax;
use crate::wallets;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::seal::Sealer;
use portal_engine::values::FieldErrors;
use portal_engine::{tenancy, vault};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn router(ext: Arc<Finance>) -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/finance/settings",
            get(get_settings).put(put_settings),
        )
        .route("/o/{org}/finance/startup", get(startup_dashboard))
        .route("/o/{org}/finance/expense-options", get(expense_options))
        .route("/o/{org}/finance/ledger/dashboard", get(ledger_dashboard))
        .route(
            "/o/{org}/finance/ledger",
            get(ledger_list).post(ledger_create),
        )
        .route("/o/{org}/finance/ledger/names", get(ledger_names))
        .route("/o/{org}/finance/ledger/records", get(ledger_records))
        .route(
            "/o/{org}/finance/ledger/{id}",
            put(ledger_update).delete(ledger_delete),
        )
        .route("/o/{org}/finance/ledger/{id}/refunds", post(ledger_refund))
        .route(
            "/o/{org}/finance/ledger/{id}/refunds/{refund}",
            delete(ledger_refund_remove),
        )
        .route(
            "/o/{org}/finance/expenses/{id}/review",
            post(expense_review),
        )
        .route("/o/{org}/finance/expenses/{id}/paid", post(expense_paid))
        .route("/o/{org}/finance/expenses/summary", get(expense_summary))
        .route("/o/{org}/finance/due", get(due_payments))
        .route("/o/{org}/finance/round-offs", get(round_offs))
        .route(
            "/o/{org}/finance/failed-payments/{id}/review",
            post(failed_review),
        )
        .route(
            "/o/{org}/finance/failed-payments/{id}/refund",
            post(failed_refund),
        )
        .route("/o/{org}/finance/payouts/{id}/review", post(release_review))
        .route("/o/{org}/finance/payouts/{id}/paid", post(release_paid))
        .route(
            "/o/{org}/finance/withdrawals/{id}/decide",
            post(withdrawal_decide),
        )
        .route(
            "/o/{org}/finance/withdrawals/{id}/settle",
            post(withdrawal_settle),
        )
        .route(
            "/o/{org}/finance/withdrawals/{id}/account",
            post(withdrawal_account),
        )
        .route(
            "/o/{org}/finance/transfers/{id}/account",
            post(transfer_account),
        )
        .route("/o/{org}/finance/accounts", get(accounts))
        .route("/o/{org}/finance/transfers", post(transfer_create))
        .route(
            "/o/{org}/finance/transfers/{id}/settle",
            post(transfer_settle),
        )
        .route(
            "/o/{org}/finance/payroll/{id}/release",
            post(payroll_release),
        )
        .route("/o/{org}/finance/payroll/{id}/return", post(payroll_return))
        .route("/o/{org}/finance/payroll/{id}", get(payroll_page))
        .route(
            "/o/{org}/finance/payroll/{id}/salaries",
            post(payroll_salaries),
        )
        .route("/o/{org}/finance/payroll/{id}/paid", post(payroll_paid))
        .route("/o/{org}/finance/profit/calculate", post(profit_calculate))
        .route("/o/{org}/finance/profit-scenarios", post(profit_save))
        .route("/o/{org}/finance/profit-scenarios/{id}", put(profit_update))
        .route("/o/{org}/finance/new/{module}", post(intake))
        // Seals and opens the account numbers money goes to.
        .layer(Extension(ext.sealer.clone()))
}

// ---- Shared ----

pub(crate) fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

pub(crate) fn one_error(field: &str, message: &str) -> ApiError {
    let mut e = FieldErrors::new();
    e.insert(field.into(), message.into());
    ApiError::invalid(e)
}

pub(crate) fn check(errors: FieldErrors) -> ApiResult<()> {
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(errors))
    }
}

/// Any member of the organization with this portal: their email.
pub(crate) async fn member(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    Ok(state.org(headers, org).await?.0.email)
}

/// A member who may change things: not one who only reads (`access.rs`).
pub(crate) async fn writer(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let email = member(state, headers, org).await?;
    crate::access::may_write(&state.records, org, &email).await?;
    Ok(email)
}

/// An owner or admin of the organization (or a platform admin): their email.
pub(crate) async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, access) = state.org(headers, org).await?;
    if !user.admin && access.role == "member" {
        return Err(ApiError::forbidden(
            "Only an owner or admin of the organization can do this.",
        ));
    }
    Ok(user.email)
}

/// Refuses a decision on the actor's own money unless nobody else in the organization could decide it.
pub(crate) async fn not_own(
    records: &Records,
    org: &str,
    email: &str,
    current: &RecordView,
    owner: &str,
    what: &str,
) -> ApiResult<()> {
    let owner = text(&current.values, owner).unwrap_or_default();
    tenancy::not_your_own(&records.db, org, email, &owner, what).await
}

pub(crate) async fn every(
    records: &Records,
    org: &str,
    module: &str,
) -> ApiResult<Vec<RecordView>> {
    records.all(org, module, &Map::new()).await
}

pub(crate) async fn one(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
) -> ApiResult<RecordView> {
    records
        .get(org, module, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("That record no longer exists."))
}

pub(crate) async fn save(
    records: &Records,
    org: &str,
    module: &str,
    current: &RecordView,
    set: Map<String, Value>,
    email: &str,
) -> ApiResult<RecordView> {
    let mut values = current.values.clone();
    values.extend(set);
    let values = rules::stamped(module, values, Some(&current.values));
    match records
        .update(
            org,
            module,
            &current.id,
            &values,
            current.version,
            &Actor::person(email),
        )
        .await?
    {
        Outcome::Done(v) => Ok(v),
        Outcome::Conflict(_) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "This record was changed a moment ago. Reload it and try again.",
        )),
        Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
    }
}

pub(crate) fn view(r: &RecordView) -> Value {
    serde_json::to_value(r).unwrap_or(Value::Null)
}

pub(crate) fn status_of(r: &RecordView) -> String {
    text(&r.values, "status").unwrap_or_default()
}

pub(crate) fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// A list kept as JSON text in a field of a record; empty when there is none.
pub(crate) fn jsons<T: serde::de::DeserializeOwned>(r: &RecordView, key: &str) -> Vec<T> {
    text(&r.values, key)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub(crate) fn opt_text(s: &str) -> Value {
    let s = s.trim();
    if s.is_empty() { Value::Null } else { json!(s) }
}

pub(crate) fn fresh_id() -> String {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{n:x}")
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Range {
    from: Option<String>,
    to: Option<String>,
    today: Option<String>,
}

impl Range {
    fn day(v: Option<&String>) -> Option<&str> {
        v.map(String::as_str).filter(|d| rules::is_day(d))
    }
    fn today(&self) -> String {
        Self::day(self.today.as_ref()).map_or_else(rules::today, str::to_owned)
    }
}

// ---- New requests ----

/// The state a new request of an intake module starts in: its status, and the fields only a decision fills.
pub fn intake_rules(module: &str) -> Option<(&'static str, &'static [&'static str])> {
    Some(match module {
        "payouts" => (
            "pending",
            &[
                "approvalType",
                "approvedAmount",
                "approvalReason",
                "fundingShortfall",
                "fundingNote",
                "reviewedBy",
                "reviewedAt",
                "paidAt",
                "payoutReference",
            ][..],
        ),
        "withdrawals" => (
            "pending",
            &[
                "approvedAmount",
                "decisionReason",
                "decidedBy",
                "decidedAt",
                "acknowledgedUnverified",
                "utr",
                "failureReason",
                "log",
            ][..],
        ),
        "failed-payments" => (
            "open",
            &["decisionNote", "decidedBy", "decidedAt", "refundReference"][..],
        ),
        "rentals" => (
            "booked",
            &[
                "damageClaim",
                "refundDue",
                "ownerAmount",
                "commissionAmount",
                "refundedAmount",
                "refundReference",
                "closedAt",
                "autoClosed",
                "log",
            ][..],
        ),
        _ => return None,
    })
}

/// A new request's values as sent, put in its starting state: decisions and their results are made only by the
/// review routes, and only an owner or admin may say a withdrawal's account is verified.
pub fn intake_values(
    module: &str,
    mut values: Map<String, Value>,
    manager: bool,
) -> Option<Map<String, Value>> {
    let (status, cleared) = intake_rules(module)?;
    for key in cleared {
        values.remove(*key);
    }
    values.insert("status".into(), json!(status));
    match module {
        "withdrawals" if !manager => {
            values.insert("accountVerified".into(), json!(false));
        }
        "rentals" => {
            values.insert("refundStatus".into(), json!("awaiting-return"));
        }
        _ => {}
    }
    Some(values)
}

/// A withdrawal's values with its account checked and written the one way it is kept.
fn with_account(mut values: Map<String, Value>) -> ApiResult<Map<String, Value>> {
    let word = |k: &str| text(&values, k).unwrap_or_default();
    let account = accounts::tidy(&Account {
        method: word("method"),
        holder: word("accountHolder"),
        number: word("accountNumber"),
        ifsc: word("ifsc"),
        upi: word("upiId"),
    });
    check(accounts::problems(&account))?;
    for (key, value) in [
        ("accountHolder", &account.holder),
        ("accountNumber", &account.number),
        ("ifsc", &account.ifsc),
        ("upiId", &account.upi),
    ] {
        values.insert(key.into(), opt_text(value));
    }
    Ok(values)
}

#[derive(Deserialize)]
struct NewBody {
    values: Map<String, Value>,
}

/// `POST /o/:org/finance/new/:module` (payouts, withdrawals, failed-payments, rentals): a new request, in its
/// starting state. These modules take no generic writes (`"writes": "extension"`), so a status or a decision cannot
/// be set by hand.
async fn intake(
    State(state): State<AppState>,
    Extension(sealer): Extension<Sealer>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Json(body): Json<NewBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (user, access) = state.org(&headers, &org).await?;
    crate::access::may_write(&state.records, &org, &user.email).await?;
    let manager = user.admin || access.role != "member";
    let values = intake_values(&module, body.values, manager)
        .ok_or_else(|| ApiError::not_found("New requests are not taken for this module."))?;
    let values = match module.as_str() {
        "withdrawals" => with_account(values)?,
        "rentals" => {
            let who = (user.email.as_str(), manager);
            let values = crate::rentals::book(&state.records, &org, who, values).await?;
            let saved = crate::rental_desk::take(&state.records, &org, &user.email, values).await?;
            return Ok((StatusCode::CREATED, Json(view(&saved))));
        }
        "payouts" => {
            if let Some((key, why)) =
                rules::split_problem(&values, number(&values, "amountRequested"))
            {
                return Err(one_error(key, why));
            }
            values
        }
        _ => values,
    };
    let actor = Actor::person(&user.email);
    let saved = bank::create(&state.records, &sealer, &org, &module, values, &actor).await?;
    Ok((StatusCode::CREATED, Json(view(&saved))))
}

// ---- Settings ----

const DEFAULT_COMMISSION: &str = "partnerCommissionDefault";

async fn settings_record(records: &Records, org: &str) -> ApiResult<Option<RecordView>> {
    Ok(every(records, org, "settings").await?.into_iter().next())
}

pub(crate) async fn settings_of(records: &Records, org: &str) -> ApiResult<Map<String, Value>> {
    let saved = settings_record(records, org).await?;
    Ok(effective(records, org, saved.as_ref().map(|r| &r.values)))
}

/// Saved settings over the defaults. A tax that was never named has the name it goes by in the organization's country,
/// as far as its currency says.
fn effective(
    records: &Records,
    org: &str,
    saved: Option<&Map<String, Value>>,
) -> Map<String, Value> {
    let mut s = rules::effective_settings(saved);
    if text(&s, "taxName").is_none() {
        let name = if records.currency(org) == "INR" {
            "GST"
        } else {
            "Tax"
        };
        s.insert("taxName".into(), json!(name));
    }
    s
}

/// The settings as the page shows them, with the switch that is kept beside the record.
async fn shown(
    records: &Records,
    org: &str,
    saved: Option<&Map<String, Value>>,
) -> ApiResult<Map<String, Value>> {
    let mut s = effective(records, org, saved);
    let on = crate::releases::default_commission(records, org).await?;
    s.insert(DEFAULT_COMMISSION.into(), json!(on));
    Ok(s)
}

async fn get_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let saved = settings_record(&state.records, &org).await?;
    Ok(Json(json!({
        "settings": shown(&state.records, &org, saved.as_ref().map(|r| &r.values)).await?,
        "id": saved.as_ref().map(|r| r.id.clone()),
    })))
}

async fn put_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(mut input): Json<Map<String, Value>>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    let switch = input.remove(DEFAULT_COMMISSION);
    let mut errors = rules::check_settings(&input);
    if switch.as_ref().is_some_and(|v| !v.is_boolean()) {
        errors.insert(DEFAULT_COMMISSION.into(), "Choose yes or no.".into());
    }
    let records = &state.records;
    let before = settings_record(records, &org).await?;
    if ["taxName", "gstRegistered", "gstin"]
        .iter()
        .any(|k| input.contains_key(*k))
    {
        for (key, upper) in [("gstin", true), ("taxName", false)] {
            if let Some(v) = input.get(key).and_then(Value::as_str) {
                let v = if upper {
                    v.to_uppercase()
                } else {
                    v.to_owned()
                };
                input.insert(key.into(), opt_text(&v));
            }
        }
        let mut next = effective(records, &org, before.as_ref().map(|r| &r.values));
        next.extend(input.clone());
        errors.extend(tax::check(&next, &records.currency(&org)));
    }
    check(errors)?;
    if let Some(on) = switch.as_ref().and_then(Value::as_bool) {
        crate::releases::set_default_commission(records, &org, &email, on).await?;
    }
    let saved = match before {
        Some(current) => save(&state.records, &org, "settings", &current, input, &email).await?,
        None => {
            let mut values = rules::setting_defaults();
            values.extend(input);
            state
                .records
                .create(&org, "settings", &values, None, &Actor::person(&email))
                .await?
        }
    };
    Ok(Json(
        json!({ "settings": shown(records, &org, Some(&saved.values)).await?, "id": saved.id }),
    ))
}

// ---- Startup dashboard ----

pub(crate) fn day_of(v: &Map<String, Value>, key: &str) -> Option<String> {
    text(v, key)
        .and_then(|s| s.get(..10).map(str::to_owned))
        .filter(|d| rules::is_day(d))
}

/// Everything the business spent, by day (`books::costs`).
pub(crate) async fn spends(records: &Records, org: &str) -> ApiResult<Vec<Spend>> {
    Ok(crate::books::costs(records, org)
        .await?
        .into_iter()
        .map(|c| Spend {
            day: c.day,
            amount: major(c.amount),
        })
        .collect())
}

async fn startup_dashboard(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Range>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let today = q.today();
    let to = Range::day(q.to.as_ref()).map_or_else(|| today.clone(), str::to_owned);
    let from =
        Range::day(q.from.as_ref()).map_or_else(|| format!("{}-01", &to[..7]), str::to_owned);
    if from > to {
        return Err(one_error("from", "The start is after the end."));
    }
    let records = &state.records;
    let pays: Vec<Pay> = every(records, &org, "payments")
        .await?
        .iter()
        .map(|r| Pay {
            day: day_of(&r.values, "paidAt")
                .unwrap_or_else(|| r.created_at.get(..10).unwrap_or_default().to_owned()),
            status: status_of(r),
            total: number(&r.values, "total") - number(&r.values, "refundedAmount"),
            fee: number(&r.values, "fee"),
            customer: text(&r.values, "customerEmail").or_else(|| text(&r.values, "customer")),
        })
        .collect();
    let spends = spends(records, &org).await?;
    let settings = settings_record(records, &org).await?;
    let s = rules::effective_settings(settings.as_ref().map(|r| &r.values));
    let k = Constants {
        cash_in_bank: number(&s, "cashInBank"),
        fixed_monthly: number(&s, "fixedExpensesMonthly"),
    };
    let metrics = startup::compute(&pays, &spends, &from, &to, &today, k);
    let (own, told) = crate::metrics::in_period(records, &org, &from, &to).await?;
    Ok(Json(startup::answer(
        &from,
        &to,
        &metrics,
        k,
        number(&s, "adSpend"),
        &own,
        &told,
    )))
}

// ---- Ledger ----

async fn expense_options(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let saved: Vec<(String, Map<String, Value>)> = every(&state.records, &org, "expense-options")
        .await?
        .into_iter()
        .map(|r| (r.id, r.values))
        .collect();
    let options = dashboard::merged_options(&saved);
    crate::ledger::with_usage(&state.records, &org, options)
        .await
        .map(Json)
}

async fn ledger_dashboard(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<LedgerQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    ledger_figures(&state.records, &org, &q).await.map(Json)
}

/// The expense dashboard for the expenses a query chooses.
pub(crate) async fn ledger_figures(
    records: &Records,
    org: &str,
    q: &LedgerQuery,
) -> ApiResult<Value> {
    let entries = crate::ledger::entries(records, org, q).await?;
    let day = |d: &String| rules::is_day(d).then(|| d.clone());
    let (from, to) = (day(&q.from), day(&q.to));
    let today = day(&q.today).unwrap_or_else(rules::today);
    let (from, to) = (from.as_deref(), to.as_deref());
    Ok(json!({
        "summary": dashboard::summary(&entries, from, to),
        "dashboard": dashboard::dashboard(&entries, from, to, &today),
    }))
}

async fn ledger_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<LedgerQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    crate::ledger::page(&state.records, &org, &q)
        .await
        .map(Json)
}

async fn ledger_records(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<crate::told::RecordQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    crate::told::offered(&state.records, &org, &q)
        .await
        .map(Json)
}

async fn ledger_names(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    crate::ledger::names(&state.records, &org).await.map(Json)
}

#[derive(Deserialize)]
struct Version {
    version: i64,
}

async fn ledger_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<Version>,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    crate::access::may_write(&state.records, &org, &user.email).await?;
    let manager = user.admin || access.role != "member";
    let records = &state.records;
    crate::ledger::delete(records, &org, &user.email, manager, &id, q.version)
        .await
        .map(Json)
}

async fn ledger_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<LedgerInput>,
) -> ApiResult<Json<Value>> {
    let email = writer(&state, &headers, &org).await?;
    do_ledger_create(&state.records, &org, &email, &input)
        .await
        .map(Json)
}

pub(crate) async fn do_ledger_create(
    records: &Records,
    org: &str,
    email: &str,
    input: &LedgerInput,
) -> ApiResult<Value> {
    let mut values = rules::check_ledger(input, &[]).map_err(ApiError::invalid)?;
    crate::told::link(records, org, &mut values, &input.related_record, None).await?;
    crate::bills::ready(records, org, &mut values, None).await?;
    let saved = records
        .create(org, "ledger", &values, None, &Actor::person(email))
        .await?;
    Ok(json!({ "record": view(&saved) }))
}

#[derive(Deserialize)]
struct Versioned<T> {
    version: i64,
    #[serde(flatten)]
    input: T,
}

async fn ledger_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Versioned<LedgerInput>>,
) -> ApiResult<Json<Value>> {
    let email = writer(&state, &headers, &org).await?;
    let current = one(&state.records, &org, "ledger", &id).await?;
    if current.version != body.version {
        return Err(ApiError::conflict(view(&current)));
    }
    let mut values = rules::check_ledger(&body.input, &rules::refunds_of(&current.values))
        .map_err(ApiError::invalid)?;
    // A form that does not send the attachment keeps the one on file.
    if values.get("attachment").is_none_or(Value::is_null) {
        values.remove("attachment");
    }
    let was = text(&current.values, "relatedRecord");
    let record = &body.input.related_record;
    crate::told::link(&state.records, &org, &mut values, record, was.as_deref()).await?;
    crate::bills::ready(&state.records, &org, &mut values, Some(&current)).await?;
    let saved = save(&state.records, &org, "ledger", &current, values, &email).await?;
    Ok(Json(json!({ "record": view(&saved) })))
}

fn ledger_rejected(r: &RecordView) -> bool {
    text(&r.values, "compensationStatus").as_deref() == Some("rejected")
}

/// The figures of an expense with these refunds. Nothing of a supplier's bill is paid back to a person.
fn with_refunds(r: &RecordView, refunds: &[LedgerRefund]) -> Map<String, Value> {
    let v = &r.values;
    let paid_back = number(v, "compensatedAmount");
    let mut set = rules::ledger_money(number(v, "amount"), paid_back, ledger_rejected(r), refunds);
    if text(v, "dueDate").is_some() {
        set.insert("pendingCompensation".into(), json!(0.0));
    }
    set
}

async fn ledger_refund(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<RefundInput>,
) -> ApiResult<Json<Value>> {
    let email = writer(&state, &headers, &org).await?;
    let current = one(&state.records, &org, "ledger", &id).await?;
    let amount = number(&current.values, "amount");
    let mut refunds = rules::refunds_of(&current.values);
    check(rules::check_ledger_refund(&input, amount, &refunds))?;
    refunds.push(LedgerRefund {
        id: fresh_id(),
        date: input.date.trim().into(),
        amount: round2(input.amount),
        note: input.note.trim().into(),
        at: rules::now_rfc3339(),
    });
    let set = with_refunds(&current, &refunds);
    let saved = save(&state.records, &org, "ledger", &current, set, &email).await?;
    Ok(Json(json!({ "record": view(&saved) })))
}

async fn ledger_refund_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, refund)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let email = writer(&state, &headers, &org).await?;
    let current = one(&state.records, &org, "ledger", &id).await?;
    let mut refunds = rules::refunds_of(&current.values);
    let before = refunds.len();
    refunds.retain(|r| r.id != refund);
    if refunds.len() == before {
        return Err(ApiError::not_found("That refund is not on this expense."));
    }
    let set = with_refunds(&current, &refunds);
    let saved = save(&state.records, &org, "ledger", &current, set, &email).await?;
    Ok(Json(json!({ "record": view(&saved) })))
}

// ---- Employee expense claims ----

#[derive(Debug, Clone, JsonSchema, Deserialize, Default)]
#[serde(default)]
pub(crate) struct Decision {
    pub decision: String,
    pub note: String,
}

async fn expense_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(d): Json<ClaimReview>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_expense_review(&state.records, &org, &email, &id, &d)
        .await
        .map(Json)
}

/// What Finance decided about a claim.
#[derive(Debug, Clone, JsonSchema, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ClaimReview {
    /// approved or rejected.
    pub decision: String,
    /// Needed for a rejection and for less than was claimed; the employee reads it.
    pub note: String,
    /// What is paid back, when that is less than was claimed.
    pub approved_amount: Option<f64>,
}

/// What a claim costs the company: what was approved, or what was claimed when nobody said less.
pub(crate) fn claim_cost(v: &Map<String, Value>) -> f64 {
    if v.get("approvedAmount").is_some_and(Value::is_number) {
        number(v, "approvedAmount")
    } else {
        number(v, "amount")
    }
}

pub(crate) async fn do_expense_review(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
    d: &ClaimReview,
) -> ApiResult<Value> {
    let current = one(records, org, "expenses", id).await?;
    if status_of(&current) != "submitted" {
        return Err(refuse("Only a submitted claim can be reviewed."));
    }
    let what = "decide your own expense claim";
    not_own(records, org, email, &current, "submittedBy", what).await?;
    if !matches!(d.decision.as_str(), "approved" | "rejected") {
        return Err(one_error("decision", "Choose approve or reject."));
    }
    if d.decision == "rejected" {
        check(rules::required_note(
            &d.note,
            1000,
            "Say why: the employee reads this.",
        ))?;
    } else if d.note.trim().chars().count() > 1000 {
        return Err(one_error("note", "At most 1000 characters."));
    }
    let approved = d.decision == "approved";
    let claimed = minor(number(&current.values, "amount"));
    let cleared = d.approved_amount.map_or(claimed, minor);
    let part = approved && cleared != claimed;
    if approved && (cleared <= 0 || cleared > claimed) {
        let most = format!("Enter an amount up to {:.2}.", major(claimed));
        return Err(one_error("approvedAmount", &most));
    }
    if part && d.note.trim().is_empty() {
        let why = "Say why it is less: the employee reads this.";
        return Err(one_error("note", why));
    }
    // The claim in the Employee portal has one amount and this note, so the note says both.
    let note = if part {
        let cash = |m: i64| portal_engine::money::money(major(m), &records.currency(org));
        let said = d.note.trim();
        format!("Approved {} of {}. {said}", cash(cleared), cash(claimed))
    } else {
        d.note.trim().to_owned()
    };
    let set = obj(json!({
        "status": d.decision, "reviewNote": opt_text(&note), "reviewedBy": email, "reviewedAt": rules::now_rfc3339(),
        "approvedAmount": approved.then(|| major(cleared)),
    }));
    let saved = save(records, org, "expenses", &current, set, email).await?;
    Ok(json!({ "record": view(&saved) }))
}

#[derive(Debug, Clone, JsonSchema, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Paid {
    pub paid_on: String,
    pub reference: String,
}

async fn expense_paid(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(p): Json<Paid>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_expense_paid(&state.records, &org, &email, &id, &p)
        .await
        .map(Json)
}

pub(crate) async fn do_expense_paid(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
    p: &Paid,
) -> ApiResult<Value> {
    let current = one(records, org, "expenses", id).await?;
    if status_of(&current) != "approved" {
        return Err(refuse("Only an approved claim can be paid."));
    }
    let what = "pay your own expense claim";
    not_own(records, org, email, &current, "submittedBy", what).await?;
    if !rules::is_day(p.paid_on.trim()) {
        return Err(one_error("paidOn", "Pick the day it was paid."));
    }
    let set = obj(
        json!({ "status": "paid", "paidOn": p.paid_on.trim(), "paymentReference": opt_text(&p.reference) }),
    );
    let saved = save(records, org, "expenses", &current, set, email).await?;
    Ok(json!({ "record": view(&saved) }))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Month {
    today: Option<String>,
}

/// How many claims wait, are to be paid, were paid this month and were turned down, with their amounts.
async fn expense_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Month>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let today = Range::day(q.today.as_ref()).map_or_else(rules::today, str::to_owned);
    claims_summary(&state.records, &org, &today).await.map(Json)
}

pub(crate) async fn claims_summary(records: &Records, org: &str, today: &str) -> ApiResult<Value> {
    let claims = every(records, org, "expenses").await?;
    let month = &today[..7];
    let sum = |pick: &dyn Fn(&RecordView) -> bool| {
        let some: Vec<i64> = claims
            .iter()
            .filter(|r| pick(r))
            .map(|r| crate::billing::minor(claim_cost(&r.values)))
            .collect();
        json!({ "count": some.len(), "total": crate::billing::major(some.iter().sum()) })
    };
    let is = |r: &RecordView, s: &str| status_of(r) == s;
    Ok(json!({
        "submitted": sum(&|r| is(r, "submitted")),
        "approved": sum(&|r| is(r, "approved")),
        "paidThisMonth": sum(&|r| is(r, "paid") && day_of(&r.values, "paidOn").is_some_and(|d| d.starts_with(month))),
        "rejected": sum(&|r| is(r, "rejected")),
    }))
}

// ---- What to pay when ----

async fn due_payments(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Month>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let today = Range::day(q.today.as_ref()).map_or_else(rules::today, str::to_owned);
    due_of(&state.records, &org, &today).await.map(Json)
}

/// Approved releases and withdrawals nobody paid yet, by the day they are to be paid.
pub(crate) async fn due_of(records: &Records, org: &str, today: &str) -> ApiResult<Value> {
    let mut rows = Vec::new();
    for (module, open) in [
        ("payouts", &["approved"][..]),
        ("withdrawals", &["approved", "partially-approved"][..]),
    ] {
        for r in every(records, org, module).await? {
            if !open.contains(&status_of(&r).as_str()) {
                continue;
            }
            let v = &r.values;
            // Approved before payees had a day: due since.
            let day = day_of(v, "dueOn")
                .or_else(|| day_of(v, "reviewedAt"))
                .or_else(|| day_of(v, "decidedAt"))
                .unwrap_or_else(|| today.to_owned());
            let kind = text(v, "kind").or_else(|| text(v, "payeeType"));
            rows.push(json!({
                "module": module, "id": r.id, "payee": v.get("payee"), "kind": kind,
                "amount": v.get("approvedAmount").filter(|a| !a.is_null()).or_else(|| v.get("amountRequested")),
                "dueOn": day, "late": day.as_str() < today, "due": day.as_str() <= today,
            }));
        }
    }
    rows.sort_by(|a, b| a["dueOn"].as_str().cmp(&b["dueOn"].as_str()));
    let total = |pick: &dyn Fn(&Value) -> bool| {
        let some: Vec<i64> = rows
            .iter()
            .filter(|r| pick(r))
            .map(|r| crate::billing::minor(r["amount"].as_f64().unwrap_or(0.0)))
            .collect();
        json!({ "count": some.len(), "total": crate::billing::major(some.iter().sum()) })
    };
    Ok(json!({
        "today": total(&|r| r["due"] == true), "later": total(&|r| r["due"] == false), "rows": rows,
    }))
}

// ---- Payments and refunds ----

#[derive(Deserialize, Default)]
#[serde(default)]
struct RoundQuery {
    from: Option<String>,
    to: Option<String>,
    status: String,
    method: String,
    q: String,
}

async fn round_offs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<RoundQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let (from, to) = (Range::day(q.from.as_ref()), Range::day(q.to.as_ref()));
    let words = q.q.trim().to_lowercase();
    let mut rows = Vec::new();
    let mut total = 0_i64;
    for r in every(&state.records, &org, "payments").await? {
        if !matches!(
            status_of(&r).as_str(),
            "success" | "partially-refunded" | "refunded"
        ) {
            continue;
        }
        let method = text(&r.values, "method").unwrap_or_default();
        if (!q.status.is_empty() && status_of(&r) != q.status)
            || (!q.method.is_empty() && method != q.method)
            || !(words.is_empty()
                || ["reference", "customer", "customerEmail"]
                    .iter()
                    .any(|k| text(&r.values, k).is_some_and(|t| t.to_lowercase().contains(&words))))
        {
            continue;
        }
        let day = day_of(&r.values, "paidAt")
            .unwrap_or_else(|| r.created_at.get(..10).unwrap_or_default().to_owned());
        if from.is_some_and(|f| day.as_str() < f) || to.is_some_and(|t| day.as_str() > t) {
            continue;
        }
        // A payment that did not store its round-off gets it from its parts: the bill rounded up to the rupee.
        let round_off = match r.values.get("roundOff").and_then(Value::as_f64) {
            Some(stored) => money::round_off_of(Some(stored)),
            None if r.values.get("subtotal").is_some_and(Value::is_number) => {
                money::round_up_bill(
                    number(&r.values, "subtotal")
                        + number(&r.values, "fee")
                        + number(&r.values, "tax"),
                )
                .round_off
            }
            None => 0.0,
        };
        if round_off <= 0.0 {
            continue;
        }
        total += crate::billing::minor(round_off);
        rows.push(json!({
            "id": r.id, "day": day, "reference": r.values.get("reference"), "customer": r.values.get("customer"),
            "total": number(&r.values, "total"), "roundOff": round_off, "status": status_of(&r), "method": method,
        }));
    }
    rows.sort_by(|a, b| b["day"].as_str().cmp(&a["day"].as_str()));
    Ok(Json(
        json!({ "count": rows.len(), "total": crate::billing::major(total), "rows": rows }),
    ))
}

async fn failed_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(d): Json<Decision>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_failed_review(&state.records, &org, &email, &id, &d)
        .await
        .map(Json)
}

pub(crate) async fn do_failed_review(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
    d: &Decision,
) -> ApiResult<Value> {
    let current = one(records, org, "failed-payments", id).await?;
    if status_of(&current) != "open" {
        return Err(refuse("This case is already decided."));
    }
    let refundable = text(&current.values, "mode").as_deref() != Some("not-refundable");
    check(rules::check_failed_review(&d.decision, &d.note, refundable))?;
    let status = match (d.decision.as_str(), refundable) {
        ("approved", true) => "approved",
        ("approved", false) => "closed",
        _ => "rejected",
    };
    let set = obj(
        json!({ "status": status, "decisionNote": opt_text(&d.note), "decidedBy": email, "decidedAt": rules::now_rfc3339() }),
    );
    let mut saved = save(records, org, "failed-payments", &current, set, email).await?;
    if status == "approved" {
        // The money goes back like any other refund: asked now, finished on the Refunds page or on the case.
        let refund = case_refund(records, org, email, &saved).await?;
        let set = obj(json!({ "refundReference": text(&refund.values, "reference") }));
        saved = save(records, org, "failed-payments", &saved, set, email).await?;
    }
    crate::payments::tell_decided(records, org, email, &saved).await;
    Ok(json!({ "record": view(&saved) }))
}

/// The refund of an approved case; asking again answers the same one.
async fn case_refund(
    records: &Records,
    org: &str,
    email: &str,
    case: &RecordView,
) -> ApiResult<RecordView> {
    let source = format!("{}{}", crate::payments::CASE, case.id);
    if let Some(done) = records.find_by_source(org, "refunds", &source).await? {
        return Ok(done);
    }
    let v = &case.values;
    let payment = match text(v, "payment") {
        Some(id) => records.get(org, "payments", &id).await?,
        None => None,
    };
    let at = rules::now_rfc3339();
    let values = obj(json!({
        "reference": format!("FP-{}", fresh_id()),
        "payment": v.get("payment"),
        "paymentReference": payment.and_then(|p| text(&p.values, "reference")),
        "customer": v.get("customer"),
        "customerEmail": v.get("customerEmail"),
        "kind": "failed-payment",
        "amount": number(v, "amount"),
        "mode": "to-source",
        "status": "requested",
        "attempts": 0,
        "reason": text(v, "decisionNote").unwrap_or_else(|| "A failed payment whose money was taken".into()),
        "initiatedBy": email,
        "log": json!([{ "at": at, "by": email, "action": "asked", "note": null }]).to_string(),
    }));
    records
        .create(
            org,
            "refunds",
            &rules::stamped("refunds", values, None),
            Some(source),
            &Actor::person(email),
        )
        .await
}

#[derive(Debug, Clone, JsonSchema, Deserialize, Default)]
#[serde(default)]
pub(crate) struct Settle {
    pub reference: String,
    pub note: String,
    pub outcome: String,
}

async fn failed_refund(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<Settle>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_failed_refund(&state.records, &org, &email, &id, &s)
        .await
        .map(Json)
}

pub(crate) async fn do_failed_refund(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
    s: &Settle,
) -> ApiResult<Value> {
    let current = one(records, org, "failed-payments", id).await?;
    if status_of(&current) != "approved" {
        return Err(refuse("Approve the case before refunding it."));
    }
    check(rules::check_refund_note(&s.note))?;
    let refund = case_refund(records, org, email, &current).await?;
    let step = crate::payments::RefundStep {
        outcome: "refunded".into(),
        reference: s.reference.trim().into(),
        note: s.note.trim().into(),
    };
    // Finishing the refund finishes its case.
    let refund = crate::payments::refund_step(records, org, email, &refund.id, &step).await?;
    let saved = one(records, org, "failed-payments", id).await?;
    Ok(json!({ "record": view(&saved), "refund": view(&refund) }))
}

// ---- Payment releases ----

async fn release_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(r): Json<ReleaseReview>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_release_review(&state.records, &org, &email, &id, &r)
        .await
        .map(Json)
}

pub(crate) async fn do_release_review(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
    r: &ReleaseReview,
) -> ApiResult<Value> {
    let current = one(records, org, "payouts", id).await?;
    if status_of(&current) != "pending" {
        return Err(refuse("This release is already reviewed."));
    }
    let what = "approve a release to yourself";
    not_own(records, org, email, &current, "payeeEmail", what).await?;
    let requested = number(&current.values, "amountRequested");
    let approved = if r.status == "approved" && r.approval_type == "partial" {
        r.approved_amount.unwrap_or(0.0)
    } else {
        requested
    };
    let collected = current.values.get("collected").and_then(Value::as_f64);
    let shortfall = collected.map_or(0.0, |c| round2((approved - c).max(0.0)));
    let mut set = rules::check_release(r, requested, shortfall).map_err(ApiError::invalid)?;
    set.insert(
        "fundingShortfall".into(),
        if r.status == "approved" && shortfall > 0.0 {
            json!(shortfall)
        } else {
            Value::Null
        },
    );
    set.insert("reviewedBy".into(), json!(email));
    set.insert("reviewedAt".into(), json!(rules::now_rfc3339()));
    set.insert(
        "log".into(),
        log_line(&current, email, &r.status, &r.approval_reason),
    );
    let settings = settings_of(records, org).await?;
    let has_address = text(&current.values, "payeeEmail").is_some();
    if r.status == "approved" && has_address && wallets::by_default(&settings) {
        set.insert("status".into(), json!(wallets::IN_WALLET));
    } else if r.status == "approved" {
        let due = payees::due_day(records, org, &settings, &current.values).await?;
        set.insert("dueOn".into(), json!(due));
    }
    let saved = save(records, org, "payouts", &current, set, email).await?;
    crate::notices::payee(records, org, email, "payouts", &saved).await;
    Ok(json!({ "record": view(&saved) }))
}

async fn release_paid(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<Settle>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_release_paid(&state.records, &org, &email, &id, &s)
        .await
        .map(Json)
}

pub(crate) async fn do_release_paid(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
    s: &Settle,
) -> ApiResult<Value> {
    let current = one(records, org, "payouts", id).await?;
    crate::gateway::free(records, org, email, "payouts", id).await?;
    let retry = s.outcome == "retry";
    let (may, why) = match s.outcome.as_str() {
        "retry" => (&["failed"][..], "Only a failed release can be paid again."),
        "wallet" => (
            &["approved", "failed"][..],
            "Only an approved release can go to the wallet.",
        ),
        _ => (
            &["approved", "processing"][..],
            "Only an approved release can be paid.",
        ),
    };
    if !may.contains(&status_of(&current).as_str()) {
        return Err(refuse(why));
    }
    let what = "pay a release to yourself";
    not_own(records, org, email, &current, "payeeEmail", what).await?;
    let tries = number(&current.values, "attempts");
    if retry {
        let set = obj(json!({
            "status": "approved", "attempts": tries.max(1.0) + 1.0, "dueOn": rules::today(),
            "log": log_line(&current, email, "to pay again", &s.note),
        }));
        let saved = save(records, org, "payouts", &current, set, email).await?;
        return Ok(json!({ "record": view(&saved) }));
    }
    if s.outcome == "wallet" {
        if text(&current.values, "payeeEmail").is_none() {
            return Err(refuse(
                "This payee has no email address, so nobody could ask for the money in the wallet.",
            ));
        }
        let set = obj(json!({
            "status": wallets::IN_WALLET, "dueOn": null, "log": log_line(&current, email, "into the wallet", &s.note),
        }));
        let saved = save(records, org, "payouts", &current, set, email).await?;
        crate::notices::payee(records, org, email, "payouts", &saved).await;
        return Ok(json!({ "record": view(&saved) }));
    }
    let failed = s.outcome == "failed";
    if !failed && s.reference.trim().is_empty() {
        return Err(one_error("reference", "Enter the bank reference."));
    }
    let set = if failed {
        obj(json!({
            "status": "failed", "notes": opt_text(&s.note), "attempts": tries.max(1.0),
            "log": log_line(&current, email, "failed", &s.note),
        }))
    } else {
        obj(json!({
            "status": "paid", "payoutReference": s.reference.trim(), "paidAt": rules::now_rfc3339(),
            "attempts": tries.max(1.0), "log": log_line(&current, email, "paid", s.reference.trim()),
        }))
    };
    let saved = save(records, org, "payouts", &current, set, email).await?;
    crate::notices::payee(records, org, email, "payouts", &saved).await;
    Ok(json!({ "record": view(&saved) }))
}

// ---- Withdrawals ----

/// One line in a withdrawal's log (`log`, JSON array).
pub(crate) fn log_line(current: &RecordView, by: &str, action: &str, note: &str) -> Value {
    let mut log: Vec<Value> = text(&current.values, "log")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    log.push(
        json!({ "at": rules::now_rfc3339(), "by": by, "action": action, "note": opt_text(note) }),
    );
    json!(serde_json::to_string(&log).unwrap_or_default())
}

async fn withdrawal_decide(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(d): Json<WithdrawalDecision>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_withdrawal_decide(&state.records, &org, &email, &id, &d)
        .await
        .map(Json)
}

pub(crate) async fn do_withdrawal_decide(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
    d: &WithdrawalDecision,
) -> ApiResult<Value> {
    let current = one(records, org, "withdrawals", id).await?;
    // One the bank sent back may still be rejected: then the payee asks anew, like to another account.
    let sent_back = status_of(&current) == "failed" && d.decision == "reject";
    if status_of(&current) != "pending" && !sent_back {
        return Err(refuse("This withdrawal is already decided."));
    }
    crate::gateway::free(records, org, email, "withdrawals", id).await?;
    let what = "decide your own withdrawal";
    not_own(records, org, email, &current, "payeeEmail", what).await?;
    let requested = number(&current.values, "amountRequested");
    let verified = flag(&current.values, "accountVerified") == Some(true);
    let mut set = rules::check_withdrawal(d, requested, verified).map_err(ApiError::invalid)?;
    let approved = set.get("approvedAmount").and_then(Value::as_f64);
    let payee_type = text(&current.values, "payeeType").unwrap_or_default();
    let settings = settings_of(records, org).await?;
    let minimum = rules::minimum_for(&settings, &payee_type);
    if approved.is_some_and(|a| a < minimum) {
        return Err(one_error(
            "approvedAmount",
            &format!(
                "The minimum withdrawal for a {payee_type} is {}.",
                portal_engine::money::money(minimum, &records.currency(org))
            ),
        ));
    }
    let status = set
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    set.insert("decidedBy".into(), json!(email));
    set.insert("decidedAt".into(), json!(rules::now_rfc3339()));
    set.insert("log".into(), log_line(&current, email, &status, &d.reason));
    if status != "rejected" {
        let due = payees::due_day(records, org, &settings, &current.values).await?;
        set.insert("dueOn".into(), json!(due));
    }
    let saved = save(records, org, "withdrawals", &current, set, email).await?;
    crate::notices::payee(records, org, email, "withdrawals", &saved).await;
    Ok(json!({ "record": view(&saved) }))
}

/// Records what the bank did with an approved withdrawal: paid (with its reference) or failed (with why).
async fn withdrawal_settle(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<Settle>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_withdrawal_settle(&state.records, &org, &email, &id, &s)
        .await
        .map(Json)
}

pub(crate) async fn do_withdrawal_settle(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
    s: &Settle,
) -> ApiResult<Value> {
    let current = one(records, org, "withdrawals", id).await?;
    crate::gateway::free(records, org, email, "withdrawals", id).await?;
    let status = status_of(&current);
    // A failed one may be sent again.
    let again = status == "failed" && s.outcome == "processing";
    if !again
        && !matches!(
            status.as_str(),
            "approved" | "partially-approved" | "processing"
        )
    {
        return Err(refuse("Only an approved withdrawal can be settled."));
    }
    let tries = number(&current.values, "attempts");
    let what = "pay your own withdrawal";
    not_own(records, org, email, &current, "payeeEmail", what).await?;
    let set = match s.outcome.as_str() {
        "paid" if s.reference.trim().is_empty() => {
            return Err(one_error("reference", "Enter the bank reference."));
        }
        "paid" => obj(json!({
            "status": "paid", "utr": s.reference.trim(), "paidAt": rules::now_rfc3339(), "attempts": tries.max(1.0),
            "failureReason": null, "log": log_line(&current, email, "paid", s.reference.trim()),
        })),
        "failed" => {
            check(rules::required_note(
                &s.note,
                500,
                "Say why the payout failed.",
            ))?;
            obj(json!({
                "status": "failed", "failureReason": s.note.trim(), "attempts": tries.max(1.0),
                "log": log_line(&current, email, "failed", &s.note),
            }))
        }
        "processing" => obj(json!({
            "status": "processing", "attempts": if again { tries + 1.0 } else { tries.max(1.0) }, "failureReason": null,
            "log": log_line(&current, email, if again { "sent again" } else { "processing" }, ""),
        })),
        _ => return Err(one_error("outcome", "Choose paid, failed or processing.")),
    };
    let saved = save(records, org, "withdrawals", &current, set, email).await?;
    crate::notices::payee(records, org, email, "withdrawals", &saved).await;
    Ok(json!({ "record": view(&saved) }))
}

pub(crate) fn account_of(r: &RecordView) -> Account {
    let v = &r.values;
    Account {
        method: text(v, "method").unwrap_or_default(),
        holder: text(v, "accountHolder").unwrap_or_default(),
        number: text(v, "accountNumber").unwrap_or_default(),
        ifsc: text(v, "ifsc").unwrap_or_default(),
        upi: text(v, "upiId").unwrap_or_default(),
    }
}

/// Shows an owner or admin the full account number of a withdrawal or transfer, and writes down that they saw it.
async fn show_account(
    state: &AppState,
    sealer: &Sealer,
    headers: &HeaderMap,
    org: &str,
    module: &str,
    id: &str,
) -> ApiResult<Json<Value>> {
    let email = manager(state, headers, org).await?;
    one(&state.records, org, module, id).await?;
    let db = &state.records.db;
    let number = vault::number(db, sealer, org, module, id)
        .await?
        .ok_or_else(|| ApiError::not_found("No bank account number is on file."))?;
    vault::revealed(db, org, module, id, &email).await?;
    Ok(Json(json!({ "accountNumber": number })))
}

async fn withdrawal_account(
    State(state): State<AppState>,
    Extension(sealer): Extension<Sealer>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    show_account(&state, &sealer, &headers, &org, "withdrawals", &id).await
}

async fn transfer_account(
    State(state): State<AppState>,
    Extension(sealer): Extension<Sealer>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    show_account(&state, &sealer, &headers, &org, "transfers", &id).await
}

/// Verified payout accounts (from withdrawals whose account is verified), one per payee and account. Their numbers
/// are masked; [`with_number`] opens one.
async fn verified_accounts(records: &Records, org: &str) -> ApiResult<Vec<(RecordView, Account)>> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for r in every(records, org, "withdrawals").await?.into_iter().rev() {
        if flag(&r.values, "accountVerified") != Some(true) {
            continue;
        }
        let a = account_of(&r);
        let key = (
            text(&r.values, "payee").unwrap_or_default(),
            a.number.clone(),
            a.ifsc.clone(),
            a.upi.clone(),
        );
        if (a.number.is_empty() && a.upi.is_empty()) || !seen.insert(key) {
            continue;
        }
        out.push((r, a));
    }
    Ok(out)
}

/// A verified account with its full number, to pay into.
async fn with_number(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    (from, mut account): (RecordView, Account),
) -> ApiResult<Account> {
    if account.method != "upi" {
        account.number = vault::number(&records.db, sealer, org, "withdrawals", &from.id)
            .await?
            .ok_or_else(|| {
                one_error(
                    "accountId",
                    "The full number of that account is not on file. Type the account in instead.",
                )
            })?;
    }
    Ok(account)
}

async fn accounts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    accounts_of(&state.records, &org).await.map(Json)
}

pub(crate) async fn accounts_of(records: &Records, org: &str) -> ApiResult<Value> {
    let list: Vec<Value> = verified_accounts(records, org)
        .await?
        .iter()
        .map(|(r, a)| {
            json!({
                "id": r.id, "payee": r.values.get("payee"), "payeeEmail": r.values.get("payeeEmail"), "method": a.method,
                "holder": a.holder, "account": if a.upi.is_empty() { a.number.clone() } else { a.upi.clone() }, "ifsc": a.ifsc,
            })
        })
        .collect();
    Ok(json!({ "accounts": list }))
}

// ---- Send money ----

async fn transfer_create(
    State(state): State<AppState>,
    Extension(sealer): Extension<Sealer>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(t): Json<TransferInput>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_transfer_create(&state.records, &sealer, &org, &email, &t)
        .await
        .map(Json)
}

pub(crate) async fn do_transfer_create(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    email: &str,
    t: &TransferInput,
) -> ApiResult<Value> {
    let request_id = t.request_id.trim();
    if !request_id.is_empty() {
        let mut matching = Map::new();
        matching.insert("requestId".into(), json!(request_id));
        if let Some(done) = records
            .all(org, "transfers", &matching)
            .await?
            .into_iter()
            .next()
        {
            return Ok(json!({ "record": view(&done), "repeated": true }));
        }
    }
    let account_id = t.account_id.trim();
    let verified = if account_id.is_empty() {
        None
    } else {
        let found = verified_accounts(records, org)
            .await?
            .into_iter()
            .find(|(r, _)| r.id == account_id);
        match found {
            Some(account) => Some(with_number(records, sealer, org, account).await?),
            None => None,
        }
    };
    let mut values = rules::check_transfer(t, verified.as_ref()).map_err(ApiError::invalid)?;
    if let Some(a) = &verified {
        if !accounts::METHODS.contains(&a.method.as_str()) {
            return Err(one_error("accountId", "That account has no payout method."));
        }
        let indian = |m: &str| matches!(m, "imps" | "neft");
        if indian(&a.method) && indian(&t.method) {
            values.insert("method".into(), json!(t.method));
        }
    }
    values.insert("initiatedBy".into(), json!(email));
    let actor = Actor::person(email);
    let saved = bank::create(records, sealer, org, "transfers", values, &actor).await?;
    Ok(json!({ "record": view(&saved), "repeated": false }))
}

async fn transfer_settle(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<Settle>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_transfer_settle(&state.records, &org, &email, &id, &s)
        .await
        .map(Json)
}

pub(crate) async fn do_transfer_settle(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
    s: &Settle,
) -> ApiResult<Value> {
    let current = one(records, org, "transfers", id).await?;
    crate::gateway::free(records, org, email, "transfers", id).await?;
    let status = status_of(&current);
    let tries = number(&current.values, "attempts");
    let mut set = match (s.outcome.as_str(), status.as_str()) {
        ("processing", "queued") => {
            obj(json!({ "status": "processing", "attempts": tries.max(1.0) }))
        }
        ("processing", "failed") => obj(json!({
            "status": "processing", "attempts": tries.max(1.0) + 1.0, "failureReason": null,
        })),
        ("paid", "queued" | "processing") if s.reference.trim().is_empty() => {
            return Err(one_error("reference", "Enter the bank reference."));
        }
        ("paid", "queued" | "processing") => obj(json!({
            "status": "paid", "utr": s.reference.trim(), "paidAt": rules::now_rfc3339(), "attempts": tries.max(1.0),
        })),
        ("failed", "queued" | "processing") | ("reversed", "paid") => {
            check(rules::required_note(&s.note, 500, "Say what went wrong."))?;
            obj(json!({ "status": s.outcome, "failureReason": s.note.trim() }))
        }
        _ => {
            return Err(refuse(format!(
                "A {status} transfer cannot be marked {}.",
                s.outcome
            )));
        }
    };
    let action = if status == "failed" {
        "sent again"
    } else {
        s.outcome.as_str()
    };
    let note = if s.note.trim().is_empty() {
        s.reference.trim()
    } else {
        s.note.trim()
    };
    set.insert("log".into(), log_line(&current, email, action, note));
    let saved = save(records, org, "transfers", &current, set, email).await?;
    crate::notices::payee(records, org, email, "transfers", &saved).await;
    Ok(json!({ "record": view(&saved) }))
}

// ---- Payroll ----

#[derive(Debug, Clone, JsonSchema, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Release {
    pub pay_on: String,
    pub note: String,
    pub today: Option<String>,
}

async fn payroll_release(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(r): Json<Release>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_payroll_release(&state.records, &org, &email, &id, &r)
        .await
        .map(Json)
}

pub(crate) async fn do_payroll_release(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
    r: &Release,
) -> ApiResult<Value> {
    let current = one(records, org, "payroll", id).await?;
    if status_of(&current) != "awaiting-release" {
        return Err(refuse("Only a run waiting for release can be released."));
    }
    let what = "release a payroll run you approved in HR";
    not_own(records, org, email, &current, "approvedBy", what).await?;
    // The viewer's own date (their time zone may be a day off UTC), never more than a day from the server's.
    let server_today = rules::today();
    let today = r
        .today
        .as_deref()
        .filter(|d| rules::within_a_day(d, &server_today))
        .map_or(server_today.clone(), str::to_owned);
    check(rules::check_payroll_release(
        r.pay_on.trim(),
        &r.note,
        &today,
    ))?;
    let set = obj(json!({
        "status": "released", "payOn": r.pay_on.trim(), "releaseNote": opt_text(&r.note),
        "releasedBy": email, "releasedAt": rules::now_rfc3339(),
    }));
    let saved = save(records, org, "payroll", &current, set, email).await?;
    Ok(json!({ "record": view(&saved) }))
}

async fn payroll_return(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(r): Json<Release>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    do_payroll_return(&state.records, &org, &email, &id, &r)
        .await
        .map(Json)
}

pub(crate) async fn do_payroll_return(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
    r: &Release,
) -> ApiResult<Value> {
    let current = one(records, org, "payroll", id).await?;
    if status_of(&current) != "awaiting-release" {
        return Err(refuse("Only a run waiting for release can be sent back."));
    }
    check(rules::required_note(
        &r.note,
        rules::PAYROLL_NOTE_MAX,
        "Tell HR what to fix.",
    ))?;
    let set =
        obj(json!({ "status": "returned", "returnNote": r.note.trim(), "returnedBy": email }));
    let saved = save(records, org, "payroll", &current, set, email).await?;
    Ok(json!({ "record": view(&saved) }))
}

/// A run with its salaries; the amounts of single salaries only for owners and admins.
async fn payroll_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    let money = user.admin || access.role != "member";
    crate::salaries::page(&state.records, &org, &id, money)
        .await
        .map(Json)
}

async fn payroll_salaries(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<crate::salaries::SalaryStep>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    crate::salaries::step(&state.records, &org, &email, &id, &s)
        .await
        .map(Json)
}

async fn payroll_paid(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(p): Json<crate::salaries::RunPaid>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    crate::salaries::run_paid(&state.records, &org, &email, &id, &p)
        .await
        .map(Json)
}

// ---- Profit calculator ----

#[derive(Deserialize, Default, JsonSchema)]
#[serde(default)]
pub(crate) struct Scenario {
    pub name: String,
    pub entries: Vec<ProfitInputs>,
    pub notes: String,
}

pub(crate) fn calculate(
    entries: &[ProfitInputs],
) -> ApiResult<(Vec<money::ProfitResults>, money::ProfitTotals)> {
    if entries.is_empty() || entries.len() > 20 {
        return Err(one_error("entries", "Add between 1 and 20 offerings."));
    }
    let results: Vec<_> = entries.iter().map(money::calculate_profit).collect();
    let totals = money::sum_profits(&results);
    Ok((results, totals))
}

async fn profit_calculate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Scenario>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let (results, totals) = calculate(&s.entries)?;
    Ok(Json(json!({ "results": results, "totals": totals })))
}

async fn profit_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Scenario>,
) -> ApiResult<Json<Value>> {
    let email = writer(&state, &headers, &org).await?;
    do_profit_save(&state.records, &org, &email, None, &s)
        .await
        .map(Json)
}

async fn profit_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Versioned<Scenario>>,
) -> ApiResult<Json<Value>> {
    let email = writer(&state, &headers, &org).await?;
    let current = one(&state.records, &org, "profit-scenarios", &id).await?;
    if current.version != body.version {
        return Err(ApiError::conflict(view(&current)));
    }
    do_profit_save(&state.records, &org, &email, Some(&current), &body.input)
        .await
        .map(Json)
}

/// Saves a scenario: a new one, or over the one it was opened from.
pub(crate) async fn do_profit_save(
    records: &Records,
    org: &str,
    email: &str,
    current: Option<&RecordView>,
    s: &Scenario,
) -> ApiResult<Value> {
    let name = s.name.trim();
    if name.is_empty() || name.chars().count() > 120 {
        return Err(one_error(
            "name",
            "Name the scenario (up to 120 characters).",
        ));
    }
    let (results, totals) = calculate(&s.entries)?;
    let values = obj(json!({
        "name": name,
        "kind": if s.entries.len() > 1 { "multi" } else { "single" },
        "entries": serde_json::to_string(&s.entries).unwrap_or_default(),
        "batches": totals.batches,
        "collection": totals.collection_total.max(0.0),
        "businessNet": totals.business_net,
        "partnerNet": totals.partner_net,
        "supplierNet": totals.supplier_net,
        "notes": opt_text(&s.notes),
    }));
    let saved = match current {
        Some(r) => save(records, org, "profit-scenarios", r, values, email).await?,
        None => {
            let by = Actor::person(email);
            records
                .create(org, "profit-scenarios", &values, None, &by)
                .await?
        }
    };
    Ok(json!({ "record": view(&saved), "results": results, "totals": totals }))
}

#[cfg(test)]
mod intake_tests {
    use super::*;

    #[test]
    fn new_requests_start_undecided() {
        let sent = obj(
            json!({ "payee": "Asha", "amountRequested": 500, "status": "paid", "approvedAmount": 500,
            "payoutReference": "UTR1", "accountVerified": true, "decidedBy": "me@x.co", "log": "[]" }),
        );
        let p = intake_values("payouts", sent.clone(), false).unwrap();
        assert_eq!(p["status"], "pending");
        assert!(p.get("approvedAmount").is_none() && p.get("payoutReference").is_none());
        assert_eq!(p["payee"], "Asha");
        let w = intake_values("withdrawals", sent.clone(), false).unwrap();
        assert_eq!(
            (w["status"].clone(), w["accountVerified"].clone()),
            (json!("pending"), json!(false))
        );
        assert!(w.get("decidedBy").is_none() && w.get("log").is_none());
        assert_eq!(
            intake_values("withdrawals", sent.clone(), true).unwrap()["accountVerified"],
            true
        );
        assert_eq!(
            intake_values("failed-payments", sent.clone(), true).unwrap()["status"],
            "open"
        );
        let r = intake_values("rentals", sent.clone(), true).unwrap();
        assert_eq!(
            (r["status"].clone(), r["refundStatus"].clone()),
            (json!("booked"), json!("awaiting-return"))
        );
        assert!(intake_values("ledger", sent, true).is_none());
    }
}
