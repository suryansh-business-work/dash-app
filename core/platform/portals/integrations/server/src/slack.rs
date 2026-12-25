//! Slack: posting alerts that read well, what the bot may do in its workspace, and the channels it can post in.

use crate::Integrations;
use crate::adapters::{Options, Sent, plain};
use crate::calls::logged;
use crate::health::{TESTING, testing};
use crate::http::{Ctx, json_or_error, truncate};
use crate::oauth::value_str;
use crate::routes::{Ext, find, manager};
use crate::store::{self, Conn};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/connections/{id}/slack", get(workspace_route))
        .route("/o/{org}/connections/{id}/slack/join", post(join_route))
        .route(
            "/o/{org}/connections/{id}/slack/channel",
            put(channel_route),
        )
        .layer(Extension(ext))
}

/// The bot scopes this portal uses: `(scope, what it is for, needed to post at all)`.
const SCOPES: [(&str, &str, bool); 12] = [
    ("chat:write", "Post messages", true),
    ("channels:read", "List the public channels", false),
    ("channels:join", "Join a public channel", false),
    (
        "groups:read",
        "List the private channels it was invited to",
        false,
    ),
    (
        "chat:write.public",
        "Post to a public channel without joining it",
        false,
    ),
    (
        "chat:write.customize",
        "Post under another name and picture",
        false,
    ),
    (
        "channels:history",
        "Read the messages of public channels it is in",
        false,
    ),
    (
        "groups:history",
        "Read the messages of private channels it is in",
        false,
    ),
    (
        "channels:manage",
        "Create, rename and archive public channels, set their topic and invite people",
        false,
    ),
    (
        "groups:write",
        "The same for private channels it is in",
        false,
    ),
    ("users:read", "Show people's names instead of ids", false),
    (
        "users:read.email",
        "Find the people to invite by their email address",
        false,
    ),
];
/// Blocks in one message, at most.
const MOST_BLOCKS: usize = 50;
/// Pages of channels read at once, 200 each.
const PAGES: usize = 5;
/// Slack's own limits for a header and for one section of text.
const HEADER: usize = 150;
const SECTION: usize = 2900;

/// One Web API call with the bot token, form-encoded (every method takes that), and the scopes the token has. Slack
/// answers a refusal with HTTP 200 and `ok: false`.
async fn scoped(
    ctx: &Ctx,
    conn: &Conn,
    method: &str,
    form: &[(&str, &str)],
) -> Result<(Value, String), String> {
    let res = ctx
        .http
        .post(ctx.url(&format!("https://slack.com/api/{method}")))
        .bearer_auth(conn.secret("bot_token"))
        .form(form)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let scopes = res
        .headers()
        .get("x-oauth-scopes")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let v = json_or_error(res).await?;
    if v["ok"] == json!(true) {
        return Ok((v, scopes));
    }
    let error = value_str(&v["error"]);
    Err(match error.as_str() {
        "not_in_channel" => {
            "Slack: the bot is not in that channel; invite it with /invite first.".into()
        }
        "channel_not_found" => "Slack: no channel by that name or ID that the bot can see.".into(),
        "method_not_supported_for_channel_type" => {
            "Slack: the bot cannot join a private channel by itself; invite it with /invite.".into()
        }
        "is_archived" | "already_archived" => "Slack: that channel is archived.".into(),
        "name_taken" => "Slack: there is a channel with that name already.".into(),
        "cant_update_message" | "cant_delete_message" | "edit_window_closed" => {
            "Slack: the bot can change only its own messages, for as long as the workspace allows it."
                .into()
        }
        "message_not_found" => "Slack: that message is no longer there.".into(),
        "cant_archive_general" => "Slack: the workspace's main channel cannot be archived.".into(),
        "restricted_action" | "not_authorized" => {
            "Slack: the workspace's own settings do not let the bot do this.".into()
        }
        "invalid_auth" | "not_authed" | "token_revoked" => {
            "Slack refused the bot token; paste a current xoxb- token.".into()
        }
        "missing_scope" => format!(
            "Slack: the bot token lacks the {} scope.",
            value_str(&v["needed"])
        ),
        "" => "Slack did not accept the request.".into(),
        other => format!("Slack: {other}"),
    })
}

