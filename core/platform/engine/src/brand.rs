//! How an organization looks (README "An organization's brand"): the name, pictures, colours and links it chose in the
//! Admin portal. Admin tells every portal (`admin.brand.snapshot`), which keeps its own copy in `_brands`, pictures
//! included, so nothing is fetched from Admin. The web app gets it with the session (`ui/src/brand`), and the emails
//! Integrations sends are put into the organization's frame ([`Brand::dress`]).

use crate::error::{ApiError, ApiResult};
use crate::events::Envelope;
use crate::files::sniff;
use crate::http::AppState;
use crate::mail::escape;
use crate::media::IMAGE_TYPES;
use crate::records::Records;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use base64::Engine;
use futures::TryStreamExt;
use mongodb::bson::{self, Binary, Bson, Document, doc, spec::BinarySubtype};
use mongodb::{Database, IndexModel};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub const BRANDS: &str = "_brands";
/// What Admin sends when a brand changed, and to every portal that starts.
pub const EVENT: &str = "admin.brand.snapshot";
/// The pictures portals show.
pub const PICTURES: [&str; 4] = ["logo", "logoDark", "favicon", "emailLogo"];
/// The largest picture that travels to the portals.
pub const PICTURE_MAX: usize = 500 * 1024;
/// The least contrast that normal text needs (WCAG AA).
pub const READABLE: f64 = 4.5;
const TEXTS: [&str; 5] = [
    "name",
    "tagline",
    "emailFooter",
    "supportEmail",
    "supportPhone",
];
const COLOURS: [&str; 4] = ["primary", "accent", "primaryDark", "accentDark"];
const LINKS: [&str; 3] = ["website", "termsUrl", "privacyUrl"];

