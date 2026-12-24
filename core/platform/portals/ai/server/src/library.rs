//! The prompt library beyond its records: what may be changed on a prompt an AI feature sends, the library page, one
//! prompt with its use, how often it is viewed, copied and opened, and a public page for a library prompt. Earlier
//! versions are in `versions`, the AI's reviews in `reviews`.

use crate::calls::{contains, expiring, in_days, page_of};
use crate::desk::{DAY_MS, Desk, bad_field, clash, obj, pick, refuse};
use crate::prompts::{extract_variables, missing, render};
use crate::stats::{self, Call, FeatureRow, estimate_tokens, prompt_edited};
use crate::util::{day_of, text, text_or};
use crate::versions::keep_version;
use mongodb::IndexModel;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::links::{NewLink, PageCtx, PublicPage};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

const EVENTS: &str = "_prompt_events";
const EVENTS_KEPT_DAYS: i64 = 400;
const SHARE: &str = "prompt";
pub const FEATURE_ADMINS: &str = "Only an owner or admin may change a prompt an AI feature sends.";

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let by_prompt = IndexModel::builder()
        .keys(doc! { "orgId": 1, "prompt": 1, "at": -1 })
        .build();
    records
        .db
        .collection::<Document>(EVENTS)
        .create_indexes([by_prompt, expiring()])
        .await?;
    Ok(())
}

/* ---------------------------------- rules --------------------------------- */

pub fn is_feature(v: &Map<String, Value>) -> bool {
    text_or(v, "kind") == "feature"
}

fn archived(v: &Map<String, Value>) -> bool {
    text_or(v, "status") == "deprecated"
}

/// The placeholders a feature fills in, which its prompt must therefore keep: those of its default text.
fn required(v: &Map<String, Value>) -> Vec<String> {
    if is_feature(v) {
        extract_variables(&text_or(v, "defaultPrompt"))
    } else {
        Vec::new()
    }
}

/// Holds a prompt about to be saved to the rules; `was` is the prompt as it is now.
fn check(was: Option<&Map<String, Value>>, values: &mut Map<String, Value>) -> ApiResult<()> {
    let default = was
        .filter(|v| is_feature(v))
        .and_then(|v| text(v, "defaultPrompt"));
    if let Some(d) = default {
        // What a feature started with is not the editor's to change: "Reset" must lead back to it.
        values.insert("defaultPrompt".into(), d.into());
    } else if is_feature(values) && text(values, "defaultPrompt").is_none() {
        let first = text_or(values, "prompt");
        values.insert("defaultPrompt".into(), first.into());
    }
    let has = extract_variables(&text_or(values, "prompt"));
    let lost: Vec<String> = required(values)
        .into_iter()
        .filter(|name| !has.contains(name))
        .map(|name| format!("{{{{{name}}}}}"))
        .collect();
    if lost.is_empty() {
        return Ok(());
    }
    Err(bad_field(
        "prompt",
        format!("Keep {}: the AI feature fills this in.", lost.join(", ")),
    ))
}

/// The rules for writes that do not come through this file: the record form, MCP, workflows.
/// Is this person a member of the organization who neither owns nor administers it?
pub async fn is_plain_member(records: &Records, org: &str, email: &str) -> ApiResult<bool> {
    let members = tenancy::members(&records.db, org).await?;
    Ok(members
        .iter()
        .any(|m| m.email.eq_ignore_ascii_case(email) && m.role == "member"))
}

pub async fn before_write(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    if draft.module != "prompts" {
        return Ok(());
    }
    let was = draft.current.as_ref().map(|c| c.values.clone());
    let feature = is_feature(&draft.values) || was.as_ref().is_some_and(is_feature);
    if feature && matches!(draft.via, Via::Api | Via::Workflow) {
        if is_plain_member(records, &draft.org, &draft.actor).await? {
            return Err(ApiError::forbidden(FEATURE_ADMINS));
        }
    }
    match (draft.kind, &draft.current) {
        (WriteKind::Create, _) => check(None, &mut draft.values),
        (WriteKind::Update, Some(current)) => {
            check(was.as_ref(), &mut draft.values)?;
            // A Note Taker prompt is the engine's prompt too: what a person writes here is what the next meeting sends.
            crate::notetaker::push_prompt(records, &draft.org, &draft.values, &draft.actor).await?;
            keep_version(records, &draft.org, current, &draft.values).await
        }
        (WriteKind::Delete, _) if feature => Err(refuse(
            "An AI feature sends this prompt. Archive it instead of deleting it.",
        )),
        _ => Ok(()),
    }
}

