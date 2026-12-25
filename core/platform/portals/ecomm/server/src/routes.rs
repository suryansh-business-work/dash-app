//! The shop's API (under /api/o/{org}/shop, behind the engine's write guard). Whoever may open the portal runs the
//! shop: catalogue, stock, orders and returns. What gives money or points away, deletes, or changes how the shop
//! works is for the organization's owners and admins.

use crate::activity;
use crate::ai;
use crate::alerts;
use crate::bulk;
use crate::carts;
use crate::collections;
use crate::coupons;
use crate::credit;
use crate::customers;
use crate::dashboard::{self, Query as DashboardQuery};
use crate::giftcards;
use crate::menus;
use crate::online;
use crate::orders::{self, steps};
use crate::own::Find;
use crate::parcels::{self, Act, back, desk, gift, packs::At};
use crate::pictures;
use crate::postcodes;
use crate::products;
use crate::referrals;
use crate::remittances;
use crate::returns;
use crate::reviews;
use crate::sections;
use crate::settings::{Patch, Settings};
use crate::stock::{self, LevelQuery};
use crate::store;
use crate::subscriptions;
use crate::tx;
use crate::util::managers_only;
use crate::warehouses;
use crate::{team, vendors};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::{AppState, limited};
use portal_engine::records::{Actor, Records};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/shop/dashboard", get(show_dashboard))
        .route("/o/{org}/shop/settings", get(settings).put(save_settings))
        .route(
            "/o/{org}/shop/sections/{page}",
            get(page_sections).put(save_page_sections),
        )
        .route(
            "/o/{org}/shop/sections/{page}/preview",
            post(preview_sections),
        )
        .route("/o/{org}/shop/places", get(all_places))
        .route("/o/{org}/shop/pages/write", post(write_page))
        .route("/o/{org}/shop/gift-cards/print", post(print_cards))
        .route("/o/{org}/shop/menus", get(own_links).put(save_own_links))
        .route("/o/{org}/shop/pictures/{id}", get(section_picture))
        .route("/o/{org}/shop/products", post(create_product))
        .route("/o/{org}/shop/products/status", post(product_status))
        .route("/o/{org}/shop/products/bulk", post(change_products))
        .route(
            "/o/{org}/shop/parcels",
            get(parcel_file).post(import_parcels),
        )
        .route("/o/{org}/shop/collections", post(create_collection))
        .route(
            "/o/{org}/shop/collections/preview",
            post(preview_collection),
        )
        .route(
            "/o/{org}/shop/collections/{id}",
            get(collection)
                .put(save_collection)
                .delete(delete_collection),
        )
        .route("/o/{org}/shop/alerts/send", post(send_alerts))
        .route(
            "/o/{org}/shop/products/{id}",
            get(product).put(save_product).delete(delete_product),
        )
        .route(
            "/o/{org}/shop/products/{id}/activity",
            get(product_activity),
        )
        .route(
            "/o/{org}/shop/products/{id}/duplicate",
            post(duplicate_product),
        )
        .route("/o/{org}/shop/products/{id}/describe", post(describe))
        .route("/o/{org}/shop/stock", get(levels).post(adjust_stock))
        .route("/o/{org}/shop/orders", post(place_order))
        .route("/o/{org}/shop/orders/quote", post(quote))
        .route("/o/{org}/shop/orders/{id}", get(order).put(change_order))
        .route("/o/{org}/shop/orders/{id}/quote", post(quote_change))
        .route("/o/{org}/shop/orders/{id}/contact", post(contact))
        .route("/o/{org}/shop/orders/{id}/status", post(order_status))
        .route("/o/{org}/shop/orders/{id}/payments", post(pay))
        .route("/o/{org}/shop/orders/{id}/refunds", post(refund))
        .route("/o/{org}/shop/orders/{id}/cancel", post(cancel))
        .route("/o/{org}/shop/orders/{id}/notes", post(add_note))
        .route("/o/{org}/shop/orders/{id}/parcel/{what}", post(parcel_step))
        .route(
            "/o/{org}/shop/warehouses",
            get(all_warehouses).post(add_warehouse),
        )
        .route(
            "/o/{org}/shop/warehouses/{id}",
            put(save_warehouse).delete(delete_warehouse),
        )
        .route(
            "/o/{org}/shop/warehouses/{id}/register",
            post(register_warehouse),
        )
        .route("/o/{org}/shop/shipping", get(needs))
        .route("/o/{org}/shop/shipping/{what}", post(many_orders))
        .route("/o/{org}/shop/online", get(online_payments))
        .route("/o/{org}/shop/online/{id}", get(online_payment))
        .route("/o/{org}/shop/online/{id}/check", post(check_online))
        .route("/o/{org}/shop/online/{id}/retry", post(retry_online))
        .route("/o/{org}/shop/cod", get(cod_ledger))
        .route("/o/{org}/shop/cod/payouts", get(payouts).post(add_payout))
        .route("/o/{org}/shop/returns", post(open_return))
        .route("/o/{org}/shop/returns/{id}", get(show_return))
        .route("/o/{org}/shop/returns/{id}/status", post(return_status))
        .route("/o/{org}/shop/returns/{id}/refund", post(refund_return))
        .route(
            "/o/{org}/shop/returns/{id}/parcel/{what}",
            post(return_parcel),
        )
        .route("/o/{org}/shop/customers", post(create_customer))
        .route(
            "/o/{org}/shop/customers/{id}",
            get(customer).put(save_customer).delete(delete_customer),
        )
        .route("/o/{org}/shop/reviews", post(add_review))
        .route(
            "/o/{org}/shop/reviews/{id}",
            post(moderate).delete(delete_review),
        )
        .route("/o/{org}/shop/loyalty", get(loyalty).post(adjust_points))
        .route("/o/{org}/shop/credit", get(credit_log).post(adjust_credit))
        .route("/o/{org}/shop/gift-cards", get(gift_cards).post(give_cards))
        .route("/o/{org}/shop/gift-cards/{id}", get(gift_card))
        .route("/o/{org}/shop/gift-cards/{id}/payment", post(pay_card))
        .route("/o/{org}/shop/gift-cards/{id}/send", post(resend_card))
        .route("/o/{org}/shop/gift-cards/{id}/cancel", post(cancel_card))
        .route("/o/{org}/shop/gift-card-orders", get(gift_orders))
        .route("/o/{org}/shop/gift-card-orders/{id}", get(gift_order))
        .route(
            "/o/{org}/shop/gift-card-orders/{id}/resend",
            post(resend_gift_order),
        )
        .route(
            "/o/{org}/shop/gift-card-orders/{id}/parcel/{what}",
            post(gift_parcel),
        )
        .route("/o/{org}/shop/referrals", get(referral_report))
        .route("/o/{org}/shop/coupons/{id}", get(coupon).put(save_coupon))
        .route("/o/{org}/shop/subscriptions", get(all_subscriptions))
        .route(
            "/o/{org}/shop/subscriptions/{id}",
            get(subscription).post(change_subscription),
        )
        .route("/o/{org}/shop/carts", get(all_carts))
        .route("/o/{org}/shop/carts/{id}/remind", post(remind_cart))
        .route(
            "/o/{org}/shop/postcodes",
            get(all_postcodes).post(save_postcodes),
        )
        .route("/o/{org}/shop/postcodes/delete", post(delete_postcodes))
        .route("/o/{org}/shop/postcodes/import", post(import_postcodes))
        .route("/o/{org}/shop/postcodes/suggest", post(suggest_postcodes))
        .route("/o/{org}/shop/test-orders/delete", post(clear_tests))
}

