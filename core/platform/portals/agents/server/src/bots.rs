//! Bots and the numbers they answer on: what people may save, the checks before a bot goes live, copies, and the
//! numbers Integrations tells about.

use crate::engine::stop_bot;
use crate::flow::{self, Graph, Issue};
use crate::store::{self, Changes, iso, now_ms, text, yes};
use crate::templates::{self, Template};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const MODULE: &str = "bots";
/// What a person sets on a bot; its status has its own switch.
const SETTABLE: [&str; 9] = [
    "name",
    "description",
    "keywords",
    "match",
    "interrupts",
    "numbers",
    "testMode",
    "testContacts",
    "takeoverHours",
];
const CONTACTS_MAX: usize = 20;

pub async fn one(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, MODULE, id)
        .await?
        .filter(|b| b.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("No such bot."))
}

fn wrong(field: &str, message: impl Into<String>) -> ApiError {
    let mut errors = FieldErrors::new();
    errors.insert(field.into(), message.into());
    ApiError::invalid(errors)
}

/// What keeps a bot from going live: its drawing, its settings and the templates it sends.
pub async fn problems(
    records: &Records,
    org: &str,
    values: &Map<String, Value>,
    graph: &Graph,
) -> ApiResult<Vec<Issue>> {
    Ok(issues(values, graph, &templates::all(records, org).await?))
}

fn issues(values: &Map<String, Value>, graph: &Graph, known: &[Template]) -> Vec<Issue> {
    let whole = |message: &str| Issue {
        node: None,
        message: message.into(),
    };
    let mut out = Vec::new();
    if store::tags(values, "numbers").next().is_none() {
        out.push(whole("Choose at least one number it answers on"));
    }
    if yes(values, "testMode") && store::tags(values, "testContacts").next().is_none() {
        out.push(whole("Add a test contact, or turn test mode off"));
    }
    out.extend(flow::validate(graph));
    out.extend(templates::issues(known, graph));
    out
}

