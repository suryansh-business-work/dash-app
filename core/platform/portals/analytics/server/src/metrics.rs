//! A figure somebody picked for a dashboard of their own: what records of any portal did (from the daily totals of
//! [`crate::activity`]), what the organization's apps sent, or a figure of the ready dashboards. Each is read for a
//! period and the one before it, and can be taken apart: which status, category, platform or screen moved it.
//!
//! Nothing here knows a portal by name. What can be picked comes from what the portals say they are made of, and only
//! from fields they called not private. A plain member sees figures of a portal only when they may open that portal,
//! and never those of records that each belong to one person there.

use crate::activity::{self, Counter, Part, Slot, Totals};
use crate::boards;
use crate::business::{Board, Breakdown};
use crate::ingest::{ERROR_EVENTS, FRUSTRATION_EVENTS, SCREEN_VIEW, is_event_name};
use crate::period::{Window, series_from_days};
use crate::readers::{self, Rules};
use crate::store::{self, EVENTS, SESSIONS};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::auth::User;
use portal_engine::def::FieldType;
use portal_engine::definitions::{Book, FieldInfo, ModuleInfo};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::limited;
use portal_engine::mcp::ToolCall;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::Records;
use portal_engine::tenancy::{self, Member, OrgAccess};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

type DbResult<T> = Result<T, mongodb::error::Error>;
/// Counts per (day, value).
type Rows = Vec<(String, String, f64)>;

/// Parts shown of one way to take a figure apart.
const MAX_PARTS: usize = 12;
/// Values one grouping of events may have before the rest is left out.
const MAX_GROUPS: i64 = 20_000;
/// The alert option that reads a figure of somebody's own dashboard; not a figure by itself.
pub const OWN_FIGURE: &str = "dashboard-figure";
/// The ways events of the organization's apps are split.
pub const EVENT_SPLITS: [(&str, &str); 3] = [
    ("platform", "Platform"),
    ("screenName", "Screen"),
    ("appVersion", "App version"),
];
const VISIT_SPLITS: [(&str, &str); 4] = [
    ("platform", "Platform"),
    ("channel", "Channel"),
    ("country", "Country"),
    ("entryScreen", "First screen"),
];

/// Which figure. `source` says which of the other parts count.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Metric {
    /// records (what records of a portal did), events (what the own apps and websites sent) or figures (a figure of
    /// the ready dashboards, like revenue-collected).
    pub source: String,
    /// records: the portal, e.g. crm.
    pub portal: String,
    /// records: the module, e.g. deals.
    pub module: String,
    /// records: created, deleted, reached (got the value of `field`, when created or later) or average (of `number`).
    pub measure: String,
    /// records: a number field to add up (or average) instead of counting records.
    pub number: String,
    /// records: a choice field. events: platform, screenName or appVersion. Without `value` the figure is split by it.
    pub field: String,
    /// Only this value of `field`.
    pub value: String,
    /// events: the event's name, e.g. sign_up.
    pub event: String,
    /// figures: the figure's key, e.g. revenue-collected.
    pub figure: String,
}

/// Whose eyes a figure is read with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer {
    pub email: String,
    /// An owner, an admin or the operator: every figure of the organization.
    pub all: bool,
    portals: Vec<String>,
}

impl Viewer {
    pub fn of(user: &User, access: &OrgAccess) -> Self {
        Self {
            email: user.email.to_lowercase(),
            all: !limited(user, access),
            portals: access.portals.clone(),
        }
    }

    /// The operator, the scheduler and everybody else who works for the whole organization.
    pub fn everything(email: &str) -> Self {
        Self {
            email: email.to_lowercase(),
            all: true,
            portals: Vec::new(),
        }
    }

    pub fn of_member(m: &Member) -> Self {
        Self {
            email: m.email.to_lowercase(),
            all: m.role != "member",
            portals: m.portals.clone(),
        }
    }

    pub fn of_call(call: &ToolCall) -> Self {
        match &call.person {
            Some(p) => Self::of(&p.user, &p.access),
            None => Self::everything(&call.actor.email),
        }
    }

