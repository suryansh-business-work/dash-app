//! What a partner's banners are made of: a logo, a photo, a line of words and a colour. The page draws the banners
//! itself, in the browser; only the parts are kept here, one set for a partner and shared by its people.

use super::area::{Partner, me};
use super::{BANNERS, coll, now, text, uploads};
use crate::store::field_error;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{Binary, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};

const PICTURES: [&str; 2] = ["logo", "photo"];
/// What every browser draws. An SVG could carry a script.
const TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];
const MAX_MB: usize = 5;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/partner/{org}/{partner}/banner", get(read).put(save))
        .route("/partner/{org}/{partner}/banner/{picture}", get(picture))
}

fn id(me: &Partner, part: &str) -> Document {
    doc! { "_id": format!("{}:{}:{part}", me.org, me.id), "orgId": &me.org }
}

async fn shown(records: &Records, me: &Partner) -> ApiResult<Value> {
    let all = coll(records, BANNERS);
    let kit = all.find_one(id(me, "kit")).await?.unwrap_or_default();
    let mut out = json!({ "name": me.name, "maxMb": MAX_MB });
    for key in ["tagline", "colour"] {
        out[key] = json!(kit.get_str(key).unwrap_or_default());
    }
    for which in PICTURES {
        let there = all.find_one(id(me, which)).projection(doc! { "at": 1 });
        let at = there.await?.and_then(|d| d.get_i64("at").ok());
        let path = |at: i64| format!("/api/partner/{}/{}/banner/{which}?v={at}", me.org, me.id);
        out[which] = json!(at.map(path));
    }
    Ok(out)
}

async fn read(
    State(state): State<AppState>,
    Path((org, partner)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &partner).await?;
    Ok(Json(shown(&state.records, &me).await?))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Input {
    tagline: String,
    /// `#rrggbb`.
    colour: String,
    /// The id of a file that was sent, empty to take the picture away; left out, it stays.
    logo: Option<String>,
    photo: Option<String>,
}

fn is_colour(text: &str) -> bool {
    let digits = text.strip_prefix('#').unwrap_or_default();
    digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The picture somebody sent, checked: its first bytes said what it is when it came.
async fn sent(records: &Records, me: &Partner, key: &str, file: &str) -> ApiResult<Document> {
    let gone = || field_error(key, "This picture is no longer there. Add it again.");
    let ids = [file.to_owned()];
    let mine = uploads::sent_by(records, &me.org, &me.email, &ids).await?;
    if mine.iter().any(Option::is_none) {
        return Err(gone());
    }
    let found = files::bytes(&records.db, &me.org, file).await?;
    let (meta, bytes) = found.ok_or_else(gone)?;
    if !TYPES.contains(&meta.mime.as_str()) {
        return Err(field_error(key, "Use a PNG, JPEG or WebP picture."));
    }
    if bytes.len() > MAX_MB * 1024 * 1024 {
        let m = format!("Use a picture of at most {MAX_MB} MB.");
        return Err(field_error(key, m));
    }
    let data = Binary {
        subtype: BinarySubtype::Generic,
        bytes,
    };
    Ok(doc! { "orgId": &me.org, "mime": meta.mime, "data": data, "at": now() })
}

async fn save(
    State(state): State<AppState>,
    Path((org, partner)): Path<(String, String)>,
    headers: HeaderMap,
    Json(b): Json<Input>,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &partner).await?;
    let records = &state.records;
    let tagline = text("tagline", &b.tagline, 120, None)?;
    if !is_colour(&b.colour) {
        return Err(field_error("colour", "Choose a colour."));
    }
    // Both are checked before anything is kept.
    let mut new = Vec::new();
    for (key, file) in PICTURES.iter().zip([&b.logo, &b.photo]) {
        match file.as_deref() {
            None => {}
            Some("") => new.push((*key, None)),
            Some(file) => new.push((*key, Some(sent(records, &me, key, file).await?))),
        }
    }
    let kit = doc! { "orgId": &me.org, "tagline": tagline, "colour": b.colour.to_lowercase(), "at": now() };
    new.push(("kit", Some(kit)));
    let all = coll(records, BANNERS);
    for (part, row) in new {
        match row {
            Some(row) => {
                let kept = all.replace_one(id(&me, part), row);
                kept.upsert(true).await?;
            }
            None => {
                all.delete_one(id(&me, part)).await?;
            }
        }
    }
    Ok(Json(shown(records, &me).await?))
}

async fn picture(
    State(state): State<AppState>,
    Path((org, partner, which)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let me = me(&state, &headers, &org, &partner).await?;
    let known = PICTURES.contains(&which.as_str());
    let found = coll(&state.records, BANNERS)
        .find_one(id(&me, &which))
        .await?;
    let found = found
        .filter(|_| known)
        .ok_or_else(|| ApiError::not_found("This picture does not exist."))?;
    let bytes = found.get_binary_generic("data").cloned();
    let mime = found.get_str("mime").unwrap_or("application/octet-stream");
    Ok(files::made(&which, mime, bytes.unwrap_or_default()))
}
