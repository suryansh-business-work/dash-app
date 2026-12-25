//! Win back: customers nobody has seen for a while, or who were never called, with a small log of the calls and a way
//! to put the ones somebody picks on an audience list.
//!
//! A customer is a contact who converted, somebody the Customers portal tells of (`customers.customers.*`, with their
//! orders, visits and what they agreed to), or a contact who bought, booked or paid. Of orders, bookings and payments
//! only the address and the time are kept, and only as long as the longest window needs them.
//!
//! Nobody comes on a list here who asked not to get offers, in this portal or in the Customers portal.

use crate::common::{every, fields, live, refuse, viewer};
use crate::do_not_contact::{self, Stops};
use crate::missing::Said;
use crate::store::{self, Kept, Row};
use crate::util::{DAY_MS, email_key, flag, instant, int, list, now_ms, num, parse_instant, text};
use crate::{api_audiences, audiences, contacts};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{Actor, RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// What other portals told: a customer each, and when an address was last seen buying, booking or paying.
pub const HEARD: &str = "_winback_heard";
pub const NOTES: &str = "_winback_notes";
const CUSTOMERS: &str = "customers.customers.";
const PAGE: usize = 25;
/// The longest window, in days.
const LONGEST: i64 = 365;
/// The window when nobody chose one.
const USUAL: i64 = 90;
const MOST: usize = 100;
/// Customers who become contacts at a time.
const BRING: usize = 500;
const OUTCOMES: [&str; 5] = [
    "reached",
    "no-answer",
    "call-back",
    "not-interested",
    "note",
];

pub fn bindings() -> [String; 1] {
    // Orders, payments and bookings are heard anyway, for campaigns and points.
    [format!("{CUSTOMERS}*")]
}

// ---- What other portals tell ----

/// The digits a phone number is told by, as the Customers portal does it.
pub fn phone_key(phone: &str) -> Option<String> {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    (digits.len() >= 7).then(|| digits[digits.len().saturating_sub(10)..].to_owned())
}

/// What a person is known by: their email address and their phone number.
fn keys(email: &str, phone: &str) -> Vec<String> {
    let mail = Some(email_key(email)).filter(|e| !e.is_empty());
    let mail = mail.map(|e| format!("e:{e}"));
    let phone = phone_key(phone).map(|p| format!("p:{p}"));
    mail.into_iter().chain(phone).collect()
}

/// The email address and phone number of somebody who just did something, when the event tells of that.
fn did(ev: &Envelope) -> Option<(String, String)> {
    let v = ev.data["values"].as_object()?;
    let is = |k: &str, what: &str| text(v, k).as_deref() == Some(what);
    let changed = |k: &str| {
        let all = ev.data["changed"].as_array();
        ev.kind.ends_with(".created") || all.is_some_and(|c| c.iter().any(|x| x == k))
    };
    let (counts, email) = match ev.kind.as_str() {
        "ecomm.orders.created" => (v.get("test") != Some(&json!(true)), "email"),
        "bookings.bookings.created" => (true, "email"),
        "bookings.bookings.updated" => (is("status", "completed") && changed("status"), "email"),
        "finance.payments.created" | "finance.payments.updated" => (
            is("status", "success") && changed("status"),
            "customerEmail",
        ),
        _ => return None,
    };
    let get = |k: &str| text(v, k).unwrap_or_default();
    counts.then(|| (get(email), get("phone")))
}

/// Writes what is newer than what is there; older news changes nothing.
async fn newer(records: &Records, id: String, at: i64, set: Document) -> ApiResult<()> {
    let coll = records.db.collection::<Document>(HEARD);
    let known = doc! { "_id": id, "at": { "$lte": at } };
    match coll
        .update_one(known, doc! { "$set": set })
        .upsert(true)
        .await
    {
        // It is there already, with newer news.
        Err(e) if e.to_string().contains("E11000") => Ok(()),
        done => {
            done?;
            Ok(())
        }
    }
}

pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let org = &ev.org_id;
    let at = parse_instant(&ev.occurred_at).unwrap_or_else(now_ms);
    if let Some(action) = ev.kind.strip_prefix(CUSTOMERS) {
        let Some(id) = ev.data["id"].as_str() else {
            return Ok(());
        };
        let key = format!("{org}:c:{id}");
        if action == "deleted" {
            // Only that they are gone stays, so that late news does not bring them back.
            let coll = records.db.collection::<Document>(HEARD);
            coll.delete_one(doc! { "_id": &key }).await?;
            let ends = DateTime::from_millis(at + 7 * DAY_MS);
            return newer(
                records,
                key,
                at,
                doc! { "orgId": org, "kind": "gone", "at": at, "expireAt": ends },
            )
            .await;
        }
        let Some(v) = ev.data["values"].as_object() else {
            return Ok(());
        };
        let get = |k: &str| text(v, k).unwrap_or_default();
        let set = doc! {
            "orgId": org, "kind": "customer", "customer": id, "at": at, "name": get("name"), "email": get("email"), "phone": get("phone"),
            "city": get("city"), "agreed": flag(v, "marketing") != Some(false), "whatsapp": flag(v, "whatsapp") != Some(false),
            "last": parse_instant(&get("lastSeen")), "first": parse_instant(&get("firstSeen")).unwrap_or(at),
            "visits": int(v, "visits").unwrap_or(0), "spent": num(v, "spent").unwrap_or(0.0),
        };
        return newer(records, key, at, set).await;
    }
    let Some((email, phone)) = did(ev) else {
        return Ok(());
    };
    // Older than the longest window says the same as nothing.
    let ends = DateTime::from_millis(at + (LONGEST + 1) * DAY_MS);
    for key in keys(&email, &phone) {
        let set = doc! { "orgId": org, "kind": "seen", "key": &key, "at": at, "expireAt": ends };
        newer(records, format!("{org}:{key}"), at, set).await?;
    }
    Ok(())
}

