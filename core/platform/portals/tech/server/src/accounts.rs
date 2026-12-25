//! Account deletions from the request to the last trace. A request waits the organization's days, so the person can
//! change their mind. The organization lists the places it keeps customers in (Settings); each one is ticked when the
//! person is gone from it, and only then can the request be closed as deleted. What Tech itself knows about the person
//! goes by itself at that moment. `tech.deletion-requests.updated` tells the other portals.

use crate::clock::{now_ms, same_email, text, today};
use crate::deletions::{self, NOTE_MAX, RequestInput, check_note};
use crate::desk::Answer;
use crate::monitors::whole;
use crate::routes::{can_manage, every, field_error, manager, member};
use crate::{holdings, selfservice, settings, store, traces, trail};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::is_date;
use portal_engine::writes::{create, live, save};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const DELETIONS: &str = "deletion-requests";
/// Which places of which request are ticked: one row per tick.
const TICKS: &str = "tech_deletion_ticks";
/// Who the history names when nobody did it by hand.
const SYSTEM: &str = "deletions@tech";
const DUE: &str = "The waiting time is over";

fn clash(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, message)
}

fn ticks(records: &Records) -> Collection<Document> {
    records.db.collection(TICKS)
}

fn thing(id: &str) -> String {
    format!("deletion:{id}")
}

async fn wishes(records: &Records, org: &str) -> ApiResult<settings::Deletions> {
    let kept = settings::merged(store::settings(&records.db, org).await?.as_ref());
    Ok(settings::deletions(&kept))
}

fn shown(r: &RecordView, today: &str) -> Value {
    let mut v = json!(r);
    v["daysRemaining"] = json!(deletions::days_remaining(&r.values, today));
    v
}

/// Every request: waiting first, soonest deletion first; then the closed ones, newest request first.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let today = today();
    let mut all = every(records, org, DELETIONS).await?;
    all.sort_by_cached_key(|r| {
        let word = |k: &str| text(&r.values, k).unwrap_or_default();
        let open = word("status") == "pending";
        let soon = if open {
            word("scheduledDeleteAt")
        } else {
            String::new()
        };
        (!open, soon, std::cmp::Reverse(word("requestedAt")))
    });
    let items: Vec<Value> = all.iter().map(|r| shown(r, &today)).collect();
    let w = wishes(records, org).await?;
    Ok(
        json!({ "items": items, "retentionDays": w.retention_days, "autoComplete": w.auto_complete }),
    )
}

/// The places of a request in the order of the settings, with who ticked each.
async fn places(records: &Records, org: &str, id: &str) -> ApiResult<Vec<Value>> {
    let rows: Vec<Document> = ticks(records)
        .find(doc! { "orgId": org, "request": id })
        .await?
        .try_collect()
        .await?;
    let named = wishes(records, org).await?.places;
    Ok(named
        .iter()
        .map(|name| {
            let tick = rows.iter().find(|d| d.get_str("place") == Ok(name));
            json!({ "name": name, "done": tick.is_some(), "by": tick.and_then(|d| d.get_str("by").ok()),
                "at": tick.map(|d| crate::clock::format(whole(d, "at"))) })
        })
        .collect())
}

fn unticked(places: &[Value]) -> Vec<&str> {
    let open = places.iter().filter(|p| p["done"] == false);
    open.filter_map(|p| p["name"].as_str()).collect()
}

/// One request with everything about it: its places, what Tech knows about the person, and what happened so far.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let r = live(records, org, DELETIONS, id).await?;
    let email = text(&r.values, "email").unwrap_or_default();
    let found: Vec<Value> = traces::count(records, org, &email)
        .await?
        .iter()
        .map(|(what, count)| json!({ "what": what, "count": count }))
        .collect();
    Ok(json!({
        "elsewhere": holdings::of(records, org, &email).await?, "stays": holdings::STAYS,
        "request": shown(&r, &today()), "places": places(records, org, id).await?, "traces": found,
        "history": trail::of(records, org, &thing(id)).await?,
    }))
}

