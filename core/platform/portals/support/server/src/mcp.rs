//! MCP tools of Support: what the pages do, through the same functions, so a tool numbers, times and tells people
//! exactly like a click. Reads answer what a page shows; writes need a reason; changing many tickets at once and
//! emailing a transcript also need `confirm: true`.

use crate::mail_rules::{self, WordRule};
use crate::routes::{
    self, CallbackInput, FaqInput, OutcomeInput, ProblemInput, ReplyInput, TriageInput,
};
use crate::rules::{TicketInput, text};
use crate::sos::{self, SosInput};
use crate::subtitles::{self, Cue, TrackInput};
use crate::table::{self, Change, Filter, Selection};
use crate::transcripts::{self, About};
use crate::visitor_chat::{self, VisitorInput};
use crate::{
    alerts, approvals, ask, canned, comments, customers, dashboard, escalate, inbox, payments,
    playbook, rating, suggest,
};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Value, json};

macro_rules! args {
    ($(#[$doc:meta])* $name:ident { $($(#[$field_doc:meta])* $field:ident: $kind:ty,)* }) => {
        $(#[$doc])*
        #[derive(Deserialize, schemars::JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct $name { $($(#[$field_doc])* $field: $kind,)* }
    };
}

args!(InboxArgs {
    /// The mailbox's id.
    mailbox: String,
    /// true to take the mails, false to stop.
    on: bool,
});
args!(TrackArgs {
    /// The learning's id.
    learning: String,
    /// A language code, such as en or pt-BR.
    language: String,
});
args!(SubtitlesArgs {
    /// The learning's id.
    learning: String,
    /// A language code, such as en or pt-BR.
    language: String,
    /// The text of a .vtt or .srt file; without it the lines count.
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    cues: Vec<Cue>,
    /// The version you read, so that somebody else's change is not lost.
    #[serde(default)]
    version: Option<i64>,
});
args!(TranslateArgs {
    /// The learning's id.
    learning: String,
    /// The language there are subtitles in.
    from: String,
    /// The language to translate to, such as hi or pt-BR.
    to: String,
});
args!(DashboardArgs {
    /// The first day, YYYY-MM-DD.
    #[serde(default)]
    from: String,
    /// The last day, YYYY-MM-DD; default today.
    #[serde(default)]
    to: String,
    /// `before` (default) to put the period next to the days just before it, `year` to put it next to the same dates a year earlier.
    #[serde(default)]
    compare: String,
});
args!(TicketArgs {
    /// The ticket's id.
    ticket: String,
});
args!(ListArgs {
    /// tickets, callbacks, problems, chats, faq-submissions, learnings, sos-alerts, mailboxes or alert-rules.
    table: String,
    /// Words to search for.
    #[serde(default)]
    q: String,
    #[serde(default)]
    filters: Vec<Filter>,
    /// The field to sort by, with "-" in front for newest or highest first.
    #[serde(default)]
    sort: Option<String>,
    /// Tickets only: open, overdue and urgent ones first.
    #[serde(default)]
    urgent_first: bool,
    /// From 1.
    #[serde(default)]
    page: u64,
});
args!(OpenArgs {
    subject: String,
    /// What the customer wrote or said.
    description: String,
    /// The same with simple formatting (p, strong, em, lists, links), when there is any; it then replaces the description.
    #[serde(default)]
    description_html: Option<String>,
    #[serde(default)]
    customer: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    phone: String,
    /// One of the ticket categories of this organization.
    #[serde(default)]
    category: Option<String>,
    /// low, medium, high or urgent.
    #[serde(default)]
    priority: Option<String>,
    /// One of the ticket channels.
    #[serde(default)]
    channel: Option<String>,
    /// The email of a colleague who can open Support.
    #[serde(default)]
    assignee: String,
});
args!(ReplyArgs {
    /// The ticket's id.
    id: String,
    /// The message in plain text; leave out when `html` has it.
    #[serde(default)]
    body: String,
    /// The message with simple formatting: p, br, strong, em, u, s, ul, ol, li, blockquote, pre, code, h3 and a.
    #[serde(default)]
    html: Option<String>,
    /// agent (default, the customer gets it), note (the team only) or customer (logs what they said).
    #[serde(default)]
    role: Option<String>,
});
args!(ChatReplyArgs {
    /// The chat's id.
    id: String,
    body: String,
    /// agent (default, the visitor gets it) or visitor (logs what they said).
    #[serde(default)]
    role: Option<String>,
});
args!(FindArgs {
    /// Part of a name, an email or a phone number; at least 2 characters.
    q: String,
});
args!(StatusArgs {
    ticket: String,
    /// open, waiting-on-customer, resolved or closed. The customer is told about the last two.
    status: String,
});
args!(TriageArgs {
    ticket: String,
    /// low, medium, high or urgent.
    #[serde(default)]
    priority: Option<String>,
    #[serde(default)]
    category: Option<String>,
    /// A colleague's email, or "" to unassign.
    #[serde(default)]
    assignee: Option<String>,
});
args!(ReopenArgs {
    ticket: String,
    /// Why, for the conversation.
    #[serde(default)]
    why: String,
});
args!(BulkArgs {
    /// The tickets' ids, at most 500.
    tickets: Vec<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    priority: Option<String>,
    /// A colleague's email, or "" to unassign.
    #[serde(default)]
    assignee: Option<String>,
});
args!(TranscriptArgs {
    /// ticket or chat.
    of: String,
    id: String,
});
args!(SendTranscriptArgs {
    /// ticket or chat.
    of: String,
    id: String,
    /// Leave out for the customer's own address.
    #[serde(default)]
    to: String,
});
args!(CustomerArgs {
    #[serde(default)]
    email: String,
    #[serde(default)]
    phone: String,
});
args!(CallbackArgs {
    name: String,
    phone: String,
    #[serde(default)]
    email: String,
    /// What the customer wants to talk about.
    #[serde(default)]
    about: String,
    #[serde(default)]
    preferred_time: Option<String>,
});
args!(AboutArgs {
    /// The reason the customer gave.
    about: String,
});
args!(OutcomeArgs {
    callback: String,
    /// contacted or closed.
    action: String,
    #[serde(default)]
    duration_minutes: Option<f64>,
    #[serde(default)]
    conclusion: Option<String>,
});
args!(ChatArgs {
    /// The chat's id.
    chat: String,
});
args!(QuestionArgs {
    /// The submitted question's id.
    submission: String,
    question: String,
    answer: String,
    #[serde(default)]
    category: Option<String>,
});
args!(SubmissionArgs {
    /// The submitted question's id.
    submission: String,
});
args!(ProblemArgs {
    /// One of the problem categories in Settings.
    category: String,
    message: String,
    /// Who reported it.
    reporter: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    phone: String,
});
args!(ThreadsArgs {
    /// One mailbox's id; leave out for all.
    #[serde(default)]
    mailbox: Option<String>,
});

args!(PaymentArgs {
    ticket: String,
    /// The reference of a payment, refund or order, or "" to take it off.
    reference: String,
});
args!(SosArgs {
    /// Who needs help.
    #[serde(default)]
    name: String,
    /// How to reach them: a phone number, or an email.
    #[serde(default)]
    phone: String,
    #[serde(default)]
    email: String,
    /// What happened.
    #[serde(default)]
    message: String,
    /// Where they are, in words.
    #[serde(default)]
    place: String,
});
args!(AlertArgs {
    /// The urgent alert's id.
    alert: String,
});
args!(ResolveArgs {
    /// The urgent alert's id.
    alert: String,
    /// How it ended.
    resolution: String,
});
args!(WordsArgs {
    /// The mailbox's id.
    mailbox: String,
    /// All its rules, first one first: the list replaces the one before.
    rules: Vec<WordRule>,
});
args!(RuleArgs {
    /// The alert rule's id.
    rule: String,
});
args!(AllowArgs {
    ticket: String,
    /// What should be allowed, in one line.
    what: String,
    /// Why; whoever decides reads it.
    why: String,
    /// refund, expense, change or other.
    kind: String,
});
args!(PlaybookArgs {
    /// What the customer asks, in their words.
    question: String,
});
args!(CannedArgs {
    /// Words of its name or text; leave out for all.
    #[serde(default)]
    q: String,
});
args!(SaveCannedArgs {
    /// The id of the reply to change; leave out for a new one.
    #[serde(default)]
    reply: Option<String>,
    /// What the team finds it by.
    title: String,
    /// One of the ticket categories of this organization; leave out for any.
    #[serde(default)]
    category: String,
    /// The words, in plain text.
    body: String,
    /// false to keep it but not offer it.
    #[serde(default)]
    active: Option<bool>,
});
args!(CannedReplyArgs {
    /// The canned reply's id.
    reply: String,
});
args!(NothingArgs {});
args!(LearningArgs {
    /// The learning's id.
    learning: String,
});
args!(CommentArgs {
    /// The learning's id.
    learning: String,
    /// The comment's id, from support_learning_comments.
    comment: String,
    /// Why it goes, at most 500 characters.
    why: String,
});
args!(VersionsArgs {
    /// The learning's id.
    learning: String,
    /// Every other language it is heard in: language (of the learnings' language list, not the video's own), url
    /// (an https link to the video or sound file) and durationSec. An empty list takes them off.
    versions: Vec<crate::versions::AudioVersion>,
});
args!(PublishArgs {
    /// The learning's id.
    learning: String,
    /// published or draft.
    status: String,
});
args!(VisitorArgs {
    /// The chat's id.
    chat: String,
    name: String,
    /// Leave out to clear it.
    #[serde(default)]
    email: String,
    /// Leave out to clear it.
    #[serde(default)]
    phone: String,
});

fn about(of: &str) -> ApiResult<About> {
    match of {
        "ticket" => Ok(About::Ticket),
        "chat" => Ok(About::Chat),
        _ => Err(ApiError::bad_request("of must be ticket or chat.")),
    }
}

fn record(r: &RecordView) -> Value {
    routes::view(r)
}

async fn whole(call: &ToolCall, ticket: RecordView) -> ApiResult<Value> {
    routes::ticket_answer(&call.state.records, &call.org, ticket).await
}

pub fn tools() -> Vec<McpTool> {
    let mut all = ticket_tools();
    all.extend(other_tools());
    all.extend(urgent_tools());
    all.extend(upkeep_tools());
    all.extend(canned_tools());
    all.extend(crate::learn_mcp::tools());
    all
}

fn ticket_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "support_list",
            "List tickets, callbacks, problems, chats, questions, learnings, urgent alerts, support mailboxes or alert rules like their page: search, filter by any column (also dates and assignee), sort, 25 a page.",
            |call: ToolCall, a: ListArgs| async move {
                let q = table::Query {
                    q: a.q,
                    page: a.page,
                    filters: a.filters,
                    dir: a.sort.as_ref().map(|s| {
                        if s.starts_with('-') {
                            portal_engine::def::Dir::Desc
                        } else {
                            portal_engine::def::Dir::Asc
                        }
                    }),
                    sort: a.sort.map(|s| s.trim_start_matches('-').to_owned()),
                    urgent_first: a.urgent_first,
                    ..table::Query::default()
                };
                let (rows, total) = table::page(&call.state.records, &call.org, &a.table, &q).await?;
                Ok(json!({ "items": rows.iter().map(record).collect::<Vec<_>>(), "total": total }))
            },
        ),
        McpTool::read(
            "support_get_ticket",
            "One ticket with its whole conversation, its response time and whether it may still be reopened.",
            |call: ToolCall, a: TicketArgs| async move {
                let t = routes::live(&call.state.records, &call.org, "tickets", &a.ticket).await?;
                whole(&call, t).await
            },
        ),
        McpTool::write(
            "support_open_ticket",
            "Open a ticket for a customer. It is numbered, gets its response time, and the customer (and the assignee) are told.",
            |call: ToolCall, a: OpenArgs| async move {
                let input = TicketInput {
                    subject: a.subject,
                    description: a.description,
                    description_html: a.description_html,
                    customer: a.customer,
                    email: a.email,
                    phone: a.phone,
                    category: a.category,
                    priority: a.priority,
                    channel: a.channel,
                    assignee: a.assignee,
                    attachments: Vec::new(),
                };
                let t = routes::open_for(&call.state.records, &call.org, &input, &call.actor.email).await?;
                whole(&call, t).await
            },
        ),
        McpTool::write(
            "support_reply_to_ticket",
            "Add a message to a ticket. An agent reply is sent to the customer; a note stays inside the team.",
            |call: ToolCall, a: ReplyArgs| async move {
                let input = ReplyInput { body: a.body, body_html: a.html, role: a.role, ..ReplyInput::default() };
                let t = routes::reply_to(&call.state.records, &call.org, &a.id, &input, &call.actor.email).await?;
                whole(&call, t).await
            },
        ),
        McpTool::read(
            "support_draft_reply",
            "Let AI draft the next reply to a ticket from its public conversation and the help articles, FAQs and canned replies that fit, which it names. Nothing is sent: use support_reply_to_ticket after a person read it.",
            |call: ToolCall, a: TicketArgs| async move {
                suggest::draft(&call.state.records, &call.org, &a.ticket, &call.actor.email).await
            },
        ),
        McpTool::write(
            "support_set_ticket_status",
            "Move a ticket to another status. Resolving or closing it tells the customer.",
            |call: ToolCall, a: StatusArgs| async move {
                let t = routes::set_status(&call.state.records, &call.org, &a.ticket, &a.status, &call.actor.email).await?;
                whole(&call, t).await
            },
        ),
        McpTool::write(
            "support_triage_ticket",
            "Set a ticket's priority, category or assignee. A new assignee gets an email.",
            |call: ToolCall, a: TriageArgs| async move {
                let input = TriageInput { priority: a.priority, category: a.category, assignee: a.assignee };
                let t = routes::triage(&call.state.records, &call.org, &a.ticket, &input, &call.actor.email).await?;
                whole(&call, t).await
            },
        ),
        McpTool::write(
            "support_escalate_ticket",
            "Escalate an unfinished ticket: one priority up with new due times, the reason as an internal note, and whoever has it gets an email. The customer hears nothing.",
            |call: ToolCall, a: ReopenArgs| async move {
                let records = &call.state.records;
                let t = routes::live(records, &call.org, "tickets", &a.ticket).await?;
                let t = escalate::escalate(records, &call.org, &t, &a.why, &call.actor.email, false).await?;
                whole(&call, t).await
            },
        ),
        McpTool::write(
            "support_reopen_ticket",
            "Open a resolved or closed ticket again, with the reason in its conversation.",
            |call: ToolCall, a: ReopenArgs| async move {
                let t = routes::reopen(&call.state.records, &call.org, &a.ticket, &a.why, &call.actor.email).await?;
                whole(&call, t).await
            },
        ),
        McpTool::write(
            "support_change_tickets",
            "Change the status, priority or assignee of many tickets at once. Customers are told when theirs is resolved or closed. Answers how many changed and which failed.",
            |call: ToolCall, a: BulkArgs| async move {
                let selection = Selection { ids: a.tickets, ..Selection::default() };
                let change = Change { status: a.status, priority: a.priority, assignee: a.assignee };
                table::bulk(&call.state.records, &call.org, &selection, &change, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "support_rating_link",
            "A link the customer can rate a resolved or closed ticket on, once. Nothing is sent.",
            |call: ToolCall, a: TicketArgs| async move {
                let url = rating::link_for(&call.state.records, &call.org, &a.ticket, &call.actor.email).await?;
                Ok(json!({ "url": url }))
            },
        ),
        McpTool::read(
            "support_transcript",
            "The conversation of a ticket or a chat as plain text, without internal notes.",
            |call: ToolCall, a: TranscriptArgs| async move {
                let t = transcripts::read(&call.state.records, &call.org, about(&a.of)?, &a.id).await?;
                Ok(json!({ "reference": t.no, "text": t.text() }))
            },
        ),
        McpTool::write(
            "support_email_transcript",
            "Email the conversation of a ticket or a chat to its customer or to an address.",
            |call: ToolCall, a: SendTranscriptArgs| async move {
                let to = transcripts::send(&call.state.records, &call.org, about(&a.of)?, &a.id, &a.to, &call.actor.email).await?;
                Ok(json!({ "to": to }))
            },
        )
        .confirmed(),
        McpTool::read(
            "support_find_customers",
            "People who wrote or called before, by a part of their name, email or phone number, latest first. Use it before opening a ticket.",
            |call: ToolCall, a: FindArgs| async move {
                customers::find(&call.state.records, &call.org, &a.q).await
            },
        ),
        McpTool::read(
            "support_learning_languages",
            "The other languages a learning's video is heard in: the same recording spoken in another language, as a video or a sound track, with its link (or the video sent for it) and its length. The public player switches between them at the playhead.",
            |call: ToolCall, a: LearningArgs| async move {
                let l = routes::live(&call.state.records, &call.org, "learnings", &a.learning).await?;
                Ok(json!({ "language": text(&l.values, "language"), "versions": crate::versions::of(&l.values) }))
            },
        ),
        McpTool::write(
            "support_set_learning_languages",
            "Sets the other languages of a learning's video, in place of the ones it has: one per language, never the video's own, at most 5, each an https link to a video or a sound file (mp3, m4a, aac, ogg, wav) at most 2 seconds longer or shorter than the video.",
            |call: ToolCall, a: VersionsArgs| async move {
                let saved = routes::set_versions(&call.state.records, &call.org, &a.learning, a.versions, &call.actor.email).await?;
                Ok(json!({ "learning": routes::view(&saved) }))
            },
        ),
        McpTool::read(
            "support_list_subtitles",
            "The subtitles of a learning's video, one track per language: the lines with their times in milliseconds, who made them, whether a person checked them, and whether the video changed since.",
            |call: ToolCall, a: LearningArgs| async move {
                subtitles::list(&call.state.records, &call.org, &a.learning).await
            },
        ),
        McpTool::write(
            "support_save_subtitles",
            "Save the subtitles of a learning in one language, as the text of a .vtt or .srt file or as lines. They replace the ones in that language and count as checked.",
            |call: ToolCall, a: SubtitlesArgs| async move {
                let input = TrackInput { file: a.file, cues: a.cues, version: a.version };
                let records = &call.state.records;
                subtitles::put_track(records, &call.org, &a.learning, &a.language, input, &call.actor.email).await?;
                subtitles::list(records, &call.org, &a.learning).await
            },
        ),
        McpTool::write(
            "support_translate_subtitles",
            "Translate the subtitles of a learning into another language with AI, keeping the times. A person should check them; checked ones are never replaced.",
            |call: ToolCall, a: TranslateArgs| async move {
                let records = &call.state.records;
                subtitles::translate(records, &call.org, &a.learning, &a.from, &a.to, &call.actor.email).await?;
                subtitles::list(records, &call.org, &a.learning).await
            },
        ),
        McpTool::write(
            "support_write_subtitles_from_speech",
            "Let the speech service connected in Integrations listen to a learning's video and write its first subtitles. The times are a guess to be set right by a person.",
            |call: ToolCall, a: LearningArgs| async move {
                let records = &call.state.records;
                subtitles::listen(records, &call.org, &a.learning, &call.actor.email).await?;
                subtitles::list(records, &call.org, &a.learning).await
            },
        ),
        McpTool::write(
            "support_delete_subtitles",
            "Delete the subtitles of a learning in one language.",
            |call: ToolCall, a: TrackArgs| async move {
                let records = &call.state.records;
                subtitles::delete(records, &call.org, &a.learning, &a.language, &call.actor.email).await?;
                subtitles::list(records, &call.org, &a.learning).await
            },
        )
        .confirmed(),
        McpTool::read(
            "support_dashboard",
            "Support at a glance: what waits now, and for a period of days (default the last 30, at most 366) tickets opened and resolved, replies on time, reply and resolve times, satisfaction and its stars, what the tickets were about (topic, source, priority, status, rating stars, problem category), chats, callbacks and urgent alerts by day, who resolved the most, next to the days just before it or, with compare=year, the same dates a year earlier.",
            |call: ToolCall, a: DashboardArgs| async move {
                dashboard::report(&call.state.records, &call.org, &a.from, &a.to, &a.compare).await
            },
        ),
        McpTool::read(
            "support_customer_history",
            "Every ticket, callback, chat, problem and question of one customer, by email or phone number, newest first.",
            |call: ToolCall, a: CustomerArgs| async move {
                customers::history(&call.state.records, &call.org, &a.email, &a.phone).await
            },
        ),
    ]
}

fn urgent_tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "support_raise_urgent_alert",
            "Log that someone needs help right now. It rings on every open Support page and goes out by the alert rules.",
            |call: ToolCall, a: SosArgs| async move {
                let input = SosInput {
                    name: a.name,
                    phone: a.phone,
                    email: a.email,
                    message: a.message,
                    place: a.place,
                    ..SosInput::default()
                };
                let by = &call.actor.email;
                Ok(record(
                    &sos::raise(&call.state.records, &call.org, &input, "agent", by).await?,
                ))
            },
        ),
        McpTool::write(
            "support_take_urgent_alert",
            "Take an urgent alert: the ringing stops and the person hears that someone is on it.",
            |call: ToolCall, a: AlertArgs| async move {
                let by = &call.actor.email;
                Ok(record(
                    &sos::acknowledge(&call.state.records, &call.org, &a.alert, by).await?,
                ))
            },
        ),
        McpTool::write(
            "support_resolve_urgent_alert",
            "End an urgent alert with how it ended.",
            |call: ToolCall, a: ResolveArgs| async move {
                let by = &call.actor.email;
                let done =
                    sos::resolve(&call.state.records, &call.org, &a.alert, &a.resolution, by)
                        .await?;
                Ok(record(&done))
            },
        ),
        McpTool::write(
            "support_urgent_alert_to_ticket",
            "Open an urgent ticket about an urgent alert, for what is left to do.",
            |call: ToolCall, a: AlertArgs| async move {
                let by = &call.actor.email;
                let (_, ticket) =
                    sos::to_ticket(&call.state.records, &call.org, &a.alert, by).await?;
                whole(&call, ticket).await
            },
        ),
    ]
}

