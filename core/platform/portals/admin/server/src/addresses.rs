//! A member's saved addresses (home, work, a friend's): the place a shop or a delivery asks for, kept once for every portal
//! to offer. They are the member's own: nobody else reads or changes them here, not even an owner. One of them is the
//! default; the first one saved is, and when the default goes the newest takes its place. A place can carry a pin
//! (`lat`, `lng`) and the id a places provider gave it (`placeId`), which the page fills when the person picks a place.

use crate::code_channels::own;
use crate::contact;
use crate::mails::new_id;
use crate::people::Caller;
use crate::routes::invalid;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::records::Records;
use portal_engine::values::{FieldErrors, stamp};
use serde::Deserialize;
use serde_json::{Value, json};

const ROWS: &str = "_member_addresses";
/// What one person may keep.
pub const MOST: i64 = 20;
const NOT_FOUND: &str = "This address was not found.";

fn rows(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(ROWS)
}

/// What a person writes about one address.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Address {
    /// What the person calls it: Home, Work, Mum's flat. Up to 60 characters; empty means Home.
    pub label: String,
    /// Who receives things there.
    pub name: String,
    /// A phone number with its country code, for the one who delivers.
    pub phone: String,
    /// House, street, building. Needed.
    pub line1: String,
    pub line2: String,
    /// A well-known place close by.
    pub landmark: String,
    /// Needed.
    pub city: String,
    pub state: String,
    pub postal_code: String,
    pub country: String,
    /// Latitude of the pin, from -90 to 90; with `lng`, or neither.
    pub lat: Option<f64>,
    /// Longitude of the pin, from -180 to 180.
    pub lng: Option<f64>,
    /// The id a places provider gave the place; empty for none.
    pub place_id: String,
    /// true: this is the address to offer first.
    pub is_default: bool,
}

/// The longest each text may be.
const LONGEST: [(&str, usize); 8] = [
    ("label", 60),
    ("name", 120),
    ("line1", 200),
    ("line2", 200),
    ("landmark", 160),
    ("city", 120),
    ("state", 120),
    ("country", 80),
];

impl Address {
    fn text(&self, key: &str) -> &str {
        match key {
            "label" => &self.label,
            "name" => &self.name,
            "line1" => &self.line1,
            "line2" => &self.line2,
            "landmark" => &self.landmark,
            "city" => &self.city,
            "state" => &self.state,
            "country" => &self.country,
            _ => "",
        }
    }

    /// The address with every text trimmed, or what is wrong with it.
    fn checked(&self) -> Result<Self, FieldErrors> {
        let mut e = FieldErrors::new();
        let mut me = self.clone();
        for (key, most) in LONGEST {
            if self.text(key).trim().chars().count() > most {
                e.insert(key.into(), format!("Use at most {most} characters."));
            }
        }
        for (key, words) in [
            ("line1", "Write the house and street."),
            ("city", "Write the city."),
        ] {
            if self.text(key).trim().is_empty() {
                e.insert(key.into(), words.into());
            }
        }
        if !self.phone.trim().is_empty()
            && let Err(why) = contact::number(&self.phone)
        {
            e.insert("phone".into(), why.into());
        }
        let post = self.postal_code.trim();
        let post_ok = post
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " -".contains(c));
        if !post.is_empty() && !(post_ok && (2..=12).contains(&post.len())) {
            e.insert(
                "postalCode".into(),
                "Use 2 to 12 letters or digits, like 226001 or SW1A 1AA.".into(),
            );
        }
        match (self.lat, self.lng) {
            (None, None) => {}
            (Some(lat), Some(lng)) => {
                if !(lat.is_finite() && (-90.0..=90.0).contains(&lat)) {
                    e.insert("lat".into(), "Latitude is a number from -90 to 90.".into());
                }
                if !(lng.is_finite() && (-180.0..=180.0).contains(&lng)) {
                    e.insert(
                        "lng".into(),
                        "Longitude is a number from -180 to 180.".into(),
                    );
                }
            }
            _ => {
                e.insert(
                    "lat".into(),
                    "Give both the latitude and the longitude, or neither.".into(),
                );
            }
        }
        let place = self.place_id.trim();
        if place.len() > 200 || place.contains(char::is_whitespace) {
            e.insert("placeId".into(), "This place id is not valid.".into());
        }
        if !e.is_empty() {
            return Err(e);
        }
        for text in [
            &mut me.label,
            &mut me.name,
            &mut me.phone,
            &mut me.line1,
            &mut me.line2,
            &mut me.landmark,
            &mut me.city,
            &mut me.state,
            &mut me.postal_code,
            &mut me.country,
            &mut me.place_id,
        ] {
            *text = text.trim().to_owned();
        }
        if me.label.is_empty() {
            me.label = "Home".into();
        }
        Ok(me)
    }
}