    /// The person behind a write: a member with their own portals; else the operator or the platform team, who were
    /// let in without being members.
    pub async fn of_actor(records: &Records, org: &str, email: &str) -> DbResult<Self> {
        let members = tenancy::members(&records.db, org).await?;
        let one = members.iter().find(|m| m.email.eq_ignore_ascii_case(email));
        Ok(one.map_or_else(|| Self::everything(email), Self::of_member))
    }

    /// Whether this person may open the portal.
    pub fn opens(&self, portal: &str) -> bool {
        self.all || self.portals.iter().any(|p| p == portal)
    }

    fn sees_module(&self, portal: &str, m: &ModuleInfo) -> bool {
        self.all || (m.owner.is_none() && self.portals.iter().any(|p| p == portal))
    }

    /// Whether this person may know the figure. One of a portal nobody heard of is only an owner's or admin's.
    pub fn sees(&self, metric: &Metric, book: &Book) -> bool {
        self.all
            || metric.source != "records"
            || book
                .module(&metric.portal, &metric.module)
                .is_some_and(|m| self.sees_module(&metric.portal, m))
    }
}

fn is_number(f: &FieldInfo) -> bool {
    !f.private && f.kind.is_numeric()
}

fn number_of<'a>(m: &'a ModuleInfo, key: &str) -> Option<&'a FieldInfo> {
    m.field(key).filter(|f| is_number(f))
}

fn unit_of(m: &ModuleInfo, number: &str) -> &'static str {
    match number_of(m, number) {
        Some(f) if f.kind == FieldType::Currency => "currency",
        _ => "number",
    }
}

/// The figures of the ready dashboards people may pick: none of the platform team's own.
pub fn figure_options(records: &Records) -> Vec<(String, String)> {
    let alerts = records.def.modules.iter().find(|m| m.id == "alerts");
    let tile = alerts.and_then(|m| m.fields.iter().find(|f| f.key == "tile"));
    tile.into_iter()
        .flat_map(|f| f.options.iter())
        .filter(|o| boards::area_of(&o.value) != "testing" && o.value != OWN_FIGURE)
        .map(|o| (o.value.clone(), o.label.clone()))
        .collect()
}

/// Says what is wrong with a figure, in words for the person picking it.
pub fn check(records: &Records, m: &Metric) -> Result<(), String> {
    match m.source.as_str() {
        "figures" => {
            let known = figure_options(records).iter().any(|(k, _)| *k == m.figure);
            known.then_some(()).ok_or_else(|| "Choose a figure.".into())
        }
        "events" => {
            if !is_event_name(&m.event) {
                return Err("Choose an event: its name is snake_case, like sign_up.".into());
            }
            let known = m.field.is_empty() || EVENT_SPLITS.iter().any(|(k, _)| *k == m.field);
            known
                .then_some(())
                .ok_or_else(|| "Split events by platform, screenName or appVersion.".into())
        }
        "records" => check_records(&records.definitions(), m),
        _ => Err("Choose what to count: records, events or figures.".into()),
    }
}

fn check_records(book: &Book, m: &Metric) -> Result<(), String> {
    let module = book
        .module(&m.portal, &m.module)
        .filter(|x| !x.admin_only)
        .ok_or("Choose a portal and what to count in it.")?;
    if !m.number.is_empty() && number_of(module, &m.number).is_none() {
        return Err(format!("{} has no number like that.", module.name));
    }
    if !m.field.is_empty() && !activity::countable(module).contains(&m.field.as_str()) {
        return Err(format!("{} cannot be split by that.", module.name));
    }
    let (split, number) = (!m.field.is_empty(), !m.number.is_empty());
    match m.measure.as_str() {
        "created" => Ok(()),
        "reached" if split => Ok(()),
        "reached" => Err("Choose the field and value the records must reach.".into()),
        "deleted" if !split && !number => Ok(()),
        "deleted" => Err("Deleted records can only be counted as a whole.".into()),
        "average" if !number => Err("Choose the number to average.".into()),
        "average" if split => Err("An average is over all records: leave the split out.".into()),
        "average" => Ok(()),
        _ => Err("Choose created, reached, deleted or average.".into()),
    }
}

