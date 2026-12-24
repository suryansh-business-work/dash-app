//! The IT register: devices, licences and applications, who has which of them (`it-holdings`), and what people ask for
//! (access, purchases, changes). Records are kept with the ordinary forms; this file says what those forms may not do
//! (hand a device over, decide a request) and does these steps itself, so every one has a name and a moment.

use crate::clock::{day_start, format, now_ms, number, text, today};
use crate::desk::Answer;
use crate::it_desk;
use crate::routes::{can_manage, clash, every, field_error, manager, member, refuse};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use portal_engine::values::is_email;
use portal_engine::writes::{create, live, save};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const ASSETS: &str = "it-assets";
pub const LICENCES: &str = "it-licences";
pub const APPS: &str = "it-apps";
pub const HOLDINGS: &str = "it-holdings";
pub const ACCESS: &str = "it-access";
pub const PURCHASES: &str = "it-purchases";
pub const CHANGES: &str = "it-changes";
/// What people ask for, each with its own steps.
pub const REQUESTS: [&str; 3] = [ACCESS, PURCHASES, CHANGES];
/// What can be handed to somebody.
const ITEMS: [&str; 3] = [ASSETS, LICENCES, APPS];
/// The values only the steps of a request write.
const OURS: [&str; 8] = [
    "status",
    "requestedBy",
    "decidedBy",
    "decidedAt",
    "decisionNote",
    "doneBy",
    "doneAt",
    "doneNote",
];

pub fn word(r: &RecordView, key: &str) -> String {
    text(&r.values, key).unwrap_or_default()
}

fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech/it";
    Router::new()
        .route(&format!("{t}/desk"), get(desk))
        .route(&format!("{t}/person"), get(person))
        .route(&format!("{t}/people"), get(everybody))
        .route(&format!("{t}/joiners"), post(provide))
        .route(&format!("{t}/leavers"), post(take_all))
        .route(&format!("{t}/give"), post(hand_over))
        .route(&format!("{t}/holdings/{{id}}/end"), post(take_back))
        .route(&format!("{t}/items/{{module}}/{{id}}"), get(item))
        .route(&format!("{t}/requests/{{module}}/{{id}}"), post(step))
}

// ---- What the ordinary forms may not do ----

fn keep(draft: &mut Draft, keys: &[&str]) {
    for key in keys {
        let was = draft.current.as_ref().and_then(|c| c.values.get(*key));
        let was = was.cloned().unwrap_or(Value::Null);
        draft.values.insert((*key).into(), was);
    }
}

fn not_below(draft: &Draft, key: &str, least: f64) -> ApiResult<()> {
    match number(&draft.values, key) {
        Some(n) if n < least => Err(field_error(key, format!("Use {least} or more."))),
        _ => Ok(()),
    }
}

fn whole(draft: &Draft, key: &str) -> ApiResult<()> {
    match number(&draft.values, key) {
        Some(n) if n < 1.0 || n.fract() != 0.0 => {
            Err(field_error(key, "Use a whole number from 1."))
        }
        _ => Ok(()),
    }
}

/// A device goes to somebody with a button, never by typing a name into it.
fn asset(draft: &mut Draft) -> ApiResult<()> {
    keep(draft, &["holder"]);
    let held = !draft.text("holder").is_empty();
    let status = draft.text("status");
    if held && !matches!(status, "assigned" | "repair" | "lost") {
        return Err(field_error(
            "status",
            "Somebody has this device. Take it back first.",
        ));
    }
    if !held && status == "assigned" {
        return Err(field_error(
            "status",
            "Save the device first, then give it to somebody.",
        ));
    }
    not_below(draft, "cost", 0.0)
}

fn licence(draft: &mut Draft) -> ApiResult<()> {
    if draft.current.is_some() {
        keep(draft, &["used"]);
    } else {
        draft.values.insert("used".into(), json!(0));
    }
    whole(draft, "seats")?;
    let used = number(&draft.values, "used").unwrap_or_default();
    if number(&draft.values, "seats").is_some_and(|seats| seats < used) {
        return Err(field_error(
            "seats",
            format!("{used} people have a seat. Take some back first."),
        ));
    }
    not_below(draft, "cost", 0.0)
}

