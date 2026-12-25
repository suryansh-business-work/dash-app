//! Builds: one for each phone system, numbered per app, made by the machine and kept with its files.

use crate::kit::{Get, conflict, find, invalid, locked, must, now_ms, patch, stamp, vals};
use crate::{machine, version};
use portal_engine::blobs;
use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

/// What a build may hold, with the type phones and stores know it by.
pub const FILES: [(&str, &str); 3] = [
    ("apk", "application/vnd.android.package-archive"),
    ("aab", "application/octet-stream"),
    ("ipa", "application/octet-stream"),
];
/// Older builds than the newest so many of an app lose their files.
const KEPT: usize = 10;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewBuild {
    /// Id of the app.
    pub app: String,
    /// android, ios, or empty for both.
    pub platform: String,
    /// Such as 1.2.0; empty for the newest version of the app.
    pub version: String,
}

/// The id of the app in the store of a platform.
pub fn store_id<'a>(app: &'a RecordView, platform: &str) -> &'a str {
    app.s(if platform == "ios" {
        "iosId"
    } else {
        "androidId"
    })
}

fn ready(app: &RecordView, platform: &str) -> ApiResult<()> {
    let missing = |field: &str, what: &str| {
        Err(invalid(
            field,
            format!("First give the app its {what} under Apps."),
        ))
    };
    if app.values.get("icon").is_none_or(Value::is_null) {
        return missing("app", "icon");
    }
    match platform {
        "ios" if store_id(app, platform).is_empty() => missing("platform", "iPhone bundle ID"),
        "android" if store_id(app, platform).is_empty() => {
            missing("platform", "Android application ID")
        }
        _ => Ok(()),
    }
}

/// Asks the machine for builds. A build that could not even start says why.
pub async fn start(
    records: &Records,
    org: &str,
    n: &NewBuild,
    who: &Actor,
    email: &str,
) -> ApiResult<Vec<RecordView>> {
    let app = must(records, org, "apps", &n.app).await?;
    let name = if n.version.is_empty() {
        app.s("latest")
    } else {
        &n.version
    };
    let name = if name.is_empty() { "1.0.0" } else { name };
    if version(name).is_none() {
        return Err(invalid("version", "Use a version such as 1.2.0."));
    }
    let platforms: &[&str] = match n.platform.as_str() {
        "android" => &["android"],
        "ios" => &["ios"],
        "" => &["android", "ios"],
        _ => return Err(invalid("platform", "Choose android or ios.")),
    };
    for p in platforms {
        ready(&app, p)?;
    }
    let made = locked(records, org, &format!("builds:{}", app.id), async {
        let all = find(records, org, "builds", json!({ "app": app.id })).await?;
        if all.iter().any(|b| ["queued", "running"].contains(&b.s("status"))) {
            return Err(conflict("This app is being made right now. Wait for it, or cancel it."));
        }
        let number = all.iter().map(|b| b.f("number")).fold(0.0, f64::max) + 1.0;
        let mut made = vec![];
        for p in platforms {
            let v = vals(json!({
                "label": format!("{} {name} ({number})", app.s("name")), "app": app.id, "platform": p, "versionName": name, "number": number, "status": "queued", "startedBy": email,
            }));
            made.push(records.create(org, "builds", &v, None, who).await?);
        }
        Ok(made)
    })
    .await?;
    let mut out = vec![];
    for b in made {
        let more =
            json!({ "platform": b.s("platform"), "task": "build", "account": account(org, &app) });
        out.push(match machine::start(records, org, &format!("builds/{}", b.id), more, email).await {
            Ok(()) => b,
            Err(e) => {
                let v = vals(json!({ "status": "failed", "error": e.message, "finishedAt": stamp(now_ms()) }));
                patch(records, org, "builds", &b.id, &v, who).await?
            }
        });
    }
    Ok(out)
}

/// Whose store keys the machine uses: a set of secrets of the repository, named after the organization for its own.
pub fn account(org: &str, app: &RecordView) -> String {
    if app.s("account") == "own" {
        format!("mobile-{org}")
    } else {
        "mobile".into()
    }
}

pub async fn cancel(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let b = must(records, org, "builds", id).await?;
    if !["queued", "running"].contains(&b.s("status")) {
        return Err(conflict("This build is over."));
    }
    machine::over(records, org, &format!("builds/{id}")).await?;
    let v = vals(json!({ "status": "cancelled", "finishedAt": stamp(now_ms()) }));
    patch(records, org, "builds", id, &v, who).await
}

/// What the machine says about a build.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Word {
    /// running, built or failed; for a release: live or failed.
    pub status: String,
    pub log: String,
    pub error: String,
    pub run_url: String,
    /// Signed with the key of the store.
    pub signed: bool,
}

