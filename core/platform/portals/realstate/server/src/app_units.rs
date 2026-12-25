//! The homes a buyer can still choose from in the app: the free units of a project on show, and one of them with its
//! floor plans, its cost sheet and how it is paid. The prices are those of [`crate::quotes`], without any discount a
//! person gives; a unit that is taken answers 404.

use crate::inventory::MODULE;
use crate::kit::{Read, bad};
use crate::me::{self, Me, nothing, shown};
use crate::plans::{self, Stage};
use crate::pricing::{Ask, Sheet};
use crate::quotes;
use crate::screens::{facts, url, word};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use dashapp_sdui::ui::{
    badge, banner, button, column, filter, image, key_values, list, row, section, text, timeline,
};
use dashapp_sdui::{Action, Badge, ListItem, Node, Screen, entry, list_page, pairs, signal, tone};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Value, json};

/// Rows of one page of a list.
const MOST: i64 = 50;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(&me::at("projects/{id}/units"), get(free))
        .route(&me::at("units/{id}/plans/{file}"), get(floor_plan))
}

/// Which page of a list the app asks for, and what narrows it.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Page {
    pub page: i64,
    pub page_size: i64,
    pub q: String,
    configuration: String,
}

impl Page {
    /// The records of this page with how many there are in all.
    pub async fn of(
        &self,
        me: &Me<'_>,
        module: &str,
        matching: Document,
        sort: Document,
    ) -> ApiResult<(Vec<RecordView>, u64)> {
        let mut filter = doc! { "orgId": me.cx.org, "deletedAt": Bson::Null };
        filter.extend(matching);
        let coll = me.cx.r.coll(module);
        let total = coll.count_documents(filter.clone()).await?;
        let (page, size) = self.bounds();
        let mut found = coll
            .find(filter)
            .sort(sort)
            .skip((page - 1).unsigned_abs() * size.unsigned_abs())
            .limit(size)
            .await?;
        let mut all = Vec::new();
        while found.advance().await? {
            all.push(RecordView::from_doc(&found.deserialize_current()?));
        }
        Ok((all, total))
    }

    fn bounds(&self) -> (i64, i64) {
        (self.page.clamp(1, 1000), self.page_size.clamp(1, MOST))
    }

    /// The answer the app's list reads.
    pub fn answer(&self, items: Vec<ListItem>, total: u64) -> Json<Value> {
        let (page, size) = self.bounds();
        Json(list_page(
            items,
            total,
            page.unsigned_abs(),
            size.unsigned_abs(),
        ))
    }
}

/// Units this buyer may still take: the available ones, and those on hold for them.
fn takeable(me: &Me<'_>) -> Vec<Document> {
    let mut any = vec![doc! { "values.status": "available" }];
    if let Some(b) = &me.buyer {
        any.push(doc! { "values.status": "held", "values.holdFor": &b.id });
    }
    any
}

/// One of them with its project, or 404.
async fn takeable_unit(me: &Me<'_>, id: &str) -> ApiResult<(RecordView, RecordView)> {
    let one = doc! { "_id": id, "$or": takeable(me) };
    let mut found = me.cx.find(MODULE, one, doc! {}).await?;
    let unit = found.pop().ok_or_else(nothing)?;
    let project = shown(&me.cx, unit.values.s("project")).await?;
    Ok((unit, project))
}

fn sq_ft(area: f64) -> String {
    if area > 0.0 {
        format!("{area} sq ft")
    } else {
        String::new()
    }
}

fn floor(unit: &RecordView) -> String {
    match unit.values.get("floor").and_then(Value::as_f64) {
        None => String::new(),
        Some(_) => match unit.values.int("floor") {
            0 => "Ground".to_owned(),
            n => n.to_string(),
        },
    }
}

fn item(me: &Me<'_>, unit: &RecordView, project: &RecordView) -> ListItem {
    let v = &unit.values;
    let area = sq_ft(crate::pricing::area(&project.values, v));
    let floor = match floor(unit) {
        f if f.is_empty() => f,
        f => format!("Floor {f}"),
    };
    let about = [
        word(me, MODULE, "configuration", v.s("configuration")),
        area,
        floor,
    ];
    let about: Vec<String> = about.into_iter().filter(|x| !x.is_empty()).collect();
    let price = v.paise("price");
    ListItem {
        id: unit.id.clone(),
        title: v.s("number").to_owned(),
        subtitle: Some(about.join(" · ")),
        meta: (price > 0)
            .then(|| format!("Base price {}", me.cx.money(price)))
            .into_iter()
            .collect(),
        badge: (v.s("status") == "held").then(|| Badge::new("Held for you", tone::SUCCESS)),
        on_click: vec![Action::navigate(format!("unit/{}", unit.id))],
        ..ListItem::default()
    }
}

