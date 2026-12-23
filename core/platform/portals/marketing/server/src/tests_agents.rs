//! Marketing agents, the runs of Activity, what AI costs and the funnel of one lead type, end to end.

use crate::common::{RUNS, STAGE_MOVES};
use crate::tests::{ORG, World, world, world_of};
use crate::util::{DAY_MS, HOUR_MS, day_key, instant, now_ms};
use crate::{agents, jobs, runs};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::{member_event, sso};
use serde_json::{Value, json};
use std::time::Duration;

const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const TAKEN: StatusCode = StatusCode::CONFLICT;

impl World {
    async fn agent(&self, more: Value) -> String {
        let mut a = json!({ "name": "Studio helper", "goal": "Fill the evening classes", "can": ["ideas"], "networks": ["x"],
            "audience": "", "most": 2, "days": [], "hour": 9, "on": false, "reviewer": "" });
        for (k, v) in more.as_object().unwrap() {
            a[k] = v.clone();
        }
        let body = Some(json!({ "agent": a }));
        let v = self.ok(&self.owner, Method::POST, "/agents", body).await;
        v["id"].as_str().unwrap().to_owned()
    }

    async fn sends(&self, agent: &str) -> String {
        let path = format!("/agents/{agent}/run");
        let v = self.ok(&self.owner, Method::POST, &path, None).await;
        v["run"].as_str().unwrap().to_owned()
    }

    async fn run(&self, id: &str) -> Value {
        let path = format!("/runs/{id}");
        self.ok(&self.member, Method::GET, &path, None).await
    }

