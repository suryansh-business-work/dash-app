//! What the template routes and MCP tools share: templates (create, change, images, the rendered body broadcasts
//! use), the variables, the render context (theme, logo, brand name, footer), the brand library and the settings
//! document.

use super::mjml::{self, Brand};
use super::theme::Theme;
use crate::store;
use axum::http::StatusCode;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const TEMPLATES: &str = "email-templates";
pub const ASSETS: &str = "email-assets";
/// One document per organization: the theme and the chosen email logo.
pub const SETTINGS: &str = "crm_email_settings";
/// The brand library's size.
pub const MAX_ASSETS: usize = 100;
/// A template's image library and attachments (the engine's limit on a file list).
pub const MAX_FILES: usize = 10;
pub const MAX_VARIABLES: usize = 40;
/// The audience of a template without lead variables.
pub const STATIC: &str = "static";
/// The kinds of image the email library takes ("they do not show in every mail app" otherwise).
pub const EMAIL_IMAGE_TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/gif"];

pub use crate::data::{invalid, invalid_one};

pub fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

// ---- Variables ----

/// A lead variable: its key, what it holds and the sample the preview uses.
pub struct LeadVar {
    pub key: &'static str,
    pub description: &'static str,
    pub sample: &'static str,
}

/// Every lead variable a "Lead emails" template can use (the CRM's one set of leads); `{{ custom.<key> }}` reads a
/// custom lead field.
pub const LEAD_VARS: [LeadVar; 12] = [
    LeadVar {
        key: "name",
        description: "The lead's full name",
        sample: "Asha Verma",
    },
    LeadVar {
        key: "first_name",
        description: "The lead's first name",
        sample: "Asha",
    },
    LeadVar {
        key: "company",
        description: "The lead's company or business name",
        sample: "Blue Cafe",
    },
    LeadVar {
        key: "email",
        description: "The lead's email address",
        sample: "asha@bluecafe.in",
    },
    LeadVar {
        key: "phone",
        description: "The lead's phone number",
        sample: "+91 98765 43210",
    },
    LeadVar {
        key: "city",
        description: "The lead's city",
        sample: "Lucknow",
    },
    LeadVar {
        key: "area",
        description: "The lead's area or neighbourhood",
        sample: "Gomti Nagar",
    },
    LeadVar {
        key: "website",
        description: "The lead's website",
        sample: "https://bluecafe.in",
    },
    LeadVar {
        key: "stage",
        description: "The lead's pipeline stage",
        sample: "Qualified",
    },
    LeadVar {
        key: "lead_type",
        description: "The lead's type",
        sample: "Business",
    },
    LeadVar {
        key: "owner",
        description: "The colleague who owns the lead",
        sample: "Sam",
    },
    LeadVar {
        key: "sender_name",
        description: "Who the email is from (Settings › Sender)",
        sample: "Sam from Acme",
    },
];

/// The variables available to a template of `audience`: every lead variable, or none for a static template.
pub fn available(audience: &str) -> Vec<Value> {
    if audience == STATIC {
        return Vec::new();
    }
    LEAD_VARS
        .iter()
        .map(|v| json!({ "key": v.key, "description": v.description, "sample": v.sample }))
        .collect()
}

/// The placeholders the header and footer fill themselves: never a template's own variable.
pub const BRAND_VARS: [&str; 3] = ["brand_logo_url", "brand_name", "footer_note"];

/// A variable a template declares, with the value the preview and a test send use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VarDecl {
    /// The placeholder's name, as in `{{ key }}` (letters, digits, `_`, `.` and `-`).
    pub key: String,
    #[serde(default)]
    pub description: String,
    /// The default value: used in the preview and for a test send.
    #[serde(default)]
    pub sample: String,
}

fn key_ok(key: &str) -> bool {
    let mut chars = key.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphanumeric() || c == '_')
        && key.len() <= 60
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

pub fn clean_variables(list: &[VarDecl]) -> Result<Vec<VarDecl>, String> {
    if list.len() > MAX_VARIABLES {
        return Err(format!(
            "A template declares at most {MAX_VARIABLES} variables."
        ));
    }
    let mut out: Vec<VarDecl> = Vec::new();
    for v in list {
        let key = v.key.trim().to_owned();
        if !key_ok(&key) {
            return Err(format!(
                "\"{key}\" is not a variable name: use letters, digits, _ . and -."
            ));
        }
        if BRAND_VARS.contains(&key.as_str()) {
            return Err(format!(
                "{{{{ {key} }}}} is filled by the header and footer."
            ));
        }
        if out.iter().any(|o| o.key == key) {
            return Err(format!("{{{{ {key} }}}} is declared twice."));
        }
        if v.description.chars().count() > 200 {
            return Err(format!(
                "Keep the description of {key} under 200 characters."
            ));
        }
        if v.sample.chars().count() > 500 {
            return Err(format!(
                "Keep the default value of {key} under 500 characters."
            ));
        }
        out.push(VarDecl {
            key,
            description: v.description.trim().to_owned(),
            sample: v.sample.clone(),
        });
    }
    Ok(out)
}

