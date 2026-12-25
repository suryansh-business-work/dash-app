//! What the screens of the two apps share: the menu, a dish with its sizes and extras, the chosen dishes, and the free
//! times of a day. The food app of guests is in [`crate::app`], the app of the restaurant's team in [`crate::team`].
//! Screens name tones, never colours: the app draws them in the theme its person chose.

use crate::cart::Cart;
use crate::kit::{Get, Values, local_text, missing, ms, now_ms};
use crate::menu::Menu;
use crate::{orders, reserve};
use dashapp_sdui::ui::{
    badge, banner, button, card, column, empty, image, key_values, row, select, submit, tabs, text,
    text_field,
};
use dashapp_sdui::{Action, Condition, ListItem, Node, Screen, list_page, signal, tone};
use portal_engine::calendar::{add_days, day_label};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::money::money;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

/// A screen as it is sent, or what is wrong with it for our own logs.
pub fn sent(screen: &Screen) -> ApiResult<axum::Json<Value>> {
    let fine = screen.checked();
    fine.map(axum::Json).map_err(|e| ApiError::internal(&e))
}

/// Who chooses dishes, and for where.
pub struct Shelf {
    /// The API the buttons use: the guest's own or the team's.
    pub api: String,
    pub branch: RecordView,
    pub kind: String,
    /// The table the team takes the order at.
    pub table: String,
    /// The screens of its dishes: `<route>/<dish>`.
    pub route: String,
    pub currency: String,
    pub org: String,
    /// Whether the menu shows the photos; the team chooses faster from a short list.
    pub photos: bool,
}

pub fn grow(n: Node) -> Node {
    n.set("grow", true)
}

pub fn wrapped(nodes: impl IntoIterator<Item = Node>) -> Node {
    row(nodes).set("wrap", true)
}

/// A button that goes to another screen.
pub fn go(label: &str, variant: &str, route: impl Into<String>) -> Node {
    button(label, variant, vec![Action::navigate(route)])
}

/// The photo of a dish or a restaurant, when it has one.
pub fn photo(org: &str, id: &str, of: &str) -> Option<Node> {
    let url = format!("/api/public/dine/{org}/photo/{id}");
    (!id.is_empty()).then(|| image(url, of).set("ratio", 1.8))
}

/// A name on the left with what belongs to it on the right.
pub fn line(name: impl Into<String>, style: &str, right: Vec<Node>) -> Node {
    let mut all = vec![grow(text(name, style))];
    all.extend(right);
    row(all)
}

/// A row of a timeline that opens a screen.
pub fn opens(title: &str, subtitle: &str, tone: &str, route: String) -> Value {
    json!({ "title": title, "subtitle": subtitle, "tone": tone, "actionLabel": "Open", "onClick": [Action::navigate(route)] })
}

pub fn call(phone: &str, whom: &str) -> Node {
    let digits: String = phone.split_whitespace().collect();
    let url = format!("tel:{digits}");
    button(
        &format!("Call {whom}"),
        "secondary",
        vec![Action::OpenUrl { url }],
    )
}

pub fn many(n: f64, one: &str, more: &str) -> String {
    format!("{n} {}", if (n - 1.0).abs() < 0.01 { one } else { more })
}

pub fn kind_word(kind: &str) -> &'static str {
    match kind {
        "dine-in" => "At a table",
        "delivery" => "Delivery",
        _ => "Takeaway",
    }
}

pub fn status_word(status: &str) -> &'static str {
    match status {
        "placed" => "Waiting for a yes",
        "accepted" => "Accepted",
        "preparing" => "Being made",
        "ready" => "Ready",
        "out" => "On its way",
        "served" => "Served",
        "completed" => "Completed",
        _ => "Cancelled",
    }
}

pub fn status_tone(status: &str) -> &'static str {
    match status {
        "placed" => tone::WARNING,
        "ready" | "completed" => tone::SUCCESS,
        "out" => tone::ACCENT,
        "cancelled" => tone::ERROR,
        _ => tone::INFO,
    }
}

/// "Fri 25 Dec, 20:00" in the organization's time zone.
pub async fn when(records: &Records, org: &str, at: &str) -> String {
    let local = local_text(records, org, ms(at).unwrap_or(0)).await;
    format!("{}, {}", day_label(&local[..10]), &local[11..16])
}

