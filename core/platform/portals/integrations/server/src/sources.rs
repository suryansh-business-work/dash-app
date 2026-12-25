//! What the mail, chat and code connections let others read (and, for code, start: a workflow of the CI): the channels of a Slack workspace (for pickers), a Slack
//! channel's history, Gmail searches, GitHub repositories, issues and readmes. Every answer is plain data for a portal
//! that builds on it (Intel's sources, Tech's channel picker); nothing is stored here.

use crate::Integrations;
use crate::http::{Ctx, json_or_error, truncate};
use crate::oauth::{self, value_str};
use crate::store::Conn;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long the channels of a workspace are kept, so a page that opens twice asks Slack once.
const KEPT: Duration = Duration::from_secs(60);
/// Mails a search returns at most.
const MAILS: usize = 20;
const TEXT: usize = 4000;
/// Gmail search words and GitHub names stay short.
const WORDS: usize = 200;

type Kept = Mutex<HashMap<String, (Instant, Value)>>;

fn cache() -> &'static Kept {
    static C: OnceLock<Kept> = OnceLock::new();
    C.get_or_init(Mutex::default)
}

fn want(conn: &Conn, provider: &str, what: &str) -> Result<(), String> {
    if conn.provider.id == provider {
        Ok(())
    } else {
        Err(format!("{what} needs a {provider} connection."))
    }
}

/// The channels of the workspace, as a picker needs them.
async fn channels(ctx: &Ctx, conn: &Conn) -> Result<Value, String> {
    let key = format!("{}|{}", conn.org, conn.id);
    if let Some((at, v)) = cache().lock().map_err(|e| e.to_string())?.get(&key)
        && at.elapsed() < KEPT
    {
        return Ok(v.clone());
    }
    let ws = crate::slack_work::run(ctx, conn, "workspace", &json!({})).await?;
    let list: Vec<Value> = ws["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| json!({ "id": c["id"], "name": c["name"], "private": c["private"], "member": c["joined"] }))
        .collect();
    let out = json!({
        "team": ws["team"], "defaultChannel": ws["defaultChannel"], "channels": list, "more": ws["more"],
    });
    cache()
        .lock()
        .map_err(|e| e.to_string())?
        .insert(key, (Instant::now(), out.clone()));
    Ok(out)
}

fn word(args: &Value, key: &str) -> Result<String, String> {
    let v = value_str(&args[key]).trim().to_owned();
    if v.chars().count() > WORDS {
        return Err(format!("Use at most {WORDS} characters for {key}."));
    }
    Ok(v)
}

/// Gmail: mails that fit a search, read like the mailbox does. Needs the setting that lets Integrations read mail.
async fn gmail(ext: &Integrations, conn: &mut Conn, args: &Value) -> Result<Value, String> {
    want(conn, "gmail", "Searching mail")?;
    if !crate::mailbox::on(conn) {
        return Err("Turn on reading mail for this connection first.".into());
    }
    let q = word(args, "query")?;
    let most = args["limit"]
        .as_u64()
        .map_or(10, |n| n as usize)
        .clamp(1, MAILS);
    let (token, _) = oauth::access_token(&ext.ctx, conn).await?;
    let ids = crate::mailbox::search(&ext.ctx, &token, &q, most).await?;
    let mut items = Vec::new();
    for id in ids {
        if let Some(m) = crate::mailbox::read(&ext.ctx, conn, &token, &id).await? {
            items.push(json!({
                "id": id, "thread": m.thread, "subject": truncate(&m.subject, 300), "from": m.from.1, "name": m.from.0,
                "to": m.to, "at": m.at, "text": truncate(&m.text, TEXT), "files": m.files.len(),
                "automated": m.automated,
            }));
        }
    }
    Ok(json!({ "items": items }))
}

fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

async fn github_get(ctx: &Ctx, conn: &Conn, path: &str, raw: bool) -> Result<Value, String> {
    let accept = if raw {
        "application/vnd.github.raw+json"
    } else {
        "application/vnd.github+json"
    };
    let res = ctx
        .http
        .get(ctx.url(&format!("https://api.github.com{path}")))
        .bearer_auth(conn.secret("token"))
        .header("accept", accept)
        .header("x-github-api-version", "2026-03-10")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if raw {
        let status = res.status();
        let body = res.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("GitHub: {status}"));
        }
        return Ok(json!(body));
    }
    json_or_error(res).await.map_err(|e| format!("GitHub: {e}"))
}

fn repo_of(conn: &Conn, args: &Value) -> Result<(String, String), String> {
    let owner = {
        let o = word(args, "owner")?;
        if o.is_empty() { conn.cfg("owner") } else { o }
    };
    let repo = word(args, "repo")?;
    if !name_ok(&owner) || !name_ok(&repo) {
        return Err("Write the owner and the repository like dashapp-cloud and platform.".into());
    }
    Ok((owner, repo))
}

