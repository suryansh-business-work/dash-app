//! The WhatsApp templates as the provider has them. Integrations reads them from the provider and publishes every
//! one; the definition's reactions keep a copy here, so the composer can offer the approved ones with their
//! variables and a preview. [`crate::whatsapp`] writes and deletes templates at the provider.

use crate::rules::{self, text};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const MODULE: &str = "whatsapp-catalogue";
pub const DELETED: &str = "integrations.templates.deleted";
const MOST: i64 = 500;

/// The provider no longer has a template: it leaves the list.
pub async fn forget(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let id = ev.data["id"].as_str().unwrap_or_default();
    let source = format!("integrations.templates:{id}");
    if let Some(mine) = records.find_by_source(&ev.org_id, MODULE, &source).await? {
        let actor = Actor::person("integrations@communications");
        records
            .set_deleted(&ev.org_id, MODULE, &mine.id, true, None, &actor)
            .await?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Button {
    pub text: String,
    /// reply, url or phone.
    pub kind: &'static str,
    pub value: String,
}

/// A template's buttons, however the provider writes them.
pub fn buttons(raw: &str) -> Vec<Button> {
    let list: Vec<Map<String, Value>> = serde_json::from_str(raw).unwrap_or_default();
    list.iter()
        .filter_map(|b| {
            let first = |keys: &[&str]| {
                keys.iter()
                    .map(|k| text(b, k))
                    .find(|v| !v.is_empty())
                    .unwrap_or_default()
            };
            let kind = first(&["type", "kind"]).to_lowercase();
            let (kind, value) = if kind.contains("url") {
                ("url", first(&["url", "value"]))
            } else if kind.contains("phone") {
                ("phone", first(&["phone_number", "phone", "value"]))
            } else {
                ("reply", String::new())
            };
            let label = first(&["text", "title"]);
            (!label.is_empty()).then_some(Button {
                text: label,
                kind,
                value,
            })
        })
        .collect()
}

/// The names of the values a template needs, in the order the provider wants them.
pub fn variables(values: &Map<String, Value>) -> Vec<String> {
    let named: Vec<String> = text(values, "variableNames")
        .split(',')
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .collect();
    if !named.is_empty() {
        return named;
    }
    let mut used = rules::detect_variables(&text(values, "body"));
    used.sort_by_key(|k| k.parse::<u32>().unwrap_or(u32::MAX));
    if !used.is_empty() {
        return used;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = rules::number(values, "variables").unwrap_or(0.0).min(50.0) as usize;
    (1..=count).map(|n| n.to_string()).collect()
}

/// One template as the pages and the composer read it.
fn view(r: &RecordView) -> Value {
    let t = |k: &str| text(&r.values, k);
    json!({
        "id": r.id, "name": t("name"), "language": t("language"), "category": t("category"), "status": t("status"),
        "reason": t("reason"), "header": t("header"), "headerText": t("headerText"), "body": t("body"),
        "footer": t("footer"), "buttons": buttons(&t("buttons")), "variables": variables(&r.values),
        "connection": t("connectionName"), "provider": t("provider"), "updatedAt": r.updated_at,
    })
}

#[derive(Debug, Default, Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct CatalogueQuery {
    /// approved, pending, rejected, paused, disabled or other; empty for all.
    pub status: String,
    /// Words in the name or the text.
    pub search: String,
}

/// The templates by name, with how many there are of each approval.
pub async fn list(records: &Records, org: &str, q: &CatalogueQuery) -> ApiResult<Value> {
    let mut filter = doc! { "orgId": org, "deletedAt": Bson::Null };
    let words = q.search.trim();
    if !words.is_empty() {
        let like = doc! { "$regex": regex::escape(words), "$options": "i" };
        filter.insert(
            "$or",
            vec![
                doc! { "values.name": like.clone() },
                doc! { "values.body": like },
            ],
        );
    }
    let coll = records.coll(MODULE);
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    let mut groups = coll
        .aggregate([
            doc! { "$match": filter.clone() },
            doc! { "$group": { "_id": "$values.status", "n": { "$sum": 1_i64 } } },
        ])
        .await?;
    while groups.advance().await? {
        let g: Document = groups.deserialize_current()?;
        counts.insert(
            g.get_str("_id").unwrap_or("other").to_owned(),
            g.get_i64("n").unwrap_or(0),
        );
    }
    if !q.status.is_empty() {
        filter.insert("values.status", &q.status);
    }
    let mut rows = coll
        .find(filter)
        .sort(doc! { "values.name": 1, "values.language": 1, "_id": 1 })
        .limit(MOST)
        .await?;
    let mut items = Vec::new();
    while rows.advance().await? {
        items.push(view(&RecordView::from_doc(&rows.deserialize_current()?)));
    }
    Ok(json!({ "items": items, "counts": counts }))
}

pub async fn get(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, MODULE, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("The provider no longer has this template."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_buttons_of_every_provider() {
        let raw = r#"[{"type":"URL","text":"Track","url":"https://x.com/{{1}}"},{"type":"PHONE_NUMBER","text":"Call","phone_number":"+911"},
            {"type":"QUICK_REPLY","text":"Yes"},{"kind":"url","text":"Open","value":"https://x.com"},{"type":"URL"}]"#;
        let all = buttons(raw);
        let kinds: Vec<(&str, &str)> = all.iter().map(|b| (b.kind, b.value.as_str())).collect();
        assert_eq!(
            kinds,
            [
                ("url", "https://x.com/{{1}}"),
                ("phone", "+911"),
                ("reply", ""),
                ("url", "https://x.com")
            ]
        );
        assert!(buttons("not json").is_empty());
    }

    #[test]
    fn names_the_values_it_needs() {
        let v = |x: Value| variables(x.as_object().unwrap());
        assert_eq!(
            v(json!({ "variableNames": "name, date" })),
            ["name", "date"]
        );
        assert_eq!(v(json!({ "body": "{{2}} {{1}} {{10}}" })), ["1", "2", "10"]);
        assert_eq!(v(json!({ "variables": 2 })), ["1", "2"]);
        assert!(v(json!({ "body": "Hi" })).is_empty());
    }
}
