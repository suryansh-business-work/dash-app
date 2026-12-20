//! Gigs a partner posts. The Website portal keeps the gigs, its settings and who is interested; this portal shows the
//! form, sends what a person wants ([`REQUEST`]) and shows the answer ([`super::hear`]). Website trusts the address in
//! that event, so it is always that of the signed-in person ([`Partner::email`]), never one from the request, and a post
//! belongs to that address alone: not to a colleague, and not to the same person at another organization.
//!
//! How to reach someone who is interested never comes here. Website emails it to the partner and writes the look down.

use super::area::{Partner, me, nothing};
use super::cases::{self, get};
use super::{DAY, GIG_SETUP, GIGS, MINUTE, coll, commit, is_duplicate, now, rows, text};
use crate::store::{Values, field_error, refuse};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{delete, get as reads, post, put};
use axum::{Json, Router};
use mongodb::bson::{DateTime, Document, doc, to_bson};
use mongodb::error::TRANSIENT_TRANSACTION_ERROR;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::ratelimit::Limit;
use portal_engine::records::Records;
use portal_engine::values::{is_date, stamp};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const REQUEST: &str = "client.gig-requests.created";
/// Gigs of one person that run or wait at once; Website takes no more either.
const AT_ONCE: usize = 20;
/// Gigs one person keeps here, with the closed ones.
const KEPT: usize = 200;
/// What one person may send in a minute.
const WRITES: Limit = Limit::per_minute(20, 20);
/// Contacts asked for that a post remembers.
const ASKS: i32 = 200;
/// One new gig after the other, so that two clicks at once are one and the limits hold.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// How long a page waits for an answer before one may ask again.
const PATIENCE: i64 = MINUTE;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/partner/{org}/{partner}/gigs", reads(list).post(create))
        .route("/partner/{org}/{partner}/gigs/{gig}", put(change))
        .route("/partner/{org}/{partner}/gigs/{gig}", delete(remove))
        .route("/partner/{org}/{partner}/gigs/{gig}/close", post(close))
        .route("/partner/{org}/{partner}/gigs/{gig}/reopen", post(reopen))
        .route(
            "/partner/{org}/{partner}/gigs/{gig}/contacts",
            post(contact),
        )
}

/// A kind of work and the roles in it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Category {
    id: String,
    name: String,
    description: String,
    roles: Vec<String>,
}

/// What Website says a partner's form needs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Setup {
    /// `off`, `review` or `publish`.
    partner_posts: String,
    categories: Vec<Category>,
    currency: String,
}

/// The fields of the form. Website checks them against its settings; here only what nobody can mean is refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Gig {
    title: String,
    description: String,
    category: String,
    roles: Vec<String>,
    work_start: String,
    work_end: String,
    city: String,
    area: String,
    place: String,
    budget: Option<f64>,
    budget_per: String,
    openings: f64,
}

impl Default for Gig {
    fn default() -> Self {
        let none = String::new;
        Self {
            title: none(),
            description: none(),
            category: none(),
            roles: Vec::new(),
            work_start: none(),
            work_end: none(),
            city: none(),
            area: none(),
            place: none(),
            budget: None,
            budget_per: "gig".into(),
            openings: 1.0,
        }
    }
}

impl Gig {
    fn checked(mut self) -> ApiResult<Self> {
        for (key, value, max, need) in [
            ("title", &mut self.title, 120, Some("Say what the work is")),
            (
                "category",
                &mut self.category,
                80,
                Some("Choose a category"),
            ),
            ("description", &mut self.description, 2000, None),
            ("city", &mut self.city, 80, Some("City is required")),
            ("area", &mut self.area, 120, None),
            ("place", &mut self.place, 160, None),
        ] {
            *value = text(key, value, max, need)?;
        }
        if self.roles.len() > 10 || self.roles.iter().any(|r| r.chars().count() > 40) {
            return Err(field_error("roles", "Pick at most 10 roles"));
        }
        for (key, day) in [("workStart", &self.work_start), ("workEnd", &self.work_end)] {
            if !day.is_empty() && !is_date(day) {
                return Err(field_error(key, "Enter a date"));
            }
        }
        if self.budget.is_some_and(|b| !(0.0..=1e9).contains(&b)) {
            return Err(field_error("budget", "Enter an amount of 0 or more"));
        }
        if !["gig", "day", "hour"].contains(&self.budget_per.as_str()) {
            return Err(field_error("budgetPer", "Choose one of the options"));
        }
        if self.openings.fract() != 0.0 || !(1.0..=1000.0).contains(&self.openings) {
            let help = "Enter a whole number from 1 to 1000";
            return Err(field_error("openings", help));
        }
        Ok(self)
    }
}

