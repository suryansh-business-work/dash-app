//! The lead page's MCP tools: the page in one read, its campaigns, manual logs, the communication log (transcripts
//! and AI summaries), emailing a lead and calling one. Writes need a reason; sending an email or placing a call also
//! needs `confirm: true`, because it reaches a real person.

use crate::leads::calls::{self, StartCall};
use crate::leads::campaigns;
use crate::leads::comms::{self, Filter};
use crate::leads::conversations;
use crate::leads::detail::{self, SendEmail};
use crate::leads::nearby;
use crate::leads::notes::{self, Author, NoteInput};
use crate::leads::visits;
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeadId {
    /// The lead's id.
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NearbyArgs {
    /// The lead at the centre.
    pub id: String,
    /// Kilometres around the lead, 0.5 to 50.
    pub radius_km: Option<f64>,
    /// Only leads of this lead type.
    pub lead_type: Option<String>,
    /// Only the shortlisted leads.
    pub shortlisted: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShortlistArgs {
    /// The lead at the centre.
    pub id: String,
    /// The lead found near it.
    pub other: String,
    pub shortlisted: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LogId {
    /// The communication log's id.
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordingArgs {
    /// The call log's id.
    pub id: String,
    /// Where the recording can be heard: a full https address.
    pub url: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TranscriptArgs {
    /// The call log's id.
    pub id: String,
    /// The whole transcript as text (or leave empty and give segments).
    #[serde(default)]
    pub transcript: String,
    /// The lines as spoken (speaker AGENT or LEAD).
    #[serde(default)]
    pub segments: Vec<comms::Segment>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SummaryArgs {
    /// The call log's id.
    pub id: String,
    /// Make a new summary even when one exists.
    #[serde(default)]
    pub force: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AddNote {
    /// The lead's id.
    pub lead: String,
    #[serde(flatten)]
    pub note: NoteInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChangeNote {
    /// The lead's id.
    pub lead: String,
    /// The log's id.
    pub id: String,
    #[serde(flatten)]
    pub note: NoteInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteId {
    /// The lead's id.
    pub lead: String,
    /// The log's id.
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderArgs {
    /// The lead's id.
    pub lead: String,
    /// The email template's id.
    pub template: String,
    /// Placeholder values; the lead's own fill the rest.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SendArgs {
    /// The lead's id.
    pub lead: String,
    #[serde(flatten)]
    pub email: SendEmail,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ControlArgs {
    /// The call log's id.
    pub id: String,
    /// END (MUTE, UNMUTE, HOLD and RESUME are refused for calls placed through Integrations).
    pub action: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

fn operator(call: &ToolCall) -> Author {
    Author {
        email: call.actor.email.clone(),
        name: "AI assistant (MCP)".into(),
        manager: true,
    }
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CampaignArgs {
    /// The lead's id.
    pub id: String,
    /// One channel (email, whatsapp, sms, …), or empty for every one.
    #[serde(default)]
    pub channel: String,
    /// Page, from 1.
    #[serde(default)]
    pub page: Option<usize>,
    /// 1 to 50 (default 10).
    #[serde(default)]
    pub page_size: Option<usize>,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "crm_get_lead_detail",
            "The lead page in one read: the lead, contacts, social links, services, dynamic values, assignee, stages (allowed ones), quality summary, stage history, email statuses, template values and tab counts.",
            |call: ToolCall, a: LeadId| async move { detail::view(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::read(
            "crm_lead_campaigns",
            "The campaigns a lead was part of, the CRM's broadcasts (source crm) and the Marketing portal's (source marketing), one page, newest first, optionally on one channel, with each message's event (queued, sent, delivered, opened, clicked, failed), the lead's reply or opt-out, and a summary (campaigns, sent, opened, clicked, replied, unsubscribed, conversions, revenue, last campaign, count per channel). clicked is null when there are broadcasts only: they do not track clicks.",
            |call: ToolCall, a: CampaignArgs| async move {
                let q = campaigns::CampaignQuery { channel: a.channel, page: a.page.unwrap_or(1), page_size: a.page_size.unwrap_or(10) };
                campaigns::of_lead(&call.state.records, &call.org, &a.id, &q).await
            },
        ),
        McpTool::read(
            "crm_lead_bookings",
            "The meetings and appointments a lead booked in the Bookings portal (matched by email address), latest first: number, what, when, status, people, and the result written after the meeting when there is one. Also how many are still to come. Bookings made before the CRM began to copy them are not there.",
            |call: ToolCall, a: LeadId| async move { visits::of_lead(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::read(
            "crm_lead_nearby",
            "The other leads around a lead, nearest first, inside radiusKm (0.5 to 50, 5 when left out), optionally of one leadType or only the shortlisted ones: name, type, stage, city, area, first phone and email, map point, distanceKm and whether it is shortlisted. Distances are straight lines; approximate is true when one of the two points is only an area or a city. A lead with no place answers centre null and why. unlocated counts the leads with no place at all.",
            |call: ToolCall, a: NearbyArgs| async move {
                let ask = nearby::Ask { radius_km: a.radius_km, lead_type: a.lead_type, shortlisted: a.shortlisted };
                nearby::around(&call.state.records, &call.org, &a.id, &ask).await
            },
        ),
        McpTool::write(
            "crm_lead_road_distances",
            "How far the nearest leads around a lead are by road, by car without traffic: roadKm and minutes for at most the 24 nearest inside radiusKm (null where no road leads). Asks the organization's Google Maps or Mapbox connection, which may cost money.",
            |call: ToolCall, a: NearbyArgs| async move {
                let by = operator(&call).email;
                let ask = nearby::Ask { radius_km: a.radius_km, lead_type: a.lead_type, shortlisted: a.shortlisted };
                nearby::roads(&call.state.records, &call.org, &a.id, &ask, &by).await
            },
        ),
        McpTool::write(
            "crm_shortlist_nearby_lead",
            "Puts a lead found near another one on that lead's Nearby shortlist (shortlisted true), or takes it off (false).",
            |call: ToolCall, a: ShortlistArgs| async move {
                let by = operator(&call).email;
                nearby::shortlist(&call.state.records, &call.org, &a.id, &a.other, a.shortlisted, &by).await
            },
        ),
        McpTool::read(
            "crm_list_lead_notes",
            "A lead's manual logs (newest first, deleted ones as a placeholder) and their history (created, updated, deleted).",
            |call: ToolCall, a: LeadId| async move {
                notes::list(&call.state.records, &call.org, &a.id, &operator(&call)).await
            },
        ),
        McpTool::write(
            "crm_add_lead_note",
            "Adds a manual log to a lead (HTML body; tagged teammates get an email).",
            |call: ToolCall, a: AddNote| async move {
                notes::create(&call.state.records, &call.org, &a.lead, &a.note, &operator(&call)).await
            },
        ),
        McpTool::write(
            "crm_update_lead_note",
            "Changes a lead's manual log.",
            |call: ToolCall, a: ChangeNote| async move {
                notes::update(&call.state.records, &call.org, &a.lead, &a.id, &a.note, &operator(&call)).await
            },
        ),
        McpTool::write(
            "crm_delete_lead_note",
            "Deletes a lead's manual log for everyone (a \"This log was deleted\" note stays). Ask the user first.",
            |call: ToolCall, a: NoteId| async move {
                notes::delete(&call.state.records, &call.org, &a.lead, &a.id, &operator(&call)).await
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_list_communications",
            "The communication log (emails and calls) of a lead or of every lead: newest first, with counts by type and search.",
            |call: ToolCall, a: Filter| async move { comms::list(&call.state.records, &call.org, &a).await },
        ),
        McpTool::read(
            "crm_get_communication",
            "One email or call log: status, transcript, AI summary, cost.",
            |call: ToolCall, a: LogId| async move { comms::get(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::write(
            "crm_request_transcript",
            "Asks for a call's transcript.",
            |call: ToolCall, a: LogId| async move { comms::request_transcript(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::write(
            "crm_set_call_recording",
            "Saves where a call's recording can be heard (an https address), so its transcript can be asked for with crm_request_transcript.",
            |call: ToolCall, a: RecordingArgs| async move { comms::set_recording(&call.state.records, &call.org, &a.id, &a.url).await },
        ),
        McpTool::write(
            "crm_save_call_transcript",
            "Stores a call's transcript (text or speaker lines) so it can be read and summarised.",
            |call: ToolCall, a: TranscriptArgs| async move {
                comms::save_transcript(&call.state.records, &call.org, &a.id, &a.transcript, &a.segments).await
            },
        ),
        McpTool::write(
            "crm_summarize_communication",
            "Writes the AI summary of a call from its transcript (key points, sentiment, outcome, follow-ups, one follow-up reminder).",
            |call: ToolCall, a: SummaryArgs| async move {
                comms::summarize(&call.state.records, &call.org, &a.id, a.force, Some(&call.actor.email)).await
            },
        ),
        McpTool::read(
            "crm_email_conversation",
            "The whole email conversation one email of a lead's log belongs to, oldest first, with whom an answer goes to. Answer it with crm_send_lead_email and `answers` set to that email's id.",
            |call: ToolCall, a: LogId| async move { conversations::view(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::read(
            "crm_lead_email_options",
            "What the email window offers for a lead: its templates (with placeholders and their values), the lead's values, its email addresses and the default subject.",
            |call: ToolCall, a: LeadId| async move { detail::compose_options(&call.state, &call.org, &a.id).await },
        ),
        McpTool::read(
            "crm_email_senders",
            "The email connections the person may send a lead's email through: shared ones and their own mailboxes.",
            |call: ToolCall, _: NoArgs| async move { Ok(detail::senders(&call.state.records, &call.org, &operator(&call)).await) },
        ),
        McpTool::read(
            "crm_render_template",
            "Renders an email template for a lead (its values under the given ones): subject, HTML and attachments.",
            |call: ToolCall, a: RenderArgs| async move {
                detail::render(&call.state, &call.org, &a.lead, &a.template, &a.values).await
            },
        ),
        McpTool::write(
            "crm_send_lead_email",
            "Emails one of a lead's contacts (mode template, text or rich) through the default email connection (or `provider`, an id of crm_email_senders) and logs it. Show the user the email and ask first.",
            |call: ToolCall, a: SendArgs| async move {
                detail::send_email(&call.state, &call.org, &a.lead, &a.email, &operator(&call)).await
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_call_setup",
            "The call window's choices: the call connection and the agent phone last used.",
            |call: ToolCall, _: NoArgs| async move { calls::setup(&call.state.records, &call.org, &call.actor.email).await },
        ),
        McpTool::read(
            "crm_call_connections",
            "The call connections a call can go through (their id, name and number), for crm_start_call.",
            |call: ToolCall, _: NoArgs| async move {
                Ok(calls::connections(&call.state.records, &call.org, &call.actor.email).await)
            },
        ),
        McpTool::write(
            "crm_start_call",
            "Places a click-to-call: the agent's phone rings first, then the lead's number. Ask the user first.",
            |call: ToolCall, a: StartCall| async move {
                calls::start(&call.state.records, &call.org, &a, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "crm_control_call",
            "Ends a live call: hangs up both lines at the carrier.",
            |call: ToolCall, a: ControlArgs| async move {
                calls::control(&call.state.records, &call.org, &a.id, &a.action, &call.actor.email).await
            },
        ),
        McpTool::read(
            "crm_call_status",
            "A call's live status, duration and outcome.",
            |call: ToolCall, a: LogId| async move { calls::status(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::read(
            "crm_active_call",
            "The caller's live call, if any (started in the last three hours).",
            |call: ToolCall, _: NoArgs| async move {
                Ok(json!({ "call": comms::active_call(&call.state.records, &call.org, &call.actor.email).await? }))
            },
        ),
    ]
}
