//! Engagement: the browsers and phones customers allow push on, and the customer notification centre. Every
//! notification is a `customer-notifications` record, so `marketing.customer-notifications.created` tells the Client
//! portal and any push sender whom to tell what. An organization's own app reaches the same things over the public
//! routes; it proves who its signed-in customer is with a signature made on its server with the app key.

use crate::api_public::client_ip;
use crate::campaign_engine::set;
use crate::common::{
    RunStep, SETTINGS, every, fields, live, log_run, manager, refuse, save, viewer,
};
use crate::push::{Reached, reached};
use crate::util::{DAY_MS, email_key, instant, now_ms, parse_instant, text};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use futures::TryStreamExt;
use hmac::{Hmac, KeyInit, Mac};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::tenancy::ORGS;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};

pub const DEVICES: &str = "push-devices";
pub const INBOX: &str = "customer-notifications";
/// Push notifications being written to the notification centre, one document each while it lasts.
const PUSHES: &str = "_push_runs";
pub const ACTOR: &str = "engagement@dashapp.cloud";
const CHUNK: usize = 500;
/// The most people one hand-written notification goes to; an audience gets a push notification instead.
const MAX_PEOPLE: usize = 100;
const MAX_ACTIONS: usize = 3;
/// Calls of customer apps, per client address and per organization (a minute).
const LIMIT: portal_engine::ratelimit::Limit =
    portal_engine::ratelimit::Limit::per_minute(60, 6000);

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/engagement/summary", get(summary_route))
        .route(
            "/o/{org}/engagement/app-key",
            get(key_route).post(new_key_route),
        )
        .route("/o/{org}/engagement/notify", post(notify_route))
        .route(
            "/o/{org}/engagement/devices/{id}/remove",
            post(remove_route),
        )
}

/// What an organization's own app or site calls from the customer's browser or phone.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/p/{org}/devices", post(register))
        .route("/p/{org}/devices/remove", post(forget))
        .route("/p/{org}/inbox", get(inbox))
        .route("/p/{org}/inbox/read", post(read))
        .route("/p/{org}/inbox/{id}/act", post(choose))
}

/// A button of a notification.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, portal_engine::mcp::schemars::JsonSchema,
)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Action {
    /// What comes back when it is pressed: lowercase letters, digits and hyphens, e.g. "accept".
    pub id: String,
    /// What the button says, up to 30 characters.
    pub label: String,
}

/// A notification to write: who gets it is separate.
#[derive(Debug, Clone, Default, Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Note {
    /// 3 to 120 characters.
    pub title: String,
    pub body: String,
    /// What opens when it is pressed: a full https:// link or an in-app path like /offers.
    pub link: String,
    /// Up to three buttons.
    pub actions: Vec<Action>,
}

impl Note {
    pub fn problems(&self) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        if !(3..=120).contains(&self.title.trim().chars().count()) {
            out.push(("title", "Title must be 3 to 120 characters"));
        }
        if self.body.chars().count() > 1000 {
            out.push(("body", "Keep the message under 1,000 characters"));
        }
        let link = self.link.trim();
        // "//site" and "javascript:" would leave the app the customer trusts.
        let path = link.starts_with('/') && !link.starts_with("//") && !link.starts_with("/\\");
        let web = url::Url::parse(link).is_ok_and(|u| ["http", "https"].contains(&u.scheme()));
        if !link.is_empty() && !path && !web {
            out.push((
                "link",
                "Use a full https:// link or an in-app path like /offers",
            ));
        }
        let ids: HashSet<&str> = self.actions.iter().map(|a| a.id.as_str()).collect();
        let good = self.actions.iter().all(|a| {
            (1..=40).contains(&a.id.len())
                && a.id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && (1..=30).contains(&a.label.trim().chars().count())
        });
        if self.actions.len() > MAX_ACTIONS || ids.len() != self.actions.len() || !good {
            out.push((
                "actions",
                "Use up to 3 buttons, each with its own short id and a label of up to 30 characters",
            ));
        }
        out
    }
}

