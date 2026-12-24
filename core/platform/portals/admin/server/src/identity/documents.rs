//! One document of one person, from the request to the decision. There is one of each kind per person: sending it again
//! replaces what was sent before, and the log keeps what happened.

use super::files::{self, Held};
use super::log::{self, Line};
use super::{DOCUMENTS, chosen, coll, paged, settings};
use crate::mails::{self, Letter, paragraph};
use crate::onboarding::{emails_of, literal, say};
use crate::partners;
use crate::people::{self, Caller};
use crate::routes::{invalid, one, str_of};
use axum::http::StatusCode;
use axum::response::Response;
use mongodb::Collection;
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{Binary, DateTime, doc, to_document};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::files::made;
use portal_engine::mail::button;
use portal_engine::mcp::schemars;
use portal_engine::records::Records;
use portal_engine::seal::{Sealer, mask, token};
use portal_engine::tenancy;
use portal_engine::values::{FieldErrors, parse_date, stamp};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};

/// Told on every change: whose, what and where it stands, never the number, the files or why.
const CHANGED: &str = "admin.identity-documents.updated";
const WAITS_FOR_THEM: [&str; 2] = ["asked", "again"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Doc {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    person: String,
    kind: String,
    label: String,
    /// asked, sent, approved, rejected, again (asked once more), withdrawn or erased.
    status: String,
    /// The last characters of the number.
    masked: String,
    sealed: Option<Binary>,
    name_on: String,
    expires_on: String,
    files: Vec<Held>,
    note: String,
    due_on: String,
    asked_by: String,
    /// Who sent it: the person, or somebody of the team for them.
    sent_by: String,
    sent_at: Option<DateTime>,
    reason: String,
    reviewed_by: String,
    reviewed_at: Option<DateTime>,
    version: i64,
}

impl Doc {
    fn new(org: &str, person: &str, kind: &settings::Kind) -> Self {
        Self {
            id: token(18),
            org_id: org.into(),
            person: person.into(),
            kind: kind.key.clone(),
            label: kind.label.clone(),
            ..Self::default()
        }
    }

    fn expired(&self, today: &str) -> bool {
        !self.expires_on.is_empty() && self.expires_on.as_str() < today
    }

    /// Why the person cannot send it now.
    fn closed(&self, today: &str) -> Option<&'static str> {
        match self.status.as_str() {
            "approved" if !self.expired(today) => Some("This document is approved already."),
            "rejected" => {
                Some("This document was rejected. It can be sent once it is asked for again.")
            }
            _ => None,
        }
    }

    fn view(&self, today: &str) -> Value {
        let late = WAITS_FOR_THEM.contains(&self.status.as_str())
            && !self.due_on.is_empty()
            && self.due_on.as_str() < today;
        json!({
            "id": self.id, "version": self.version, "person": self.person, "kind": self.kind, "label": self.label, "status": self.status,
            "number": self.masked, "full": self.sealed.is_some(), "nameOn": self.name_on, "expiresOn": self.expires_on, "expired": self.expired(today),
            "files": self.files, "note": self.note, "dueOn": self.due_on, "late": late, "askedBy": self.asked_by, "sentBy": self.sent_by,
            "sentAt": self.sent_at.map(stamp), "reason": self.reason, "reviewedBy": self.reviewed_by, "reviewedAt": self.reviewed_at.map(stamp),
            "canSend": self.closed(today).is_none(),
        })
    }

    /// What its number is sealed to.
    fn place(&self) -> String {
        format!("identity|{}|{}", self.org_id, self.id)
    }

    /// Drops what was sent; answers with the files to erase.
    fn empty(&mut self) -> Vec<Held> {
        self.masked.clear();
        self.sealed = None;
        self.name_on.clear();
        self.expires_on.clear();
        std::mem::take(&mut self.files)
    }
}

fn rows(records: &Records) -> Collection<Doc> {
    records.db.collection(DOCUMENTS)
}

async fn of_kind(records: &Records, org: &str, person: &str, kind: &str) -> ApiResult<Option<Doc>> {
    let mine = doc! { "orgId": org, "person": person, "kind": kind };
    Ok(rows(records).find_one(mine).await?)
}

/// A document this person may open: their own, or any for an owner or admin.
async fn open(records: &Records, org: &str, who: &Caller, find: &str, id: &str) -> ApiResult<Doc> {
    let found = rows(records)
        .find_one(doc! { find: id, "orgId": org })
        .await?;
    let d = found
        .filter(|d| d.person == who.email || who.must_manage().is_ok())
        .ok_or_else(|| ApiError::not_found("That document does not exist."))?;
    who.must_see(records, org, &d.person)
        .await
        .map_err(|_| ApiError::not_found("That document does not exist."))?;
    Ok(d)
}

