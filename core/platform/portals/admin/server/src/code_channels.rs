//! Where a member's sign-in codes go: their email, WhatsApp or SMS. Only the member chooses. A number can carry a code only
//! after they proved it is theirs (`contact`: Communications sends a code, Integrations checks it), and one way always
//! stays on, so nobody locks themselves out. The choice is told to the other portals (`admin.code-channels.snapshot`); the
//! sign-in portal sends the codes.

use crate::contact::{self, Ask};
use crate::mails::new_id;
use crate::onboarding::say;
use crate::people::{self, Caller, phone_key};
use crate::routes::{one, str_of};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::records::Records;
use portal_engine::seal::mask;
use serde::Deserialize;
use serde_json::{Value, json};

const ROWS: &str = "_code_channels";
const SNAPSHOT: &str = "admin.code-channels.snapshot";
/// The ways a code can go, as the sign-in shows them.
pub const CHANNELS: [(&str, &str); 3] =
    [("email", "Email"), ("whatsapp", "WhatsApp"), ("sms", "SMS")];

fn rows(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(ROWS)
}

fn key(org: &str, email: &str) -> String {
    format!("{org}|{email}")
}

/// One way a code can go, as one person has it now.
struct Way {
    channel: &'static str,
    label: &'static str,
    /// What the code goes to, hidden but for the last digits; empty when there is none.
    address: String,
    has_address: bool,
    /// The number was proven (an email always is).
    usable: bool,
    /// Chosen, and usable.
    on: bool,
}

/// The number a channel would use, from the person's details.
fn number_for(channel: &str, profile: Option<&portal_engine::records::RecordView>) -> String {
    let get = |k: &str| profile.map_or("", |p| str_of(&p.values, k)).to_owned();
    match channel {
        "sms" => get("phone"),
        _ => Some(get("whatsapp"))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| get("phone")),
    }
}

async fn ways(records: &Records, org: &str, email: &str) -> ApiResult<Vec<Way>> {
    let profile = people::profile_of(records, org, email).await?;
    let saved = rows(records)
        .find_one(doc! { "_id": key(org, email) })
        .await?
        .unwrap_or_default();
    let chosen = |c: &str| {
        saved
            .get_document("on")
            .ok()
            .and_then(|d| d.get_bool(c).ok())
            .unwrap_or(c == "email")
    };
    let mut all: Vec<Way> = CHANNELS
        .iter()
        .map(|(channel, label)| {
            if *channel == "email" {
                return Way {
                    channel,
                    label,
                    address: email.to_owned(),
                    has_address: true,
                    usable: true,
                    on: chosen(channel),
                };
            }
            let number = number_for(channel, profile.as_ref());
            let proven = saved
                .get_document("verified")
                .ok()
                .and_then(|d| d.get_str(channel).ok())
                .map(str::to_owned);
            let usable = !number.is_empty() && proven == phone_key(&number);
            Way {
                channel,
                label,
                address: if number.is_empty() {
                    String::new()
                } else {
                    mask(&number)
                },
                has_address: !number.is_empty(),
                usable,
                on: chosen(channel) && usable,
            }
        })
        .collect();
    // A number that changed leaves nothing on: the email is the way back in.
    if !all.iter().any(|w| w.on) {
        all[0].on = true;
    }
    Ok(all)
}

fn note(way: &Way, last: bool) -> &'static str {
    if way.channel == "email" {
        return if last {
            "This is the only way you get codes now. Confirm another number to change it."
        } else {
            "The email address you sign in with."
        };
    }
    if !way.has_address {
        return if way.channel == "sms" {
            "Add your phone number in your details first."
        } else {
            "Add your WhatsApp or phone number in your details first."
        };
    }
    if !way.usable {
        return "Confirm that this number is yours to use it.";
    }
    if last && way.on {
        return "This is the only way you get codes now. Turn on another one first.";
    }
    ""
}

/// The ways, the rules for each, and how the last number check went.
pub async fn read(records: &Records, org: &str, email: &str) -> ApiResult<Value> {
    let all = ways(records, org, email).await?;
    let on = all.iter().filter(|w| w.on).count();
    let channels: Vec<Value> = all
        .iter()
        .map(|w| {
            let last = w.on && on == 1;
            json!({ "channel": w.channel, "label": w.label, "address": w.address, "on": w.on, "usable": w.usable,
                "canToggle": if w.on { !last } else { w.usable },
                "canVerify": w.channel != "email" && w.has_address && !w.usable,
                "note": note(w, last) })
        })
        .collect();
    let check = contact::latest(records, org, email)
        .await?
        .map(|r| contact::standing(&r));
    Ok(json!({ "email": email, "channels": channels, "check": check }))
}

/// Tells the other portals which ways a person's codes may go.
async fn tell(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    let on: Vec<&str> = ways(records, org, email)
        .await?
        .iter()
        .filter(|w| w.on)
        .map(|w| w.channel)
        .collect();
    let values = json!({ "email": email, "channels": on });
    let data =
        json!({ "id": new_id(), "title": email, "source": null, "changed": [], "values": values });
    say(
        records,
        vec![Envelope::new(SNAPSHOT, "admin", org, email, 0, data)],
    )
    .await
}

/// Tells again after the person changed their number, when they ever chose anything.
pub async fn number_changed(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    if rows(records)
        .find_one(doc! { "_id": key(org, email) })
        .await?
        .is_some()
    {
        tell(records, org, email).await?;
    }
    Ok(())
}

/// The person themselves: what is theirs alone is refused to everybody else, owners too.
pub fn own(who: &Caller, email: &str, why: &str) -> ApiResult<String> {
    let email = email.trim().to_lowercase();
    if email == who.email {
        Ok(email)
    } else {
        Err(ApiError::forbidden(why))
    }
}

