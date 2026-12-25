//! Risks and audits: the risk register, the audit programme, findings and their corrective actions, objectives and
//! management reviews. Their records are written on the generic pages; here is what a plain write cannot do: numbers,
//! scores and bands, a finding that closes only after somebody else checked the fix, the overview of all of it and
//! the reminders of what is late.

use crate::mail::Letter;
use crate::routes::{page_url, viewer};
use crate::rules::{self, text};
use crate::settings::Settings;
use crate::work::tell_owner_and_team;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::calendar::add_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy::{members, not_your_own};
use portal_engine::values::FieldErrors;
use serde_json::{Map, Value, json};

const RISKS: &str = "risks";
const AUDITS: &str = "audits";
const FINDINGS: &str = "findings";
const OBJECTIVES: &str = "objectives";
const REVIEWS: &str = "management-reviews";
const ACTIONS: &str = "review-actions";
const COUNTERS: &str = "_legal_counters";

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/legal/risk-overview", get(overview_route))
}

fn part(r: &RecordView, key: &str) -> String {
    text(&r.values, key).unwrap_or_default()
}

fn today() -> String {
    rules::now_rfc3339()[..10].to_owned()
}

/// The next number of a register, like `RSK-000007`. A number is never given twice.
async fn next_number(records: &Records, org: &str, prefix: &str) -> ApiResult<String> {
    let row = records
        .db
        .collection::<Document>(COUNTERS)
        .find_one_and_update(
            doc! { "_id": format!("{org}|{prefix}") },
            doc! { "$inc": { "n": 1_i64 } },
        )
        .upsert(true)
        .return_document(ReturnDocument::After)
        .await?;
    let n = row.and_then(|d| d.get_i64("n").ok()).unwrap_or(1);
    Ok(format!("{prefix}-{n:06}"))
}

/// Checks and completes what somebody writes on the pages of this part of the portal.
pub async fn before_write(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    if !matches!(draft.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let mut e = FieldErrors::new();
    match draft.module.as_str() {
        RISKS => rate(draft, &mut e),
        AUDITS => check_audit(draft, &mut e),
        FINDINGS => check_finding(records, draft, &mut e).await?,
        OBJECTIVES => measure(draft, &mut e),
        ACTIONS => finish_action(draft),
        _ => return Ok(()),
    }
    check_owner(records, draft, &mut e).await?;
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    number(records, draft).await
}

/// A new record gets its number; the number of an old one stays.
async fn number(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    let (field, prefix) = match draft.module.as_str() {
        RISKS => ("riskNo", "RSK"),
        AUDITS => ("auditNo", "AUD"),
        FINDINGS => ("findingNo", "FND"),
        _ => return Ok(()),
    };
    let was = draft.was(field).to_owned();
    let no = if was.is_empty() {
        next_number(records, &draft.org, prefix).await?
    } else {
        was
    };
    draft.values.insert(field.into(), json!(no));
    Ok(())
}

pub const NOT_OURS: &str = "Choose someone of your organization";

pub async fn is_member(records: &Records, org: &str, email: &str) -> ApiResult<bool> {
    let all = members(&records.db, org).await?;
    Ok(all.iter().any(|m| m.email.eq_ignore_ascii_case(email)))
}

/// The owner is somebody of the organization: they are emailed when something is late.
async fn check_owner(records: &Records, draft: &mut Draft, e: &mut FieldErrors) -> ApiResult<()> {
    let owner = draft.text("ownerEmail").trim().to_lowercase();
    if owner.is_empty() || owner == draft.was("ownerEmail") {
        return Ok(());
    }
    if is_member(records, &draft.org, &owner).await? {
        draft.values.insert("ownerEmail".into(), json!(owner));
    } else {
        e.insert("ownerEmail".into(), NOT_OURS.into());
    }
    Ok(())
}

/// Likelihood times impact, each 1 to 5.
fn score(likelihood: &str, impact: &str) -> Option<i64> {
    let of = |v: &str| v.parse::<i64>().ok().filter(|n| (1..=5).contains(n));
    Some(of(likelihood)? * of(impact)?)
}

fn band(score: i64) -> &'static str {
    match score {
        15.. => "critical",
        10.. => "high",
        5.. => "medium",
        _ => "low",
    }
}

