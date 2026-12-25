//! The routes of what Finance looks after between its records (under /api, behind the engine's write guard): order
//! refunds, cancellations, reconciliation, the steps of a payment, release requests, payees and their bank accounts,
//! the figures of the dashboards, and who may only read. Any member may look; a decision needs an owner or admin.

use crate::access::{self, Access};
use crate::bills::{self, BillPaid};
use crate::books::{self, Month};
use crate::fx::{self, Rate};
use crate::gateway::{self, Keys, Question, Rules, ToSend};
use crate::metrics::{self, OwnMetric};
use crate::orders::{self, Days, OrderRefund};
use crate::payees::{self, AccountCheck, Cycle};
use crate::payments::{self, PlanQuery};
use crate::reconcile::{self, Explain};
use crate::recurring::{self, Plan, RunNow, State as PlanState};
use crate::releases::{self, ApproveAll, NewRelease, Proof};
use crate::rental_desk::{self, Thing};
use crate::rentals::{self, Again, Close, PaidWith, Photos};
use crate::report::{self, MailReport};
use crate::routes::{Scenario, manager, member, writer};
use crate::rules::{is_day, today};
use crate::steps::{self, Outcome, Verified};
use crate::{alerts, gateway_news, month, payee_accounts, pdf, proof, slack};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};

/// The day it is for the person looking; today on the server when they do not say.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Now {
    today: String,
}

impl Now {
    fn day(self) -> String {
        if is_day(&self.today) {
            self.today
        } else {
            today()
        }
    }
}

type Org = Path<String>;
type OrgId = Path<(String, String)>;
type Answer = ApiResult<Json<Value>>;

/// A route that answers a question about the whole organization.
macro_rules! asks {
    ($run:path) => {
        get(
            |State(s): State<AppState>, h: HeaderMap, Path(org): Org| async move {
                member(&s, &h, &org).await?;
                let answer: Answer = $run(&s.records, &org).await.map(Json);
                answer
            },
        )
    };
}

/// A route that answers a question about one record.
macro_rules! asks_of {
    ($run:path) => {
        get(
            |State(s): State<AppState>, h: HeaderMap, Path((org, id)): OrgId| async move {
                member(&s, &h, &org).await?;
                let answer: Answer = $run(&s.records, &org, &id).await.map(Json);
                answer
            },
        )
    };
}

/// A route that answers for the day it is.
macro_rules! asks_today {
    ($run:path) => {
        get(
            |State(s): State<AppState>, h: HeaderMap, Path(org): Org, Query(q): Query<Now>| async move {
                member(&s, &h, &org).await?;
                let answer: Answer = $run(&s.records, &org, &q.day()).await.map(Json);
                answer
            },
        )
    };
}

/// A route that changes something of the organization, for those `$who` lets through.
macro_rules! does {
    ($method:ident, $who:ident, $body:ty, $run:path) => {
        $method(
            |State(s): State<AppState>, h: HeaderMap, Path(org): Org, Json(b): Json<$body>| async move {
                let by = $who(&s, &h, &org).await?;
                let answer: Answer = $run(&s.records, &org, &by, &b).await.map(Json);
                answer
            },
        )
    };
}

/// A route that changes one record, for those `$who` lets through.
macro_rules! does_to {
    ($who:ident, $body:ty, $run:path) => {
        post(
            |State(s): State<AppState>,
             h: HeaderMap,
             Path((org, id)): OrgId,
             Json(b): Json<$body>| async move {
                let by = $who(&s, &h, &org).await?;
                let answer: Answer = $run(&s.records, &org, &by, &id, &b).await.map(Json);
                answer
            },
        )
    };
}

pub fn router(keys: Keys) -> Router<AppState> {
    Router::new()
        .merge(through_gateway().layer(Extension(keys)))
        .merge(money_in())
        .merge(money_out())
        .merge(rented())
        .merge(figures())
}

