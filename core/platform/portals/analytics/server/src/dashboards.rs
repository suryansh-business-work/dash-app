//! Dashboards people build themselves: figures of any portal they may open ([`crate::metrics`]), each as a number, a
//! line, bars, parts or a list, over one period. One is private, for chosen people or for everybody who opens
//! Analytics here; only who made it and the owners and admins it is shared with change it. Whoever looks sees the
//! figures they may see: one of a portal they may not open says so instead. Owners and admins can have one mailed on
//! the organization's mail schedule.

use crate::access::{Right, holder};
use crate::alerts::format_value;
use crate::audit;
use crate::boards;
use crate::business::{Board, Tile, change_of};
use crate::explain;
use crate::explorer::{self, EXPORT};
use crate::letter::{self, Letter};
use crate::mails::{self, Every};
use crate::metrics::{self, Metric, OWN_FIGURE, Reader, Reading, Viewer, allow};
use crate::notes;
use crate::period::{PeriodQuery, Window, day_key, iso, round1};
use crate::readers;
use crate::routes::{manager, portal_link, scope, window_json};
use crate::store;
use crate::templates;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc, from_document, to_document};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::Draft as Write;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const DASHBOARDS: &str = "_dashboards";
const MAX_DASHBOARDS: u64 = 200;
const MAX_WIDGETS: usize = 24;
const MAX_PEOPLE: usize = 50;
const CHARTS: [&str; 5] = ["number", "line", "bar", "parts", "list"];

/// One figure on a dashboard and how it is drawn.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Widget {
    /// Its own name on this dashboard: small letters, digits and -. Left out, it gets one.
    pub id: String,
    /// What the card says; left out, the figure names itself.
    pub title: String,
    /// number, line, bar, parts (a doughnut) or list. parts and list need a figure that is split by a field.
    pub chart: String,
    pub metric: Metric,
}

/// Who gets the dashboard by mail, and when. The time of day is the organization's mail schedule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Mailing {
    /// daily, weekly, monthly, or empty for never.
    pub every: String,
    pub recipients: Vec<String>,
    /// Two or three sentences by the AI at the top.
    pub summary: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Draft {
    pub name: String,
    pub description: String,
    /// At most 24.
    pub widgets: Vec<Widget>,
    /// The days it opens with, 7 to 365.
    pub days: i64,
    /// previous (the period before) or year (the same days a year earlier).
    pub compare: String,
    /// private, people or team (everybody who opens Analytics in this organization).
    pub sharing: String,
    /// The email addresses it is shared with, for people.
    pub people: Vec<String>,
    pub mail: Mailing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    pub id: String,
    pub owner: String,
    pub version: i64,
    updated: i64,
    pub draft: Draft,
}

impl Saved {
    fn from_doc(d: &Document) -> Option<Self> {
        Some(Self {
            id: store::s(d, "_id"),
            owner: store::s(d, "owner"),
            version: store::int(d, "version"),
            updated: store::ms(d, "updatedAt"),
            draft: from_document(d.get_document("draft").ok()?.clone()).ok()?,
        })
    }

    pub fn seen_by(&self, v: &Viewer) -> bool {
        self.owner == v.email
            || self.draft.sharing == "team"
            || (self.draft.sharing == "people" && self.draft.people.contains(&v.email))
    }

    fn changed_by(&self, v: &Viewer) -> bool {
        self.owner == v.email || (v.all && self.seen_by(v))
    }

    /// What the rest of the platform is told: a private dashboard keeps its name to itself.
    fn told_as(&self) -> &str {
        if self.draft.sharing == "team" {
            &self.draft.name
        } else {
            "Dashboard"
        }
    }

    pub fn json(&self, v: &Viewer) -> Value {
        let mut out = json!(self.draft);
        out["id"] = json!(self.id);
        out["owner"] = json!(self.owner);
        out["version"] = json!(self.version);
        out["updatedAt"] = json!(iso(self.updated));
        out["mayEdit"] = json!(self.changed_by(v));
        out
    }