/// The settings a person sent, checked: only those a bot has, phone numbers in E.164, known business numbers.
async fn settings(
    records: &Records,
    org: &str,
    input: &Map<String, Value>,
    current: &Map<String, Value>,
) -> ApiResult<Map<String, Value>> {
    let mut errors = FieldErrors::new();
    for key in input.keys() {
        if !SETTABLE.contains(&key.as_str()) {
            errors.insert(key.clone(), "Unknown field.".into());
        }
    }
    let mut values = current.clone();
    values.extend(input.clone());
    let mut phones = Vec::new();
    for t in store::tags(&values, "testContacts") {
        match flow::phone(t, true) {
            Some(p) if !phones.contains(&p) => phones.push(p),
            Some(_) => {}
            None => {
                errors.insert(
                    "testContacts".into(),
                    format!("Write {t} with its country code, like +91 98765 43210."),
                );
            }
        }
    }
    if phones.len() > CONTACTS_MAX {
        errors.insert(
            "testContacts".into(),
            "Use at most 20 test contacts.".into(),
        );
    }
    if values
        .get("takeoverHours")
        .and_then(Value::as_f64)
        .is_some_and(|h| !(0.0..=168.0).contains(&h))
    {
        errors.insert("takeoverHours".into(), "Use 0 to 168 hours.".into());
    }
    for n in store::tags(&values, "numbers") {
        if !store::tags(current, "numbers").any(|was| was == n)
            && store::one_by(records, org, "numbers", "number", n)
                .await?
                .is_none()
        {
            errors.insert("numbers".into(), format!("{n} is not a connected number."));
        }
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    values.insert("testContacts".into(), json!(phones));
    Ok(values)
}

async fn update(
    records: &Records,
    org: &str,
    id: &str,
    values: &Map<String, Value>,
    version: i64,
    actor: &Actor,
) -> ApiResult<RecordView> {
    match records
        .update(org, MODULE, id, values, version, actor)
        .await?
    {
        Outcome::Done(r) => Ok(r),
        Outcome::NotFound => Err(ApiError::not_found("No such bot.")),
        Outcome::Conflict(r) => Err(ApiError::conflict(r.json())),
    }
}

/// Every bot with what it did: runs, how many go on now, the last one, and how many problems keep it from going live.
pub async fn list(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let bots = records.all(org, MODULE, &Map::new()).await?;
    let when = |status: Document| doc! { "$sum": { "$cond": [status, 1, 0] } };
    let rows: Vec<Document> = store::runs(records)
        .aggregate([
            doc! { "$match": { "orgId": org } },
            doc! { "$group": {
                "_id": "$bot", "runs": { "$sum": 1 }, "last": { "$max": "$startedAt" },
                "active": when(doc! { "$in": ["$status", store::ACTIVE.to_vec()] }),
                "failed": when(doc! { "$eq": ["$status", "failed"] }),
            } },
        ])
        .await?
        .try_collect()
        .await?;
    let stats: HashMap<&str, &Document> = rows
        .iter()
        .filter_map(|d| Some((d.get_str("_id").ok()?, d)))
        .collect();
    let known = templates::all(records, org).await?;
    let mut out = Vec::new();
    for b in &bots {
        let graph = store::graph(records, org, &b.id).await?;
        let s = stats.get(b.id.as_str());
        let count = |k: &str| s.and_then(|d| d.get_i32(k).ok()).unwrap_or(0);
        let mut row = b.json();
        row["stats"] = json!({
            "runs": count("runs"), "active": count("active"), "failed": count("failed"),
            "lastAt": s.and_then(|d| d.get_i64("last").ok()).and_then(iso),
        });
        row["published"] = published(b);
        row["issues"] = json!(issues(&b.values, &graph, &known).len());
        out.push(row);
    }
    Ok(out)
}

/// The version customers talk with: its number and since when. A bot that went live before versions were counted has
/// its first one.
fn published(bot: &RecordView) -> Value {
    let counted = bot.values.get("publishedVersion").and_then(Value::as_i64);
    let live = text(&bot.values, "status") == "live";
    match counted.or(live.then_some(1)) {
        Some(n) => json!({ "version": n, "at": bot.values.get("publishedAt") }),
        None => Value::Null,
    }
}

/// A bot as people work on it: the published one with its unpublished changes over it.
struct Working {
    /// As customers have it.
    bot: RecordView,
    values: Map<String, Value>,
    graph: Graph,
    changes: Option<Changes>,
}

impl Working {
    async fn load(records: &Records, org: &str, id: &str) -> ApiResult<Self> {
        let bot = one(records, org, id).await?;
        let mut values = bot.values.clone();
        let changes = if text(&bot.values, "draftAt").is_empty() {
            None
        } else {
            store::changes(records, org, id).await?
        };
        let graph = match &changes {
            Some(c) => {
                values.extend(c.values());
                c.graph()
            }
            None => store::graph(records, org, id).await?,
        };
        Ok(Self {
            bot,
            values,
            graph,
            changes,
        })
    }

    fn json(&self, issues: &[Issue]) -> Value {
        let mut bot = self.bot.json();
        bot["values"] = json!(self.values);
        let draft = self
            .changes
            .as_ref()
            .map(|c| json!({ "at": self.bot.values.get("draftAt"), "by": c.by }));
        json!({ "bot": bot, "graph": self.graph, "issues": issues, "published": published(&self.bot), "draft": draft })
    }
}

/// A bot with its steps and what is wrong with it, with the changes that are not published yet.
pub async fn read(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let w = Working::load(records, org, id).await?;
    let found = problems(records, org, &w.values, &w.graph).await?;
    Ok(w.json(&found))
}

/// The steps as people work on them.
pub async fn drawn(records: &Records, org: &str, id: &str) -> ApiResult<Graph> {
    Ok(Working::load(records, org, id).await?.graph)
}

/// A drawing with problems may be saved, one that is too large may not.
fn sized(graph: &Graph) -> ApiResult<()> {
    if graph.nodes.len() > flow::MAX_NODES
        || graph.edges.len() > 1000
        || graph.text().len() > 500_000
    {
        return Err(wrong(
            "graph",
            format!("A bot has at most {} steps.", flow::MAX_NODES),
        ));
    }
    Ok(())
}

/// A new bot: a draft with a small conversation to start from, or the steps that came with it.
pub async fn create(
    records: &Records,
    org: &str,
    input: &Map<String, Value>,
    graph: Option<Graph>,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let graph = graph.unwrap_or_else(flow::starter);
    sized(&graph)?;
    let mut values = settings(records, org, input, &Map::new()).await?;
    values.insert("status".into(), json!("draft"));
    let bot = records.create(org, MODULE, &values, None, actor).await?;
    store::save_graph(records, org, &bot.id, &graph).await?;
    Ok(bot)
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveInput {
    /// The bot's version you read; a save of an older one is refused.
    pub version: i64,
    /// The settings to change: name, description, keywords, match (contains or exact), interrupts, numbers, testMode,
    /// testContacts, takeoverHours.
    #[serde(default)]
    pub values: Map<String, Value>,
    /// The steps: { nodes: [{ id, kind, x, y, config }], edges: [{ from, exit, to }] }. Left out, they stay.
    #[serde(default)]
    #[schemars(with = "Option<Value>")]
    pub graph: Option<Graph>,
}

/// Saves a bot. What is live stays as it is: its changes wait until they are published. A bot that answers nobody is
/// changed at once.
pub async fn save(
    records: &Records,
    org: &str,
    id: &str,
    input: SaveInput,
    actor: &Actor,
) -> ApiResult<Value> {
    let w = Working::load(records, org, id).await?;
    let mut values = settings(records, org, &input.values, &w.values).await?;
    let graph = input.graph.unwrap_or(w.graph);
    sized(&graph)?;
    if text(&w.bot.values, "status") == "live" || w.changes.is_some() {
        // Only what differs, so a change of the published bot elsewhere (its numbers) is not taken back.
        let own: Map<String, Value> = SETTABLE
            .iter()
            .filter(|k| values.get(**k) != w.bot.values.get(**k))
            .map(|k| ((*k).to_owned(), values.get(*k).cloned().unwrap_or_default()))
            .collect();
        let mut record = w.bot.values.clone();
        record.insert("draftAt".into(), json!(iso(now_ms())));
        // It went live before versions were counted.
        if text(&record, "publishedAt").is_empty() {
            count_version(&mut record, &Value::Null);
        }
        update(records, org, id, &record, input.version, actor).await?;
        let changes = Changes::new(&own, &graph, &actor.email);
        store::save_changes(records, org, id, &changes).await?;
        return read(records, org, id).await;
    }
    // It is a new version when it goes live.
    values.insert("publishedAt".into(), Value::Null);
    let saved = update(records, org, id, &values, input.version, actor).await?;
    store::save_graph(records, org, id, &graph).await?;
    unlink(records, org, &saved, actor).await?;
    read(records, org, id).await
}

fn has_problems(found: &[Issue], message: &str) -> ApiError {
    let mut e = ApiError::new(axum::http::StatusCode::UNPROCESSABLE_ENTITY, message);
    e.extra = Some(("issues", json!(found)));
    e
}

/// Counts a new version from now.
fn count_version(values: &mut Map<String, Value>, was: &Value) {
    let next = was["version"].as_i64().unwrap_or(0) + 1;
    values.insert("publishedVersion".into(), json!(next));
    values.insert("publishedAt".into(), json!(iso(now_ms())));
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VersionInput {
    /// The bot's version you read; when somebody changed the bot since, nothing happens.
    pub version: i64,
}

/// Gives the changes of a bot to its customers. Conversations that go on keep the steps they started with.
pub async fn publish(
    records: &Records,
    org: &str,
    id: &str,
    input: &VersionInput,
    actor: &Actor,
) -> ApiResult<Value> {
    let w = Working::load(records, org, id).await?;
    let Some(changes) = &w.changes else {
        return Err(nothing());
    };
    // Checked again: a number may be gone since.
    let mut values = settings(records, org, &changes.values(), &w.bot.values).await?;
    let found = problems(records, org, &values, &w.graph).await?;
    if !found.is_empty() {
        return Err(has_problems(
            &found,
            "Fix the bot's problems before you publish it.",
        ));
    }
    count_version(&mut values, &published(&w.bot));
    values.insert("draftAt".into(), Value::Null);
    let saved = update(records, org, id, &values, input.version, actor).await?;
    store::save_graph(records, org, id, &w.graph).await?;
    store::drop_changes(records, org, id).await?;
    unlink(records, org, &saved, actor).await?;
    read(records, org, id).await
}

fn nothing() -> ApiError {
    ApiError::new(
        axum::http::StatusCode::CONFLICT,
        "Everything is published already.",
    )
}

/// Throws the unpublished changes away: the bot is again as its customers have it.
pub async fn discard(
    records: &Records,
    org: &str,
    id: &str,
    input: &VersionInput,
    actor: &Actor,
) -> ApiResult<Value> {
    let bot = one(records, org, id).await?;
    if text(&bot.values, "draftAt").is_empty() {
        return Err(nothing());
    }
    let mut values = bot.values.clone();
    values.insert("draftAt".into(), Value::Null);
    update(records, org, id, &values, input.version, actor).await?;
    store::drop_changes(records, org, id).await?;
    read(records, org, id).await
}

/// A bot that does not answer on a number any more is not its default bot either.
async fn unlink(records: &Records, org: &str, bot: &RecordView, actor: &Actor) -> ApiResult<()> {
    for n in records.all(org, "numbers", &Map::new()).await? {
        let number = text(&n.values, "number");
        let gone =
            bot.deleted_at.is_some() || !store::tags(&bot.values, "numbers").any(|x| x == number);
        if gone && text(&n.values, "defaultBot") == bot.id {
            store::change(records, org, "numbers", &n.id, actor, |v| {
                v.insert("defaultBot".into(), Value::Null);
                true
            })
            .await?;
        }
    }
    Ok(())
}

/// Switches a bot on, off or back to a draft. Switching on needs a bot without problems, and is a new version when the
/// bot was changed since the last one. Unpublished changes stay unpublished.
pub async fn set_status(
    records: &Records,
    org: &str,
    id: &str,
    status: &str,
    actor: &Actor,
) -> ApiResult<RecordView> {
    if !["draft", "live", "paused"].contains(&status) {
        return Err(wrong("status", "Pick draft, live or paused."));
    }
    let bot = one(records, org, id).await?;
    if status == "live" {
        let graph = store::graph(records, org, id).await?;
        let found = problems(records, org, &bot.values, &graph).await?;
        if !found.is_empty() {
            return Err(has_problems(
                &found,
                "Fix the bot's problems before it goes live.",
            ));
        }
    }
    if text(&bot.values, "status") == status {
        return Ok(bot);
    }
    let mut values = bot.values.clone();
    values.insert("status".into(), json!(status));
    if status == "live" && text(&values, "publishedAt").is_empty() {
        count_version(&mut values, &published(&bot));
    }
    let saved = update(records, org, id, &values, bot.version, actor).await?;
    if status != "live" {
        stop_bot(records, org, id, "The bot was paused").await?;
    }
    Ok(saved)
}

/// A draft with the same steps, those not published yet too. It has no numbers, so two bots never answer the same message by accident.
pub async fn duplicate(
    records: &Records,
    org: &str,
    id: &str,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let w = Working::load(records, org, id).await?;
    let all = records.all(org, MODULE, &Map::new()).await?;
    let base = flow::cut(text(&w.values, "name"), 180);
    let mut name = format!("{base} (copy)");
    let mut count = 1;
    while all.iter().any(|b| text(&b.values, "name") == name) {
        count += 1;
        name = format!("{base} (copy {count})");
    }
    let mut values = w.values.clone();
    for k in ["publishedVersion", "publishedAt", "draftAt"] {
        values.remove(k);
    }
    values.insert("name".into(), json!(name));
    values.insert("status".into(), json!("draft"));
    values.insert("numbers".into(), json!([]));
    let copy = records.create(org, MODULE, &values, None, actor).await?;
    store::save_graph(records, org, &copy.id, &w.graph).await?;
    Ok(copy)
}

pub async fn delete(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<()> {
    let bot = one(records, org, id).await?;
    let Outcome::Done(gone) = records
        .set_deleted(org, MODULE, id, true, Some(bot.version), actor)
        .await?
    else {
        return Err(ApiError::conflict(bot.json()));
    };
    store::drop_changes(records, org, id).await?;
    stop_bot(records, org, id, "The bot was deleted").await?;
    unlink(records, org, &gone, actor).await
}

// ---- Numbers ----

/// Every number with the bots that answer on it and its chats.
pub async fn numbers(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let bots = records.all(org, MODULE, &Map::new()).await?;
    let mut out = Vec::new();
    for n in records.all(org, "numbers", &Map::new()).await? {
        let number = text(&n.values, "number").to_owned();
        let linked: Vec<Value> = bots
            .iter()
            .filter(|b| store::tags(&b.values, "numbers").any(|x| x == number))
            .map(|b| {
                json!({ "id": b.id, "name": text(&b.values, "name"), "status": text(&b.values, "status"),
                    "testMode": yes(&b.values, "testMode"), "keywords": store::tags(&b.values, "keywords").collect::<Vec<_>>() })
            })
            .collect();
        let chats = store::chats(records)
            .count_documents(doc! { "orgId": org, "number": &number })
            .await?;
        let mut row = n.json();
        row["bots"] = json!(linked);
        row["chats"] = json!(chats);
        out.push(row);
    }
    Ok(out)
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkInput {
    /// The ids of the bots that answer on the number.
    pub bots: Vec<String>,
    /// The bot that answers what no other bot takes; it must be one of `bots`.
    #[serde(default)]
    pub default_bot: Option<String>,
}

/// Which bots answer on a number, and which one by default. A live bot that would lose its last number is refused.
pub async fn link(
    records: &Records,
    org: &str,
    id: &str,
    input: &LinkInput,
    actor: &Actor,
) -> ApiResult<Value> {
    let found = records
        .get(org, "numbers", id)
        .await?
        .filter(|n| n.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("No such number."))?;
    let number = text(&found.values, "number").to_owned();
    let default = input.default_bot.clone().filter(|d| !d.is_empty());
    if default.as_ref().is_some_and(|d| !input.bots.contains(d)) {
        return Err(wrong(
            "defaultBot",
            "The default bot must be one of the number's bots.",
        ));
    }
    let bots = records.all(org, MODULE, &Map::new()).await?;
    if input.bots.iter().any(|b| !bots.iter().any(|x| x.id == *b)) {
        return Err(wrong("bots", "Choose existing bots."));
    }
    let has = |b: &RecordView| store::tags(&b.values, "numbers").any(|n| n == number);
    let orphan = bots.iter().find(|b| {
        has(b)
            && !input.bots.contains(&b.id)
            && text(&b.values, "status") == "live"
            && store::tags(&b.values, "numbers").count() == 1
    });
    if let Some(b) = orphan {
        return Err(wrong(
            "bots",
            format!(
                "{} is live and answers only on this number. Pause it first.",
                text(&b.values, "name")
            ),
        ));
    }
    for b in bots.iter().filter(|b| has(b) != input.bots.contains(&b.id)) {
        store::change(records, org, MODULE, &b.id, actor, |v| {
            let mut all: Vec<String> = store::tags(v, "numbers").map(str::to_owned).collect();
            if all.contains(&number) {
                all.retain(|n| *n != number);
            } else {
                all.push(number.clone());
            }
            v.insert("numbers".into(), json!(all));
            true
        })
        .await?;
    }
    store::change(records, org, "numbers", id, actor, |v| {
        let same = text(v, "defaultBot") == default.as_deref().unwrap_or_default();
        v.insert("defaultBot".into(), json!(default));
        !same
    })
    .await?;
    let all = numbers(records, org).await?;
    Ok(all.into_iter().find(|n| n["id"] == id).unwrap_or_default())
}

/// What stands for a number: itself, or its connection when the provider does not tell the number.
pub fn number_of(values: &Map<String, Value>) -> Option<String> {
    flow::phone(text(values, "number"), false)
        .or_else(|| Some(text(values, "connection").to_owned()).filter(|c| !c.is_empty()))
}

/// Integrations added, changed or removed a number. A removed one stays, switched off, with its bots.
pub async fn on_number(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let told = ev.data["values"].as_object().unwrap_or(&empty);
    let Some(number) = number_of(told).filter(|_| text(told, "channel") == "whatsapp") else {
        return Ok(());
    };
    let org = &ev.org_id;
    let connection = text(told, "connection").to_owned();
    let active = yes(told, "active") && !ev.kind.ends_with(".deleted");
    let actor = Actor::person("integrations@events");
    // A connection that moved to another number leaves the old one.
    let mine: Vec<Document> = records
        .coll("numbers")
        .find(doc! { "orgId": org, "values.connection": &connection, "deletedAt": Bson::Null })
        .await?
        .try_collect()
        .await?;
    for old in mine.iter().map(RecordView::from_doc) {
        if text(&old.values, "number") != number {
            store::change(records, org, "numbers", &old.id, &actor, |v| {
                let was = yes(v, "active");
                v.insert("active".into(), json!(false));
                was
            })
            .await?;
        }
    }
    let label: String = text(told, "label").chars().take(200).collect();
    let provider = text(told, "provider");
    let Some(n) = store::one_by(records, org, "numbers", "number", &number).await? else {
        if active {
            let values = json!({ "number": number, "label": label, "connection": connection, "provider": provider, "active": true });
            add_number(records, org, &values).await?;
        }
        return Ok(());
    };
    store::change(records, org, "numbers", &n.id, &actor, |v| {
        // Two connections may hold one number: the one that works counts.
        if !active && yes(v, "active") && text(v, "connection") != connection {
            return false;
        }
        let before = v.clone();
        v.insert("label".into(), json!(label));
        v.insert("connection".into(), json!(connection));
        v.insert("provider".into(), json!(provider));
        v.insert("active".into(), json!(active));
        *v != before
    })
    .await?;
    Ok(())
}

pub async fn add_number(records: &Records, org: &str, values: &Value) -> ApiResult<RecordView> {
    let values = values.as_object().cloned().unwrap_or_default();
    let actor = Actor::person("integrations@events");
    records.create(org, "numbers", &values, None, &actor).await
}