/* --------------------------------- changing ------------------------------- */

impl Desk {
    pub async fn prompt(&self) -> ApiResult<RecordView> {
        self.one("prompts", "prompt").await
    }

    /// Change a prompt by the rules, keeping the version it was.
    pub async fn change_prompt(
        &self,
        current: &RecordView,
        changes: Map<String, Value>,
    ) -> ApiResult<RecordView> {
        if is_feature(&current.values) && !self.manages {
            return Err(ApiError::forbidden(FEATURE_ADMINS));
        }
        let mut values = current.values.clone();
        values.extend(changes);
        check(Some(&current.values), &mut values)?;
        crate::notetaker::push_prompt(&self.records, &self.org, &values, &self.email).await?;
        keep_version(&self.records, &self.org, current, &values).await?;
        self.patch("prompts", current, values).await
    }

    /// Back to the text the feature started with.
    pub async fn reset_prompt(&self) -> ApiResult<RecordView> {
        let p = self.prompt().await?;
        let default = text(&p.values, "defaultPrompt")
            .filter(|_| is_feature(&p.values))
            .ok_or_else(|| refuse("This prompt has no default text to go back to."))?;
        self.change_prompt(&p, obj(json!({ "prompt": default })))
            .await
    }

    /// Put a prompt away, or bring it back: an archived prompt is off every other list and its public page is closed.
    pub async fn archive_prompt(&self, away: bool) -> ApiResult<RecordView> {
        let p = self.prompt().await?;
        let status = if away { "deprecated" } else { "draft" };
        self.change_prompt(&p, obj(json!({ "status": status })))
            .await
    }

    /// A library prompt to start from: the same text under a new title, without the key features read.
    pub async fn duplicate_prompt(&self) -> ApiResult<RecordView> {
        let mut values = self.prompt().await?.values;
        for key in ["key", "defaultPrompt"] {
            values.remove(key);
        }
        let title: String = text_or(&values, "title").chars().take(190).collect();
        values.extend(obj(json!({
            "title": format!("{title} (copy)"), "kind": "library", "status": "draft", "owner": self.email,
        })));
        self.create("prompts", &values).await
    }
}

/* --------------------------------- reading -------------------------------- */

const ARCHIVED: &str = "deprecated";

/// The prompts of one tab of the library: feature, library, archived, or all that are not archived.
fn tab(org: &str, name: &str) -> Document {
    let mut f =
        doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": { "$ne": ARCHIVED } };
    match name {
        "archived" => {
            f.insert("values.status", ARCHIVED);
        }
        "feature" | "library" => {
            f.insert("values.kind", name);
        }
        _ => {}
    }
    f
}

fn library_filter(org: &str, q: &HashMap<String, String>) -> Document {
    let mut filter = tab(org, pick(q, "tab").unwrap_or("all"));
    for key in ["category", "role"] {
        if let Some(v) = pick(q, key) {
            filter.insert(format!("values.{key}"), v);
        }
    }
    if let Some(words) = pick(q, "q") {
        let like = contains(words);
        let any: Vec<Document> = ["title", "key", "description", "prompt", "tags"]
            .iter()
            .map(|k| doc! { format!("values.{k}"): like.clone() })
            .collect();
        filter.insert("$or", any);
    }
    filter
}

