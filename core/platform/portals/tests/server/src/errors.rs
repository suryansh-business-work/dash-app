//! Errors of the organization's apps, as other portals tell of them, and the bugs they become.
//!
//! Logs tells of every kind of error that came in (`logs.error-reports.created`), of what somebody decided about one
//! (`logs.error-decisions.created`) and of a wish for a bug (`logs.bug-requests.created`, Tech's
//! `tech.bug-requests.created` likewise). One kind of error, known by its fingerprint, is one row of `app_errors` and
//! at most one bug that is not closed, recognised by `testKey` = `error:<fingerprint>`. Events may come twice and in
//! any order: counts only grow, and what an event asks for is done once.

use crate::bugs::{self, MAX_AUTO, SETTLED, cut, set};
use crate::settings;
use crate::util::{Values, change, days_ago, int, is_duplicate, iso, now, number, text};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::future::Future;

pub const ERRORS: &str = "app_errors";
/// How often an error was seen in each environment, and on what kind of device last.
pub const ENVS: &str = "app_error_envs";
const REPORTED: &str = "logs.error-reports.created";
const DECIDED: &str = "logs.error-decisions.created";
const ASKED: [&str; 2] = ["tech.bug-requests.created", "logs.bug-requests.created"];
/// How a bug says it came from an error of an app.
const FOUND: &str = "error";
/// Screens one page of the list holds, and errors named for each.
const SCREENS: i64 = 300;
const NAMED: i64 = 20;

pub fn bindings() -> Vec<String> {
    let mut all: Vec<String> = ASKED.map(str::to_owned).into();
    all.extend([REPORTED.to_owned(), DECIDED.to_owned()]);
    all
}

pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(v) = ev.data["values"].as_object() else {
        return Ok(());
    };
    match ev.kind.as_str() {
        REPORTED => reported(records, ev, v).await,
        DECIDED => decided(records, ev, v).await,
        kind if ASKED.contains(&kind) => {
            let by = Actor::person(&ev.actor);
            let work = requested(records, &ev.org_id, v, &by);
            once(records, &ev.org_id, &format!("asked:{}", ev.id), work).await
        }
        _ => Ok(()),
    }
}

/// Does `work` once for `id`, on one replica; when it fails, the next event tries again.
async fn once<F: Future<Output = ApiResult<()>>>(
    records: &Records,
    org: &str,
    id: &str,
    work: F,
) -> ApiResult<()> {
    let of = format!("once:{org}");
    if !bugs::first_time(records, org, &of, id).await? {
        return Ok(());
    }
    let done = work.await;
    if done.is_err() {
        bugs::forget(records, &of, id).await?;
    }
    done
}

fn key_of(fingerprint: &str) -> String {
    format!("error:{}", cut(fingerprint, 180))
}

/// The project an app's bugs belong to: the one of that name, made when there is none.
async fn project_for(records: &Records, org: &str, app: &str, by: &Actor) -> ApiResult<String> {
    let app = match app.trim() {
        "" => "Apps".to_owned(),
        app => cut(app, 180),
    };
    let all = records.all(org, "projects", &Map::new()).await?;
    let named = |p: &&RecordView| text(&p.values, "name").eq_ignore_ascii_case(&app);
    if let Some(p) = all.iter().find(named) {
        return Ok(p.id.clone());
    }
    let mut v = Map::new();
    set(&mut v, "name", &app);
    let about = "Made for the errors of this app that became bugs.";
    set(&mut v, "description", about);
    Ok(records.create(org, "projects", &v, None, by).await?.id)
}

