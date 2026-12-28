//! What a portal may ask of a Google Drive connection besides storing a file (`storage.rs`): how the Drive stands
//! (account, space used, what the connection may do), its files and shared drives, who a file is shared with, sharing
//! and unsharing it, one file's bytes for a library, and a count of everything in it with the copies it holds twice.
//!
//! How far the connection reaches is its `access` setting: `own` (only what was made through it, `drive.file`), `read`
//! (the whole Drive, read only) or `manage` (the whole Drive, sharing too). Authorize again after changing it.

use crate::http::{Ctx, Req, json_or_error};
use crate::oauth::{access_token, value_str};
use crate::ops::text;
use crate::store::Conn;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use portal_engine::config::portal_url;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

pub const KINDS: [&str; 7] = [
    "drive.status",
    "drive.files",
    "drive.drives",
    "drive.permissions",
    "drive.share",
    "drive.unshare",
    "drive.fetch",
];
pub const SCAN: &str = "drive.scan";
/// Keeps a copy of a file of the Uploads library in the Drive.
pub const STORE: &str = "drive.store";
const API: &str = "https://www.googleapis.com/drive/v3";
const FOLDER: &str = "application/vnd.google-apps.folder";
/// The largest file that goes back inside an answer.
pub const MAX_FILE: i64 = 8 * 1024 * 1024;
/// Files a count reads at most: five pages of a thousand.
const SCAN_PAGES: usize = 5;
const FILE_FIELDS: &str = "id,name,mimeType,size,modifiedTime,createdTime,owners(displayName,emailAddress),\
webViewLink,thumbnailLink,shared,capabilities(canShare),imageMediaMetadata(width,height),\
videoMediaMetadata(width,height,durationMillis)";

pub fn is_drive(kind: &str) -> bool {
    KINDS.contains(&kind) || kind == SCAN || kind == STORE
}

/// What the connection was set to reach.
pub fn access(conn: &Conn) -> &'static str {
    match conn.cfg("access").as_str() {
        "read" => "read",
        "manage" => "manage",
        _ => "own",
    }
}

/// The permission the consent page asks for beyond `drive.file`.
pub fn scope(conn: &Conn) -> Option<&'static str> {
    if conn.provider.id != "google-drive" {
        return None;
    }
    match access(conn) {
        "read" => Some("https://www.googleapis.com/auth/drive.readonly"),
        "manage" => Some("https://www.googleapis.com/auth/drive"),
        _ => None,
    }
}

/// What a file is, by its type: image, video, audio, pdf, folder, document or other.
pub fn kind_of(mime: &str) -> &'static str {
    match mime {
        FOLDER => "folder",
        "application/pdf" => "pdf",
        m if m.starts_with("image/") => "image",
        m if m.starts_with("video/") => "video",
        m if m.starts_with("audio/") => "audio",
        m if m.starts_with("application/vnd.google-apps.") || m.starts_with("text/") => "document",
        _ => "other",
    }
}