fn canned_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "support_canned_replies",
            "The team's ready answers for tickets and chats, by name, with whether each is offered in the reply box.",
            |call: ToolCall, a: CannedArgs| async move {
                let items = canned::list(&call.state.records, &call.org, &a.q, false).await?;
                Ok(json!({ "items": items }))
            },
        ),
        McpTool::write(
            "support_save_canned_reply",
            "Add a ready answer for tickets and chats, or change one. It is only offered to agents; nothing is sent.",
            |call: ToolCall, a: SaveCannedArgs| async move {
                let input = canned::Canned {
                    title: a.title,
                    category: a.category,
                    body: a.body,
                    active: a.active.unwrap_or(true),
                };
                let by = &call.actor.email;
                canned::save(
                    &call.state.records,
                    &call.org,
                    a.reply.as_deref(),
                    &input,
                    by,
                )
                .await
            },
        ),
        McpTool::write(
            "support_delete_canned_reply",
            "Delete a ready answer. To only stop offering it, save it with active false.",
            |call: ToolCall, a: CannedReplyArgs| async move {
                canned::delete(&call.state.records, &call.org, &a.reply).await?;
                Ok(json!({ "deleted": a.reply }))
            },
        )
        .confirmed(),
    ]
}

fn upkeep_tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "support_link_payment",
            "Say which payment, refund or order a ticket is about. Finance and the shop then keep its status on the ticket, and a finished refund resolves it.",
            |call: ToolCall, a: PaymentArgs| async move {
                let by = &call.actor.email;
                let t = payments::link(&call.state.records, &call.org, &a.ticket, &a.reference, by)
                    .await?;
                whole(&call, t).await
            },
        ),
        McpTool::write(
            "support_ask_approval",
            "Ask owners and admins for a yes about a ticket, such as a refund or an exception. It waits in the approvals of the Admin portal, and the answer shows in the conversation.",
            |call: ToolCall, a: AllowArgs| async move {
                let input = approvals::AskInput {
                    what: a.what,
                    why: a.why,
                    kind: a.kind,
                };
                let by = &call.actor.email;
                let t =
                    approvals::ask(&call.state.records, &call.org, &a.ticket, &input, by).await?;
                whole(&call, t).await
            },
        ),
        McpTool::write(
            "support_withdraw_approval",
            "Take back what a ticket asked owners and admins for, while it has no answer.",
            |call: ToolCall, a: TicketArgs| async move {
                let by = &call.actor.email;
                let t =
                    approvals::take_back(&call.state.records, &call.org, &a.ticket, by).await?;
                whole(&call, t).await
            },
        ),
        McpTool::write(
            "support_name_chat_visitor",
            "Write down who the visitor of a chat is: name, email and phone number.",
            |call: ToolCall, a: VisitorArgs| async move {
                let input = VisitorInput {
                    visitor: a.name,
                    email: a.email,
                    phone: a.phone,
                };
                let by = &call.actor.email;
                let chat =
                    visitor_chat::name_visitor(&call.state.records, &call.org, &a.chat, &input, by)
                        .await?;
                Ok(record(&chat))
            },
        ),
        McpTool::write(
            "support_set_mail_words",
            "Set the word rules of a mailbox: emails that say one of the words get the rule's category (grievance for complaints), priority and colleague. Owners and admins only.",
            |call: ToolCall, a: WordsArgs| async move {
                mail_rules::managers(call.person.as_ref().is_none_or(|p| p.manages()))?;
                let by = &call.actor.email;
                let saved = mail_rules::save_rules(
                    &call.state.records,
                    &call.org,
                    &a.mailbox,
                    &a.rules,
                    by,
                )
                .await?;
                Ok(
                    json!({ "mailbox": text(&saved.values, "mailbox"), "rules": mail_rules::of(&saved) }),
                )
            },
        ),
        McpTool::read(
            "support_list_inboxes",
            "The inboxes connected in Integrations that mails were told of, when the last one came, and whether a support mailbox takes them.",
            |call: ToolCall, _: NothingArgs| async move {
                Ok(json!({ "inboxes": inbox::inboxes(&call.state.records, &call.org).await? }))
            },
        ),
        McpTool::write(
            "support_read_inbox",
            "Make a support mailbox take the new mails of the inbox with its address, which is connected in Integrations, or stop it (on: false). Every mail then opens or answers a ticket. Owners and admins only.",
            |call: ToolCall, a: InboxArgs| async move {
                mail_rules::managers(call.person.as_ref().is_none_or(|p| p.manages()))?;
                let records = &call.state.records;
                let saved =
                    inbox::choose(records, &call.org, &a.mailbox, a.on, &call.actor.email).await?;
                Ok(record(&saved))
            },
        )
        .confirmed(),
        McpTool::read(
            "support_alert_results",
            "How the last alert of each alert rule went, by rule id: its status, and the error when it failed.",
            |call: ToolCall, _: NothingArgs| async move {
                alerts::results(&call.state.records, &call.org).await
            },
        ),
        McpTool::read(
            "support_slack_channels",
            "The channels of the Slack workspace, to point an alert rule at one: `id` goes in the rule's destination. Owners and admins only. Needs Slack connected in Integrations.",
            |call: ToolCall, _: NothingArgs| async move {
                let manager = call.person.as_ref().is_none_or(|p| p.manages());
                alerts::slack_channels(&call.state.records, &call.org, manager, &call.actor.email).await
            },
        ),
        McpTool::write(
            "support_test_alert",
            "Send a test message to where an alert rule sends.",
            |call: ToolCall, a: RuleArgs| async move {
                let by = &call.actor.email;
                Ok(record(
                    &alerts::test(&call.state.records, &call.org, &a.rule, by).await?,
                ))
            },
        )
        .confirmed(),
        McpTool::write(
            "support_publish_learning",
            "Publish a learning video or take it back to draft.",
            |call: ToolCall, a: PublishArgs| async move {
                let by = &call.actor.email;
                let saved = routes::publish_learning(
                    &call.state.records,
                    &call.org,
                    &a.learning,
                    &a.status,
                    by,
                )
                .await?;
                Ok(record(&saved))
            },
        ),
        McpTool::read(
            "support_learning_comments",
            "The comments under a learning on the help page, newest first, with their ids.",
            |call: ToolCall, a: LearningArgs| async move {
                comments::list(&call.state.records, &call.org, &a.learning).await
            },
        ),
        McpTool::write(
            "support_remove_learning_comment",
            "Take one comment off a learning on the help page, with a reason only the team keeps.",
            |call: ToolCall, a: CommentArgs| async move {
                let records = &call.state.records;
                let by = &call.actor.email;
                comments::take_off(records, &call.org, &a.learning, &a.comment, &a.why, by).await?;
                Ok(json!({ "removed": true }))
            },
        )
        .confirmed(),
        McpTool::write(
            "support_delete_learning",
            "Take a learning video off every list.",
            |call: ToolCall, a: LearningArgs| async move {
                routes::remove_learning(
                    &call.state.records,
                    &call.org,
                    &a.learning,
                    &call.actor.email,
                )
                .await?;
                Ok(json!({ "deleted": true }))
            },
        )
        .confirmed(),
    ]
}