fn shown(row: &Document) -> Value {
    let text = |k: &str| row.get_str(k).unwrap_or_default();
    let when = |k: &str| row.get_datetime(k).map(|d| stamp(*d)).unwrap_or_default();
    json!({ "id": text("_id"), "label": text("label"), "name": text("name"), "phone": text("phone"),
        "line1": text("line1"), "line2": text("line2"), "landmark": text("landmark"), "city": text("city"),
        "state": text("state"), "postalCode": text("postalCode"), "country": text("country"),
        "lat": row.get_f64("lat").ok(), "lng": row.get_f64("lng").ok(), "placeId": text("placeId"),
        "isDefault": row.get_bool("isDefault").unwrap_or(false),
        "createdAt": when("createdAt"), "updatedAt": when("updatedAt") })
}

fn mine(org: &str, email: &str) -> Document {
    doc! { "orgId": org, "email": email }
}

/// Every address of one person: the default first, then the newest.
async fn all(records: &Records, org: &str, email: &str) -> ApiResult<Vec<Document>> {
    let mut found = rows(records)
        .find(mine(org, email))
        .sort(doc! { "isDefault": -1, "updatedAt": -1 })
        .limit(MOST + 1)
        .await?;
    let mut out = Vec::new();
    while found.advance().await? {
        out.push(found.deserialize_current()?);
    }
    Ok(out)
}

/// `{ items, most }`.
pub async fn list(records: &Records, org: &str, email: &str) -> ApiResult<Value> {
    let items: Vec<Value> = all(records, org, email).await?.iter().map(shown).collect();
    Ok(json!({ "items": items, "most": MOST }))
}

/// Makes this address the only default.
async fn make_default(records: &Records, org: &str, email: &str, id: &str) -> ApiResult<()> {
    let others = doc! { "orgId": org, "email": email, "_id": { "$ne": id } };
    rows(records)
        .update_many(others, doc! { "$set": { "isDefault": false } })
        .await?;
    Ok(())
}

fn fields_of(a: &Address) -> Document {
    let mut d = doc! { "label": &a.label, "name": &a.name, "phone": &a.phone, "line1": &a.line1, "line2": &a.line2,
    "landmark": &a.landmark, "city": &a.city, "state": &a.state, "postalCode": &a.postal_code,
    "country": &a.country, "placeId": &a.place_id, "updatedAt": DateTime::now() };
    if let (Some(lat), Some(lng)) = (a.lat, a.lng) {
        d.insert("lat", lat);
        d.insert("lng", lng);
    }
    d
}

/// Saves a new address (no `id`), or changes one.
pub async fn save(
    records: &Records,
    org: &str,
    who: &Caller,
    email: &str,
    id: Option<&str>,
    input: &Address,
) -> ApiResult<Value> {
    let email = own(who, email, "Only you see and change your own addresses.")?;
    let a = input.checked().map_err(invalid)?;
    let held = rows(records).count_documents(mine(org, &email)).await?;
    let id = match id {
        Some(id) => {
            let known = rows(records)
                .find_one(doc! { "_id": id, "orgId": org, "email": &email })
                .await?;
            if known.is_none() {
                return Err(ApiError::not_found(NOT_FOUND));
            }
            let mut set = fields_of(&a);
            let mut unset = doc! {};
            if a.lat.is_none() {
                unset = doc! { "lat": "", "lng": "" };
            }
            if a.is_default {
                set.insert("isDefault", true);
            }
            let mut change = doc! { "$set": set };
            if !unset.is_empty() {
                change.insert("$unset", unset);
            }
            rows(records)
                .update_one(doc! { "_id": id, "orgId": org, "email": &email }, change)
                .await?;
            id.to_owned()
        }
        None => {
            if i64::try_from(held).unwrap_or(MOST) >= MOST {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    format!("You can keep {MOST} addresses. Delete one you do not use first."),
                ));
            }
            let id = new_id();
            let mut row = fields_of(&a);
            row.insert("_id", &id);
            row.insert("orgId", org);
            row.insert("email", &email);
            row.insert("isDefault", a.is_default || held == 0);
            row.insert("createdAt", DateTime::now());
            rows(records).insert_one(row).await?;
            id
        }
    };
    let now = rows(records).find_one(doc! { "_id": &id }).await?;
    if now.is_some_and(|r| r.get_bool("isDefault").unwrap_or(false)) {
        make_default(records, org, &email, &id).await?;
    }
    list(records, org, &email).await
}