fn quoted(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

/// A Drive id: letters, digits, `-` and `_`.
fn id_ok(id: &str) -> Result<&str, String> {
    let ok = !id.is_empty()
        && id.len() <= 200
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then_some(id)
        .ok_or_else(|| "Give the id of a file of the Drive.".into())
}

/// The search of the Drive API for what was asked.
pub fn query(args: &Value) -> Result<String, String> {
    let mut q = vec!["trashed = false".to_owned()];
    let search = text(args, "search");
    if search.chars().count() > 200 {
        return Err("Search for at most 200 characters.".into());
    }
    if !search.is_empty() {
        q.push(format!("name contains '{}'", quoted(&search)));
    }
    match text(args, "kind").as_str() {
        "" | "any" => {}
        "image" | "video" | "audio" => {
            q.push(format!("mimeType contains '{}/'", text(args, "kind")));
        }
        "pdf" => q.push("mimeType = 'application/pdf'".into()),
        "folder" => q.push(format!("mimeType = '{FOLDER}'")),
        _ => return Err("Pick image, video, audio, pdf, folder or any.".into()),
    }
    let folder = text(args, "folder");
    if !folder.is_empty() {
        q.push(format!("'{}' in parents", id_ok(&folder)?));
    }
    Ok(q.join(" and "))
}

fn num(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

/// A file as the portals read it.
pub fn file(f: &Value) -> Value {
    let mime = value_str(&f["mimeType"]);
    let owners: Vec<String> = f["owners"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| {
            let name = value_str(&o["displayName"]);
            if name.is_empty() {
                value_str(&o["emailAddress"])
            } else {
                name
            }
        })
        .collect();
    let media = if f["videoMediaMetadata"].is_object() {
        &f["videoMediaMetadata"]
    } else {
        &f["imageMediaMetadata"]
    };
    json!({
        "id": f["id"], "name": f["name"], "kind": kind_of(&mime), "mime": mime, "size": num(&f["size"]),
        "modifiedAt": f["modifiedTime"], "createdAt": f["createdTime"], "owners": owners,
        "link": f["webViewLink"], "thumbnail": f["thumbnailLink"], "shared": f["shared"] == json!(true),
        "canShare": f["capabilities"]["canShare"] == json!(true), "width": num(&media["width"]),
        "height": num(&media["height"]), "durationMs": num(&f["videoMediaMetadata"]["durationMillis"]),
    })
}

async fn call(req: Req) -> Result<Value, String> {
    let said = |e: String| format!("Google Drive: {e}");
    let res = req.send().await.map_err(|e| said(e.to_string()))?;
    json_or_error(res).await.map_err(said)
}

/// One kind of Drive work.
pub async fn work(ctx: &Ctx, conn: &mut Conn, kind: &str, args: &Value) -> Result<Value, String> {
    if conn.provider.id != "google-drive" {
        return Err("This needs a Google Drive connection.".into());
    }
    let (token, _) = access_token(ctx, conn).await?;
    let get = |path: &str| {
        ctx.http
            .get(ctx.url(&format!("{API}{path}")))
            .bearer_auth(&token)
    };
    match kind {
        "drive.status" => {
            let about = get("/about").query(&[(
                "fields",
                "user(displayName,emailAddress),storageQuota(limit,usage,usageInDrive,usageInDriveTrash)",
            )]);
            let a = call(about).await?;
            let s = &a["storageQuota"];
            let level = access(conn);
            Ok(json!({
                "email": a["user"]["emailAddress"], "name": a["user"]["displayName"], "access": level,
                "folder": conn.cfg("folder"), "canBrowse": level != "own", "canShare": level == "manage",
                "storage": { "limit": num(&s["limit"]), "usage": num(&s["usage"]),
                    "drive": num(&s["usageInDrive"]), "trash": num(&s["usageInDriveTrash"]) },
            }))
        }
        "drive.files" => {
            let q = query(args)?;
            let size = num(&args["pageSize"])
                .unwrap_or(50)
                .clamp(1, 100)
                .to_string();
            let fields = format!("nextPageToken,incompleteSearch,files({FILE_FIELDS})");
            let mut ask = vec![
                ("q", q),
                ("pageSize", size),
                ("fields", fields),
                ("orderBy", "folder,modifiedTime desc".into()),
                ("supportsAllDrives", "true".into()),
                ("includeItemsFromAllDrives", "true".into()),
            ];
            let page = text(args, "pageToken");
            if !page.is_empty() {
                ask.push(("pageToken", page));
            }
            let drive = text(args, "drive");
            if !drive.is_empty() {
                ask.push(("corpora", "drive".into()));
                ask.push(("driveId", id_ok(&drive)?.to_owned()));
            }
            let v = call(get("/files").query(&ask)).await?;
            let files: Vec<Value> = v["files"]
                .as_array()
                .into_iter()
                .flatten()
                .map(file)
                .collect();
            Ok(json!({
                "files": files, "nextPageToken": value_str(&v["nextPageToken"]),
                "incomplete": v["incompleteSearch"] == json!(true),
            }))
        }
        "drive.drives" => {
            let v = call(get("/drives").query(&[("pageSize", "100")])).await?;
            let drives: Vec<Value> = v["drives"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|d| json!({ "id": d["id"], "name": d["name"] }))
                .collect();
            Ok(json!({ "drives": drives }))
        }
        "drive.permissions" => {
            let id = id_ok(&text(args, "file"))?.to_owned();
            let fields = "permissions(id,type,role,emailAddress,domain,displayName)";
            let ask = [("supportsAllDrives", "true"), ("fields", fields)];
            let v = call(get(&format!("/files/{id}/permissions")).query(&ask)).await?;
            let list: Vec<Value> = v["permissions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    json!({ "id": p["id"], "type": p["type"], "role": p["role"], "email": p["emailAddress"],
                        "domain": p["domain"], "name": p["displayName"] })
                })
                .collect();
            Ok(json!({ "file": id, "permissions": list }))
        }
        "drive.share" => share(ctx, &token, args).await,
        "drive.unshare" => {
            let id = id_ok(&text(args, "file"))?.to_owned();
            let p = id_ok(&text(args, "permission"))?.to_owned();
            let url = ctx.url(&format!("{API}/files/{id}/permissions/{p}"));
            let req = ctx.http.delete(url).bearer_auth(&token);
            call(req.query(&[("supportsAllDrives", "true")])).await?;
            Ok(json!({ "file": id, "permission": p, "removed": true }))
        }
        "drive.fetch" => fetch(ctx, &token, args).await,
        STORE => store(ctx, conn, &token, args).await,
        SCAN => scan(ctx, &token, args).await,
        _ => Err("Integrations does not know this kind of work.".into()),
    }
}