fn money_in() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/finance/order-refunds", asks_today!(orders::queue))
        .route(
            "/o/{org}/finance/order-refunds/{id}/refund",
            does_to!(manager, OrderRefund, orders::start),
        )
        .route("/o/{org}/finance/cancellations", get(cancellations))
        .route(
            "/o/{org}/finance/payments/{id}/cancellation-plan",
            get(cancellation_plan),
        )
        .route(
            "/o/{org}/finance/payments/{id}/settle",
            does_to!(manager, Outcome, steps::settle),
        )
        .route(
            "/o/{org}/finance/refunds/{id}",
            asks_of!(payments::refund_detail),
        )
        .route("/o/{org}/finance/reconcile", get(reconcile_list))
        .route(
            "/o/{org}/finance/reconcile/explain",
            does!(post, manager, Explain, reconcile::explain),
        )
        .route(
            "/o/{org}/finance/failed-payments/{id}/evidence",
            asks_of!(steps::evidence),
        )
        .route(
            "/o/{org}/finance/failed-payments/{id}/proof",
            post(read_proof),
        )
        .route(
            "/o/{org}/finance/failed-payments/{id}/verify",
            does_to!(manager, Verified, steps::verify),
        )
}

async fn read_proof(State(s): State<AppState>, h: HeaderMap, Path((org, id)): OrgId) -> Answer {
    let by = manager(&s, &h, &org).await?;
    proof::read(&s.records, &org, &by, &id).await.map(Json)
}

/// What goes through the connected payment gateway, and what it says.
fn through_gateway() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/finance/gateway",
            get(gateway_page).put(gateway_set),
        )
        .route(
            "/o/{org}/finance/payee-accounts/{id}/check",
            post(payee_account_check),
        )
        .route(
            "/o/{org}/finance/payee-accounts/{id}/number",
            post(payee_account_number),
        )
        .route("/o/{org}/finance/gateway/ready", get(gateway_ready))
        .route("/o/{org}/finance/gateway/send", post(gateway_send))
        .route(
            "/o/{org}/finance/gateway/ask",
            does!(post, manager, Question, gateway::ask),
        )
        .route("/o/{org}/finance/payments/{id}/retry", post(payment_retry))
        .route(
            "/o/{org}/finance/withdrawals/{id}/check-with-bank",
            post(gateway_check),
        )
        .route(
            "/o/{org}/finance/settlements",
            asks!(gateway_news::settlements),
        )
}

async fn gateway_page(
    State(s): State<AppState>,
    Extension(keys): Extension<Keys>,
    h: HeaderMap,
    Path(org): Org,
) -> Answer {
    member(&s, &h, &org).await?;
    let money = manager(&s, &h, &org).await.is_ok();
    gateway::page(&s.records, &org, keys.transit.is_some(), money)
        .await
        .map(Json)
}

async fn gateway_set(
    State(s): State<AppState>,
    Extension(keys): Extension<Keys>,
    h: HeaderMap,
    Path(org): Org,
    Json(rules): Json<Rules>,
) -> Answer {
    let by = manager(&s, &h, &org).await?;
    gateway::set(&s.records, &keys, &org, &by, &rules)
        .await
        .map(Json)
}

async fn payee_account_check(
    State(s): State<AppState>,
    Extension(keys): Extension<Keys>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Json(c): Json<AccountCheck>,
) -> Answer {
    let by = manager(&s, &h, &org).await?;
    payee_accounts::check(&s.records, &keys.sealer, &org, &by, &id, &c)
        .await
        .map(Json)
}

