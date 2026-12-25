//! The lead MCP tools: everything the Leads section, the lead form, the lead stages and the dynamic fields pages do,
//! for an agent. Reads answer what the pages show; writes need a reason; a hard-to-undo write (moving a lead to a
//! later stage, replacing the pipeline, deleting a lead or a dynamic field) also needs `confirm: true`.

use crate::leads::model::Contact;
use crate::leads::service;
use crate::leads::table::{Filter, Query};
use crate::leads::{RESCORE_JOB, settings};
use crate::rules::CustomField;
use crate::stages;
use crate::store;
use portal_engine::error::ApiError;
use portal_engine::jobs::NewJob;
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeadId {
    /// The lead's id.
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SearchArgs {
    /// Words to find in the name, company, category, city, area, contacts, handle, tags or platform.
    #[serde(default)]
    pub q: String,
    /// Page, from 1.
    #[serde(default)]
    pub page: Option<usize>,
    /// 10, 25, 50 or 100 (default 25).
    #[serde(default)]
    pub page_size: Option<usize>,
    /// A column: name, createdAt, updatedAt, nextFollowUp, score, pipelineStage, priority, assigneeName, distanceKm, …
    #[serde(default)]
    pub sort: Option<String>,
    /// asc or desc.
    #[serde(default)]
    pub dir: Option<String>,
    /// Column filters: `{ field, op, value?, values? }`, op one of contains, eq, ne, in, gte, lte, between, is_true,
    /// is_false.
    #[serde(default)]
    pub filters: Vec<Filter>,
    /// Nearby: latitude of the centre.
    #[serde(default)]
    pub lat: Option<f64>,
    /// Nearby: longitude of the centre.
    #[serde(default)]
    pub lng: Option<f64>,
    /// Nearby: radius in km, 0.5 to 50 (default 5).
    #[serde(default)]
    pub radius_km: Option<f64>,
    /// Nearby around a city of the location list (crm_list_locations) instead of lat and lng.
    #[serde(default)]
    pub city: Option<String>,
    /// Nearby around an area of that city.
    #[serde(default)]
    pub area: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LocationsArgs {
    /// The whole list: `[{ name, lat, lng, areas: [{ name, lat, lng }] }]` (it replaces the current one).
    pub cities: Vec<super::places::Location>,
    /// The revision read with crm_list_locations; a stale one is refused.
    pub revision: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeadFormArgs {
    /// The groups to change, by id (crm_get_lead_form): `{ "creator": { "every": false, "leadTypes": ["creator"] } }`.
    /// Groups left out stay as they are.
    pub groups: super::form::Groups,
    /// The revision read with crm_get_lead_form; a stale one is refused.
    pub revision: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TitlesArgs {
    /// The lead type (crm_get_lead options.leadTypes), or "" for any.
    #[serde(default)]
    pub lead_type: String,
    /// The lead's category.
    pub category: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateArgs {
    /// The lead's values: name, company, leadType, category, contacts `[{ name, role, phone, whatsapp, email }]`,
    /// website, socialProfile, city, area, mapLink, platform, profile, tags, customValues, pipelineStage, priority,
    /// leadSource, assignee, nextFollowUp, value, doNotContact, notes.
    pub values: Map<String, Value>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateArgs {
    /// The lead's id.
    pub id: String,
    /// Only the values to change (profile and customValues are merged key by key).
    pub values: Map<String, Value>,
    /// The version read last; a stale one is refused.
    #[serde(default)]
    pub version: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteArgs {
    /// The lead's id.
    pub id: String,
    /// The version read last.
    #[serde(default)]
    pub version: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StatusArgs {
    /// The lead's id.
    pub id: String,
    /// The stage key to move to; read crm_lead_status first: only stages with allowed true can be picked.
    pub stage: String,
    /// The version read last.
    #[serde(default)]
    pub version: Option<i64>,
    /// Why it was lost, for a lost stage.
    #[serde(default)]
    pub lost_reason: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssignArgs {
    /// The lead's id.
    pub id: String,
    /// A CRM team member's email (crm_list_staff), or "" to unassign.
    pub assignee: String,
    /// The version read last.
    #[serde(default)]
    pub version: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StaffArgs {
    /// Part of a name or email.
    #[serde(default)]
    pub q: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DuplicateArgs {
    /// The contacts to look for.
    #[serde(default)]
    pub contacts: Vec<Contact>,
    /// The website to look for.
    #[serde(default)]
    pub website: String,
    /// A lead to leave out (the one being edited).
    #[serde(default)]
    pub exclude: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailsArgs {
    /// Up to 200 addresses.
    pub emails: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobArgs {
    /// The job's id.
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StagesArgs {
    /// A lead type, for its own pipeline (or the shared one it uses); leave empty for the shared pipeline.
    #[serde(default, rename = "leadType")]
    pub lead_type: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShareStagesArgs {
    /// The lead type that goes back to the shared pipeline.
    #[serde(rename = "leadType")]
    pub lead_type: String,
    /// The revision read with its stages.
    pub revision: i64,
    /// A stage the shared pipeline does not have → the stage key its leads move to.
    #[serde(default)]
    pub reassign: BTreeMap<String, String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveStagesArgs {
    /// The lead type to give (or change) its own pipeline; leave empty for the shared pipeline.
    #[serde(default, rename = "leadType")]
    pub lead_type: String,
    /// The whole new list (crm_list_stages shows the current one): name, description, exitCriteria, phase, outcome,
    /// probability, targetDays, tone, and the key of a kept stage.
    pub stages: Value,
    /// The revision read with the stages.
    pub revision: i64,
    /// Removed stage key → the stage key its leads move to.
    #[serde(default)]
    pub reassign: BTreeMap<String, String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SuggestArgs {
    /// The lead type the stages are for; leave empty for the shared pipeline.
    #[serde(default, rename = "leadType")]
    pub lead_type: String,
    /// What the team wants from the pipeline, at most 600 characters.
    #[serde(default)]
    pub goal: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FieldArgs {
    /// The field; leave key empty to add one. kind: text, longtext, number, date, boolean, select, multiselect, url,
    /// email, phone.
    pub field: Value,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FieldKey {
    /// The field's key.
    pub key: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReorderArgs {
    /// Every field key, in the new order.
    pub keys: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CustomValuesArgs {
    /// The lead's id.
    pub id: String,
    /// Field key → value (null clears it).
    pub values: Map<String, Value>,
    /// The version read last.
    #[serde(default)]
    pub version: Option<i64>,
}

fn by(call: &ToolCall) -> String {
    call.actor.email.clone()
}

pub fn tools() -> Vec<McpTool> {
    let mut list = vec![
        McpTool::read(
            "crm_search_leads",
            "Lists leads like the Leads section: search, column filters, sort, pages, and Nearby (lat, lng, radiusKm). Each row has its values, quality summary, duplicate flag and assignee name.",
            |call: ToolCall, a: SearchArgs| async move {
                let q = Query {
                    q: a.q,
                    page: a.page.unwrap_or(1),
                    page_size: a.page_size.unwrap_or(25),
                    sort: a.sort,
                    dir: a.dir,
                    filters: a.filters,
                };
                let near = super::routes::near_centre(&call.state.records, &call.org, a.lat, a.lng, a.city.as_deref(), a.area.as_deref(), a.radius_km).await?;
                service::table(&call.state.records, &call.org, &q, near).await
            },
        ),
        McpTool::read(
            "crm_get_lead",
            "Reads one lead in full: the lead form's choices (its stages with allowed ones, dynamic fields, options and cities) and, under detail, what the lead page shows (contacts, social, services, assignee name, quality summary, stage history, tab counts).",
            |call: ToolCall, a: LeadId| async move {
                let mut meta = service::form_meta(&call.state.records, &call.org, Some(&a.id)).await?;
                let detail = super::detail::view(&call.state.records, &call.org, &a.id).await?;
                if let Some(m) = meta.as_object_mut() {
                    m.insert("detail".into(), detail);
                }
                Ok(meta)
            },
        ),
        McpTool::write(
            "crm_create_lead",
            "Adds a lead through the lead form's rules (name, at least one contact, valid numbers and links, duplicates refused). Answers the saved lead.",
            |call: ToolCall, a: CreateArgs| async move {
                let saved = service::create(&call.state.records, &call.org, &a.values, &by(&call)).await?;
                Ok(json!({ "lead": saved.json() }))
            },
        ),
        McpTool::write(
            "crm_update_lead",
            "Changes a lead's values through the lead form's rules. The status only moves forward; use crm_move_lead_stage to change it.",
            |call: ToolCall, a: UpdateArgs| async move {
                if a.values.contains_key("pipelineStage") {
                    return Err(ApiError::bad_request("Change the status with crm_move_lead_stage."));
                }
                let saved = service::update(&call.state.records, &call.org, &a.id, &a.values, a.version, &by(&call)).await?;
                Ok(json!({ "lead": saved.json() }))
            },
        ),
        McpTool::write(
            "crm_delete_lead",
            "Deletes a lead (it can be restored from the records bin). Ask the user first.",
            |call: ToolCall, a: DeleteArgs| async move {
                service::delete(&call.state.records, &call.org, &a.id, a.version, &by(&call)).await?;
                Ok(json!({ "deleted": a.id }))
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_lead_status",
            "A lead's current stage and every stage with allowed (a lead only moves forward).",
            |call: ToolCall, a: LeadId| async move {
                service::status(&call.state.records, &call.org, &a.id).await
            },
        ),
        McpTool::write(
            "crm_move_lead_stage",
            "Moves a lead to a later stage. It cannot be moved back: show the user the current and the new stage and ask first.",
            |call: ToolCall, a: StatusArgs| async move {
                let (saved, status) = service::set_status(
                    &call.state.records,
                    &call.org,
                    &a.id,
                    &a.stage,
                    a.version,
                    a.lost_reason.as_deref(),
                    &by(&call),
                )
                .await?;
                Ok(json!({ "lead": saved.json(), "status": status }))
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_list_staff",
            "The CRM team members a lead can be assigned to (name, email, role).",
            |call: ToolCall, a: StaffArgs| async move {
                let items = call.state.records.staff().search(&call.org, a.q.as_deref(), &[], 50).await?;
                Ok(json!({ "items": items }))
            },
        ),
        McpTool::write(
            "crm_assign_lead",
            "Assigns a lead to a CRM team member (crm_list_staff), or unassigns it with an empty assignee.",
            |call: ToolCall, a: AssignArgs| async move {
                let mut values = Map::new();
                values.insert("assignee".into(), json!(a.assignee));
                let saved = service::update(&call.state.records, &call.org, &a.id, &values, a.version, &by(&call)).await?;
                Ok(json!({ "lead": saved.json() }))
            },
        ),
        McpTool::read(
            "crm_check_duplicates",
            "Finds leads that already have one of these phone numbers, WhatsApp numbers, emails or the website.",
            |call: ToolCall, a: DuplicateArgs| async move {
                let items = service::duplicates_check(&call.state.records, &call.org, &a.contacts, &a.website, a.exclude.as_deref()).await?;
                Ok(json!({ "items": items }))
            },
        ),
        McpTool::read(
            "crm_email_statuses",
            "The latest verification status of each email address (verified, risky, invalid, unknown or not-checked).",
            |call: ToolCall, a: EmailsArgs| async move {
                let statuses = service::email_statuses(&call.state.records, &call.org, &a.emails).await?;
                Ok(json!({ "statuses": statuses }))
            },
        ),
        McpTool::write(
            "crm_recalculate_scores",
            "Starts a job that recalculates every lead's quality score; follow it with crm_job_status.",
            |call: ToolCall, _a: NoArgs| async move {
                call.state
                    .records
                    .jobs()
                    .start(&call.org, NewJob::new(RESCORE_JOB, "Recalculate lead quality scores", &by(&call)).url("/leads"))
                    .await
            },
        ),
        McpTool::read(
            "crm_job_status",
            "How far a job is (status, total, succeeded, failed, failures).",
            |call: ToolCall, a: JobArgs| async move {
                call.state
                    .records
                    .jobs()
                    .get(&call.org, &a.id)
                    .await?
                    .ok_or_else(|| ApiError::not_found("No such job."))
            },
        ),
        McpTool::read(
            "crm_list_stages",
            "The stages of the shared pipeline, or of one lead type, in order with how many leads sit in each, the revision to save with, and which lead types have their own pipeline.",
            |call: ToolCall, a: StagesArgs| async move {
                settings::list_stages(&call.state.records, &call.org, &a.lead_type).await
            },
        ),
        McpTool::write(
            "crm_save_stages",
            "Replaces the whole shared pipeline, or one lead type's own (a first save gives the type its own). Show the user the old and new list and where the leads of removed stages go (reassign), and ask first.",
            |call: ToolCall, a: SaveStagesArgs| async move {
                let sent = stages::from_value(&a.stages)
                    .ok_or_else(|| ApiError::bad_request("Send the stages as a list."))?;
                let save = settings::StageSave { lead_type: &a.lead_type, revision: a.revision, reassign: &a.reassign };
                settings::save_stages(&call.state.records, &call.org, &sent, &save, &by(&call)).await
            },
        )
        .confirmed(),
        McpTool::write(
            "crm_share_stages",
            "Removes a lead type's own pipeline, so it uses the shared one again. Show the user both lists and where the leads of the other stages go (reassign), and ask first.",
            |call: ToolCall, a: ShareStagesArgs| async move {
                let save = settings::StageSave { lead_type: &a.lead_type, revision: a.revision, reassign: &a.reassign };
                settings::share_stages(&call.state.records, &call.org, &save, &by(&call)).await
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_suggest_stages",
            "Asks the AI for a pipeline from the team's goal. Nothing is saved; save it with crm_save_stages after the user approves.",
            |call: ToolCall, a: SuggestArgs| async move {
                settings::suggest_stages(&call.state.records, &call.org, &a.lead_type, &a.goal, &by(&call)).await
            },
        ),
        McpTool::read(
            "crm_list_custom_fields",
            "The dynamic lead fields in order (key, label, kind, options, the option list they come from, required, lead types, active) and the revision.",
            |call: ToolCall, _a: NoArgs| async move {
                let (fields, revision) = settings::fields(&call.state.records, &call.org).await?;
                Ok(json!({ "fields": fields, "revision": revision }))
            },
        ),
        McpTool::read(
            "crm_get_lead_form",
            "Which of the lead form's built-in details (platform and handle, reach and collaboration, community, services offered) show for which lead types, and the revision.",
            |call: ToolCall, _a: NoArgs| async move {
                super::form::read(&call.state.records, &call.org).await
            },
        ),
        McpTool::read(
            "crm_lead_choices",
            "What leads pick from lists (source, lost reason, platform, category, community and collaboration entries, dynamic select fields): the options offered now and how many leads hold each value, the ones no longer offered too.",
            |call: ToolCall, _: NoArgs| async move {
                super::choices::view(&call.state.records, &call.org).await
            },
        ),
        McpTool::write(
            "crm_replace_lead_choice",
            "Changes one value for another on every lead that has it, e.g. every \"Walk-in\" source to \"Event\", in the background; answers the job. Do it before taking an option away that leads still have. Show the user how many leads change and ask first.",
            |call: ToolCall, a: super::choices::Move| async move {
                super::choices::start_replace(&call.state.records, &call.org, a, &by(&call)).await
            },
        )
        .confirmed(),
        McpTool::write(
            "crm_save_lead_form",
            "Sets for which lead types groups of the lead form's built-in details show. A lead that already has something in a group keeps showing it.",
            |call: ToolCall, a: LeadFormArgs| async move {
                super::form::save(&call.state.records, &call.org, &a.groups, a.revision, &by(&call)).await
            },
        ),
        McpTool::write(
            "crm_save_custom_field",
            "Adds a dynamic lead field (empty key) or changes one, including switching it on or off (active).",
            |call: ToolCall, a: FieldArgs| async move {
                let field: CustomField = serde_json::from_value(a.field)
                    .map_err(|e| ApiError::bad_request(format!("The field is not valid: {e}")))?;
                let saved = settings::save_field(&call.state.records, &call.org, field, &by(&call)).await?;
                Ok(json!({ "field": saved }))
            },
        ),
        McpTool::write(
            "crm_delete_custom_field",
            "Deletes a dynamic lead field; values already saved on leads stay but are no longer shown. Ask first.",
            |call: ToolCall, a: FieldKey| async move {
                settings::delete_field(&call.state.records, &call.org, &a.key, &by(&call)).await?;
                Ok(json!({ "deleted": a.key }))
            },
        )
        .confirmed(),
        McpTool::write(
            "crm_reorder_custom_fields",
            "Puts the dynamic lead fields in a new order (every key once).",
            |call: ToolCall, a: ReorderArgs| async move {
                let fields = settings::reorder_fields(&call.state.records, &call.org, &a.keys, &by(&call)).await?;
                Ok(json!({ "fields": fields }))
            },
        ),
        McpTool::write(
            "crm_set_lead_custom_values",
            "Sets a lead's dynamic field values (checked against each field's kind, options and required).",
            |call: ToolCall, a: CustomValuesArgs| async move {
                settings::set_custom_values(&call.state.records, &call.org, &a.id, &a.values, a.version, &by(&call)).await
            },
        ),
    ];
    list.extend([
        McpTool::read(
            "crm_list_locations",
            "Lists the location list leads are placed from (cities with their centre and areas), with its revision. A lead sits on its map-link pin, else its area's centre, else its city's.",
            |call: ToolCall, _a: NoArgs| async move {
                let (cities, revision) = store::locations_of(&call.state.records, &call.org).await?;
                Ok(json!({ "cities": cities, "revision": revision }))
            },
        ),
        McpTool::write(
            "crm_save_locations",
            "Replaces the location list, then places every lead again in the background. Show the user the old and new list first.",
            |call: ToolCall, a: LocationsArgs| async move {
                let (cities, revision, job) = super::save_locations(&call.state.records, &call.org, &a.cities, a.revision, &by(&call)).await?;
                Ok(json!({ "cities": cities, "revision": revision, "job": job }))
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_get_incoming_mail",
            "Which connected inboxes make leads of senders the CRM does not know (none unless somebody chose), the inboxes emails have come from, and the revision. Emails of known people always go to their lead's communication log.",
            |call: ToolCall, _a: NoArgs| async move {
                super::inbound::view(&call.state.records, &call.org).await
            },
        ),
        McpTool::write(
            "crm_save_incoming_mail",
            "Chooses the connected inboxes whose unknown senders become leads; an empty list switches it off. Every new person who writes there is then a lead, so ask first. Owners and admins only.",
            |call: ToolCall, a: super::inbound::Choice| async move {
                if call.person.as_ref().is_some_and(|p| !p.manages()) {
                    return Err(ApiError::forbidden("Only the organization's owners and admins can change CRM settings."));
                }
                super::inbound::save(&call.state.records, &call.org, &a, &by(&call)).await
            },
        )
        .confirmed(),
        McpTool::write(
            "crm_locate_leads",
            "Starts the background job that places every lead on the map again (1000 a step); follow it in the jobs list.",
            |call: ToolCall, _a: NoArgs| async move {
                let job = call.state.records.jobs().start(&call.org, NewJob::new(super::LOCATE_JOB, "Locate leads on the map", &by(&call)).url("/leads")).await?;
                Ok(json!(job))
            },
        ),
        McpTool::read(
            "crm_lead_service_titles",
            "The Services Offered catalogue titles the lead form offers for a lead type and category.",
            |call: ToolCall, a: TitlesArgs| async move {
                Ok(json!({ "titles": super::service_titles(&call.state.records, &call.org, &a.lead_type, &a.category).await? }))
            },
        ),
    ]);
    list.extend(super::detail_mcp::tools());
    list.extend(super::tab_mcp::tools());
    list.extend(super::survey_mcp::tools());
    list.extend(super::calling_mcp::tools());
    list.extend(super::meetings_api::tools());
    list.extend(super::report_mcp::tools());
    list
}
