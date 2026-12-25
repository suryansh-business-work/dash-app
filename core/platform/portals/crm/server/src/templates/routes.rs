//! Email templates and their settings under `/api/o/{org}/crm/…`. Members write templates;
//! the theme, the brand library and the AI prompts need an owner or admin.

use super::service::{self, NewAsset, TemplateInput};
use super::theme::Theme;
use super::{ai, mjml, videos};
use crate::data::table::{Filter, TableQuery, lowered};
use crate::who::{Who, who};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/email-templates/table", post(table))
        .route("/o/{org}/crm/email-templates/starter", get(starter))
        .route("/o/{org}/crm/email-templates/variables", get(variables))
        .route("/o/{org}/crm/email-templates/apps", get(apps))
        .route("/o/{org}/crm/email-templates/preview", post(preview))
        .route("/o/{org}/crm/email-templates/ai", post(write_with_ai))
        .route("/o/{org}/crm/email-templates", post(create))
        .route("/o/{org}/crm/email-templates/{id}", get(read).put(update))
        .route("/o/{org}/crm/email-templates/{id}/images", post(add_image))
        .route(
            "/o/{org}/crm/email-templates/{id}/images/{file}",
            delete(remove_image),
        )
        .route(
            "/o/{org}/crm/email-templates/{id}/videos",
            get(list_videos).post(start_video),
        )
        .route(
            "/o/{org}/crm/email-templates/{id}/videos/uploads/{upload}/finish",
            post(finish_video),
        )
        .route(
            "/o/{org}/crm/email-templates/{id}/videos/uploads/{upload}/{n}",
            put(video_chunk),
        )
        .route(
            "/o/{org}/crm/email-templates/{id}/videos/{video}",
            delete(remove_video),
        )
        .route(
            "/o/{org}/crm/email-templates/{id}/send-test",
            post(send_test),
        )
        .route("/o/{org}/crm/email-settings", get(settings))
        .route("/o/{org}/crm/email-settings/theme", put(save_theme))
        .route("/o/{org}/crm/email-settings/theme/reset", post(reset_theme))
        .route(
            "/o/{org}/crm/email-settings/theme/preview",
            post(preview_theme),
        )
        .route("/o/{org}/crm/email-settings/assets", post(add_assets))
        .route(
            "/o/{org}/crm/email-settings/assets/{id}",
            put(update_asset).delete(remove_asset),
        )
        .route("/o/{org}/crm/email-settings/logo", put(set_logo))
        .route("/o/{org}/crm/email-settings/prompts", get(prompts))
        .route(
            "/o/{org}/crm/email-settings/prompts/{key}",
            put(save_prompt),
        )
        .route(
            "/o/{org}/crm/email-settings/prompts/{key}/reset",
            post(reset_prompt),
        )
}

async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Who> {
    crate::who::manager(
        state,
        headers,
        org,
        "Only the organization's owners and admins can change the email settings.",
    )
    .await
}

