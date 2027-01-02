//! Social media with the networks behind it. Integrations holds the accounts and talks to the networks; it tells this
//! portal about accounts, posts, comments, direct messages and mentions (`integrations.social-*`), and this portal
//! asks for what should be done there (`marketing.social-requests.created`).
//!
//! Everything that goes out, by a person, by AI or by a rule, is one document of [`queue`]; what goes out by itself
//! passes [`automation::check`] right before it leaves.

mod accounts;
mod ads;
mod api;
mod audit;
mod automation;
pub mod chats;
pub mod comments;
pub mod followers;
mod mentions;
pub mod people;
mod queue;
mod replies;
mod review;
mod rules;
pub mod team;
#[cfg(test)]
mod tests;
mod tools;
mod tracked;
mod triage;

pub use ads::spent as ad_spend;

pub use api::router;
pub use people::LEAD;
pub use tools::tools;

use crate::common::{live, save};
use crate::util::parse_instant;
use axum::http::StatusCode;
use mongodb::bson::{Document, doc};
use portal_engine::ai::PromptDef;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde_json::{Map, Value};

/// Who the portal's own automatic work is done as.
pub const SYSTEM: &str = "automation@dashapp.cloud";
pub const HOUR: i64 = 3_600_000;
pub const DAY: i64 = 24 * HOUR;

pub fn bindings() -> [String; 7] {
    [
        "accounts", "posts", "comments", "messages", "mentions", "answers", "ads",
    ]
    .map(|m| format!("integrations.social-{m}.#"))
}

pub fn prompts() -> Vec<PromptDef> {
    let mut all = triage::prompts();
    all.extend(chats::prompts());
    all.extend(automation::prompts());
    all.extend(people::prompts());
    all.extend(review::prompts());
    all
}

pub fn indexes() -> Vec<(&'static str, Vec<Document>)> {
    let mut all = vec![
        (accounts::ACCOUNTS, vec![doc! { "orgId": 1 }]),
        (
            accounts::POSTS,
            vec![doc! { "orgId": 1, "data.connection": 1, "data.at": -1 }],
        ),
        (
            comments::COMMENTS,
            vec![
                doc! { "orgId": 1, "data.item": 1 },
                doc! { "orgId": 1, "data.decided": 1, "data.at": 1 },
            ],
        ),
        (
            queue::ACTIONS,
            vec![
                doc! { "orgId": 1, "data.state": 1, "data.due": 1 },
                doc! { "orgId": 1, "data.item": 1 },
                doc! { "orgId": 1, "data.chat": 1 },
            ],
        ),
        (
            chats::CHATS,
            vec![doc! { "orgId": 1, "data.status": 1, "data.lastAt": -1 }],
        ),
        (
            chats::MESSAGES,
            vec![
                doc! { "orgId": 1, "data.chat": 1, "data.at": -1 },
                doc! { "orgId": 1, "data.decided": 1, "data.at": 1 },
            ],
        ),
        (mentions::MENTIONS, vec![doc! { "orgId": 1, "data.at": -1 }]),
        (
            tracked::LINKS,
            vec![doc! { "orgId": 1, "data.chat": 1, "at": -1 }],
        ),
        (review::REVIEWS, vec![doc! { "orgId": 1, "at": -1 }]),
    ];
    all.extend(followers::indexes());
    all
}

/// Is it about social accounts? Everything here may come twice, late and in any order.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<bool> {
    let Some(kind) = ev.kind.strip_prefix("integrations.social-") else {
        return Ok(false);
    };
    let (org, v) = (ev.org_id.as_str(), &ev.data["values"]);
    match kind.split('.').next().unwrap_or_default() {
        "accounts" => accounts::on_account(records, org, v).await?,
        "posts" => accounts::on_posts(records, org, v).await?,
        "comments" => comments::on_comment(records, org, v).await?,
        "messages" => chats::on_message(records, org, v).await?,
        "mentions" => mentions::on_mention(records, org, v).await?,
        "ads" => ads::on_ads(records, org, v).await?,
        "answers" => queue::on_answer(records, ev).await?,
        _ => {}
    }
    Ok(true)
}

/// Every minute: what nobody answered, reading new comments with AI, choosing automatic answers, and sending what
/// is due.
pub async fn tick(records: &Records, now: i64) -> ApiResult<()> {
    let coll = records.db.collection::<Document>(accounts::ACCOUNTS);
    for org in coll.distinct("orgId", doc! {}).await? {
        let Some(org) = org.as_str() else { continue };
        if let Err(e) = run(records, org, now).await {
            tracing::warn!(org = %org, error = %e.message, "social work failed");
        }
    }
    Ok(())
}

pub async fn run(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    queue::tidy(records, org, now).await?;
    let s = automation::load(records, org).await?;
    triage::sweep(records, org, &s, now).await?;
    automation::choose(records, org, &s, now).await?;
    queue::send_due(records, org, &s, now).await?;
    followers::send_due(records, org, now).await
}

/// An owner or admin decided about an answer of a member.
pub use queue::decided;

/// Changes some values of a record, whoever else changes it at the same moment; nothing when it is gone.
pub async fn keep(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    set: &Map<String, Value>,
    by: &str,
) -> ApiResult<()> {
    let mut tries = 0;
    loop {
        let Ok(now) = live(records, org, module, id).await else {
            return Ok(());
        };
        match save(records, org, module, &now, set.clone(), by).await {
            Err(e) if e.status == StatusCode::CONFLICT && tries < 20 => tries += 1,
            r => return r.map(|_| ()),
        }
    }
}

/// A time of an event in milliseconds; now when it says none.
fn at(v: &Value) -> i64 {
    v.as_str()
        .and_then(parse_instant)
        .unwrap_or_else(crate::util::now_ms)
}

pub fn cut(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let short: String = s.chars().take(max - 1).collect();
    format!("{short}…")
}

/// An address that can be opened; nothing for anything else.
fn web(v: &Value) -> Option<String> {
    crate::common::opt(v).filter(|u| {
        (u.starts_with("https://") || u.starts_with("http://")) && u.chars().count() <= 2000
    })
}

/// A handle or the address of a profile as one can compare them: `@Cafe.One` and `https://x.com/cafe.one/` are one.
fn plain(s: &str) -> String {
    let s = s.trim().trim_end_matches('/');
    let s = s.rsplit('/').next().unwrap_or(s);
    s.trim_start_matches('@').to_lowercase()
}
