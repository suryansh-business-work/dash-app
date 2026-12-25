//! The API of sellers. `shop/seller/…` is for the sellers themselves (a member who is a seller may open nothing else of
//! the portal); `shop/vendors`, `listings`, `places`, `removals` and `offers` are for the shop's staff.

use super::{
    Application, Change, LinkAnswer, LinkInput, NewSeller, Review, RulesInput, Submit, Vendor,
    bank, listings, offers, orders, payouts, places, removal, sending,
};
use crate::own::Find;
use crate::parcels::packs::At;
use crate::routes::Staff;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Records};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

type Answer = ApiResult<Json<Value>>;
type One = Path<(String, String)>;

fn read<T: DeserializeOwned>(body: Value) -> ApiResult<T> {
    serde_json::from_value(body)
        .map_err(|e| ApiError::bad_request(format!("The request is not right: {e}.")))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/shop/seller", get(me))
        .route("/o/{org}/shop/seller/dashboard", get(seller_dashboard))
        .route("/o/{org}/shop/seller/application", put(keep_application))
        .route(
            "/o/{org}/shop/seller/application/submit",
            post(send_application),
        )
        .route("/o/{org}/shop/seller/orders", get(seller_orders))
        .route("/o/{org}/shop/seller/orders/{id}", get(seller_order))
        .route("/o/{org}/shop/seller/orders/{id}/ship", post(seller_ship))
        .route(
            "/o/{org}/shop/seller/orders/{id}/parcel/{what}",
            post(seller_parcel),
        )
        .route(
            "/o/{org}/shop/seller/orders/{id}/address",
            post(seller_address),
        )
        .route(
            "/o/{org}/shop/seller/orders/{id}/cancel",
            post(seller_cancel),
        )
        .route("/o/{org}/shop/seller/products", get(seller_products))
        .route("/o/{org}/shop/seller/products/{id}", get(seller_product))
        .route(
            "/o/{org}/shop/seller/products/{id}/stock",
            post(seller_stock),
        )
        .route(
            "/o/{org}/shop/seller/products/{id}/on-sale",
            put(seller_on_sale),
        )
        .route("/o/{org}/shop/seller/lookups", get(seller_lookups))
        .route(
            "/o/{org}/shop/seller/listings",
            get(seller_listings).post(seller_ask),
        )
        .route(
            "/o/{org}/shop/seller/listings/{id}",
            get(seller_listing).put(seller_again),
        )
        .route(
            "/o/{org}/shop/seller/listings/{id}/withdraw",
            post(seller_withdraw),
        )
        .route(
            "/o/{org}/shop/seller/places",
            get(seller_places).post(seller_add_place),
        )
        .route(
            "/o/{org}/shop/seller/places/{id}",
            put(seller_save_place).delete(seller_delete_place),
        )
        .route("/o/{org}/shop/seller/connect/{which}", put(seller_connect))
        .route(
            "/o/{org}/shop/seller/removals",
            get(seller_removals).post(seller_remove),
        )
        .route(
            "/o/{org}/shop/seller/removals/{id}/cancel",
            post(seller_keep),
        )
        .route("/o/{org}/shop/vendors", get(all_vendors).post(add_vendor))
        .route("/o/{org}/shop/vendors/rules", get(rules).put(save_rules))
        .route("/o/{org}/shop/vendors/{id}", get(vendor).put(change_vendor))
        .route("/o/{org}/shop/vendors/{id}/review", post(review_vendor))
        .route("/o/{org}/shop/vendors/{id}/logins", post(vendor_login))
        .route(
            "/o/{org}/shop/vendors/{id}/connect/{which}",
            put(answer_connect),
        )
        .route("/o/{org}/shop/vendors/{id}/orders", get(vendor_orders))
        .route("/o/{org}/shop/vendors/{id}/owed", get(vendor_owed))
        .route(
            "/o/{org}/shop/vendors/{id}/bank",
            get(vendor_bank).put(check_vendor_bank),
        )
        .route(
            "/o/{org}/shop/seller/bank",
            get(seller_bank).put(check_seller_bank),
        )
        .route("/o/{org}/shop/vendors/{id}/payouts", post(pay_vendor))
        .route("/o/{org}/shop/vendor-payouts", get(all_payouts))
        .route("/o/{org}/shop/vendor-payouts/{id}", get(payout))
        .route(
            "/o/{org}/shop/vendor-payouts/{id}/status",
            post(mark_payout),
        )
        .route("/o/{org}/shop/seller/owed", get(seller_owed))
        .route("/o/{org}/shop/seller/payouts", get(seller_payouts))
        .route("/o/{org}/shop/seller/payouts/{id}", get(seller_payout))
        .route("/o/{org}/shop/listings", get(all_listings))
        .route("/o/{org}/shop/listings/{id}", get(listing))
        .route("/o/{org}/shop/listings/{id}/review", post(review_listing))
        .route("/o/{org}/shop/seller-places", get(all_places))
        .route(
            "/o/{org}/shop/seller-places/{id}/review",
            post(review_place),
        )
        .route(
            "/o/{org}/shop/removals",
            get(all_removals).post(start_removal),
        )
        .route("/o/{org}/shop/removals/{id}/review", post(review_removal))
        .route("/o/{org}/shop/removals/{id}/cancel", post(cancel_removal))
        .route("/o/{org}/shop/offers", get(all_offers).post(add_offer))
        .route(
            "/o/{org}/shop/offers/{id}",
            put(save_offer).delete(delete_offer),
        )
}