pub fn variables_of(values: &Map<String, Value>) -> Vec<VarDecl> {
    values
        .get("variables")
        .and_then(Value::as_str)
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default()
}

/// The preview values of a template: each lead variable's sample (unless static), then its declared defaults.
pub fn sample_values(audience: &str, declared: &[VarDecl]) -> BTreeMap<String, String> {
    let mut vars = BTreeMap::new();
    if audience != STATIC {
        for v in &LEAD_VARS {
            vars.insert(v.key.to_owned(), v.sample.to_owned());
        }
    }
    for d in declared.iter().filter(|d| !d.sample.is_empty()) {
        vars.insert(d.key.clone(), d.sample.clone());
    }
    vars
}

// ---- Settings document ----

#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub theme: Theme,
    pub logo: Option<String>,
    pub updated_by: String,
    pub updated_at: String,
}

fn settings_coll(state: &AppState) -> mongodb::Collection<Document> {
    state.records.db.collection(SETTINGS)
}

pub async fn settings(state: &AppState, org: &str) -> ApiResult<Settings> {
    let d = settings_coll(state).find_one(doc! { "_id": org }).await?;
    let Some(d) = d else {
        return Ok(Settings::default());
    };
    let theme = store::to_json(d.get("theme"));
    Ok(Settings {
        theme: Theme::complete(Some(&theme)),
        logo: d.get_str("logo").ok().map(str::to_owned),
        updated_by: d.get_str("updatedBy").unwrap_or_default().to_owned(),
        updated_at: d.get_str("updatedAt").unwrap_or_default().to_owned(),
    })
}

async fn save_settings(state: &AppState, org: &str, set: Document, by: &str) -> ApiResult<()> {
    let mut set = set;
    set.insert("updatedBy", by);
    set.insert("updatedAt", store::now_iso());
    settings_coll(state)
        .update_one(doc! { "_id": org }, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

pub async fn save_theme(state: &AppState, org: &str, theme: &Theme, by: &str) -> ApiResult<()> {
    let v = serde_json::to_value(theme).map_err(|e| ApiError::internal(&e))?;
    save_settings(state, org, doc! { "theme": store::to_bson(&v)? }, by).await
}

pub async fn reset_theme(state: &AppState, org: &str, by: &str) -> ApiResult<()> {
    save_settings(state, org, doc! { "theme": Bson::Null }, by).await
}

// ---- Brand library ----

pub fn file_url(state: &AppState, org: &str, id: &str) -> String {
    format!("{}/api/crm-email/{org}/files/{id}", state.cfg.public_origin)
}

pub fn org_logo_url(state: &AppState, org: &str) -> String {
    format!("{}/api/crm-email/{org}/logo", state.cfg.public_origin)
}

/// A brand image as the settings page shows it.
pub fn asset_view(state: &AppState, org: &str, r: &RecordView, logo: Option<&str>) -> Value {
    let v = &r.values;
    let file = v.get("file").filter(|f| f.is_object());
    let url = match file.and_then(|f| f["id"].as_str()) {
        Some(id) => file_url(state, org, id),
        None => v
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    };
    json!({
        "id": r.id,
        "version": r.version,
        "kind": v.get("kind").and_then(Value::as_str).unwrap_or("image"),
        "name": v.get("name").and_then(Value::as_str).unwrap_or_default(),
        "url": url,
        "fileId": file.and_then(|f| f["id"].as_str()),
        "mime": file.and_then(|f| f["mime"].as_str()),
        "size": file.and_then(|f| f["size"].as_u64()),
        "width": v.get("width").and_then(Value::as_i64),
        "height": v.get("height").and_then(Value::as_i64),
        "isEmailLogo": logo == Some(r.id.as_str()),
        "createdAt": r.created_at,
        "createdBy": r.created_by,
    })
}

pub async fn assets(state: &AppState, org: &str) -> ApiResult<Vec<RecordView>> {
    let mut list = state.records.all(org, ASSETS, &Map::new()).await?;
    list.reverse();
    Ok(list)
}

/// One image to add to the brand library: an uploaded file (`fileId`) or an https link (`url`).
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewAsset {
    /// `logo`, `banner` or `image`.
    pub kind: String,
    /// The id of a file uploaded to `POST /api/o/{org}/files`.
    #[serde(default)]
    pub file_id: Option<String>,
    /// An https link to a PNG, JPG or GIF, when there is no uploaded file.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub width: Option<i64>,
    #[serde(default)]
    pub height: Option<i64>,
}

fn kind_ok(kind: &str) -> ApiResult<&'static str> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "logo" => Ok("logo"),
        "banner" => Ok("banner"),
        "image" => Ok("image"),
        _ => Err(invalid_one("kind", "Pick Logo, Banner or Image.")),
    }
}