    fn every(&self) -> Option<Every> {
        match self.draft.mail.every.as_str() {
            "daily" => Some(Every::Day),
            "weekly" => Some(Every::Week),
            "monthly" => Some(Every::Month),
            _ => None,
        }
    }

    /// How often it is owed: never without people or figures.
    pub fn owed(&self) -> Option<Every> {
        let ready = !self.draft.mail.recipients.is_empty() && !self.draft.widgets.is_empty();
        self.every().filter(|_| ready)
    }

    /// The period it opens with, or the one a page chose.
    fn period(&self, mut q: PeriodQuery) -> PeriodQuery {
        let named = q.days.is_some() || q.preset.is_some() || q.from.is_some();
        if !named {
            q.days = Some(self.draft.days);
        }
        if q.compare.is_none() {
            q.compare = Some(self.draft.compare.clone());
        }
        q
    }
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, DASHBOARDS)
        .create_index(store::index(doc! { "orgId": 1, "updatedAt": -1 }, false))
        .await
        .map(|_| ())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/dashboards", get(list).post(create))
        .route(
            "/o/{org}/analytics/dashboards/{id}",
            get(one).put(update).delete(delete),
        )
        .route("/o/{org}/analytics/dashboards/{id}/data", get(data))
        .route("/o/{org}/analytics/dashboards/{id}/send", post(send))
        .route("/o/{org}/analytics/dashboards/{id}/export", get(export))
        .route("/o/{org}/analytics/metrics", get(catalog))
        .route("/o/{org}/analytics/metrics/read", post(read_metric))
        .route("/o/{org}/analytics/metrics/behind", post(behind_metric))
}

// ---- Rules ----

