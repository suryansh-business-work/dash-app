//! MCP tools of the home dashboard, the leads dashboard, the leads funnel, the audience (filter, lists, bulk, clean,
//! AI), broadcasts with a sending plan, and lead import / export / AI fill. Reads answer what the pages show; writes
//! need a reason; deleting leads, cleaning the audience, starting or stopping a broadcast also need `confirm: true`.

use crate::leads::activity::{self, ActivityQuery};
use crate::leads::audience::{self, BulkEdit, ListInput, Selector, TableQuery};
use crate::leads::broadcasts::{self, RecipientQuery, SafetyInput};
use crate::leads::import;
use crate::leads::insights::LeadFilter;
use crate::leads::reports;
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// Rows of one `crm_export_audience` answer.
const EXPORT_PAGE: usize = 500;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields, default, rename_all = "camelCase")]
pub struct HomeArgs {
    /// today, week, month, year, all (default) or custom.
    pub range: String,
    /// custom: the first day (YYYY-MM-DD).
    pub from: String,
    /// custom: the last day (YYYY-MM-DD).
    pub to: String,
    /// Minutes the admin's clock is ahead of UTC.
    pub utc_offset: Option<i32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskArgs {
    /// Who to find, in a sentence ("cafes in Pune that replied").
    pub ask: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListArgs {
    /// The list's id to change; leave out to create one.
    #[serde(default)]
    pub id: Option<String>,
    pub list: ListInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdArgs {
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BulkArgs {
    /// Who: ticked ids, or a filter / list / search for "all matching".
    pub selector: Selector,
    pub edit: BulkEdit,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectorArgs {
    pub selector: Selector,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeadArgs {
    /// The lead's id.
    pub lead: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusArgs {
    /// The broadcast's id.
    pub id: String,
    /// start, pause, resume or cancel.
    pub action: String,
    /// start: the user agreed these people asked to hear from the team.
    #[serde(default)]
    pub agree: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecipientsArgs {
    /// The broadcast's id.
    pub id: String,
    #[serde(default)]
    pub query: Option<RecipientQuery>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutcomeArgs {
    /// The broadcast's id.
    pub id: String,
    /// The lead's id.
    pub lead: String,
    /// replied, opted-out or clear.
    pub outcome: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PauseAllArgs {
    /// true pauses every broadcast; false lets them go on.
    pub on: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WriteArgs {
    /// What the message is for.
    pub goal: String,
    /// email, sms or whatsapp.
    #[serde(default)]
    pub channel: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportArgs {
    /// Rows as they are in the file: `{ header: cell }`.
    pub rows: Vec<Map<String, Value>>,
    /// Which import field each header fills (`{ header: field }`, fields from crm_lead_import_fields); headers left
    /// out are matched automatically.
    #[serde(default)]
    pub mapping: Map<String, Value>,
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields, default)]
pub struct ExportArgs {
    /// One lead type; empty for every lead.
    #[serde(rename = "type")]
    pub lead_type: String,
    /// The most rows to answer (1 to 500, default 100).
    pub limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParseArgs {
    /// The pasted text (a list, a page, notes), up to 20,000 characters.
    pub text: String,
}

fn by(call: &ToolCall) -> String {
    call.actor.email.clone()
}

/// File rows through a header → field mapping (missing headers matched automatically).
pub fn mapped_rows(
    rows: &[Map<String, Value>],
    mapping: &Map<String, Value>,
) -> Vec<Map<String, Value>> {
    let headers: Vec<String> = rows
        .first()
        .map(|r| r.keys().cloned().collect())
        .unwrap_or_default();
    let mut map = import::auto_map(&headers);
    for (h, f) in mapping {
        if let Some(f) = f.as_str() {
            if f.is_empty() {
                map.remove(h);
            } else {
                map.insert(h.clone(), f.to_owned());
            }
        }
    }
    rows.iter()
        .map(|r| {
            r.iter()
                .filter_map(|(h, v)| map.get(h).map(|f| (f.clone(), v.clone())))
                .collect()
        })
        .collect()
}

pub fn tools() -> Vec<McpTool> {
    let mut list = vec![
        McpTool::read(
            "crm_home_summary",
            "The CRM home dashboard for a range: leads per lead type, total, won rate (whole percent), services offered, leads per stage (with per-type counts), priorities, categories and services.",
            |call: ToolCall, a: HomeArgs| async move {
                reports::home(&call.state.records, &call.org, &a.range, &a.from, &a.to, a.utc_offset).await
            },
        ),
        McpTool::read(
            "crm_my_activity",
            "What the signed-in person did between two days (both included, at most 731 days): calls placed and to how many different people, lead stages moved, manual logs added, edited and deleted, with a row per day (up to 62 days) or per month. Only ever their own activity.",
            |call: ToolCall, a: ActivityQuery| async move {
                activity::mine(&call.state.records, &call.org, &by(&call), &a).await
            },
        ),
        McpTool::read(
            "crm_leads_dashboard",
            "The leads dashboard: totals (open, won, lost, conversion and win rate, unassigned, high priority, overdue, scored, qualified, average quality), the trend with its bucket, by type, stages, priorities, quality bands, sources, cities, follow-ups, ages, contact coverage, owners and the WhatsApp audience. A null rate means not enough data.",
            |call: ToolCall, a: LeadFilter| async move {
                reports::dashboard(&call.state.records, &call.org, &a).await
            },
        ),
        McpTool::read(
            "crm_lead_funnel",
            "The leads funnel: per stage reached, here now, conversion, drop-off, lost here, stale, days in stage and win chance; totals with expected wins and average days to win; lost stages; the bottleneck; by type. A null rate is not enough data; say when truncated is true or unstaged is above 0.",
            |call: ToolCall, a: LeadFilter| async move {
                reports::funnel(&call.state.records, &call.org, &a).await
            },
        ),
        McpTool::read(
            "crm_lead_funnel_insights",
            "The AI's reading of the funnel (advice, never fact): a summary, the bottleneck, up to 5 actions and 3 risks.",
            |call: ToolCall, a: LeadFilter| async move {
                reports::funnel_insights(&call.state.records, &call.org, &a, &by(&call)).await
            },
        ),
        McpTool::read(
            "crm_audience_stats",
            "The audience stats bar: total leads, replied, converted (won), asked to stop, and how many a broadcast can reach.",
            |call: ToolCall, _a: NoArgs| async move { audience::stats(&call.state.records, &call.org).await },
        ),
        McpTool::read(
            "crm_audience_fields",
            "The fields the audience filter can use, with their kind, operators and the values found on the leads.",
            |call: ToolCall, _a: NoArgs| async move { audience::facets(&call.state.records, &call.org).await },
        ),
        McpTool::read(
            "crm_count_audience",
            "How many leads a selection (ids, or filter rules in ALL/ANY groups, a list, a search) matches, and how many a broadcast can reach.",
            |call: ToolCall, a: SelectorArgs| async move {
                audience::count(&call.state.records, &call.org, &a.selector).await
            },
        ),
        McpTool::read(
            "crm_list_audience",
            "A page of the audience table for a selection: name, phone, stage, city, area, tags and AI tags, left out, replied.",
            |call: ToolCall, a: TableQuery| async move {
                audience::table(&call.state.records, &call.org, &a).await
            },
        ),
        McpTool::read(
            "crm_export_audience",
            "Every lead of a selection as export rows (name, phone, WhatsApp, email, city, area, type, stage, tags, left out), in the table's order: the Export button of Audience. At most 500 rows an answer, starting at page (pageSize is ignored); total says how many match.",
            |call: ToolCall, a: TableQuery| async move {
                let rows = audience::export(&call.state.records, &call.org, &a).await?;
                let total = rows.len();
                let skip = (a.page.unwrap_or(1).max(1) - 1) * EXPORT_PAGE;
                let rows: Vec<_> = rows.into_iter().skip(skip).take(EXPORT_PAGE).collect();
                Ok(json!({ "headers": audience::EXPORT_HEADERS, "rows": rows, "total": total }))
            },
        ),
        McpTool::read(
            "crm_list_lists",
            "Every saved list (by hand, a saved filter or kept from an AI suggestion) with how many leads it holds and can reach.",
            |call: ToolCall, _a: NoArgs| async move { audience::lists(&call.state.records, &call.org).await },
        ),
        McpTool::write(
            "crm_save_list",
            "Creates or changes a list: a name (unique), a description, kind manual, filter or ai, and the rules of a filter list.",
            |call: ToolCall, a: ListArgs| async move {
                audience::save_list(&call.state.records, &call.org, a.id.as_deref(), &a.list, &by(&call)).await
            },
        ),
        McpTool::write(
            "crm_delete_list",
            "Deletes a saved list (the leads stay). Ask the user first.",
            |call: ToolCall, a: IdArgs| async move {
                audience::delete_list(&call.state.records, &call.org, &a.id).await?;
                Ok(json!({ "deleted": a.id }))
            },
        )
        .confirmed(),
        McpTool::write(
            "crm_bulk_update_leads",
            "Changes many leads at once: add or remove tags, add to or remove from manual lists, leave out of campaigns or include again. Up to 10,000 leads.",
            |call: ToolCall, a: BulkArgs| async move {
                audience::bulk_edit(&call.state.records, &call.org, &a.selector, &a.edit, &by(&call)).await
            },
        ),
        McpTool::write(
            "crm_bulk_delete_leads",
            "Deletes every lead a selection picks (they can be restored from the records bin). Show the user the count first and ask.",
            |call: ToolCall, a: SelectorArgs| async move {
                audience::bulk_delete(&call.state.records, &call.org, &a.selector, &by(&call)).await
            },
        )
        .confirmed(),
        McpTool::write(
            "crm_clean_audience",
            "Clean data: deletes leads with no valid phone number or email and keeps one lead per number (the earliest). Ask the user first.",
            |call: ToolCall, _a: NoArgs| async move {
                audience::clean(&call.state.records, &call.org, &by(&call)).await
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_ai_filter",
            "Turns a sentence into audience filter rules (nothing is saved) and counts the matches.",
            |call: ToolCall, a: AskArgs| async move {
                audience::ai_filter(&call.state.records, &call.org, &a.ask, &by(&call)).await
            },
        ),
        McpTool::read(
            "crm_ai_suggest_lists",
            "Suggests up to five useful lists from the audience's fields (nothing is saved until crm_save_list).",
            |call: ToolCall, _a: NoArgs| async move {
                audience::ai_lists(&call.state.records, &call.org, &by(&call)).await
            },
        ),
        McpTool::write(
            "crm_audience_insight",
            "The AI's insight on one lead (summary, intent, next step, a suggested reply); it is saved on the lead's Insight tab.",
            |call: ToolCall, a: LeadArgs| async move {
                audience::insight(&call.state.records, &call.org, &a.lead, &by(&call)).await
            },
        ),
        McpTool::write(
            "crm_start_ai_tagging",
            "Starts the AI tagging job over a selection (up to 1000 leads); follow it in Jobs.",
            |call: ToolCall, a: SelectorArgs| async move {
                audience::start_tagging(&call.state.records, &call.org, &a.selector, &by(&call)).await
            },
        ),
        McpTool::read(
            "crm_get_broadcast",
            "One broadcast with its status, the allowed actions and counters (sent, pending, paused, failed, skipped, replied, opted out, days left).",
            |call: ToolCall, a: IdArgs| async move {
                broadcasts::detail(&call.state.records, &call.org, &a.id).await
            },
        ),
        McpTool::read(
            "crm_preview_broadcast",
            "The check before a broadcast starts: who it reaches, who is left out and why, three rendered samples, days needed at the daily cap and warnings (HAS_LINK, NO_NAME, MOSTLY_STRANGERS).",
            |call: ToolCall, a: IdArgs| async move {
                broadcasts::preview(&call.state.records, &call.org, &a.id).await
            },
        ),
        McpTool::write(
            "crm_set_broadcast_status",
            "Starts (needs agree: true, after the user confirms these people agreed to hear from the team), pauses, resumes or cancels a broadcast. Show the user the preview first and ask.",
            |call: ToolCall, a: StatusArgs| async move {
                broadcasts::set_status(&call.state.records, &call.org, &a.id, &a.action, a.agree, &by(&call)).await
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_broadcast_recipients",
            "The recipients of a broadcast with each one's address, sending status, error and reply or opt-out.",
            |call: ToolCall, a: RecipientsArgs| async move {
                broadcasts::recipients(&call.state.records, &call.org, &a.id, &a.query.unwrap_or_default()).await
            },
        ),
        McpTool::write(
            "crm_set_recipient_outcome",
            "Records that a recipient replied or asked to stop (an opt-out leaves the lead out of every campaign), or clears it.",
            |call: ToolCall, a: OutcomeArgs| async move {
                broadcasts::set_outcome(&call.state.records, &call.org, &a.id, &a.lead, &a.outcome, &by(&call)).await
            },
        ),
        McpTool::read(
            "crm_get_safety",
            "The broadcast safety settings (daily and hourly caps, quiet hours, the random gap, Pause all, auto-pause) and where sending stands now.",
            |call: ToolCall, _a: NoArgs| async move { broadcasts::safety(&call.state.records, &call.org).await },
        ),
        McpTool::write(
            "crm_save_safety",
            "Saves the broadcast safety settings; pass the version read with crm_get_safety.",
            |call: ToolCall, a: SafetyInput| async move {
                broadcasts::save_safety(&call.state.records, &call.org, &a, &by(&call)).await
            },
        ),
        McpTool::write(
            "crm_pause_all_broadcasts",
            "Pause all: nothing in any broadcast is sent until it is turned off.",
            |call: ToolCall, a: PauseAllArgs| async move {
                broadcasts::pause_all(&call.state.records, &call.org, a.on).await
            },
        ),
        McpTool::read(
            "crm_write_broadcast_message",
            "The AI writes a broadcast message for a goal (nothing is saved).",
            |call: ToolCall, a: WriteArgs| async move {
                broadcasts::write_message(&call.state.records, &call.org, &a.goal, &a.channel, &by(&call)).await
            },
        ),
        McpTool::read(
            "crm_lead_import_fields",
            "The fields a lead import fills, which are required, and the other header names each is matched by.",
            |_call: ToolCall, _a: NoArgs| async move { Ok(import::fields()) },
        ),
    ];
    list.extend(import_tools());
    list
}

fn import_tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "crm_import_leads",
            "Imports rows of a file as leads (up to 2000): each row is checked like the lead form and duplicates are refused per row. Answers inserted, failed and an error per row.",
            |call: ToolCall, a: ImportArgs| async move {
                let rows = mapped_rows(&a.rows, &a.mapping);
                import::import(
                    &call.state.records,
                    &call.org,
                    &rows,
                    2,
                    import::Mode::Create,
                    &by(&call),
                )
                .await
            },
        ),
        McpTool::read(
            "crm_export_leads",
            "The leads as export rows (the import fields as columns), newest first.",
            |call: ToolCall, a: ExportArgs| async move {
                let rows =
                    import::export_rows(&call.state.records, &call.org, &a.lead_type).await?;
                let total = rows.len();
                let limit = a.limit.unwrap_or(100).clamp(1, 500);
                Ok(
                    json!({ "headers": import::headers(), "rows": rows.into_iter().take(limit).collect::<Vec<_>>(), "total": total }),
                )
            },
        ),
        McpTool::read(
            "crm_parse_leads_from_text",
            "The AI reads pasted text into lead rows (up to 50) shaped like crm_import_leads rows; nothing is saved.",
            |call: ToolCall, a: ParseArgs| async move {
                import::parse(&call.state.records, &call.org, &a.text, &by(&call)).await
            },
        ),
    ]
}
