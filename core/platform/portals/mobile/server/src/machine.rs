//! The machine that builds and sends apps: a workflow of DashApp's own repository (`.github/workflows/mobile-app.yml`),
//! started through the GitHub connection of DashApp's own organization in Integrations. Each piece of work gets a key of
//! its own that ends by itself; with it the machine reads what to make and says how it went (`ci.rs`).

use crate::kit::conflict;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::asks::Line;
use portal_engine::customer::{fingerprint, new_key};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::time::Duration;

pub const LINE: Line = Line {
    portal: "mobile",
    table: "_mobile_connection_requests",
    fallback: "The build machine could not be asked.",
};
/// How long a machine may work on something, and so how long its key works.
pub const HOURS: i64 = 4;
const WORKFLOW: &str = "mobile-app.yml";

/// Where apps are built, from the server's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    /// The organization whose GitHub connection starts the workflow (`MOBILE_BUILD_ORG`).
    org: String,
    /// `owner/name` (`MOBILE_BUILD_REPO`).
    repo: String,
    /// The branch or tag that is built (`MOBILE_BUILD_REF`, `main` when unset).
    git_ref: String,
}

fn place_of(get: impl Fn(&str) -> Option<String>) -> Option<Place> {
    let set = |k: &str| {
        get(k)
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    Some(Place {
        org: set("MOBILE_BUILD_ORG")?,
        repo: set("MOBILE_BUILD_REPO").filter(|r| r.contains('/'))?,
        git_ref: set("MOBILE_BUILD_REF").unwrap_or_else(|| "main".into()),
    })
}

#[cfg(not(test))]
fn place() -> Option<Place> {
    place_of(|k| std::env::var(k).ok())
}

#[cfg(test)]
fn place() -> Option<Place> {
    place_of(|k| {
        Some(
            if k == "MOBILE_BUILD_REPO" {
                "dash/app"
            } else {
                "acme"
            }
            .into(),
        )
    })
}

fn keys(records: &Records) -> Collection<Document> {
    records.db.collection("_mobile_keys")
}

pub async fn indexes(records: &Records) -> mongodb::error::Result<()> {
    LINE.ensure_indexes(&records.db).await?;
    let over = IndexOptions::builder().expire_after(Duration::ZERO).build();
    let index = IndexModel::builder()
        .keys(doc! { "until": 1 })
        .options(over)
        .build();
    keys(records).create_index(index).await?;
    Ok(())
}

/// Starts the work on one record (`builds/<id>`, `releases/<id>`). `more` are further inputs of the workflow.
pub async fn start(
    records: &Records,
    org: &str,
    what: &str,
    more: Value,
    by: &str,
) -> ApiResult<()> {
    let Some(place) = place() else {
        return Err(conflict(
            "Making apps is not switched on at DashApp yet. Ask support.",
        ));
    };
    let key = new_key();
    let until = DateTime::from_millis(DateTime::now().timestamp_millis() + HOURS * 3_600_000);
    let id = format!("{org}/{what}");
    let row = doc! { "hash": fingerprint(&key), "until": until };
    keys(records)
        .update_one(doc! { "_id": &id }, doc! { "$set": row })
        .upsert(true)
        .await?;
    let mut inputs = json!({ "work": id, "key": key });
    for (k, v) in more.as_object().into_iter().flatten() {
        inputs[k] = v.clone();
    }
    let (owner, repo) = place.repo.split_once('/').unwrap_or_default();
    let args = json!({ "owner": owner, "repo": repo, "workflow": WORKFLOW, "ref": place.git_ref, "inputs": inputs });
    LINE.ask(
        records,
        &place.org,
        "github.workflow-dispatch",
        "",
        args,
        by,
    )
    .await?;
    Ok(())
}

/// Whether `key` is the one given for this work, and still works.
pub async fn knows(records: &Records, org: &str, what: &str, key: &str) -> ApiResult<bool> {
    let row = doc! { "_id": format!("{org}/{what}"), "hash": fingerprint(key), "until": { "$gt": DateTime::now() } };
    Ok(keys(records).find_one(row).await?.is_some())
}

/// The work is over: its key stops.
pub async fn over(records: &Records, org: &str, what: &str) -> ApiResult<()> {
    keys(records)
        .delete_one(doc! { "_id": format!("{org}/{what}") })
        .await?;
    Ok(())
}

#[test]
fn builds_need_an_organization_and_a_repository() {
    let with = |repo: &'static str| {
        place_of(move |k| {
            (k != "MOBILE_BUILD_REF").then(|| {
                if k == "MOBILE_BUILD_REPO" {
                    repo
                } else {
                    "dashapp"
                }
                .to_owned()
            })
        })
    };
    let here = with("dash/app").unwrap();
    assert_eq!(
        (here.org.as_str(), here.git_ref.as_str()),
        ("dashapp", "main")
    );
    assert_eq!(with("app"), None);
    assert_eq!(with(" "), None);
}
