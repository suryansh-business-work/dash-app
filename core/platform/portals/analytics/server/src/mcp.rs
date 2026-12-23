//! MCP tools of this portal's own reports, next to the engine's generic record tools. They run the same functions as
//! the pages, so a figure an assistant reads is the figure on the page.

use crate::period::PeriodQuery;
use crate::routes::{self, ElementQuery, FunnelBody, RetentionQuery, SearchQuery, SessionQuery};
use crate::settings::{self, Settings};
use crate::{alerts, components, heatmap, live, store, traffic};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Value, json};

/// The period a report covers.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Span {
    /// The last 7 to 365 days; 30 when nothing is said.
    days: Option<i64>,
    /// Instead of days: today, yesterday, this-month, last-month or a month like 2026-10.
    preset: Option<String>,
    /// Instead of days: the first day, YYYY-MM-DD, with `to`.
    from: Option<String>,
    /// The last day, YYYY-MM-DD.
    to: Option<String>,
    /// previous (the period before, the default) or year (the same days a year earlier).
    compare: Option<String>,
    /// web, mweb, ios, android, desktop or server; every platform when left out.
    platform: Option<String>,
    /// Minutes east of UTC to cut days at, used when the organization chose no time zone.
    utc_offset_minutes: Option<i64>,
}

