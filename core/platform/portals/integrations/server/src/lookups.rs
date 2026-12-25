//! Search and checking services the portals ask (`portal_engine::lookups`): a places search and a web search through
//! Serper or SerpApi, and an email address check through Reacher or ZeroBounce. Every provider answers in one shape,
//! so the portal that asked does not know which one it was.

use crate::http::{Ctx, provider_message, truncate};
use crate::services;
use crate::store::Conn;
use portal_engine::lookups::{EMAIL, PLACES, WEB};
use serde_json::{Value, json};

#[cfg(test)]
pub fn supported(id: &str) -> bool {
    matches!(id, "serper" | "serpapi" | "reacher" | "zerobounce") || services::supported(id)
}

/// The slot whose connection answers a kind of question, and how the log names it.
pub fn slot(kind: &str) -> Option<(&'static str, &'static str)> {
    match kind {
        PLACES => Some(("search", "Places search")),
        WEB => Some(("search", "Web search")),
        EMAIL => Some(("verify", "Email check")),
        _ => services::KINDS
            .iter()
            .find(|(k, _, _)| *k == kind)
            .map(|(_, slot, name)| (*slot, *name)),
    }
}

/// Why a provider gave no answer. `http` is the status it refused with, so the portal can tell a bad key (401) from a
/// limit (429).
#[derive(Debug, Clone, PartialEq)]
pub struct Fault {
    pub http: Option<u16>,
    pub message: String,
}

impl From<String> for Fault {
    fn from(message: String) -> Self {
        Self {
            http: None,
            message,
        }
    }
}

/// The JSON body, or the provider's reason with its status.
pub async fn read(who: &str, req: crate::http::Req) -> Result<Value, Fault> {
    // Two of these providers take the key in the address, so an error must not show the address.
    let res = req
        .send()
        .await
        .map_err(|e| format!("{who} did not answer: {e}"))?;
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if status.is_success() && !body.is_null() {
        return Ok(body);
    }
    let code = status.as_u16();
    let why = provider_message(&body).unwrap_or_else(|| truncate(&text, 200));
    Err(Fault {
        http: (!status.is_success()).then_some(code),
        message: if status.is_success() {
            format!("{who} answered something unreadable.")
        } else {
            format!("{who} answered {code} {why}").trim_end().to_owned()
        },
    })
}

async fn serper(ctx: &Ctx, conn: &Conn, what: &str, body: Value) -> Result<Value, Fault> {
    read(
        "Serper",
        ctx.http
            .post(ctx.url(&format!("https://google.serper.dev/{what}")))
            .header("X-API-KEY", conn.secret("api_key"))
            .json(&body),
    )
    .await
}

/// SerpApi says "nothing found" as an `error`, with HTTP 200.
async fn serpapi(ctx: &Ctx, conn: &Conn, params: &[(&str, &str)]) -> Result<Value, Fault> {
    let v = read(
        "SerpApi",
        ctx.http
            .get(ctx.url("https://serpapi.com/search.json"))
            .query(params)
            .query(&[("api_key", conn.secret("api_key"))]),
    )
    .await?;
    match v["error"].as_str() {
        Some(e) if !e.contains("hasn't returned any results") => Err(Fault {
            http: None,
            message: format!("SerpApi answered: {}", truncate(e, 200)),
        }),
        _ => Ok(v),
    }
}

fn items(list: &Value, limit: usize, one: impl Fn(&Value) -> Value) -> Value {
    let found: Vec<Value> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["title"].as_str().is_some_and(|t| !t.trim().is_empty()))
        .take(limit)
        .map(one)
        .collect();
    json!({ "items": found })
}

fn page(p: &Value) -> Value {
    json!({ "title": p["title"], "link": p["link"], "snippet": p["snippet"] })
}

fn serper_place(p: &Value) -> Value {
    let url = p["cid"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| p["cid"].as_u64().map(|n| n.to_string()))
        .map(|c| format!("https://maps.google.com/?cid={c}"));
    json!({ "title": p["title"], "address": p["address"], "category": p["category"].as_str().or_else(|| p["type"].as_str()), "phoneNumber": p["phoneNumber"],
        "website": p["website"], "rating": p["rating"], "ratingCount": p["ratingCount"], "url": url,
        "lat": p["latitude"], "lng": p["longitude"] })
}

fn serpapi_place(p: &Value) -> Value {
    let url = p["place_id"]
        .as_str()
        .map(|id| format!("https://www.google.com/maps/place/?q=place_id:{id}"));
    // `type` is a word in a list of places and a list on a single one.
    let category = p["type"].as_str().or_else(|| p["type"][0].as_str());
    json!({ "title": p["title"], "address": p["address"], "category": category, "phoneNumber": p["phone"],
        "website": p["website"], "rating": p["rating"], "ratingCount": p["reviews"], "url": url,
        "lat": p["gps_coordinates"]["latitude"], "lng": p["gps_coordinates"]["longitude"] })
}

