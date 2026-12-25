//! The logs (messages, Slack, OTP, calls and their events): reading one by window, filters and sort with the count
//! of every status, deleting old rows, sending failed messages again, and one message's story from queued to read
//! with what to do about a failure.

use crate::{outbox, own_mailboxes, rules, secrets};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::def::{Dir, FieldType, Module};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{
    Actor, ListQuery, Outcome, PAGE_SIZES, RecordView, Records, module_of,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

/// The modules that are logs, and the field their tabs count.
const LOGS: [(&str, &str); 5] = [
    ("messages", "status"),
    ("slack-messages", "status"),
    ("otp-logs", "status"),
    ("calls", "status"),
    ("call-events", "level"),
];
/// Rows still on their way are never deleted.
const MOVING: [&str; 7] = [
    "scheduled",
    "queued",
    secrets::SENDING,
    "held",
    "initiated",
    "ringing",
    "in-progress",
];
/// How many rows one call deletes or sends again.
pub const BATCH: usize = 200;

fn tab_field(module: &str) -> ApiResult<&'static str> {
    LOGS.iter()
        .find(|(m, _)| *m == module)
        .map(|(_, f)| *f)
        .ok_or_else(|| ApiError::not_found("No such log."))
}

/// An instant of a query, as BSON.
fn instant(key: &str, raw: &str) -> ApiResult<Option<Bson>> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    rules::millis(raw.trim())
        .map(|ms| Some(Bson::DateTime(mongodb::bson::DateTime::from_millis(ms))))
        .ok_or_else(|| ApiError::bad_request(format!("{key} must be a date and time.")))
}

/// What to read: the engine's list query plus a window of `createdAt` and exact matches of text fields.
#[derive(Debug, Default)]
pub struct LogQuery {
    pub list: ListQuery,
    pub from: String,
    pub to: String,
    pub exact: Vec<(String, String)>,
}

impl LogQuery {
    pub fn from_params(q: &HashMap<String, String>) -> ApiResult<Self> {
        let get = |k: &str| q.get(k).cloned().unwrap_or_default();
        let mut exact: Vec<(String, String)> = q
            .iter()
            .filter_map(|(k, v)| Some((k.strip_prefix("eq.")?.to_owned(), v.clone())))
            .filter(|(_, v)| !v.is_empty())
            .collect();
        exact.sort();
        Ok(Self {
            list: portal_engine::http::list_query(q)?,
            from: get("from"),
            to: get("to"),
            exact,
        })
    }

    fn filter(&self, module: &Module, org: &str) -> ApiResult<Document> {
        let mut and = vec![Records::list_filter(module, org, &self.list)?];
        let mut window = Document::new();
        if let Some(from) = instant("from", &self.from)? {
            window.insert("$gte", from);
        }
        if let Some(to) = instant("to", &self.to)? {
            window.insert("$lt", to);
        }
        if !window.is_empty() {
            and.push(doc! { "createdAt": window });
        }
        for (key, value) in &self.exact {
            if !module.field(key).is_some_and(|f| f.kind == FieldType::Text) {
                return Err(ApiError::bad_request(format!("Cannot match {key}.")));
            }
            and.push(doc! { format!("values.{key}"): value });
        }
        Ok(doc! { "$and": and })
    }
}

fn sort_of(module: &Module, q: &ListQuery) -> ApiResult<Document> {
    let Some(field) = &q.sort else {
        return Ok(doc! { "createdAt": -1, "_id": -1 });
    };
    let n = if q.dir == Some(Dir::Asc) { 1 } else { -1 };
    if field == "createdAt" || field == "updatedAt" {
        return Ok(doc! { field: n, "_id": n });
    }
    if module.field(field).is_none() {
        return Err(ApiError::bad_request(format!("Cannot sort by {field}.")));
    }
    Ok(doc! { format!("values.{field}"): n, "_id": n })
}

pub async fn collect(mut cursor: mongodb::Cursor<Document>) -> ApiResult<Vec<Document>> {
    let mut out = Vec::new();
    while cursor.advance().await? {
        out.push(cursor.deserialize_current()?);
    }
    Ok(out)
}

