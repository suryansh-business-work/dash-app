//! The customer's orders: the list, one of them with its payment and its way, and sending something back.

use super::{Shop, day, page_of, rows, word};
use crate::online;
use crate::orders::{self, Address};
use crate::store::account::{PAGE, returned, signed, theirs};
use crate::store::mine::{self, Proof};
use crate::store::{Answer, PHOTOS, opened};
use crate::tx::Stored;
use axum::Json;
use axum::extract::multipart::MultipartError;
use axum::extract::{Multipart, Path, State};
use axum::http::HeaderMap;
use dashapp_sdui::ui::{
    badge, banner, button, capture, card, column, empty, key_values, row, section, select, text,
    text_field, timeline,
};
use dashapp_sdui::{Action, Node, Screen, entry, pairs, signal, tone};
use mongodb::bson::{Bson, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::RecordView;
use serde_json::{Value, json};

fn colour(status: &str) -> &'static str {
    match status {
        "delivered" => tone::SUCCESS,
        "cancelled" => tone::ERROR,
        "shipped" => tone::ACCENT,
        "pending" => tone::WARNING,
        _ => tone::INFO,
    }
}

/// The value of a choice in the organization's words.
fn called(shop: &Shop<'_>, module: &str, field: &str, value: &str) -> String {
    let all = shop.records.choices(shop.org, module, field);
    let label = all.into_iter().find(|(v, _)| v == value);
    label.map_or_else(|| value.to_owned(), |(_, l)| l)
}

/// The status of an order as a badge.
pub fn status(shop: &Shop<'_>, status: &str) -> Node {
    let label = called(shop, orders::MODULE, "status", status);
    badge(label, colour(status))
}

pub async fn all(shop: &Shop<'_>, page: &str) -> ApiResult<Screen> {
    let page = page_of(page)?;
    let mine = doc! { "values.customer": shop.who.id() };
    let row = |r: &RecordView| {
        let v = &r.values;
        json!({ "number": v["number"], "status": v["status"], "items": v["items"], "total": v["total"], "at": r.created_at })
    };
    let found = theirs(shop.records, shop.org, orders::MODULE, mine, page, row).await?;
    let list: Vec<Value> = rows(&found, "items")
        .iter()
        .map(|o| {
            let status = word(o, "status");
            let label = called(shop, orders::MODULE, "status", status);
            let title = format!("{} · {label}", word(o, "number"));
            let below = format!("{} · {}", day(word(o, "at")), shop.cash(&o["total"]));
            let open = Action::navigate(format!("order/{}", word(o, "number")));
            entry(title, below, colour(status), Some(("Open", vec![open])))
        })
        .collect();
    let mut parts = Vec::new();
    if list.is_empty() {
        parts.push(empty("No orders here", "What you order appears here."));
        let find = vec![Action::navigate("products")];
        parts.push(button("Find a product", "primary", find));
    } else {
        parts.push(timeline(list));
    }
    if found["total"].as_i64().unwrap_or(0) > page * PAGE {
        let older = vec![Action::navigate(format!("orders/{}", page + 1))];
        parts.push(button("Older orders", "secondary", older));
    }
    if page == 1 && shop.settings.returns_on && found["total"] != 0 {
        let open = vec![Action::navigate("returns")];
        parts.push(button("What I sent back", "text", open));
    }
    Ok(Screen::new("shop-orders", "My orders", column(parts)))
}

/// What the customer sent back, newest first; each one opens its order.
pub async fn returns(shop: &Shop<'_>, page: &str) -> ApiResult<Screen> {
    let page = page_of(page)?;
    let found = returned(shop.records, shop.org, &shop.who, page).await?;
    let list: Vec<Value> = rows(&found, "items")
        .iter()
        .map(|r| {
            let status = word(r, "status");
            let label = called(shop, crate::returns::MODULE, "status", status);
            let title = format!("{} · {label}", word(r, "number"));
            let below = format!("{} · {}", day(word(r, "openedAt")), word(r, "items"));
            let open = Action::navigate(format!("order/{}", word(r, "orderNumber")));
            entry(
                title,
                below,
                back_colour(status),
                Some(("Open", vec![open])),
            )
        })
        .collect();
    let mut parts = Vec::new();
    if list.is_empty() {
        let how = "Open a delivered order to send something back.";
        parts.push(empty("Nothing sent back", how));
    } else {
        parts.push(timeline(list));
    }
    if found["total"].as_i64().unwrap_or(0) > page * PAGE {
        let older = vec![Action::navigate(format!("returns/{}", page + 1))];
        parts.push(button("Older ones", "secondary", older));
    }
    Ok(Screen::new("shop-returns", "Sent back", column(parts)))
}

