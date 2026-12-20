//! Website campaigns: top bars, pop-ups, corner cards and seasonal looks on the organization's own website. One script
//! tag shows what is live; people's answers come back as counters and leads. The rules of a campaign are here; what the
//! website calls is in `public.rs`, the figures and leads in `results.rs`.

mod api;
mod public;
mod results;
mod simulate;
#[cfg(test)]
mod tests;

pub use api::{router, tools};
pub use public::{contact_of, path_of, public_router};
pub use results::{LEADS, PEOPLE, STATS, new_leads};

use crate::asks::{self, Ask};
use crate::common::{Viewer, conflict, fields, refuse, settings};
use crate::store::{self, Kept, Row};
use crate::util::{DAY_MS, instant, now_ms, parse_instant};
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use portal_engine::values::{days_from_civil, parse_date};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const CAMPAIGNS: &str = "_web_campaigns";
/// What a campaign was before each change.
pub const VERSIONS: &str = "_web_versions";
const KEEP_VERSIONS: usize = 10;
const MAX_CAMPAIGNS: usize = 200;
const KINDS: [&str; 4] = ["bar", "popup", "card", "look"];
const LETTERS: [&str; 4] = ["a", "b", "c", "d"];

/// One version of the message of a campaign. With more than one, each visitor keeps seeing the same.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Variant {
    /// a, b, c or d; given by the server when empty.
    pub id: String,
    /// How often it shows next to the others, 1 to 100.
    pub weight: i64,
    pub title: String,
    pub text: String,
    pub button_label: String,
    /// Where the button goes: https://… or a path of the website like /sale.
    pub button_link: String,
    /// The https address of a picture.
    pub image: String,
    /// Background and text colours as #rrggbb; the script's own when empty.
    pub background: String,
    pub color: String,
}

/// The form of a pop-up or corner card. An email address is always asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Form {
    pub on: bool,
    pub ask_name: bool,
    pub ask_phone: bool,
    /// Offers a text box for a message; nobody has to fill it in.
    pub ask_message: bool,
    /// What a person agrees to, with a tick they set themselves.
    pub consent: String,
    /// What they read after sending it.
    pub thanks: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct WebCampaign {
    pub name: String,
    /// bar (top of the page), popup, card (corner) or look (a seasonal look: an accent colour and a ribbon).
    pub kind: String,
    /// draft, waiting (for approval), on, paused or ended; changed with start, pause and stop only.
    pub status: String,
    /// From when and until when, as ISO 8601 instants; open when empty.
    pub starts_at: String,
    pub ends_at: String,
    /// The same days every year.
    pub yearly: bool,
    /// Paths it shows on ("/", "/shop/*"); every page when empty.
    pub pages: Vec<String>,
    /// Paths it never shows on.
    pub except_pages: Vec<String>,
    /// any, mobile or desktop.
    pub device: String,
    /// load, delay (seconds), scroll (percent) or exit (the pointer leaves the page).
    pub trigger: String,
    pub trigger_value: i64,
    /// Hours until somebody who closed it sees it again; 0 is never again.
    pub again_hours: i64,
    /// Of several for the same place the highest shows, 0 to 100.
    pub priority: i64,
    pub variants: Vec<Variant>,
    pub form: Form,
    /// The accent colour of a seasonal look, as #rrggbb.
    pub accent: String,
    /// The version everybody sees since the test was decided.
    pub winner: String,
}

impl Default for WebCampaign {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: "popup".into(),
            status: "draft".into(),
            starts_at: String::new(),
            ends_at: String::new(),
            yearly: false,
            pages: Vec::new(),
            except_pages: Vec::new(),
            device: "any".into(),
            trigger: "load".into(),
            trigger_value: 0,
            again_hours: 168,
            priority: 50,
            variants: Vec::new(),
            form: Form::default(),
            accent: String::new(),
            winner: String::new(),
        }
    }
}

impl Kept for WebCampaign {
    const COLL: &'static str = CAMPAIGNS;
    const GONE: &'static str = "This website campaign no longer exists.";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Version {
    pub campaign: String,
    pub was: WebCampaign,
}

impl Kept for Version {
    const COLL: &'static str = VERSIONS;
    const GONE: &'static str = "This version no longer exists.";
}

// ---- Rules ----

fn hex(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c.chars().skip(1).all(|x| x.is_ascii_hexdigit())
}

/// A path pattern: starts with a slash, no spaces, a star only at its end.
fn pattern(p: &str) -> bool {
    let body = p.strip_suffix('*').unwrap_or(p);
    body.starts_with('/') && p.len() <= 200 && !body.contains(['*', ' ', '?', '#'])
}

