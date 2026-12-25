//! The lead page: the lead with its contacts, social links,
//! services, dynamic values, resolved assignee, stages and quality summary in one answer; the campaigns it was part
//! of; and the email compose window (templates with their placeholders filled from the lead, rendering, sending).

use crate::leads::calling::LINE;
use crate::leads::calls::SOON;
use crate::leads::comms::{self, NewLog};
use crate::leads::model::{contacts_of, profile_of};
use crate::leads::notes::Author;
use crate::leads::{conversations, form, notes, service, settings, table};
use crate::rules::{self, text};
use crate::stages;
use crate::store;
use crate::templates::{mjml, service as tpl};
use portal_engine::asks::Asked;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files::FileMeta;
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};

fn field_error(field: &str, message: &str) -> ApiError {
    let mut f = BTreeMap::new();
    f.insert(field.to_owned(), message.to_owned());
    service::invalid(f)
}

fn label_of(records: &Records, org: &str, field: &str, value: &str) -> String {
    service::labelled(records, org, field)
        .into_iter()
        .find(|(v, _)| v == value)
        .map_or_else(|| value.to_owned(), |(_, l)| l)
}

/// The quality summary of the lead's stored score, if it was scored.
async fn quality_of(records: &Records, org: &str, id: &str) -> ApiResult<Option<Value>> {
    let d = store::coll(&records.db, store::EVIDENCE)
        .find_one(mongodb::bson::doc! { "_id": format!("{org}:{id}") })
        .await?;
    Ok(d.and_then(|d| table::quality_summary(&store::to_json(d.get("result")))))
}

/// The lead's template values (`{{ name }}`, `{{ first_name }}`, `{{ custom.seats }}`, …), with its primary
/// contact standing in for an empty email or phone.
pub async fn variables(
    records: &Records,
    org: &str,
    l: &RecordView,
) -> ApiResult<BTreeMap<String, String>> {
    let kind = text(&l.values, "leadType").unwrap_or_default();
    let stage = store::pipelines_of(&records.db, org)
        .await?
        .name(&kind, &text(&l.values, "pipelineStage").unwrap_or_default());
    let (sender, _) = store::setting(&records.db, org, "email").await?;
    let from = sender
        .as_ref()
        .and_then(|s| s["fromName"].as_str())
        .unwrap_or_default()
        .to_owned();
    let mut vars = rules::lead_variables(
        &l.values,
        &stage,
        &label_of(records, org, "leadType", &kind),
        &from,
    );
    if let Some(c) = contacts_of(&l.values).first() {
        if !vars.contains_key("email") && !c.email.trim().is_empty() {
            vars.insert("email".into(), c.email.trim().to_owned());
        }
        if !vars.contains_key("phone") && !c.phone.trim().is_empty() {
            vars.insert("phone".into(), c.phone.trim().to_owned());
        }
    }
    Ok(vars)
}