/// Who asks, in which organization.
pub(crate) struct Staff {
    pub(crate) records: Records,
    pub(crate) actor: Actor,
    /// An owner or admin of the organization (or of the platform), or a store manager.
    pub(crate) manager: bool,
    /// Owner or admin of the organization (or of the platform).
    pub(crate) admin: bool,
}

impl Staff {
    pub(crate) async fn of(st: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Self> {
        let (user, access) = st.org(headers, org).await?;
        let admin = !limited(&user, &access);
        let mut manager = admin;
        if !admin {
            if vendors::of_login(&st.records, org, &user.email)
                .await?
                .is_some()
            {
                return Err(ApiError::forbidden(
                    "This account belongs to a seller. Open the seller pages.",
                ));
            }
            manager = team::is_manager(&st.records, org, &user.email).await?;
        }
        Ok(Self {
            records: st.records.clone(),
            manager,
            admin,
            actor: Actor::person(&user.email),
        })
    }
    pub(crate) fn must_manage(&self, what: &str) -> ApiResult<()> {
        if self.manager {
            Ok(())
        } else {
            Err(managers_only(what))
        }
    }
    pub(crate) fn must_admin(&self, what: &str) -> ApiResult<()> {
        if self.admin {
            Ok(())
        } else {
            Err(managers_only(what))
        }
    }
}

/// The JSON body as `T`, or 400 saying what is wrong with it.
fn read<T: DeserializeOwned>(body: Value) -> ApiResult<T> {
    serde_json::from_value(body)
        .map_err(|e| ApiError::bad_request(format!("The request is not right: {e}.")))
}

type One = Path<(String, String)>;

async fn show_dashboard(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<DashboardQuery>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(dashboard::dashboard(&w.records, &org, &q).await?))
}

