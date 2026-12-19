//! The organization's WhatsApp connections as the people here see them: how the number and its credit stand, what
//! became of messages, and templates sent to WhatsApp for approval or deleted there. Integrations does it and holds
//! the keys ([`crate::asks`]); a template written here follows what WhatsApp decides about it.

use crate::rules::{self, text};
use crate::{asks, catalogue, routes};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde_json::{Map, Value, json};

const TEMPLATES: &str = "templates";
/// What the provider says of its templates.
pub const EVENTS: [&str; 3] = [
    "integrations.templates.created",
    "integrations.templates.updated",
    "integrations.templates.deleted",
];
const BODY: usize = 1024;
const LINE: usize = 60;
const BUTTON: usize = 25;

async fn ask(
    records: &Records,
    org: &str,
    what: &str,
    args: Value,
    actor: &Actor,
) -> ApiResult<Value> {
    asks::ask(records, org, &format!("whatsapp.{what}"), args, actor).await
}

/// Every WhatsApp connection this portal may use, without asking its provider.
pub async fn accounts(records: &Records, org: &str, actor: &Actor) -> ApiResult<Value> {
    asks::look(records, org, "whatsapp.accounts", actor).await
}

/// One connection, asked of its provider now: look, reconcile or templates.
pub async fn account(
    records: &Records,
    org: &str,
    id: &str,
    action: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    let what = match action {
        "look" => "look",
        "reconcile" => "reconcile",
        "templates" => "read-templates",
        _ => return Err(ApiError::not_found("No such action.")),
    };
    ask(records, org, what, json!({ "connection": id }), actor).await
}

/// WhatsApp knows three kinds; the others of a template here are all news somebody waits for.
fn kind(category: &str) -> &'static str {
    match category {
        "marketing" => "marketing",
        "authentication" => "authentication",
        _ => "utility",
    }
}

/// A template in the shape Integrations hands to the provider, or what WhatsApp would refuse, field by field.
fn written(v: &Map<String, Value>) -> Result<Value, Vec<(&'static str, String)>> {
    let t = |k: &str| text(v, k);
    let mut wrong: Vec<(&'static str, String)> = Vec::new();
    let mut no = |field: &'static str, why: &str| wrong.push((field, why.to_owned()));
    let (body, language, header) = (t("body"), t("language"), t("header"));
    let body = body.trim();
    if language == "other" {
        no("language", "Choose the language the template is written in");
    }
    if body.is_empty() || body.chars().count() > BODY {
        no("body", "Write a message of at most 1024 characters");
    }
    if body.starts_with("{{") || body.ends_with("}}") {
        no(
            "body",
            "WhatsApp wants words before the first and after the last variable",
        );
    }
    let mut keys = rules::detect_variables(body);
    keys.sort_by_key(|k| k.parse::<u32>().unwrap_or(u32::MAX));
    if keys
        .iter()
        .enumerate()
        .any(|(n, k)| *k != (n + 1).to_string())
    {
        no(
            "body",
            "Number the variables in order: {{1}}, {{2}}, {{3}} …",
        );
    }
    let known = rules::sample_vars(&rules::template_variables(&t("variables")));
    let samples: Vec<String> = keys
        .iter()
        .map(|k| known.get(k).map_or("", |s| s.trim()).to_owned())
        .collect();
    if samples.iter().any(String::is_empty) {
        no(
            "variables",
            "Give a sample for every variable: WhatsApp reads the template with them",
        );
    }
    let (title, footer, media) = (t("headerText"), t("footerNote"), t("mediaUrl"));
    let plain = |s: &str| s.chars().count() <= LINE && !s.contains("{{");
    if header == "text" && (title.trim().is_empty() || !plain(&title)) {
        no(
            "headerText",
            "A header line has 1 to 60 characters and no variable",
        );
    }
    if matches!(header.as_str(), "image" | "video" | "document") && !media.starts_with("https://") {
        no("mediaUrl", "Enter the https address of the header's file");
    }
    if !plain(&footer) {
        no(
            "footerNote",
            "A footer has at most 60 characters and no variable",
        );
    }
    let buttons = catalogue::buttons(&t("buttons"));
    let fits = |b: &catalogue::Button| {
        let digits = rules::phone_digits(&b.value).len();
        b.text.chars().count() <= BUTTON
            && match b.kind {
                "url" => b.value.starts_with("https://") && !b.value.contains("{{"),
                "phone" => b.value.starts_with('+') && (8..=15).contains(&digits),
                _ => true,
            }
    };
    if buttons.len() > 10 || !buttons.iter().all(fits) {
        no(
            "buttons",
            "At most 10 buttons of 25 characters, an address with https:// and no variable, a number with + and its country code",
        );
    }
    if !wrong.is_empty() {
        return Err(wrong);
    }
    Ok(json!({
        "name": t("name"), "language": if language.is_empty() { "en".to_owned() } else { language },
        "category": kind(&t("category")), "header": header, "headerText": title, "mediaUrl": media, "body": body,
        "samples": samples, "footer": footer, "buttons": buttons,
    }))
}

/// A provider's word for a template's approval, as the templates here say it.
fn approval(status: &str) -> Option<&'static str> {
    match status {
        "approved" => Some("approved"),
        "pending" => Some("pending-approval"),
        "rejected" | "paused" | "disabled" => Some("rejected"),
        _ => None,
    }
}

