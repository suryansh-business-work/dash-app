//! Filling the log without anybody reporting by hand. Every AI call a portal makes goes through the Integrations
//! portal, and every call of a person's own AI app through a portal's MCP server; both say so in events. From these
//! the AI portal writes its calls, learns which AI features exist, and tells people when an allowance is used up.

use crate::allowances;
use crate::assistant::help;
use crate::calls::{self, CallInput, Origin, TEXTS, in_days, moment, text_id, write_call};
use crate::desk::{limit_settings, obj, settings_values};
use crate::util::{flag, iso, now_ms, num, num_or0, text, text_or};
use crate::{inbound, prices, runs};
use mongodb::IndexModel;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Calls of people's own AI apps over MCP; they use the person's own subscription, so they cost nothing here.
pub const OWN_CALLS: &str = "_own_ai_calls";
const OWN_KEEP_DAYS: i64 = 190;
/// The longest prompt or answer kept.
const TEXT_MAX: usize = 20_000;
pub const BY: &str = "ai@events";
/// What a portal that starts asks for; Integrations needs the rules it enforces.
const SNAPSHOT: &str = "platform.snapshot.requested";
/// Every switch, limit and setting of one organization. Without an organization on the event itself, so it is in no
/// audit log and starts nothing: nobody changed anything.
const RULES: &str = "ai.rules.snapshot";
const RULE_MODULES: [&str; 3] = ["features", "limits", "limit-settings"];

pub fn bindings() -> Vec<String> {
    let mut all = [
        "integrations.deliveries.created",
        "integrations.ai-answers.created",
        "*.ai-requests.created",
        "*.mcp-calls.created",
        "*.definition.snapshot",
        runs::MAIL_IN,
        runs::book::ANSWER,
        SNAPSHOT,
    ]
    .map(str::to_owned)
    .to_vec();
    all.extend(prices::bindings());
    all.extend(inbound::bindings().map(str::to_owned));
    all
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let by_time = IndexModel::builder()
        .keys(doc! { "orgId": 1, "at": -1 })
        .build();
    records
        .db
        .collection::<Document>(OWN_CALLS)
        .create_indexes([by_time, calls::expiring()])
        .await?;
    Ok(())
}

pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let values = obj(ev.data["values"].clone());
    let done = match ev.kind.as_str() {
        SNAPSHOT if ev.source == "integrations" => tell_rules(records).await,
        runs::MAIL_IN => runs::mail_in(records, ev, &values).await,
        runs::book::ANSWER => runs::book::answered(records, ev).await,
        inbound::MESSAGE_IN => inbound::message_in(records, ev, &values).await,
        kind if kind.starts_with("integrations.templates.")
            || kind.starts_with("integrations.numbers.") =>
        {
            inbound::keep(records, ev, &values).await
        }
        "integrations.ai-models.created" | "integrations.ai-models.updated" => {
            prices::told(records, ev, &values).await
        }
        "ai.rate-cards.created" | "ai.rate-cards.updated" => {
            prices::price_again(records, &ev.org_id, &values).await
        }
        "integrations.deliveries.created" if text_or(&values, "channel") == "ai" => {
            delivered(records, ev, &values).await
        }
        "integrations.ai-answers.created" if !about_assistant(records, ev).await? => {
            let answer = [("answer", text_or(&values, "answer"))];
            keep_text(records, ev, ev.data["source"].as_str(), &answer).await
        }
        kind if kind.ends_with(".ai-requests.created")
            && !is_private(&text_or(&values, "feature")) =>
        {
            let source = ev.data["id"]
                .as_str()
                .map(|id| format!("{}.ai-requests:{id}", ev.source));
            let asked = ["system", "prompt"].map(|k| (k, text_or(&values, k)));
            keep_text(records, ev, source.as_deref(), &asked).await
        }
        kind if kind.ends_with(".mcp-calls.created") && !flag(&values, "operator", false) => {
            own_call(records, ev, &values).await
        }
        kind if kind.ends_with(".definition.snapshot") => help::told(records, ev).await,
        _ => Ok(()),
    };
    done.map_err(|e| e.message)
}

/// What people ask the assistant is theirs: its texts never go into the call log, whatever the organization keeps.
const ASSISTANT: &str = "assistant.";

/// Whether the words of this feature are the person's own (the assistant's chats, a meeting's transcript).
fn is_private(feature: &str) -> bool {
    feature.starts_with(ASSISTANT) || crate::notetaker::is_private(feature)
}