impl Span {
    pub fn query(self) -> PeriodQuery {
        PeriodQuery {
            days: self.days,
            preset: self.preset,
            from: self.from,
            to: self.to,
            compare: self.compare,
            offset: self.utc_offset_minutes,
            platform: self.platform,
            app_version: None,
        }
    }
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct SpanArgs {
    period: Span,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct TrafficArgs {
    period: Span,
    /// Narrow to one value per name, e.g. {"channel": "search", "country": "IN"}. Names: channel, source, medium,
    /// campaign, term, content, referrer, landing, country, language, browser, os, device. "(none)" is not known.
    filters: traffic::Filters,
    /// last credits a goal to the visit it happened in (the default), first to the person's first visit ever.
    credit: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct NameArgs {
    period: Span,
    /// One event or screen to detail; only the list when left out.
    name: Option<String>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct ClickArgs {
    period: Span,
    /// One element's id or label to detail, with its screen; only the list when left out.
    element: Option<String>,
    screen: Option<String>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct SessionArgs {
    period: Span,
    /// errors, frustration or any: only visits with that problem.
    problem: Option<String>,
    /// A person's id, or d:<device> for someone never signed in.
    person: Option<String>,
    page: Option<u64>,
    /// At most 100.
    page_size: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FunnelArgs {
    #[serde(default)]
    period: Span,
    /// 2 to 8 steps in order, each "event:<name>", "screen:<name>" or "element:<id or label>".
    steps: Vec<String>,
    /// Days a person has to finish, 1 to 30 (default 7).
    #[serde(default)]
    window_days: Option<f64>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct RetentionArgs {
    period: Span,
    /// Cohorts by first sign-up instead of first visit.
    signed_up: bool,
    /// Weekly cohorts instead of daily.
    weekly: bool,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct PeopleArgs {
    period: Span,
    /// Part of a person's id.
    search: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BoardArgs {
    /// product, growth, revenue, costs, installs, payments, payouts, support, people, staff, legal, forms, links,
    /// money, customers, messages, campaigns, content, tracker or manual (manual tests).
    dashboard: String,
    #[serde(default)]
    period: Span,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

/// What to change; everything left out stays.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct SettingsArgs {
    /// false stops tracking at once; true starts it again.
    collecting: Option<bool>,
    /// The part of the visitors that is tracked, 1 to 100.
    sample_percent: Option<i64>,
    /// The whole new list of event names never stored.
    excluded_events: Option<Vec<String>>,
    /// The whole new list of paths never stored, each with everything under it.
    excluded_paths: Option<Vec<String>>,
    /// The whole new list of events that count as goals.
    goal_events: Option<Vec<String>>,
    /// Minutes east of UTC every report is cut at.
    utc_offset_minutes: Option<i64>,
    /// Days events are kept, 30 to 1095: older ones are deleted for good. 0 keeps everything.
    retention_days: Option<i64>,
    /// Days visits are kept when that differs from events, 30 to 1095. 0 keeps every visit, -1 is as long as events.
    visit_retention_days: Option<i64>,
    /// false closes single people, visits and events to plain members without a grant (give_data_access).
    members_see_people: Option<bool>,
    /// true asks whoever opens one person's page for a reason, which the audit trail keeps.
    reason_to_open_people: Option<bool>,
    /// true keeps the names, email addresses and phone numbers the apps send, to find people by; false deletes them.
    keep_names: Option<bool>,
}

impl SettingsArgs {
    fn over(self, s: Settings) -> Settings {
        Settings {
            collecting: self.collecting.unwrap_or(s.collecting),
            sample_percent: self.sample_percent.unwrap_or(s.sample_percent),
            excluded_events: self.excluded_events.unwrap_or(s.excluded_events),
            excluded_paths: self.excluded_paths.unwrap_or(s.excluded_paths),
            goal_events: self.goal_events.unwrap_or(s.goal_events),
            utc_offset_minutes: self.utc_offset_minutes.or(s.utc_offset_minutes),
            retention_days: match self.retention_days {
                Some(0) => None,
                Some(d) => Some(d),
                None => s.retention_days,
            },
            visit_retention_days: match self.visit_retention_days {
                Some(-1) => None,
                Some(d) => Some(d),
                None => s.visit_retention_days,
            },
            members_see_people: self.members_see_people.unwrap_or(s.members_see_people),
            reason_to_open_people: self
                .reason_to_open_people
                .unwrap_or(s.reason_to_open_people),
            keep_names: self.keep_names.unwrap_or(s.keep_names),
        }
    }
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct HeatArgs {
    period: Span,
    /// The screen's name, or a website's path like /shop.
    screen: String,
    /// Only this app version.
    version: String,
    /// before (the compared period), platform or version; nothing for one heatmap.
    compare_by: String,
    /// The other platform or version.
    against: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct ComponentArgs {
    period: Span,
    /// The screen's name, or a website's path like /shop. Without it: the screen whose parts were seen most.
    screen: String,
    /// Only this app version.
    version: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AlertArgs {
    /// The alert's record id.
    alert_id: String,
}

async fn check_alert(call: &ToolCall, id: &str) -> ApiResult<Value> {
    let r = &call.state.records;
    let alert = r
        .get(&call.org, "alerts", id)
        .await?
        .filter(|a| a.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("No such alert."))?;
    let link = routes::portal_link(&call.state, &call.org);
    let how = (store::now(), true);
    Ok(json!(alerts::check(r, &call.org, &alert, how, &link).await))
}

pub fn tools() -> Vec<McpTool> {
    let mut all = crate::mcp_data::tools();
    all.extend(crate::mcp_control::tools());
    all.extend(crate::mcp_plan::tools());
    all.extend(crate::mcp_boards::tools());
    all.extend(crate::mcp_targets::tools());
    all.extend(crate::mcp_own::tools());
    all.extend(reports());
    all
}

fn reports() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_visitors_report",
            "Where website and app visitors come from in a period against the compared one: visitors, visits, bounce rate, time, goals and goal value, grouped by channel, source, campaign, landing page, country, language, browser, system and device.",
            |call: ToolCall, a: TrafficArgs| async move {
                let db = &call.state.records.db;
                routes::traffic_of(db, &call.org, &a.period.query(), &a.credit, &a.filters).await
            },
        ),
        McpTool::read(
            "get_live_visitors",
            "Who is on the website and in the apps right now: people active in the last 5 minutes, the page they are on, people per minute over half an hour, and the newest events.",
            |call: ToolCall, _: NoArgs| async move {
                let db = &call.state.records.db;
                Ok(live::now_active(db, &call.org, &store::Narrow::default(), store::now()).await?)
            },
        ),
        McpTool::read(
            "get_product_overview",
            "Active users, sessions, events, screen views, bounce rate and errors in a period against the compared one, with top events, screens, platforms and versions, and new against returning people.",
            |call: ToolCall, a: SpanArgs| async move {
                routes::product_overview_of(&call.state.records.db, &call.org, &a.period.query())
                    .await
            },
        ),
        McpTool::read(
            "get_tracked_events",
            "Every event name the apps sent in a period with its count and people; with a name, also its trend and newest occurrences.",
            |call: ToolCall, a: NameArgs| async move {
                let db = &call.state.records.db;
                routes::events_of(db, &call.org, &a.period.query(), a.name).await
            },
        ),
        McpTool::read(
            "get_screen_report",
            "Screens and pages in a period: views, people, time, entries, exits and bounces; with a name, also where people came from and went next.",
            |call: ToolCall, a: NameArgs| async move {
                let db = &call.state.records.db;
                routes::screens_of(db, &call.org, &a.period.query(), a.name).await
            },
        ),
        McpTool::read(
            "get_click_report",
            "What people clicked in a period: clicks, people, repeated clicks and click rate per element; with an element and its screen, also its trend and who pressed it.",
            |call: ToolCall, a: ClickArgs| async move {
                let one = ElementQuery {
                    element: a.element,
                    screen: a.screen,
                };
                let db = &call.state.records.db;
                routes::elements_of(db, &call.org, &a.period.query(), Some(one)).await
            },
        ),
        McpTool::read(
            "list_visits",
            "Single visits, newest first, with who, where from, device, pages, errors and frustration signals; can show only visits with problems or of one person.",
            |call: ToolCall, a: SessionArgs| async move {
                let s = SessionQuery {
                    problem: a.problem,
                    person: a.person,
                    page: a.page,
                    page_size: a.page_size,
                };
                routes::sessions_of(&call.state.records.db, &call.org, &a.period.query(), &s).await
            },
        ),
        McpTool::read(
            "compute_funnel",
            "How many people go through steps in order, where they stop and how long each step takes.",
            |call: ToolCall, a: FunnelArgs| async move {
                let body = FunnelBody {
                    steps: a.steps.join("\n"),
                    window_days: a.window_days,
                };
                let db = &call.state.records.db;
                routes::funnel_of(db, &call.org, &a.period.query(), &body).await
            },
        ),
        McpTool::read(
            "get_retention",
            "How many people come back after their first visit or sign-up, per daily or weekly cohort.",
            |call: ToolCall, a: RetentionArgs| async move {
                let r = RetentionQuery {
                    basis: a.signed_up.then(|| "signed-up".into()),
                    weekly: Some(a.weekly),
                };
                let db = &call.state.records.db;
                routes::retention_of(db, &call.org, &a.period.query(), &r).await
            },
        ),
        McpTool::read(
            "get_heatmap",
            "Where people click on a screen (a grid of 10 columns and 20 rows over the page) and how far down they scroll, alone or beside the period before, another platform or another version. Without a screen: the one seen most. Also the picture kept for the screen (Screen pictures), when there is one.",
            |call: ToolCall, a: HeatArgs| async move {
                let asked = heatmap::Asked {
                    screen: a.screen,
                    by: a.compare_by,
                    against: a.against,
                };
                let mut q = a.period.query();
                q.app_version = Some(a.version).filter(|v| !v.is_empty());
                heatmap::heatmap_of(&call.state.records.db, &call.org, &q, &asked).await
            },
        ),
        McpTool::read(
            "get_component_heatmap",
            "Which named parts of a screen (the tracking's data-track elements) people see, for how long, and use: views, clicks, click rate, average time at least half in view, where each lies on the page, and the ones seen often and never used. Also the picture kept for the screen.",
            |call: ToolCall, a: ComponentArgs| async move {
                let mut q = a.period.query();
                q.app_version = Some(a.version).filter(|v| !v.is_empty());
                let asked = components::Asked { screen: a.screen };
                components::components_of(&call.state.records.db, &call.org, &q, &asked).await
            },
        ),
        McpTool::read(
            "get_time_spent",
            "Time people spend in a period: per person, day and session, by platform, and who spends the most.",
            |call: ToolCall, a: SpanArgs| async move {
                routes::time_spent_of(&call.state.records.db, &call.org, &a.period.query()).await
            },
        ),
        McpTool::read(
            "list_active_people",
            "The people and signed-out visitors seen in a period, with their events, sessions and when they were last seen; found by id, or by name, email or phone number where the organization keeps those.",
            |call: ToolCall, a: PeopleArgs| async move {
                let s = SearchQuery { q: a.search };
                routes::users_of(&call.state.records.db, &call.org, &a.period.query(), s).await
            },
        ),
        McpTool::read(
            "get_business_dashboard",
            "One dashboard's figures, trends and breakdowns against the compared period: product, growth (sign-up to repeat purchase), revenue, costs, installs (app downloads and first starts to sign-up), tracker (everybody's working time from the Time Tracker), and what the other portals told: payments (failures, reasons, retries), payouts, support (first reply, per agent), people (joiners and leavers), staff (targets per team), legal (acceptances per policy), forms (view to submit), links (short links and coupons), money (what became of payments: tax, provider fees, refunds, payouts), customers (status, city, how complete their profile is), messages (cost per purpose and of one message), campaigns (read, failed and spent per channel) and content (from plan to published). `since` is when Analytics first heard of those records: nothing earlier is known.",
            |call: ToolCall, a: BoardArgs| async move {
                // Test runs are the platform team's, as on the page.
                if a.dashboard == "testing" {
                    return Err(ApiError::forbidden(
                        "Test runs are for dashapp's platform team.",
                    ));
                }
                let db = &call.state.records.db;
                routes::board_of(db, &call.org, &a.dashboard, &a.period.query(), None).await
            },
        ),
        McpTool::read(
            "get_tracking_settings",
            "How visits are tracked: on or off, the sample, what is left out, the goal events, the reports' time zone and how long events are kept.",
            |call: ToolCall, _: NoArgs| async move {
                Ok(settings::load(&call.state.records.db, &call.org).await?)
            },
        ),
        McpTool::write(
            "update_tracking_settings",
            "Changes how visits are tracked. Stopping loses the visits meanwhile, and a shorter keeping time deletes older events for good. Ask the user first.",
            |call: ToolCall, a: SettingsArgs| async move {
                let r = &call.state.records;
                let next = a.over(settings::load(&r.db, &call.org).await?);
                settings::save(r, &call.org, &call.actor.email, next).await
            },
        )
        .confirmed(),
        McpTool::write(
            "check_alert_now",
            "Judges one alert now and sends its notice when it has tripped.",
            |call: ToolCall, a: AlertArgs| async move { check_alert(&call, &a.alert_id).await },
        ),
    ]
}