/// Email addresses once each, in small letters.
fn emails(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in list.iter().map(|e| e.trim().to_lowercase()) {
        if !e.is_empty() && !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

fn slug(id: &str) -> bool {
    (1..=40).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn check_widget(
    records: &Records,
    viewer: &Viewer,
    w: &Widget,
    kept: &[Widget],
) -> Result<(), String> {
    if !CHARTS.contains(&w.chart.as_str()) {
        return Err("Choose how it is drawn: number, line, bar, parts or list.".into());
    }
    if w.title.chars().count() > 120 {
        return Err("Keep the title under 120 characters.".into());
    }
    let m = &w.metric;
    let split = !m.field.is_empty() && m.value.is_empty();
    if matches!(w.chart.as_str(), "parts" | "list") && !split {
        return Err("Parts and lists need a figure that is split by a field.".into());
    }
    if matches!(w.chart.as_str(), "line" | "bar") && m.source == "figures" {
        return Err("A figure of the ready dashboards is shown as a number.".into());
    }
    // Who may not see a figure somebody else put there can still keep it when changing the rest.
    if kept.iter().any(|k| k.metric == *m) {
        return Ok(());
    }
    allow(records, viewer, m).map_err(|e| e.message)
}

/// The draft as it will be kept, or what is wrong with it by field.
fn checked(
    records: &Records,
    viewer: &Viewer,
    mut d: Draft,
    was: Option<&Draft>,
) -> ApiResult<Draft> {
    let mut e = FieldErrors::new();
    d.name = d.name.trim().to_owned();
    d.description = d.description.trim().to_owned();
    if !(1..=120).contains(&d.name.chars().count()) {
        e.insert("name".into(), "Give it a name of 1 to 120 letters.".into());
    }
    if d.description.chars().count() > 500 {
        e.insert("description".into(), "Keep it under 500 characters.".into());
    }
    if d.days == 0 {
        d.days = 30;
    }
    if !(7..=365).contains(&d.days) {
        e.insert("days".into(), "Choose 7 to 365 days.".into());
    }
    if d.compare.is_empty() {
        d.compare = "previous".into();
    }
    if !["previous", "year"].contains(&d.compare.as_str()) {
        e.insert("compare".into(), "Compare with previous or year.".into());
    }
    if d.sharing.is_empty() {
        d.sharing = "private".into();
    }
    d.people = if d.sharing == "people" {
        emails(&d.people)
    } else {
        Vec::new()
    };
    d.mail.recipients = emails(&d.mail.recipients);
    match d.sharing.as_str() {
        "private" | "team" => {}
        "people" if d.people.is_empty() => {
            e.insert("people".into(), "Choose who may see it.".into());
        }
        "people" => {}
        _ => {
            e.insert("sharing".into(), "Choose private, people or team.".into());
        }
    }
    for (key, list) in [
        ("people", &d.people),
        ("mail.recipients", &d.mail.recipients),
    ] {
        if let Some(bad) = list.iter().find(|x| !x.contains('@') || x.len() > 254) {
            e.insert(key.into(), format!("\"{bad}\" is not an email address."));
        } else if list.len() > MAX_PEOPLE {
            e.insert(key.into(), format!("At most {MAX_PEOPLE} people."));
        }
    }
    if !["", "daily", "weekly", "monthly"].contains(&d.mail.every.as_str()) {
        e.insert(
            "mail.every".into(),
            "Choose daily, weekly or monthly.".into(),
        );
    } else if !d.mail.every.is_empty() && d.mail.recipients.is_empty() {
        e.insert("mail.recipients".into(), "Choose who gets it.".into());
    }
    if d.widgets.len() > MAX_WIDGETS {
        e.insert(
            "widgets".into(),
            format!("A dashboard has at most {MAX_WIDGETS} figures."),
        );
    }
    let kept = was.map(|d| d.widgets.as_slice()).unwrap_or_default();
    let mut seen: Vec<String> = Vec::new();
    for (i, w) in d.widgets.iter_mut().enumerate().take(MAX_WIDGETS) {
        w.title = w.title.trim().to_owned();
        if w.id.is_empty() {
            w.id = store::uuid_like()[..12].to_owned();
        }
        let wrong = if !slug(&w.id) || seen.contains(&w.id) {
            Err("Each figure needs its own id of small letters and digits.".to_owned())
        } else {
            check_widget(records, viewer, w, kept)
        };
        if let Err(why) = wrong {
            e.insert(format!("widgets.{i}"), why);
        }
        seen.push(w.id.clone());
    }
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    let before = was.map(|d| d.mail.clone()).unwrap_or_default();
    if !viewer.all && d.mail != before {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins can have a dashboard mailed.",
        ));
    }
    Ok(d)
}

// ---- Storage ----

/// Those this person may open, the newest change first.
pub async fn list_of(records: &Records, org: &str, v: &Viewer) -> ApiResult<Vec<Saved>> {
    let rows: Vec<Document> = store::coll(&records.db, DASHBOARDS)
        .find(doc! { "orgId": org })
        .sort(doc! { "updatedAt": -1 })
        .await?
        .try_collect()
        .await?;
    let all = rows.iter().filter_map(Saved::from_doc);
    Ok(all.filter(|s| s.seen_by(v)).collect())
}

async fn any(db: &Database, org: &str, id: &str) -> Result<Option<Saved>, mongodb::error::Error> {
    let d = store::coll(db, DASHBOARDS)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?;
    Ok(d.as_ref().and_then(Saved::from_doc))
}

pub async fn find(records: &Records, org: &str, v: &Viewer, id: &str) -> ApiResult<Saved> {
    any(&records.db, org, id)
        .await?
        .filter(|s| s.seen_by(v))
        .ok_or_else(|| ApiError::not_found("No such dashboard."))
}

pub async fn create_of(records: &Records, org: &str, v: &Viewer, draft: Draft) -> ApiResult<Saved> {
    let draft = checked(records, v, draft, None)?;
    let coll = store::coll(&records.db, DASHBOARDS);
    if coll.count_documents(doc! { "orgId": org }).await? >= MAX_DASHBOARDS {
        return Err(ApiError::bad_request(format!(
            "An organization has at most {MAX_DASHBOARDS} dashboards. Delete one first."
        )));
    }
    let saved = Saved {
        id: store::uuid_like(),
        owner: v.email.clone(),
        version: 1,
        updated: store::now(),
        draft,
    };
    let body = to_document(&saved.draft).map_err(|e| ApiError::internal(&e))?;
    let at = DateTime::from_millis(saved.updated);
    coll.insert_one(doc! {
        "_id": &saved.id, "orgId": org, "owner": &saved.owner, "version": 1_i64, "draft": body,
        "createdAt": at, "updatedAt": at,
    })
    .await?;
    tell(records, org, v, "created", &saved).await;
    Ok(saved)
}

async fn tell(records: &Records, org: &str, v: &Viewer, did: &str, s: &Saved) {
    let what = format!("dashboards.{did}");
    let values = json!({ "sharing": s.draft.sharing, "figures": s.draft.widgets.len(), "mail": s.draft.mail.every });
    audit::publish(records, org, &v.email, &what, (&s.id, s.told_as()), values).await;
}

fn not_yours() -> ApiError {
    ApiError::forbidden(
        "Only who made this dashboard, and the owners and admins it is shared with, can change it.",
    )
}

pub async fn update_of(
    records: &Records,
    org: &str,
    v: &Viewer,
    (id, version): (&str, i64),
    draft: Draft,
) -> ApiResult<Saved> {
    let was = find(records, org, v, id).await?;
    if !was.changed_by(v) {
        return Err(not_yours());
    }
    let draft = checked(records, v, draft, Some(&was.draft))?;
    let next = Saved {
        version: version + 1,
        updated: store::now(),
        draft,
        ..was
    };
    let body = to_document(&next.draft).map_err(|e| ApiError::internal(&e))?;
    let r = store::coll(&records.db, DASHBOARDS)
        .update_one(
            doc! { "_id": id, "orgId": org, "version": version },
            doc! { "$set": { "draft": body, "version": next.version, "updatedAt": DateTime::from_millis(next.updated) } },
        )
        .await?;
    if r.matched_count == 0 {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This dashboard was changed a moment ago. Reload it and try again.",
        ));
    }
    tell(records, org, v, "updated", &next).await;
    Ok(next)
}

