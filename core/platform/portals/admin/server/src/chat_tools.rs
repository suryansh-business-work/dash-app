//! Team chat and calls as AI tools. They act as the signed-in person, who must be a member of the organization; the
//! operator (no person) has no chat of its own.

use crate::calls;
use crate::chat::{self, ChannelInput, Me, NewMessage, Page, Search};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;

async fn me(call: &ToolCall) -> ApiResult<Me> {
    let person = call
        .person
        .as_ref()
        .ok_or_else(|| ApiError::forbidden("Team chat needs a person: connect as yourself."))?;
    chat::member(
        &call.state.records,
        &call.org,
        &person.user.email.to_lowercase(),
        person.manages(),
    )
    .await
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ThreadArgs {
    /// The id of a channel or direct conversation, from list_chat_threads.
    pub thread: String,
    /// Only messages before this time (ISO 8601), for older pages.
    #[serde(default)]
    pub before: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SendArgs {
    /// The conversation to write in.
    pub thread: String,
    /// The message, 1 to 4000 characters. Name someone with @ and their email.
    pub text: String,
    /// The id of the message this answers.
    #[serde(default)]
    pub reply_to: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SearchArgs {
    /// Words to find, 2 characters or more.
    pub q: String,
    /// Only in this conversation.
    #[serde(default)]
    pub thread: Option<String>,
    /// Only what this person wrote (email).
    #[serde(default)]
    pub from: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ChannelArgs {
    /// 2 to 60 characters, unique in the organization.
    pub name: String,
    #[serde(default)]
    pub topic: String,
    /// Only its members see a private channel.
    #[serde(default)]
    pub private: bool,
    /// Emails of people of the organization to put in it.
    #[serde(default)]
    pub members: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DirectArgs {
    /// The email of the person to talk with.
    pub email: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct NoArgs {}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_chat_threads",
            "Your team chat: channels you are in or may join, your direct conversations with their unread counts, and the people of the organization with who is here now.",
            |call: ToolCall, _: NoArgs| async move {
                let me = me(&call).await?;
                chat::threads(&call.state.records, &call.org, &me).await
            },
        )
        .for_members(),
        McpTool::read(
            "read_chat_thread",
            "The messages of one conversation, oldest first (50 a page), with its pinned messages.",
            |call: ToolCall, a: ThreadArgs| async move {
                let me = me(&call).await?;
                chat::messages(&call.state.records, &call.org, &me, &a.thread, &Page { before: a.before, limit: None }).await
            },
        )
        .for_members(),
        McpTool::read(
            "search_chat",
            "Find messages by their words in the conversations you read, newest first (100 at most). File names count too.",
            |call: ToolCall, a: SearchArgs| async move {
                let me = me(&call).await?;
                chat::search(&call.state.records, &call.org, &me, &Search { q: a.q, thread: a.thread, from: a.from }).await
            },
        )
        .for_members(),
        McpTool::write(
            "send_chat_message",
            "Write a message in a conversation as yourself; the people of the conversation see it at once.",
            |call: ToolCall, a: SendArgs| async move {
                let me = me(&call).await?;
                chat::send(&call.state.records, &call.org, &me, &a.thread, &NewMessage { text: a.text, reply_to: a.reply_to, ..NewMessage::default() }).await
            },
        )
        .for_members(),
        McpTool::write(
            "create_chat_channel",
            "Make a channel; you are in it with the people you name.",
            |call: ToolCall, a: ChannelArgs| async move {
                let me = me(&call).await?;
                let c = ChannelInput { name: a.name, topic: a.topic, private: a.private, members: a.members };
                chat::create_channel(&call.state.records, &call.org, &me, &c).await
            },
        )
        .for_members(),
        McpTool::write(
            "open_direct_chat",
            "The direct conversation with one person of the organization, made the first time.",
            |call: ToolCall, a: DirectArgs| async move {
                let me = me(&call).await?;
                chat::direct(&call.state.records, &call.org, &me, &a.email).await
            },
        )
        .for_members(),
        McpTool::read(
            "list_team_calls",
            "Your audio and video calls, newest first: who was in them, whether they were answered, missed or declined, and how long they took.",
            |call: ToolCall, _: NoArgs| async move {
                let me = me(&call).await?;
                calls::history(&call.state.records, &call.org, &me).await
            },
        )
        .for_members(),
    ]
}