/// Is this a token a push service gives: one line of printable characters, or a browser's subscription as JSON?
pub fn token_problem(token: &str) -> Option<&'static str> {
    if !(16..=4000).contains(&token.len()) || token.chars().any(char::is_control) {
        Some("token has to be what the push service gave this device (16 to 4,000 characters)")
    } else {
        None
    }
}

fn token_id(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// The signature an app makes for its signed-in customer: HMAC-SHA256 of `person:<email>` (lower case) with the app
/// key, as hex.
pub fn person_signature(key: &str, email: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).expect("any key length");
    mac.update(format!("person:{}", email_key(email)).as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

async fn app_key(records: &Records, org: &str) -> ApiResult<String> {
    let id = format!("app-key:{org}");
    let coll = records.db.collection::<Document>(SETTINGS);
    if let Some(d) = coll.find_one(doc! { "_id": &id }).await?
        && let Ok(k) = d.get_str("key")
    {
        return Ok(k.to_owned());
    }
    new_key(records, org).await
}

/// A fresh app key; signatures made with the old one stop working.
async fn new_key(records: &Records, org: &str) -> ApiResult<String> {
    // Public calls name any organization: none that is not there gets a key.
    let known = records
        .db
        .collection::<Document>(ORGS)
        .count_documents(doc! { "_id": org })
        .await?;
    if known == 0 {
        return Err(ApiError::not_found("This organization does not exist."));
    }
    let key = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    records
        .db
        .collection::<Document>(SETTINGS)
        .update_one(
            doc! { "_id": format!("app-key:{org}") },
            doc! { "$set": { "orgId": org, "key": &key, "at": now_ms() } },
        )
        .upsert(true)
        .await?;
    Ok(key)
}

/// The customer a public call speaks for, once the signature matches.
pub async fn customer(
    records: &Records,
    org: &str,
    email: &str,
    signature: &str,
) -> ApiResult<String> {
    let email = email_key(email);
    let expected = person_signature(&app_key(records, org).await?, &email);
    let same = expected.len() == signature.len()
        && expected
            .bytes()
            .zip(signature.bytes())
            .fold(0_u8, |acc, (a, b)| acc | (a ^ b))
            == 0;
    if same && portal_engine::values::is_email(&email) {
        Ok(email)
    } else {
        Err(ApiError::forbidden(
            "The signature does not match this customer. Make it on your server with the app key.",
        ))
    }
}

/// Limits public calls, and refuses organizations that do not exist.
pub async fn allowed(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<()> {
    st.limiter
        .check("marketing-engagement", client_ip(h).as_deref(), org, LIMIT)?;
    let known = st
        .records
        .db
        .collection::<Document>(ORGS)
        .count_documents(doc! { "_id": org })
        .await?;
    if known == 0 {
        return Err(ApiError::not_found("This organization does not exist."));
    }
    Ok(())
}

async fn contact_of(records: &Records, org: &str, email: &str) -> ApiResult<Option<RecordView>> {
    Ok(every(records, org, "contacts")
        .await?
        .into_iter()
        .find(|c| text(&c.values, "email").is_some_and(|e| email_key(&e) == email)))
}

async fn device_of(records: &Records, org: &str, token: &str) -> ApiResult<Option<RecordView>> {
    let key = set(vec![("key", json!(token_id(token)))]);
    Ok(records.all(org, DEVICES, &key).await?.into_iter().next())
}

#[derive(Deserialize)]
struct DeviceInput {
    platform: String,
    token: String,
    #[serde(default)]
    app: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    signature: String,
}

/// Saves this browser or phone for push. With a signed customer it is theirs (and no longer the one's who used it
/// before); without one it stays nobody's.
async fn register(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<DeviceInput>,
) -> ApiResult<Json<Value>> {
    allowed(&st, &h, &org).await?;
    let records = &st.records;
    if !["web", "ios", "android"].contains(&i.platform.as_str()) {
        return Err(ApiError::bad_request(
            "platform has to be web, ios or android",
        ));
    }
    let token = i.token.trim();
    if let Some(why) = token_problem(token) {
        return Err(ApiError::bad_request(why));
    }
    let person = if i.email.trim().is_empty() {
        None
    } else {
        Some(customer(records, &org, &i.email, &i.signature).await?)
    };
    let contact = match &person {
        Some(p) => contact_of(records, &org, p).await?.map(|c| c.id),
        None => None,
    };
    let ua = crate::api_public::header_str(&h, "user-agent").unwrap_or_default();
    let agent = crate::links::parse_agent(ua);
    let title = match (i.platform.as_str(), agent.browser.as_str()) {
        ("web", b) => format!("{b} on {}", agent.os),
        ("ios", _) => "iPhone or iPad".into(),
        _ => "Android phone".into(),
    };
    let app: String = i.app.trim().chars().take(120).collect();
    let values = set(vec![
        ("title", json!(title)),
        ("person", json!(person)),
        ("contact", json!(contact)),
        ("platform", json!(i.platform)),
        ("app", json!(app)),
        ("token", json!(token)),
        ("key", json!(token_id(token))),
        ("lastSeenAt", json!(instant(now_ms()))),
    ]);
    let actor = Actor::person(ACTOR);
    let device = match device_of(records, &org, token).await? {
        None => records.create(&org, DEVICES, &values, None, &actor).await?,
        Some(d) => match records
            .update(&org, DEVICES, &d.id, &values, d.version, &actor)
            .await?
        {
            Outcome::Done(d) | Outcome::Conflict(d) => d,
            Outcome::NotFound => return Err(ApiError::not_found("Register the device again.")),
        },
    };
    Ok(Json(json!({ "id": device.id })))
}

#[derive(Deserialize)]
struct ForgetInput {
    token: String,
}

pub async fn remove(records: &Records, org: &str, d: &RecordView, by: &str) -> ApiResult<()> {
    records
        .set_deleted(org, DEVICES, &d.id, true, None, &Actor::person(by))
        .await?;
    Ok(())
}

/// Signing out: the device gets no more push. Knowing its token is proof enough, and an unknown one is fine.
async fn forget(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<ForgetInput>,
) -> ApiResult<Json<Value>> {
    allowed(&st, &h, &org).await?;
    if let Some(d) = device_of(&st.records, &org, i.token.trim()).await? {
        remove(&st.records, &org, &d, ACTOR).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

/// The team takes a device off the list.
async fn remove_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    let d = live(&st.records, &org, DEVICES, &id).await?;
    remove(&st.records, &org, &d, &who.email).await?;
    Ok(Json(json!({ "ok": true })))
}

fn actions_of(v: &Map<String, Value>) -> Vec<Action> {
    text(v, "actions")
        .and_then(|a| serde_json::from_str(&a).ok())
        .unwrap_or_default()
}

/// Writes one notification for one customer; `push` names the push notification it came from.
async fn write(
    records: &Records,
    org: &str,
    email: &str,
    contact: Option<&str>,
    note: &Note,
    push: Option<&str>,
    by: &str,
) -> ApiResult<RecordView> {
    let actions = if note.actions.is_empty() {
        Value::Null
    } else {
        json!(serde_json::to_string(&note.actions).unwrap_or_default())
    };
    let values = set(vec![
        ("title", json!(note.title.trim())),
        ("person", json!(email)),
        ("contact", json!(contact)),
        ("body", json!(note.body.trim())),
        ("link", json!(note.link.trim())),
        ("actions", actions),
        ("status", json!("sent")),
        ("notification", json!(push)),
    ]);
    records
        .create(org, INBOX, &values, None, &Actor::person(by))
        .await
}

/// Does the customer still take notifications?
pub fn takes(c: &RecordView) -> bool {
    crate::rules::allows(&crate::util::list(&c.values, "optedOut"), "notification")
}

/// Sends a notification to named customers. People who asked for no notifications are left out and named in the answer.
pub async fn notify(
    records: &Records,
    org: &str,
    to: &[String],
    note: &Note,
    by: &str,
) -> ApiResult<Value> {
    let mut problems: Vec<(&str, String)> = note
        .problems()
        .into_iter()
        .map(|(k, m)| (k, m.to_owned()))
        .collect();
    let mut people: Vec<String> = to
        .iter()
        .map(|e| email_key(e))
        .filter(|e| !e.is_empty())
        .collect();
    people.sort();
    people.dedup();
    if people.is_empty() {
        problems.push(("to", "Say who gets it".into()));
    } else if people.len() > MAX_PEOPLE {
        problems.push((
            "to",
            "At most 100 people at a time. Use a push notification for an audience.".into(),
        ));
    } else if let Some(bad) = people.iter().find(|e| !portal_engine::values::is_email(e)) {
        problems.push(("to", format!("Check this address: {bad}")));
    }
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let contacts = every(records, org, "contacts").await?;
    let (mut sent, mut left_out) = (Vec::new(), Vec::new());
    for p in people {
        let theirs: Vec<&RecordView> = contacts
            .iter()
            .filter(|c| text(&c.values, "email").is_some_and(|e| email_key(&e) == p))
            .collect();
        if theirs.iter().any(|c| !takes(c)) {
            left_out.push(p);
            continue;
        }
        let contact = theirs.first().map(|c| c.id.as_str());
        write(records, org, &p, contact, note, None, by).await?;
        sent.push(p);
    }
    Ok(json!({ "sent": sent, "leftOut": left_out }))
}

#[derive(Deserialize)]
struct NotifyInput {
    to: Vec<String>,
    #[serde(flatten)]
    note: Note,
}

async fn notify_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<NotifyInput>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        notify(&st.records, &org, &i.to, &i.note, &who.email).await?,
    ))
}

async fn key_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&st, &h, &org).await?;
    Ok(Json(json!({ "key": app_key(&st.records, &org).await? })))
}

