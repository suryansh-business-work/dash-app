//! What the app shows of the shop: its first screen, the lists of products and one product.

use super::{Shop, rows, word};
use crate::collections::with_below;
use crate::notices::shop_name;
use crate::products::{Detail, MODULE};
use crate::store::account::signed;
use crate::store::{Answer, active, catalogue, video};
use crate::tx::Stored;
use crate::util::{int, opt, s, yes};
use crate::{bags, credit, money, orders};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use dashapp_sdui::ui::{
    badge, banner, button, card, column, empty, filter, grid, key_values, kpi, list as rows_of,
    row, search, section, select, submit, text, text_field,
};
use dashapp_sdui::{Action, Badge, ListItem, Node, Screen, list_page, pairs, signal, tone};
use mongodb::bson::{Bson, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

/// The orders of a list.
const SORTS: [(&str, &str); 4] = [
    ("new", "Newest"),
    ("popular", "Bestsellers"),
    ("price", "Lowest price"),
    ("price-desc", "Highest price"),
];
const MOST: i64 = 50;

fn price(shop: &Shop<'_>, p: &Value) -> String {
    let price = shop.cash(&p["price"]);
    if p["from"] == true {
        format!("From {price}")
    } else {
        price
    }
}

/// A product in a row of the first screen.
fn tile(shop: &Shop<'_>, p: &Value) -> Node {
    let mut parts = Vec::from_iter(shop.photo(&p["image"], word(p, "name")));
    parts.extend([text(word(p, "name"), "label"), text(price(shop, p), "body")]);
    let open = Action::navigate(format!("product/{}", word(p, "slug")));
    let mut buttons = vec![button("Open", "text", vec![open])];
    if p["soldOut"] == true {
        parts.push(badge("Sold out", tone::NEUTRAL));
    } else if p["variant"].is_string() {
        let add = shop.add(&p["variant"], None);
        buttons.push(button("Add", "secondary", vec![add]).set("busy", "cart.busy"));
    }
    parts.push(row(buttons));
    card(None, parts)
}

/// The photos of a product: the first one large, the others small under it.
fn photos(shop: &Shop<'_>, name: &str, all: &Value) -> Vec<Node> {
    let ids = all.as_array().map_or(&[][..], Vec::as_slice);
    let mut found = ids.iter().filter_map(|i| shop.photo(&i["id"], name));
    let mut out = Vec::from_iter(found.next());
    let more: Vec<Node> = found.take(8).collect();
    if !more.is_empty() {
        out.push(grid(100, more));
    }
    out
}

/// Orders on their way, one line each.
async fn coming(shop: &Shop<'_>) -> ApiResult<Vec<Node>> {
    let filter = doc! {
        "orgId": shop.org, "deletedAt": Bson::Null, "values.customer": shop.who.id(),
        "values.status": { "$nin": ["delivered", "cancelled"] },
    };
    let coll = shop.records.coll(orders::MODULE);
    let mut found = coll
        .find(filter)
        .sort(doc! { "createdAt": -1 })
        .limit(3)
        .await?;
    let mut out = Vec::new();
    while found.advance().await? {
        let o = RecordView::from_doc(&found.deserialize_current()?);
        let number = s(&o.values, "number");
        let open = Action::navigate(format!("order/{number}"));
        out.push(row([
            text(number, "label"),
            super::orders::status(shop, s(&o.values, "status")),
            button("Open", "text", vec![open]),
        ]));
    }
    Ok(out)
}

pub async fn home(shop: &Shop<'_>) -> ApiResult<Screen> {
    let name = shop_name(shop.records, shop.org, &shop.settings).await?;
    let v = shop.who.values();
    let mut parts = vec![text(format!("Hello {}", s(v, "name")), "title")];
    if !shop.settings.page.announcement.is_empty() {
        parts.push(banner(&shop.settings.page.announcement, tone::INFO));
    }
    if !shop.settings.open {
        let closed = "The shop takes no orders at the moment.";
        parts.push(banner(closed, tone::WARNING));
    }
    let all = vec![Action::navigate("products")];
    parts.push(button("Find a product", "primary", all));
    let mut figures = Vec::new();
    let there = credit::of(&shop.who)?;
    if there > 0 {
        let shown = money::shown(there, &shop.currency);
        figures.push(kpi("Store credit", shown, None));
    }
    if shop.settings.loyalty.on {
        let points = int(v, "points");
        let worth = points.saturating_mul(shop.settings.loyalty.point_value);
        let worth = format!("Worth {}", money::shown(worth, &shop.currency));
        figures.push(kpi("Points", points.to_string(), Some(worth)));
    }
    if !figures.is_empty() {
        parts.push(row(figures));
    }
    let kept = bags::in_app(shop.records, shop.org, shop.who.id()).await?;
    if !kept.saved.is_empty() {
        let open = vec![Action::navigate("saved")];
        parts.push(button("Saved products", "secondary", open));
    }
    let coming = coming(shop).await?;
    if !coming.is_empty() {
        parts.push(section("On their way", coming));
    }
    let categories = active(shop.records, shop.org, "categories").await?;
    let top: Vec<Node> = categories
        .iter()
        .filter(|c| opt(&c.values, "parent").is_none())
        .take(12)
        .map(|c| {
            let open = Action::navigate(format!("products/{}", s(&c.values, "slug")));
            button(s(&c.values, "name"), "secondary", vec![open])
        })
        .collect();
    if !top.is_empty() {
        parts.push(section("Categories", [row(top).set("wrap", true)]));
    }
    let shelves = catalogue::usual(shop.records, shop.org).await?;
    if shelves.is_empty() {
        parts.push(empty("Nothing here yet", "The shop has no products yet."));
    }
    for shelf in &shelves {
        let tiles: Vec<Node> = rows(shelf, "products")
            .iter()
            .map(|p| tile(shop, p))
            .collect();
        parts.push(section(word(shelf, "title"), [grid(150, tiles)]));
    }
    Ok(Screen::new("shop-home", &name, column(parts)).form("cart", &[]))
}

/// A list of products to search in; `category` is the address of one, or empty.
pub async fn products(shop: &Shop<'_>, category: &str) -> ApiResult<Screen> {
    let title = if category.is_empty() {
        "Products".to_owned()
    } else {
        let all = active(shop.records, shop.org, "categories").await?;
        s(&named(&all, category)?.values, "name").to_owned()
    };
    let params =
        json!({ "q": signal("find.q"), "sort": signal("find.sort"), "category": category });
    let none = "No product fits. Try another word.";
    let list = rows_of("products", &shop.url("me/products"), params, none, &[])
        .set("search", search("find.q", "Search products"))
        .set("filters", [filter("find.sort", "Order", &SORTS)]);
    Ok(Screen::new("shop-products", &title, column([list]))
        .state("find.q", "")
        .state("find.sort", ""))
}

fn named<'a>(all: &'a [RecordView], slug: &str) -> ApiResult<&'a RecordView> {
    all.iter()
        .find(|c| s(&c.values, "slug") == slug)
        .ok_or_else(|| ApiError::not_found("There is no such category."))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Asked {
    q: String,
    sort: String,
    category: String,
    page: i64,
    page_size: i64,
}