/// One page of a log, with how many rows of the same query each tab (status) has.
pub async fn list(records: &Records, org: &str, module: &str, q: &LogQuery) -> ApiResult<Value> {
    let tab = tab_field(module)?;
    let def = records.def_for(org);
    let m = module_of(&def, module)?;
    if !PAGE_SIZES.contains(&q.list.page_size) {
        return Err(ApiError::bad_request("pageSize must be 10, 25, 50 or 100."));
    }
    let page = q.list.page.clamp(1, 10_000);
    let filter = q.filter(m, org)?;
    let coll = records.coll(module);
    let total = coll.count_documents(filter.clone()).await?;
    let rows = coll
        .find(filter)
        .sort(sort_of(m, &q.list)?)
        .skip((page - 1) * q.list.page_size.unsigned_abs())
        .limit(q.list.page_size)
        .await?;
    let mut items: Vec<RecordView> = collect(rows)
        .await?
        .iter()
        .map(RecordView::from_doc)
        .collect();
    records.with_refs(org, m, &mut items).await?;

    let mut whole = LogQuery {
        list: q.list.clone(),
        from: q.from.clone(),
        to: q.to.clone(),
        exact: q.exact.clone(),
    };
    whole.list.filters.retain(|(k, _)| k != tab);
    let groups = coll
        .aggregate([
            doc! { "$match": whole.filter(m, org)? },
            doc! { "$group": { "_id": format!("$values.{tab}"), "n": { "$sum": 1_i64 } } },
        ])
        .await?;
    let counts: BTreeMap<String, i64> = collect(groups)
        .await?
        .iter()
        .map(|g| {
            (
                g.get_str("_id").unwrap_or_default().to_owned(),
                g.get_i64("n").unwrap_or(0),
            )
        })
        .collect();
    Ok(
        json!({ "items": items, "total": total, "page": page, "pageSize": q.list.page_size, "counts": counts }),
    )
}

/// What to delete: the rows named, or every finished row older than a moment.
#[derive(Debug, Default, Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct DeleteInput {
    /// The rows to delete, at most 200.
    pub ids: Vec<String>,
    /// Or every row logged before this moment (RFC 3339, "2026-01-01T00:00:00Z").
    pub before: String,
    /// Messages only: just this channel (email, sms or whatsapp).
    pub channel: String,
}

/// Deletes up to [`BATCH`] rows (they can be restored like any record). Rows still on their way stay. `remaining`
/// says how many more the same call would delete.
pub async fn delete(
    records: &Records,
    org: &str,
    module: &str,
    b: &DeleteInput,
    actor: &Actor,
) -> ApiResult<Value> {
    let tab = tab_field(module)?;
    let mut filter = doc! { "orgId": org, "deletedAt": Bson::Null };
    if !b.ids.is_empty() {
        if b.ids.len() > BATCH {
            return Err(ApiError::bad_request(format!(
                "Delete at most {BATCH} rows at a time."
            )));
        }
        filter.insert("_id", doc! { "$in": &b.ids });
    } else if let Some(before) = instant("before", &b.before)? {
        filter.insert("createdAt", doc! { "$lt": before });
    } else {
        return Err(ApiError::bad_request(
            "Choose the rows to delete, or the moment before which everything goes.",
        ));
    }
    if module == "messages" && !b.channel.is_empty() {
        filter.insert("values.channel", &b.channel);
    }
    let asked = filter.clone();
    if tab == "status" {
        filter.insert("values.status", doc! { "$nin": MOVING.to_vec() });
    }
    let coll = records.coll(module);
    let all = coll.count_documents(filter.clone()).await?;
    let kept = coll.count_documents(asked).await?.saturating_sub(all);
    let batch = i64::try_from(BATCH).unwrap_or(i64::MAX);
    let rows = collect(
        coll.find(filter)
            .projection(doc! { "_id": 1 })
            .sort(doc! { "createdAt": 1 })
            .limit(batch)
            .await?,
    )
    .await?;
    let mut deleted = 0_u64;
    for r in rows {
        let id = r.get_str("_id").unwrap_or_default();
        if let Outcome::Done(_) = records
            .set_deleted(org, module, id, true, None, actor)
            .await?
        {
            deleted += 1;
        }
    }
    Ok(json!({ "deleted": deleted, "kept": kept, "remaining": all.saturating_sub(deleted) }))
}