pub fn web_link(l: &str) -> bool {
    let path = l.starts_with('/') && !l.starts_with("//") && !l.contains('\\');
    l.len() <= 2000
        && (path || url::Url::parse(l).is_ok_and(|u| matches!(u.scheme(), "http" | "https")))
}

fn longer(s: &str, max: usize) -> bool {
    s.chars().count() > max
}

impl Variant {
    fn problem(&self, kind: &str, form: bool) -> Option<&'static str> {
        if !(1..=100).contains(&self.weight) {
            return Some("Give each version a weight from 1 to 100");
        }
        if self.title.is_empty() && self.text.is_empty() && kind != "look" {
            return Some("Each version needs a title or a text");
        }
        if longer(&self.title, 120) || longer(&self.text, 600) || longer(&self.button_label, 40) {
            return Some(
                "Keep the title under 120, the text under 600 and the button under 40 characters",
            );
        }
        if !form && self.button_label.is_empty() != self.button_link.is_empty() {
            return Some("A button needs a label and a link");
        }
        if !self.button_link.is_empty() && !web_link(&self.button_link) {
            return Some("The button goes to https://… or to a path like /sale");
        }
        if !self.image.is_empty() && !(self.image.starts_with("https://") && web_link(&self.image))
        {
            return Some("The picture needs an https:// address");
        }
        let colours = [&self.background, &self.color];
        if colours.iter().any(|c| !c.is_empty() && !hex(c)) {
            return Some("Write colours like #1a2b3c");
        }
        None
    }
}

impl WebCampaign {
    fn window(&self) -> (Option<i64>, Option<i64>) {
        (parse_instant(&self.starts_at), parse_instant(&self.ends_at))
    }

    /// Its days at `now`: for a yearly one those it is in, or else the next ones.
    fn days(&self, now: i64) -> (Option<i64>, Option<i64>) {
        let (Some(start), Some(end)) = self.window() else {
            return self.window();
        };
        if !self.yearly {
            return (Some(start), Some(end));
        }
        let civil = |ms: i64| parse_date(&instant(ms)[..10]).unwrap_or((1970, 1, 1));
        let (from, month, day) = civil(start);
        let this = civil(now).0.max(from);
        let next = (this - 1..=this + 1)
            .map(|y| days_from_civil(y, month, day) * DAY_MS + start.rem_euclid(DAY_MS))
            .find(|s| *s >= start && s + (end - start) >= now)
            .unwrap_or(start);
        (Some(next), Some(next + (end - start)))
    }