async fn payee_account_number(
    State(s): State<AppState>,
    Extension(keys): Extension<Keys>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> Answer {
    let by = manager(&s, &h, &org).await?;
    payee_accounts::reveal(&s.records, &keys.sealer, &org, &by, &id)
        .await
        .map(Json)
}

async fn gateway_ready(State(s): State<AppState>, h: HeaderMap, Path(org): Org) -> Answer {
    let by = manager(&s, &h, &org).await?;
    gateway::waiting(&s.records, &org, &by).await.map(Json)
}

async fn gateway_send(
    State(s): State<AppState>,
    Extension(keys): Extension<Keys>,
    h: HeaderMap,
    Path(org): Org,
    Json(what): Json<ToSend>,
) -> Answer {
    let by = manager(&s, &h, &org).await?;
    gateway::send_all(&s.records, &keys, &org, &by, &what)
        .await
        .map(Json)
}

async fn payment_retry(
    State(s): State<AppState>,
    Extension(keys): Extension<Keys>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Json(what): Json<steps::Retry>,
) -> Answer {
    let by = manager(&s, &h, &org).await?;
    steps::retry(&s.records, &keys, &org, &by, &id, &what)
        .await
        .map(Json)
}

async fn gateway_check(
    State(s): State<AppState>,
    Extension(keys): Extension<Keys>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> Answer {
    let by = manager(&s, &h, &org).await?;
    gateway::check_account(&s.records, &keys, &org, &by, &id)
        .await
        .map(Json)
}

fn money_out() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/finance/releases",
            does!(post, writer, NewRelease, releases::create),
        )
        .route("/o/{org}/finance/releases/{id}", asks_of!(releases::page))
        .route(
            "/o/{org}/finance/releases/{id}/approve",
            does_to!(manager, ApproveAll, releases::approve_all),
        )
        .route(
            "/o/{org}/finance/payouts/{id}/evidence",
            does_to!(writer, Proof, releases::prove),
        )
        .route("/o/{org}/finance/payees", asks_today!(payees::list))
        .route(
            "/o/{org}/finance/payees/cycle",
            does!(put, manager, Cycle, payees::set_cycle),
        )
        .route("/o/{org}/finance/bank-checks", asks!(payees::checks))
        .route(
            "/o/{org}/finance/payee-accounts",
            asks!(payee_accounts::list),
        )
        .route(
            "/o/{org}/finance/withdrawals/{id}/check",
            does_to!(manager, AccountCheck, payees::check_account),
        )
}

fn figures() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/finance/receivables",
            asks_today!(books::receivables),
        )
        .route("/o/{org}/finance/company", get(company))
        .route(
            "/o/{org}/finance/rates",
            asks!(fx::list).merge(does!(put, manager, Rate, fx::save)),
        )
        .route("/o/{org}/finance/budget-report", get(budget_report))
        .route("/o/{org}/finance/bills", asks_today!(bills::list))
        .route(
            "/o/{org}/finance/bills/{id}/paid",
            does_to!(manager, BillPaid, bills::paid),
        )
        .route(
            "/o/{org}/finance/recurring",
            asks!(recurring::list).merge(does!(post, writer, Plan, recurring::create)),
        )
        .route(
            "/o/{org}/finance/recurring/{id}",
            does_to!(writer, Plan, recurring::edit),
        )
        .route(
            "/o/{org}/finance/recurring/{id}/state",
            does_to!(writer, PlanState, recurring::set_state),
        )
        .route(
            "/o/{org}/finance/recurring/{id}/run",
            does_to!(writer, RunNow, recurring::run_now),
        )
        .route("/o/{org}/finance/month", asks_today!(month::compare))
        .route(
            "/o/{org}/finance/metrics",
            asks!(metrics::list).merge(does!(put, manager, OwnMetric, metrics::save)),
        )
        .route("/o/{org}/finance/metrics/{id}", delete(metric_remove))
        .route("/o/{org}/finance/profit/pdf", post(profit_pdf))
        .route(
            "/o/{org}/finance/profit-scenarios/{id}/email",
            does_to!(manager, MailReport, report::mail),
        )
        .route("/o/{org}/finance/alert-rules/{id}/test", post(alert_test))
        .route("/o/{org}/finance/slack/channels", get(slack_channels))
        .route(
            "/o/{org}/finance/access",
            get(access_list).merge(does!(put, manager, Access, access::set)),
        )
        .route("/o/{org}/finance/access/me", get(access_mine))
}