async fn settings(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(Settings::of(&w.records, &org).await?.json()))
}

async fn save_settings(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("change the shop settings")?;
    let patch: Patch = read(body)?;
    Ok(Json(
        change_settings(&w.records, &org, patch, &w.actor).await?,
    ))
}

/// Saves the settings; a new low-stock level counts for every product at once.
pub async fn change_settings(
    records: &Records,
    org: &str,
    patch: Patch,
    actor: &Actor,
) -> ApiResult<Value> {
    let before = Settings::of(records, org).await?;
    let after = Settings::save(records, org, patch, &actor.email).await?;
    if after.low_stock_at != before.low_stock_at {
        products::new_low_level(records, org, actor).await?;
    }
    Ok(after.json())
}

async fn page_sections(State(st): State<AppState>, Path((org, page)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(sections::view(&w.records, &org, &page).await?))
}

async fn save_page_sections(
    State(st): State<AppState>,
    Path((org, page)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("arrange the shop's pages")?;
    let out = sections::save(&w.records, &org, &page, &read(body)?, &w.actor).await?;
    Ok(Json(out))
}

/// What sections would show, before they are saved. Nothing is kept.
async fn preview_sections(
    State(st): State<AppState>,
    Path((org, _)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let input: sections::Input = read(body)?;
    let all = sections::all_checked(&input.sections)?;
    let settings = Settings::of(&w.records, &org).await?;
    let shown = store::sections::shown(&w.records, &org, &settings, &all).await?;
    Ok(Json(json!({ "sections": shown })))
}

async fn own_links(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(menus::view(&w.records, &org).await?))
}

async fn save_own_links(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("change the shop's links")?;
    let out = menus::save(&w.records, &org, &read(body)?, &w.actor).await?;
    Ok(Json(out))
}

/// Where a link in the shop can lead.
async fn all_places(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(store::sections::places(&w.records, &org).await?))
}

/// A picture of a section, also one that was only just uploaded.
async fn section_picture(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
) -> ApiResult<Response> {
    let w = Staff::of(&st, &h, &org).await?;
    let missing = || ApiError::not_found("No such image.");
    if let Some(mime) = pictures::kind(&w.records, &org, &id).await? {
        return Ok(store::sent(pictures::bucket(&w.records), id, &mime).await?);
    }
    let found = files::lookup(&w.records.db, &org, std::slice::from_ref(&id)).await?;
    let meta = found.get(&id).filter(|m| m.mime.starts_with("image/"));
    let mime = meta.ok_or_else(missing)?.mime.clone();
    Ok(store::sent(files::bucket(&w.records.db), id, &mime).await?)
}

async fn create_product(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let p = products::save(&w.records, &org, None, &read(body)?, &w.actor).await?;
    Ok(Json(products::view(&w.records, &org, &p).await?))
}

async fn product(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(full_product(&w.records, &org, &id).await?))
}

async fn product_activity(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(activity::of(&w.records, &org, &id).await?))
}

/// A product with its sales of the last 30 days.
pub async fn full_product(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let p = tx::read(records, org, products::MODULE, id, products::MISSING).await?;
    let mut out = products::view(records, org, &p).await?;
    out["recent"] = orders::sales_of(records, org, id).await?;
    Ok(out)
}