    /// draft, waiting, paused, ended, scheduled or live.
    pub fn state(&self, now: i64) -> &'static str {
        match self.status.as_str() {
            "draft" => return "draft",
            "waiting" => return "waiting",
            "paused" => return "paused",
            "on" => {}
            _ => return "ended",
        }
        match self.days(now) {
            (_, Some(end)) if end < now => "ended",
            (Some(start), _) if start > now => "scheduled",
            _ => "live",
        }
    }

    /// Trims what was typed, gives every version its letter, and drops what its kind has no use for.
    fn tidy(mut self) -> Self {
        let clean = |all: Vec<String>| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            for p in all.iter().map(|p| p.trim().to_owned()) {
                if !p.is_empty() && !out.contains(&p) {
                    out.push(p);
                }
            }
            out
        };
        self.name = self.name.trim().into();
        self.pages = clean(self.pages);
        self.except_pages = clean(self.except_pages);
        if self.kind == "look" {
            self.variants.truncate(1);
            self.trigger = "load".into();
        }
        if !["popup", "card"].contains(&self.kind.as_str()) {
            self.form = Form::default();
        }
        let mut used: Vec<String> = Vec::new();
        for v in &mut self.variants {
            for t in [
                &mut v.title,
                &mut v.text,
                &mut v.button_label,
                &mut v.button_link,
                &mut v.image,
            ] {
                *t = t.trim().into();
            }
            if !LETTERS.contains(&v.id.as_str()) || used.contains(&v.id) {
                v.id = String::new();
            }
            used.push(v.id.clone());
        }
        for v in &mut self.variants {
            if v.id.is_empty()
                && let Some(free) = LETTERS.iter().find(|l| !used.iter().any(|u| u == *l))
            {
                v.id = (*free).into();
                used.push((*free).into());
            }
        }
        if !self.variants.iter().any(|v| v.id == self.winner) {
            self.winner = String::new();
        }
        self
    }

    fn problems(&self) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        if self.name.is_empty() || longer(&self.name, 120) {
            out.push(("name", "Give it a name of up to 120 characters"));
        }
        if !KINDS.contains(&self.kind.as_str()) {
            out.push(("kind", "Pick what it is"));
        }
        let (start, end) = self.window();
        for (key, given, read) in [
            ("startsAt", &self.starts_at, start),
            ("endsAt", &self.ends_at, end),
        ] {
            if !given.is_empty() && read.is_none() {
                out.push((key, "Pick a day and time"));
            }
        }
        let length = start.zip(end).map(|(s, e)| e - s);
        if length.is_some_and(|l| l <= 0) {
            out.push(("endsAt", "It has to end after it starts"));
        }
        if self.yearly && length.is_none_or(|l| l >= 366 * DAY_MS) {
            out.push((
                "yearly",
                "A yearly one needs a start and an end within a year",
            ));
        }
        for (key, pages) in [("pages", &self.pages), ("exceptPages", &self.except_pages)] {
            if pages.len() > 30 || pages.iter().any(|p| !pattern(p)) {
                let m = "Write up to 30 paths like /sale or /shop/*, one per line";
                out.push((key, m));
            }
        }
        if !["any", "mobile", "desktop"].contains(&self.device.as_str()) {
            out.push(("device", "Pick the devices"));
        }
        match (self.trigger.as_str(), self.trigger_value) {
            ("load" | "exit", _) | ("delay", 1..=600) | ("scroll", 1..=100) => {}
            ("delay" | "scroll", _) => out.push((
                "triggerValue",
                "Wait 1 to 600 seconds, or until 1 to 100 percent was scrolled",
            )),
            _ => out.push(("trigger", "Pick when it shows")),
        }
        if !(0..=8760).contains(&self.again_hours) {
            out.push(("againHours", "Give 0 to 8,760 hours"));
        }
        if !(0..=100).contains(&self.priority) {
            out.push(("priority", "Give a number from 0 to 100"));
        }
        let wrong = |v: &Variant| v.problem(&self.kind, self.form.on);
        if self.variants.is_empty() || self.variants.len() > LETTERS.len() {
            out.push(("variants", "Give it one to four versions"));
        } else if let Some(p) = self.variants.iter().find_map(wrong) {
            out.push(("variants", p));
        }
        let f = &self.form;
        if f.on
            && (f.consent.trim().is_empty() || longer(&f.consent, 400) || longer(&f.thanks, 300))
        {
            let m = "Say what people agree to in up to 400 characters, and thank them in up to 300";
            out.push(("form", m));
        }
        if self.kind == "look" && !hex(&self.accent) {
            out.push(("accent", "Pick the accent colour, like #c2185b"));
        }
        out
    }

    /// Whether the two can be on one page at one time, so that only the one with the higher priority shows.
    fn meets(&self, other: &Self, now: i64) -> bool {
        let open = |c: &Self| ["live", "scheduled"].contains(&c.state(now));
        if self.kind != other.kind || !open(self) || !open(other) {
            return false;
        }
        let ((s1, e1), (s2, e2)) = (self.days(now), other.days(now));
        let before = |e: Option<i64>, s: Option<i64>| e.zip(s).is_some_and(|(e, s)| e <= s);
        let one_device =
            self.device == other.device || self.device == "any" || other.device == "any";
        !before(e1, s2) && !before(e2, s1) && one_device && share_a_page(&self.pages, &other.pages)
    }
}

/// Whether two lists of path patterns have a page in common (an empty list is every page).
fn share_a_page(a: &[String], b: &[String]) -> bool {
    let meet = |x: &String, y: &String| match (x.strip_suffix('*'), y.strip_suffix('*')) {
        (Some(p), Some(q)) => p.starts_with(q) || q.starts_with(p),
        (Some(p), None) => y.starts_with(p),
        (None, Some(q)) => x.starts_with(q),
        (None, None) => x == y,
    };
    a.is_empty() || b.is_empty() || a.iter().any(|x| b.iter().any(|y| meet(x, y)))
}

// ---- The whole website ----

/// The switch that takes everything off the website at once, and how much one visit may get.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Safety {
    /// True shows nothing at all.
    pub off: bool,
    /// Why it is off, for the team.
    pub reason: String,
    /// Pop-ups and corner cards one visit gets at most, 1 to 5.
    pub max_per_visit: i64,
}

impl Default for Safety {
    fn default() -> Self {
        Self {
            off: false,
            reason: String::new(),
            max_per_visit: 1,
        }
    }
}

