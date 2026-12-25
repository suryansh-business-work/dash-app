//! From the cart to the order. The cart lies in the account; what it costs and how it can be paid is worked out by the
//! checkout itself, once for every way to pay, so that each button says what it takes.

use super::{Shop, rows, word};
use crate::customers::{Detail, Saved};
use crate::orders::Address;
use crate::store::checkout::{self, Pays};
use crate::util::{int, s, secret};
use crate::{bags, credit, money};
use dashapp_sdui::ui::{
    badge, banner, button, card, column, empty, key_values, row, section, submit, text, text_field,
};
use dashapp_sdui::{Action, Node, Screen, signal, tone};
use portal_engine::error::{ApiError, ApiResult};
use serde_json::{Value, json};

/// The account's cart as the checkout wants it.
async fn filled(shop: &Shop<'_>) -> ApiResult<checkout::Cart> {
    let bag = bags::in_app(shop.records, shop.org, shop.who.id()).await?;
    let mut cart = checkout::Cart::of(bag.lines, bag.coupon);
    cart.points = bag.points;
    Ok(cart)
}

async fn quoted(shop: &Shop<'_>, cart: &mut checkout::Cart) -> ApiResult<Value> {
    checkout::work_out(
        shop.records,
        shop.org,
        &shop.settings,
        cart,
        Some(&shop.who),
    )
    .await
}

fn is_some(amount: &Value) -> bool {
    amount.as_f64().is_some_and(|x| x != 0.0)
}

fn nothing() -> Screen {
    let root = column([
        empty("Your cart is empty", "What you add waits here for you."),
        button(
            "Find a product",
            "primary",
            vec![Action::navigate("products")],
        ),
    ]);
    Screen::new("shop-cart", "Cart", root)
}

fn line(shop: &Shop<'_>, l: &Value) -> Node {
    let variant = &l["variant"];
    let set = |n: i64| {
        let step = json!({ "set": { "variant": variant, "quantity": n } });
        vec![shop.cart(&step, vec![Action::Reload])]
    };
    let step = |label: &str, variant: &str, n: i64| {
        button(label, variant, set(n)).set("busy", "cart.busy")
    };
    if l["gone"] == true {
        let gone = banner(word(l, "problem"), tone::WARNING);
        return card(None, [gone, step("Remove", "text", 0)]);
    }
    let n = l["quantity"].as_i64().unwrap_or(0);
    let least = l["least"].as_i64().unwrap_or(1);
    let most = l["most"].as_i64().unwrap_or(n);
    let sum = format!(
        "{n} × {} = {}",
        shop.cash(&l["price"]),
        shop.cash(&l["total"])
    );
    let mut parts = vec![text(word(l, "title"), "label"), text(sum, "body")];
    if let Some(problem) = l["problem"].as_str() {
        parts.push(banner(problem, tone::WARNING));
    }
    let mut buttons = Vec::new();
    if n > least {
        buttons.push(step("One less", "secondary", (n - 1).min(most.max(least))));
    }
    if n < most {
        buttons.push(step("One more", "secondary", (n + 1).max(least)));
    }
    buttons.push(step("Remove", "text", 0));
    parts.push(row(buttons).set("wrap", true));
    card(None, parts)
}

/// The sums of a quote that say something.
fn sums(shop: &Shop<'_>, q: &Value) -> Node {
    let mut out = vec![("Products".to_owned(), shop.cash(&q["subtotal"]))];
    let mut more = |label: &str, key: &str, sign: &str| {
        if is_some(&q[key]) {
            out.push((label.to_owned(), format!("{sign}{}", shop.cash(&q[key]))));
        }
    };
    more("Discount", "discount", "−");
    more("Discount for paying online", "onlineOff", "−");
    more("Points", "pointsWorth", "−");
    more("Delivery", "shipping", "");
    more("Fee", "fee", "");
    let tax = if q["pricesIncludeTax"] == true {
        "Tax, included"
    } else {
        "Tax"
    };
    more(tax, "tax", "");
    more("Total", "total", "");
    more("Store credit", "creditUsed", "−");
    key_values(out)
}

/// The discount code: the one in use, or a field for one.
fn code(shop: &Shop<'_>, used: &str, problem: Option<&str>) -> Node {
    let set = |code: Value| {
        let step = json!({ "coupon": { "code": code } });
        vec![shop.cart(&step, vec![Action::Reload])]
    };
    let mut parts = Vec::new();
    if let Some(problem) = problem {
        parts.push(banner(problem, tone::WARNING));
    }
    if used.is_empty() {
        let field = text_field("cart.code", "Discount code", "cart.errors", "code");
        parts.push(field);
        let apply = button("Use the code", "secondary", set(signal("cart.code")));
        parts.push(apply.set("busy", "cart.busy"));
    } else {
        parts.push(badge(format!("Code {used}"), tone::SUCCESS));
        parts.push(button("Without the code", "text", set(json!(""))));
    }
    card(None, parts)
}

