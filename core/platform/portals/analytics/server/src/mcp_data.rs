//! MCP tools over the tracked data itself: single events, one person, journeys, the health of tracking, the register
//! of event names, targets, saved reports and deleting a person's data. They run the same functions as the pages.

use crate::explorer::{self, EventQuery};
use crate::mcp::Span;
use crate::metrics::Viewer;
use crate::paths::{self, JourneyQuery};
use crate::{erase, health, mails, reports, routes, store, targets};
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct EventArgs {
    period: Span,
    /// One event name, like sign_up.
    name: Option<String>,
    /// screens, clicks, errors or frustration: events of that kind.
    kind: Option<String>,
    screen: Option<String>,
    /// An element's id or label.
    element: Option<String>,
    /// A person's id, or d:<device> for someone never signed in.
    person: Option<String>,
    session: Option<String>,
    page: Option<u64>,
    /// At most 100.
    page_size: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdArgs {
    /// The record's or event's id.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PersonArgs {
    /// A person's id, or d:<device> for someone never signed in.
    person: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct JourneyArgs {
    period: Span,
    /// Only the visits that saw this screen, from there on.
    start: Option<String>,
    /// How many screens of each visit to compare, 2 to 6 (default 4).
    length: Option<usize>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct HealthArgs {
    period: Span,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DescribeArgs {
    /// The event's name, like sign_up.
    name: String,
    /// What it means, at most 300 characters; empty clears it.
    description: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TargetArgs {
    /// The figure's key, as a dashboard answers it, like revenue-collected.
    figure: String,
    /// The target; a total is set for a month of 30 days. Left out, the target is taken away.
    #[serde(default)]
    value: Option<f64>,
}

fn reading() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_events",
            "Single tracked events, newest first, a page at a time, narrowed by name, kind, screen, element, person or visit.",
            |call: ToolCall, a: EventArgs| async move {
                let e = EventQuery {
                    name: a.name,
                    kind: a.kind,
                    screen: a.screen,
                    element: a.element,
                    person: a.person,
                    session: a.session,
                    source: None,
                    problem: None,
                    page: a.page,
                    page_size: a.page_size,
                };
                explorer::list_of(&call.state.records.db, &call.org, &a.period.query(), &e).await
            },
        ),
        McpTool::read(
            "get_event",
            "One tracked event with everything it carried, its properties included.",
            |call: ToolCall, a: IdArgs| async move {
                explorer::one_of(&call.state.records.db, &call.org, &a.id).await
            },
        ),
        McpTool::read(
            "get_person",
            "One person or visitor: when first and last seen, devices, places, time spent by day and month, newest visits and events.",
            |call: ToolCall, a: PersonArgs| async move {
                let q = crate::period::PeriodQuery::default();
                routes::profile_of(&call.state.records.db, &call.org, &a.person, &q).await
            },
        ),
        McpTool::read(
            "get_predictions",
            "Estimates from how often people came lately: who may not come back and who may reach a goal in the next two weeks, with the reasons and how often the same estimate was right two weeks ago. Say that they are estimates.",
            |call: ToolCall, _: NoArgs| async move {
                crate::predictions::report(&call.state.records.db, &call.org, store::now()).await
            },
        ),
        McpTool::read(
            "get_journeys",
            "The ways people take through the screens in a period, the most common first, from the start of a visit or from one screen on.",
            |call: ToolCall, a: JourneyArgs| async move {
                let j = JourneyQuery {
                    start: a.start,
                    length: a.length,
                };
                paths::report(&call.state.records.db, &call.org, &a.period.query(), &j).await
            },
        ),
        McpTool::read(
            "list_funnel_steps",
            "What a funnel can be made of: the events, screens and elements of the last 30 days, and ready-made funnels.",
            |call: ToolCall, _: NoArgs| async move {
                routes::funnel_steps_of(&call.state.records.db, &call.org).await
            },
        ),
        McpTool::read(
            "get_tracking_health",
            "Whether tracking works: per source what was taken, left out and refused and why, app versions, and which sources went quiet.",
            |call: ToolCall, a: HealthArgs| async move {
                health::report(&call.state.records, &call.org, &a.period.query()).await
            },
        ),
        McpTool::read(
            "list_event_names",
            "The register of event names: what each means, when it was first and last seen, and how often in the last 30 days.",
            |call: ToolCall, _: NoArgs| async move {
                health::names_of(&call.state.records.db, &call.org).await
            },
        ),
        McpTool::read(
            "get_saved_report",
            "A saved report as it reads now: each of its dashboards against the period before.",
            |call: ToolCall, a: IdArgs| async move {
                let r = &call.state.records;
                let report = reports::find(r, &call.org, &a.id).await?;
                let v = Viewer::of_call(&call);
                reports::make(&r.db, &call.org, &v, &report).await
            },
        ),
        McpTool::read(
            "get_report_mail_status",
            "When each mail subscriber and saved report last went out, how that ended, and when it goes out next.",
            |call: ToolCall, _: NoArgs| async move {
                mails::states(&call.state.records, &call.org, store::now()).await
            },
        ),
        McpTool::read(
            "count_person_data",
            "How many events, visits and devices are kept about one person: what deleting their data would remove.",
            |call: ToolCall, a: PersonArgs| async move {
                erase::count_of(&call.state.records.db, &call.org, &a.person).await
            },
        ),
    ]
}

async fn send_report(call: &ToolCall, id: &str) -> ApiResult<Value> {
    let r = &call.state.records;
    let report = reports::find(r, &call.org, id).await?;
    let link = routes::portal_link(&call.state, &call.org);
    let sent = reports::deliver(r, &call.org, &report, store::now(), &link).await?;
    Ok(json!({ "sent": sent }))
}

fn writing() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "describe_event_name",
            "Says what an event name means in the register.",
            |call: ToolCall, a: DescribeArgs| async move {
                let by = &call.actor.email;
                let (name, words) = (&a.name, &a.description);
                health::describe_name(&call.state.records, &call.org, by, name, words).await
            },
        ),
        McpTool::write(
            "set_figure_target",
            "Sets or takes away the target shown on a dashboard figure.",
            |call: ToolCall, a: TargetArgs| async move {
                // Test runs are the platform team's, as on the page.
                if crate::boards::area_of(&a.figure) == "testing" {
                    return Err(portal_engine::error::ApiError::forbidden(
                        "Test runs are for dashapp's platform team.",
                    ));
                }
                let by = &call.actor.email;
                targets::save(&call.state.records, &call.org, by, &a.figure, a.value).await
            },
        ),
        McpTool::write(
            "send_saved_report",
            "Emails a saved report to everybody on it now. Ask the user first.",
            |call: ToolCall, a: IdArgs| async move { send_report(&call, &a.id).await },
        )
        .confirmed(),
        McpTool::write(
            "delete_person_data",
            "Deletes every tracked event and visit of one person for good, when they ask for it. Show count_person_data and ask the user first.",
            |call: ToolCall, a: PersonArgs| async move {
                let why = call.reason.clone().unwrap_or_default();
                let by = &call.actor.email;
                erase::erase(&call.state.records, &call.org, by, &a.person, &why).await
            },
        )
        .confirmed(),
    ]
}

pub fn tools() -> Vec<McpTool> {
    let mut all = reading();
    all.extend(writing());
    all
}
