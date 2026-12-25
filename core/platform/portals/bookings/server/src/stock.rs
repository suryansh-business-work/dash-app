//! Free stock photos for the picture of an event: looked for through Integrations, like Marketing does, with whatever
//! service the organization connected there (Pexels, Unsplash or Pixabay). The one somebody picks is stored here as an
//! own file, with who made it, so the page never depends on the other site.

use crate::cx::{Cx, bad, taken};
use crate::staff::{Answer, desk};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::lookups::Lookup;
use portal_engine::net::public_addresses;
use reqwest::{Client, Response, Url, redirect};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::Duration;

const KIND: &str = "stock-photos";
/// Where the photos of these services are. Nothing else is opened.
const HOMES: [&str; 4] = [
    "images.pexels.com",
    "images.unsplash.com",
    "pixabay.com",
    "cdn.pixabay.com",
];
/// As the picture of an event may be.
const MAX: usize = 5 * 1024 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/bookings/photos", post(search))
        .route("/o/{org}/bookings/photos/take", post(take))
}

/// Photos for some words.
async fn find(cx: Cx<'_>, words: &str) -> ApiResult<Value> {
    let words = words.trim();
    if words.is_empty() || words.chars().count() > 100 {
        return Err(bad(
            "words",
            "Say what you look for, in up to 100 characters.",
        ));
    }
    let lookups = cx.r.lookups();
    if !lookups.available(cx.org).await.contains(KIND) {
        return Err(taken(
            "No photo service is connected. Connect Pexels, Unsplash or Pixabay in Integrations first.",
        ));
    }
    let ask = Lookup::new(KIND, words).limit(18).by(&cx.who.email);
    let found = lookups.ask(cx.org, ask).await;
    let found = found.map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, e.message))?;
    let photo = |p: &Value| {
        let t = |key: &str| p[key].as_str().unwrap_or_default();
        home(t("url")).ok()?;
        let thumb = if t("thumb").starts_with("https://") {
            t("thumb")
        } else {
            t("url")
        };
        Some(
            json!({ "url": t("url"), "thumb": thumb, "title": t("title"), "author": t("author"), "source": t("source") }),
        )
    };
    let all = found["items"].as_array().into_iter().flatten();
    Ok(json!({ "photos": all.filter_map(photo).collect::<Vec<_>>() }))
}

/// The address of a photo at one of the services.
fn home(url: &str) -> ApiResult<Url> {
    let no = || bad("url", "Choose one of the photos that were found.");
    let u = Url::parse(url).map_err(|_| no())?;
    let plain = u.username().is_empty() && u.password().is_none() && u.port().is_none();
    let known = u.host_str().is_some_and(|h| HOMES.contains(&h));
    if u.scheme() == "https" && plain && known {
        Ok(u)
    } else {
        Err(no())
    }
}

fn away() -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        "The photo could not be fetched. Try again, or choose another one.",
    )
}

/// Asks for a photo at exactly these machines, and follows it nowhere else.
async fn fetch(url: Url, at: &[SocketAddr]) -> ApiResult<Vec<u8>> {
    let host = url.host_str().unwrap_or_default();
    let http = Client::builder()
        .resolve_to_addrs(host, at)
        .redirect(redirect::Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| ApiError::internal(&e))?;
    let sent = http.get(url).send().await;
    let mut res: Response = sent.map_err(|_| away())?;
    if !res.status().is_success() {
        return Err(away());
    }
    let mut bytes = Vec::new();
    while let Some(part) = res.chunk().await.map_err(|_| away())? {
        if bytes.len() + part.len() > MAX {
            return Err(bad(
                "url",
                "This photo is larger than 5 MB. Choose another one.",
            ));
        }
        bytes.extend_from_slice(&part);
    }
    Ok(bytes)
}

/// A photo somebody picked, with who made it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Picked {
    url: String,
    title: String,
    author: String,
    source: String,
}

/// Stores the photo as a file of the organization; the file, and what is said under the picture.
async fn keep(cx: Cx<'_>, p: &Picked, bytes: &[u8]) -> ApiResult<Value> {
    let mime =
        files::sniff(bytes, "").filter(|m| matches!(*m, "image/png" | "image/jpeg" | "image/webp"));
    let mime = mime.ok_or_else(away)?;
    let title: String = p.title.trim().chars().take(80).collect();
    let title = if title.is_empty() { "Photo" } else { &title };
    let name = files::clean_name(&format!("{title}.{}", mime.trim_start_matches("image/")));
    let file = files::save(cx.r, cx.org, &cx.who.email, &name, mime, bytes).await?;
    let from = [p.author.trim(), p.source.trim()];
    let from: Vec<&str> = from.into_iter().filter(|t| !t.is_empty()).collect();
    let credit: String = from.join(", ").chars().take(200).collect();
    Ok(json!({ "file": file.json(), "credit": credit }))
}