/// A page of products for the app's list.
pub async fn list(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Asked>,
    h: HeaderMap,
) -> Answer {
    let (settings, who) = signed(&st, &h, &org).await?;
    let records = &st.records;
    let shop = Shop::new(&st, &org, settings, who);
    let mut filter = catalogue::on_sale(&org);
    filter.extend(catalogue::and(catalogue::search(&q.q)));
    if !q.category.is_empty() {
        let all = active(records, &org, "categories").await?;
        let inside = with_below(records, &org, &named(&all, &q.category)?.id).await?;
        filter.insert("values.category", doc! { "$in": inside });
    }
    let mut sort = match q.sort.as_str() {
        "new" => doc! { "createdAt": -1 },
        "price" => doc! { "values.price": 1 },
        "price-desc" => doc! { "values.price": -1 },
        "popular" => doc! { "values.sold": -1 },
        _ => doc! { "values.featured": -1, "values.sold": -1, "createdAt": -1 },
    };
    sort.insert("_id", 1);
    let coll = records.coll(MODULE);
    let total = coll.count_documents(filter.clone()).await?;
    let (page, size) = (q.page.clamp(1, 1000), q.page_size.clamp(1, MOST));
    let mut found = coll
        .find(filter)
        .sort(sort)
        .skip((page - 1).unsigned_abs() * size.unsigned_abs())
        .limit(size)
        .await?;
    let mut items = Vec::new();
    while found.advance().await? {
        let p = Stored::new(found.deserialize_current()?);
        items.push(item(&shop, &catalogue::card(&p, &HashMap::new())?));
    }
    let page = list_page(items, total, page.unsigned_abs(), size.unsigned_abs());
    Ok(Json(page))
}