    /// The run once it is over.
    async fn over(&self, id: &str) -> Value {
        for _ in 0..2400 {
            let r = self.run(id).await;
            if r["status"] != "running" {
                return r;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the run does not end");
    }

    async fn drafts(&self, status: &str) -> Vec<Value> {
        let path = format!("/agent-drafts?status={status}");
        let v = self.ok(&self.member, Method::GET, &path, None).await;
        v["items"].as_array().unwrap().clone()
    }

    async fn drafted(&self, kind: &str) -> Value {
        let all = self.drafts("").await;
        let one = all.iter().find(|d| d["kind"] == kind);
        one.unwrap_or_else(|| panic!("no {kind}: {all:?}")).clone()
    }

    async fn says(&self, draft: &Value, decision: &str, note: &str, status: StatusCode) -> Value {
        let path = format!("/approvals/{}/decide", draft["approval"].as_str().unwrap());
        let body = Some(json!({ "decision": decision, "note": note }));
        self.refused(&self.owner, Method::POST, &path, body, status)
            .await
    }

    async fn price(&self, values: Value) {
        let data =
            json!({ "id": "p1", "title": "m", "values": values, "changed": [], "source": null });
        let kind = "integrations.ai-models.created";
        self.h
            .send(Envelope::new(kind, "integrations", ORG, "", 1, data))
            .await;
    }

    async fn logs(&self, run: Document) -> String {
        let mut d = doc! { "orgId": ORG, "workflow": "publishing", "name": "Scheduled posts", "trigger": "schedule",
        "status": "failed", "steps": [{ "label": "a", "ok": false, "detail": "no" }], "startedAt": now_ms() };
        d.extend(run);
        let coll = self.h.records.db.collection::<Document>(RUNS);
        let done = coll.insert_one(d).await.unwrap();
        done.inserted_id.as_object_id().unwrap().to_hex()
    }
}

#[tokio::test]
async fn an_agent_drafts_and_people_decide() {
    let w = world_of(true).await;
    w.price(json!({ "model": "test", "priceIn": 1.0, "priceOut": 3.0 }))
        .await;
    let (list, _) = w.audience().await;
    let comment = json!({ "message": "Is there a class on Friday?", "kind": "comment", "network": "x", "author": "Mira", "status": "open" });
    let comment = w.seed("inbox", comment).await;
    let account = json!({ "name": "Studio on X", "type": "social", "network": "x", "status": "reconnect", "lastError": "Signed out" });
    w.seed("channels", account).await;
    let can = json!(["ideas", "posts", "replies", "email", "accounts"]);
    let id = w
        .agent(json!({ "can": can, "audience": list, "reviewer": "Owner@acme.com" }))
        .await;

    let run = w.sends(&id).await;
    let path = format!("/agents/{id}/run");
    w.refused(&w.owner, Method::POST, &path, None, TAKEN).await;
    let ideas = json!({ "ideas": [{ "title": "Friday class", "brief": "Show the room.", "channel": "instagram" }] });
    let posts = json!({ "posts": [
        { "network": "x", "title": "Friday", "text": "Move with us on Friday." },
        { "network": "x", "title": "Too long", "text": "x".repeat(5000) },
        { "network": "linkedin", "title": "Not asked", "text": "Hi" },
    ] });
    let replies = json!({ "answers": [
        { "number": 1, "text": "Yes, at 7 pm." }, { "number": 1, "text": "Twice" }, { "number": 9, "text": "Nobody" },
    ] });
    let email = json!({ "name": "Evening classes", "subject": "Your Friday evening", "text": "Come and move." });
    for answer in [ideas, posts, replies, email] {
        w.h.ai_reply(ORG, Ok(&answer.to_string()), 1000).await;
    }
    let r = w.over(&run).await;
    assert_eq!(r["status"], "completed", "{r}");
    assert_eq!(r["steps"].as_array().unwrap().len(), 5);
    assert_eq!(r["steps"][1]["detail"], "1 draft waits for approval");
    assert_eq!(
        (&r["agentName"], &r["trigger"], &r["canRetry"]),
        (&json!("Studio helper"), &json!("manual"), &json!(false))
    );
    // Every question is in the log, with what they cost together.
    let calls = r["calls"].as_array().unwrap();
    assert_eq!(calls.len(), 4);
    assert_eq!(
        (&calls[1]["service"], &calls[1]["what"], &calls[1]["ok"]),
        (&json!("AI"), &json!("agent-posts"), &json!(true))
    );
    assert_eq!(
        (&r["ai"]["tokens"], &r["ai"]["usd"]),
        (&json!(4000.0), &json!(0.008))
    );

    assert_eq!(w.drafts("").await.len(), 5);
    let queue = w.rows("approvals").await;
    assert!(queue.iter().all(|a| a["kind"] == "agent-draft"
        && a["reviewer"] == "owner@acme.com"
        && a["status"] == "pending"));

    // The words change before the yes.
    let post = w.drafted("post").await;
    let edit = format!("/agent-drafts/{}", post["id"].as_str().unwrap());
    let bad = json!({ "title": "", "text": " ", "at": "soon" });
    let v = w
        .refused(&w.owner, Method::PUT, &edit, Some(bad), BAD)
        .await;
    assert_eq!(v["fields"].as_object().unwrap().len(), 3, "{v}");
    let at = instant(now_ms() + 2 * DAY_MS);
    let set = json!({ "text": "Friday, 7 pm: move with us.", "at": at });
    let (s, _) = w
        .call(&w.member, Method::PUT, &edit, Some(set.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.ok(&w.owner, Method::PUT, &edit, Some(set)).await;
    let ask = w
        .values("approvals", post["approval"].as_str().unwrap())
        .await;
    assert_eq!(ask["details"], "Friday, 7 pm: move with us.");
    let mail = w.drafted("email").await;
    let bare = format!("/agent-drafts/{}", mail["id"].as_str().unwrap());
    let none = Some(json!({ "subject": "" }));
    w.refused(&w.owner, Method::PUT, &bare, none, BAD).await;

    for kind in ["post", "reply", "email", "task"] {
        let d = w.drafted(kind).await;
        w.says(&d, "approved", "", StatusCode::OK).await;
    }
    let posts = w.rows("posts").await;
    assert_eq!(
        (posts.len(), &posts[0]["status"], &posts[0]["text"]),
        (
            1,
            &json!("scheduled"),
            &json!("Friday, 7 pm: move with us.")
        )
    );
    let c = w.rows("campaigns").await;
    assert_eq!(
        (&c[0]["status"], &c[0]["subject"], &c[0]["audience"]),
        (
            &json!("planned"),
            &json!("Your Friday evening"),
            &json!(list)
        )
    );
    assert_eq!(w.values("inbox", &comment).await["reply"], "Yes, at 7 pm.");
    let tasks = w.rows("tasks").await;
    assert_eq!(
        tasks[0]["body"],
        "Studio on X does not work any more. Signed out Connect it again in the Integrations portal."
    );
    let idea = w.drafted("idea").await;
    w.says(&idea, "rejected", "We have no Friday class", StatusCode::OK)
        .await;
    assert_eq!(w.drafts("done").await.len(), 4);
    assert_eq!(w.drafts("left").await[0]["note"], "We have no Friday class");
    w.refused(&w.owner, Method::PUT, &edit, Some(json!({})), TAKEN)
        .await;

    // The report of the days counts the same questions.
    let today = day_key(now_ms(), 0);
    let path = format!("/analytics?from={today}&to={today}&tz=0");
    let a = w.ok(&w.member, Method::GET, &path, None).await;
    let ai = &a["automation"]["ai"];
    assert_eq!((&ai["calls"], &ai["unpriced"]), (&json!(4), &json!(0)));
    assert_eq!(ai["byAgent"][0]["name"], "Studio helper");
    assert_eq!(ai["byPerson"][0]["key"], "owner@acme.com");
    assert_eq!(ai["byModel"][0]["key"], "test-model");
    let features = ai["byFeature"].as_array().unwrap();
    assert!(features.iter().any(|f| f["name"] == "Posts of an agent"));

    // The next time it knows what was not wanted, and has nothing to say twice.
    let run = w.sends(&id).await;
    for _ in 0..2 {
        w.h.ai_reply(ORG, Err("No credit left"), 0).await;
    }
    let answer = json!({ "name": "", "subject": "", "text": "" }).to_string();
    w.h.ai_reply(ORG, Ok(&answer), 10).await;
    let r = w.over(&run).await;
    assert_eq!(
        (&r["status"], &r["canRetry"]),
        (&json!("partial"), &json!(true))
    );
    assert_eq!(r["steps"][2]["detail"], "Nothing to do");
    assert_eq!(r["steps"][3]["ok"], false);
    assert_eq!(r["ai"]["failed"], 2);
    let retry = format!("/runs/{run}/retry");
    let new = w.ok(&w.owner, Method::POST, &retry, None).await;
    let new = new["run"].as_str().unwrap();
    for _ in 0..3 {
        w.h.ai_reply(ORG, Err("No credit left"), 0).await;
    }
    let n = w.over(new).await;
    assert_eq!(
        (&n["retryOf"], &n["by"]),
        (&json!(run), &json!("owner@acme.com"))
    );
    assert_eq!(w.run(&run).await["retries"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn agents_are_kept_checked_and_scheduled() {
    let w = world().await;
    let none = json!({ "agent": { "name": " ", "goal": "", "can": ["dance"], "most": 0, "on": true, "hour": 24, "networks": ["fax"], "reviewer": "x" } });
    let v = w
        .refused(&w.owner, Method::POST, "/agents", Some(none), BAD)
        .await;
    assert_eq!(v["fields"].as_object().unwrap().len(), 8, "{v}");
    let mail =
        json!({ "agent": { "name": "a", "goal": "b", "can": ["email", "posts"], "most": 1 } });
    let v = w
        .refused(&w.owner, Method::POST, "/agents", Some(mail), BAD)
        .await;
    assert_eq!(
        v["fields"]["audience"], "Pick who its emails are for",
        "{v}"
    );
    let days = json!({ "can": ["accounts"], "on": true, "days": [0, 1, 2, 3, 4, 5, 6] });
    let id = w.agent(days).await;
    let l = w.ok(&w.member, Method::GET, "/agents", None).await;
    let a = &l["items"][0];
    assert!(a["next"].is_string() && a["lastRun"].is_null() && l["manager"] == false);
    let body = |rev: i64| {
        Some(
            json!({ "id": id, "rev": rev, "agent": { "name": "New", "goal": "b", "can": ["accounts"], "most": 1, "on": true, "days": [0, 1, 2, 3, 4, 5, 6] } }),
        )
    };
    w.refused(&w.owner, Method::POST, "/agents", body(7), TAKEN)
        .await;
    w.ok(&w.owner, Method::POST, "/agents", body(1)).await;
    let (s, _) = w.call(&w.member, Method::POST, "/agents", body(2)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Its day comes: it works once.
    let soon = instant(now_ms() + 3 * DAY_MS);
    for (name, values) in [
        (
            "Ends",
            json!({ "status": "connected", "tokenExpires": soon[..10] }),
        ),
        (
            "Quiet",
            json!({ "status": "connected", "lastSynced": instant(now_ms() - 4 * DAY_MS) }),
        ),
        ("Fine", json!({ "status": "connected" })),
    ] {
        let mut v = values;
        v["name"] = json!(name);
        v["type"] = json!("social");
        w.seed("channels", v).await;
    }
    agents::tick(&w.h.records, now_ms() + DAY_MS).await.unwrap();
    let l = w
        .ok(&w.member, Method::GET, "/runs?workflow=agents", None)
        .await;
    let first_run = l["items"][0]["id"].as_str().unwrap().to_owned();
    // A second tick while it works must not start another, and must not take it for a run that was cut short.
    w.over(&first_run).await;
    agents::tick(&w.h.records, now_ms() + DAY_MS).await.unwrap();
    let l = w
        .ok(&w.member, Method::GET, "/runs?workflow=agents", None)
        .await;
    assert_eq!(l["total"], 1, "{l}");
    let r = w.over(&first_run).await;
    assert_eq!(
        (&r["status"], &r["trigger"]),
        (&json!("completed"), &json!("schedule")),
        "{r}"
    );
    // At most one draft of a kind was allowed; the other account comes with the next run.
    let first = w.drafted("task").await;
    let run = w.sends(&id).await;
    w.over(&run).await;
    assert_eq!(w.drafts("waiting").await.len(), 2);
    let l = w.ok(&w.member, Method::GET, "/agents", None).await;
    assert_eq!(
        (&l["items"][0]["waiting"], &l["items"][0]["lastRun"]["id"]),
        (&json!(2), &json!(run))
    );

    let path = format!("/agents/{id}");
    w.foreign(Method::DELETE, &path, json!({})).await;
    w.ok(&w.owner, Method::DELETE, &path, None).await;
    assert_eq!(w.drafts("left").await[0]["note"], "The agent was removed");
    let ask = w
        .values("approvals", first["approval"].as_str().unwrap())
        .await;
    assert_eq!(ask["status"], "rejected");
    w.h.drop().await;
}

#[tokio::test]
async fn runs_stop_and_are_tried_again() {
    let w = world().await;
    // A run somebody works on stops after its step; one nobody works on any more at once.
    let now = now_ms();
    let live = w
        .logs(doc! { "status": "running", "workflow": "agents", "agent": "a", "beat": now })
        .await;
    let dead = w
        .logs(
            doc! { "status": "running", "workflow": "agents", "agent": "b", "beat": now - HOUR_MS },
        )
        .await;
    let old = w
        .logs(
            doc! { "status": "running", "workflow": "agents", "agent": "c", "beat": now - HOUR_MS },
        )
        .await;
    let stop = |id: &str| format!("/runs/{id}/cancel");
    let (s, _) = w.call(&w.member, Method::POST, &stop(&live), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let r = w.ok(&w.owner, Method::POST, &stop(&live), None).await;
    assert_eq!(
        (&r["status"], &r["cancelRequested"]),
        (&json!("running"), &json!(true))
    );
    let key = mongodb::bson::oid::ObjectId::parse_str(&live).unwrap();
    runs::close(&w.h.records, key).await.unwrap();
    assert_eq!(w.run(&live).await["status"], "cancelled");
    let r = w.ok(&w.owner, Method::POST, &stop(&dead), None).await;
    assert_eq!(r["status"], "cancelled");
    w.refused(&w.owner, Method::POST, &stop(&dead), None, TAKEN)
        .await;
    runs::tidy(&w.h.records, now).await.unwrap();
    let r = w.run(&old).await;
    assert_eq!(r["status"], "failed");
    assert!(r["error"].as_str().unwrap().contains("restarted"));

    // Trying again does what is still due.
    let again = |id: &str| format!("/runs/{id}/retry");
    let failed = w.logs(doc! {}).await;
    let v = w.ok(&w.owner, Method::POST, &again(&failed), None).await;
    assert_eq!(v["run"], Value::Null);
    let post = json!({ "title": "Due", "network": "x", "text": "Hi", "status": "scheduled", "scheduledAt": instant(now - HOUR_MS) });
    let post = w.seed("posts", post).await;
    let v = w.ok(&w.owner, Method::POST, &again(&failed), None).await;
    let r = w.run(v["run"].as_str().unwrap()).await;
    assert_eq!(
        (&r["trigger"], &r["retryOf"], &r["by"]),
        (&json!("again"), &json!(failed), &json!("owner@acme.com"))
    );
    assert_eq!(w.values("posts", &post).await["status"], "queued");
    for (workflow, name) in [
        ("messages", "App messages"),
        ("audiences", "Audience lists"),
        ("followups", "x"),
        ("series", "x"),
        ("outreach", "Sequence: x"),
    ] {
        let id = w.logs(doc! { "workflow": workflow, "name": name }).await;
        w.ok(&w.owner, Method::POST, &again(&id), None).await;
    }
    let campaign = w.logs(doc! { "workflow": "campaigns" }).await;
    w.refused(&w.owner, Method::POST, &again(&campaign), None, BAD)
        .await;
    let done = w.logs(doc! { "status": "completed" }).await;
    w.refused(&w.owner, Method::POST, &again(&done), None, TAKEN)
        .await;

    let l = w
        .ok(&w.member, Method::GET, "/runs?status=cancelled", None)
        .await;
    assert_eq!(l["total"], 2);
    assert!(
        l["workflows"]
            .as_array()
            .unwrap()
            .contains(&json!("campaigns"))
    );
    let l = w
        .ok(&w.member, Method::GET, "/runs?agent=c&page=1", None)
        .await;
    assert_eq!(l["total"], 1);
    w.foreign(Method::POST, &again(&failed), json!({})).await;
    let gone = StatusCode::NOT_FOUND;
    w.refused(&w.member, Method::GET, "/runs/nothing", None, gone)
        .await;
    // The clock's own jobs log what they asked too.
    jobs::tick(&w.h.records, "https://m.example.com", now)
        .await
        .unwrap();
    w.h.drop().await;
}

#[tokio::test]
async fn the_funnel_of_one_lead_type() {
    let w = world().await;
    for (name, stage, kind, origin) in [
        ("A", "converted", Some("Partner"), "crm"),
        ("B", "new", Some("Partner"), "website"),
        ("C", "lost", Some("Customer"), "crm"),
        ("D", "qualified", None, "crm"),
    ] {
        let v = json!({ "name": name, "stage": stage, "leadType": kind, "origin": origin });
        let id = w.seed("contacts", v).await;
        if name == "C" {
            let moves = w.h.records.db.collection::<Document>(STAGE_MOVES);
            let at = doc! { "orgId": ORG, "contact": id, "from": "contacted", "to": "lost", "hours": 5.0, "at": now_ms() };
            moves.insert_one(at).await.unwrap();
        }
    }
    let today = day_key(now_ms(), 0);
    let ask = |more: &str| format!("/analytics/funnel?from={today}&to={today}&tz=0{more}");
    let all = w.ok(&w.member, Method::GET, &ask(""), None).await;
    assert_eq!(
        (&all["contacts"], &all["lost"], &all["daily"]),
        (&json!(4), &json!(1), &json!([4]))
    );
    assert_eq!(
        all["choices"]["leadTypes"],
        json!(["Customer", "Partner", "none"])
    );
    assert_eq!(
        all["byType"][0],
        json!({ "key": "Partner", "contacts": 2, "converted": 1, "conversion": 50.0 })
    );
    assert_eq!(
        all["timeInStage"],
        json!([{ "stage": "contacted", "hours": 5.0 }])
    );
    let one = w
        .ok(
            &w.member,
            Method::GET,
            &ask("&leadType=Partner&origin=crm"),
            None,
        )
        .await;
    assert_eq!(
        (&one["contacts"], &one["steps"][4]["reached"]),
        (&json!(1), &json!(1))
    );
    let none = w
        .ok(&w.member, Method::GET, &ask("&leadType=none"), None)
        .await;
    assert_eq!(none["contacts"], 1);
    let path = "/analytics/funnel?from=x&to=y";
    w.refused(&w.member, Method::GET, path, None, BAD).await;
    let eve = w.eve().await;
    let path = format!("/api/o/other{}", ask(""));
    let (_, v) = w.h.call(Method::GET, &path, None, Some(&eve)).await;
    assert_eq!(v["contacts"], 0);

    // A lead of the CRM brings its type.
    let lead =
        json!({ "name": "E", "email": "e@example.com", "stage": "new", "leadType": "Partner" });
    let data = json!({ "id": "l1", "title": "E", "values": lead, "changed": [], "source": null });
    let ev = Envelope::new("crm.leads.created", "crm", ORG, "", 1, data);
    w.h.send(ev).await;
    let rows = w.rows("contacts").await;
    let e = rows.iter().find(|c| c["name"] == "E").unwrap();
    assert_eq!(e["leadType"], "Partner");
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_client_works_with_agents_runs_and_found_contacts() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let with = |more: Value, sure: Option<bool>| {
        let mut v = json!({ "org": ORG });
        if let Some(sure) = sure {
            v["reason"] = json!("Asked by the owner");
            if sure {
                v["confirm"] = json!(true);
            }
        }
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    w.seed(
        "channels",
        json!({ "name": "Broken", "type": "social", "status": "error" }),
    )
    .await;
    let agent = json!({ "agent": { "name": "Doctor", "goal": "Accounts work", "can": ["accounts"], "most": 3 } });
    let a = mcp
        .call("save_marketing_agent", with(agent, Some(false)))
        .await
        .unwrap();
    let one = json!({ "agent_id": a["id"] });
    let r = mcp
        .call("run_marketing_agent", with(one.clone(), Some(false)))
        .await
        .unwrap();
    let run = r["run"].as_str().unwrap().to_owned();
    w.over(&run).await;
    let l = mcp
        .call("list_agent_drafts", with(json!({}), None))
        .await
        .unwrap();
    let change = json!({ "draft_id": l["items"][0]["id"], "change": { "title": "Fix it" } });
    let d = mcp
        .call("update_agent_draft", with(change, Some(false)))
        .await
        .unwrap();
    assert_eq!(d["title"], "Fix it");
    let one_run = json!({ "run_id": run });
    let d = mcp
        .call("get_marketing_run", with(one_run.clone(), None))
        .await
        .unwrap();
    assert_eq!(d["agentName"], "Doctor");
    let no = mcp
        .call("cancel_marketing_run", with(one_run.clone(), Some(false)))
        .await;
    assert!(no.is_err());
    let no = mcp
        .call("retry_marketing_run", with(one_run, Some(true)))
        .await;
    assert!(no.is_err());
    let today = day_key(now_ms(), 0);
    let days = json!({ "from": today, "to": today });
    for (tool, args, shows) in [
        ("list_marketing_agents", json!({}), "items"),
        ("list_marketing_runs", json!({}), "items"),
        ("get_ai_spending", days.clone(), "byModel"),
        ("get_contact_funnel", days, "steps"),
        ("list_found_contacts", json!({}), "items"),
    ] {
        let v = mcp.call(tool, with(args, None)).await.unwrap();
        assert!(v[shows].is_array(), "{tool}: {v}");
    }
    let search = json!({ "source": "comments" });
    let v = mcp
        .call("search_for_contacts", with(search, Some(false)))
        .await
        .unwrap();
    assert_eq!(v["added"], 0);
    let gone = json!({ "found_id": "gone", "change": {} });
    let no = mcp
        .call("update_found_contact", with(gone, Some(false)))
        .await;
    assert!(no.is_err());
    let no = json!({ "found_id": "gone" });
    let no = mcp
        .call("read_found_contact_website", with(no, Some(false)))
        .await;
    assert!(no.is_err());
    let d = json!({ "ids": ["gone"], "action": "leave" });
    let d = mcp
        .call("decide_found_contacts", with(d, Some(false)))
        .await
        .unwrap();
    assert_eq!(d["failed"], 1);
    mcp.call("delete_marketing_agent", with(one, Some(true)))
        .await
        .unwrap();
    w.h.drop().await;
}

#[tokio::test]
async fn a_draft_that_cannot_be_made_stays_waiting() {
    let w = world().await;
    let draft = crate::agent_work::Draft {
        kind: "post".into(),
        title: "Hello".into(),
        text: "Hello".into(),
        network: "fax".into(),
        at: instant(now_ms() + DAY_MS),
        status: "waiting".into(),
        ..Default::default()
    };
    let row = crate::store::add(&w.h.records, ORG, draft, "agent")
        .await
        .unwrap();
    let refused = crate::agent_work::decided(
        &w.h.records,
        ORG,
        &row.id,
        "approved",
        "",
        "boss@example.com",
    )
    .await;
    assert!(refused.is_err(), "{refused:?}");
    let kept = crate::store::seek::<crate::agent_work::Draft>(&w.h.records, ORG, &row.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept.data.status, "waiting");
    assert!(kept.data.record.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn only_the_named_reviewer_decides_and_asked_changes_reopen_a_draft() {
    let w = world_of(true).await;
    w.price(json!({ "model": "test", "priceIn": 1.0, "priceOut": 3.0 }))
        .await;
    w.h.send(member_event(
        ORG,
        "ada@acme.com",
        "admin",
        &["marketing"],
        3,
    ))
    .await;
    let ada = sso("ada@acme.com", false);
    let id = w.agent(json!({ "reviewer": "Ada@acme.com" })).await;
    let run = w.sends(&id).await;
    let ideas = json!({ "ideas": [
        { "title": "Friday class", "brief": "Show the room.", "channel": "instagram" },
        { "title": "Open day", "brief": "Doors open.", "channel": "website" },
    ] });
    w.h.ai_reply(ORG, Ok(&ideas.to_string()), 10).await;
    w.over(&run).await;
    let first = w.drafted("idea").await;
    let path = format!("/approvals/{}/decide", first["approval"].as_str().unwrap());
    let yes = json!({ "decision": "approved", "note": "" });
    // The owner may decide most things, but not what is for somebody else to decide.
    let no = w
        .refused(
            &w.owner,
            Method::POST,
            &path,
            Some(yes),
            StatusCode::FORBIDDEN,
        )
        .await;
    assert!(
        no["error"].as_str().unwrap().contains("ada@acme.com"),
        "{no}"
    );
    assert_eq!(w.drafts("waiting").await.len(), 2);
    assert!(w.rows("content").await.is_empty());
    let mut mcp = w.h.mcp().await;
    let said = json!({ "org": ORG, "approval_id": first["approval"], "decision": "approved", "reason": "Looks good", "confirm": true });
    let no = mcp.call("decide_approval", said).await.unwrap_err();
    assert!(no.contains("ada@acme.com"), "{no}");

    // Changes asked for: the draft stays open, and asks again once its words changed.
    let ask = json!({ "decision": "changes-requested", "note": "Shorter, please" });
    let r = w.ok(&ada, Method::POST, &path, Some(ask.clone())).await;
    assert_eq!(r["approval"]["values"]["status"], "changes-requested");
    assert_eq!(w.drafts("waiting").await.len(), 2);
    assert!(w.drafts("left").await.is_empty());
    let draft = w.drafted("idea").await;
    assert_eq!(draft["note"], "Shorter, please");
    let again = format!("/approvals/{}/decide", first["approval"].as_str().unwrap());
    w.refused(&ada, Method::POST, &again, Some(ask), BAD).await;
    let edit = format!("/agent-drafts/{}", first["id"].as_str().unwrap());
    let set = json!({ "text": "Show the room in 10 seconds." });
    let new = w.ok(&w.owner, Method::PUT, &edit, Some(set)).await;
    let fresh = new["approval"].as_str().unwrap();
    assert_ne!(Some(fresh), first["approval"].as_str());
    let ask = w.values("approvals", fresh).await;
    assert_eq!(
        (&ask["status"], &ask["reviewer"], &ask["details"]),
        (
            &json!("pending"),
            &json!("ada@acme.com"),
            &json!("Show the room in 10 seconds.")
        )
    );
    let path = format!("/approvals/{fresh}/decide");
    let yes = json!({ "decision": "approved", "note": "" });
    w.ok(&ada, Method::POST, &path, Some(yes)).await;
    assert_eq!(w.drafts("done").await.len(), 1);
    let content = &w.rows("content").await[0];
    assert_eq!(content["brief"], "Show the room in 10 seconds.");
    assert_eq!(content["format"], "other");

    // Whoever asked takes a request back, whoever the reviewer is.
    let other = w.drafted("idea").await;
    let back = format!(
        "/approvals/{}/withdraw",
        other["approval"].as_str().unwrap()
    );
    w.ok(&w.owner, Method::POST, &back, None).await;
    assert_eq!(w.drafts("left").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn two_starts_at_once_make_one_run() {
    let w = world_of(false).await;
    let id = w.agent(json!({ "can": ["accounts"] })).await;
    let (a, b) = tokio::join!(
        agents::start(&w.h.records, ORG, &id, "manual", "owner@acme.com", ""),
        agents::start(&w.h.records, ORG, &id, "manual", "owner@acme.com", ""),
    );
    assert_eq!(
        usize::from(a.is_ok()) + usize::from(b.is_ok()),
        1,
        "{a:?} {b:?}"
    );
    let run = a.or(b).unwrap();
    w.over(&run).await;
    // Once it is over, it can work again.
    let again = w.sends(&id).await;
    w.over(&again).await;
    let all = w
        .ok(&w.member, Method::GET, "/runs?workflow=agents", None)
        .await;
    assert_eq!(all["total"], 2);
    w.h.drop().await;
}
