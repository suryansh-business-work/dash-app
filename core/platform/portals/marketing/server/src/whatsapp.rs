//! WhatsApp templates and message prices as Integrations knows them, kept here as its events tell them: to pick a
//! template instead of typing its name, to stop a message its template does not fit, and to say what a campaign costs
//! before it goes out. A price of the organization's own stands in while Integrations has none.

use crate::campaign_engine::{people, recipients};
use crate::campaigns::in_group;
use crate::common::{fields, keep_settings, live, manager, refuse, settings, viewer};
use crate::util::{day_key, now_ms, parse_instant, round2, text};
use crate::wa_buttons::{self, Button};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// What Integrations said last about each template and price, one document each.
pub const MIRROR: &str = "_whatsapp_mirror";
const TEMPLATES: &str = "templates";
const RATES: &str = "message-rates";
/// The AI models with their prices, kept the same way.
pub const MODELS: &str = "ai-models";
const KINDS: [&str; 3] = [TEMPLATES, RATES, MODELS];
/// What the picker and the preview need of a template.
const SHOWN: [&str; 12] = [
    "name",
    "templateId",
    "language",
    "category",
    "status",
    "reason",
    "header",
    "body",
    "footer",
    "variables",
    "variableNames",
    "connectionName",
];

pub fn bindings() -> [String; 3] {
    KINDS.map(|m| format!("integrations.{m}.#"))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/whatsapp/templates", get(templates_route))
        .route(
            "/o/{org}/whatsapp/price",
            get(price_route).put(save_price_route),
        )
        .route(
            "/o/{org}/whatsapp/media",
            get(media_route).put(save_media_route),
        )
        .route("/o/{org}/campaigns/{id}/cost", get(cost_route))
}

// ---- What Integrations says ----

/// Keeps the newest word on a template or a price; an event that comes late changes nothing.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let mut parts = ev.kind.split('.').skip(1);
    let (Some(kind), Some(action)) = (parts.next(), parts.next()) else {
        return Ok(());
    };
    let Some(id) = ev.data["id"].as_str().filter(|_| KINDS.contains(&kind)) else {
        return Ok(());
    };
    let key = format!("{}:{kind}:{id}", ev.org_id);
    let at = parse_instant(&ev.occurred_at).unwrap_or_else(now_ms);
    let coll = records.db.collection::<Document>(MIRROR);
    let newer = coll
        .find_one(doc! { "_id": &key, "at": { "$gt": at } })
        .await?;
    if newer.is_some() {
        return Ok(());
    }
    let gone = action == "deleted";
    let values = ev.data["values"].as_object().cloned().unwrap_or_default();
    let values = mongodb::bson::to_bson(&values).map_err(|e| ApiError::internal(&e))?;
    let d = doc! { "orgId": &ev.org_id, "kind": kind, "id": id, "at": at, "gone": gone, "values": values };
    coll.replace_one(doc! { "_id": &key }, d)
        .upsert(true)
        .await?;
    Ok(())
}