pub async fn call(
    ctx: &Ctx,
    conn: &Conn,
    method: &str,
    form: &[(&str, &str)],
) -> Result<Value, String> {
    scoped(ctx, conn, method, form).await.map(|(v, _)| v)
}

pub async fn test(ctx: &Ctx, conn: &Conn) -> Result<String, String> {
    let me = call(ctx, conn, "auth.test", &[]).await?;
    Ok(format!(
        "Posting to {} as {}.",
        value_str(&me["team"]),
        value_str(&me["user"])
    ))
}

/// The message as Slack's blocks: its title as a heading, the text, and a button that opens the record. A message
/// without a title and a link is only its text.
pub fn blocks(title: &str, text: &str, link: &str) -> Option<Value> {
    let (title, text, link) = (title.trim(), text.trim(), link.trim());
    let web = link.starts_with("https://") || link.starts_with("http://");
    if title.is_empty() && !web {
        return None;
    }
    let mut out = Vec::new();
    if !title.is_empty() {
        out.push(json!({ "type": "header", "text": { "type": "plain_text", "text": truncate(title, HEADER - 1) } }));
    }
    // A text that only repeats the title, or the address behind the button, says nothing more.
    let text = if web {
        text.replace(link, "")
    } else {
        text.to_owned()
    };
    let text = text.trim();
    if !text.is_empty() && text != title {
        let chars: Vec<char> = text.chars().collect();
        for part in chars.chunks(SECTION).take(10) {
            let part: String = part.iter().collect();
            out.push(json!({ "type": "section", "text": { "type": "mrkdwn", "text": part } }));
        }
    }
    if web {
        out.push(
            json!({ "type": "actions", "elements": [{ "type": "button", "url": link,
            "text": { "type": "plain_text", "text": "Open" } }] }),
        );
    }
    Some(json!(out))
}

/// A layout somebody wrote: what Slack's Block Kit Builder gives, or only its list of blocks.
pub fn layout(raw: &str) -> Result<Option<Value>, String> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let given: Value = serde_json::from_str(raw)
        .map_err(|_| "The layout is not valid JSON. Copy it from Slack's Block Kit Builder.")?;
    let list = given.get("blocks").unwrap_or(&given);
    let good = list.as_array().is_some_and(|all| {
        (1..=MOST_BLOCKS).contains(&all.len()) && all.iter().all(|b| b["type"].is_string())
    });
    if good {
        Ok(Some(list.clone()))
    } else {
        Err(format!(
            "The layout needs 1 to {MOST_BLOCKS} blocks, each with a type."
        ))
    }
}

/// Posts to a channel (the message's, else the connection's default) and links to the posted message.
pub async fn send(
    ctx: &Ctx,
    conn: &Conn,
    to: &str,
    title: &str,
    text: &str,
    options: &Options,
) -> Result<Sent, String> {
    let link = options.link.as_str();
    let channel = Some(to.trim().to_owned())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| conn.cfg("default_channel"));
    if channel.is_empty() {
        return Err("Choose a Slack channel, or set a default channel on the connection.".into());
    }
    // What a notification on a phone shows, and what is posted when there is nothing to lay out.
    let whole = plain(title, text, link);
    if whole.is_empty() {
        return Err("Slack messages need text.".into());
    }
    let own = options.layout.clone();
    let laid = own
        .or_else(|| blocks(title, text, link))
        .map(|b| b.to_string());
    let mut form = vec![
        ("channel", channel.as_str()),
        ("text", whole.as_str()),
        ("unfurl_links", "false"),
    ];
    if let Some(b) = &laid {
        form.push(("blocks", b));
    }
    let icon = if options.icon.starts_with(':') {
        "icon_emoji"
    } else {
        "icon_url"
    };
    for (key, value) in [
        ("thread_ts", &options.thread),
        ("username", &options.sender),
        (icon, &options.icon),
    ] {
        if !value.is_empty() {
            form.push((key, value));
        }
    }
    let posted = call(ctx, conn, "chat.postMessage", &form).await?;
    let (id, ts) = (value_str(&posted["channel"]), value_str(&posted["ts"]));
    // The link is a nicety: a message that went out is sent even when Slack will not say where.
    let link = call(
        ctx,
        conn,
        "chat.getPermalink",
        &[("channel", id.as_str()), ("message_ts", ts.as_str())],
    )
    .await
    .ok()
    .map(|v| value_str(&v["permalink"]))
    .filter(|l| !l.is_empty());
    Ok(Sent {
        link,
        ..Sent::new(format!("{id}/{ts}"), "sent")
    })
}

