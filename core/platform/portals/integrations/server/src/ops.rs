//! What a portal, a person or an AI client has done through a connection that is not a message: DNS records, a file
//! put into storage, an event counted, tools of an MCP server, a database read, Vobiz applications and numbers, the
//! mail, chat and code a source reads. One door for all: `run` takes the kind of work and its arguments.
//!
//! - Portals ask with `<portal>.connection-requests.created` (`requests_in.rs`); people use the pages of this portal
//!   and the routes under `/connections/{id}/run`; AI clients use the MCP tools. All three come here.
//! - The kind decides the connection when none is named: `dns.*` the default of Domain control, `storage.*` of File
//!   storage, `analytics.*` of Analytics. Connections of data, MCP servers, calling, mail, chat and code are named.
//! - A change (a DNS record, an application, a number) is written to the Deliveries as a "Setup change", so who did
//!   what stays visible. Keys never leave: only what the provider says about its objects does.

use crate::oauth::value_str;
use crate::social_insights;
use crate::store::{self, Conn};
use crate::{
    Integrations, calendar, calls, data, dispatch, dns, live_calls, pages, pickup, vobiz, webmail,
};
use mongodb::bson::Document;
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};

/// The slot whose default connection a kind of work uses, when it names none.
pub fn slot_for(kind: &str) -> Option<&'static str> {
    let family = kind.split('.').next().unwrap_or_default();
    Some(match family {
        "dns" => "domains",
        "storage" => "storage",
        "analytics" => "analytics",
        "mcp" => "mcp-server",
        "data" => "database",
        "vobiz" | "call" => "voice",
        "gmail" | "webmail" => "email",
        "slack" => "chat",
        "github" => "code",
        "sonarqube" => "monitoring",
        "applestats" => "app-store",
        "playstats" => "play-store",
        "voice-agent" => "voice-agent",
        "drive" => "drive",
        "calendar" => "calendar",
        "maps" => "maps",
        "googlebusiness" => "business-profile",
        "appstore" => "app-store",
        "googleplay" => "play-store",
        _ => return None,
    })
}

/// Work that changes something at the provider, and so is written down.
pub fn changes(kind: &str) -> bool {
    matches!(
        kind,
        "dns.save"
            | "dns.delete"
            | "vobiz.app-save"
            | "vobiz.attach"
            | "vobiz.detach"
            | "vobiz.browser-setup"
            | "voice-agent.answer"
            | "mcp.call"
            | "github.workflow-dispatch"
            | "drive.share"
            | "drive.unshare"
            | crate::drive::STORE
            | pages::CHOOSE
            | "googlebusiness.reply"
            | "appstore.availability-set"
            | "appstore.listing-save"
            | "appstore.assets-sync"
            | "appstore.review-submit"
            | "googleplay.listing-save"
            | "googleplay.assets-sync"
    )
}

pub fn text(args: &Value, key: &str) -> String {
    value_str(&args[key]).trim().to_owned()
}

/// The connection a piece of work goes through.
pub async fn connect(
    records: &Records,
    org: &str,
    portal: &str,
    requester: &str,
    id: &str,
    kind: &str,
) -> Result<Document, String> {
    if crate::media::is_media(kind) {
        return crate::media::pick(records, org, portal, requester, id, kind).await;
    }
    let slot =
        slot_for(kind).ok_or_else(|| "Integrations does not know this kind of work.".to_owned())?;
    if id.is_empty() {
        return dispatch::pick(records, org, portal, requester, slot).await;
    }
    dispatch::pick_named(records, org, portal, requester, slot, id).await
}