/// Takes an address away. When it was the default, the newest of the others becomes it.
pub async fn remove(
    records: &Records,
    org: &str,
    who: &Caller,
    email: &str,
    id: &str,
) -> ApiResult<Value> {
    let email = own(who, email, "Only you see and change your own addresses.")?;
    let gone = rows(records)
        .find_one_and_delete(doc! { "_id": id, "orgId": org, "email": &email })
        .await?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    if gone.get_bool("isDefault").unwrap_or(false)
        && let Some(next) = rows(records)
            .find_one(mine(org, &email))
            .sort(doc! { "updatedAt": -1 })
            .await?
    {
        let which = doc! { "_id": next.get_str("_id").unwrap_or_default() };
        rows(records)
            .update_one(which, doc! { "$set": { "isDefault": true } })
            .await?;
    }
    list(records, org, &email).await
}

/// Makes one address the default.
pub async fn set_default(
    records: &Records,
    org: &str,
    who: &Caller,
    email: &str,
    id: &str,
) -> ApiResult<Value> {
    let email = own(who, email, "Only you see and change your own addresses.")?;
    let set = doc! { "$set": { "isDefault": true } };
    let found = rows(records)
        .update_one(doc! { "_id": id, "orgId": org, "email": &email }, set)
        .await?;
    if found.matched_count == 0 {
        return Err(ApiError::not_found(NOT_FOUND));
    }
    make_default(records, org, &email, id).await?;
    list(records, org, &email).await
}

// ---- Routes ----

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/admin/members/{email}/addresses",
            get(get_all).post(post_one),
        )
        .route(
            "/o/{org}/admin/members/{email}/addresses/{id}",
            put(put_one).delete(delete_one),
        )
        .route(
            "/o/{org}/admin/members/{email}/addresses/{id}/default",
            post(post_default),
        )
}

async fn get_all(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let email = own(&who, &email, "Only you see your own addresses.")?;
    Ok(Json(list(&state.records, &org, &email).await?))
}

async fn post_one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Json(input): Json<Address>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let saved = save(&state.records, &org, &who, &email, None, &input).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn put_one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email, id)): Path<(String, String, String)>,
    Json(input): Json<Address>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(
        save(&state.records, &org, &who, &email, Some(&id), &input).await?,
    ))
}

async fn delete_one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(remove(&state.records, &org, &who, &email, &id).await?))
}

async fn post_default(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(
        set_default(&state.records, &org, &who, &email, &id).await?,
    ))
}

// ---- MCP ----

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    /// The address to change; left out, a new one is saved.
    #[serde(default)]
    id: Option<String>,
    address: Address,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct IdArgs {
    /// The address's id, from list_my_addresses.
    id: String,
}

/// The tools work for the caller themselves: addresses are nobody else's to read.
pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_my_addresses",
            "The caller's saved addresses, the default first.",
            |call: ToolCall, _: NoArgs| async move {
                let who = Caller::of_tool(&call).await?;
                list(&call.state.records, &call.org, &who.email).await
            },
        )
        .for_members(),
        McpTool::write(
            "save_my_address",
            "Save a new address for the caller, or change one (id). The first one saved is the default.",
            |call: ToolCall, a: SaveArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let email = who.email.clone();
                save(&call.state.records, &call.org, &who, &email, a.id.as_deref(), &a.address).await
            },
        )
        .for_members(),
        McpTool::write(
            "set_default_address",
            "Make one of the caller's addresses the one that is offered first.",
            |call: ToolCall, a: IdArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let email = who.email.clone();
                set_default(&call.state.records, &call.org, &who, &email, &a.id).await
            },
        )
        .for_members(),
        McpTool::write(
            "remove_my_address",
            "Delete one of the caller's saved addresses. When it was the default, the newest other one becomes it.",
            |call: ToolCall, a: IdArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let email = who.email.clone();
                remove(&call.state.records, &call.org, &who, &email, &a.id).await
            },
        )
        .for_members()
        .confirmed(),
    ]
}
