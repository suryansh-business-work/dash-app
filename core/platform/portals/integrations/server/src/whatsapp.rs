//! Before a WhatsApp message goes out: how the number stands at its provider, whether one message would be taken, and
//! what messages cost by the organization's own price list (the `message-rates` module).

use crate::Integrations;
use crate::adapters::Outbound;
use crate::calls::logged;
use crate::health::{TESTING, line, testing};
use crate::http::{Ctx, json_or_error, truncate};
use crate::messaging::intl_digits;
use crate::oauth::value_str;
use crate::providers::Category;
use crate::routes::{Ext, SendBody, find, manager, opened, test_outbound};
use crate::store::{self, Conn, Status};
use crate::templates;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub const RATES: &str = "message-rates";
/// AiSensy counts credit in hundred-thousandths of the currency.
pub const AISENSY_CREDIT: f64 = 100_000.0;

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/connections/{id}/number", get(number_route))
        .route("/o/{org}/connections/{id}/preflight", post(check_route))
        .route("/o/{org}/whatsapp-cost", get(cost_route))
        .layer(Extension(ext))
}

async fn send_json(req: crate::http::Req) -> Result<Value, String> {
    json_or_error(req.send().await.map_err(|e| e.to_string())?).await
}

/* ----------------------------- the number's health ------------------------- */

/// Providers that say how the number stands.
pub fn has_number(provider: &str) -> bool {
    matches!(provider, "meta-whatsapp" | "wapi" | "gupshup" | "aisensy")
}

/// The AiSensy project: its number, quality, limit and credit. It needs the project's id and password.
pub async fn aisensy_project(ctx: &Ctx, c: &Conn) -> Result<Value, String> {
    if c.cfg("project_id").is_empty() || c.secret("project_key").is_empty() {
        return Err("Add the project ID and the project API password to the connection.".into());
    }
    let v = send_json(
        ctx.http
            .get(ctx.url(&format!(
                "https://apis.aisensy.com/project-apis/v1/project/{}",
                c.cfg("project_id")
            )))
            .header("X-AiSensy-Project-API-Pwd", c.secret("project_key")),
    )
    .await?;
    Ok(if v["data"].is_object() {
        v["data"].clone()
    } else {
        v
    })
}

/// "TIER_10K" in words.
fn limit_text(tier: &str) -> String {
    let t = tier.trim().to_uppercase();
    let n = t.strip_prefix("TIER_").unwrap_or(&t);
    if n.is_empty() || n == "NOT_SET" {
        return String::new();
    }
    if n == "UNLIMITED" {
        return "As many new people a day as you like.".into();
    }
    let people = match n.strip_suffix('K') {
        Some(k) => format!("{k},000"),
        None => n.to_owned(),
    };
    format!("{people} new people a day.")
}

/// What Meta's words for the quality mean here.
fn quality_line(rating: &str) -> Value {
    match rating.to_uppercase().as_str() {
        "GREEN" | "HIGH" => line("quality", "ok", "Quality is high", ""),
        "YELLOW" | "MEDIUM" => line(
            "quality",
            "warn",
            "Quality is falling",
            "People block or report the messages: send fewer, to people who expect them.",
        ),
        "RED" | "LOW" => line(
            "quality",
            "bad",
            "Quality is low",
            "WhatsApp lowers the limit, or stops the number, if it stays like this.",
        ),
        _ => line("quality", "info", "No quality rating yet", ""),
    }
}

fn limit_line(tier: &str) -> Value {
    let text = limit_text(tier);
    if text.is_empty() {
        line("limit", "info", "The sending limit is not told", "")
    } else {
        line("limit", "ok", "Sending limit", text)
    }
}