fn back_colour(status: &str) -> &'static str {
    match status {
        "refunded" | "closed" => tone::SUCCESS,
        "rejected" => tone::ERROR,
        "requested" => tone::WARNING,
        _ => tone::INFO,
    }
}

/// A return of an order: how far it is, the money back and, when a courier fetches it, on which day and what to put on
/// the parcel.
fn sent_back(shop: &Shop<'_>, r: &Value) -> Node {
    let status = word(r, "status");
    let label = called(shop, crate::returns::MODULE, "status", status);
    let mut parts = vec![
        row([
            text(word(r, "number"), "label"),
            badge(label, back_colour(status)),
        ]),
        text(word(r, "items"), "body"),
    ];
    let mut facts = Vec::new();
    if r["refundAmount"].as_f64().is_some_and(|x| x != 0.0) {
        facts.push(("Money back".to_owned(), shop.cash(&r["refundAmount"])));
    }
    let p = &r["parcel"];
    if p.is_object() {
        let how = match word(p, "status") {
            "delivered" => "Back at the shop",
            other => crate::parcels::back::title(other),
        };
        facts.push(("Courier".to_owned(), how.to_owned()));
        facts.extend(known(
            p,
            &[
                ("Company", "courier"),
                ("Comes on", "pickupAt"),
                ("Tracking number", "trackingNumber"),
            ],
        ));
    }
    if !facts.is_empty() {
        parts.push(key_values(facts));
    }
    for (label, key) in [
        ("Open the label", "labelUrl"),
        ("Follow the courier", "trackingUrl"),
    ] {
        if word(p, key).starts_with("https://") {
            let url = word(p, key).to_owned();
            let open = vec![Action::OpenUrl { url }];
            parts.push(button(label, "secondary", open));
        }
    }
    card(None, parts)
}

/// The facts of `of` that say something, with their labels.
fn known(of: &Value, keys: &[(&str, &str)]) -> Vec<(String, String)> {
    keys.iter()
        .filter(|(_, k)| !word(of, k).is_empty())
        .map(|(label, k)| ((*label).to_owned(), word(of, k).to_owned()))
        .collect()
}

/// `POST me/orders/{number}/photo` (multipart, part `file`): keeps a photo for a return of an own order. The answer is
/// what the return sends with it.
pub async fn photo(
    State(st): State<AppState>,
    Path((org, number)): Path<(String, String)>,
    h: HeaderMap,
    mut form: Multipart,
) -> Answer {
    opened(&st, &h, &org, PHOTOS).await?;
    let (settings, who) = signed(&st, &h, &org).await?;
    let shop = Shop::new(&st, &org, settings, who);
    let o = stored(&shop, &number).await?;
    let bad = |e: MultipartError| ApiError::bad_request(e.body_text());
    while let Some(part) = form.next_field().await.map_err(bad)? {
        if part.name() == Some("file") {
            let picture = part.bytes().await.map_err(bad)?;
            let kept = mine::keep_photo(shop.records, shop.org, &o, &picture).await?;
            return Ok(Json(kept.json()));
        }
    }
    Err(ApiError::bad_request(
        "Send the photo in a part named file.",
    ))
}

/// The order as its page shows it, for whoever it belongs to.
pub(super) async fn shown(shop: &Shop<'_>, number: &str) -> ApiResult<Value> {
    let proof = Proof::of(number);
    let (r, who) = (shop.records, Some(&shop.who));
    mine::view(r, shop.org, &shop.settings, &proof, who).await
}

pub(super) async fn stored(shop: &Shop<'_>, number: &str) -> ApiResult<Stored> {
    let mine = doc! {
        "orgId": shop.org, "deletedAt": Bson::Null, "values.number": number, "values.customer": shop.who.id(),
    };
    let found = shop.records.coll(orders::MODULE).find_one(mine).await?;
    found
        .map(Stored::new)
        .ok_or_else(|| ApiError::not_found("We cannot find this order."))
}