/// The restaurants in use, by name.
pub async fn branches(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let open = json!({ "active": { "$ne": false } });
    let mut all = crate::kit::find(records, org, "branches", open).await?;
    all.sort_by(|a, b| a.s("name").cmp(b.s("name")));
    Ok(all)
}

fn diet(kind: &str) -> Option<Node> {
    match kind {
        "veg" => Some(badge("Veg", tone::SUCCESS)),
        "vegan" => Some(badge("Vegan", tone::SUCCESS)),
        "egg" => Some(badge("Egg", tone::WARNING)),
        "meat" => Some(badge("Non-veg", tone::ERROR)),
        _ => None,
    }
}

fn said<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

/// Puts a dish in the cart; dishes chosen for another place go first, if the person agrees.
fn put(shelf: &Shelf, cart: &Cart, mut dish: Value, form: &str, then: Vec<Action>) -> Action {
    dish["branch"] = json!(shelf.branch.id);
    dish["kind"] = json!(shelf.kind);
    dish["table"] = json!(shelf.table);
    let other = cart.elsewhere(&shelf.branch.id, &shelf.table);
    dish["fresh"] = json!(other);
    let url = format!("{}/cart/lines", shelf.api);
    let send = Action::send("POST", url, dish, form, then);
    if other {
        let why = "The dishes you chose for the other place are taken out.";
        Action::confirm("Start a new order?", why, "Start", vec![send])
    } else {
        send
    }
}

/// The menu by category. `open` is false while nothing can be ordered: the dishes are only shown.
pub fn menu(
    screen: Screen,
    head: Vec<Node>,
    categories: &[Value],
    shelf: &Shelf,
    cart: &Cart,
    open: bool,
) -> Screen {
    let mut parts = head;
    let names: Vec<(&str, &str)> = categories
        .iter()
        .map(|c| (said(c, "id"), said(c, "name")))
        .collect();
    if names.is_empty() {
        parts.push(empty(
            "No dishes yet",
            "The menu of this restaurant is still being written.",
        ));
    } else if names.len() > 1 {
        parts.push(tabs("menu.category", &names));
    }
    for c in categories {
        let dishes = c["dishes"].as_array().into_iter().flatten();
        let dishes = dishes.map(|d| dish_card(d, shelf, cart, open));
        let shown = Condition::eq("menu.category", said(c, "id"));
        parts.push(column(dishes).visible_when(shown));
    }
    let first = names.first().map_or("", |n| n.0).to_owned();
    Screen {
        root: column(parts),
        ..screen
    }
    .form("cart", &[])
    .state("menu.category", first)
}

fn dish_card(d: &Value, shelf: &Shelf, cart: &Cart, open: bool) -> Node {
    let mut badges: Vec<Node> = diet(said(d, "diet")).into_iter().collect();
    if d["popular"] == true {
        badges.push(badge("Popular", tone::ACCENT));
    }
    let mut parts = vec![];
    if shelf.photos {
        parts.extend(photo(&shelf.org, said(d, "photo"), said(d, "name")));
    }
    parts.push(line(said(d, "name"), "heading", badges));
    if !said(d, "description").is_empty() {
        parts.push(text(said(d, "description"), "caption"));
    }
    let groups = d["groups"].as_array().is_some_and(|g| !g.is_empty());
    let right = if d["now"] != true {
        vec![badge("Not now", tone::NEUTRAL)]
    } else if !open {
        vec![]
    } else if groups {
        let route = format!("{}/{}", shelf.route, said(d, "id"));
        vec![go("Choose", "primary", route)]
    } else {
        let one = json!({ "dish": d["id"], "quantity": 1 });
        let then = vec![Action::toast("Added", tone::SUCCESS), Action::Reload];
        let note = go("Note", "text", format!("{}/{}", shelf.route, said(d, "id")));
        let add = button("Add", "primary", vec![put(shelf, cart, one, "cart", then)]);
        vec![note, add]
    };
    let price = money(d["price"].as_f64().unwrap_or(0.0), &shelf.currency);
    parts.push(line(price, "body", right));
    card(None, parts)
}

