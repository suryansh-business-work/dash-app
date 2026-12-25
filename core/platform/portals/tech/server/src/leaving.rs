//! Customers who ask in one of the organization's apps for their account to be deleted. They prove their phone there, and
//! the Customers portal tells it (`customers.account-deletions.*`); from then on it is a request like any other: it
//! waits the organization's days, and Tech's answer (`tech.deletion-requests.*`, whose `source` names their wish)
//! carries the day back to the app. The request is of the phone alone: an email that a customer typed proves nothing.

use crate::accounts::{self, DELETIONS};
use crate::clock::{parse, text};
use crate::deletions::{REASON_MAX, RequestInput};
use crate::holdings;
use mongodb::bson::DateTime;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::kit::locked;
use portal_engine::reactions::source_ref;
use portal_engine::records::{Actor, RecordView, Records};

/// What the Customers portal calls such a wish.
pub const ASKED: &str = "customers.account-deletions.";
pub const HEARD: [&str; 2] = [
    "customers.account-deletions.created",
    "customers.account-deletions.updated",
];
/// Who the history names for what a customer did in an app.
const CUSTOMER: &str = "customer-app@visitor";

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !HEARD.contains(&ev.kind.as_str()) || ev.source != "customers" {
        return Ok(());
    }
    let Some(source) = source_ref(ev) else {
        return Ok(());
    };
    let status = ev.data["values"]["status"].as_str().unwrap_or_default();
    if !["waiting", "kept"].contains(&status) {
        return Ok(());
    }
    let org = &ev.org_id;
    locked(records, org, &source, async {
        let known = records.find_by_source(org, DELETIONS, &source).await?;
        let request = match known {
            Some(r) => r,
            None => match begin(records, ev, &source).await? {
                Some(r) => r,
                None => return Ok(()),
            },
        };
        if status == "kept" {
            keep(records, org, &request).await?;
        }
        Ok(())
    })
    .await
}

/// A new request of the phone in the event; none when there is no phone.
async fn begin(records: &Records, ev: &Envelope, source: &str) -> ApiResult<Option<RecordView>> {
    let org = &ev.org_id;
    let word = |k: &str| {
        let said = ev.data["values"][k].as_str().unwrap_or_default();
        said.trim().to_owned()
    };
    let phone = word("phone");
    if phone.is_empty() {
        return Ok(None);
    }
    let input = RequestInput {
        phone: Some(phone.clone()),
        name: Some(word("name")),
        reason: Some(word("reason").chars().take(REASON_MAX).collect()),
        channel: Some("app".into()),
        ..RequestInput::default()
    };
    let values = accounts::values_for(records, org, &input).await?;
    let by = Actor {
        email: CUSTOMER.into(),
        hops: ev.hops + 1,
    };
    let source = Some(source.to_owned());
    let made = records.create(org, DELETIONS, &values, source, &by).await?;
    accounts::began(records, org, &made, CUSTOMER).await?;
    let at = DateTime::from_millis(parse(&ev.occurred_at).unwrap_or_default());
    holdings::customer(records, org, &phone, &word("customer"), at).await?;
    Ok(Some(made))
}

/// The customer took it back.
async fn keep(records: &Records, org: &str, r: &RecordView) -> ApiResult<()> {
    match text(&r.values, "status").as_deref() {
        Some("pending") => {
            let note = Some("Taken back in the app");
            accounts::cancel(records, org, &r.id, note, CUSTOMER).await?;
        }
        Some("completed") => {
            let late = "Taken back in the app after the request was closed as deleted";
            accounts::remark(records, org, r, late, CUSTOMER).await?;
        }
        _ => {}
    }
    Ok(())
}