/// `#abc` or `#aabbcc`.
pub fn is_hex_color(s: &str) -> bool {
    s.strip_prefix('#')
        .is_some_and(|hex| matches!(hex.len(), 3 | 6) && hex.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Red, green and blue of a hex colour, 0 to 255.
fn channels(hex: &str) -> [f64; 3] {
    let digits: Vec<u32> = hex.chars().filter_map(|c| c.to_digit(16)).collect();
    let at = |i: usize| {
        f64::from(match digits.len() {
            3 => digits[i] * 17,
            6 => digits[i * 2] * 16 + digits[i * 2 + 1],
            _ => 0,
        })
    };
    [at(0), at(1), at(2)]
}

/// The relative luminance of a hex colour (WCAG 2).
fn luminance(hex: &str) -> f64 {
    let linear = |c: f64| {
        let c = c / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b] = channels(hex).map(linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// How far two hex colours are apart, from 1 (the same) to 21 (black and white).
pub fn contrast(a: &str, b: &str) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `hex`, darkened until it can be read on white.
pub fn on_white(hex: &str) -> String {
    let [r, g, b] = channels(hex);
    (0..=20)
        .map(|step| {
            let keep = 1.0 - f64::from(step) / 20.0;
            let [r, g, b] = [r, g, b].map(|c| (c * keep).round() as u8);
            format!("#{r:02x}{g:02x}{b:02x}")
        })
        .find(|c| contrast(c, "#ffffff") >= READABLE)
        .unwrap_or_else(|| "#000000".into())
}

/// An organization's brand. Only what it chose: everything else stays DashApp's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Brand {
    /// Checked texts, colours and links by key ([`json`](Self::json)).
    values: Map<String, Value>,
    /// Address of each picture on this portal, without the host, by kind.
    pictures: HashMap<String, String>,
}

impl Brand {
    fn text(&self, key: &str) -> &str {
        self.values
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn name(&self) -> &str {
        self.text("name")
    }

    /// The address of a picture ([`PICTURES`]) on this portal, for pages of the portal itself.
    pub fn picture(&self, kind: &str) -> Option<&str> {
        self.pictures.get(kind).map(String::as_str)
    }

    /// For the web app and public pages.
    pub fn json(&self) -> Value {
        let mut out = Value::Object(self.values.clone());
        for kind in PICTURES {
            out[kind] = json!(self.picture(kind));
        }
        out
    }

    /// The body of an email in the organization's frame: its logo or name above, its colour, its footer and links
    /// below. A whole HTML document has a design of its own and stays as it is. `home` is this portal's address.
    pub fn dress(&self, body: &str, home: &str) -> String {
        let start = body.trim_start().to_ascii_lowercase();
        if ["<!doctype", "<html", "<body"]
            .iter()
            .any(|tag| start.starts_with(tag))
        {
            return body.to_owned();
        }
        let inner = if start.starts_with('<') {
            body.to_owned()
        } else {
            paragraphs(body)
        };
        let colour = match self.text("primary") {
            "" => "#1f2937".to_owned(),
            hex => on_white(hex),
        };
        let name = escape(self.name());
        let head = match self.picture("emailLogo").or(self.picture("logo")) {
            Some(path) => format!(
                "<img src=\"{home}{path}\" alt=\"{name}\" height=\"40\" style=\"height:40px;max-width:100%;border:0;display:block\">"
            ),
            None => format!(
                "<span style=\"font-size:20px;font-weight:bold;color:{colour}\">{name}</span>"
            ),
        };
        let mut foot: Vec<String> = Vec::new();
        if !self.text("emailFooter").is_empty() {
            foot.push(escape(self.text("emailFooter")).replace('\n', "<br>"));
        }
        let link = |href: &str, label: &str| {
            let href = escape(href);
            format!("<a href=\"{href}\" style=\"color:{colour}\">{label}</a>")
        };
        let mut links: Vec<String> = Vec::new();
        for (key, label) in [
            ("website", "Website"),
            ("termsUrl", "Terms"),
            ("privacyUrl", "Privacy"),
        ] {
            if !self.text(key).is_empty() {
                links.push(link(self.text(key), label));
            }
        }
        if !self.text("supportEmail").is_empty() {
            let email = self.text("supportEmail");
            links.push(link(&format!("mailto:{email}"), &escape(email)));
        }
        if !links.is_empty() {
            foot.push(links.join(" &middot; "));
        }
        let foot = match foot.is_empty() {
            true => name,
            false => foot.join("<br>"),
        };
        format!(
            "<!doctype html>\n<html>\n<head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><style>a{{color:{colour}}}</style></head>\n\
             <body style=\"margin:0;background:#f4f5f7;font-family:Arial,Helvetica,sans-serif;font-size:15px;line-height:1.6;color:#1f2937\">\n\
             <div style=\"max-width:600px;margin:0 auto;padding:24px 12px\">\n\
             <div style=\"background:#ffffff;border-top:4px solid {colour};border-radius:8px;padding:24px\">\n\
             <div style=\"margin:0 0 24px\">{head}</div>\n{inner}\n</div>\n\
             <p style=\"font-size:12px;color:#4b5563;text-align:center;margin:16px 12px 0\">{foot}</p>\n\
             </div>\n</body>\n</html>"
        )
    }
}

/// Plain text as HTML: a paragraph per block, a break per line.
fn paragraphs(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    text.split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| format!("<p>{}</p>", escape(p).replace('\n', "<br>")))
        .collect()
}

/// Keeps of `data` what is safe to put into styles, links and pages.
fn clean(data: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().trim().to_owned();
    for key in TEXTS {
        out.insert(key.into(), json!(text(data, key)));
    }
    for key in COLOURS {
        let hex = text(data, key);
        let hex = if is_hex_color(&hex) {
            hex
        } else {
            String::new()
        };
        out.insert(key.into(), json!(hex));
    }
    for key in LINKS {
        let url = text(data, key);
        let web = url::Url::parse(&url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
        out.insert(key.into(), json!(if web { url } else { String::new() }));
    }
    let mode = text(data, "colorMode");
    let known = ["light", "dark"].contains(&mode.as_str());
    out.insert(
        "colorMode".into(),
        json!(if known { &mode } else { "system" }),
    );
    let set = |theme: &str| -> Map<String, Value> {
        let all = data["tokens"][theme].as_object().cloned();
        all.unwrap_or_default()
            .into_iter()
            .filter(|(k, v)| {
                k.bytes().all(|b| b.is_ascii_alphabetic()) && v.as_str().is_some_and(is_hex_color)
            })
            .collect()
    };
    out.insert(
        "tokens".into(),
        json!({ "light": set("light"), "dark": set("dark") }),
    );
    out
}

/// Can portals and emails show this picture (the value of a file field)?
pub fn fits(file: &Value) -> bool {
    let size = file["size"].as_u64().unwrap_or(0);
    size <= PICTURE_MAX as u64 && IMAGE_TYPES.contains(&file["mime"].as_str().unwrap_or_default())
}

/// For Admin: a stored picture as it travels in the event, if it [`fits`].
pub async fn travelling(db: &Database, org: &str, file: &Value) -> ApiResult<Option<String>> {
    let Some(id) = file["id"].as_str().filter(|_| fits(file)) else {
        return Ok(None);
    };
    let found = crate::files::bytes(db, org, id).await?;
    let engine = base64::engine::general_purpose::STANDARD;
    Ok(found.map(|(_, bytes)| engine.encode(bytes)))
}

fn pictures(org: &str, data: &Value) -> Vec<Document> {
    let engine = base64::engine::general_purpose::STANDARD;
    let read = |kind: &str| {
        let bytes = engine.decode(data["pictures"][kind].as_str()?).ok()?;
        let mime = sniff(&bytes, "").filter(|m| IMAGE_TYPES.contains(m))?;
        if bytes.len() > PICTURE_MAX {
            return None;
        }
        // The address cannot be guessed and changes with the picture, so browsers may keep it.
        let hash = Sha256::new()
            .chain_update(org)
            .chain_update([0])
            .chain_update(&bytes)
            .finalize();
        let hash: String = hash.iter().take(16).map(|b| format!("{b:02x}")).collect();
        Some(
            doc! { "kind": kind, "hash": hash, "mime": mime, "data": Binary { subtype: BinarySubtype::Generic, bytes } },
        )
    };
    PICTURES.into_iter().filter_map(read).collect()
}

/// Takes a brand in, unless a newer one is here. `data`: the values of [`clean`] and `pictures` (base64 by kind).
pub async fn apply(records: &Records, org: &str, at: &str, data: &Value) -> Result<(), String> {
    let set = doc! {
        "at": at, "values": bson::to_bson(&clean(data)).map_err(|e| e.to_string())?, "pictures": pictures(org, data),
    };
    let stored = records
        .db
        .collection::<Document>(BRANDS)
        .update_one(
            doc! { "_id": org, "at": { "$lt": at } },
            doc! { "$set": set },
        )
        .upsert(true)
        .await;
    match stored {
        Err(e) if !crate::tenancy::is_duplicate(&e) => Err(e.to_string()),
        _ => Ok(()),
    }
}

pub(crate) async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    // `events::check_sender` made sure that only Admin sends it.
    if ev.kind != EVENT || ev.source != "admin" || ev.org_id.is_empty() {
        return Ok(());
    }
    apply(records, &ev.org_id, &ev.occurred_at, &ev.data["values"]).await
}

pub(crate) async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    db.collection::<Document>(BRANDS)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "pictures.hash": 1 })
                .build(),
        )
        .await
        .map(|_| ())
}