/// What is still to be paid online: the gateway's page once it is there, or the button that asks for one.
async fn payment(shop: &Shop<'_>, o: &Value) -> ApiResult<Vec<Node>> {
    if o["payNow"] != true {
        return Ok(vec![]);
    }
    let number = word(o, "number");
    let order = stored(shop, number).await?;
    let state = online::ready(shop.records, shop.org, &order).await?;
    let call = |path: &str, more: bool| {
        let mut body = json!({ "proof": { "order": number } });
        if more {
            body["back"] = json!(true);
        }
        Action::send("POST", shop.url(path), body, "order", vec![Action::Reload])
    };
    let press = |label: &str, variant: &str, action: Action| {
        button(label, variant, vec![action]).set("busy", "order.busy")
    };
    let due = shop.cash(&state["due"]);
    let mut parts = Vec::new();
    if state["refused"] == true {
        let again = "The payment did not work. You can try again.";
        parts.push(banner(again, tone::ERROR));
    }
    match (word(&state, "status"), state["url"].as_str()) {
        ("checking", _) => {
            parts.push(banner("Your payment is being checked.", tone::INFO));
            parts.push(press(
                "Look again",
                "secondary",
                call("orders/pay/state", true),
            ));
        }
        (_, Some(url)) => {
            let url = url.to_owned();
            let open = vec![Action::OpenUrl { url }];
            parts.push(button(&format!("Pay {due}"), "primary", open));
            parts.push(press(
                "I have paid",
                "secondary",
                call("orders/pay/state", true),
            ));
        }
        ("waiting", None) => {
            parts.push(banner("The payment page is being made.", tone::INFO));
            parts.push(button("Look again", "secondary", vec![Action::Reload]));
        }
        _ => parts.push(press(
            &format!("Pay {due}"),
            "primary",
            call("orders/pay", false),
        )),
    }
    if state["waits"] == true {
        parts.push(text("The order counts once it is paid.", "caption"));
        let stop = vec![call("orders/pay/stop", false)];
        let sure = Action::confirm(
            "Do not pay this order?",
            "It is cancelled then.",
            "Cancel the order",
            stop,
        );
        parts.push(button("Do not pay", "text", vec![sure]));
    }
    Ok(vec![card(Some("Payment"), parts)])
}

fn parcel(p: &Value) -> Node {
    let mut facts = vec![(
        "Parcel".to_owned(),
        crate::parcels::title(word(p, "status")).to_owned(),
    )];
    facts.extend(known(
        p,
        &[
            ("Courier", "courier"),
            ("Expected", "eta"),
            ("Tracking number", "trackingNumber"),
        ],
    ));
    key_values(facts)
}

/// Where the goods are.
fn way(o: &Value) -> Vec<Node> {
    let mut parts: Vec<Node> = rows(o, "parcels").iter().map(parcel).collect();
    if parts.is_empty() && o["parcel"].is_object() {
        parts.push(parcel(&o["parcel"]));
    }
    let single = [
        ("Courier", "courier"),
        ("Tracking number", "trackingNumber"),
    ]
    .iter()
    .filter(|(_, k)| parts.is_empty() && !word(o, k).is_empty())
    .map(|(l, k)| ((*l).to_owned(), word(o, k).to_owned()))
    .collect::<Vec<_>>();
    if !single.is_empty() {
        parts.push(key_values(single));
    }
    let several = rows(o, "parcels").iter().map(|p| word(p, "trackingUrl"));
    let urls = several.chain([word(o, "trackingUrl")]);
    let mut urls: Vec<&str> = urls.filter(|u| u.starts_with("https://")).collect();
    urls.dedup();
    for url in urls {
        let url = url.to_owned();
        let follow = vec![Action::OpenUrl { url }];
        parts.push(button("Follow the parcel", "secondary", follow));
    }
    if parts.is_empty() {
        vec![]
    } else {
        vec![section("On its way", parts)]
    }
}

fn costs(shop: &Shop<'_>, o: &Value) -> Node {
    let mut out = vec![("Products".to_owned(), shop.cash(&o["subtotal"]))];
    for (label, key, sign) in [
        ("Discount", "discount", "−"),
        ("Discount for paying online", "onlineOff", "−"),
        ("Delivery", "shipping", ""),
        ("Fee", "fee", ""),
        ("Total", "total", ""),
        ("Store credit", "creditUsed", "−"),
        ("Still to pay", "due", ""),
    ] {
        if o[key].as_f64().is_some_and(|x| x != 0.0) {
            out.push((label.to_owned(), format!("{sign}{}", shop.cash(&o[key]))));
        }
    }
    key_values(out)
}