/// What a figure is called when nobody named it.
pub fn label_of(records: &Records, m: &Metric) -> String {
    match m.source.as_str() {
        "figures" => figure_options(records)
            .into_iter()
            .find(|(k, _)| *k == m.figure)
            .map_or_else(|| m.figure.clone(), |(_, l)| l),
        "events" if m.value.is_empty() => m.event.clone(),
        "events" => format!("{} ({})", m.event, m.value),
        _ => records_label(&records.definitions(), m),
    }
}

/// "Deals: Value (Stage: Won)", "Tickets created by priority", "Average Orders: Total".
fn records_label(book: &Book, m: &Metric) -> String {
    let Some(module) = book.module(&m.portal, &m.module) else {
        return format!("{} {}", m.portal, m.module);
    };
    let mut label = match number_of(module, &m.number) {
        Some(f) => format!("{}: {}", module.name, f.label),
        None => module.name.clone(),
    };
    match m.measure.as_str() {
        "average" => label = format!("Average {label}"),
        "created" | "deleted" => label = format!("{label} {}", m.measure),
        _ => {}
    }
    if let Some(f) = module.field(&m.field) {
        if m.value.is_empty() {
            label.push_str(&format!(" by {}", f.label.to_lowercase()));
        } else {
            label.push_str(&format!(" ({}: {})", f.label, option_label(f, &m.value)));
        }
    }
    label
}

fn option_label(f: &FieldInfo, value: &str) -> String {
    match (f.kind, value) {
        (FieldType::Boolean, "yes") => "Yes".into(),
        (FieldType::Boolean, "no") => "No".into(),
        _ => f.option_label(value).to_owned(),
    }
}

/// Where the records behind a figure are listed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    pub portal: String,
    pub section: String,
    pub label: String,
}

/// A figure read for a period.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    /// ok, hidden (not for this person), gone (what it counts no longer exists) or waiting (nothing counted yet).
    pub state: &'static str,
    pub label: String,
    pub format: &'static str,
    pub higher_is_better: bool,
    pub value: Option<f64>,
    pub previous: Option<f64>,
    pub buckets: Vec<String>,
    /// Empty for a figure that has no course over the period.
    pub series: Vec<f64>,
    /// The figure by the values of its field, largest first.
    pub parts: Vec<Part>,
    /// The first day records were counted, when that is inside the compared time.
    pub since: Option<String>,
    pub place: Option<Place>,
}

impl Reading {
    fn empty(state: &'static str, label: String) -> Self {
        Self {
            state,
            label,
            format: "number",
            higher_is_better: true,
            value: None,
            previous: None,
            buckets: Vec::new(),
            series: Vec::new(),
            parts: Vec::new(),
            since: None,
            place: None,
        }
    }
}

/// One way to take a figure apart.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Split {
    pub key: String,
    pub label: String,
    pub format: &'static str,
    pub parts: Vec<Part>,
}

fn counter_of(m: &Metric) -> Counter {
    let number = |of: &str| format!("{of}.{}", m.number);
    match (m.measure.as_str(), m.number.is_empty()) {
        ("average", _) => Counter {
            total: number("enteredSum"),
            divided_by: Some(number("entered")),
        },
        ("reached", false) => Counter::of(number("reachedSum")),
        (_, false) => Counter::of(number("createdSum")),
        (what, true) => Counter::of(what),
    }
}

/// Minutes east of UTC as MongoDB reads them.
fn time_zone(offset: i64) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    format!("{sign}{:02}:{:02}", offset.abs() / 60, offset.abs() % 60)
}