pub async fn mirrored(
    records: &Records,
    org: &str,
    kind: &str,
) -> ApiResult<Vec<(String, Map<String, Value>)>> {
    let docs: Vec<Document> = records
        .db
        .collection::<Document>(MIRROR)
        .find(doc! { "orgId": org, "kind": kind, "gone": false })
        .sort(doc! { "values.name": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .into_iter()
        .filter_map(|d| {
            let values = mongodb::bson::from_document(d.get_document("values").ok()?.clone());
            Some((d.get_str("id").ok()?.to_owned(), values.ok()?))
        })
        .collect())
}

// ---- Templates ----

/// The templates of the provider, by name.
pub async fn templates(records: &Records, org: &str, origin: &str) -> ApiResult<Value> {
    let base = wa_buttons::base(origin, org);
    let items: Vec<Value> = mirrored(records, org, TEMPLATES)
        .await?
        .into_iter()
        .map(|(id, v)| {
            let mut t: Map<String, Value> = SHOWN
                .iter()
                .map(|k| ((*k).to_owned(), v.get(*k).cloned().unwrap_or_default()))
                .collect();
            t.insert("id".into(), json!(id));
            t.insert("links".into(), json!(wa_buttons::read(&v, &base)));
            Value::Object(t)
        })
        .collect();
    // What a button of a new template opens, so that every person gets a tracked address.
    Ok(json!({ "items": items, "buttonBase": format!("{base}{{{{1}}}}") }))
}

/// The link buttons of the template a message names.
pub async fn buttons(
    records: &Records,
    org: &str,
    origin: &str,
    template: &str,
) -> ApiResult<Vec<Button>> {
    let known = named(records, org, template).await?;
    let base = wa_buttons::base(origin, org);
    Ok(known
        .first()
        .map(|t| wa_buttons::read(t, &base))
        .unwrap_or_default())
}

/// A template by the name or the provider's id a message gives, each language it exists in.
async fn named(records: &Records, org: &str, name: &str) -> ApiResult<Vec<Map<String, Value>>> {
    let is = |v: &Map<String, Value>, k: &str| text(v, k).is_some_and(|t| t == name.trim());
    Ok(mirrored(records, org, TEMPLATES)
        .await?
        .into_iter()
        .map(|(_, v)| v)
        .filter(|v| is(v, "name") || is(v, "templateId"))
        .collect())
}

/// Why a message cannot go out with this template, as far as Integrations told; None when it can, or when the
/// template is not known here.
pub async fn problem(
    records: &Records,
    org: &str,
    name: &str,
    values: usize,
) -> ApiResult<Option<String>> {
    let known = named(records, org, name).await?;
    if known.is_empty() {
        return Ok(None);
    }
    let Some(t) = known
        .iter()
        .find(|t| text(t, "status").as_deref() == Some("approved"))
    else {
        return Ok(Some(format!(
            "WhatsApp has not approved the template “{name}”"
        )));
    };
    let needed = t.get("variables").and_then(Value::as_f64);
    #[allow(clippy::cast_precision_loss)]
    let given = values as f64;
    Ok(needed.filter(|n| (n - given).abs() > 0.5).map(|n| {
        format!("The template “{name}” needs {n} values, and this message gives {values}")
    }))
}

/// What a template starts with when a message brings nothing of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Media {
    /// The https address of a picture; empty for none.
    pub image: String,
    /// The https address of a video; empty for none.
    pub video: String,
    /// The https address of a PDF; empty for none.
    pub document: String,
}

impl Media {
    fn of(&self, header: &str) -> Option<(&'static str, &str)> {
        match header {
            "image" => Some(("a picture", &self.image)),
            "video" => Some(("a video", &self.video)),
            "document" => Some(("a document", &self.document)),
            _ => None,
        }
    }
}

/// The picture, video or document a message with this template carries: its own, else the organization's usual one.
/// None for a template without one; the reason it cannot go out when one is missing.
pub async fn media(
    records: &Records,
    org: &str,
    template: &str,
    own: Option<String>,
) -> ApiResult<Result<Option<String>, String>> {
    let known = named(records, org, template).await?;
    if known.is_empty() {
        return Ok(Ok(own));
    }
    let header = known.first().and_then(|t| text(t, "header"));
    let usual: Media = settings(records, org, "whatsapp-media").await?;
    Ok(match usual.of(header.as_deref().unwrap_or_default()) {
        Some(_) if own.is_some() => Ok(own),
        Some((what, "")) => Err(format!(
            "The template “{template}” starts with {what}. Add one, or save a usual one in the campaign settings"
        )),
        Some((_, url)) => Ok(Some(url.to_owned())),
        None => Ok(None),
    })
}