/// The request of this address that still waits.
pub async fn waiting_for(
    records: &Records,
    org: &str,
    email: &str,
) -> ApiResult<Option<RecordView>> {
    Ok(every(records, org, DELETIONS).await?.into_iter().find(|r| {
        text(&r.values, "status").as_deref() == Some("pending")
            && text(&r.values, "email").is_some_and(|e| same_email(&e, email))
    }))
}

pub async fn ask(records: &Records, org: &str, input: &RequestInput, by: &str) -> ApiResult<Value> {
    let values = values_for(records, org, input).await?;
    let email = text(&values, "email").unwrap_or_default();
    if waiting_for(records, org, &email).await?.is_some() {
        return Err(clash("This person already has a deletion request waiting."));
    }
    let made = create(records, org, DELETIONS, values, by).await?;
    began(records, org, &made, by).await?;
    Ok(json!({ "request": made }))
}

/// The first line of a request's history.
pub async fn began(records: &Records, org: &str, made: &RecordView, by: &str) -> ApiResult<()> {
    let on = text(&made.values, "scheduledDeleteAt").unwrap_or_default();
    let what = format!("Asked for. The account goes on {on}");
    trail::note(records, org, &thing(&made.id), &what, by).await
}

/// Says something in the history of a request that is closed already.
pub async fn remark(
    records: &Records,
    org: &str,
    r: &RecordView,
    what: &str,
    by: &str,
) -> ApiResult<()> {
    trail::note(records, org, &thing(&r.id), what, by).await
}

/// The values of a new request, with the organization's waiting time.
pub async fn values_for(
    records: &Records,
    org: &str,
    input: &RequestInput,
) -> ApiResult<Map<String, Value>> {
    let days = wishes(records, org).await?.retention_days;
    deletions::check_request(input, &today(), days).map_err(ApiError::invalid)
}

/// A request that still waits.
async fn waiting(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    let r = live(records, org, DELETIONS, id).await?;
    if text(&r.values, "status").as_deref() == Some("pending") {
        Ok(r)
    } else {
        Err(clash("This request is already closed."))
    }
}

