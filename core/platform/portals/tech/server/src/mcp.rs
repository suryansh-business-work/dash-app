//! MCP tools of Tech: what its pages do, through the same functions. Writes need a reason; what cannot be taken back
//! (a new status page address, revoking a key) also needs `confirm: true`. Only the job health of dashapp's own portals is for its platform team.

use crate::accounts::Closing;
use crate::deletions::RequestInput;
use crate::desk::{ask_domains, check_monitor};
use crate::dnsmanage::{self, Change, DnsMove, RecordIn};
use crate::errors::{self, Triage};
use crate::flags::{self, Flag, Subject};
use crate::incidents::{self, Step};
use crate::keys::{self, NewKey};
use crate::lookups::Found;
use crate::probe::Net;
use crate::reports::{self, Move};
use crate::routes::{every, expiry_of};
use crate::signins::{self, Decision, Search};
use crate::{
    accounts, apps, builds, changelog, lookups, monitors, selfservice, status, subscribers,
};
use portal_engine::error::ApiError;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

macro_rules! args {
    ($name:ident { $($(#[$doc:meta])* $field:ident: $kind:ty,)* }) => {
        #[derive(Deserialize, schemars::JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        #[serde(deny_unknown_fields)]
        struct $name { $($(#[$doc])* $field: $kind,)* }
    };
}

args!(Nothing {});
args!(ById {
    /// The record's id.
    id: String,
});
args!(StepArgs {
    /// The incident's id.
    id: String,
    /// investigating, identified, monitoring or resolved.
    status: String,
    /// What people should know, in plain words. Visitors of the status page read it when the incident is on it.
    message: String,
});
args!(TriageArgs {
    /// The error's id.
    id: String,
    /// open, resolved or ignored; leave out to keep it.
    #[serde(default)]
    status: Option<String>,
    /// An email address; empty for nobody; leave out to keep it.
    #[serde(default)]
    assignee: Option<String>,
});
args!(FlagArgs {
    /// The person's email address; leave out for a visitor who is not signed in.
    #[serde(default)]
    email: Option<String>,
    /// development, staging or production.
    #[serde(default)]
    environment: Option<String>,
});
args!(KeyArgs {
    /// What it is for, such as "GitHub Actions".
    name: String,
    /// flags (read which flags are on), releases (report a deploy or a build), installs (an app says its version) or
    /// sign-ins (an app reports who signed in).
    #[serde(rename = "use")]
    usage: String,
});

args!(AskedArgs {
    /// The customer's email address.
    email: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    reason_given: Option<String>,
    /// app, website, email or support.
    #[serde(default)]
    channel: Option<String>,
});
args!(NoteArgs {
    /// The record's id.
    id: String,
    /// A note the team reads with it.
    #[serde(default)]
    note: Option<String>,
});
args!(JobsArgs {
    /// How many days of failures to count, 1 to 30; 7 when left out.
    #[serde(default)]
    days: Option<i64>,
});
args!(DayArgs {
    /// The request's id.
    id: String,
    /// The new day, such as 2026-12-31.
    date: String,
    /// Why it moves; the request's history shows it.
    why: String,
});
args!(PlaceArgs {
    /// The request's id.
    id: String,
    /// The place as Settings names it.
    place: String,
    /// true: the person is gone from it; false: take the tick back.
    done: bool,
});
args!(LogArgs {
    /// An email, name, app, place or device, or a whole IP address.
    #[serde(default)]
    q: String,
    /// passed, failed or pending.
    #[serde(default)]
    outcome: String,
    /// password, email-code, sms-code, location, device, app-code or passkey.
    #[serde(default)]
    method: String,
    /// First day, such as 2026-12-01.
    #[serde(default)]
    from: String,
    /// Last day.
    #[serde(default)]
    to: String,
    #[serde(default)]
    page: u64,
});
args!(DecideArgs {
    /// The sign-in's id.
    id: String,
    approve: bool,
    /// What the person is told with it.
    #[serde(default)]
    note: Option<String>,
});
args!(MoveArgs {
    /// The report's id.
    id: String,
    /// open, investigating, resolved or dismissed.
    status: String,
    /// low, medium, high or critical; leave out to keep it.
    #[serde(default)]
    severity: Option<String>,
    /// What helped, or why nothing is done. Needed to resolve or dismiss.
    #[serde(default)]
    resolution: Option<String>,
});
args!(DomainArgs {
    /// The domain's id.
    domain: String,
});
args!(RecordArgs {
    /// a, aaaa, cname, mx, txt, ns, srv or caa.
    #[serde(rename = "type")]
    kind: String,
    /// @ for the domain itself, or a name such as www.
    name: String,
    value: String,
    #[serde(default)]
    ttl: Option<i64>,
    #[serde(default)]
    priority: Option<i64>,
});
args!(ProviderRecord {
    /// The provider's id of the record, when it changes one that is there (from dns_provider_records).
    #[serde(default)]
    id: Option<String>,
    /// A, AAAA, CNAME, MX, TXT or NS.
    #[serde(rename = "type")]
    kind: String,
    /// @ for the domain itself, or a name such as www.
    name: String,
    /// The address, name or text the record points to.
    content: String,
    /// Seconds, or 1 for automatic.
    #[serde(default)]
    ttl: Option<i64>,
    /// Behind Cloudflare's proxy, where the provider has one.
    #[serde(default)]
    proxied: Option<bool>,
    /// For mail records.
    #[serde(default)]
    priority: Option<i64>,
});
args!(ProviderRecords {
    /// The domain's id.
    domain: String,
    /// The id of a connection in Integrations; leave out for the default DNS connection.
    #[serde(default)]
    connection: Option<String>,
});
args!(SaveProviderRecord {
    /// The domain's id.
    domain: String,
    record: ProviderRecord,
    /// The id of a connection in Integrations; leave out for the default DNS connection.
    #[serde(default)]
    connection: Option<String>,
});
args!(DeleteProviderRecord {
    /// The domain's id.
    domain: String,
    /// The provider's id of the record (from dns_provider_records).
    id: String,
    #[serde(default)]
    connection: Option<String>,
});
args!(MoveDomain {
    /// The domain's id.
    domain: String,
    /// The id of the connection the records are read from.
    from: String,
    /// The id of the connection they are written to, such as the Cloudflare one.
    to: String,
});
args!(BuildNotes {
    /// Switch the messages on or off.
    enabled: bool,
    /// Slack's id of the channel (from slack_channels); leave out to keep it.
    #[serde(default)]
    channel_id: Option<String>,
    /// Slack's id of a second channel for what goes wrong (a failed build, a stopped release, a roll-back); empty for none.
    #[serde(default)]
    problem_channel_id: Option<String>,
    /// Which things are told: build-built, build-failed, store-sent, store-rollout, store-live, store-stopped, deployed, rolled-back.
    #[serde(default)]
    events: Option<Vec<String>>,
});
args!(WriteDownArgs {
    /// The domain's id.
    domain: String,
    /// The records to write down, as find_dns_records answered them.
    records: Vec<RecordArgs>,
});

args!(DraftArgs {
    /// The release's id.
    id: String,
    /// The commits, one on each line.
    commits: String,
    /// true: AI writes the draft; false: the commits' own prefixes do.
    #[serde(default)]
    ai: bool,
});
args!(NotesArgs {
    /// The release's id.
    id: String,
    #[serde(default)]
    subject: String,
    /// What is new, in plain words. They are kept on the release too.
    notes: String,
    /// The email addresses that get it.
    to: Vec<String>,
});
args!(BuildArgs {
    /// The app's id.
    app: String,
    /// Such as 1.4.0.
    version: String,
    /// The build number; each is used once.
    number: i64,
    /// staging or production.
    environment: String,
    /// A link to the file, starting with https://.
    #[serde(default)]
    url: Option<String>,
    /// The day the signing certificate ends, such as 2027-06-30.
    #[serde(default)]
    signing_expires: Option<String>,
    #[serde(default)]
    notes: Option<String>,
});
args!(PlanArgs {
    /// The app's id.
    app: String,
    /// The build's id.
    build: String,
    /// testing or production.
    track: String,
    /// What is new; the build's own notes when left out.
    #[serde(default)]
    notes: Option<String>,
    /// The user read the warnings of check_app_release and accepts them.
    #[serde(default)]
    accept_warnings: bool,
    /// The version again, for a production release.
    #[serde(default)]
    version_again: Option<String>,
});
args!(AdvanceArgs {
    /// The app's id.
    app: String,
    /// The release's id.
    release: String,
    /// rolling-out, live, rejected, halted or cancelled.
    state: String,
    /// From 1 to 99, while it rolls out.
    #[serde(default)]
    percent: Option<i64>,
    /// Needed to reject, halt or cancel.
    #[serde(default)]
    why: Option<String>,
});

pub fn tools(net: &Net) -> Vec<McpTool> {
    let (check_net, domain_net) = (net.clone(), net.clone());
    let mut all = vec![
        McpTool::read(
            "tech_scheduled_jobs",
            "How the scheduled jobs of DashApp's own portals are doing, for its platform team: per job the failures in the last days, the last error without emails or secrets, and for Tech's own jobs also runs, when it last worked, runs failed in a row, how long the last run took and whether it is running, stalled or overdue. Other portals tell only of failed runs",
            |c: ToolCall, a: JobsArgs| async move {
                if c.person.as_ref().is_some_and(|p| !p.user.admin) {
                    return Err(ApiError::forbidden("This is for dashapp's platform team."));
                }
                crate::jobs::overview(&c.state.records, a.days.unwrap_or(7)).await
            },
        ),
        McpTool::read(
            "status_page",
            "The status page as its visitors see it, its link, and the open incidents with every update",
            |c: ToolCall, _: Nothing| async move { status::desk(&c.state.records, &c.org).await },
        )
        .for_members(),
        McpTool::write(
            "publish_status_page",
            "Put the status page online at a new address, or move it: an old address stops working. Anyone with the link can open it",
            |c: ToolCall, _: Nothing| async move { status::PAGE.publish(&c.state.records, &c.org, &c.actor.email).await },
        )
        .confirmed(),
        McpTool::read(
            "status_subscribers",
            "Who gets an email when an incident on the status page starts, changes or ends",
            |c: ToolCall, _: Nothing| async move { subscribers::list(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "remove_status_subscriber",
            "Stop the status emails of one address",
            |c: ToolCall, a: ById| async move {
                subscribers::remove(&c.state.records, &c.org, &a.id).await?;
                Ok(json!({ "removed": a.id }))
            },
        )
        .confirmed(),
        McpTool::read(
            "monitors_now",
            "Every monitor with whether it is up, since when, its certificate and its uptime over a day, a week, a month and 90 days",
            |c: ToolCall, _: Nothing| async move {
                let all = monitors::watched(&c.state.records, &c.org).await?;
                let items: Vec<Value> = all.iter().map(monitors::Watched::shown).collect();
                Ok(json!({ "items": items }))
            },
        )
        .for_members(),
        McpTool::write(
            "check_monitor",
            "Check one monitor now; it may open or close an incident like every other check",
            move |c: ToolCall, a: ById| {
                let net = check_net.clone();
                async move { check_monitor(&c.state, &net, &c.org, &a.id).await }
            },
        )
        .for_members(),
        McpTool::write(
            "post_incident_update",
            "Say where an incident stands; its status moves along, and visitors read it when the incident is on the status page",
            |c: ToolCall, a: StepArgs| async move {
                let step = Step { status: a.status, message: a.message };
                incidents::post(&c.state.records, &c.org, &a.id, &step, &c.actor.email).await
            },
        )
        .for_members(),
        McpTool::read(
            "errors_summary",
            "How many different errors are open, new today or came back, and errors per day for 30 days",
            |c: ToolCall, _: Nothing| async move { errors::summary(&c.state.records, &c.org).await },
        )
        .for_members(),
        McpTool::read(
            "error_details",
            "One error: message, stack, releases, who works on it and its count per day",
            |c: ToolCall, a: ById| async move { errors::detail(&c.state.records, &c.org, &a.id).await },
        )
        .for_members(),
        McpTool::write(
            "triage_error",
            "Resolve, ignore or reopen an error, or give it to someone",
            |c: ToolCall, a: TriageArgs| async move {
                let t = Triage { status: a.status, assignee: a.assignee, version: None };
                Ok(json!(errors::triage(&c.state.records, &c.org, &a.id, &t, &c.actor.email).await?))
            },
        )
        .for_members(),
        McpTool::write(
            "create_issue_from_error",
            "Make an engineering issue from an error and link them",
            |c: ToolCall, a: ById| async move { errors::issue(&c.state.records, &c.org, &a.id, &c.actor.email).await },
        )
        .for_members(),
        McpTool::write(
            "create_bug_from_error",
            "Ask the Tests portal for a bug with everything known about an error",
            |c: ToolCall, a: ById| async move { errors::bug(&c.state.records, &c.org, &a.id, &c.actor.email).await },
        )
        .for_members(),
        McpTool::read(
            "releases_compared",
            "The last releases with the errors a day before and after each, and the errors that began with it",
            |c: ToolCall, _: Nothing| async move { errors::releases(&c.state.records, &c.org).await },
        )
        .for_members(),
        McpTool::read(
            "domains_expiry",
            "When each domain and the certificate it shows run out, from the public registry and a real connection",
            |c: ToolCall, _: Nothing| async move { expiry_of(&c.state.records, &c.org, false).await },
        )
        .for_members(),
        McpTool::write(
            "check_domains",
            "Ask the internet about every domain again: its certificate and the day its registration ends",
            move |c: ToolCall, _: Nothing| {
                let net = domain_net.clone();
                async move { ask_domains(&c.state, &net, &c.org).await }
            },
        )
        .for_members(),
        McpTool::read(
            "check_flags",
            "Which feature flags one person gets in an environment, and why",
            |c: ToolCall, a: FlagArgs| async move {
                let all: Vec<Flag> = every(&c.state.records, &c.org, "feature-flags").await?.iter().map(Flag::from_record).collect();
                let who = Subject { email: a.email, environment: a.environment };
                Ok(json!({ "decisions": flags::decide_all(&all, &who) }))
            },
        )
        .for_members(),
        McpTool::read("api_keys", "The API keys of apps and deploys, without their secrets", |c: ToolCall, _: Nothing| async move {
            Ok(json!({ "items": keys::list(&c.state.records, &c.org).await? }))
        }),
        McpTool::write(
            "create_api_key",
            "Make an API key. The answer shows it once; give it to the user and keep it nowhere else",
            |c: ToolCall, a: KeyArgs| async move {
                let new = NewKey { name: a.name, usage: a.usage };
                keys::create(&c.state.records, &c.org, &new, &c.actor.email, false).await
            },
        )
        .confirmed(),
        McpTool::write("revoke_api_key", "Stop an API key for good", |c: ToolCall, a: ById| async move {
            keys::revoke(&c.state.records, &c.org, &a.id, &c.actor.email).await?;
            Ok(json!({ "revoked": a.id }))
        })
        .confirmed(),
    ];
    all.extend(deletion_tools());
    all.extend(sign_in_tools());
    all.extend(report_tools());
    all.extend(dns_tools(net));
    all.extend(dns_manage_tools());
    all.extend(build_tools());
    all.extend(release_tools());
    all.extend(crate::store_mcp::tools());
    all
}

fn plan(a: PlanArgs) -> (String, apps::Plan) {
    let plan = apps::Plan {
        build: a.build,
        track: a.track,
        notes: a.notes,
        accept: a.accept_warnings,
        confirm: a.version_again,
    };
    (a.app, plan)
}

fn release_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "apps_in_stores",
            "The organization's apps in stores, with the live version, the devices seen in 30 days and how many are outdated",
            |c: ToolCall, _: Nothing| async move { apps::list(&c.state.records, &c.org).await },
        )
        .for_members(),
        McpTool::read(
            "app_in_stores",
            "One app: its builds, its releases and where each stands, the versions devices have, and its history",
            |c: ToolCall, a: ById| async move { apps::detail(&c.state.records, &c.org, &a.id).await },
        )
        .for_members(),
        McpTool::write(
            "add_app_build",
            "Write down a build of an app that was made elsewhere",
            |c: ToolCall, a: BuildArgs| async move {
                let build = apps::BuildInput {
                    version: a.version, number: a.number, environment: Some(a.environment), url: a.url,
                    signing_expires: a.signing_expires, notes: a.notes, ..apps::BuildInput::default()
                };
                apps::add_build(&c.state.records, &c.org, &a.app, &build, &c.actor.email).await
            },
        )
        .for_members(),
        McpTool::read(
            "check_app_release",
            "The checks of a build before it goes to testers or to everyone: pass, warn or stop, each with its reason",
            |c: ToolCall, a: PlanArgs| async move {
                let (app, plan) = plan(a);
                apps::check(&c.state.records, &c.org, &app, &plan).await
            },
        )
        .for_members(),
        McpTool::write(
            "record_app_release",
            "Write down that a build was sent to the store, after all checks again. Nothing is sent to the store by this",
            |c: ToolCall, a: PlanArgs| async move {
                let (app, plan) = plan(a);
                apps::release(&c.state.records, &c.org, &app, &plan, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "move_app_release",
            "Say where a release in the store stands now. Live and over cannot be taken back",
            |c: ToolCall, a: AdvanceArgs| async move {
                let m = apps::Move { state: a.state, percent: a.percent, why: a.why };
                apps::advance(&c.state.records, &c.org, &a.app, &a.release, &m, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "draft_release_notes",
            "Draft what is new in a release from its commits. Nothing is saved: show the draft to the user",
            |c: ToolCall, a: DraftArgs| async move {
                let commits = changelog::Commits { commits: a.commits, ai: a.ai };
                changelog::draft_now(&c.state, &c.org, &a.id, &commits, &c.actor.email).await
            },
        )
        .for_members(),
        McpTool::write(
            "email_release_notes",
            "Keep the notes on the release and email them to the addresses",
            |c: ToolCall, a: NotesArgs| async move {
                let post = changelog::Post { subject: a.subject, notes: a.notes, to: a.to };
                changelog::send_now(&c.state, &c.org, &a.id, &post, &c.actor.email).await
            },
        )
        .confirmed(),
    ]
}

fn deletion_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "deletion_requests",
            "People who asked for their account to be deleted, with the days each one has left",
            |c: ToolCall, _: Nothing| async move { accounts::list(&c.state.records, &c.org).await },
        )
        .for_members(),
        McpTool::read(
            "deletion_request",
            "One deletion request: the places the person must be removed from, what Tech knows about them, which lists of other portals still hold their address, and its history",
            |c: ToolCall, a: ById| async move { accounts::detail(&c.state.records, &c.org, &a.id).await },
        )
        .for_members(),
        McpTool::read(
            "deletion_page",
            "The address of the page where customers ask for their account to be deleted, when it is online",
            |c: ToolCall, _: Nothing| async move {
                Ok(json!({ "link": selfservice::PAGE.link(&c.state.records, &c.org).await? }))
            },
        )
        .for_members(),
        McpTool::write(
            "publish_deletion_page",
            "Put the page where customers ask for a deletion online at a new address; an old address stops working. Anyone with the link can open it",
            |c: ToolCall, _: Nothing| async move { selfservice::PAGE.publish(&c.state.records, &c.org, &c.actor.email).await },
        )
        .confirmed(),
        McpTool::write(
            "record_deletion_request",
            "Write down that a customer asked for their account to be deleted; it waits the organization's days",
            |c: ToolCall, a: AskedArgs| async move {
                let new = RequestInput { email: a.email, name: a.name, reason: a.reason_given, channel: a.channel, requested_at: None, phone: None };
                accounts::ask(&c.state.records, &c.org, &new, &c.actor.email).await
            },
        )
        .for_members(),
        McpTool::write(
            "cancel_deletion_request",
            "The customer changed their mind: close the request, the account stays",
            |c: ToolCall, a: NoteArgs| async move {
                accounts::cancel(&c.state.records, &c.org, &a.id, a.note.as_deref(), &c.actor.email).await
            },
        )
        .for_members(),
        McpTool::write(
            "reject_deletion_request",
            "Refuse a deletion request; the note says why and is needed",
            |c: ToolCall, a: NoteArgs| async move {
                accounts::reject(&c.state.records, &c.org, &a.id, a.note.as_deref(), &c.actor.email).await
            },
        ),
        McpTool::write(
            "move_deletion_request",
            "Change the day an account is deleted",
            |c: ToolCall, a: DayArgs| async move {
                accounts::move_day(&c.state.records, &c.org, &a.id, &a.date, &a.why, &c.actor.email).await
            },
        ),
        McpTool::write(
            "tick_deletion_place",
            "Say that the customer is gone from one of the places, or take that back",
            |c: ToolCall, a: PlaceArgs| async move {
                accounts::tick(&c.state.records, &c.org, &a.id, &a.place, a.done, &c.actor.email).await
            },
        ),
        McpTool::write(
            "complete_deletion_request",
            "Close a request as deleted. Every place must be ticked; the person's sign-ins and their name on reports, issues and flags in Tech are erased for good",
            |c: ToolCall, a: NoteArgs| async move {
                let closing = Closing { note: a.note, purge_log: None };
                accounts::complete(&c.state.records, &c.org, &a.id, &closing, &c.actor.email).await
            },
        )
        .confirmed(),
    ]
}

fn sign_in_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "sign_in_log",
            "Sign-ins of the organization's apps, newest first, with search and figures. Opening it is written down",
            |c: ToolCall, a: LogArgs| async move {
                let s = Search { q: a.q, outcome: a.outcome, method: a.method, from: a.from, to: a.to, page: a.page };
                signins::log(&c.state.records, &c.org, &s, &c.actor.email).await
            },
        ),
        McpTool::read(
            "sign_in_details",
            "One sign-in with its whole address and place, the person's other sign-ins and who looked at it. Looking is written down",
            |c: ToolCall, a: ById| async move { signins::detail(&c.state.records, &c.org, &a.id, &c.actor.email).await },
        ),
        McpTool::read(
            "sign_in_exceptions",
            "Who asked to be let in although a sign-in check failed, waiting ones first",
            |c: ToolCall, _: Nothing| async move {
                Ok(json!({ "items": signins::requests(&c.state.records, &c.org, None).await? }))
            },
        ),
        McpTool::write(
            "decide_sign_in_exception",
            "Approve or reject a request to be let in; nobody decides their own, and it is decided once",
            |c: ToolCall, a: DecideArgs| async move {
                let d = Decision { approve: a.approve, note: a.note };
                signins::decide(&c.state.records, &c.org, &a.id, &d, &c.actor.email).await
            },
        )
        .confirmed(),
    ]
}

fn report_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "problem_reports_summary",
            "How many problem reports are open, looked into, urgent and new, and the services reported most",
            |c: ToolCall, _: Nothing| async move { reports::summary(&c.state.records, &c.org).await },
        )
        .for_members(),
        McpTool::read(
            "problem_report",
            "One problem report with its history and other open reports about the same service",
            |c: ToolCall, a: ById| async move { reports::detail(&c.state.records, &c.org, &a.id).await },
        )
        .for_members(),
        McpTool::write(
            "move_problem_report",
            "Look into, resolve, dismiss or reopen a problem report",
            |c: ToolCall, a: MoveArgs| async move {
                let m = Move { status: a.status, severity: a.severity, resolution: a.resolution, version: None };
                reports::advance(&c.state.records, &c.org, &a.id, &m, &c.actor.email).await
            },
        )
        .for_members(),
        McpTool::write(
            "create_incident_from_report",
            "Open an incident from a problem report and link them",
            |c: ToolCall, a: ById| async move { reports::incident(&c.state.records, &c.org, &a.id, &c.actor.email).await },
        )
        .for_members(),
        McpTool::write(
            "create_issue_from_report",
            "Make an engineering issue from a problem report and link them",
            |c: ToolCall, a: ById| async move { reports::issue(&c.state.records, &c.org, &a.id, &c.actor.email).await },
        )
        .for_members(),
    ]
}

