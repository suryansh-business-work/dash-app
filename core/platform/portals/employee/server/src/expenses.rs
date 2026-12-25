//! Expense claims: the rules for every way one is written (the module's own API, AI apps, workflows, Finance's
//! events), and taking one back. A claim is its person's only until Finance decides.

use crate::notices::{self, Notice};
use crate::rules::{self, TeamDecision, same_email, text};
use crate::store::{self, Me, clash, status_is};
use crate::team;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::files;
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};

const MODULE: &str = "expense-claims";
const NOT_FOUND: &str = "Expense claim not found";
pub const EVENTS: [&str; 1] = ["employee.expense-claims.created"];
/// Written by the manager's answer only.
const ANSWER: [&str; 4] = ["managerDecision", "managerNote", "managerBy", "managerAt"];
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
    for key in ANSWER {
        // A claim that changed is not the one that the manager answered.
        draft.values.insert(key.into(), Value::Null);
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
    let claim = me.own_record(MODULE, id, NOT_FOUND).await?;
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

/// A claim that still waits for the manager's opinion.
pub fn waits_for_manager(r: &RecordView) -> bool {
    status_is(r, "submitted") && text(&r.values, "managerDecision").is_none()
}

/// A claim of someone this person answers for.
async fn of_team(me: &Me<'_>, id: &str) -> ApiResult<RecordView> {
    let people = team::emails(&team::answers_for(me).await?);
    team::about(me, MODULE, &people)
        .await?
        .into_iter()
        .find(|r| r.id == id)
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))
}

/// The manager's opinion on a claim of someone they answer for: Finance reads it and has the last word.
pub async fn decide(me: &Me<'_>, id: &str, input: &TeamDecision) -> ApiResult<RecordView> {
    let r = of_team(me, id).await?;
    if !status_is(&r, "submitted") {
        return Err(closed(&text(&r.values, "status").unwrap_or_default()));
    }
    let (saved, by, decision) = team::answer(me, MODULE, &r, input).await?;
    let what = text(&saved.values, "description").unwrap_or_default();
    let n = Notice {
        kind: "expense",
        subject: format!("Your manager {decision} your expense claim: {what}"),
        text: format!(
            "{by} {decision} your claim \"{what}\".{} Finance decides next.",
            notices::said(&saved.values, "managerNote")
        ),
        link: notices::link("employee", me.org, "expenses"),
    };
    let to: Vec<String> = text(&saved.values, "employee").into_iter().collect();
    let key = format!("expense:{id}:manager:{}", saved.version);
    notices::tell_after(me, &key, &to, &n).await;
    Ok(saved)
}

/// The uploaded bill of a claim, for the manager who answers it.
pub async fn bill(me: &Me<'_>, id: &str) -> ApiResult<Response> {
    let gone = || ApiError::not_found("This claim has no receipt.");
    let r = of_team(me, id).await?;
    let file = r.values.get("bill").and_then(|b| b["id"].as_str());
    let (meta, bytes) = files::bytes(&me.records.db, me.org, file.ok_or_else(gone)?)
        .await?
        .ok_or_else(gone)?;
    let headers = [
        (header::CONTENT_TYPE, meta.mime),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
        (header::CACHE_CONTROL, "private, no-store".into()),
        // The same as the engine's own downloads: a stored file never runs scripts here.
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; object-src 'self'"
                .into(),
        ),
    ];
    Ok((headers, bytes).into_response())
}

/// A new claim is told to the manager, and to whoever stands in for them.
pub async fn on_event(
    records: &Records,
    ev: &Envelope,
) -> ApiResult<Option<(Vec<String>, Notice)>> {
    let values = &ev.data["values"];
    let said = |key: &str| values[key].as_str().unwrap_or_default();
    let Some(p) = store::profile_of(records, &ev.org_id, said("employee")).await? else {
        return Ok(None);
    };
    let mut to = team::deciders(records, &ev.org_id, &p).await?;
    to.retain(|e| !same_email(e, &ev.actor));
    let who = text(&p.values, "name").unwrap_or_else(|| said("employee").to_owned());
    let what = said("description");
    let n = Notice {
        kind: "expense",
        subject: format!("{who} claims an expense: {what}"),
        text: format!(
            "{who} sent the expense claim \"{what}\". Say what you think of it; Finance decides."
        ),
        link: notices::link("employee", &ev.org_id, "team"),
    };
    Ok(Some((to, n)))
}