/// The day somebody who asked in an app was shown, while it is still to come: until then they can keep their account,
/// so nobody deletes it earlier. Only those requests are of a phone number.
fn promised(r: &RecordView) -> Option<String> {
    let by_phone = !text(&r.values, "email").is_some_and(|who| who.contains('@'));
    let waits = deletions::days_remaining(&r.values, &today()).unwrap_or(0) > 0;
    text(&r.values, "scheduledDeleteAt").filter(|_| by_phone && waits)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Closing {
    pub note: Option<String>,
    pub purge_log: Option<String>,
}

/// Closes a request as `status`, and says it in its history.
async fn close(
    records: &Records,
    org: &str,
    r: &RecordView,
    status: &str,
    note: Option<String>,
    log: Option<String>,
    by: &str,
) -> ApiResult<Value> {
    let word = match status {
        "completed" => "Deleted",
        "rejected" => "Rejected",
        _ => "Cancelled: the account stays",
    };
    let what = note
        .as_ref()
        .map_or_else(|| word.to_owned(), |n| format!("{word}. {n}"));
    let mut changes = Map::new();
    changes.insert("status".into(), json!(status));
    changes.insert("completedAt".into(), json!(today()));
    changes.insert("decidedBy".into(), json!(by));
    changes.insert("note".into(), json!(note));
    changes.insert("purgeLog".into(), json!(log));
    let saved = save(records, org, DELETIONS, r, changes, by).await?;
    trail::note(records, org, &thing(&r.id), &what, by).await?;
    Ok(json!({ "request": saved }))
}

/// The person is gone: every place is ticked, Tech's own traces go, and the request keeps what was removed.
pub async fn complete(
    records: &Records,
    org: &str,
    id: &str,
    input: &Closing,
    by: &str,
) -> ApiResult<Value> {
    let note = check_note(input.note.as_deref(), false).map_err(ApiError::invalid)?;
    let typed = input.purge_log.as_deref().map(str::trim).unwrap_or("");
    if typed.chars().count() > 8000 {
        return Err(field_error("purgeLog", "Use at most 8000 characters."));
    }
    let r = waiting(records, org, id).await?;
    if let Some(day) = promised(&r) {
        return Err(clash(format!(
            "The customer was told in the app that they can keep their account until {day}."
        )));
    }
    let places = places(records, org, id).await?;
    let open = unticked(&places);
    if !open.is_empty() {
        return Err(clash(format!(
            "Remove the person from every place first. Still open: {}.",
            open.join(", ")
        )));
    }
    let email = text(&r.values, "email").unwrap_or_default();
    let mut log: Vec<String> = Vec::new();
    let left = holdings::left(&holdings::of(records, org, &email).await?);
    for (what, n) in traces::erase(records, org, &email, by).await? {
        if n > 0 {
            log.push(format!("Tech: {n} {what}"));
        }
    }
    for p in &places {
        let word = |k: &str| p[k].as_str().unwrap_or_default().to_owned();
        log.push(format!("{}: ticked by {}", word("name"), word("by")));
    }
    if !typed.is_empty() {
        log.push(typed.to_owned());
    }
    if !left.is_empty() {
        log.push(format!("Records still there: {}", left.join("; ")));
    }
    let log = Some(log.join("\n")).filter(|l| !l.is_empty());
    close(records, org, &r, "completed", note, log, by).await
}

pub async fn reject(
    records: &Records,
    org: &str,
    id: &str,
    note: Option<&str>,
    by: &str,
) -> ApiResult<Value> {
    let note = check_note(note, true).map_err(ApiError::invalid)?;
    let r = waiting(records, org, id).await?;
    close(records, org, &r, "rejected", note, None, by).await
}

/// The person changed their mind: the account stays.
pub async fn cancel(
    records: &Records,
    org: &str,
    id: &str,
    note: Option<&str>,
    by: &str,
) -> ApiResult<Value> {
    let note = check_note(note, false).map_err(ApiError::invalid)?;
    let r = waiting(records, org, id).await?;
    close(records, org, &r, "cancelled", note, None, by).await
}

/// Moves the day the account goes, with the reason.
pub async fn move_day(
    records: &Records,
    org: &str,
    id: &str,
    date: &str,
    reason: &str,
    by: &str,
) -> ApiResult<Value> {
    let (date, reason, today) = (date.trim(), reason.trim(), today());
    if !is_date(date) || *date < *today || *date > *add_days(&today, settings::RETENTION_MAX) {
        return Err(field_error(
            "date",
            "Pick a day from today to a year from now.",
        ));
    }
    if reason.is_empty() || reason.chars().count() > NOTE_MAX {
        return Err(field_error(
            "reason",
            format!("Say why, in at most {NOTE_MAX} characters."),
        ));
    }
    let r = waiting(records, org, id).await?;
    if let Some(day) = promised(&r).filter(|day| date < day.as_str()) {
        return Err(field_error(
            "date",
            format!("The customer was told {day} in the app. Pick that day or a later one."),
        ));
    }
    let mut changes = Map::new();
    changes.insert("scheduledDeleteAt".into(), json!(date));
    save(records, org, DELETIONS, &r, changes, by).await?;
    let what = format!("Moved to {date}. {reason}");
    trail::note(records, org, &thing(id), &what, by).await?;
    detail(records, org, id).await
}

/// Ticks a place (the person is gone from it) or takes the tick back.
pub async fn tick(
    records: &Records,
    org: &str,
    id: &str,
    place: &str,
    done: bool,
    by: &str,
) -> ApiResult<Value> {
    waiting(records, org, id).await?;
    if !wishes(records, org)
        .await?
        .places
        .iter()
        .any(|p| p == place)
    {
        return Err(field_error(
            "place",
            "Choose one of the places in Settings.",
        ));
    }
    let which = doc! { "orgId": org, "request": id, "place": place };
    if done {
        let row = doc! { "$setOnInsert": { "by": by, "at": DateTime::now() } };
        ticks(records).update_one(which, row).upsert(true).await?;
    } else {
        ticks(records).delete_many(which).await?;
    }
    let what = if done {
        format!("Removed from {place}")
    } else {
        format!("Not removed from {place} after all")
    };
    trail::note(records, org, &thing(id), &what, by).await?;
    detail(records, org, id).await
}

/// Requests whose day has come: closed by themselves when the organization wants that and every place is ticked,
/// otherwise said once in their history.
pub async fn sweep(records: &Records) -> Result<(), String> {
    for org in portal_engine::schedule::orgs(records).await? {
        if let Err(e) = due(records, &org).await {
            tracing::warn!(org, error = %e.message, "account deletions did not move along");
        }
    }
    Ok(())
}

async fn due(records: &Records, org: &str) -> ApiResult<()> {
    let auto = wishes(records, org).await?.auto_complete;
    let today = today();
    for r in every(records, org, DELETIONS).await? {
        if deletions::days_remaining(&r.values, &today) != Some(0) {
            continue;
        }
        let ready = unticked(&places(records, org, &r.id).await?).is_empty();
        let email = text(&r.values, "email").unwrap_or_default();
        let left = holdings::left(&holdings::of(records, org, &email).await?);
        // Nobody looks at a request that closes by itself, so it only does when nothing is known to be left.
        if auto && ready && left.is_empty() {
            complete(records, org, &r.id, &Closing::default(), SYSTEM).await?;
            continue;
        }
        // A request that was moved and came due again is said again.
        let day = text(&r.values, "scheduledDeleteAt").unwrap_or_default();
        let since = crate::clock::day_start(&day).unwrap_or_else(now_ms);
        if !trail::said(records, org, &thing(&r.id), DUE, None, since).await? {
            trail::note(records, org, &thing(&r.id), DUE, SYSTEM).await?;
        }
    }
    Ok(())
}

// ---- The routes ----

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech/deletions";
    Router::new()
        .route(t, get(list_them).post(record))
        .route(
            &format!("{t}/page"),
            get(page).post(publish_page).delete(withdraw_page),
        )
        .route(&format!("{t}/{{id}}"), get(one))
        .route(&format!("{t}/{{id}}/complete"), post(finish))
        .route(&format!("{t}/{{id}}/reject"), post(refuse_it))
        .route(&format!("{t}/{{id}}/cancel"), post(call_off))
        .route(&format!("{t}/{{id}}/schedule"), put(reschedule))
        .route(&format!("{t}/{{id}}/places"), post(tick_place))
}