impl Desk {
    /// One page of the library, with how often each prompt was used and its score.
    pub async fn prompt_list(&self, q: &HashMap<String, String>) -> ApiResult<Value> {
        crate::notetaker::sync_prompts(&self.records, &self.org).await?;
        let coll = self.records.coll("prompts");
        let mut counts = Map::new();
        for name in ["feature", "library", "archived"] {
            let n = coll.count_documents(tab(&self.org, name)).await?;
            counts.insert(name.into(), n.into());
        }
        let filter = library_filter(&self.org, q);
        let total = coll.count_documents(filter.clone()).await?;
        let (page, size) = page_of(q);
        let sort = match pick(q, "sort") {
            Some("title") => doc! { "values.title": 1, "_id": 1 },
            _ => doc! { "updatedAt": -1, "_id": 1 },
        };
        let mut rows = coll
            .find(filter)
            .sort(sort)
            .skip(page.saturating_mul(size.unsigned_abs()))
            .limit(size)
            .await?;
        let mut found = Vec::new();
        while rows.advance().await? {
            found.push(RecordView::from_doc(&rows.deserialize_current()?));
        }
        let hits = self.hits(&found).await?;
        let reviews = self.reviews(&found).await?;
        let items: Vec<Value> = found
            .iter()
            .map(|p| {
                let mut row = self.prompt_row(p);
                row["hits"] = json!(hits.get(&p.id).copied().unwrap_or(0));
                row["score"] = json!(reviews.get(&p.id).map(|r| r.score));
                row
            })
            .collect();
        Ok(
            json!({ "items": items, "total": total, "page": page, "pageSize": size, "counts": counts }),
        )
    }

    fn prompt_row(&self, p: &RecordView) -> Value {
        let v = &p.values;
        let body = text_or(v, "prompt");
        json!({
            "id": p.id, "version": p.version, "title": text_or(v, "title"), "key": text(v, "key"),
            "kind": text_or(v, "kind"), "role": text_or(v, "role"), "category": text_or(v, "category"),
            "description": text_or(v, "description"), "model": text_or(v, "model"), "status": text_or(v, "status"),
            "owner": text(v, "owner"), "tags": v.get("tags").cloned().unwrap_or_else(|| json!([])),
            "prompt": body, "variables": extract_variables(&body), "tokens": estimate_tokens(&body),
            "edited": is_feature(v) && prompt_edited(v) == Some(true), "archived": archived(v),
            "updatedAt": p.updated_at, "updatedBy": p.updated_by,
            "canEdit": self.manages || !is_feature(v),
        })
    }

    /// One prompt with everything about it; what it cost is for admins.
    pub async fn prompt_detail(&self, days: Option<f64>) -> ApiResult<Value> {
        let p = self.prompt().await?;
        let one = std::slice::from_ref(&p);
        let w = self.window(days).await?;
        let mut out = self.prompt_row(&p);
        out["required"] = json!(required(&p.values));
        out["defaultPrompt"] = json!(text(&p.values, "defaultPrompt"));
        out["hits"] = json!(self.hits(one).await?.get(&p.id).copied().unwrap_or(0));
        out["review"] = json!(self.reviews(one).await?.remove(&p.id));
        out["rangeDays"] = json!(w.days);
        if self.manages {
            let (rows, calls) = self.feature_rows(&w).await?;
            let sends = |f: &&FeatureRow| f.prompts.iter().any(|x| x.id == p.id);
            let features: Vec<&FeatureRow> = rows.iter().filter(sends).collect();
            let mine: Vec<&Call> = calls
                .iter()
                .filter(|c| {
                    c.prompt.as_ref() == Some(&p.id)
                        || features.iter().any(|f| c.feature.as_deref() == Some(&f.id))
                })
                .collect();
            out["features"] = json!(features);
            out["totals"] = json!(stats::totals(&mine));
            out["usage"] = json!(w.daily(&mine));
        }
        Ok(out)
    }

    /// The prompt filled in with sample values.
    pub async fn preview_prompt(&self, vars: &BTreeMap<String, String>) -> ApiResult<Value> {
        let body = text_or(&self.prompt().await?.values, "prompt");
        let rendered = render(&body, vars);
        Ok(json!({
            "variables": extract_variables(&body),
            "missing": missing(&body, vars),
            "rendered": rendered,
            "tokens": estimate_tokens(&rendered),
        }))
    }
}

/* ---------------------------------- hits ---------------------------------- */

