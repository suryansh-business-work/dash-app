//! The inbox of the customer apps: every letter a portal of the organization sent somebody, also inside the app, with a
//! bell that counts what is new.
//!
//! An entry belongs to a phone number, never to an email: the only thing a customer proves when they sign in is their
//! phone. A letter that went to an email is kept for the phone of the order (visit, booking, delivery) it is about, which
//! this module remembers from that portal's events ([`REFS`]); without one it is not shown to anybody. Codes and letters to
//! the team are never kept, and neither are the links in a letter: some of them open something without a sign-in.
//!
//! Entries are not records: the team does not see them and nothing hears of them. They end after half a year.

use crate::kit::{Get, Values, ms, now_ms, stamp, vals};
use crate::people::phone_key;
use crate::public::{Answer, LOOK, WRITE};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use dashapp_sdui::ui::{button, column, filter, list, row, text};
use dashapp_sdui::{Action, Badge, ListItem, Screen, list_page, signal, tone};
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::calendar::day_label;
use portal_engine::customer::{fingerprint, open, signed_in};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mail::plain_text;
use portal_engine::ratelimit::Limit;
use portal_engine::reactions::source_ref;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

const INBOX: &str = "_customers_inbox";
/// Whose phone an order, visit or booking of another portal has.
const REFS: &str = "_customers_inbox_refs";
const DAY_MS: i64 = 86_400_000;
const KEPT_DAYS: i64 = 180;
const REFS_DAYS: i64 = 800;
/// The most letters of a text that are kept.
const LONGEST: usize = 3000;
/// The event signal the app and the list listen to: something was read.
const READ: &str = "inbox.read";

const CATEGORIES: [(&str, &str); 6] = [
    ("orders", "Orders"),
    ("visits", "Bookings and visits"),
    ("payments", "Payments"),
    ("points", "Points and rewards"),
    ("offers", "Offers"),
    ("help", "Help"),
];

/// What this module hears besides the timeline's events (`hear.rs`).
pub const HEARD: [&str; 14] = [
    "ecomm.notices.created",
    "laundry.notices.created",
    "dine.notices.created",
    "pos.notices.created",
    "fleet.notices.created",
    "salon.notices.created",
    "bookings.notices.created",
    "realstate.notices.created",
    "dine.reservations.created",
    "dine.reservations.updated",
    "realstate.bookings.created",
    "realstate.bookings.updated",
    "support.tickets.created",
    "support.tickets.updated",
];

/// What a letter may be about: the field of the notice that names it, and the module it is in.
const ABOUT: [(&str, &str, &str); 9] = [
    ("ecomm", "order", "orders"),
    ("laundry", "order", "orders"),
    ("dine", "order", "orders"),
    ("dine", "reservation", "reservations"),
    ("pos", "order", "orders"),
    ("fleet", "job", "jobs"),
    ("salon", "appointment", "appointments"),
    ("bookings", "booking", "bookings"),
    ("realstate", "booking", "bookings"),
];

/// Where a letter goes in the inbox. None: it is not for the customer's app (a code, a letter to the team).
fn category(portal: &str, kind: &str) -> Option<&'static str> {
    Some(match (portal, kind) {
        ("ecomm" | "bookings", "payment")
        | ("ecomm", "refund")
        | ("pos", "billed")
        | ("salon", "bill" | "package" | "membership")
        | ("realstate", "demand" | "reminder" | "receipt" | "bounce" | "rent") => "payments",
        ("ecomm", "placed" | "shipped" | "delivered" | "cancelled" | "return" | "subscription")
        | ("laundry", "booked" | "received" | "ready" | "out" | "delivered" | "issue" | "quota")
        | ("dine", "accepted" | "declined" | "ready" | "out" | "completed")
        | ("pos", "accepted" | "declined" | "ready" | "served")
        | ("fleet", "created" | "picked-up" | "delivered" | "failed") => "orders",
        ("dine", "reservation" | "reminder")
        | ("salon", "booked" | "moved" | "cancelled" | "reminder")
        | (
            "bookings",
            "booked" | "pending" | "moved" | "cancelled" | "reminder" | "waitlist" | "interest"
            | "message",
        )
        | ("realstate", "cost-sheet" | "booking" | "allotment" | "possession" | "cancellation") => {
            "visits"
        }
        ("customers", "points" | "reward" | "birthday") => "points",
        ("customers", "offer") => "offers",
        ("customers", "reply") => "help",
        _ => return None,
    })
}