pub async fn cart(shop: &Shop<'_>) -> ApiResult<Screen> {
    let mut cart = filled(shop).await?;
    if cart.lines.is_empty() {
        return Ok(nothing());
    }
    let q = quoted(shop, &mut cart).await?;
    let mut parts: Vec<Node> = rows(&q, "lines").iter().map(|l| line(shop, l)).collect();
    parts.push(code(shop, &cart.coupon, q["couponProblem"].as_str()));
    parts.push(sums(shop, &q));
    let left = &q["freeDelivery"]["left"];
    if is_some(left) {
        let more = format!("{} more and the delivery is free.", shop.cash(left));
        parts.push(text(more, "caption"));
    }
    if let Some(problem) = q["problem"].as_str() {
        parts.push(banner(problem, tone::WARNING));
    } else {
        let next = vec![Action::navigate("checkout")];
        parts.push(button("Go to checkout", "primary", next));
    }
    let screen = Screen::new("shop-cart", "Cart", column(parts));
    Ok(screen.form("cart", &[("code", json!(""))]))
}

fn written(a: &Address) -> String {
    let parts = [
        &a.name,
        &a.line1,
        &a.line2,
        &a.city,
        &a.region,
        &a.postal_code,
        &a.country,
    ];
    let said: Vec<&str> = parts
        .into_iter()
        .map(String::as_str)
        .filter(|t| !t.is_empty())
        .collect();
    said.join(", ")
}

/// The fields of a new address and the button that keeps it as the main one.
fn address_form(shop: &Shop<'_>, then: Vec<Action>) -> Vec<Node> {
    let mut parts: Vec<Node> = FIELDS
        .iter()
        .map(|(key, label)| {
            let bind = format!("address.{key}");
            let field = match *key {
                "label" => "label".to_owned(),
                _ => bind.clone(),
            };
            text_field(&bind, label, "address.errors", &field)
        })
        .collect();
    let mut address = serde_json::Map::new();
    for (key, _) in FIELDS.iter().filter(|(k, _)| *k != "label") {
        address.insert((*key).to_owned(), signal(&format!("address.{key}")));
    }
    let body = json!({ "label": signal("address.label"), "address": address, "main": true });
    let url = shop.url("account/addresses");
    let keep = Action::send("POST", url, body, "address", then);
    parts.push(submit("Keep the address", "address.busy", None, vec![keep]));
    parts
}

const FIELDS: [(&str, &str); 9] = [
    ("name", "Who gets it"),
    ("phone", "Their phone"),
    ("line1", "House and street"),
    ("line2", "Area (optional)"),
    ("city", "City"),
    ("region", "State"),
    ("postalCode", "Postal code"),
    ("country", "Country"),
    ("label", "Called, like Home (optional)"),
];

/// What the address form starts with: who is signed in, and the country they used before.
fn with_address(shop: &Shop<'_>, screen: Screen, book: &[Saved]) -> Screen {
    let v = shop.who.values();
    let country = book.first().map_or("", |a| a.address.country.as_str());
    let fields = FIELDS.map(|(key, _)| {
        let value = match key {
            "name" => s(v, "name"),
            "phone" => s(v, "phone"),
            "country" => country,
            _ => "",
        };
        (key, json!(value))
    });
    screen.form("address", &fields)
}

pub async fn addresses(shop: &Shop<'_>) -> ApiResult<Screen> {
    let book = shop.who.detail::<Detail>()?.addresses;
    let mut parts = Vec::new();
    for a in &book {
        let mut lines = vec![];
        if !a.label.is_empty() {
            lines.push(text(&a.label, "label"));
        }
        lines.push(text(written(&a.address), "body"));
        let gone = Action::send(
            "POST",
            shop.url("account/addresses/delete"),
            json!({ "id": a.id }),
            "address",
            vec![Action::Reload],
        );
        let sure = Action::confirm("Delete this address?", "", "Delete", vec![gone]);
        let mut buttons = vec![];
        if a.main {
            lines.push(badge("Used for the next order", tone::SUCCESS));
        } else {
            let body = json!({ "id": a.id, "label": a.label, "address": a.address, "main": true });
            let url = shop.url("account/addresses");
            let main = Action::send("POST", url, body, "address", vec![Action::Reload]);
            buttons.push(button("Use this one", "secondary", vec![main]));
        }
        buttons.push(button("Delete", "text", vec![sure]));
        lines.push(row(buttons));
        parts.push(card(None, lines));
    }
    let bag = bags::in_app(shop.records, shop.org, shop.who.id()).await?;
    if !bag.lines.is_empty() && !book.is_empty() {
        let next = vec![Action::navigate("checkout")];
        parts.push(button("Go to checkout", "primary", next));
    }
    let then = vec![Action::toast("Kept", tone::SUCCESS), Action::Reload];
    parts.push(section("A new address", address_form(shop, then)));
    let screen = Screen::new("shop-addresses", "My addresses", column(parts));
    Ok(with_address(shop, screen, &book))
}