fn read(d: &Document) -> Option<Brand> {
    let values = d.get("values").cloned().unwrap_or(Bson::Null);
    let Ok(Value::Object(values)) = bson::from_bson::<Value>(values) else {
        return None;
    };
    let kept = d.get_array("pictures").ok().into_iter().flatten();
    let pictures = kept
        .filter_map(Bson::as_document)
        .filter_map(|p| {
            let hash = p.get_str("hash").ok()?;
            Some((p.get_str("kind").ok()?.to_owned(), format!("/brand/{hash}")))
        })
        .collect();
    Some(Brand { values, pictures })
}

/// The brands of `orgs`, by organization; one without a brand is missing.
pub async fn all(
    db: &Database,
    orgs: &[String],
) -> Result<HashMap<String, Brand>, mongodb::error::Error> {
    let rows: Vec<Document> = db
        .collection::<Document>(BRANDS)
        .find(doc! { "_id": { "$in": orgs } })
        .projection(doc! { "pictures.data": 0 })
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .filter_map(|d| Some((d.get_str("_id").ok()?.to_owned(), read(d)?)))
        .collect())
}

impl Records {
    /// How `org` looks, when it chose a brand in the Admin portal.
    pub async fn brand(&self, org: &str) -> Result<Option<Brand>, mongodb::error::Error> {
        Ok(all(&self.db, &[org.to_owned()]).await?.remove(org))
    }
}