pub async fn delete_of(records: &Records, org: &str, v: &Viewer, id: &str) -> ApiResult<Value> {
    let was = find(records, org, v, id).await?;
    if !was.changed_by(v) {
        return Err(not_yours());
    }
    store::coll(&records.db, DASHBOARDS)
        .delete_one(doc! { "_id": id, "orgId": org })
        .await?;
    tell(records, org, v, "deleted", &was).await;
    Ok(json!({ "deleted": true }))
}

// ---- Reading ----

/// The figures of a dashboard, as this person may see them.
async fn read_all(
    records: &Records,
    org: &str,
    v: &Viewer,
    saved: &Saved,
    w: &Window,
) -> Result<Vec<(Widget, Reading)>, mongodb::error::Error> {
    let mut reader = Reader::new(records, org, v, w).await?;
    let mut out = Vec::new();
    for widget in &saved.draft.widgets {
        out.push((widget.clone(), reader.read(&widget.metric).await?));
    }
    Ok(out)
}

fn title_of(w: &Widget, r: &Reading) -> String {
    match (r.state, w.title.is_empty()) {
        ("hidden", _) => "Not for you to see".into(),
        (_, true) => r.label.clone(),
        _ => w.title.clone(),
    }
}

pub async fn data_of(
    records: &Records,
    org: &str,
    v: &Viewer,
    id: &str,
    q: PeriodQuery,
) -> ApiResult<Value> {
    let saved = find(records, org, v, id).await?;
    let (w, _) = scope(&records.db, org, &saved.period(q)).await?;
    let widgets: Vec<Value> = read_all(records, org, v, &saved, &w)
        .await?
        .iter()
        .map(|(widget, r)| {
            let mut one = json!(r);
            one["id"] = json!(widget.id);
            one["title"] = json!(title_of(widget, r));
            one["chart"] = json!(widget.chart);
            // A figure this person may not see is not described either.
            one["metric"] = if r.state == "hidden" {
                Value::Null
            } else {
                json!(widget.metric)
            };
            one
        })
        .collect();
    Ok(json!({
        "dashboard": saved.json(v), "window": window_json(&w), "widgets": widgets,
        "notes": notes::between(records, org, &w).await?,
    }))
}