fn change_of(
    action: &str,
    record: Option<ProviderRecord>,
    id: Option<String>,
    connection: Option<String>,
    reason: Option<String>,
) -> Change {
    let record = record.map(|r| RecordIn {
        id: r.id,
        kind: r.kind,
        name: r.name,
        content: r.content,
        ttl: r.ttl,
        proxied: r.proxied,
        priority: r.priority,
    });
    Change {
        action: action.into(),
        record,
        id,
        confirm: true,
        reason,
        connection,
    }
}

fn dns_manage_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "dns_connection_domains",
            "The organization's domains with whether the DNS connection in Integrations reaches them: the ones Tech can manage",
            |c: ToolCall, _: Nothing| async move { dnsmanage::overview(&c.state.records, &c.org, &c.actor.email).await },
        ),
        McpTool::read(
            "dns_provider_records",
            "The records a domain has at the real DNS provider, with whether the organization's list has each one",
            |c: ToolCall, a: ProviderRecords| async move {
                let connection = a.connection.unwrap_or_default();
                dnsmanage::provider_records(&c.state.records, &c.org, &a.domain, &connection, &c.actor.email).await
            },
        ),
        McpTool::read(
            "preview_dns_change",
            "What adding or changing one DNS record would do at the provider (what it is now and what it becomes), without changing anything. Use it before save_dns_record",
            |c: ToolCall, a: SaveProviderRecord| async move {
                let change = change_of("save", Some(a.record), None, a.connection, None);
                dnsmanage::preview(&c.state.records, &c.org, &a.domain, &change, &c.actor.email).await
            },
        ),
        McpTool::write(
            "save_dns_record",
            "Add a DNS record at the real provider, or change one when the record has its provider id. Preview it first with preview_dns_change and tell the person what changes",
            |c: ToolCall, a: SaveProviderRecord| async move {
                let change = change_of("save", Some(a.record), None, a.connection, c.reason.clone());
                dnsmanage::apply(&c.state, &c.org, &a.domain, &change, &c.actor.email, "assistant").await
            },
        ),
        McpTool::write(
            "delete_dns_record",
            "Delete one DNS record at the real provider. Show the record and ask the person first",
            |c: ToolCall, a: DeleteProviderRecord| async move {
                let change = change_of("delete", None, Some(a.id), a.connection, c.reason.clone());
                dnsmanage::apply(&c.state, &c.org, &a.domain, &change, &c.actor.email, "assistant").await
            },
        )
        .confirmed(),
        McpTool::read(
            "plan_dns_move",
            "What moving a domain's DNS records from one connection to another (such as Cloudflare) would copy and leave, and the steps left for the person (nameservers)",
            |c: ToolCall, a: MoveDomain| async move {
                let m = DnsMove { from: a.from, to: a.to, confirm: false, reason: None };
                dnsmanage::plan_move(&c.state.records, &c.org, &a.domain, &m, &c.actor.email).await
            },
        ),
        McpTool::write(
            "move_dns_records",
            "Copy a domain's DNS records from one connection to another. The nameservers at the registrar stay for the person to change. Show the plan first and ask",
            |c: ToolCall, a: MoveDomain| async move {
                let m = DnsMove { from: a.from, to: a.to, confirm: true, reason: c.reason.clone() };
                dnsmanage::do_move(&c.state, &c.org, &a.domain, &m, &c.actor.email, "assistant").await
            },
        )
        .confirmed(),
    ]
}