/// The message Integrations is asked to send, its email in the organization's frame. `None`: as it came (another
/// channel, a provider's template, or no brand).
pub(crate) async fn dressed(records: &Records, ev: &Envelope) -> Option<Envelope> {
    let v = &ev.data["values"];
    let asked = records.def.id == "integrations"
        && ev.kind.split('.').nth(1) == Some("messages")
        && v["status"] == "queued"
        && v["channel"] == "email"
        && v["template"].as_str().unwrap_or_default().is_empty();
    let body = v["body"]
        .as_str()
        .filter(|b| asked && !b.trim().is_empty())?;
    let brand = match records.brand(&ev.org_id).await {
        Ok(brand) => brand?,
        Err(e) => {
            tracing::warn!(error = %e, "reading the brand for an email failed; it goes out plain");
            return None;
        }
    };
    let home = crate::config::portal_url(&records.def.id);
    let mut out = ev.clone();
    out.data["values"]["body"] = json!(brand.dress(body, &home));
    Some(out)
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/brand/{hash}", get(picture))
}

/// `GET /brand/:hash`: a picture of a brand, for pages and emails, so without sign-in.
async fn picture(State(s): State<AppState>, Path(hash): Path<String>) -> ApiResult<Response> {
    let missing = || ApiError::not_found("No such picture.");
    let found = s
        .records
        .db
        .collection::<Document>(BRANDS)
        .find_one(doc! { "pictures.hash": &hash })
        .projection(doc! { "pictures.$": 1 })
        .await?
        .ok_or_else(missing)?;
    let picture = found
        .get_array("pictures")
        .ok()
        .and_then(|a| a.first()?.as_document())
        .ok_or_else(missing)?;
    let (Ok(mime), Ok(bytes)) = (picture.get_str("mime"), picture.get_binary_generic("data"))
    else {
        return Err(missing());
    };
    Ok((
        [
            (header::CONTENT_TYPE, mime.to_owned()),
            (
                header::CACHE_CONTROL,
                "public, max-age=31536000, immutable".to_owned(),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox".to_owned(),
            ),
        ],
        bytes.clone(),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brand(v: Value) -> Brand {
        Brand {
            values: clean(&v),
            pictures: HashMap::new(),
        }
    }

    #[test]
    fn any_colour_can_be_read_on_white_afterwards() {
        assert!((contrast("#000", "#ffffff") - 21.0).abs() < 0.01);
        for hex in ["#ffffff", "#ff0", "#F59E0B", "#777777", "#000"] {
            assert!(contrast(&on_white(hex), "#ffffff") >= READABLE, "{hex}");
        }
        assert_eq!(on_white("#1D4ED8"), "#1d4ed8", "readable ones stay");
    }

    #[test]
    fn keeps_only_what_is_safe_in_a_page() {
        let v = clean(
            &json!({ "name": " Acme ", "primary": "red;}", "accent": "#abc", "website": "javascript:alert(1)",
            "termsUrl": "https://acme.com/terms", "colorMode": "sepia",
            "tokens": { "light": { "surface": "#fff", "text": "url(x)", "a;b": "#fff" }, "dark": 5 } }),
        );
        assert_eq!(v["name"], "Acme");
        assert_eq!((&v["primary"], &v["accent"]), (&json!(""), &json!("#abc")));
        assert_eq!(
            (&v["website"], &v["colorMode"]),
            (&json!(""), &json!("system"))
        );
        assert_eq!(v["termsUrl"], "https://acme.com/terms");
        assert_eq!(
            v["tokens"],
            json!({ "light": { "surface": "#fff" }, "dark": {} })
        );
    }

    #[test]
    fn puts_an_email_into_the_frame() {
        let b = brand(
            json!({ "name": "Acme & Co", "primary": "#ffee00", "emailFooter": "12 High Street\nPune",
            "termsUrl": "https://acme.com/terms?a=1&b=2", "supportEmail": "help@acme.com" }),
        );
        let out = b.dress("<p>Hello</p>", "https://integrations.example");
        assert!(
            out.contains("<p>Hello</p>") && out.contains("Acme &amp; Co"),
            "{out}"
        );
        assert!(out.contains("12 High Street<br>Pune"));
        assert!(
            out.contains("href=\"https://acme.com/terms?a=1&amp;b=2\"")
                && out.contains("mailto:help@acme.com")
        );
        assert!(!out.contains("#ffee00"), "too light to read on white");
        let plain = b.dress("Code <4812>\nuse it\n\n\nBye", "");
        assert!(
            plain.contains("<p>Code &lt;4812&gt;<br>use it</p><p>Bye</p>"),
            "{plain}"
        );
        for whole in ["<!DOCTYPE html><html><p>x</p></html>", " <html></html>"] {
            assert_eq!(b.dress(whole, ""), whole);
        }
        let bare = brand(json!({ "name": "Acme" })).dress("Hi", "");
        assert!(bare.contains("#1f2937"));
    }
}