fn note(status: &str, reason: &str) -> String {
    let reason = reason.trim();
    match (status, reason) {
        ("paused" | "disabled", "") => format!("WhatsApp has {status} it"),
        ("paused" | "disabled", why) => format!("WhatsApp has {status} it: {why}"),
        (_, why) => why.to_owned(),
    }
}

/// Writes what is new to a template; somebody may be saving it at the same moment.
async fn tell(
    records: &Records,
    org: &str,
    id: &str,
    news: &Map<String, Value>,
    actor: &Actor,
) -> ApiResult<Option<RecordView>> {
    for _ in 0..5 {
        let Some(now) = records
            .get(org, TEMPLATES, id)
            .await?
            .filter(|r| r.deleted_at.is_none())
        else {
            return Ok(None);
        };
        let mut values = now.values.clone();
        values.extend(news.clone());
        if values == now.values {
            return Ok(Some(now));
        }
        let saved = records
            .update(org, TEMPLATES, id, &values, now.version, actor)
            .await?;
        if let Outcome::Done(r) = saved {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

fn map(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

/// Hands a template of this portal to the provider of a connection, which asks WhatsApp to approve it.
pub async fn submit(
    records: &Records,
    org: &str,
    id: &str,
    connection: &str,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let t = routes::template(records, org, id).await?;
    if text(&t.values, "channel") != "whatsapp" {
        return Err(routes::refuse("Only a WhatsApp template needs approval."));
    }
    if connection.trim().is_empty() {
        let why = "Choose a WhatsApp connection".to_owned();
        return Err(routes::invalid(&[("connection", why)]));
    }
    let mut args = written(&t.values).map_err(|wrong| routes::invalid(&wrong))?;
    args["connection"] = json!(connection.trim());
    let said = ask(records, org, "create-template", args, actor).await?;
    let status = said["status"].as_str().unwrap_or("pending");
    let reason = said["reason"].as_str().unwrap_or_default();
    let news = json!({
        "status": approval(status).unwrap_or("pending-approval"), "approvalNote": note(status, reason),
        "submittedTo": connection.trim(), "submittedAt": rules::iso(routes::now_ms()),
    });
    tell(records, org, id, &map(news), actor)
        .await?
        .ok_or_else(|| ApiError::not_found("This template no longer exists."))
}

/// Deletes a template at the provider. Here the one that was written for it becomes a draft again.
pub async fn take_away(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<Value> {
    let row = catalogue::get(records, org, id).await?;
    let t = |k: &str| text(&row.values, k);
    let args =
        json!({ "connection": t("connection"), "name": t("name"), "templateId": t("templateId") });
    ask(records, org, "delete-template", args, actor).await?;
    // Integrations tells it too; whoever looks now should not see it any more.
    records
        .set_deleted(org, catalogue::MODULE, id, true, None, actor)
        .await?;
    Ok(json!({ "deleted": true }))
}

/// News of the provider about one of its templates: the one written here under the same name and language follows,
/// unless it was sent through another connection.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if ev.source != "integrations" {
        return Ok(());
    }
    let Some(v) = ev.data["values"].as_object() else {
        return Ok(());
    };
    let (name, language) = (text(v, "name"), text(v, "language"));
    let matching = json!({ "name": name, "channel": "whatsapp", "language": language });
    let gone = ev.kind.ends_with(".deleted");
    let status = text(v, "status");
    let Some(now) = (if gone {
        Some("draft")
    } else {
        approval(&status)
    }) else {
        return Ok(());
    };
    let reason = if gone {
        "The provider no longer has it".to_owned()
    } else {
        note(&status, &text(v, "reason"))
    };
    let news = map(json!({ "status": now, "approvalNote": reason }));
    let actor = Actor {
        email: "integrations@communications".into(),
        hops: ev.hops + 1,
    };
    for t in records.all(&ev.org_id, TEMPLATES, &map(matching)).await? {
        let through = text(&t.values, "submittedTo");
        if !through.is_empty() && through != text(v, "connection") {
            continue;
        }
        // One that was never sent there and is gone there was no news to begin with.
        if gone && through.is_empty() {
            continue;
        }
        tell(records, &ev.org_id, &t.id, &news, &actor).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(v: Value) -> Vec<&'static str> {
        let mut base = map(
            json!({ "name": "order_update", "channel": "whatsapp", "category": "service", "language": "en", "header": "none",
            "body": "Hi {{1}}, order {{2}} left.", "variables": "[{\"key\":\"2\",\"sample\":\"1042\"},{\"key\":\"1\",\"sample\":\"Asha\"}]" }),
        );
        base.extend(map(v));
        written(&base).map_or_else(
            |wrong| wrong.into_iter().map(|(f, _)| f).collect(),
            |_| Vec::new(),
        )
    }

    #[test]
    fn says_what_whatsapp_would_refuse() {
        assert!(fields(json!({})).is_empty());
        assert!(fields(json!({ "header": "image", "mediaUrl": "https://x.example/a.png", "footerNote": "Bye",
            "buttons": "[{\"text\":\"Open\",\"kind\":\"url\",\"value\":\"https://x.example\"},{\"text\":\"Call\",\"kind\":\"phone\",\"value\":\"+91 98765 43210\"}]" })).is_empty());
        for (wrong, field) in [
            (json!({ "language": "other" }), "language"),
            (json!({ "body": "" }), "body"),
            (json!({ "body": format!("a{}", "b".repeat(1024)) }), "body"),
            (json!({ "body": "{{1}} and {{2}}." }), "body"),
            (json!({ "body": "Hi {{1}} and {{3}}." }), "body"),
            (json!({ "variables": "" }), "variables"),
            (json!({ "header": "text" }), "headerText"),
            (
                json!({ "header": "text", "headerText": "Hi {{1}}" }),
                "headerText",
            ),
            (
                json!({ "header": "video", "mediaUrl": "http://x.example/a.mp4" }),
                "mediaUrl",
            ),
            (json!({ "footerNote": "x".repeat(61) }), "footerNote"),
            (
                json!({ "buttons": "[{\"text\":\"Open\",\"kind\":\"url\",\"value\":\"https://x.example/{{1}}\"}]" }),
                "buttons",
            ),
            (
                json!({ "buttons": "[{\"text\":\"Call\",\"kind\":\"phone\",\"value\":\"98765\"}]" }),
                "buttons",
            ),
        ] {
            assert!(fields(wrong.clone()).contains(&field), "{wrong}");
        }
    }

    #[test]
    fn reads_the_providers_words() {
        assert_eq!(approval("pending"), Some("pending-approval"));
        assert_eq!(approval("paused"), Some("rejected"));
        assert_eq!(approval("other"), None);
        assert_eq!(note("paused", ""), "WhatsApp has paused it");
        assert_eq!(note("disabled", "Spam"), "WhatsApp has disabled it: Spam");
        assert_eq!(note("rejected", " Promotional "), "Promotional");
        assert_eq!(
            [kind("marketing"), kind("authentication"), kind("billing")],
            ["marketing", "authentication", "utility"]
        );
    }
}