fn item(shop: &Shop<'_>, p: &Value) -> ListItem {
    ListItem {
        id: word(p, "id").to_owned(),
        title: word(p, "name").to_owned(),
        image: shop.photo_url(&p["image"]),
        subtitle: (p["compareAtPrice"].as_f64().unwrap_or(0.0) > 0.0)
            .then(|| format!("Before {}", shop.cash(&p["compareAtPrice"]))),
        badge: (p["soldOut"] == true).then(|| Badge::new("Sold out", tone::NEUTRAL)),
        trailing: Some(price(shop, p)),
        on_click: vec![Action::navigate(format!("product/{}", word(p, "slug")))],
        ..ListItem::default()
    }
}

/// The products the shopper kept for later, as far as they are still on sale.
pub async fn saved(shop: &Shop<'_>) -> ApiResult<Screen> {
    let kept = bags::in_app(shop.records, shop.org, shop.who.id()).await?;
    let mut filter = catalogue::on_sale(shop.org);
    filter.insert("_id", doc! { "$in": &kept.saved });
    let mut found = shop.records.coll(MODULE).find(filter).await?;
    let mut there = Vec::new();
    while found.advance().await? {
        there.push(Stored::new(found.deserialize_current()?));
    }
    // The latest first, as they were kept.
    there.sort_by_key(|p| kept.saved.iter().position(|id| id == p.id()));
    let mut tiles = Vec::new();
    for p in &there {
        tiles.push(tile(shop, &catalogue::card(p, &HashMap::new())?));
    }
    let root = if tiles.is_empty() {
        let find = vec![Action::navigate("products")];
        column([
            empty("Nothing saved", "What you save for later waits here."),
            button("Find a product", "primary", find),
        ])
    } else {
        column([grid(150, tiles)])
    };
    Ok(Screen::new("shop-saved", "Saved products", root).form("cart", &[]))
}

/// Keeps the product for later, or lets it go.
fn keep(shop: &Shop<'_>, kept: bool, id: &str) -> Node {
    let (label, step) = if kept {
        ("Saved. Remove it", json!({ "drop": { "product": id } }))
    } else {
        ("Save for later", json!({ "save": { "product": id } }))
    };
    let press = vec![shop.cart(&step, vec![Action::Reload])];
    button(label, "text", press).set("busy", "cart.busy")
}

/// Asks for one email when the chosen variant is back.
fn tell_me(shop: &Shop<'_>) -> Node {
    let body = json!({ "variant": signal("cart.variant"), "email": signal("alert.email") });
    let done = vec![Action::toast(
        "You get an email when it is back.",
        tone::SUCCESS,
    )];
    let ask = Action::send("POST", shop.url("alerts"), body, "alert", done);
    let label = "Tell me when it is back";
    card(
        Some("Sold out?"),
        [
            text_field("alert.email", "Email", "alert.errors", "email").set("inputType", "email"),
            button(label, "secondary", vec![ask]).set("busy", "alert.busy"),
        ],
    )
}

/// How a variant is chosen: what it is, its price, and whether it is there.
fn choice(shop: &Shop<'_>, v: &Value) -> (String, String) {
    let left = match (&v["soldOut"], v["left"].as_i64()) {
        (Value::Bool(true), _) => " · sold out".to_owned(),
        (_, Some(n)) => format!(" · {n} left"),
        _ => String::new(),
    };
    let label = format!("{} · {}{left}", word(v, "label"), shop.cash(&v["price"]));
    (word(v, "id").to_owned(), label)
}

