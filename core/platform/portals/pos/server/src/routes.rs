//! What the team's pages call, under `/o/{org}/pos/`. Everybody in the organization sells and opens shifts; owners and
//! admins set PINs and change settings; a manager's PIN (not a role of the person signed in) approves big discounts,
//! voids and refunds.

use crate::activity;
use crate::after::{self, Give};
use crate::asks;
use crate::bill;
use crate::counter;
use crate::desk::{Desk, values};
use crate::devices;
use crate::holds::{self, Held};
use crate::offers::{self, NewOffer};
use crate::pricing::CartIn;
use crate::qr;
use crate::report;
use crate::rules::Rules;
use crate::sales::{self, NewSale};
use crate::shifts;
use crate::staff::{self, Approval};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::{AppState, limited};
use portal_engine::records::Actor;
use serde::Deserialize;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/pos/{path}");
    Router::new()
        .route(&at("catalog"), get(catalog))
        .route(&at("settings"), get(settings).put(save_settings))
        .route(&at("managers"), get(managers))
        .route(&at("staff/{id}/pin"), post(set_pin))
        .route(&at("quote"), post(quote))
        .route(&at("coupon"), get(coupon))
        .route(&at("shifts"), post(open_shift))
        .route(&at("shifts/current"), get(current_shift))
        .route(&at("shifts/{id}"), get(shift))
        .route(&at("shifts/{id}/close"), post(close_shift))
        .route(&at("devices"), post(pair_start))
        .route(&at("devices/{id}/revoke"), post(revoke_device))
        .route(&at("offers"), post(make_offer))
        .route(&at("offers/{id}/counter"), post(counter_offer))
        .route(&at("offers/{id}/revise"), post(revise_offer))
        .route(&at("offers/{id}/accept"), post(accept_offer))
        .route(&at("offers/{id}/decline"), post(decline_offer))
        .route(&at("offers/{id}/agreement.pdf"), get(agreement))
        .route(&at("report"), get(report_json))
        .route(&at("report.csv"), get(report_csv))
        .route(&at("sales"), post(sell))
        .route(&at("sales/{id}"), get(sale))
        .route(&at("sales/{id}/void"), post(void))
        .route(&at("sales/{id}/refund"), post(refund))
        .route(&at("sales/{id}/refund/ask"), post(ask_refund))
        .route(&at("sales/{id}/bill.pdf"), get(bill_pdf))
        .route(&at("refund-requests/{id}/approve"), post(approve_refund))
        .route(&at("refund-requests/{id}/decline"), post(decline_refund))
        .route(&at("qr"), post(show_qr))
        .route(&at("qr/{id}"), get(qr_state))
        .route(&at("qr/{id}/end"), post(end_qr))
        .route(&at("holds"), get(held_bills).post(hold_bill))
        .route(&at("holds/{id}/resume"), post(resume_bill))
        .route(&at("holds/{id}/discard"), post(discard_bill))
        .route(&at("activity"), get(activity_log))
}

/// Who asks, and whether they run the organization.
pub struct Who(Actor, bool);

pub async fn who(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<Who> {
    let (user, access) = st.org(h, org).await?;
    Ok(Who(Actor::person(&user.email), !limited(&user, &access)))
}

impl Who {
    /// A desk of `org` for them.
    pub fn at<'a>(&self, st: &'a AppState, org: &'a str) -> Desk<'a> {
        Desk {
            r: &st.records,
            org,
            who: self.0.clone(),
            boss: self.1,
        }
    }
}

async fn catalog(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(counter::catalog(&d).await?))
}

async fn settings(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(Rules::load(&d).await?.json()))
}

async fn save_settings(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(v): Json<Value>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(Rules::save(&d, values(v)).await?.json()))
}

