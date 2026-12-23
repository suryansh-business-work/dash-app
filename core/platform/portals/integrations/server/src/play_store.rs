//! Google Play for Tech (`googleplay.*`): what Play says about an app, its listing per language with its pictures,
//! and the listing files of fastlane supply kept in the code host. Every change goes through one edit that is
//! committed at the end, or thrown away when a step fails, so a half-written listing never goes out.

use crate::app_stores::{LOCALES, Listing, Picture, Repo, locale_ok, text};
use crate::http::{Ctx, json_or_error};
use crate::oauth::value_str;
use crate::store::Conn;
use crate::stores::{google_token, service_account, unix_now};
use reqwest::Method;
use serde_json::{Value, json};

const API: &str = "https://androidpublisher.googleapis.com/androidpublisher/v3/applications";
const UPLOAD: &str =
    "https://androidpublisher.googleapis.com/upload/androidpublisher/v3/applications";
const SCOPE: &str = "https://www.googleapis.com/auth/androidpublisher";
/// The pictures a listing has: what Tech calls them and what Play calls them.
const PICTURES: [(&str, &str); 3] = [
    ("icon", "icon"),
    ("featureGraphic", "featureGraphic"),
    ("phoneScreenshots", "phoneScreenshots"),
];

/// An access token, kept with the connection until five minutes before it ends.
async fn token(ctx: &Ctx, conn: &mut Conn) -> Result<String, String> {
    let until = conn
        .secrets
        .get("play_until")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let kept = conn.secret("play_token");
    if !kept.is_empty() && until > unix_now() + 300 {
        return Ok(kept);
    }
    let fresh = google_token(ctx, &service_account(conn)?, SCOPE).await?;
    conn.secrets.insert("play_token".into(), json!(fresh));
    conn.secrets
        .insert("play_until".into(), json!(unix_now() + 3300));
    Ok(fresh)
}

struct Play<'a> {
    ctx: &'a Ctx,
    token: String,
    package: String,
}

impl Play<'_> {
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value, String> {
        let url = format!("{API}/{}{path}", self.package);
        let mut req = self
            .ctx
            .http
            .request(method, self.ctx.url(&url))
            .bearer_auth(&self.token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req.send().await.map_err(|e| e.to_string())?;
        if res.status().as_u16() == 204 {
            return Ok(Value::Null);
        }
        json_or_error(res)
            .await
            .map_err(|e| format!("Google Play: {e}"))
    }

    async fn edit(&self) -> Result<String, String> {
        let made = self.call(Method::POST, "/edits", Some(json!({}))).await?;
        Ok(value_str(&made["id"]))
    }

    async fn drop_edit(&self, edit: &str) {
        if let Err(e) = self
            .call(Method::DELETE, &format!("/edits/{edit}"), None)
            .await
        {
            tracing::warn!(error = %e, "a Play edit could not be thrown away");
        }
    }

    async fn readiness(&self) -> Result<Value, String> {
        let edit = match self.edit().await {
            Ok(e) => e,
            Err(e) if e.starts_with("Google Play: 404") => {
                return Ok(
                    json!({ "store": "play-store", "found": false, "package": self.package }),
                );
            }
            Err(e) => return Err(e),
        };
        let read = self.read(&edit).await;
        self.drop_edit(&edit).await;
        read
    }

    async fn read(&self, edit: &str) -> Result<Value, String> {
        let at = |p: &str| format!("/edits/{edit}{p}");
        let details = self.call(Method::GET, &at("/details"), None).await?;
        let lang = value_str(&details["defaultLanguage"]);
        let listings = self.call(Method::GET, &at("/listings"), None).await?;
        let tracks = self.call(Method::GET, &at("/tracks"), None).await?;
        let mut images = json!({});
        for (key, kind) in PICTURES {
            let got = self
                .call(Method::GET, &at(&format!("/listings/{lang}/{kind}")), None)
                .await?;
            images[key] = json!(got["images"].as_array().map_or(0, Vec::len));
        }
        let countries = self
            .call(Method::GET, &at("/countryAvailability/production"), None)
            .await?;
        let tracks: Vec<Value> = tracks["tracks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                json!({ "track": t["track"], "releases": t["releases"].as_array().into_iter().flatten().map(|r| json!({
                    "name": value_str(&r["name"]), "status": value_str(&r["status"]), "versionCodes": r["versionCodes"],
                    "userFraction": r["userFraction"] })).collect::<Vec<_>>() })
            })
            .collect();
        let live = tracks
            .iter()
            .filter(|t| t["track"] == "production")
            .flat_map(|t| t["releases"].as_array().cloned().unwrap_or_default())
            .find(|r| r["status"] == "completed")
            .map(|r| value_str(&r["name"]))
            .unwrap_or_default();
        Ok(json!({
            "store": "play-store", "found": true, "package": self.package, "defaultLanguage": lang,
            "contactEmail": value_str(&details["contactEmail"]), "contactWebsite": value_str(&details["contactWebsite"]),
            "listings": listings["listings"].as_array().into_iter().flatten().take(LOCALES).map(|l| json!({
                "locale": value_str(&l["language"]), "title": value_str(&l["title"]),
                "shortDescription": value_str(&l["shortDescription"]), "fullDescription": value_str(&l["fullDescription"]) })).collect::<Vec<_>>(),
            "images": images, "tracks": tracks, "live": live,
            "countries": countries["countries"].as_array().into_iter().flatten().map(|c| value_str(&c["countryCode"])).collect::<Vec<_>>(),
            "restOfWorld": countries["restOfWorld"] == json!(true),
        }))
    }

    async fn save(&self, all: &[Listing]) -> Result<Value, String> {
        let edit = self.edit().await?;
        match self.write(&edit, all).await {
            Ok(said) => {
                self.call(Method::POST, &format!("/edits/{edit}:commit"), None)
                    .await?;
                Ok(said)
            }
            Err(e) => {
                self.drop_edit(&edit).await;
                Err(e)
            }
        }
    }

    async fn write(&self, edit: &str, all: &[Listing]) -> Result<Value, String> {
        let mut said = Vec::new();
        for l in all {
            let path = format!("/edits/{edit}/listings/{}", l.locale);
            let keys = ["title", "shortDescription", "fullDescription"];
            let given: Vec<&str> = keys
                .into_iter()
                .filter(|k| l.texts.get(*k).is_some_and(|v| !value_str(v).is_empty()))
                .collect();
            if !given.is_empty() {
                let mut body = json!({ "language": l.locale });
                for k in &given {
                    body[*k] = l.texts[*k].clone();
                }
                self.call(Method::PATCH, &path, Some(body)).await?;
            }
            let mut pictures = json!({});
            for (key, kind) in PICTURES {
                let files: Vec<Picture> = match key {
                    "icon" => l.icon.clone().into_iter().collect(),
                    "featureGraphic" => l.graphic.clone().into_iter().collect(),
                    _ => l.screens.clone().unwrap_or_default(),
                };
                if files.is_empty() {
                    continue;
                }
                pictures[key] = json!(self.pictures(&path, kind, &files).await?);
            }
            said.push(json!({ "locale": l.locale, "texts": given.len(), "pictures": pictures }));
        }
        Ok(json!({ "locales": said }))
    }

    /// One kind of picture of a language: the same ones (by their SHA-256) are left; others replace them.
    async fn pictures(
        &self,
        listing: &str,
        kind: &str,
        files: &[Picture],
    ) -> Result<&'static str, String> {
        let path = format!("{listing}/{kind}");
        let now = self.call(Method::GET, &path, None).await?;
        let old: Vec<String> = now["images"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|i| value_str(&i["sha256"]))
            .collect();
        let new: Vec<String> = files.iter().map(Picture::sha256).collect();
        if old == new {
            return Ok("same");
        }
        if !old.is_empty() {
            self.call(Method::DELETE, &path, None).await?;
        }
        for f in files {
            let url = format!("{UPLOAD}/{}{path}?uploadType=media", self.package);
            let kind = if f.name.ends_with(".jpg") {
                "image/jpeg"
            } else {
                "image/png"
            };
            let res = self
                .ctx
                .http
                .post(self.ctx.url(&url))
                .bearer_auth(&self.token)
                .header("content-type", kind)
                .body(f.bytes.clone())
                .send()
                .await
                .map_err(|e| e.to_string())?;
            json_or_error(res)
                .await
                .map_err(|e| format!("Google Play: {e}"))?;
        }
        Ok("uploaded")
    }
}