/// One dish: its sizes, extras, how many, and a note for the kitchen.
pub fn dish(categories: &[Value], id: &str, shelf: &Shelf, cart: &Cart) -> ApiResult<Screen> {
    let all = categories
        .iter()
        .flat_map(|c| c["dishes"].as_array().into_iter().flatten());
    let d = all.into_iter().find(|d| d["id"] == id);
    let d = d.ok_or_else(|| missing("This dish"))?;
    let price = money(d["price"].as_f64().unwrap_or(0.0), &shelf.currency);
    let mut parts = vec![];
    parts.extend(photo(&shelf.org, said(d, "photo"), said(d, "name")));
    parts.extend([
        line(
            said(d, "name"),
            "title",
            diet(said(d, "diet")).into_iter().collect(),
        ),
        text(price, "heading"),
    ]);
    if !said(d, "description").is_empty() {
        parts.push(text(said(d, "description"), "body"));
    }
    if d["now"] != true {
        parts.push(banner("This dish is not served now.", tone::WARNING));
        return Ok(Screen::new("dine-dish", said(d, "name"), column(parts)));
    }
    let more = |c: &Value| match c["price"].as_f64().unwrap_or(0.0) {
        0.0 => String::new(),
        p if p > 0.0 => format!(" (+{})", money(p, &shelf.currency)),
        p => format!(" ({})", money(p, &shelf.currency)),
    };
    // Each group of sizes is one question; each extra is a question of its own.
    let mut fields: Vec<(String, Value)> = vec![];
    for g in d["groups"].as_array().into_iter().flatten() {
        let choices: Vec<&Value> = g["choices"].as_array().into_iter().flatten().collect();
        let mut ask = |label: &str, options: Vec<(&str, &str)>| {
            let key = format!("choice{}", fields.len());
            let bind = format!("dish.{key}");
            parts.push(select(&bind, label, &options, "dish.errors", "choices"));
            fields.push((key, json!(options.first().map_or("", |o| o.0))));
        };
        if g["one"] == true {
            let labels: Vec<String> = choices
                .iter()
                .map(|c| format!("{}{}", said(c, "name"), more(c)))
                .collect();
            let options = choices.iter().zip(&labels);
            let options = options.map(|(c, l)| (said(c, "id"), l.as_str())).collect();
            ask(said(g, "name"), options);
        } else {
            for c in choices {
                let label = format!("{}{}", said(c, "name"), more(c));
                ask(&label, vec![("", "No"), (said(c, "id"), "Yes")]);
            }
        }
    }
    let picked: Vec<Value> = fields
        .iter()
        .map(|(k, _)| signal(&format!("dish.{k}")))
        .collect();
    let numbers: Vec<String> = (1..=20).map(|n| n.to_string()).collect();
    let numbers: Vec<(&str, &str)> = numbers.iter().map(|n| (n.as_str(), n.as_str())).collect();
    let body = json!({ "dish": id, "quantity": signal("dish.quantity"), "choices": picked, "note": signal("dish.note") });
    let then = vec![Action::toast("Added", tone::SUCCESS), Action::Back];
    parts.extend([
        select(
            "dish.quantity",
            "How many",
            &numbers,
            "dish.errors",
            "quantity",
        ),
        text_field(
            "dish.note",
            "Note for the kitchen (optional)",
            "dish.errors",
            "note",
        ),
        submit(
            "Add to the order",
            "dish.busy",
            None,
            vec![put(shelf, cart, body, "dish", then)],
        ),
    ]);
    fields.push(("quantity".into(), json!("1")));
    fields.push(("note".into(), json!("")));
    let fields: Vec<(&str, Value)> = fields
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    Ok(Screen::new("dine-dish", said(d, "name"), column(parts)).form("dish", &fields))
}

