//! Where a project has tests and mocks, and where it has none, as the CI counted them (`POST /ci/inventory`). One count
//! per project and branch is kept: the newest.
//!
//! ```json
//! { "places": [{ "name": "server/src/auth", "files": 12, "tests": 40, "mocks": 3 }] }
//! ```

use crate::intake::About;
use crate::report::clean_line;
use crate::util::{iso, live};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

const COUNTS: &str = "test_inventory";
const MAX_PLACES: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Place {
    /// A folder, a package or a feature.
    pub name: String,
    /// Source files in it.
    #[serde(default)]
    pub files: u32,
    #[serde(default)]
    pub tests: u32,
    #[serde(default)]
    pub mocks: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Counted {
    places: Vec<Place>,
}

pub fn read(bytes: &[u8]) -> Result<Vec<Place>, String> {
    let mut places = serde_json::from_slice::<Counted>(bytes)
        .map_err(|e| format!("This JSON is not a count of tests: {e}"))?
        .places;
    if places.is_empty() || places.len() > MAX_PLACES {
        return Err(format!("Send from 1 to {MAX_PLACES} places."));
    }
    let mut seen = HashSet::new();
    for (i, p) in places.iter_mut().enumerate() {
        p.name = clean_line(&p.name, 200);
        if p.name.is_empty() {
            return Err(format!("Place {} has no name.", i + 1));
        }
        if !seen.insert(p.name.clone()) {
            return Err(format!("\"{}\" is there twice.", p.name));
        }
    }
    Ok(places)
}

fn counts(records: &Records) -> Collection<Document> {
    records.db.collection(COUNTS)
}

/// Keeps the count in the place of the one before it on that branch. Whether it is the first.
pub async fn store(
    records: &Records,
    (org, project): (&str, &str),
    about: &About,
    places: &[Place],
) -> ApiResult<bool> {
    let places = mongodb::bson::to_bson(places).map_err(|e| ApiError::internal(&e))?;
    let set = doc! { "$set": {
        "commit": &about.commit, "link": &about.link, "places": places, "at": DateTime::now(),
    } };
    let one = doc! { "orgId": org, "projectId": project, "branch": &about.branch };
    let done = counts(records).update_one(one, set).upsert(true).await?;
    Ok(done.upserted_id.is_some())
}

/// The counts of a project, the newest branch first.
pub async fn of_project(records: &Records, org: &str, project: &str) -> ApiResult<Value> {
    live(records, org, "projects", project).await?;
    let rows: Vec<Document> = counts(records)
        .find(doc! { "orgId": org, "projectId": project })
        .sort(doc! { "at": -1 })
        .limit(50)
        .await?
        .try_collect()
        .await?;
    let shown = |d: &Document| {
        let s = |k: &str| d.get_str(k).unwrap_or_default();
        let places = d
            .get("places")
            .map_or(json!([]), |p| p.clone().into_relaxed_extjson());
        json!({ "branch": s("branch"), "commit": s("commit"), "link": s("link"), "places": places,
            "at": d.get_datetime("at").ok().map(|t| iso(*t)) })
    };
    Ok(json!({ "counts": rows.iter().map(shown).collect::<Vec<_>>() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_count_says_why() {
        let ok = read(br#"{"places":[{"name":" src ","files":2,"tests":3}]}"#).unwrap();
        assert_eq!((ok[0].name.as_str(), ok[0].mocks), ("src", 0));
        for (text, part) in [
            ("{", "not a count"),
            (r#"{"places":[]}"#, "from 1 to 500"),
            (r#"{"places":[{"name":" "}]}"#, "no name"),
            (r#"{"places":[{"name":"a"},{"name":"a"}]}"#, "twice"),
            (r#"{"places":[{"name":"a","tests":-1}]}"#, "not a count"),
        ] {
            let e = read(text.as_bytes()).unwrap_err();
            assert!(e.contains(part), "{text}: {e}");
        }
    }
}
