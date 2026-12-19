//! Who may see and do what, and that nothing crosses from one organization to another.

use super::*;

/// Every route with a run, workflow, question, schedule and decision of Acme in it.
fn routes(flow: &str, run: &str, ask: &str) -> Vec<(Method, String)> {
    let mut all = vec![
        (Method::GET, "flow-catalog".to_owned()),
        (Method::GET, "flow-templates".to_owned()),
        (Method::POST, "flow-drafts".to_owned()),
        (Method::GET, "flow-dashboard".to_owned()),
        (Method::GET, "flow-runs".to_owned()),
        (Method::GET, "flow-approvals".to_owned()),
        (Method::POST, format!("flow-approvals/{ask}")),
        (Method::POST, "flow-decisions/x".to_owned()),
        (Method::GET, "flow-schedules".to_owned()),
        (Method::POST, "flow-schedules".to_owned()),
        (Method::PUT, "flow-schedules/x".to_owned()),
        (Method::DELETE, "flow-schedules/x".to_owned()),
        (Method::GET, "flow-settings".to_owned()),
        (Method::PUT, "flow-settings".to_owned()),
        (Method::POST, "flow-settings/pause-all".to_owned()),
        (Method::POST, "flow-settings/resume-all".to_owned()),
        (Method::GET, "flows".to_owned()),
        (Method::POST, "flows".to_owned()),
        (Method::GET, format!("flow-runs/{run}")),
    ];
    for action in ["pause", "resume", "stop", "retry", "rerun", "undo", "rate"] {
        all.push((Method::POST, format!("flow-runs/{run}/{action}")));
    }
    for (method, rest) in [
        (Method::GET, ""),
        (Method::PUT, ""),
        (Method::DELETE, ""),
        (Method::PUT, "/drawing"),
        (Method::GET, "/revisions"),
        (Method::GET, "/revisions/1"),
        (Method::POST, "/restore"),
        (Method::POST, "/live"),
        (Method::DELETE, "/live"),
        (Method::POST, "/run"),
        (Method::GET, "/figures"),
        (Method::GET, "/trust"),
        (Method::PUT, "/trust"),
        (Method::GET, "/ideas"),
        (Method::POST, "/ideas"),
        (Method::POST, "/ideas/x"),
        (Method::DELETE, "/ideas/x"),
    ] {
        all.push((method, format!("flows/{flow}{rest}")));
    }
    all
}

fn body_of(path: &str) -> Value {
    json!({ "name": "x", "number": 1, "base": 1, "drawing": Drawing::blank(), "choice": "approved", "right": true,
        "stars": 5, "request": "Tell me when a lead comes in", "workflow": path, "node": "a", "trusted": true, "revision": 1 })
}

#[tokio::test]
async fn nothing_is_open_to_strangers_or_another_organization() {
    let w = World::new().await;
    let d = single("approval", json!({ "title": "Go?" }));
    let flow = w.live("Ask", &d).await;
    let run = w.run(CEO, &flow, json!({})).await;
    w.work().await;
    let asks = w.get(CEO, "~/flow-approvals").await;
    let ask = text(&asks["items"][0]["id"]);
    for (method, path) in routes(&flow, &run, &ask) {
        let body = (method != Method::GET).then(|| body_of(&path));
        let acme = format!("/api/o/acme/{path}");
        let (s, _) = w.h.call(method.clone(), &acme, body.clone(), None).await;
        assert_eq!(s, 401, "{method} {path} without a session");
        let (s, v) = w.call(BOSS, method.clone(), &acme, body.clone()).await;
        assert_eq!(s, 403, "{method} {path} for another organization: {v}");
        // The same ids asked for in their own organization are not there.
        if path.contains(&flow) || path.contains(&run) || path.contains(&ask) {
            let globex = format!("/api/o/globex/{path}");
            let (s, v) = w.call(BOSS, method.clone(), &globex, body).await;
            assert!(
                !s.is_success() && !v.to_string().contains("Go?"),
                "{method} {globex}: {s} {v}"
            );
        }
    }
    let (_, v) = w
        .call(BOSS, Method::GET, "/api/o/globex/flow-runs", None)
        .await;
    assert_eq!(v["total"], 0);
    assert_eq!(w.after(&run).await["status"], "waiting");
    w.h.drop().await;
}