/// Why a message cannot be sent again, or None when it can.
pub fn retry_block(values: &Map<String, Value>) -> Option<&'static str> {
    let status = rules::text(values, "status");
    if !matches!(status.as_str(), "failed" | "skipped" | "cancelled") {
        return Some("Only a failed, skipped or cancelled message can be sent again.");
    }
    if rules::text(values, "category") == "authentication" {
        return Some("A sign-in code is not sent again: ask for a new one.");
    }
    if let Some(why) = secrets::resend_block(values) {
        return Some(why);
    }
    let template_only =
        rules::text(values, "channel") != "email" && !rules::text(values, "template").is_empty();
    if rules::text(values, "body").is_empty() && !template_only {
        return Some("Nothing was rendered for this one, so there is nothing to send again.");
    }
    None
}

/// Sends failed and skipped messages again, at most [`BATCH`]; each id comes back with what became of it.
pub async fn retry(
    records: &Records,
    org: &str,
    ids: &[String],
    actor: &Actor,
) -> ApiResult<Value> {
    if ids.is_empty() || ids.len() > BATCH {
        return Err(ApiError::bad_request(format!(
            "Choose 1 to {BATCH} messages."
        )));
    }
    let (mut queued, mut held, mut items) = (0, 0, Vec::new());
    for id in ids {
        let (status, reason) = match records.get(org, "messages", id).await? {
            Some(m) if own_mailboxes::is_anothers(&m.values, &actor.email) => (
                "refused".to_owned(),
                "It went from somebody's own mailbox, so only they can send it again.".to_owned(),
            ),
            Some(m) if m.deleted_at.is_none() => match retry_block(&m.values) {
                Some(why) => ("refused".to_owned(), why.to_owned()),
                None => match outbox::requeue(records, org, &m, actor).await? {
                    Some(r) => (
                        rules::text(&r.values, "status"),
                        rules::text(&r.values, "error"),
                    ),
                    None => (
                        "refused".to_owned(),
                        "Someone changed this message meanwhile.".to_owned(),
                    ),
                },
            },
            _ => (
                "refused".to_owned(),
                "This message no longer exists.".to_owned(),
            ),
        };
        queued += usize::from(secrets::on_its_way(&status));
        held += usize::from(status == "held");
        items.push(json!({ "id": id, "status": status, "reason": reason }));
    }
    Ok(
        json!({ "queued": queued, "held": held, "refused": ids.len() - queued - held, "items": items }),
    )
}

/// Cancels messages that have not gone out, at most [`BATCH`]; each id comes back with what became of it.
pub async fn cancel(
    records: &Records,
    org: &str,
    ids: &[String],
    actor: &Actor,
) -> ApiResult<Value> {
    if ids.is_empty() || ids.len() > BATCH {
        return Err(ApiError::bad_request(format!(
            "Choose 1 to {BATCH} messages."
        )));
    }
    let (mut cancelled, mut items) = (0, Vec::new());
    for id in ids {
        let reason = match records.get(org, "messages", id).await? {
            Some(m) if m.deleted_at.is_none() => {
                let status = rules::text(&m.values, "status");
                if !outbox::STOPPABLE.contains(&status.as_str()) {
                    outbox::NOT_STOPPABLE
                } else if outbox::cancel(records, org, &m, actor).await?.is_some() {
                    ""
                } else {
                    "Someone changed this message meanwhile."
                }
            }
            _ => "This message no longer exists.",
        };
        cancelled += usize::from(reason.is_empty());
        let status = if reason.is_empty() {
            "cancelled"
        } else {
            "refused"
        };
        items.push(json!({ "id": id, "status": status, "reason": reason }));
    }
    Ok(json!({ "cancelled": cancelled, "refused": ids.len() - cancelled, "items": items }))
}

// ---- One message's story ----

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    pub state: &'static str,
    pub label: &'static str,
    /// When it happened; None for a step that did happen at an unknown time.
    pub at: Option<String>,
    pub detail: String,
}