/// The shopper's points: how many can pay for a part of this order, with the button that uses them or keeps them.
fn points(shop: &Shop<'_>, q: &Value) -> Option<Node> {
    let balance = int(shop.who.values(), "points");
    if !shop.settings.loyalty.on || shop.settings.page.test || balance < 1 {
        return None;
    }
    let l = &shop.settings.loyalty;
    let worth = money::shown(balance.saturating_mul(l.point_value), &shop.currency);
    let mut parts = vec![text(
        format!("You have {balance} points, worth {worth}."),
        "body",
    )];
    let set = |label: &str, on: bool| {
        let step = json!({ "points": { "on": on } });
        let press = vec![shop.cart(&step, vec![Action::Reload])];
        button(label, "secondary", press).set("busy", "cart.busy")
    };
    let most = q["pointsMost"]["points"].as_i64().unwrap_or(0);
    let used = q["pointsUsed"].as_i64().unwrap_or(0);
    if used > 0 {
        let said = format!("{used} points used: −{}", shop.cash(&q["pointsWorth"]));
        parts.push(badge(said, tone::SUCCESS));
        parts.push(set("Keep my points", false));
    } else if most > 0 {
        let off = shop.cash(&q["pointsMost"]["worth"]);
        parts.push(set(&format!("Use {most} points: −{off}"), true));
    } else if balance < l.min_points {
        let from = format!("They can be used from {} points on.", l.min_points);
        parts.push(text(from, "caption"));
    } else {
        let small = "This order is too small for points.";
        parts.push(text(small, "caption"));
    }
    Some(card(Some("Points"), parts))
}

/// The ways to pay an order like `q`, with and without store credit, as (how, credit, label).
fn ways(shop: &Shop<'_>, q: &Value) -> ApiResult<Vec<(Pays, bool, String)>> {
    let p = &shop.settings.page;
    if p.test {
        return Ok(vec![(Pays::Test, false, "Place a test order".into())]);
    }
    if !is_some(&q["total"]) {
        return Ok(vec![(Pays::Open, false, "Place the order".into())]);
    }
    let mut plain = Vec::new();
    if shop.settings.online.on {
        plain.push((Pays::Online, "Pay online"));
    }
    if q["cod"]["ok"] == true {
        plain.push((Pays::Delivery, "Pay on delivery"));
    }
    if p.pay_later {
        plain.push((Pays::Later, "Pay afterwards"));
    }
    let mut out = Vec::new();
    let there = if shop.settings.credit.on {
        credit::of(&shop.who)?
    } else {
        0
    };
    if there > 0 && money::of(q.get("total")).is_some_and(|t| there >= t) {
        out.push((Pays::Open, true, "Pay with store credit".to_owned()));
    } else if there > 0 {
        for (how, label) in &plain {
            out.push((*how, true, format!("{label}, after store credit")));
        }
    }
    out.extend(
        plain
            .into_iter()
            .map(|(how, label)| (how, false, label.to_owned())),
    );
    Ok(out)
}

const fn said(pays: Pays) -> &'static str {
    match pays {
        Pays::Open => "open",
        Pays::Delivery => "delivery",
        Pays::Later => "later",
        Pays::Online => "online",
        Pays::Test => "test",
    }
}

