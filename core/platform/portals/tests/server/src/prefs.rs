//! Settings kept as one versioned row per organization, and the small checks their forms share (a repository, a
//! branch, a host, a Slack channel). A save carries the version it read, so two people never overwrite each other.

use crate::util::{Who, is_duplicate, iso};
use mongodb::Collection;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;

/// The settings with the version a save must carry (0: never saved) and who saved them last.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved<T> {
    pub settings: T,
    pub version: i64,
    pub updated_by: Option<String>,
    pub updated_at: Option<String>,
}

fn coll(records: &Records, table: &str) -> Collection<Document> {
    records.db.collection(table)
}

pub async fn get<T: DeserializeOwned + Default>(
    records: &Records,
    table: &str,
    org: &str,
) -> ApiResult<Saved<T>> {
    let Some(d) = coll(records, table).find_one(doc! { "_id": org }).await? else {
        return Ok(Saved {
            settings: T::default(),
            version: 0,
            updated_by: None,
            updated_at: None,
        });
    };
    Ok(Saved {
        settings: d
            .get_str("settings")
            .ok()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default(),
        version: d.get_i64("version").unwrap_or(0),
        updated_by: d.get_str("updatedBy").ok().map(str::to_owned),
        updated_at: d.get_datetime("updatedAt").ok().map(|t| iso(*t)),
    })
}

/// Saves `settings` over the version that was read; someone else's save meanwhile is a conflict that answers theirs.
pub async fn put<T: Serialize + DeserializeOwned + Default>(
    records: &Records,
    table: &str,
    org: &str,
    who: &Who,
    settings: &T,
    version: i64,
) -> ApiResult<Saved<T>> {
    let json = serde_json::to_string(settings).map_err(|e| ApiError::internal(&e))?;
    let saved = coll(records, table)
        .update_one(
            doc! { "_id": org, "version": version },
            doc! { "$set": { "settings": json, "version": version + 1, "updatedBy": &who.email, "updatedAt": DateTime::now() } },
        )
        .upsert(version == 0)
        .await;
    match saved {
        Ok(r) if r.matched_count > 0 || r.upserted_id.is_some() => get(records, table, org).await,
        Err(e) if !is_duplicate(&e) => Err(e.into()),
        _ => Err(ApiError::conflict(json!(
            get::<T>(records, table, org).await?
        ))),
    }
}

/// A name of a repository, owner, workflow file or input.
pub fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// `owner/name`.
pub fn repo_ok(s: &str) -> bool {
    s.split_once('/')
        .is_some_and(|(owner, name)| name_ok(owner) && name_ok(name))
}

/// A branch or tag.
pub fn ref_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

/// A bare host name: letters, digits and hyphens in labels separated by dots, with at least two labels, and not an
/// address of numbers.
pub fn host_ok(s: &str) -> bool {
    let labels: Vec<&str> = s.split('.').collect();
    s.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        && !labels
            .last()
            .is_some_and(|l| l.chars().all(|c| c.is_ascii_digit()))
}

/// The id of a Slack channel, as the workspace lists it.
pub fn channel_ok(s: &str) -> bool {
    s.len() >= 9
        && s.len() <= 30
        && s.starts_with(['C', 'G'])
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// `HH:MM`, 24 hours.
pub fn time_ok(s: &str) -> bool {
    s.len() == 5
        && s.split_once(':').is_some_and(|(h, m)| {
            h.len() == 2
                && m.len() == 2
                && h.parse::<u32>().is_ok_and(|h| h < 24)
                && m.parse::<u32>().is_ok_and(|m| m < 60)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_checks_fit_what_github_and_slack_accept() {
        assert!(repo_ok("acme/web") && repo_ok("a.b/c_d-1"));
        assert!(!repo_ok("acme") && !repo_ok("acme/") && !repo_ok("/web") && !repo_ok("a/b c"));
        assert!(ref_ok("main") && ref_ok("feature/x-1") && !ref_ok("a..b") && !ref_ok(""));
        assert!(!ref_ok(&"a".repeat(201)) && !ref_ok("a b"));
        assert!(host_ok("staging.example.com") && host_ok("a-b.example.co"));
        for bad in [
            "example", "-a.com", "a-.com", "a..com", "10.0.0.1", "a b.com", "",
        ] {
            assert!(!host_ok(bad), "{bad}");
        }
        assert!(!host_ok(&format!("{}.com", "a".repeat(64))));
        assert!(channel_ok("C01BUILDS") && channel_ok("G01BUILDS9"));
        for bad in [
            "#builds",
            "C01",
            "c01builds",
            "D01BUILDS",
            "C01BUILDS ",
            &"C".repeat(31),
        ] {
            assert!(!channel_ok(bad), "{bad}");
        }
        assert!(time_ok("00:00") && time_ok("23:59"));
        for bad in ["24:00", "9:30", "12:60", "12-30", "ab:cd", "12:3x"] {
            assert!(!time_ok(bad), "{bad}");
        }
        assert!(name_ok("e2e.yml") && !name_ok("e2e yml") && !name_ok(""));
    }
}
