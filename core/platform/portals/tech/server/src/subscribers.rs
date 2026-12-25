//! People who get an email when an incident on the status page starts, changes or ends, and about planned work. Everyone asks for it
//! themselves on that page and confirms their address by the link sent to it; the same link, which is in every email,
//! stops them. The page answers every address the same way, so nobody learns who gets these emails.

use crate::clock::{DAY_MS, MINUTE_MS, flag, format, now_ms, parse, text};
use crate::incidents::{self, INCIDENTS, MAINTENANCE};
use crate::mails::{self, Letter};
use crate::monitors::{kept_for, whole};
use crate::routes::{every, field_error, manager};
use crate::{settings, status, store};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::clock::Clock;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::{NewLink, PageCtx, PublicPage};
use portal_engine::ratelimit::Limit;
use portal_engine::records::{RecordView, Records};
use portal_engine::seal::token;
use portal_engine::values::is_email;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const PEOPLE: &str = "tech_subscribers";
/// Where each incident stood when people were last told.
const TOLD: &str = "tech_told";
const KIND: &str = "status-mail";
/// People one organization's page writes to.
const MOST: u64 = 5000;
/// Questions to confirm an address, per organization and day.
const ASKS_A_DAY: u64 = 300;

fn people(records: &Records) -> Collection<Document> {
    records.db.collection(PEOPLE)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let one = IndexOptions::builder().unique(true).build();
    let one = IndexModel::builder()
        .keys(doc! { "orgId": 1, "email": 1 })
        .options(one)
        .build();
    // Whoever does not confirm in a week is forgotten; a confirmed row has no `waitsSince`.
    db.collection::<Document>(PEOPLE)
        .create_indexes([one, kept_for(doc! { "waitsSince": 1 }, 7)])
        .await?;
    db.collection::<Document>(TOLD)
        .create_index(kept_for(doc! { "at": 1 }, 400))
        .await?;
    Ok(())
}

/// Whether the page takes new addresses: it is online and its settings say so.
pub async fn open(records: &Records, org: &str) -> ApiResult<bool> {
    let kept = settings::merged(store::settings(&records.db, org).await?.as_ref());
    Ok(kept["status-page"]["acceptSubscribers"] == true)
}

/// Somebody typed an address on the status page.
pub async fn ask(records: &Records, org: &str, body: &Value) -> ApiResult<Value> {
    if !open(records, org).await? {
        return Err(ApiError::forbidden("This page sends no emails."));
    }
    let said = |key: &str| body[key].as_str().unwrap_or_default().trim().to_lowercase();
    let answer = Ok(json!({ "sent": true }));
    if !said("website").is_empty() {
        return answer;
    }
    let email = said("email");
    if !is_email(&email) {
        return Err(field_error(
            "email",
            "Enter an email address like name@example.com.",
        ));
    }
    let day = DateTime::from_millis(now_ms() - DAY_MS);
    let today = doc! { "orgId": org, "askedAt": { "$gte": day } };
    let all = people(records)
        .count_documents(doc! { "orgId": org })
        .await?;
    if all >= MOST || people(records).count_documents(today).await? >= ASKS_A_DAY {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Many people asked for these emails today. Try again tomorrow.",
        ));
    }
    let known = people(records)
        .find_one(doc! { "orgId": org, "email": &email })
        .await?;
    // An address that was just written to, or that gets the emails already, hears nothing more.
    if known.as_ref().is_some_and(|d| {
        d.contains_key("confirmedAt") || now_ms() - whole(d, "askedAt") < 10 * MINUTE_MS
    }) {
        return answer;
    }
    let now = DateTime::now();
    let url = match &known {
        Some(d) => {
            let again = doc! { "$set": { "askedAt": now } };
            let id = d.get_str("_id").unwrap_or_default();
            people(records)
                .update_one(doc! { "_id": id, "orgId": org }, again)
                .await?;
            d.get_str("url").unwrap_or_default().to_owned()
        }
        None => {
            let id = token(16);
            let link = NewLink::new(KIND, &id, status::VISITOR);
            let link = records.links().create(org, link).await?;
            let url = link.url.unwrap_or_default();
            let row = doc! { "_id": id, "orgId": org, "email": &email, "link": link.id, "url": &url, "askedAt": now, "waitsSince": now };
            people(records).insert_one(row).await?;
            url
        }
    };
    let letter = Letter {
        kind: "status-confirm",
        about: "status-page".into(),
        subject: "Confirm that you want our status emails".into(),
        lines: vec![
            "Somebody asked for an email to this address when one of our services has a problem or planned work."
                .into(),
            "Confirm it on the next page. If it was not you, do nothing: you will hear no more."
                .into(),
        ],
        button: Some(("Confirm my address", url)),
        ..Letter::default()
    };
    letter
        .send(records, org, &[(email, None)], status::VISITOR)
        .await?;
    answer
}