/// Saves the usual header media; each address must be one WhatsApp can fetch.
pub async fn save_media(records: &Records, org: &str, m: Media, by: &str) -> ApiResult<Media> {
    let m = Media {
        image: m.image.trim().to_owned(),
        video: m.video.trim().to_owned(),
        document: m.document.trim().to_owned(),
    };
    let bad: Vec<(&str, &str)> = [
        ("image", &m.image),
        ("video", &m.video),
        ("document", &m.document),
    ]
    .into_iter()
    .filter(|(_, u)| !(u.is_empty() || u.starts_with("https://") && crate::website::web_link(u)))
    .map(|(k, _)| (k, "Enter an address that starts with https://"))
    .collect();
    if !bad.is_empty() {
        return Err(fields(&bad));
    }
    keep_settings(records, org, "whatsapp-media", &m, by).await?;
    Ok(m)
}

async fn media_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Media>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(settings(&st.records, &org, "whatsapp-media").await?))
}

async fn save_media_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(m): Json<Media>,
) -> ApiResult<Json<Media>> {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(save_media(&st.records, &org, m, &who.email).await?))
}

async fn templates_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(
        templates(&st.records, &org, &st.cfg.public_origin).await?,
    ))
}

// ---- Prices ----

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Price {
    /// What one message costs when Integrations has no price that fits; none: not known.
    pub price: Option<f64>,
}

async fn price_json(records: &Records, org: &str) -> ApiResult<Value> {
    let own: Price = settings(records, org, "whatsapp").await?;
    let known = mirrored(records, org, RATES).await?.len();
    Ok(json!({ "price": own.price, "known": known }))
}

async fn price_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(price_json(&st.records, &org).await?))
}

pub async fn save_price(records: &Records, org: &str, p: &Price, by: &str) -> ApiResult<Value> {
    if p.price.is_some_and(|n| !(0.0..=10_000.0).contains(&n)) {
        return Err(fields(&[("price", "Enter a price from 0 to 10,000")]));
    }
    keep_settings(records, org, "whatsapp", p, by).await?;
    price_json(records, org).await
}

async fn save_price_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Price>,
) -> ApiResult<Json<Value>> {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(save_price(&st.records, &org, &p, &who.email).await?))
}

/// The digits of a number written with its country code; None for one without it, whose country is not known.
fn international(phone: &str) -> Option<String> {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    if phone.trim_start().starts_with('+') {
        return Some(digits);
    }
    if let Some(d) = digits.strip_prefix("00") {
        return Some(d.to_owned());
    }
    (digits.len() > 10 && !digits.starts_with('0')).then_some(digits)
}

struct Rate {
    category: String,
    code: String,
    price: f64,
    from: String,
}

/// The price for a number: the longest fitting country code wins, then the newest price in force on `today`.
fn rate_for<'a>(
    rates: &'a [Rate],
    category: &str,
    phone: Option<&str>,
    today: &str,
) -> Option<&'a Rate> {
    rates
        .iter()
        .filter(|r| r.category == category && r.from.as_str() <= today)
        .filter(|r| r.code.is_empty() || phone.is_some_and(|p| p.starts_with(&r.code)))
        .max_by(|a, b| (a.code.len(), &a.from).cmp(&(b.code.len(), &b.from)))
}