/// The steps a message went through, in order.
pub fn timeline(values: &Map<String, Value>, created_at: &str) -> Vec<Step> {
    let at = |k: &str| Some(rules::text(values, k)).filter(|v| !v.is_empty());
    let status = rules::text(values, "status");
    let error = rules::text(values, "error");
    let step = |state, label, at, detail: &str| Step {
        state,
        label,
        at,
        detail: detail.to_owned(),
    };
    let mut out = vec![step("created", "Created", Some(created_at.to_owned()), "")];
    if let Some(t) = at("queuedAt") {
        out.push(step("queued", "Handed to Integrations", Some(t), ""));
    }
    match status.as_str() {
        "scheduled" => out.push(step("scheduled", "Waits for its time", at("sendAt"), "")),
        "queued" | secrets::SENDING if at("nextTryAt").is_some() => {
            out.push(step("retrying", "Trying again", at("nextTryAt"), &error));
        }
        "held" => out.push(step("held", "On hold", None, &error)),
        "skipped" => out.push(step("skipped", "Not sent on purpose", None, &error)),
        _ => {}
    }
    if let Some(t) = at("sentAt") {
        let provider = rules::text(values, "provider");
        out.push(step("sent", "Taken by the provider", Some(t), &provider));
    }
    if let Some(t) = at("deliveredAt") {
        out.push(step("delivered", "Delivered", Some(t), ""));
    }
    if let Some(t) = at("readAt") {
        out.push(step("read", "Read", Some(t), ""));
    }
    if status == "failed" {
        out.push(step("failed", "Failed", at("failedAt"), &error));
    }
    if status == "cancelled" {
        out.push(step("cancelled", "Cancelled before it went out", None, ""));
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Advice {
    pub code: &'static str,
    pub title: &'static str,
    pub advice: &'static str,
}

/// What a failure or skip means and what to do about it. The first entry whose words are all in the reason wins.
const ADVICE: [(&[&str], Advice); 13] = [
    (
        &["opted out"],
        Advice {
            code: "opted-out",
            title: "The person switched this off",
            advice: "Nothing to fix. They can switch it back on from their preferences.",
        },
    ),
    (
        &["weekly limit"],
        Advice {
            code: "weekly-limit",
            title: "The person got enough this week",
            advice: "Wait, or raise the weekly limit in Sending rules.",
        },
    ),
    (
        &["is paused"],
        Advice {
            code: "paused",
            title: "The channel is paused",
            advice: "Switch it back on in Sending rules.",
        },
    ),
    (
        &["daily limit"],
        Advice {
            code: "daily-limit",
            title: "The daily limit is reached",
            advice: "It goes out by itself when there is room, or raise the limit in Sending rules.",
        },
    ),
    (
        &["no default"],
        Advice {
            code: "no-connection",
            title: "No provider is connected",
            advice: "Connect one in Integrations and make it the default for this channel.",
        },
    ),
    (
        &["connection", "switched off"],
        Advice {
            code: "connection-off",
            title: "The provider connection is switched off",
            advice: "Switch it on in Integrations, then send again.",
        },
    ),
    (
        &["connection", "not working"],
        Advice {
            code: "connection-broken",
            title: "The provider connection is not working",
            advice: "Test and repair it in Integrations, then send again.",
        },
    ),
    (
        &["not shared"],
        Advice {
            code: "not-shared",
            title: "Communications may not use the connection",
            advice: "Share the connection with Communications in Integrations.",
        },
    ),
    (
        &["is not active"],
        Advice {
            code: "template-off",
            title: "The template is switched off",
            advice: "Switch the template on, then send again.",
        },
    ),
    (
        &["does not exist"],
        Advice {
            code: "template-missing",
            title: "The template does not exist",
            advice: "Create it, or correct the name that was asked for.",
        },
    ),
    (
        &["template"],
        Advice {
            code: "template-refused",
            title: "The provider refused the template",
            advice: "Check that the template is approved and that every variable has a value.",
        },
    ),
    (
        &["balance"],
        Advice {
            code: "no-balance",
            title: "The provider account has no balance",
            advice: "Top up the account with the provider, then send again.",
        },
    ),
    (
        &["recipient"],
        Advice {
            code: "bad-recipient",
            title: "The address or number is not usable",
            advice: "Correct it and send a new message.",
        },
    ),
];

pub fn explain(error: &str) -> Option<Advice> {
    let e = error.to_lowercase();
    if e.is_empty() {
        return None;
    }
    Some(
        ADVICE
            .iter()
            .find(|(words, _)| words.iter().all(|w| e.contains(w)))
            .map_or(
                Advice {
                    code: "provider",
                    title: "The provider refused it",
                    advice: "Read the reason below. If it looks temporary, send it again.",
                },
                |(_, a)| a.clone(),
            ),
    )
}

/// How long the message took from the queue to the provider, in milliseconds.
fn took(values: &Map<String, Value>) -> Option<i64> {
    let at = |key: &str| rules::millis(&rules::text(values, key));
    Some(at("sentAt")? - at("queuedAt")?).filter(|ms| *ms >= 0)
}

/// One message with its steps, how long it took, what its failure means, and whether it can be sent again.
pub async fn delivery(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let m = records
        .get(org, "messages", id)
        .await?
        .filter(|m| m.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("This message no longer exists."))?;
    let stopped = matches!(
        rules::text(&m.values, "status").as_str(),
        "failed" | "skipped" | "held"
    );
    Ok(json!({
        "timeline": timeline(&m.values, &m.created_at),
        "failure": if stopped { explain(&rules::text(&m.values, "error")) } else { None },
        "retryBlock": retry_block(&m.values),
        "hidden": secrets::note(&m.values),
        "tookMs": took(&m.values),
        "message": m,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: Value) -> Map<String, Value> {
        x.as_object().unwrap().clone()
    }

    #[test]
    fn explains_a_reason() {
        let code = |e: &str| explain(e).map(|a| a.code);
        assert_eq!(code(""), None);
        assert_eq!(code("Opted out of marketing email"), Some("opted-out"));
        assert_eq!(
            code("No default Email connection: choose one in Integrations."),
            Some("no-connection")
        );
        assert_eq!(
            code("The default SMS connection \"Main\" is not working: key"),
            Some("connection-broken")
        );
        assert_eq!(
            code("Template \"x\" does not exist"),
            Some("template-missing")
        );
        assert_eq!(
            code("(#132001) Template name does not match"),
            Some("template-refused")
        );
        assert_eq!(code("421 try later"), Some("provider"));
    }

    #[test]
    fn says_when_a_message_cannot_go_again() {
        let block = |x| retry_block(&v(x)).map(|b| b.split(' ').next().unwrap());
        assert_eq!(block(json!({ "status": "sent" })), Some("Only"));
        assert_eq!(
            block(json!({ "status": "failed", "category": "authentication", "body": "1" })),
            Some("A")
        );
        assert_eq!(
            block(json!({ "status": "failed", "channel": "email", "template": "x" })),
            Some("Nothing")
        );
        assert_eq!(
            block(json!({ "status": "failed", "channel": "whatsapp", "template": "x" })),
            None
        );
        assert_eq!(
            block(json!({ "status": "skipped", "channel": "sms", "body": "Hi" })),
            None
        );
    }

    #[test]
    fn measures_the_way_to_the_provider() {
        let took = |x| took(&v(x));
        let at = "2026-12-10T10:00:00.000Z";
        assert_eq!(
            took(json!({ "queuedAt": at, "sentAt": "2026-12-10T10:00:02.500Z" })),
            Some(2500)
        );
        assert_eq!(took(json!({ "queuedAt": at })), None);
        // The provider's clock may be behind ours.
        assert_eq!(
            took(json!({ "queuedAt": at, "sentAt": "2026-12-10T09:59:59.000Z" })),
            None
        );
    }

    #[test]
    fn tells_the_story_in_order() {
        let states = |x| {
            timeline(&v(x), "2026-12-01T00:00:00Z")
                .iter()
                .map(|s| s.state)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            states(
                json!({ "status": "read", "queuedAt": "a", "sentAt": "b", "deliveredAt": "c", "readAt": "d" })
            ),
            ["created", "queued", "sent", "delivered", "read"]
        );
        assert_eq!(
            states(json!({ "status": "failed", "queuedAt": "a", "error": "no" })),
            ["created", "queued", "failed"]
        );
        assert_eq!(states(json!({ "status": "held" })), ["created", "held"]);
        assert_eq!(
            states(json!({ "status": "scheduled", "sendAt": "z" })),
            ["created", "scheduled"]
        );
        assert_eq!(
            states(json!({ "status": "queued", "queuedAt": "a", "nextTryAt": "b" })),
            ["created", "queued", "retrying"]
        );
        assert_eq!(
            states(json!({ "status": "cancelled", "queuedAt": "a" })),
            ["created", "queued", "cancelled"]
        );
        assert_eq!(
            states(json!({ "status": "skipped" })),
            ["created", "skipped"]
        );
    }
}