async fn github(ctx: &Ctx, conn: &Conn, kind: &str, args: &Value) -> Result<Value, String> {
    want(conn, "github", "GitHub reading")?;
    match kind {
        "github.repos" => {
            let owner = conn.cfg("owner");
            let path = if owner.is_empty() {
                "/user/repos?per_page=50&sort=updated".to_owned()
            } else if name_ok(&owner) {
                format!("/users/{owner}/repos?per_page=50&sort=updated")
            } else {
                return Err("The owner of this connection is not a valid name.".into());
            };
            let v = github_get(ctx, conn, &path, false).await?;
            let items: Vec<Value> = v
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| {
                    json!({
                        "name": r["name"], "fullName": r["full_name"], "private": r["private"],
                        "description": r["description"], "updatedAt": r["updated_at"], "url": r["html_url"],
                    })
                })
                .collect();
            Ok(json!({ "items": items }))
        }
        "github.issues" => {
            let (owner, repo) = repo_of(conn, args)?;
            let state = match value_str(&args["state"]).as_str() {
                "closed" => "closed",
                "all" => "all",
                _ => "open",
            };
            let path = format!("/repos/{owner}/{repo}/issues?state={state}&per_page=50");
            let v = github_get(ctx, conn, &path, false).await?;
            let items: Vec<Value> = v
                .as_array()
                .into_iter()
                .flatten()
                .map(|i| {
                    json!({
                        "number": i["number"], "title": i["title"], "state": i["state"], "pull": i["pull_request"].is_object(),
                        "author": i["user"]["login"], "body": truncate(&value_str(&i["body"]), TEXT),
                        "updatedAt": i["updated_at"], "url": i["html_url"],
                    })
                })
                .collect();
            Ok(json!({ "items": items }))
        }
        _ => {
            let (owner, repo) = repo_of(conn, args)?;
            let text =
                github_get(ctx, conn, &format!("/repos/{owner}/{repo}/readme"), true).await?;
            Ok(json!({ "text": truncate(&value_str(&text), 20_000) }))
        }
    }
}

fn ref_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

/// The inputs a workflow takes, as GitHub wants them: text by name, at most 25.
fn workflow_inputs(args: &Value) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    let Some(given) = args["inputs"].as_object() else {
        return Ok(Value::Object(out));
    };
    if given.len() > 25 {
        return Err("A workflow takes at most 25 inputs.".into());
    }
    for (name, value) in given {
        let text = value_str(value);
        if !name_ok(name) || text.chars().count() > 1000 {
            return Err(format!("The input {} is not valid.", truncate(name, 40)));
        }
        out.insert(name.clone(), json!(text));
    }
    Ok(Value::Object(out))
}

/// Starts a workflow of a repository (`workflow_dispatch`). GitHub answers 204 and says nothing of the run.
async fn workflow_dispatch(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    want(conn, "github", "Starting a workflow")?;
    let (owner, repo) = repo_of(conn, args)?;
    let workflow = word(args, "workflow")?;
    let branch = word(args, "ref")?;
    if !name_ok(&workflow) {
        return Err("Write the workflow's file name, like e2e.yml.".into());
    }
    if !ref_ok(&branch) {
        return Err("Write the branch or tag to run on, like main.".into());
    }
    let inputs = workflow_inputs(args)?;
    let res = ctx
        .http
        .post(ctx.url(&format!(
            "https://api.github.com/repos/{owner}/{repo}/actions/workflows/{workflow}/dispatches"
        )))
        .bearer_auth(conn.secret("token"))
        .header("accept", "application/vnd.github+json")
        .header("x-github-api-version", "2026-03-10")
        .json(&json!({ "ref": branch, "inputs": inputs }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    json_or_error(res)
        .await
        .map_err(|e| format!("GitHub: {e}"))?;
    Ok(
        json!({ "dispatched": true, "repository": format!("{owner}/{repo}"), "workflow": workflow, "ref": branch }),
    )
}

/// Does one reading of mail, chat or code.
pub async fn work(
    ext: &Integrations,
    conn: &mut Conn,
    kind: &str,
    args: &Value,
) -> Result<Value, String> {
    let ctx = &ext.ctx;
    match kind {
        "slack.channels" => {
            want(conn, "slack", "The channel list")?;
            channels(ctx, conn).await
        }
        "slack.history" => {
            want(conn, "slack", "Reading a channel")?;
            crate::slack_work::run(ctx, conn, "history", args).await
        }
        "slack.post" => {
            want(conn, "slack", "Posting to a channel")?;
            let part = |k: &str| args[k].as_str().unwrap_or_default().trim().to_owned();
            let (to, title) = (part("channel"), part("title"));
            let options = crate::adapters::Options {
                link: part("link"),
                ..Default::default()
            };
            let sent = crate::slack::send(ctx, conn, &to, &title, &part("text"), &options).await?;
            Ok(json!({ "link": sent.link, "reference": sent.reference }))
        }
        "gmail.search" => gmail(ext, conn, args).await,
        "github.repos" | "github.issues" | "github.readme" => github(ctx, conn, kind, args).await,
        "github.workflow-dispatch" => workflow_dispatch(ctx, conn, args).await,
        _ if crate::drive::is_drive(kind) => crate::drive::work(ctx, conn, kind, args).await,
        _ => Err("Integrations does not know this kind of work.".into()),
    }
}
