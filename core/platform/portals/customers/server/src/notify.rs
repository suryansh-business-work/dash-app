//! Messages to customers. The portal only writes them; Communications sends them (`customers.notices.*`).

use crate::kit::{Get, notice, reach};
use crate::settings;
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::json;

fn hello(c: &RecordView) -> String {
    format!(
        "Hello {}",
        c.s("name").split_whitespace().next().unwrap_or("there")
    )
}

async fn tell(
    records: &Records,
    org: &str,
    c: &RecordView,
    kind: &str,
    subject: &str,
    body: &str,
) -> ApiResult<bool> {
    let Some((channel, to)) = reach(&c.values) else {
        return Ok(false);
    };
    if !settings::load(records, org).await?.notify_customers {
        return Ok(false);
    }
    notice(
        records,
        org,
        (channel, &to),
        kind,
        (subject, body),
        json!({ "customer": c.id }),
    )
    .await?;
    crate::inbox::add(records, org, c, kind, (subject, body)).await?;
    Ok(true)
}

/// The sign-in code. It goes out whatever the rules say.
pub async fn code(records: &Records, org: &str, phone: &str, code: &str) -> ApiResult<()> {
    let body = format!("{code} is your sign-in code. It works for 10 minutes. Do not share it.");
    notice(
        records,
        org,
        ("whatsapp", phone),
        "code",
        ("Your sign-in code", &body),
        json!({}),
    )
    .await
}

pub async fn points(
    records: &Records,
    org: &str,
    c: &RecordView,
    n: f64,
    why: &str,
) -> ApiResult<()> {
    let body = format!(
        "{}, you got {n} points: {why}. You have {} points now.",
        hello(c),
        c.f("points")
    );
    tell(records, org, c, "points", "You got points", &body)
        .await
        .map(|_| ())
}

pub async fn birthday(records: &Records, org: &str, c: &RecordView, n: u32) -> ApiResult<()> {
    let body = format!("{}, happy birthday! We added {n} points for you.", hello(c));
    tell(records, org, c, "birthday", "Happy birthday", &body)
        .await
        .map(|_| ())
}

pub async fn voucher(
    records: &Records,
    org: &str,
    c: &RecordView,
    v: &RecordView,
) -> ApiResult<()> {
    let body = format!(
        "{}, your voucher for {} is {}. Show it until {}.",
        hello(c),
        v.s("what"),
        v.s("code"),
        v.s("until")
    );
    tell(records, org, c, "reward", "Your voucher", &body)
        .await
        .map(|_| ())
}

pub async fn reply(records: &Records, org: &str, c: &RecordView, words: &str) -> ApiResult<()> {
    let body = format!("{}, thank you for your feedback. {words}", hello(c));
    tell(records, org, c, "reply", "About your feedback", &body)
        .await
        .map(|_| ())
}

/// An offer, only to a customer who may get them.
pub async fn offer(
    records: &Records,
    org: &str,
    c: &RecordView,
    subject: &str,
    words: &str,
) -> ApiResult<bool> {
    if c.values.get("marketing") == Some(&json!(false)) {
        return Ok(false);
    }
    tell(records, org, c, "offer", subject, words).await
}