/// The scores and bands of a risk. Without a rating after the controls it stands where it stood before them.
fn rate(draft: &mut Draft, e: &mut FieldErrors) {
    let (likelihood, impact) = (draft.text("likelihoodAfter"), draft.text("impactAfter"));
    if likelihood.is_empty() != impact.is_empty() {
        let missing = if impact.is_empty() {
            "impactAfter"
        } else {
            "likelihoodAfter"
        };
        e.insert(
            missing.into(),
            "Rate both the likelihood and the impact after the controls".into(),
        );
    }
    // Left out of a new risk, a rating is the definition's default.
    let given = |key: &str| match draft.text(key) {
        "" => "3".to_owned(),
        v => v.to_owned(),
    };
    let before = score(&given("likelihood"), &given("impact"));
    let after = score(likelihood, impact).or(before);
    for (score_key, band_key, n) in [
        ("score", "band", before),
        ("scoreAfter", "bandAfter", after),
    ] {
        draft.values.insert(score_key.into(), json!(n));
        draft.values.insert(band_key.into(), json!(n.map(band)));
    }
}

fn check_audit(draft: &mut Draft, e: &mut FieldErrors) {
    let done = draft.text("doneOn").to_owned();
    if done > today() {
        e.insert("doneOn".into(), "This day is still to come".into());
    }
    if draft.text("status") != "done" {
        return;
    }
    if draft.text("conclusion").trim().is_empty() {
        e.insert(
            "conclusion".into(),
            "Write the conclusion before the audit is done".into(),
        );
    }
    if done.is_empty() {
        draft.values.insert("doneOn".into(), json!(today()));
    }
}

/// A finding closes once its cause and its fix are written down and somebody other than its owner checked the fix.
/// Who checked and when is the server's; opening it again takes the check away.
async fn check_finding(records: &Records, draft: &mut Draft, e: &mut FieldErrors) -> ApiResult<()> {
    let closed = draft.text("status") == "closed";
    let was_closed = draft.was("status") == "closed";
    if !closed || was_closed {
        for key in ["checkedBy", "checkedAt"] {
            let kept = draft
                .current
                .as_ref()
                .filter(|_| closed)
                .and_then(|c| c.values.get(key).cloned());
            draft.values.insert(key.into(), kept.unwrap_or(Value::Null));
        }
    }
    if !closed {
        return Ok(());
    }
    let kind = draft.text("kind");
    let needs_cause = matches!(kind, "major" | "minor" | "");
    for (key, message, needed) in [
        ("rootCause", "Write why it happened first", needs_cause),
        ("action", "Write what was done about it first", true),
        (
            "checkNote",
            "Somebody has to check that the fix works first",
            true,
        ),
    ] {
        if needed && draft.text(key).trim().is_empty() {
            e.insert(key.into(), message.into());
        }
    }
    if was_closed || !e.is_empty() {
        return Ok(());
    }
    // The owner as it was too: nobody hands their finding to a colleague and closes it in the same step.
    for owner in [draft.text("ownerEmail"), draft.was("ownerEmail")] {
        let what = "check the fix of your own finding";
        not_your_own(&records.db, &draft.org, &draft.actor, owner, what).await?;
    }
    draft
        .values
        .insert("checkedBy".into(), json!(draft.actor.to_lowercase()));
    draft
        .values
        .insert("checkedAt".into(), json!(rules::now_rfc3339()));
    Ok(())
}

/// How much of the way from `start` to `target` is done, in percent. It works downwards too: from 20 complaints to 5,
/// 11 is 60 %. Going the wrong way is 0; past the target is more than 100.
fn reached(start: f64, target: f64, now: f64) -> f64 {
    let percent = (now - start) / (target - start) * 100.0;
    percent.clamp(0.0, 999.0).round()
}

