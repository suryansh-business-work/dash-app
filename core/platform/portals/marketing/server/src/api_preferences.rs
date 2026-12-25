//! Campaign mail preferences: the signed unsubscribe page people reach from an email, changes made by the team, and
//! the preference analytics (opt-outs, people who came back, by category and by where the change was made).

use crate::api_public::{escape, page, signing_key};
use crate::campaign_engine;
use crate::common::{PREFERENCE_EVENTS, every, manager, refuse, save, viewer};
use crate::util::{DAY_MS, flag, instant, list, now_ms, text};
use crate::{do_not_contact, mail_rules, replies, rules};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::{Json, Router, routing::get, routing::post};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/p/{org}/unsubscribe", get(unsubscribe))
        .route("/o/{org}/preferences/summary", get(summary))
        .route("/o/{org}/preferences/set", post(set))
        .route("/o/{org}/preferences/link", get(link))
}

/// Range presets of the analytics screen.
pub const RANGES: [i64; 4] = [7, 30, 90, 365];

fn label(category: &str) -> &'static str {
    match category {
        "marketing" => "Marketing",
        "service" => "Service updates",
        "notification" => "Notifications",
        "support" => "Support",
        "whatsapp" => "WhatsApp",
        _ => "Other",
    }
}

/// Changes every contact with this email and logs one event per contact changed. A no to marketing also goes on the
/// do-not-contact list, whether or not somebody is a contact; coming back takes it off again.
#[allow(clippy::too_many_arguments)]
pub async fn change(
    records: &Records,
    org: &str,
    email: &str,
    category: &str,
    enabled: bool,
    via: &str,
    by: &str,
    reason: Option<&str>,
) -> ApiResult<usize> {
    if category == "marketing" {
        if enabled {
            do_not_contact::came_back(records, org, "email", email, by).await?;
        } else {
            let why = ("unsubscribed", via, reason.unwrap_or_default());
            do_not_contact::block(records, org, "email", email, why, by).await?;
        }
    }
    of_contacts(records, org, email, category, enabled, via, by, reason).await
}

/// The contacts' side of a change.
#[allow(clippy::too_many_arguments)]
async fn of_contacts(
    records: &Records,
    org: &str,
    email: &str,
    category: &str,
    enabled: bool,
    via: &str,
    by: &str,
    reason: Option<&str>,
) -> ApiResult<usize> {
    let key = email.trim().to_lowercase();
    let mut changed = 0;
    for c in every(records, org, "contacts").await? {
        if text(&c.values, "email").map(|e| e.to_lowercase()) != Some(key.clone()) {
            continue;
        }
        let before = list(&c.values, "optedOut");
        let after = rules::apply_preference(&before, category, enabled);
        if after == before {
            continue;
        }
        let mut set = Map::new();
        set.insert("optedOut".into(), json!(after));
        save(records, org, "contacts", &c, set, by).await?;
        log(records, org, &c, category, enabled, (via, by, reason)).await?;
        changed += 1;
    }
    Ok(changed)
}

async fn log(
    records: &Records,
    org: &str,
    c: &RecordView,
    category: &str,
    enabled: bool,
    (via, by, reason): (&str, &str, Option<&str>),
) -> ApiResult<()> {
    let get = |k: &str| text(&c.values, k).unwrap_or_default();
    records
        .db
        .collection::<Document>(PREFERENCE_EVENTS)
        .insert_one(doc! {
            "orgId": org, "contact": &c.id, "email": get("email").to_lowercase(), "name": get("name"),
            "category": category, "action": if enabled { "opt-in" } else { "opt-out" }, "via": via, "by": by,
            "reason": reason.map_or(Bson::Null, |r| Bson::String(r.chars().take(500).collect())), "at": now_ms(),
        })
        .await?;
    Ok(())
}