/// The last letters of a text: the end of a log is what tells.
pub fn tail(text: &str, most: usize) -> String {
    let n = text.chars().count();
    text.chars().skip(n.saturating_sub(most)).collect()
}

pub async fn said(records: &Records, org: &str, id: &str, w: &Word) -> ApiResult<()> {
    let who = Actor::person("machine@mobile");
    let b = must(records, org, "builds", id).await?;
    let files = FILES.iter().any(|(k, _)| !b.s(k).is_empty());
    let (status, error) = match w.status.as_str() {
        "running" => ("running", String::new()),
        "built" if files => ("built", String::new()),
        "built" => ("failed", "The machine made no file.".into()),
        _ => (
            "failed",
            if w.error.is_empty() {
                "The machine could not make it. Its words are below.".into()
            } else {
                tail(&w.error, 300)
            },
        ),
    };
    let mut v = json!({ "status": status, "error": error, "signed": w.signed });
    if w.run_url.starts_with("https://github.com/") {
        v["runUrl"] = json!(w.run_url);
    }
    if !w.log.is_empty() {
        v["log"] = json!(tail(&w.log, 15_000));
    }
    if status != "running" {
        v["finishedAt"] = json!(stamp(now_ms()));
        machine::over(records, org, &format!("builds/{id}")).await?;
    }
    patch(records, org, "builds", id, &vals(v), &who).await?;
    if status == "built" {
        tidy(records, org, b.s("app"), b.s("platform")).await?;
    }
    Ok(())
}

/// Only the newest builds keep their files.
async fn tidy(records: &Records, org: &str, app: &str, platform: &str) -> ApiResult<()> {
    let who = Actor::person("machine@mobile");
    let mut all = find(
        records,
        org,
        "builds",
        json!({ "app": app, "platform": platform, "status": "built" }),
    )
    .await?;
    all.reverse();
    for old in all.iter().skip(KEPT) {
        for (kind, _) in FILES {
            if !old.s(kind).is_empty() {
                blobs::remove(&records.db, org, old.s(kind)).await?;
                patch(
                    records,
                    org,
                    "builds",
                    &old.id,
                    &vals(json!({ kind: "" })),
                    &who,
                )
                .await?;
            }
        }
    }
    Ok(())
}

/// Keeps one file the machine made.
pub async fn keep(
    records: &Records,
    org: &str,
    id: &str,
    kind: &str,
    bytes: &[u8],
) -> ApiResult<()> {
    let b = must(records, org, "builds", id).await?;
    let mime = FILES.iter().find(|f| f.0 == kind).map(|f| f.1);
    // All three are zip archives.
    let Some(mime) = mime.filter(|_| bytes.starts_with(b"PK")) else {
        return Err(invalid("file", "Send an apk, aab or ipa file."));
    };
    let name = format!(
        "{}.{kind}",
        b.s("label").replace(['(', ')'], "").replace(' ', "-")
    );
    let kept = blobs::put(
        &records.db,
        org,
        "app",
        &name,
        mime,
        bytes,
        "machine@mobile",
    )
    .await?;
    if !b.s(kind).is_empty() {
        blobs::remove(&records.db, org, b.s(kind)).await?;
    }
    let who = Actor::person("machine@mobile");
    patch(
        records,
        org,
        "builds",
        id,
        &vals(json!({ kind: kept.id })),
        &who,
    )
    .await?;
    Ok(())
}

/// A link to a file that works for a week, for a phone that is not signed in.
pub async fn link(records: &Records, org: &str, id: &str, kind: &str) -> ApiResult<Value> {
    let b = must(records, org, "builds", id).await?;
    let file = if FILES.iter().any(|f| f.0 == kind) {
        b.s(kind)
    } else {
        ""
    };
    let week = Duration::from_secs(7 * 24 * 3600);
    match blobs::share(&records.db, org, file, week).await? {
        Some(token) => Ok(
            json!({ "url": format!("{}/api/public/mobile/files/{token}", portal_url("mobile")) }),
        ),
        None => Err(conflict(
            "This file is not kept any more. Make the app again.",
        )),
    }
}

/// Builds the machine never spoke of again.
pub async fn lost(records: &Records, org: &str) -> ApiResult<()> {
    let who = Actor::person("system@mobile");
    let open = json!({ "status": { "$in": ["queued", "running"] } });
    for b in find(records, org, "builds", open).await? {
        if crate::kit::ms(&b.created_at).unwrap_or(0) < now_ms() - machine::HOURS * 3_600_000 {
            let v = vals(
                json!({ "status": "failed", "error": "The machine never answered. Start it again.", "finishedAt": stamp(now_ms()) }),
            );
            patch(records, org, "builds", &b.id, &v, &who).await?;
        }
    }
    Ok(())
}
