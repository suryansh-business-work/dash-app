//! MCP tools of the Time Tracker, with the same functions and rules as the pages: a person reads and claims their own
//! time, a manager that of the people they manage, owners and admins everybody's. No tool answers with a screenshot, a
//! window title or a place.

use crate::people::{self, Grant, Viewer};
use crate::{billing, claims, consent, hours, messages, projects, reports, settings, team};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

macro_rules! args {
    ($name:ident { $($(#[$field_doc:meta])* $field:ident: $kind:ty,)* }) => {
        #[derive(Deserialize, schemars::JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct $name { $($(#[$field_doc])* $field: $kind,)* }
    };
}

args!(NoArgs {});
args!(DaysArgs {
    /// The first day, YYYY-MM-DD.
    from: String,
    /// The last day, YYYY-MM-DD, at most 93 days later.
    to: String,
});
args!(ReportArgs {
    /// The first day, YYYY-MM-DD.
    from: String,
    /// The last day, YYYY-MM-DD, at most 93 days later.
    to: String,
    /// One person's email; everybody you manage when left out.
    #[serde(default)]
    person: Option<String>,
});
args!(ClaimsArgs {
    /// pending, approved, rejected or withdrawn; all when left out.
    #[serde(default)]
    status: Option<String>,
});
args!(ClaimArgs {
    /// The day, YYYY-MM-DD.
    day: String,
    /// When it started, like 14:30; may be left out.
    #[serde(default)]
    from: Option<String>,
    minutes: i64,
    /// A value of the off-computer-reasons list (list_my_claims shows them). `reason` is taken by the audit log.
    #[serde(rename = "why")]
    kind: String,
    /// A project's id from list_my_projects.
    #[serde(default)]
    project: Option<String>,
    /// A task's id of that project.
    #[serde(default)]
    task: Option<String>,
    /// What was done, 3 to 500 characters.
    note: String,
});
args!(StatusArgs {
    /// working, lunch, break, meeting or away.
    state: String,
    /// Such as "Back at 14:00", at most 140 characters.
    #[serde(default)]
    note: Option<String>,
});
args!(IdArgs {
    /// The claim's id.
    id: String,
});
args!(DecideArgs {
    /// The claim's id, from list_team_claims.
    id: String,
    approve: bool,
    /// Needed when it is not approved.
    #[serde(default)]
    note: Option<String>,
});
args!(MessageArgs {
    /// The person's email.
    person: String,
    /// 1 to 2000 characters.
    text: String,
});
args!(NoticeArgs {
    title: String,
    text: String,
    /// Emails; everybody you manage when left out.
    #[serde(default)]
    to: Vec<String>,
});

args!(DevicesArgs {
    /// win32, darwin, linux, android or ios; every system when left out.
    #[serde(default)]
    platform: Option<String>,
});

async fn viewer(c: &ToolCall) -> ApiResult<Viewer> {
    Viewer::of_tool(c).await
}

/// The signed-in person's own access; the operator has none.
async fn own(c: &ToolCall) -> ApiResult<(Viewer, Grant)> {
    if c.person.is_none() {
        return Err(ApiError::forbidden(
            "This tool acts for the signed-in person. Connect as a person.",
        ));
    }
    let v = viewer(c).await?;
    let g = v.person(&c.state.records, "").await?;
    if g.active {
        Ok((v, g))
    } else {
        Err(ApiError::forbidden(
            "Your access to the Time Tracker ended.",
        ))
    }
}

async fn my_time(c: ToolCall, a: DaysArgs) -> ApiResult<Value> {
    let (v, g) = own(&c).await?;
    hours::of_person(&c.state.records, &v.org, &g, &a.from, &a.to).await
}

async fn my_projects(c: ToolCall, _: NoArgs) -> ApiResult<Value> {
    let (v, g) = own(&c).await?;
    projects::choices(&c.state.records, &v.org, &g.email).await
}

async fn my_claims(c: ToolCall, _: NoArgs) -> ApiResult<Value> {
    let (v, g) = own(&c).await?;
    let records = &c.state.records;
    let reasons = settings::choices(&records.offered(&v.org, "claims", "reason"));
    Ok(
        json!({ "claims": claims::of_person(records, &v.org, &g.email, 100).await?, "reasons": reasons }),
    )
}

async fn claim(c: ToolCall, a: ClaimArgs) -> ApiResult<Value> {
    let (v, g) = own(&c).await?;
    let input = claims::ClaimInput {
        id: String::new(),
        day: a.day,
        from: a.from.unwrap_or_default(),
        minutes: a.minutes,
        reason: a.kind,
        project: a.project,
        task: a.task,
        note: a.note,
    };
    claims::add(
        &c.state.records,
        &c.state.cfg.public_origin,
        &v.org,
        &g,
        input,
    )
    .await
}

async fn withdraw(c: ToolCall, a: IdArgs) -> ApiResult<Value> {
    let (v, g) = own(&c).await?;
    claims::withdraw(&c.state.records, &v.org, &g.email, &a.id).await
}

async fn set_status(c: ToolCall, a: StatusArgs) -> ApiResult<Value> {
    let (v, g) = own(&c).await?;
    let note = a.note.unwrap_or_default();
    let now_is = people::set_presence(&c.state.records, &v.org, &g.email, &a.state, &note).await?;
    Ok(json!({ "presence": now_is }))
}

async fn who_tracks(c: ToolCall, _: NoArgs) -> ApiResult<Value> {
    team::live(&c.state.records, &viewer(&c).await?).await
}

async fn report(c: ToolCall, a: ReportArgs) -> ApiResult<Value> {
    let v = viewer(&c).await?;
    let r = reports::asked(&c.state.records, &v, a.person.as_deref(), &a.from, &a.to).await?;
    Ok(json!(r))
}

async fn team_claims(c: ToolCall, a: ClaimsArgs) -> ApiResult<Value> {
    let v = viewer(&c).await?;
    v.must_lead()?;
    let mut filter = if v.all {
        Document::new()
    } else {
        doc! { "values.employee": { "$in": &v.reports } }
    };
    if let Some(status) = a.status {
        filter.insert("values.status", status);
    }
    Ok(json!({ "claims": claims::list(&c.state.records, &v.org, filter, 200).await? }))
}

async fn decide(c: ToolCall, a: DecideArgs) -> ApiResult<Value> {
    let v = viewer(&c).await?;
    let note = a.note.unwrap_or_default();
    claims::decide(
        &c.state.records,
        &c.state.cfg.public_origin,
        &v,
        &a.id,
        a.approve,
        &note,
    )
    .await
}

async fn message(c: ToolCall, a: MessageArgs) -> ApiResult<Value> {
    let v = viewer(&c).await?;
    let g = v.person(&c.state.records, &a.person).await?;
    messages::to_person(
        &c.state.records,
        &c.state.cfg.public_origin,
        &v,
        &g,
        &a.text,
    )
    .await
}

async fn notice(c: ToolCall, a: NoticeArgs) -> ApiResult<Value> {
    let v = viewer(&c).await?;
    let input = messages::NoticeInput {
        title: a.title,
        text: a.text,
        to: a.to,
    };
    messages::announce(&c.state.records, &v, &input).await
}

async fn list_people(c: ToolCall, _: NoArgs) -> ApiResult<Value> {
    let v = viewer(&c).await?;
    v.must_lead()?;
    let people = people::list(&c.state.records, &v.org, v.team()).await?;
    Ok(json!({ "people": people.iter().map(Grant::json).collect::<Vec<_>>() }))
}

/// The computers and phones signed in by the people you manage, the last one heard of first. No screenshots, no places.
async fn list_devices(c: ToolCall, a: DevicesArgs) -> ApiResult<Value> {
    let v = viewer(&c).await?;
    v.must_lead()?;
    let mut only = v.team();
    if let Some(p) = a.platform.filter(|p| !p.is_empty()) {
        if !crate::releases::PLATFORMS.contains(&p.as_str()) {
            return Err(ApiError::bad_request(
                "Use win32, darwin, linux, android or ios.",
            ));
        }
        only.insert("platform", p);
    }
    Ok(json!({ "devices": team::devices(&c.state.records, &v, only).await? }))
}

async fn bill(c: ToolCall, a: DaysArgs) -> ApiResult<Value> {
    let v = viewer(&c).await?;
    hours::range(&a.from, &a.to)?;
    Ok(json!(
        billing::bill(&c.state.records, &v, &a.from, &a.to).await?
    ))
}

async fn read_settings(c: ToolCall, _: NoArgs) -> ApiResult<Value> {
    let v = viewer(&c).await?;
    v.must_own()?;
    let (s, version) = settings::read(&c.state.records, &v.org).await?;
    let text = consent::current(&c.state.records, &v.org).await?;
    Ok(json!({ "settings": s, "version": version, "consent": text.json() }))
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("my_tracked_time", "The signed-in person's own hours per day with target, idle time and status.", my_time).for_members(),
        McpTool::read("list_my_projects", "Projects and tasks the signed-in person can track time on.", my_projects).for_members(),
        McpTool::read(
            "list_my_claims",
            "The signed-in person's claims of time away from the computer, and the reasons a claim can have.",
            my_claims,
        )
        .for_members(),
        McpTool::write(
            "claim_off_computer_time",
            "Claim time the signed-in person worked away from the computer. It counts once somebody approves it.",
            claim,
        )
        .for_members(),
        McpTool::write(
            "set_my_status",
            "Say that the signed-in person works, is at lunch, on a break, in a meeting or away. Anything but working pauses the app.",
            set_status,
        )
        .for_members(),
        McpTool::write("withdraw_my_claim", "Take back one's own claim that still waits for an answer.", withdraw).for_members(),
        McpTool::read(
            "who_is_tracking",
            "Who of the people you manage tracks time right now, on which project, and their hours today.",
            who_tracks,
        )
        .for_members(),
        McpTool::read(
            "time_report",
            "Hours of one person or of everybody you manage: per day, per project and per app, against their target.",
            report,
        )
        .for_members(),
        McpTool::read("list_tracked_people", "The people you manage who have tracking access, with their hours and manager.", list_people)
            .for_members(),
        McpTool::read(
            "list_tracked_devices",
            "Computers and phones (Android, iOS) of the people you manage: system, app version, online, what waits to be sent.",
            list_devices,
        )
        .for_members(),
        McpTool::read("list_team_claims", "Claims of off-computer time of the people you manage.", team_claims).for_members(),
        McpTool::write("decide_claim", "Approve or reject somebody's claim of off-computer time. They get an email.", decide)
            .for_members()
            .confirmed(),
        McpTool::write("message_person", "Write to somebody whose time you manage, in their app and on their page.", message)
            .for_members()
            .confirmed(),
        McpTool::write("send_notice", "Show a notice in the app of the people you manage, or of some of them.", notice)
            .for_members()
            .confirmed(),
        McpTool::read(
            "billing_by_project",
            "Billable hours and amounts per project and person, with budgets. Owners and admins only.",
            bill,
        ),
        McpTool::read("tracker_settings", "What the organization records, for how long, and the consent text people accept.", read_settings),
    ]
}