/// What a request for access is called: its kind, the application and the person.
async fn name_of(records: &Records, draft: &Draft) -> ApiResult<String> {
    let app = draft.text("application");
    let app = records.get(&draft.org, APPS, app).await?;
    let app = app.map(|a| word(&a, "name")).unwrap_or_default();
    let who = draft.text("person");
    Ok(match draft.text("kind") {
        "role" => format!("Another role in {app} for {who}"),
        "password" => format!("A new password of {app} for {who}"),
        "remove" => format!("No more access to {app} for {who}"),
        _ => format!("Access to {app} for {who}"),
    })
}

async fn request(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    if draft.current.is_some() {
        if draft.was("status") != "requested" {
            return Err(refuse(
                "This was decided already. Make a new request to change it.",
            ));
        }
        keep(draft, &OURS);
    } else {
        // A standard change is one everybody agreed to before.
        let agreed = draft.module == CHANGES && draft.text("kind") == "standard";
        let status = if agreed { "approved" } else { "requested" };
        for key in OURS {
            draft.values.insert(key.into(), Value::Null);
        }
        let asked = Some(draft.actor.to_lowercase()).filter(|a| is_email(a));
        draft.values.insert("status".into(), json!(status));
        draft.values.insert("requestedBy".into(), json!(asked));
    }
    if draft.module == ACCESS {
        let title = name_of(records, draft).await?;
        draft.values.insert("title".into(), json!(title));
        let until = draft.text("until");
        if draft.current.is_none() && !until.is_empty() && until < today().as_str() {
            return Err(field_error("until", "Choose a day that is still to come."));
        }
    }
    whole(draft, "quantity")?;
    not_below(draft, "estimate", 0.0)
}

pub async fn before_write(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    let module = draft.module.clone();
    let item = ITEMS.contains(&module.as_str());
    let asked = REQUESTS.contains(&module.as_str());
    match draft.kind {
        WriteKind::Create | WriteKind::Update => match module.as_str() {
            ASSETS => asset(draft),
            LICENCES => licence(draft),
            "it-cloud" => not_below(draft, "monthlyCost", 0.0),
            _ if asked => request(records, draft).await,
            _ => Ok(()),
        },
        WriteKind::Delete => {
            let Some(current) = &draft.current else {
                return Ok(());
            };
            if item && !open_of(records, &draft.org, &current.id).await?.is_empty() {
                return Err(refuse("Somebody still has this. Take it back first."));
            }
            let status = draft.was("status");
            if asked && !matches!(status, "requested" | "rejected" | "withdrawn") {
                return Err(refuse("What was agreed stays, so people can look it up."));
            }
            Ok(())
        }
        WriteKind::Restore => Ok(()),
    }
}

// ---- Who has what ----

pub fn open(h: &RecordView) -> bool {
    text(&h.values, "endedAt").is_none()
}

/// The handovers of an item that are not over.
async fn open_of(records: &Records, org: &str, item: &str) -> ApiResult<Vec<RecordView>> {
    let mut all = handovers(records, org, "item", item).await?;
    all.retain(open);
    Ok(all)
}