/// Somebody who wants the work. Only these fields are kept, whatever an event brings: never how to reach them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Interest {
    id: String,
    name: String,
    categories: Vec<String>,
    skills: Vec<String>,
    city: String,
    area: String,
    bio: String,
    portfolio_url: String,
    experience_years: f64,
    available: bool,
    message: String,
    at: String,
}

/// Something asked of Website. Without `wrong` it did not answer yet.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Asked {
    request: String,
    action: String,
    /// Whose contact.
    interest: String,
    made: i64,
    /// What was sent, to correct it after a no.
    gig: Option<Gig>,
    done: bool,
    /// Why not.
    problem: String,
    fields: BTreeMap<String, String>,
}

impl Asked {
    /// `sent`, `late`, `refused` or `done`.
    fn state(&self) -> &'static str {
        if self.done {
            "done"
        } else if !self.problem.is_empty() {
            "refused"
        } else if now() - self.made > PATIENCE {
            "late"
        } else {
            "sent"
        }
    }

    /// Website may still answer: nothing else is asked meanwhile.
    fn waits(&self) -> bool {
        self.state() == "sent"
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Post {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    email: String,
    /// Its id in both portals.
    post: String,
    /// `new` until Website told of it, then `review`, `open`, `closed`, `rejected` or `deleted`.
    status: String,
    note: String,
    gig: Gig,
    interests: Vec<Interest>,
    ask: Option<Asked>,
    contacts: Vec<Asked>,
    made: i64,
    /// When Website told last.
    at: i64,
    /// Counts what the person did, so that two clicks at once are one.
    rev: i64,
}

impl Post {
    /// Counts among those that run or wait.
    fn runs(&self) -> bool {
        match self.status.as_str() {
            "new" => self.ask.as_ref().is_none_or(|a| a.problem.is_empty()),
            s => ["review", "open"].contains(&s),
        }
    }

    fn shown(&self) -> Value {
        let people = self.interests.iter().map(|i| {
            let mut one = json!(i);
            let last = self.contacts.iter().rev().find(|c| c.interest == i.id);
            one["contact"] = json!(last.map_or("", Asked::state));
            one["problem"] = json!(last.map_or("", |c| &c.problem));
            one
        });
        let ask = self.ask.as_ref().map(|a| {
            json!({ "action": a.action, "state": a.state(), "problem": a.problem, "fields": a.fields, "gig": a.gig })
        });
        // Before Website takes it, the words sent last are the gig.
        let sent = self.ask.as_ref().and_then(|a| a.gig.as_ref());
        let gig = sent.filter(|_| self.status == "new").unwrap_or(&self.gig);
        json!({
            "id": self.post, "status": self.status, "note": self.note, "gig": gig, "ask": ask,
            "interests": people.collect::<Vec<_>>(), "madeAt": stamp(DateTime::from_millis(self.made)),
        })
    }
}

/// Values of another portal as a struct: nothing (null) is the same as left out.
fn read<T: DeserializeOwned>(v: &Value) -> ApiResult<T> {
    let mut v = v.as_object().cloned().unwrap_or_default();
    v.retain(|_, one| !one.is_null());
    serde_json::from_value(Value::Object(v)).map_err(|e| ApiError::bad_request(e.to_string()))
}

/// What a partner may post at `org`; none while Website has not said so, or said `off`.
pub async fn setup(records: &Records, org: &str) -> ApiResult<Option<Setup>> {
    #[derive(Deserialize)]
    struct Kept {
        setup: Setup,
    }
    let kept = records.db.collection::<Kept>(GIG_SETUP);
    let kept = kept.find_one(doc! { "_id": org }).await?.map(|k| k.setup);
    Ok(kept.filter(|s| ["review", "publish"].contains(&s.partner_posts.as_str())))
}

/// The person and the settings; 404 where partners post nothing.
async fn enter(
    state: &AppState,
    headers: &HeaderMap,
    (org, id): (&str, &str),
) -> ApiResult<(Partner, Setup)> {
    let me = me(state, headers, org, id).await?;
    let s = setup(&state.records, org).await?.ok_or_else(nothing)?;
    Ok((me, s))
}

/// The same for someone who changes something, not too often.
async fn writer(state: &AppState, headers: &HeaderMap, at: (&str, &str)) -> ApiResult<Partner> {
    let (me, _) = enter(state, headers, at).await?;
    let who = format!("{}|{}", me.org, me.email);
    state.limiter.check("partner-gigs", None, &who, WRITES)?;
    Ok(me)
}

fn mine(me: &Partner) -> Document {
    doc! { "orgId": &me.org, "email": &me.email, "status": { "$ne": "deleted" } }
}

async fn all(records: &Records, me: &Partner) -> ApiResult<Vec<Post>> {
    rows(records, GIGS, mine(me), doc! { "made": -1 }).await
}

async fn one(records: &Records, me: &Partner, id: &str) -> ApiResult<Post> {
    let mut this = mine(me);
    this.insert("post", id);
    let posts = records.db.collection::<Post>(GIGS);
    let found = posts.find_one(this).await?;
    found.ok_or_else(|| ApiError::not_found("This gig is not there any more."))
}

/// One more may run only below the limit.
fn room(all: &[Post]) -> ApiResult<()> {
    if all.iter().filter(|p| p.runs()).count() >= AT_ONCE {
        let full = format!("You have {AT_ONCE} gigs already. Close one first.");
        return Err(refuse(full));
    }
    Ok(())
}

/// The person's own name and phone number, from the application that was approved. A colleague who never applied goes by
/// the partner's name, without a number.
async fn signature(records: &Records, me: &Partner) -> ApiResult<(String, String)> {
    let theirs = [
        ("kind", "application"),
        ("status", "approved"),
        ("email", &me.email),
        ("partner", &me.id),
    ];
    let theirs: Values = theirs
        .map(|(k, v)| (k.to_owned(), json!(v)))
        .into_iter()
        .collect();
    let sent = records.all(&me.org, cases::MODULE, &theirs).await?;
    Ok(sent.last().map_or_else(
        || (me.name.clone(), String::new()),
        |a| (get(a, "name").to_owned(), get(a, "phone").to_owned()),
    ))
}

/// Keeps what somebody asks for and tells Website, or neither.
async fn send(records: &Records, me: &Partner, p: &Post, ask: Asked, why: &str) -> ApiResult<Post> {
    let busy = || refuse("This gig changed a moment ago. Look at it and try again.");
    let (name, phone) = signature(records, me).await?;
    let mut values = json!({
        "request": ask.request, "post": p.post, "action": ask.action, "email": me.email, "name": name, "phone": phone,
    });
    if let Some(gig) = &ask.gig {
        values["gig"] = json!(gig);
    }
    if ask.action == "contact" {
        values["interest"] = json!(ask.interest);
        values["reason"] = json!(why);
    }
    let data = json!({ "id": ask.request, "title": "Gig request", "source": null, "changed": [], "values": values });
    let ev = Envelope::new(REQUEST, "client", &me.org, &me.email, 0, data);
    let kept = to_bson(&ask).map_err(|e| ApiError::internal(&e))?;
    let mut tx = records.client.start_session().await?;
    tx.start_transaction().await?;
    let posts = records.db.collection::<Post>(GIGS);
    let mut p = p.clone();
    if p.rev == 0 {
        p.rev = 1;
        p.ask = Some(ask);
        posts.insert_one(&p).session(&mut tx).await?;
    } else {
        let set = if ask.action == "contact" {
            p.contacts.push(ask);
            doc! { "$push": { "contacts": { "$each": [kept], "$slice": -ASKS } }, "$inc": { "rev": 1 } }
        } else {
            p.ask = Some(ask);
            doc! { "$set": { "ask": kept }, "$inc": { "rev": 1 } }
        };
        let this = doc! { "_id": &p.id, "orgId": &me.org, "email": &me.email, "rev": p.rev };
        match posts.update_one(this, set).session(&mut tx).await {
            Ok(done) if done.matched_count == 1 => {}
            Err(e) if !e.contains_label(TRANSIENT_TRANSACTION_ERROR) => return Err(e.into()),
            _ => return Err(busy()),
        }
    }
    commit(records, tx, &ev).await?;
    Ok(p)
}

fn ask(action: &str) -> Asked {
    Asked {
        request: uuid(),
        action: action.into(),
        made: now(),
        ..Asked::default()
    }
}

fn uuid() -> String {
    mongodb::bson::oid::ObjectId::new().to_hex()
}

async fn list(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let (me, s) = enter(&state, &headers, (&org, &id)).await?;
    let posts = all(&state.records, &me).await?;
    let posts: Vec<Value> = posts.iter().map(Post::shown).collect();
    Ok(Json(json!({
        "review": s.partner_posts == "review", "categories": s.categories, "currency": s.currency, "posts": posts,
    })))
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct New {
    /// Made by the page when the form opens: the same one again is the same gig.
    key: String,
    gig: Gig,
}

async fn create(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(b): Json<New>,
) -> ApiResult<Json<Value>> {
    let me = writer(&state, &headers, (&org, &id)).await?;
    if !(8..=64).contains(&b.key.len()) {
        return Err(refuse("Open the form again."));
    }
    let gig = b.gig.checked()?;
    let records = &state.records;
    let post = token_hash(&format!("{}|{}|{}", me.org, me.email, b.key));
    let _turn = ONE_AT_A_TIME.lock().await;
    let before = all(records, &me).await?;
    if let Some(same) = before.iter().find(|p| p.post == post) {
        return Ok(Json(same.shown()));
    }
    room(&before)?;
    if before.len() >= KEPT {
        return Err(refuse("You keep many gigs here. Delete old ones first."));
    }
    let new = Post {
        id: format!("{}:{post}", me.org),
        org_id: me.org.clone(),
        email: me.email.clone(),
        post,
        status: "new".into(),
        gig: gig.clone(),
        made: now(),
        ..Post::default()
    };
    let ask = Asked {
        gig: Some(gig),
        ..ask("save")
    };
    let sent = send(records, &me, &new, ask, "").await?;
    Ok(Json(sent.shown()))
}

type At = Path<(String, String, String)>;

/// A post of the signed-in person that does not wait for an answer.
async fn own(state: &AppState, headers: &HeaderMap, at: &At) -> ApiResult<(Partner, Post)> {
    let (org, id, gig) = &at.0;
    let me = writer(state, headers, (org, id)).await?;
    let p = one(&state.records, &me, gig).await?;
    if p.ask.as_ref().is_some_and(Asked::waits) {
        let wait = "Your last change still waits for an answer. Try again in a moment.";
        return Err(refuse(wait));
    }
    Ok((me, p))
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Change {
    gig: Gig,
}

async fn change(
    State(state): State<AppState>,
    at: At,
    headers: HeaderMap,
    Json(b): Json<Change>,
) -> ApiResult<Json<Value>> {
    let (me, p) = own(&state, &headers, &at).await?;
    let ask = Asked {
        gig: Some(b.gig.checked()?),
        ..ask("save")
    };
    let sent = send(&state.records, &me, &p, ask, "").await?;
    Ok(Json(sent.shown()))
}

async fn close(
    State(state): State<AppState>,
    at: At,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let (me, p) = own(&state, &headers, &at).await?;
    if p.status != "open" {
        return Err(refuse("Only an open gig can be closed."));
    }
    let sent = send(&state.records, &me, &p, ask("close"), "").await?;
    Ok(Json(sent.shown()))
}

async fn reopen(
    State(state): State<AppState>,
    at: At,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let (me, p) = own(&state, &headers, &at).await?;
    if p.status != "closed" {
        return Err(refuse("Only a closed gig can be opened again."));
    }
    room(&all(&state.records, &me).await?)?;
    let sent = send(&state.records, &me, &p, ask("reopen"), "").await?;
    Ok(Json(sent.shown()))
}

async fn remove(
    State(state): State<AppState>,
    at: At,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let (me, p) = own(&state, &headers, &at).await?;
    let refused = p.ask.as_ref().is_some_and(|a| a.state() == "refused");
    if p.status == "new" && refused {
        // Website never took it: there is nothing to delete there.
        let this = doc! { "_id": &p.id, "rev": p.rev, "status": "new" };
        coll(&state.records, GIGS).delete_one(this).await?;
        return Ok(Json(json!({ "deleted": true })));
    }
    send(&state.records, &me, &p, ask("delete"), "").await?;
    Ok(Json(json!({ "deleted": false })))
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Wish {
    interest: String,
    reason: String,
}

async fn contact(
    State(state): State<AppState>,
    at: At,
    headers: HeaderMap,
    Json(b): Json<Wish>,
) -> ApiResult<Json<Value>> {
    let (org, id, gig) = &at.0;
    let me = writer(&state, &headers, (org, id)).await?;
    let p = one(&state.records, &me, gig).await?;
    let need = "Say why you need it, in 3 to 500 characters";
    let reason = text("reason", &b.reason, 500, Some(need))?;
    if reason.chars().count() < 3 {
        return Err(field_error("reason", need));
    }
    if !p.interests.iter().any(|i| i.id == b.interest) {
        let gone = "This person is not interested any more.";
        return Err(ApiError::not_found(gone));
    }
    let last = p.contacts.iter().rev().find(|c| c.interest == b.interest);
    if last.is_some_and(Asked::waits) {
        return Err(refuse("You asked for this contact a moment ago."));
    }
    let ask = Asked {
        interest: b.interest,
        ..ask("contact")
    };
    let sent = send(&state.records, &me, &p, ask, &reason).await?;
    Ok(Json(sent.shown()))
}

// ---- What Website says ----

/// The settings of an organization, as a row of [`GIG_SETUP`].
pub fn setup_row(org: &str, values: &Value) -> ApiResult<Document> {
    let s: Setup = read(values)?;
    let s = to_bson(&s).map_err(|e| ApiError::internal(&e))?;
    Ok(doc! { "orgId": org, "setup": s })
}

/// The answer to a request, the new state of a post, or both. Only for the organization and the address it names.
pub async fn heard(records: &Records, org: &str, v: &Value, at: i64) -> ApiResult<()> {
    let word = |k: &str| v[k].as_str().unwrap_or_default();
    let (email, post) = (word("email").to_lowercase(), word("post"));
    if org.is_empty() || email.is_empty() || post.is_empty() {
        return Ok(());
    }
    let posts = coll(records, GIGS);
    let this = doc! { "_id": format!("{org}:{post}"), "orgId": org, "email": &email };
    if v["status"].is_string() {
        let people = v["interests"].as_array().into_iter().flatten().map(read);
        let mut people: Vec<Interest> = people.collect::<ApiResult<_>>()?;
        for p in &mut people {
            if !p.portfolio_url.starts_with("https://") && !p.portfolio_url.starts_with("http://") {
                p.portfolio_url.clear();
            }
        }
        let gone = word("status") == "deleted";
        let mut state = Post {
            status: word("status").to_owned(),
            note: word("note").to_owned(),
            ..Post::default()
        };
        if !gone {
            state.gig = read(&v["gig"])?;
            state.interests = people;
        }
        let whole = to_bson(&state).map_err(|e| ApiError::internal(&e))?;
        let whole = whole.as_document().cloned().unwrap_or_default();
        let mut set = doc! { "at": at };
        for key in ["status", "note", "gig", "interests"] {
            set.insert(key, whole.get(key).cloned());
        }
        let mut change = doc! { "$setOnInsert": { "post": post, "made": at, "rev": 1_i64 } };
        change.insert("$unset", doc! { "until": "" });
        if gone {
            // Kept for a while without its words, so that a late event does not bring it back.
            set.insert("until", DateTime::from_millis(now() + 30 * DAY));
            change.insert("$unset", doc! { "ask": "", "contacts": "" });
        }
        change.insert("$set", set);
        let mut older = this.clone();
        older.insert("at", doc! { "$lte": at });
        match posts.update_one(older, change).upsert(true).await {
            // There is one, and it knows something newer or is somebody else's.
            Err(e) if is_duplicate(&e) => {}
            done => drop(done?),
        }
    }
    let request = word("request");
    if request.is_empty() {
        return Ok(());
    }
    let with = |list: &str| {
        let mut this = this.clone();
        this.insert(format!("{list}.request"), request);
        this
    };
    if v["ok"] == true {
        let done = doc! { "$unset": { "ask": "" } };
        posts.update_one(with("ask"), done).await?;
        let done = doc! { "$set": { "contacts.$.done": true } };
        posts.update_one(with("contacts"), done).await?;
        return Ok(());
    }
    let problem = match word("problem") {
        "" => "This was not accepted.",
        said => said,
    };
    let fields = v["fields"].as_object().into_iter().flatten();
    let fields: Document = fields
        .filter_map(|(k, m)| Some((k.clone(), m.as_str()?.into())))
        .filter(|(k, _)| !k.contains(['.', '$']))
        .collect();
    for (list, at) in [("ask", "ask"), ("contacts", "contacts.$")] {
        let said = doc! { format!("{at}.problem"): problem, format!("{at}.fields"): &fields };
        posts.update_one(with(list), doc! { "$set": said }).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_is_read_whole_and_what_nobody_can_mean_is_refused() {
        let good = json!({ "title": " Shoot our fair ", "category": "photo", "city": "Pune", "budget": null, "workStart": "2026-12-20" });
        let g = read::<Gig>(&good).unwrap().checked().unwrap();
        assert_eq!((g.title.as_str(), g.openings), ("Shoot our fair", 1.0));
        for (wrong, key) in [
            (json!({ "title": "" }), "title"),
            (json!({ "category": " " }), "category"),
            (json!({ "city": "" }), "city"),
            (json!({ "description": "x".repeat(2001) }), "description"),
            (json!({ "roles": vec!["a"; 11] }), "roles"),
            (json!({ "roles": ["x".repeat(41)] }), "roles"),
            (json!({ "workEnd": "2026-02-30" }), "workEnd"),
            (json!({ "budget": -1 }), "budget"),
            (json!({ "budgetPer": "year" }), "budgetPer"),
            (json!({ "openings": 1.5 }), "openings"),
            (json!({ "openings": 0 }), "openings"),
        ] {
            let mut v = good.clone();
            let more = wrong.as_object().unwrap().clone();
            v.as_object_mut().unwrap().extend(more);
            let e = read::<Gig>(&v).unwrap().checked().unwrap_err();
            assert!(format!("{e:?}").contains(key), "{wrong}");
        }
    }

    #[test]
    fn a_request_waits_a_minute_and_then_may_be_asked_again() {
        let mut a = ask("save");
        assert_eq!((a.state(), a.waits()), ("sent", true));
        a.made -= PATIENCE + 1;
        assert_eq!((a.state(), a.waits()), ("late", false));
        a.problem = "No".into();
        assert_eq!(a.state(), "refused");
        a.done = true;
        assert_eq!(a.state(), "done");
    }
}
