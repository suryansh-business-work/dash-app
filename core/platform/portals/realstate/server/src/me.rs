//! What a buyer does in the client app, signed in at the Customers portal (`x-customer-session`): asks for a site
//! visit, calls it off, and opens the letters of their own booking. Free units, snags and channel partners have their
//! own files (`app_units`, `app_snags`, `app_partner`). The buyer is the one with the phone they proved is
//! theirs, and what belongs to somebody else answers 404 like what is not there.

use crate::kit::{Cx, Letter, Read, bad, iso, now_ms, refuse, values};
use crate::ledger::{self, DUES, RECEIPTS};
use crate::quotes;
use crate::sales;
use crate::settings::Settings;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::calendar::day_name;
use portal_engine::customer::{self, Customer};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::kit::{by_phone, local_ms, local_text, locked};
use portal_engine::ratelimit::Limit;
use portal_engine::records::{Actor, RecordView};
use serde::Deserialize;
use serde_json::{Value, json};

pub const VISITS: &str = "visits";
const VIA: &str = "app@realstate";
const LOOK: (&str, Limit) = ("realstate.look", Limit::per_minute(120, 6000));
pub(crate) const PHOTO: (&str, Limit) = ("realstate.photo", Limit::per_minute(300, 15_000));
pub(crate) const WRITE: (&str, Limit) = ("realstate.write", Limit::per_minute(20, 600));
/// Projects people may come and see.
const ON_SHOW: [&str; 3] = ["launched", "under-construction", "ready"];
/// Cost sheets a buyer has got; the others are still with the sales team.
pub const SENT: [&str; 2] = ["sent", "booked"];
/// Visits one buyer may have ahead of them.
const VISITS_AHEAD: usize = 5;
const HOUR: i64 = 3_600_000;

/// The address of a route of the app.
pub(crate) fn at(path: &str) -> String {
    format!("/public/realstate/{{org}}/me/{path}")
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(&at("photos/{id}"), get(photo))
        .route(&at("visits"), post(ask))
        .route(&at("visits/{id}/cancel"), post(call_off))
        .route(&at("dues/{id}/demand.pdf"), get(demand))
        .route(&at("receipts/{id}/receipt.pdf"), get(receipt))
        .route(&at("bookings/{id}/allotment.pdf"), get(allotment))
        .route(&at("quotes/{id}/quote.pdf"), get(quote))
}

pub(crate) fn nothing() -> ApiError {
    ApiError::not_found("This is not here.")
}

/// Who is signed in, and the buyer they are once the sales team knows them.
pub struct Me<'a> {
    pub cx: Cx<'a>,
    pub customer: Customer,
    pub buyer: Option<RecordView>,
}

impl<'a> Me<'a> {
    pub async fn look(st: &'a AppState, h: &HeaderMap, org: &'a str) -> ApiResult<Self> {
        Self::enter(st, h, org, LOOK).await
    }

    pub(crate) async fn enter(
        st: &'a AppState,
        h: &HeaderMap,
        org: &'a str,
        limit: (&str, Limit),
    ) -> ApiResult<Self> {
        customer::open(st, h, org, limit).await?;
        let customer = customer::signed_in(st, h, org).await?;
        let buyer = by_phone(&st.records, org, "buyers", &customer.phone).await?;
        let cx = Cx {
            r: &st.records,
            org,
            who: Actor::person(VIA),
            boss: false,
        };
        Ok(Self {
            cx,
            customer,
            buyer,
        })
    }

    /// The buyer's own records of a module that names its buyer.
    pub async fn mine(&self, module: &str, sort: Document) -> ApiResult<Vec<RecordView>> {
        match &self.buyer {
            Some(b) => {
                self.cx
                    .find(module, doc! { "values.buyer": &b.id }, sort)
                    .await
            }
            None => Ok(Vec::new()),
        }
    }

    /// One of them, or 404.
    pub async fn own(&self, module: &str, id: &str) -> ApiResult<RecordView> {
        let buyer = self.buyer.as_ref().ok_or_else(nothing)?;
        let found = self.cx.opt(module, id).await?;
        found
            .filter(|r| r.values.s("buyer") == buyer.id)
            .ok_or_else(nothing)
    }