pub async fn safety(records: &Records, org: &str) -> ApiResult<Safety> {
    settings(records, org, "website").await
}

async fn keep_safety(records: &Records, org: &str, s: Safety, by: &str) -> ApiResult<Value> {
    let mut problems = Vec::new();
    if s.off && !(3..=300).contains(&s.reason.trim().chars().count()) {
        problems.push(("reason", "Say why, in 3 to 300 characters"));
    }
    if !(1..=5).contains(&s.max_per_visit) {
        problems.push(("maxPerVisit", "Give a number from 1 to 5"));
    }
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    crate::common::keep_settings(records, org, "website", &s, by).await?;
    results::health(records, org).await
}

// ---- Keeping them ----

async fn all(records: &Records, org: &str) -> ApiResult<Vec<Row<WebCampaign>>> {
    store::find(records, org, doc! {}).await
}

fn view(row: &Row<WebCampaign>, others: &[Row<WebCampaign>], now: i64) -> Value {
    let mut v = row.json();
    let (start, end) = row.data.days(now);
    v["state"] = json!(row.data.state(now));
    v["from"] = json!(start.map(instant));
    v["until"] = json!(end.map(instant));
    // A draft says what it would meet once it is started.
    let mut started = row.data.clone();
    if ["draft", "waiting", "paused"].contains(&row.data.state(now)) {
        started.status = "on".into();
    }
    v["meets"] = others
        .iter()
        .filter(|o| o.id != row.id && started.meets(&o.data, now))
        .map(|o| json!({ "id": o.id, "name": o.data.name, "priority": o.data.priority }))
        .collect();
    v
}

/// Creates a campaign as a draft, or changes one; what it was stays as a version.
async fn save(
    records: &Records,
    org: &str,
    id: Option<&str>,
    input: WebCampaign,
    rev: Option<i64>,
    by: &str,
) -> ApiResult<Value> {
    let mut next = input.tidy();
    let problems = next.problems();
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let row = if let Some(id) = id {
        let mut row = store::get::<WebCampaign>(records, org, id).await?;
        store::fresh(&row, rev)?;
        if row.data.status == "waiting" {
            return Err(asks::waits());
        }
        next.status.clone_from(&row.data.status);
        if next != row.data {
            keep_version(records, org, &row, by).await?;
            row.data = next;
            row = store::put(records, &row).await?;
        }
        row
    } else {
        if all(records, org).await?.len() >= MAX_CAMPAIGNS {
            return Err(refuse("Delete old website campaigns first: 200 are kept."));
        }
        next.status = "draft".into();
        store::add(records, org, next, by).await?
    };
    shown(records, org, &row).await
}

async fn shown(records: &Records, org: &str, row: &Row<WebCampaign>) -> ApiResult<Value> {
    Ok(view(row, &all(records, org).await?, now_ms()))
}

async fn keep_version(
    records: &Records,
    org: &str,
    row: &Row<WebCampaign>,
    by: &str,
) -> ApiResult<()> {
    let v = Version {
        campaign: row.id.clone(),
        was: row.data.clone(),
    };
    store::add(records, org, v, by).await?;
    let kept = versions(records, org, &row.id).await?;
    for old in kept.iter().skip(KEEP_VERSIONS) {
        store::remove(records, org, VERSIONS, doc! { "_id": &old.id }).await?;
    }
    Ok(())
}

async fn versions(records: &Records, org: &str, id: &str) -> ApiResult<Vec<Row<Version>>> {
    store::find(records, org, doc! { "data.campaign": id }).await
}

/// Puts a campaign back to what it was; what it is now stays as a version too.
async fn restore(
    records: &Records,
    org: &str,
    id: &str,
    version: &str,
    by: &str,
) -> ApiResult<Value> {
    let v = store::get::<Version>(records, org, version).await?;
    if v.data.campaign != id {
        return Err(refuse("This version belongs to another campaign."));
    }
    save(records, org, Some(id), v.data.was, None, by).await
}

/// Members write drafts; what is or was on the website is for owners and admins.
async fn may_change(records: &Records, org: &str, id: &str, who: &Viewer) -> ApiResult<()> {
    let row = store::get::<WebCampaign>(records, org, id).await?;
    if who.manager || ["draft", "waiting"].contains(&row.data.status.as_str()) {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "Only an owner or admin changes a campaign that is or was on the website. Copy it and ask for approval.",
    ))
}

const OVER: &str = "Its last day is over. Change the dates first.";