fn rows(records: &Records) -> Collection<Document> {
    records.db.collection(INBOX)
}

fn refs(records: &Records) -> Collection<Document> {
    records.db.collection(REFS)
}

pub async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let over = IndexOptions::builder().expire_after(Duration::ZERO).build();
    let ends = IndexModel::builder()
        .keys(doc! { "expireAt": 1 })
        .options(over)
        .build();
    let by = |keys: Document| IndexModel::builder().keys(keys).build();
    let mine = by(doc! { "orgId": 1, "phoneKey": 1, "at": -1 });
    let about = by(doc! { "orgId": 1, "about": 1 });
    rows(records)
        .create_indexes([mine, about, ends.clone()])
        .await?;
    let through = by(doc! { "orgId": 1, "through": 1 });
    refs(records).create_indexes([through, ends]).await?;
    Ok(())
}

fn ends_in(days: i64) -> DateTime {
    DateTime::from_millis(now_ms() + days * DAY_MS)
}

/// The words of a letter without its links and what leads to them ("Track it: https://…"), one line for each of its own.
fn words(body: &str) -> String {
    let mut whole = body.to_owned();
    if whole.trim_start().starts_with('<') {
        whole = whole.replace(['\n', '\r'], " ");
        for end in ["</p>", "</tr>", "</h2>", "<br>"] {
            whole = whole.replace(end, "\n");
        }
        // A button is only a link.
        let lines = whole.lines().filter(|l| !l.contains("<a "));
        whole = lines.map(plain_text).collect::<Vec<_>>().join("\n");
    }
    let lines = whole
        .lines()
        .map(without_links)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>();
    lines.join("\n").chars().take(LONGEST).collect()
}

/// A line without its web addresses, each with the unfinished sentence in front of it.
fn without_links(line: &str) -> String {
    let mut kept: Vec<&str> = vec![];
    for word in line.split_whitespace() {
        if word.contains("://") {
            while kept
                .last()
                .is_some_and(|w| !w.ends_with(['.', '!', '?', '…']))
            {
                kept.pop();
            }
        } else {
            kept.push(word);
        }
    }
    kept.join(" ")
}

/// Something to tell a customer in the app.
#[derive(Default)]
struct Letter<'a> {
    /// The phone it is for; empty while the thing it is about has none yet.
    phone_key: String,
    category: &'a str,
    kind: &'a str,
    title: &'a str,
    text: String,
    /// The record it is about, as `<portal>.<module>:<id>`.
    about: String,
    /// The screen that shows more, in every app of a customer.
    route: String,
    at: &'a str,
}

/// Puts a letter in the inbox. The same news of the same thing on one day (an email and a WhatsApp message, an event that
/// comes twice) is one entry, with the newest words.
async fn put(records: &Records, org: &str, l: &Letter<'_>, own: &str) -> ApiResult<()> {
    let (thing, day) = if l.about.is_empty() {
        (own, "")
    } else {
        (l.about.as_str(), l.at.get(..10).unwrap_or_default())
    };
    let id = fingerprint(&format!(
        "{org}|{}|{thing}|{}|{}|{day}",
        l.phone_key, l.kind, l.title
    ));
    let row = doc! {
        "orgId": org, "phoneKey": &l.phone_key, "category": l.category, "title": l.title, "text": &l.text,
        "about": &l.about, "route": &l.route, "at": l.at, "readAt": Bson::Null, "expireAt": ends_in(KEPT_DAYS),
    };
    rows(records)
        .update_one(doc! { "_id": id }, doc! { "$set": row })
        .upsert(true)
        .await?;
    Ok(())
}

/// The phone of a record of another portal, as far as its events told it.
async fn phone_of(records: &Records, org: &str, source: &str) -> ApiResult<String> {
    let mut look = source.to_owned();
    // A property booking names its buyer, and the buyer has the phone.
    for _ in 0..2 {
        let one = doc! { "_id": format!("{org}|{look}") };
        let Some(found) = refs(records).find_one(one).await? else {
            break;
        };
        let word = |key: &str| found.get_str(key).unwrap_or_default().to_owned();
        if !word("phoneKey").is_empty() {
            return Ok(word("phoneKey"));
        }
        look = word("through");
    }
    Ok(String::new())
}