    /// A due or receipt of one of their bookings, or 404.
    async fn own_money(&self, module: &str, id: &str) -> ApiResult<RecordView> {
        let found = self.cx.opt(module, id).await?.ok_or_else(nothing)?;
        self.own(sales::MODULE, found.values.s("booking")).await?;
        Ok(found)
    }

    /// The buyer, made from the sign-in when the sales team does not know them yet.
    async fn known(&self) -> ApiResult<RecordView> {
        let phone = &self.customer.phone;
        if let Some(b) = by_phone(self.cx.r, self.cx.org, "buyers", phone).await? {
            return Ok(b);
        }
        let name = match self.customer.name.trim() {
            "" => phone,
            name => name,
        };
        let v = json!({ "name": name, "phone": phone, "stage": "new", "origin": "website", "notes": "Came through the app." });
        self.cx.create("buyers", values(v)).await
    }

    /// A letter to the sales team, still to be filled.
    pub(crate) async fn team(&self, subject: String) -> ApiResult<Letter> {
        let s = Settings::load(&self.cx).await?;
        Ok(Letter::new(&s.team_email, "team", subject))
    }

    /// Tells the sales team what the buyer did.
    async fn tell_team(&self, subject: String, visit: &RecordView) -> ApiResult<()> {
        let v = &visit.values;
        let project = self.cx.label("projects", v.s("project"), "name").await?;
        let letter = self
            .team(subject)
            .await?
            .row("Name", v.s("name"))
            .row("Phone", v.s("phone"))
            .row("Project", project)
            .row("When", when(&self.cx, v.s("at")).await)
            .row("Pick up", if v.on("pickup") { "Yes" } else { "" });
        self.cx.notify(&letter).await
    }
}

/// The projects on show, by name.
pub async fn on_show(cx: &Cx<'_>) -> ApiResult<Vec<RecordView>> {
    let open = doc! { "values.status": { "$in": ON_SHOW.to_vec() } };
    cx.find("projects", open, doc! { "values.name": 1 }).await
}

/// The ids of a project's photos, the cover first.
pub fn photos(project: &RecordView) -> impl Iterator<Item = &str> {
    let all = project.values.get("photos").and_then(Value::as_array);
    all.into_iter().flatten().filter_map(|f| f["id"].as_str())
}

/// One of them, or 404.
pub async fn shown(cx: &Cx<'_>, id: &str) -> ApiResult<RecordView> {
    let found = cx.opt("projects", id).await?;
    found
        .filter(|p| ON_SHOW.contains(&p.values.s("status")))
        .ok_or_else(nothing)
}

/// A moment as people read it, on the organization's clock.
pub async fn when(cx: &Cx<'_>, at: &str) -> String {
    let Some(at) = crate::kit::ms_of(at) else {
        return String::new();
    };
    let local = local_text(cx.r, cx.org, at).await;
    let (day, time) = local.split_once(' ').unwrap_or((&local, ""));
    format!("{}, {time}", day_name(day))
}