/// Sends a draft to the approval queue; nobody changes it until somebody decided.
pub async fn ask(
    records: &Records,
    org: &str,
    id: &str,
    reviewer: &str,
    note: &str,
    by: &str,
) -> ApiResult<Value> {
    let mut row = store::get::<WebCampaign>(records, org, id).await?;
    if row.data.status != "draft" {
        return Err(conflict("Only a draft can be sent for approval."));
    }
    row.data.status = "on".into();
    if row.data.state(now_ms()) == "ended" {
        return Err(refuse(OVER));
    }
    let says: Vec<&str> = row.data.variants.iter().map(|v| v.title.as_str()).collect();
    let request = Ask {
        kind: asks::WEBSITE,
        title: format!("Website campaign: {}", row.data.name),
        reviewer,
        details: format!("{note}\n\nIt says: {}", says.join(" / ")),
        about: vec![("work", id.to_owned())],
    };
    let approval = asks::open(records, org, request, by).await?;
    row.data.status = "waiting".into();
    let row = store::put(records, &row).await?;
    let campaign = shown(records, org, &row).await?;
    Ok(json!({ "campaign": campaign, "approval": approval.json() }))
}

/// What a decided request does: approved puts the campaign on the website, anything else makes it a draft again.
pub async fn decided(
    records: &Records,
    org: &str,
    id: &str,
    decision: &str,
    by: &str,
) -> ApiResult<Value> {
    let yes = decision == "approved";
    let Some(mut row) = store::seek::<WebCampaign>(records, org, id).await? else {
        return if yes {
            Err(asks::gone("This campaign"))
        } else {
            Ok(Value::Null)
        };
    };
    if row.data.status != "waiting" {
        return Ok(Value::Null);
    }
    if yes {
        return act(records, org, id, "start", by).await;
    }
    row.data.status = "draft".into();
    let row = store::put(records, &row).await?;
    shown(records, org, &row).await
}

/// Starts, pauses or stops a campaign. Starting one that waits for approval approves it.
async fn act(records: &Records, org: &str, id: &str, action: &str, by: &str) -> ApiResult<Value> {
    let now = now_ms();
    let mut row = store::get::<WebCampaign>(records, org, id).await?;
    let state = row.data.state(now);
    if state == "waiting" && action != "start" {
        return Err(asks::waits());
    }
    let running = ["live", "scheduled"].contains(&state);
    row.data.status = match action {
        "start" if running => return Err(conflict("It is on already.")),
        "start" => "on",
        "pause" if running => "paused",
        "pause" => return Err(conflict("It is not on.")),
        "stop" if state == "ended" => return Err(conflict("It is over already.")),
        "stop" => "ended",
        _ => return Err(refuse("Start, pause or stop it.")),
    }
    .into();
    if action == "start" && row.data.state(now) == "ended" {
        return Err(refuse(OVER));
    }
    let row = store::put(records, &row).await?;
    if state == "waiting" {
        asks::close(records, org, ("work", id), "approved", "Started", by).await?;
    }
    shown(records, org, &row).await
}

/// Shows one version to everybody from now on, or goes on testing when it is empty.
async fn decide(records: &Records, org: &str, id: &str, variant: &str) -> ApiResult<Value> {
    let mut row = store::get::<WebCampaign>(records, org, id).await?;
    if !variant.is_empty() && !row.data.variants.iter().any(|v| v.id == variant) {
        return Err(refuse("Pick one of its versions."));
    }
    row.data.winner = variant.into();
    let row = store::put(records, &row).await?;
    shown(records, org, &row).await
}

/// A copy to work on, as a draft.
async fn copy(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let row = store::get::<WebCampaign>(records, org, id).await?;
    let name: String = row.data.name.chars().take(110).collect();
    let next = WebCampaign {
        name: format!("{name} (copy)"),
        winner: String::new(),
        ..row.data
    };
    save(records, org, None, next, None, by).await
}

/// Deletes a campaign with its versions, figures and leads.
async fn forget(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let row = store::get::<WebCampaign>(records, org, id).await?;
    if row.data.state(now_ms()) == "live" {
        return Err(conflict("It is on the website now. Stop it first."));
    }
    if row.data.status == "waiting" {
        return Err(asks::waits());
    }
    for coll in [STATS, PEOPLE] {
        store::remove(records, org, coll, doc! { "campaign": id }).await?;
    }
    for coll in [VERSIONS, LEADS] {
        store::remove(records, org, coll, doc! { "data.campaign": id }).await?;
    }
    store::remove(records, org, CAMPAIGNS, doc! { "_id": id }).await?;
    Ok(json!({ "removed": row.data.name }))
}