/// Rows of `coll` in a time per day and value of `by`, counted by the database.
async fn grouped(
    db: &Database,
    org: &str,
    (coll, time): (&str, &str),
    filter: &Document,
    by: &str,
    (from, to, offset): (i64, i64, i64),
) -> DbResult<Rows> {
    let mut f = doc! { "orgId": org, time: { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) } };
    f.extend(filter.clone());
    let day = doc! { "$dateToString": { "format": "%Y-%m-%d", "date": format!("${time}"), "timezone": time_zone(offset) } };
    let mut id = doc! { "day": day };
    if !by.is_empty() {
        id.insert("by", format!("${by}"));
    }
    let rows: Vec<Document> = store::coll(db, coll)
        .aggregate([
            doc! { "$match": f },
            doc! { "$group": { "_id": id, "n": { "$sum": 1_i64 } } },
            doc! { "$limit": MAX_GROUPS },
        ])
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .filter_map(|d| {
            let id = d.get_document("_id").ok()?;
            let n = store::int(d, "n") as f64;
            Some((store::s(id, "day"), store::s(id, "by"), n))
        })
        .collect())
}

/// The parts of two counts, largest first.
fn parts_of(now: &[(String, String, f64)], before: &[(String, String, f64)]) -> Vec<Part> {
    let mut all: HashMap<&str, (f64, f64)> = HashMap::new();
    for (_, by, n) in now {
        all.entry(by).or_default().0 += n;
    }
    for (_, by, n) in before {
        all.entry(by).or_default().1 += n;
    }
    let mut out: Vec<Part> = all
        .into_iter()
        .map(|(key, (value, previous))| Part {
            key: key.to_owned(),
            label: if key.is_empty() { "Not known" } else { key }.to_owned(),
            value,
            previous,
        })
        .collect();
    out.sort_by(|a, b| b.value.total_cmp(&a.value).then(a.key.cmp(&b.key)));
    out
}

/// The parts that moved the most first, as many as a page shows.
fn by_change(mut parts: Vec<Part>) -> Vec<Part> {
    let moved = |p: &Part| (p.value - p.previous).abs();
    parts.sort_by(|a, b| moved(b).total_cmp(&moved(a)).then(a.key.cmp(&b.key)));
    parts.truncate(MAX_PARTS);
    parts
}

/// A breakdown of the period next to the same one of the compared period.
fn side_by_side(now: &Breakdown, before: Option<&Breakdown>) -> Split {
    let mut parts: Vec<Part> = now
        .slices
        .iter()
        .map(|s| Part {
            key: s.key.clone(),
            label: s.label.clone(),
            value: s.value,
            previous: 0.0,
        })
        .collect();
    for s in before.into_iter().flat_map(|b| b.slices.iter()) {
        match parts.iter_mut().find(|p| p.key == s.key) {
            Some(p) => p.previous = s.value,
            None => parts.push(Part {
                key: s.key.clone(),
                label: s.label.clone(),
                value: 0.0,
                previous: s.value,
            }),
        }
    }
    Split {
        key: now.key.clone(),
        label: now.title.clone(),
        format: now.format,
        parts: by_change(parts),
    }
}

/// Reads figures of one period; a ready dashboard that several of them are on is made once.
pub struct Reader<'a> {
    records: &'a Records,
    org: &'a str,
    viewer: &'a Viewer,
    w: &'a Window,
    since: Option<String>,
    rules: Rules,
    made: HashMap<String, Option<Board>>,
}

impl<'a> Reader<'a> {
    pub async fn new(
        records: &'a Records,
        org: &'a str,
        viewer: &'a Viewer,
        w: &'a Window,
    ) -> DbResult<Self> {
        Ok(Self {
            records,
            org,
            viewer,
            w,
            since: activity::since(&records.db, org).await?,
            rules: readers::rules_of(&records.db, org).await?,
            made: HashMap::new(),
        })
    }

    async fn board(&mut self, area: &str) -> DbResult<Option<&Board>> {
        if !self.made.contains_key(area) {
            let db = &self.records.db;
            let made = boards::load(db, self.org, area, self.w, store::now()).await?;
            self.made.insert(area.to_owned(), made);
        }
        Ok(self.made.get(area).and_then(Option::as_ref))
    }

    /// Whether this person may know the figure: it is of a portal, and on a dashboard, they may open.
    fn open(&self, m: &Metric) -> bool {
        self.viewer.sees(m, &self.records.definitions())
            && (m.source != "figures" || self.rules.open(self.viewer, boards::area_of(&m.figure)))
    }

