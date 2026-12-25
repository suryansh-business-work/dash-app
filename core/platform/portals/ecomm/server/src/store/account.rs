//! The shopper's account: signing in with a code, and what belongs to whoever is signed in. The session lives in a
//! cookie of this shop's address only, so accounts work on the hosted page and not from another website.

use super::pay::WATCH;
use super::{Answer, FORMS, READS, opened, read, robot, shopper, today};
use crate::accounts::{self, AddressForm, Book, Profile, cookie_name, email_of};
use crate::customers::Detail;
use crate::own::Find;
use crate::settings::Settings;
use crate::tx::Stored;
use crate::util::{Values, bad_field, int, yes};
use crate::{
    bags, carts, credit, giftcards, money, orders, passwords, referrals, returns, subscriptions,
};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) const PAGE: i64 = 20;
/// What the pages of a signed-in shopper read and save.
const MINE: (&str, Limit) = ("shop.account", Limit::per_minute(60, 3000));

/// The shop with accounts, and who is signed in there.
pub(super) async fn signed(
    st: &AppState,
    h: &HeaderMap,
    org: &str,
) -> ApiResult<(Settings, Stored)> {
    let settings = opened(st, h, org, MINE).await?;
    let who = accounts::signed_in(st, org, &settings, h).await?;
    let who = who.ok_or_else(accounts::sign_in_first)?;
    Ok((settings, who))
}