/// What the bot may do, and the channels it can see. Without the scope to list channels there are none, and the
/// permissions say why.
pub async fn workspace(ctx: &Ctx, conn: &Conn) -> Result<Value, String> {
    let (me, scopes) = scoped(ctx, conn, "auth.test", &[]).await?;
    let has = |s: &str| scopes.split(',').any(|x| x.trim() == s);
    let permissions: Vec<Value> = SCOPES
        .iter()
        .map(|(scope, what, needed)| {
            json!({ "scope": scope, "what": what, "needed": needed, "granted": has(scope) })
        })
        .collect();
    let mut kinds = Vec::new();
    if has("channels:read") {
        kinds.push("public_channel");
    }
    if has("groups:read") {
        kinds.push("private_channel");
    }
    let mut channels = Vec::new();
    let mut cursor = String::new();
    if !kinds.is_empty() {
        let kinds = kinds.join(",");
        for _ in 0..PAGES {
            let form = [
                ("types", kinds.as_str()),
                ("exclude_archived", "true"),
                ("limit", "200"),
                ("cursor", cursor.as_str()),
            ];
            let v = call(ctx, conn, "conversations.list", &form).await?;
            channels.extend(v["channels"].as_array().into_iter().flatten().map(channel));
            cursor = value_str(&v["response_metadata"]["next_cursor"]);
            if cursor.is_empty() {
                break;
            }
        }
    }
    channels.sort_by_key(|c| value_str(&c["name"]));
    Ok(json!({
        "team": value_str(&me["team"]),
        "bot": value_str(&me["user"]),
        "permissions": permissions,
        "channels": channels,
        "more": !cursor.is_empty(),
        "defaultChannel": conn.cfg("default_channel"),
    }))
}

pub fn channel(c: &Value) -> Value {
    json!({
        "id": value_str(&c["id"]),
        "name": value_str(&c["name"]),
        "private": c["is_private"] == json!(true),
        "joined": c["is_member"] == json!(true),
        "people": c["num_members"].as_u64(),
        "topic": value_str(&c["topic"]["value"]),
    })
}

/// The bot joins a public channel by itself.
pub async fn join(ctx: &Ctx, conn: &Conn, id: &str) -> Result<Value, String> {
    let v = call(ctx, conn, "conversations.join", &[("channel", id)]).await?;
    Ok(channel(&v["channel"]))
}

/* ---------------------------------- routes --------------------------------- */

async fn opened(state: &AppState, ext: &Integrations, org: &str, id: &str) -> ApiResult<Conn> {
    let (_, conn) = crate::routes::opened(ext, state, org, id).await?;
    if conn.provider.id != "slack" {
        return Err(ApiError::bad_request("This is not a Slack connection."));
    }
    Ok(conn)
}

fn refused(e: String) -> ApiError {
    ApiError::bad_request(truncate(&e, 300))
}