    pub async fn read(&mut self, m: &Metric) -> DbResult<Reading> {
        if !self.open(m) {
            return Ok(Reading::empty("hidden", String::new()));
        }
        let label = label_of(self.records, m);
        if check(self.records, m).is_err() {
            return Ok(Reading::empty("gone", label));
        }
        match m.source.as_str() {
            "figures" => self.figure(m, label).await,
            "events" => self.events(m, label).await,
            _ => self.counted(m, label).await,
        }
    }

    async fn figure(&mut self, m: &Metric, label: String) -> DbResult<Reading> {
        let board = self.board(boards::area_of(&m.figure)).await?;
        let Some(t) = board.and_then(|b| b.value(&m.figure)) else {
            return Ok(Reading::empty("gone", label));
        };
        Ok(Reading {
            format: t.format,
            higher_is_better: t.higher_is_better,
            value: t.value,
            previous: t.previous,
            ..Reading::empty("ok", label)
        })
    }

    async fn events(&self, m: &Metric, label: String) -> DbResult<Reading> {
        let by = if m.value.is_empty() { &m.field } else { "" };
        let source = (EVENTS, "occurredAt");
        let (now, before) = self.both(source, &event_filter(m), by).await?;
        let total = |rows: &Rows| rows.iter().map(|r| r.2).sum::<f64>();
        let mut parts = if by.is_empty() {
            Vec::new()
        } else {
            parts_of(&now, &before)
        };
        parts.truncate(MAX_PARTS);
        let bad = |names: &[&str]| names.contains(&m.event.as_str());
        Ok(Reading {
            value: Some(total(&now)),
            previous: Some(total(&before)),
            series: series_from_days(now.iter().map(|(d, _, n)| (d.as_str(), *n)), self.w),
            buckets: self.w.buckets.clone(),
            parts,
            higher_is_better: !bad(&ERROR_EVENTS) && !bad(&FRUSTRATION_EVENTS),
            ..Reading::empty("ok", label)
        })
    }

    async fn both(
        &self,
        source: (&str, &str),
        filter: &Document,
        by: &str,
    ) -> DbResult<(Rows, Rows)> {
        let (db, w) = (&self.records.db, self.w);
        let now = (w.from, w.to, w.offset);
        let before = (w.prev_from, w.prev_to, w.offset);
        Ok((
            grouped(db, self.org, source, filter, by, now).await?,
            grouped(db, self.org, source, filter, by, before).await?,
        ))
    }

    async fn totals(&self, m: &Metric, field: &str, value: Option<&str>) -> DbResult<Totals> {
        let slot = Slot {
            portal: &m.portal,
            module: &m.module,
            field,
            value,
        };
        let since = self.since.as_deref();
        activity::read(
            &self.records.db,
            self.org,
            slot,
            &counter_of(m),
            self.w,
            since,
        )
        .await
    }

    async fn counted(&self, m: &Metric, label: String) -> DbResult<Reading> {
        let book = self.records.definitions();
        let Some(module) = book.module(&m.portal, &m.module) else {
            return Ok(Reading::empty("gone", label));
        };
        let narrowed = (!m.value.is_empty()).then_some(m.value.as_str());
        let t = self.totals(m, &m.field, narrowed).await?;
        let mut parts = match module.field(&m.field) {
            Some(f) if narrowed.is_none() => named(t.parts, f),
            _ => Vec::new(),
        };
        parts.truncate(MAX_PARTS);
        let before = &activity::spans(self.w)[1].0;
        Ok(Reading {
            format: unit_of(module, &m.number),
            value: t.value,
            previous: t.previous,
            buckets: activity::buckets(self.w),
            series: t.series,
            parts,
            since: self.since.clone().filter(|s| s > before),
            place: module.section.as_ref().map(|s| Place {
                portal: m.portal.clone(),
                section: s.clone(),
                label: module.name.clone(),
            }),
            ..Reading::empty(if t.value.is_some() { "ok" } else { "waiting" }, label)
        })
    }

