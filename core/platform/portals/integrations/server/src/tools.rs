//! The MCP tools for connections. They answer what the Connections page shows; a key, a token or an address for
//! webhooks is never in an answer, and a key cannot be set here.

use crate::Integrations;
use crate::calls::{self, CallsQuery};
use crate::carrier::{self, RecordsQuery};
use crate::ops_tools;
use crate::providers;
use crate::routes::{SendBody, activate, choose_default, find, views};
use crate::store::{self, Conn};
use crate::webhooks::{self, LogQuery};
use crate::{
    access, ai_tools, health, mailbox, models, payments_tools, portals_map, reconcile,
    services_tools, shipping_tools, slack, slot_status, social, social_sync, templates, warmup,
    whatsapp,
};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct IdArgs {
    /// The connection's id, from `list_connections`.
    connection: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct DeliveryArgs {
    /// The delivery's id, from the records of the module `deliveries`.
    delivery: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SwitchArgs {
    /// The connection's id, from `list_connections`.
    connection: String,
    /// true switches it on, false off.
    active: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PostsArgs {
    /// Only posts to this connection.
    #[serde(default)]
    connection: String,
    /// Only posts that ended so: handled, unknown, ignored, off, failed, refused or unreadable.
    #[serde(default)]
    result: String,
    /// How many, at most 200.
    #[serde(default)]
    limit: i64,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct CallsArgs {
    /// Only calls made for this connection.
    #[serde(default)]
    connection: String,
    /// Only calls that went wrong.
    #[serde(default)]
    failed: bool,
    /// How many, at most 200.
    #[serde(default)]
    limit: i64,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PostArgs {
    /// The post's id, from `list_webhook_posts`.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct RecordsArgs {
    /// The connection's id, from `list_connections`.
    connection: String,
    /// The page, from 0.
    #[serde(default)]
    page: usize,
    /// Only calls to this number.
    #[serde(default)]
    number: String,
    /// Only calls from this number.
    #[serde(default)]
    from: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct CallArgs {
    /// The connection's id, from `list_connections`.
    connection: String,
    /// The call's id, from `list_carrier_calls`.
    call: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AssignArgs {
    /// The portal's id, from `list_portal_connections`.
    portal: String,
    /// What the connection is used for, like email or whatsapp: a slot from `list_portal_connections`.
    slot: String,
    /// The connection's id; empty for the slot's default.
    #[serde(default)]
    connection: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ChannelArgs {
    /// The connection's id, from `list_connections`.
    connection: String,
    /// The channel's id, from `get_slack_workspace`.
    channel: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ModelArgs {
    /// The connection's id, from `list_connections`.
    connection: String,
    /// The model's id, from `list_ai_models`.
    model: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct MessageArgs {
    /// The connection's id, from `list_connections`.
    connection: String,
    /// The phone number, with its country code.
    to: String,
    /// The template's name; empty for plain text.
    #[serde(default)]
    template: String,
    /// The template's language; empty for the connection's.
    #[serde(default)]
    language: String,
    /// The text, or one value of the template per line.
    #[serde(default)]
    text: String,
    /// The https address of the picture, video or document on top.
    #[serde(default)]
    media_url: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct CostArgs {
    /// marketing, utility, authentication or service.
    category: String,
    /// A phone number, or only a country's calling code, like 91.
    #[serde(default)]
    to: String,
    /// How many messages; 1 when left out.
    #[serde(default)]
    count: Option<u64>,
}

fn open(ext: &Integrations, d: &mongodb::bson::Document) -> ApiResult<Conn> {
    store::open(&ext.vault, d).map_err(ApiError::bad_request)
}

async fn providers_list(_: ToolCall, _: NoArgs) -> ApiResult<Value> {
    let all: Vec<Value> = providers::registry()
        .providers
        .iter()
        .map(|p| {
            json!({ "id": p.id, "name": p.name, "usedFor": providers::slot_name(p.slot()), "summary": p.summary,
                "docs": p.docs, "setup": p.setup,
                "needs": p.fields.iter().map(|f| json!({ "label": f.label, "required": f.required, "secret": f.secret,
                    "help": f.help })).collect::<Vec<_>>() })
        })
        .collect();
    Ok(json!({ "providers": all }))
}

#[allow(clippy::too_many_lines)]
pub fn tools(ext: &Arc<Integrations>) -> Vec<McpTool> {
    let (e1, e2, e3, e4, e5, e6, e7, e8, e9, e10) = (
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
    );
    let mut all = vec![
        McpTool::read(
            "list_providers",
            "Every provider an organization can connect, what it is used for and which keys a person has to enter. Keys \
             are entered in the portal, never here.",
            providers_list,
        ),
        McpTool::read(
            "list_connections",
            "The organization's connections: provider, what each is used for, whether it is the default, switched on and \
             working, and its last test. Keys are never shown, only which are set.",
            move |call: ToolCall, _: NoArgs| {
                let ext = e1.clone();
                async move { Ok(json!({ "connections": views(&call.state, &ext, &call.org).await? })) }
            },
        ),
        McpTool::read(
            "list_connections_needing_attention",
            "Connections somebody should look at, worst first: failed, waiting for a sign-in, sign-in ending, low \
             credit, never tested, templates not readable.",
            move |call: ToolCall, _: NoArgs| {
                let ext = e2.clone();
                async move { Ok(json!({ "items": health::attention(&ext, &call.state.records, &call.org).await? })) }
            },
        ),
        McpTool::read(
            "diagnose_connection",
            "Why a connection does not send or report: its state, last test, sign-in, the provider's posts and their \
             signatures, delivery reports, waiting tries and templates. The provider is not called.",
            move |call: ToolCall, a: IdArgs| {
                let ext = e3.clone();
                async move {
                    let d = find(&call.state, &call.org, &a.connection).await?;
                    Ok(json!({ "checks": health::diagnostics(&ext, &call.state.records, &d).await? }))
                }
            },
        ),
        McpTool::write(
            "test_connection",
            "Ask the provider whether a connection's keys work. Nothing is sent to anybody. A failed test stops sends \
             through it until one passes.",
            move |call: ToolCall, a: IdArgs| {
                let ext = e4.clone();
                async move {
                    let d = find(&call.state, &call.org, &a.connection).await?;
                    let t = health::test(&ext, &call.state.records, &d, &call.actor.email).await?;
                    Ok(json!({ "ok": t.result.is_ok(), "message": t.result.unwrap_or_else(|e| e), "durationMs": t.millis }))
                }
            },
        ),
        McpTool::write(
            "set_default_connection",
            "Make a connection the one its kind of message goes through, and switch it on. Every portal sends through it \
             from then on.",
            move |call: ToolCall, a: IdArgs| {
                let ext = e5.clone();
                async move {
                    choose_default(&call.state, &call.org, &a.connection).await?;
                    Ok(json!({ "connections": views(&call.state, &ext, &call.org).await? }))
                }
            },
        )
        .confirmed(),
        McpTool::write(
            "switch_connection",
            "Switch a connection on or off. Switched off, nothing is sent through it, even when it is the default.",
            move |call: ToolCall, a: SwitchArgs| {
                let ext = e6.clone();
                async move {
                    activate(&call.state, &ext, &call.org, &a.connection, a.active).await?;
                    Ok(json!({ "connections": views(&call.state, &ext, &call.org).await? }))
                }
            },
        )
        .confirmed(),
        McpTool::read(
            "list_webhook_posts",
            "What providers posted to the connections (messages, delivery reports, news of templates) and what came of it. \
             Numbers and addresses are shortened.",
            |call: ToolCall, a: PostsArgs| async move {
                let q = LogQuery {
                    connection: a.connection,
                    result: a.result,
                    limit: a.limit,
                };
                Ok(json!({ "webhooks": webhooks::rows(&call.state.records, &call.org, &q).await? }))
            },
        ),
        McpTool::write(
            "replay_webhook_post",
            "Handle a provider's post again, while its content is still kept (3 days). Doing it twice changes nothing.",
            move |call: ToolCall, a: PostArgs| {
                let ext = e7.clone();
                async move { webhooks::again(&ext, &call.state, &call.org, &a.id, &call.actor.email).await }
            },
        ),
        McpTool::read(
            "list_provider_calls",
            "The requests made to providers: address, answer and time, without keys or contents. Kept for two weeks.",
            |call: ToolCall, a: CallsArgs| async move {
                let q = CallsQuery {
                    connection: a.connection,
                    failed: a.failed,
                    limit: a.limit,
                };
                Ok(json!({ "calls": calls::rows(&call.state.records, &call.org, &q).await? }))
            },
        ),
        McpTool::write(
            "sync_whatsapp_templates",
            "Read a WhatsApp connection's approved templates from its provider now. They are read every six hours anyway.",
            move |call: ToolCall, a: IdArgs| {
                let ext = e8.clone();
                async move {
                    let d = find(&call.state, &call.org, &a.connection).await?;
                    let count = templates::sync(&ext, &call.state.records, &d).await?;
                    Ok(json!({ "count": count, "busy": count.is_none() }))
                }
            },
        ),
        McpTool::read(
            "get_carrier_balance",
            "The credit left at an SMS or calling provider (Twilio, Plivo, Vobiz, Vonage, Fast2SMS).",
            move |call: ToolCall, a: IdArgs| {
                let ext = e9.clone();
                async move {
                    let d = find(&call.state, &call.org, &a.connection).await?;
                    let conn = open(&ext, &d)?;
                    let b = carrier::keep_balance(&ext, &call.state.records, &conn).await?;
                    Ok(json!({ "balance": b, "low": carrier::is_low(&conn, &b) }))
                }
            },
        ),
        McpTool::read(
            "list_carrier_calls",
            "The calls a calling provider (Twilio, Plivo, Vobiz, Exotel) has on record, newest first: who, how long, what \
             it cost.",
            move |call: ToolCall, a: RecordsArgs| {
                let ext = e10.clone();
                async move {
                    let d = find(&call.state, &call.org, &a.connection).await?;
                    let conn = open(&ext, &d)?;
                    let q = RecordsQuery {
                        page: a.page,
                        number: a.number,
                        from: a.from,
                    };
                    carrier::read_records(&ext, &call.state.records, &conn, &q).await
                }
            },
        ),
    ];
    all.extend(looking(ext));
    all.extend(changing(ext));
    all.extend(ai_tools::tools(ext));
    all.extend(shipping_tools::tools(ext));
    all.extend(payments_tools::tools(ext));
    all.extend(services_tools::tools(ext));
    all.extend(slot_status::tools());
    all.extend(ops_tools::tools(ext));
    all.extend(crate::media::tools(ext));
    all.extend(access::tools());
    all
}

/// The tools that look at one connection's account.
fn looking(ext: &Arc<Integrations>) -> Vec<McpTool> {
    let (e1, e2, e3, e4, e5) = (
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
    );
    vec![
        McpTool::read(
            "list_portal_connections",
            "Every portal with the connection it sends through in each slot: one kept for it, or the default, and why \
             nothing would go out.",
            |call: ToolCall, _: NoArgs| async move {
                Ok(json!({ "portals": portals_map::map(&call.state, &call.org).await? }))
            },
        ),
        McpTool::read(
            "get_slack_workspace",
            "What the Slack bot may do and what it still lacks, and the channels it can see and is in.",
            move |call: ToolCall, a: IdArgs| {
                let ext = e1.clone();
                async move { slack::look(&ext, &call.state, &call.org, &a.connection).await }
            },
        ),
        McpTool::read(
            "get_carrier_call",
            "Everything a calling provider keeps about one call: its cost in parts, lines and how it ended.",
            move |call: ToolCall, a: CallArgs| {
                let ext = e2.clone();
                async move {
                    let d = find(&call.state, &call.org, &a.connection).await?;
                    let conn = open(&ext, &d)?;
                    carrier::read_call(&ext, &call.state.records, &conn, &a.call).await
                }
            },
        ),
        McpTool::read(
            "check_whatsapp_number",
            "How a WhatsApp number stands: its name's review, quality rating and how many new people it may write to a \
             day (Meta, WAPI, Gupshup, AiSensy).",
            move |call: ToolCall, a: IdArgs| {
                let ext = e3.clone();
                async move {
                    let d = find(&call.state, &call.org, &a.connection).await?;
                    let conn = open(&ext, &d)?;
                    Ok(json!({ "checks": whatsapp::look(&ext, &call.state.records, &conn).await? }))
                }
            },
        ),
        McpTool::read(
            "check_whatsapp_message",
            "Would this WhatsApp message be taken, and what would it cost? Checks the number, the template and its \
             values, and the file. Nothing is sent.",
            move |call: ToolCall, a: MessageArgs| {
                let ext = e4.clone();
                async move {
                    let d = find(&call.state, &call.org, &a.connection).await?;
                    let body = SendBody {
                        to: a.to,
                        template: a.template,
                        language: a.language,
                        body: a.text,
                        media_url: a.media_url,
                        ..SendBody::default()
                    };
                    whatsapp::preflight(&ext, &call.state.records, &d, &body).await
                }
            },
        ),
        McpTool::read(
            "estimate_whatsapp_cost",
            "What a number of WhatsApp messages costs by the organization's own price list (Message prices).",
            |call: ToolCall, a: CostArgs| async move {
                let q = whatsapp::CostQuery {
                    category: a.category,
                    to: a.to,
                    count: a.count,
                };
                whatsapp::estimate(&call.state.records, &call.org, &q).await
            },
        ),
        McpTool::read(
            "list_ai_models",
            "The models an AI connection's key can use, read from the provider now: what they cost, and when one is \
             switched off, where the provider says so.",
            move |call: ToolCall, a: IdArgs| {
                let ext = e5.clone();
                async move { models::list(&ext, &call.state, &call.org, &a.connection).await }
            },
        ),
    ]
}

/// The tools that change what connections do.
fn changing(ext: &Arc<Integrations>) -> Vec<McpTool> {
    let (read, subscribe, revoke) = (ext.clone(), ext.clone(), ext.clone());
    let (e1, e2, e3, e4, e5, e6) = (
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
        ext.clone(),
    );
    vec![
        McpTool::write(
            "assign_portal_connection",
            "Let a portal send through another connection of a slot, or through the slot's default again.",
            |call: ToolCall, a: AssignArgs| async move {
                portals_map::assign(&call.state, &call.org, &a.portal, &a.slot, &a.connection)
                    .await?;
                Ok(json!({ "portals": portals_map::map(&call.state, &call.org).await? }))
            },
        )
        .confirmed(),
        McpTool::write(
            "join_slack_channel",
            "Add the Slack bot to a public channel, so it can post there.",
            move |call: ToolCall, a: ChannelArgs| {
                let ext = e1.clone();
                async move {
                    slack::enter(&ext, &call.state, &call.org, &a.connection, &a.channel).await
                }
            },
        )
        .confirmed(),
        McpTool::write(
            "set_slack_default_channel",
            "Choose the Slack channel for messages that name none.",
            move |call: ToolCall, a: ChannelArgs| {
                let ext = e2.clone();
                async move {
                    slack::set_channel(&ext, &call.state, &call.org, &a.connection, &a.channel)
                        .await?;
                    Ok(json!({ "defaultChannel": a.channel.trim() }))
                }
            },
        )
        .confirmed(),
        McpTool::write(
            "set_ai_model",
            "Choose the model that answers questions which name none. Another model may cost more.",
            move |call: ToolCall, a: ModelArgs| {
                let ext = e3.clone();
                async move {
                    models::choose(&ext, &call.state, &call.org, &a.connection, &a.model).await?;
                    Ok(json!({ "model": a.model.trim() }))
                }
            },
        )
        .confirmed(),
        McpTool::write(
            "remove_published_post",
            "Delete a published social post at its network. The delivery becomes \"removed\" and the portal that \
             published it hears of it. Instagram allows this only in its app.",
            move |call: ToolCall, a: DeliveryArgs| {
                let ext = e6.clone();
                async move {
                    social::remove_by_hand(&ext, &call.state.records, &call.org, &a.delivery).await
                }
            },
        )
        .confirmed(),
        McpTool::write(
            "read_mailbox",
            "Read the inbox of a Gmail, Microsoft 365 or SMTP (over IMAP) connection now and tell the portals of new mails. \
             It happens every two minutes anyway while \"Read incoming email\" is on.",
            move |call: ToolCall, a: IdArgs| {
                let ext = e5.clone();
                async move { mailbox::by_hand(&ext, &call.state, &call.org, &a.connection).await }
            },
        ),
        McpTool::write(
            "revoke_warmup_access",
            "End the permission of a Gmail mailbox at Google and delete its tokens here, so that email warm-up (and reading \
             and sending) stops until the owner authorizes it again. A mailbox that was added from Communications is \
             removed. Say what it does to the person first.",
            move |call: ToolCall, a: IdArgs| {
                let ext = revoke.clone();
                async move {
                    let d = find(&call.state, &call.org, &a.connection).await?;
                    warmup::revoke(&ext, &call.state.records, d).await
                }
            },
        )
        .confirmed(),
        McpTool::write(
            "read_social_account",
            "Read a Facebook, Instagram, Threads, YouTube or X connection now: followers, posts, comments, chats and \
             mentions, as far as they are switched on in it. Marketing hears of what is new. It happens by itself every \
             15 minutes (X: 6 hours).",
            move |call: ToolCall, a: IdArgs| {
                let ext = read.clone();
                async move { social_sync::by_hand(&ext, &call.state, &call.org, &a.connection).await }
            },
        ),
        McpTool::write(
            "subscribe_social_webhooks",
            "Ask Meta to post comments, chats and mentions of a Facebook or Instagram connection to its address at once. \
             The address and the verify token have to be in the Meta app already.",
            move |call: ToolCall, a: IdArgs| {
                let ext = subscribe.clone();
                async move { social_sync::subscribe(&ext, &call.state, &call.org, &a.connection).await }
            },
        )
        .confirmed(),
        McpTool::write(
            "refresh_delivery_status",
            "Ask the provider what became of messages and calls that are still \"sent\" or \"started\" (Twilio, Plivo \
             SMS, Exotel, Resend). Nothing is sent to anybody.",
            move |call: ToolCall, a: IdArgs| {
                let ext = e4.clone();
                async move { reconcile::by_hand(&ext, &call.state, &call.org, &a.connection).await }
            },
        ),
    ]
}