/// A page of the free units of a project on show.
async fn free(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<Page>,
) -> ApiResult<Json<Value>> {
    let me = Me::look(&st, &h, &org).await?;
    let project = shown(&me.cx, &id).await?;
    let mut of = doc! { "values.project": &project.id, "$or": takeable(&me) };
    if !q.configuration.is_empty() {
        of.insert("values.configuration", &q.configuration);
    }
    let order = doc! { "values.tower": 1, "values.floor": 1, "values.number": 1 };
    let (units, total) = q.of(&me, MODULE, of, order).await?;
    let items = units.iter().map(|u| item(&me, u, &project)).collect();
    Ok(q.answer(items, total))
}

/// The free units of a project, by configuration.
pub async fn units(me: &Me<'_>, project: &str) -> ApiResult<Screen> {
    let p = shown(&me.cx, project).await?;
    let choices = me.cx.r.choices(me.cx.org, MODULE, "configuration");
    let from = url(me, &format!("projects/{}/units", p.id));
    let params = json!({ "configuration": signal("free.configuration") });
    let none = "Nothing is free here now. Please call us.";
    let all = list("free-units", &from, params, none, &[]).set(
        "filters",
        [filter(
            "free.configuration",
            "Configuration",
            &pairs(&choices),
        )],
    );
    let parts = [text(p.values.s("name"), "title"), all];
    let screen = Screen::new("realstate-units", "Free homes", column(parts));
    Ok(screen.state("free.configuration", ""))
}

/// The floor plans of a unit: pictures as they are, a PDF as a button.
fn floor_plans(me: &Me<'_>, unit: &RecordView) -> Vec<Node> {
    let all = unit.values.get("floorPlan").and_then(Value::as_array);
    let one = |f: &Value| {
        let id = f["id"].as_str()?;
        let at = url(me, &format!("units/{}/plans/{id}", unit.id));
        let picture = f["mime"].as_str().is_some_and(|m| m.starts_with("image/"));
        Some(if picture {
            image(at, "Floor plan").set("fit", "contain")
        } else {
            let open = vec![Action::OpenUrl { url: at }];
            button("Open the floor plan", "secondary", open)
        })
    };
    all.into_iter().flatten().filter_map(one).collect()
}

/// A floor plan of a unit the buyer may take.
async fn floor_plan(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, file)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let me = Me::enter(&st, &h, &org, me::PHOTO).await?;
    let (unit, _) = takeable_unit(&me, &id).await?;
    let held = unit.values.get("floorPlan").and_then(Value::as_array);
    if !held.into_iter().flatten().any(|f| f["id"] == file.as_str()) {
        return Err(nothing());
    }
    let found = files::bytes(&st.records.db, &org, &file).await?;
    let (meta, bytes) = found.ok_or_else(nothing)?;
    Ok(files::made(&meta.name, &meta.mime, bytes))
}

/// The payment plans offered for a project.
async fn offered(me: &Me<'_>, project: &str) -> ApiResult<Vec<RecordView>> {
    let of = doc! { "values.active": true, "values.project": { "$in": [project, "", null] } };
    me.cx.find("plans", of, doc! { "values.name": 1 }).await
}

fn when_paid(stage: &Stage) -> String {
    match stage.when.as_str() {
        "booking" => "when you book".to_owned(),
        "days" => format!("{} days after you book", stage.days),
        "possession" => "at possession".to_owned(),
        _ => "when this work is done".to_owned(),
    }
}

/// What each stage of a plan asks for, with GST, as a booking would ask it.
fn stages(me: &Me<'_>, plan: &RecordView, sheet: &Sheet) -> ApiResult<Node> {
    let all = plans::parse(plan.values.s("stages")).map_err(|e| bad("plan", e))?;
    let sums = plans::split(sheet.agreement_value, &all);
    let taxes = plans::split(sheet.gst, &all);
    let rows = all.iter().zip(sums.iter().zip(&taxes)).map(|(s, (n, t))| {
        let about = format!("{} · {}", me.cx.money(n + t), when_paid(s));
        entry(&s.name, about, tone::NEUTRAL, None)
    });
    Ok(timeline(rows))
}