    /// What is behind a figure: each way to take it apart, the parts that moved the most first.
    pub async fn behind(&mut self, m: &Metric) -> DbResult<Vec<Split>> {
        if !self.open(m) || check(self.records, m).is_err() {
            return Ok(Vec::new());
        }
        match m.source.as_str() {
            "figures" => self.behind_figure(&m.figure).await,
            "events" => {
                let source = (EVENTS, "occurredAt");
                self.splits(source, &event_filter(m), &EVENT_SPLITS).await
            }
            _ => self.behind_records(m).await,
        }
    }

    async fn splits(
        &self,
        source: (&str, &str),
        filter: &Document,
        by: &[(&str, &str)],
    ) -> DbResult<Vec<Split>> {
        let mut out = Vec::new();
        for (key, label) in by {
            let (now, before) = self.both(source, filter, key).await?;
            out.push(Split {
                key: (*key).to_owned(),
                label: (*label).to_owned(),
                format: "number",
                parts: by_change(parts_of(&now, &before)),
            });
        }
        Ok(out)
    }

    async fn behind_records(&self, m: &Metric) -> DbResult<Vec<Split>> {
        let book = self.records.definitions();
        let Some(module) = book.module(&m.portal, &m.module) else {
            return Ok(Vec::new());
        };
        // A day's totals know one field at a time: of the records that reached a stage, only the stages are known.
        let fields = match m.measure.as_str() {
            "created" if m.field.is_empty() => activity::countable(module),
            "created" | "reached" => vec![m.field.as_str()],
            _ => Vec::new(),
        };
        let mut out = Vec::new();
        for f in fields.into_iter().filter_map(|k| module.field(k)) {
            let parts = self.totals(m, &f.key, None).await?.parts;
            out.push(Split {
                key: f.key.clone(),
                label: f.label.clone(),
                format: unit_of(module, &m.number),
                parts: by_change(named(parts, f)),
            });
        }
        Ok(out)
    }

    async fn behind_figure(&mut self, key: &str) -> DbResult<Vec<Split>> {
        let any_of = |names: &[&str]| doc! { "eventName": { "$in": names } };
        let one = |name: &str| doc! { "eventName": name };
        let with_name = [&[("eventName", "Event")][..], &EVENT_SPLITS[..]].concat();
        let of_events = match key {
            "product-events" => Some((doc! {}, &with_name[..])),
            "product-errors" => Some((any_of(&ERROR_EVENTS), &with_name[..])),
            "product-frustration" => Some((any_of(&FRUSTRATION_EVENTS), &with_name[..])),
            "product-screen-views" => Some((one(SCREEN_VIEW), &EVENT_SPLITS[..])),
            "growth-signups" => Some((one(boards::SIGN_UP), &EVENT_SPLITS[..])),
            _ => None,
        };
        if let Some((filter, by)) = of_events {
            return self.splits((EVENTS, "occurredAt"), &filter, by).await;
        }
        let area = boards::area_of(key).to_owned();
        if area == "product" {
            // How people use the product is told by the visits it is made of.
            let visits = (SESSIONS, "startedAt");
            return self.splits(visits, &doc! {}, &VISIT_SPLITS).await;
        }
        let w = self.w;
        let earlier = Window {
            from: w.prev_from,
            to: w.prev_to,
            ..w.clone()
        };
        let db = &self.records.db;
        let before = boards::load(db, self.org, &area, &earlier, store::now()).await?;
        let same = |key: &str| {
            let all = before.as_ref().map(|b| b.breakdowns.iter());
            all.and_then(|mut l| l.find(|b| b.key == key))
        };
        let now = self.board(&area).await?;
        Ok(now
            .into_iter()
            .flat_map(|b| b.breakdowns.iter())
            .map(|b| side_by_side(b, same(&b.key)))
            .collect())
    }
}

fn event_filter(m: &Metric) -> Document {
    let mut f = doc! { "eventName": &m.event };
    if !m.value.is_empty() && !m.field.is_empty() {
        f.insert(&m.field, &m.value);
    }
    f
}

fn named(mut parts: Vec<Part>, f: &FieldInfo) -> Vec<Part> {
    for p in &mut parts {
        p.label = option_label(f, &p.key);
    }
    parts
}