async fn new_key_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&st, &h, &org).await?;
    Ok(Json(json!({ "key": new_key(&st.records, &org).await? })))
}

/// Devices by platform, and what happened to the notifications of the last 30 days.
pub async fn summary(records: &Records, org: &str) -> ApiResult<Value> {
    let devices = every(records, org, DEVICES).await?;
    let mut platforms: BTreeMap<String, usize> = BTreeMap::new();
    let mut people: HashSet<String> = HashSet::new();
    for d in &devices {
        *platforms
            .entry(text(&d.values, "platform").unwrap_or_default())
            .or_default() += 1;
        people.extend(text(&d.values, "person"));
    }
    let since = mongodb::bson::DateTime::from_millis(now_ms() - 30 * DAY_MS);
    let coll = records.coll(INBOX);
    let count = |extra: Document| {
        let mut f = doc! { "orgId": org, "deletedAt": Bson::Null, "createdAt": { "$gte": since } };
        f.extend(extra);
        coll.count_documents(f)
    };
    let sent = count(doc! {}).await?;
    let read = count(doc! { "values.status": { "$in": ["read", "acted"] } }).await?;
    let acted = count(doc! { "values.status": "acted" }).await?;
    Ok(json!({
        "devices": devices.len(), "people": people.len(),
        "platforms": platforms.into_iter().map(|(p, n)| json!({ "platform": p, "count": n })).collect::<Vec<_>>(),
        "sent": sent, "read": read, "acted": acted,
    }))
}