/// What somebody does with a prompt.
const ACTIONS: [&str; 5] = ["view", "copy", "open", "share-view", "share-copy"];
/// Where a prompt is opened.
const TARGETS: [&str; 5] = ["chatgpt", "claude", "gemini", "perplexity", "other"];

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct EventInput {
    pub action: String,
    pub target: String,
}

/// Counts one use of a prompt.
async fn note_event(
    records: &Records,
    org: &str,
    prompt: &str,
    person: &str,
    e: &EventInput,
) -> ApiResult<()> {
    if !ACTIONS.contains(&e.action.as_str()) {
        return Err(bad_field("action", "This action is not known."));
    }
    let target = TARGETS.iter().find(|t| **t == e.target);
    let row = doc! {
        "orgId": org, "prompt": prompt, "person": person, "action": &e.action,
        "target": target.copied(), "at": DateTime::now(), "expireAt": in_days(EVENTS_KEPT_DAYS),
    };
    records
        .db
        .collection::<Document>(EVENTS)
        .insert_one(row)
        .await?;
    Ok(())
}

/// A tally as a list, the biggest first.
fn ranked(tally: Option<&BTreeMap<String, u64>>) -> Vec<Value> {
    let mut list: Vec<(&String, &u64)> = tally.into_iter().flatten().collect();
    list.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    list.into_iter()
        .take(20)
        .map(|(k, n)| json!({ "key": k, "count": n }))
        .collect()
}

impl Desk {
    pub async fn prompt_event(&self, e: &EventInput) -> ApiResult<Value> {
        let p = self.prompt().await?;
        note_event(&self.records, &self.org, &p.id, &self.email, e).await?;
        Ok(json!({ "ok": true }))
    }

    /// How often each of these prompts was used, as far back as that is kept.
    async fn hits(&self, prompts: &[RecordView]) -> ApiResult<HashMap<String, i64>> {
        let ids: Vec<&str> = prompts.iter().map(|p| p.id.as_str()).collect();
        let mut rows = self
            .records
            .db
            .collection::<Document>(EVENTS)
            .aggregate([
                doc! { "$match": { "orgId": &self.org, "prompt": { "$in": ids } } },
                doc! { "$group": { "_id": "$prompt", "n": { "$sum": 1_i64 } } },
            ])
            .await?;
        let mut out = HashMap::new();
        while rows.advance().await? {
            let d: Document = rows.deserialize_current()?;
            let id = d.get_str("_id").unwrap_or_default().to_owned();
            out.insert(id, d.get_i64("n").unwrap_or(0));
        }
        Ok(out)
    }

    /// Who views, copies and opens the prompt, per day and per place.
    pub async fn prompt_analytics(&self, days: Option<f64>) -> ApiResult<Value> {
        let p = self.prompt().await?;
        let w = self.window(days).await?;
        let offset = w.settings.utc_offset_minutes;
        // By action, target, person and day.
        let mut by: HashMap<&str, BTreeMap<String, u64>> = HashMap::new();
        let mut total = 0_u64;
        let since = DateTime::from_millis(w.since);
        let mut rows = self
            .records
            .db
            .collection::<Document>(EVENTS)
            .find(doc! { "orgId": &self.org, "prompt": &p.id, "at": { "$gte": since } })
            .limit(50_000)
            .await?;
        while rows.advance().await? {
            let d: Document = rows.deserialize_current()?;
            total += 1;
            let day = d
                .get_datetime("at")
                .map(|at| day_of(at.timestamp_millis(), offset))
                .unwrap_or_default();
            *by.entry("day").or_default().entry(day).or_default() += 1;
            for key in ["action", "target", "person"] {
                if let Some(v) = d.get_str(key).ok().filter(|v| !v.is_empty()) {
                    *by.entry(key).or_default().entry(v.to_owned()).or_default() += 1;
                }
            }
        }
        let per_day = |date: &str| {
            by.get("day")
                .and_then(|d| d.get(date))
                .copied()
                .unwrap_or(0)
        };
        let daily: Vec<Value> = stats::day_keys(w.since, w.now, offset)
            .into_iter()
            .map(|date| json!({ "count": per_day(&date), "date": date }))
            .collect();
        // Names of colleagues are for admins; everybody sees the numbers.
        let names = by.get("person").filter(|_| self.manages);
        Ok(json!({
            "rangeDays": w.days, "total": total, "daily": daily,
            "people": by.get("person").map_or(0, BTreeMap::len),
            "byAction": ranked(by.get("action")), "byTarget": ranked(by.get("target")), "byPerson": ranked(names),
        }))
    }
}

