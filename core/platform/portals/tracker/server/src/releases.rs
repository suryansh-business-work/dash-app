//! Versions of the desktop and phone apps. The platform team keeps the record (where the files are, what is new, the oldest version
//! that may still record); every organization's people read it on the downloads page, and the app asks it for updates.

use crate::builds;
use crate::refusal::{Answer, invalid};
use crate::store::{RELEASES, all, bson, coll, int, json, now, text};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::auth::User;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::seal::token;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

/// The systems the app runs on: the desktop app and the phone app (Android and iOS) speak the same device API.
pub const PLATFORMS: [&str; 5] = ["win32", "darwin", "linux", "android", "ios"];
const ARCHS: [&str; 3] = ["x64", "arm64", "universal"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct File {
    pub platform: String,
    pub arch: String,
    pub name: String,
    pub url: String,
    pub size: i64,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct ReleaseInput {
    pub version: String,
    pub minimum_version: String,
    pub notes: String,
    pub published: bool,
    pub files: Vec<File>,
}

/// `1.12.3` as numbers to compare; anything after a dash is left out.
pub fn parts(version: &str) -> Option<(u32, u32, u32)> {
    let mut numbers = version
        .trim()
        .split('-')
        .next()?
        .split('.')
        .map(|n| n.parse::<u32>().ok());
    let found = (numbers.next()??, numbers.next()??, numbers.next()??);
    numbers.next().is_none().then_some(found)
}

impl ReleaseInput {
    fn problems(&self) -> FieldErrors {
        let mut out = FieldErrors::new();
        let mut wrong = |bad: bool, field: String, why: &str| {
            if bad {
                out.insert(field, why.into());
            }
        };
        let (version, minimum) = (parts(&self.version), parts(&self.minimum_version));
        wrong(
            version.is_none(),
            "version".into(),
            "Use a version like 1.4.0.",
        );
        wrong(
            !self.minimum_version.is_empty() && minimum.is_none(),
            "minimumVersion".into(),
            "Use a version like 1.4.0, or leave it empty.",
        );
        wrong(
            minimum > version,
            "minimumVersion".into(),
            "It cannot be newer than this version.",
        );
        wrong(
            self.notes.chars().count() > 4000,
            "notes".into(),
            "Use at most 4000 characters.",
        );
        wrong(
            self.files.len() > 12,
            "files".into(),
            "Use at most 12 files.",
        );
        wrong(
            self.published && self.files.is_empty(),
            "files".into(),
            "Add at least one file before you publish.",
        );
        for (i, f) in self.files.iter().enumerate() {
            let at = |k: &str| format!("files.{i}.{k}");
            wrong(
                !PLATFORMS.contains(&f.platform.as_str()),
                at("platform"),
                "Choose a platform.",
            );
            wrong(
                !ARCHS.contains(&f.arch.as_str()),
                at("arch"),
                "Choose a processor.",
            );
            wrong(
                f.name.trim().is_empty() || f.name.chars().count() > 200,
                at("name"),
                "Use 1 to 200 characters.",
            );
            let address = f.url.starts_with("https://")
                && f.url.len() <= 2000
                && !f.url.contains(char::is_whitespace);
            wrong(!address, at("url"), "Use an https:// address.");
            wrong(f.size < 0, at("size"), "Use the size in bytes.");
            let hash = f.sha256.is_empty()
                || (f.sha256.len() == 64 && f.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            wrong(
                !hash,
                at("sha256"),
                "Use the 64 characters of a SHA-256, or leave it empty.",
            );
        }
        out
    }
}

pub fn must_be_platform(user: &User) -> ApiResult<()> {
    if user.admin {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "App releases are for the platform team only.",
        ))
    }
}

fn view(d: Document) -> Value {
    let id = text(&d, "_id");
    let mut v = json(d);
    if let Some(o) = v.as_object_mut() {
        o.remove("_id");
        o.insert("id".into(), json!(id));
    }
    v
}

fn has_platform(release: &Document, platform: &str) -> bool {
    release.get_array("files").is_ok_and(|files| {
        files
            .iter()
            .filter_map(Bson::as_document)
            .any(|f| text(f, "platform") == platform)
    })
}

/// The releases, newest first: the ones written by hand and the installers found on the server (see [`builds`]). A version
/// written by hand, even a withdrawn one, is never replaced by a folder.
async fn rows(
    records: &Records,
    origin: &str,
    published: bool,
    platform: Option<&str>,
) -> ApiResult<Vec<Document>> {
    rows_in(records, &builds::folder(), origin, published, platform).await
}

async fn rows_in(
    records: &Records,
    folder: &Path,
    origin: &str,
    published: bool,
    platform: Option<&str>,
) -> ApiResult<Vec<Document>> {
    let mut rows = all(&records.db, RELEASES, doc! {}, doc! { "at": -1 }, 200).await?;
    let written: Vec<String> = rows.iter().map(|d| text(d, "version")).collect();
    rows.extend(
        builds::scan(folder, origin)
            .into_iter()
            .filter(|b| !written.contains(&text(b, "version"))),
    );
    rows.retain(|d| {
        (!published || d.get_bool("published").unwrap_or(false))
            && platform.is_none_or(|p| has_platform(d, p))
    });
    rows.sort_by_key(|d| std::cmp::Reverse(parts(&text(d, "version"))));
    Ok(rows)
}

/// [`list`] over a folder of the test's own.
#[cfg(test)]
pub async fn list_in(
    records: &Records,
    folder: &Path,
    origin: &str,
    published: bool,
    platform: Option<&str>,
) -> ApiResult<Vec<Value>> {
    Ok(rows_in(records, folder, origin, published, platform)
        .await?
        .into_iter()
        .map(view)
        .collect())
}

pub async fn list(records: &Records, origin: &str, published: bool) -> ApiResult<Vec<Value>> {
    Ok(rows(records, origin, published, None)
        .await?
        .into_iter()
        .map(view)
        .collect())
}

/// Writes a release (a new one without `id`).
pub async fn save(
    records: &Records,
    id: Option<&str>,
    mut input: ReleaseInput,
    by: &str,
) -> ApiResult<Value> {
    input.version = input.version.trim().to_owned();
    input.minimum_version = input.minimum_version.trim().to_owned();
    let mut problems = input.problems();
    let other = doc! { "version": &input.version, "_id": { "$ne": id.unwrap_or_default() } };
    let releases = coll(&records.db, RELEASES);
    if releases.find_one(other).await?.is_some() {
        problems.insert(
            "version".into(),
            "There is a release with this version already.".into(),
        );
    }
    if !problems.is_empty() {
        return Err(ApiError::invalid(problems));
    }
    let set = doc! {
        "version": &input.version, "minimumVersion": &input.minimum_version, "notes": input.notes.trim(),
        "published": input.published, "files": bson(&input.files)?, "by": by, "at": now(),
    };
    let id = id.map_or_else(|| token(12), str::to_owned);
    releases
        .update_one(doc! { "_id": &id }, doc! { "$set": set })
        .upsert(true)
        .await?;
    // The day it was first published stays when its notes change.
    let first = doc! { "_id": &id, "published": true, "publishedAt": { "$exists": false } };
    releases
        .update_one(first, doc! { "$set": { "publishedAt": now() } })
        .await?;
    let saved = releases
        .find_one(doc! { "_id": &id })
        .await?
        .unwrap_or_default();
    Ok(view(saved))
}

pub async fn exists(records: &Records, id: &str) -> ApiResult<()> {
    let found = coll(&records.db, RELEASES)
        .find_one(doc! { "_id": id })
        .await?;
    found
        .map(drop)
        .ok_or_else(|| ApiError::not_found("This release does not exist."))
}

pub async fn delete(records: &Records, id: &str) -> ApiResult<()> {
    exists(records, id).await?;
    coll(&records.db, RELEASES)
        .delete_one(doc! { "_id": id })
        .await?;
    Ok(())
}

/// The newest published release with a file for a platform, and that file. One for the processor wins over one for all.
async fn newest(
    records: &Records,
    origin: &str,
    platform: &str,
    arch: &str,
) -> ApiResult<Option<(Document, Document)>> {
    for r in rows(records, origin, true, Some(platform)).await? {
        let files: Vec<Document> = r
            .get_array("files")
            .map(|a| a.iter().filter_map(Bson::as_document).cloned().collect())
            .unwrap_or_default();
        let fits = |wanted: &str| {
            files
                .iter()
                .find(|f| text(f, "platform") == platform && text(f, "arch") == wanted)
                .cloned()
        };
        let any = || if arch.is_empty() { fits("x64") } else { None };
        if let Some(file) = fits(arch).or_else(|| fits("universal")).or_else(any) {
            return Ok(Some((r, file)));
        }
    }
    Ok(None)
}

/// The oldest version that may still record on a platform: the highest one any published release asks for.
async fn minimum(records: &Records, platform: &str) -> ApiResult<String> {
    let asked = rows(records, "", true, Some(platform)).await?;
    let highest = asked
        .iter()
        .map(|r| text(r, "minimumVersion"))
        .max_by_key(|v| parts(v));
    Ok(highest.unwrap_or_default())
}

/// Is this version too old to record?
pub async fn required(records: &Records, platform: &str, version: &str) -> ApiResult<bool> {
    let minimum = minimum(records, platform).await?;
    Ok(!minimum.is_empty() && parts(version) < parts(&minimum))
}

/// `GET /api/device/update`
pub async fn update(
    records: &Records,
    origin: &str,
    platform: &str,
    arch: &str,
    version: &str,
) -> Answer<Value> {
    if !PLATFORMS.contains(&platform) {
        return Err(invalid(
            "platform",
            "Use win32, darwin, linux, android or ios.",
        ));
    }
    let found = newest(records, origin, platform, arch).await?;
    let minimum = minimum(records, platform).await?;
    let mut out = json!({
        "available": false, "required": required(records, platform, version).await?,
        "version": null, "minimumVersion": (!minimum.is_empty()).then_some(minimum), "notes": null, "publishedAt": null, "file": null,
        "downloadsUrl": format!("{origin}/downloads"),
    });
    if let Some((r, f)) = found {
        let newest = text(&r, "version");
        out["available"] = json!(parts(&newest) > parts(version));
        out["version"] = json!(newest);
        out["notes"] = json!(text(&r, "notes"));
        out["publishedAt"] = json!(int(&r, "publishedAt"));
        out["file"] = json!({
            "name": text(&f, "name"), "url": text(&f, "url"), "size": int(&f, "size"), "sha256": text(&f, "sha256"), "arch": text(&f, "arch"),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_as_numbers() {
        assert!(parts("1.10.0") > parts("1.9.9"));
        assert_eq!(parts("2.0.0-beta.1"), Some((2, 0, 0)));
        for bad in ["1.0", "1.0.0.0", "v1.0.0", "", "1.x.0"] {
            assert_eq!(parts(bad), None, "{bad}");
        }
    }

    #[test]
    fn says_what_a_release_lacks() {
        let file = File {
            platform: "win32".into(),
            arch: "x64".into(),
            name: "a.exe".into(),
            url: "https://x.test/a.exe".into(),
            size: 1,
            sha256: String::new(),
        };
        let good = ReleaseInput {
            version: "1.2.0".into(),
            minimum_version: "1.0.0".into(),
            published: true,
            files: vec![file],
            ..ReleaseInput::default()
        };
        assert!(good.problems().is_empty());
        for phone in ["android", "ios"] {
            let mut f = good.files[0].clone();
            f.platform = phone.into();
            f.arch = "universal".into();
            let p = ReleaseInput {
                files: vec![f],
                ..good.clone()
            };
            assert!(p.problems().is_empty(), "{phone}");
        }
        let odd = File {
            platform: "beos".into(),
            arch: "mips".into(),
            url: "http://x".into(),
            size: -1,
            sha256: "zz".into(),
            ..File::default()
        };
        let bad = ReleaseInput {
            version: "1".into(),
            minimum_version: "2.0.0".into(),
            files: vec![odd],
            ..good.clone()
        };
        assert_eq!(bad.problems().len(), 8);
        assert!(
            ReleaseInput {
                files: vec![],
                ..good
            }
            .problems()
            .contains_key("files")
        );
    }
}
