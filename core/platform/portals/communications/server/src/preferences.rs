//! Changing what a person receives: a change recorded by staff, the public page the link in an email opens (no
//! sign-in), and the email that confirms a change to the person it is about.

use crate::rules::{self, Change, text};
use crate::{outbox, routes};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Redirect;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::{LINKS, NewLink, PageCtx, PublicPage, token_hash};
use portal_engine::mail::escape;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const PAGE: &str = "preferences";
const PLACEHOLDER: &str = "{{unsubscribe_url}}";
const ONE_CLICK: Limit = Limit::per_minute(30, 600);
const REASONS: [&str; 5] = [
    "too-many",
    "not-relevant",
    "never-asked",
    "privacy",
    "other",
];

/// A category as the person reads it: its name and what it covers.
pub fn category_text(category: &str) -> (&'static str, &'static str) {
    match category {
        "marketing" => ("Offers and news", "Promotions, campaigns and newsletters."),
        "service" => ("Service updates", "Changes to the service you use."),
        "notification" => ("Notifications", "Reminders, reports and alerts."),
        "support" => ("Support", "Follow-ups on a request you made."),
        "authentication" => ("Sign-in and security", "Codes and security alerts."),
        "billing" => ("Billing", "Invoices, receipts and payment notices."),
        "legal" => ("Legal", "Terms, policies and notices."),
        _ => ("About your account", "Messages about something you did."),
    }
}

/// A change someone asked for.
#[derive(Debug, Default, Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct ChangeInput {
    /// The person's email address.
    pub email: String,
    /// The number a WhatsApp or SMS change is about.
    pub phone: String,
    pub name: String,
    /// marketing, service, notification or support (the others are always sent).
    pub category: String,
    /// email (default), whatsapp or sms.
    pub channel: String,
    /// false is an opt-out, true an opt-in.
    pub subscribed: bool,
    /// app, website, portal, email, whatsapp or import.
    pub origin: String,
    pub trigger: String,
    /// too-many, not-relevant, never-asked, privacy or other; only with an opt-out.
    pub reason: String,
    /// campaign:<id> or template:<name>.
    #[serde(rename = "ref")]
    pub reference: String,
    pub note: String,
    /// Send the person an email that says what changed.
    pub confirm: bool,
}