async fn summary_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(summary(&st.records, &org).await?))
}

#[derive(Deserialize)]
struct InboxQuery {
    email: String,
    signature: String,
    page: Option<u64>,
}

/// A customer's notifications, the newest first, 20 a page, with how many are unread.
async fn inbox(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<InboxQuery>,
) -> ApiResult<Json<Value>> {
    allowed(&st, &h, &org).await?;
    let person = customer(&st.records, &org, &q.email, &q.signature).await?;
    let coll = st.records.coll(INBOX);
    let theirs = doc! { "orgId": &org, "deletedAt": Bson::Null, "values.person": &person };
    let page = q.page.unwrap_or(1).clamp(1, 1000);
    let docs: Vec<Document> = coll
        .find(theirs.clone())
        .sort(doc! { "createdAt": -1, "_id": -1 })
        .skip((page - 1) * 20)
        .limit(20)
        .await?
        .try_collect()
        .await?;
    let total = coll.count_documents(theirs.clone()).await?;
    let mut unread = theirs;
    unread.insert("values.status", "sent");
    let unread = coll.count_documents(unread).await?;
    let items: Vec<Value> = docs
        .iter()
        .map(RecordView::from_doc)
        .map(|n| {
            let v = &n.values;
            json!({
                "id": n.id, "title": text(v, "title"), "body": text(v, "body"), "link": text(v, "link"), "actions": actions_of(v),
                "at": n.created_at, "read": text(v, "status").as_deref() != Some("sent"), "action": text(v, "action"),
            })
        })
        .collect();
    Ok(Json(
        json!({ "items": items, "total": total, "unread": unread, "page": page }),
    ))
}