/// The organization's phone apps with a link in a store, for the "Get our app" buttons.
async fn apps(State(state): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Res {
    state.org(&headers, &org).await?;
    Ok(Json(super::apps::list(&state.records, &org).await?))
}

// ---- The list ----

/// One row of the list: what the columns show.
fn row(r: &RecordView) -> Value {
    let v = &r.values;
    let s = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let audience = s("audience");
    json!({
        "id": r.id,
        "version": r.version,
        "name": s("name"),
        "slug": s("slug"),
        "audience": if audience.is_empty() { "any".into() } else { audience },
        "subject": s("subject"),
        "description": s("description"),
        "active": v.get("active").and_then(Value::as_bool).unwrap_or(true),
        "createdAt": r.created_at,
        "updatedAt": r.updated_at,
    })
}

fn field_text(row: &Value, field: &str) -> String {
    match &row[field] {
        Value::String(s) => s.to_lowercase(),
        Value::Bool(b) => b.to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn matches(row: &Value, f: &Filter) -> bool {
    let have = field_text(row, &f.field);
    let (want, list) = lowered(f);
    let day = |s: &str| s.chars().take(10).collect::<String>();
    match f.op.as_str() {
        "contains" => have.contains(&want),
        "eq" => have == want,
        "ne" => have != want,
        "in" => list.is_empty() || list.contains(&have),
        "is_true" => row[&f.field] == json!(true),
        "is_false" => row[&f.field] != json!(true),
        "gte" => day(&have) >= want,
        "lte" => day(&have) <= want,
        "between" => {
            let from = list.first().cloned().unwrap_or_default();
            let to = list.get(1).cloned().unwrap_or_default();
            (from.is_empty() || day(&have) >= from) && (to.is_empty() || day(&have) <= to)
        }
        _ => true,
    }
}

/// `POST …/email-templates/table`: the list page's rows (search name, slug or subject; column filters; sort; page).
async fn table(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(q): Json<TableQuery>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let all = state
        .records
        .all(&org, service::TEMPLATES, &Map::new())
        .await?;
    let search = q.search.trim().to_lowercase();
    let mut rows: Vec<Value> = all
        .iter()
        .map(row)
        .filter(|r| {
            search.is_empty()
                || ["name", "slug", "subject"]
                    .iter()
                    .any(|k| field_text(r, k).contains(&search))
        })
        .filter(|r| q.filters.iter().all(|f| matches(r, f)))
        .collect();
    let (field, desc) = q.sort.as_ref().map_or(("name".to_owned(), false), |s| {
        (s.field.clone(), s.dir == "desc")
    });
    rows.sort_by(|a, b| {
        let o = field_text(a, &field)
            .cmp(&field_text(b, &field))
            .then_with(|| field_text(a, "name").cmp(&field_text(b, "name")));
        if desc { o.reverse() } else { o }
    });
    let total = rows.len();
    let size = q.page_size.clamp(1, 100);
    let page = q.page.max(1);
    let rows: Vec<Value> = rows
        .into_iter()
        .skip((page - 1) * size)
        .take(size)
        .collect();
    Ok(Json(
        json!({ "rows": rows, "total": total, "canManage": w.manager }),
    ))
}

async fn starter(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(json!({ "mjml": mjml::starter() })))
}

/// `GET …/email-templates/variables`: the lead variables a "Lead emails" template can use.
async fn variables(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(json!({
        "lead": service::available("any"),
        "static": [],
        "brand": service::BRAND_VARS,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewBody {
    mjml: String,
    #[serde(default)]
    vars: BTreeMap<String, String>,
}

/// `POST …/email-templates/preview`: MJML as it would be sent, with the given values.
async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<PreviewBody>,
) -> Res {
    who(&state, &headers, &org).await?;
    let ctx = service::context(&state, &org).await?;
    Ok(Json(json!(service::render(&ctx, &b.mjml, &b.vars))))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AiBody {
    prompt: String,
    #[serde(default)]
    current_mjml: Option<String>,
    #[serde(default)]
    audience: Option<String>,
}

async fn write_with_ai(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<AiBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let audience = b.audience.unwrap_or_else(|| "any".into());
    let mjml = ai::write(
        &state,
        &org,
        &b.prompt,
        b.current_mjml.as_deref(),
        &audience,
        &w.email,
    )
    .await?;
    Ok(Json(json!({ "mjml": mjml })))
}

// ---- One template ----

async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<TemplateInput>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let r = service::create_template(&state, &org, &b, &w.email).await?;
    Ok(Json(service::template_view(&state, &org, &r)))
}

async fn read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    who(&state, &headers, &org).await?;
    let r = service::template(&state, &org, &id).await?;
    Ok(Json(service::template_view(&state, &org, &r)))
}

#[derive(Deserialize)]
struct UpdateBody {
    #[serde(default)]
    version: Option<i64>,
    #[serde(flatten)]
    input: Map<String, Value>,
}

async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<UpdateBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let input: TemplateInput = serde_json::from_value(Value::Object(b.input))
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let r = service::update_template(&state, &org, &id, &input, b.version, &w.email).await?;
    Ok(Json(service::template_view(&state, &org, &r)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImageBody {
    file_id: String,
}

async fn add_image(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<ImageBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let r = service::add_image(&state, &org, &id, &b.file_id, &w.email).await?;
    Ok(Json(service::template_view(&state, &org, &r)))
}

async fn remove_image(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, file)): Path<(String, String, String)>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let r = service::remove_image(&state, &org, &id, &file, &w.email).await?;
    Ok(Json(service::template_view(&state, &org, &r)))
}

#[derive(Deserialize)]
struct VideoStart {
    name: String,
    size: u64,
}

#[derive(Deserialize)]
struct VideoChunk {
    data: String,
}

async fn list_videos(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    who(&state, &headers, &org).await?;
    service::template(&state, &org, &id).await?;
    let videos = videos::list(&state, &org, &id).await?;
    Ok(Json(
        json!({ "videos": videos, "maxMb": videos::MAX_VIDEO_MB }),
    ))
}

async fn start_video(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<VideoStart>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        videos::start(&state, &org, &id, &b.name, b.size, &w.email).await?,
    ))
}

async fn video_chunk(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, upload, n)): Path<(String, String, String, u64)>,
    Json(b): Json<VideoChunk>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(
        videos::put_chunk(&state, &org, &id, &upload, n, &b.data).await?,
    ))
}