/// Every contact with this phone number gets marketing on WhatsApp again, or no more.
pub async fn whatsapp(
    records: &Records,
    org: &str,
    phone: &str,
    enabled: bool,
    via: &str,
    by: &str,
) -> ApiResult<()> {
    for c in replies::contacts_of(records, org, "whatsapp", phone).await? {
        if flag(&c.values, "whatsappOptedOut").unwrap_or(false) != enabled {
            continue;
        }
        let mut set = Map::new();
        set.insert("whatsappOptedOut".into(), json!(!enabled));
        crate::social::keep(records, org, "contacts", &c.id, &set, by).await?;
        log(records, org, &c, "whatsapp", enabled, (via, by, None)).await?;
    }
    Ok(())
}

/// An address was taken off the do-not-contact list, so its contacts may get marketing again.
pub async fn agrees(
    records: &Records,
    org: &str,
    channel: &str,
    address: &str,
    by: &str,
) -> ApiResult<()> {
    if channel == "email" {
        of_contacts(records, org, address, "marketing", true, "team", by, None).await?;
        return Ok(());
    }
    whatsapp(records, org, address, true, "team", by).await
}

#[derive(Deserialize)]
struct UnsubscribeQuery {
    e: Option<String>,
    t: Option<String>,
    c: Option<String>,
    confirm: Option<String>,
    back: Option<String>,
    /// The kind of email the link was in, which the page puts first.
    k: Option<String>,
    /// The campaign recipient whose email the link was in.
    r: Option<String>,
}

/// The page an unsubscribe link opens. Nothing changes until the person presses a button, so mail scanners that open
/// links do not unsubscribe anyone.
async fn unsubscribe(
    State(state): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<UnsubscribeQuery>,
) -> ApiResult<Response> {
    let invalid = || {
        page(
            StatusCode::BAD_REQUEST,
            "This link is not valid",
            "<p>The link is incomplete or was changed. Use the link from your latest email.</p>",
        )
    };
    let (Some(email), Some(sig)) = (
        q.e.as_deref().map(str::trim).filter(|e| !e.is_empty()),
        q.t.as_deref(),
    ) else {
        return Ok(invalid());
    };
    let key = signing_key(&state.records.db).await?;
    if !rules::verify(&key, &org, email, sig) {
        return Ok(invalid());
    }
    let category = q.c.as_deref().unwrap_or("marketing");
    let own = mail_rules::load(&state.records, &org).await?;
    let kind = category.strip_prefix(mail_rules::PREFIX);
    let kind = match kind.map(|k| (k, own.label(k))) {
        Some((_, None)) => return Ok(invalid()),
        Some((k, Some(label))) => Some((k, label)),
        None => None,
    };
    if kind.is_none() && !rules::OPTIONAL.contains(&category) && category != "all" {
        return Ok(invalid());
    }
    let mut base = format!("/api/p/{org}/unsubscribe?e={}&t={sig}", url_encode(email));
    if let Some(r) = &q.r {
        base.push_str(&format!("&r={}", url_encode(r)));
    }
    if q.confirm.as_deref() == Some("1") {
        let enabled = q.back.as_deref() == Some("1");
        if let Some((key, label)) = kind {
            of_kind(&state.records, &org, email, (key, label), enabled).await?;
        }
        let cats: Vec<&str> = if kind.is_some() {
            Vec::new()
        } else if category == "all" {
            rules::OPTIONAL.to_vec()
        } else {
            vec![category]
        };
        for c in &cats {
            change(&state.records, &org, email, c, enabled, "link", email, None).await?;
        }
        if let Some(r) = &q.r
            && cats.contains(&"marketing")
        {
            let now = now_ms();
            campaign_engine::unsubscribed(&state.records, &org, r, email, !enabled, now).await?;
        }
        let what = if category == "all" {
            "any optional email".to_owned()
        } else if let Some((_, label)) = kind {
            label.to_owned()
        } else {
            format!("{} email", label(category).to_lowercase())
        };
        return Ok(if enabled {
            page(
                StatusCode::OK,
                "You are subscribed again",
                &format!("<p>{} will get {} again.</p>", escape(email), escape(&what)),
            )
        } else {
            page(
                StatusCode::OK,
                "You are unsubscribed",
                &format!(
                    "<p>{} will not get {} from us any more. Receipts, sign-in codes and legal notices still arrive.</p><p><a class=\"button\" href=\"{}&c={category}&confirm=1&back=1\">Undo</a></p>",
                    escape(email),
                    escape(&what),
                    escape(&base)
                ),
            )
        });
    }
    let mut buttons = String::new();
    // The kind the email was of comes first.
    let mut kinds: Vec<&mail_rules::MailKind> = own.kinds.iter().collect();
    kinds.sort_by_key(|k| q.k.as_deref() != Some(k.key.as_str()));
    for k in kinds {
        buttons.push_str(&format!(
            "<a class=\"button\" href=\"{}&c={}{}&confirm=1\">Stop {}</a>",
            escape(&base),
            mail_rules::PREFIX,
            escape(&k.key),
            escape(&k.label)
        ));
    }
    for c in rules::OPTIONAL {
        buttons.push_str(&format!(
            "<a class=\"button\" href=\"{}&c={c}&confirm=1\">Stop {}</a>",
            escape(&base),
            escape(&label(c).to_lowercase())
        ));
    }
    buttons.push_str(&format!(
        "<a class=\"button\" href=\"{}&c=all&confirm=1\">Stop all optional email</a>",
        escape(&base)
    ));
    Ok(page(
        StatusCode::OK,
        "Email preferences",
        &format!(
            "<p>Choose what {} should stop getting.</p><p>{buttons}</p>",
            escape(email)
        ),
    ))
}