#[tokio::test]
async fn members_see_and_steer_their_own_runs_only() {
    let w = World::new().await;
    let d = draw(&[("a", "delay", json!({ "amount": 1 }))], &["start>a"]);
    let flow = w.live("Shared", &d).await;
    let mine = w.run(ASHA, &flow, json!({})).await;
    let other = w.run(RAVI, &flow, json!({})).await;
    w.work().await;
    let seen = w.get(ASHA, "~/flow-runs").await;
    assert_eq!(seen["total"], 1, "{seen}");
    assert_eq!(seen["items"][0]["id"], mine);
    assert_eq!(w.get(CEO, "~/flow-runs").await["total"], 2);
    let path = format!("~/flow-runs/{other}");
    assert_eq!(w.call(ASHA, Method::GET, &path, None).await.0, 404);
    for action in ["stop", "pause", "rerun"] {
        let path = format!("~/flow-runs/{other}/{action}");
        assert_eq!(w.refused(ASHA, Method::POST, &path, json!({})).await.0, 404);
    }
    w.post(ASHA, &format!("~/flow-runs/{mine}/stop"), json!({}))
        .await;
    // A workflow of somebody else cannot be changed, tested or deleted by a member; their own can.
    for (method, rest) in [
        (Method::PUT, ""),
        (Method::PUT, "/drawing"),
        (Method::POST, "/restore"),
        (Method::DELETE, ""),
        (Method::DELETE, "/live"),
    ] {
        let path = format!("~/flows/{flow}{rest}");
        let (s, said) = w.refused(ASHA, method, &path, body_of("")).await;
        assert_eq!(s, 403, "{path}: {said}");
    }
    let test = json!({ "test": true });
    let path = format!("~/flows/{flow}/run");
    assert_eq!(
        w.refused(ASHA, Method::POST, &path, test.clone()).await.0,
        403
    );
    let own = w.draft(ASHA, "Hers", &d).await;
    let v = w.post(ASHA, &format!("~/flows/{own}/run"), test).await;
    assert_eq!(v["test"], true);
    let v = w.after(&text(&v["id"])).await;
    assert_eq!(v["status"], "succeeded", "a test does not wait: {v}");
    // Tests are counted apart.
    assert_eq!(w.get(ASHA, "~/flow-runs?test=true").await["total"], 1);
    // By hand only for admins, or for nobody.
    for (by_hand, member, admin) in [("admins", false, true), ("nobody", false, false)] {
        let mut d = single("merge", json!({}));
        d.starts.by_hand = by_hand.into();
        d.starts.events =
            serde_json::from_value(json!([{ "event": "crm.leads.created" }])).unwrap();
        let id = w.live("Closed", &d).await;
        let path = format!("~/flows/{id}/run");
        for (who, may) in [(ASHA, member), (ADMIN, admin)] {
            let (s, _) = w.call(who, Method::POST, &path, Some(json!({}))).await;
            assert_eq!(s.is_success(), may, "{by_hand} {who}");
        }
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_platform_admin_runs_as_such() {
    let w = World::new().await;
    let d = single(
        "change_record",
        json!({ "portal": "crm", "module": "leads", "action": "update", "record": "l1",
            "values": rows(json!({ "city": "Goa" })) }),
    );
    let id = w.draft("root@dashapp.cloud", "Root", &d).await;
    w.post(
        "root@dashapp.cloud",
        &format!("~/flows/{id}/live"),
        json!({}),
    )
    .await;
    w.run("root@dashapp.cloud", &id, json!({})).await;
    w.work().await;
    let ask = w
        .sent("workflows.record-actions.created")
        .await
        .pop()
        .unwrap();
    assert_eq!(ask.data["values"]["platformAdmin"], true);
    assert_eq!(ask.data["values"]["person"], "root@dashapp.cloud");
    w.h.drop().await;
}

#[tokio::test]
async fn nobody_approves_their_own_run_when_others_can() {
    let w = World::new().await;
    let d = single("approval", json!({ "title": "Go?" }));
    let id = w.live("Ask", &d).await;
    w.run(ADMIN, &id, json!({})).await;
    w.work().await;
    let ask = text(&w.get(ADMIN, "~/flow-approvals").await["items"][0]["id"]);
    let path = format!("~/flow-approvals/{ask}");
    let yes = json!({ "choice": "approved" });
    let (s, said) = w.refused(ADMIN, Method::POST, &path, yes.clone()).await;
    assert_eq!(s, 403, "{said}");
    w.post(CEO, &path, yes).await;
    w.h.drop().await;
}

#[tokio::test]
async fn lessons_are_for_owners_and_admins() {
    let w = World::new().await;
    let body = json!({ "values": { "text": "Never promise a date", "active": true } });
    let path = "~/m/lessons";
    let (s, said) = w.refused(ASHA, Method::POST, path, body.clone()).await;
    assert_eq!(s, 403, "{said}");
    w.post(ADMIN, path, body).await;
    // Decisions and messages are written by runs only.
    for module in ["decisions", "messages", "workflows"] {
        let body = json!({ "values": { "name": "x" } });
        let (s, _) = w
            .call(CEO, Method::POST, &format!("~/m/{module}"), Some(body))
            .await;
        assert!(!s.is_success(), "{module}");
    }
    w.h.drop().await;
}
