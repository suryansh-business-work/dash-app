//! The card a shared link shows in WhatsApp, Slack or a search result: a title, one plain line and a picture. Anybody may
//! ask for the card of a plan, of a place that is not open yet (its waiting list), or of a badge; a hidden or unknown one
//! has none. `GET /api/p/{org}/share/{kind}/{id}` gives the card as JSON for pages that draw their own head;
//! `.../page` is a small page with the tags a crawler reads, which sends a person on to the real page. Both are limited per
//! address and give nothing a signed-out person could not already see (plans are public; places only while planned).

use crate::plans;
use crate::routes::str_of;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mail::escape;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use serde_json::{Map, Value, json};

const READS: Limit = Limit::per_minute(120, 6000);
/// What a card says at most.
const MOST: usize = 300;

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/p/{org}/share/{kind}/{id}", get(card_route))
        .route("/p/{org}/share/{kind}/{id}/page", get(page_route))
}

/// One line of plain words: no markup, one space between words, cut at `most` characters.
pub fn plain(text: &str, most: usize) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            _ => out.push(c),
        }
    }
    let words = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= most {
        return words;
    }
    let cut: String = words.chars().take(most.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// What the card says before it is known which thing it is about.
struct Card {
    title: String,
    description: String,
    /// Where a person goes who opens the link.
    to: String,
}

fn is_on(r: &RecordView, key: &str) -> bool {
    r.values.get(key).and_then(Value::as_bool).unwrap_or(false)
}

async fn plan_card(records: &Records, org: &str, key: &str) -> ApiResult<Option<Card>> {
    let matching = Map::from_iter([("key".to_owned(), json!(key))]);
    let found = records.all(org, "membership-plans", &matching).await?;
    let Some(p) = found.iter().find(|p| is_on(p, "active")) else {
        return Ok(None);
    };
    let v = &p.values;
    let price = [str_of(v, "priceLabel"), str_of(v, "priceNote")].join(" ");
    let words = [str_of(v, "tagline"), price.trim()];
    let description = words
        .iter()
        .filter(|w| !w.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(". ");
    Ok(Some(Card {
        title: plain(str_of(v, "name"), 150),
        description,
        to: format!("{}/o/{org}/plans", portal_url("admin")),
    }))
}

async fn place_card(records: &Records, org: &str, id: &str) -> ApiResult<Option<Card>> {
    let Some(l) = records
        .get(org, "locations", id)
        .await?
        .filter(|l| l.deleted_at.is_none() && is_on(l, "active"))
    else {
        return Ok(None);
    };
    let v = &l.values;
    // A place that is open, or never will be, has no waiting list to share.
    if !["planned", "coming-soon"].contains(&str_of(v, "launchStatus")) {
        return Ok(None);
    }
    let soon = if str_of(v, "launchStatus") == "coming-soon" {
        "is coming soon"
    } else {
        "is planned"
    };
    let note = str_of(v, "launchNote");
    let description = if note.is_empty() {
        format!(
            "{} {soon}. Leave your email to hear when it opens.",
            plain(str_of(v, "name"), 100)
        )
    } else {
        note.to_owned()
    };
    Ok(Some(Card {
        title: plain(str_of(v, "name"), 150),
        description,
        to: format!("{}/waitlist/{org}", portal_url("admin")),
    }))
}

async fn badge_card(records: &Records, org: &str, id: &str) -> ApiResult<Option<Card>> {
    let Some(b) = records
        .get(org, "badges", id)
        .await?
        .filter(|b| b.deleted_at.is_none() && is_on(b, "active"))
    else {
        return Ok(None);
    };
    Ok(Some(Card {
        title: plain(str_of(&b.values, "title"), 150),
        description: str_of(&b.values, "description").to_owned(),
        to: format!("{}/o/{org}/badges", portal_url("admin")),
    }))
}

/// The organization's own name, tagline and logo: the card of anything that has none.
async fn brand_of(records: &Records, org: &str) -> ApiResult<(String, String, Option<String>)> {
    let brand = records.brand(org).await?;
    let fallback = tenancy::org_name(&records.db, org).await?;
    let name = brand
        .as_ref()
        .map(|b| b.name().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or(fallback);
    let tagline = brand
        .as_ref()
        .and_then(|b| b.json()["tagline"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let logo = brand.as_ref().and_then(|b| {
        b.picture("logo")
            .map(|p| format!("{}{p}", portal_url("admin")))
    });
    Ok((name, tagline, logo))
}

/// The card of one thing, or `None` when there is nothing to share.
pub async fn card(records: &Records, org: &str, kind: &str, id: &str) -> ApiResult<Option<Value>> {
    let found = match kind {
        "plan" => plan_card(records, org, id).await?,
        "place" => place_card(records, org, id).await?,
        "badge" => badge_card(records, org, id).await?,
        _ => None,
    };
    let Some(c) = found.filter(|c| !c.title.is_empty()) else {
        return Ok(None);
    };
    let (site, _, image) = brand_of(records, org).await?;
    let path = format!("/api/p/{org}/share/{kind}/{id}");
    Ok(Some(
        json!({ "title": c.title, "description": plain(&c.description, MOST), "image": image, "siteName": site,
        "url": c.to, "canonical": format!("{}{path}/page", portal_url("admin")) }),
    ))
}

/// The card of the organization itself, for a link that names nothing.
async fn default_card(records: &Records, org: &str) -> ApiResult<Value> {
    let (site, tagline, image) = brand_of(records, org).await?;
    Ok(
        json!({ "title": site, "description": plain(&tagline, MOST), "image": image, "siteName": site,
        "url": format!("{}/o/{org}", portal_url("admin")), "canonical": null }),
    )
}

async fn card_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-share", ip.as_deref(), &org, READS)?;
    plans::known(&state.records, &org).await?;
    let found = card(&state.records, &org, &kind, &id).await?;
    found
        .map(Json)
        .ok_or_else(|| ApiError::not_found("There is nothing to share here."))
}

/// The tags of a card, and the way on for a person.
fn html(c: &Value) -> String {
    let text = |k: &str| escape(c[k].as_str().unwrap_or_default());
    let mut tags = vec![
        format!("<title>{}</title>", text("title")),
        format!(
            "<meta name=\"description\" content=\"{}\">",
            text("description")
        ),
        "<meta property=\"og:type\" content=\"website\">".to_owned(),
        format!(
            "<meta property=\"og:site_name\" content=\"{}\">",
            text("siteName")
        ),
        format!("<meta property=\"og:title\" content=\"{}\">", text("title")),
        format!(
            "<meta property=\"og:description\" content=\"{}\">",
            text("description")
        ),
        format!("<meta property=\"og:url\" content=\"{}\">", text("url")),
        format!(
            "<meta http-equiv=\"refresh\" content=\"0; url={}\">",
            text("url")
        ),
    ];
    if let Some(image) = c["image"].as_str().filter(|i| !i.is_empty()) {
        let image = escape(image);
        tags.push(format!("<meta property=\"og:image\" content=\"{image}\">"));
        tags.push("<meta name=\"twitter:card\" content=\"summary_large_image\">".to_owned());
        tags.push(format!("<meta name=\"twitter:image\" content=\"{image}\">"));
    }
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">{}</head><body><p><a href=\"{}\">Open {}</a></p></body></html>",
        tags.join(""),
        text("url"),
        text("title")
    )
}

async fn page_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind, id)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-share", ip.as_deref(), &org, READS)?;
    plans::known(&state.records, &org).await?;
    let one = match card(&state.records, &org, &kind, &id).await? {
        Some(c) => c,
        None => default_card(&state.records, &org).await?,
    };
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=300"),
        ],
        html(&one),
    )
        .into_response())
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn a_card_says_one_plain_line() {
        assert_eq!(
            plain("  <b>Two</b>   words\n<p>more", 300),
            "Two words more"
        );
        assert_eq!(plain("a < b", 300), "a");
        assert_eq!(plain("abcdefghij", 5), "abcd…");
        assert_eq!(plain("", 5), "");
    }
}
