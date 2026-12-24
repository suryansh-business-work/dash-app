//! The MCP tools of the warm-up. They run the functions the routes run, so every rule holds here too. All of them are
//! for owners and admins (the default of a tool); the ones that remove, renew or make mail go out ask the user first.

use super::settings::PlanInput;
use super::{log, pool, settings};
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct DashboardArgs {
    /// How many days the daily chart shows: 7, 14 or 30 (14 when left out).
    days: i64,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct LogArgs {
    /// Words in the addresses, the subject or the error.
    search: String,
    /// send or reply.
    kind: String,
    /// sent, failed or skipped.
    status: String,
    /// pending, inbox, promotions, other-tab, spam or not-found.
    placement: String,
    /// Part of the sender's address.
    from_email: String,
    /// Part of the receiver's address.
    to_email: String,
    /// Only rows sent from this moment, like 2026-12-01T00:00:00Z.
    from: String,
    /// Only rows sent before this moment.
    to: String,
    /// The page, from 1.
    page: Option<i64>,
    /// Rows a page: 10, 25, 50 or 100.
    page_size: Option<i64>,
    /// sentAt, fromEmail, toEmail, kind, status or placement.
    sort: String,
    /// asc or desc (newest first by default).
    dir: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct MailboxArgs {
    /// The id of the warm-up mailbox, from list_warmup_mailboxes.
    mailbox_id: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct ConnectionArgs {
    /// The id of the Gmail mailbox, from list_warmup_accounts.
    connection: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct SwitchArgs {
    /// The id of the warm-up mailbox.
    mailbox_id: String,
    /// True switches warm-up on, false off.
    on: bool,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct LimitsArgs {
    /// The id of the warm-up mailbox.
    mailbox_id: String,
    /// Its own limits; what is empty follows the plan.
    limits: pool::Limits,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct DomainArgs {
    /// A domain of a mailbox in the pool, like acme.com.
    domain: String,
}

fn params(a: &LogArgs) -> HashMap<String, String> {
    let mut p: HashMap<String, String> = [
        ("search", &a.search),
        ("kind", &a.kind),
        ("status", &a.status),
        ("placement", &a.placement),
        ("fromEmail", &a.from_email),
        ("toEmail", &a.to_email),
        ("from", &a.from),
        ("to", &a.to),
        ("sort", &a.sort),
        ("dir", &a.dir),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.clone()))
    .collect();
    for (key, n) in [("page", a.page), ("pageSize", a.page_size)] {
        if let Some(n) = n {
            p.insert(key.to_owned(), n.to_string());
        }
    }
    p
}

pub fn tools() -> Vec<McpTool> {
    let mut all = reads();
    all.extend(writes());
    all
}

fn reads() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_warmup_dashboard",
            "How the email warm-up is doing: average health, mailboxes by status, the last seven days (sent, answered, in the inbox, in spam, lost), a daily chart and the health of the sending domains.",
            |call: ToolCall, a: DashboardArgs| async move {
                super::dashboard(&call.state.records, &call.org, a.days).await
            },
        ),
        McpTool::read(
            "list_warmup_mailboxes",
            "The mailboxes of the warm-up pool with their status, health, day, today's quota, own limits, what each did in the last seven days and, for a Gmail one, whether it gave the warm-up its permission (warmup: off, ready or reauthorize).",
            |call: ToolCall, _: NoArgs| async move {
                super::mailboxes(&call.state.records, &call.org, &call.actor).await
            },
        ),
        McpTool::read(
            "list_warmup_accounts",
            "The connected Gmail mailboxes (kind gmail) and email senders (kind smtp) that can join the pool. A Gmail mailbox has warmup off, ready or reauthorize; only ready ones can join, the others are signed in with authorize_warmup_mailbox first.",
            |call: ToolCall, _: NoArgs| async move {
                super::accounts(&call.state.records, &call.org, &call.actor).await
            },
        ),
        McpTool::read(
            "get_warmup_plan",
            "The warm-up plan: how many mails a day, how fast that grows, the sending window and time zone, the reply rate, the Gmail label, the languages, the failure rate that pauses a mailbox, and the tag that finds the mails.",
            |call: ToolCall, _: NoArgs| async move {
                Ok(settings::get(&call.state.records, &call.org).await?.json())
            },
        ),
        McpTool::read(
            "search_warmup_log",
            "One page of the warm-up log: every mail and answer the pool tried to send, whether it went and where the receiver found it (inbox, promotions, other tab, spam, not found).",
            |call: ToolCall, a: LogArgs| async move {
                let q = log::Query::from_params(&params(&a))?;
                log::list(&call.state.records, &call.org, &q).await
            },
        ),
        McpTool::read(
            "get_warmup_domains",
            "The health of the sending domains of the pool: SPF, DKIM, DMARC, mail servers, block lists, a score out of 100 and what to fix.",
            |call: ToolCall, _: NoArgs| async move {
                super::domains(&call.state.records, &call.org).await
            },
        ),
    ]
}

fn writes() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "add_warmup_mailbox",
            "Puts a connected Gmail mailbox (kind gmail) or an email sender (kind smtp) in the warm-up pool, switched off. Take the connection id from list_warmup_accounts.",
            |call: ToolCall, a: pool::New| async move {
                super::add(&call.state.records, &call.org, &a, &call.actor).await
            },
        ),
        McpTool::write(
            "authorize_warmup_mailbox",
            "Gives the sign-in page of a connected Gmail mailbox that asks for the permission the warm-up needs (warmup off or reauthorize in list_warmup_accounts). The person opens the address and agrees at Google. Take the connection id from list_warmup_accounts.",
            |call: ToolCall, a: ConnectionArgs| async move {
                super::authorize(&call.state.records, &call.org, &a.connection, &call.actor).await
            },
        ),
        McpTool::write(
            "connect_warmup_gmail",
            "Gives the sign-in page for another Gmail mailbox for the pool, signed in through the app of a connected Gmail mailbox (like, from list_warmup_accounts). The person opens the address and agrees at Google.",
            |call: ToolCall, a: super::NewGmail| async move {
                super::connect_new(&call.state.records, &call.org, &a, &call.actor).await
            },
        ),
        McpTool::write(
            "switch_warmup_mailbox",
            "Switches warm-up on or off for one mailbox. Switching on the first time starts its ramp at day 1.",
            |call: ToolCall, a: SwitchArgs| async move {
                super::switch(&call.state.records, &call.org, &a.mailbox_id, a.on, &call.actor).await
            },
        ),
        McpTool::write(
            "set_warmup_mailbox_limits",
            "Gives one mailbox its own most mails a day, reply rate and languages. What is left empty follows the plan.",
            |call: ToolCall, a: LimitsArgs| async move {
                pool::set_limits(&call.state.records, &call.org, &a.mailbox_id, &a.limits, &call.actor).await
            },
        ),
        McpTool::write(
            "remove_warmup_mailbox",
            "Takes a mailbox out of the pool and forgets its warm-up log. Its connection stays. Ask the user first.",
            |call: ToolCall, a: MailboxArgs| async move {
                super::remove(&call.state.records, &call.org, &a.mailbox_id, &call.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "save_warmup_plan",
            "Saves the whole warm-up plan; send every field (read it with get_warmup_plan first).",
            |call: ToolCall, a: PlanInput| async move {
                Ok(settings::save(&call.state.records, &call.org, &a, &call.actor).await?.json())
            },
        ),
        McpTool::write(
            "renew_warmup_tag",
            "Makes a new tag for new warm-up mail. Mail already sent is still found by its old tag. Ask the user first.",
            |call: ToolCall, _: NoArgs| async move {
                Ok(settings::renew_tag(&call.state.records, &call.org, &call.actor).await?.json())
            },
        )
        .confirmed(),
        McpTool::write(
            "check_warmup_domain",
            "Checks a sending domain of the pool now: SPF, DKIM, DMARC, mail servers and block lists, with a score and what to fix.",
            |call: ToolCall, a: DomainArgs| async move {
                let found = super::recheck(&call.state.records, &call.org, &a.domain).await?;
                Ok(json!({ "domain": found }))
            },
        ),
        McpTool::write(
            "run_warmup_now",
            "Makes one mailbox send a warm-up mail now, whatever the time of day (its day's quota still holds), and look for the mail waiting for it. Real mail goes out. Ask the user first.",
            |call: ToolCall, a: MailboxArgs| async move {
                super::run(&call.state.records, &call.org, &a.mailbox_id).await
            },
        )
        .confirmed(),
    ]
}