// ---- Who is on the desk ----

/// A line of the call log.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    /// The person's id as a contact and as a customer; one of them may be missing.
    contact: Option<String>,
    customer: Option<String>,
    outcome: String,
    text: String,
}

impl Kept for Note {
    const COLL: &'static str = NOTES;
    const GONE: &'static str = "This note is not here any more.";
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Person {
    contact: Option<String>,
    customers: Vec<String>,
    name: String,
    email: String,
    phone: String,
    city: String,
    /// When they were last seen; none when nobody knows.
    last: Option<i64>,
    /// The last activity their contact tells of.
    noted: Option<i64>,
    /// Since when they are known.
    since: i64,
    visits: i64,
    spent: f64,
    /// They bought, booked or paid, or were marked as a customer.
    customer: bool,
    /// Why they come on no list.
    held: Option<&'static str>,
    /// They want no messages on WhatsApp.
    quiet: bool,
}

const NO_OFFERS: &str = "Asked not to get offers.";
const NO_WAY: &str = "No email address or phone number is known.";

impl Person {
    fn id(&self) -> String {
        match (&self.contact, self.customers.first()) {
            (Some(c), _) => c.clone(),
            (None, c) => format!("c-{}", c.map_or("", String::as_str)),
        }
    }

    /// Whole days since they were last seen, or known when nobody saw them.
    fn idle(&self, now: i64) -> i64 {
        ((now - self.last.unwrap_or(self.since)) / DAY_MS).max(0)
    }