async fn managers(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(json!({ "managers": staff::managers(&d).await? })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Pin {
    pin: String,
}

async fn set_pin(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(p): Json<Pin>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    let rec = staff::set_pin(&d, &id, &p.pin).await?;
    Ok(Json(
        json!({ "id": rec.id, "version": rec.version, "values": rec.values }),
    ))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Quote {
    #[serde(flatten)]
    cart: CartIn,
    register: String,
}

async fn quote(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(q): Json<Quote>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(counter::quote(&d, &q.cart, &q.register, false).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Code {
    code: String,
    register: String,
}

/// What a coupon code gives at a register, so the counter can show it before the bill is made.
async fn coupon(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(c): Query<Code>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(counter::coupon(&d, &c.code, &c.register).await?))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct OpenShift {
    pub register: String,
    pub staff: String,
    pub pin: String,
    pub opening_cash: f64,
}

async fn open_shift(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(o): Json<OpenShift>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    let s = shifts::open(&d, &o.register, &o.staff, &o.pin, o.opening_cash).await?;
    Ok(Json(shifts::shown(&d, &s).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Which {
    register: String,
}

/// The open shift of a register: `{ "shift": null }` when there is none.
async fn current_shift(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(w): Query<Which>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    let shift = match shifts::open_on(&d, &w.register).await? {
        Some(s) => shifts::shown(&d, &s).await?,
        None => Value::Null,
    };
    Ok(Json(json!({ "shift": shift })))
}

async fn shift(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(
        shifts::shown(&d, &d.get(shifts::MODULE, &id).await?).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct CloseShift {
    pub closing_cash: f64,
    pub note: String,
    pub approval: Option<Approval>,
}

async fn close_shift(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(c): Json<CloseShift>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    let s = shifts::close(&d, &id, c.closing_cash, &c.note, c.approval.as_ref()).await?;
    Ok(Json(shifts::shown(&d, &s).await?))
}

async fn sell(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewSale>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(sales::sell(&d, &n).await?))
}

async fn sale(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    let rec = d.get(sales::MODULE, &id).await?;
    let mut out = sales::shown(&d, &rec).await?;
    out["rules"] = Rules::load(&d).await?.json();
    let given = d
        .find("refunds", mongodb::bson::doc! { "values.sale": &id })
        .await?;
    out["refunds"] = json!(
        given
            .iter()
            .map(|r| json!({ "id": r.id, "values": r.values }))
            .collect::<Vec<_>>()
    );
    Ok(Json(out))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Undo {
    #[serde(flatten)]
    give: Give,
    approval: Option<Approval>,
}

async fn void(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(u): Json<Undo>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    let g = &u.give;
    Ok(Json(
        after::void(&d, &id, &g.reason, &g.note, u.approval.as_ref()).await?,
    ))
}

async fn refund(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(u): Json<Undo>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(
        after::refund(&d, &id, &u.give, u.approval.as_ref()).await?,
    ))
}

/// Asks for a refund, for a manager to answer later.
async fn ask_refund(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(g): Json<Give>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(asks::ask(&d, &id, &g).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Reply {
    note: String,
    approval: Option<Approval>,
}

async fn approve_refund(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(r): Json<Reply>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(
        asks::answer(&d, &id, true, &r.note, r.approval.as_ref()).await?,
    ))
}

async fn decline_refund(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(r): Json<Reply>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(
        asks::answer(&d, &id, false, &r.note, r.approval.as_ref()).await?,
    ))
}

async fn bill_pdf(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<axum::response::Response> {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    let (name, bytes) = bill::pdf(&d, &id, true).await?;
    Ok(portal_engine::files::made(&name, "application/pdf", bytes))
}

/// A QR for a cart: the customer pays exactly what it comes to, and the bill makes itself.
async fn show_qr(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewSale>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(qr::for_cart(&d, &n).await?))
}

async fn qr_state(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(qr::state(&d, &id).await?))
}

async fn end_qr(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(qr::end(&d, &id).await?))
}

async fn held_bills(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(holds::list(&d).await?))
}

async fn hold_bill(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Held>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(holds::hold(&d, &b).await?))
}

async fn resume_bill(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(holds::take(&d, &id, false).await?))
}

async fn discard_bill(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(holds::take(&d, &id, true).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Log {
    about: String,
    who: String,
    before: i64,
}

async fn activity_log(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(l): Query<Log>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(activity::list(&d, &l.about, &l.who, l.before).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NewDevice {
    name: String,
    kind: String,
    register: String,
    station: String,
}

/// Starts pairing a tablet or phone: answers the one-time code, once.
async fn pair_start(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewDevice>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(
        devices::start(&d, &n.name, &n.kind, &n.register, &n.station).await?,
    ))
}

async fn revoke_device(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    let rec = devices::revoke(&d, &id).await?;
    Ok(Json(
        json!({ "id": rec.id, "version": rec.version, "values": rec.values }),
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Span {
    pub from: String,
    pub to: String,
    pub outlet: String,
    pub by: String,
}

async fn report_json(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(s): Query<Span>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(report::build(&d, &s.from, &s.to, &s.outlet).await?))
}

async fn report_csv(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(s): Query<Span>,
) -> ApiResult<axum::response::Response> {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    let by = if s.by.is_empty() { "day" } else { &s.by };
    let csv = report::csv(&report::build(&d, &s.from, &s.to, &s.outlet).await?, by)?;
    Ok(portal_engine::files::made(
        &format!("sales-by-{by}-{}-{}.csv", s.from, s.to),
        "text/csv; charset=utf-8",
        csv.into_bytes(),
    ))
}

fn offer_json(r: &portal_engine::records::RecordView) -> Value {
    json!({ "id": r.id, "version": r.version, "values": r.values })
}

async fn make_offer(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewOffer>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(offer_json(&offers::make(&d, &n).await?)))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Price {
    amount: f64,
}

async fn counter_offer(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(p): Json<Price>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(offer_json(&offers::counter(&d, &id, p.amount).await?)))
}

async fn revise_offer(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(p): Json<Price>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(offer_json(&offers::revise(&d, &id, p.amount).await?)))
}

async fn accept_offer(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(offer_json(&offers::accept(&d, &id).await?)))
}

async fn decline_offer(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    Ok(Json(offer_json(&offers::decline(&d, &id).await?)))
}

async fn agreement(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<axum::response::Response> {
    let d = who(&st, &h, &org).await?.at(&st, &org);
    let (name, bytes) = offers::agreement(&d, &id).await?;
    Ok(portal_engine::files::made(&name, "application/pdf", bytes))
}