/// Everything the lead page shows in one answer.
pub async fn view(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let l = service::lead(records, org, id).await?;
    let pipelines = store::pipelines_of(&records.db, org).await?;
    let stage_list = service::stages_for(&pipelines, &l);
    let (fields, _) = settings::fields(records, org).await?;
    let (groups, _) = form::groups(records, org).await?;
    let kind =
        text(&l.values, "leadType").unwrap_or_else(|| crate::data::default_lead_type(records, org));
    let from = text(&l.values, "pipelineStage").unwrap_or_default();
    let allowed = stages::allowed(stage_list, &from);
    let contacts = contacts_of(&l.values);
    let profile = profile_of(&l.values);
    let custom = rules::custom_values(&l.values);
    let assignee_email = text(&l.values, "assignee").unwrap_or_default();
    let assignee_name = if assignee_email.is_empty() {
        text(&l.values, "owner").unwrap_or_default()
    } else {
        match records.staff().get(org, &assignee_email).await? {
            Some(s) => s.name,
            None => text(&l.values, "owner").unwrap_or(assignee_email.clone()),
        }
    };
    let emails: Vec<String> = contacts
        .iter()
        .map(|c| c.email.trim().to_lowercase())
        .filter(|e| !e.is_empty())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let statuses = service::email_statuses(records, org, &emails).await?;
    let social_count = profile.social_links.len()
        + usize::from(
            !text(&l.values, "socialProfile")
                .unwrap_or_default()
                .is_empty(),
        );
    let mut one = [l];
    records
        .with_refs(org, records.module(service::MODULE)?, &mut one)
        .await?;
    let l = &one[0];
    let photo = l
        .values
        .get("photo")
        .and_then(|p| p.get("id").or_else(|| p.get(0).and_then(|x| x.get("id"))))
        .and_then(Value::as_str)
        .map(|f| format!("/api/o/{org}/files/{f}"));
    let (chats, forms) = crate::leads::social::counts(records, org, &l.id).await?;
    Ok(json!({
        "lead": l.json(),
        "contacts": contacts,
        "profile": profile,
        "customValues": custom,
        "fields": fields.iter().filter(|f| f.active && (f.lead_types.is_empty() || f.lead_types.contains(&kind))).collect::<Vec<_>>(),
        // Where the form's built-in details show (Settings › Dynamic fields).
        "groups": groups,
        "stages": stage_list.iter().zip(allowed).map(|(s, ok)| {
            let mut v = serde_json::to_value(s).unwrap_or(Value::Null);
            if let Some(o) = v.as_object_mut() { o.insert("allowed".into(), json!(ok)); }
            v
        }).collect::<Vec<_>>(),
        "assignee": { "email": assignee_email, "name": assignee_name },
        "labels": {
            "leadType": label_of(records, org, "leadType", &kind),
            "priority": label_of(records, org, "priority", &text(&l.values, "priority").unwrap_or_default()),
            "leadSource": label_of(records, org, "leadSource", &text(&l.values, "leadSource").unwrap_or_default()),
            "platform": label_of(records, org, "platform", &text(&l.values, "platform").unwrap_or_default()),
            "lostReason": label_of(records, org, "lostReason", &text(&l.values, "lostReason").unwrap_or_default()),
        },
        "photoUrl": photo,
        "quality": quality_of(records, org, &l.id).await?,
        "emailStatuses": statuses,
        // The people of the organization this lead is the same as (Already a member or customer).
        "known": crate::leads::people::of_lead(records, org, &l.id).await?,
        "history": store::history_by(&records.db, org, &l.id).await?,
        "variables": variables(records, org, l).await?,
        "counts": {
            "contacts": contacts.len(),
            "social": social_count,
            "services": profile.services.len(),
            "notes": notes::count(records, org, &l.id).await?,
            "communications": comms::count(records, org, &l.id).await?,
            "whatsapp": crate::leads::whatsapp::count(records, org, &l.id).await?,
            "media": crate::leads::media::count(records, org, &l.id).await?,
            "chats": chats,
            "surveys": crate::leads::surveys::count(records, org, &l.id).await?,
            "formResponses": forms,
            "websitePages": crate::leads::website::count(records, org, &l.id).await?,
            "meetings": crate::leads::meetings::count(records, org, &l.id).await?,
        },
    }))
}

fn audience_fits(r: &RecordView, kind: &str) -> bool {
    let a = text(&r.values, "audience").unwrap_or_else(|| "any".into());
    r.values.get("active").and_then(Value::as_bool) != Some(false)
        && (a == "any" || a == tpl::STATIC || a == kind)
}

