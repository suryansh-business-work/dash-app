//! "Download my data": everything Admin holds about the signed-in person, as one file they can keep. Only they get it, not
//! an owner either. Other portals hold their own data about the same person; the file says which, so they can ask there.
//! Private values (date of birth, address) are included, because they are the person's own. Nothing secret is: not an
//! identity document's number or files, not a code, not another person's words except what the person wrote themselves.

use crate::addresses;
use crate::call_records;
use crate::chat::{self, Gather};
use crate::code_channels::{self, own};
use crate::identity;
use crate::people::{self, Caller, HISTORY};
use crate::routes::{now_rfc3339, str_of};
use crate::{activity, health, payments};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use portal_engine::values::stamp;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const ONLY_YOU: &str = "Only you can download your own data.";
/// The most chat messages put in the file, the newest.
const MESSAGES: i64 = 2000;

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/admin/members/{email}/export", get(download))
}

/// The records of a module that are about this person, by the field that names them.
async fn about(
    records: &Records,
    org: &str,
    module: &str,
    field: &str,
    email: &str,
) -> ApiResult<Vec<RecordView>> {
    let matching = Map::from_iter([(field.to_owned(), json!(email))]);
    records.all(org, module, &matching).await
}

/// A record as the file shows it: its values and when it was made.
fn plain(r: &RecordView) -> Value {
    json!({ "id": r.id, "values": r.values, "createdAt": r.created_at, "updatedAt": r.updated_at })
}

fn list(rows: &[RecordView]) -> Vec<Value> {
    rows.iter().map(plain).collect()
}

/// Where else somebody may hold data about this person: the portals they open.
fn elsewhere(portals: &[String]) -> Vec<String> {
    portals
        .iter()
        .filter(|p| p.as_str() != "admin")
        .cloned()
        .collect()
}

pub async fn collect(records: &Records, org: &str, who: &Caller, email: &str) -> ApiResult<Value> {
    let email = own(who, email, ONLY_YOU)?;
    let members = tenancy::members(&records.db, org).await?;
    let access = members.iter().find(|m| m.email == email);
    let profile = people::profile_of(records, org, &email).await?;
    let badges = records.all(org, "badges", &Map::new()).await?;
    let badge_name = |id: &str| {
        badges
            .iter()
            .find(|b| b.id == id)
            .map_or(String::new(), |b| str_of(&b.values, "title").to_owned())
    };
    let awards: Vec<Value> = about(records, org, "badge-awards", "email", &email)
        .await?
        .iter()
        .map(|a| json!({ "badge": badge_name(str_of(&a.values, "badge")), "status": str_of(&a.values, "status"), "given": str_of(&a.values, "given"),
            "reason": str_of(&a.values, "reason"), "at": a.created_at }))
        .collect();
    let waits = records
        .db
        .collection::<mongodb::bson::Document>("_location_waitlist")
        .find(doc! { "orgId": org, "email": &email })
        .await?
        .gather()
        .await?;
    let waits: Vec<Value> = waits
        .iter()
        .map(|w| json!({ "city": w.get_str("city").unwrap_or_default(), "status": w.get_str("status").unwrap_or_default(),
            "at": w.get_datetime("at").map(|d| stamp(*d)).unwrap_or_default() }))
        .collect();
    let said = chat::coll(&records.db, chat::MESSAGES)
        .find(doc! { "orgId": org, "from": &email })
        .sort(doc! { "at": -1 })
        .limit(MESSAGES)
        .await?
        .gather()
        .await?;
    let words: Vec<Value> = said.iter().map(chat::message_json).collect();
    let recorded = chat::coll(&records.db, call_records::RECORDINGS)
        .find(doc! { "orgId": org, "agreed": &email, "seconds": { "$gt": 0 } })
        .sort(doc! { "at": -1 })
        .limit(MESSAGES)
        .await?
        .gather()
        .await?;
    let recorded: Vec<Value> = recorded
        .iter()
        .map(|r| json!({ "askedBy": r.get_str("by").unwrap_or_default(), "at": r.get_datetime("at").map(|d| stamp(*d)).unwrap_or_default(),
            "seconds": r.get_f64("seconds").unwrap_or(0.0), "deleted": r.get_datetime("deletedAt").is_ok() }))
        .collect();
    let mut codes = code_channels::read(records, org, &email).await?;
    codes["check"] = Value::Null;
    let own_docs = identity::mine(records, org, &email).await?;
    let portals = access.map(|m| m.portals.clone()).unwrap_or_default();
    Ok(json!({
        "about": "What the Admin portal of this organization holds about you.",
        "organization": tenancy::org_name(&records.db, org).await?,
        "person": email,
        "madeAt": now_rfc3339(),
        "access": access.map(|m| json!({ "role": m.role, "portals": m.portals })),
        "profile": profile.as_ref().map(plain),
        "history": list(&about(records, org, HISTORY, "email", &email).await?),
        "accessChanges": list(&about(records, org, people::CHANGES, "email", &email).await?),
        "approvalsYouAsked": list(&about(records, org, "approvals", "requestedBy", &email).await?),
        "badges": awards,
        "accountHealth": health::read(records, org, who, &email).await?,
        "daysYouWereHere": activity::year(records, org, who, &email).await?,
        "identityDocuments": own_docs,
        "payments": payments::all(records, org, &email).await?,
        "addresses": addresses::list(records, org, &email).await?["items"],
        "signInCodes": codes,
        "plansYouWaitFor": list(&about(records, org, "membership-subscribers", "email", &email).await?),
        "placesYouWaitFor": waits,
        "teamChatMessages": words,
        "recordedCallsYouAgreedTo": recorded,
        "notIncluded": ["A document's number and files, or a code: they are never kept in a form that can be given out.",
            "Other people's words in a conversation."],
        "alsoAsk": elsewhere(&portals),
    }))
}

async fn download(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
) -> ApiResult<Response> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let all = collect(&state.records, &org, &who, &email).await?;
    let mut res = Json(all).into_response();
    let name = format!(
        "attachment; filename=\"my-data-{}.json\"",
        now_rfc3339().chars().take(10).collect::<String>()
    );
    if let Ok(v) = HeaderValue::from_str(&name) {
        res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

/// The tool gives the caller their own data, and nobody else's.
pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "export_my_data",
            "Everything the Admin portal holds about the caller: details, access, history, badges, account health, addresses, chat messages they wrote. Other portals hold their own; the answer says which.",
            |call: ToolCall, _: NoArgs| async move {
                let who = Caller::of_tool(&call).await?;
                collect(&call.state.records, &call.org, &who, &who.email.clone()).await
            },
        )
        .for_members(),
    ]
}
