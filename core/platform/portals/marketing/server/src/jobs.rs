//! The portal's clock. Every minute, for every organization, scheduled posts go to the publishing queue. Every few
//! minutes app messages go live and end, sequences send their due steps, follower counts are noted for the day, live audience
//! lists refresh and old link clicks are swept. Each job logs a run for Activity, with what it asked other services.

use crate::api_audiences::{clock, refresh};
use crate::common::{POLICY, RunStep, SNAPSHOTS, every, log_run, save};
use crate::runs::{Work, within};
use crate::util::{DAY_MS, HOUR_MS, day_key, now_ms, num, parse_instant, text};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use portal_engine::tenancy::ORGS;
use serde_json::{Map, json};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

pub const TICK: Duration = Duration::from_secs(5 * 60);
const SYSTEM: &str = "automation@dashapp.cloud";
/// Follower counts and the sweep use the India clock for "today".
const DAY_OFFSET: i64 = 330;

/// Runs the jobs forever.
pub async fn run_forever(records: Records, origin: String) {
    let mut every_tick = tokio::time::interval(TICK);
    every_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        every_tick.tick().await;
        if let Err(e) = tick(&records, &origin, now_ms()).await {
            tracing::warn!(error = %e.message, "marketing jobs failed");
        }
    }
}

pub async fn orgs(records: &Records) -> ApiResult<Vec<String>> {
    let docs: Vec<Document> = records
        .db
        .collection::<Document>(ORGS)
        .find(doc! {})
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .iter()
        .filter_map(|d| d.get_str("_id").ok().map(str::to_owned))
        .collect())
}

/// Does one job as a run of its own.
pub async fn own<F: Future>(job: F) -> F::Output {
    within(Arc::new(Work::default()), job).await
}

pub async fn tick(records: &Records, origin: &str, now: i64) -> ApiResult<()> {
    for org in orgs(records).await? {
        let jobs: [(&str, ApiResult<()>); 7] = [
            ("messages", own(app_messages(records, &org, now)).await),
            (
                "outreach",
                own(crate::api_outreach::run(
                    records, &org, now, origin, "schedule",
                ))
                .await
                .map(|_| ()),
            ),
            ("followers", snapshot_followers(records, &org, now).await),
            (
                "audiences",
                own(refresh_audiences(records, &org, now)).await,
            ),
            ("links", sweep_clicks(records, &org, now).await),
            (
                "followups",
                own(crate::followups::run(records, &org, now)).await,
            ),
            (
                "series",
                own(crate::series::run(records, &org, origin, now)).await,
            ),
        ];
        for (job, result) in jobs {
            if let Err(e) = result {
                tracing::warn!(org = %org, job, error = %e.message, "marketing job failed");
            }
        }
    }
    Ok(())
}

/// Queues every organization's due posts. A schedule of its own, so a post is at most a minute late.
pub async fn publishing(records: &Records, now: i64) -> ApiResult<()> {
    for org in orgs(records).await? {
        if let Err(e) = own(publish_due(records, &org, now)).await {
            tracing::warn!(org = %org, error = %e.message, "queueing scheduled posts failed");
        }
    }
    Ok(())
}

/// How long a post that cannot be sent off stays scheduled.
const GIVE_UP_MS: i64 = 30 * 60_000;

/// Scheduled posts whose time has come go to the queue, where the Integrations portal publishes them.
pub async fn publish_due(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    // While publishing is stopped the posts stay scheduled; they go out once it is on again.
    if crate::api_planner::publishing(records, org).await?.paused {
        return Ok(());
    }
    let mut m = Map::new();
    m.insert("status".into(), json!("scheduled"));
    let mut steps = Vec::new();
    for p in records.all(org, "posts", &m).await? {
        let planned = text(&p.values, "scheduledAt")
            .as_deref()
            .and_then(parse_instant);
        let Some(planned) = planned.filter(|t| *t <= now) else {
            continue;
        };
        let mut set = Map::new();
        set.insert("status".into(), json!("queued"));
        let title = text(&p.values, "title").unwrap_or_default();
        steps.push(match save(records, org, "posts", &p, set, SYSTEM).await {
            Ok(_) => RunStep {
                label: title,
                ok: true,
                detail: "Sent to the publishing queue".into(),
            },
            Err(e) => {
                // It is tried again every minute; after half an hour somebody has to look at it.
                if now - planned > GIVE_UP_MS {
                    let failed = Map::from_iter([
                        ("status".to_owned(), json!("failed")),
                        ("error".to_owned(), json!(e.message)),
                    ]);
                    save(records, org, "posts", &p, failed, SYSTEM).await?;
                }
                RunStep {
                    label: title,
                    ok: false,
                    detail: e.message,
                }
            }
        });
    }
    log_run(
        &records.db,
        org,
        "publishing",
        "Scheduled posts",
        "schedule",
        now,
        &steps,
    )
    .await;
    Ok(())
}

