//! Messages to clients. The portal only writes them; Communications sends them (`salon.notices.*`).

use crate::kit::{Get, local_text, ms, notice, reach};
use crate::settings;
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::json;

fn hello(name: &str) -> String {
    let first = name.split_whitespace().next().unwrap_or("there");
    format!("Hello {first}")
}

/// Tells the client of an appointment that something about it changed.
pub async fn appointment(
    records: &Records,
    org: &str,
    a: &RecordView,
    kind: &str,
) -> ApiResult<()> {
    let at = local_text(records, org, ms(a.s("startsAt")).unwrap_or(0)).await;
    let (hi, what, number) = (hello(a.s("clientName")), a.s("what"), a.s("number"));
    let (subject, body) = match kind {
        "booked" => (
            "Appointment booked",
            format!("{hi}, your appointment {number} is booked for {at}: {what}."),
        ),
        "moved" => (
            "Appointment moved",
            format!("{hi}, your appointment {number} is now at {at}: {what}."),
        ),
        "cancelled" => (
            "Appointment cancelled",
            format!("{hi}, your appointment {number} at {at} is cancelled."),
        ),
        "reminder" => (
            "See you soon",
            format!("{hi}, we expect you at {at} for {what}. Your appointment is {number}."),
        ),
        _ => (
            "Thank you",
            format!(
                "{hi}, thank you for your visit {number}: {what}. Total {:.2}, paid {:.2}.",
                a.f("total"),
                a.f("paid")
            ),
        ),
    };
    let client = records.get(org, "clients", a.s("client")).await?;
    let about = json!({ "appointment": a.id });
    send(records, org, client.as_ref(), kind, (subject, &body), about).await
}

/// Tells a client about a package or membership they bought.
pub async fn plan(
    records: &Records,
    org: &str,
    client: &RecordView,
    kind: &str,
    name: &str,
    until: &str,
) -> ApiResult<()> {
    let body = format!(
        "{}, your {name} is ready to use until {until}.",
        hello(client.s("name"))
    );
    let text = (name, body.as_str());
    send(records, org, Some(client), kind, text, json!({})).await
}

async fn send(
    records: &Records,
    org: &str,
    client: Option<&RecordView>,
    kind: &str,
    text: (&str, &str),
    more: serde_json::Value,
) -> ApiResult<()> {
    let to = client.and_then(|c| reach(&c.values));
    match to {
        Some((channel, to)) if settings::load(records, org).await?.notify_clients => {
            notice(records, org, (channel, &to), kind, text, more).await
        }
        _ => Ok(()),
    }
}