pub async fn one(shop: &Shop<'_>, number: &str) -> ApiResult<Screen> {
    let o = shown(shop, number).await?;
    let mut parts = vec![
        row([
            text(word(&o, "number"), "title"),
            status(shop, word(&o, "status")),
        ]),
        text(format!("Ordered {}", day(word(&o, "placedAt"))), "caption"),
    ];
    if o["test"] == true {
        parts.push(banner("This is a test order.", tone::WARNING));
    }
    parts.extend(payment(shop, &o).await?);
    if let Some(note) = o["payNote"].as_str().filter(|n| !n.is_empty()) {
        parts.push(banner(note, tone::INFO));
    }
    parts.extend(way(&o));
    let lines: Vec<(String, String)> = rows(&o, "lines")
        .iter()
        .map(|l| {
            let title = format!("{} × {}", l["quantity"], word(l, "title"));
            (title, shop.cash(&l["total"]))
        })
        .collect();
    parts.push(section("Products", [key_values(lines), costs(shop, &o)]));
    let to: Address = serde_json::from_value(o["delivery"].clone()).unwrap_or_default();
    if !to.line1.is_empty() {
        let said = [to.name, to.line1, to.line2, to.city, to.postal_code];
        let said: Vec<String> = said.into_iter().filter(|t| !t.is_empty()).collect();
        parts.push(section("Goes to", [text(said.join(", "), "body")]));
    }
    let back: Vec<Node> = rows(&o, "returns")
        .iter()
        .map(|r| sent_back(shop, r))
        .collect();
    if !back.is_empty() {
        parts.push(section("Sent back", back));
    }
    let events: Vec<Value> = rows(&o, "events")
        .iter()
        .map(|e| entry(word(e, "text"), day(word(e, "at")), tone::SUCCESS, None))
        .collect();
    parts.push(section("What happened", [timeline(events)]));
    if o["canReturn"] == true && rows(&o, "lines").iter().any(|l| l["returnable"] != 0) {
        let open = vec![Action::navigate(format!("return/{}", word(&o, "number")))];
        parts.push(button("Send something back", "secondary", open));
    }
    if o["status"] != "cancelled" {
        let url = shop.url(&format!("me/orders/{}/invoice.pdf", word(&o, "number")));
        let open = vec![Action::OpenUrl { url }];
        parts.push(button("Invoice", "secondary", open));
    }
    if o["payNow"] != true {
        parts.push(super::again::press(shop, &o["number"]));
    }
    if o["canCancel"] == true && o["payNow"] != true {
        let body = json!({ "proof": { "order": o["number"] } });
        let url = shop.url("orders/cancel");
        let cancel = Action::send("POST", url, body, "order", vec![Action::Reload]);
        let sure = Action::confirm("Cancel this order?", "", "Cancel the order", vec![cancel]);
        parts.push(button("Cancel the order", "danger", vec![sure]).set("busy", "order.busy"));
    }
    Ok(Screen::new("shop-order", number, column(parts)).form("order", &[]))
}

pub async fn send_back(shop: &Shop<'_>, number: &str) -> ApiResult<Screen> {
    let o = shown(shop, number).await?;
    let lines: Vec<&Value> = rows(&o, "lines")
        .iter()
        .filter(|l| l["returnable"].as_i64().unwrap_or(0) > 0)
        .collect();
    if o["canReturn"] != true || lines.is_empty() {
        let root = column([empty(
            "Nothing to send back",
            "Nothing of this order can be sent back now.",
        )]);
        return Ok(Screen::new("shop-return", "Send back", root));
    }
    let reasons = shop
        .records
        .offered(shop.org, crate::returns::MODULE, "reason");
    let mut parts = Vec::new();
    if !reasons.is_empty() {
        let choices = pairs(&reasons);
        parts.push(select("back.why", "Why", &choices, "back.errors", "why"));
    }
    let more = "More about it (optional)";
    parts.push(text_field("back.comments", more, "back.errors", "comments"));
    let to = shop.url(&format!("me/orders/{}/photo", word(&o, "number")));
    let label = "Photo of it (optional)";
    parts.push(capture(
        "photo",
        "back.photo",
        label,
        &to,
        "back.errors",
        "photos",
    ));
    let mut refund = vec![("false", "My money back")];
    if shop.settings.credit.on && o["toCredit"] == true {
        refund.push(("true", "Store credit"));
    }
    let route = format!("order/{}", word(&o, "number"));
    for l in lines {
        let left = l["returnable"].as_i64().unwrap_or(0);
        let mut buttons = Vec::new();
        for n in if left > 1 { vec![1, left] } else { vec![1] } {
            for (credit, label) in &refund {
                let body = json!({
                    "proof": { "order": o["number"] }, "lines": [{ "variant": l["variant"], "quantity": n }],
                    "why": signal("back.why"), "comments": signal("back.comments"), "toCredit": *credit == "true",
                    "photos": [signal("back.photo")],
                });
                let done = vec![
                    Action::toast("The shop will answer you.", tone::SUCCESS),
                    Action::navigate(route.clone()),
                ];
                let url = shop.url("orders/return");
                let send = Action::send("POST", url, body, "back", done);
                let label = format!("Send back {n}: {label}");
                buttons.push(button(&label, "secondary", vec![send]).set("busy", "back.busy"));
            }
        }
        parts.push(card(Some(word(l, "title")), [column(buttons)]));
    }
    let first = reasons.first().map(|(v, _)| v.as_str());
    let screen = Screen::new("shop-return", "Send back", column(parts));
    let fields = [
        ("why", json!(first)),
        ("comments", json!("")),
        ("photo", Value::Null),
    ];
    Ok(screen.form("back", &fields))
}