/// The page behind the link in the emails: confirms the address, or stops the emails.
pub fn page() -> PublicPage {
    PublicPage::new(KIND, |ctx: PageCtx| async move {
        let id = &ctx.link.subject;
        seen(&ctx.records, &ctx.org, id).await
    })
    .on_submit(|ctx, body| async move {
        let id = ctx.link.subject.clone();
        choose(&ctx.records, &ctx.org, &id, &body).await
    })
    .limit(Limit::per_minute(20, 600))
}

async fn seen(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let row = people(records)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?;
    let state = match &row {
        None => "gone",
        Some(d) if d.contains_key("confirmedAt") => "confirmed",
        Some(_) => "waiting",
    };
    let email = row.as_ref().and_then(|d| d.get_str("email").ok());
    Ok(json!({ "state": state, "email": email }))
}

async fn choose(records: &Records, org: &str, id: &str, body: &Value) -> ApiResult<Value> {
    if body["get"] == true {
        let yes =
            doc! { "$set": { "confirmedAt": DateTime::now() }, "$unset": { "waitsSince": "" } };
        people(records)
            .update_one(doc! { "_id": id, "orgId": org }, yes)
            .await?;
    } else {
        people(records)
            .delete_one(doc! { "_id": id, "orgId": org })
            .await?;
    }
    seen(records, org, id).await
}

// ---- Telling them ----

/// Every minute: what happened to the incidents and the planned work on the status pages since people were last told.
pub async fn sweep(records: &Records) -> Result<(), String> {
    let confirmed = doc! { "confirmedAt": { "$exists": true } };
    let told = async {
        let with = people(records).distinct("orgId", confirmed).await?;
        let with: BTreeSet<&str> = with.iter().filter_map(|b| b.as_str()).collect();
        for org in portal_engine::schedule::orgs(records)
            .await
            .map_err(|e| ApiError::internal(&e))?
        {
            if !with.contains(org.as_str()) {
                continue;
            }
            if let Err(e) = tell(records, &org).await {
                tracing::warn!(org, error = %e.message, "status emails were not sent");
            }
        }
        Ok::<(), ApiError>(())
    };
    told.await.map_err(|e| e.message)
}

/// Where an incident stands: its status and the moment of its last update.
fn stands(i: &RecordView, newest: Option<&Value>) -> (String, i64) {
    let status = text(&i.values, "status").unwrap_or_default();
    let at = newest.and_then(|u| u["at"].as_str()).and_then(parse);
    (status, at.unwrap_or_default())
}

/// Whether this is news, which it is once. An incident that is over already when it is first seen is not.
async fn is_news(
    records: &Records,
    org: &str,
    id: &str,
    status: &str,
    at: i64,
    over: bool,
) -> ApiResult<bool> {
    let told: Collection<Document> = records.db.collection(TOLD);
    let key = format!("{org}:{id}");
    let now = doc! { "orgId": org, "status": status, "update": at, "at": DateTime::now() };
    let Some(d) = told.find_one(doc! { "_id": &key }).await? else {
        let mut row = now;
        row.insert("_id", key);
        return Ok(told.insert_one(row).await.is_ok() && !over);
    };
    let before = (d.get_str("status").unwrap_or_default(), whole(&d, "update"));
    if before.0 == status && before.1 >= at {
        return Ok(false);
    }
    let was = doc! { "_id": key, "status": before.0, "update": before.1 };
    let moved = told.update_one(was, doc! { "$set": now }).await?;
    Ok(moved.modified_count > 0)
}