/// What is behind one figure.
pub async fn behind_of(
    records: &Records,
    org: &str,
    v: &Viewer,
    q: &PeriodQuery,
    m: &Metric,
) -> ApiResult<Value> {
    allow(records, v, m)?;
    let (w, _) = scope(&records.db, org, q).await?;
    let mut reader = Reader::new(records, org, v, &w).await?;
    let reading = reader.read(m).await?;
    let splits = reader.behind(m).await?;
    Ok(json!({ "window": window_json(&w), "reading": reading, "splits": splits }))
}

pub async fn read_of(
    records: &Records,
    org: &str,
    v: &Viewer,
    q: &PeriodQuery,
    m: &Metric,
) -> ApiResult<Value> {
    allow(records, v, m)?;
    let (w, _) = scope(&records.db, org, q).await?;
    let reading = Reader::new(records, org, v, &w).await?.read(m).await?;
    Ok(json!({ "window": window_json(&w), "reading": reading }))
}

// ---- Mails ----

/// A change in words: "+12.5% against before".
pub fn change_words(value: Option<f64>, previous: Option<f64>) -> String {
    change_of(value, previous).map_or(String::new(), |c| {
        let sign = if c >= 0.0 { "+" } else { "" };
        format!("{sign}{}%", round1(c))
    })
}

fn rows_of(w: &Widget, r: &Reading, currency: &str) -> Vec<letter::Row> {
    let better = |value: Option<f64>, previous: Option<f64>| {
        change_of(value, previous)
            .filter(|c| *c != 0.0)
            .map(|c| (c > 0.0) == r.higher_is_better)
    };
    let mut rows = vec![letter::Row {
        label: title_of(w, r),
        value: format_value(r.value, r.format, currency),
        change: change_words(r.value, r.previous),
        good: better(r.value, r.previous),
    }];
    for p in r.parts.iter().take(5) {
        rows.push(letter::Row {
            label: format!("— {}", p.label),
            value: format_value(Some(p.value), r.format, currency),
            change: change_words(Some(p.value), Some(p.previous)),
            good: None,
        });
    }
    rows
}

/// Mails the dashboard to everybody on it; how many. It shows what its owners and admins see: one of them decided who
/// gets it.
pub async fn deliver(
    records: &Records,
    org: &str,
    saved: &Saved,
    now: i64,
    link: &str,
) -> ApiResult<usize> {
    let d = &saved.draft;
    if d.mail.recipients.is_empty() || d.widgets.is_empty() {
        return Err(ApiError::bad_request(
            "Give the dashboard a figure and somebody to mail it to.",
        ));
    }
    let (w, _) = scope(&records.db, org, &saved.period(PeriodQuery::default())).await?;
    let all = Viewer::everything(&saved.owner);
    let read = read_all(records, org, &all, saved, &w).await?;
    let currency = records.currency(org);
    let mut parts = Vec::new();
    if d.mail.summary {
        let figures = read.iter().filter(|(_, r)| r.state == "ok");
        let figures = figures.map(|(w, r)| explain::figure_json(&title_of(w, r), r));
        let given =
            json!({ "period": explain::period_json(&w), "figures": figures.collect::<Vec<_>>() });
        let written = explain::summary(records, org, &given).await;
        parts.extend(written.map(letter::Part::Summary));
    }
    let day = |ms: i64| day_key(ms, w.offset);
    let about = format!(
        "{}\n{} to {}, against {} to {}.",
        d.description,
        day(w.from),
        day(w.to - 1),
        day(w.prev_from),
        day(w.prev_to - 1)
    );
    parts.push(letter::Part::Text(about));
    let rows = read.iter().flat_map(|(w, r)| rows_of(w, r, &currency));
    parts.push(letter::Part::Figures(String::new(), rows.collect()));
    let body = Letter {
        from: mails::org_name(&records.db, org).await,
        title: d.name.clone(),
        parts,
        open: Some((
            "Open the dashboard".into(),
            format!("{link}/dashboards?id={}", saved.id),
        )),
        why: "You get this because an admin added you to this dashboard's mails. They can change or stop them in Analytics.".into(),
    }
    .html();
    let subject = format!("Dashboard: {}", d.name);
    let source = format!("dashboard:{}", saved.id);
    for email in &d.mail.recipients {
        mails::queue(records, org, (&subject, &body), email, &source).await?;
    }
    mails::sent(&records.db, org, &saved.id, now).await?;
    Ok(d.mail.recipients.len())
}