/// The templates a lead may be sent (active; for any lead, static, or its own type), with every placeholder of the
/// MJML and subject and each one's starting value, plus the lead's own values.
pub async fn compose_options(state: &AppState, org: &str, id: &str) -> ApiResult<Value> {
    let records = &state.records;
    let l = service::lead(records, org, id).await?;
    let kind =
        text(&l.values, "leadType").unwrap_or_else(|| crate::data::default_lead_type(records, org));
    let vars = variables(records, org, &l).await?;
    let list = records.all(org, tpl::TEMPLATES, &Map::new()).await?;
    let templates: Vec<Value> = list
        .iter()
        .filter(|r| audience_fits(r, &kind))
        .map(|r| {
            let source = tpl::mjml_of(&r.values);
            let subject = text(&r.values, "subject").unwrap_or_default();
            let mut keys = mjml::detect_variables(&source);
            for k in mjml::detect_variables(&subject) {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
            keys.retain(|k| !tpl::BRAND_VARS.contains(&k.as_str()));
            let samples: BTreeMap<String, String> = tpl::variables_of(&r.values).into_iter().map(|d| (d.key, d.sample)).collect();
            json!({
                "id": r.id, "name": text(&r.values, "name"), "subject": subject, "audience": text(&r.values, "audience").unwrap_or_else(|| "any".into()),
                "placeholders": keys, "samples": samples,
                "attachments": r.values.get("attachments").and_then(Value::as_array).map_or(0, Vec::len),
            })
        })
        .collect();
    Ok(json!({
        "templates": templates,
        "variables": vars,
        "providers": [{ "id": "default", "name": "Default email connection", "isDefault": true },
            { "id": MINE, "name": "My own mailbox", "isDefault": false }],
        "to": contacts_of(&l.values).iter().map(|c| c.email.trim().to_owned()).filter(|e| !e.is_empty()).collect::<Vec<_>>(),
        "subject": format!("Regarding {}", text(&l.values, "name").unwrap_or_default()),
    }))
}

/// Removes any placeholder that survived rendering, so no raw `{{ slug }}` is ever sent.
pub fn strip_placeholders(html: &str) -> String {
    let empty: BTreeMap<String, String> = mjml::detect_variables(html)
        .into_iter()
        .map(|k| (k, String::new()))
        .collect();
    mjml::apply_vars(html, &empty)
}

/// A template rendered for the lead: the lead's values under the given ones.
pub async fn render(
    state: &AppState,
    org: &str,
    id: &str,
    template: &str,
    given: &BTreeMap<String, String>,
) -> ApiResult<Value> {
    let records = &state.records;
    let l = service::lead(records, org, id).await?;
    let r = tpl::template(state, org, template).await?;
    let mut vars = variables(records, org, &l).await?;
    vars.extend(given.iter().map(|(k, v)| (k.clone(), v.clone())));
    let ctx = tpl::context(state, org).await?;
    let out = tpl::render(&ctx, &tpl::mjml_of(&r.values), &vars);
    let subject_raw = text(&r.values, "subject").unwrap_or_default();
    let subject = strip_placeholders(&mjml::apply_vars(&subject_raw, &vars));
    Ok(json!({
        "subject": subject.trim(),
        "html": strip_placeholders(&out.html),
        "errors": out.errors,
        "attachments": r.values.get("attachments").cloned().unwrap_or(json!([])),
    }))
}

/// The choice of the sender's own mailbox.
const MINE: &str = "mine";

/// An email to one of the lead's contacts.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct SendEmail {
    /// The address (normally one of the lead's contacts).
    pub to: String,
    /// The contact's name, for the log.
    pub contact_name: String,
    /// "template", "text" or "rich".
    pub mode: String,
    /// The template's id (mode template).
    pub template: Option<String>,
    /// Placeholder values (mode template); the lead's own fill the rest.
    pub values: BTreeMap<String, String>,
    /// The subject (modes text and rich; a template's own subject is used when empty).
    pub subject: String,
    /// The message: plain text (mode text) or HTML (mode rich).
    pub body: String,
    /// Who gets a copy: addresses separated by commas.
    pub cc: String,
    /// The ids of uploaded files to attach.
    pub files: Vec<String>,
    /// The email in the lead's log this one answers: it goes in the same conversation.
    pub answers: Option<String>,
    /// What sends it: an id of `email-senders`, "mine" (the sender's own mailbox, connected in Communications under My
    /// mailboxes), or empty or "default" for the organization's default connection.
    pub provider: Option<String>,
    /// The draft of `cold-emails` this is: it is marked sent.
    pub draft: Option<String>,
}