/// What a WhatsApp campaign costs: an estimate for the people it reaches now, or, once launched, for the messages
/// that went out.
pub async fn cost(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let c = live(records, org, "campaigns", id).await?;
    if text(&c.values, "channel").as_deref() != Some("whatsapp") {
        return Err(refuse("Only WhatsApp messages have a price here."));
    }
    let launched = text(&c.values, "preparedAt").is_some();
    let phones: Vec<String> = if launched {
        recipients(records, org, id)
            .await?
            .iter()
            .filter(|r| in_group(&r.values, "reached"))
            .filter_map(|r| text(&r.values, "phone"))
            .collect()
    } else {
        people(records, org, &c, now_ms())
            .await?
            .iter()
            .filter(|(_, why)| why.is_none())
            .filter_map(|(p, _)| text(&p.values, "phone"))
            .collect()
    };
    let name = text(&c.values, "template").unwrap_or_default();
    let category = named(records, org, &name)
        .await?
        .first()
        .and_then(|t| text(t, "category"))
        .filter(|c| c != "other")
        .unwrap_or_else(|| "marketing".into());
    let rates: Vec<Rate> = mirrored(records, org, RATES)
        .await?
        .into_iter()
        .filter_map(|(_, v)| {
            let code = text(&v, "countryCode").unwrap_or_default();
            Some(Rate {
                category: text(&v, "category")?,
                code: code.chars().filter(char::is_ascii_digit).collect(),
                price: v.get("price")?.as_f64()?,
                from: text(&v, "validFrom").unwrap_or_default(),
            })
        })
        .collect();
    let own: Price = settings(records, org, "whatsapp").await?;
    let today = day_key(now_ms(), 0);
    // Country code of the price and the price itself in ten-thousandths, with the messages that cost it.
    let mut groups: BTreeMap<(String, String), (f64, i64)> = BTreeMap::new();
    let mut unpriced = 0_i64;
    for p in &phones {
        let number = international(p);
        let found = rate_for(&rates, &category, number.as_deref(), &today);
        let Some((code, price)) = found
            .map(|r| (r.code.clone(), r.price))
            .or_else(|| own.price.map(|p| ("own".to_owned(), p)))
        else {
            unpriced += 1;
            continue;
        };
        let g = groups
            .entry((code, format!("{price:012.4}")))
            .or_insert((price, 0));
        g.1 += 1;
    }
    #[allow(clippy::cast_precision_loss)]
    let lines: Vec<Value> = groups
        .iter()
        .map(|((code, _), (price, n))| {
            json!({ "code": code, "price": price, "messages": n, "amount": round2(price * *n as f64) })
        })
        .collect();
    let amount: f64 = lines.iter().filter_map(|l| l["amount"].as_f64()).sum();
    Ok(json!({
        "messages": phones.len(), "category": category, "amount": round2(amount), "unpriced": unpriced,
        "lines": lines, "sent": launched,
    }))
}

async fn cost_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(cost(&st.records, &org, &id).await?))
}

