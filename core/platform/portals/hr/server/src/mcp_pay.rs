//! MCP tools for the payroll rules (see `mcp.rs`). The rules are the organization's settings, not someone's pay; what
//! was decided for one person is written from here and read on their page.

use super::{NoArgs, run_answer};
use crate::pay_rules::{
    ChoiceInput, PARTS, RuleInput, TryInput, change, choose, read_all, remove_rule, try_out,
};
use crate::routes::payroll::{UnitsInput, set_units};
use crate::rules::tax::TaxChoice;
use crate::store::employee;
use portal_engine::error::ApiError;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Map, Value, json};

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct RuleArgs {
    /// pay-types, deductions, tax-tables, tax or marks.
    part: String,
    /// The entry to change (from get_payroll_rules); omit it to add one. Not used for tax and marks.
    #[serde(default)]
    entry_id: Option<String>,
    /// All of the entry, with the same keys as get_payroll_rules shows: what is left out is empty afterwards.
    value: Map<String, Value>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct DropRuleArgs {
    /// pay-types, deductions or tax-tables.
    part: String,
    entry_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct TryArgs {
    /// YYYY-MM.
    month: String,
    /// Everything earned in the month.
    gross: f64,
    /// How much of it is the basic; all of it when omitted.
    #[serde(default)]
    basic: Option<f64>,
    /// A country and an employment type, as get_payroll_rules lists them.
    #[serde(default)]
    country: String,
    #[serde(default)]
    employment_type: String,
    /// The name of a tax table; the organization's own choice when omitted.
    #[serde(default)]
    tax_table: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PersonArgs {
    employee_id: String,
    /// true: no income tax is withheld.
    #[serde(default)]
    tax_exempt: bool,
    /// A percentage of their own instead of the organization's rule.
    #[serde(default)]
    tax_percent: Option<f64>,
    /// The name of the tax table they chose.
    #[serde(default)]
    tax_table: String,
    /// Ids of the deductions that are switched off for them.
    #[serde(default)]
    skip_deductions: Vec<String>,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct UnitsArgs {
    /// The salary line's id (from get_payroll_run).
    line_id: String,
    /// Hours or days worked in the month; omit it to go back to what attendance says.
    #[serde(default)]
    units: Option<f64>,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_payroll_rules",
            "The payroll rules of the organization: pay types, deductions by rule with both shares and their ceilings, how income tax is withheld, the tax tables by year, and who changed what.",
            |call: ToolCall, _a: NoArgs| async move {
                read_all(&call.state.records, &call.org).await
            },
        ),
        McpTool::read(
            "try_payroll_rules",
            "What the rules take from a made-up month's pay: each deduction, the income tax, the net pay and the employer's share.",
            |call: ToolCall, a: TryArgs| async move {
                let input = TryInput {
                    month: a.month,
                    gross: a.gross,
                    basic: a.basic,
                    country: a.country,
                    employment_type: a.employment_type,
                    tax: TaxChoice {
                        regime: a.tax_table,
                        ..TaxChoice::default()
                    },
                };
                try_out(&call.state.records, &call.org, &input).await
            },
        ),
        McpTool::write(
            "save_payroll_rule",
            "Adds or changes a payroll rule. Drafts of payroll ask to be worked out again afterwards; released pay stays as it was. Send marks as {\"marks\": [{\"mark\", \"part\"}]}.",
            |call: ToolCall, mut a: RuleArgs| async move {
                if !PARTS.contains(&a.part.as_str()) {
                    return Err(ApiError::bad_request(format!("The parts are {}.", PARTS.join(", "))));
                }
                let value = match a.value.remove("marks") {
                    Some(marks) if a.part == "marks" => marks,
                    _ => Value::Object(a.value),
                };
                let input = RuleInput {
                    version: None,
                    value,
                };
                let at = (a.part.as_str(), a.entry_id.as_deref());
                change(&call.state.records, &call.org, &call.actor, at, &input).await
            },
        )
        .confirmed(),
        McpTool::write(
            "delete_payroll_rule",
            "Removes a pay type nobody has, a deduction or a tax table.",
            |call: ToolCall, a: DropRuleArgs| async move {
                let at = (a.part.as_str(), a.entry_id.as_str());
                remove_rule(&call.state.records, &call.org, &call.actor, at).await
            },
        )
        .confirmed(),
        McpTool::write(
            "set_person_payroll_rules",
            "Sets what applies to one person alone: no income tax, a tax percentage or table of their own, and deductions switched off. Everything is replaced by what is sent.",
            |call: ToolCall, a: PersonArgs| async move {
                let st = &call.state.records;
                let emp = employee(st, &call.org, &a.employee_id).await?;
                let email = crate::store::s(&emp.values, "email");
                let what = "change your own tax";
                crate::routes::not_own(&call.state, &call.org, &call.actor, email, what).await?;
                let input = ChoiceInput {
                    version: None,
                    tax: TaxChoice {
                        tax_exempt: a.tax_exempt,
                        tax_percent: a.tax_percent,
                        regime: a.tax_table,
                    },
                    skip: a.skip_deductions,
                    note: a.note,
                };
                choose(st, &call.org, &call.actor, &emp, &input).await?;
                Ok(json!({ "saved": true, "employee": a.employee_id }))
            },
        ),
        McpTool::write(
            "set_worked_time",
            "Enters the hours or days worked on a draft salary line of someone paid by the hour or the day.",
            |call: ToolCall, a: UnitsArgs| async move {
                let body = UnitsInput { units: a.units };
                let out = set_units(&call.state, &call.org, &call.actor, &a.line_id, &body).await?;
                Ok(run_answer(&out))
            },
        ),
    ]
}