/// Remembers whose phone a record has, and hands over the letters that waited for it.
async fn remember(
    records: &Records,
    org: &str,
    source: &str,
    phone: &str,
    through: &str,
) -> ApiResult<()> {
    let key = phone_key(phone).unwrap_or_default();
    let row = doc! {
        "orgId": org, "source": source, "phoneKey": key, "through": through, "expireAt": ends_in(REFS_DAYS),
    };
    refs(records)
        .update_one(
            doc! { "_id": format!("{org}|{source}") },
            doc! { "$set": row },
        )
        .upsert(true)
        .await?;
    let key = phone_of(records, org, source).await?;
    if key.is_empty() {
        return Ok(());
    }
    let mut waiting = vec![source.to_owned()];
    let mut others = refs(records)
        .find(doc! { "orgId": org, "through": source })
        .await?;
    while others.advance().await? {
        let other = others.deserialize_current()?;
        waiting.extend(other.get_str("source").map(str::to_owned));
    }
    let theirs = doc! { "orgId": org, "about": { "$in": waiting }, "phoneKey": "" };
    rows(records)
        .update_many(theirs, doc! { "$set": { "phoneKey": key } })
        .await?;
    Ok(())
}

/// A letter one of the portals sent.
async fn letter(records: &Records, ev: &Envelope, portal: &str, v: &Values) -> ApiResult<()> {
    let Some(category) = category(portal, v.s("kind")) else {
        return Ok(());
    };
    let about = ABOUT
        .iter()
        .find(|(p, field, _)| *p == portal && !v.s(field).is_empty());
    let about = about.map_or_else(String::new, |(_, field, module)| {
        format!("{portal}.{module}:{}", v.s(field))
    });
    let phone_key = match phone_key(v.s("phone")) {
        Some(k) => k,
        None => phone_of(records, &ev.org_id, &about).await?,
    };
    // Told to an email about nothing we know a phone of: whose app it would be in, nobody can say.
    if phone_key.is_empty() && about.is_empty() {
        return Ok(());
    }
    let l = Letter {
        phone_key,
        category,
        kind: v.s("kind"),
        title: v.s("subject"),
        text: words(v.s("body")),
        about,
        at: &ev.occurred_at,
        ..Letter::default()
    };
    put(records, &ev.org_id, &l, &source_ref(ev).unwrap_or_default()).await
}

/// The team answered a ticket, or solved it.
async fn ticket(records: &Records, ev: &Envelope, source: &str, v: &Values) -> ApiResult<()> {
    let changed = |key: &str| {
        let all = ev.data["changed"].as_array();
        all.is_some_and(|a| a.iter().any(|k| k == key))
    };
    // What the customer writes always leaves the ticket open.
    let (kind, said) = match v.s("status") {
        "open" => return Ok(()),
        "resolved" | "closed" if changed("status") => ("solved", "Solved"),
        _ if changed("lastMessageAt") => ("answered", "You have an answer"),
        _ => return Ok(()),
    };
    let Some(phone_key) = phone_key(v.s("phone")) else {
        return Ok(());
    };
    let id = source.rsplit(':').next().unwrap_or_default();
    let l = Letter {
        phone_key,
        category: "help",
        kind,
        title: &format!("{said}: {}", v.s("subject")),
        text: "Open it to read the whole conversation.".into(),
        about: source.to_owned(),
        route: format!("help/ticket/{id}"),
        at: &ev.occurred_at,
    };
    put(records, &ev.org_id, &l, source).await
}

pub async fn heard(records: &Records, ev: &Envelope) -> Result<(), String> {
    let v = vals(ev.data.get("values").cloned().unwrap_or(Value::Null));
    let (Some(source), false) = (source_ref(ev), v.yes("test")) else {
        return Ok(());
    };
    let mut parts = ev.kind.split('.');
    let (portal, module, did) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    let done = async {
        match (portal, module) {
            (_, "notices") if did == "created" => letter(records, ev, portal, &v).await,
            ("support", "tickets") => ticket(records, ev, &source, &v).await,
            ("realstate", "bookings") => {
                let buyer = format!("realstate.buyers:{}", v.s("buyer"));
                remember(records, &ev.org_id, &source, "", &buyer).await
            }
            ("realstate", "buyers") => {
                remember(records, &ev.org_id, &source, v.s("phone"), "").await
            }
            _ if ABOUT.iter().any(|a| (a.0, a.2) == (portal, module)) => {
                let phone = ["phone", "guestPhone"].map(|k| v.s(k));
                let phone = phone.into_iter().find(|p| !p.is_empty());
                remember(records, &ev.org_id, &source, phone.unwrap_or_default(), "").await
            }
            _ => Ok(()),
        }
    };
    done.await.map_err(|e| e.message)
}

