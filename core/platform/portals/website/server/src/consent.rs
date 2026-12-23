//! What a visitor allows. A site that asks (its setting `consentBanner`) shows Accept all, Reject all and Customise:
//! analytics and marketing are off until the visitor says otherwise, a "Privacy choices" link at the foot of the page
//! opens the choice again, and the choice is one cookie (`cms_consent`) that the site's subdomains share when the site
//! names a parent domain. Each choice is also written down, without a name, address or browser: only a random id
//! that the visitor's own cookie holds, the site, what was allowed and when. A script the site marks
//! `type="text/plain" data-consent="analytics"` (or `marketing`) starts only after that is allowed, and the counts of a
//! banner are kept only for visitors who allowed analytics.

use crate::public::{limit, open_org, site_by_key};
use crate::routes::{self, internal, member, merge, view};
use crate::rules::{self, Errors, Part, text};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mail::escape;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::ratelimit::Limit;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

pub const CSS: &str = include_str!("consent.css");
pub const JS: &str = include_str!("consent.js");

const RECORDS: &str = "_consents";
const DAY_MS: i64 = 24 * 3_600_000;
/// How long a record of a choice is kept: three years.
const KEEP_DAYS: i64 = 3 * 365;
const SHOWN_DAYS: i64 = 30;
const DAYS_MAX: i64 = 400;
/// A visitor answers once or twice; this is only against floods.
const LIMIT: Limit = Limit::per_minute(20, 2_000);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/consent", get(summary))
        .route("/o/{org}/consent/sites/{id}", put(save_site))
}

pub fn public_routes() -> Router<AppState> {
    Router::new().route("/public/o/{org}/consent", post(record))
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let records = db.collection::<Document>(RECORDS);
    let gone = IndexOptions::builder().expire_after(Duration::from_secs(0));
    records
        .create_index(
            IndexModel::builder()
                .keys(doc! { "expireAt": 1 })
                .options(gone.build())
                .build(),
        )
        .await?;
    records
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "at": -1 })
                .build(),
        )
        .await?;
    Ok(())
}

// ---- A site's settings ----

/// Whether the site asks its visitors. A site made before this existed does not, until its owner turns it on.
pub fn asks(site: &RecordView) -> bool {
    rules::flag(&site.values, "consentBanner")
}

/// What is wrong with the consent settings of a site's values.
pub fn problems(values: &Map<String, Value>) -> Errors {
    let mut e = Errors::new();
    if let Some(to) = text(values, "consentPolicyUrl")
        && (to.chars().count() > 1000 || !rules::is_nav_url(&to))
    {
        let help = "Use a page of the site like /privacy, or a full web address.";
        e.insert("consentPolicyUrl".into(), help.into());
    }
    if let Some(domain) = text(values, "consentCookieDomain")
        && !rules::is_domain(&rules::clean_domain(&domain))
    {
        let help = "Use a domain like example.com.";
        e.insert("consentCookieDomain".into(), help.into());
    }
    e
}