/// A plain-text message as the HTML body that is sent: escaped, each line break a `<br/>`.
pub fn text_to_html(text: &str) -> String {
    mjml::escape(text)
        .replace("\r\n", "<br/>")
        .replace('\n', "<br/>")
}

/// The email connections a person may send through: the shared ones and the mailboxes they connected themselves (an
/// owner or admin: every one). Without an answer of Integrations the list is empty and says why.
pub async fn senders(records: &Records, org: &str, who: &Author) -> Value {
    let asked = Asked {
        kind: "webmail.senders",
        connection: "",
        args: json!({}),
        by: &who.email,
    };
    match LINE.ask_within(records, org, asked, SOON).await {
        Ok(v) => {
            let mut all = v["senders"].as_array().cloned().unwrap_or_default();
            all.retain(|s| who.manager || s["by"].is_null() || s["by"] == who.email.as_str());
            json!({ "senders": all, "reason": null })
        }
        Err(why) => json!({ "senders": [], "reason": why.0 }),
    }
}

/// Sends an email to a lead's contact through the outbox (Communications sends it on the connection picked),
/// then writes the communication log and the lead's activity entry.
pub async fn send_email(
    state: &AppState,
    org: &str,
    id: &str,
    input: &SendEmail,
    who: &Author,
) -> ApiResult<Value> {
    let (records, by) = (&state.records, who.email.as_str());
    let l = service::lead(records, org, id).await?;
    if l.values.get("doNotContact").and_then(Value::as_bool) == Some(true) {
        return Err(ApiError::bad_request(
            "This lead asked not to be contacted.",
        ));
    }
    let to = input.to.trim().to_lowercase();
    if !portal_engine::values::is_email(&to) {
        return Err(field_error("to", "Enter a valid email"));
    }
    let cc = conversations::copies(&input.cc)?;
    let answer = match input.answers.as_deref().filter(|a| !a.is_empty()) {
        Some(log) => Some(conversations::answer(records, org, id, log).await?),
        None => None,
    };
    let picked = input.provider.as_deref().unwrap_or_default();
    let own = picked == MINE;
    let sender = if own || picked.is_empty() || picked == "default" {
        None
    } else {
        let all = senders(records, org, who).await;
        let mut all = all["senders"].as_array().into_iter().flatten();
        let found = all.find(|s| s["id"] == picked).cloned();
        Some(found.ok_or_else(|| {
            field_error(
                "provider",
                "This connection cannot send for you. Pick another one.",
            )
        })?)
    };
    let (subject, html, attachments) = match input.mode.as_str() {
        "template" => {
            let t = input
                .template
                .as_deref()
                .filter(|t| !t.is_empty())
                .ok_or_else(|| field_error("template", "Pick a saved template."))?;
            let r = render(state, org, id, t, &input.values).await?;
            let html = r["html"].as_str().unwrap_or_default().to_owned();
            if html.is_empty() {
                return Err(field_error(
                    "template",
                    "This template could not be rendered. Fix it under Email templates.",
                ));
            }
            let subject = if input.subject.trim().is_empty() {
                r["subject"].as_str().unwrap_or_default().to_owned()
            } else {
                input.subject.trim().to_owned()
            };
            (subject, html, r["attachments"].clone())
        }
        "text" | "rich" | "" => {
            let subject = match &answer {
                Some(a) if input.subject.trim().is_empty() => a.subject.clone(),
                _ => input.subject.trim().to_owned(),
            };
            if subject.is_empty() {
                return Err(field_error("subject", "Add a subject"));
            }
            let html = if input.mode == "rich" {
                notes::sanitize(input.body.trim())
            } else {
                text_to_html(input.body.trim())
            };
            if portal_engine::mail::plain_text(&html).trim().is_empty() {
                return Err(field_error("body", "Write the message"));
            }
            (subject, html, json!([]))
        }
        _ => {
            return Err(field_error(
                "mode",
                "Pick Template, Simple text or Rich text.",
            ));
        }
    };
    let Some(html) = mjml::fit(&html, mjml::MJML_MAX) else {
        return Err(field_error(
            "body",
            "This email is too long to send. Shorten it.",
        ));
    };
    let subject: String = if subject.trim().is_empty() {
        format!("Regarding {}", text(&l.values, "name").unwrap_or_default())
    } else {
        subject
    }
    .chars()
    .take(300)
    .collect();
    let mut values = Map::new();
    values.insert("recipient".into(), json!(to));
    values.insert("channel".into(), json!("email"));
    values.insert("subject".into(), json!(subject));
    values.insert("body".into(), json!(html));
    values.insert("status".into(), json!("queued"));
    values.insert("lead".into(), json!(l.id));
    let template_files = attachments.as_array().into_iter().flatten();
    let mut ids: Vec<String> = template_files
        .filter_map(|a| a["id"].as_str().map(str::to_owned))
        .collect();
    ids.extend(input.files.iter().cloned());
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    let files = conversations::attached(records, org, &ids, by).await?;
    if !files.is_empty() {
        let kept: Vec<Value> = files.iter().map(FileMeta::json).collect();
        values.insert("attachments".into(), json!(kept));
        let links = conversations::addresses(records, org, &ids).await?;
        values.insert("fileLinks".into(), json!(links));
    }
    if let Some(s) = &sender {
        values.insert("connection".into(), s["id"].clone());
    }
    if own {
        values.insert("sendAs".into(), json!(by));
    }
    if !cc.is_empty() {
        values.insert("cc".into(), json!(cc.join(", ")));
    }
    if let (Some(a), Some(log)) = (&answer, &input.answers) {
        for (key, value) in [
            ("answers", log),
            ("replyTo", &a.mailbox),
            ("inReplyTo", &a.in_reply_to),
            ("references", &a.references),
        ] {
            if !value.is_empty() {
                values.insert(key.into(), json!(value));
            }
        }
    }
    let msg = records
        .create(org, "broadcast-messages", &values, None, &Actor::person(by))
        .await?;
    if let Some(draft) = &input.draft {
        crate::leads::cold::sent(records, org, id, draft).await?;
    }
    let contact = if input.contact_name.trim().is_empty() {
        contacts_of(&l.values)
            .into_iter()
            .find(|c| c.email.trim().eq_ignore_ascii_case(&to))
            .map(|c| c.name)
            .unwrap_or_default()
    } else {
        input.contact_name.trim().to_owned()
    };
    let log = comms::create(
        records,
        org,
        NewLog {
            kind: "EMAIL".into(),
            lead: l.id.clone(),
            contact_name: contact,
            contact_value: to.clone(),
            subject: subject.clone(),
            body: html,
            status: "QUEUED".into(),
            provider: sender
                .and_then(|s| s["name"].as_str().map(str::to_owned))
                .unwrap_or_else(|| {
                    if own {
                        "Own mailbox"
                    } else {
                        "Default email connection"
                    }
                    .into()
                }),
            record: Some(msg.id.clone()),
            by: by.to_owned(),
            cc: cc.join(", "),
            files: files.iter().map(|f| f.name.clone()).collect(),
            ..NewLog::default()
        },
    )
    .await?;
    Ok(json!({ "ok": true, "message": format!("Email to {to} queued."), "log": log }))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn plain_text_is_escaped_and_placeholders_never_go_out() {
        assert_eq!(text_to_html("a < b\nnext"), "a &lt; b<br/>next");
        assert_eq!(strip_placeholders("Hi {{ name }}, {{x.y}}!"), "Hi , !");
    }
}