/// Writes a change down; failing to is not worth failing the work for.
async fn note(
    records: &Records,
    conn: &Conn,
    by: &str,
    kind: &str,
    args: &Value,
    said: &Result<Value, String>,
) {
    let what = match kind {
        "dns.save" => format!(
            "DNS: {} {}",
            text(&args["record"], "type").to_uppercase(),
            text(&args["record"], "name")
        ),
        "dns.delete" => format!("DNS: delete a record of {}", text(args, "domain")),
        pages::CHOOSE => format!("Page {}", text(args, "page")),
        crate::drive::STORE => format!("Copy of {}", text(args, "name")),
        "googlebusiness.reply" => "Answer to a Google review".to_owned(),
        "mcp.call" => format!("Tool {}", text(args, "tool")),
        "github.workflow-dispatch" => format!("Workflow {}", text(args, "workflow")),
        _ if kind.starts_with("appstore.") => {
            format!("App Store: {} of {}", &kind[9..], text(args, "bundleId"))
        }
        _ if kind.starts_with("googleplay.") => {
            format!("Google Play: {} of {}", &kind[11..], text(args, "package"))
        }
        other => other.replace('.', ": "),
    };
    let mut v = Map::new();
    v.insert(
        "summary".into(),
        json!(crate::http::truncate(
            &format!("{what} through {}", conn.name),
            200
        )),
    );
    v.insert("channel".into(), json!("change"));
    v.insert("recipient".into(), json!(text(args, "domain")));
    v.insert("provider".into(), json!(conn.provider.name));
    v.insert("connection".into(), json!(conn.name));
    v.insert("connectionId".into(), json!(conn.id));
    v.insert("requestedBy".into(), json!(by));
    v.insert("sentAt".into(), json!(dispatch::now_iso()));
    match said {
        Ok(_) => v.insert("status".into(), json!("completed")),
        Err(e) => {
            v.insert("error".into(), json!(crate::http::truncate(e, 400)));
            v.insert("status".into(), json!("failed"))
        }
    };
    if let Err(e) = records
        .create(&conn.org, dispatch::MODULE, &v, None, &Actor::person(by))
        .await
    {
        tracing::warn!(org = %conn.org, error = %e.message, "writing a setup change failed");
    }
}

/// Does one piece of work. `portal` is the portal that asked ("integrations" for this portal's own pages); `by` the
/// person, or the portal.
#[allow(clippy::too_many_arguments)]
pub async fn run(
    ext: &Integrations,
    records: &Records,
    org: &str,
    portal: &str,
    by: &str,
    id: &str,
    kind: &str,
    args: &Value,
) -> Result<Value, String> {
    if kind == "call.connections" {
        return live_calls::connections(records, org, portal).await;
    }
    if kind == webmail::ACCOUNTS {
        return webmail::accounts(records, org, portal).await;
    }
    if kind == webmail::SENDERS {
        return webmail::senders(records, org, portal).await;
    }
    if kind == calendar::ACCOUNTS {
        return calendar::accounts(records, org, portal).await;
    }
    if kind.starts_with("social.") {
        let slot = pages::slot(records, org, id, kind).await?;
        let found = dispatch::pick_named(records, org, portal, by, &slot, id).await?;
        return run_on(ext, records, &found, by, kind, args).await;
    }
    // A call ends where it was started, whatever the default is by now.
    let going = match kind {
        "call.end" => Some(live_calls::going(records, org, portal, &text(args, "record")).await?),
        _ => None,
    };
    if let Some((through, call)) = going {
        let found = connect(records, org, portal, by, &through, kind).await?;
        return run_on(ext, records, &found, by, kind, &json!({ "call": call })).await;
    }
    let found = connect(records, org, portal, by, id, kind).await?;
    run_on(ext, records, &found, by, kind, args).await
}

/// Does one piece of work through a connection that was already found (a person of this portal chose it).
pub async fn run_on(
    ext: &Integrations,
    records: &Records,
    found: &Document,
    by: &str,
    kind: &str,
    args: &Value,
) -> Result<Value, String> {
    let slot = crate::routes::slot_of(found);
    let fits = if crate::media::is_media(kind) {
        crate::media::serves(found.get_str("provider").unwrap_or_default(), kind)
    } else if kind.starts_with("social.") {
        pages::does(&slot, kind)
    } else {
        slot_for(kind) == Some(slot.as_str())
    };
    if !fits {
        return Err("This connection cannot do that kind of work.".into());
    }
    let mut conn = store::open(&ext.vault, found)?;
    let mut args = args.clone();
    if crate::media::is_media(kind) && text(&args, "model").is_empty() {
        let (through, model) = crate::ai_defaults::media(&records.db, &conn.org, kind).await?;
        if through == conn.id && !model.is_empty() {
            args["model"] = json!(model);
        }
    }
    let args = &args;
    let before = conn.secrets.clone();
    let seen = conn.clone();
    let said = calls::logged(
        records,
        &seen,
        kind,
        work(ext, records, &mut conn, by, kind, args),
    )
    .await
    .and_then(|v| withhold_keys(&conn, v));
    if conn.secrets != before {
        store::save_secrets(&records.db, &ext.vault, &conn)
            .await
            .map_err(|e| e.to_string())?;
    }
    if changes(kind) && args["dryRun"] != json!(true) {
        note(records, &conn, by, kind, args, &said).await;
    }
    said
}

/// An answer goes to other portals and people: one that holds a key of the connection is never given.
fn withhold_keys(conn: &Conn, said: Value) -> Result<Value, String> {
    let text = said.to_string();
    let leaks = conn
        .secrets
        .values()
        .filter_map(Value::as_str)
        .any(|k| k.len() >= 6 && text.contains(k));
    if leaks {
        Err("The answer held a key of the connection and was withheld.".into())
    } else {
        Ok(said)
    }
}

