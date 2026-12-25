//! The shared building blocks (README "Shared building blocks"), through a CRM-like portal whose extension turns
//! every one of them on: background jobs, live push, schedules and MCP confirmation here; the others in
//! `blocks_data.rs` and `blocks_send.rs`.

use super::{Harness, member_event, org_event};
use crate::ai::PromptDef;
use crate::error::ApiError;
use crate::extension::{Extension, Hooks};
use crate::jobs::{JobCtx, JobKind, NewJob, Step};
use crate::links::PublicPage;
use crate::mail::MailOutbox;
use crate::mcp::McpTool;
use crate::media::MediaSpec;
use crate::ratelimit::Limit;
use crate::schedule::Schedule;
use crate::sender::{SendPolicy, SenderKind};
use axum::body::Body;
use axum::http::{Method, StatusCode};
use http_body_util::BodyExt;
use mongodb::bson::{Document, doc};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// A CRM with leads (located, with image groups), an outbox of mails and owned notes.
pub(super) const BLOCKS: &str = r#"{
  "id": "crm", "name": "CRM", "description": "Sales.",
  "modules": [{
    "id": "leads", "name": "Leads", "singular": "Lead", "description": "Leads.", "titleField": "name",
    "defaultSort": { "field": "createdAt", "dir": "desc" },
    "fields": [
      { "key": "name", "label": "Name", "type": "text", "required": true, "list": true, "search": true },
      { "key": "city", "label": "City", "type": "select", "filter": true,
        "options": [{ "value": "lko", "label": "Lucknow" }, { "value": "del", "label": "Delhi" }] },
      { "key": "score", "label": "Score", "type": "number" },
      { "key": "tags", "label": "Tags", "type": "tags" }
    ]
  }, {
    "id": "mails", "name": "Mails", "singular": "Mail", "description": "Outbox.", "titleField": "subject",
    "writes": "extension", "defaultSort": { "field": "createdAt", "dir": "desc" },
    "fields": [
      { "key": "recipient", "label": "Recipient", "type": "text", "required": true, "list": true },
      { "key": "subject", "label": "Subject", "type": "text", "required": true, "list": true },
      { "key": "body", "label": "Body", "type": "longtext" },
      { "key": "channel", "label": "Channel", "type": "select", "required": true, "options": [{ "value": "email", "label": "Email" }] },
      { "key": "status", "label": "Status", "type": "select", "required": true,
        "options": [{ "value": "queued", "label": "Queued" }, { "value": "sent", "label": "Sent" }] }
    ]
  }, {
    "id": "notes", "name": "Notes", "singular": "Note", "description": "Private notes.", "titleField": "title",
    "owner": "author", "defaultSort": { "field": "createdAt", "dir": "desc" },
    "fields": [
      { "key": "title", "label": "Title", "type": "text", "required": true, "list": true },
      { "key": "author", "label": "Author", "type": "email", "required": true }
    ]
  }],
  "kpis": [{ "id": "leads", "label": "Leads", "module": "leads", "kind": "count", "format": "number", "hint": "All", "featured": true }],
  "widgets": [],
  "sections": [{ "id": "overview", "label": "Overview", "kind": "overview" },
               { "id": "leads", "label": "Leads", "kind": "module", "module": "leads" },
               { "id": "mails", "label": "Mails", "kind": "module", "module": "mails" },
               { "id": "notes", "label": "Notes", "kind": "module", "module": "notes" }]
}"#;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

/// Turns every building block on.
pub(super) struct Blocks;

impl Extension for Blocks {
    fn lookups(&self) -> bool {
        true
    }