/// Writes it when nobody else did meanwhile.
async fn keep(records: &Records, d: &mut Doc) -> ApiResult<()> {
    let before = d.version;
    d.version += 1;
    let done = if before == 0 {
        let same = doc! { "orgId": &d.org_id, "person": &d.person, "kind": &d.kind };
        let mut row = to_document(d).map_err(|e| ApiError::internal(&e))?;
        for key in ["orgId", "person", "kind"] {
            row.remove(key);
        }
        let all = coll(records, DOCUMENTS);
        let first = all.update_one(same, doc! { "$setOnInsert": row });
        first.upsert(true).await?.upserted_id.is_some()
    } else {
        let mine = doc! { "_id": &d.id, "orgId": &d.org_id, "version": before };
        rows(records).replace_one(mine, &*d).await?.matched_count == 1
    };
    if done {
        Ok(())
    } else {
        Err(ApiError::conflict(json!({ "version": before })))
    }
}

/// Puts it into the log, and tells other portals when the document itself changed.
async fn wrote(records: &Records, d: &Doc, by: &str, what: &str, text: &str) -> ApiResult<()> {
    let line = Line {
        org: &d.org_id,
        by,
        person: &d.person,
        document: &d.id,
        label: &d.label,
        what,
        text,
    };
    log::write(records, line).await?;
    if ["limit", "saw-number", "saw-file"].contains(&what) {
        return Ok(());
    }
    let values = json!({ "person": d.person, "kind": d.kind, "status": d.status });
    let data = json!({ "id": d.id, "title": d.label, "values": values });
    let told = Envelope::new(CHANGED, "admin", &d.org_id, by, 0, data);
    say(records, vec![told]).await
}

// ---- Reading ----

