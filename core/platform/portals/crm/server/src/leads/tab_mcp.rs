//! MCP tools of the reminders calendar and the lead page's further tabs: reminders, Logos & Images, Ask AI, social
//! chats, form responses, surveys and website pages. Writes need a reason; deletes and anything that reaches outside
//! (a survey link) also need `confirm: true`.

use crate::leads::media::{self, AddMedia, UpdateMedia};
use crate::leads::reminders::{self, Filter, ReminderInput};
use crate::leads::surveys::{self, SurveyInput};
use crate::leads::whatsapp::{self, SendWhatsapp};
use crate::leads::{ai, cold, site_emails, social, website};
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

#[derive(Deserialize, JsonSchema)]
pub struct ColdArgs {
    /// The lead's id.
    pub lead: String,
    #[serde(flatten)]
    pub ask: cold::Ask,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeadId {
    /// The lead's id.
    pub lead: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Id {
    /// The item's id.
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewReminder {
    #[serde(flatten)]
    pub reminder: ReminderInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChangeReminder {
    /// The reminder's id.
    pub id: String,
    #[serde(flatten)]
    pub reminder: ReminderInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaItem {
    /// The lead's id.
    pub lead: String,
    /// The image's id.
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// The lead's id.
    pub lead: String,
    /// The question (at most 4000 characters).
    pub message: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ActionStatus {
    /// The lead's id.
    pub lead: String,
    /// The assistant message's id.
    pub message: String,
    /// The proposal's id.
    pub action: String,
    /// DONE or DISMISSED.
    pub status: String,
    /// A short line on what happened (at most 300 characters).
    #[serde(default)]
    pub result_message: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Thread {
    /// The lead's id.
    pub lead: String,
    /// The thread's id from crm_lead_social_threads.
    pub thread: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Response {
    /// The lead's id.
    pub lead: String,
    /// The survey's id.
    pub survey: String,
    /// An entry to change; leave out to log a new MANUAL entry.
    #[serde(default)]
    pub entry: Option<String>,
    /// Answers by question id: text, an option, or a list of options for a multiple choice.
    #[serde(default)]
    pub answers: Map<String, Value>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkArgs {
    /// The lead's id.
    pub lead: String,
    /// The survey's id.
    pub survey: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveSurvey {
    /// The survey's id; leave out to create one.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(flatten)]
    pub survey: SurveyInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scrape {
    /// The lead's id.
    pub lead: String,
    /// How many pages to discover, 1 to 200 (default 20).
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScoreChatsArgs {
    /// The lead's id.
    pub lead: String,
    /// Read every chat again, not only those with new messages.
    #[serde(default)]
    pub force: bool,
}

/// A message to write to a lead.
#[derive(Deserialize, JsonSchema)]
pub struct SendTool {
    /// The lead's id.
    pub lead: String,
    #[serde(flatten)]
    pub message: SendWhatsapp,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "crm_lead_whatsapp",
            "A lead's WhatsApp chat: its numbers with whether the 24-hour window is open, the messages oldest first (what they wrote and what the team sent, with delivery status) and the approved templates.",
            |call: ToolCall, a: LeadId| async move { whatsapp::thread(&call.state.records, &call.org, &a.lead).await },
        ),
        McpTool::write(
            "crm_send_lead_whatsapp",
            "Sends a WhatsApp message to one of a lead's numbers: mode text only within 24 hours of their last message, else mode template with an approved template and its values. Ask the user first.",
            |call: ToolCall, a: SendTool| async move {
                whatsapp::send(&call.state.records, &call.org, &a.lead, &a.message, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_calendar",
            "The reminders calendar for a range: reminders (editable) and every lead's next follow-up date (read-only), sorted by due time. Filter by from / to, status (pending, done, all), entity type (a lead type or general) and lead.",
            |call: ToolCall, a: Filter| async move { reminders::calendar(&call.state.records, &call.org, &a).await },
        ),
        McpTool::read(
            "crm_list_reminders",
            "Reminders by due date, filtered like crm_calendar (without follow-ups).",
            |call: ToolCall, a: Filter| async move { reminders::list(&call.state.records, &call.org, &a).await },
        ),
        McpTool::write(
            "crm_create_reminder",
            "Adds a reminder (title and due date required; without a lead it is a GENERAL reminder).",
            |call: ToolCall, a: NewReminder| async move {
                reminders::create(&call.state.records, &call.org, &a.reminder, &call.actor.email).await
            },
        ),
        McpTool::write(
            "crm_update_reminder",
            "Changes a reminder's title, due date, notes, status or assignee.",
            |call: ToolCall, a: ChangeReminder| async move {
                reminders::update(&call.state.records, &call.org, &a.id, &a.reminder, &call.actor.email).await
            },
        ),
        McpTool::write(
            "crm_toggle_reminder",
            "Ticks a reminder done, or back to pending.",
            |call: ToolCall, a: Id| async move {
                reminders::toggle(&call.state.records, &call.org, &a.id, &call.actor.email).await
            },
        ),
        McpTool::write(
            "crm_delete_reminder",
            "Deletes a reminder. Ask the user first.",
            |call: ToolCall, a: Id| async move {
                reminders::delete(&call.state.records, &call.org, &a.id, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_list_lead_media",
            "A lead's Logos & Images: each group (logo up to 10, image up to 50) with its images (name, link, size, type).",
            |call: ToolCall, a: LeadId| async move { media::list(&call.state.records, &call.org, &a.lead).await },
        ),
        McpTool::write(
            "crm_add_lead_media",
            "Adds an image to a lead's logos or images, from an uploaded file id or a public image link (PNG, JPEG, GIF or WebP).",
            |call: ToolCall, a: AddMedia| async move {
                media::add(&call.state.records, &call.org, &a, &call.actor.email).await
            },
        ),
        McpTool::write(
            "crm_update_lead_media",
            "Renames a lead's image or moves it to the other group.",
            |call: ToolCall, a: UpdateMedia| async move { media::update(&call.state.records, &call.org, &a).await },
        ),
        McpTool::write(
            "crm_delete_lead_media",
            "Deletes a lead's image. Ask the user first.",
            |call: ToolCall, a: MediaItem| async move {
                media::remove(&call.state.records, &call.org, &a.lead, &a.id).await
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_lead_context",
            "What the CRM knows about a lead, assembled as Ask AI sees it: profile, manual logs, activity, emails, calls, reminders and fetched website pages, each trimmed to its budget, with per-source counts and a token estimate.",
            |call: ToolCall, a: LeadId| async move {
                let (text, stats) = ai::context(&call.state.records, &call.org, &a.lead).await?;
                Ok(json!({ "context": text, "stats": stats }))
            },
        ),
        McpTool::read(
            "crm_lead_ai_thread",
            "Your Ask AI conversation about a lead, with each answer's proposals and their status.",
            |call: ToolCall, a: LeadId| async move {
                ai::thread(&call.state.records, &call.org, &a.lead, &call.actor.email).await
            },
        ),
        McpTool::write(
            "crm_ask_lead_ai",
            "Asks the lead assistant a question; the answer may propose up to three actions (email draft, new reminder, reminder change) that nothing carries out by itself.",
            |call: ToolCall, a: Ask| async move {
                ai::ask(&call.state.records, &call.org, &a.lead, &call.actor.email, &a.message).await
            },
        ),
        McpTool::read(
            "crm_lead_email_drafts",
            "The drafts of a first email to a lead, one per tone, with which were sent.",
            |call: ToolCall, a: LeadId| async move {
                cold::list(&call.state.records, &call.org, &a.lead).await
            },
        ),
        McpTool::write(
            "crm_write_lead_email_drafts",
            "Has the AI write a first email to a lead in 1 to 4 tones, from what the CRM knows of it, and keeps them as drafts. Nothing is sent.",
            |call: ToolCall, a: ColdArgs| async move {
                let by = (call.actor.email.as_str(), "");
                cold::write(&call.state.records, &call.org, &a.lead, &a.ask, by).await
            },
        ),
        McpTool::write(
            "crm_set_lead_ai_action_status",
            "Marks an Ask AI proposal DONE or DISMISSED.",
            |call: ToolCall, a: ActionStatus| async move {
                ai::set_action(&call.state.records, &call.org, &a.lead, &call.actor.email, &a.message, &a.action, &a.status, a.result_message.as_deref()).await
            },
        ),
        McpTool::write(
            "crm_clear_lead_ai",
            "Starts a new Ask AI conversation about a lead (the old one is removed). Ask the user first.",
            |call: ToolCall, a: LeadId| async move {
                ai::clear(&call.state.records, &call.org, &a.lead, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_lead_social_threads",
            "Social direct-message threads matched to a lead by handle, phone, email or a marketing lead link, with network, participant, last message, the AI score (0-100) and label (HOT_LEAD, INTERESTED, SUPPORT, COMPLAINT, GENERAL, SPAM) with its reason; aiStatus PENDING means a newer message waits for crm_score_lead_social_chats. passedOn lists the chats Marketing passed on as this lead, with what the person needs and how keen Marketing's AI found them (score, and hot, warm or cold).",
            |call: ToolCall, a: LeadId| async move { social::threads(&call.state.records, &call.org, &a.lead).await },
        ),
        McpTool::write(
            "crm_score_lead_social_chats",
            "Has the AI score a lead's social chats that have a newer message than their score (force: every chat), and answers the threads with their scores and labels. The scores are the AI's reading: give them as advice.",
            |call: ToolCall, a: ScoreChatsArgs| async move {
                social::score_threads(&call.state.records, &call.org, &a.lead, a.force, &call.actor.email).await
            },
        ),
        McpTool::read(
            "crm_lead_social_thread",
            "One social thread's messages, theirs and the team's replies, oldest first.",
            |call: ToolCall, a: Thread| async move {
                social::thread(&call.state.records, &call.org, &a.lead, &a.thread).await
            },
        ),
        McpTool::read(
            "crm_lead_form_responses",
            "Website form responses matched to a lead by its contact emails, newest first.",
            |call: ToolCall, a: LeadId| async move {
                social::form_responses(&call.state.records, &call.org, &a.lead).await
            },
        ),
        McpTool::read(
            "crm_list_surveys",
            "The organization's lead surveys with their questions and steps.",
            |call: ToolCall, _a: Empty| async move { surveys::list_surveys(&call.state.records, &call.org).await },
        ),
        McpTool::write(
            "crm_save_survey",
            "Creates or replaces a lead survey (title, lead type, category, a cover picture, a thank-you page with a button, questions: SECTION, TEXT, TEXTAREA, EMAIL, PHONE, NUMBER, DATE, MCQ, DROPDOWN, YESNO, RATING from 1 to 3..10, NPS from 0 to 10).",
            |call: ToolCall, a: SaveSurvey| async move {
                surveys::save_survey(&call.state.records, &call.org, a.id.as_deref(), &a.survey, &call.actor.email).await
            },
        ),
        McpTool::read(
            "crm_list_lead_surveys",
            "The surveys that fit a lead and every generation for it (MANUAL, LINK or APP; pending, filled or revoked) with answers.",
            |call: ToolCall, a: LeadId| async move {
                surveys::lead_surveys(&call.state.records, &call.org, &a.lead).await
            },
        ),
        McpTool::write(
            "crm_save_survey_response",
            "Saves survey answers for a lead (a new MANUAL entry, or a change to an entry). Required questions need an answer.",
            |call: ToolCall, a: Response| async move {
                surveys::save_response(&call.state.records, &call.org, &a.lead, &a.survey, a.entry.as_deref(), &a.answers, &call.actor.email).await
            },
        ),
        McpTool::write(
            "crm_create_survey_link",
            "Makes a one-use public link to a survey for a lead; the address is only in this answer. Ask the user first.",
            |call: ToolCall, a: LinkArgs| async move {
                surveys::create_link(&call.state.records, &call.org, &a.lead, &a.survey, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "crm_revoke_survey_link",
            "Stops a pending survey link working.",
            |call: ToolCall, a: Id| async move { surveys::revoke_link(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::write(
            "crm_delete_survey_entry",
            "Permanently removes a survey generation or response from a lead's log. Ask the user first.",
            |call: ToolCall, a: Id| async move { surveys::delete_entry(&call.state.records, &call.org, &a.id).await },
        )
        .confirmed(),
        McpTool::read(
            "crm_list_website_pages",
            "A lead's saved website pages (URL, title, DISCOVERED / FETCHED / ERROR, characters, content) and its website.",
            |call: ToolCall, a: LeadId| async move { website::list(&call.state.records, &call.org, &a.lead).await },
        ),
        McpTool::write(
            "crm_scrape_website",
            "Discovers up to N pages (1 to 200) of the lead's website from its sitemap or homepage links (same site only) and saves the new ones.",
            |call: ToolCall, a: Scrape| async move {
                website::scrape(&call.state.records, &call.org, &a.lead, a.limit.unwrap_or(i64::from(website::LIMIT_INITIAL))).await
            },
        ),
        McpTool::write(
            "crm_find_website_emails",
            "Reads the home and contact pages of a lead's or company's website (respecting its robots.txt) and lists the email addresses on them. Give `keep` to save some on the record.",
            |call: ToolCall, a: SiteEmails| async move {
                let (records, org, of) = (&call.state.records, &call.org, a.of.module());
                match a.keep {
                    Some(emails) => site_emails::keep(records, org, of, &a.id, &emails, &call.actor.email).await,
                    None => site_emails::find(records, org, of, &a.id).await,
                }
            },
        ),
        McpTool::write(
            "crm_fetch_page_content",
            "Reads one saved website page into its title and readable text (for Ask AI and quality checks).",
            |call: ToolCall, a: Id| async move { website::fetch_content(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::write(
            "crm_delete_website_page",
            "Removes a saved website page. Ask the user first.",
            |call: ToolCall, a: Id| async move { website::delete(&call.state.records, &call.org, &a.id).await },
        )
        .confirmed(),
    ]
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SiteEmails {
    /// `lead` or `company`.
    of: Of,
    /// Its id.
    id: String,
    /// Addresses to save on it; leave out to look for them.
    #[serde(default)]
    keep: Option<Vec<String>>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Of {
    Lead,
    Company,
}

impl Of {
    fn module(&self) -> &'static str {
        match self {
            Self::Lead => "leads",
            Self::Company => "companies",
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Empty {}