async fn save_product(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let p = products::save(&w.records, &org, Some(&id), &read(body)?, &w.actor).await?;
    Ok(Json(products::view(&w.records, &org, &p).await?))
}

async fn delete_product(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("delete products")?;
    products::delete(&w.records, &org, &id, &w.actor).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn duplicate_product(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let p = products::duplicate(&w.records, &org, &id, &w.actor).await?;
    Ok(Json(products::view(&w.records, &org, &p).await?))
}

#[derive(Deserialize)]
struct StatusBody {
    ids: Vec<String>,
    status: String,
}

async fn product_status(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let b: StatusBody = read(body)?;
    let results = products::set_status(&w.records, &org, &b.ids, &b.status, &w.actor).await?;
    Ok(Json(json!({ "results": results })))
}

async fn change_products(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let results = bulk::set(&w.records, &org, &read(body)?, &w.actor).await?;
    Ok(Json(json!({ "results": results })))
}

/// Every variant's parcel as a CSV file.
async fn parcel_file(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> ApiResult<impl IntoResponse> {
    let w = Staff::of(&st, &h, &org).await?;
    let csv = bulk::export(&w.records, &org).await?;
    let names = [
        (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"parcels.csv\"",
        ),
        (header::CACHE_CONTROL, "no-store"),
    ];
    Ok((names, csv))
}

#[derive(Deserialize)]
struct CsvBody {
    csv: String,
}

async fn import_parcels(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let b: CsvBody = read(body)?;
    Ok(Json(
        bulk::import(&w.records, &org, &b.csv, &w.actor).await?,
    ))
}

async fn create_collection(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let c = collections::save(&w.records, &org, None, &read(body)?, &w.actor).await?;
    Ok(Json(collections::view(&w.records, &org, &c).await?))
}

async fn preview_collection(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(
        collections::preview(&w.records, &org, &read(body)?).await?,
    ))
}

async fn collection(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let missing = collections::MISSING;
    let c = tx::read(&w.records, &org, collections::MODULE, &id, missing).await?;
    Ok(Json(collections::view(&w.records, &org, &c).await?))
}

async fn save_collection(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let c = collections::save(&w.records, &org, Some(&id), &read(body)?, &w.actor).await?;
    Ok(Json(collections::view(&w.records, &org, &c).await?))
}

async fn delete_collection(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    collections::delete(&w.records, &org, &id, &w.actor).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct AlertBody {
    product: Option<String>,
}

/// Emails those who wait for something that is back, now instead of within the next minutes.
async fn send_alerts(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let b: AlertBody = read(body)?;
    let sent = alerts::send(&w.records, &org, b.product.as_deref(), &w.actor).await?;
    Ok(Json(json!({ "sent": sent })))
}

#[derive(Deserialize)]
struct DescribeBody {
    #[serde(default)]
    notes: String,
}

async fn describe(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let b: DescribeBody = read(body)?;
    let t = ai::describe(&w.records, &org, &id, &b.notes, &w.actor.email).await?;
    Ok(Json(json!(t)))
}

async fn write_page(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let made = ai::write_page(&w.records, &org, &read(body)?, &w.actor).await?;
    Ok(Json(json!(made)))
}

async fn levels(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<LevelQuery>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(stock::levels(&w.records, &org, &q).await?))
}

async fn adjust_stock(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let lines = stock::adjust(&w.records, &org, &read(body)?, &w.actor).await?;
    Ok(Json(json!({ "lines": lines })))
}

async fn place_order(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let o = orders::place(&w.records, &org, &read(body)?, &w.actor).await?;
    Ok(Json(orders::view(&w.records, &org, &o).await?))
}

async fn quote(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(
        orders::quote(&w.records, &org, &read(body)?, None).await?,
    ))
}

async fn quote_change(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(
        orders::quote(&w.records, &org, &read(body)?, Some(&id)).await?,
    ))
}

async fn order(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let o = orders::find(&w.records, &org, &id).await?;
    Ok(Json(orders::view(&w.records, &org, &o).await?))
}