/// What is asked of somebody and where each of their documents stands.
pub async fn mine(records: &Records, org: &str, person: &str) -> ApiResult<Value> {
    let s = settings::of(records, org).await?;
    let today = records.today(org).await;
    let mut kept: HashMap<String, Doc> = HashMap::new();
    let theirs = doc! { "orgId": org, "person": person };
    let mut found = rows(records).find(theirs).await?;
    while found.advance().await? {
        let d = found.deserialize_current()?;
        kept.insert(d.kind.clone(), d);
    }
    let mut items = Vec::new();
    for k in &s.kinds {
        let own = kept.remove(&k.key);
        if k.on || own.is_some() {
            items.push(json!({ "kind": k, "document": own.map(|d| d.view(&today)) }));
        }
    }
    let used = log::sent_today(records, org, person).await?;
    let left = u64::from(s.per_day).saturating_sub(used);
    Ok(json!({ "intro": s.intro, "items": items, "left": left, "perDay": s.per_day }))
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Which {
    /// todo (waits for a decision), waiting (for the person) or done, or more of them with a comma between; left out, all.
    pub state: String,
    /// The key of a kind of document, or more of them with a comma between.
    pub kind: String,
    /// Part of the person's address.
    pub q: String,
    /// The whole address of one person.
    pub person: String,
    pub page: i64,
    /// 10, 25, 50 or 100; left out, 25.
    #[serde(rename = "pageSize")]
    pub page_size: i64,
}

/// The names people have here, by address.
async fn names(records: &Records, org: &str) -> ApiResult<HashMap<String, String>> {
    let all = records.all(org, people::PROFILES, &Map::new()).await?;
    let word = |v: &Map<String, Value>, k: &str| str_of(v, k).to_owned();
    let line = |v| (word(v, "email").to_lowercase(), word(v, "name"));
    Ok(all.iter().map(|p| line(&p.values)).collect())
}

/// One page for owners and admins: what waits longest first, else the newest.
pub async fn list(records: &Records, org: &str, who: &Caller, q: &Which) -> ApiResult<Value> {
    who.must_manage()?;
    let mut filter = doc! { "orgId": org };
    // A limited admin reads the documents of the people of their places only.
    let theirs = match &who.place {
        Some(place) => {
            Some(doc! { "person": { "$in": place.emails(records, org, &who.email).await? } })
        }
        None => None,
    };
    if let Some(theirs) = &theirs {
        filter.insert("$and", vec![theirs.clone()]);
    }
    let wanted: Vec<&str> = chosen(&q.state)
        .into_iter()
        .flat_map(|state| match state {
            "todo" => &["sent"][..],
            "waiting" => &WAITS_FOR_THEM,
            "done" => &["approved", "rejected", "withdrawn", "erased"],
            _ => &[],
        })
        .copied()
        .collect();
    if !wanted.is_empty() {
        filter.insert("status", doc! { "$in": wanted });
    }
    let kinds = chosen(&q.kind);
    if !kinds.is_empty() {
        filter.insert("kind", doc! { "$in": kinds });
    }
    let words: String = q.q.trim().chars().take(100).collect();
    if !words.is_empty() {
        let like = doc! { "$regex": literal(&words), "$options": "i" };
        filter.insert("person", like);
    }
    if !q.person.is_empty() {
        filter.insert("person", q.person.trim().to_lowercase());
    }
    let all = rows(records);
    let total = all.count_documents(filter.clone()).await?;
    let way = if q.state == "todo" { 1 } else { -1 };
    let (skip, size) = paged(q.page, q.page_size);
    let mut found = all
        .find(filter)
        .sort(doc! { "sentAt": way, "_id": 1 })
        .skip(skip)
        .limit(size)
        .await?;
    let today = records.today(org).await;
    let names = names(records, org).await?;
    let mut items = Vec::new();
    while found.advance().await? {
        let d = found.deserialize_current()?;
        let mut line = d.view(&today);
        line["name"] = json!(names.get(&d.person).map_or("", String::as_str));
        items.push(line);
    }
    let mut waiting = doc! { "orgId": org, "status": "sent" };
    if let Some(theirs) = theirs {
        waiting.extend(theirs);
    }
    let todo = all.count_documents(waiting).await?;
    Ok(json!({ "items": items, "total": total, "pageSize": size, "todo": todo }))
}

/// The same person in both names, whatever the order and the capitals; none when one is not known.
fn same_name(a: &str, b: &str) -> Option<bool> {
    let words = |t: &str| -> BTreeSet<String> {
        let all = t.split(|c: char| !c.is_alphanumeric());
        all.filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let (a, b) = (words(a), words(b));
    (!a.is_empty() && !b.is_empty()).then(|| a.is_subset(&b) || b.is_subset(&a))
}

/// Nobody decides about their own document, unless nobody else could.
async fn may_review(records: &Records, org: &str, who: &Caller, d: &Doc) -> ApiResult<()> {
    who.must_manage()?;
    let what = "review your own document";
    tenancy::not_your_own(&records.db, org, &who.email, &d.person, what).await
}

pub async fn detail(records: &Records, org: &str, who: &Caller, id: &str) -> ApiResult<Value> {
    let d = open(records, org, who, "_id", id).await?;
    let mut out = d.view(&records.today(org).await);
    let name = names(records, org).await?.remove(&d.person);
    let name = name.unwrap_or_default();
    out["sameName"] = json!(same_name(&d.name_on, &name));
    out["name"] = json!(name);
    out["canReview"] = json!(may_review(records, org, who, &d).await.is_ok());
    // Who looked at it is for those who answer for it.
    out["history"] = if who.must_manage().is_ok() {
        json!(log::of(records, &d.id).await?)
    } else {
        json!([])
    };
    Ok(out)
}

/// The full number, for the person and those who review it. The log says who saw it.
pub async fn number(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    who: &Caller,
    id: &str,
) -> ApiResult<String> {
    let d = open(records, org, who, "_id", id).await?;
    let sealed = d.sealed.as_ref();
    let sealed = sealed.ok_or_else(|| ApiError::not_found("The full number is not kept."))?;
    let number = sealer
        .open_bytes(&sealed.bytes, &d.place())
        .map_err(|e| ApiError::internal(&e))?;
    wrote(records, &d, &who.email, "saw-number", "").await?;
    Ok(String::from_utf8_lossy(&number).into_owned())
}

pub async fn file(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    who: &Caller,
    id: &str,
) -> ApiResult<Response> {
    let d = open(records, org, who, "files.id", id).await?;
    let held = d.files.iter().find(|f| f.id == id);
    let held = held.ok_or_else(|| ApiError::not_found("That file does not exist."))?;
    let bytes = files::read(records, sealer, id).await?;
    wrote(records, &d, &who.email, "saw-file", "").await?;
    Ok(made(&held.name, &held.mime, bytes))
}

// ---- Asking ----

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase")]
pub struct Ask {
    /// The addresses of up to 50 members, or people of a partner.
    pub people: Vec<String>,
    /// The keys of the kinds of document.
    pub kinds: Vec<String>,
    /// What they read in the email.
    pub note: String,
    /// The day it is needed by, YYYY-MM-DD; may be left out.
    pub due_on: String,
}

fn too_long(text: &str, max: usize) -> bool {
    text.chars().count() > max
}

/// Who can have documents here: for a member whether they can open this portal, for somebody of a partner no.
async fn known(records: &Records, org: &str) -> ApiResult<HashMap<String, bool>> {
    let partners = records.all(org, partners::MODULE, &Map::new()).await?;
    let outside = partners.iter().flat_map(|p| emails_of(&p.values));
    let mut all: HashMap<String, bool> = outside.map(|e| (e, false)).collect();
    for m in tenancy::members(&records.db, org).await? {
        let opens = m.role != "member" || m.portals.iter().any(|p| p == "admin");
        all.insert(m.email, opens);
    }
    Ok(all)
}

/// Asks people for documents. Somebody who sent one already, or whose document is approved, is not asked again.
pub async fn ask(records: &Records, org: &str, who: &Caller, input: &Ask) -> ApiResult<Value> {
    who.must_manage()?;
    let s = settings::of(records, org).await?;
    let today = records.today(org).await;
    let (note, due) = (input.note.trim(), input.due_on.trim());
    let mut wrong = FieldErrors::new();
    let people = input.people.iter().map(|e| e.trim().to_lowercase());
    let people: BTreeSet<String> = people.filter(|e| !e.is_empty()).collect();
    let known = known(records, org).await?;
    if people.is_empty() || people.len() > 50 {
        wrong.insert("people".into(), "Choose from 1 to 50 people.".into());
    } else if let Some(e) = people.iter().find(|e| !known.contains_key(*e)) {
        let m = format!("{e} is not a member, and does not work for a partner.");
        wrong.insert("people".into(), m);
    }
    if too_long(note, 1000) {
        wrong.insert("note".into(), "Use at most 1000 characters.".into());
    }
    if !due.is_empty() && (parse_date(due).is_none() || due < today.as_str()) {
        wrong.insert("dueOn".into(), "Choose today or a later day.".into());
    }
    let kinds: Vec<_> = input.kinds.iter().filter_map(|k| s.kind(k).ok()).collect();
    if kinds.is_empty() || kinds.len() != input.kinds.len() {
        let m = "Choose documents that are switched on.";
        wrong.insert("kinds".into(), m.into());
    }
    if !wrong.is_empty() {
        return Err(invalid(wrong));
    }
    for person in &people {
        who.must_change(records, org, person).await?;
    }
    let name = tenancy::org_name(&records.db, org).await?;
    let (mut asked, mut skipped) = (0, Vec::new());
    for person in &people {
        let mut labels = Vec::new();
        for kind in &kinds {
            let d = of_kind(records, org, person, &kind.key).await?;
            let mut d = d.unwrap_or_else(|| Doc::new(org, person, kind));
            let why = match d.status.as_str() {
                "sent" => Some("It waits for your decision."),
                "approved" if !d.expired(&today) => Some("It is approved already."),
                _ => None,
            };
            if let Some(why) = why {
                skipped.push(json!({ "person": person, "label": kind.label, "why": why }));
                continue;
            }
            d.label.clone_from(&kind.label);
            d.status = "asked".into();
            d.note = note.into();
            d.due_on = due.into();
            d.asked_by.clone_from(&who.email);
            keep(records, &mut d).await?;
            wrote(records, &d, &who.email, "asked", note).await?;
            labels.push(kind.label.as_str());
        }
        if labels.is_empty() {
            continue;
        }
        asked += labels.len();
        let mut body = paragraph(&format!("{name} asks you for: {}.", labels.join(", ")));
        if !note.is_empty() {
            body += &paragraph(note);
        }
        if !due.is_empty() {
            body += &paragraph(&format!("Please send it by {due}."));
        }
        body += &if known[person] {
            button("Send your documents", &page(org))
        } else {
            let by = people::address(&who.email);
            let m = format!("Please do not send it by email. {by} tells you how to hand it over.");
            paragraph(&m)
        };
        let subject = format!("{name} needs a document from you");
        mail(records, org, &who.email, person, &subject, body).await?;
    }
    Ok(json!({ "asked": asked, "skipped": skipped }))
}

fn page(org: &str) -> String {
    format!("{}/o/{org}/identity", portal_url("admin"))
}

async fn mail(
    records: &Records,
    org: &str,
    by: &str,
    to: &str,
    subject: &str,
    body: String,
) -> ApiResult<()> {
    let letter = Letter {
        to,
        category: "transactional",
        subject,
        body,
    };
    mails::send(records, org, by, letter).await
}

// ---- Sending ----

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sent {
    /// Somebody else, whose document the team adds for them; empty, the caller.
    person: String,
    kind: String,
    number: String,
    name_on: String,
    expires_on: String,
    files: Vec<String>,
}

/// What was sent as it is kept, the number without spaces, or what is wrong with it.
fn checked(input: &Sent, kind: &settings::Kind, today: &str) -> ApiResult<String> {
    let mut wrong = FieldErrors::new();
    let number = if kind.number == "none" {
        Ok(String::new())
    } else {
        kind.clean(&input.number)
    };
    let number = number.unwrap_or_else(|why| {
        wrong.insert("number".into(), why);
        String::new()
    });
    let name = input.name_on.trim();
    if name.is_empty() || too_long(name, 120) {
        let m = "Enter the name as it is on the document.";
        wrong.insert("nameOn".into(), m.into());
    }
    let ends = input.expires_on.trim();
    if kind.expires && (parse_date(ends).is_none() || ends < today) {
        let m = "Enter the day it ends. A document that has ended is not taken.";
        wrong.insert("expiresOn".into(), m.into());
    }
    if input.files.len() > 5 || (kind.file && input.files.is_empty()) {
        let m = "Add from 1 to 5 pictures or PDF files.";
        wrong.insert("files".into(), m.into());
    }
    if wrong.is_empty() {
        Ok(number)
    } else {
        Err(invalid(wrong))
    }
}

/// Keeps what somebody sent, instead of what they sent before.
pub async fn send(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    who: &Caller,
    input: &Sent,
) -> ApiResult<Value> {
    let other = input.person.trim().to_lowercase();
    let for_them = !other.is_empty() && other != who.email;
    let person = if for_them { other } else { who.email.clone() };
    if for_them {
        who.must_manage()?;
        if !known(records, org).await?.contains_key(&person) {
            let m = "Choose a member, or somebody who works for a partner.";
            return Err(one("person", m));
        }
    }
    let s = settings::of(records, org).await?;
    let kind = s.kind(&input.kind)?;
    let today = records.today(org).await;
    let kept = of_kind(records, org, &person, &kind.key).await?;
    let mut d = kept.unwrap_or_else(|| Doc::new(org, &person, kind));
    if let Some(why) = d.closed(&today) {
        return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, why));
    }
    let number = checked(input, kind, &today)?;
    if !for_them && log::sent_today(records, org, &person).await? >= u64::from(s.per_day) {
        wrote(records, &d, &who.email, "limit", "").await?;
        let m = format!(
            "You can send {} documents a day. Try again tomorrow.",
            s.per_day
        );
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, m));
    }
    let added = files::attach(records, org, &who.email, &input.files).await?;
    let old = d.empty();
    d.files.clone_from(&added);
    d.label.clone_from(&kind.label);
    if !number.is_empty() {
        // Never more than half of a short number.
        let hidden = number.len() - (number.len() / 2).min(4);
        d.masked = mask(&number[hidden..]);
    }
    if kind.number == "full" {
        let sealed = sealer.seal_bytes(number.as_bytes(), &d.place());
        d.sealed = Some(Binary {
            subtype: BinarySubtype::Generic,
            bytes: sealed.map_err(|e| ApiError::internal(&e))?,
        });
    }
    d.name_on = input.name_on.trim().into();
    if kind.expires {
        d.expires_on = input.expires_on.trim().into();
    }
    d.status = "sent".into();
    d.sent_by.clone_from(&who.email);
    d.sent_at = Some(DateTime::now());
    d.reason.clear();
    d.reviewed_by.clear();
    d.reviewed_at = None;
    if let Err(e) = keep(records, &mut d).await {
        files::release(records, &added).await?;
        return Err(e);
    }
    files::erase(records, &old).await?;
    wrote(records, &d, &who.email, "sent", "").await?;
    Ok(d.view(&today))
}

