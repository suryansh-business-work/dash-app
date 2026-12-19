//! The MCP tools over a real MCP session.

use super::*;

fn read(mut args: Value) -> Value {
    args["org"] = json!("acme");
    args
}

/// A changing tool needs a reason,
fn write(args: Value) -> Value {
    let mut args = read(args);
    args["reason"] = json!("Asked for in a test");
    args
}

/// and one that cannot be taken back a yes.
fn sure(args: Value) -> Value {
    let mut args = write(args);
    args["confirm"] = json!(true);
    args
}

#[tokio::test]
async fn an_ai_client_draws_runs_and_steers_but_makes_nothing_live() {
    let w = World::new().await;
    let mut m = w.h.mcp().await;
    let all = m
        .call("list_workflow_templates", read(json!({})))
        .await
        .unwrap();
    assert!(all["items"].as_array().unwrap().len() >= 6);
    let blocks = m
        .call("workflow_building_blocks", read(json!({})))
        .await
        .unwrap();
    assert!(blocks["operators"].is_array());
    let d = draw(
        &[
            (
                "a",
                "approval",
                json!({ "title": "Go?", "approvers": [ASHA] }),
            ),
            ("b", "delay", json!({ "amount": 1 })),
        ],
        &["start>a", "a.approved>b"],
    );
    let args = json!({ "name": "Drawn", "drawing": d });
    // A reason is needed to change anything.
    assert!(m.call("create_workflow", read(args.clone())).await.is_err());
    let v = m.call("create_workflow", write(args)).await.unwrap();
    let id = text(&v["workflow"]["id"]);
    assert_eq!(v["workflow"]["values"]["status"], "draft");
    let mut d2 = d.clone();
    d2.nodes[1].title = "Ask Asha".into();
    let args = json!({ "workflow": id, "base": 1, "drawing": d2, "note": "Name" });
    let v = m.call("save_workflow_drawing", write(args)).await.unwrap();
    assert_eq!(v["revision"], 2);
    let one = json!({ "workflow": id });
    let v = m
        .call("list_workflow_versions", read(one.clone()))
        .await
        .unwrap();
    assert_eq!(v["items"].as_array().unwrap().len(), 2);
    let args = json!({ "workflow": id, "number": 1 });
    let v = m
        .call("restore_workflow_version", write(args))
        .await
        .unwrap();
    assert_eq!(v["revision"], 3);
    // Not live: only a test runs.
    assert!(m.call("run_workflow", sure(one.clone())).await.is_err());
    let args = json!({ "workflow": id, "test": true });
    let v = m.call("run_workflow", sure(args)).await.unwrap();
    assert_eq!(v["test"], true);
    w.post(CEO, &format!("~/flows/{id}/live"), json!({})).await;
    let v = m.call("run_workflow", sure(one.clone())).await.unwrap();
    let run = text(&v["id"]);
    w.work().await;
    // It acts for whoever made the workflow live.
    let v = m
        .call("get_workflow_run", read(json!({ "run": run })))
        .await
        .unwrap();
    assert_eq!(
        (&v["person"], &v["status"]),
        (&json!(CEO), &json!("waiting")),
        "{v}"
    );
    let v = m
        .call("list_workflow_approvals", read(json!({})))
        .await
        .unwrap();
    let args = json!({ "approval": v["items"][0]["id"], "choice": "approved" });
    // Not for a run it started itself; for a person's run it passes on the answer.
    let own = m
        .call("answer_workflow_approval", sure(args.clone()))
        .await
        .unwrap_err();
    assert!(own.contains("a run you started"), "{own}");
    let path = format!("~/flow-approvals/{}", text(&args["approval"]));
    w.post(ASHA, &path, json!({ "choice": "approved" })).await;
    let theirs = w.run(CEO, &id, json!({})).await;
    w.work().await;
    let v = m
        .call("list_workflow_approvals", read(json!({})))
        .await
        .unwrap();
    let args = json!({ "approval": v["items"][0]["id"], "choice": "approved" });
    let v = m
        .call("answer_workflow_approval", sure(args))
        .await
        .unwrap();
    assert_eq!(v["run"], theirs, "{v}");
    w.work().await;
    for (action, status) in [
        ("pause", "paused"),
        ("resume", "waiting"),
        ("stop", "stopped"),
        ("retry", "waiting"),
        ("stop", "stopped"),
    ] {
        let args = json!({ "run": run, "action": action });
        let v = m.call("control_workflow_run", sure(args)).await.unwrap();
        w.work().await;
        let v = w.get(CEO, &format!("~/flow-runs/{}", text(&v["id"]))).await;
        assert_eq!(v["status"], status, "{action}");
    }
    let args = json!({ "run": run, "action": "dance" });
    assert!(m.call("control_workflow_run", sure(args)).await.is_err());
    let args = json!({ "run": run, "action": "rerun" });
    let v = m.call("control_workflow_run", sure(args)).await.unwrap();
    assert_ne!(v["id"], run);
    let args = json!({ "run": run, "stars": 5 });
    let v = m.call("rate_workflow_run", write(args)).await.unwrap();
    assert_eq!(v["rating"], 5);
    let v = m
        .call("list_workflow_runs", read(json!({ "workflow": id })))
        .await
        .unwrap();
    assert_eq!(v["total"], 3, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_client_keeps_schedules_figures_and_the_pause() {
    let w = World::new().await;
    let id = w.live("Daily", &single("merge", json!({}))).await;
    let mut m = w.h.mcp().await;
    let plan = json!({ "workflow": id, "name": "Nightly", "cron": "0 1 * * *", "zone": "UTC", "enabled": true });
    let v = m
        .call("save_workflow_schedule", write(json!({ "schedule": plan })))
        .await
        .unwrap();
    let schedule = json!({ "schedule": v["id"] });
    let v = m
        .call("list_workflow_schedules", read(json!({})))
        .await
        .unwrap();
    assert_eq!(v["items"][0]["name"], "Nightly");
    // A destructive tool asks for a yes.
    let unsure = write(schedule.clone());
    assert!(m.call("delete_workflow_schedule", unsure).await.is_err());
    m.call("delete_workflow_schedule", sure(schedule))
        .await
        .unwrap();
    let v = m
        .call("pause_all_workflows", sure(json!({ "paused": true })))
        .await
        .unwrap();
    assert_eq!(v["paused"], true);
    let v = m.call("workflow_settings", read(json!({}))).await.unwrap();
    assert_eq!(v["settings"]["paused"], true, "{v}");
    m.call("pause_all_workflows", sure(json!({ "paused": false })))
        .await
        .unwrap();
    let one = json!({ "workflow": id });
    // Ideas: nothing has run yet, and there is none to use.
    let v = m
        .call("list_workflow_ideas", read(one.clone()))
        .await
        .unwrap();
    assert_eq!(v["items"], json!([]));
    let none = m.call("suggest_workflow_ideas", write(one.clone())).await;
    assert!(none.unwrap_err().contains("has not run"));
    for tool in ["apply_workflow_idea", "dismiss_workflow_idea"] {
        let idea = json!({ "workflow": id, "idea": "x" });
        let gone = m.call(tool, write(idea)).await;
        assert!(gone.unwrap_err().contains("used already"), "{tool}");
    }
    for args in [json!({}), one.clone()] {
        let v = m.call("workflow_figures", read(args)).await.unwrap();
        assert_eq!(v["runs"], 0);
    }
    let v = m.call("list_workflows", read(json!({}))).await.unwrap();
    assert_eq!(v["items"][0]["values"]["status"], "live");
    let v = m.call("pause_workflow", sure(one.clone())).await.unwrap();
    assert_eq!(v["live"], Value::Null);
    m.call("delete_workflow", sure(one.clone())).await.unwrap();
    assert!(m.call("get_workflow", read(one.clone())).await.is_err());
    // Nor does it reach another organization's.
    let mut other = read(one);
    other["org"] = json!("globex");
    assert!(m.call("get_workflow", other).await.is_err());
    let decision = json!({ "decision": "x", "verdict": { "right": true } });
    assert!(m.call("review_ai_decision", write(decision)).await.is_err());
    let (v, _) = tokio::join!(
        m.call(
            "draw_workflow",
            read(json!({ "request": "Tell the owner when a lead comes in" }))
        ),
        w.h.ai_reply("acme", Err("No AI provider is connected"), 0)
    );
    assert!(v.unwrap_err().contains("No AI"));
    w.h.drop().await;
}