/// Whether nobody was told of `what` before; from now on somebody was.
pub async fn first_time(records: &Records, org: &str, what: &str) -> ApiResult<bool> {
    let told: Collection<Document> = records.db.collection(TOLD);
    let key = format!("{org}:{what}");
    if told.find_one(doc! { "_id": &key }).await?.is_some() {
        return Ok(false);
    }
    let row = doc! { "_id": key, "orgId": org, "at": DateTime::now() };
    Ok(told.insert_one(row).await.is_ok())
}

/// Everybody who confirmed, each with the address that stops their emails.
async fn confirmed(records: &Records, org: &str) -> ApiResult<Vec<(String, Option<String>)>> {
    let to: Vec<Document> = people(records)
        .find(doc! { "orgId": org, "confirmedAt": { "$exists": true } })
        .await?
        .try_collect()
        .await?;
    let word = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_owned();
    Ok(to
        .iter()
        .map(|d| (word(d, "email"), Some(word(d, "url"))))
        .collect())
}

/// Planned work on the page: when it is planned, moved, started, over or called off.
async fn tell_of_work(records: &Records, org: &str, page: Option<&str>) -> ApiResult<()> {
    let mut all = every(records, org, MAINTENANCE).await?;
    let lately = now_ms() - DAY_MS;
    let at = |w: &RecordView, key: &str| text(&w.values, key).unwrap_or_default();
    all.retain(|w| {
        flag(&w.values, "public") && parse(&at(w, "endsAt")).is_some_and(|ends| ends > lately)
    });
    let clock = Clock::of(records, org).await?;
    let times = all
        .iter()
        .flat_map(|w| [at(w, "startsAt"), at(w, "endsAt")])
        .collect::<Vec<_>>();
    let times = clock.read(times.iter().map(String::as_str)).await?;
    for w in &all {
        let status = incidents::maintenance_status(w, now_ms());
        let (from, to) = (at(w, "startsAt"), at(w, "endsAt"));
        let over = ["completed", "cancelled"].contains(&status.as_str());
        let stands = format!("{status} {from} {to}");
        if !is_news(records, org, &w.id, &stands, 0, over).await? {
            continue;
        }
        let title = at(w, "title");
        let when = format!("From {} to {}.", times.label(&from), times.label(&to));
        let (subject, line) = match status.as_str() {
            "in-progress" => (format!("Planned work has begun: {title}"), when),
            "completed" => (
                format!("Planned work is done: {title}"),
                "Everything is open again.".to_owned(),
            ),
            "cancelled" => (
                format!("Planned work is called off: {title}"),
                "It does not take place.".to_owned(),
            ),
            _ => (format!("Planned work: {title}"), when),
        };
        let services = crate::clock::list(&w.values, "services").join(", ");
        let mut lines = vec![line];
        if !services.is_empty() && !over {
            lines.push(format!("Services: {services}."));
        }
        let letter = Letter {
            kind: "status-maintenance",
            about: format!("maintenance:{}", w.id),
            subject,
            lines,
            text: if over {
                String::new()
            } else {
                at(w, "details")
            },
            button: page.map(|u| ("Open the status page", u.to_owned())),
        };
        let to = confirmed(records, org).await?;
        letter
            .send(records, org, &to, crate::monitors::SYSTEM)
            .await?;
    }
    Ok(())
}