    fn owns(&self, n: &Note) -> bool {
        n.contact.is_some() && n.contact == self.contact
            || n.customer
                .as_ref()
                .is_some_and(|c| self.customers.contains(c))
    }
}

/// Fills in what is not known yet.
fn fill(have: &mut String, new: &str) {
    if have.is_empty() {
        new.clone_into(have);
    }
}

/// When one of these addresses was last seen buying, booking or paying.
fn newest(seen: &HashMap<&str, i64>, keys: &[String]) -> Option<i64> {
    keys.iter()
        .filter_map(|k| seen.get(k.as_str()).copied())
        .max()
}

/// The contacts and the customers other portals tell of: the same email address, or the same phone number, is the
/// same person.
fn people(all: &[RecordView], heard: &[Document], stops: &Stops) -> Vec<Person> {
    let of = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_owned();
    let seen: HashMap<&str, i64> = heard
        .iter()
        .filter(|d| d.get_str("kind") == Ok("seen"))
        .filter_map(|d| Some((d.get_str("key").ok()?, d.get_i64("at").ok()?)))
        .collect();
    let mut out: Vec<Person> = Vec::new();
    let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
    for c in all {
        let get = |k: &str| text(&c.values, k).unwrap_or_default();
        let (email, phone) = (get("email"), get("phone"));
        let mine = keys(&email, &phone);
        let bought = newest(&seen, &mine);
        let offers = crate::rules::allows(&list(&c.values, "optedOut"), "marketing");
        for k in mine {
            by_key.entry(k).or_default().push(out.len());
        }
        out.push(Person {
            contact: Some(c.id.clone()),
            name: get("name"),
            city: get("city"),
            last: bought,
            noted: parse_instant(&get("lastActivity")),
            since: parse_instant(&c.created_at).unwrap_or(0),
            customer: bought.is_some() || get("stage") == "converted",
            held: (!offers).then_some(NO_OFFERS),
            quiet: flag(&c.values, "whatsappOptedOut") == Some(true),
            email,
            phone,
            ..Person::default()
        });
    }
    for d in heard.iter().filter(|d| d.get_str("kind") == Ok("customer")) {
        let (email, phone) = (of(d, "email"), of(d, "phone"));
        let mine = keys(&email, &phone);
        let mut same: Vec<usize> = mine
            .iter()
            .filter_map(|k| by_key.get(k))
            .flatten()
            .copied()
            .collect();
        same.sort_unstable();
        same.dedup();
        if same.is_empty() {
            same.push(out.len());
            out.push(Person {
                since: d.get_i64("first").unwrap_or(0),
                last: newest(&seen, &mine),
                ..Person::default()
            });
        }
        for k in mine {
            by_key.entry(k).or_insert_with(|| same.clone());
        }
        // Who said no as one of them said no as all of them.
        for at in same {
            let p = &mut out[at];
            p.last = p.last.max(d.get_i64("last").ok());
            p.customers.push(of(d, "customer"));
            p.customer = true;
            p.visits += d.get_i64("visits").unwrap_or(0);
            p.spent += d.get_f64("spent").unwrap_or(0.0);
            fill(&mut p.name, &of(d, "name"));
            fill(&mut p.email, &email);
            fill(&mut p.phone, &phone);
            fill(&mut p.city, &of(d, "city"));
            if d.get_bool("agreed") == Ok(false) {
                p.held = Some(NO_OFFERS);
            }
            p.quiet |= d.get_bool("whatsapp") == Ok(false);
        }
    }
    for p in &mut out {
        // Our own messages move a contact's last activity too, so it counts only when no other portal saw them.
        p.last = p.last.or(p.noted);
        let on_list = |channel: &str, k: &str, address: &str| {
            let v = crate::campaign_engine::set(vec![(k, json!(address))]);
            do_not_contact::held(stops, &v, channel)
        };
        p.quiet |= on_list("whatsapp", "phone", &p.phone).is_some();
        p.held = p
            .held
            .or(on_list("email", "email", &p.email).map(|_| NO_OFFERS));
        if p.held.is_none() && p.email.is_empty() && p.phone.is_empty() {
            p.held = Some(NO_WAY);
        }
    }
    out
}

/// What other portals tell of their customers' addresses and phone numbers.
pub async fn told(records: &Records, org: &str) -> ApiResult<Vec<Said>> {
    let coll = records.db.collection::<Document>(HEARD);
    let customers = doc! { "orgId": org, "kind": "customer" };
    let all: Vec<Document> = coll.find(customers).await?.try_collect().await?;
    let get = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_owned();
    let said = all.iter().map(|d| Said {
        email: get(d, "email"),
        phone: get(d, "phone"),
        from: "customer",
        ..Said::default()
    });
    Ok(said.collect())
}

async fn everybody(records: &Records, org: &str) -> ApiResult<Vec<Person>> {
    let all = every(records, org, "contacts").await?;
    let coll = records.db.collection::<Document>(HEARD);
    let heard: Vec<Document> = coll
        .find(doc! { "orgId": org })
        .await?
        .try_collect()
        .await?;
    let stops = do_not_contact::stops(records, org).await?;
    Ok(people(&all, &heard, &stops))
}

/// What an audience filter may ask about a contact as a customer.
pub struct Facts {
    pub customer: bool,
    pub last: Option<i64>,
    pub visits: i64,
    pub spent: f64,
}

/// What is known of every contact as a customer, by contact.
pub async fn facts(records: &Records, org: &str) -> ApiResult<HashMap<String, Facts>> {
    let all = everybody(records, org).await?.into_iter();
    let of = |p: Person| {
        let f = Facts {
            customer: p.customer,
            last: p.last.filter(|_| p.customer),
            visits: p.visits,
            spent: p.spent,
        };
        Some((p.contact?, f))
    };
    Ok(all.filter_map(of).collect())
}

/// Makes contacts of the customers other portals tell of who are none yet, so that audiences find them. Somebody who
/// asked not to get offers, or cannot be reached, is left out. `left` are the ones for the next time.
async fn bring(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    let fresh = everybody(records, org).await?.into_iter();
    let fresh: Vec<Person> = fresh.filter(|p| p.contact.is_none()).collect();
    let (held, free): (Vec<Person>, Vec<Person>) =
        fresh.into_iter().partition(|p| p.held.is_some());
    let (mut made, mut no) = (0, held.len());
    for p in free.iter().take(BRING) {
        let there = contacts::known(records, org, &p.email, &p.phone, "").await?;
        if there.is_some() || said_no_before(records, org, p).await? {
            no += 1;
            continue;
        }
        contact_of(records, org, p, by).await?;
        made += 1;
    }
    let left = free.len().saturating_sub(BRING);
    Ok(json!({ "made": made, "leftOut": no, "left": left }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
struct Ask {
    /// Not seen for this many days: 1 to 365, 90 when left out.
    days: Option<i64>,
    /// never (nobody wrote down a call yet) or yes; empty for both.
    called: String,
    /// true also lists contacts who are not customers yet.
    everyone: bool,
    /// A part of the name, email, phone or city.
    q: String,
    /// 25 a page, from 1.
    page: Option<usize>,
}

fn show(p: &Person, notes: &[&Row<Note>], now: i64) -> Value {
    json!({
        "id": p.id(), "contact": p.contact, "name": p.name, "email": p.email, "phone": p.phone, "city": p.city,
        "lastSeen": p.last.map(instant), "days": p.idle(now), "visits": p.visits, "spent": p.spent, "held": p.held,
        "calls": notes.len(), "lastCall": notes.first().map(|n| n.json()),
    })
}

/// The people nobody has seen in the window: who spent most first, then who was here last.
async fn desk(records: &Records, org: &str, a: &Ask, now: i64) -> ApiResult<Value> {
    let days = a.days.unwrap_or(USUAL);
    let mut bad = Vec::new();
    if !(1..=LONGEST).contains(&days) {
        bad.push(("days", "Enter 1 to 365 days"));
    }
    if !["", "never", "yes"].contains(&a.called.as_str()) {
        bad.push(("called", "Pick never or yes"));
    }
    if !bad.is_empty() {
        return Err(fields(&bad));
    }
    let notes = store::find::<Note>(records, org, doc! {}).await?;
    let q = a.q.trim().to_lowercase();
    let mut found: Vec<(Person, Vec<&Row<Note>>)> = everybody(records, org)
        .await?
        .into_iter()
        .filter(|p| (a.everyone || p.customer) && now - p.last.unwrap_or(p.since) >= days * DAY_MS)
        .filter(|p| {
            let any = [&p.name, &p.email, &p.phone, &p.city];
            q.is_empty() || any.iter().any(|x| x.to_lowercase().contains(&q))
        })
        .map(|p| {
            let mine = notes.iter().filter(|n| p.owns(&n.data)).collect();
            (p, mine)
        })
        .filter(|(_, n): &(Person, Vec<_>)| {
            a.called.is_empty() || n.is_empty() == (a.called == "never")
        })
        .collect();
    found.sort_by(|(a, _), (b, _)| {
        let money = b.spent.total_cmp(&a.spent);
        money.then(b.last.cmp(&a.last)).then(a.name.cmp(&b.name))
    });
    let page = a.page.unwrap_or(1).max(1);
    let items: Vec<Value> = found
        .iter()
        .skip((page - 1).saturating_mul(PAGE))
        .take(PAGE)
        .map(|(p, n)| show(p, n, now))
        .collect();
    Ok(
        json!({ "items": items, "total": found.len(), "page": page, "pageSize": PAGE, "days": days }),
    )
}

async fn one(records: &Records, org: &str, id: &str) -> ApiResult<Person> {
    let all = everybody(records, org).await?;
    all.into_iter().find(|p| p.id() == id).ok_or_else(gone)
}

fn gone() -> ApiError {
    ApiError::not_found("This person is not here any more.")
}

// ---- The call log ----

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
struct Written {
    /// reached, no-answer, call-back, not-interested, or note when there was no call.
    outcome: String,
    /// What was said; needed for a note.
    text: String,
}

async fn log(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let p = one(records, org, id).await?;
    let all = store::find::<Note>(records, org, doc! {}).await?;
    let mine: Vec<Value> = all
        .iter()
        .filter(|n| p.owns(&n.data))
        .map(Row::json)
        .collect();
    Ok(json!({ "notes": mine }))
}

async fn write(records: &Records, org: &str, id: &str, w: &Written, by: &str) -> ApiResult<Value> {
    let said = w.text.trim();
    let mut bad = Vec::new();
    if !OUTCOMES.contains(&w.outcome.as_str()) {
        bad.push(("outcome", "Pick how it went"));
    }
    if said.chars().count() > 1000 {
        bad.push(("text", "Keep it under 1000 characters"));
    }
    if w.outcome == "note" && said.is_empty() {
        bad.push(("text", "Write the note"));
    }
    if !bad.is_empty() {
        return Err(fields(&bad));
    }
    let p = one(records, org, id).await?;
    let note = Note {
        customer: p.customers.first().cloned(),
        contact: p.contact,
        outcome: w.outcome.clone(),
        text: said.to_owned(),
    };
    Ok(store::add(records, org, note, by).await?.json())
}

// ---- On a list ----

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
struct Picked {
    /// 1 to 100 people, by their id from list_inactive_customers.
    ids: Vec<String>,
    /// An `audiences` record's id; not a fixed list.
    audience: String,
}

/// Puts people on an audience list and answers what became of each. Somebody who is no contact yet becomes one.
async fn send(records: &Records, org: &str, i: &Picked, by: &str) -> ApiResult<Value> {
    if i.ids.is_empty() || i.ids.len() > MOST {
        return Err(refuse("Pick 1 to 100 of them."));
    }
    let to = live(records, org, "audiences", &i.audience).await;
    let to = to.map_err(|_| fields(&[("audience", "This list is not here any more")]))?;
    if text(&to.values, "mode").as_deref() == Some("fixed") {
        let why = "A fixed list never changes. Pick another one";
        return Err(fields(&[("audience", why)]));
    }
    let all: HashMap<String, Person> = everybody(records, org)
        .await?
        .into_iter()
        .map(|p| (p.id(), p))
        .collect();
    let mut results = Vec::new();
    for id in &i.ids {
        let done = match all.get(id) {
            Some(p) => put(records, org, p, &to, by).await,
            None => Err(gone()),
        };
        results.push(match done {
            Ok(()) => json!({ "id": id, "ok": true }),
            Err(e) => json!({ "id": id, "ok": false, "error": e.message }),
        });
    }
    let done = results.iter().filter(|r| r["ok"] == json!(true)).count();
    if done > 0 {
        api_audiences::refresh(records, org, &to, by, api_audiences::clock(None)).await?;
    }
    Ok(json!({ "done": done, "failed": results.len() - done, "results": results }))
}

async fn put(records: &Records, org: &str, p: &Person, to: &RecordView, by: &str) -> ApiResult<()> {
    if let Some(why) = p.held {
        return Err(refuse(why));
    }
    // Who picked the same customer a moment ago made the contact already.
    let there = match &p.contact {
        Some(id) => Some(live(records, org, "contacts", id).await?),
        None => contacts::known(records, org, &p.email, &p.phone, "").await?,
    };
    let kind = text(&to.values, "kind").unwrap_or_default();
    if !audiences::in_scope(&kind, there.as_ref().map_or(&Map::new(), |c| &c.values)) {
        return Err(refuse("This list takes only contacts of the CRM."));
    }
    let contact = match there {
        Some(c) if !crate::rules::allows(&list(&c.values, "optedOut"), "marketing") => {
            return Err(refuse(NO_OFFERS));
        }
        Some(c) => c,
        None if said_no_before(records, org, p).await? => return Err(refuse(NO_OFFERS)),
        None => contact_of(records, org, p, by).await?,
    };
    let mark = audiences::Mark::Manual;
    api_audiences::set_mark(records, org, &to.id, &contact.id, mark).await
}

/// Did a contact of theirs that is in the bin now opt out? Deleting the contact takes nothing of that back.
async fn said_no_before(records: &Records, org: &str, p: &Person) -> ApiResult<bool> {
    let mut any = Vec::new();
    for (key, is) in [
        ("values.email", email_key(&p.email)),
        ("values.phone", p.phone.trim().to_owned()),
    ] {
        if !is.is_empty() {
            any.push(doc! { key: is });
        }
    }
    let gone = doc! { "orgId": org, "deletedAt": { "$ne": Bson::Null }, "$or": any };
    let binned: Vec<Document> = records
        .coll("contacts")
        .find(gone)
        .await?
        .try_collect()
        .await?;
    Ok(binned.iter().map(RecordView::from_doc).any(|c| {
        let out = list(&c.values, "optedOut");
        !crate::rules::allows(&out, "marketing")
    }))
}

async fn contact_of(records: &Records, org: &str, p: &Person, by: &str) -> ApiResult<RecordView> {
    let mut v = Map::new();
    for (k, x) in [
        ("name", &p.name),
        ("email", &p.email),
        ("phone", &p.phone),
        ("city", &p.city),
    ] {
        if !x.is_empty() {
            v.insert(k.into(), json!(x));
        }
    }
    v.insert("origin".into(), json!("other"));
    v.insert("stage".into(), json!("converted"));
    v.insert("whatsappOptedOut".into(), json!(p.quiet));
    if let Some(at) = p.last {
        v.insert("lastActivity".into(), json!(instant(at)));
    }
    let by = Actor::person(by);
    records.create(org, "contacts", &v, None, &by).await
}

// ---- Routes and tools ----

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/winback", get(desk_route))
        .route("/o/{org}/winback/audience", post(send_route))
        .route("/o/{org}/winback/contacts", post(bring_route))
        .route(
            "/o/{org}/winback/{id}/calls",
            get(log_route).post(write_route),
        )
}

async fn desk_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(a): Query<Ask>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(desk(&st.records, &org, &a, now_ms()).await?))
}

async fn send_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Picked>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(send(&st.records, &org, &i, &who.email).await?))
}