/// Gives a person, a group, a domain or anyone with the link a role on a file.
async fn share(ctx: &Ctx, token: &str, args: &Value) -> Result<Value, String> {
    let id = id_ok(&text(args, "file"))?.to_owned();
    let who = text(args, "type");
    let role = text(args, "role");
    if !["reader", "commenter", "writer"].contains(&role.as_str()) {
        return Err("Pick reader, commenter or writer.".into());
    }
    let mut body = json!({ "type": who, "role": role });
    match who.as_str() {
        "user" | "group" => {
            let email = text(args, "email");
            if !portal_engine::values::is_email(&email) {
                return Err("Give an email address.".into());
            }
            body["emailAddress"] = json!(email);
        }
        "domain" => {
            let domain = text(args, "domain").to_lowercase();
            if !domain_ok(&domain) {
                return Err("Write the domain like example.com.".into());
            }
            body["domain"] = json!(domain);
        }
        "anyone" => {}
        _ => return Err("Share with a user, a group, a domain or anyone.".into()),
    }
    let notify = if matches!(who.as_str(), "user" | "group") && args["notify"] == json!(true) {
        "true"
    } else {
        "false"
    };
    let ask = [
        ("supportsAllDrives", "true"),
        ("sendNotificationEmail", notify),
        ("fields", "id,type,role,emailAddress,domain"),
    ];
    let url = ctx.url(&format!("{API}/files/{id}/permissions"));
    let req = ctx
        .http
        .post(url)
        .bearer_auth(token)
        .query(&ask)
        .json(&body);
    let p = call(req).await?;
    Ok(json!({ "file": id, "permission": {
        "id": p["id"], "type": p["type"], "role": p["role"], "email": p["emailAddress"], "domain": p["domain"],
    } }))
}

/// One file's bytes, inside the answer: images, videos, audio and PDFs of at most 8 MB.
async fn fetch(ctx: &Ctx, token: &str, args: &Value) -> Result<Value, String> {
    let id = id_ok(&text(args, "file"))?.to_owned();
    let url = ctx.url(&format!("{API}/files/{id}"));
    let about = ctx.http.get(&url).bearer_auth(token);
    let ask = [
        ("fields", "id,name,mimeType,size"),
        ("supportsAllDrives", "true"),
    ];
    let f = call(about.query(&ask)).await?;
    let mime = value_str(&f["mimeType"]);
    if !matches!(kind_of(&mime), "image" | "video" | "audio" | "pdf") {
        return Err(format!(
            "{} is not a picture, video, recording or PDF.",
            value_str(&f["name"])
        ));
    }
    if num(&f["size"]).unwrap_or(0) > MAX_FILE {
        return Err(format!("{} is larger than 8 MB.", value_str(&f["name"])));
    }
    let res = ctx
        .http
        .get(&url)
        .bearer_auth(token)
        .query(&[("alt", "media"), ("supportsAllDrives", "true")])
        .send()
        .await
        .map_err(|e| format!("Google Drive: {e}"))?;
    if !res.status().is_success() {
        return Err(format!(
            "Google Drive: {} while reading the file",
            res.status().as_u16()
        ));
    }
    let bytes = res
        .bytes()
        .await
        .map_err(|e| format!("Google Drive: {e}"))?;
    if i64::try_from(bytes.len()).unwrap_or(i64::MAX) > MAX_FILE {
        return Err(format!("{} is larger than 8 MB.", value_str(&f["name"])));
    }
    Ok(json!({ "file": {
        "id": id, "name": f["name"], "mime": mime, "size": bytes.len(), "data": STANDARD.encode(&bytes),
    } }))
}

/// How long the bytes of one file may travel.
const COPYING: Duration = Duration::from_secs(14 * 60);
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";