/// Somebody leaves one of the organization's own kinds of email, or comes back to it.
async fn of_kind(
    records: &Records,
    org: &str,
    email: &str,
    (key, label): (&str, &str),
    gets: bool,
) -> ApiResult<()> {
    if !mail_rules::set(records, org, key, email, gets).await? {
        return Ok(());
    }
    let contacts = replies::contacts_of(records, org, "email", email).await?;
    let name = contacts.first().and_then(|c| text(&c.values, "name"));
    records
        .db
        .collection::<Document>(PREFERENCE_EVENTS)
        .insert_one(doc! {
            "orgId": org, "contact": contacts.first().map(|c| c.id.clone()), "email": email.to_lowercase(),
            "name": name.unwrap_or_default(), "category": format!("{}{key}", mail_rules::PREFIX), "label": label,
            "action": if gets { "opt-in" } else { "opt-out" }, "via": "link", "by": email, "reason": Bson::Null, "at": now_ms(),
        })
        .await?;
    Ok(())
}

fn url_encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

#[derive(Deserialize)]
struct SummaryQuery {
    days: Option<i64>,
}

/// Opt-outs and opt-ins over a range, and who is opted out now.
async fn summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<SummaryQuery>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let days = q.days.filter(|d| RANGES.contains(d)).unwrap_or(30);
    let since = now_ms() - days * DAY_MS;
    let events: Vec<Document> = state
        .records
        .db
        .collection::<Document>(PREFERENCE_EVENTS)
        .find(doc! { "orgId": &org, "at": { "$gte": since } })
        .sort(doc! { "at": -1 })
        .limit(5000)
        .await?
        .try_collect()
        .await?;
    let contacts = every(&state.records, &org, "contacts").await?;
    let opted: Vec<Vec<String>> = contacts
        .iter()
        .map(|c| list(&c.values, "optedOut"))
        .filter(|l| !l.is_empty())
        .collect();
    let fully = opted
        .iter()
        .filter(|l| rules::OPTIONAL.iter().all(|c| l.iter().any(|x| x == c)))
        .count();
    let (summary, by_category, by_source) = tally(&events);
    let log: Vec<Value> = events
        .iter()
        .take(200)
        .map(|e| {
            json!({
                "at": instant(e.get_i64("at").unwrap_or(0)), "email": e.get_str("email").unwrap_or_default(),
                "name": e.get_str("name").unwrap_or_default(), "category": e.get_str("category").unwrap_or_default(),
                "label": e.get_str("label").ok(),
                "action": e.get_str("action").unwrap_or_default(), "via": e.get_str("via").unwrap_or_default(),
                "by": e.get_str("by").unwrap_or_default(), "reason": e.get_str("reason").ok(),
            })
        })
        .collect();
    Ok(Json(json!({
        "days": days,
        "optOuts": summary.0, "cameBack": summary.1, "peopleOptedOut": opted.len(), "fullyOptedOut": fully,
        "byCategory": by_category, "bySource": by_source, "log": log,
    })))
}