async fn finish_video(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, upload)): Path<(String, String, String)>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        videos::finish(&state, &org, &id, &upload, &w.email).await?,
    ))
}

async fn remove_video(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, video)): Path<(String, String, String)>,
) -> Res {
    who(&state, &headers, &org).await?;
    videos::remove(&state, &org, &id, &video).await?;
    Ok(Json(json!({ "removed": video })))
}

#[derive(Deserialize)]
struct TestBody {
    to: String,
    #[serde(default)]
    vars: BTreeMap<String, String>,
}

async fn send_test(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<TestBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        service::send_test(&state, &org, &id, &b.to, &b.vars, &w.email).await?,
    ))
}

// ---- Settings ----

async fn settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let mut v = service::settings_view(&state, &org).await?;
    v["canManage"] = w.manager.into();
    Ok(Json(v))
}

async fn save_theme(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Map<String, Value>>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let base = service::settings(&state, &org).await?.theme;
    let theme = Theme::validate(&base, &b).map_err(service::invalid)?;
    service::save_theme(&state, &org, &theme, &w.email).await?;
    Ok(Json(
        json!({ "theme": theme, "isDefaultTheme": theme.is_default() }),
    ))
}

async fn reset_theme(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    service::reset_theme(&state, &org, &w.email).await?;
    Ok(Json(
        json!({ "theme": Theme::default(), "isDefaultTheme": true }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThemePreviewBody {
    #[serde(default)]
    theme: Map<String, Value>,
    #[serde(default)]
    mjml: Option<String>,
}

/// `POST …/email-settings/theme/preview`: the starter (or `mjml`) with an unsaved theme, for the live preview.
async fn preview_theme(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ThemePreviewBody>,
) -> Res {
    who(&state, &headers, &org).await?;
    let mut ctx = service::context(&state, &org).await?;
    ctx.theme = Theme::validate(&Theme::default(), &b.theme).map_err(service::invalid)?;
    let source = b
        .mjml
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(mjml::starter);
    let vars = service::sample_values("any", &[]);
    Ok(Json(json!(service::render(&ctx, &source, &vars))))
}

#[derive(Deserialize)]
struct AssetsBody {
    items: Vec<NewAsset>,
}

async fn add_assets(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<AssetsBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let added = service::add_assets(&state, &org, &b.items, &w.email).await?;
    let logo = service::settings(&state, &org).await?.logo;
    Ok(Json(json!({
        "added": added.iter().map(|r| service::asset_view(&state, &org, r, logo.as_deref())).collect::<Vec<_>>()
    })))
}

async fn update_asset(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<service::AssetEdit>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let r = service::update_asset(&state, &org, &id, &b, &w.email).await?;
    let logo = service::settings(&state, &org).await?.logo;
    Ok(Json(service::asset_view(&state, &org, &r, logo.as_deref())))
}

async fn remove_asset(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    service::remove_asset(&state, &org, &id, &w.email).await?;
    Ok(Json(json!({ "removed": id })))
}

#[derive(Deserialize)]
struct LogoBody {
    id: Option<String>,
}

async fn set_logo(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<LogoBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    service::set_logo(&state, &org, b.id.as_deref(), &w.email).await?;
    Ok(Json(json!({ "emailLogo": b.id })))
}

async fn prompts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        json!({ "prompts": ai::list(&state, &org).await?, "canManage": w.manager, "maxLength": ai::PROMPT_MAX }),
    ))
}

#[derive(Deserialize)]
struct PromptBody {
    content: String,
    #[serde(default)]
    version: i64,
}

async fn save_prompt(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, key)): Path<(String, String)>,
    Json(b): Json<PromptBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    Ok(Json(
        ai::save(&state, &org, &key, &b.content, b.version, &w.email).await?,
    ))
}

async fn reset_prompt(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, key)): Path<(String, String)>,
) -> Res {
    manager(&state, &headers, &org).await?;
    Ok(Json(ai::reset(&state, &org, &key).await?))
}
