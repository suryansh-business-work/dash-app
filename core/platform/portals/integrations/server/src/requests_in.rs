//! What a portal asks of a connection (`<portal>.connection-requests.created`): the channels of the Slack workspace, a
//! DNS record, a file for storage, a tool of an MCP server, a source's mail, chat or code. Each request is done once,
//! however often its event comes, and answered with `integrations.connection-answers.created`. The portal checks who
//! may ask; the keys stay here, and only what the provider says of its objects goes back.

use crate::webhooks::{expires, expiry};
use crate::{Integrations, dispatch, ops, store, webmail};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::reactions::source_ref;
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::time::Duration;

pub const REQUESTS: &str = "*.connection-requests.created";
const ANSWER: &str = "integrations.connection-answers.created";
const MODULE: &str = "connection-requests";
/// Requests that were taken on; they forget themselves.
const TAKEN: &str = "_connection_asks";
const KEEP: Duration = Duration::from_secs(24 * 3600);
/// The one who asked gave up waiting by then, and may have asked again.
const STALE_MS: i64 = 35_000;

pub async fn init(db: &mongodb::Database) -> mongodb::error::Result<()> {
    expires(db, TAKEN).await
}

/// Which kinds of work a portal may ask for. The asking portal checks who of its people may ask; this is what the
/// portal may ask at all: Tech works on DNS, Intel reads what it is made to read, a few portals ask for the channels
/// of the chat workspace, Tests and Mobile Apps start workflows, and any portal may store a file or count an event.
pub fn allowed(portal: &str, kind: &str) -> bool {
    match kind {
        "storage.upload" | "analytics.track" => true,
        "slack.channels" => [
            "tech",
            "communications",
            "finance",
            "intel",
            "support",
            "tests",
        ]
        .contains(&portal),
        // Speech and pictures for reels; transcripts for captions, the transcription studio, support's calls and team calls.
        "tts.speak" | "image.generate" => portal == "marketing",
        "stt.transcribe" => ["website", "tech", "support", "admin"].contains(&portal),
        // Workflows of the code host: the end to end and stress runs of Tests, the builds and releases of Mobile Apps.
        "github.workflow-dispatch" => ["tests", "mobile"].contains(&portal),
        // Marketing chooses the Page an account posts as, and looks at a post closely.
        crate::pages::LIST | crate::pages::CHOOSE | crate::social_insights::KIND => {
            portal == "marketing"
        }
        // The note taker posts the notes of a meeting. They are asked for here and not kept as a Slack message.
        "slack.post" => portal == "ai",
        // The note taker joins the meetings of the calendars.
        crate::calendar::ACCOUNTS | crate::calendar::EVENTS => portal == "ai",
        // Uploads keeps copies of its files in the Drive.
        crate::drive::STORE => portal == "uploads",
        // Marketing browses the Drive, shares its files and takes them into the media library.
        k if crate::drive::is_drive(k) => portal == "marketing",
        // Customers reads the reviews of its places and answers them.
        k if crate::google_business::KINDS.contains(&k) => portal == "customers",
        _ => match portal {
            "communications" => kind.starts_with("vobiz."),
            // The CRM's people call from their phone or browser, an AI agent calls leads, and a lead's neighbours are
            // measured by road.
            "crm" if webmail::KINDS.contains(&kind) => true,
            "crm" => matches!(
                kind,
                "call.connections"
                    | "call.route"
                    | "call.end"
                    | "maps.distance"
                    | "maps.geocode"
                    | "vobiz.browser-token"
                    | "vobiz.presence"
                    | "voice-agent.call"
                    | "voice-agent.result"
                    | "voice-agent.answer"
                    | "voice-agent.answered"
            ),
            // Tech works on DNS and on its apps in the stores.
            "tech" => {
                matches!(
                    kind,
                    "dns.domains" | "dns.records" | "dns.save" | "dns.delete"
                ) || STORE_WORK.contains(&kind)
            }
            // Website points an address of a site at this platform; it never deletes what is there.
            "website" => matches!(kind, "dns.domains" | "dns.records" | "dns.save"),
            "intel" => matches!(
                kind,
                "gmail.search"
                    | "slack.history"
                    | "github.repos"
                    | "github.issues"
                    | "github.readme"
                    | "mcp.tools"
                    | "mcp.call"
            ),
            // Analytics reads figures: a GA4 report, store reviews, code quality.
            "analytics" => crate::reads::is_read(kind),
            _ => false,
        },
    }
}

/// What Tech may ask of the app stores (`app_stores.rs`).
pub const STORE_WORK: [&str; 8] = [
    "appstore.readiness",
    "appstore.availability-set",
    "appstore.listing-save",
    "appstore.assets-sync",
    "appstore.review-submit",
    "googleplay.readiness",
    "googleplay.listing-save",
    "googleplay.assets-sync",
];

pub fn is_request(ev: &Envelope) -> bool {
    ev.kind == format!("{}.{MODULE}.created", ev.source) && ev.source != "integrations"
}

/// True for the first event of a request.
async fn taken(records: &Records, org: &str, source: &str) -> Result<bool, String> {
    let row = doc! { "_id": format!("{org}:{source}"), "org": org, "expireAt": expiry(KEEP) };
    match records
        .db
        .collection::<Document>(TAKEN)
        .insert_one(row)
        .await
    {
        Ok(_) => Ok(true),
        Err(e) if store::duplicate(&e) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

async fn run(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
    values: &serde_json::Map<String, Value>,
) -> Result<Value, String> {
    if dispatch::age_ms(ev) > STALE_MS {
        return Err("The request waited too long and was not done. Try again.".into());
    }
    let text = |k: &str| {
        values
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let (kind, id) = (text("kind"), text("connection"));
    let args = values.get("args").cloned().unwrap_or(Value::Null);
    let by = if ev.actor.is_empty() {
        ev.source.clone()
    } else {
        ev.actor.clone()
    };
    if !allowed(&ev.source, &kind) {
        return Err(format!("{} may not ask for this kind of work.", ev.source));
    }
    let _turn = ext.asking.clone().acquire_owned().await;
    ops::run(ext, records, &ev.org_id, &ev.source, &by, &id, &kind, &args).await
}

pub async fn on_request(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
) -> Result<(), String> {
    if !is_request(ev) {
        return Ok(());
    }
    let Some(values) = dispatch::queued(ev) else {
        return Ok(());
    };
    let source = source_ref(ev).ok_or("the event has no record id")?;
    if !taken(records, &ev.org_id, &source).await? {
        return Ok(());
    }
    let kind = values
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    // `secret`: what a connection said is for the one who asked, not for every portal that hears events.
    let back = match run(ext, records, ev, &values).await {
        Ok(data) => json!({ "kind": kind, "status": "completed", "data": data, "secret": true }),
        Err(e) => {
            json!({ "kind": kind, "status": "failed", "error": crate::http::truncate(&e, 300), "secret": true })
        }
    };
    dispatch::reply(records, ev, ANSWER, &source, "Connection answer", back).await
}