type Tally = ((usize, usize), Vec<Value>, Vec<Value>);

/// Opt-outs and opt-ins in total, per category (in the screen's order) and per place the change was made.
pub fn tally(events: &[Document]) -> Tally {
    let mut cats: BTreeMap<(usize, String), (String, usize, usize)> = BTreeMap::new();
    let mut sources: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let (mut out, mut back) = (0, 0);
    for e in events {
        let category = e.get_str("category").unwrap_or_default();
        let opt_out = e.get_str("action") == Ok("opt-out");
        let pos = rules::OPTIONAL
            .iter()
            .position(|c| *c == category)
            .unwrap_or(usize::MAX);
        // One of the organization's own kinds is told with its name.
        let name = e.get_str("label").unwrap_or_else(|_| label(category));
        let entry = cats
            .entry((pos, category.to_owned()))
            .or_insert_with(|| (name.to_owned(), 0, 0));
        let src = sources
            .entry(e.get_str("via").unwrap_or("other").to_owned())
            .or_default();
        if opt_out {
            out += 1;
            entry.1 += 1;
            src.0 += 1;
        } else {
            back += 1;
            entry.2 += 1;
            src.1 += 1;
        }
    }
    let by_category = cats
        .into_iter()
        .map(|((_, c), (l, o, i))| json!({ "category": c, "label": l, "optOuts": o, "optIns": i }))
        .collect();
    let by_source = sources
        .into_iter()
        .map(|(s, (o, i))| json!({ "source": s, "optOuts": o, "optIns": i }))
        .collect();
    ((out, back), by_category, by_source)
}

#[derive(Deserialize)]
struct SetInput {
    email: String,
    category: String,
    enabled: bool,
    reason: Option<String>,
}

/// A change made by the team (for example after a phone call).
async fn set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SetInput>,
) -> ApiResult<Json<Value>> {
    let who = manager(&state, &headers, &org).await?;
    rules::check_preference(&input.category, input.enabled).map_err(refuse)?;
    if rules::REQUIRED.contains(&input.category.as_str()) {
        return Ok(Json(json!({ "changed": 0 })));
    }
    if input.email.trim().is_empty() {
        return Err(refuse("Enter the email address."));
    }
    let changed = change(
        &state.records,
        &org,
        &input.email,
        &input.category,
        input.enabled,
        "team",
        &who.email,
        input.reason.as_deref(),
    )
    .await?;
    if changed == 0 {
        return Err(refuse(
            "No contact has that email address, or nothing changed.",
        ));
    }
    Ok(Json(json!({ "changed": changed })))
}

#[derive(Deserialize)]
struct LinkQuery {
    email: String,
}

/// The unsubscribe link for one address, to put in an email.
async fn link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<LinkQuery>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    if q.email.trim().is_empty() {
        return Err(refuse("Enter the email address."));
    }
    let url = crate::api_outreach::unsubscribe_url(
        &state.records,
        &state.cfg.public_origin,
        &org,
        &q.email,
    )
    .await?;
    Ok(Json(json!({ "url": url })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tallies_preference_changes() {
        let ev = |c: &str, a: &str, via: &str| doc! { "category": c, "action": a, "via": via };
        let events = vec![
            ev("support", "opt-out", "link"),
            ev("marketing", "opt-out", "link"),
            ev("marketing", "opt-out", "team"),
            ev("marketing", "opt-in", "link"),
        ];
        let ((out, back), cats, sources) = tally(&events);
        assert_eq!((out, back), (3, 1));
        assert_eq!(
            cats[0],
            json!({ "category": "marketing", "label": "Marketing", "optOuts": 2, "optIns": 1 })
        );
        assert_eq!(cats[1]["category"], "support");
        assert_eq!(
            sources[0],
            json!({ "source": "link", "optOuts": 2, "optIns": 1 })
        );
        assert_eq!(
            sources[1],
            json!({ "source": "team", "optOuts": 1, "optIns": 0 })
        );
    }
}