    fn jobs(self: Arc<Self>) -> Vec<JobKind> {
        vec![
            // Counts to params.total, one item per step; fails at params.failAt.
            JobKind::new("count-up", |ctx: JobCtx| async move {
                let n = ctx.cursor.as_ref().and_then(Value::as_u64).unwrap_or(0);
                let total = ctx.params["total"].as_u64().unwrap_or(3);
                if ctx.params["failAt"].as_u64() == Some(n) {
                    return Err("Step blew up.".to_owned());
                }
                let step = if n + 1 >= total {
                    Step::done().result(json!({ "counted": total }))
                } else {
                    Step::more(json!(n + 1))
                };
                let step = if n == 1 {
                    step.failure(format!("item-{n}"), "No email found.")
                } else {
                    step.succeeded(1)
                };
                Ok(step.stat("found", 2).total(total))
            })
            .max_running_per_person(2),
            JobKind::manual("import").shared(),
        ]
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![Schedule::every(
            "crm.tick",
            Duration::from_secs(3600),
            |records| async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                records
                    .db
                    .collection::<Document>("ticks")
                    .insert_one(doc! { "at": mongodb::bson::DateTime::now() })
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(())
            },
        )]
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        vec![
            PromptDef::system(
                "score.system",
                "Scoring rules",
                "You score leads from 0 to 10.",
            )
            .describe("How a lead is scored."),
            PromptDef::user("score.user", "Score a lead", "Score {{lead}} in {{city}}.")
                .require(&["lead"]),
        ]
    }

    fn mail_outbox(&self) -> Option<MailOutbox> {
        Some(
            MailOutbox::new("mails", "recipient", "subject", "body")
                .set("channel", "email")
                .set("status", "queued"),
        )
    }

    fn geo_modules(&self) -> Vec<String> {
        vec!["leads".into()]
    }

    fn senders(self: Arc<Self>) -> Vec<SenderKind> {
        vec![
            SenderKind::new("broadcast", |records, out| async move {
                if out.payload["fail"] == json!(true) {
                    return Err("Not a WhatsApp number.".to_owned());
                }
                records
                    .db
                    .collection::<Document>("delivered")
                    .insert_one(doc! { "key": &out.key, "batch": &out.batch, "attempt": i64::from(out.attempt) })
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(())
            })
            .defaults(SendPolicy {
                daily_cap: 2,
                ..SendPolicy::default()
            }),
        ]
    }

    fn public_pages(self: Arc<Self>) -> Vec<PublicPage> {
        vec![
            PublicPage::new("survey", |ctx| async move {
                Ok(json!({ "subject": ctx.link.subject, "data": ctx.data }))
            })
            .on_submit(|ctx, body| async move {
                if body["bad"] == json!(true) {
                    return Err(ApiError::bad_request("Answer every question."));
                }
                ctx.records
                    .db
                    .collection::<Document>("answers")
                    .insert_one(doc! { "subject": &ctx.link.subject, "body": body.to_string() })
                    .await?;
                Ok(json!({ "thanks": true }))
            })
            .limit(Limit::per_minute(5, 100)),
        ]
    }

    fn media(&self) -> Vec<MediaSpec> {
        vec![
            MediaSpec::new("leads")
                .group("logo", "Logo", 1)
                .group("image", "Images", 3)
                .max_size_mb(1),
        ]
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        vec![
            McpTool::write(
                "move_lead",
                "Move a lead to another type.",
                |_call, _a: NoArgs| async { Ok(json!({ "moved": true })) },
            )
            .confirmed(),
        ]
    }
}

pub(super) const ASHA: &str = "asha@acme.com";
pub(super) const RAVI: &str = "ravi@acme.com";
pub(super) const BOSS: &str = "boss@acme.com";
/// A member of acme without the CRM.
pub(super) const OUTSIDER: &str = "out@acme.com";

/// A signed-in person with a name.
pub(super) fn sso_named(email: &str, name: &str, admin: bool) -> String {
    let now = jsonwebtoken::get_current_timestamp();
    crate::testing::token(json!({
        "sub": email, "email": email, "name": name, "adm": admin,
        "iss": crate::auth::ISSUER, "aud": crate::auth::AUDIENCE, "iat": now, "exp": now + 600
    }))
}

/// The portal with organization acme: Asha and Ravi (members with the CRM), Boss (admin), Outsider (no CRM).
pub(super) async fn harness() -> Harness {
    let h = Harness::with_ext(BLOCKS, true, true, Some(Arc::new(Blocks))).await;
    h.send(org_event("acme", 1, "Acme")).await;
    for (email, role, portals) in [
        (ASHA, "member", vec!["crm"]),
        (RAVI, "member", vec!["crm"]),
        (BOSS, "admin", vec![]),
        (OUTSIDER, "member", vec!["hr"]),
    ] {
        h.send(member_event("acme", email, role, &portals, 1)).await;
    }
    h
}

pub(super) fn cookie(email: &str) -> String {
    let name = email.split('@').next().unwrap_or_default();
    let mut c = name.chars();
    let name = c
        .next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default();
    sso_named(email, &name, false)
}

/// A server-sent event stream being read.
pub(super) struct Stream {
    body: Body,
    buf: String,
}

