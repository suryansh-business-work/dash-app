//! The front page: what happened lately over every project. The score of each project comes from `confidence`.

use crate::bugs::open_by_severity;
use crate::code;
use crate::errors::{self, ScreenQuery};
use crate::runs::brief;
use crate::util::{Values, days_ago, int, text};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Rows of each list, and the days "lately" means.
const SHOWN: usize = 5;
const DAYS: i64 = 7;

async fn newest(
    records: &Records,
    org: &str,
    module: &str,
    more: Document,
) -> ApiResult<Vec<RecordView>> {
    let mut filter = doc! { "orgId": org, "deletedAt": Bson::Null };
    filter.extend(more);
    let docs: Vec<Document> = records
        .coll(module)
        .find(filter)
        .sort(doc! { "createdAt": -1, "_id": 1 })
        .limit(i64::try_from(SHOWN).unwrap_or(5))
        .await?
        .try_collect()
        .await?;
    Ok(docs.iter().map(RecordView::from_doc).collect())
}

pub async fn page(records: &Records, org: &str) -> ApiResult<Value> {
    let lately = doc! { "$gte": days_ago(DAYS) };
    let runs = records.coll("test-runs");
    let count = |status: &'static str| {
        runs.count_documents(
            doc! { "orgId": org, "deletedAt": Bson::Null, "createdAt": lately.clone(), "values.status": status },
        )
    };
    let failing = doc! { "values.status": "failed", "createdAt": lately.clone() };
    let failed = newest(records, org, "test-runs", failing).await?;
    let open = newest(
        records,
        org,
        "manual-runs",
        doc! { "values.status": "open" },
    )
    .await?;
    let by_hand = records
        .coll("manual-runs")
        .count_documents(doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": "open" })
        .await?;
    // A case in use whose day has passed; a case without a day is never late.
    let late = doc! { "orgId": org, "deletedAt": Bson::Null, "values.retired": { "$ne": true },
    "values.dueDate": { "$gt": "", "$lt": records.today(org).await } };
    let late = records.coll("cases").count_documents(late).await?;
    let crashed = ScreenQuery {
        crashed: true,
        days: DAYS,
        ..ScreenQuery::default()
    };
    let screens = errors::screens(records, org, &crashed).await?;
    let screens = screens["items"].as_array().cloned().unwrap_or_default();
    let projects = records.all(org, "projects", &Values::new()).await?;
    let branches: HashMap<String, String> = projects
        .iter()
        .filter(|p| p.values.get("archived") != Some(&json!(true)))
        .map(|p| (p.id.clone(), text(&p.values, "defaultBranch").to_owned()))
        .collect();
    let names: HashMap<&str, &str> = projects
        .iter()
        .map(|p| (p.id.as_str(), text(&p.values, "name")))
        .collect();
    let mut scans: Vec<Value> = code::newest(records, org, &branches)
        .await?
        .into_values()
        .collect();
    for v in &mut scans {
        v["projectName"] = json!(names.get(v["project"].as_str().unwrap_or_default()));
    }
    scans.sort_by(|a, b| a["projectName"].as_str().cmp(&b["projectName"].as_str()));
    let manual: Vec<Value> = open
        .iter()
        .map(|r| {
            let n = |k: &str| int(&r.values, k);
            json!({ "id": r.id, "name": text(&r.values, "name"), "dueDate": text(&r.values, "dueDate"), "total": n("total"),
                "left": n("left"), "failed": n("failed") + n("blocked"), "projectName": names.get(text(&r.values, "project")) })
        })
        .collect();
    Ok(json!({
        "days": DAYS,
        "runs": { "passed": count("passed").await?, "failed": count("failed").await? },
        "openBugs": open_by_severity(records, org, "").await?,
        "failed": failed.iter().map(brief).collect::<Vec<_>>(),
        "crashed": screens.len(),
        "screens": screens.into_iter().take(SHOWN).collect::<Vec<_>>(),
        "lateCases": late,
        "manual": { "open": by_hand, "items": manual },
        "code": scans,
    }))
}