/// Reacher's answer (`is_reachable` safe, risky, invalid or unknown).
fn from_reacher(v: &Value) -> Value {
    let status = match v["is_reachable"].as_str() {
        Some("safe") => "valid",
        Some("risky") => "risky",
        Some("invalid") => "invalid",
        _ => "unknown",
    };
    let at = |p: &str| v.pointer(p).cloned().unwrap_or(Value::Null);
    json!({
        "status": status, "validFormat": at("/syntax/is_valid_syntax"), "hasMailServer": at("/mx/accepts_mail"),
        "canConnectSmtp": at("/smtp/can_connect_smtp"), "deliverable": at("/smtp/is_deliverable"),
        "catchAll": at("/smtp/is_catch_all"), "fullInbox": at("/smtp/has_full_inbox"), "disabled": at("/smtp/is_disabled"),
        "disposable": at("/misc/is_disposable"), "roleAccount": at("/misc/is_role_account"), "suggestion": at("/syntax/suggestion"),
    })
}

/// ZeroBounce's answer. What it does not say stays null: it never means "no".
fn from_zerobounce(v: &Value) -> Value {
    let (word, sub) = (
        v["status"].as_str().unwrap_or_default(),
        v["sub_status"].as_str().unwrap_or_default(),
    );
    let status = match word {
        "valid" => "valid",
        "invalid" => "invalid",
        "catch-all" | "spamtrap" | "abuse" | "do_not_mail" => "risky",
        _ => "unknown",
    };
    let deliverable = match word {
        "valid" => Some(true),
        "invalid" => Some(false),
        _ => None,
    };
    let yes = |is: bool| is.then_some(true);
    let mx = match &v["mx_found"] {
        Value::Bool(b) => Some(*b),
        Value::String(s) => s.parse::<bool>().ok(),
        _ => None,
    };
    json!({
        "status": status, "validFormat": sub != "failed_syntax_check", "hasMailServer": mx, "canConnectSmtp": null,
        "deliverable": deliverable, "catchAll": yes(word == "catch-all" || sub == "role_based_catch_all"),
        "fullInbox": yes(sub == "mailbox_quota_exceeded"), "disabled": null,
        "disposable": yes(sub == "disposable"), "roleAccount": yes(sub.starts_with("role_based")),
        "suggestion": v["did_you_mean"].as_str().filter(|s| !s.is_empty()),
    })
}

/// The map view both services take: the point, and the zoom at which about `metres` around it fill the map.
fn view(near: &Value) -> Result<String, Fault> {
    let n = |k: &str| near[k].as_f64().filter(|n| n.is_finite());
    let (Some(lat), Some(lng), Some(metres)) = (n("lat"), n("lng"), n("metres")) else {
        return Err("Say where to search.".to_owned().into());
    };
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lng) {
        return Err("Say where to search.".to_owned().into());
    }
    // A map 640 points wide shows 156 543 m a point at zoom 0 on the equator.
    let wide = 156_543.0 * lat.to_radians().cos() * 640.0;
    let zoom = (wide / (2.0 * metres.max(50.0)))
        .log2()
        .floor()
        .clamp(3.0, 20.0);
    Ok(format!("@{lat:.6},{lng:.6},{zoom:.0}z"))
}

/// Places around a point. The services rank by the map view and may answer with some beyond it.
pub async fn around(
    ctx: &Ctx,
    conn: &Conn,
    query: &str,
    limit: usize,
    near: &Value,
) -> Result<Value, Fault> {
    let (query, limit, ll) = (query.trim(), limit.clamp(1, 20), view(near)?);
    let page = near["page"].as_u64().unwrap_or(1).clamp(1, 5);
    if query.is_empty() {
        return Err("The question is empty.".to_owned().into());
    }
    match conn.provider.id.as_str() {
        "serper" => {
            let body = json!({ "q": query, "ll": ll, "page": page });
            let v = serper(ctx, conn, "maps", body).await?;
            Ok(items(&v["places"], limit, serper_place))
        }
        "serpapi" => {
            let start = ((page - 1) * 20).to_string();
            let params = [
                ("engine", "google_maps"),
                ("type", "search"),
                ("q", query),
                ("ll", &ll),
                ("start", &start),
            ];
            let v = serpapi(ctx, conn, &params).await?;
            Ok(items(&v["local_results"], limit, serpapi_place))
        }
        _ => Err(format!("{} does not answer this.", conn.provider.name).into()),
    }
}