/// The bugs of these errors that are not closed, whatever project somebody moved them to; the newest wins.
async fn open_bugs(
    records: &Records,
    org: &str,
    keys: &[String],
) -> ApiResult<HashMap<String, RecordView>> {
    let docs: Vec<Document> = records
        .coll("bugs")
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.testKey": { "$in": keys }, "values.status": { "$ne": SETTLED } })
        .sort(doc! { "createdAt": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .iter()
        .map(RecordView::from_doc)
        .map(|b| (text(&b.values, "testKey").to_owned(), b))
        .collect())
}

/// How often the error had been seen when its last bug was closed or deleted; 0 when it never had one.
async fn settled_at(records: &Records, org: &str, key: &str) -> ApiResult<i64> {
    let last = records
        .coll("bugs")
        .find_one(doc! { "orgId": org, "values.testKey": key })
        .sort(doc! { "values.occurrences": -1 })
        .await?;
    Ok(last.map_or(0, |d| int(&RecordView::from_doc(&d).values, "occurrences")))
}

/// What a bug says about its error.
fn bug_values(v: &Values, project: &str, key: &str, severity: &str, about: &str) -> Values {
    let mut said = vec![about.trim().to_owned()];
    for (label, field) in [
        ("Page", "page"),
        ("Component", "component"),
        ("Environment", "environment"),
        ("Asked for by", "reportedBy"),
    ] {
        if !text(v, field).is_empty() {
            said.push(format!("{label}: {}", text(v, field)));
        }
    }
    for field in ["message", "error", "stack"] {
        if !text(v, field).is_empty() {
            said.push(cut(text(v, field), 2000));
        }
    }
    let mut bug = Map::new();
    let title = match text(v, "title").trim() {
        "" => "An error of an app",
        title => title,
    };
    set(&mut bug, "title", &cut(title, 180));
    set(&mut bug, "project", project);
    set(&mut bug, "status", "open");
    set(&mut bug, "severity", severity);
    set(&mut bug, "build", &cut(text(v, "release"), 180));
    set(&mut bug, "description", &cut(said.join("\n").trim(), 4500));
    set(&mut bug, "found", FOUND);
    set(&mut bug, "testKey", key);
    set(&mut bug, "lastSeenAt", &now());
    bug
}

/// A bug somebody asked for; while the error has one that is not closed, it is counted there instead.
async fn requested(records: &Records, org: &str, v: &Values, by: &Actor) -> ApiResult<()> {
    let key = key_of(text(v, "fingerprint"));
    let (count, people) = (int(v, "count"), int(v, "people"));
    if let Some(b) = open_bugs(records, org, std::slice::from_ref(&key))
        .await?
        .remove(&key)
    {
        return seen_again(records, org, &b.id, (count, people), by).await;
    }
    let project = project_for(records, org, text(v, "app"), by).await?;
    let severity = match text(v, "severity") {
        s @ ("low" | "medium" | "high" | "critical") => s,
        _ => "medium",
    };
    let mut bug = bug_values(v, &project, &key, severity, text(v, "description"));
    bug.insert("occurrences".into(), json!(count.max(1)));
    bug.insert("people".into(), json!(people));
    records.create(org, "bugs", &bug, None, by).await?;
    Ok(())
}

/// Counts an error on its bug: to `total` when the sender counts (it never goes back), else one more. A bug that was
/// marked fixed opens again.
async fn seen_again(
    records: &Records,
    org: &str,
    bug: &str,
    (total, people): (i64, i64),
    by: &Actor,
) -> ApiResult<()> {
    let at = now();
    change(records, org, "bugs", bug, by, |v| {
        let had = int(v, "occurrences");
        let seen = if total > 0 {
            total.max(had)
        } else {
            had.max(1) + 1
        };
        if seen == had {
            return;
        }
        v.insert("occurrences".into(), json!(seen));
        v.insert("people".into(), json!(people.max(int(v, "people"))));
        v.insert("lastSeenAt".into(), json!(at));
        if text(v, "status") == "fixed" {
            v.insert("status".into(), json!("open"));
        }
    })
    .await?;
    Ok(())
}

/// An error was seen: it is noted, counted on its bug, and becomes one when it was seen often enough.
async fn reported(records: &Records, ev: &Envelope, v: &Values) -> ApiResult<()> {
    let (org, print) = (ev.org_id.as_str(), text(v, "fingerprint"));
    if !print.is_empty() {
        seen_in(records, ev, v).await?;
    }
    if print.is_empty() || !note(records, org, print, &ev.data["title"], v).await? {
        return Ok(());
    }
    let by = Actor::person(&ev.actor);
    let key = key_of(print);
    let total = int(v, "total").max(1);
    if let Some(b) = open_bugs(records, org, std::slice::from_ref(&key))
        .await?
        .remove(&key)
    {
        return seen_again(records, org, &b.id, (total, int(v, "people")), &by).await;
    }
    let from = i64::from(settings::get(records, org).await?.settings.error_bugs);
    if from == 0 || text(v, "status") == "ignored" {
        return Ok(());
    }
    // A closed bug is settled: it takes as many errors again before there is a new one.
    let settled = settled_at(records, org, &key).await?;
    if total < settled + from || too_many(records, org).await? {
        return Ok(());
    }
    let work = async {
        let project = project_for(records, org, text(v, "app"), &by).await?;
        let severity = if text(v, "level") == "fatal" {
            "high"
        } else {
            "medium"
        };
        let mut about = v.clone();
        about.insert("title".into(), ev.data["title"].clone());
        let mut bug = bug_values(&about, &project, &key, severity, "");
        bug.insert("occurrences".into(), json!(total));
        bug.insert("people".into(), json!(int(v, "people")));
        records.create(org, "bugs", &bug, None, &by).await?;
        Ok(())
    };
    once(records, org, &format!("raise:{key}:{settled}"), work).await
}

/// More than this many different errors in a day are rarely that many bugs: the rest stay in the list.
async fn too_many(records: &Records, org: &str) -> ApiResult<bool> {
    let today = doc! { "orgId": org, "values.found": FOUND, "createdAt": { "$gt": days_ago(1) } };
    let raised = records.coll("bugs").count_documents(today).await?;
    Ok(raised >= MAX_AUTO as u64)
}

pub(crate) fn errors(records: &Records) -> Collection<Document> {
    records.db.collection(ERRORS)
}

pub(crate) fn environments(records: &Records) -> Collection<Document> {
    records.db.collection(ENVS)
}

/// Counts the errors of a report in the environment they came from, once for each event however often it is told.
async fn seen_in(records: &Records, ev: &Envelope, v: &Values) -> ApiResult<()> {
    let (org, print) = (ev.org_id.as_str(), text(v, "fingerprint"));
    let environment = cut(text(v, "environment"), 100);
    let work = async {
        let at =
            DateTime::parse_rfc3339_str(text(v, "lastSeenAt")).unwrap_or_else(|_| DateTime::now());
        let about = doc! { "orgId": org, "fingerprint": print, "environment": &environment,
        "platform": cut(text(v, "platform"), 100), "release": cut(text(v, "release"), 100) };
        let news = doc! { "$set": about, "$inc": { "count": int(v, "count").max(1) }, "$max": { "lastSeenAt": at } };
        let mine = doc! { "_id": format!("{org}|{print}|{environment}") };
        environments(records)
            .update_one(mine, news)
            .upsert(true)
            .await?;
        Ok(())
    };
    once(records, org, &format!("env:{}", ev.id), work).await
}

/// Keeps what is known of the error; false for news older than what is there.
async fn note(
    records: &Records,
    org: &str,
    print: &str,
    title: &Value,
    v: &Values,
) -> ApiResult<bool> {
    let at = |k: &str| DateTime::parse_rfc3339_str(text(v, k)).unwrap_or_else(|_| DateTime::now());
    let total = int(v, "total").max(1);
    let mut about = doc! { "orgId": org, "fingerprint": print, "total": total, "people": int(v, "people"),
    "title": cut(title.as_str().unwrap_or_default(), 300) };
    for k in [
        "app",
        "page",
        "component",
        "environment",
        "release",
        "level",
        "status",
    ] {
        about.insert(k, cut(text(v, k), 300));
    }
    for k in ["errorName", "message", "platform"] {
        about.insert(k, cut(text(v, k), 300));
    }
    about.insert("stack", cut(text(v, "stack"), 4000));
    let news = doc! { "$set": about, "$max": { "lastSeenAt": at("lastSeenAt") }, "$min": { "firstSeenAt": at("firstSeenAt") } };
    let mine = doc! { "_id": format!("{org}|{print}"), "total": { "$lte": total } };
    match errors(records).update_one(mine, news).upsert(true).await {
        Ok(_) => Ok(true),
        Err(e) if is_duplicate(&e) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// What somebody decided in Logs holds for the bug too, once: what people then do with the bug stays.
async fn decided(records: &Records, ev: &Envelope, v: &Values) -> ApiResult<()> {
    let (org, print) = (ev.org_id.as_str(), text(v, "fingerprint"));
    let status = match text(v, "status") {
        "resolved" => "fixed",
        "ignored" => "not-a-bug",
        "open" => "open",
        _ => return Ok(()),
    };
    let row = doc! { "_id": format!("{org}|{print}") };
    let set = doc! { "$set": { "status": text(v, "status") } };
    errors(records).update_one(row, set).await?;
    let key = key_of(print);
    let found = open_bugs(records, org, std::slice::from_ref(&key)).await?;
    let Some(b) = found.get(&key) else {
        return Ok(());
    };
    let work = async {
        let by = Actor::person(&ev.actor);
        change(records, org, "bugs", &b.id, &by, |v| {
            // Work somebody began on an open error goes on.
            if !(status == "open" && text(v, "status") == "in-progress") {
                v.insert("status".into(), json!(status));
            }
        })
        .await?;
        Ok(())
    };
    once(records, org, &format!("decided:{}", ev.id), work).await
}

/// Which screens to list.
#[derive(Debug, Default, Clone)]
pub struct ScreenQuery {
    pub app: String,
    /// Only screens that stopped working, not every screen with an error.
    pub crashed: bool,
    pub days: i64,
}

/// The screens with errors, by app and page, the ones with the most errors first.
pub async fn screens(records: &Records, org: &str, q: &ScreenQuery) -> ApiResult<Value> {
    let mut filter =
        doc! { "orgId": org, "lastSeenAt": { "$gte": days_ago(q.days.clamp(1, 180)) } };
    let apps = errors(records)
        .distinct("app", doc! { "orgId": org })
        .await?;
    if !q.app.is_empty() {
        filter.insert("app", &q.app);
    }
    if q.crashed {
        // The apps name the component only when a part of the screen broke.
        filter.insert("component", doc! { "$ne": "" });
    }
    let one = doc! { "fingerprint": "$fingerprint", "title": "$title", "total": "$total", "people": "$people", "status": "$status",
    "component": "$component", "release": "$release", "environment": "$environment", "lastSeenAt": "$lastSeenAt" };
    let rows: Vec<Document> = errors(records)
        .aggregate([
            doc! { "$match": filter },
            doc! { "$sort": { "total": -1, "_id": 1 } },
            doc! { "$group": { "_id": { "app": "$app", "page": "$page" }, "kinds": { "$sum": 1 }, "total": { "$sum": "$total" },
                "people": { "$max": "$people" }, "firstSeenAt": { "$min": "$firstSeenAt" }, "lastSeenAt": { "$max": "$lastSeenAt" }, "errors": { "$push": one } } },
            doc! { "$set": { "errors": { "$slice": ["$errors", NAMED] } } },
            doc! { "$sort": { "total": -1, "_id": 1 } },
            doc! { "$limit": SCREENS },
        ])
        .await?
        .try_collect()
        .await?;
    let named: Vec<Document> = rows.iter().flat_map(of).collect();
    let keys: Vec<String> = named
        .iter()
        .map(|e| key_of(e.get_str("fingerprint").unwrap_or_default()))
        .collect();
    let bugs = open_bugs(records, org, &keys).await?;
    let items: Vec<Value> = rows.iter().map(|d| screen(d, &bugs)).collect();
    let mut apps: Vec<&str> = apps.iter().filter_map(Bson::as_str).collect();
    apps.sort_unstable();
    Ok(json!({ "items": items, "apps": apps }))
}

fn of(row: &Document) -> Vec<Document> {
    row.get_array("errors")
        .map(|a| a.iter().filter_map(Bson::as_document).cloned().collect())
        .unwrap_or_default()
}

fn when(d: &Document, key: &str) -> Option<String> {
    d.get_datetime(key).ok().map(|t| iso(*t))
}

fn screen(d: &Document, bugs: &HashMap<String, RecordView>) -> Value {
    let id = d.get_document("_id").cloned().unwrap_or_default();
    let errors: Vec<Value> = of(d)
        .iter()
        .map(|e| {
            let s = |k: &str| e.get_str(k).unwrap_or_default();
            json!({
                "fingerprint": s("fingerprint"), "title": s("title"), "status": s("status"), "component": s("component"),
                "release": s("release"), "environment": s("environment"), "total": number(e.get("total")), "people": number(e.get("people")),
                "lastSeenAt": when(e, "lastSeenAt"), "bug": bugs.get(&key_of(s("fingerprint"))).map(bugs::short),
            })
        })
        .collect();
    json!({
        "app": id.get_str("app").unwrap_or_default(), "page": id.get_str("page").unwrap_or_default(),
        "kinds": number(d.get("kinds")), "total": number(d.get("total")), "people": number(d.get("people")),
        "firstSeenAt": when(d, "firstSeenAt"), "lastSeenAt": when(d, "lastSeenAt"), "errors": errors,
    })
}