/// One way to pay, with what it comes to and the button that orders. The key is the same for all of them: whatever is
/// pressed twice is one order.
fn way(
    shop: &Shop<'_>,
    cart: &checkout::Cart,
    q: &Value,
    label: &str,
    (key, to): (&str, &Saved),
) -> Node {
    let v = shop.who.values();
    let or = |mine: &str, other: &str| if mine.is_empty() { other } else { mine }.to_owned();
    let lines: Vec<Value> = cart
        .lines
        .iter()
        .map(|l| json!({ "variant": l.variant, "quantity": l.quantity }))
        .collect();
    let body = json!({
        "key": key, "lines": lines, "name": or(s(v, "name"), &to.address.name),
        "phone": or(s(v, "phone"), &to.address.phone), "email": signal("order.email"), "note": signal("order.note"),
        "delivery": to.address, "coupon": cart.coupon, "shippingRate": cart.shipping_rate, "pay": said(cart.pay),
        "credit": cart.credit, "points": cart.points, "total": q["total"], "due": q["due"],
    });
    let done = vec![Action::navigate("$event.route")];
    let order = Action::send("POST", shop.url("orders"), body, "order", done);
    let mut parts = Vec::new();
    if is_some(&q["fee"]) || is_some(&q["onlineOff"]) || is_some(&q["creditUsed"]) {
        parts.push(sums(shop, q));
    }
    let label = format!("{label} · {}", shop.cash(&q["due"]));
    parts.push(submit(&label, "order.busy", None, vec![order]));
    card(None, parts)
}

/// The ways the order can be sent; another one is another screen, so that every sum is right.
fn sending(shop: &Shop<'_>, q: &Value) -> Option<Node> {
    let rates = rows(q, "shippingRates");
    if rates.is_empty() {
        return None;
    }
    let lines = rates.iter().map(|r| {
        let mut label = format!("{} · {}", word(r, "name"), shop.cash(&r["amount"]));
        if !word(r, "deliveryTime").is_empty() {
            label = format!("{label} · {}", word(r, "deliveryTime"));
        }
        if r["id"] == q["shippingRate"] {
            row([text(label, "body"), badge("Chosen", tone::SUCCESS)])
        } else {
            let other = Action::navigate(format!("checkout/{}", word(r, "id")));
            button(&label, "secondary", vec![other])
        }
    });
    Some(section("How it is sent", lines.collect::<Vec<_>>()))
}

pub async fn checkout(shop: &Shop<'_>, rate: &str) -> ApiResult<Screen> {
    let mut cart = filled(shop).await?;
    if cart.lines.is_empty() {
        return Ok(nothing());
    }
    let book = shop.who.detail::<Detail>()?.addresses;
    let Some(to) = book.iter().find(|a| a.main).or(book.first()) else {
        let form = address_form(shop, vec![Action::Reload]);
        let root = column([section("Where does it go?", form)]);
        return Ok(with_address(
            shop,
            Screen::new("shop-checkout", "Checkout", root),
            &book,
        ));
    };
    cart.delivery = to.address.clone();
    rate.clone_into(&mut cart.shipping_rate);
    let q = quoted(shop, &mut cart).await?;
    if !rate.is_empty() && cart.shipping_rate != rate && q["problem"].is_null() {
        return Err(ApiError::not_found("It cannot be sent this way any more."));
    }
    let change = vec![Action::navigate("addresses")];
    let mut parts = vec![card(
        Some("Goes to"),
        [
            text(written(&to.address), "body"),
            button("Another address", "text", change),
        ],
    )];
    if let Some(problem) = q["problem"].as_str() {
        parts.push(banner(problem, tone::WARNING));
        let back = vec![Action::navigate("cart")];
        parts.push(button("Back to the cart", "secondary", back));
        return Ok(Screen::new("shop-checkout", "Checkout", column(parts)));
    }
    parts.extend(sending(shop, &q));
    if let Some(days) = q["deliveryDays"].as_i64() {
        parts.push(text(format!("Comes in about {days} days."), "caption"));
    }
    parts.extend(points(shop, &q));
    parts.push(section("What it costs", [sums(shop, &q)]));
    if let Some(problem) = q["couponProblem"].as_str() {
        parts.push(banner(problem, tone::WARNING));
    }
    if s(shop.who.values(), "email").is_empty() {
        let label = "Email for the news of this order (optional)";
        parts.push(text_field("order.email", label, "order.errors", "email"));
    }
    let note = "Note for the shop (optional)";
    parts.push(text_field("order.note", note, "order.errors", "note"));
    let ways = ways(shop, &q)?;
    if ways.is_empty() {
        let none = "The shop offers no way to pay here. Please write to the shop.";
        parts.push(banner(none, tone::WARNING));
    }
    let key = secret();
    for (pay, credit, label) in ways {
        let mut one = cart.clone();
        (one.pay, one.credit) = (pay, credit);
        let q = quoted(shop, &mut one).await?;
        parts.push(way(shop, &one, &q, &label, (&key, to)));
    }
    let screen = Screen::new("shop-checkout", "Checkout", column(parts));
    Ok(screen
        .form("cart", &[])
        .form("order", &[("email", json!("")), ("note", json!(""))]))
}