pub async fn handovers(
    records: &Records,
    org: &str,
    key: &str,
    is: &str,
) -> ApiResult<Vec<RecordView>> {
    let which = object(json!({ key: is }));
    let mut all = records.all(org, HOLDINGS, &which).await?;
    all.sort_by_key(|h| std::cmp::Reverse(word(h, "since")));
    Ok(all)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct Give {
    pub module: String,
    pub item: String,
    pub person: String,
    pub role: String,
    pub note: String,
    pub ends_on: String,
}

fn person_of(typed: &str) -> ApiResult<String> {
    let who = typed.trim().to_lowercase();
    if is_email(&who) {
        Ok(who)
    } else {
        Err(field_error("person", "Choose who gets it."))
    }
}

fn some(text: &str) -> Option<&str> {
    Some(text.trim()).filter(|t| !t.is_empty())
}

/// Gives a device, a seat or access to somebody. A device has one holder and a licence no more than its seats.
pub async fn give(records: &Records, org: &str, g: &Give, by: &str) -> ApiResult<RecordView> {
    if !ITEMS.contains(&g.module.as_str()) {
        return Err(ApiError::not_found("There is nothing like that to give."));
    }
    let who = person_of(&g.person)?;
    let ends = some(&g.ends_on);
    if ends.is_some_and(|d| day_start(d).is_none() || d < today().as_str()) {
        return Err(field_error("endsOn", "Choose a day that is still to come."));
    }
    let item = live(records, org, &g.module, &g.item).await?;
    let held = open_of(records, org, &item.id).await?;
    if held.iter().any(|h| word(h, "person") == who) {
        return Err(clash("This person has it already."));
    }
    let (kind, title) = match g.module.as_str() {
        ASSETS => {
            if word(&item, "status") != "in-stock" {
                return Err(clash("Only a device that is in stock can be given."));
            }
            let title = format!("{} ({})", word(&item, "name"), word(&item, "tag"));
            ("device", title)
        }
        LICENCES => {
            let seats = number(&item.values, "seats");
            if word(&item, "status") != "active" {
                return Err(clash("This licence is cancelled."));
            }
            if seats.is_some_and(|n| held.len() as f64 >= n) {
                return Err(clash("Every seat is taken."));
            }
            ("seat", word(&item, "name"))
        }
        _ => ("access", word(&item, "name")),
    };
    // The item is saved first, at the version just read: of two people who give it at once, one is told to look again.
    let set = match kind {
        "device" => json!({ "status": "assigned", "holder": who }),
        "seat" => json!({ "used": held.len() + 1 }),
        _ => json!({}),
    };
    if kind != "access" {
        save(records, org, &g.module, &item, object(set), by).await?;
    }
    let values = json!({
        "title": title, "kind": kind, "item": item.id, "person": who, "role": some(&g.role), "since": format(now_ms()),
        "endsOn": ends, "note": some(&g.note), "givenBy": Some(by).filter(|b| is_email(b)),
    });
    create(records, org, HOLDINGS, object(values), by).await
}

/// Takes something back. `status`: where a device goes now (`in-stock` when nothing is said).
pub async fn end(
    records: &Records,
    org: &str,
    h: &RecordView,
    (status, note): (&str, &str),
    by: &str,
) -> ApiResult<RecordView> {
    if !open(h) {
        return Err(clash("This was given back already."));
    }
    let status = some(status).unwrap_or("in-stock");
    if !matches!(status, "in-stock" | "repair" | "retired" | "lost") {
        return Err(field_error("status", "Choose one of the listed states."));
    }
    let over = json!({ "endedAt": format(now_ms()), "endedBy": Some(by).filter(|b| is_email(b)), "endNote": some(note) });
    let done = save(records, org, HOLDINGS, h, object(over), by).await?;
    let (module, set) = match word(h, "kind").as_str() {
        "device" => (ASSETS, json!({ "status": status, "holder": null })),
        "seat" => {
            let left = open_of(records, org, &word(h, "item")).await?.len();
            (LICENCES, json!({ "used": left }))
        }
        _ => return Ok(done),
    };
    if let Some(item) = records.get(org, module, &word(h, "item")).await? {
        save(records, org, module, &item, object(set), by).await?;
    }
    Ok(done)
}

async fn hand_over(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(g): Json<Give>,
) -> Answer {
    // Access to an application is decided on; a device or a seat is only handed out.
    let user = if g.module == APPS {
        manager(&s, &h, &org).await?
    } else {
        member(&s, &h, &org).await?.0
    };
    let given = give(&s.records, &org, &g, &user.email).await?;
    Ok(Json(json!({ "holding": given })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Back {
    #[serde(default)]
    status: String,
    #[serde(default)]
    note: String,
}

async fn take_back(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(back): Json<Back>,
) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    let held = live(&s.records, &org, HOLDINGS, &id).await?;
    if word(&held, "kind") == "access" && !can_manage(&user, &access) {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins take access away.",
        ));
    }
    let how = (back.status.as_str(), back.note.as_str());
    let over = end(&s.records, &org, &held, how, &user.email).await?;
    Ok(Json(json!({ "holding": over })))
}

/// One device, licence or application with everybody who has or had it, the newest first.
async fn item(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    if !ITEMS.contains(&module.as_str()) {
        return Err(ApiError::not_found("There is no such list."));
    }
    let record = live(&s.records, &org, &module, &id).await?;
    let holdings = handovers(&s.records, &org, "item", &id).await?;
    Ok(Json(
        json!({ "record": record, "holdings": holdings, "canManage": can_manage(&user, &access) }),
    ))
}

// ---- Requests ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    Manager,
    Asker,
    Anyone,
}

