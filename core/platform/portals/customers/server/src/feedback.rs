//! What customers say: a rating of one to five with words, from an app or taken down by the team, and the answer to it.

use crate::kit::{Get, invalid, must, now_ms, patch, stamp, vals};
use crate::{notify, people};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Said {
    /// 1 (bad) to 5 (very good).
    pub rating: u8,
    #[serde(default)]
    pub comment: String,
    /// What it is about: an order number, a visit.
    #[serde(default)]
    pub about: String,
    /// The portal it is about, such as salon.
    #[serde(default)]
    pub portal: String,
}

pub async fn take(
    records: &Records,
    org: &str,
    customer: &RecordView,
    s: &Said,
    who: &Actor,
) -> ApiResult<RecordView> {
    if !(1..=5).contains(&s.rating) {
        return Err(invalid("rating", "Choose 1 to 5."));
    }
    for (field, text, most) in [("comment", &s.comment, 2000), ("about", &s.about, 200)] {
        if text.chars().count() > most {
            return Err(invalid(field, format!("Use up to {most} letters.")));
        }
    }
    let portal = if s.portal.is_empty() {
        "customers"
    } else {
        &s.portal
    };
    let v = vals(json!({
        "name": customer.s("name"), "customer": customer.id, "rating": s.rating, "comment": s.comment.trim(), "about": s.about.trim(),
        "portal": portal, "status": "new",
    }));
    let made = records.create(org, "feedback", &v, None, who).await?;
    people::count(records, org, &customer.id, who).await?;
    Ok(made)
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Answer {
    /// The answer the customer gets; empty to close the feedback without one.
    #[serde(default)]
    pub reply: String,
}

pub async fn answer(
    records: &Records,
    org: &str,
    id: &str,
    a: &Answer,
    who: &Actor,
) -> ApiResult<RecordView> {
    let words = a.reply.trim();
    if words.chars().count() > 1000 {
        return Err(invalid("reply", "Use up to 1000 letters."));
    }
    let f = must(records, org, "feedback", id).await?;
    if words.is_empty() {
        return patch(
            records,
            org,
            "feedback",
            id,
            &vals(json!({ "status": "closed" })),
            who,
        )
        .await;
    }
    let v = vals(json!({ "status": "answered", "reply": words, "repliedAt": stamp(now_ms()) }));
    let after = patch(records, org, "feedback", id, &v, who).await?;
    if let Some(c) = records.get(org, "customers", f.s("customer")).await? {
        notify::reply(records, org, &c, words).await?;
    }
    Ok(after)
}