fn other_tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "support_request_callback",
            "Add a callback request for a customer.",
            |call: ToolCall, a: CallbackArgs| async move {
                let input = CallbackInput {
                    name: a.name,
                    phone: a.phone,
                    email: a.email,
                    reason: a.about,
                    preferred_time: a.preferred_time,
                    ticket: None,
                };
                let made = routes::new_callback(
                    &call.state.records,
                    &call.org,
                    input,
                    false,
                    &call.actor.email,
                )
                .await?;
                Ok(record(&made))
            },
        ),
        McpTool::read(
            "support_check_callback_reason",
            "Ask AI whether a callback reason says what the call is about, and what to ask when it does not.",
            |call: ToolCall, a: AboutArgs| async move {
                ask::check_reason(&call.state.records, &call.org, &a.about, &call.actor.email).await
            },
        ),
        McpTool::write(
            "support_record_call",
            "Record that a callback was made (contacted) or close the request.",
            |call: ToolCall, a: OutcomeArgs| async move {
                let input = OutcomeInput {
                    action: a.action,
                    duration_minutes: a.duration_minutes,
                    conclusion: a.conclusion,
                };
                let saved = routes::record_call(
                    &call.state.records,
                    &call.org,
                    &a.callback,
                    input,
                    &call.actor.email,
                )
                .await?;
                Ok(record(&saved))
            },
        ),
        McpTool::read(
            "support_get_chat",
            "One live chat with its messages.",
            |call: ToolCall, a: ChatArgs| async move {
                let chat = routes::live(&call.state.records, &call.org, "chats", &a.chat).await?;
                routes::chat_answer(&call.state.records, &call.org, chat).await
            },
        ),
        McpTool::write(
            "support_reply_to_chat",
            "Answer in a live chat, or log what the visitor said (role visitor).",
            |call: ToolCall, a: ChatReplyArgs| async move {
                let input = ReplyInput {
                    body: a.body,
                    role: a.role,
                    ..ReplyInput::default()
                };
                let chat = routes::send_chat(
                    &call.state.records,
                    &call.org,
                    &a.id,
                    &input,
                    &call.actor.email,
                )
                .await?;
                routes::chat_answer(&call.state.records, &call.org, chat).await
            },
        ),
        McpTool::write(
            "support_close_chat",
            "Close a live chat.",
            |call: ToolCall, a: ChatArgs| async move {
                let chat =
                    routes::close_chat(&call.state.records, &call.org, &a.chat, &call.actor.email)
                        .await?;
                Ok(record(&chat))
            },
        ),
        McpTool::write(
            "support_chat_to_ticket",
            "Turn a chat into a ticket that starts with what was said.",
            |call: ToolCall, a: ChatArgs| async move {
                let (_, ticket) =
                    routes::escalate(&call.state.records, &call.org, &a.chat, &call.actor.email)
                        .await?;
                Ok(record(&ticket))
            },
        ),
        McpTool::write(
            "support_chat_to_customer",
            "Add the visitor of a chat to CRM as a customer. The chat needs their email or phone.",
            |call: ToolCall, a: ChatArgs| async move {
                let by = &call.actor.email;
                let chat = visitor_chat::keep_customer(&call.state.records, &call.org, &a.chat, by)
                    .await?;
                Ok(record(&chat))
            },
        ),
        McpTool::write(
            "support_publish_question",
            "Publish a question someone asked as an FAQ, with its answer.",
            |call: ToolCall, a: QuestionArgs| async move {
                let input = FaqInput {
                    question: a.question,
                    answer: a.answer,
                    category: a.category,
                    ..FaqInput::default()
                };
                let (_, faq) = routes::publish_question(
                    &call.state.records,
                    &call.org,
                    &a.submission,
                    input,
                    &call.actor.email,
                )
                .await?;
                Ok(record(&faq))
            },
        ),
        McpTool::write(
            "support_ignore_question",
            "Set a submitted question aside.",
            |call: ToolCall, a: SubmissionArgs| async move {
                let sub = routes::ignore(
                    &call.state.records,
                    &call.org,
                    &a.submission,
                    &call.actor.email,
                )
                .await?;
                Ok(record(&sub))
            },
        ),
        McpTool::write(
            "support_report_problem",
            "File a problem someone reported about the product, numbered and with its alert.",
            |call: ToolCall, a: ProblemArgs| async move {
                let input = ProblemInput {
                    reporter: a.reporter,
                    email: a.email,
                    phone: a.phone,
                    category: a.category,
                    message: a.message,
                    ..ProblemInput::default()
                };
                let made =
                    routes::take_report(&call.state.records, &call.org, input, &call.actor.email)
                        .await?;
                Ok(json!({ "reportNo": text(&made.values, "reportNo"), "report": record(&made) }))
            },
        ),
        McpTool::read(
            "support_ask_playbook",
            "Answer a customer's question from the team's own playbook, with the entries it is from; known is false when the playbook says nothing about it.",
            |call: ToolCall, a: PlaybookArgs| async move {
                let by = &call.actor.email;
                playbook::answer(&call.state.records, &call.org, &a.question, by).await
            },
        ),
        McpTool::read(
            "support_mail_threads",
            "The latest emails the mailboxes answered, with each one's ticket or report and its status.",
            |call: ToolCall, a: ThreadsArgs| async move {
                routes::threads_of(&call.state.records, &call.org, a.mailbox.as_deref()).await
            },
        ),
    ]
}
