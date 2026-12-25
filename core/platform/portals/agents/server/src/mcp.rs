//! MCP tools for the same things people do in the portal: bots, numbers, live chats, runs, the event log and the
//! settings.

use crate::bots::{self, LinkInput, SaveInput, VersionInput};
use crate::chats::{self, Query, SayInput, StartInput};
use crate::flow::{Graph, TestInput};
use crate::report::{self, ReportInput};
use crate::routes::try_out;
use crate::store::{self, Settings};
use crate::templates;
use portal_engine::mcp::McpTool;
use serde::Deserialize;
use serde_json::{Map, Value, json};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct BotArgs {
    /// The bot's id (see list_bots).
    bot: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateArgs {
    /// The bot's name.
    name: String,
    /// Other settings: description, keywords, match (contains or exact), interrupts, numbers, testMode, testContacts,
    /// takeoverHours.
    #[serde(default)]
    values: Map<String, Value>,
    /// The steps; left out, a small conversation to start from.
    #[serde(default)]
    #[schemars(with = "Option<Value>")]
    graph: Option<Graph>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SaveArgs {
    /// The bot's id.
    bot: String,
    #[serde(flatten)]
    save: SaveInput,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct VersionArgs {
    /// The bot's id.
    bot: String,
    #[serde(flatten)]
    input: VersionInput,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct StatusArgs {
    /// The bot's id.
    bot: String,
    /// draft, live or paused.
    status: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct TestArgs {
    /// The bot's id.
    bot: String,
    #[serde(flatten)]
    input: TestInput,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct StartArgs {
    /// The bot's id.
    bot: String,
    #[serde(flatten)]
    start: StartInput,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct TemplateArgs {
    /// Part of a template's name or text; left out, all of them.
    #[serde(default)]
    q: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct LinkArgs {
    /// The number's record id (see list_bot_numbers).
    number: String,
    #[serde(flatten)]
    link: LinkInput,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChatArgs {
    /// The chat's id (see list_chats).
    chat: String,
    /// Read the lines before this `seq` (older ones).
    #[serde(default)]
    before: Option<i64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SayArgs {
    /// The chat's id.
    chat: String,
    #[serde(flatten)]
    say: SayInput,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct PauseArgs {
    /// The chat's id.
    chat: String,
    /// Hours bots stay quiet (0: until the chat is given back). Left out: as the bot or the settings say.
    #[serde(default)]
    hours: Option<f64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct OneChat {
    /// The chat's id.
    chat: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RunArgs {
    /// The run's id (see list_bot_runs).
    run: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListArgs {
    /// Search text: a name, a phone number or part of a message.
    #[serde(default)]
    q: Option<String>,
    /// Chats: all, waiting (for a person), quiet (a person has it) or bot.
    #[serde(default)]
    view: Option<String>,
    /// Chats: only those of this business number.
    #[serde(default)]
    number: Option<String>,
    /// Runs: active, waiting-reply, waiting-delay, running, completed, failed or cancelled.
    #[serde(default)]
    status: Option<String>,
    /// Runs and events: only this bot's (its id).
    #[serde(default)]
    bot: Option<String>,
    /// Events: started, ignored, completed, failed, cancelled, handover, person, paused, released, opted-out or
    /// opted-in.
    #[serde(default, rename = "type")]
    kind: Option<String>,
    /// Events: only this chat's.
    #[serde(default)]
    chat: Option<String>,
    /// From 1.
    #[serde(default)]
    page: Option<u32>,
    /// 1 to 100 (25).
    #[serde(default)]
    page_size: Option<u32>,
}

impl ListArgs {
    fn query(self) -> Query {
        [
            ("q", self.q),
            ("view", self.view),
            ("number", self.number),
            ("status", self.status),
            ("bot", self.bot),
            ("type", self.kind),
            ("chat", self.chat),
            ("page", self.page.map(|p| p.to_string())),
            ("pageSize", self.page_size.map(|p| p.to_string())),
        ]
        .into_iter()
        .filter_map(|(k, v)| Some((k.to_owned(), v?)))
        .collect()
    }
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_bots",
            "Every chat bot with its status, trigger words, numbers, runs and how many problems keep it from going live.",
            |c, _: Nothing| async move {
                Ok(json!({ "items": bots::list(&c.state.records, &c.org).await? }))
            },
        ),
        McpTool::read(
            "get_bot",
            "One chat bot with its steps (graph), the problems that keep it from going live, the version customers have \
             (published) and whether it has changes they do not see yet (draft). Read it before save_bot.",
            |c, a: BotArgs| async move { bots::read(&c.state.records, &c.org, &a.bot).await },
        ),
        McpTool::write(
            "create_bot",
            "Make a new chat bot as a draft. Without steps it gets a small conversation to start from.",
            |c, a: CreateArgs| async move {
                let mut values = a.values;
                values.insert("name".into(), json!(a.name));
                let bot = bots::create(&c.state.records, &c.org, &values, a.graph, &c.actor).await?;
                bots::read(&c.state.records, &c.org, &bot.id).await
            },
        ),
        McpTool::write(
            "save_bot",
            "Change a chat bot's settings or steps. Answers the problems left. The changes of a live bot wait as a draft: \
             customers get them with publish_bot. Step kinds: \
             trigger, message, buttons, list, question, media, template, keywords, condition, set_variable, delay, ai_answer, \
             ai_sort, tag, handover, end; get_bot of an existing bot shows their config.",
            |c, a: SaveArgs| async move {
                bots::save(&c.state.records, &c.org, &a.bot, a.save, &c.actor).await
            },
        ),
        McpTool::write(
            "publish_bot",
            "Give the unpublished changes of a chat bot to its customers as a new version. Ask the user first.",
            |c, a: VersionArgs| async move {
                bots::publish(&c.state.records, &c.org, &a.bot, &a.input, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "discard_bot_changes",
            "Throw the unpublished changes of a chat bot away, so it is again as its customers have it.",
            |c, a: VersionArgs| async move {
                bots::discard(&c.state.records, &c.org, &a.bot, &a.input, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "set_bot_status",
            "Switch a chat bot live, pause it (its runs end) or make it a draft again. Live answers real customers: ask the user \
             first.",
            |c, a: StatusArgs| async move {
                let bot =
                    bots::set_status(&c.state.records, &c.org, &a.bot, &a.status, &c.actor).await?;
                Ok(bot.json())
            },
        )
        .confirmed(),
        McpTool::write(
            "duplicate_bot",
            "Copy a chat bot with its steps as a draft without numbers.",
            |c, a: BotArgs| async move {
                let bot = bots::duplicate(&c.state.records, &c.org, &a.bot, &c.actor).await?;
                Ok(bot.json())
            },
        ),
        McpTool::write(
            "delete_bot",
            "Delete a chat bot: it stops answering and its runs end.",
            |c, a: BotArgs| async move {
                bots::delete(&c.state.records, &c.org, &a.bot, &c.actor).await?;
                Ok(json!({ "deleted": a.bot }))
            },
        )
        .confirmed(),
        McpTool::read(
            "test_bot",
            "Walk a chat bot with a sample message and answers. Nothing is sent and no model is asked.",
            |c, a: TestArgs| async move {
                Ok(json!(try_out(&c.state, &c.org, &a.bot, None, &a.input).await?))
            },
        ),
        McpTool::write(
            "start_bot_for_contact",
            "Start a live chat bot for one person. Outside WhatsApp's 24 hours only a bot that opens with a template may start.",
            |c, a: StartArgs| async move {
                chats::start(&c.state.records, &c.org, &a.bot, &a.start, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::read(
            "list_bot_numbers",
            "The connected WhatsApp numbers with the bots that answer on each and its default bot.",
            |c, _: Nothing| async move {
                Ok(json!({ "items": bots::numbers(&c.state.records, &c.org).await? }))
            },
        ),
        McpTool::write(
            "link_number_bots",
            "Set which bots answer on a number (the whole list) and which one answers by default.",
            |c, a: LinkArgs| async move {
                bots::link(&c.state.records, &c.org, &a.number, &a.link, &c.actor).await
            },
        ),
        McpTool::read(
            "list_whatsapp_templates",
            "The WhatsApp templates Integrations knows: name, language, status, text, how many values each needs and \
             whether it opens with a file. Use one in a template step or in reply_in_chat.",
            |c, a: TemplateArgs| async move {
                templates::list(&c.state.records, &c.org, &a.q).await
            },
        ),
        McpTool::read(
            "list_chats",
            "Live chats, newest first: who wrote, the last message, whether a person has it or is waited for. With view waiting: \
             the queue for a person, the longest wait first, with why and since when.",
            |c, a: ListArgs| async move {
                chats::list(&c.state.records, &c.org, &a.query()).await
            },
        ),
        McpTool::read(
            "get_chat",
            "One chat: its messages, the contact, the bot runs that go on and whether free text is still allowed.",
            |c, a: ChatArgs| async move {
                chats::read(&c.state.records, &c.org, &a.chat, a.before).await
            },
        ),
        McpTool::write(
            "reply_in_chat",
            "Send a WhatsApp message to the person of a chat; bots go quiet there. After 24 hours without a message from them \
             only a template is allowed. Show the user the text first.",
            |c, a: SayArgs| async move {
                chats::say(&c.state.records, &c.org, &a.chat, &a.say, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "pause_bots_in_chat",
            "Keep bots quiet in a chat, so a person can take it.",
            |c, a: PauseArgs| async move {
                chats::pause(&c.state.records, &c.org, &a.chat, a.hours, &c.actor.email).await
            },
        ),
        McpTool::write(
            "release_chat",
            "Give a chat back to the bots.",
            |c, a: OneChat| async move {
                chats::release(&c.state.records, &c.org, &a.chat, &c.actor.email).await
            },
        ),
        McpTool::read(
            "get_bot_report",
            "How the bots did in a range of days: people, conversations started, finished, given to a person, abandoned and \
             failed, per day and per bot, and what the AI steps took. With a bot: how many people reached each step.",
            |c, a: ReportInput| async move { report::read(&c.state.records, &c.org, &a).await },
        ),
        McpTool::read(
            "list_bot_runs",
            "What bots did: each walk with a person, its status and why it ended.",
            |c, a: ListArgs| async move {
                chats::runs(&c.state.records, &c.org, &a.query()).await
            },
        ),
        McpTool::read(
            "get_bot_run",
            "One run of a bot with the answers it collected and its transcript.",
            |c, a: RunArgs| async move { chats::run(&c.state.records, &c.org, &a.run).await },
        ),
        McpTool::write(
            "cancel_bot_run",
            "Stop a run that goes on.",
            |c, a: RunArgs| async move {
                chats::cancel(&c.state.records, &c.org, &a.run, &c.actor.email).await
            },
        ),
        McpTool::read(
            "list_bot_events",
            "The bot event log: which message started what, what was ignored and why, failures, handovers, opt-outs.",
            |c, a: ListArgs| async move {
                chats::events(&c.state.records, &c.org, &a.query()).await
            },
        ),
        McpTool::read(
            "get_bot_settings",
            "The opt-out and opt-in words, their answers and the quiet hours after a person answers.",
            |c, _: Nothing| async move {
                Ok(json!(store::settings(&c.state.records, &c.org).await?))
            },
        ),
        McpTool::write(
            "save_bot_settings",
            "Change the opt-out and opt-in words, their answers or the quiet hours. Send every setting, with the version read.",
            |c, a: Settings| async move {
                Ok(json!(store::save_settings(&c.state.records, &c.org, a).await?))
            },
        ),
    ]
}