fn build_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "slack_channels",
            "The channels of the organization's Slack workspace, from the Slack connection in Integrations",
            |c: ToolCall, _: Nothing| async move {
                builds::channels(&c.state.records, &c.org, &c.actor.email).await
            },
        ),
        McpTool::read(
            "build_notifications",
            "Where build, store release and deploy messages go, which things are told, and the last messages with whether they arrived",
            |c: ToolCall, _: Nothing| async move { builds::overview(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "set_build_notifications",
            "Choose the Slack channel for build, store release and deploy messages and which things are told. The channel must be one of slack_channels",
            |c: ToolCall, a: BuildNotes| async move {
                let mut now = builds::section(&c.state.records, &c.org).await?;
                now["enabled"] = json!(a.enabled);
                if let Some(id) = a.channel_id {
                    now["channelId"] = json!(id);
                }
                if let Some(id) = a.problem_channel_id {
                    now["problemChannelId"] = json!(id);
                }
                if let Some(events) = a.events {
                    now["events"] = json!(events);
                }
                let saved = builds::save(&c.state.records, &c.org, &c.actor.email, &now).await?;
                Ok(json!({ "settings": saved }))
            },
        ),
        McpTool::write(
            "test_build_notification",
            "Post a test message to the chosen channel",
            |c: ToolCall, _: Nothing| async move {
                builds::test(&c.state.records, &c.org, &c.actor.email).await
            },
        ),
    ]
}