/// The visit is still to come, so it can be called off.
pub fn ahead(visit: &RecordView) -> bool {
    let v = &visit.values;
    v.s("status") == "scheduled" && crate::kit::ms_of(v.s("at")).is_some_and(|at| at > now_ms())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Wish {
    project: String,
    /// On the organization's clock: `2026-12-27 11:00`.
    at: String,
    pickup: Value,
}

async fn moment(cx: &Cx<'_>, text: &str) -> ApiResult<i64> {
    let at = local_ms(cx.r, cx.org, text)
        .await
        .ok_or_else(|| bad("at", "Write a day and time, like 2026-12-27 11:00."))?;
    let from_now = at - now_ms();
    if from_now < HOUR {
        return Err(bad("at", "Choose a time at least an hour from now."));
    }
    if from_now > 60 * 24 * HOUR {
        return Err(bad("at", "Choose a day in the next 60 days."));
    }
    Ok(at)
}

async fn plan(me: &Me<'_>, wish: &Wish, at: i64) -> ApiResult<RecordView> {
    let cx = &me.cx;
    let buyer = me.known().await?;
    let mine = cx
        .find(VISITS, doc! { "values.buyer": &buyer.id }, doc! {})
        .await?;
    let coming: Vec<&RecordView> = mine.iter().filter(|v| ahead(v)).collect();
    let same = coming
        .iter()
        .any(|v| v.values.s("project") == wish.project && v.values.s("at") == iso(at));
    if same {
        return Err(refuse("You already have a visit at this time."));
    }
    if coming.len() >= VISITS_AHEAD {
        return Err(refuse(
            "You have several visits planned. Cancel one of them first.",
        ));
    }
    let mut v = values(json!({
        "name": buyer.values.s("name"), "phone": me.customer.phone, "buyer": buyer.id, "project": wish.project,
        "at": iso(at), "status": "scheduled", "pickup": wish.pickup == json!(true) || wish.pickup == "yes",
    }));
    if !buyer.values.s("partner").is_empty() {
        v.insert("partner".into(), json!(buyer.values.s("partner")));
    }
    let made = cx.create(VISITS, v).await?;
    if buyer.values.s("stage") == "lost" {
        cx.save("buyers", &buyer, values(json!({ "stage": "new" })))
            .await?;
    }
    Ok(made)
}

async fn ask(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(wish): Json<Wish>,
) -> ApiResult<Json<Value>> {
    let me = Me::enter(&st, &h, &org, WRITE).await?;
    if shown(&me.cx, &wish.project).await.is_err() {
        return Err(bad("project", "Choose a project."));
    }
    let at = moment(&me.cx, &wish.at).await?;
    // One at a time for a phone, so that two taps do not make two visits or two buyers.
    let key = format!("app:{}", me.customer.phone);
    let made = locked(&st.records, &org, &key, plan(&me, &wish, at)).await?;
    let name = made.values.s("name");
    me.tell_team(format!("{name} asked for a site visit"), &made)
        .await?;
    Ok(Json(json!({ "id": made.id })))
}

async fn call_off(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let me = Me::enter(&st, &h, &org, WRITE).await?;
    let visit = me.own(VISITS, &id).await?;
    if !ahead(&visit) {
        return Err(refuse("This visit cannot be cancelled any more."));
    }
    let off = values(json!({ "status": "cancelled" }));
    let saved = me.cx.save(VISITS, &visit, off).await?;
    let name = saved.values.s("name");
    me.tell_team(format!("{name} cancelled a site visit"), &saved)
        .await?;
    Ok(Json(json!({ "id": saved.id })))
}

/// A photo of a project that is on show.
async fn photo(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let me = Me::enter(&st, &h, &org, PHOTO).await?;
    let used = on_show(&me.cx).await?;
    if !used.iter().any(|p| photos(p).any(|x| x == id)) {
        return Err(nothing());
    }
    let found = files::bytes(&st.records.db, &org, &id).await?;
    let (meta, bytes) = found
        .filter(|(m, _)| m.mime.starts_with("image/"))
        .ok_or_else(nothing)?;
    Ok(files::made(&meta.name, &meta.mime, bytes))
}

fn pdf((name, bytes): (String, Vec<u8>)) -> Response {
    files::made(&name, "application/pdf", bytes)
}

async fn demand(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let me = Me::look(&st, &h, &org).await?;
    let due = me.own_money(DUES, &id).await?;
    ledger::pdf(&me.cx, DUES, &due.id).await.map(pdf)
}

async fn receipt(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let me = Me::look(&st, &h, &org).await?;
    let got = me.own_money(RECEIPTS, &id).await?;
    if got.values.s("status") == "bounced" {
        return Err(refuse("This payment did not go through."));
    }
    ledger::pdf(&me.cx, RECEIPTS, &got.id).await.map(pdf)
}

async fn allotment(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let me = Me::look(&st, &h, &org).await?;
    let booking = me.own(sales::MODULE, &id).await?;
    sales::allotment_pdf(&me.cx, &booking.id).await.map(pdf)
}

/// A cost sheet the sales team sent them.
async fn quote(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let me = Me::look(&st, &h, &org).await?;
    let q = me.own(quotes::MODULE, &id).await?;
    if !SENT.contains(&q.values.s("status")) {
        return Err(nothing());
    }
    quotes::pdf(&me.cx, &q.id).await.map(pdf)
}