/* ------------------------------- public page ------------------------------ */

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct ShareInput {
    /// The link stops working after this many days; 0 or nothing: it works until it is revoked.
    pub days: u64,
}

impl Desk {
    /// A public link to a library prompt. What a feature sends is the organization's own and is never shared.
    pub async fn share_prompt(&self, input: &ShareInput) -> ApiResult<Value> {
        let p = self.prompt().await?;
        if is_feature(&p.values) {
            return Err(refuse(
                "A prompt an AI feature sends cannot be shared. Duplicate it and share the copy.",
            ));
        }
        if archived(&p.values) {
            return Err(clash("This prompt is archived. Bring it back first."));
        }
        let mut link = NewLink::new(SHARE, &p.id, &self.email);
        if input.days > 0 {
            let ms = input.days.min(365) * DAY_MS.unsigned_abs();
            link = link.expires_in(Duration::from_millis(ms));
        }
        Ok(json!(self.records.links().create(&self.org, link).await?))
    }
}

async fn shared(ctx: &PageCtx) -> ApiResult<RecordView> {
    ctx.records
        .get(&ctx.org, "prompts", &ctx.link.subject)
        .await?
        .filter(|p| p.deleted_at.is_none() && !archived(&p.values) && !is_feature(&p.values))
        .ok_or_else(|| ApiError::not_found("This prompt is no longer shared."))
}

/// What a stranger sees: the prompt itself, never who wrote it or how it is used.
pub fn public_page() -> PublicPage {
    PublicPage::new(SHARE, |ctx| async move {
        let p = shared(&ctx).await?;
        let seen = EventInput {
            action: "share-view".into(),
            target: String::new(),
        };
        note_event(&ctx.records, &ctx.org, &p.id, "", &seen).await?;
        let v = &p.values;
        let body = text_or(v, "prompt");
        Ok(json!({
            "title": text_or(v, "title"), "description": text_or(v, "description"),
            "category": text_or(v, "category"), "model": text_or(v, "model"),
            "variables": extract_variables(&body), "tokens": estimate_tokens(&body), "prompt": body,
        }))
    })
    .on_submit(|ctx, body| async move {
        let p = shared(&ctx).await?;
        let used = EventInput {
            action: "share-copy".into(),
            target: body["target"].as_str().unwrap_or_default().to_owned(),
        };
        note_event(&ctx.records, &ctx.org, &p.id, "", &used).await?;
        Ok(json!({ "ok": true }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feature(prompt: &str, default: &str) -> Map<String, Value> {
        obj(json!({ "kind": "feature", "prompt": prompt, "defaultPrompt": default }))
    }

    #[test]
    fn a_feature_prompt_keeps_its_placeholders_and_its_default() {
        let was = feature("Hi {{name}}", "Hi {{name}}");
        let mut lost = feature("Hello", "Hello");
        let e = check(Some(&was), &mut lost).unwrap_err();
        assert_eq!(
            e.extra.unwrap().1["prompt"],
            "Keep {{name}}: the AI feature fills this in."
        );
        let mut kept = feature("Dear {{ name }}", "something else");
        check(Some(&was), &mut kept).unwrap();
        assert_eq!(kept["defaultPrompt"], "Hi {{name}}");
        let mut new = obj(json!({ "kind": "feature", "prompt": "Sum up {{text}}" }));
        check(None, &mut new).unwrap();
        assert_eq!(new["defaultPrompt"], "Sum up {{text}}");
    }

    #[test]
    fn a_library_prompt_may_say_anything() {
        let was = obj(json!({ "kind": "library", "prompt": "Hi {{name}}" }));
        let mut new = obj(json!({ "kind": "library", "prompt": "Hi" }));
        check(Some(&was), &mut new).unwrap();
        assert!(!new.contains_key("defaultPrompt"));
        assert!(required(&new).is_empty());
    }
}