/// Who may move a request of `module` from one state to the next; None when there is no such step.
fn may(module: &str, from: &str, to: &str) -> Option<Who> {
    match (module, from, to) {
        (_, "requested", "approved" | "rejected") | (ACCESS, "approved", "done") => {
            Some(Who::Manager)
        }
        (_, "requested" | "approved", "withdrawn") => Some(Who::Asker),
        (PURCHASES, "approved", "ordered") => Some(Who::Manager),
        (PURCHASES, "ordered", "received")
        | (CHANGES, "approved", "done" | "failed" | "rolled-back") => Some(Who::Anyone),
        _ => None,
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    to: String,
    #[serde(default)]
    note: String,
    version: Option<i64>,
}

/// What a finished request for access does to who has what.
async fn fulfil(records: &Records, org: &str, r: &RecordView, by: &str) -> ApiResult<()> {
    let (who, app, kind) = (word(r, "person"), word(r, "application"), word(r, "kind"));
    if kind == "password" {
        return Ok(());
    }
    for h in open_of(records, org, &app).await? {
        if word(&h, "person") == who.to_lowercase() {
            end(records, org, &h, ("", &word(r, "title")), by).await?;
        }
    }
    if kind == "remove" {
        return Ok(());
    }
    let g = Give {
        module: APPS.into(),
        item: app,
        person: who,
        role: word(r, "role"),
        note: word(r, "reason"),
        // A day that passed while the request waited ends it on the next round, not here.
        ends_on: Some(word(r, "until"))
            .filter(|d| d.is_empty() || *d >= today())
            .unwrap_or_else(today),
    };
    give(records, org, &g, by).await?;
    Ok(())
}

async fn step(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
    Json(step): Json<Step>,
) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    if !REQUESTS.contains(&module.as_str()) {
        return Err(ApiError::not_found("There are no such requests."));
    }
    let mut r = live(&s.records, &org, &module, &id).await?;
    let asker = word(&r, "requestedBy");
    let Some(who) = may(&module, &word(&r, "status"), &step.to) else {
        return Err(clash("This step is not open now. Reload the page."));
    };
    let mine = asker.eq_ignore_ascii_case(&user.email);
    let boss = can_manage(&user, &access);
    let allowed = match who {
        Who::Manager => boss,
        Who::Asker => boss || mine,
        Who::Anyone => true,
    };
    if !allowed {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins can do this.",
        ));
    }
    if step.to == "approved" {
        let what = "approve your own request";
        tenancy::not_your_own(&s.records.db, &org, &user.email, &asker, what).await?;
    }
    let note = some(&step.note);
    if note.is_none() && matches!(step.to.as_str(), "rejected" | "failed" | "rolled-back") {
        return Err(field_error("note", "Say why, so the others understand."));
    }
    r.version = step.version.unwrap_or(r.version);
    let now = format(now_ms());
    let decides = matches!(step.to.as_str(), "approved" | "rejected" | "withdrawn");
    let set = if decides {
        json!({ "status": step.to, "decidedBy": user.email, "decidedAt": now, "decisionNote": note })
    } else {
        json!({ "status": step.to, "doneBy": user.email, "doneAt": now, "doneNote": note })
    };
    let saved = save(&s.records, &org, &module, &r, object(set), &user.email).await?;
    if module == ACCESS && step.to == "done" {
        fulfil(&s.records, &org, &saved, &user.email).await?;
    }
    if !mine {
        it_desk::tell_asker(&s.records, &org, &module, &saved, &user.email).await?;
    }
    Ok(Json(json!({ "request": saved })))
}