fn measure(draft: &mut Draft, e: &mut FieldErrors) {
    let of = |key: &str| draft.values.get(key).and_then(Value::as_f64);
    let (start, target, now) = (of("baseline"), of("target"), of("actual"));
    let mut percent = None;
    if let (Some(start), Some(target)) = (start, target) {
        if start == target {
            e.insert(
                "target".into(),
                "The target must differ from the starting value".into(),
            );
        } else {
            percent = now.map(|now| reached(start, target, now));
        }
    }
    draft.values.insert("percent".into(), json!(percent));
}

/// The day an action was done is the day somebody said so.
fn finish_action(draft: &mut Draft) {
    let day = match (draft.text("status"), draft.was("status")) {
        ("done", "done") => draft.was("doneOn").to_owned(),
        ("done", _) => today(),
        _ => String::new(),
    };
    draft.values.insert("doneOn".into(), json!(day));
}

// ---- The overview ----

/// How many of a list the overview shows; the count says how many there are.
const SHOWN: usize = 8;

/// What is late: records of `module` that are still open and whose `due` day passed.
struct Late {
    module: &'static str,
    due: &'static str,
    number: &'static str,
    /// Statuses that need nothing any more.
    over: &'static str,
}

const LATE: [Late; 3] = [
    Late {
        module: FINDINGS,
        due: "dueDate",
        number: "findingNo",
        over: "closed",
    },
    Late {
        module: RISKS,
        due: "nextReview",
        number: "riskNo",
        over: "closed",
    },
    Late {
        module: ACTIONS,
        due: "dueDate",
        number: "",
        over: "done",
    },
];

impl Late {
    /// The late ones, the longest late first.
    fn of(&self, all: &[RecordView], today: &str) -> Vec<RecordView> {
        let mut late: Vec<RecordView> = all
            .iter()
            .filter(|r| {
                let due = part(r, self.due);
                part(r, "status") != self.over && !due.is_empty() && due.as_str() < today
            })
            .cloned()
            .collect();
        late.sort_by_key(|r| part(r, self.due));
        late
    }

    fn json(&self, all: &[RecordView], today: &str) -> Value {
        let late = self.of(all, today);
        let items: Vec<Value> = late
            .iter()
            .take(SHOWN)
            .map(|r| {
                json!({
                    "id": r.id, "title": part(r, "title"), "number": part(r, self.number),
                    "due": part(r, self.due), "owner": part(r, "ownerEmail"),
                })
            })
            .collect();
        json!({ "count": late.len(), "items": items })
    }
}

/// How many open risks stand on each square of likelihood by impact, before or after their controls.
fn heat_map(risks: &[RecordView], after: bool) -> Vec<Value> {
    let mut counts = [[0; 5]; 5];
    for r in risks.iter().filter(|r| part(r, "status") != "closed") {
        let rated = |suffix: &str| {
            let of = |key: &str| part(r, &format!("{key}{suffix}")).parse::<usize>().ok();
            of("likelihood").zip(of("impact"))
        };
        let at = if after { rated("After") } else { None }.or_else(|| rated(""));
        if let Some((l @ 1..=5, i @ 1..=5)) = at {
            counts[l - 1][i - 1] += 1;
        }
    }
    let mut out = Vec::new();
    for (l, row) in counts.iter().enumerate() {
        for (i, count) in row.iter().enumerate() {
            let (l, i) = (l as i64 + 1, i as i64 + 1);
            out.push(json!({ "likelihood": l, "impact": i, "count": count, "band": band(l * i) }));
        }
    }
    out
}