// ---- Deciding ----

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Act {
    /// approve, reject, again (ask for it once more), erase (the number and files, for good) or withdraw (the person
    /// takes it back).
    pub action: String,
    /// Why: the person reads it. Needed to reject, ask again and erase.
    pub text: String,
    /// As read: it fails when the document changed meanwhile. 0 takes it as it is now.
    pub version: i64,
}

/// Where an action brings a document, or why it cannot be done with it.
fn next(d: &Doc, action: &str) -> ApiResult<&'static str> {
    let sent = d.status == "sent";
    let decided = ["approved", "rejected"].contains(&d.status.as_str());
    match action {
        "withdraw" if sent => Ok("withdrawn"),
        "approve" if sent => Ok("approved"),
        "reject" if sent => Ok("rejected"),
        "again" if sent || decided => Ok("again"),
        "erase" if d.sent_at.is_some() => Ok("erased"),
        "withdraw" | "approve" | "reject" => Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "There is nothing to decide: it was not sent, or it is decided.",
        )),
        _ => Err(one("action", "This cannot be done with this document.")),
    }
}

pub async fn act(
    records: &Records,
    org: &str,
    who: &Caller,
    id: &str,
    input: &Act,
) -> ApiResult<Value> {
    let mut d = open(records, org, who, "_id", id).await?;
    if input.version != 0 && input.version != d.version {
        return Err(ApiError::conflict(json!({ "version": d.version })));
    }
    let text = input.text.trim();
    if too_long(text, 1000) {
        return Err(one("text", "Use at most 1000 characters."));
    }
    let own = input.action == "withdraw";
    if own && d.person != who.email {
        return Err(ApiError::forbidden("Only the person takes it back."));
    }
    if !own {
        may_review(records, org, who, &d).await?;
    }
    let status = next(&d, &input.action)?;
    if !own && status != "approved" && text.is_empty() {
        return Err(one("text", "Say why, the person reads it."));
    }
    let old = if ["withdrawn", "erased"].contains(&status) {
        d.sent_at = None;
        d.empty()
    } else {
        Vec::new()
    };
    d.status = status.into();
    if !own {
        d.reason = text.into();
        d.reviewed_by.clone_from(&who.email);
        d.reviewed_at = Some(DateTime::now());
    }
    keep(records, &mut d).await?;
    files::erase(records, &old).await?;
    let did = if own { "withdrew" } else { status };
    wrote(records, &d, &who.email, did, text).await?;
    if !own {
        decided(records, org, who, &d).await?;
    }
    detail(records, org, who, id).await
}