/// The dashboards of an organization that are mailed, with their documents (the mail schedule claims those).
pub async fn mailed(
    db: &Database,
    org: &str,
) -> Result<Vec<(Document, Saved)>, mongodb::error::Error> {
    let f = doc! { "orgId": org, "draft.mail.every": { "$in": ["daily", "weekly", "monthly"] } };
    let rows: Vec<Document> = store::coll(db, DASHBOARDS)
        .find(f)
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|d| Saved::from_doc(&d).map(|s| (d, s)))
        .collect())
}

// ---- Alerts on an own figure ----

/// "<dashboard>/<widget>", as an alert names an own figure.
async fn own_figure(
    db: &Database,
    org: &str,
    name: &str,
) -> Result<Option<(Saved, Widget)>, mongodb::error::Error> {
    let Some((id, widget)) = name.split_once('/') else {
        return Ok(None);
    };
    let saved = any(db, org, id).await?;
    Ok(saved.and_then(|s| {
        let w = s.draft.widgets.iter().find(|w| w.id == widget).cloned()?;
        Some((s, w))
    }))
}

/// The figure an alert watches as a dashboard of one tile; None when it was taken away.
pub async fn watched(
    records: &Records,
    org: &str,
    name: &str,
    w: &Window,
) -> Result<Option<Board>, mongodb::error::Error> {
    let Some((saved, widget)) = own_figure(&records.db, org, name).await? else {
        return Ok(None);
    };
    let all = Viewer::everything(&saved.owner);
    let mut reader = Reader::new(records, org, &all, w).await?;
    let r = reader.read(&widget.metric).await?;
    if r.state == "gone" {
        return Ok(None);
    }
    let tile = Tile {
        key: OWN_FIGURE.into(),
        label: title_of(&widget, &r),
        value: r.value,
        previous: r.previous,
        format: r.format,
        higher_is_better: r.higher_is_better,
        hint: String::new(),
    };
    Ok(Some(Board {
        tiles: vec![tile],
        trends: Vec::new(),
        breakdowns: Vec::new(),
        table: None,
    }))
}

/// An alert on an own figure names one its writer can see; every other alert names none.
pub async fn check_alert(records: &Records, w: &mut Write) -> ApiResult<()> {
    if w.text("tile") != OWN_FIGURE {
        w.values.remove("figure");
        return Ok(());
    }
    let name = w.text("figure").to_owned();
    if w.was("tile") == OWN_FIGURE && w.was("figure") == name {
        return Ok(());
    }
    let viewer = Viewer::of_actor(records, &w.org, &w.actor).await?;
    let rules = readers::rules_of(&records.db, &w.org).await?;
    let found = own_figure(&records.db, &w.org, &name).await?;
    let seen = found.is_some_and(|(s, widget)| {
        let m = &widget.metric;
        let open = m.source != "figures" || rules.open(&viewer, boards::area_of(&m.figure));
        open && s.seen_by(&viewer) && viewer.sees(m, &records.definitions())
    });
    if seen {
        return Ok(());
    }
    let mut e = FieldErrors::new();
    e.insert(
        "figure".into(),
        "Choose a figure of a dashboard you can open: use Watch on its card.".into(),
    );
    Err(ApiError::invalid(e))
}

