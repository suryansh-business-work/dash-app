//! MCP tools of the open survey links: share and stop one, read what came in, the dashboard and the insights.

use crate::leads::open_surveys::{self, ResponseFilter, ShareInput};
use crate::leads::survey_numbers::{self, Period};
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Survey {
    /// The survey's id.
    survey: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Share {
    /// The survey's id.
    survey: String,
    /// `anonymous` or `verified` (an email address proven with a code; that person gets a copy).
    mode: String,
    /// What people read after sending.
    #[serde(default)]
    thanks: String,
    /// The last day people can answer (YYYY-MM-DD); empty for no end.
    #[serde(default)]
    closes_on: String,
    /// The link closes after this many answers.
    #[serde(default)]
    max_answers: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Responses {
    /// The survey's id.
    survey: String,
    /// done, waiting (for the email code) or started (not finished); leave out for all.
    #[serde(default)]
    state: String,
    /// Part of an email address.
    #[serde(default)]
    email: String,
    /// From 1, 25 a page.
    #[serde(default)]
    page: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Insights {
    /// The survey's id.
    survey: String,
    /// today, week, month, year, all (default) or custom with from and to.
    #[serde(default)]
    range: String,
    /// The first day (YYYY-MM-DD).
    #[serde(default)]
    from: String,
    /// The last day.
    #[serde(default)]
    to: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Response {
    /// The response's id.
    id: String,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "crm_share_survey",
            "Opens a survey for everybody with its link (the address is in the answer), or changes how a live link asks: anonymous, or with an email address proven by a code. Ask the user first.",
            |call: ToolCall, a: Share| async move {
                let input = ShareInput { mode: a.mode, thanks: a.thanks, closes_on: a.closes_on, max_answers: a.max_answers };
                open_surveys::share(&call.state.records, &call.org, &a.survey, &input, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "crm_delete_survey",
            "Deletes a survey for good, with its open link. Ask the user first.",
            |call: ToolCall, a: Survey| async move { crate::leads::surveys::delete_survey(&call.state.records, &call.org, &a.survey).await },
        )
        .confirmed(),
        McpTool::write(
            "crm_stop_survey",
            "Ends a survey's open link for everybody. What came in stays; sharing it again makes a new address. Ask the user first.",
            |call: ToolCall, a: Survey| async move { open_surveys::close(&call.state.records, &call.org, &a.survey).await },
        )
        .confirmed(),
        McpTool::read(
            "crm_list_survey_responses",
            "What came in through a survey's open link, newest first: answers, state, source, device, the proven email address and the matched lead.",
            |call: ToolCall, a: Responses| async move {
                let f = ResponseFilter { state: a.state, email: a.email, page: a.page };
                open_surveys::responses(&call.state.records, &call.org, &a.survey, &f).await
            },
        ),
        McpTool::write(
            "crm_delete_survey_response",
            "Erases one response of an open survey link for good, on its lead too. Ask the user first.",
            |call: ToolCall, a: Response| async move { open_surveys::delete_response(&call.state.records, &call.org, &a.id).await },
        )
        .confirmed(),
        McpTool::read(
            "crm_survey_dashboard",
            "Every survey's open link in numbers for a period: views, starts, answers, rates, average time, sources, devices and the trend.",
            |call: ToolCall, p: Period| async move { survey_numbers::dashboard(&call.state.records, &call.org, &p).await },
        ),
        McpTool::read(
            "crm_survey_insights",
            "One survey in numbers for a period: the funnel, where people stop, and per question the options picked, the average rating, the NPS and some answers in words.",
            |call: ToolCall, a: Insights| async move {
                let p = Period { range: a.range, from: a.from, to: a.to, utc_offset: None };
                survey_numbers::one(&call.state.records, &call.org, &a.survey, &p).await
            },
        ),
    ]
}
