//! A change of access that another portal asks for in an approval request (HR: an account for someone hired, its removal
//! on the last day). The request carries `access: { action, email, name, role, portals }`; once an owner or admin of the
//! organization approved it, Admin asks for that change itself on the day the request names ([`run`]), under the
//! approver's name and the rules of [`crate::access`], and only once. How it went is in the request's `accessStatus` and
//! `accessAnswer`, so `admin.approvals.updated` tells the portal that asked.

use crate::access::{self, Action};
use crate::people::{self, Ask, CHANGES, Caller, Line};
use crate::routes::{invalid, live, save, str_of};
use axum::http::StatusCode;
use mongodb::bson::{Bson, DateTime, doc};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use portal_engine::schedule::Schedule;
use portal_engine::tenancy;
use portal_engine::values::{is_email, parse_date};
use serde_json::{Map, Value, json};
use std::time::Duration;

const APPROVALS: &str = "approvals";
/// `accessStatus`: approved and waiting for its day, asked of the super-admin, and how that ended.
pub const PLANNED: &str = "planned";
const ASKED: &str = "asked";
const DONE: &str = "done";
const REFUSED: &str = "refused";
const CANCELLED: &str = "cancelled";
/// A run that stopped halfway is picked up after this long.
const STUCK_MS: i64 = 10 * 60_000;

/// The source of the change that a request led to.
pub fn source(approval: &str) -> String {
    format!("approvals:{approval}")
}

/// Does the request ask for a change of access?
pub fn has(approval: &RecordView) -> bool {
    !str_of(&approval.values, "accessAction").is_empty()
}

/// The values of a request that asks for a change of access. `None` when it does not say clearly what, for whom or when:
/// then it is an ordinary request, and approving it changes nothing.
pub fn wanted(data: &Value) -> Option<Map<String, Value>> {
    let access = &data["access"];
    let text = |k: &str| access[k].as_str().unwrap_or_default().trim().to_owned();
    let action = Action::parse(&text("action"))?;
    let email = text("email").to_lowercase();
    let day = data["dueDate"].as_str().unwrap_or_default().trim();
    if !is_email(&email) || !(day.is_empty() || parse_date(day).is_some()) {
        return None;
    }
    // Whoever decides reads who it is about from the same values that are used later.
    let mut out = Map::from_iter([
        ("accessAction".to_owned(), json!(action.key())),
        ("subjectEmail".to_owned(), json!(email)),
    ]);
    let name: String = text("name").chars().take(120).collect();
    if !name.is_empty() {
        out.insert("subjectName".into(), json!(name));
    }
    if matches!(action, Action::Invite | Action::Access) {
        let role = text("role");
        let portals = people::strings(access.get("portals"));
        let portals = access::clean_portals(&role, &portals, &catalog().ids()).ok()?;
        out.insert("accessRole".into(), json!(role));
        out.insert("accessPortals".into(), json!(portals));
    }
    Some(out)
}

fn ask_of(v: &Map<String, Value>) -> Ask {
    let reason = format!("Approved request: {}", str_of(v, "title"));
    Ask {
        action: str_of(v, "accessAction").to_owned(),
        email: str_of(v, "subjectEmail").to_owned(),
        name: str_of(v, "subjectName").to_owned(),
        role: str_of(v, "accessRole").to_owned(),
        portals: people::strings(v.get("accessPortals")),
        reason: reason.chars().take(access::REASON_MAX).collect(),
        ..Ask::default()
    }
}

/// Has the day come, in the organization's time zone? Without a day it is now.
async fn due(records: &Records, org: &str, v: &Map<String, Value>) -> bool {
    let day = str_of(v, "dueDate");
    day.is_empty() || day <= records.today(org).await.as_str()
}

/// Is it so already, whoever did it?
async fn already(records: &Records, org: &str, v: &Map<String, Value>) -> ApiResult<bool> {
    let members = tenancy::members(&records.db, org).await?;
    let member = members
        .iter()
        .find(|m| m.email == str_of(v, "subjectEmail"));
    Ok(match Action::parse(str_of(v, "accessAction")) {
        Some(Action::Remove | Action::Suspend) => member.is_none(),
        Some(Action::Restore) => member.is_some(),
        _ => member.is_some_and(|m| {
            let mut now = m.portals.clone();
            now.sort();
            m.role == str_of(v, "accessRole")
                && (m.role != "member" || now == people::strings(v.get("accessPortals")))
        }),
    })
}

/// An owner or admin of this organization, or nobody: the DashApp team has the Members page for this.
async fn approver(records: &Records, org: &str, email: &str) -> ApiResult<Option<Caller>> {
    let members = tenancy::members(&records.db, org).await?;
    let email = email.trim().to_lowercase();
    let Some(m) = members
        .iter()
        .find(|m| m.email == email && m.role != "member")
    else {
        return Ok(None);
    };
    let rank = access::Rank::of_role(&m.role);
    let place = Caller::limit(records, org, &email, rank).await?;
    Ok(Some(Caller { rank, email, place }))
}

