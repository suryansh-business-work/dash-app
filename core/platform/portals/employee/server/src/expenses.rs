//! Expense claims: the rules for every way one is written (the module's own API, AI apps, workflows, Finance's
//! events), and taking one back. A claim is its person's only until Finance decides.

use crate::rules::{self, text};
use crate::store::{self, Me, clash};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};

/// What only this portal and Finance fill; what a form sends for them is ignored.
const MANAGED: [&str; 5] = [
    "claimNumber",
    "reviewNote",
    "reviewedAt",
    "paidOn",
    "paymentReference",
];
const DECIDED: &str =
    "Finance has already decided this claim, so it cannot change. Send a new claim instead.";
const WITHDRAWN: &str = "You withdrew this claim, so it cannot change. Send a new claim instead.";

/// Where the uploaded bill of a claim opens, for Finance's copy.
fn bill_link(org: &str, values: &Map<String, Value>) -> Option<String> {
    let id = values.get("bill")?.get("id")?.as_str()?;
    Some(format!("{}/api/o/{org}/files/{id}", portal_url("employee")))
}

fn closed(status: &str) -> ApiError {
    clash(if status == "withdrawn" {
        WITHDRAWN
    } else {
        DECIDED
    })
}

pub async fn before_write(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    if draft.via == Via::Reaction {
        // Finance turning down a claim that was taken back changes nothing; an approval or a payment does.
        if draft.was("status") == "withdrawn" && draft.text("status") == "rejected" {
            draft.values.insert("status".into(), json!("withdrawn"));
        }
        return Ok(());
    }
    if draft.current.is_some() && draft.was("status") != "submitted" {
        return Err(closed(draft.was("status")));
    }
    match draft.kind {
        WriteKind::Delete => {
            return Err(clash(
                "Finance already has this claim. Withdraw it instead of deleting it.",
            ));
        }
        WriteKind::Restore => return Ok(()),
        WriteKind::Create | WriteKind::Update => {}
    }
    if !matches!(draft.text("status"), "" | "submitted") {
        return Err(ApiError::forbidden(
            "Only Finance decides an expense claim, on the Finance portal.",
        ));
    }
    rules::check_claim(&draft.values, &store::today(records, &draft.org).await)
        .map_err(ApiError::invalid)?;
    for key in MANAGED {
        let kept = draft
            .current
            .as_ref()
            .and_then(|c| c.values.get(key))
            .cloned();
        draft.values.insert(key.into(), kept.unwrap_or(Value::Null));
    }
    let before = draft
        .current
        .as_ref()
        .and_then(|c| bill_link(&draft.org, &c.values));
    if let Some(link) = bill_link(&draft.org, &draft.values) {
        draft.values.insert("receipt".into(), json!(link));
    } else if before.is_some_and(|b| b == draft.text("receipt")) {
        draft.values.insert("receipt".into(), Value::Null);
    }
    if draft.text("claimNumber").is_empty() {
        let number = store::next_number(records, &draft.org, "expense-claims", "EXP").await?;
        draft.values.insert("claimNumber".into(), json!(number));
    }
    Ok(())
}

/// Files a claim of this person, with the same rules as the form on the page.
pub async fn file(me: &Me<'_>, mut values: Map<String, Value>) -> ApiResult<RecordView> {
    values.insert("employee".into(), json!(me.email));
    values.insert("status".into(), json!("submitted"));
    let mut draft = Draft {
        org: me.org.to_owned(),
        module: "expense-claims".into(),
        via: Via::Api,
        kind: WriteKind::Create,
        actor: me.email.to_owned(),
        current: None,
        values,
    };
    before_write(me.records, &mut draft).await?;
    me.records
        .create(me.org, "expense-claims", &draft.values, None, &me.actor())
        .await
}

pub async fn withdraw(me: &Me<'_>, id: &str) -> ApiResult<RecordView> {
    let claim = me
        .own_record("expense-claims", id, "Expense claim not found")
        .await?;
    let status = text(&claim.values, "status").unwrap_or_default();
    if status != "submitted" {
        return Err(closed(&status));
    }
    // Finance follows a claim only while it is submitted: the note reaches its copy first, then the claim closes.
    let warning = format!(
        "Withdrawn by the employee on {}. Do not pay.",
        rules::day_name(&store::today(me.records, me.org).await)
    );
    let notes = match text(&claim.values, "notes") {
        Some(n) => format!("{warning}\n{n}"),
        None => warning,
    };
    let noted = me
        .save(
            "expense-claims",
            &claim,
            store::set([("notes", json!(notes))]),
        )
        .await?;
    me.save(
        "expense-claims",
        &noted,
        store::set([("status", json!("withdrawn"))]),
    )
    .await
}