/// Is this the answer to a call of the assistant or of the note taker?
async fn about_assistant(records: &Records, ev: &Envelope) -> Result<bool, String> {
    let Some(id) = ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix("ai.ai-requests:"))
    else {
        return Ok(false);
    };
    let asked = records
        .db
        .collection::<Document>(portal_engine::ai::REQUESTS)
        .find_one(doc! { "_id": id })
        .await
        .map_err(|e| e.to_string())?;
    Ok(asked.is_some_and(|d| d.get_str("key").is_ok_and(is_private)))
}

/// Says every organization's switches and limits again, one event each.
async fn tell_rules(records: &Records) -> ApiResult<()> {
    // From before they are read: a change made meanwhile is newer than this.
    let at = iso(now_ms());
    let mut orgs: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for module in RULE_MODULES {
        let mut rows = records
            .coll(module)
            .find(doc! { "deletedAt": Bson::Null })
            .await?;
        while rows.advance().await? {
            let d = rows.deserialize_current()?;
            let r = RecordView::from_doc(&d);
            let rule = json!({ "module": module, "id": r.id, "values": r.values });
            let org = d.get_str("orgId").unwrap_or_default().to_owned();
            orgs.entry(org).or_default().push(rule);
        }
    }
    let said: Vec<Document> = orgs
        .into_iter()
        .map(|(org, rules)| {
            let data = json!({ "org": org, "at": at, "rules": rules });
            Envelope::new(RULES, "ai", "", "", 0, data).outbox_doc()
        })
        .collect();
    if records.events && !said.is_empty() {
        let outbox = records.db.collection::<Document>(OUTBOX);
        outbox.insert_many(said).await?;
        records.outbox_ready.notify_one();
    }
    Ok(())
}

/// Keeps the prompt or the answer of a call, when the organization asked for that.
async fn keep_text(
    records: &Records,
    ev: &Envelope,
    source: Option<&str>,
    parts: &[(&str, String)],
) -> ApiResult<()> {
    let Some(source) = source.filter(|s| s.contains(".ai-requests:")) else {
        return Ok(());
    };
    if !flag(
        &settings_values(records, &ev.org_id).await?,
        "keepTexts",
        false,
    ) {
        return Ok(());
    }
    let mut set = doc! { "orgId": &ev.org_id, "expireAt": in_days(calls::keep_days(records, &ev.org_id).await?) };
    for (key, value) in parts.iter().filter(|(_, v)| !v.is_empty()) {
        set.insert(*key, value.chars().take(TEXT_MAX).collect::<String>());
    }
    records
        .db
        .collection::<Document>(TEXTS)
        .update_one(
            doc! { "_id": text_id(&ev.org_id, source) },
            doc! { "$set": set },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// The provider as the log names it: "Anthropic (Claude)" is anthropic.
pub fn provider_key(name: &str) -> &'static str {
    let name = name.to_lowercase();
    let known = [
        ("anthropic", "anthropic"),
        ("claude", "anthropic"),
        ("openai", "openai"),
        ("google", "google"),
        ("gemini", "google"),
        ("mistral", "mistral"),
    ];
    known
        .iter()
        .find(|(part, _)| name.contains(part))
        .map_or("other", |(_, key)| key)
}

/// One finished AI call of a portal becomes one line of the log.
async fn delivered(records: &Records, ev: &Envelope, values: &Map<String, Value>) -> ApiResult<()> {
    let org = &ev.org_id;
    let Some(source) = ev.data["source"].as_str() else {
        return Ok(());
    };
    if records
        .find_by_source(org, "usage", source)
        .await?
        .is_some()
    {
        return Ok(());
    }
    // The portal's id, as limits for an app and the areas name it; `requestedBy` is the name people read.
    let portal = source
        .split_once(".ai-requests:")
        .map(|(id, _)| id.to_owned())
        .or_else(|| text(values, "requestedBy"))
        .unwrap_or_default();
    let key = text(values, "feature").unwrap_or_else(|| "other".into());
    let feature = known_feature(records, org, &portal, &key).await?;
    let person = text_or(values, "person");
    let input = CallInput {
        task: key,
        feature: feature.map(|f| f.id).unwrap_or_default(),
        model: text(values, "model")
            .or_else(|| text(values, "recipient"))
            .unwrap_or_else(|| "none".into()),
        provider: provider_key(&text_or(values, "provider")).to_owned(),
        status: match text(values, "status").as_deref() {
            // Refused before it left: the feature is off or a limit is used up.
            Some("failed") if text(values, "stoppedBy").is_some() => "skipped",
            Some("failed") => "failed",
            _ => "success",
        }
        .into(),
        channel: if person.is_empty() {
            "system"
        } else {
            "portal"
        }
        .into(),
        person,
        app: portal,
        tokens_in: num_or0(values, "tokensIn"),
        tokens_out: num_or0(values, "tokensOut"),
        duration_ms: num(values, "durationMs"),
        error: text_or(values, "error"),
        ..CallInput::default()
    };
    let origin = Origin {
        by: BY.into(),
        source: Some(source.to_owned()),
        at: moment(text(values, "sentAt").as_deref()),
        offset: limit_settings(records, org).await?.utc_offset_minutes,
    };
    write_call(records, org, &input, origin).await?;
    allowances::warn_when_used_up(records, org, &input).await
}

/// The area a portal's AI work belongs to, among the areas AI portals ship with.
fn area_of(portal: &str) -> &'static str {
    match portal {
        "crm" | "client" | "ecomm" => "sales",
        "marketing" | "website" => "marketing",
        "support" => "support",
        "hr" | "employee" => "hr",
        "finance" | "legal" => "finance",
        "tech" | "developers" | "logs" => "engineering",
        "communications" | "integrations" | "uploads" => "operations",
        "agents" | "workflows" => "automation",
        _ => "general",
    }
}

