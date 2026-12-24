//! The team's side: the partners with their pages, the one click that makes one, and the settings.

use super::{Row, describe, from_known, known, page_of, rows, setup, standing};
use crate::routes::{can_manage, member};
use crate::rules::text;
use crate::store;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Map, Value, json};

type Answer = ApiResult<Json<Value>>;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/partner-pages", get(list).post(make))
        .route(
            "/o/{org}/partner-page-setup",
            get(read_setup).put(save_setup),
        )
}

/// Every partner with the page they have, then the pages of people Admin does not know. No contacts.
async fn overview(records: &Records, org: &str) -> ApiResult<Value> {
    let mut made: Vec<Row> = rows(records, org).await?;
    let sites = records.all(org, "sites", &Map::new()).await?;
    let mut out = Vec::new();
    let mut everyone: Vec<(Option<known::Partner>, Option<Row>)> = Vec::new();
    for p in known::all(records, org).await? {
        let own = format!("{org}:{}", p.key());
        let at = made
            .iter()
            .position(|r| r.id == own || (!p.email.is_empty() && r.email == p.email));
        let row = at.map(|n| made.swap_remove(n));
        everyone.push((Some(p), row));
    }
    made.sort_by(|a, b| a.name.cmp(&b.name));
    everyone.extend(made.into_iter().map(|r| (None, Some(r))));
    for (partner, row) in everyone {
        let page = match &row {
            Some(row) => page_of(records, row).await?,
            None => None,
        };
        // Someone Admin does not know and whose page is gone is nobody here.
        if partner.is_none() && page.is_none() {
            continue;
        }
        let shown = match &page {
            Some(page) => {
                let d = store::load_or_new(&records.db, org, super::PAGES, &page.id).await?;
                let site = text(&page.values, "site").unwrap_or_default();
                let site = sites.iter().find(|s| s.id == site);
                let changes = standing(page) == "published" && d.draft.html != d.published.html;
                let mut shown = describe(org, page, site, changes);
                shown["site"] = json!(site.map(|s| &s.id));
                shown
            }
            None => Value::Null,
        };
        let name = partner
            .as_ref()
            .map(|p| &p.name)
            .or(row.as_ref().map(|r| &r.name));
        out.push(json!({
            "partner": partner.as_ref().map(|p| &p.id), "name": name, "kinds": partner.as_ref().map_or(&[][..], |p| &p.kinds),
            "works": partner.as_ref().is_none_or(known::Partner::works), "asked": row.as_ref().is_some_and(|r| r.asked), "page": shown,
        }));
    }
    Ok(json!({ "items": out }))
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    member(&state, &headers, &org).await?;
    let mut out = overview(&state.records, &org).await?;
    out["start"] = json!(setup::load(&state.records, &org).await?.start);
    Ok(Json(out))
}

#[derive(Deserialize)]
struct MakeBody {
    partner: String,
}

async fn make(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<MakeBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (user, _) = member(&state, &headers, &org).await?;
    let made = from_known(&state.records, &org, &b.partner, &user.email).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

async fn read_setup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let (user, access) = member(&state, &headers, &org).await?;
    let setup = setup::load(&state.records, &org).await?;
    let sites = setup::sites(&state.records, &org).await?;
    Ok(Json(
        json!({ "setup": setup, "sites": sites, "canEdit": can_manage(&user, &access) }),
    ))
}

#[derive(Deserialize)]
struct SetupBody {
    values: Map<String, Value>,
    #[serde(default)]
    version: Option<i64>,
}

async fn save_setup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<SetupBody>,
) -> Answer {
    let (user, access) = member(&state, &headers, &org).await?;
    if !can_manage(&user, &access) {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins can do this.",
        ));
    }
    let saved = setup::save(&state.records, &org, &b.values, b.version).await?;
    Ok(Json(json!({ "setup": saved })))
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct MakeArgs {
    /// The partner's id, from list_partner_pages.
    partner: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SetupArgs {
    /// The record id of the site the pages stand on; an empty text takes the only site there is.
    #[serde(default)]
    site: Option<String>,
    /// The path they stand below, like /partners.
    #[serde(default)]
    path: Option<String>,
    /// draft or published: how a page the team makes starts.
    #[serde(default)]
    start: Option<String>,
    /// off, review or publish: what partners may do in the Client portal.
    #[serde(default)]
    partner_asks: Option<String>,
    /// Who hears about a page that waits.
    #[serde(default)]
    alert_email: Option<String>,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_partner_pages",
            "Every partner with their public page: where it is, whether it is public, and whether the partner asked for it.",
            |call: ToolCall, _: NoArgs| async move { overview(&call.state.records, &call.org).await },
        )
        .for_members(),
        McpTool::write(
            "make_partner_page",
            "Makes a public page for a partner from what is known of them, as a draft or live as the settings say.",
            |call: ToolCall, a: MakeArgs| async move {
                from_known(&call.state.records, &call.org, &a.partner, &call.actor.email).await
            },
        )
        .confirmed()
        .for_members(),
        McpTool::read(
            "get_partner_page_setup",
            "Where partner pages stand, how they start and whether partners may ask for one.",
            |call: ToolCall, _: NoArgs| async move {
                let records = &call.state.records;
                let setup = setup::load(records, &call.org).await?;
                Ok(json!({ "setup": setup, "sites": setup::sites(records, &call.org).await? }))
            },
        )
        .for_members(),
        McpTool::write(
            "save_partner_page_setup",
            "Changes the settings of the partner pages. What you leave out stays.",
            |call: ToolCall, a: SetupArgs| async move {
                let mut set = Map::new();
                for (key, value) in [
                    ("site", a.site),
                    ("path", a.path),
                    ("start", a.start),
                    ("partnerAsks", a.partner_asks),
                    ("alertEmail", a.alert_email),
                ] {
                    if let Some(v) = value {
                        set.insert(key.into(), json!(v));
                    }
                }
                let saved = setup::save(&call.state.records, &call.org, &set, None).await?;
                Ok(json!({ "setup": saved }))
            },
        )
        .confirmed(),
    ]
}