/// How the number stands at the provider, as lines like the diagnostics'.
pub async fn number(ctx: &Ctx, c: &Conn) -> Result<Vec<Value>, String> {
    match c.provider.id.as_str() {
        "meta-whatsapp" | "wapi" => meta_number(ctx, c).await,
        "gupshup" => gupshup_number(ctx, c).await,
        "aisensy" => {
            let v = aisensy_project(ctx, c).await?;
            let status = value_str(&v["status"]);
            let name = format!(
                "{} ({})",
                value_str(&v["wa_display_name"]),
                value_str(&v["wa_number"])
            );
            let plan = value_str(&v["active_plan"]);
            let mut out = vec![
                line("name", "info", "Number", name.trim()),
                if status.is_empty() {
                    line("status", "info", "The status is not told", "")
                } else if status.eq_ignore_ascii_case("connected") {
                    line("status", "ok", "Connected at WhatsApp", "")
                } else {
                    line("status", "bad", "Not connected at WhatsApp", status)
                },
                quality_line(&value_str(&v["wa_quality_rating"])),
                limit_line(&value_str(&v["wa_messaging_tier"])),
            ];
            if !plan.is_empty() {
                let until = value_str(&v["plan_renewal_on"]);
                let text = if until.is_empty() {
                    plan
                } else {
                    format!("{plan}, until {until}")
                };
                out.push(line("plan", "info", "AiSensy plan", text));
            }
            Ok(out)
        }
        _ => Err(format!(
            "{} does not tell how the number stands.",
            c.provider.name
        )),
    }
}

async fn meta_number(ctx: &Ctx, c: &Conn) -> Result<Vec<Value>, String> {
    let read = async |fields: &str| {
        send_json(
            ctx.http
                .get(ctx.url(&format!(
                    "https://graph.facebook.com/{}/{}",
                    c.cfg("api_version"),
                    c.cfg("phone_number_id")
                )))
                .bearer_auth(c.secret("access_token"))
                .query(&[("fields", fields)]),
        )
        .await
    };
    let v = read("verified_name,display_phone_number,quality_rating,name_status,status").await?;
    // Asked one by one: Meta refuses a whole request for one field it dropped. The second is what the first replaced.
    let mut tier = String::new();
    for field in [
        "whatsapp_business_manager_messaging_limit",
        "messaging_limit_tier",
    ] {
        if let Ok(x) = read(field).await {
            tier = value_str(&x[field]);
        }
        if !tier.is_empty() {
            break;
        }
    }
    let name = value_str(&v["verified_name"]);
    let shown = value_str(&v["display_phone_number"]);
    let status = value_str(&v["status"]).to_uppercase();
    Ok(vec![
        line("number", "info", "Number", shown),
        match value_str(&v["name_status"]).to_uppercase().as_str() {
            "APPROVED" | "AVAILABLE_WITHOUT_REVIEW" => {
                line("name", "ok", "The name is approved", name)
            }
            "DECLINED" | "EXPIRED" => line("name", "bad", "The name was refused", name),
            "PENDING_REVIEW" => line("name", "warn", "The name is in review", name),
            _ => line("name", "info", "Name", name),
        },
        match status.as_str() {
            "CONNECTED" => line("status", "ok", "Connected at WhatsApp", ""),
            "" => line("status", "info", "The status is not told", ""),
            "FLAGGED" | "PENDING" | "RATE_LIMITED" => {
                line("status", "warn", "Needs a look at Meta", status)
            }
            _ => line("status", "bad", "Not connected at WhatsApp", status),
        },
        quality_line(&value_str(&v["quality_rating"])),
        limit_line(&tier),
    ])
}

async fn gupshup_number(ctx: &Ctx, c: &Conn) -> Result<Vec<Value>, String> {
    let read = async |what: &str| {
        send_json(
            ctx.http
                .get(ctx.url(&format!(
                    "https://api.gupshup.io/wa/app/{}/{what}",
                    c.cfg("app_id")
                )))
                .header("apikey", c.secret("api_key")),
        )
        .await
    };
    let health = read("health").await?;
    let mut out = vec![if value_str(&health["healthy"]) == "true" {
        line("status", "ok", "The app is healthy", "")
    } else {
        line(
            "status",
            "bad",
            "The app is not healthy",
            "Look at it in Gupshup.",
        )
    }];
    // The ratings are extra: an app that was never rated has none.
    let ratings = read("ratings").await.unwrap_or_default();
    let of = |k: &str| {
        let inner = value_str(&ratings["ratings"][k]);
        if inner.is_empty() {
            value_str(&ratings[k])
        } else {
            inner
        }
    };
    out.push(quality_line(&of("currentQuality")));
    out.push(limit_line(&of("currentLimit")));
    Ok(out)
}