/* ------------------------------------ sellers ------------------------------ */

/// Who asks: a seller, and nobody else.
struct Seller {
    records: Records,
    actor: Actor,
    vendor: Vendor,
}

impl Seller {
    async fn of(st: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Self> {
        let (user, _) = st.org(headers, org).await?;
        let found = super::of_login(&st.records, org, &user.email).await?;
        let vendor = found.ok_or_else(|| {
            ApiError::forbidden(
                "These pages are for the shop's sellers. Staff open Sellers instead.",
            )
        })?;
        Ok(Self {
            records: st.records.clone(),
            actor: Actor::person(&user.email),
            vendor,
        })
    }

    /// The seller's own page, after a change, with the status of everything.
    fn live(&self) -> ApiResult<()> {
        if self.vendor.live() {
            Ok(())
        } else {
            Err(crate::util::conflict(
                "You can use this once the shop approved your application.",
            ))
        }
    }
}

async fn me(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    let mut out = s.vendor.json(false);
    out["rules"] = super::Rules::of(&s.records, &org).await?.json();
    Ok(Json(out))
}

async fn seller_dashboard(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    s.live()?;
    Ok(Json(orders::dashboard(&s.records, &org, &s.vendor).await?))
}

async fn keep_application(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    let a: Application = read(body)?;
    Ok(Json(
        super::keep(&s.records, &org, &s.vendor.id, &a, &s.actor).await?,
    ))
}

async fn send_application(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    let a: Submit = read(body)?;
    Ok(Json(
        super::submit(&s.records, &org, &s.vendor.id, &a, &s.actor).await?,
    ))
}

async fn seller_orders(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        orders::list(&s.records, &org, &s.vendor.id, &q, false).await?,
    ))
}

async fn seller_order(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        orders::show(&s.records, &org, &s.vendor.id, &id, false).await?,
    ))
}

async fn seller_ship(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    s.live()?;
    Ok(Json(
        orders::ship(&s.records, &org, &s.vendor, &id, &read(body)?, &s.actor).await?,
    ))
}

async fn seller_parcel(
    State(st): State<AppState>,
    Path((org, id, what)): Path<(String, String, String)>,
    Query(At { n }): Query<At>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    s.live()?;
    let step = (id.as_str(), n, what.as_str());
    Ok(Json(
        sending::parcel(&s.records, &org, &s.vendor, step, body, &s.actor).await?,
    ))
}

async fn seller_address(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    s.live()?;
    Ok(Json(
        sending::readdress(&s.records, &org, &s.vendor, &id, read(body)?, &s.actor).await?,
    ))
}

async fn seller_cancel(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    s.live()?;
    Ok(Json(
        sending::cancel(&s.records, &org, &s.vendor, &id, &read(body)?, &s.actor).await?,
    ))
}

async fn seller_products(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        listings::products_of(&s.records, &org, &s.vendor, &q).await?,
    ))
}

async fn seller_product(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        listings::product(&s.records, &org, &s.vendor, &id).await?,
    ))
}

