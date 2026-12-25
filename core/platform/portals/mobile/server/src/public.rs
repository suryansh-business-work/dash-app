//! What phones and the machine use, without a DashApp sign-in: an app says hello when it starts, a phone fetches a file by
//! a link, and the machine reads what to make and brings it back with the key of that work.

use crate::builds::{self, Word, store_id};
use crate::kit::{Get, find, locked, missing, must, now_ms, patch, refused, stamp, vals};
use crate::{links, machine, releases, version};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::customer::{fingerprint, open};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::{blobs, files};
use serde::Deserialize;
use serde_json::{Value, json};

const HELLO: (&str, Limit) = ("mobile.hello", Limit::per_minute(60, 12_000));
const FILE: Limit = Limit::per_minute(20, 600);
const MACHINE: (&str, Limit) = ("mobile.machine", Limit::per_minute(120, 1200));
/// The key of the machine's work.
const KEY: &str = "x-build-key";

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type Work = Path<(String, String, String)>;

pub fn router() -> Router<AppState> {
    let work = |path: &str| format!("/public/mobile/{{org}}/work/{{what}}/{{id}}{path}");
    Router::new()
        .route("/public/mobile/{org}/apps/{code}/hello", post(hello))
        .route("/public/mobile/files/{token}", get(file))
        .route(&work(""), get(asked).post(said))
        .route(&work("/icon"), get(icon))
        .route(&work("/file"), get(build_file))
}