#[derive(Deserialize)]
struct ReadInput {
    email: String,
    signature: String,
    /// Empty: every unread one.
    #[serde(default)]
    ids: Vec<String>,
}

/// Marks a customer's notifications read.
async fn read(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<ReadInput>,
) -> ApiResult<Json<Value>> {
    allowed(&st, &h, &org).await?;
    let records = &st.records;
    let person = customer(records, &org, &i.email, &i.signature).await?;
    let unread = set(vec![("person", json!(person)), ("status", json!("sent"))]);
    let mut n = 0;
    for note in records.all(&org, INBOX, &unread).await? {
        if i.ids.is_empty() || i.ids.contains(&note.id) {
            let change = set(vec![
                ("status", json!("read")),
                ("readAt", json!(instant(now_ms()))),
            ]);
            save(records, &org, INBOX, &note, change, ACTOR).await?;
            n += 1;
        }
    }
    Ok(Json(json!({ "read": n })))
}

#[derive(Deserialize)]
struct ChooseInput {
    email: String,
    signature: String,
    action: String,
}

/// The customer presses a button of a notification, once. `marketing.customer-notifications.updated` carries the
/// choice to whoever asked.
async fn choose(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(i): Json<ChooseInput>,
) -> ApiResult<Json<Value>> {
    allowed(&st, &h, &org).await?;
    let records = &st.records;
    let person = customer(records, &org, &i.email, &i.signature).await?;
    let note = live(records, &org, INBOX, &id)
        .await
        .ok()
        .filter(|n| text(&n.values, "person").as_deref() == Some(person.as_str()))
        .ok_or_else(|| ApiError::not_found("This notification no longer exists."))?;
    if text(&note.values, "status").as_deref() == Some("acted") {
        return Err(crate::common::conflict("This was answered already."));
    }
    if !actions_of(&note.values).iter().any(|a| a.id == i.action) {
        return Err(refuse("This notification has no such button."));
    }
    let now = instant(now_ms());
    let change = set(vec![
        ("status", json!("acted")),
        ("action", json!(i.action)),
        ("actedAt", json!(now)),
        (
            "readAt",
            json!(text(&note.values, "readAt").unwrap_or(now.clone())),
        ),
    ]);
    save(records, &org, INBOX, &note, change, ACTOR).await?;
    Ok(Json(json!({ "ok": true })))
}

/// Push notifications whose time has come go to the notification centre of everyone in their audience (with a device
/// on the platform, when one is chosen).
pub async fn run(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    let runs = records.db.collection::<Document>(PUSHES);
    for n in every(records, org, "notifications").await? {
        let v = &n.values;
        let due = text(v, "startAt").and_then(|t| parse_instant(&t));
        // One planned long ago was never sent on purpose: nobody wants last month's offer.
        let due = due.is_some_and(|t| t <= now && t > now - DAY_MS);
        let on = text(v, "kind").as_deref() == Some("push")
            && text(v, "status").as_deref() == Some("scheduled")
            && v.get("enabled") != Some(&json!(false));
        if on && due {
            runs.update_one(
                doc! { "_id": format!("{org}:{}", n.id) },
                doc! { "$set": { "orgId": org, "notification": &n.id } },
            )
            .upsert(true)
            .await?;
            let sent = set(vec![("status", json!("sent"))]);
            save(records, org, "notifications", &n, sent, ACTOR).await?;
        }
    }
    let open: Vec<Document> = runs
        .find(doc! { "orgId": org })
        .await?
        .try_collect()
        .await?;
    for d in open {
        let id = d.get_str("notification").unwrap_or_default();
        let done = match live(records, org, "notifications", id).await {
            Ok(n) => deliver(records, org, &n, now).await?,
            Err(_) => true,
        };
        if done {
            runs.delete_one(doc! { "_id": d.get_str("_id").unwrap_or_default() })
                .await?;
        }
    }
    Ok(())
}