impl Stream {
    pub(super) async fn open(h: &Harness, path: &str, who: &str) -> (StatusCode, Option<Self>) {
        let res = h
            .raw(Method::GET, path, Body::empty(), None, Some(&cookie(who)))
            .await;
        let status = res.status();
        if status != StatusCode::OK {
            return (status, None);
        }
        (status, Some(Self::of(res)))
    }

    pub(super) fn of(res: axum::response::Response) -> Self {
        assert_eq!(
            res.headers()["content-type"].to_str().unwrap(),
            "text/event-stream"
        );
        Self {
            body: res.into_body(),
            buf: String::new(),
        }
    }

    /// Does the server end the stream? Waits for it.
    pub(super) async fn over(&mut self) -> bool {
        let end = tokio::time::timeout(Duration::from_secs(30), self.body.frame()).await;
        matches!(end, Ok(None))
    }

    /// The next event `(name, data)`, or None when none comes within a second.
    pub(super) async fn next(&mut self) -> Option<(String, Value)> {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..end + 2).collect();
                let mut name = String::from("message");
                let mut data = String::new();
                for line in block.lines() {
                    if let Some(v) = line.strip_prefix("event:") {
                        name = v.trim().to_owned();
                    } else if let Some(v) = line.strip_prefix("data:") {
                        data.push_str(v.trim_start());
                    }
                }
                if data.is_empty() {
                    continue; // a keep-alive comment
                }
                return Some((name, serde_json::from_str(&data).unwrap_or(Value::Null)));
            }
            match tokio::time::timeout(Duration::from_secs(1), self.body.frame()).await {
                Ok(Some(Ok(frame))) => {
                    if let Ok(bytes) = frame.into_data() {
                        self.buf.push_str(&String::from_utf8_lossy(&bytes));
                    }
                }
                _ => return None,
            }
        }
    }

    /// Events until none comes for a second.
    pub(super) async fn drain(&mut self) -> Vec<(String, Value)> {
        let mut all = Vec::new();
        while let Some(e) = self.next().await {
            all.push(e);
        }
        all
    }
}