pub fn uploads() -> Router<AppState> {
    Router::new().route(
        "/public/mobile/{org}/work/builds/{id}/files/{kind}",
        put(keep),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Hello {
    /// A random text the app made for itself.
    device: String,
    platform: String,
    version: String,
    #[serde(default)]
    language: String,
}

/// Whether a phone with `have` should update: `none`, `offer` or `must`.
pub fn update(app: &impl Get, have: &str) -> &'static str {
    let below = |key: &str| version(app.s(key)).is_some_and(|v| Some(v) > version(have));
    match (below("minVersion"), below("latest")) {
        (true, _) => "must",
        (_, true) => "offer",
        _ => "none",
    }
}

/// The app in use whose builds carry `code`.
pub async fn app_of(records: &Records, org: &str, code: &str) -> ApiResult<RecordView> {
    let wanted = json!({ "code": code, "active": { "$ne": false } });
    let app = find(records, org, "apps", wanted).await?.into_iter().next();
    app.filter(|a| !a.s("code").is_empty())
        .ok_or_else(|| missing("This app"))
}

async fn hello(
    State(st): St,
    h: HeaderMap,
    Path((org, code)): Path<(String, String)>,
    Json(p): Json<Hello>,
) -> Answer {
    open(&st, &h, &org, HELLO).await?;
    let records = &st.records;
    let app = app_of(records, &org, &code).await?;
    let platform = if p.platform == "ios" {
        "ios"
    } else {
        "android"
    };
    if (16..=100).contains(&p.device.len()) && version(&p.version).is_some() {
        seen(records, &org, &app, platform, &p).await?;
    }
    let store = app.s(if platform == "ios" {
        "appStoreUrl"
    } else {
        "playUrl"
    });
    Ok(Json(json!({
        "name": app.s("name"), "kind": app.s("kind"), "color": app.s("color"), "update": update(&app, &p.version), "note": app.s("updateNote"), "storeUrl": store,
        "privacyUrl": app.s("privacyUrl"), "supportEmail": app.s("supportEmail"),
    })))
}

/// Remembers the version of a phone, by a fingerprint that leads nowhere.
async fn seen(
    records: &Records,
    org: &str,
    app: &RecordView,
    platform: &str,
    p: &Hello,
) -> ApiResult<()> {
    let device = fingerprint(&format!("{org}/{}/{}", app.id, p.device))[..24].to_owned();
    let language: String = p
        .language
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(10)
        .collect();
    let who = Actor::person("phone@mobile");
    locked(records, org, &format!("device:{device}"), async {
        let v = vals(json!({ "device": device, "app": app.id, "platform": platform, "versionName": p.version, "language": language, "seenAt": stamp(now_ms()) }));
        match find(records, org, "devices", json!({ "device": device })).await?.first() {
            Some(d) => {
                // Opened again within the hour with nothing new: not worth a write.
                let lately = crate::kit::ms(d.s("seenAt")).unwrap_or(0) > now_ms() - 3_600_000;
                if !lately || d.s("versionName") != p.version {
                    patch(records, org, "devices", &d.id, &v, &who).await?;
                }
            }
            None => {
                records.create(org, "devices", &v, None, &who).await?;
            }
        }
        Ok(())
    })
    .await
}

async fn file(State(st): St, h: HeaderMap, Path(token): Path<String>) -> ApiResult<Response> {
    st.limiter
        .check("mobile.file", client_ip(&h).as_deref(), "all", FILE)?;
    let found = blobs::shared(&st.records.db, &token).await?;
    let (b, bytes) = found.ok_or_else(|| missing("This file"))?;
    Ok(blobs::respond(&b, bytes, &h))
}

/// The record the machine works on, for the one who has its key.
async fn work(
    st: &AppState,
    h: &HeaderMap,
    org: &str,
    what: &str,
    id: &str,
) -> ApiResult<RecordView> {
    open(st, h, org, MACHINE).await?;
    let key = h.get(KEY).and_then(|k| k.to_str().ok()).unwrap_or_default();
    if !machine::knows(&st.records, org, &format!("{what}/{id}"), key).await? {
        return Err(refused("This key does not fit, or the work is over."));
    }
    let module = if what == "releases" {
        "releases"
    } else {
        "builds"
    };
    must(&st.records, org, module, id).await
}

/// What the machine is to do.
async fn asked(State(st): St, h: HeaderMap, Path((org, what, id)): Work) -> Answer {
    let r = work(&st, &h, &org, &what, &id).await?;
    let (app, store_id) = if what == "releases" {
        releases::sent_as(&st.records, &org, &r).await?
    } else {
        let app = must(&st.records, &org, "apps", r.s("app")).await?;
        let id = store_id(&app, r.s("platform")).to_owned();
        (app, id)
    };
    let build = if what == "releases" {
        must(&st.records, &org, "builds", r.s("build")).await?
    } else {
        r.clone()
    };
    Ok(Json(json!({
        "platform": r.s("platform"), "id": store_id, "version": build.s("versionName"), "number": build.f("number"),
        "app": {
            "org": org, "code": app.s("code"), "name": app.s("name"), "kind": app.s("kind"), "color": app.s("color"),
            "scheme": links::scheme(&org, &app), "linkHost": app.s("linkHost"),
        },
        "track": r.s("track"), "percent": r.f("percent"), "note": r.s("note"),
    })))
}

async fn icon(State(st): St, h: HeaderMap, Path((org, what, id)): Work) -> ApiResult<Response> {
    let r = work(&st, &h, &org, &what, &id).await?;
    let app = must(&st.records, &org, "apps", r.s("app")).await?;
    let id = app
        .values
        .get("icon")
        .and_then(|i| i["id"].as_str())
        .unwrap_or_default();
    let (meta, bytes) = files::bytes(&st.records.db, &org, id)
        .await?
        .ok_or_else(|| missing("The icon"))?;
    Ok(files::made(&meta.name, &meta.mime, bytes))
}

/// The file of a release, for the store.
async fn build_file(
    State(st): St,
    h: HeaderMap,
    Path((org, what, id)): Work,
) -> ApiResult<Response> {
    let r = work(&st, &h, &org, &what, &id).await?;
    let build = must(&st.records, &org, "builds", r.s("build")).await?;
    let kind = if r.s("platform") == "ios" {
        "ipa"
    } else {
        "aab"
    };
    let found = blobs::read(&st.records.db, &org, build.s(kind)).await?;
    let (b, bytes) = found.ok_or_else(|| missing("The file"))?;
    Ok(files::made(&b.name, &b.mime, bytes))
}

async fn said(
    State(st): St,
    h: HeaderMap,
    Path((org, what, id)): Work,
    Json(w): Json<Word>,
) -> Answer {
    work(&st, &h, &org, &what, &id).await?;
    if what == "releases" {
        releases::said(&st.records, &org, &id, &w).await?;
    } else {
        builds::said(&st.records, &org, &id, &w).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

async fn keep(State(st): St, h: HeaderMap, Path((org, id, kind)): Work, bytes: Bytes) -> Answer {
    work(&st, &h, &org, "builds", &id).await?;
    builds::keep(&st.records, &org, &id, &kind, &bytes).await?;
    Ok(Json(json!({ "ok": true })))
}
