//! A bug somebody outside the organization may read, through a link of the engine's public pages (`/s/<token>`): the
//! customer who reported it, or an agency that fixes it. The page shows what is broken and how to see it. It never
//! shows people, files, the stack, addresses inside the organization or the ticket.

use crate::steps;
use crate::util::{Who, field, int, live, text};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::{NewLink, PageCtx, PublicPage};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

/// The kind of page, and of the links that open it.
pub const KIND: &str = "bug";
const DAY: Duration = Duration::from_secs(24 * 3600);
const MAX_ACTIVE: usize = 20;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewShare {
    /// Days until the link stops working (1 to 365); without it the link works until it is revoked.
    #[serde(default)]
    pub expires_in_days: Option<u32>,
}

/// A new link; the answer is the only time its `url` is shown.
pub async fn create(
    records: &Records,
    org: &str,
    who: &Who,
    bug: &str,
    new: &NewShare,
) -> ApiResult<Value> {
    live(records, org, "bugs", bug).await?;
    if new.expires_in_days.is_some_and(|d| !(1..=365).contains(&d)) {
        return Err(field("expiresInDays", "Choose from 1 to 365 days."));
    }
    let links = records.links();
    let made = links.list(org, Some(KIND), Some(bug)).await?;
    if made.iter().filter(|l| l.status == "active").count() >= MAX_ACTIVE {
        return Err(ApiError::bad_request(
            "This bug has 20 working links. Revoke one you no longer need first.",
        ));
    }
    let mut link = NewLink::new(KIND, bug, &who.email);
    if let Some(days) = new.expires_in_days {
        link = link.expires_in(DAY * days);
    }
    Ok(json!(links.create(org, link).await?))
}

pub fn page() -> PublicPage {
    PublicPage::new(KIND, |ctx: PageCtx| async move { view(&ctx).await })
}

async fn view(ctx: &PageCtx) -> ApiResult<Value> {
    let (records, org) = (&ctx.records, ctx.org.as_str());
    let bug = live(records, org, "bugs", &ctx.link.subject).await?;
    let v = &bug.values;
    let label = |key: &str| {
        let value = text(v, key);
        records
            .choices(org, "bugs", key)
            .into_iter()
            .find(|(known, _)| known == value)
            .map_or_else(|| value.to_owned(), |(_, label)| label)
    };
    let project = records.get(org, "projects", text(v, "project")).await?;
    Ok(json!({
        "title": text(v, "title"),
        "project": project.map(|p| text(&p.values, "name").to_owned()),
        "status": text(v, "status"), "statusLabel": label("status"),
        "severity": text(v, "severity"), "severityLabel": label("severity"),
        "environment": label("environment"), "build": text(v, "build"), "dueDate": text(v, "dueDate"),
        "description": text(v, "description"),
        "steps": steps::parse(text(v, "steps")).into_iter().map(|s| s.said()).collect::<Vec<_>>(),
        "occurrences": int(v, "occurrences").max(1),
        "createdAt": bug.created_at, "updatedAt": bug.updated_at,
    }))
}
