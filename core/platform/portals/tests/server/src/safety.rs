//! Safety mode: while an end to end run is on, real people must not get its messages. The portal keeps one record per
//! organization (`safety-mode`) and every change of it is an event, `tests.safety-mode.created` and
//! `tests.safety-mode.updated`, that other portals react to: Communications holds the outgoing messages (and so the
//! one-time codes) while `active` is true, and when it ends throws away the ones held for the test accounts if
//! `purgeTestData` says so, then lets the rest go. The mode ends with the run, by hand, or at `until`, whichever comes
//! first, so a run that never reports cannot leave an organization muted.

use crate::e2e::E2eSettings;
use crate::util::{Values, change, now};
use mongodb::bson::DateTime;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Value, json};

pub const MODULE: &str = "safety-mode";

fn values(v: Value) -> Values {
    v.as_object().cloned().unwrap_or_default()
}

/// The organization's one record of it, if the mode was ever on.
pub async fn current(records: &Records, org: &str) -> ApiResult<Option<RecordView>> {
    Ok(records
        .all(org, MODULE, &Values::new())
        .await?
        .into_iter()
        .next())
}

fn is_on(r: &RecordView) -> bool {
    r.values.get("active") == Some(&json!(true))
}

/// Switches the mode on for a run, when the settings ask for any of it.
pub async fn begin(
    records: &Records,
    org: &str,
    s: &E2eSettings,
    run: &str,
    by: &str,
) -> ApiResult<()> {
    if !s.wants_safety() {
        return Ok(());
    }
    let until = DateTime::from_millis(
        DateTime::now().timestamp_millis() + i64::from(s.safety_minutes) * 60_000,
    );
    let on = values(json!({
        "scope": "org", "active": true, "muteMessages": s.mute_messages, "holdOtp": s.hold_otp,
        "purgeTestData": s.purge_after, "testDomain": s.test_domain, "testPhone": s.test_phone,
        "run": run, "reason": "An end to end run is on.", "since": now(),
        "until": crate::util::iso(until), "endedAt": "",
    }));
    let actor = Actor::person(by);
    match current(records, org).await? {
        Some(r) => {
            change(records, org, MODULE, &r.id, &actor, |v| *v = on.clone()).await?;
        }
        None => {
            records.create(org, MODULE, &on, None, &actor).await?;
        }
    }
    Ok(())
}

/// Switches it off, unless it is on for another run than `only` (empty: whichever run). True when it was on.
pub async fn end(records: &Records, org: &str, only: &str, why: &str, by: &str) -> ApiResult<bool> {
    let Some(r) = current(records, org).await?.filter(is_on) else {
        return Ok(false);
    };
    if !only.is_empty() && r.values.get("run") != Some(&json!(only)) {
        return Ok(false);
    }
    let at = now();
    change(records, org, MODULE, &r.id, &Actor::person(by), |v| {
        v.insert("active".into(), json!(false));
        v.insert("endedAt".into(), json!(at));
        v.insert("reason".into(), json!(why));
    })
    .await?;
    Ok(true)
}

/// Ends the mode when its time is up.
pub async fn expire(records: &Records, org: &str) -> ApiResult<bool> {
    let Some(r) = current(records, org).await?.filter(is_on) else {
        return Ok(false);
    };
    let until = r
        .values
        .get("until")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let over = DateTime::parse_rfc3339_str(until).map_or(true, |t| {
        t.timestamp_millis() <= DateTime::now().timestamp_millis()
    });
    if !over {
        return Ok(false);
    }
    end(records, org, "", "Its time was up.", "safety@tests").await
}