#[derive(Deserialize)]
struct Words {
    words: String,
}

async fn search(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(w): Json<Words>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    find(d.cx(&st, &org), &w.words).await.map(Json)
}

async fn take(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(p): Json<Picked>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let url = home(&p.url)?;
    let at = public_addresses(url.host_str().unwrap_or_default()).await;
    let bytes = fetch(url, &at.map_err(|_| away())?).await?;
    keep(d.cx(&st, &org), &p, &bytes).await.map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{BOSS, ORG, World, field, ok};
    use axum::http::Method;
    use axum::routing::get;
    use portal_engine::records::Actor;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n and the rest";

    #[test]
    fn only_photos_of_the_services_are_opened() {
        assert!(home("https://images.pexels.com/photos/1/a.jpeg?w=940").is_ok());
        for no in [
            "",
            "photo",
            "http://images.pexels.com/1.jpg",
            "https://images.pexels.com:8443/1.jpg",
            "https://me@images.pexels.com/1.jpg",
            "https://images.pexels.com.example.com/1.jpg",
            "https://127.0.0.1/1.jpg",
        ] {
            assert!(home(no).is_err(), "{no}");
        }
    }

    #[tokio::test]
    async fn a_photo_is_read_once_and_not_when_it_is_too_large() {
        let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = door.local_addr().unwrap();
        let app = Router::new()
            .route("/good", get(|| async { PNG }))
            .route("/large", get(|| async { vec![0_u8; MAX + 1] }));
        tokio::spawn(async move { axum::serve(door, app).await });
        let ask = |path: &str| {
            let url = Url::parse(&format!("http://photos.test:{}{path}", at.port())).unwrap();
            async move { fetch(url, &[at]).await }
        };
        assert_eq!(ask("/good").await.unwrap(), PNG);
        assert_eq!(ask("/large").await.unwrap_err().status, 422);
        assert_eq!(ask("/none").await.unwrap_err().status, 502);
    }

    #[tokio::test]
    async fn photos_are_found_through_integrations_and_kept_here() {
        let w = World::new().await;
        w.h.connect_lookups(ORG, &[]);
        let ask = |words: &str| {
            let body = json!({ "words": words });
            w.hand(Method::POST, "bookings/photos", body)
        };
        assert!(!field(&ask(" ").await, "words").is_empty());
        assert_eq!(ask("yoga").await.0, 409, "nothing is connected");
        w.h.connect_lookups(ORG, &[KIND]);
        let one = json!({ "title": "Mats", "author": "Ann", "source": "Pexels", "url": "https://images.pexels.com/1.jpeg", "thumb": "https://images.pexels.com/1s.jpeg" });
        let two = json!({ "title": "Sun", "url": "https://images.pexels.com/2.jpeg", "thumb": "" });
        let odd = json!({ "title": "Odd", "url": "https://elsewhere.test/3.jpeg" });
        let (got, asked) = tokio::join!(
            ask("yoga"),
            w.h.lookup_reply(ORG, Ok(json!({ "items": [one, two, odd] })))
        );
        let photos = ok(got)["photos"].clone();
        assert_eq!(
            (asked["query"].as_str(), photos.as_array().unwrap().len()),
            (Some("yoga"), 2)
        );
        assert_eq!(photos[1]["thumb"], "https://images.pexels.com/2.jpeg");
        let (got, _) = tokio::join!(ask("sun"), w.h.lookup_reply(ORG, Err((500, "Busy."))));
        assert_eq!(got.0, 502);

        let other = json!({ "url": "https://elsewhere.test/3.jpeg" });
        let no = w.hand(Method::POST, "bookings/photos/take", other).await;
        assert!(!field(&no, "url").is_empty());
        let who = Actor::person(BOSS);
        let cx = Cx {
            r: &w.h.records,
            org: ORG,
            who: &who,
        };
        let p = Picked {
            author: "Ann".into(),
            source: "Pexels".into(),
            ..Picked::default()
        };
        let kept = keep(cx, &p, PNG).await.unwrap();
        assert_eq!(
            (&kept["credit"], &kept["file"]["name"]),
            (&json!("Ann, Pexels"), &json!("Photo.png"))
        );
        assert!(keep(cx, &p, b"<html>").await.is_err());
        // It is the picture of an event like any other, with who made it.
        let more = json!({ "image": kept["file"]["id"], "imageCredit": kept["credit"] });
        let e = w.open_event(more).await;
        assert_eq!(
            w.see(&format!("/events/{e}")).await["imageCredit"],
            "Ann, Pexels"
        );
        w.h.drop().await;
    }
}