/// The audits done in the last year and those still planned, for every standard of the organization's list.
fn audits_by_standard(audits: &[RecordView], standards: &rules::Choices, today: &str) -> Value {
    let year_ago = add_days(today, -365);
    let mut rows = Vec::new();
    let none = (String::new(), "No standard".to_owned());
    for (value, label) in standards.iter().chain([&none]) {
        let of = |status: &str| {
            let mine =
                |r: &&RecordView| part(r, "standard") == *value && part(r, "status") == status;
            audits.iter().filter(mine).collect::<Vec<_>>()
        };
        let done = of("done")
            .iter()
            .filter(|r| part(r, "doneOn") > year_ago)
            .count();
        let planned = of("planned").len() + of("in-progress").len();
        if !value.is_empty() || done + planned > 0 {
            rows.push(
                json!({ "standard": value, "label": label, "done": done, "planned": planned }),
            );
        }
    }
    json!(rows)
}

pub async fn overview(records: &Records, org: &str, today: &str) -> ApiResult<Value> {
    let every = Map::new();
    let risks = records.all(org, RISKS, &every).await?;
    let audits = records.all(org, AUDITS, &every).await?;
    let findings = records.all(org, FINDINGS, &every).await?;
    let actions = records.all(org, ACTIONS, &every).await?;
    let mut reviews = records.all(org, REVIEWS, &every).await?;
    reviews.sort_by_key(|r| part(r, "heldOn"));
    let last = reviews.last().map(|r| {
        json!({
            "id": r.id, "title": part(r, "title"), "heldOn": part(r, "heldOn"),
            "decisions": part(r, "decisions"), "nextOn": part(r, "nextOn"),
        })
    });
    let [late_findings, late_risks, late_actions] = &LATE;
    Ok(json!({
        "findings": late_findings.json(&findings, today),
        "risks": late_risks.json(&risks, today),
        "actions": late_actions.json(&actions, today),
        "before": heat_map(&risks, false),
        "after": heat_map(&risks, true),
        "audits": audits_by_standard(&audits, &records.choices(org, AUDITS, "standard"), today),
        "lastReview": last,
    }))
}

async fn overview_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(overview(&state.records, &org, &today()).await?))
}

// ---- Reminders ----

/// Tells the owner and the alert addresses, once for each day something was due.
pub async fn sweep(records: &Records, org: &str, chosen: &Settings, today: &str) -> ApiResult<()> {
    for kind in &LATE {
        let all = records.all(org, kind.module, &Map::new()).await?;
        for record in kind.of(&all, today) {
            say_late(records, org, chosen, kind, &record).await?;
        }
    }
    Ok(())
}

async fn say_late(
    records: &Records,
    org: &str,
    chosen: &Settings,
    kind: &Late,
    record: &RecordView,
) -> ApiResult<()> {
    let due = part(record, kind.due);
    let what = match kind.module {
        FINDINGS => "The corrective action for",
        RISKS => "The review of the risk",
        _ => "The management review action",
    };
    let title = part(record, "title");
    let letter = Letter {
        kind: "reminder",
        subject: format!("Late since {due}: {title}"),
        lines: vec![format!("{what} “{title}” was due on {due}.")],
        button: Some(("Open it", page_url(org, kind.module))),
        facts: vec![
            ("Reference", part(record, kind.number)),
            ("Owner", part(record, "ownerEmail")),
        ],
        ..Letter::default()
    };
    tell_owner_and_team(records, org, chosen, kind.module, record, &due, letter).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_risk_is_scored_and_coloured_by_likelihood_times_impact() {
        assert_eq!(score("4", "5"), Some(20));
        for bad in ["", "0", "6", "x"] {
            assert_eq!(score(bad, "3"), None, "{bad}");
        }
        let bands = [(1, "low"), (4, "low"), (5, "medium"), (9, "medium")];
        for (n, name) in bands.into_iter().chain([(10, "high"), (15, "critical")]) {
            assert_eq!(band(n), name, "{n}");
        }
    }

    #[test]
    fn an_objective_counts_up_and_down() {
        assert_eq!(reached(0.0, 200.0, 50.0), 25.0);
        assert_eq!(reached(20.0, 5.0, 11.0), 60.0);
        assert_eq!(reached(20.0, 5.0, 25.0), 0.0);
        assert_eq!(reached(10.0, 20.0, 25.0), 150.0);
    }
}