/// Checks that `who` may approve this change, and that it could be made. What to write with the decision.
pub async fn approve(
    records: &Records,
    org: &str,
    who: &Caller,
    approval: &RecordView,
) -> ApiResult<Map<String, Value>> {
    let v = &approval.values;
    let who = approver(records, org, &who.email).await?.ok_or_else(|| {
        ApiError::forbidden(
            "Only an owner or admin of this organization can approve a change of access.",
        )
    })?;
    let now = due(records, org, v).await;
    if !(now && already(records, org, v).await?) {
        people::may_ask(records, org, &who, &ask_of(v), now).await?;
    }
    Ok(Map::from_iter([(
        "accessStatus".to_owned(),
        json!(PLANNED),
    )]))
}

async fn set(
    records: &Records,
    org: &str,
    approval: &RecordView,
    (status, answer): (&str, &str),
    by: &str,
) -> ApiResult<RecordView> {
    let set = Map::from_iter([
        ("accessStatus".to_owned(), json!(status)),
        ("accessAnswer".to_owned(), json!(answer)),
    ]);
    save(records, org, APPROVALS, approval, set, approval.version, by).await
}

/// Why something was refused, in words.
fn why(e: &ApiError) -> String {
    let fields = e.extra.as_ref().and_then(|(_, f)| f.as_object());
    let first = fields.and_then(|f| f.values().find_map(Value::as_str));
    first.unwrap_or(&e.message).to_owned()
}

/// Asks for the change of an approved request, when its day has come. Whoever takes the request from "planned" to "asked"
/// does it, so two runs at the same moment, or the same one again, make one change. What cannot be done now for a reason
/// that passes (a change that waits, a database that is away) stays planned for the next run.
pub async fn run(records: &Records, org: &str, approval: &RecordView) -> ApiResult<()> {
    let v = &approval.values;
    if str_of(v, "accessStatus") != PLANNED || !due(records, org, v).await {
        return Ok(());
    }
    let by = str_of(v, "reviewedBy").to_owned();
    let taken = match set(records, org, approval, (ASKED, ""), &by).await {
        Err(e) if e.status == StatusCode::CONFLICT => return Ok(()),
        other => other?,
    };
    let done = async {
        let Some(who) = approver(records, org, &by).await? else {
            return Err(ApiError::forbidden(
                "Whoever approved this is no owner or admin any more.",
            ));
        };
        if already(records, org, v).await? {
            let answer = "It was so already.";
            set(records, org, &taken, (DONE, answer), &by).await?;
            return Ok(());
        }
        let from = Some(source(&approval.id));
        people::ask(records, org, &who, &ask_of(v), from)
            .await
            .map(|_| ())
    };
    let Err(e) = done.await else { return Ok(()) };
    if e.status == StatusCode::CONFLICT || e.status.is_server_error() {
        set(records, org, &taken, (PLANNED, ""), &by).await?;
        return Ok(());
    }
    let answer = why(&e);
    set(records, org, &taken, (REFUSED, &answer), &by).await?;
    log(records, org, v, (REFUSED, &answer), &by).await
}

/// A line in the history of the person it is about.
async fn log(
    records: &Records,
    org: &str,
    v: &Map<String, Value>,
    (step, reason): (&str, &str),
    by: &str,
) -> ApiResult<()> {
    let line = Line {
        email: str_of(v, "subjectEmail"),
        action: str_of(v, "accessAction"),
        step,
        changes: vec![],
        reason,
        by,
    };
    people::note(records, org, line, None).await
}

/// A change that came from a request is `status` now (done, refused or cancelled): the request says so too.
pub async fn settled(
    records: &Records,
    org: &str,
    change: &RecordView,
    (status, response): (&str, &str),
    by: &str,
) -> ApiResult<()> {
    let id = change.source.as_deref().unwrap_or_default();
    let Some(id) = id.strip_prefix("approvals:") else {
        return Ok(());
    };
    match records.get(org, APPROVALS, id).await? {
        Some(a) if has(&a) && str_of(&a.values, "accessStatus") != status => {
            set(records, org, &a, (status, response), by)
                .await
                .map(|_| ())
        }
        _ => Ok(()),
    }
}

/// A run stopped between "asked" and the change: takes over how the change stands, or plans it again.
async fn mend(records: &Records, org: &str, approval: &RecordView) -> ApiResult<()> {
    let changes = Map::from_iter([(
        "email".to_owned(),
        json!(str_of(&approval.values, "subjectEmail")),
    )]);
    let from = source(&approval.id);
    let changes = records.all(org, CHANGES, &changes).await?;
    let change = changes.iter().find(|c| {
        // One that lost against another change at the same moment was never asked for.
        c.source.as_deref() == Some(&from) && str_of(&c.values, "status") != CANCELLED
    });
    let by = str_of(&approval.values, "reviewedBy");
    match change.map(|c| (str_of(&c.values, "status"), str_of(&c.values, "response"))) {
        Some(("waiting", _)) => Ok(()),
        Some(now) => set(records, org, approval, now, by).await.map(|_| ()),
        None => set(records, org, approval, (PLANNED, ""), by)
            .await
            .map(|_| ()),
    }
}