/// What this portal itself tells a customer (`notify.rs`).
pub async fn add(
    records: &Records,
    org: &str,
    c: &RecordView,
    kind: &str,
    (subject, body): (&str, &str),
) -> ApiResult<()> {
    let (Some(category), false) = (category("customers", kind), c.s("phoneKey").is_empty()) else {
        return Ok(());
    };
    let route = if category == "points" { "profile" } else { "" };
    let at = stamp(now_ms());
    let l = Letter {
        phone_key: c.s("phoneKey").to_owned(),
        category,
        kind,
        title: subject,
        text: words(body),
        route: route.into(),
        at: &at,
        ..Letter::default()
    };
    put(records, org, &l, &portal_engine::customer::new_key()).await
}

/// Takes everything away that was told to a phone number.
pub async fn forget(records: &Records, org: &str, phone: &str) -> ApiResult<()> {
    let key = phone_key(phone).unwrap_or_default();
    let of_it = doc! { "orgId": org, "phoneKey": &key };
    rows(records).delete_many(of_it).await?;
    Ok(())
}

// ---------- the app ----------

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/customers/{{org}}/me/inbox{path}");
    Router::new()
        .route(&at(""), get(page))
        .route(&at("/count"), get(count))
        .route(&at("/read"), post(read_all))
        .route(&at("/{id}/read"), post(read_one))
}

/// The entries of the phone that the app's sign-in proved. What the team wrote on the customer's record does not count.
async fn mine(
    st: &AppState,
    h: &HeaderMap,
    org: &str,
    limit: (&str, Limit),
) -> ApiResult<Document> {
    open(st, h, org, limit).await?;
    let who = signed_in(st, h, org).await?;
    let key = phone_key(&who.phone).ok_or_else(|| ApiError::not_found("No such customer."))?;
    Ok(doc! { "orgId": org, "phoneKey": key })
}

fn unread(mut mine: Document) -> Document {
    mine.insert("readAt", Bson::Null);
    mine
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Asked {
    category: String,
    page: u64,
    page_size: i64,
}

impl Default for Asked {
    fn default() -> Self {
        Self {
            category: String::new(),
            page: 1,
            page_size: 25,
        }
    }
}

fn label_of(category: &str) -> &'static str {
    let found = CATEGORIES.iter().find(|(id, _)| *id == category);
    found.map_or("", |(_, label)| *label)
}

async fn when(records: &Records, org: &str, at: &str) -> String {
    let local = portal_engine::kit::local_text(records, org, ms(at).unwrap_or(0)).await;
    let (day, time) = local.split_at(local.len().min(10));
    format!("{}{time}", day_label(day))
}

async fn page(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Asked>,
) -> Answer {
    let mut filter = mine(&st, &h, &org, LOOK).await?;
    if !q.category.is_empty() {
        filter.insert("category", &q.category);
    }
    let size = q.page_size.clamp(1, 100);
    let shown = q.page.clamp(1, 1000);
    let coll = rows(&st.records);
    let total = coll.count_documents(filter.clone()).await?;
    let mut found = coll
        .find(filter)
        .sort(doc! { "at": -1, "_id": 1 })
        .skip((shown - 1) * size.unsigned_abs())
        .limit(size)
        .await?;
    let mut items = vec![];
    while found.advance().await? {
        let d = found.deserialize_current()?;
        let word = |key: &str| d.get_str(key).unwrap_or_default();
        let new = d.is_null("readAt");
        items.push(ListItem {
            id: word("_id").into(),
            title: word("title").into(),
            subtitle: Some(short(word("text"))).filter(|t| !t.is_empty()),
            meta: vec![
                label_of(word("category")).into(),
                when(&st.records, &org, word("at")).await,
            ],
            badge: new.then(|| Badge::new("New", tone::ACCENT)),
            on_click: vec![Action::navigate(format!("inbox/{}", word("_id")))],
            ..ListItem::default()
        });
    }
    Ok(Json(list_page(items, total, shown, size.unsigned_abs())))
}

/// The start of a text, on one line.
fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let start: String = line.chars().take(120).collect();
    if start == line {
        line
    } else {
        format!("{}…", start.trim_end())
    }
}