/// Writes the next notifications of a push; true when everybody has theirs.
async fn deliver(records: &Records, org: &str, n: &RecordView, now: i64) -> ApiResult<bool> {
    let v = &n.values;
    let Reached { people, left_out } = reached(records, org, v).await?;
    let seen: HashSet<String> = records
        .all(org, INBOX, &set(vec![("notification", json!(n.id))]))
        .await?
        .iter()
        .filter_map(|x| text(&x.values, "person"))
        .collect();
    let waiting: Vec<(String, String)> = people
        .into_iter()
        .filter(|(e, _)| !seen.contains(e))
        .collect();
    let note = Note {
        title: text(v, "title").unwrap_or_default(),
        body: text(v, "body").unwrap_or_default(),
        link: text(v, "linkUrl").unwrap_or_default(),
        actions: Vec::new(),
    };
    for (email, contact) in waiting.iter().take(CHUNK) {
        write(
            records,
            org,
            email,
            Some(contact),
            &note,
            Some(&n.id),
            ACTOR,
        )
        .await?;
    }
    if waiting.len() > CHUNK {
        return Ok(false);
    }
    let total = seen.len() + waiting.len();
    let change = set(vec![("delivered", json!(total))]);
    save(records, org, "notifications", n, change, ACTOR).await?;
    let mut steps = vec![RunStep {
        label: "Notifications written".into(),
        ok: total > 0,
        detail: total.to_string(),
    }];
    if left_out > 0 {
        steps.push(RunStep {
            label: "People left out (no email, opted out, or no such device)".into(),
            ok: true,
            detail: left_out.to_string(),
        });
    }
    let name = format!("Push: {}", note.title);
    log_run(&records.db, org, "messages", &name, "schedule", now, &steps).await;
    Ok(true)
}

/// The clock: every organization, one after another; a failure in one does not stop the rest.
pub async fn tick(records: &Records, now: i64) -> ApiResult<()> {
    for org in crate::jobs::orgs(records).await? {
        if let Err(e) = run(records, &org, now).await {
            tracing::warn!(org = %org, error = %e.message, "push notifications were not delivered");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_a_notification() {
        let ok = Note {
            title: "Your order".into(),
            body: "On its way".into(),
            link: "/orders/1".into(),
            actions: vec![Action {
                id: "accept".into(),
                label: "Accept".into(),
            }],
        };
        assert!(ok.problems().is_empty());
        let keys = |n: &Note| n.problems().into_iter().map(|(k, _)| k).collect::<Vec<_>>();
        let twice = vec![ok.actions[0].clone(), ok.actions[0].clone()];
        let bad = Note {
            title: "Hi".into(),
            body: "x".repeat(1001),
            link: "javascript:alert(1)".into(),
            actions: twice,
        };
        assert_eq!(keys(&bad), vec!["title", "body", "link", "actions"]);
        for (link, good) in [
            ("https://a.example/x", true),
            ("//evil.example", false),
            ("/\\evil.example", false),
            ("offers", false),
            ("", true),
        ] {
            let n = Note {
                link: link.into(),
                ..ok.clone()
            };
            assert_eq!(n.problems().is_empty(), good, "{link}");
        }
    }

    #[test]
    fn checks_tokens_and_signatures() {
        assert!(token_problem("short").is_some());
        assert!(token_problem(&"a".repeat(4001)).is_some());
        assert!(token_problem("aaaaaaaaaaaaaaaaa\nb").is_some());
        assert!(token_problem(&"a".repeat(160)).is_none());
        assert_eq!(
            person_signature("k", " Asha@Example.com "),
            person_signature("k", "asha@example.com")
        );
        assert_ne!(
            person_signature("k", "asha@example.com"),
            person_signature("j", "asha@example.com")
        );
    }
}