async fn offered(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<Settings> {
    let settings = opened(st, h, org, FORMS).await?;
    if settings.accounts.on {
        Ok(settings)
    } else {
        Err(ApiError::not_found("The shop has no accounts."))
    }
}

/// What shoppers see of themselves.
async fn shown(records: &Records, org: &str, settings: &Settings, c: &Stored) -> ApiResult<Value> {
    let v = c.values();
    let d: Detail = c.detail()?;
    let points = int(v, "points");
    Ok(json!({
        "password": passwords::has(records, org, c).await?,
        "name": v["name"], "email": v["email"], "phone": v["phone"], "marketing": yes(v, "marketing"),
        "addresses": d.addresses, "creditOn": settings.credit.on, "credit": money::major(credit::of(c)?),
        "points": settings.loyalty.on.then_some(points),
        "pointsWorth": money::major(points.saturating_mul(settings.loyalty.point_value)),
        "referral": referrals::mine(records, org, settings, c).await?,
    }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct AskForm {
    email: String,
}

pub async fn ask(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(mut body): Json<Value>,
) -> Answer {
    let settings = offered(&st, &h, &org).await?;
    if robot(&mut body) {
        return Ok(Json(json!({ "ticket": "" })));
    }
    let f: AskForm = read(body)?;
    let ticket = accounts::ask(&st.records, &org, &settings, &f.email).await?;
    Ok(Json(json!({ "ticket": ticket })))
}

/// The answer with the session's cookie, or with one that ends it.
fn with_cookie(org: &str, key: &str, days: i64, body: Value) -> ApiResult<Response> {
    let line = format!(
        "{}={key}; Path=/api/public/shop/{org}; Max-Age={}; HttpOnly; Secure; SameSite=Strict",
        cookie_name(org),
        days * 86_400
    );
    let value = HeaderValue::from_str(&line).map_err(|e| ApiError::internal(&e))?;
    let mut res = Json(body).into_response();
    res.headers_mut().insert(header::SET_COOKIE, value);
    Ok(res)
}

pub async fn verify(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let settings = offered(&st, &h, &org).await?;
    let f: accounts::Answer = read(body)?;
    let (key, c) = accounts::verify(&st.records, &org, &settings, &f).await?;
    let account = shown(&st.records, &org, &settings, &c).await?;
    with_cookie(&org, &key, accounts::DAYS, json!({ "account": account }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PasswordForm {
    email: String,
    password: String,
}

/// Signs in with a password instead of a code.
pub async fn password(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let settings = offered(&st, &h, &org).await?;
    let f: PasswordForm = read(body)?;
    let (key, c) = accounts::with_password(&st.records, &org, &f.email, &f.password).await?;
    let account = shown(&st.records, &org, &settings, &c).await?;
    with_cookie(&org, &key, accounts::DAYS, json!({ "account": account }))
}

/// Who is signed in; `account` is null for a guest.
pub async fn me(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let settings = opened(&st, &h, &org, READS).await?;
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    let account = match who {
        Some(c) => shown(&st.records, &org, &settings, &c).await?,
        None => Value::Null,
    };
    Ok(Json(json!({ "account": account })))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct OutForm {
    /// Every browser, not only this one.
    everywhere: bool,
}

pub async fn sign_out(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let settings = opened(&st, &h, &org, MINE).await?;
    let f: OutForm = read(body)?;
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    accounts::sign_out(&st.records, &org, &h, who.as_ref(), f.everywhere).await?;
    with_cookie(&org, "", 0, json!({ "ok": true }))
}

pub async fn profile(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let (settings, who) = signed(&st, &h, &org).await?;
    let f: Profile = read(body)?;
    let c = accounts::profile(&st.records, &org, who.id(), &f).await?;
    let account = shown(&st.records, &org, &settings, &c).await?;
    Ok(Json(json!({ "account": account })))
}

pub async fn save_address(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let (settings, who) = signed(&st, &h, &org).await?;
    let f: AddressForm = read(body)?;
    let c = accounts::book(&st.records, &org, who.id(), Book::Save(&f)).await?;
    let account = shown(&st.records, &org, &settings, &c).await?;
    Ok(Json(json!({ "account": account })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GoneForm {
    id: String,
}

pub async fn delete_address(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let (settings, who) = signed(&st, &h, &org).await?;
    let f: GoneForm = read(body)?;
    let c = accounts::book(&st.records, &org, who.id(), Book::Delete(&f.id)).await?;
    let account = shown(&st.records, &org, &settings, &c).await?;
    Ok(Json(json!({ "account": account })))
}

/// What the shopper saved and has in the cart, as on their other devices.
pub async fn my_bag(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let (_, who) = signed(&st, &h, &org).await?;
    Ok(Json(bags::of(&st.records, &org, who.id()).await?))
}

pub async fn keep_bag(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let (_, who) = signed(&st, &h, &org).await?;
    let f: bags::Form = read(body)?;
    Ok(Json(bags::keep(&st.records, &org, who.id(), &f).await?))
}

#[derive(Deserialize)]
pub struct PageQuery {
    #[serde(default)]
    page: i64,
}

/// A page of records that belong to the shopper, newest first.
pub(super) async fn theirs(
    records: &Records,
    org: &str,
    module: &str,
    matching: Document,
    page: i64,
    row: fn(&RecordView) -> Value,
) -> ApiResult<Value> {
    let mut filter = doc! { "orgId": org, "deletedAt": Bson::Null };
    filter.extend(matching);
    let q = Find {
        page: Some(page),
        page_size: Some(PAGE),
        ..Find::default()
    };
    let newest = doc! { "createdAt": -1, "_id": 1 };
    let (found, total) = q.of::<Document>(records, module, filter, newest).await?;
    let items: Vec<Value> = found
        .iter()
        .map(|d| row(&RecordView::from_doc(d)))
        .collect();
    let pages = total.div_ceil(PAGE.unsigned_abs());
    Ok(json!({ "items": items, "total": total, "pages": pages }))
}

fn some(v: &Values, keys: &[&str]) -> Value {
    let picked = keys.iter().map(|k| ((*k).to_owned(), v[*k].clone()));
    Value::Object(picked.collect())
}

pub async fn my_orders(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<PageQuery>,
    h: HeaderMap,
) -> Answer {
    let (_, who) = signed(&st, &h, &org).await?;
    let filter = doc! { "values.customer": who.id() };
    let row = |r: &RecordView| {
        let mut out = some(
            &r.values,
            &["number", "status", "paymentStatus", "items", "total"],
        );
        out["placedAt"] = json!(r.created_at);
        out
    };
    let out = theirs(&st.records, &org, orders::MODULE, filter, q.page, row).await?;
    Ok(Json(out))
}

pub async fn my_returns(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<PageQuery>,
    h: HeaderMap,
) -> Answer {
    let (_, who) = signed(&st, &h, &org).await?;
    Ok(Json(returned(&st.records, &org, &who, q.page).await?))
}

/// A page of the shopper's returns, newest first.
pub(super) async fn returned(
    records: &Records,
    org: &str,
    who: &Stored,
    page: i64,
) -> ApiResult<Value> {
    let mine = doc! { "orgId": org, "deletedAt": Bson::Null, "values.customer": who.id() };
    let mine = records.coll(orders::MODULE).distinct("_id", mine).await?;
    let filter = doc! { "values.order": { "$in": mine } };
    let row = |r: &RecordView| {
        let keys = ["number", "orderNumber", "status", "items", "refundAmount"];
        let mut out = some(&r.values, &keys);
        out["openedAt"] = json!(r.created_at);
        out
    };
    theirs(records, org, returns::MODULE, filter, page, row).await
}

/// The shopper's own lines of the store credit log, without staff's names.
pub async fn my_credit(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<PageQuery>,
    h: HeaderMap,
) -> Answer {
    let (_, who) = signed(&st, &h, &org).await?;
    let find = Find {
        customer: who.id().to_owned(),
        page: Some(q.page),
        page_size: Some(PAGE),
        ..Find::default()
    };
    let all = credit::list(&st.records, &org, &find).await?;
    let items = all["items"].as_array().into_iter().flatten();
    let items: Vec<Value> = items
        .map(|e| {
            json!({ "id": e["id"], "kind": e["kind"], "amount": e["amount"], "balance": e["balance"], "order": e["order"], "until": e["until"], "at": e["at"] })
        })
        .collect();
    let total = all["total"].as_u64().unwrap_or(0);
    let today = today();
    let lots = who.detail::<Detail>()?.lots;
    let mut ends: Vec<_> = lots
        .iter()
        .filter_map(|l| l.until.clone().map(|u| (u, l.left)))
        .filter(|(u, _)| *u >= today)
        .collect();
    ends.sort();
    let next = ends
        .first()
        .map(|(u, left)| json!({ "until": u, "amount": money::major(*left) }));
    Ok(Json(json!({
        "credit": money::major(credit::of(&who)?), "items": items, "total": total, "ends": next,
        "pages": total.div_ceil(PAGE.unsigned_abs()),
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RedeemForm {
    code: String,
}

/// Turns a gift card into store credit.
pub async fn redeem(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, FORMS).await?;
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    let who = who.ok_or_else(accounts::sign_in_first)?;
    let f: RedeemForm = read(body)?;
    let done = giftcards::redeem(&st.records, &org, &who, &f.code, &shopper()).await?;
    Ok(Json(done))
}

pub async fn gift_cards(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> Answer {
    let settings = opened(&st, &h, &org, READS).await?;
    Ok(Json(giftcards::offer(&st.records, &org, &settings).await?))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct BuyForm {
    /// Random, made by the browser: the same key twice is the same purchase.
    key: String,
    card: giftcards::Input,
}

pub async fn buy_gift_cards(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(mut body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, FORMS).await?;
    if robot(&mut body) {
        return Ok(Json(json!({ "number": "" })));
    }
    let f: BuyForm = read(body)?;
    if !(32..=200).contains(&f.key.len()) {
        return Err(ApiError::bad_request("Reload the page and try again."));
    }
    let by = shopper();
    let done = giftcards::buy(&st.records, &org, &settings, &f.card, &f.key, &by).await?;
    Ok(Json(done))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PayForm {
    /// The key of the purchase.
    key: String,
}

/// Opens the page to pay gift cards on.
pub async fn pay_gift_cards(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, FORMS).await?;
    let f: PayForm = read(body)?;
    let now = giftcards::online::state(&st.records, &org, &settings, &f.key, true).await?;
    Ok(Json(now))
}

/// How the payment of gift cards stands.
pub async fn gift_cards_paid(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, WATCH).await?;
    let f: PayForm = read(body)?;
    let now = giftcards::online::state(&st.records, &org, &settings, &f.key, false).await?;
    Ok(Json(now))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct KeepForm {
    email: String,
    lines: Vec<Wanted>,
}
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Wanted {
    variant: String,
    quantity: i64,
}

/// Keeps a cart for a reminder: the signed-in shopper's, or of the address typed at the checkout.
pub async fn keep_cart(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, MINE).await?;
    let f: KeepForm = read(body)?;
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    let email = who.as_ref().map_or(f.email.as_str(), email_of);
    let lines: Vec<(String, i64)> = f
        .lines
        .into_iter()
        .map(|l| (l.variant, l.quantity))
        .collect();
    let (records, who) = (&st.records, who.as_ref());
    carts::keep(records, &org, &settings, email, who, &lines).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenForm {
    token: String,
}

fn token(body: Value) -> ApiResult<String> {
    let f: TokenForm = read(body)?;
    if f.token.len() == 64 {
        Ok(f.token)
    } else {
        Err(bad_field("token", "This link no longer works."))
    }
}

pub async fn restore_cart(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    opened(&st, &h, &org, FORMS).await?;
    Ok(Json(
        carts::restore(&st.records, &org, &token(body)?).await?,
    ))
}

pub async fn stop_reminders(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    opened(&st, &h, &org, FORMS).await?;
    carts::stop(&st.records, &org, &token(body)?).await?;
    Ok(Json(json!({ "ok": true })))
}

/// What the shopper gets again every few weeks.
pub async fn my_subscriptions(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> Answer {
    let (settings, who) = signed(&st, &h, &org).await?;
    Ok(Json(
        subscriptions::mine(&st.records, &org, &settings, &who).await?,
    ))
}

pub async fn subscribe(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    // As strict as the checkout: it can place an order.
    opened(&st, &h, &org, FORMS).await?;
    let (settings, who) = signed(&st, &h, &org).await?;
    let f: subscriptions::Input = read(body)?;
    let made = subscriptions::create(&st.records, &org, &settings, &who, &f).await?;
    Ok(Json(made))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeForm {
    id: String,
    change: subscriptions::Change,
    /// What a new phone number was proven with.
    #[serde(default)]
    key: String,
}

pub async fn change_subscription(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let (_, who) = signed(&st, &h, &org).await?;
    let f: ChangeForm = read(body)?;
    let by = shopper();
    let r = &st.records;
    Ok(Json(
        subscriptions::change(r, &org, Some((&who, &f.key)), &f.id, &f.change, &by).await?,
    ))
}