/// How many entries are new: what the bell of the app shows.
async fn count(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let new = unread(mine(&st, &h, &org, LOOK).await?);
    let n = rows(&st.records).count_documents(new).await?;
    Ok(Json(json!({ "unread": n })))
}

fn seen() -> Document {
    doc! { "$set": { "readAt": stamp(now_ms()) } }
}

async fn read_all(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let new = unread(mine(&st, &h, &org, WRITE).await?);
    let done = rows(&st.records).update_many(new, seen()).await?;
    Ok(Json(json!({ "read": done.modified_count })))
}

async fn read_one(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let mine = mine(&st, &h, &org, WRITE).await?;
    opened(&st.records, mine, &id).await?;
    Ok(Json(json!({ "read": 1 })))
}

/// The entry `id` when it is theirs; it counts as read from now on.
async fn opened(records: &Records, mut mine: Document, id: &str) -> ApiResult<Document> {
    mine.insert("_id", id);
    let found = rows(records).find_one_and_update(mine, seen()).await?;
    found.ok_or_else(|| ApiError::not_found("This message is not here any more."))
}

/// `inbox` and `inbox/{id}`, screens of every customer app.
pub async fn screen(st: &AppState, h: &HeaderMap, org: &str, route: &str) -> ApiResult<Screen> {
    let mine = mine(st, h, org, LOOK).await?;
    match route.split_once('/') {
        None => all(&st.records, org, mine).await,
        Some((_, id)) => {
            let d = opened(&st.records, mine, id).await?;
            let at = when(&st.records, org, d.get_str("at").unwrap_or_default()).await;
            Ok(one(&d, &at))
        }
    }
}

async fn all(records: &Records, org: &str, mine: Document) -> ApiResult<Screen> {
    let new = rows(records).count_documents(unread(mine)).await?;
    let base = format!("/api/public/customers/{org}/me/inbox");
    let done = vec![Action::emit(READ, None), Action::Reload];
    let read = Action::send("POST", format!("{base}/read"), json!({}), "inbox", done);
    let mut choices = vec![("", "Everything")];
    choices.extend(CATEGORIES);
    let shown = list(
        "inbox",
        &base,
        json!({ "category": signal("inbox.category") }),
        "Nothing here yet. News about your orders and visits comes here.",
        &[READ],
    )
    .set("filters", [filter("inbox.category", "Show", &choices)]);
    let mut parts = vec![text("Messages", "title")];
    if new > 0 {
        parts.push(row([
            text(format!("{new} new"), "caption"),
            button("Mark all as read", "text", vec![read]).set("busy", "inbox.busy"),
        ]));
    }
    parts.push(shown);
    Ok(Screen::new("customer-inbox", "Messages", column(parts))
        .form("inbox", &[("category", json!(""))]))
}

fn one(d: &Document, at: &str) -> Screen {
    let word = |key: &str| d.get_str(key).unwrap_or_default();
    let mut parts = vec![
        text(word("title"), "title"),
        text(format!("{} · {at}", label_of(word("category"))), "caption"),
    ];
    parts.extend(word("text").lines().map(|l| text(l, "body")));
    if !word("route").is_empty() {
        parts.push(button(
            "Open",
            "primary",
            vec![Action::navigate(word("route"))],
        ));
    }
    parts.push(button(
        "All messages",
        "text",
        vec![Action::navigate("inbox")],
    ));
    Screen::new("customer-message", "Message", column(parts))
}

#[cfg(test)]
mod tests {
    use super::{short, words};

    #[test]
    fn a_letter_keeps_its_words_and_loses_its_links() {
        assert_eq!(
            words("Hello Ida, order L1 is ready. Track it: https://x.in/t/C1"),
            "Hello Ida, order L1 is ready."
        );
        assert_eq!(
            words("It came. How was it? https://x.in/r"),
            "It came. How was it?"
        );
        let mail = "<div><p>Acme</p><p>Hello Ida<br>Fish &amp; chips</p><table><tr><td>Total</td><td>₹90</td></tr></table>\
                    <p><a href=\"https://x.in/my#key\">See it</a></p><p>If the button does not work, open https://x.in/my#key</p></div>";
        assert_eq!(words(mail), "Acme\nHello Ida\nFish & chips\nTotal ₹90");
        assert_eq!(words(&"a".repeat(5000)).len(), 3000);
        assert_eq!(short("a\nb"), "a b");
        assert!(short(&"word ".repeat(50)).ends_with("word…"));
    }
}