/// Everything this person can put on a dashboard.
pub fn catalog(records: &Records, viewer: &Viewer, rules: &Rules) -> Value {
    let pair = |(k, l): (&str, &str)| json!({ "value": k, "label": l });
    let field = |f: &FieldInfo| {
        let options: Vec<Value> = if f.kind == FieldType::Boolean {
            vec![pair(("yes", "Yes")), pair(("no", "No"))]
        } else {
            let shown = f.options.iter().filter(|o| !o.hidden);
            shown.map(|o| pair((&o.value, &o.label))).collect()
        };
        json!({ "key": f.key, "label": f.label, "options": options })
    };
    let module = |m: &ModuleInfo| {
        let fields = activity::countable(m);
        let fields = fields.into_iter().filter_map(|k| m.field(k)).map(field);
        let numbers = m.fields.iter().filter(|f| is_number(f));
        json!({
            "id": m.id, "name": m.name, "fields": fields.collect::<Vec<_>>(),
            "numbers": numbers.map(|f| pair((&f.key, &f.label))).collect::<Vec<_>>(),
        })
    };
    let book = records.definitions();
    let portals: Vec<Value> = book
        .portals
        .iter()
        .filter(|p| p.id != records.def.id)
        .filter_map(|p| {
            let seen = |m: &&ModuleInfo| !m.admin_only && viewer.sees_module(&p.id, m);
            let modules: Vec<Value> = p.modules.iter().filter(seen).map(module).collect();
            (!modules.is_empty()).then(|| json!({ "id": p.id, "name": p.name, "modules": modules }))
        })
        .collect();
    let mut figures = figure_options(records);
    figures.retain(|(k, _)| rules.open(viewer, boards::area_of(k)));
    json!({
        "portals": portals,
        "figures": figures.iter().map(|(k, l)| pair((k, l))).collect::<Vec<_>>(),
        "eventSplits": EVENT_SPLITS.map(pair),
    })
}

/// Refuses, in words, a figure this person may not see or that cannot be read.
pub fn allow(records: &Records, viewer: &Viewer, m: &Metric) -> ApiResult<()> {
    if !viewer.sees(m, &records.definitions()) {
        return Err(ApiError::forbidden(
            "You can only use figures of portals you may open.",
        ));
    }
    check(records, m).map_err(ApiError::bad_request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::business::Slice;

    #[test]
    fn names_time_zones_as_the_database_reads_them() {
        assert_eq!(time_zone(330), "+05:30");
        assert_eq!(time_zone(-300), "-05:00");
        assert_eq!(time_zone(0), "+00:00");
    }

    #[test]
    fn puts_what_moved_the_most_first() {
        let row = |by: &str, n: f64| ("2026-12-01".to_owned(), by.to_owned(), n);
        let now = [row("web", 10.0), row("ios", 50.0), row("", 1.0)];
        let before = [row("web", 60.0), row("ios", 48.0), row("android", 5.0)];
        let parts = parts_of(&now, &before);
        assert_eq!((parts[0].key.as_str(), parts[0].previous), ("ios", 48.0));
        let moved = by_change(parts);
        assert_eq!(
            moved.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(),
            ["web", "android", "ios", "Not known"]
        );
    }

    #[test]
    fn lays_two_breakdowns_side_by_side() {
        let of = |slices: &[(&str, f64)]| Breakdown {
            key: "by-method".into(),
            title: "By method".into(),
            format: "currency",
            slices: slices
                .iter()
                .map(|(k, v)| Slice {
                    key: (*k).into(),
                    label: (*k).into(),
                    value: *v,
                })
                .collect(),
        };
        let s = side_by_side(
            &of(&[("upi", 5.0), ("card", 1.0)]),
            Some(&of(&[("upi", 4.0), ("cash", 9.0)])),
        );
        assert_eq!(
            s.parts
                .iter()
                .map(|p| (p.key.as_str(), p.value, p.previous))
                .collect::<Vec<_>>(),
            [("cash", 0.0, 9.0), ("card", 1.0, 0.0), ("upi", 5.0, 4.0)]
        );
    }
}