async fn seller_stock(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    s.live()?;
    let input = read(body)?;
    Ok(Json(
        listings::stock(&s.records, &org, &s.vendor, &id, &input, &s.actor).await?,
    ))
}

#[derive(Deserialize)]
struct OnSale {
    on: bool,
}

async fn seller_on_sale(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    s.live()?;
    let a: OnSale = read(body)?;
    Ok(Json(
        listings::pause(&s.records, &org, &s.vendor, &id, a.on, &s.actor).await?,
    ))
}

async fn seller_lookups(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(listings::lookups(&s.records, &org, &s.vendor).await?))
}

async fn seller_listings(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        listings::list(&s.records, &org, &q, Some(&s.vendor.id)).await?,
    ))
}

async fn seller_listing(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        listings::show(&s.records, &org, &id, Some(&s.vendor.id)).await?,
    ))
}

#[derive(Deserialize)]
struct Ask {
    /// The product to change; left out for a new one.
    product: Option<String>,
    input: Value,
}

async fn seller_ask(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    let a: Ask = read(body)?;
    Ok(Json(
        listings::submit(
            &s.records,
            &org,
            &s.vendor,
            a.product.as_deref(),
            None,
            &a.input,
            &s.actor,
        )
        .await?,
    ))
}

async fn seller_again(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    let a: Ask = read(body)?;
    Ok(Json(
        listings::submit(
            &s.records,
            &org,
            &s.vendor,
            a.product.as_deref(),
            Some(&id),
            &a.input,
            &s.actor,
        )
        .await?,
    ))
}

async fn seller_withdraw(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        listings::withdraw(&s.records, &org, &s.vendor, &id, &s.actor).await?,
    ))
}

async fn seller_places(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(places::list(&s.records, &org, &s.vendor.id).await?))
}

async fn seller_add_place(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        places::save(&s.records, &org, &s.vendor, None, &read(body)?, &s.actor).await?,
    ))
}

async fn seller_save_place(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        places::save(
            &s.records,
            &org,
            &s.vendor,
            Some(&id),
            &read(body)?,
            &s.actor,
        )
        .await?,
    ))
}

async fn seller_delete_place(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        places::delete(&s.records, &org, &s.vendor, &id, &s.actor).await?,
    ))
}

async fn seller_connect(
    State(st): State<AppState>,
    Path((org, which)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    let input: LinkInput = read(body)?;
    Ok(Json(
        super::set_link(&s.records, &org, &s.vendor.id, &which, &input, &s.actor).await?,
    ))
}

async fn seller_removals(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        removal::list(&s.records, &org, &q, Some(&s.vendor.id)).await?,
    ))
}

async fn seller_remove(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        removal::request(&s.records, &org, &s.vendor, &read(body)?, &s.actor).await?,
    ))
}

async fn seller_keep(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        removal::cancel(&s.records, &org, &id, Some(&s.vendor.id), &s.actor).await?,
    ))
}

/* ------------------------------------- staff ------------------------------- */

const SELLERS: &str = "decide about sellers";

async fn all_vendors(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(super::list(&w.records, &org, &q).await?))
}

async fn add_vendor(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    let n: NewSeller = read(body)?;
    Ok(Json(super::add(&w.records, &org, &n, &w.actor).await?))
}

async fn rules(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(super::Rules::of(&w.records, &org).await?.json()))
}

async fn save_rules(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    let r: RulesInput = read(body)?;
    Ok(Json(
        super::save_rules(&w.records, &org, &r, &w.actor).await?,
    ))
}

async fn vendor(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(super::view(&w.records, &org, &id).await?))
}

async fn change_vendor(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    let c: Change = read(body)?;
    Ok(Json(
        super::change(&w.records, &org, &id, &c, &w.actor).await?,
    ))
}

async fn review_vendor(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    let r: Review = read(body)?;
    Ok(Json(
        super::review(&w.records, &org, &id, &r, &w.actor).await?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    email: String,
    add: bool,
}

async fn vendor_login(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    let l: Login = read(body)?;
    Ok(Json(
        super::login(&w.records, &org, &id, &l.email, l.add, &w.actor).await?,
    ))
}

async fn answer_connect(
    State(st): State<AppState>,
    Path((org, id, which)): Path<(String, String, String)>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    let a: LinkAnswer = read(body)?;
    Ok(Json(
        super::answer_link(&w.records, &org, &id, &which, &a, &w.actor).await?,
    ))
}

async fn vendor_orders(
    State(st): State<AppState>,
    Path((org, id)): One,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    super::get(&w.records, &org, &id).await?;
    Ok(Json(orders::list(&w.records, &org, &id, &q, true).await?))
}

async fn all_listings(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(listings::list(&w.records, &org, &q, None).await?))
}

async fn listing(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(listings::show(&w.records, &org, &id, None).await?))
}