/// A package name like com.example.app.
pub fn package_ok(p: &str) -> bool {
    p.len() <= 150
        && p.split('.').count() >= 2
        && p.split('.').all(|s| {
            s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

pub async fn work(
    ctx: &Ctx,
    conn: &mut Conn,
    what: &str,
    args: &Value,
    listings: Option<Vec<Listing>>,
) -> Result<Value, String> {
    let package = {
        let p = text(args, "package");
        if p.is_empty() {
            conn.cfg("package_name")
        } else {
            p
        }
    };
    if !package_ok(&package) {
        return Err("Name the app by its package name, like com.example.app.".into());
    }
    let play = Play {
        ctx,
        token: token(ctx, conn).await?,
        package,
    };
    match (what, listings) {
        ("readiness", _) => play.readiness().await,
        ("listing-save" | "assets-sync", Some(all)) => {
            let mut said = play.save(&all).await?;
            said["languages"] = json!(all.len());
            Ok(said)
        }
        _ => Err("Integrations does not know this kind of work.".into()),
    }
}

/// fastlane supply's folders: `metadata/android/<locale>/` with `title.txt`, `short_description.txt`,
/// `full_description.txt` and `images/` (`icon.png`, `featureGraphic.png`, `phoneScreenshots/`).
pub async fn from_repo(ctx: &Ctx, gh: &Conn, args: &Value) -> Result<Vec<Listing>, String> {
    let repo = Repo::of(gh, args)?;
    let meta = format!("{}/metadata/android", repo.path);
    let keys = [
        ("title.txt", "title"),
        ("short_description.txt", "shortDescription"),
        ("full_description.txt", "fullDescription"),
    ];
    let mut out = Vec::new();
    for (locale, kind) in repo.list(ctx, gh, &meta).await? {
        if kind != "dir" || !locale_ok(&locale) || out.len() >= LOCALES {
            continue;
        }
        let dir = format!("{meta}/{locale}");
        let files = repo.list(ctx, gh, &dir).await?;
        let texts = repo.texts(ctx, gh, &dir, &files, &keys).await?;
        let images = format!("{dir}/images");
        let found = repo.list(ctx, gh, &images).await?;
        let single = async |name: &str| -> Result<Option<Picture>, String> {
            let Some((file, _)) = found.iter().find(|(n, t)| {
                t == "file" && n.rsplit_once('.').is_some_and(|(stem, _)| stem == name)
            }) else {
                return Ok(None);
            };
            let bytes = repo.bytes(ctx, gh, &format!("{images}/{file}")).await?;
            Ok(Some(Picture::new(bytes, !file.ends_with(".png"))))
        };
        out.push(Listing {
            icon: single("icon").await?,
            graphic: single("featureGraphic").await?,
            screens: repo
                .pictures(ctx, gh, &format!("{images}/phoneScreenshots"))
                .await?,
            locale,
            texts,
        });
    }
    if out.is_empty() {
        return Err(format!("No language folder was found in {meta}."));
    }
    Ok(out)
}