/// Records a change: a category people can see, never an opt-out of mail that is sent whatever the preference says.
/// The ref is kept only when it names a campaign or template, and a reason only goes with an opt-out.
pub async fn record(
    records: &Records,
    org: &str,
    b: &ChangeInput,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let mut errors = FieldErrors::new();
    let email = rules::single_email(&b.email);
    if email.is_none() {
        errors.insert("email".into(), "Enter one valid email address".into());
    }
    let channel = rules::preference_channel(&b.channel);
    let by_phone = channel != "email";
    if by_phone && rules::phone_digits(&b.phone).is_empty() {
        errors.insert("phone".into(), "Enter the number this is about".into());
    }
    let category = b.category.trim();
    if !rules::is_preference_category(category) {
        errors.insert(
            "category".into(),
            "Choose one of the categories people can see".into(),
        );
    } else if !b.subscribed && !rules::is_optional_category(category) {
        errors.insert(
            "category".into(),
            "This kind of email is sent whatever the preference says, so it cannot be switched off"
                .into(),
        );
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let email = email.unwrap_or_default().to_lowercase();
    let mut values = Map::new();
    let mut put = |k: &str, v: &str| {
        if !v.trim().is_empty() {
            values.insert(k.into(), json!(v.trim()));
        }
    };
    put("email", &email);
    put("name", &b.name);
    if by_phone {
        put("phone", &b.phone);
    }
    put("category", category);
    put("channel", channel);
    put(
        "origin",
        if b.origin.is_empty() {
            "portal"
        } else {
            &b.origin
        },
    );
    put("trigger", &b.trigger);
    if !b.subscribed {
        put("reason", &b.reason);
    }
    put("ref", &rules::clean_ref(&b.reference));
    put("note", &b.note);
    values.insert("subscribed".into(), json!(b.subscribed));
    let made = records
        .create(org, "preference-changes", &values, None, actor)
        .await?;
    if b.confirm {
        confirm(
            records,
            org,
            &email,
            match channel {
                "whatsapp" => "WhatsApp messages",
                "sms" => "SMS",
                _ => "emails",
            },
            &[(category.to_owned(), b.subscribed)],
            actor,
        )
        .await?;
    }
    Ok(made)
}

pub async fn org_name(records: &Records, org: &str) -> ApiResult<String> {
    Ok(records
        .db
        .collection::<Document>(portal_engine::tenancy::ORGS)
        .find_one(doc! { "_id": org })
        .await?
        .and_then(|o| o.get_str("name").ok().map(str::to_owned))
        .unwrap_or_else(|| org.to_owned()))
}

/// The email that tells a person what was changed, with the link to change it back.
async fn confirm(
    records: &Records,
    org: &str,
    email: &str,
    what: &str,
    changes: &[(String, bool)],
    actor: &Actor,
) -> ApiResult<()> {
    let name = org_name(records, org).await?;
    let lines: String = changes
        .iter()
        .map(|(category, on)| {
            let (label, about) = category_text(category);
            let state = if *on {
                "You will get these"
            } else {
                "You will not get these any more"
            };
            format!("<li><strong>{label}</strong> ({about}) {state}.</li>")
        })
        .collect();
    let body = format!(
        "<p>Hello,</p>\n<p>Your choices for {what} from {} were changed:</p>\n<ul>{lines}</ul>\n<p>Not what you wanted? <a href=\"{PLACEHOLDER}\">Change your choices</a>.</p>",
        escape(&name)
    );
    let values = json!({
        "recipient": email, "channel": "email", "category": "transactional", "origin": "automation", "status": "queued",
        "subject": format!("Your message choices at {name} were changed"), "body": body,
    });
    outbox::create(
        records,
        org,
        values.as_object().cloned().unwrap_or_default(),
        actor,
    )
    .await?;
    Ok(())
}

/// Puts the person's own link in an email: where the template asks for it ({{unsubscribe_url}}), and under every
/// marketing email that has no unsubscribe link yet. An email to several people cannot carry one person's link.
/// Every email of a kind people may switch off also gets the one-click address mail apps show as "Unsubscribe".
pub async fn add_unsubscribe(
    records: &Records,
    org: &str,
    values: &mut Map<String, Value>,
) -> ApiResult<()> {
    let body = text(values, "body");
    let category = text(values, "category");
    let asked = body.contains(PLACEHOLDER);
    let missing = category == "marketing" && !body.to_lowercase().contains("unsubscribe");
    let one_click =
        rules::is_optional_category(&category) && text(values, "unsubscribeUrl").is_empty();
    if body.is_empty() || !(asked || missing || one_click) {
        return Ok(());
    }
    let copied = ["cc", "bcc"].iter().any(|k| !text(values, k).is_empty());
    let alone = rules::single_email(&rules::bare_address(&text(values, "recipient")));
    let Some(to) = alone.filter(|_| !copied) else {
        if asked {
            values.insert("body".into(), json!(body.replace(PLACEHOLDER, "#")));
        }
        return Ok(());
    };
    let link = records
        .links()
        .create(org, NewLink::new(PAGE, &to, "communications"))
        .await?;
    let url = link.url.unwrap_or_default();
    let token = url.rsplit('/').next().unwrap_or_default();
    let click = format!("{}{token}?c={category}", one_click_base());
    // Integrations refuses an address that is not https, which is what a local setup has. Tests run on one too.
    if one_click && (click.starts_with("https://") || cfg!(test)) {
        values.insert("unsubscribeUrl".into(), json!(click));
    }
    let with_link = if asked {
        body.replace(PLACEHOLDER, &url)
    } else if !missing {
        return Ok(());
    } else {
        let line = format!(
            "\n<p style=\"font-size:12px;color:#6b7280\"><a href=\"{url}\" style=\"color:#6b7280\">Unsubscribe or choose which emails you get</a></p>"
        );
        match body.to_ascii_lowercase().rfind("</body>") {
            Some(end) => format!("{}{line}{}", &body[..end], &body[end..]),
            None => format!("{body}{line}"),
        }
    };
    if with_link.chars().count() <= routes::BODY_MAX {
        values.insert("body".into(), json!(with_link));
    }
    Ok(())
}

/// Where the one-click addresses start.
pub fn one_click_base() -> String {
    format!("{}/api/unsubscribe/", portal_url("communications"))
}

/// What a mail app posts to when a person presses its "Unsubscribe": that kind of email stops at once, with no
/// question and no sign-in. Pressing it again changes nothing.
pub async fn one_click(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Query(q): routes::Params,
) -> ApiResult<(StatusCode, &'static str)> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("unsubscribe", ip.as_deref(), "-", ONE_CLICK)?;
    let category = q.get("c").map_or("marketing", String::as_str);
    if !rules::is_optional_category(category) {
        return Err(ApiError::bad_request(
            "This kind of email cannot be switched off.",
        ));
    }
    let records = &state.records;
    let link = records
        .db
        .collection::<Document>(LINKS)
        .find_one(doc! { "tokenHash": token_hash(&token), "kind": PAGE, "revokedAt": Bson::Null })
        .await?
        .ok_or_else(|| ApiError::not_found("This link does not exist."))?;
    let org = link.get_str("orgId").unwrap_or_default();
    let email = link.get_str("subject").unwrap_or_default().to_lowercase();
    if !choices(records, org, &email)
        .await?
        .iter()
        .any(|c| c == category)
    {
        let input = ChangeInput {
            email: email.clone(),
            category: category.to_owned(),
            origin: "email".into(),
            trigger: "unsubscribe-link".into(),
            ..ChangeInput::default()
        };
        record(records, org, &input, &Actor::person(&email)).await?;
    }
    Ok((StatusCode::OK, "You will not get these emails any more."))
}

/// The same address opened in a browser shows the person's choices.
pub async fn open_choices(Path(token): Path<String>) -> Redirect {
    let safe: String = token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    Redirect::to(&format!("/s/{safe}"))
}

async fn choices(records: &Records, org: &str, email: &str) -> ApiResult<Vec<String>> {
    let matching = json!({ "email": email });
    let changes: Vec<Change> = records
        .all(
            org,
            "preference-changes",
            matching.as_object().expect("object"),
        )
        .await?
        .iter()
        .map(|r| Change::from_values(&r.values, routes::created(r)))
        .collect();
    Ok(rules::opted_out_now(&changes, "email")
        .remove(email)
        .unwrap_or_default())
}

async fn view(ctx: PageCtx) -> ApiResult<Value> {
    let email = ctx.link.subject.to_lowercase();
    let off = choices(&ctx.records, &ctx.org, &email).await?;
    let show = |c: &str| {
        let (label, about) = category_text(c);
        json!({ "category": c, "label": label, "about": about, "subscribed": !off.iter().any(|o| o == c) })
    };
    let (optional, always): (Vec<_>, Vec<_>) = rules::preference_categories()
        .into_iter()
        .partition(|c| rules::is_optional_category(c));
    Ok(json!({
        "email": email,
        "categories": optional.into_iter().map(show).collect::<Vec<_>>(),
        "always": always.into_iter().map(show).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
struct Submission {
    /// category → whether the person wants it.
    choices: BTreeMap<String, bool>,
    #[serde(default)]
    reason: String,
}

/// The person's answer: every category that differs from now becomes a recorded change, then one email confirms it.
async fn submit(ctx: PageCtx, body: Value) -> ApiResult<Value> {
    let b: Submission =
        serde_json::from_value(body).map_err(|_| ApiError::bad_request("Send your choices."))?;
    if b.choices.keys().any(|c| !rules::is_optional_category(c)) {
        return Err(ApiError::bad_request(
            "One of these messages cannot be switched off.",
        ));
    }
    let email = ctx.link.subject.to_lowercase();
    let off = choices(&ctx.records, &ctx.org, &email).await?;
    let actor = Actor::person(&email);
    let all_off = rules::optional_categories()
        .iter()
        .all(|c| b.choices.get(*c) == Some(&false));
    let mut changed = Vec::new();
    for (category, on) in &b.choices {
        if off.contains(category) != *on {
            continue;
        }
        let input = ChangeInput {
            email: email.clone(),
            category: category.clone(),
            subscribed: *on,
            origin: "email".into(),
            trigger: if all_off {
                "unsubscribe-link-all".into()
            } else {
                "unsubscribe-link".into()
            },
            reason: if REASONS.contains(&b.reason.as_str()) {
                b.reason.clone()
            } else {
                String::new()
            },
            ..ChangeInput::default()
        };
        record(&ctx.records, &ctx.org, &input, &actor).await?;
        changed.push((category.clone(), *on));
    }
    if !changed.is_empty() {
        confirm(&ctx.records, &ctx.org, &email, "emails", &changed, &actor).await?;
    }
    Ok(json!({ "changed": changed.len() }))
}

pub fn public_page() -> PublicPage {
    PublicPage::new(PAGE, view).on_submit(submit)
}