async fn review_listing(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    Ok(Json(
        listings::decide(&w.records, &org, &id, &read(body)?, &w.actor).await?,
    ))
}

async fn all_places(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(places::queue(&w.records, &org, &q).await?))
}

async fn review_place(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    Ok(Json(
        places::decide(&w.records, &org, &id, &read(body)?, &w.actor).await?,
    ))
}

async fn all_removals(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(removal::list(&w.records, &org, &q, None).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    vendor: String,
    #[serde(default)]
    product: Option<String>,
    reason: String,
}

async fn start_removal(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    let s: Start = read(body)?;
    let v = super::get(&w.records, &org, &s.vendor).await?;
    let ask = removal::Ask {
        product: s.product,
        reason: s.reason,
    };
    Ok(Json(
        removal::request(&w.records, &org, &v, &ask, &w.actor).await?,
    ))
}

async fn review_removal(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    Ok(Json(
        removal::decide(&w.records, &org, &id, &read(body)?, &w.actor).await?,
    ))
}

async fn cancel_removal(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    Ok(Json(
        removal::cancel(&w.records, &org, &id, None, &w.actor).await?,
    ))
}

async fn all_offers(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(offers::list(&w.records, &org).await?))
}

async fn add_offer(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("change the commission offers")?;
    Ok(Json(
        offers::save(&w.records, &org, None, &read(body)?, &w.actor).await?,
    ))
}

async fn save_offer(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("change the commission offers")?;
    Ok(Json(
        offers::save(&w.records, &org, Some(&id), &read(body)?, &w.actor).await?,
    ))
}

async fn delete_offer(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("change the commission offers")?;
    Ok(Json(offers::delete(&w.records, &org, &id, &w.actor).await?))
}

/* ------------------------------------ payouts ------------------------------ */

#[derive(Deserialize, Default)]
#[serde(default)]
struct Until {
    until: String,
}

async fn vendor_owed(
    State(st): State<AppState>,
    Path((org, id)): One,
    Query(q): Query<Until>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(payouts::owed(&w.records, &org, &id, &q.until).await?))
}

async fn pay_vendor(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    Ok(Json(
        payouts::create(&w.records, &org, &id, &read(body)?, &w.actor).await?,
    ))
}

async fn all_payouts(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(payouts::list(&w.records, &org, &q, None).await?))
}

async fn payout(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(payouts::show(&w.records, &org, &id, None).await?))
}

async fn mark_payout(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    Ok(Json(
        payouts::mark(&w.records, &org, &id, &read(body)?, &w.actor).await?,
    ))
}

async fn seller_owed(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        payouts::owed(&s.records, &org, &s.vendor.id, "").await?,
    ))
}

async fn seller_payouts(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        payouts::list(&s.records, &org, &q, Some(&s.vendor.id)).await?,
    ))
}

async fn seller_payout(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(
        payouts::show(&s.records, &org, &id, Some(&s.vendor.id)).await?,
    ))
}

async fn vendor_bank(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    super::view(&w.records, &org, &id).await?;
    Ok(Json(bank::show(&w.records, &org, &id).await?))
}

async fn check_vendor_bank(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(SELLERS)?;
    super::view(&w.records, &org, &id).await?;
    let input: bank::NewBank = read(body)?;
    Ok(Json(
        bank::save(&w.records, &org, &id, &input, &w.actor.email).await?,
    ))
}

async fn seller_bank(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    Ok(Json(bank::show(&s.records, &org, &s.vendor.id).await?))
}

async fn check_seller_bank(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let s = Seller::of(&st, &h, &org).await?;
    let input: bank::NewBank = read(body)?;
    Ok(Json(
        bank::save(&s.records, &org, &s.vendor.id, &input, &s.actor.email).await?,
    ))
}
