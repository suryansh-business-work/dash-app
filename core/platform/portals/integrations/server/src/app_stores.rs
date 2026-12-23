//! The organization's apps in the stores, for Tech (`appstore.*` through App Store Connect, `googleplay.*` through
//! the Play Developer API): what a store says about an app (`*.readiness`), where it is sold, its listing per
//! language, the listing files kept in the code host (`*.assets-sync`, fastlane's folders) and a version sent to App
//! Review with a log of every step. The keys stay here; Tech hears only what the store says.

use crate::http::{Ctx, json_or_error};
use crate::oauth::value_str;
use crate::store::{self, Conn};
use crate::stores::{app_store_token, unix_now};
use crate::{Integrations, ops, play_store};
use futures::future::join_all;
use portal_engine::records::Records;
use reqwest::Method;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const ASC: &str = "https://api.appstoreconnect.apple.com";
/// Versions Apple still lets the team change.
const EDITABLE: [&str; 5] = [
    "PREPARE_FOR_SUBMISSION",
    "DEVELOPER_REJECTED",
    "REJECTED",
    "METADATA_REJECTED",
    "INVALID_BINARY",
];
/// The most languages, screenshots of one set, and bytes of one picture handled at once.
pub const LOCALES: usize = 12;
pub const SCREENS: usize = 10;
const PICTURE_BYTES: usize = 8 * 1024 * 1024;
const SCREEN_TYPE: &str = "APP_IPHONE_67";

/// A picture to put into a store: its name (`<hash>.png`, so the same picture is recognised) and its bytes.
#[derive(Debug, Clone)]
pub struct Picture {
    pub name: String,
    pub bytes: Vec<u8>,
}

impl Picture {
    pub fn new(bytes: Vec<u8>, jpeg: bool) -> Self {
        let hash = hex::encode(Sha256::digest(&bytes));
        let ext = if jpeg { "jpg" } else { "png" };
        Self {
            name: format!("{}.{ext}", &hash[..16]),
            bytes,
        }
    }

    pub fn sha256(&self) -> String {
        hex::encode(Sha256::digest(&self.bytes))
    }
}

/// One language of a listing as it is to be written. Empty texts are left as the store has them.
#[derive(Debug, Clone, Default)]
pub struct Listing {
    pub locale: String,
    pub texts: Map<String, Value>,
    pub screens: Option<Vec<Picture>>,
    pub icon: Option<Picture>,
    pub graphic: Option<Picture>,
}

pub fn text(v: &Value, key: &str) -> String {
    value_str(&v[key]).trim().to_owned()
}