/// The dishes chosen so far with buttons to change them, and what they come to. The second part is whether they can be
/// ordered as they are.
pub async fn chosen(
    records: &Records,
    org: &str,
    cart: &Cart,
    api: &str,
    guest: bool,
) -> ApiResult<(Vec<Node>, bool)> {
    let currency = records.currency(org);
    let order = orders::NewOrder {
        branch: cart.branch.clone(),
        kind: cart.kind.clone(),
        lines: cart.picks(),
        ..orders::NewOrder::default()
    };
    let sums = orders::quote(records, org, &order, guest).await;
    let priced = sums.as_ref().ok();
    let mut parts = vec![];
    for (i, l) in cart.lines.iter().enumerate() {
        let to = |n: f64| {
            let url = format!("{api}/cart/lines/{}", l.id);
            let body = json!({ "quantity": n });
            vec![Action::send(
                "POST",
                url,
                body,
                "cart",
                vec![Action::Reload],
            )]
        };
        let price = priced.and_then(|q| q["lines"][i]["total"].as_f64());
        let price = price.map(|p| text(money(p, &currency), "body"));
        let mut lines = vec![line(
            l.what.as_str(),
            "heading",
            price.into_iter().collect(),
        )];
        let more = [l.options.as_str(), l.note.as_str()];
        let more: Vec<&str> = more.into_iter().filter(|t| !t.is_empty()).collect();
        if !more.is_empty() {
            lines.push(text(more.join(" · "), "caption"));
        }
        lines.push(row([
            button("−", "secondary", to(l.quantity - 1.0)),
            text(l.quantity.to_string(), "heading"),
            button("+", "secondary", to(l.quantity + 1.0)),
            button("Take out", "text", to(0.0)),
        ]));
        parts.push(card(None, lines));
    }
    let fine = match sums {
        Ok(q) => {
            let of = |key: &str| money(q[key].as_f64().unwrap_or(0.0), &currency);
            let tax = if q["taxIncluded"] == true {
                "Tax (in the prices)"
            } else {
                "Tax"
            };
            let mut rows = vec![("Dishes", of("subtotal")), (tax, of("tax"))];
            if q["fee"].as_f64().unwrap_or(0.0) > 0.0 {
                rows.push(("Packing and delivery", of("fee")));
            }
            rows.push(("Total", of("total")));
            let rows = rows.into_iter().map(|(l, v)| (l.to_owned(), v));
            parts.push(card(None, [key_values(rows)]));
            true
        }
        Err(e) if e.status.is_client_error() => {
            parts.push(banner(crate::cart::aloud(e).message, tone::WARNING));
            false
        }
        Err(e) => return Err(e),
    };
    Ok((parts, fine))
}

/// The menu of a restaurant as the apps show it.
pub async fn categories(
    records: &Records,
    org: &str,
    branch: &RecordView,
    kind: &str,
) -> ApiResult<Vec<Value>> {
    let now = crate::menu::now(records, org).await;
    let menu = Menu::load(records, org).await?;
    Ok(menu.shown(records, org, branch, kind, &now[11..16]))
}

/* ------------------------------ reservations ------------------------------ */