async fn bring_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(bring(&st.records, &org, &who.email).await?))
}

async fn log_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(log(&st.records, &org, &id).await?))
}

async fn write_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(w): Json<Written>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(write(&st.records, &org, &id, &w, &who.email).await?))
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct CallArgs {
    /// From list_inactive_customers.
    person_id: String,
    call: Written,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_inactive_customers",
            "Customers nobody has seen for 1 to 365 days, or who were never called: when they were last seen, what they spent and the last call. `held` says why somebody may not come on a list.",
            |c: ToolCall, a: Ask| async move { desk(&c.state.records, &c.org, &a, now_ms()).await },
        ),
        McpTool::write(
            "add_customers_as_contacts",
            "Makes contacts of the customers other portals tell of who are none yet, 500 at a time, so that audiences and campaigns find them. Who asked not to get offers is left out.",
            |c: ToolCall, _: Nothing| async move {
                bring(&c.state.records, &c.org, &c.actor.email).await
            },
        ),
        McpTool::write(
            "log_customer_call",
            "Writes down how a call with a customer of the win-back desk went, or a note about them.",
            |c: ToolCall, a: CallArgs| async move {
                write(
                    &c.state.records,
                    &c.org,
                    &a.person_id,
                    &a.call,
                    &c.actor.email,
                )
                .await
            },
        ),
        McpTool::write(
            "add_inactive_customers_to_audience",
            "Puts picked customers of the win-back desk on an audience list. Who asked not to get offers is left out.",
            |c: ToolCall, a: Picked| async move {
                send(&c.state.records, &c.org, &a, &c.actor.email).await
            },
        ),
    ]
}
