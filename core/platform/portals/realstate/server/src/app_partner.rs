//! The app of a channel partner: somebody whose phone is that of an approved partner sees the buyers they registered and
//! the brokerage they earned, and registers a buyer. For everybody else these screens answer 404, and a partner never
//! learns about buyers and sales that are not theirs.

use crate::app_units::Page;
use crate::kit::{Cx, Read, bad, refuse, today, values};
use crate::me::{self, Me, nothing};
use crate::sales;
use crate::screens::{facts, place, url, word};
use crate::settings::Settings;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use dashapp_sdui::form::Form;
use dashapp_sdui::ui::{
    badge, button, card, column, empty, list, row, search, section, text, timeline,
};
use dashapp_sdui::{Action, Badge, ListItem, Node, Screen, entry, signal, tone};
use mongodb::bson::doc;
use portal_engine::calendar::{add_days, day_name};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::kit::{by_phone, locked};
use portal_engine::records::{RecordView, escape};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

const BUYERS: &str = "buyers";
/// Digits of a phone number that tell one person from another.
const DIGITS: usize = 10;

pub fn router() -> Router<AppState> {
    Router::new().route(&me::at("partner/leads"), get(leads).merge(post(register)))
}

/// The approved partner with this person's phone, if there is one.
async fn partner_of(me: &Me<'_>) -> ApiResult<Option<RecordView>> {
    let cx = &me.cx;
    let found = by_phone(cx.r, cx.org, "partners", &me.customer.phone).await?;
    Ok(found.filter(|p| p.values.s("status") == "approved"))
}

/// The same, or 404.
async fn must(me: &Me<'_>) -> ApiResult<RecordView> {
    partner_of(me).await?.ok_or_else(nothing)
}

/// What a partner needs to read their buyers: how long a buyer stays theirs, and who booked through them.
struct Desk {
    partner: RecordView,
    settings: Settings,
    sold: Vec<RecordView>,
    booked: HashSet<String>,
}

impl Desk {
    async fn open(me: &Me<'_>) -> ApiResult<Self> {
        let partner = must(me).await?;
        let theirs = doc! { "values.partner": &partner.id };
        let sold = me
            .cx
            .find(sales::MODULE, theirs, doc! { "createdAt": -1 })
            .await?;
        let stands = sold.iter().filter(|b| b.values.s("status") != "cancelled");
        let booked = stands.map(|b| b.values.s("buyer").to_owned());
        Ok(Self {
            booked: booked.collect(),
            settings: Settings::load(&me.cx).await?,
            partner,
            sold,
        })
    }

    /// Their registration ran out and no sale came of it: the buyer is not theirs any more.
    fn ended(&self, buyer: &RecordView) -> bool {
        sales::lapsed(buyer, &self.settings) && !self.booked.contains(&buyer.id)
    }

    /// Where the buyer stands, as the partner may know it.
    fn stands(&self, me: &Me<'_>, buyer: &RecordView) -> (String, &'static str) {
        if self.ended(buyer) {
            return ("Registration ended".to_owned(), tone::NEUTRAL);
        }
        let stage = buyer.values.s("stage");
        let colour = match stage {
            "booked" => tone::SUCCESS,
            "lost" => tone::ERROR,
            _ => tone::INFO,
        };
        (word(me, BUYERS, "stage", stage), colour)
    }

    fn until(&self, buyer: &RecordView) -> String {
        match buyer.values.s("partnerSince") {
            "" => String::new(),
            since => day_name(&add_days(since, self.settings.lead_days)),
        }
    }

    fn item(&self, me: &Me<'_>, buyer: &RecordView) -> ListItem {
        let (stands, colour) = self.stands(me, buyer);
        let until = self.until(buyer);
        ListItem {
            id: buyer.id.clone(),
            title: buyer.values.s("name").to_owned(),
            subtitle: (!until.is_empty()).then(|| format!("Yours until {until}")),
            badge: Some(Badge::new(stands, colour)),
            on_click: vec![Action::navigate(format!("partner/lead/{}", buyer.id))],
            ..ListItem::default()
        }
    }
}