/// The choice box, its link at the foot of the page, and what runs them, added to a page of a site that asks.
pub fn add(part: &mut Part, org: &str, site: &RecordView) {
    if !asks(site) {
        return;
    }
    let v = &site.values;
    let attr = |key: &str| escape(&text(v, key).unwrap_or_default());
    let domain = escape(&rules::clean_domain(
        &text(v, "consentCookieDomain").unwrap_or_default(),
    ));
    let key = escape(&text(v, "key").unwrap_or_default());
    let api = format!("{}/api/public/o/{org}", portal_url("website"));
    part.html.push_str(&format!(
        "<div class=\"cms-privacy\" data-cms-consent=\"{key}\" data-cms-api=\"{api}\" data-cms-policy=\"{}\" data-cms-domain=\"{domain}\" data-cms-message=\"{}\"><button type=\"button\" data-consent-open>Privacy choices</button></div>",
        attr("consentPolicyUrl"),
        attr("consentMessage"),
    ));
    part.css = format!("{CSS}\n{}", part.css);
    // Before the page's own script, so a script it starts later finds the choice.
    part.js = format!("{JS}\n{}", part.js);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SiteBody {
    enabled: bool,
    #[serde(default)]
    policy_url: String,
    #[serde(default)]
    cookie_domain: String,
    #[serde(default)]
    message: String,
}

/// `PUT consent/sites/{id}`: whether a site asks, and its link, shared domain and words.
async fn save_site(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<SiteBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let site = change(&state.records, &org, &id, &body, &user.email).await?;
    Ok(Json(view(&site)))
}

async fn change(
    records: &Records,
    org: &str,
    id: &str,
    b: &SiteBody,
    by: &str,
) -> ApiResult<RecordView> {
    routes::live(records, org, "sites", id, "Site not found").await?;
    let mut set = Map::new();
    set.insert("consentBanner".into(), json!(b.enabled));
    for (key, value) in [
        ("consentPolicyUrl", b.policy_url.trim().to_owned()),
        ("consentCookieDomain", rules::clean_domain(&b.cookie_domain)),
        ("consentMessage", b.message.trim().to_owned()),
    ] {
        set.insert(key.into(), json!(value));
    }
    let e = problems(&set);
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    if b.message.trim().chars().count() > 400 {
        let help = "The words can be 400 characters at most.";
        return Err(ApiError::invalid(
            [("message".to_owned(), help.to_owned())].into(),
        ));
    }
    merge(records, org, "sites", id, set, by).await
}

// ---- What visitors chose ----

fn token_ok(id: &str) -> bool {
    (8..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Choice {
    site: String,
    id: String,
    choice: String,
    #[serde(default)]
    analytics: bool,
    #[serde(default)]
    marketing: bool,
}

/// `POST consent`: a visitor made a choice. It keeps the random id of the visitor's own cookie, the site, the choice,
/// what was allowed and when, and nothing that says who the visitor is: no address, no browser, no page.
async fn record(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Choice>,
) -> ApiResult<Json<Value>> {
    limit(&state, &headers, "website-consent", &org, LIMIT)?;
    let records = &state.records;
    open_org(records, &org).await?;
    let site = site_by_key(records, &org, b.site.trim())
        .await
        .map_err(|_| ApiError::not_found("No such site."))?;
    if !asks(&site) {
        return Err(ApiError::not_found("This site does not ask."));
    }
    let bad = |field: &str, message: &str| {
        ApiError::invalid([(field.to_owned(), message.to_owned())].into())
    };
    if !token_ok(&b.id) {
        return Err(bad("id", "Not a valid id."));
    }
    let agrees = match b.choice.as_str() {
        "accept-all" => b.analytics && b.marketing,
        "reject-all" => !b.analytics && !b.marketing,
        "custom" => true,
        _ => false,
    };
    if !agrees {
        return Err(bad("choice", "That is not a choice."));
    }
    let now = rules::now_millis();
    let kept = doc! {
        "_id": portal_engine::seal::token(12), "org": &org, "site": b.site.trim(), "visitor": &b.id, "choice": &b.choice,
        "analytics": b.analytics, "marketing": b.marketing, "at": rules::rfc3339(now),
        "expireAt": DateTime::from_millis(now + KEEP_DAYS * DAY_MS),
    };
    records
        .db
        .collection::<Document>(RECORDS)
        .insert_one(kept)
        .await
        .map_err(|e| internal(&e))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct DaysQuery {
    days: Option<i64>,
}

/// What visitors chose in the last `days` days, and how each site is set.
pub async fn overview(records: &Records, org: &str, days: Option<i64>) -> ApiResult<Value> {
    let days = days.unwrap_or(SHOWN_DAYS);
    if !(7..=DAYS_MAX).contains(&days) {
        let help = format!("Choose 7 to {DAYS_MAX} days.");
        return Err(ApiError::invalid([("days".to_owned(), help)].into()));
    }
    let from = rules::rfc3339(rules::now_millis() - days * DAY_MS);
    let coll = records.db.collection::<Document>(RECORDS);
    let all: Vec<Document> = coll
        .find(doc! { "org": org, "at": { "$gte": &from } })
        .await
        .map_err(|e| internal(&e))?
        .try_collect()
        .await
        .map_err(|e| internal(&e))?;
    let mut totals = Totals::default();
    let mut by_site: BTreeMap<String, Totals> = BTreeMap::new();
    for d in &all {
        let site = d.get_str("site").unwrap_or_default().to_owned();
        for t in [&mut totals, by_site.entry(site).or_default()] {
            t.add(d);
        }
    }
    let recent: Vec<Document> = coll
        .find(doc! { "org": org })
        .sort(doc! { "at": -1 })
        .limit(20)
        .await
        .map_err(|e| internal(&e))?
        .try_collect()
        .await
        .map_err(|e| internal(&e))?;
    let recent: Vec<Value> = recent
        .iter()
        .map(|d| {
            json!({
                "site": d.get_str("site").unwrap_or_default(), "choice": d.get_str("choice").unwrap_or_default(),
                "analytics": d.get_bool("analytics").unwrap_or(false), "marketing": d.get_bool("marketing").unwrap_or(false),
                "at": d.get_str("at").unwrap_or_default(),
                "visitor": d.get_str("visitor").unwrap_or_default().chars().take(8).collect::<String>(),
            })
        })
        .collect();
    let mut sites: Vec<RecordView> = records.all(org, "sites", &Map::new()).await?;
    sites.sort_by_key(|a| text(&a.values, "name"));
    let sites: Vec<Value> = sites
        .iter()
        .map(|s| {
            let key = text(&s.values, "key").unwrap_or_default();
            json!({
                "id": s.id, "version": s.version, "name": text(&s.values, "name"), "key": key, "enabled": asks(s),
                "policyUrl": text(&s.values, "consentPolicyUrl"), "cookieDomain": text(&s.values, "consentCookieDomain"),
                "message": text(&s.values, "consentMessage"), "totals": by_site.get(&key).unwrap_or(&Totals::default()).json(),
            })
        })
        .collect();
    Ok(json!({ "days": days, "totals": totals.json(), "sites": sites, "recent": recent }))
}

#[derive(Default)]
struct Totals {
    answers: i64,
    accepted: i64,
    rejected: i64,
    custom: i64,
    analytics: i64,
    marketing: i64,
}

impl Totals {
    fn add(&mut self, d: &Document) {
        self.answers += 1;
        match d.get_str("choice") {
            Ok("accept-all") => self.accepted += 1,
            Ok("reject-all") => self.rejected += 1,
            _ => self.custom += 1,
        }
        self.analytics += i64::from(d.get_bool("analytics").unwrap_or(false));
        self.marketing += i64::from(d.get_bool("marketing").unwrap_or(false));
    }

    fn json(&self) -> Value {
        json!({
            "answers": self.answers, "acceptAll": self.accepted, "rejectAll": self.rejected, "custom": self.custom,
            "analytics": self.analytics, "marketing": self.marketing,
        })
    }
}

async fn summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<DaysQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(overview(&state.records, &org, q.days).await?))
}

// ---- MCP ----

macro_rules! args {
    ($name:ident { $($(#[$field_doc:meta])* $field:ident: $kind:ty,)* }) => {
        #[derive(Deserialize, schemars::JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct $name { $($(#[$field_doc])* $field: $kind,)* }
    };
}

args!(DaysArgs {
    /// How many days back, 7 to 400. 30 when left out.
    #[serde(default)]
    days: Option<i64>,
});
args!(SiteArgs {
    /// The site's record id.
    site: String,
    /// Whether the site asks its visitors.
    enabled: bool,
    /// The privacy policy: a page of the site like /privacy, or a web address. Blank takes it away.
    #[serde(default)]
    policy_url: String,
    /// A domain like example.com whose subdomains share one choice. Blank keeps it to the one address.
    #[serde(default)]
    cookie_domain: String,
    /// Words above the choices; blank uses the standard words.
    #[serde(default)]
    message: String,
});

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "consent_summary",
            "What visitors chose in the last days (accept all, reject all, customised, how many allowed analytics or marketing), per site, with the newest choices and how each site is set. A choice keeps no name or address.",
            |call: ToolCall, a: DaysArgs| async move {
                overview(&call.state.records, &call.org, a.days).await
            },
        )
        .for_members(),
        McpTool::write(
            "set_site_consent",
            "Turns the choice box on or off for a site, with its privacy policy link, the domain whose subdomains share one choice, and the words above the choices. Visitors see it at once.",
            |call: ToolCall, a: SiteArgs| async move {
                let body = SiteBody {
                    enabled: a.enabled,
                    policy_url: a.policy_url,
                    cookie_domain: a.cookie_domain,
                    message: a.message,
                };
                let by = &call.actor.email;
                let site = change(&call.state.records, &call.org, &a.site, &body, by).await?;
                Ok(view(&site))
            },
        )
        .confirmed()
        .for_members(),
    ]
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn a_visitor_id_is_lowercase_letters_and_digits() {
        assert!(token_ok("a1b2c3d4e5f6"));
        assert!(!token_ok("short"));
        assert!(!token_ok("UPPERCASE12345"));
        assert!(!token_ok("has-dash-12345"));
        assert!(!token_ok(&"a".repeat(65)));
    }

    #[test]
    fn the_settings_of_a_site_are_checked() {
        let bad =
            json!({ "consentPolicyUrl": "privacy page", "consentCookieDomain": "not a domain" });
        let e = problems(bad.as_object().unwrap());
        assert!(e.contains_key("consentPolicyUrl") && e.contains_key("consentCookieDomain"));
        let good = json!({ "consentPolicyUrl": "/privacy", "consentCookieDomain": "Example.com" });
        assert!(problems(good.as_object().unwrap()).is_empty());
        assert!(problems(&Map::new()).is_empty());
    }

    #[test]
    fn only_a_site_that_asks_gets_the_box() {
        let mut part = Part::default();
        let site = |values: Value| {
            let values = mongodb::bson::to_document(&values).unwrap();
            RecordView::from_doc(&doc! { "_id": "s1", "values": values })
        };
        add(&mut part, "acme", &site(json!({ "key": "main" })));
        assert!(part.html.is_empty() && part.js.is_empty());
        add(
            &mut part,
            "acme",
            &site(
                json!({ "key": "main", "consentBanner": true, "consentMessage": "We use \"cookies\"" }),
            ),
        );
        assert!(part.html.contains("data-cms-consent=\"main\""));
        assert!(part.html.contains("We use &quot;cookies&quot;"));
        assert!(part.html.contains("data-consent-open"));
        assert!(part.js.contains("cms_consent") && part.css.contains(".cms-consent"));
    }
}