/// "lead.score-card" reads "Lead score card".
pub fn humanise(key: &str) -> String {
    let words = key.replace(['.', '-', '_'], " ");
    let mut letters = words.trim().chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// The feature key of a portal's prompt: `crm.lead.score`.
pub fn feature_key(portal: &str, prompt: &str) -> String {
    let full = if prompt.starts_with(&format!("{portal}.")) {
        prompt.to_owned()
    } else {
        format!("{portal}.{prompt}")
    };
    full.to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .take(64)
        .collect()
}

/// The feature a portal's call belongs to; the first call of a feature adds it to the catalogue, switched on.
pub(crate) async fn known_feature(
    records: &Records,
    org: &str,
    portal: &str,
    prompt: &str,
) -> ApiResult<Option<RecordView>> {
    let key = feature_key(portal, prompt);
    let named = obj(json!({ "key": key }));
    if let Some(f) = records
        .all(org, "features", &named)
        .await?
        .into_iter()
        .next()
    {
        return Ok(Some(f));
    }
    let mut values = obj(json!({
        "name": humanise(prompt),
        "key": key,
        "enabled": true,
        "origin": portal,
        "area": area_of(portal),
        "description": format!("Found by its first call from the {portal} portal."),
    }));
    let by = Actor::person(BY);
    let made = match records.create(org, "features", &values, None, &by).await {
        // The organization took this area off its list: the list's own default applies.
        Err(e) if unknown_area(&e) => {
            values.remove("area");
            records.create(org, "features", &values, None, &by).await
        }
        other => other,
    };
    match made {
        Ok(f) => Ok(Some(f)),
        // Two first calls at once: the other one added it. Anything else must not lose the call itself.
        Err(_) => Ok(records
            .all(org, "features", &named)
            .await?
            .into_iter()
            .next()),
    }
}

fn unknown_area(e: &ApiError) -> bool {
    e.extra
        .as_ref()
        .is_some_and(|(_, fields)| fields.get("area").is_some())
}

async fn own_call(records: &Records, ev: &Envelope, values: &Map<String, Value>) -> ApiResult<()> {
    let part = |k: &str| text_or(values, k);
    let row = doc! {
        "orgId": &ev.org_id,
        "at": mongodb::bson::DateTime::from_millis(moment(Some(&ev.occurred_at))),
        "expireAt": in_days(OWN_KEEP_DAYS),
        "person": ev.actor.to_lowercase(),
        "app": &ev.source,
        "client": part("client"),
        "tool": part("tool"),
        "kind": part("kind"),
        "ok": flag(values, "ok", true),
        "ms": num_or0(values, "ms"),
    };
    records
        .db
        .collection::<Document>(OWN_CALLS)
        .update_one(doc! { "_id": &ev.id }, doc! { "$setOnInsert": row })
        .upsert(true)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_features_and_providers() {
        assert_eq!(feature_key("crm", "lead.score"), "crm.lead.score");
        assert_eq!(feature_key("crm", "crm.ask"), "crm.ask");
        assert_eq!(feature_key("hr", "Leave Note"), "hr.leave-note");
        assert_eq!(humanise("lead.score-card"), "Lead score card");
        assert_eq!(humanise(""), "");
        assert_eq!(provider_key("Anthropic (Claude)"), "anthropic");
        assert_eq!(provider_key("Google Gemini"), "google");
        assert_eq!(provider_key("My own server"), "other");
    }

    #[test]
    fn puts_portals_in_areas() {
        let areas: Vec<&str> = [
            "crm", "website", "support", "hr", "finance", "tech", "uploads", "agents", "maps",
        ]
        .into_iter()
        .map(area_of)
        .collect();
        assert_eq!(
            areas,
            [
                "sales",
                "marketing",
                "support",
                "hr",
                "finance",
                "engineering",
                "operations",
                "automation",
                "general"
            ]
        );
    }
}