/// [`number`] of a stored connection.
pub async fn look(ext: &Integrations, records: &Records, conn: &Conn) -> ApiResult<Vec<Value>> {
    logged(records, conn, "number", number(&ext.ctx, conn))
        .await
        .map_err(|e| ApiError::bad_request(truncate(&e, 300)))
}

/* ---------------------------------- prices --------------------------------- */

/// The kinds WhatsApp bills by.
pub const CATEGORIES: [&str; 4] = ["marketing", "utility", "authentication", "service"];

/// One of [`CATEGORIES`], from the word a provider or a portal uses for it.
pub fn kind(word: &str) -> Option<&'static str> {
    let word = word.trim().to_lowercase();
    let word = match word.as_str() {
        // Meta's names for the same kind at another price.
        "authentication_international" => "authentication",
        "marketing_lite" => "marketing",
        // An answer to somebody who came from an advert.
        "referral_conversion" => "service",
        other => other,
    };
    CATEGORIES.into_iter().find(|c| *c == word)
}

/// What `count` messages of a category cost to one number (or to a country's calling code): the price with the
/// longest code that fits, else the one without a code. None when the list has no price for it.
pub async fn cost(
    records: &Records,
    org: &str,
    category: &str,
    to: &str,
    count: u64,
) -> ApiResult<Option<Value>> {
    let rows: Vec<Document> = records
        .coll(RATES)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.category": category })
        .limit(500)
        .await?
        .try_collect()
        .await?;
    let to: String = to.chars().filter(char::is_ascii_digit).collect();
    let best = rows
        .iter()
        .map(RecordView::from_doc)
        .filter_map(|r| {
            let code = r
                .values
                .get("countryCode")
                .map(value_str)
                .unwrap_or_default();
            let code: String = code.chars().filter(char::is_ascii_digit).collect();
            let price = r.values.get("price").and_then(Value::as_f64)?;
            to.starts_with(&code).then_some((code.len(), price, r))
        })
        .max_by_key(|(fits, _, _)| *fits);
    #[allow(clippy::cast_precision_loss)]
    Ok(best.map(|(_, price, r)| {
        let total = (price * count as f64 * 1e4).round() / 1e4;
        json!({ "category": category, "price": price, "count": count, "total": total,
            "currency": records.currency(org), "rate": r.values.get("name") })
    }))
}

/* ------------------------------ before one send ----------------------------- */

/// Would this message be taken? Nothing is sent, and WhatsApp is not asked: what is known of the template, the file
/// behind its address, and the price.
pub async fn preflight(
    ext: &Integrations,
    records: &Records,
    d: &Document,
    b: &SendBody,
) -> ApiResult<Value> {
    let conn = store::open(&ext.vault, d).map_err(ApiError::bad_request)?;
    if conn.provider.category != Category::Whatsapp {
        return Err(ApiError::bad_request(
            "Only WhatsApp messages are checked first.",
        ));
    }
    let mut out = Vec::new();
    let on = d.get_bool("active").unwrap_or(true);
    let works = d.get_str("status").unwrap_or_default() == Status::Connected.as_str();
    if !on || !works {
        let why = if on {
            "Test it, or fix its keys."
        } else {
            "Switch it on first."
        };
        out.push(line(
            "connection",
            "bad",
            "The connection does not send",
            why,
        ));
    }
    let to = intl_digits(&b.to);
    out.push(match &to {
        Ok(n) => line("to", "ok", "The number is complete", format!("+{n}")),
        Err(e) => line("to", "bad", "The number", e.clone()),
    });
    let (_, mut message, _) = test_outbound(
        conn.provider,
        &SendBody {
            to: "+910000000000".into(),
            ..b.clone()
        },
    )?;
    let name = b.template.trim().to_owned();
    let mut category = "service".to_owned();
    if name.is_empty() {
        out.push(line(
            "template",
            "warn",
            "No template",
            "Plain text only reaches people who wrote to you in the last 24 hours.",
        ));
    } else {
        let known = templates::named(records, &conn, &name).await?;
        let resolved = templates::resolve(records, &conn, &mut message).await;
        out.push(match (&known, resolved) {
            (_, Err(why)) => line("template", "bad", "The template would be refused", why),
            (None, Ok(())) => line(
                "template",
                "warn",
                "The template is not in the list",
                "It goes out as it is. Read the templates again if it is new.",
            ),
            (Some(t), Ok(())) => line(
                "template",
                "ok",
                "The template is approved and complete",
                format!("{}, {}", t["category"], t["language"]).replace('"', ""),
            ),
        });
        category = known
            .map(|t| value_str(&t["category"]))
            .filter(|c| CATEGORIES.contains(&c.as_str()))
            .unwrap_or_else(|| "marketing".into());
    }
    if let Outbound::Message { options, .. } = &message
        && let Some(url) = &options.media_url
    {
        out.push(file(ext, records, &conn, url).await);
    }
    let cost = match &to {
        Ok(n) => cost(records, &conn.org, &category, n, 1).await?,
        Err(_) => None,
    };
    if cost.is_none() {
        out.push(line(
            "cost",
            "info",
            "The price is not known",
            format!("Add a price for {category} messages under Message prices."),
        ));
    }
    let ok = !out.iter().any(|l| l["state"] == "bad");
    Ok(json!({ "ok": ok, "checks": out, "cost": cost }))
}