// ---- The desk ----

async fn desk(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    let mut v = it_desk::desk(&s.records, &org, user.admin).await?;
    v["canManage"] = json!(can_manage(&user, &access));
    Ok(Json(v))
}

#[derive(Debug, Deserialize)]
struct Email {
    email: String,
}

async fn person(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Email>,
) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    let mut v = it_desk::person(&s.records, &org, &person_of(&q.email)?).await?;
    v["canManage"] = json!(can_manage(&user, &access));
    Ok(Json(v))
}

/// The people to choose from: HR's, the members of Tech and whoever holds something.
async fn everybody(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    member(&s, &h, &org).await?;
    let items = it_desk::known(&s.records, &org).await?;
    Ok(Json(json!({ "items": items })))
}

/// Approved requests for every application a new person still misses, in one step.
async fn provide(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(q): Json<Email>,
) -> Answer {
    let user = manager(&s, &h, &org).await?;
    let who = person_of(&q.email)?;
    let missing = it_desk::missing(&s.records, &org, &who).await?;
    let now = format(now_ms());
    for app in &missing {
        let values = json!({
            "title": format!("Access to {} for {who}", word(app, "name")), "kind": "access", "application": app.id, "person": who,
            "reason": "Every new person gets it.", "status": "approved", "requestedBy": user.email,
            "decidedBy": user.email, "decidedAt": now,
        });
        create(&s.records, &org, ACCESS, object(values), &user.email).await?;
    }
    Ok(Json(json!({ "asked": missing.len() })))
}

/// Ends every seat and access of somebody who leaves. Devices stay on the list until they are really back.
async fn take_all(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(q): Json<Email>,
) -> Answer {
    let user = manager(&s, &h, &org).await?;
    let who = person_of(&q.email)?;
    let mut ended = 0;
    for held in handovers(&s.records, &org, "person", &who).await? {
        if open(&held) && word(&held, "kind") != "device" {
            let how = ("", "Leaves the organization");
            end(&s.records, &org, &held, how, &user.email).await?;
            ended += 1;
        }
    }
    let waits = object(json!({ "person": who }));
    for r in s.records.all(&org, ACCESS, &waits).await? {
        let status = word(&r, "status");
        if matches!(status.as_str(), "requested" | "approved") && word(&r, "kind") != "remove" {
            let set = json!({ "status": "withdrawn", "decidedBy": user.email, "decidedAt": format(now_ms()), "decisionNote": "Leaves the organization" });
            save(&s.records, &org, ACCESS, &r, object(set), &user.email).await?;
        }
    }
    Ok(Json(json!({ "ended": ended })))
}

/// Access that was given until a day ends after it; the owner of the application hears that it is over.
pub async fn end_what_is_over(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let today = today();
    let mut over = Vec::new();
    for h in every(records, org, HOLDINGS).await? {
        let ends = text(&h.values, "endsOn");
        if open(&h) && ends.is_some_and(|d| d < today) {
            let how = ("", "Its last day is over");
            over.push(end(records, org, &h, how, it_desk::SYSTEM).await?);
        }
    }
    Ok(over)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_moves_only_along_its_steps() {
        assert_eq!(may(ACCESS, "requested", "approved"), Some(Who::Manager));
        assert_eq!(may(ACCESS, "approved", "done"), Some(Who::Manager));
        assert_eq!(may(CHANGES, "approved", "failed"), Some(Who::Anyone));
        assert_eq!(may(PURCHASES, "ordered", "received"), Some(Who::Anyone));
        assert_eq!(may(PURCHASES, "approved", "withdrawn"), Some(Who::Asker));
        for (module, from, to) in [
            (ACCESS, "requested", "done"),
            (PURCHASES, "approved", "done"),
            (CHANGES, "done", "failed"),
            (ACCESS, "rejected", "approved"),
        ] {
            assert_eq!(may(module, from, to), None, "{module}: {from} to {to}");
        }
    }
}