const ONLY_YOU: &str = "Only you choose where your own codes go.";

fn channel_of(raw: &str) -> ApiResult<&'static str> {
    CHANNELS
        .iter()
        .map(|c| c.0)
        .find(|c| *c == raw.trim())
        .ok_or_else(|| one("channel", "Choose email, WhatsApp or SMS."))
}

/// Switches one way on or off.
pub async fn set(
    records: &Records,
    org: &str,
    who: &Caller,
    email: &str,
    (channel, enabled): (&str, bool),
) -> ApiResult<Value> {
    let email = own(who, email, ONLY_YOU)?;
    let channel = channel_of(channel)?;
    let all = ways(records, org, &email).await?;
    let way = all.iter().find(|w| w.channel == channel);
    let way = way.ok_or_else(|| one("channel", "Choose email, WhatsApp or SMS."))?;
    if enabled && !way.usable {
        return Err(one("channel", "Confirm that this number is yours first."));
    }
    if !enabled && way.on && all.iter().filter(|w| w.on).count() == 1 {
        return Err(one(
            "channel",
            "Keep one way on, or you could not get a code. Turn on another one first.",
        ));
    }
    let set = doc! { format!("on.{channel}"): enabled, "orgId": org, "email": &email };
    let upsert = mongodb::options::UpdateOptions::builder()
        .upsert(true)
        .build();
    rows(records)
        .update_one(doc! { "_id": key(org, &email) }, doc! { "$set": set })
        .with_options(upsert)
        .await?;
    tell(records, org, &email).await?;
    read(records, org, &email).await
}

/// The number was proven by a code: it carries codes from now on.
pub async fn proved(
    records: &Records,
    org: &str,
    email: &str,
    channel: &str,
    number: &str,
) -> ApiResult<()> {
    let Some(proof) = phone_key(number) else {
        return Ok(());
    };
    let set = doc! { format!("verified.{channel}"): proof, format!("on.{channel}"): true, "orgId": org, "email": email };
    let upsert = mongodb::options::UpdateOptions::builder()
        .upsert(true)
        .build();
    rows(records)
        .update_one(doc! { "_id": key(org, email) }, doc! { "$set": set })
        .with_options(upsert)
        .await?;
    tell(records, org, email).await
}

/// Asks for a code to the number of a channel, so the person can prove it is theirs.
pub async fn verify(
    records: &Records,
    org: &str,
    who: &Caller,
    email: &str,
    channel: &str,
) -> ApiResult<Value> {
    let email = own(who, email, ONLY_YOU)?;
    let channel = channel_of(channel)?;
    if channel == "email" {
        return Err(one(
            "channel",
            "Your email address needs no code. Pick WhatsApp or SMS.",
        ));
    }
    let profile = people::profile_of(records, org, &email).await?;
    let raw = number_for(channel, profile.as_ref());
    if raw.is_empty() {
        return Err(one(
            "channel",
            "Add your phone number in your details first.",
        ));
    }
    let number = contact::number(&raw).map_err(|why| one("channel", why))?;
    if contact::just_asked(records, org, "channel", &number).await? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "A code was just sent. Use it, or wait a minute and ask again.",
        ));
    }
    let ask = Ask {
        purpose: "channel",
        who: &email,
        channel,
        identifier: &number,
        secret: "",
        ip: "",
    };
    contact::ask(records, org, &ask).await?;
    read(records, org, &email).await
}

// ---- Routes ----

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/admin/members/{email}/code-channels",
            get(get_ways).put(put_way),
        )
        .route(
            "/o/{org}/admin/members/{email}/code-channels/verify",
            post(post_verify),
        )
}

async fn get_ways(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let email = own(&who, &email, ONLY_YOU)?;
    Ok(Json(read(&state.records, &org, &email).await?))
}

#[derive(Deserialize)]
struct Choice {
    channel: String,
    enabled: bool,
}

async fn put_way(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Json(input): Json<Choice>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let way = (input.channel.as_str(), input.enabled);
    Ok(Json(set(&state.records, &org, &who, &email, way).await?))
}

#[derive(Deserialize)]
struct Which {
    channel: String,
}

async fn post_verify(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Json(input): Json<Which>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(
        verify(&state.records, &org, &who, &email, &input.channel).await?,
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
struct WayArgs {
    /// email, whatsapp or sms.
    channel: String,
    /// true: codes may go there. false: they may not.
    enabled: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct VerifyArgs {
    /// whatsapp or sms.
    channel: String,
}

/// The tools work for the caller themselves: where their own codes go is nobody else's to change.
pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_code_channels",
            "Where the caller's sign-in codes go (email, WhatsApp, SMS), which numbers are confirmed, and how the last number check went.",
            |call: ToolCall, _: NoArgs| async move {
                let who = Caller::of_tool(&call).await?;
                read(&call.state.records, &call.org, &who.email).await
            },
        )
        .for_members(),
        McpTool::write(
            "set_code_channel",
            "Turn one way on or off for the caller's own sign-in codes. A number must be confirmed first, and one way stays on.",
            |call: ToolCall, a: WayArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let email = who.email.clone();
                set(&call.state.records, &call.org, &who, &email, (&a.channel, a.enabled)).await
            },
        )
        .for_members(),
        McpTool::write(
            "verify_code_channel",
            "Ask for a code on the caller's own WhatsApp or SMS number, to prove the number is theirs. The code is typed on a page, never here.",
            |call: ToolCall, a: VerifyArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let email = who.email.clone();
                verify(&call.state.records, &call.org, &who, &email, &a.channel).await
            },
        )
        .for_members(),
    ]
}
