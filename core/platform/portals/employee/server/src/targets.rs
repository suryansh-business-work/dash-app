//! Reporting on targets, and the reminders to do it.

use crate::notices::{self, Notice};
use crate::rules::{self, TargetInput, same_email, text};
use crate::store::{self, Me, changed_under_you, clash, status_is};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};

/// Sends or corrects the report; until HR reviews it, the person may send it again.
pub async fn submit(me: &Me<'_>, id: &str, input: &TargetInput) -> ApiResult<RecordView> {
    let t = me.own_record("targets", id, "Target not found").await?;
    if !status_is(&t, "assigned") && !status_is(&t, "submitted") {
        return Err(clash("This target is no longer open for a report"));
    }
    let goals = text(&t.values, "goals").unwrap_or_default();
    let reached = rules::goal_results(&goals, &input.goal_results);
    let mut set = match (rules::check_target(input), reached) {
        (Ok(mut set), Ok(reached)) => {
            set.insert("goalResults".into(), reached);
            set
        }
        (report, reached) => {
            let mut wrong = report.err().unwrap_or_default();
            wrong.extend(reached.err().unwrap_or_default());
            return Err(ApiError::invalid(wrong));
        }
    };
    if input.version.is_some_and(|v| v != t.version) {
        return Err(changed_under_you());
    }
    let before = t
        .values
        .get("submissions")
        .and_then(Value::as_i64)
        .unwrap_or(i64::from(status_is(&t, "submitted")));
    set.insert("status".into(), json!("submitted"));
    set.insert("submittedAt".into(), json!(rules::now_rfc3339()));
    set.insert("submissions".into(), json!(before + 1));
    me.save("targets", &t, set).await
}

/// The person's targets that still wait for their report, with the day each is due.
pub fn waiting(targets: &[RecordView]) -> Vec<(&RecordView, String)> {
    let mut out: Vec<(&RecordView, String)> = targets
        .iter()
        .filter(|t| status_is(t, "assigned"))
        .filter_map(|t| Some((t, rules::due_day(&t.values)?)))
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// Reminds everyone who still owes a report, once a day while the reminders HR set run. People who left are not asked.
pub async fn remind(records: &Records, org: &str) -> ApiResult<()> {
    let Some(window) = store::work_rules(records, org).await?.reminders else {
        return Ok(());
    };
    let today = store::today(records, org).await;
    let targets = store::every(records, org, "targets").await?;
    let due: Vec<(&RecordView, String)> = waiting(&targets)
        .into_iter()
        .filter(|(_, day)| rules::remind_on(&today, day, window))
        .collect();
    if due.is_empty() {
        return Ok(());
    }
    let profiles = store::every(records, org, "profiles").await?;
    for (t, day) in due {
        let to = text(&t.values, "employee").unwrap_or_default();
        let works_here = profiles.iter().any(|p| {
            !store::exited(p) && text(&p.values, "email").is_some_and(|e| same_email(&e, &to))
        });
        if !works_here {
            continue;
        }
        let title = text(&t.values, "title").unwrap_or_default();
        let when = if day < today { "was due" } else { "is due" };
        let n = Notice {
            kind: "target",
            subject: format!("Report on your target: {title}"),
            text: format!(
                "Your report on \"{title}\" {when} on {}. Say how much of it is done and what you achieved.",
                rules::day_name(&day)
            ),
            link: notices::link("employee", org, "targets"),
        };
        let key = format!("target-due:{}:{today}", t.id);
        notices::tell(records, org, &key, &[to], &n, 0).await?;
    }
    Ok(())
}