async fn company(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Org,
    Query(q): Query<Days>,
) -> Answer {
    member(&s, &h, &org).await?;
    books::company(&s.records, &org, &q).await.map(Json)
}

async fn budget_report(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Org,
    Query(q): Query<Month>,
) -> Answer {
    member(&s, &h, &org).await?;
    books::budget_report(&s.records, &org, &q).await.map(Json)
}

/// Rented items, from the booking to the deposit that goes back.
fn rented() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/finance/rental-desk",
            asks_today!(rental_desk::desk),
        )
        .route(
            "/o/{org}/finance/rental-items",
            does!(put, manager, Thing, rental_desk::save_thing),
        )
        .route("/o/{org}/finance/rentals/{id}", asks_of!(rentals::detail))
        .route(
            "/o/{org}/finance/rentals/{id}/close",
            does_to!(manager, Close, rentals::close),
        )
        .route(
            "/o/{org}/finance/rentals/{id}/refund",
            does_to!(manager, Again, rentals::refund_again),
        )
        .route(
            "/o/{org}/finance/rentals/{id}/payment",
            does_to!(manager, PaidWith, rentals::set_payment),
        )
        .route(
            "/o/{org}/finance/rentals/{id}/photos",
            does_to!(writer, Photos, rentals::add_photos),
        )
        .route("/o/{org}/finance/rentals/{id}/terms", post(rental_terms))
}

async fn rental_terms(State(s): State<AppState>, h: HeaderMap, Path((org, id)): OrgId) -> Answer {
    let by = manager(&s, &h, &org).await?;
    rentals::send_terms(&s.records, &org, &by, &id)
        .await
        .map(Json)
}

async fn reconcile_list(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Org,
    Query(days): Query<Days>,
) -> Answer {
    member(&s, &h, &org).await?;
    reconcile::list(&s.records, &org, &days).await.map(Json)
}

async fn cancellations(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Org,
    Query(days): Query<Days>,
) -> Answer {
    member(&s, &h, &org).await?;
    orders::cancellations(&s.records, &org, &days)
        .await
        .map(Json)
}

async fn cancellation_plan(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Query(q): Query<PlanQuery>,
) -> Answer {
    member(&s, &h, &org).await?;
    payments::cancellation_plan(&s.records, &org, &id, &q)
        .await
        .map(Json)
}

async fn metric_remove(State(s): State<AppState>, h: HeaderMap, Path((org, key)): OrgId) -> Answer {
    let by = manager(&s, &h, &org).await?;
    metrics::remove(&s.records, &org, &by, &key).await.map(Json)
}

async fn profit_pdf(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Org,
    Json(scenario): Json<Scenario>,
) -> ApiResult<Response> {
    member(&s, &h, &org).await?;
    let bytes = report::profit_pdf(&s.records, &org, &scenario).await?;
    Ok(pdf::download(&format!("profit-report-{}", today()), bytes))
}

async fn slack_channels(State(s): State<AppState>, h: HeaderMap, Path(org): Org) -> Answer {
    let by = manager(&s, &h, &org).await?;
    slack::channels(&s.records, &org, &by).await.map(Json)
}

async fn alert_test(State(s): State<AppState>, h: HeaderMap, Path((org, id)): OrgId) -> Answer {
    let by = manager(&s, &h, &org).await?;
    alerts::test(&s.records, &org, &by, &id).await.map(Json)
}

async fn access_mine(State(s): State<AppState>, h: HeaderMap, Path(org): Org) -> Answer {
    let email = member(&s, &h, &org).await?;
    let reads = access::reads_only(&s.records, &org, &email).await?;
    Ok(Json(json!({ "readOnly": reads })))
}

async fn access_list(State(s): State<AppState>, h: HeaderMap, Path(org): Org) -> Answer {
    let email = member(&s, &h, &org).await?;
    access::list(&s.records, &org, &email).await.map(Json)
}