/// The day and number of guests of a reservation and the times that are free for it. `who` are the fields that say whose
/// it is.
pub async fn booking(
    records: &Records,
    org: &str,
    api: &str,
    places: &[RecordView],
    most: u32,
    who: &[(&str, &str)],
) -> Screen {
    let today = records.today(org).await;
    let days: Vec<(String, String)> = (0..30)
        .map(|n| add_days(&today, n))
        .map(|d| (d.clone(), day_label(&d)))
        .collect();
    let days: Vec<(&str, &str)> = days.iter().map(|(d, l)| (d.as_str(), l.as_str())).collect();
    let guests: Vec<String> = (1..=most.min(50)).map(|n| n.to_string()).collect();
    let guests: Vec<(&str, &str)> = guests.iter().map(|n| (n.as_str(), n.as_str())).collect();
    let mut parts = vec![];
    if places.len() > 1 {
        let all: Vec<(&str, &str)> = places
            .iter()
            .map(|b| (b.id.as_str(), b.s("name")))
            .collect();
        parts.push(select(
            "book.branch",
            "Restaurant",
            &all,
            "book.errors",
            "branch",
        ));
    }
    parts.push(wrapped([
        select("book.day", "Day", &days, "book.errors", "startsAt"),
        select("book.guests", "Guests", &guests, "book.errors", "guests"),
    ]));
    for (field, label) in who {
        let bind = format!("book.{field}");
        parts.push(text_field(&bind, label, "book.errors", field));
    }
    parts.push(text_field(
        "book.note",
        "Note (optional)",
        "book.errors",
        "note",
    ));
    parts.push(text("Tap a time to book it.", "caption"));
    let ask = json!({ "branch": signal("book.branch"), "day": signal("book.day"), "guests": signal("book.guests") });
    let none = "No table is free then. Try another day or fewer guests.";
    parts.push(
        dashapp_sdui::ui::list("free-times", &format!("{api}/times"), ask, none, &[])
            .set("pageSize", 48),
    );
    let mut fields = vec![
        ("branch", json!(places.first().map_or("", |b| &b.id))),
        ("day", json!(today)),
        ("guests", json!(if most > 1 { "2" } else { "1" })),
        ("note", json!("")),
    ];
    fields.extend(who.iter().map(|(field, _)| (*field, json!(""))));
    Screen::new("dine-book", "Book a table", column(parts)).form("book", &fields)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Free {
    branch: String,
    day: String,
    guests: f64,
}

/// The free times as a list whose rows book them.
pub async fn times(
    records: &Records,
    org: &str,
    api: &str,
    q: &Free,
    who: &[&str],
    then: &str,
) -> ApiResult<Value> {
    let free = reserve::free(records, org, &q.branch, &q.day, q.guests).await?;
    let mut rows = vec![];
    for t in free["times"].as_array().into_iter().flatten() {
        let (at, time) = (said(t, "at"), said(t, "time"));
        let mut body = json!({ "branch": q.branch, "startsAt": at, "guests": q.guests, "note": signal("book.note") });
        for field in who {
            body[*field] = signal(&format!("book.{field}"));
        }
        let what = format!(
            "{}, {time}, for {}",
            day_label(&q.day),
            many(q.guests, "guest", "guests")
        );
        let book = Action::send(
            "POST",
            format!("{api}/reservations"),
            body,
            "book",
            vec![
                Action::toast("The table is booked", tone::SUCCESS),
                Action::navigate(then),
            ],
        );
        rows.push(ListItem {
            id: at.to_owned(),
            title: time.to_owned(),
            trailing: Some("Book".into()),
            on_click: vec![Action::confirm("Book a table?", &what, "Book", vec![book])],
            ..ListItem::default()
        });
    }
    let n = rows.len() as u64;
    Ok(list_page(rows, n, 1, n.max(48)))
}

/* ------------------------------ an order ------------------------------ */

/// The dishes of an order; `more` adds what can be done with a line.
pub fn dishes(
    lines: &[RecordView],
    currency: &str,
    more: impl Fn(&RecordView) -> Vec<Node>,
) -> Vec<Node> {
    let one = |l: &RecordView| {
        let mut right = vec![text(money(l.f("total"), currency), "body")];
        right.extend(more(l));
        let mut parts = vec![line(
            format!("{} × {}", l.f("quantity"), l.s("what")),
            "body",
            right,
        )];
        let about = [l.s("options"), l.s("note")];
        let about: Vec<&str> = about.into_iter().filter(|t| !t.is_empty()).collect();
        if !about.is_empty() {
            parts.push(text(about.join(" · "), "caption"));
        }
        column(parts).set("gap", 4)
    };
    lines.iter().map(one).collect()
}

/// What an order comes to, what was paid and what is left.
pub fn sums(o: &Values, currency: &str) -> Node {
    let of = |key: &str| money(o.f(key), currency);
    let mut rows = vec![("Dishes", of("subtotal"))];
    for (key, label) in [
        ("discount", "Discount"),
        ("tax", "Tax"),
        ("fee", "Packing and delivery"),
    ] {
        if o.f(key) > 0.0 {
            rows.push((label, of(key)));
        }
    }
    rows.push(("Total", of("total")));
    if o.f("paid") > 0.0 {
        rows.push(("Paid", of("paid")));
        rows.push(("Still to pay", of("due")));
    }
    key_values(rows.into_iter().map(|(l, v)| (l.to_owned(), v)))
}

/// How long ago, in words the kitchen reads at a glance.
pub fn ago(at: &str) -> String {
    let minutes = (now_ms() - ms(at).unwrap_or_else(now_ms)).max(0) / 60_000;
    match minutes {
        0 => "just now".into(),
        m if m < 120 => format!("{m} min ago"),
        m => format!("{} h ago", m / 60),
    }
}
