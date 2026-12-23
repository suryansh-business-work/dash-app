//! The queue: each request as the Client portal told it, with what the team did about it here. What the person wrote
//! is theirs, what the team wrote is ours, and both are shown together by time. A decision made here stands, whatever
//! is heard later.

use super::{CASES, PAGES, coll, settings};
use crate::partners;
use crate::people::Caller;
use crate::routes::str_of;
use mongodb::bson::{Bson, DateTime, doc, to_document};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::mcp::schemars;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::stamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const PAGE: i64 = 25;
pub const DECIDED: [&str; 3] = ["approved", "declined", "withdrawn"];
/// What waits for the team.
pub const TO_DO: [&str; 2] = ["open", "in-review"];
/// An application was sent.
pub const SUBMITTED: &str = "admin.partner-applications.created";
const DAY: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    /// them or team.
    pub from: String,
    pub by: String,
    pub text: String,
    pub at: String,
}

/// Something that happened to a case.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub at: String,
    /// Empty for the person outside.
    pub by: String,
    pub did: String,
    pub text: String,
}

impl Step {
    pub fn new(by: &str, did: &str, text: &str) -> Self {
        Self {
            at: stamp(DateTime::now()),
            by: by.into(),
            did: did.into(),
            text: text.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Case {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    /// The request as the person sent it.
    pub sent: BTreeMap<String, String>,
    pub theirs: Vec<Line>,
    pub ours: Vec<Line>,
    pub kind: String,
    pub status: String,
    pub email: String,
    pub partner: String,
    /// Who of the team takes care of it.
    pub owner: String,
    pub note: String,
    /// The checks that are done: who ticked each.
    pub checks: BTreeMap<String, String>,
    pub reason: String,
    pub history: Vec<Step>,
    pub created_at: DateTime,
    /// Since when it waits for the team.
    pub since: DateTime,
    pub decided_at: Option<DateTime>,
    /// When the newest news about it was said, in milliseconds.
    pub heard: i64,
    pub version: i64,
}

/// What is kept of what the person sent; `answers` and `files` are JSON.
const SENT: [&str; 10] = [
    "number",
    "title",
    "name",
    "company",
    "phone",
    "about",
    "answers",
    "files",
    "consentAt",
    "consentText",
];

impl Case {
    pub fn sent(&self, key: &str) -> &str {
        self.sent.get(key).map_or("", String::as_str)
    }

    fn new(id: &str, org: &str, at: DateTime) -> Self {
        Self {
            id: id.into(),
            org_id: org.into(),
            sent: BTreeMap::new(),
            theirs: Vec::new(),
            ours: Vec::new(),
            kind: String::new(),
            status: String::new(),
            email: String::new(),
            partner: String::new(),
            owner: String::new(),
            note: String::new(),
            checks: BTreeMap::new(),
            reason: String::new(),
            history: Vec::new(),
            created_at: at,
            since: at,
            decided_at: None,
            heard: 0,
            version: 0,
        }
    }

    pub fn waits(&self) -> bool {
        TO_DO.contains(&self.status.as_str())
    }
}

pub async fn find(records: &Records, org: &str, id: &str) -> ApiResult<Option<Case>> {
    let mine = doc! { "_id": id, "orgId": org };
    let kept = records.db.collection::<Case>(CASES);
    Ok(kept.find_one(mine).await?)
}

/// Writes the case; false when somebody else did meanwhile.
pub async fn keep(records: &Records, case: &mut Case) -> ApiResult<bool> {
    let mine = doc! { "_id": &case.id, "orgId": &case.org_id, "version": case.version };
    case.version += 1;
    let row = to_document(case).map_err(|e| ApiError::internal(&e))?;
    let rows = coll(records, CASES);
    if case.version == 1 {
        let first = rows.update_one(doc! { "_id": &case.id }, doc! { "$setOnInsert": row });
        return Ok(first.upsert(true).await?.upserted_id.is_some());
    }
    Ok(rows.replace_one(mine, row).await?.matched_count == 1)
}

// ---- What the Client portal tells ----

fn said_at(ev: &Envelope) -> DateTime {
    DateTime::parse_rfc3339_str(&ev.occurred_at).unwrap_or_else(|_| DateTime::now())
}

pub async fn hear(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let (Some(id), Some(values)) = (ev.data["id"].as_str(), ev.data["values"].as_object()) else {
        return Ok(());
    };
    if ev.kind.ends_with(".deleted") {
        return Ok(());
    }
    // Somebody of the team may be writing at the same moment: read it again then.
    for _ in 0..5 {
        let at = said_at(ev);
        let kept = find(records, &ev.org_id, id).await?;
        let mut case = kept.unwrap_or_else(|| Case::new(id, &ev.org_id, at));
        if case.heard > at.timestamp_millis() {
            return Ok(());
        }
        merge(&mut case, values, at);
        if keep(records, &mut case).await? {
            // The first time an application is heard of, the portals that follow the queue hear of it too.
            if case.version == 1 && case.kind == "application" {
                super::say(records, vec![submitted(&case)]).await?;
            }
            return Ok(());
        }
    }
    Err(ApiError::bad_request("This request kept changing."))
}

/// An application was sent: for a portal that tells the team (Support's alert rules).
fn submitted(case: &Case) -> Envelope {
    let name = case.sent("company");
    let name = if name.is_empty() {
        case.sent("name")
    } else {
        name
    };
    let values = json!({
        "application": case.sent("number"), "name": name, "contactName": case.sent("name"), "email": case.email,
        "phone": case.sent("phone"), "kind": case.sent("about"), "submittedAt": stamp(case.created_at),
    });
    let data = json!({ "id": case.id, "title": name, "values": values });
    Envelope::new(SUBMITTED, "admin", &case.org_id, "partners@admin", 0, data)
}
/// Takes over what the person did.
fn merge(case: &mut Case, values: &Map<String, Value>, at: DateTime) {
    let first = case.version == 0;
    let word = |k: &str| str_of(values, k).to_owned();
    for key in SENT {
        let text = match values.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(v @ Value::Array(_)) => v.to_string(),
            _ => String::new(),
        };
        case.sent.insert(key.into(), text);
    }
    case.kind = word("kind");
    case.email = word("email").to_lowercase();
    if case.partner.is_empty() {
        case.partner = word("partner");
    }
    let mut theirs: Vec<Line> = serde_json::from_str(&word("thread")).unwrap_or_default();
    theirs.retain(|l| l.from == "them");
    let wrote = theirs.len() > case.theirs.len();
    if wrote && !first {
        case.history.push(Step::new("", "wrote", ""));
    }
    case.theirs = theirs;
    case.heard = at.timestamp_millis();
    if first {
        case.status = word("status");
        case.history.push(Step::new("", "sent", ""));
        return;
    }
    let next = word("status");
    let back = match (case.status.as_str(), next.as_str()) {
        (now, "withdrawn") if !DECIDED.contains(&now) => {
            case.history.push(Step::new("", "withdrew", ""));
            case.decided_at = Some(at);
            true
        }
        ("waiting", "in-review") | ("closed", "open") => wrote,
        _ => false,
    };
    if back {
        case.status = next;
        case.since = at;
    }
}

// ---- Reading ----

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase")]
pub struct Which {
    /// application, document, service or support; left out, all.
    pub kind: String,
    /// todo (waits for the team), waiting (for the person's answer) or done; left out, all.
    pub state: String,
    /// Words in the title, name, company, email or number.
    pub q: String,
    pub page: i64,
}

fn states(state: &str) -> &'static [&'static str] {
    match state {
        "todo" => &TO_DO,
        "waiting" => &["waiting"],
        "done" => &["approved", "declined", "withdrawn", "closed"],
        _ => &[],
    }
}

/// The text with everything a pattern could mean taken literally.
pub fn literal(text: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || c.is_whitespace();
    text.chars()
        .flat_map(|c| (!plain(c)).then_some('\\').into_iter().chain([c]))
        .collect()
}

/// One page of the queue: what waits longest first, what is done newest first.
pub async fn list(records: &Records, org: &str, who: &Caller, q: &Which) -> ApiResult<Value> {
    who.must_manage()?;
    let mut filter = doc! { "orgId": org };
    if !q.kind.is_empty() {
        filter.insert("kind", &q.kind);
    }
    let wanted = states(&q.state);
    if !wanted.is_empty() {
        filter.insert("status", doc! { "$in": wanted.to_vec() });
    }
    let words: String = q.q.trim().chars().take(100).collect();
    if !words.is_empty() {
        let like = doc! { "$regex": literal(&words), "$options": "i" };
        let keys = [
            "sent.title",
            "sent.name",
            "sent.company",
            "sent.number",
            "email",
        ];
        let any: Vec<Bson> = keys
            .iter()
            .map(|k| doc! { *k: like.clone() }.into())
            .collect();
        filter.insert("$or", any);
    }
    let rows = records.db.collection::<Case>(CASES);
    let total = rows.count_documents(filter.clone()).await?;
    let sort = if q.state == "todo" {
        doc! { "since": 1 }
    } else {
        doc! { "createdAt": -1 }
    };
    let skip = u64::try_from(q.page.clamp(1, 10_000) - 1).unwrap_or(0) * PAGE.unsigned_abs();
    let mut found = rows.find(filter).sort(sort).skip(skip).limit(PAGE).await?;
    let late = settings::of(records, org).await?.answer_days * DAY;
    let mut items = Vec::new();
    while found.advance().await? {
        items.push(line(&found.deserialize_current()?, late));
    }
    let mut todo = Map::new();
    for kind in ["application", "document", "service", "support"] {
        let waits = doc! { "orgId": org, "kind": kind, "status": { "$in": TO_DO.to_vec() } };
        todo.insert(kind.into(), json!(rows.count_documents(waits).await?));
    }
    Ok(json!({ "items": items, "total": total, "pageSize": PAGE, "todo": todo }))
}

pub fn is_late(case: &Case, after: i64) -> bool {
    case.waits() && DateTime::now().timestamp_millis() - case.since.timestamp_millis() > after
}

fn line(c: &Case, late: i64) -> Value {
    let mut out = json!({
        "id": c.id, "version": c.version, "kind": c.kind, "status": c.status, "email": c.email, "partner": c.partner, "owner": c.owner,
        "createdAt": stamp(c.created_at), "since": stamp(c.since), "decidedAt": c.decided_at.map(stamp), "late": is_late(c, late),
    });
    for key in ["number", "title", "name", "company", "about"] {
        out[key] = json!(c.sent(key));
    }
    out
}

/// The partners this may be about already: the same name, or someone with this address.
async fn same(records: &Records, org: &str, case: &Case) -> ApiResult<Vec<Value>> {
    let all = records.all(org, partners::MODULE, &Map::new()).await?;
    let named = [case.sent("company"), case.sent("name")];
    let is = |p: &&RecordView| {
        let name = str_of(&p.values, "name").trim().to_lowercase();
        named
            .iter()
            .any(|n| !n.is_empty() && n.trim().to_lowercase() == name)
            || settings::emails(&p.values).contains(&case.email)
    };
    let short = |p: &RecordView| json!({ "id": p.id, "name": str_of(&p.values, "name"), "status": str_of(&p.values, "status") });
    Ok(all.iter().filter(is).take(5).map(short).collect())
}

pub async fn detail(records: &Records, org: &str, who: &Caller, id: &str) -> ApiResult<Value> {
    who.must_manage()?;
    let case = find(records, org, id).await?;
    let case = case.ok_or_else(|| ApiError::not_found("That request does not exist."))?;
    let s = settings::of(records, org).await?;
    let mut out = line(&case, s.answer_days * DAY);
    let mut thread: Vec<&Line> = case.theirs.iter().chain(&case.ours).collect();
    thread.sort_by(|a, b| a.at.cmp(&b.at));
    let parsed = |key: &str| serde_json::from_str::<Value>(case.sent(key)).unwrap_or(json!([]));
    out["thread"] = json!(thread);
    out["answers"] = parsed("answers");
    out["files"] = parsed("files");
    // The files stay in the portal that took them, which opens them for the organization's owners and admins.
    out["filesAt"] = json!(format!("{}/api/o/{org}/files/", portal_url(PAGES)));
    for key in ["phone", "consentAt", "consentText"] {
        out[key] = json!(case.sent(key));
    }
    out["note"] = json!(case.note);
    out["reason"] = json!(case.reason);
    out["history"] = json!(case.history);
    let checks = s.checklist.iter().map(|c| {
        json!({ "key": c.key, "label": c.label, "required": c.required, "by": case.checks.get(&c.key) })
    });
    out["checklist"] = if case.kind == "application" {
        checks.collect()
    } else {
        json!([])
    };
    let kinds = records.choices(org, partners::MODULE, "type");
    out["aboutLabel"] = json!(
        kinds
            .iter()
            .find(|(v, _)| v == case.sent("about"))
            .map(|(_, l)| l)
    );
    out["matches"] = json!(same(records, org, &case).await?);
    out["mine"] = json!(case.email == who.email);
    let others = doc! { "orgId": org, "email": &case.email, "_id": { "$ne": &case.id } };
    let rows = records.db.collection::<Case>(CASES);
    let mut found = rows
        .find(others)
        .sort(doc! { "createdAt": -1 })
        .limit(10)
        .await?;
    let mut before = Vec::new();
    while found.advance().await? {
        before.push(line(&found.deserialize_current()?, i64::MAX));
    }
    out["before"] = json!(before);
    Ok(out)
}