/// What status an app message has at `now`: scheduled until it starts, live until it ends, ended after. Drafts and
/// push notifications keep theirs.
pub fn message_status(
    kind: &str,
    status: &str,
    enabled: bool,
    start: Option<i64>,
    end: Option<i64>,
    now: i64,
) -> Option<&'static str> {
    if kind == "push" || status == "draft" || !enabled {
        return None;
    }
    let next = match (start, end) {
        (_, Some(e)) if e < now => "ended",
        (Some(s), _) if s <= now => "live",
        (Some(_), _) => "scheduled",
        (None, _) => return None,
    };
    (next != status).then_some(next)
}

pub async fn app_messages(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    let mut steps = Vec::new();
    for n in every(records, org, "notifications").await? {
        let v = &n.values;
        let Some(next) = message_status(
            &text(v, "kind").unwrap_or_default(),
            &text(v, "status").unwrap_or_default(),
            v.get("enabled") != Some(&json!(false)),
            text(v, "startAt").as_deref().and_then(parse_instant),
            text(v, "endAt").as_deref().and_then(parse_instant),
            now,
        ) else {
            continue;
        };
        let mut set = Map::new();
        set.insert("status".into(), json!(next));
        let title = text(v, "title").unwrap_or_default();
        steps.push(
            match save(records, org, "notifications", &n, set, SYSTEM).await {
                Ok(_) => RunStep {
                    label: title,
                    ok: true,
                    detail: format!("Now {next}"),
                },
                Err(e) => RunStep {
                    label: title,
                    ok: false,
                    detail: e.message,
                },
            },
        );
    }
    log_run(
        &records.db,
        org,
        "messages",
        "App messages",
        "schedule",
        now,
        &steps,
    )
    .await;
    Ok(())
}

/// One follower count per account and day (the latest of the day wins), for follower growth.
pub async fn snapshot_followers(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    let day = day_key(now, DAY_OFFSET);
    let coll = records.db.collection::<Document>(SNAPSHOTS);
    for a in every(records, org, "channels").await? {
        let (Some(network), Some(followers)) =
            (text(&a.values, "network"), num(&a.values, "followers"))
        else {
            continue;
        };
        coll.update_one(
            doc! { "_id": format!("{org}:{}:{day}", a.id) },
            doc! { "$set": { "orgId": org, "account": &a.id, "network": network, "day": &day, "followers": followers } },
        )
        .upsert(true)
        .await?;
    }
    Ok(())
}

/// Live and add-only lists recount every hour.
pub async fn refresh_audiences(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    let mut steps = Vec::new();
    for list in every(records, org, "audiences").await? {
        if text(&list.values, "mode").as_deref() == Some("fixed") {
            continue;
        }
        let synced = text(&list.values, "syncedAt")
            .as_deref()
            .and_then(parse_instant)
            .unwrap_or(0);
        if now - synced < HOUR_MS {
            continue;
        }
        let name = text(&list.values, "name").unwrap_or_default();
        steps.push(
            match refresh(records, org, &list, SYSTEM, clock(None)).await {
                Ok(r) => RunStep {
                    label: name,
                    ok: true,
                    detail: format!(
                        "{} people",
                        r.values.get("memberCount").cloned().unwrap_or(json!(0))
                    ),
                },
                Err(e) => RunStep {
                    label: name,
                    ok: false,
                    detail: e.message,
                },
            },
        );
    }
    log_run(
        &records.db,
        org,
        "audiences",
        "Audience lists",
        "schedule",
        now,
        &steps,
    )
    .await;
    Ok(())
}

/// Clicks past the organization's retention go once a day.
pub async fn sweep_clicks(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    let last = records
        .db
        .collection::<Document>(POLICY)
        .find_one(doc! { "_id": org })
        .await?
        .and_then(|d| d.get_i64("lastPurgeAt").ok());
    if last.is_some_and(|l| now - l < DAY_MS) {
        return Ok(());
    }
    let n = crate::api_links::sweep(records, org, now).await?;
    if n > 0 {
        log_run(
            &records.db,
            org,
            "links",
            "Link retention",
            "schedule",
            now,
            &[RunStep {
                label: "Old clicks".into(),
                ok: true,
                detail: format!("{n} clicks deleted"),
            }],
        )
        .await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_messages_go_live_and_end() {
        let (s, e) = (Some(1_000), Some(5_000));
        assert_eq!(message_status("popup", "scheduled", true, s, e, 500), None);
        assert_eq!(message_status("popup", "draft", true, s, e, 500), None);
        assert_eq!(
            message_status("popup", "scheduled", true, s, e, 1_000),
            Some("live")
        );
        assert_eq!(message_status("in-app", "live", true, s, e, 2_000), None);
        assert_eq!(
            message_status("in-app", "live", true, s, e, 5_001),
            Some("ended")
        );
        assert_eq!(
            message_status("popup", "live", true, s, None, 9_999_999),
            None
        );
        assert_eq!(message_status("push", "scheduled", true, s, e, 2_000), None);
        assert_eq!(
            message_status("popup", "scheduled", false, s, e, 2_000),
            None
        );
    }
}