// ---- MCP ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct CostArgs {
    /// The id of a WhatsApp campaign (a `campaigns` record).
    campaign_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PriceArgs {
    /// In the organization's currency; left out: not known.
    #[serde(default)]
    price: Option<f64>,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_whatsapp_templates",
            "The WhatsApp templates of the provider for campaigns and sequences: name, language, kind, whether they are approved, their text, how many values they need and their link buttons (`links`: a `personal` one needs a line in `buttonLinks` of the campaign; with `ours` that line is the page to open, and each person's clicks are counted).",
            |c: ToolCall, _: NoArgs| async move {
                templates(&c.state.records, &c.org, &c.state.cfg.public_origin).await
            },
        ),
        McpTool::read(
            "estimate_campaign_cost",
            "What a WhatsApp campaign costs for the people it reaches now, or for the messages sent once it was launched, per country code. `unpriced` counts messages without a known price: say so.",
            |c: ToolCall, a: CostArgs| async move {
                cost(&c.state.records, &c.org, &a.campaign_id).await
            },
        ),
        McpTool::read(
            "get_whatsapp_default_media",
            "The picture, video and document a WhatsApp template starts with when a message brings none of its own.",
            |c: ToolCall, _: NoArgs| async move {
                settings::<Media>(&c.state.records, &c.org, "whatsapp-media").await
            },
        ),
        McpTool::write(
            "set_whatsapp_default_media",
            "Replaces the picture, video and document that WhatsApp templates start with when a message brings none of its own. Read them with get_whatsapp_default_media first.",
            |c: ToolCall, m: Media| async move {
                save_media(&c.state.records, &c.org, m, &c.actor.email).await
            },
        ),
        McpTool::write(
            "set_whatsapp_price",
            "Sets the price of one WhatsApp message that estimates use when Integrations has no price for a country.",
            |c: ToolCall, a: PriceArgs| async move {
                let p = Price { price: a.price };
                save_price(&c.state.records, &c.org, &p, &c.actor.email).await
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ORG, World, world};
    use axum::http::{Method, StatusCode};

    async fn say(w: &World, kind: &str, id: &str, at: &str, values: Value) {
        let data =
            json!({ "id": id, "title": "x", "values": values, "changed": [], "source": null });
        let mut ev = Envelope::new(kind, "integrations", ORG, "x@example.com", 0, data);
        ev.occurred_at = at.into();
        w.h.send(ev).await;
    }

    fn template(status: &str) -> Value {
        json!({
            "name": "spring", "templateId": "t-9", "language": "en", "category": "utility", "status": status,
            "body": "Hi {{1}}", "variables": 1, "buttons": "[]",
        })
    }

    const T1: &str = "2026-12-01T10:00:00Z";
    const T2: &str = "2026-12-02T10:00:00Z";

    #[test]
    fn reads_the_country_of_a_number() {
        assert_eq!(
            international("+91 98765 43210").as_deref(),
            Some("919876543210")
        );
        assert_eq!(international("0044 20 7946").as_deref(), Some("44207946"));
        assert_eq!(
            international("919876543210").as_deref(),
            Some("919876543210")
        );
        assert_eq!(international("98765 43210"), None);
        assert_eq!(international("098765 43210"), None);
    }

    #[tokio::test]
    async fn templates_follow_integrations() {
        let w = world().await;
        let up = "integrations.templates.updated";
        say(&w, up, "t1", T2, template("approved")).await;
        // An older word that comes late, and an event without an id.
        say(&w, up, "t1", T1, template("pending")).await;
        w.h.send(Envelope::new(
            up,
            "integrations",
            ORG,
            "x@example.com",
            0,
            json!({}),
        ))
        .await;
        let path = "/whatsapp/templates";
        let v = w.ok(&w.member, Method::GET, path, None).await;
        assert_eq!(v["items"].as_array().unwrap().len(), 1);
        assert_eq!(v["items"][0]["status"], "approved");
        assert_eq!(v["items"][0]["id"], "t1");
        assert!(v["items"][0].get("buttons").is_none());

        let r = &w.h.records;
        assert_eq!(problem(r, ORG, "spring", 1).await.unwrap(), None);
        assert_eq!(problem(r, ORG, "t-9", 1).await.unwrap(), None);
        assert_eq!(problem(r, ORG, "other", 4).await.unwrap(), None);
        let p = problem(r, ORG, "spring", 0).await.unwrap().unwrap();
        assert!(
            p.ends_with("needs 1 values, and this message gives 0"),
            "{p}"
        );
        say(&w, up, "t1", "2026-12-03T10:00:00Z", template("paused")).await;
        let p = problem(r, ORG, "spring", 1).await.unwrap().unwrap();
        assert!(p.contains("has not approved"), "{p}");
        let gone = "integrations.templates.deleted";
        say(&w, gone, "t1", "2026-12-04T10:00:00Z", json!({})).await;
        let v = w.ok(&w.member, Method::GET, path, None).await;
        assert_eq!(v["items"], json!([]));
        w.h.drop().await;
    }

    #[tokio::test]
    async fn a_sequence_and_a_campaign_need_a_template_that_fits() {
        let w = world().await;
        say(
            &w,
            "integrations.templates.updated",
            "t1",
            T1,
            template("rejected"),
        )
        .await;
        let steps = r#"[{"kind":"email","subject":"Hi","body":"Hello"},{"kind":"whatsapp","template":"spring","params":["Asha"]}]"#;
        let seq = json!({ "name": "Welcome", "steps": steps, "dailyLimit": 50, "quietStart": 21, "quietEnd": 9, "active": false });
        let s = w.seed("sequences", seq).await;
        let path = format!("/sequences/{s}/switch");
        let on = Some(json!({ "active": true }));
        let no = StatusCode::UNPROCESSABLE_ENTITY;
        let e = w
            .refused(&w.owner, Method::POST, &path, on.clone(), no)
            .await;
        assert!(e["error"].as_str().unwrap().starts_with("Step 2: "), "{e}");

        let (list, _) = w.audience().await;
        let c = json!({ "name": "S", "channel": "whatsapp", "audience": list, "template": "spring", "params": "Hi", "status": "planned" });
        let c = w.seed("campaigns", c).await;
        let launch = format!("/campaigns/{c}/do/launch");
        let e = w.refused(&w.owner, Method::POST, &launch, None, no).await;
        assert!(
            e["fields"]["template"]
                .as_str()
                .unwrap()
                .contains("approved"),
            "{e}"
        );
        say(
            &w,
            "integrations.templates.updated",
            "t1",
            T2,
            template("approved"),
        )
        .await;
        w.ok(&w.owner, Method::POST, &launch, None).await;
        w.ok(&w.owner, Method::POST, &path, on).await;
        w.h.drop().await;
    }

    #[tokio::test]
    async fn a_template_starts_with_its_own_or_the_usual_media() {
        let w = world().await;
        let (no, path) = (StatusCode::UNPROCESSABLE_ENTITY, "/whatsapp/media");
        for (id, name, header) in [
            ("t1", "spring", "image"),
            ("t2", "plain", "text"),
            ("t3", "movie", "video"),
        ] {
            let mut t = template("approved");
            (t["name"], t["header"]) = (json!(name), json!(header));
            say(&w, "integrations.templates.updated", id, T1, t).await;
        }
        let r = &w.h.records;
        let own = || Some("https://x.example.com/mine.png".to_owned());
        assert_eq!(media(r, ORG, "unknown", own()).await.unwrap(), Ok(own()));
        assert_eq!(media(r, ORG, "plain", own()).await.unwrap(), Ok(None));
        assert_eq!(media(r, ORG, "spring", own()).await.unwrap(), Ok(own()));

        let (list, people) = w.audience().await;
        w.no_quiet(json!({})).await;
        let c = json!({ "name": "S", "channel": "whatsapp", "audience": list, "template": "spring", "params": "Hi", "status": "planned" });
        let c = w.seed("campaigns", c).await;
        let launch = format!("/campaigns/{c}/do/launch");
        let e = w.refused(&w.owner, Method::POST, &launch, None, no).await;
        let why = e["fields"]["mediaUrl"].as_str().unwrap();
        assert!(why.contains("starts with a picture"), "{why}");

        let url = "https://x.example.com/usual.png";
        let body = |image: &str| Some(json!({ "image": image, "document": "" }));
        w.refused(
            &w.member,
            Method::PUT,
            path,
            body(url),
            StatusCode::FORBIDDEN,
        )
        .await;
        w.refused(
            &w.owner,
            Method::PUT,
            path,
            body("http://x.example.com/a.png"),
            no,
        )
        .await;
        w.ok(&w.owner, Method::PUT, path, body(url)).await;
        let v = w.ok(&w.member, Method::GET, path, None).await;
        assert_eq!((&v["image"], &v["video"]), (&json!(url), &json!("")));
        w.ok(&w.owner, Method::POST, &launch, None).await;
        w.pass(now_ms()).await;
        let (_, asha) = w.got(&c, &people[0]).await;
        let task = w.values("tasks", asha["task"].as_str().unwrap()).await;
        assert_eq!(task["mediaUrl"], url);

        let steps = r#"[{"kind":"whatsapp","template":"movie","params":["Asha"]}]"#;
        let seq = json!({ "name": "Welcome", "steps": steps, "dailyLimit": 50, "quietStart": 21, "quietEnd": 9, "active": false });
        let s = w.seed("sequences", seq).await;
        let path = format!("/sequences/{s}/switch");
        let on = Some(json!({ "active": true }));
        let e = w
            .refused(&w.owner, Method::POST, &path, on.clone(), no)
            .await;
        assert!(e["error"].as_str().unwrap().contains("a video"), "{e}");
        let mut mcp = w.h.mcp().await;
        let args =
            json!({ "org": ORG, "reason": "our film", "video": "https://x.example.com/a.mp4" });
        mcp.call("set_whatsapp_default_media", args).await.unwrap();
        w.ok(&w.owner, Method::POST, &path, on).await;
        let v = mcp.call("get_whatsapp_default_media", json!({ "org": ORG }));
        assert_eq!(v.await.unwrap()["image"], "");
        w.h.drop().await;
    }

    #[tokio::test]
    async fn a_campaign_says_what_it_costs() {
        let w = world().await;
        let (list, _) = w.audience().await;
        for c in [
            json!({ "name": "Uma", "phone": "+1 415 555 0100" }),
            json!({ "name": "Vic", "phone": "98765 11111" }),
        ] {
            w.seed("contacts", c).await;
        }
        let c = json!({ "name": "S", "channel": "whatsapp", "audience": list, "template": "spring", "params": "Hi", "status": "planned" });
        let c = w.seed("campaigns", c).await;
        let path = format!("/campaigns/{c}/cost");
        let v = w.ok(&w.member, Method::GET, &path, None).await;
        assert_eq!(
            (&v["messages"], &v["unpriced"], &v["sent"]),
            (&json!(3), &json!(3), &json!(false))
        );
        assert_eq!(v["category"], "marketing");

        let created = "integrations.message-rates.created";
        for (id, code, price, from) in [
            ("r1", "91", 0.8, "2026-01-01"),
            ("r2", "+91", 0.9, "2026-06-01"),
            ("r3", "9", 5.0, ""),
            ("r4", "91", 7.0, "2999-01-01"),
        ] {
            let rate = json!({ "name": id, "category": "marketing", "countryCode": code, "price": price, "validFrom": from });
            say(&w, created, id, T1, rate).await;
        }
        let no = StatusCode::FORBIDDEN;
        let put = |n: Value| Some(json!({ "price": n }));
        w.refused(&w.member, Method::PUT, "/whatsapp/price", put(json!(1)), no)
            .await;
        let bad = StatusCode::UNPROCESSABLE_ENTITY;
        w.refused(
            &w.owner,
            Method::PUT,
            "/whatsapp/price",
            put(json!(-1)),
            bad,
        )
        .await;
        w.ok(&w.owner, Method::PUT, "/whatsapp/price", put(json!(2)))
            .await;
        let p = w.ok(&w.member, Method::GET, "/whatsapp/price", None).await;
        assert_eq!(p, json!({ "price": 2.0, "known": 4 }));
        let v = w.ok(&w.member, Method::GET, &path, None).await;
        assert_eq!(v["amount"], json!(4.9));
        assert_eq!(
            v["lines"][0],
            json!({ "code": "91", "price": 0.9, "messages": 1, "amount": 0.9 })
        );
        assert_eq!(
            v["lines"][1],
            json!({ "code": "own", "price": 2.0, "messages": 2, "amount": 4.0 })
        );

        w.no_quiet(json!({})).await;
        let launch = format!("/campaigns/{c}/do/launch");
        w.ok(&w.owner, Method::POST, &launch, None).await;
        w.pass(now_ms()).await;
        let v = w.ok(&w.member, Method::GET, &path, None).await;
        assert_eq!((&v["sent"], &v["messages"]), (&json!(true), &json!(0)));

        let mail = w.email(&list).await;
        let mail = format!("/campaigns/{mail}/cost");
        w.refused(&w.owner, Method::GET, &mail, None, bad).await;

        let mut mcp = w.h.mcp().await;
        let args = json!({ "org": ORG, "campaign_id": c });
        let v = mcp.call("estimate_campaign_cost", args).await.unwrap();
        assert_eq!(v["sent"], true);
        let v = mcp
            .call("list_whatsapp_templates", json!({ "org": ORG }))
            .await;
        assert_eq!(v.unwrap()["items"], json!([]));
        let args = json!({ "org": ORG, "reason": "new price list" });
        let v = mcp.call("set_whatsapp_price", args).await.unwrap();
        assert_eq!(v["price"], Value::Null);
        w.h.drop().await;
    }
}