/// Takes back what was approved for a later day.
async fn drop_plan(
    records: &Records,
    org: &str,
    approval: &RecordView,
    reason: &str,
    by: &str,
) -> ApiResult<RecordView> {
    let dropped = set(records, org, approval, (CANCELLED, reason), by).await?;
    log(records, org, &approval.values, (CANCELLED, reason), by).await?;
    Ok(dropped)
}

/// An owner or admin takes back what was approved for a later day; nobody does it about themselves.
pub async fn cancel(
    records: &Records,
    org: &str,
    who: &Caller,
    id: &str,
    reason: &str,
) -> ApiResult<RecordView> {
    who.must_manage()?;
    let approval = live(records, org, APPROVALS, id).await?;
    let v = &approval.values;
    let email = str_of(v, "subjectEmail");
    let members = tenancy::members(&records.db, org).await?;
    let from = members.iter().find(|m| m.email == email);
    let to = Some(str_of(v, "accessRole")).filter(|r| !r.is_empty());
    access::may_change(
        who.rank,
        &who.email,
        email,
        from.map(|m| m.role.as_str()),
        to,
    )?;
    if str_of(v, "accessStatus") != PLANNED {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "Nothing is planned for this request any more.",
        ));
    }
    let reason = access::reason(reason).map_err(invalid)?;
    drop_plan(records, org, &approval, &reason, &who.email).await
}

/// The portal that asked does not need it any more (an exit that was withdrawn): a plan for a later day is dropped.
pub async fn closed(
    records: &Records,
    org: &str,
    approval: &RecordView,
    by: &str,
) -> ApiResult<()> {
    if str_of(&approval.values, "accessStatus") != PLANNED {
        return Ok(());
    }
    let reason = "The portal that asked for it took it back.";
    drop_plan(records, org, approval, reason, by)
        .await
        .map(|_| ())
}

/// Does what is due in every organization; what went wrong last, when something did.
pub async fn run_all(records: &Records) -> ApiResult<()> {
    let open = doc! { "deletedAt": Bson::Null, "values.accessStatus": { "$in": [PLANNED, ASKED] } };
    let orgs = records.coll(APPROVALS).distinct("orgId", open).await?;
    let old = DateTime::from_millis(DateTime::now().timestamp_millis() - STUCK_MS);
    let old = portal_engine::values::stamp(old);
    let mut failed = None;
    for org in orgs.iter().filter_map(Bson::as_str) {
        for status in [ASKED, PLANNED] {
            let matching = Map::from_iter([("accessStatus".to_owned(), json!(status))]);
            for approval in records.all(org, APPROVALS, &matching).await? {
                let done = if status == PLANNED {
                    run(records, org, &approval).await
                } else if approval.updated_at < old {
                    mend(records, org, &approval).await
                } else {
                    Ok(())
                };
                // One that cannot be done now does not hold up the others.
                failed = done.err().or(failed);
            }
        }
    }
    failed.map_or(Ok(()), Err)
}

pub fn schedule() -> Schedule {
    let run = |records: Records| async move { run_all(&records).await.map_err(|e| e.message) };
    Schedule::every("admin.access-requests", Duration::from_secs(600), run)
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn only_a_clear_wish_is_taken() {
        let access = json!({ "action": "invite", "email": " Ravi@Acme.com ", "name": "Ravi", "role": "member", "portals": ["hr", "crm"] });
        let got = wanted(&json!({ "access": access, "dueDate": "2026-12-31" })).unwrap();
        let want = json!({ "accessAction": "invite", "subjectEmail": "ravi@acme.com", "subjectName": "Ravi",
            "accessRole": "member", "accessPortals": ["crm", "hr"] });
        assert_eq!(Value::Object(got), want);
        let gone = json!({ "access": { "action": "remove", "email": "ravi@acme.com", "role": "owner", "portals": [] } });
        let want = json!({ "accessAction": "remove", "subjectEmail": "ravi@acme.com" });
        assert_eq!(wanted(&gone).map(Value::Object), Some(want));
        for (key, bad) in [
            ("action", json!("promote")),
            ("email", json!("ravi")),
            ("role", json!("boss")),
            ("portals", json!(["tv"])),
            ("portals", json!([])),
        ] {
            let mut access = access.clone();
            access[key] = bad;
            assert_eq!(wanted(&json!({ "access": access })), None, "{access}");
        }
        assert_eq!(
            wanted(&json!({ "access": access, "dueDate": "soon" })),
            None
        );
        assert_eq!(wanted(&json!({ "title": "A laptop" })), None);
    }

    #[test]
    fn a_refusal_is_told_in_words() {
        assert_eq!(
            why(&crate::routes::one("role", "Choose a role.")),
            "Choose a role."
        );
        assert_eq!(why(&ApiError::forbidden("No.")), "No.");
    }
}