/// Tells the person what was decided.
async fn decided(records: &Records, org: &str, who: &Caller, d: &Doc) -> ApiResult<()> {
    let what = match d.status.as_str() {
        "approved" => "is approved. There is nothing left to do",
        "rejected" => "was not accepted",
        "again" => "has to be sent once more",
        _ => "was erased: the number and the files are gone",
    };
    let name = tenancy::org_name(&records.db, org).await?;
    let first = format!("Your document for {name} ({}) {what}.", d.label);
    let mut body = paragraph(&first);
    if !d.reason.is_empty() {
        body += &paragraph(&d.reason);
    }
    if d.status == "again" {
        body += &button("Open your documents", &page(org));
    }
    let subject = format!("News about your document: {}", d.label);
    mail(records, org, &who.email, &d.person, &subject, body).await
}

/// They sign in with another address now. A kind the new address has already stays with the old one.
pub async fn rename(records: &Records, org: &str, from: &str, to: &str) -> ApiResult<()> {
    let there = doc! { "orgId": org, "person": to };
    let has = rows(records).distinct("kind", there).await?;
    let theirs = doc! { "orgId": org, "person": from, "kind": { "$nin": has } };
    let set = doc! { "$set": { "person": to } };
    let moved = coll(records, DOCUMENTS).update_many(theirs, set).await?;
    if moved.modified_count == 0 {
        return Ok(());
    }
    log::rename(records, org, from, to).await?;
    let line = Line {
        org,
        by: to,
        person: to,
        document: "",
        label: "",
        what: "moved",
        text: from,
    };
    log::write(records, line).await
}

/// For an AI app: without any number, and without the names on documents and files.
pub fn for_tool(mut one: Value) -> Value {
    let files = one["files"].as_array().map_or(0, Vec::len);
    if let Some(o) = one.as_object_mut() {
        for key in ["number", "full", "nameOn"] {
            o.remove(key);
        }
        o.insert("files".into(), json!(files));
    }
    one
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_names_by_their_words() {
        assert_eq!(same_name("RAO, Asha", "Asha Rao"), Some(true));
        assert_eq!(same_name("Asha K. Rao", "Asha Rao"), Some(true));
        assert_eq!(same_name("Ravi Rao", "Asha Rao"), Some(false));
        assert_eq!(same_name("Asha", " "), None);
    }
}