/// Puts a file of the Uploads library in the Drive, as a new file in the connection's folder (and `folder` inside it).
/// The bytes go through part by part, so a video does not have to fit in memory. Only an address of Uploads is read.
async fn store(ctx: &Ctx, conn: &Conn, token: &str, args: &Value) -> Result<Value, String> {
    let (from, name) = (text(args, "url"), text(args, "name"));
    if !from.starts_with(&format!("{}/", portal_url("uploads"))) {
        return Err("Only files of Uploads are copied to the Drive.".into());
    }
    if name.is_empty() {
        return Err("Give the file a name.".into());
    }
    let src = ctx
        .http
        .get(ctx.url(&from))
        .timeout(COPYING)
        .send()
        .await
        .map_err(|e| format!("Uploads: {e}"))?;
    if !src.status().is_success() {
        return Err(format!(
            "Uploads: {} while reading the file",
            src.status().as_u16()
        ));
    }
    let size = src
        .content_length()
        .ok_or("Uploads did not say how large the file is.")?;
    let mime = src
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_owned();
    let under =
        crate::storage::drive_path(ctx, token, &conn.cfg("folder"), &text(args, "folder")).await?;
    let start = ctx
        .http
        .post(ctx.url(UPLOAD))
        .query(&[("uploadType", "resumable"), ("fields", "id,webViewLink")])
        .bearer_auth(token)
        .header("X-Upload-Content-Type", &mime)
        .header("X-Upload-Content-Length", size.to_string())
        .json(&json!({ "name": name, "parents": [under] }))
        .send()
        .await
        .map_err(|e| format!("Google Drive: {e}"))?;
    let session = start
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    json_or_error(start)
        .await
        .map_err(|e| format!("Google Drive: {e}"))?;
    let session = session
        .filter(|s| s.starts_with("https://www.googleapis.com/"))
        .ok_or("Google Drive did not open an upload.")?;
    let put = ctx
        .http
        .put(ctx.url(&session))
        .header("Content-Type", mime)
        .header("Content-Length", size.to_string())
        .body(reqwest::Body::wrap_stream(src.bytes_stream()))
        .timeout(COPYING);
    let f = call(put).await?;
    Ok(json!({ "file": f["id"], "link": f["webViewLink"], "size": size }))
}

/// Counts what is in the Drive (or one folder) by kind and finds the files it holds more than once.
async fn scan(ctx: &Ctx, token: &str, args: &Value) -> Result<Value, String> {
    let q = query(&json!({ "folder": args["folder"] }))?;
    let mut page = String::new();
    let mut kinds: BTreeMap<&'static str, (i64, i64)> = BTreeMap::new();
    let mut same: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let (mut files, mut total, mut truncated) = (0_i64, 0_i64, false);
    for n in 0..SCAN_PAGES {
        let mut ask = vec![
            ("q", q.clone()),
            ("pageSize", "1000".to_owned()),
            (
                "fields",
                "nextPageToken,files(id,name,mimeType,size,md5Checksum,webViewLink)".to_owned(),
            ),
            ("supportsAllDrives", "true".to_owned()),
            ("includeItemsFromAllDrives", "true".to_owned()),
        ];
        if !page.is_empty() {
            ask.push(("pageToken", page.clone()));
        }
        let url = ctx.url(&format!("{API}/files"));
        let v = call(ctx.http.get(url).bearer_auth(token).query(&ask)).await?;
        for f in v["files"].as_array().into_iter().flatten() {
            let size = num(&f["size"]).unwrap_or(0);
            let k = kinds
                .entry(kind_of(&value_str(&f["mimeType"])))
                .or_default();
            k.0 += 1;
            k.1 += size;
            files += 1;
            total += size;
            let sum = value_str(&f["md5Checksum"]);
            if !sum.is_empty() {
                same.entry(format!("{sum}:{size}")).or_default().push(
                    json!({ "id": f["id"], "name": f["name"], "link": f["webViewLink"], "size": size }),
                );
            }
        }
        page = value_str(&v["nextPageToken"]);
        if page.is_empty() {
            break;
        }
        truncated = n + 1 == SCAN_PAGES;
    }
    let mut groups: Vec<Value> = same
        .into_values()
        .filter(|g| g.len() > 1)
        .map(|g| {
            let size = num(&g[0]["size"]).unwrap_or(0);
            let extra = size * i64::try_from(g.len() - 1).unwrap_or(0);
            json!({ "size": size, "wasted": extra, "files": g })
        })
        .collect();
    groups.sort_by_key(|g| -num(&g["wasted"]).unwrap_or(0));
    let wasted: i64 = groups.iter().filter_map(|g| num(&g["wasted"])).sum();
    groups.truncate(50);
    let by_kind: Vec<Value> = kinds
        .into_iter()
        .map(|(kind, (count, bytes))| json!({ "kind": kind, "count": count, "bytes": bytes }))
        .collect();
    Ok(json!({
        "files": files, "totalBytes": total, "truncated": truncated, "byKind": by_kind,
        "duplicates": { "groups": groups, "wastedBytes": wasted },
    }))
}

/// A domain like example.com: labels of letters, digits and hyphens, a top level of letters.
fn domain_ok(d: &str) -> bool {
    let labels: Vec<&str> = d.split('.').collect();
    d.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        && labels
            .last()
            .is_some_and(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic()))
}