fn clean_asset_name(name: &str) -> String {
    name.trim()
        .chars()
        .take(120)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn size_value(n: Option<i64>) -> Value {
    n.filter(|n| (1..=20_000).contains(n))
        .map_or(Value::Null, Value::from)
}

/// Adds images to the brand library, all or none.
pub async fn add_assets(
    state: &AppState,
    org: &str,
    items: &[NewAsset],
    by: &str,
) -> ApiResult<Vec<RecordView>> {
    if items.is_empty() {
        return Err(refuse("Add at least one image."));
    }
    let have = assets(state, org).await?.len();
    if have + items.len() > MAX_ASSETS {
        return Err(refuse(format!(
            "The library holds up to {MAX_ASSETS} images. Remove some first."
        )));
    }
    let ids: Vec<String> = items.iter().filter_map(|i| i.file_id.clone()).collect();
    let found = files::lookup(&state.records.db, org, &ids).await?;
    let mut rows: Vec<Map<String, Value>> = Vec::new();
    for item in items {
        let kind = kind_ok(&item.kind)?;
        let mut v = Map::new();
        v.insert("kind".into(), kind.into());
        let fallback_name;
        match (&item.file_id, &item.url) {
            (Some(id), _) => {
                let meta = found
                    .get(id)
                    .ok_or_else(|| ApiError::not_found("Image not found."))?;
                if !EMAIL_IMAGE_TYPES.contains(&meta.mime.as_str()) {
                    return Err(invalid_one(
                        "file",
                        "Email images must be PNG, JPG or GIF. SVG and WebP do not show in every mail app.",
                    ));
                }
                fallback_name = meta.name.clone();
                v.insert("file".into(), meta.json());
            }
            (None, Some(url)) => {
                let url = url.trim();
                let parsed = url::Url::parse(url).ok();
                if parsed.as_ref().map(url::Url::scheme) != Some("https") {
                    return Err(invalid_one(
                        "url",
                        "Images must be files served over https.",
                    ));
                }
                let path = parsed
                    .as_ref()
                    .map(|u| u.path().to_ascii_lowercase())
                    .unwrap_or_default();
                if path.ends_with(".svg") || path.ends_with(".webp") {
                    return Err(invalid_one(
                        "url",
                        "Email images must be PNG, JPG or GIF. SVG and WebP do not show in every mail app.",
                    ));
                }
                fallback_name = path.rsplit('/').next().unwrap_or_default().to_owned();
                v.insert("url".into(), url.into());
            }
            (None, None) => {
                return Err(invalid_one(
                    "file",
                    "Upload an image or give its https link.",
                ));
            }
        }
        let mut name = clean_asset_name(item.name.as_deref().unwrap_or_default());
        if name.is_empty() {
            name = clean_asset_name(&fallback_name);
        }
        if name.is_empty() {
            name = "Untitled".into();
        }
        v.insert("name".into(), name.into());
        v.insert("width".into(), size_value(item.width));
        v.insert("height".into(), size_value(item.height));
        rows.push(v);
    }
    let actor = Actor::person(by);
    let mut out = Vec::new();
    for v in rows {
        out.push(state.records.create(org, ASSETS, &v, None, &actor).await?);
    }
    Ok(out)
}

/// A change to one brand image: rename it, move it to another shelf, or replace its file (the id stays).
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssetEdit {
    #[serde(default)]
    pub name: Option<String>,
    /// Move it to `logo`, `banner` or `image`.
    #[serde(default)]
    pub kind: Option<String>,
    /// Replace the image with this uploaded PNG, JPG or GIF.
    #[serde(default)]
    pub file_id: Option<String>,
    #[serde(default)]
    pub width: Option<i64>,
    #[serde(default)]
    pub height: Option<i64>,
}

/// Renames a brand image, moves it to another shelf or replaces its file.
pub async fn update_asset(
    state: &AppState,
    org: &str,
    id: &str,
    edit: &AssetEdit,
    by: &str,
) -> ApiResult<RecordView> {
    let (name, kind) = (edit.name.as_deref(), edit.kind.as_deref());
    let current = state
        .records
        .get(org, ASSETS, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("Image not found."))?;
    let mut values = current.values.clone();
    if let Some(n) = name {
        let n = clean_asset_name(n);
        if n.is_empty() {
            return Err(invalid_one("name", "Give the image a name."));
        }
        values.insert("name".into(), n.into());
    }
    if let Some(k) = kind {
        values.insert("kind".into(), kind_ok(k)?.into());
    }
    if let Some(file_id) = edit.file_id.as_deref() {
        let found = files::lookup(&state.records.db, org, &[file_id.to_owned()]).await?;
        let meta = found
            .get(file_id)
            .ok_or_else(|| ApiError::not_found("Image not found."))?;
        if !EMAIL_IMAGE_TYPES.contains(&meta.mime.as_str()) {
            return Err(invalid_one(
                "file",
                "Email images must be PNG, JPG or GIF. SVG and WebP do not show in every mail app.",
            ));
        }
        values.insert("file".into(), meta.json());
        values.insert("url".into(), Value::Null);
        values.insert("width".into(), size_value(edit.width));
        values.insert("height".into(), size_value(edit.height));
    }
    match state
        .records
        .update(
            org,
            ASSETS,
            id,
            &values,
            current.version,
            &Actor::person(by),
        )
        .await?
    {
        Outcome::Done(r) => {
            // A logo moved off the logo shelf is no longer the email logo.
            if values.get("kind").and_then(Value::as_str) != Some("logo")
                && settings(state, org).await?.logo.as_deref() == Some(id)
            {
                save_settings(state, org, doc! { "logo": Bson::Null }, by).await?;
            }
            Ok(r)
        }
        Outcome::NotFound => Err(ApiError::not_found("Image not found.")),
        Outcome::Conflict(r) => Err(ApiError::conflict(r.json())),
    }
}

pub async fn remove_asset(state: &AppState, org: &str, id: &str, by: &str) -> ApiResult<()> {
    match state
        .records
        .set_deleted(org, ASSETS, id, true, None, &Actor::person(by))
        .await?
    {
        Outcome::Done(_) => {}
        _ => return Err(ApiError::not_found("Image not found.")),
    }
    if settings(state, org).await?.logo.as_deref() == Some(id) {
        save_settings(state, org, doc! { "logo": Bson::Null }, by).await?;
    }
    Ok(())
}

/// Picks the email logo: one of the library's logos, or None for the organization's logo.
pub async fn set_logo(state: &AppState, org: &str, id: Option<&str>, by: &str) -> ApiResult<()> {
    if let Some(id) = id {
        let ok = state
            .records
            .get(org, ASSETS, id)
            .await?
            .filter(|r| r.deleted_at.is_none())
            .is_some_and(|r| r.values.get("kind").and_then(Value::as_str) == Some("logo"));
        if !ok {
            return Err(refuse("Only an uploaded logo can be the email logo."));
        }
    }
    save_settings(
        state,
        org,
        doc! { "logo": id.map_or(Bson::Null, |i| Bson::String(i.to_owned())) },
        by,
    )
    .await
}

/// The settings page: the theme with its defaults, the library and the email logo.
pub async fn settings_view(state: &AppState, org: &str) -> ApiResult<Value> {
    let s = settings(state, org).await?;
    let list = assets(state, org).await?;
    let has_org_logo = portal_engine::tenancy::logo(&state.records.db, org)
        .await?
        .is_some();
    Ok(json!({
        "theme": s.theme,
        "defaults": Theme::default(),
        "isDefaultTheme": s.theme.is_default(),
        "assets": list.iter().map(|r| asset_view(state, org, r, s.logo.as_deref())).collect::<Vec<_>>(),
        "emailLogo": s.logo,
        "orgLogoUrl": has_org_logo.then(|| org_logo_url(state, org)),
        "maxAssets": MAX_ASSETS,
        "fonts": super::theme::FONTS.iter().map(|f| json!({ "key": f.key, "label": f.label, "stack": f.stack })).collect::<Vec<_>>(),
        "ranges": super::theme::RANGES.iter().map(|(k, l, min, max)| json!({ "key": k, "label": l, "min": min, "max": max })).collect::<Vec<_>>(),
        "updatedBy": s.updated_by,
        "updatedAt": s.updated_at,
    }))
}

// ---- Rendering ----

/// What every render of an organization's emails needs.
#[derive(Debug, Clone, Default)]
pub struct Ctx {
    pub theme: Theme,
    pub brand: Brand,
    /// The banners and images the AI writer may place, one per line.
    pub brand_images: String,
}

pub async fn context(state: &AppState, org: &str) -> ApiResult<Ctx> {
    let s = settings(state, org).await?;
    let list = assets(state, org).await?;
    let mut logo_url = s
        .logo
        .as_deref()
        .and_then(|id| list.iter().find(|r| r.id == id))
        .map(|r| {
            asset_view(state, org, r, None)["url"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .filter(|u| !u.is_empty());
    if logo_url.is_none()
        && portal_engine::tenancy::logo(&state.records.db, org)
            .await?
            .is_some()
    {
        logo_url = Some(org_logo_url(state, org));
    }
    let name = state
        .records
        .db
        .collection::<Document>(portal_engine::tenancy::ORGS)
        .find_one(doc! { "_id": org })
        .await?
        .and_then(|d| d.get_str("name").ok().map(str::to_owned))
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| org.to_owned());
    let (sender, _) = store::setting(&state.records.db, org, "email").await?;
    let footer = sender
        .as_ref()
        .and_then(|s| s["footer"].as_str())
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map_or_else(|| mjml::default_footer_note(&name), str::to_owned);
    let images: Vec<String> = list
        .iter()
        .filter(|r| r.values.get("kind").and_then(Value::as_str) != Some("logo"))
        .map(|r| {
            let v = asset_view(state, org, r, None);
            let size = match (v["width"].as_i64(), v["height"].as_i64()) {
                (Some(w), Some(h)) => format!(" ({w}x{h})"),
                _ => String::new(),
            };
            let shelf = if v["kind"] == "banner" {
                "Banner"
            } else {
                "Image"
            };
            format!(
                "- {shelf}: {}{size}: {}",
                v["name"].as_str().unwrap_or("untitled"),
                v["url"].as_str().unwrap_or_default()
            )
        })
        .collect();
    Ok(Ctx {
        theme: s.theme,
        brand: Brand {
            logo_url,
            name,
            footer_note: footer,
        },
        brand_images: if images.is_empty() {
            "None uploaded.".into()
        } else {
            images.join("\n")
        },
    })
}

/// A rendered email: the HTML (empty when the MJML cannot be read), every problem, and the template's own
/// placeholders.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rendered {
    pub html: String,
    pub errors: Vec<String>,
    pub detected_variables: Vec<String>,
}

/// Renders MJML as it is sent: wrapped in the header and footer, themed, the given values filled (escaped) and
/// compiled. Placeholders without a value stay as written.
pub fn render(ctx: &Ctx, source: &str, vars: &BTreeMap<String, String>) -> Rendered {
    let wrapped = mjml::wrap(source, &ctx.brand);
    let themed = ctx.theme.apply(&wrapped);
    let mut all: BTreeMap<String, String> = vars
        .iter()
        .map(|(k, v)| (k.clone(), mjml::escape(v)))
        .collect();
    all.extend(ctx.brand.vars());
    let filled = mjml::apply_vars(&themed, &all);
    let out = mjml::compile(&filled);
    Rendered {
        html: out.html,
        errors: out.errors,
        detected_variables: mjml::detect_variables(source)
            .into_iter()
            .filter(|k| !BRAND_VARS.contains(&k.as_str()))
            .collect(),
    }
}

/// The body broadcasts send for a template: its rendered HTML with the lead placeholders left in, or the plain
/// text of it when the HTML is longer than a message holds.
pub fn body_for(ctx: &Ctx, source: &str) -> String {
    let r = render(ctx, source, &BTreeMap::new());
    if r.html.is_empty() {
        return String::new();
    }
    match mjml::fit(&r.html, mjml::MJML_MAX) {
        Some(html) => html,
        None => portal_engine::mail::plain_text(&r.html)
            .chars()
            .take(mjml::MJML_MAX)
            .collect(),
    }
}

// ---- Templates ----

/// A template's MJML: its own, else its older plain body on the starter card.
pub fn mjml_of(values: &Map<String, Value>) -> String {
    match values
        .get("mjml")
        .and_then(Value::as_str)
        .filter(|m| !m.trim().is_empty())
    {
        Some(m) => m.to_owned(),
        None => mjml::from_body(
            values
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        ),
    }
}

fn files_of(state: &AppState, org: &str, values: &Map<String, Value>, key: &str) -> Vec<Value> {
    values
        .get(key)
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|f| {
                    let mut f = f.clone();
                    if let Some(id) = f["id"].as_str().map(str::to_owned) {
                        f["url"] = Value::String(file_url(state, org, &id));
                    }
                    f
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A template as the editor reads it.
pub fn template_view(state: &AppState, org: &str, r: &RecordView) -> Value {
    let v = &r.values;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default();
    let audience = if s("audience").is_empty() {
        "any"
    } else {
        s("audience")
    };
    json!({
        "id": r.id,
        "version": r.version,
        "name": s("name"),
        "slug": s("slug"),
        "audience": audience,
        "subject": s("subject"),
        "description": s("description"),
        "active": v.get("active").and_then(Value::as_bool).unwrap_or(true),
        "mjml": mjml_of(v),
        "variables": variables_of(v),
        "images": files_of(state, org, v, "images"),
        "attachments": files_of(state, org, v, "attachments"),
        "available": available(audience),
        "createdAt": r.created_at,
        "updatedAt": r.updated_at,
        "createdBy": r.created_by,
        "updatedBy": r.updated_by,
    })
}

pub async fn template(state: &AppState, org: &str, id: &str) -> ApiResult<RecordView> {
    state
        .records
        .get(org, TEMPLATES, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("Template not found."))
}

/// A change to a template (create: name and subject needed; update: any subset).
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TemplateInput {
    #[serde(default)]
    pub name: Option<String>,
    /// Stable code key (lowercase letters, digits and dashes). Derived from the name when left blank.
    #[serde(default)]
    pub slug: Option<String>,
    /// Who it is for: `any` (lead emails, with lead variables) or `static` (no variables). Older values
    /// (`business`, `partner`, …) are kept.
    #[serde(default)]
    pub audience: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub active: Option<bool>,
    /// The MJML source (at most 10,000 characters). A new template without one starts from the starter.
    #[serde(default)]
    pub mjml: Option<String>,
    /// The declared variables with their default values.
    #[serde(default)]
    pub variables: Option<Vec<VarDecl>>,
    /// The attachments to keep, as file ids already on the template (to remove some).
    #[serde(default)]
    pub attachment_ids: Option<Vec<String>>,
    /// Files uploaded to `POST /api/o/{org}/files?module=email-templates&field=attachments` to attach.
    #[serde(default)]
    pub add_attachments: Option<Vec<String>>,
}

fn text_field(
    errors: &mut BTreeMap<String, String>,
    values: &mut Map<String, Value>,
    key: &str,
    input: Option<&String>,
    required: Option<&str>,
    max: usize,
) {
    let Some(raw) = input else { return };
    let v = raw.trim();
    if v.is_empty()
        && let Some(m) = required
    {
        errors.insert(key.into(), m.into());
        return;
    }
    if v.chars().count() > max {
        errors.insert(key.into(), format!("Use at most {max} characters."));
        return;
    }
    values.insert(key.into(), v.into());
}

/// Applies `input` to `values` (empty for a new template), checking every field.
async fn apply_input(
    state: &AppState,
    org: &str,
    values: &mut Map<String, Value>,
    input: &TemplateInput,
    id: Option<&str>,
) -> ApiResult<()> {
    let creating = id.is_none();
    let mut errors = BTreeMap::new();
    let mut name = input.name.clone();
    let mut subject = input.subject.clone();
    if creating {
        name.get_or_insert_with(String::new);
        subject.get_or_insert_with(String::new);
    }
    text_field(
        &mut errors,
        values,
        "name",
        name.as_ref(),
        Some("Name is required."),
        200,
    );
    text_field(
        &mut errors,
        values,
        "subject",
        subject.as_ref(),
        Some("Subject is required."),
        300,
    );
    text_field(
        &mut errors,
        values,
        "description",
        input.description.as_ref(),
        None,
        500,
    );
    if creating || input.slug.is_some() {
        let raw = input
            .slug
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let slug = match raw {
            Some(s) => s.to_ascii_lowercase(),
            None => mjml::slugify(
                values
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
        };
        if slug.is_empty() {
            errors.insert("slug".into(), "Slug is required.".into());
        } else if mjml::slugify(&slug) != slug {
            errors.insert(
                "slug".into(),
                "Use lowercase letters, digits and dashes, e.g. welcome-email.".into(),
            );
        } else {
            values.insert("slug".into(), slug.into());
        }
    }
    if let Some(a) = &input.audience {
        if state
            .records
            .choices(org, TEMPLATES, "audience")
            .iter()
            .any(|(v, _)| v == a)
        {
            values.insert("audience".into(), a.as_str().into());
        } else {
            errors.insert("audience".into(), "Pick who the template is for.".into());
        }
    } else if creating {
        values.insert("audience".into(), "any".into());
    }
    if let Some(a) = input.active {
        values.insert("active".into(), a.into());
    } else if creating {
        values.insert("active".into(), true.into());
    }
    let mjml_src = match &input.mjml {
        Some(m) if !m.trim().is_empty() => Some(m.clone()),
        Some(_) => {
            errors.insert("mjml".into(), "The MJML is empty.".into());
            None
        }
        None if creating => Some(mjml::starter()),
        None => None,
    };
    if let Some(m) = &mjml_src {
        if m.chars().count() > mjml::MJML_MAX {
            errors.insert(
                "mjml".into(),
                format!(
                    "The MJML is too long: keep it under {} characters.",
                    mjml::MJML_MAX
                ),
            );
        } else {
            values.insert("mjml".into(), m.as_str().into());
        }
    }
    if let Some(list) = &input.variables {
        match clean_variables(list) {
            Ok(list) => {
                let text = serde_json::to_string(&list).unwrap_or_else(|_| "[]".into());
                if text.chars().count() > mjml::MJML_MAX {
                    errors.insert("variables".into(), "The variables are too long.".into());
                } else {
                    values.insert("variables".into(), text.into());
                }
            }
            Err(e) => {
                errors.insert("variables".into(), e);
            }
        }
    }
    if input.attachment_ids.is_some() || input.add_attachments.is_some() {
        let current: Vec<Value> = values
            .get("attachments")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut kept: Vec<Value> = match &input.attachment_ids {
            Some(ids) => current
                .into_iter()
                .filter(|f| f["id"].as_str().is_some_and(|i| ids.iter().any(|k| k == i)))
                .collect(),
            None => current,
        };
        let add = input.add_attachments.clone().unwrap_or_default();
        let found = files::lookup(&state.records.db, org, &add).await?;
        for id in &add {
            if kept.iter().any(|f| f["id"] == json!(id)) {
                continue;
            }
            match found.get(id) {
                Some(meta) if meta.mime.starts_with("image/") => kept.push(meta.json()),
                Some(_) => {
                    errors.insert(
                        "attachments".into(),
                        "Only image files are sent with a template.".into(),
                    );
                }
                None => {
                    errors.insert("attachments".into(), "That file was not found.".into());
                }
            }
        }
        // Videos (kept by the CRM, see `videos.rs`) count towards the same limit.
        let videos = match id {
            Some(id) => super::videos::count(state, org, id).await?,
            None => 0,
        };
        if kept.len() + videos > MAX_FILES {
            errors.insert(
                "attachments".into(),
                format!("A template sends at most {MAX_FILES} attachments."),
            );
        }
        values.insert("attachments".into(), Value::Array(kept));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(invalid(errors))
    }
}

async fn slug_taken(
    state: &AppState,
    org: &str,
    slug: &str,
    except: Option<&str>,
) -> ApiResult<bool> {
    let mut m = Map::new();
    m.insert("slug".into(), slug.into());
    Ok(state
        .records
        .all(org, TEMPLATES, &m)
        .await?
        .iter()
        .any(|r| Some(r.id.as_str()) != except))
}

fn taken() -> ApiError {
    ApiError {
        status: StatusCode::CONFLICT,
        message: "A CRM template with that slug already exists.".into(),
        extra: Some((
            "fields",
            json!({ "slug": "A CRM template with that slug already exists." }),
        )),
    }
}

pub async fn create_template(
    state: &AppState,
    org: &str,
    input: &TemplateInput,
    by: &str,
) -> ApiResult<RecordView> {
    let mut values = Map::new();
    apply_input(state, org, &mut values, input, None).await?;
    let slug = values["slug"].as_str().unwrap_or_default().to_owned();
    if slug_taken(state, org, &slug, None).await? {
        return Err(taken());
    }
    let ctx = context(state, org).await?;
    values.insert("body".into(), body_for(&ctx, &mjml_of(&values)).into());
    state
        .records
        .create(org, TEMPLATES, &values, None, &Actor::person(by))
        .await
}

pub async fn update_template(
    state: &AppState,
    org: &str,
    id: &str,
    input: &TemplateInput,
    version: Option<i64>,
    by: &str,
) -> ApiResult<RecordView> {
    let current = template(state, org, id).await?;
    let mut values = current.values.clone();
    apply_input(state, org, &mut values, input, Some(id)).await?;
    if input.slug.is_some() {
        let slug = values["slug"].as_str().unwrap_or_default().to_owned();
        if slug_taken(state, org, &slug, Some(id)).await? {
            return Err(taken());
        }
    }
    if input.mjml.is_some()
        || values
            .get("body")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
    {
        let ctx = context(state, org).await?;
        values.insert("mjml".into(), mjml_of(&values).into());
        values.insert("body".into(), body_for(&ctx, &mjml_of(&values)).into());
    }
    save(
        state,
        org,
        id,
        &values,
        version.unwrap_or(current.version),
        by,
    )
    .await
}

async fn save(
    state: &AppState,
    org: &str,
    id: &str,
    values: &Map<String, Value>,
    version: i64,
    by: &str,
) -> ApiResult<RecordView> {
    match state
        .records
        .update(org, TEMPLATES, id, values, version, &Actor::person(by))
        .await?
    {
        Outcome::Done(r) => Ok(r),
        Outcome::NotFound => Err(ApiError::not_found("Template not found.")),
        Outcome::Conflict(r) => Err(ApiError::conflict(r.json())),
    }
}

/// Adds an uploaded image to a template's library.
pub async fn add_image(
    state: &AppState,
    org: &str,
    id: &str,
    file_id: &str,
    by: &str,
) -> ApiResult<RecordView> {
    let current = template(state, org, id).await?;
    let meta = files::lookup(&state.records.db, org, &[file_id.to_owned()])
        .await?
        .remove(file_id)
        .ok_or_else(|| ApiError::not_found("Image not found."))?;
    if !EMAIL_IMAGE_TYPES.contains(&meta.mime.as_str()) {
        return Err(invalid_one(
            "file",
            "Email images must be PNG, JPG or GIF. SVG and WebP do not show in every mail app.",
        ));
    }
    let mut values = current.values.clone();
    let mut list: Vec<Value> = values
        .get("images")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !list.iter().any(|f| f["id"] == json!(file_id)) {
        if list.len() >= MAX_FILES {
            return Err(refuse(format!(
                "A template's library holds up to {MAX_FILES} images. Remove some first."
            )));
        }
        list.push(meta.json());
    }
    values.insert("images".into(), Value::Array(list));
    save(state, org, id, &values, current.version, by).await
}

pub async fn remove_image(
    state: &AppState,
    org: &str,
    id: &str,
    file_id: &str,
    by: &str,
) -> ApiResult<RecordView> {
    let current = template(state, org, id).await?;
    let mut values = current.values.clone();
    let list: Vec<Value> = values
        .get("images")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !list.iter().any(|f| f["id"] == json!(file_id)) {
        return Err(ApiError::not_found("Image not found."));
    }
    let list: Vec<Value> = list
        .into_iter()
        .filter(|f| f["id"] != json!(file_id))
        .collect();
    values.insert("images".into(), Value::Array(list));
    save(state, org, id, &values, current.version, by).await
}

/// Puts a test of a template into the outbox (`broadcast-messages`): the rendered email with the given values (the
/// declared defaults and samples fill the rest), and its attachments.
pub async fn send_test(
    state: &AppState,
    org: &str,
    id: &str,
    to: &str,
    vars: &BTreeMap<String, String>,
    by: &str,
) -> ApiResult<Value> {
    let to = to.trim().to_lowercase();
    if !portal_engine::values::is_email(&to) {
        return Err(invalid_one("to", "Enter a valid email."));
    }
    let r = template(state, org, id).await?;
    let audience = r
        .values
        .get("audience")
        .and_then(Value::as_str)
        .unwrap_or("any");
    let mut all = sample_values(audience, &variables_of(&r.values));
    all.extend(vars.iter().map(|(k, v)| (k.clone(), v.clone())));
    let ctx = context(state, org).await?;
    let out = render(&ctx, &mjml_of(&r.values), &all);
    if out.html.is_empty() {
        return Err(refuse(format!(
            "The MJML has problems: {}",
            out.errors.first().cloned().unwrap_or_default()
        )));
    }
    // Videos go as links: the outbox takes image attachments only.
    let full = super::videos::add_links(state, org, id, &out.html).await?;
    let Some(html) = mjml::fit(&full, mjml::MJML_MAX) else {
        return Err(refuse(format!(
            "This email is {} characters once rendered; an email holds at most {}. Shorten the MJML or move text into images.",
            full.chars().count(),
            mjml::MJML_MAX
        )));
    };
    let subject_raw = r
        .values
        .get("subject")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let subject: String = format!("[Test] {}", mjml::apply_vars(subject_raw, &all))
        .chars()
        .take(300)
        .collect();
    let mut values = Map::new();
    values.insert("recipient".into(), to.clone().into());
    values.insert("channel".into(), "email".into());
    values.insert("subject".into(), subject.into());
    values.insert("body".into(), html.into());
    values.insert("status".into(), "queued".into());
    if let Some(a) = r
        .values
        .get("attachments")
        .filter(|a| a.as_array().is_some_and(|l| !l.is_empty()))
    {
        values.insert("attachments".into(), a.clone());
    }
    let msg = state
        .records
        .create(org, "broadcast-messages", &values, None, &Actor::person(by))
        .await?;
    Ok(json!({ "ok": true, "message": format!("Test email queued to {to}."), "id": msg.id }))
}