fn domain(args: &Value) -> Result<String, String> {
    let d = text(args, "domain").to_lowercase();
    if dns::domain_ok(&d) {
        Ok(d)
    } else {
        Err("Write the domain like example.com.".into())
    }
}

fn fields(e: &Map<String, Value>) -> String {
    e.values()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(" ")
}

async fn work(
    ext: &Integrations,
    records: &Records,
    conn: &mut Conn,
    by: &str,
    kind: &str,
    args: &Value,
) -> Result<Value, String> {
    let ctx = &ext.ctx;
    match kind {
        "dns.domains" => Ok(json!({ "domains": dns::domains(ctx, conn).await? })),
        "dns.records" => {
            let d = domain(args)?;
            let all = dns::list(ctx, conn, &d).await?;
            Ok(
                json!({ "domain": d, "records": all.iter().map(dns::Rec::json).collect::<Vec<_>>() }),
            )
        }
        "dns.save" => {
            let d = domain(args)?;
            let rec = dns::parse(&args["record"]).map_err(|e| fields(&e))?;
            if args["dryRun"] == json!(true) {
                let before = dns::list(ctx, conn, &d)
                    .await?
                    .into_iter()
                    .find(|r| !rec.id.is_empty() && r.id == rec.id);
                if !rec.id.is_empty() && before.is_none() {
                    return Err("That record is gone. Read the records again.".into());
                }
                let action = if before.is_some() { "update" } else { "create" };
                return Ok(
                    json!({ "dryRun": true, "domain": d, "action": action, "before": before.map(|b| b.json()), "after": rec.json() }),
                );
            }
            Ok(json!({ "domain": d, "record": dns::save(ctx, conn, &d, &rec).await?.json() }))
        }
        "dns.delete" => {
            let d = domain(args)?;
            if args["dryRun"] == json!(true) {
                let id = text(args, "id");
                let before = dns::list(ctx, conn, &d)
                    .await?
                    .into_iter()
                    .find(|r| r.id == id);
                let before =
                    before.ok_or("That record is already gone. Read the records again.")?;
                return Ok(
                    json!({ "dryRun": true, "domain": d, "action": "delete", "before": before.json() }),
                );
            }
            dns::remove(ctx, conn, &d, &text(args, "id")).await?;
            Ok(json!({ "domain": d, "deleted": true }))
        }
        "storage.upload" => {
            let sent = crate::routes::store_file(
                ext,
                records,
                &conn.org,
                by,
                &conn.id,
                &text(args, "fileId"),
                &text(args, "folder"),
            )
            .await
            .map_err(|e| e.message)?;
            if sent["ok"] == json!(true) {
                Ok(json!({ "url": sent["url"], "path": sent["path"] }))
            } else {
                Err(value_str(&sent["message"]))
            }
        }
        "analytics.track" => crate::analytics::track(ctx, conn, args).await,
        "maps.distance" => crate::maps::distance(ctx, conn, args).await,
        "maps.geocode" => crate::maps::geocode(ctx, conn, args).await,
        _ if crate::google_business::KINDS.contains(&kind) => {
            crate::google_business::work(ctx, conn, kind, args).await
        }
        _ if crate::reads::is_read(kind) => crate::reads::work(ctx, conn, kind, args).await,
        _ if crate::media::is_media(kind) => crate::media::work(ctx, conn, kind, args).await,
        _ if kind.starts_with("mcp.") || kind.starts_with("data.") => {
            data::work(ext, conn, kind, args).await
        }
        _ if kind.starts_with("appstore.") || kind.starts_with("googleplay.") => {
            crate::app_stores::work(ext, records, conn, by, kind, args).await
        }
        "vobiz.browser-token" | "vobiz.presence" => {
            vobiz::agent_work(ext, records, conn, by, kind, args).await
        }
        social_insights::KIND => social_insights::work(ext, records, conn, args).await,
        pages::LIST | pages::CHOOSE => pages::work(ext, records, conn, kind, args).await,
        calendar::EVENTS => calendar::work(ctx, conn, kind, args).await,
        _ if kind.starts_with("webmail.") => webmail::work(ctx, conn, kind, args).await,
        "call.route" => pickup::route(records, conn, args).await,
        "call.end" => live_calls::end(ctx, conn, &text(args, "call")).await,
        _ if kind.starts_with("vobiz.") => vobiz::work(ext, records, conn, kind, args).await,
        _ if kind.starts_with("voice-agent.") => {
            crate::voice_agent::work(&ext.ctx, conn, kind, args).await
        }
        _ => crate::sources::work(ext, conn, kind, args).await,
    }
}
