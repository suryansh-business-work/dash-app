//! MCP tools of what Marketing does beyond plain records: campaigns from the check to the results, approvals, audience
//! sizes, outreach and link figures, and customer notifications. The engine's generic tools already list, read and
//! write the records themselves.

use crate::api_campaigns as campaigns;
use crate::api_outreach::{EnrollInput, enroll_into};
use crate::campaigns::{ByHand, Settings};
use crate::engagement::{self, Note};
use crate::util::{DAY_MS, day_key, now_ms};
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct None_ {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct CampaignId {
    /// The campaign's id (a `campaigns` record).
    campaign_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct CheckArgs {
    campaign_id: String,
    /// True lists the people left out, with the reason; otherwise the people reached.
    #[serde(default)]
    left_out: bool,
    /// Part of a name, email, phone or company.
    #[serde(default)]
    search: String,
    #[serde(default)]
    page: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct HandArgs {
    campaign_id: String,
    /// Audience list ids nobody of whom gets it.
    #[serde(default)]
    exclude_audiences: Vec<String>,
    /// Contact ids who get it whatever the lists say (an opt-out still counts).
    #[serde(default)]
    add_contacts: Vec<String>,
    /// Contact ids who do not get it.
    #[serde(default)]
    leave_out_contacts: Vec<String>,
    /// The key of the organization's own kind of email it is, from get_email_kinds_and_footer; empty for none.
    #[serde(default)]
    email_kind: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PreviewArgs {
    campaign_id: String,
    /// A contact to fill the message in for; empty for somebody the campaign reaches.
    #[serde(default)]
    contact_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct TestArgs {
    campaign_id: String,
    /// Up to 10 email addresses (phone numbers for WhatsApp); empty for the saved test addresses.
    #[serde(default)]
    to: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SubmitArgs {
    campaign_id: String,
    /// The reviewer's email, if one person should decide.
    #[serde(default)]
    reviewer: String,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ActionArgs {
    campaign_id: String,
    /// "pause", "resume", "cancel", "retry" (the failed messages) or "withdraw" (from approval).
    action: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct RecipientArgs {
    campaign_id: String,
    /// all, waiting, reached, delivered, opened, not-opened, clicked, replied (wrote back), converted (bought something or became a lead), unsubscribed, failed, skipped or cancelled.
    which: String,
    #[serde(default)]
    search: String,
    #[serde(default)]
    page: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SaveAudienceArgs {
    campaign_id: String,
    /// The group to keep, e.g. "not-opened" (see list_campaign_people).
    which: String,
    /// The new list's name.
    name: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ContactArgs {
    /// The contact's id (a `contacts` record).
    contact_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct RangeArgs {
    /// First day, YYYY-MM-DD; the last 30 days when both are left out.
    #[serde(default)]
    from: String,
    /// Last day, YYYY-MM-DD.
    #[serde(default)]
    to: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SettingsArgs {
    /// The whole settings object from get_campaign_settings, changed; keep its `version`.
    settings: Value,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct DecideArgs {
    /// The approval's id (an `approvals` record).
    approval_id: String,
    /// "approved", "changes-requested" or "rejected".
    decision: String,
    /// Why; needed unless it is approved.
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AudienceArgs {
    /// The list's id (an `audiences` record).
    audience_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NotifyArgs {
    /// Customers' email addresses, at most 100.
    to: Vec<String>,
    notification: Note,
}

/// The last 30 days on the organization's clock when no range is given.
async fn dashboard(call: ToolCall, a: RangeArgs) -> ApiResult<Value> {
    let records = &call.state.records;
    let tz = crate::campaign_engine::settings(records, &call.org)
        .await?
        .offset;
    let or = |day: String, ago: i64| {
        if day.trim().is_empty() {
            day_key(now_ms() - ago * DAY_MS, tz)
        } else {
            day
        }
    };
    campaigns::dashboard(records, &call.org, &or(a.from, 29), &or(a.to, 0), tz).await
}

/// Who goes into an outreach sequence.
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct EnrollArgs {
    /// The sequence's id (a `sequences` record).
    sequence_id: String,
    /// Contact ids; leave empty to choose by audience, stage or city.
    #[serde(default)]
    contacts: Vec<String>,
    /// An audience id; the sequence's own when none is named.
    #[serde(default)]
    audience: Option<String>,
    /// Only contacts in this stage.
    #[serde(default)]
    stage: Option<String>,
    /// Only contacts whose city contains this.
    #[serde(default)]
    city: Option<String>,
}

async fn enroll(call: ToolCall, a: EnrollArgs, dry_run: bool) -> ApiResult<Value> {
    let input = EnrollInput {
        contacts: a.contacts,
        audience: a.audience,
        stage: a.stage,
        city: a.city,
        dry_run,
        tz: None,
    };
    let by = &call.actor.email;
    enroll_into(&call.state.records, &call.org, &a.sequence_id, &input, by).await
}

fn outreach() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "preview_sequence_enrollment",
            "How many contacts would be put in an outreach sequence, and how many are in it already or left out. Changes nothing.",
            |c: ToolCall, a: EnrollArgs| enroll(c, a, true),
        ),
        McpTool::write(
            "enroll_in_sequence",
            "Puts contacts in an outreach sequence, so its messages start going out to them. Read preview_sequence_enrollment first.",
            |c: ToolCall, a: EnrollArgs| enroll(c, a, false),
        )
        .confirmed(),
    ]
}

pub fn tools() -> Vec<McpTool> {
    let mut out = reads();
    out.extend(writes());
    out.extend(outreach());
    out
}

fn reads() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "check_campaign_audience",
            "Who an email or WhatsApp campaign reaches and who is left out, with the reason (no address, opted out, excluded list, same address, message limit), 25 a page. Read it before launching.",
            |c: ToolCall, a: CheckArgs| async move {
                let show = if a.left_out { "left-out" } else { "" };
                campaigns::audience_check(
                    &c.state.records,
                    &c.org,
                    &a.campaign_id,
                    show,
                    &a.search,
                    a.page.unwrap_or(1),
                )
                .await
            },
        ),
        McpTool::read(
            "preview_campaign_message",
            "The campaign's message as one person gets it (subject, preview text, HTML or WhatsApp template values), what still has to be filled in (`problems`), and the personal fields a message may use.",
            |c: ToolCall, a: PreviewArgs| async move {
                campaigns::preview(
                    &c.state.records,
                    &c.org,
                    &c.state.cfg.public_origin,
                    &a.campaign_id,
                    &a.contact_id,
                )
                .await
            },
        ),
        McpTool::read(
            "get_campaign_results",
            "A sent campaign's results: how many people are waiting, reached, delivered, opened, clicked, unsubscribed, failed and left out, with the reasons, clicks per link and devices.",
            |c: ToolCall, a: CampaignId| async move {
                campaigns::detail(
                    &c.state.records,
                    &c.org,
                    &c.state.cfg.public_origin,
                    &a.campaign_id,
                )
                .await
            },
        ),
        McpTool::read(
            "list_campaign_people",
            "The people of a launched campaign by what happened to their message, 25 a page.",
            |c: ToolCall, a: RecipientArgs| async move {
                campaigns::recipient_page(
                    &c.state.records,
                    &c.org,
                    &a.campaign_id,
                    &a.which,
                    &a.search,
                    a.page.unwrap_or(1),
                )
                .await
            },
        ),
        McpTool::read(
            "list_campaign_conversions",
            "What a campaign brought: each order, payment or converted lead of somebody who clicked its email or read its WhatsApp message within the organization's days, with the total, the revenue and the revenue per person reached.",
            |c: ToolCall, a: CampaignId| async move {
                crate::conversions::list(&c.state.records, &c.org, &a.campaign_id).await
            },
        ),
        McpTool::read(
            "get_contact_campaigns",
            "Every campaign one contact was part of, with what they did: delivered, opened, clicked, unsubscribed.",
            |c: ToolCall, a: ContactArgs| async move {
                campaigns::history(&c.state.records, &c.org, &a.contact_id).await
            },
        ),
        McpTool::read(
            "get_campaign_dashboard",
            "Email and WhatsApp campaign figures of a range next to the range before it: totals and rates, by channel, by day, the hours people open and click, the best campaigns, and what is running, scheduled, waiting or in trouble.",
            dashboard,
        ),
        McpTool::read(
            "get_campaign_settings",
            "The organization's sending limits: quiet hours and clock, messages a minute, the most campaign messages one person gets, test addresses, link tagging.",
            |c: ToolCall, _: None_| async move {
                crate::campaign_engine::settings(&c.state.records, &c.org).await
            },
        ),
        McpTool::read(
            "get_audience_size",
            "How many people are in an audience list now, and how many have an email address and a phone number.",
            |c: ToolCall, a: AudienceArgs| async move {
                let records = &c.state.records;
                let list =
                    crate::common::live(records, &c.org, "audiences", &a.audience_id).await?;
                let tz = crate::campaign_engine::settings(records, &c.org)
                    .await?
                    .offset;
                let people = crate::api_audiences::members_of(
                    records,
                    &c.org,
                    &list,
                    crate::api_audiences::clock(Some(tz)),
                )
                .await?;
                Ok(
                    json!({ "list": list.values.get("name"), "counts": crate::audiences::counts(people.iter().map(|p| &p.values)) }),
                )
            },
        ),
        McpTool::read(
            "get_engagement_summary",
            "Push devices by platform, and how many customer notifications were sent, read and answered in the last 30 days.",
            |c: ToolCall, _: None_| async move { engagement::summary(&c.state.records, &c.org).await },
        ),
    ]
}

fn writes() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "set_campaign_people",
            "Chooses by hand which audience lists and contacts a campaign leaves out, which contacts it adds, and what kind of email it is. Replaces the earlier choice; only before the launch.",
            |c: ToolCall, a: HandArgs| async move {
                let hand = ByHand {
                    exclude: a.exclude_audiences,
                    include: a.add_contacts,
                    leave_out: a.leave_out_contacts,
                    kind: a.email_kind,
                };
                campaigns::set_hand(&c.state.records, &c.org, &a.campaign_id, hand, &c.actor.email).await?;
                campaigns::audience_check(&c.state.records, &c.org, &a.campaign_id, "", "", 1).await
            },
        ),
        McpTool::write(
            "send_campaign_test",
            "Sends a campaign's message to up to 10 test addresses, filled in for a sample person. Not tracked or counted.",
            |c: ToolCall, a: TestArgs| async move {
                campaigns::send_test(&c.state.records, &c.org, &c.state.cfg.public_origin, &a.campaign_id, &a.to, "", &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "submit_campaign_for_approval",
            "Sends a planned campaign to the approval queue; approving it launches it.",
            |c: ToolCall, a: SubmitArgs| async move {
                campaigns::submit(&c.state.records, &c.org, &c.state.cfg.public_origin, &a.campaign_id, &c.actor.email, &a.reviewer, &a.note).await
            },
        ),
        McpTool::write(
            "launch_campaign",
            "Launches a planned email or WhatsApp campaign: now, or at its send time. A social campaign puts its posts on their way, each at its time. Messages to real people cannot be taken back: show the user the audience check and the preview first.",
            |c: ToolCall, a: CampaignId| async move {
                campaigns::launch(&c.state.records, &c.org, &c.state.cfg.public_origin, &a.campaign_id, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "change_campaign_run",
            "Pauses, resumes or cancels a launched campaign, sends its failed messages again, or takes it back from approval.",
            |c: ToolCall, a: ActionArgs| async move {
                if a.action == "launch" {
                    return Err(crate::common::refuse("Use launch_campaign to launch."));
                }
                campaigns::act(&c.state.records, &c.org, &c.state.cfg.public_origin, &a.campaign_id, &a.action, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "duplicate_campaign",
            "Makes a planned copy of a campaign with the same audience and message, without the results.",
            |c: ToolCall, a: CampaignId| async move {
                campaigns::duplicate(&c.state.records, &c.org, &a.campaign_id, &c.actor.email).await
            },
        ),
        McpTool::write(
            "save_campaign_audience",
            "Keeps a group of a campaign's people (for example those who did not open it) as a fixed audience list, for a follow-up.",
            |c: ToolCall, a: SaveAudienceArgs| async move {
                campaigns::save_audience(&c.state.records, &c.org, &a.campaign_id, &a.which, &a.name, &c.actor.email).await
            },
        ),
        McpTool::write(
            "update_campaign_settings",
            "Replaces the organization's campaign sending limits. Read them with get_campaign_settings first.",
            |c: ToolCall, a: SettingsArgs| async move {
                let s: Settings = serde_json::from_value(a.settings)
                    .map_err(|e| crate::common::refuse(format!("Check the settings: {e}")))?;
                campaigns::store_settings(&c.state.records, &c.org, s, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "decide_approval",
            "Approves, rejects or asks for changes to a social post, campaign, website campaign, contest, contest winners or answer of the social inbox. Approving a campaign launches it, a website campaign goes on the website, a contest opens, winners are published, an answer is sent, a post is scheduled or published.",
            |c: ToolCall, a: DecideArgs| async move {
                crate::api_social::settle(&c.state.records, &c.org, &c.state.cfg.public_origin, &a.approval_id, &a.decision, &a.note, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "send_customer_notification",
            "Puts a notification in the notification centre of up to 100 customers, with a link and up to three buttons. People who asked for no notifications are left out.",
            |c: ToolCall, a: NotifyArgs| async move {
                engagement::notify(&c.state.records, &c.org, &a.to, &a.notification, &c.actor.email).await
            },
        )
        .confirmed(),
    ]
}