async fn change_order(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let o = orders::change(&w.records, &org, &id, &read(body)?, &w.actor).await?;
    Ok(Json(orders::view(&w.records, &org, &o).await?))
}

async fn contact(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let o = orders::contact(&w.records, &org, &id, &read(body)?, &w.actor).await?;
    Ok(Json(orders::view(&w.records, &org, &o).await?))
}

async fn order_status(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let o = steps::step(&w.records, &org, &id, &read(body)?, &w.actor).await?;
    Ok(Json(orders::view(&w.records, &org, &o).await?))
}

async fn pay(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let o = steps::pay(&w.records, &org, &id, &read(body)?, &w.actor).await?;
    Ok(Json(orders::view(&w.records, &org, &o).await?))
}

async fn refund(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("give money back")?;
    let o = steps::refund(&w.records, &org, &id, &read(body)?, &w.actor).await?;
    Ok(Json(orders::view(&w.records, &org, &o).await?))
}

async fn cancel(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let b: steps::Cancel = read(body)?;
    if b.refund.is_some() {
        w.must_manage("give money back")?;
    }
    let o = steps::cancel(&w.records, &org, &id, &b, &w.actor).await?;
    Ok(Json(orders::view(&w.records, &org, &o).await?))
}

#[derive(Deserialize)]
struct NoteBody {
    note: String,
}

async fn add_note(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let b: NoteBody = read(body)?;
    let o = orders::note(&w.records, &org, &id, &b.note, &w.actor).await?;
    Ok(Json(orders::view(&w.records, &org, &o).await?))
}

async fn parcel_step(
    State(st): State<AppState>,
    Path((org, id, what)): Path<(String, String, String)>,
    Query(At { n }): Query<At>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let (records, actor) = (&w.records, &w.actor);
    let act = async |what| {
        let none = parcels::Tell::default();
        parcels::act(records, &org, (&id, n), what, &none, actor).await
    };
    let answer =
        async |what| parcels::act(records, &org, (&id, n), what, &read(body.clone())?, actor).await;
    let o = match what.as_str() {
        "rates" => parcels::rates(records, &org, &id, n, &read(body.clone())?, actor).await?,
        "book" => parcels::book(records, &org, &id, n, &read(body.clone())?, actor).await?,
        "label" => act(Act::Label).await?,
        "track" => act(Act::Track).await?,
        "cancel" => act(Act::Cancel).await?,
        "retry" => answer(Act::Retry).await?,
        "return" => answer(Act::Return).await?,
        "done" => parcels::settle(records, &org, (&id, n), &read(body.clone())?, actor).await?,
        _ => return Err(ApiError::not_found("There is no such step.")),
    };
    Ok(Json(orders::view(records, &org, &o).await?))
}

async fn all_warehouses(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(warehouses::list(&w.records, &org).await?))
}

const HOUSES: &str = "change the warehouses";

async fn add_warehouse(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(HOUSES)?;
    let saved = warehouses::save(&w.records, &org, None, &read(body)?, &w.actor).await?;
    Ok(Json(saved))
}

async fn save_warehouse(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(HOUSES)?;
    let saved = warehouses::save(&w.records, &org, Some(&id), &read(body)?, &w.actor).await?;
    Ok(Json(saved))
}

async fn delete_warehouse(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(HOUSES)?;
    Ok(Json(
        warehouses::delete(&w.records, &org, &id, &w.actor).await?,
    ))
}

async fn register_warehouse(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(HOUSES)?;
    Ok(Json(
        warehouses::register(&w.records, &org, &id, &w.actor).await?,
    ))
}

async fn needs(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(desk::needs(&w.records, &org, &q).await?))
}

async fn many_orders(
    State(st): State<AppState>,
    Path((org, what)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let (records, many) = (&w.records, read(body)?);
    let results = match what.as_str() {
        "book" => desk::send_out(records, &org, &many, &w.actor).await?,
        "labels" => desk::labels(records, &org, &many, &w.actor).await?,
        "papers" => return Ok(Json(desk::papers(records, &org, &many).await?)),
        _ => return Err(ApiError::not_found("There is no such step.")),
    };
    Ok(Json(json!({ "results": results })))
}

async fn cod_ledger(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<remittances::Query>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(remittances::ledger(&w.records, &org, &q).await?))
}