/// The cost sheet, line by line, or whom to ask when the unit has no price yet.
fn cost(me: &Me<'_>, sheet: Option<&Sheet>) -> Node {
    let Some(sheet) = sheet else {
        return section(
            "Cost sheet",
            [banner("Ask us for the price of this home.", tone::INFO)],
        );
    };
    let lines = sheet.rows().into_iter();
    let mut parts = vec![key_values(lines.map(|(what, n)| (what, me.cx.money(n))))];
    let extra = sheet.lines.iter().filter(|l| l.optional);
    let extra: Vec<&str> = extra.map(|l| l.name.as_str()).collect();
    if !extra.is_empty() {
        let note = format!("You may leave out: {}.", extra.join(", "));
        parts.push(text(note, "body"));
    }
    let note = "This is today's price. The sales team confirms it in the cost sheet they send you. Stamp duty and \
                registration go to the government and may change with its rates.";
    parts.push(text(note, "caption"));
    section("Cost sheet", parts)
}

/// The sheet of a unit with a plan's discount; `None` when the unit cannot be priced yet.
async fn priced(me: &Me<'_>, unit: &str, plan: &str) -> ApiResult<Option<Sheet>> {
    let ask = Ask {
        unit: unit.to_owned(),
        plan: plan.to_owned(),
        ..Ask::default()
    };
    match quotes::parts(&me.cx, &ask).await {
        Ok(p) => Ok(Some(p.sheet)),
        Err(e) if e.status == 422 => Ok(None),
        Err(e) => Err(e),
    }
}

fn about(me: &Me<'_>, unit: &RecordView, project: &RecordView) -> Node {
    let v = &unit.values;
    let yes = |on: bool| if on { "Yes".to_owned() } else { String::new() };
    let cars = match v.int("parking") {
        0 => String::new(),
        n => n.to_string(),
    };
    facts([
        ("Project", project.values.s("name").to_owned()),
        ("Kind", word(me, MODULE, "kind", v.s("kind"))),
        (
            "Configuration",
            word(me, MODULE, "configuration", v.s("configuration")),
        ),
        ("Tower", v.s("tower").to_owned()),
        ("Floor", floor(unit)),
        ("Carpet area", sq_ft(v.f("carpetArea"))),
        ("Built-up area", sq_ft(v.f("builtUpArea"))),
        ("Super built-up area", sq_ft(v.f("superArea"))),
        ("Plot area", sq_ft(v.f("plotArea"))),
        ("Facing", word(me, MODULE, "facing", v.s("facing"))),
        ("View", v.s("view").to_owned()),
        ("Corner home", yes(v.on("corner"))),
        ("Car parks included", cars),
    ])
}

/// One free unit with its cost sheet; `plan` is the payment plan looked at, or empty.
pub async fn unit(me: &Me<'_>, id: &str, plan: &str) -> ApiResult<Screen> {
    let (unit, project) = takeable_unit(me, id).await?;
    let offers = offered(me, &project.id).await?;
    let chosen = offers.iter().find(|p| p.id == plan);
    if chosen.is_none() && !plan.is_empty() {
        return Err(nothing());
    }
    let v = &unit.values;
    let status = if v.s("status") == "held" {
        "Held for you".to_owned()
    } else {
        word(me, MODULE, "status", v.s("status"))
    };
    let mut parts = vec![row([
        text(v.s("number"), "title"),
        badge(status, tone::SUCCESS),
    ])];
    parts.extend(floor_plans(me, &unit));
    parts.push(about(me, &unit, &project));
    let sheet = priced(me, id, plan).await?;
    parts.push(cost(me, sheet.as_ref()));
    if let (Some(plan), Some(sheet)) = (chosen, &sheet) {
        let title = format!("How you pay: {}", plan.values.s("name"));
        parts.push(section(&title, [stages(me, plan, sheet)?]));
    }
    let others = offers.iter().filter(|p| p.id != plan);
    let others: Vec<Node> = others
        .map(|p| {
            let open = vec![Action::navigate(format!("unit/{id}/{}", p.id))];
            button(p.values.s("name"), "secondary", open)
        })
        .collect();
    if sheet.is_some() && !others.is_empty() {
        parts.push(section("Payment plans", others));
    }
    let ask = vec![Action::navigate(format!("ask/{}", project.id))];
    parts.push(button("Ask for a site visit", "primary", ask));
    Ok(Screen::new("realstate-unit", v.s("number"), column(parts)))
}