/// A page of the buyers the partner registered, newest first.
async fn leads(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Page>,
) -> ApiResult<Json<Value>> {
    let me = Me::look(&st, &h, &org).await?;
    let desk = Desk::open(&me).await?;
    let mut of = doc! { "values.partner": &desk.partner.id };
    if !q.q.trim().is_empty() {
        let like = doc! { "$regex": escape(q.q.trim()), "$options": "i" };
        of.insert("values.name", like);
    }
    let order = doc! { "createdAt": -1, "_id": 1 };
    let (buyers, total) = q.of(&me, BUYERS, of, order).await?;
    let items = buyers.iter().map(|b| desk.item(&me, b)).collect();
    Ok(q.answer(items, total))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Lead {
    name: String,
    phone: String,
    email: String,
    configuration: String,
    notes: String,
}

/// Registers a buyer nobody knows yet. A known one is refused without a word about them: the sales team decides whose
/// they are.
async fn take(cx: &Cx<'_>, partner: &RecordView, l: &Lead) -> ApiResult<RecordView> {
    let email = l.email.trim().to_lowercase();
    let mut known = by_phone(cx.r, cx.org, BUYERS, &l.phone).await?;
    if known.is_none() && !email.is_empty() {
        let like = doc! { "$regex": format!("^{}$", escape(&email)), "$options": "i" };
        let same = doc! { "values.email": like };
        known = cx.find(BUYERS, same, doc! {}).await?.pop();
    }
    match known {
        Some(b) if b.values.s("partner") == partner.id => {
            return Err(refuse("You already registered this buyer."));
        }
        Some(_) => {
            return Err(refuse(
                "We already know this buyer, so they cannot be registered again. Please ask the sales team.",
            ));
        }
        None => {}
    }
    let said = format!("Registered by {} in the app.", partner.values.s("name"));
    let mut v = values(json!({
        "name": l.name.trim(), "phone": crate::leads::phone(&l.phone), "stage": "new", "origin": "channel-partner",
        "partner": partner.id, "partnerSince": today(), "notes": format!("{said} {}", l.notes.trim()).trim(),
    }));
    if !email.is_empty() {
        v.insert("email".into(), json!(email));
    }
    if !l.configuration.is_empty() {
        v.insert("configurations".into(), json!([l.configuration]));
    }
    cx.create(BUYERS, v).await
}

/// The last digits of a phone number, or what is missing.
fn tail(phone: &str) -> ApiResult<String> {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    match digits.len().checked_sub(DIGITS) {
        Some(from) => Ok(digits[from..].to_owned()),
        None => Err(bad("phone", "Write the buyer's whole phone number.")),
    }
}

async fn register(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(lead): Json<Lead>,
) -> ApiResult<Json<Value>> {
    let me = Me::enter(&st, &h, &org, me::WRITE).await?;
    let partner = must(&me).await?;
    if lead.name.trim().is_empty() {
        return Err(bad("name", "Write the buyer's name."));
    }
    let key = format!("lead:{}", tail(&lead.phone)?);
    let known = me.cx.r.choices(&org, BUYERS, "configurations");
    if !lead.configuration.is_empty() && !known.iter().any(|(v, _)| *v == lead.configuration) {
        return Err(bad("configuration", "Choose one of the list."));
    }
    // One at a time for a phone: of two partners who register the same buyer, only the first gets them.
    let made = locked(&st.records, &org, &key, take(&me.cx, &partner, &lead)).await?;
    let who = partner.values.s("name");
    let letter = me
        .team(format!("{who} registered a buyer"))
        .await?
        .row("Name", made.values.s("name"))
        .row("Phone", made.values.s("phone"));
    me.cx.notify(&letter).await?;
    let route = format!("partner/lead/{}", made.id);
    Ok(Json(json!({ "id": made.id, "route": route })))
}

/// On the home screen of a partner: the way to their own screens.
pub async fn door(me: &Me<'_>) -> ApiResult<Option<Node>> {
    let Some(partner) = partner_of(me).await? else {
        return Ok(None);
    };
    let open = vec![Action::navigate("partner")];
    let parts = [
        text(partner.values.s("name"), "body"),
        button("My buyers and brokerage", "secondary", open),
    ];
    Ok(Some(card(Some("Channel partner"), parts)))
}

fn earned(status: &str) -> (&'static str, &'static str) {
    match status {
        "accrued" => ("Earned, not due yet", tone::INFO),
        "due" => ("Due to you", tone::WARNING),
        "paid" => ("Paid to you", tone::SUCCESS),
        _ => ("Cancelled", tone::NEUTRAL),
    }
}

/// What the partner earned: the sums, then sale by sale.
async fn brokerage(me: &Me<'_>, sold: &[RecordView]) -> ApiResult<Node> {
    if sold.is_empty() {
        let none = "What you earn appears here once a buyer of yours books.";
        return Ok(section("Brokerage", [empty("No sales yet", none)]));
    }
    let sums = ["accrued", "due", "paid"].map(|status| {
        let of = sold
            .iter()
            .filter(|b| b.values.s("brokerageStatus") == status);
        let sum = of.map(|b| b.values.paise("brokerage")).sum();
        (earned(status).0, me.cx.money(sum))
    });
    let mut rows = Vec::new();
    for b in sold.iter().take(50) {
        let (says, colour) = earned(b.values.s("brokerageStatus"));
        let about = format!("{} · {says}", me.cx.money(b.values.paise("brokerage")));
        rows.push(entry(place(me, b).await?, about, colour, None));
    }
    Ok(section("Brokerage", [facts(sums), timeline(rows)]))
}

/// The partner's buyers and brokerage.
pub async fn screen(me: &Me<'_>) -> ApiResult<Screen> {
    let desk = Desk::open(me).await?;
    let add = vec![Action::navigate("partner/register")];
    let from = url(me, "partner/leads");
    let none = "No buyers yet. Register the first one.";
    let buyers = list("leads", &from, json!({ "q": signal("leads.q") }), none, &[])
        .set("search", search("leads.q", "Search by name"));
    let parts = [
        text(desk.partner.values.s("name"), "title"),
        button("Register a buyer", "primary", add),
        brokerage(me, &desk.sold).await?,
        section("My buyers", [buyers]),
    ];
    let screen = Screen::new("realstate-partner", "Channel partner", column(parts));
    Ok(screen.state("leads.q", ""))
}

/// One buyer of the partner, or 404.
pub async fn lead(me: &Me<'_>, id: &str) -> ApiResult<Screen> {
    let desk = Desk::open(me).await?;
    let found = me.cx.opt(BUYERS, id).await?;
    let buyer = found
        .filter(|b| b.values.s("partner") == desk.partner.id)
        .ok_or_else(nothing)?;
    let v = &buyer.values;
    let (stands, colour) = desk.stands(me, &buyer);
    let reach = |key: &str| match desk.ended(&buyer) {
        true => String::new(),
        false => v.s(key).to_owned(),
    };
    let parts = [
        row([text(v.s("name"), "title"), badge(stands, colour)]),
        facts([
            ("Phone", reach("phone")),
            ("Email", reach("email")),
            ("Registered on", day_name(v.s("partnerSince"))),
            ("Yours until", desk.until(&buyer)),
        ]),
    ];
    Ok(Screen::new("realstate-lead", "Buyer", column(parts)))
}

/// The form that registers a buyer.
pub async fn form(me: &Me<'_>) -> ApiResult<Screen> {
    must(me).await?;
    let mut wanted = vec![(String::new(), "Not sure yet".to_owned())];
    wanted.extend(me.cx.r.choices(me.cx.org, BUYERS, "configurations"));
    let mut f = Form::new("lead");
    f.text("name", "Buyer's name", "")
        .text("phone", "Buyer's phone", "")
        .text("email", "Email (if you know it)", "")
        .typed("email")
        .pick("configuration", "Looking for", &wanted, "")
        .text("notes", "Note for the sales team", "")
        .long();
    let then = vec![
        Action::toast("Registered. This buyer is yours now.", tone::SUCCESS),
        Action::navigate("$event.route"),
    ];
    let send = f.send("POST", url(me, "partner/leads"), then);
    let parts = f.with_button("Register", send);
    let screen = Screen::new("realstate-register", "Register a buyer", column(parts));
    Ok(f.on(screen))
}