async fn tell(records: &Records, org: &str) -> ApiResult<()> {
    let Some(link) = status::PAGE.link(records, org).await? else {
        return Ok(());
    };
    tell_of_work(records, org, link["url"].as_str()).await?;
    let mut open = every(records, org, INCIDENTS).await?;
    let lately = now_ms() - DAY_MS;
    open.retain(|i| {
        let over = text(&i.values, "resolvedAt").as_deref().and_then(parse);
        let done = text(&i.values, "status").as_deref() == Some("resolved");
        flag(&i.values, "public") && (!done || over.is_some_and(|t| t > lately))
    });
    let ids: Vec<String> = open.iter().map(|i| i.id.clone()).collect();
    let lines = incidents::timelines(records, org, &ids).await?;
    for i in &open {
        let newest = lines.get(&i.id).and_then(|l| l.first());
        let (status, at) = stands(i, newest);
        if !is_news(records, org, &i.id, &status, at, status == "resolved").await? {
            continue;
        }
        let word = |key: &str| text(&i.values, key).unwrap_or_default();
        let title = word("title");
        let subject = if status == "resolved" {
            format!("Solved: {title}")
        } else {
            title.clone()
        };
        let said = newest.and_then(|u| u["message"].as_str());
        let letter = Letter {
            kind: "status-incident",
            about: format!("incident:{}", i.id),
            subject,
            lines: vec![format!("{title}. Status: {status}.")],
            text: said.map_or_else(|| word("impact"), str::to_owned),
            button: link["url"]
                .as_str()
                .map(|u| ("Open the status page", u.to_owned())),
        };
        let to = confirmed(records, org).await?;
        letter
            .send(records, org, &to, crate::monitors::SYSTEM)
            .await?;
    }
    Ok(())
}

// ---- What the team sees ----

pub async fn count(records: &Records, org: &str) -> ApiResult<u64> {
    let confirmed = doc! { "orgId": org, "confirmedAt": { "$exists": true } };
    Ok(people(records).count_documents(confirmed).await?)
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let rows: Vec<Document> = people(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "askedAt": -1 })
        .limit(1000)
        .await?
        .try_collect()
        .await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|d| {
            let word = |k: &str| d.get_str(k).unwrap_or_default();
            json!({ "id": word("_id"), "email": word("email"), "confirmed": d.contains_key("confirmedAt"), "askedAt": format(whole(d, "askedAt")) })
        })
        .collect();
    Ok(json!({ "items": items, "confirmed": count(records, org).await? }))
}

pub async fn remove(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    let gone = people(records)
        .find_one_and_delete(doc! { "_id": id, "orgId": org })
        .await?
        .ok_or_else(|| ApiError::not_found("This address is gone already."))?;
    let link = gone.get_str("link").unwrap_or_default();
    records.links().revoke(org, link).await?;
    Ok(())
}

/// Takes one person out, for an account deletion; answers whether they were there.
pub async fn drop_person(records: &Records, org: &str, email: &str, erase: bool) -> ApiResult<u64> {
    let which = doc! { "orgId": org, "email": email.trim().to_lowercase() };
    let n = people(records).count_documents(which.clone()).await?;
    if erase {
        people(records).delete_many(which).await?;
    }
    Ok(n)
}

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech/status";
    Router::new()
        .route(&format!("{t}/subscribers"), get(list_them))
        .route(&format!("{t}/subscribers/{{id}}"), delete(remove_one))
        .route(&format!("{t}/mails/{{incident}}"), get(sent))
}

type Answer = ApiResult<Json<Value>>;

async fn list_them(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    manager(&s, &h, &org).await?;
    Ok(Json(list(&s.records, &org).await?))
}

async fn remove_one(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    manager(&s, &h, &org).await?;
    remove(&s.records, &org, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The emails an incident sent; planned work is asked for as `maintenance:<id>`.
async fn sent(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    manager(&s, &h, &org).await?;
    let about = if id.starts_with("maintenance:") {
        id
    } else {
        format!("incident:{id}")
    };
    let items = mails::about(&s.records, &org, &about).await?;
    Ok(Json(json!({ "items": items })))
}