async fn payouts(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(remittances::list(&w.records, &org, &q).await?))
}

async fn add_payout(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(
        remittances::record(&w.records, &org, &read(body)?, &w.actor).await?,
    ))
}

async fn open_return(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let r = returns::open(&w.records, &org, &read(body)?, w.manager, &w.actor).await?;
    Ok(Json(returns::view(&w.records, &org, &r).await?))
}

async fn show_return(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let r = tx::read(&w.records, &org, returns::MODULE, &id, returns::MISSING).await?;
    Ok(Json(returns::view(&w.records, &org, &r).await?))
}

async fn return_status(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let r = returns::step(&w.records, &org, &id, &read(body)?, &w.actor).await?;
    Ok(Json(returns::view(&w.records, &org, &r).await?))
}

/// The courier that fetches a return.
async fn return_parcel(
    State(st): State<AppState>,
    Path((org, id, what)): Path<(String, String, String)>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let (records, actor) = (&w.records, &w.actor);
    let r = match what.as_str() {
        "rates" => back::rates(records, &org, &id, &read(body)?, actor).await?,
        "book" => back::book(records, &org, &id, &read(body)?, actor).await?,
        "label" => back::act(records, &org, &id, Act::Label, actor).await?,
        "track" => back::act(records, &org, &id, Act::Track, actor).await?,
        "cancel" => back::act(records, &org, &id, Act::Cancel, actor).await?,
        _ => return Err(ApiError::not_found("There is no such step.")),
    };
    Ok(Json(returns::view(records, &org, &r).await?))
}

async fn refund_return(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("give money back")?;
    let r = returns::refund(&w.records, &org, &id, &read(body)?, &w.actor).await?;
    Ok(Json(returns::view(&w.records, &org, &r).await?))
}

async fn create_customer(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let c = customers::save(&w.records, &org, None, &read(body)?, &w.actor).await?;
    Ok(Json(c.view.json()))
}

async fn customer(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(customers::view(&w.records, &org, &id).await?))
}

async fn save_customer(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let c = customers::save(&w.records, &org, Some(&id), &read(body)?, &w.actor).await?;
    Ok(Json(c.view.json()))
}

async fn delete_customer(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("delete customers")?;
    customers::delete(&w.records, &org, &id, &w.actor).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn add_review(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let r = reviews::add(&w.records, &org, &read(body)?, &w.actor).await?;
    Ok(Json(r.view.json()))
}

async fn moderate(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let r = reviews::moderate(&w.records, &org, &id, &read(body)?, &w.actor).await?;
    Ok(Json(r.view.json()))
}

async fn delete_review(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("delete reviews")?;
    reviews::delete(&w.records, &org, &id, &w.actor).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn loyalty(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(customers::loyalty(&w.records, &org).await?))
}

async fn adjust_points(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("give or take points")?;
    Ok(Json(
        customers::adjust(&w.records, &org, &read(body)?, &w.actor).await?,
    ))
}

async fn credit_log(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(credit::list(&w.records, &org, &q).await?))
}

async fn adjust_credit(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("give or take store credit")?;
    Ok(Json(
        credit::adjust(&w.records, &org, &read(body)?, &w.actor).await?,
    ))
}

async fn gift_cards(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(giftcards::list(&w.records, &org, &q).await?))
}

async fn give_cards(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("make gift cards")?;
    let made = giftcards::give(&w.records, &org, &read(body)?, &w.actor).await?;
    Ok(Json(json!({ "cards": made })))
}

async fn print_cards(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("print gift cards")?;
    let made = giftcards::print(&w.records, &org, &read(body)?, &w.actor).await?;
    Ok(Json(made))
}

async fn gift_card(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(giftcards::view(&w.records, &org, &id).await?))
}

async fn pay_card(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(
        giftcards::pay(&w.records, &org, &id, &read(body)?, &w.actor).await?,
    ))
}

async fn resend_card(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("send gift cards again")?;
    Ok(Json(
        giftcards::resend(&w.records, &org, &id, &read(body)?, &w.actor).await?,
    ))
}