/// What [`workspace`] says of a stored connection.
pub async fn look(ext: &Integrations, state: &AppState, org: &str, id: &str) -> ApiResult<Value> {
    let conn = opened(state, ext, org, id).await?;
    logged(
        &state.records,
        &conn,
        "channels",
        workspace(&ext.ctx, &conn),
    )
    .await
    .map_err(refused)
}

/// Adds the bot to a channel.
pub async fn enter(
    ext: &Integrations,
    state: &AppState,
    org: &str,
    id: &str,
    channel: &str,
) -> ApiResult<Value> {
    let conn = opened(state, ext, org, id).await?;
    let channel = checked(channel)?;
    let joined = logged(
        &state.records,
        &conn,
        "join a channel",
        join(&ext.ctx, &conn, channel),
    )
    .await
    .map_err(refused)?;
    Ok(json!({ "channel": joined }))
}

/// A channel's id (`C0123ABCD`) or its #name.
fn checked(channel: &str) -> ApiResult<&str> {
    let c = channel.trim();
    let name = c.strip_prefix('#').unwrap_or(c);
    let fits = (1..=80).contains(&name.chars().count())
        && !name.contains(|x: char| x.is_whitespace() || x.is_control() || x == ',');
    if fits {
        Ok(c)
    } else {
        Err(ApiError::bad_request("Choose a channel."))
    }
}

/// Messages that name no channel go to this one from now on.
pub async fn set_channel(
    ext: &Integrations,
    state: &AppState,
    org: &str,
    id: &str,
    channel: &str,
) -> ApiResult<()> {
    let conn = opened(state, ext, org, id).await?;
    let channel = checked(channel)?;
    store::coll(&state.records.db)
        .update_one(
            doc! { "_id": &conn.id, "org": org },
            doc! { "$set": { "config.default_channel": channel, "updatedAt": store::now() }, "$inc": { "version": 1_i64 } },
        )
        .await?;
    Ok(())
}

#[derive(Deserialize)]
struct ChannelBody {
    channel: String,
}

async fn workspace_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    testing(&state, &headers, &org, TESTING)?;
    Ok(Json(look(&ext, &state, &org, &id).await?))
}

async fn join_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<ChannelBody>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    testing(&state, &headers, &org, TESTING)?;
    Ok(Json(enter(&ext, &state, &org, &id, &b.channel).await?))
}

async fn channel_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<ChannelBody>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    set_channel(&ext, &state, &org, &id, &b.channel).await?;
    let d = find(&state, &org, &id).await?;
    Ok(Json(store::view(&ext.vault, &d)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lays_an_alert_out() {
        assert_eq!(blocks("", "Just a text", ""), None);
        assert_eq!(layout(" "), Ok(None));
        let one = json!([{ "type": "divider" }]);
        assert_eq!(layout(&one.to_string()), Ok(Some(one.clone())));
        assert_eq!(layout(&json!({ "blocks": one }).to_string()), Ok(Some(one)));
        for bad in ["{", "[]", "{}", "[{}]", "[1]"] {
            assert!(layout(bad).is_err(), "{bad}");
        }
        assert_eq!(blocks(" ", "Just a text", "not an address"), None);
        let all = blocks(
            "New ticket",
            "Ticket 42 is waiting\nhttps://x.example/t/42",
            "https://x.example/t/42",
        )
        .unwrap();
        assert_eq!(all[0]["text"]["text"], "New ticket");
        assert_eq!(all[1]["text"]["text"], "Ticket 42 is waiting");
        assert_eq!(all[2]["elements"][0]["url"], "https://x.example/t/42");
        // The title said twice is said once, and a long text goes into several sections.
        let same = blocks("Paid", "Paid", "").unwrap();
        assert_eq!(same.as_array().unwrap().len(), 1);
        let long = blocks("Log", &"é".repeat(SECTION + 5), "").unwrap();
        assert_eq!(long[2]["text"]["text"], "é".repeat(5));
        let head = blocks(&"x".repeat(400), "", "").unwrap();
        assert!(head[0]["text"]["text"].as_str().unwrap().chars().count() <= HEADER);
    }
}