/// Jobs run in steps, report progress (counts, stats, failures, percent), and are listed, cancelled, retried and
/// dismissed through the API with the visibility rules (own jobs, shared kinds, admins all).
#[tokio::test]
async fn background_jobs_run_and_are_managed_per_organization() {
    let h = harness().await;
    let jobs = h.records.jobs();
    let job = jobs
        .start(
            "acme",
            NewJob::new("count-up", "Count to three", ASHA)
                .params(json!({ "total": 3 }))
                .url("/leads"),
        )
        .await
        .unwrap();
    assert_eq!((job.status.as_str(), job.percent), ("running", None));
    assert_eq!(h.run_jobs().await, 3);
    let done = jobs.get("acme", &job.id).await.unwrap().unwrap();
    assert_eq!(done.status, "completed");
    assert_eq!((done.total, done.succeeded, done.failed), (3, 2, 1));
    assert_eq!(done.percent, Some(1.0));
    assert_eq!(done.stats["found"], json!(6));
    assert_eq!(
        done.failures,
        vec![json!({ "id": "item-1", "message": "No email found." })]
    );
    assert_eq!(done.result, json!({ "counted": 3 }));
    assert!(done.finished_at.is_some());

    // A failing step fails the job with its message.
    let bad = jobs
        .start(
            "acme",
            NewJob::new("count-up", "Fails", RAVI).params(json!({ "total": 5, "failAt": 1 })),
        )
        .await
        .unwrap();
    h.run_jobs().await;
    let bad = jobs.get("acme", &bad.id).await.unwrap().unwrap();
    assert_eq!(
        (bad.status.as_str(), bad.error_message.as_str()),
        ("failed", "Step blew up.")
    );

    // At most two running per person.
    for _ in 0..2 {
        jobs.start("acme", NewJob::new("count-up", "Slow", ASHA))
            .await
            .unwrap();
    }
    let err = jobs
        .start("acme", NewJob::new("count-up", "Third", ASHA))
        .await
        .unwrap_err();
    assert_eq!(err.status, StatusCode::TOO_MANY_REQUESTS);
    let shared = jobs
        .start("acme", NewJob::new("import", "Import sheet", BOSS))
        .await
        .unwrap();

    // Asha sees her jobs and the shared kind; Ravi his and the shared; Boss everything.
    let list = |who: &str, q: &str| {
        let path = format!("/api/o/acme/jobs{q}");
        let c = cookie(who);
        let h = &h;
        async move { h.call(Method::GET, &path, None, Some(&c)).await }
    };
    let (s, mine) = list(ASHA, "").await;
    assert_eq!(s, StatusCode::OK, "{mine}");
    assert_eq!(mine["total"], 4);
    assert_eq!(list(RAVI, "").await.1["total"], 2);
    assert_eq!(list(BOSS, "").await.1["total"], 5);
    assert_eq!(list(BOSS, "?mine=1").await.1["total"], 1);
    assert_eq!(list(ASHA, "?status=running").await.1["total"], 3);
    assert_eq!(
        list(ASHA, "?kind=import").await.1["items"][0]["id"],
        json!(shared.id)
    );
    assert_eq!(list(ASHA, "?status=nope").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(list(OUTSIDER, "").await.0, StatusCode::FORBIDDEN);
    let (_, first) = list(ASHA, "?kind=count-up&status=running").await;
    let running = first["items"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(first["items"][0]["mine"], json!(true));
    assert_eq!(first["items"][0]["canCancel"], json!(true));

    // Ravi cannot see Asha's job; the shared one he can see but not cancel.
    let path = |id: &str, action: &str| format!("/api/o/acme/jobs/{id}{action}");
    let (s, _) = h
        .call(Method::GET, &path(&running, ""), None, Some(&cookie(RAVI)))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = h
        .call(
            Method::POST,
            &path(&shared.id, "/cancel"),
            None,
            Some(&cookie(RAVI)),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Cancel, retry, dismiss.
    let (s, cancelled) = h
        .call(
            Method::POST,
            &path(&running, "/cancel"),
            None,
            Some(&cookie(ASHA)),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{cancelled}");
    assert_eq!(cancelled["status"], "cancelled");
    let (s, _) = h
        .call(
            Method::POST,
            &path(&running, "/cancel"),
            None,
            Some(&cookie(ASHA)),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, retried) = h
        .call(
            Method::POST,
            &path(&running, "/retry"),
            None,
            Some(&cookie(ASHA)),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{retried}");
    assert_eq!(retried["retryOf"], json!(running));
    assert_eq!(retried["status"], "running");
    let (s, _) = h
        .call(
            Method::POST,
            &path(&shared.id, "/retry"),
            None,
            Some(&cookie(BOSS)),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "still running");
    let (s, _) = h
        .call(
            Method::POST,
            &path(&job.id, "/dismiss"),
            None,
            Some(&cookie(ASHA)),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(list(ASHA, "?status=completed").await.1["total"], 0);
    assert_eq!(
        list(ASHA, "?status=completed&dismissed=1").await.1["total"],
        1
    );
    let (_, n) = h
        .call(
            Method::POST,
            "/api/o/acme/jobs/dismiss-finished",
            None,
            Some(&cookie(ASHA)),
        )
        .await;
    assert_eq!(n["dismissed"], 1, "the cancelled one");

    // A manual job is reported by the extension.
    let report = jobs
        .report("acme", &shared.id, Step::progress().succeeded(5).total(10))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(report.percent, Some(0.5));
    jobs.report("acme", &shared.id, Step::done().succeeded(5))
        .await
        .unwrap();
    assert_eq!(
        jobs.get("acme", &shared.id).await.unwrap().unwrap().status,
        "completed"
    );
    assert!(
        jobs.report("acme", &shared.id, Step::progress())
            .await
            .unwrap()
            .is_none(),
        "a finished job takes no more reports"
    );
    h.drop().await;
}

/// The live stream: `ready` first, then record changes and job progress for whoever may see them; at most eight
/// streams per person.
#[tokio::test]
async fn live_stream_pushes_records_and_jobs_to_whoever_may_see_them() {
    let h = harness().await;
    let (s, asha) = Stream::open(&h, "/api/o/acme/live", ASHA).await;
    assert_eq!(s, StatusCode::OK);
    let mut asha = asha.unwrap();
    let (_, ravi) = Stream::open(&h, "/api/o/acme/live", RAVI).await;
    let mut ravi = ravi.unwrap();
    let (name, ready) = asha.next().await.unwrap();
    assert_eq!(
        (name.as_str(), ready["org"].as_str()),
        ("ready", Some("acme"))
    );
    assert_eq!(ravi.next().await.unwrap().0, "ready");
    assert_eq!(
        Stream::open(&h, "/api/o/acme/live", OUTSIDER).await.0,
        StatusCode::FORBIDDEN
    );

    // A lead (everyone sees it) and Asha's private note (only she and admins).
    let (_, lead) = h
        .call(
            Method::POST,
            "/api/o/acme/m/leads",
            Some(json!({ "values": { "name": "Cafe Blue" } })),
            Some(&cookie(ASHA)),
        )
        .await;
    h.call(
        Method::POST,
        "/api/o/acme/m/notes",
        Some(json!({ "values": { "title": "Mine", "author": ASHA } })),
        Some(&cookie(ASHA)),
    )
    .await;
    let job = h
        .records
        .jobs()
        .start(
            "acme",
            NewJob::new("count-up", "Count", ASHA).params(json!({ "total": 1 })),
        )
        .await
        .unwrap();
    h.run_jobs().await;
    let seen = asha.drain().await;
    let names: Vec<&str> = seen.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["record", "record", "job", "job"], "{seen:?}");
    assert_eq!(
        seen[0].1,
        json!({ "module": "leads", "id": lead["id"], "action": "created", "version": 1, "by": ASHA })
    );
    assert_eq!(seen[1].1["module"], "notes");
    assert_eq!(seen[2].1["id"], json!(job.id));
    assert_eq!(seen[2].1["mine"], json!(true));
    assert_eq!(seen[3].1["status"], "completed");
    let theirs: Vec<String> = ravi
        .drain()
        .await
        .into_iter()
        .map(|(n, d)| format!("{n}:{}", d["module"]))
        .collect();
    assert_eq!(
        theirs,
        vec!["record:\"leads\""],
        "Ravi sees neither Asha's note nor her job"
    );

    // The extension's own events, to whom it names.
    h.records
        .live()
        .publish(
            "acme",
            "call",
            json!({ "lead": lead["id"] }),
            crate::live::Audience::people([RAVI]),
        )
        .await;
    assert_eq!(ravi.next().await.unwrap().0, "crm.call");
    assert!(asha.next().await.is_none());

    // Eight streams per person.
    let mut open = Vec::new();
    for _ in 0..7 {
        let (s, st) = Stream::open(&h, "/api/o/acme/live", ASHA).await;
        assert_eq!(s, StatusCode::OK);
        open.push(st);
    }
    assert_eq!(
        Stream::open(&h, "/api/o/acme/live", ASHA).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    drop(open);
    assert_eq!(
        Stream::open(&h, "/api/o/acme/live", ASHA).await.0,
        StatusCode::OK
    );
    h.drop().await;
}

/// A schedule runs when due, once, even when two runners race for it; then waits its interval.
#[tokio::test]
async fn schedules_run_once_per_tick() {
    let h = harness().await;
    let (a, b) = tokio::join!(h.run_schedules(), h.run_schedules());
    let mut ran: Vec<String> = a.into_iter().chain(b).collect();
    ran.sort();
    assert_eq!(ran, vec!["crm.tick", "engine.sending"]);
    let ticks = h.records.db.collection::<Document>("ticks");
    assert_eq!(ticks.count_documents(doc! {}).await.unwrap(), 1);
    // The engine's own queue runs every ten seconds, so a slow run may meet it again; the hourly one it must not.
    assert!(
        !h.run_schedules().await.contains(&"crm.tick".to_string()),
        "not due again for an hour"
    );
    crate::schedule::due_now(&h.records, "crm.tick")
        .await
        .unwrap();
    assert!(h.run_schedules().await.contains(&"crm.tick".to_string()));
    assert_eq!(ticks.count_documents(doc! {}).await.unwrap(), 2);
    // Tech asks for a run: only the portal it names, and only Tech.
    let asks = |from: &str, portal: &str| {
        let data = json!({ "id": "x", "title": "", "values": { "portal": portal, "job": "crm.tick" }, "changed": [], "source": null });
        crate::events::Envelope::new(crate::schedule::RUN, from, "acme", "root@x", 0, data)
    };
    for quiet in [asks("hr", "crm"), asks("tech", "hr")] {
        h.send(quiet).await;
    }
    assert!(!h.run_schedules().await.contains(&"crm.tick".to_string()));
    h.send(asks("tech", "crm")).await;
    assert!(h.run_schedules().await.contains(&"crm.tick".to_string()));
    let row = h
        .records
        .db
        .collection::<Document>(crate::schedule::SCHEDULES)
        .find_one(doc! { "_id": "crm.tick" })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.get_i64("runs").unwrap(), 3);
    assert!(
        row.get_datetime("nextAt").unwrap().timestamp_millis()
            > mongodb::bson::DateTime::now().timestamp_millis() + 3_000_000
    );
    h.drop().await;
}

/// MCP: the engine's job tools sit next to the extension's; a confirmed tool refuses without `confirm: true`.
#[tokio::test]
async fn mcp_job_tools_and_confirmation() {
    let h = harness().await;
    let job = h
        .records
        .jobs()
        .start("acme", NewJob::new("count-up", "Count", ASHA))
        .await
        .unwrap();
    let mut mcp = h.mcp().await;
    let tools = mcp.tools().await;
    let tool = |name: &str| tools.iter().find(|t| t["name"] == name).cloned();
    for name in crate::jobs::MCP_TOOLS {
        assert!(tool(name).is_some(), "{name}");
    }
    let mv = tool("move_lead").unwrap();
    assert_eq!(
        mv["inputSchema"]["properties"]["confirm"]["type"],
        "boolean"
    );
    assert!(
        mv["inputSchema"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("confirm"))
    );
    let status = mcp
        .call("get_job_status", json!({ "org": "acme", "id": job.id }))
        .await
        .unwrap();
    assert_eq!(status["status"], "running");
    let listed = mcp
        .call("list_jobs", json!({ "org": "acme" }))
        .await
        .unwrap();
    assert_eq!(listed["total"], 1);
    let refused = mcp
        .call(
            "cancel_job",
            json!({ "org": "acme", "id": job.id, "reason": "Stop it now" }),
        )
        .await
        .unwrap_err();
    assert!(refused.contains("confirm: true"), "{refused}");
    let refused = mcp
        .call(
            "move_lead",
            json!({ "org": "acme", "reason": "Wrong type", "confirm": false }),
        )
        .await
        .unwrap_err();
    assert!(refused.contains("ask them"), "{refused}");
    let cancelled = mcp
        .call(
            "cancel_job",
            json!({ "org": "acme", "id": job.id, "reason": "Stop it now", "confirm": true }),
        )
        .await
        .unwrap();
    assert_eq!(cancelled["status"], "cancelled");
    let moved = mcp
        .call(
            "move_lead",
            json!({ "org": "acme", "reason": "Wrong type", "confirm": true }),
        )
        .await
        .unwrap();
    assert_eq!(moved["moved"], json!(true));
    let described = mcp.call("describe_portal", json!({})).await.unwrap();
    let mv = described["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "move_lead")
        .unwrap();
    assert_eq!(mv["confirm"], json!(true));
    h.drop().await;
}

/// A bad building block stops the portal at startup with a message naming it.
#[test]
fn bad_building_blocks_stop_the_portal() {
    struct Bad(&'static str);
    impl Extension for Bad {
        fn geo_modules(&self) -> Vec<String> {
            if self.0 == "geo" {
                vec!["nope".into()]
            } else {
                vec![]
            }
        }
        fn mail_outbox(&self) -> Option<MailOutbox> {
            (self.0 == "mail").then(|| MailOutbox::new("mails", "to", "subject", "body"))
        }
        fn jobs(self: Arc<Self>) -> Vec<JobKind> {
            if self.0 == "job" {
                vec![JobKind::manual("Bad Kind")]
            } else {
                vec![]
            }
        }
        fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
            if self.0 == "tool" {
                vec![McpTool::raw(
                    "get_job_status",
                    "Mine.",
                    json!({ "type": "object" }),
                    false,
                    |_c, _a| async { Ok(Value::Null) },
                )]
            } else {
                vec![]
            }
        }
    }
    let def = crate::def::PortalDef::parse(BLOCKS).unwrap();
    let build = |what: &'static str| {
        let ext: Arc<dyn Extension> = Arc::new(Bad(what));
        Hooks::build(&def, Some(&ext)).map(|_| ())
    };
    assert!(build("geo").unwrap_err().contains("nope"));
    assert!(build("mail").unwrap_err().contains("no field to"));
    assert!(build("job").unwrap_err().contains("Bad Kind"));
    assert!(build("none").is_ok());
    let ext: Arc<dyn Extension> = Arc::new(Bad("tool"));
    assert!(
        crate::mcp::extension_tools(Some(&ext))
            .unwrap_err()
            .contains("get_job_status")
    );
}