async fn cancel_card(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("cancel gift cards")?;
    Ok(Json(
        giftcards::cancel(&w.records, &org, &id, &read(body)?, &w.actor).await?,
    ))
}

async fn referral_report(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(referrals::report(&w.records, &org, &q).await?))
}

async fn coupon(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(coupons::one(&w.records, &org, &id).await?))
}

async fn save_coupon(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("choose what a coupon counts for")?;
    Ok(Json(
        coupons::set_rules(&w.records, &org, &id, &read(body)?, &w.actor).await?,
    ))
}

async fn all_subscriptions(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(subscriptions::list(&w.records, &org, &q).await?))
}

async fn subscription(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(subscriptions::view(&w.records, &org, &id).await?))
}

async fn change_subscription(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let c: subscriptions::Change = read(body)?;
    Ok(Json(
        subscriptions::change(&w.records, &org, None, &id, &c, &w.actor).await?,
    ))
}

async fn all_carts(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(carts::list(&w.records, &org, &q).await?))
}

async fn remind_cart(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(carts::remind(&w.records, &org, &id, &w.actor).await?))
}

async fn all_postcodes(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(postcodes::list(&w.records, &org, &q).await?))
}

const POSTCODES: &str = "change where the shop delivers";

#[derive(Deserialize)]
struct PostcodesBody {
    list: Vec<postcodes::Input>,
}

async fn save_postcodes(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(POSTCODES)?;
    let b: PostcodesBody = read(body)?;
    Ok(Json(
        postcodes::save(&w.records, &org, &b.list, &w.actor.email).await?,
    ))
}

#[derive(Deserialize)]
struct CodesBody {
    codes: Vec<String>,
}

async fn delete_postcodes(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(POSTCODES)?;
    let b: CodesBody = read(body)?;
    let deleted = postcodes::remove(&w.records, &org, &b.codes).await?;
    Ok(Json(json!({ "deleted": deleted })))
}

async fn import_postcodes(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(POSTCODES)?;
    let b: CsvBody = read(body)?;
    Ok(Json(
        postcodes::import(&w.records, &org, &b.csv, &w.actor.email).await?,
    ))
}

async fn suggest_postcodes(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage(POSTCODES)?;
    Ok(Json(
        postcodes::suggest(&w.records, &org, &read(body)?, &w.actor.email).await?,
    ))
}

async fn online_payments(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(online::list(&w.records, &org, &q).await?))
}

async fn online_payment(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(online::view(&w.records, &org, &id).await?))
}

async fn check_online(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(
        online::ask_again(&w.records, &org, &id, &w.actor).await?,
    ))
}

async fn retry_online(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("give money back")?;
    Ok(Json(online::retry(&w.records, &org, &id, &w.actor).await?))
}

async fn clear_tests(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("delete test orders")?;
    let deleted = orders::clear_tests(&w.records, &org, &w.actor).await?;
    Ok(Json(json!({ "deleted": deleted })))
}

async fn gift_orders(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(giftcards::desk::list(&w.records, &org, &q).await?))
}

async fn gift_order(State(st): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    Ok(Json(giftcards::desk::view(&w.records, &org, &id).await?))
}

/// A step of the parcel that brings the cards on paper to somebody.
async fn gift_parcel(
    State(st): State<AppState>,
    Path((org, id, what)): Path<(String, String, String)>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    let (records, actor) = (&w.records, &w.actor);
    match what.as_str() {
        "rates" => gift::rates(records, &org, &id, &read(body)?, actor).await?,
        "book" => gift::book(records, &org, &id, &read(body)?, actor).await?,
        "label" => gift::act(records, &org, &id, Act::Label, actor).await?,
        "track" => gift::act(records, &org, &id, Act::Track, actor).await?,
        "cancel" => gift::act(records, &org, &id, Act::Cancel, actor).await?,
        _ => return Err(ApiError::not_found("There is no such step.")),
    }
    Ok(Json(giftcards::desk::view(records, &org, &id).await?))
}

async fn resend_gift_order(
    State(st): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
) -> Answer {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_manage("send gift cards again")?;
    Ok(Json(
        giftcards::desk::resend(&w.records, &org, &id, &w.actor).await?,
    ))
}
