//! Messages to customers. The portal only writes them; Communications sends them (`fleet.notices.*`).

use crate::jobs;
use crate::kit::{Get, notice, reach, vals};
use crate::settings;
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};

async fn tell(
    records: &Records,
    org: &str,
    job: &RecordView,
    to: Value,
    kind: &str,
    text: (&str, &str),
) -> ApiResult<()> {
    let Some((channel, address)) = reach(&vals(to)) else {
        return Ok(());
    };
    if settings::load(records, org).await?.notify_customers {
        let about = json!({ "job": job.id });
        notice(records, org, (channel, &address), kind, text, about).await?;
    }
    Ok(())
}

/// The rider has the goods: everybody who gets some hears where to follow them, and their own code.
pub async fn left(records: &Records, org: &str, job: &RecordView) -> ApiResult<()> {
    let coded = settings::load(records, org).await?.proof == "code";
    for s in jobs::stops(records, org, &job.id).await? {
        if s.s("kind") != "drop" || s.s("status") != "waiting" {
            continue;
        }
        let code = match jobs::code(records, &s.id).await? {
            Some(c) if coded => format!(
                " Give the rider this code: {}.",
                c.get_str("code").unwrap_or_default()
            ),
            _ => String::new(),
        };
        let cash = match s.f("cod") {
            0.0 => String::new(),
            c => format!(" Please keep {c} ready."),
        };
        let body = format!(
            "{} is on the way to you with {}.{cash}{code} Follow it: {}",
            job.s("riderName"),
            named(job),
            job.s("trackUrl")
        );
        let to = json!({ "phone": s.s("phone") });
        tell(
            records,
            org,
            job,
            to,
            "picked-up",
            ("Your delivery is on its way", &body),
        )
        .await?;
    }
    Ok(())
}

fn named(job: &RecordView) -> &str {
    match job.s("reference") {
        "" => job.s("number"),
        own => own,
    }
}

/// How a job ended. Dine tells its own guests.
pub async fn job(records: &Records, org: &str, job: &RecordView, kind: &str) -> ApiResult<()> {
    if job.s("portal") == "dine" {
        return Ok(());
    }
    let (subject, body) = if kind == "delivered" {
        (
            "Delivered",
            format!(
                "{} was delivered. How was it? {}",
                named(job),
                job.s("trackUrl")
            ),
        )
    } else {
        (
            "Not delivered",
            format!("{} could not be delivered: {}.", named(job), job.s("why")),
        )
    };
    let to = json!({ "phone": job.s("phone"), "email": job.s("email") });
    tell(records, org, job, to, kind, (subject, &body)).await
}