async fn list_them(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    let mut v = list(&s.records, &org).await?;
    v["canManage"] = json!(can_manage(&user, &access));
    Ok(Json(v))
}

/// The link of the page where customers ask themselves.
async fn page(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    member(&s, &h, &org).await?;
    let link = selfservice::PAGE.link(&s.records, &org).await?;
    Ok(Json(json!({ "link": link })))
}

async fn publish_page(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    let made = selfservice::PAGE.publish(&s.records, &org, &by).await?;
    Ok(Json(made))
}

async fn withdraw_page(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<StatusCode> {
    manager(&s, &h, &org).await?;
    selfservice::PAGE.withdraw(&s.records, &org).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn record(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<RequestInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (user, _) = member(&s, &h, &org).await?;
    let made = ask(&s.records, &org, &input, &user.email).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

type One = Path<(String, String)>;

async fn one(State(s): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    let mut v = detail(&s.records, &org, &id).await?;
    v["canManage"] = json!(can_manage(&user, &access));
    Ok(Json(v))
}

async fn finish(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(input): Json<Closing>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    complete(&s.records, &org, &id, &input, &by).await.map(Json)
}

async fn refuse_it(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(input): Json<Closing>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    let note = input.note.as_deref();
    reject(&s.records, &org, &id, note, &by).await.map(Json)
}

async fn call_off(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(input): Json<Closing>,
) -> Answer {
    let (user, _) = member(&s, &h, &org).await?;
    let note = input.note.as_deref();
    cancel(&s.records, &org, &id, note, &user.email)
        .await
        .map(Json)
}

#[derive(Deserialize)]
struct Moved {
    date: String,
    #[serde(default)]
    reason: String,
}

async fn reschedule(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(m): Json<Moved>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    move_day(&s.records, &org, &id, &m.date, &m.reason, &by)
        .await
        .map(Json)
}

#[derive(Deserialize)]
struct Tick {
    place: String,
    done: bool,
}

async fn tick_place(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(t): Json<Tick>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    tick(&s.records, &org, &id, &t.place, t.done, &by)
        .await
        .map(Json)
}