fn dns_tools(net: &Net) -> Vec<McpTool> {
    let (check_net, find_net) = (net.clone(), net.clone());
    vec![
        McpTool::read(
            "dns_seen",
            "Every DNS record with what the internet answered last: matches, differs, missing, behind a proxy or unknown",
            |c: ToolCall, _: Nothing| async move { lookups::last(&c.state.records, &c.org).await },
        )
        .for_members(),
        McpTool::write(
            "check_dns",
            "Ask the internet about every DNS record now",
            move |c: ToolCall, _: Nothing| {
                let net = check_net.clone();
                async move { lookups::check_now(&c.state, &net, &c.org).await }
            },
        )
        .for_members(),
        McpTool::read(
            "find_dns_records",
            "The records a domain answers at the usual names that are not written down yet",
            move |c: ToolCall, a: DomainArgs| {
                let net = find_net.clone();
                async move { lookups::find_now(&c.state, &net, &c.org, &a.domain).await }
            },
        )
        .for_members(),
        McpTool::write(
            "write_down_dns_records",
            "Add found records to the list. Nothing changes at the DNS provider",
            |c: ToolCall, a: WriteDownArgs| async move {
                let found: Vec<Found> = a
                    .records
                    .into_iter()
                    .map(|r| Found { kind: r.kind, name: r.name, value: r.value, ttl: r.ttl, priority: r.priority })
                    .collect();
                lookups::add(&c.state.records, &c.org, &a.domain, &found, &c.actor.email).await
            },
        )
        .for_members(),
    ]
}