// ---- Routes ----

async fn viewer(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Viewer> {
    let (user, access) = state.org(headers, org).await?;
    Ok(Viewer::of(&user, &access))
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    let all = list_of(&state.records, &org, &v).await?;
    Ok(Json(json!({
        "dashboards": all.iter().map(|s| s.json(&v)).collect::<Vec<_>>(),
        "templates": templates::for_viewer(&state.records, &v),
    })))
}

async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(d): Json<Draft>,
) -> ApiResult<Response> {
    let v = viewer(&state, &headers, &org).await?;
    let saved = create_of(&state.records, &org, &v, d).await?;
    Ok((StatusCode::CREATED, Json(saved.json(&v))).into_response())
}

async fn one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    Ok(Json(find(&state.records, &org, &v, &id).await?.json(&v)))
}

#[derive(Deserialize)]
struct Change {
    version: i64,
    dashboard: Draft,
}

async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(c): Json<Change>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    let key = (id.as_str(), c.version);
    let saved = update_of(&state.records, &org, &v, key, c.dashboard).await?;
    Ok(Json(saved.json(&v)))
}

async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    Ok(Json(delete_of(&state.records, &org, &v, &id).await?))
}

async fn data(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<PeriodQuery>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    Ok(Json(data_of(&state.records, &org, &v, &id, q).await?))
}

async fn send(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let user = manager(&state, &headers, &org, "mail dashboards").await?;
    let v = Viewer::everything(&user.email);
    let saved = find(&state.records, &org, &v, &id).await?;
    let link = portal_link(&state, &org);
    let sent = deliver(&state.records, &org, &saved, store::now(), &link).await?;
    Ok((StatusCode::CREATED, Json(json!({ "sent": sent }))).into_response())
}

#[derive(Deserialize, Default)]
struct FileQuery {
    #[serde(default)]
    format: String,
}

async fn export(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<PeriodQuery>,
    Query(f): Query<FileQuery>,
) -> ApiResult<Response> {
    let user = holder(&state, &headers, &org, Right::Export, EXPORT).await?;
    let records = &state.records;
    let v = viewer(&state, &headers, &org).await?;
    let saved = find(records, &org, &v, &id).await?;
    let (w, _) = scope(&records.db, &org, &saved.period(q)).await?;
    let mut rows = Vec::new();
    for (widget, r) in read_all(records, &org, &v, &saved, &w).await? {
        let title = title_of(&widget, &r);
        let mut add = |what: &str, value: Value, previous: Value| {
            rows.push(vec![
                json!(title),
                json!(what),
                value,
                previous,
                json!(r.format),
            ]);
        };
        add("Total", json!(r.value), json!(r.previous));
        for p in &r.parts {
            add(&p.label, json!(p.value), json!(p.previous));
        }
        for (bucket, n) in r.buckets.iter().zip(&r.series) {
            add(bucket, json!(n), Value::Null);
        }
    }
    let headers = ["Figure", "Of", "Value", "Compared period", "Unit"];
    let sheet = explorer::Sheet::whole(&headers, rows);
    let about = ("dashboard", saved.told_as());
    explorer::file(records, (&org, &user.email), about, &f.format, &sheet).await
}

async fn catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    let rules = readers::rules_of(&state.records.db, &org).await?;
    Ok(Json(metrics::catalog(&state.records, &v, &rules)))
}

async fn read_metric(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Json(m): Json<Metric>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    Ok(Json(read_of(&state.records, &org, &v, &q, &m).await?))
}

async fn behind_metric(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Json(m): Json<Metric>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    Ok(Json(behind_of(&state.records, &org, &v, &q, &m).await?))
}