/// Asks the connection one question.
pub async fn run(
    ctx: &Ctx,
    conn: &Conn,
    kind: &str,
    query: &str,
    limit: usize,
) -> Result<Value, Fault> {
    let query = query.trim();
    if query.is_empty() {
        return Err("The question is empty.".to_owned().into());
    }
    let limit = limit.clamp(1, 20);
    match (conn.provider.id.as_str(), kind) {
        ("serper", PLACES) => {
            let v = serper(ctx, conn, "places", json!({ "q": query })).await?;
            Ok(items(&v["places"], limit, serper_place))
        }
        ("serper", WEB) => {
            let v = serper(ctx, conn, "search", json!({ "q": query, "num": limit })).await?;
            Ok(items(&v["organic"], limit, page))
        }
        ("serpapi", PLACES) => {
            let v = serpapi(
                ctx,
                conn,
                &[("engine", "google_maps"), ("type", "search"), ("q", query)],
            )
            .await?;
            // One exact match comes back alone, as `place_results`.
            let one = json!([v["place_results"]]);
            let list = if v["local_results"].is_array() {
                &v["local_results"]
            } else {
                &one
            };
            Ok(items(list, limit, serpapi_place))
        }
        ("serpapi", WEB) => {
            let num = limit.to_string();
            let v = serpapi(
                ctx,
                conn,
                &[("engine", "google"), ("q", query), ("num", &num)],
            )
            .await?;
            Ok(items(&v["organic_results"], limit, page))
        }
        ("reacher", EMAIL) => Ok(from_reacher(&reacher(ctx, conn, query).await?)),
        ("zerobounce", EMAIL) => {
            let v = read(
                "ZeroBounce",
                ctx.http
                    .get(ctx.url("https://api.zerobounce.net/v2/validate"))
                    .query(&[
                        ("api_key", conn.secret("api_key").as_str()),
                        ("email", query),
                        ("ip_address", ""),
                    ]),
            )
            .await?;
            // A wrong key or an empty balance is said in a 200.
            if let Some(e) = v["error"].as_str() {
                return Err(Fault {
                    http: Some(401),
                    message: format!("ZeroBounce answered: {}", truncate(e, 200)),
                });
            }
            Ok(from_zerobounce(&v))
        }
        _ if services::KINDS.iter().any(|(k, _, _)| *k == kind) => {
            services::run(ctx, conn, kind, query, limit).await
        }
        _ => Err(format!("{} does not answer this.", conn.provider.name).into()),
    }
}

async fn reacher(ctx: &Ctx, conn: &Conn, email: &str) -> Result<Value, Fault> {
    let v = read(
        "Reacher",
        ctx.http
            .post(ctx.url("https://api.reacher.email/v1/check_email"))
            .header("Authorization", conn.secret("api_key"))
            .json(&json!({ "to_email": email })),
    )
    .await?;
    if v["is_reachable"].is_string() {
        Ok(v)
    } else {
        Err("Reacher answered something unreadable.".to_owned().into())
    }
}

fn count(v: &Value) -> Option<String> {
    v.as_i64()
        .map(|n| n.to_string())
        .or_else(|| v.as_str().map(str::to_owned))
}

/// Proof that the key works: the account's balance, which is free to read. Reacher has no such call, so its test
/// checks one address.
pub async fn test(ctx: &Ctx, conn: &Conn) -> Result<String, String> {
    let key = conn.secret("api_key");
    let left = match conn.provider.id.as_str() {
        "serper" => {
            let req = ctx
                .http
                .get(ctx.url("https://google.serper.dev/account"))
                .header("X-API-KEY", key);
            read("Serper", req)
                .await
                .map(|v| count(&v["balance"]).map(|n| format!("{n} credits left")))
        }
        "serpapi" => {
            let req = ctx
                .http
                .get(ctx.url("https://serpapi.com/account.json"))
                .query(&[("api_key", key)]);
            read("SerpApi", req)
                .await
                .map(|v| count(&v["total_searches_left"]).map(|n| format!("{n} searches left")))
        }
        "reacher" => {
            reacher(ctx, conn, "support@reacher.email")
                .await
                .map_err(|e| e.message)?;
            return Ok("The key works: one address was checked.".into());
        }
        "zerobounce" => {
            let req = ctx
                .http
                .get(ctx.url("https://api.zerobounce.net/v2/getcredits"))
                .query(&[("api_key", key)]);
            let v = read("ZeroBounce", req).await.map_err(|e| e.message)?;
            // -1 is how ZeroBounce says the key is wrong.
            match count(&v["Credits"]).as_deref() {
                None | Some("-1") => return Err("ZeroBounce does not know this API key.".into()),
                Some(n) => Ok(Some(format!("{n} credits left"))),
            }
        }
        other => return Err(format!("{other} is not a lookup provider here.")),
    }
    .map_err(|e| e.message)?;
    Ok(left.map_or_else(
        || "The key works.".into(),
        |l| format!("The key works: {l}."),
    ))
}