pub async fn product(shop: &Shop<'_>, slug: &str) -> ApiResult<Screen> {
    let p = catalogue::by_slug(shop.records, shop.org, slug).await?;
    let v = p.values();
    let d: Detail = p.detail()?;
    crate::activity::seen(shop.records, shop.org, p.id()).await?;
    let on: Vec<Value> = d
        .variants
        .iter()
        .filter(|x| x.active)
        .map(|x| catalogue::variant(x, v, &shop.settings))
        .collect();
    let there = on.iter().find(|x| x["soldOut"] == false);
    let first = there.or(on.first());
    let mut parts = photos(shop, s(v, "name"), &v["images"]);
    parts.push(text(s(v, "name"), "title"));
    if let [only] = on.as_slice() {
        let mut line = vec![text(shop.cash(&only["price"]), "heading")];
        if only["compareAtPrice"].is_number() {
            let before = format!("Before {}", shop.cash(&only["compareAtPrice"]));
            line.push(text(before, "caption"));
        }
        if let Some(n) = only["left"].as_i64() {
            line.push(badge(format!("{n} left"), tone::WARNING));
        }
        parts.push(row(line));
    }
    if int(v, "reviewCount") > 0 {
        let stars = v["rating"].as_f64().unwrap_or(0.0);
        let said = format!("{stars:.1} of 5 stars · {} reviews", int(v, "reviewCount"));
        parts.push(text(said, "caption"));
    }
    if let Some(short) = opt(v, "shortDescription") {
        parts.push(text(short, "body"));
    }
    if on.len() > 1 {
        let choices: Vec<_> = on.iter().map(|x| choice(shop, x)).collect();
        let field = select(
            "cart.variant",
            "Choose",
            &pairs(&choices),
            "cart.errors",
            "variant",
        );
        parts.push(field);
    }
    if there.is_some() {
        let add = shop.add(&signal("cart.variant"), Some("cart"));
        parts.push(submit("Add to cart", "cart.busy", None, vec![add]));
    } else {
        parts.push(banner("Sold out at the moment.", tone::WARNING));
    }
    if shop.settings.page.alerts && on.iter().any(|x| x["soldOut"] == true) {
        parts.push(tell_me(shop));
    }
    let kept = bags::in_app(shop.records, shop.org, shop.who.id()).await?;
    let kept = kept.saved.iter().any(|id| id == p.id());
    parts.push(keep(shop, kept, p.id()));
    if let Some(about) = opt(v, "description") {
        parts.push(section("About it", [text(about, "body")]));
    }
    let filters = active(shop.records, shop.org, "filters").await?;
    let facts: Vec<(String, String)> = filters
        .iter()
        .filter_map(|f| {
            let has = d.facets.iter().find(|x| x.filter == f.id)?;
            Some((s(&f.values, "name").to_owned(), has.values.join(", ")))
        })
        .collect();
    if !facts.is_empty() {
        parts.push(section("Details", [key_values(facts)]));
    }
    if !video::of(shop.org, v).is_null() {
        let link = || s(v, "video").trim().to_owned();
        let url = video::address(shop.org, v).unwrap_or_else(link);
        let watch = vec![Action::OpenUrl { url }];
        parts.push(button("Watch the video", "secondary", watch));
    }
    if shop.settings.returns_on && yes(v, "returnable") {
        let days = shop.settings.return_days;
        let said = if days > 0 {
            format!("Can be sent back within {days} days.")
        } else {
            "Can be sent back.".to_owned()
        };
        parts.push(text(said, "caption"));
    }
    let variant = first.map_or(Value::Null, |x| x["id"].clone());
    let screen = Screen::new("shop-product", s(v, "name"), column(parts));
    let email = s(shop.who.values(), "email");
    Ok(screen
        .form("cart", &[("variant", variant)])
        .form("alert", &[("email", json!(email))]))
}