/// A language tag like en-US, fr or zh-Hans.
pub fn locale_ok(s: &str) -> bool {
    let mut parts = s.split('-');
    let first = parts.next().unwrap_or_default();
    (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_lowercase())
        && parts.all(|p| (2..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
        && s.split('-').count() <= 3
}

/// Work for Tech on an app in a store.
pub async fn work(
    ext: &Integrations,
    records: &Records,
    conn: &mut Conn,
    by: &str,
    kind: &str,
    args: &Value,
) -> Result<Value, String> {
    let ctx = &ext.ctx;
    if let Some(what) = kind.strip_prefix("googleplay.") {
        if conn.provider.id != "google-play" {
            return Err("Google Play work needs a google-play connection.".into());
        }
        let listings = match what {
            "listing-save" => Some(listings_of(ctx, args).await?),
            "assets-sync" => {
                Some(play_store::from_repo(ctx, &code(ext, records, conn, by).await?, args).await?)
            }
            _ => None,
        };
        return play_store::work(ctx, conn, what, args, listings).await;
    }
    if conn.provider.id != "app-store-connect" {
        return Err("App Store work needs an app-store-connect connection.".into());
    }
    let apple = Apple {
        ctx,
        token: app_store_token(conn, unix_now())?,
    };
    let bundle = text(args, "bundleId");
    if bundle.is_empty() || bundle.len() > 155 {
        return Err("Name the app by its bundle ID, like com.example.app.".into());
    }
    match kind {
        "appstore.readiness" => apple.readiness(&bundle).await,
        "appstore.availability-set" => apple.set_availability(&bundle, args).await,
        "appstore.listing-save" => {
            let all = listings_of(ctx, args).await?;
            apple.save_listing(&bundle, &all).await
        }
        "appstore.assets-sync" => {
            let gh = code(ext, records, conn, by).await?;
            let all = apple_from_repo(ctx, &gh, args).await?;
            let mut said = apple.save_listing(&bundle, &all).await?;
            said["languages"] = json!(all.len());
            Ok(said)
        }
        "appstore.review-submit" => Ok(apple.submit(&bundle, args).await),
        _ => Err("Integrations does not know this kind of work.".into()),
    }
}

/// The code host connection of the organization, for the files of a listing.
async fn code(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    by: &str,
) -> Result<Conn, String> {
    let found = ops::connect(records, &conn.org, "tech", by, "", "github.repos").await?;
    let gh = store::open(&ext.vault, &found)?;
    if gh.provider.id != "github" {
        return Err("Reading the listing files needs a GitHub connection.".into());
    }
    Ok(gh)
}

// ---- Pictures from addresses ----

/// A PNG or JPEG of at most 8 MB at a public https address.
pub async fn fetch_picture(ctx: &Ctx, url: &str) -> Result<Picture, String> {
    if !url.starts_with("https://") || url.contains(char::is_whitespace) {
        return Err(format!("{url} is not an https address."));
    }
    let res = ctx
        .http
        .get(ctx.url(url))
        .send()
        .await
        .map_err(|e| format!("{url}: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("{url} answered {}.", res.status().as_u16()));
    }
    let kind = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let jpeg = kind.starts_with("image/jpeg");
    if !jpeg && !kind.starts_with("image/png") {
        return Err(format!("{url} is not a PNG or JPEG picture."));
    }
    let bytes = res.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() > PICTURE_BYTES {
        return Err(format!("{url} is larger than 8 MB."));
    }
    Ok(Picture::new(bytes.to_vec(), jpeg))
}

async fn pictures(ctx: &Ctx, urls: &Value) -> Result<Option<Vec<Picture>>, String> {
    let Some(list) = urls.as_array() else {
        return Ok(None);
    };
    if list.len() > SCREENS {
        return Err(format!("Give at most {SCREENS} screenshots."));
    }
    let got = join_all(
        list.iter()
            .map(|u| async move { fetch_picture(ctx, &value_str(u)).await }),
    )
    .await;
    Ok(Some(got.into_iter().collect::<Result<Vec<_>, _>>()?))
}

async fn one_picture(ctx: &Ctx, url: &Value) -> Result<Option<Picture>, String> {
    let url = value_str(url);
    if url.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(fetch_picture(ctx, url.trim()).await?))
}

/// The languages of a listing as Tech sends them, with their pictures fetched.
pub async fn listings_of(ctx: &Ctx, args: &Value) -> Result<Vec<Listing>, String> {
    let all = args["locales"].as_array().cloned().unwrap_or_default();
    if all.is_empty() || all.len() > LOCALES {
        return Err(format!("Give from 1 to {LOCALES} languages."));
    }
    let mut out = Vec::new();
    for l in &all {
        let locale = text(l, "locale");
        if !locale_ok(&locale) {
            return Err(format!("{locale} is not a language like en-US."));
        }
        let mut texts = Map::new();
        for (k, v) in l.as_object().into_iter().flatten() {
            if v.is_string() && k != "locale" && k != "icon" && k != "featureGraphic" {
                texts.insert(k.clone(), json!(value_str(v).trim()));
            }
        }
        out.push(Listing {
            locale,
            texts,
            screens: pictures(ctx, &l["screenshots"]).await?,
            icon: one_picture(ctx, &l["icon"]).await?,
            graphic: one_picture(ctx, &l["featureGraphic"]).await?,
        });
    }
    Ok(out)
}

// ---- Files in the code host ----

/// A path inside a repository: plain names, no `..`.
pub fn path_ok(p: &str) -> bool {
    p.len() <= 200
        && !p.starts_with('/')
        && p.split('/').all(|part| {
            !part.is_empty()
                && part != ".."
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
}

/// Where the listing files are: the repository, the folder and the branch.
pub struct Repo {
    owner: String,
    repo: String,
    reference: String,
    pub path: String,
}

impl Repo {
    pub fn of(gh: &Conn, args: &Value) -> Result<Self, String> {
        let full = text(args, "repo");
        let (owner, repo) = match full.split_once('/') {
            Some((o, r)) => (o.to_owned(), r.to_owned()),
            None => (gh.cfg("owner"), full),
        };
        let path = {
            let p = text(args, "path").trim_matches('/').to_owned();
            if p.is_empty() {
                "fastlane".to_owned()
            } else {
                p
            }
        };
        let reference = {
            let r = text(args, "ref");
            if r.is_empty() { "main".to_owned() } else { r }
        };
        let name = |s: &str| !s.is_empty() && s.len() <= 100 && path_ok(s) && !s.contains('/');
        if !name(&owner) || !name(&repo) {
            return Err("Name the repository like owner/repository.".into());
        }
        if !path_ok(&path) || !path_ok(&reference) {
            return Err("The folder or the branch is not a valid name.".into());
        }
        Ok(Self {
            owner,
            repo,
            reference,
            path,
        })
    }

    async fn get(
        &self,
        ctx: &Ctx,
        gh: &Conn,
        path: &str,
        raw: bool,
    ) -> Result<reqwest::Response, String> {
        let url = format!(
            "https://api.github.com/repos/{}/{}/contents/{path}?ref={}",
            self.owner, self.repo, self.reference
        );
        let accept = if raw {
            "application/vnd.github.raw+json"
        } else {
            "application/vnd.github+json"
        };
        ctx.http
            .get(ctx.url(&url))
            .bearer_auth(gh.secret("token"))
            .header("accept", accept)
            .header("x-github-api-version", "2026-03-10")
            .send()
            .await
            .map_err(|e| e.to_string())
    }

    /// The entries of a folder (`name`, `type`); an empty list when it is not there.
    pub async fn list(
        &self,
        ctx: &Ctx,
        gh: &Conn,
        dir: &str,
    ) -> Result<Vec<(String, String)>, String> {
        let res = self.get(ctx, gh, dir, false).await?;
        if res.status().as_u16() == 404 {
            return Ok(Vec::new());
        }
        let v = json_or_error(res)
            .await
            .map_err(|e| format!("GitHub: {e}"))?;
        let mut out: Vec<(String, String)> = v
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| (value_str(&e["name"]), value_str(&e["type"])))
            .collect();
        out.sort();
        Ok(out)
    }

    /// One file's bytes.
    pub async fn bytes(&self, ctx: &Ctx, gh: &Conn, path: &str) -> Result<Vec<u8>, String> {
        let res = self.get(ctx, gh, path, true).await?;
        if !res.status().is_success() {
            return Err(format!("GitHub: {} for {path}", res.status().as_u16()));
        }
        let bytes = res.bytes().await.map_err(|e| e.to_string())?;
        if bytes.len() > PICTURE_BYTES {
            return Err(format!("{path} is larger than 8 MB."));
        }
        Ok(bytes.to_vec())
    }

    /// The texts of a folder: `file.txt` becomes `key` for each pair that is there.
    /// The language folders of `meta` with their texts, at most [`LOCALES`]: `(locale, folder, texts)`.
    pub async fn locales(
        &self,
        ctx: &Ctx,
        gh: &Conn,
        meta: &str,
        keys: &[(&str, &str)],
    ) -> Result<Vec<(String, String, Map<String, Value>)>, String> {
        let mut out = Vec::new();
        for (locale, kind) in self.list(ctx, gh, meta).await? {
            if kind != "dir" || !locale_ok(&locale) || out.len() >= LOCALES {
                continue;
            }
            let dir = format!("{meta}/{locale}");
            let files = self.list(ctx, gh, &dir).await?;
            let texts = self.texts(ctx, gh, &dir, &files, keys).await?;
            out.push((locale, dir, texts));
        }
        Ok(out)
    }

    pub async fn texts(
        &self,
        ctx: &Ctx,
        gh: &Conn,
        dir: &str,
        files: &[(String, String)],
        keys: &[(&str, &str)],
    ) -> Result<Map<String, Value>, String> {
        let mut out = Map::new();
        for (file, key) in keys {
            if files.iter().any(|(n, t)| n == file && t == "file") {
                let b = self.bytes(ctx, gh, &format!("{dir}/{file}")).await?;
                out.insert((*key).into(), json!(String::from_utf8_lossy(&b).trim()));
            }
        }
        Ok(out)
    }

    /// The pictures of a folder, in name order, at most [`SCREENS`].
    pub async fn pictures(
        &self,
        ctx: &Ctx,
        gh: &Conn,
        dir: &str,
    ) -> Result<Option<Vec<Picture>>, String> {
        let files = self.list(ctx, gh, dir).await?;
        let mut out = Vec::new();
        for (name, kind) in files {
            let lower = name.to_lowercase();
            let jpeg = lower.ends_with(".jpg") || lower.ends_with(".jpeg");
            if kind != "file" || !(jpeg || lower.ends_with(".png")) || out.len() >= SCREENS {
                continue;
            }
            out.push(Picture::new(
                self.bytes(ctx, gh, &format!("{dir}/{name}")).await?,
                jpeg,
            ));
        }
        Ok(Some(out).filter(|o| !o.is_empty()))
    }
}

/// fastlane deliver's folders: `metadata/<locale>/*.txt` and `screenshots/<locale>/*.png`.
async fn apple_from_repo(ctx: &Ctx, gh: &Conn, args: &Value) -> Result<Vec<Listing>, String> {
    let repo = Repo::of(gh, args)?;
    let meta = format!("{}/metadata", repo.path);
    let keys = [
        ("name.txt", "name"),
        ("subtitle.txt", "subtitle"),
        ("description.txt", "description"),
        ("keywords.txt", "keywords"),
        ("promotional_text.txt", "promotionalText"),
        ("release_notes.txt", "whatsNew"),
        ("marketing_url.txt", "marketingUrl"),
        ("support_url.txt", "supportUrl"),
        ("privacy_url.txt", "privacyPolicyUrl"),
    ];
    let mut out = Vec::new();
    for (locale, _, texts) in repo.locales(ctx, gh, &meta, &keys).await? {
        let shots = format!("{}/screenshots/{locale}", repo.path);
        out.push(Listing {
            screens: repo.pictures(ctx, gh, &shots).await?,
            locale,
            texts,
            ..Listing::default()
        });
    }
    if out.is_empty() {
        return Err(format!(
            "No language folder was found in {}/metadata of {}/{} ({}).",
            repo.path, repo.owner, repo.repo, repo.reference
        ));
    }
    Ok(out)
}

// ---- App Store Connect ----

struct Apple<'a> {
    ctx: &'a Ctx,
    token: String,
}

fn rows(v: &Value) -> Vec<Value> {
    v["data"].as_array().cloned().unwrap_or_default()
}

fn attr(v: &Value, key: &str) -> String {
    value_str(&v["attributes"][key])
}

fn step(key: &str, status: &str, detail: &str) -> Value {
    json!({ "key": key, "status": status, "detail": detail })
}

impl Apple<'_> {
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value, String> {
        self.ctx
            .bearer_json(
                method,
                &format!("{ASC}{path}"),
                &self.token,
                body,
                "App Store Connect",
            )
            .await
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        self.call(Method::GET, path, None).await
    }

    /// A read that Apple answers with 404 when there is nothing yet.
    async fn maybe(&self, path: &str) -> Result<Option<Value>, String> {
        match self.get(path).await {
            Ok(v) if !v["data"].is_null() => Ok(Some(v)),
            Ok(_) => Ok(None),
            Err(e) if e.starts_with("App Store Connect: 404") => Ok(None),
            Err(e) => Err(e),
        }
    }

    async fn post(&self, path: &str, data: Value) -> Result<Value, String> {
        self.call(Method::POST, path, Some(json!({ "data": data })))
            .await
    }

    async fn patch(&self, path: &str, data: Value) -> Result<Value, String> {
        self.call(Method::PATCH, path, Some(json!({ "data": data })))
            .await
    }

    async fn app(&self, bundle: &str) -> Result<Option<(String, String)>, String> {
        let q = format!("/v1/apps?filter[bundleId]={bundle}&limit=1");
        let found = rows(&self.get(&q).await?);
        Ok(found
            .first()
            .map(|a| (value_str(&a["id"]), attr(a, "name"))))
    }

    async fn versions(&self, app: &str) -> Result<Vec<Value>, String> {
        let q = format!("/v1/apps/{app}/appStoreVersions?filter[platform]=IOS&limit=10");
        Ok(rows(&self.get(&q).await?)
            .iter()
            .map(|v| {
                json!({ "id": v["id"], "version": attr(v, "versionString"), "state": attr(v, "appStoreState"),
                    "createdAt": attr(v, "createdDate") })
            })
            .collect())
    }

    async fn info(&self, app: &str) -> Result<Option<String>, String> {
        let infos = rows(
            &self
                .get(&format!("/v1/apps/{app}/appInfos?limit=5"))
                .await?,
        );
        Ok(infos.first().map(|i| value_str(&i["id"])))
    }

    /// The availability record and every territory with whether the app is sold there.
    async fn territories(
        &self,
        app: &str,
    ) -> Result<(String, Vec<(String, String, bool)>), String> {
        let Some(rec) = self
            .maybe(&format!("/v1/apps/{app}/appAvailabilityV2"))
            .await?
        else {
            return Ok((String::new(), Vec::new()));
        };
        let id = value_str(&rec["data"]["id"]);
        let q = format!(
            "/v2/appAvailabilities/{id}/territoryAvailabilities?include=territory&limit=200"
        );
        let all = rows(&self.get(&q).await?)
            .iter()
            .map(|t| {
                (
                    value_str(&t["id"]),
                    value_str(&t["relationships"]["territory"]["data"]["id"]),
                    t["attributes"]["available"] == json!(true),
                )
            })
            .collect();
        Ok((id, all))
    }

    async fn readiness(&self, bundle: &str) -> Result<Value, String> {
        let Some((app, name)) = self.app(bundle).await? else {
            return Ok(json!({ "store": "app-store", "found": false }));
        };
        let versions = self.versions(&app).await?;
        let state = |v: &Value| value_str(&v["state"]);
        let open = versions
            .iter()
            .find(|v| EDITABLE.contains(&state(v).as_str()))
            .cloned();
        let live = versions
            .iter()
            .find(|v| state(v) == "READY_FOR_SALE")
            .map(|v| value_str(&v["version"]))
            .unwrap_or_default();
        let mut locales: Map<String, Value> = Map::new();
        let (mut build, mut contact) = ("no-version", Value::Null);
        if let Some(open) = &open {
            let vid = value_str(&open["id"]);
            let attached = self
                .maybe(&format!("/v1/appStoreVersions/{vid}/build"))
                .await?;
            build = if attached.is_some() {
                "attached"
            } else {
                "none"
            };
            let detail = self
                .maybe(&format!("/v1/appStoreVersions/{vid}/appStoreReviewDetail"))
                .await?;
            let d = detail.map(|d| d["data"].clone()).unwrap_or_default();
            let has = |k: &str| !attr(&d, k).trim().is_empty();
            contact = json!({ "name": has("contactFirstName") && has("contactLastName"), "email": has("contactEmail"),
                "phone": has("contactPhone"), "demoRequired": d["attributes"]["demoAccountRequired"] == json!(true),
                "demo": has("demoAccountName") && has("demoAccountPassword") });
            let q =
                format!("/v1/appStoreVersions/{vid}/appStoreVersionLocalizations?limit={LOCALES}");
            for l in rows(&self.get(&q).await?) {
                let lid = value_str(&l["id"]);
                let sets = self
                    .get(&format!("/v1/appStoreVersionLocalizations/{lid}/appScreenshotSets?include=appScreenshots"))
                    .await?;
                let shots = sets["included"].as_array().map_or(0, Vec::len);
                locales.insert(
                    attr(&l, "locale"),
                    json!({ "locale": attr(&l, "locale"), "description": attr(&l, "description"), "keywords": attr(&l, "keywords"),
                        "promotionalText": attr(&l, "promotionalText"), "whatsNew": attr(&l, "whatsNew"), "screenshots": shots }),
                );
            }
        }
        let (mut age, mut privacy) = ("unknown", false);
        if let Some(info) = self.info(&app).await? {
            let q = format!("/v1/appInfos/{info}/appInfoLocalizations?limit={LOCALES}");
            for l in rows(&self.get(&q).await?) {
                privacy |= !attr(&l, "privacyPolicyUrl").is_empty();
                let entry = locales
                    .entry(attr(&l, "locale"))
                    .or_insert_with(|| json!({ "locale": attr(&l, "locale"), "screenshots": 0 }));
                entry["name"] = json!(attr(&l, "name"));
                entry["subtitle"] = json!(attr(&l, "subtitle"));
            }
            if let Some(d) = self
                .maybe(&format!("/v1/appInfos/{info}/ageRatingDeclaration"))
                .await?
            {
                let answers = d["data"]["attributes"]
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                if !answers.is_empty() {
                    age = if answers.values().any(|a| !a.is_null()) {
                        "set"
                    } else {
                        "unset"
                    };
                }
            }
        }
        let (_, territories) = self.territories(&app).await?;
        Ok(json!({
            "store": "app-store", "found": true, "appId": app, "name": name, "versions": versions, "open": open,
            "live": live, "build": build, "contact": contact, "ageRating": age, "privacyUrl": privacy,
            "locales": locales.into_values().collect::<Vec<_>>(),
            "territories": territories.iter().map(|(_, t, on)| json!({ "id": t, "available": on })).collect::<Vec<_>>(),
        }))
    }

    async fn found(&self, bundle: &str) -> Result<String, String> {
        Ok(self
            .app(bundle)
            .await?
            .ok_or_else(|| format!("App Store Connect has no app with the bundle ID {bundle}."))?
            .0)
    }

    /// Sold everywhere (`all`), or only in the `territories` named (Apple's ids, like USA or IND).
    async fn set_availability(&self, bundle: &str, args: &Value) -> Result<Value, String> {
        let all = args["all"] == json!(true);
        let wanted: Vec<String> = args["territories"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| value_str(t).to_uppercase())
            .collect();
        if !all && wanted.is_empty() {
            return Err("Name at least one country, or choose every country.".into());
        }
        let app = self.found(bundle).await?;
        let (id, current) = self.territories(&app).await?;
        let want = |t: &str| all || wanted.iter().any(|w| w == t);
        if id.is_empty() {
            let list: Vec<String> = if all {
                rows(&self.get("/v1/territories?limit=200").await?)
                    .iter()
                    .map(|t| value_str(&t["id"]))
                    .collect()
            } else {
                wanted.clone()
            };
            let local = |t: &str| format!("${{{}}}", t.to_lowercase());
            let body = json!({
                "data": { "type": "appAvailabilities", "attributes": { "availableInNewTerritories": all },
                    "relationships": { "app": { "data": { "type": "apps", "id": app } },
                        "territoryAvailabilities": { "data": list.iter().map(|t| json!({ "type": "territoryAvailabilities", "id": local(t) })).collect::<Vec<_>>() } } },
                "included": list.iter().map(|t| json!({ "type": "territoryAvailabilities", "id": local(t), "attributes": { "available": true },
                    "relationships": { "territory": { "data": { "type": "territories", "id": t } } } })).collect::<Vec<_>>(),
            });
            self.call(Method::POST, "/v2/appAvailabilities", Some(body))
                .await?;
            return Ok(json!({ "changed": list.len(), "already": false }));
        }
        let differ: Vec<&(String, String, bool)> =
            current.iter().filter(|(_, t, on)| *on != want(t)).collect();
        for chunk in differ.chunks(10) {
            let done = join_all(chunk.iter().map(|(rid, t, _)| async move {
                let path = format!("/v1/territoryAvailabilities/{rid}");
                let body = json!({ "type": "territoryAvailabilities", "id": rid, "attributes": { "available": want(t) } });
                self.patch(&path, body).await
            }))
            .await;
            done.into_iter().collect::<Result<Vec<_>, _>>()?;
        }
        Ok(json!({ "changed": differ.len(), "already": differ.is_empty() }))
    }

    async fn save_listing(&self, bundle: &str, all: &[Listing]) -> Result<Value, String> {
        let app = self.found(bundle).await?;
        let versions = self.versions(&app).await?;
        let open = versions
            .iter()
            .find(|v| EDITABLE.contains(&value_str(&v["state"]).as_str()))
            .ok_or("No version of this app can be changed now: add the next version in App Store Connect first.")?;
        let vid = value_str(&open["id"]);
        let q = format!("/v1/appStoreVersions/{vid}/appStoreVersionLocalizations?limit={LOCALES}");
        let have = rows(&self.get(&q).await?);
        let info = self
            .info(&app)
            .await?
            .ok_or("App Store Connect has no app information to write the name to.")?;
        let q = format!("/v1/appInfos/{info}/appInfoLocalizations?limit={LOCALES}");
        let have_info = rows(&self.get(&q).await?);
        let pick = |l: &Listing, keys: &[&str]| -> Map<String, Value> {
            keys.iter()
                .filter_map(|k| {
                    l.texts
                        .get(*k)
                        .filter(|v| !value_str(v).is_empty())
                        .map(|v| ((*k).to_owned(), v.clone()))
                })
                .collect()
        };
        let mut said = Vec::new();
        for l in all {
            let texts = pick(
                l,
                &[
                    "description",
                    "keywords",
                    "promotionalText",
                    "whatsNew",
                    "marketingUrl",
                    "supportUrl",
                ],
            );
            let lid = match have.iter().find(|h| attr(h, "locale") == l.locale) {
                Some(h) => {
                    let id = value_str(&h["id"]);
                    if !texts.is_empty() {
                        self.patch(
                            &format!("/v1/appStoreVersionLocalizations/{id}"),
                            json!({ "type": "appStoreVersionLocalizations", "id": id, "attributes": texts }),
                        )
                        .await?;
                    }
                    id
                }
                None => {
                    let mut a = texts.clone();
                    a.insert("locale".into(), json!(l.locale));
                    let made = self
                        .post(
                            "/v1/appStoreVersionLocalizations",
                            json!({ "type": "appStoreVersionLocalizations", "attributes": a,
                                "relationships": { "appStoreVersion": { "data": { "type": "appStoreVersions", "id": vid } } } }),
                        )
                        .await?;
                    value_str(&made["data"]["id"])
                }
            };
            let names = pick(l, &["name", "subtitle", "privacyPolicyUrl"]);
            if !names.is_empty() {
                match have_info.iter().find(|h| attr(h, "locale") == l.locale) {
                    Some(h) => {
                        let id = value_str(&h["id"]);
                        self.patch(
                            &format!("/v1/appInfoLocalizations/{id}"),
                            json!({ "type": "appInfoLocalizations", "id": id, "attributes": names }),
                        )
                        .await?;
                    }
                    None => {
                        let mut a = names.clone();
                        a.insert("locale".into(), json!(l.locale));
                        self.post(
                            "/v1/appInfoLocalizations",
                            json!({ "type": "appInfoLocalizations", "attributes": a,
                                "relationships": { "appInfo": { "data": { "type": "appInfos", "id": info } } } }),
                        )
                        .await?;
                    }
                }
            }
            let shots = match &l.screens {
                Some(files) => self.screens(&lid, files).await?,
                None => "kept",
            };
            said.push(json!({ "locale": l.locale, "texts": texts.len() + names.len(), "screenshots": shots }));
        }
        Ok(json!({ "version": open["version"], "locales": said }))
    }

    /// The screenshots of one language: the same pictures (by name and size) are left alone; others replace them.
    async fn screens(&self, lid: &str, files: &[Picture]) -> Result<&'static str, String> {
        let q = format!(
            "/v1/appStoreVersionLocalizations/{lid}/appScreenshotSets?include=appScreenshots"
        );
        let sets = self.get(&q).await?;
        let set = rows(&sets)
            .into_iter()
            .find(|s| attr(s, "screenshotDisplayType") == SCREEN_TYPE);
        let set_id = match &set {
            Some(s) => value_str(&s["id"]),
            None => {
                let made = self
                    .post(
                        "/v1/appScreenshotSets",
                        json!({ "type": "appScreenshotSets", "attributes": { "screenshotDisplayType": SCREEN_TYPE },
                            "relationships": { "appStoreVersionLocalization": { "data": { "type": "appStoreVersionLocalizations", "id": lid } } } }),
                    )
                    .await?;
                value_str(&made["data"]["id"])
            }
        };
        let in_set: Vec<String> = set
            .as_ref()
            .map(|s| {
                s["relationships"]["appScreenshots"]["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|d| value_str(&d["id"]))
                    .collect()
            })
            .unwrap_or_default();
        let old: Vec<(String, String, u64)> = sets["included"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| in_set.contains(&value_str(&s["id"])))
            .map(|s| {
                (
                    value_str(&s["id"]),
                    attr(s, "fileName"),
                    s["attributes"]["fileSize"].as_u64().unwrap_or(0),
                )
            })
            .collect();
        let same = old.len() == files.len()
            && old
                .iter()
                .zip(files)
                .all(|((_, n, size), f)| *n == f.name && *size == f.bytes.len() as u64);
        if same {
            return Ok("same");
        }
        for (id, _, _) in &old {
            self.call(Method::DELETE, &format!("/v1/appScreenshots/{id}"), None)
                .await?;
        }
        for f in files {
            let made = self
                .post(
                    "/v1/appScreenshots",
                    json!({ "type": "appScreenshots", "attributes": { "fileName": f.name, "fileSize": f.bytes.len() },
                        "relationships": { "appScreenshotSet": { "data": { "type": "appScreenshotSets", "id": set_id } } } }),
                )
                .await?;
            let id = value_str(&made["data"]["id"]);
            for op in made["data"]["attributes"]["uploadOperations"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let from = op["offset"].as_u64().unwrap_or(0) as usize;
                let to = (from + op["length"].as_u64().unwrap_or(0) as usize).min(f.bytes.len());
                let method =
                    Method::from_bytes(value_str(&op["method"]).as_bytes()).unwrap_or(Method::PUT);
                let mut req = self
                    .ctx
                    .http
                    .request(method, self.ctx.url(&value_str(&op["url"])))
                    .body(f.bytes[from.min(to)..to].to_vec());
                for h in op["requestHeaders"].as_array().into_iter().flatten() {
                    req = req.header(value_str(&h["name"]), value_str(&h["value"]));
                }
                let res = req.send().await.map_err(|e| e.to_string())?;
                if !res.status().is_success() {
                    return Err(format!(
                        "Apple did not take {}: {}",
                        f.name,
                        res.status().as_u16()
                    ));
                }
            }
            self.patch(
                &format!("/v1/appScreenshots/{id}"),
                json!({ "type": "appScreenshots", "id": id, "attributes": { "uploaded": true } }),
            )
            .await?;
        }
        Ok("uploaded")
    }

    /// A version to App Review, step by step. A step that cannot go on yet (the build is still processing) waits; the
    /// log says where it stopped and what to do.
    async fn submit(&self, bundle: &str, args: &Value) -> Value {
        let mut steps = Vec::new();
        let status = match self.submit_steps(bundle, args, &mut steps).await {
            Ok(s) => s,
            Err((key, why)) => {
                steps.push(step(key, "failed", &why));
                "failed"
            }
        };
        json!({ "status": status, "steps": steps })
    }

    async fn submit_steps(
        &self,
        bundle: &str,
        args: &Value,
        steps: &mut Vec<Value>,
    ) -> Result<&'static str, (&'static str, String)> {
        let (version, build) = (text(args, "version"), text(args, "build"));
        let app = self.found(bundle).await.map_err(|e| ("app", e))?;
        steps.push(step("app", "done", bundle));
        let versions = self.versions(&app).await.map_err(|e| ("version", e))?;
        let vid = match versions
            .iter()
            .find(|v| value_str(&v["version"]) == version)
        {
            Some(v) if EDITABLE.contains(&value_str(&v["state"]).as_str()) => value_str(&v["id"]),
            Some(v) => {
                return Err((
                    "version",
                    format!(
                        "Version {version} is {} in App Store Connect and cannot be sent again.",
                        value_str(&v["state"])
                    ),
                ));
            }
            None => {
                let made = self
                    .post(
                        "/v1/appStoreVersions",
                        json!({ "type": "appStoreVersions", "attributes": { "platform": "IOS", "versionString": version },
                            "relationships": { "app": { "data": { "type": "apps", "id": app } } } }),
                    )
                    .await
                    .map_err(|e| ("version", e))?;
                value_str(&made["data"]["id"])
            }
        };
        steps.push(step("version", "done", &version));
        let q = format!(
            "/v1/builds?filter[app]={app}&filter[version]={build}&filter[preReleaseVersion.version]={version}&limit=1"
        );
        let found = rows(&self.get(&q).await.map_err(|e| ("build", e))?);
        let Some(b) = found.first() else {
            steps.push(step("build", "waiting", &format!("Apple has not received build {build} of {version} yet. Upload it, then try again.")));
            return Ok("waiting");
        };
        match attr(b, "processingState").as_str() {
            "VALID" => {}
            "PROCESSING" => {
                steps.push(step(
                    "build",
                    "waiting",
                    &format!(
                        "Apple is still processing build {build}. Try again in a few minutes."
                    ),
                ));
                return Ok("waiting");
            }
            other => {
                return Err((
                    "build",
                    format!("Apple marked build {build} as {other}: upload a new build."),
                ));
            }
        }
        let bid = value_str(&b["id"]);
        self.patch(
            &format!("/v1/appStoreVersions/{vid}/relationships/build"),
            json!({ "type": "builds", "id": bid }),
        )
        .await
        .map_err(|e| ("build", e))?;
        steps.push(step(
            "build",
            "done",
            &format!("Build {build} is attached."),
        ));
        self.contact(&vid, &args["contact"])
            .await
            .map_err(|e| ("contact", e))?;
        steps.push(step("contact", "done", "App Review knows whom to contact."));
        let q = format!(
            "/v1/reviewSubmissions?filter[app]={app}&filter[platform]=IOS&filter[state]=READY_FOR_REVIEW,UNRESOLVED_ISSUES&limit=1"
        );
        let open = rows(&self.get(&q).await.map_err(|e| ("submission", e))?);
        let sid = match open.first() {
            Some(s) => value_str(&s["id"]),
            None => {
                let made = self
                    .post(
                        "/v1/reviewSubmissions",
                        json!({ "type": "reviewSubmissions", "attributes": { "platform": "IOS" },
                            "relationships": { "app": { "data": { "type": "apps", "id": app } } } }),
                    )
                    .await
                    .map_err(|e| ("submission", e))?;
                value_str(&made["data"]["id"])
            }
        };
        steps.push(step("submission", "done", ""));
        let items = self
            .get(&format!(
                "/v1/reviewSubmissions/{sid}/items?include=appStoreVersion&limit=50"
            ))
            .await
            .map_err(|e| ("item", e))?;
        let present = rows(&items)
            .iter()
            .any(|i| value_str(&i["relationships"]["appStoreVersion"]["data"]["id"]) == vid);
        if !present {
            self.post(
                "/v1/reviewSubmissionItems",
                json!({ "type": "reviewSubmissionItems", "relationships": {
                    "reviewSubmission": { "data": { "type": "reviewSubmissions", "id": sid } },
                    "appStoreVersion": { "data": { "type": "appStoreVersions", "id": vid } } } }),
            )
            .await
            .map_err(|e| ("item", e))?;
        }
        steps.push(step("item", "done", ""));
        self.patch(
            &format!("/v1/reviewSubmissions/{sid}"),
            json!({ "type": "reviewSubmissions", "id": sid, "attributes": { "submitted": true } }),
        )
        .await
        .map_err(|e| ("submit", e))?;
        steps.push(step(
            "submit",
            "done",
            &format!("{version} ({build}) is waiting for App Review."),
        ));
        Ok("submitted")
    }

    /// The contact of App Review: kept when it is complete, written from `given` when that is.
    async fn contact(&self, vid: &str, given: &Value) -> Result<(), String> {
        let keys = [
            "contactFirstName",
            "contactLastName",
            "contactEmail",
            "contactPhone",
        ];
        let now = self
            .maybe(&format!("/v1/appStoreVersions/{vid}/appStoreReviewDetail"))
            .await?;
        let d = now.map(|d| d["data"].clone()).unwrap_or_default();
        if keys.iter().all(|k| !attr(&d, k).trim().is_empty()) {
            return Ok(());
        }
        if !keys.iter().all(|k| !text(given, k).is_empty()) {
            return Err("App Review has no complete contact: give a first and last name, an email and a phone number.".into());
        }
        let attributes: Map<String, Value> = keys
            .iter()
            .map(|k| ((*k).to_owned(), json!(text(given, k))))
            .collect();
        let id = value_str(&d["id"]);
        if id.is_empty() {
            self.post(
                "/v1/appStoreReviewDetails",
                json!({ "type": "appStoreReviewDetails", "attributes": attributes,
                    "relationships": { "appStoreVersion": { "data": { "type": "appStoreVersions", "id": vid } } } }),
            )
            .await?;
        } else {
            self.patch(
                &format!("/v1/appStoreReviewDetails/{id}"),
                json!({ "type": "appStoreReviewDetails", "id": id, "attributes": attributes }),
            )
            .await?;
        }
        Ok(())
    }
}
