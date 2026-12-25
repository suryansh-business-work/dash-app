//! The shop's phone app as server-driven UI (`sdui/README.md`): `GET /api/public/shop/{org}/me/screens/{route}` for
//! whoever signed in at the Customers portal. The screens are `home`, `products`, `products/{category}`,
//! `product/{address}`, `cart`, `checkout`, `checkout/{rate}`, `addresses`, `orders`, `orders/{page}`,
//! `order/{number}`, `again/{number}`, `returns`, `returns/{page}`, `return/{number}` and `saved`. The app's profile screen comes from the Customers portal.
//!
//! The buttons call the same addresses as the shop page. The cart and the saved products have their own (`me/cart`), one
//! step at a time, because the app keeps nothing itself; so have an order once more (`me/again`), the photo of a return
//! and the invoice as a file.

mod again;
mod browse;
mod buy;
mod orders;
mod paper;

use super::account::signed;
use super::{Answer, read};
use crate::bags;
use crate::settings::Settings;
use crate::tx::Stored;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use dashapp_sdui::ui::image;
use dashapp_sdui::{Action, Node, tone};
use portal_engine::calendar::day_name;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::money::money;
use portal_engine::records::Records;
use serde_json::{Value, json};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/public/shop/{org}/me/screens/{*route}", get(screen))
        .route("/public/shop/{org}/me/products", get(browse::list))
        .route("/public/shop/{org}/me/cart", post(cart))
        .route("/public/shop/{org}/me/again", post(again::put))
        .route(
            "/public/shop/{org}/me/orders/{number}/invoice.pdf",
            get(paper::invoice),
        )
}

/// The routes that take a picture from the phone.
pub fn uploads() -> Router<AppState> {
    Router::new().route(
        "/public/shop/{org}/me/orders/{number}/photo",
        post(orders::photo),
    )
}

/// What every screen is made from.
struct Shop<'a> {
    records: &'a Records,
    org: &'a str,
    settings: Settings,
    who: Stored,
    currency: String,
}

impl<'a> Shop<'a> {
    fn new(st: &'a AppState, org: &'a str, settings: Settings, who: Stored) -> Self {
        Self {
            records: &st.records,
            org,
            settings,
            who,
            currency: st.records.currency(org),
        }
    }
}

impl Shop<'_> {
    /// An address of the shop's own API.
    fn url(&self, path: &str) -> String {
        format!("/api/public/shop/{}/{path}", self.org)
    }
    /// The address of a photo of the shop by its id, or nothing.
    fn photo_url(&self, id: &Value) -> Option<String> {
        Some(self.url(&format!("images/{}", id.as_str()?)))
    }
    fn photo(&self, id: &Value, alt: &str) -> Option<Node> {
        Some(image(self.photo_url(id)?, alt).set("ratio", 1.0))
    }
    /// An amount of an answer as people read it.
    fn cash(&self, amount: &Value) -> String {
        money(amount.as_f64().unwrap_or(0.0), &self.currency)
    }
    /// A step of the cart, and what comes after it.
    fn cart(&self, step: &Value, then: Vec<Action>) -> Action {
        Action::send("POST", self.url("me/cart"), step.clone(), "cart", then)
    }
    /// One more of a variant, and where to go then.
    fn add(&self, variant: &Value, then: Option<&str>) -> Action {
        let mut done = vec![Action::toast("In your cart", tone::SUCCESS)];
        done.extend(then.map(Action::navigate));
        self.cart(&json!({ "add": { "variant": variant } }), done)
    }
}

fn word<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn rows<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map(Vec::as_slice).unwrap_or_default()
}

/// The day of a moment: `24 December 2026`.
fn day(at: &str) -> String {
    day_name(at.get(..10).unwrap_or(at))
}

async fn screen(
    State(st): State<AppState>,
    Path((org, route)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let (settings, who) = signed(&st, &h, &org).await?;
    let shop = Shop::new(&st, &org, settings, who);
    let (name, rest) = route.split_once('/').unwrap_or((&route, ""));
    let screen = match (name, rest) {
        ("home", "") => browse::home(&shop).await?,
        ("products", category) => browse::products(&shop, category).await?,
        ("product", slug) if !slug.is_empty() => browse::product(&shop, slug).await?,
        ("saved", "") => browse::saved(&shop).await?,
        ("cart", "") => buy::cart(&shop).await?,
        ("checkout", rate) => buy::checkout(&shop, rate).await?,
        ("addresses", "") => buy::addresses(&shop).await?,
        ("orders", page) => orders::all(&shop, page).await?,
        ("order", number) if !number.is_empty() => orders::one(&shop, number).await?,
        ("again", number) if !number.is_empty() => again::missing(&shop, number).await?,
        ("returns", page) => orders::returns(&shop, page).await?,
        ("return", number) if !number.is_empty() => orders::send_back(&shop, number).await?,
        _ => return Err(ApiError::not_found("No such screen.")),
    };
    let checked = screen.checked().map_err(|e| ApiError::internal(&e))?;
    Ok(Json(checked))
}

/// One step of the cart.
async fn cart(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let (_, who) = signed(&st, &h, &org).await?;
    let step: bags::Step = read(body)?;
    bags::step(&st.records, &org, who.id(), &step).await?;
    Ok(Json(json!({ "ok": true })))
}

/// The number of a page in a route: the first one when it says nothing.
fn page_of(text: &str) -> ApiResult<i64> {
    match text {
        "" => Ok(1),
        t => match t.parse() {
            Ok(n) if (1..=10_000).contains(&n) => Ok(n),
            _ => Err(ApiError::not_found("No such screen.")),
        },
    }
}