/// Can WhatsApp fetch the file?
async fn file(ext: &Integrations, records: &Records, conn: &Conn, url: &str) -> Value {
    if !url.starts_with("https://") {
        return line(
            "file",
            "bad",
            "The file",
            "Its address must start with https://.",
        );
    }
    let asked = ext
        .ctx
        .http
        .request(reqwest::Method::HEAD, ext.ctx.url(url))
        .send();
    match logged(records, conn, "look at a file", asked).await {
        Ok(r) if r.status().is_success() => {
            let kind = r
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .split(';')
                .next()
                .unwrap_or_default()
                .to_owned();
            if kind == "text/html" {
                line(
                    "file",
                    "bad",
                    "The file",
                    "The address opens a web page, not a file.",
                )
            } else {
                line("file", "ok", "The file can be fetched", kind)
            }
        }
        Ok(r) => line(
            "file",
            "bad",
            "The file",
            format!("Its address answers {}.", r.status().as_u16()),
        ),
        Err(e) => line(
            "file",
            "bad",
            "The file",
            format!("It cannot be fetched: {e}."),
        ),
    }
}

/* ---------------------------------- routes --------------------------------- */

async fn number_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    testing(&state, &headers, &org, TESTING)?;
    let (_, conn) = opened(&ext, &state, &org, &id).await?;
    Ok(Json(
        json!({ "checks": look(&ext, &state.records, &conn).await? }),
    ))
}

async fn check_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<SendBody>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    testing(&state, &headers, &org, TESTING)?;
    let d = find(&state, &org, &id).await?;
    Ok(Json(preflight(&ext, &state.records, &d, &b).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct CostQuery {
    pub category: String,
    /// A phone number, or only a country's calling code.
    pub to: String,
    pub count: Option<u64>,
}

/// The price of messages, or why there is none.
pub async fn estimate(records: &Records, org: &str, q: &CostQuery) -> ApiResult<Value> {
    let category = q.category.trim();
    if !CATEGORIES.contains(&category) {
        return Err(ApiError::bad_request(
            "The category is marketing, utility, authentication or service.",
        ));
    }
    let count = q.count.unwrap_or(1).min(100_000_000);
    cost(records, org, category, &q.to, count)
        .await?
        .ok_or_else(|| {
            ApiError::not_found(format!(
                "There is no price for {category} messages to that country: add it under Message prices."
            ))
        })
}

async fn cost_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<CostQuery>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(estimate(&state.records, &org, &q).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_limits_in_words() {
        assert_eq!(limit_text("TIER_10K"), "10,000 new people a day.");
        assert_eq!(limit_text("tier_250"), "250 new people a day.");
        assert!(limit_text("TIER_UNLIMITED").starts_with("As many"));
        assert_eq!(limit_text("TIER_NOT_SET"), "");
        assert_eq!(limit_line("")["state"], "info");
        assert_eq!(quality_line("Red")["state"], "bad");
        assert_eq!(quality_line("YELLOW")["state"], "warn");
        assert_eq!(quality_line("UNKNOWN")["state"], "info");
    }
}
