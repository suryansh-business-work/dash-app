//! Steps that wait: a moment, a person, a message, another portal's record, another workflow.

use super::*;

#[tokio::test]
async fn a_wait_ends_when_its_time_has_come() {
    let w = World::new().await;
    let past = json!({ "mode": "until", "until": "2020-01-01" });
    let d = draw(
        &[
            ("w", "delay", json!({ "amount": 2, "unit": "days" })),
            ("past", "delay", past),
            ("b", "set_values", set(json!({ "x": 1 }))),
            ("m", "merge", json!({})),
        ],
        &["start>w", "start>b", "w>past", "past>m", "b>m"],
    );
    let run = w.whole(&d, json!({})).await;
    assert_eq!(run["status"], "waiting");
    assert_eq!(step(&run, "w")["wait"], "time");
    assert_eq!(step(&run, "b")["status"], "succeeded");
    let id = text(&run["id"]);
    // Nothing is due yet.
    w.tick().await;
    assert_eq!(w.after(&id).await["status"], "waiting");
    w.skip_time().await;
    assert_eq!(w.after(&id).await["status"], "succeeded");
    let d = with_inputs(
        single(
            "delay",
            json!({ "mode": "until", "until": "{{input.day}}" }),
        ),
        json!([{ "key": "day", "kind": "text" }]),
    );
    says(&w.whole(&d, json!({ "day": "soon" })).await, "not a date");
    w.h.drop().await;
}

#[tokio::test]
async fn messages_wait_for_integrations() {
    let w = World::new().await;
    let mail =
        json!({ "channel": "email", "to": "sam@cafe.com", "subject": "Hi", "body": "Hello" });
    let run = w
        .whole(&single("send_message", mail.clone()), json!({}))
        .await;
    assert_eq!(run["status"], "waiting", "{run}");
    assert_eq!(step(&run, "a")["wait"], "message");
    let m = w.answer_message("sent", "").await;
    assert_eq!(m.data["values"]["recipient"], "sam@cafe.com");
    assert_eq!(m.data["values"]["status"], "queued");
    let run = w.after(&text(&run["id"])).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(step(&run, "a")["output"]["status"], "sent");
    let kept = w.get(CEO, "~/m/messages").await;
    assert!(kept.to_string().contains("brevo"), "{kept}");
    // A refused one fails the step, and a retry of the run sends a new one.
    let run = w
        .whole(&single("send_message", mail.clone()), json!({}))
        .await;
    w.answer_message("failed", "The address bounced").await;
    let id = text(&run["id"]);
    says(&w.after(&id).await, "bounced");
    w.post(CEO, &format!("~/flow-runs/{id}/retry"), json!({}))
        .await;
    w.after(&id).await;
    assert_eq!(w.sent("workflows.messages.created").await.len(), 3);
    w.answer_message("delivered", "").await;
    assert_eq!(w.after(&id).await["status"], "succeeded");
    // Without waiting, and nonsense.
    let mut fast = mail.clone();
    fast["wait"] = json!(false);
    let run = w.whole(&single("send_message", fast), json!({})).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    for (channel, to, why) in [
        ("email", "nobody", "not an email"),
        ("sms", "12", "not a phone"),
    ] {
        let config = json!({ "channel": channel, "to": "{{input.to}}", "body": "x" });
        let d = with_inputs(
            single("send_message", config),
            json!([{ "key": "to", "kind": "text" }]),
        );
        says(&w.whole(&d, json!({ "to": to })).await, why);
    }
    // No answer within the time.
    let run = w.whole(&single("send_message", mail), json!({})).await;
    w.skip_time().await;
    assert_eq!(w.after(&text(&run["id"])).await["status"], "failed");
    w.h.drop().await;
}

#[tokio::test]
async fn colleagues_are_told_and_nobody_else() {
    let w = World::new().await;
    let config = json!({ "to": ["{{input.to}}"], "subject": "Hello", "message": "**Look**" });
    let d = with_inputs(
        single("notify", config),
        json!([{ "key": "to", "kind": "text" }]),
    );
    let run = w
        .whole(
            &d,
            json!({ "to": "Asha@acme.co, ravi@acme.co; asha@acme.co" }),
        )
        .await;
    assert_eq!(
        step(&run, "a")["output"]["to"],
        json!([ASHA, RAVI]),
        "{run}"
    );
    assert_eq!(w.sent("workflows.messages.created").await.len(), 2);
    let run = w.whole(&d, json!({ "to": "" })).await;
    assert_eq!(step(&run, "a")["output"]["to"], json!([CEO]), "{run}");
    let run = w.whole(&d, json!({ "to": "sam@cafe.com" })).await;
    says(&run, "not a colleague");
    w.h.drop().await;
}

#[tokio::test]
async fn the_team_is_told_in_slack_and_in_the_app_too() {
    let w = World::new().await;
    let on = |extra: Value| {
        let mut config = json!({ "to": [ASHA], "subject": "Hello", "message": "Look" });
        config
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        single("notify", config)
    };
    let both = json!({ "email": false, "slack": true, "slackChannel": "#ops", "app": true });
    let run = w.whole(&on(both), json!({})).await;
    assert_eq!(
        step(&run, "a")["output"]["ways"],
        json!(["slack", "app"]),
        "{run}"
    );
    let slack = w.sent("workflows.messages.created").await;
    assert_eq!(slack.len(), 1, "no email, one Slack message");
    assert_eq!(slack[0].data["values"]["channel"], "slack");
    assert_eq!(slack[0].data["values"]["recipient"], "#ops");
    let app = w.sent("workflows.notices.created").await;
    assert_eq!(app.len(), 1);
    assert_eq!(app[0].data["values"]["recipient"], ASHA);
    assert_eq!(app[0].data["values"]["title"], "Hello");
    let run = w.whole(&on(json!({ "slack": true })), json!({})).await;
    says(&run, "Name the Slack channel");
    let run = w.whole(&on(json!({ "email": false })), json!({})).await;
    says(&run, "Choose where to tell them");
    w.h.drop().await;
}

fn change(action: &str) -> Value {
    let record = if action == "update" { "lead-1" } else { "" };
    json!({ "portal": "crm", "module": "leads", "action": action, "record": record,
        "values": rows(json!({ "name": "Sam Roy", "phone": "98" })) })
}

#[tokio::test]
async fn records_of_other_portals_change_and_come_back() {
    let w = World::new().await;
    let d = draw(
        &[
            ("a", "change_record", change("update")),
            ("b", "change_record", change("create")),
        ],
        &["start>a", "a>b"],
    );
    let run = w.whole(&d, json!({})).await;
    assert_eq!(run["status"], "waiting", "{run}");
    let id = text(&run["id"]);
    let before = json!({ "name": "Sam", "phone": "12", "city": "Pune" });
    let after = json!({ "name": "Sam Roy", "phone": "98", "city": "Pune" });
    let done = json!({ "status": "done", "record": "lead-1", "before": before, "after": after, "error": null });
    let ask = w.answer_action(done).await;
    let v = &ask.data["values"];
    assert_eq!(
        (&v["portal"], &v["module"], &v["record"], &v["status"]),
        (
            &json!("crm"),
            &json!("leads"),
            &json!("lead-1"),
            &json!("queued")
        )
    );
    assert_eq!((&v["person"], &v["run"]), (&json!(CEO), &json!(id)));
    assert_ne!(v["platformAdmin"], json!(true));
    assert_eq!(v["values"], json!({ "name": "Sam Roy", "phone": "98" }));
    w.after(&id).await;
    let done = json!({ "status": "done", "record": "lead-2", "before": null, "after": after, "error": null });
    let ask = w.answer_action(done).await;
    assert_eq!(ask.data["values"]["action"], "create");
    assert_eq!(ask.data["values"]["record"], Value::Null);
    let run = w.after(&id).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(step(&run, "b")["output"]["record"], "lead-2");
    assert_eq!(run["undo"]["updates"].as_array().unwrap().len(), 1);
    assert_eq!(run["undo"]["created"][0]["record"], "lead-2");
    // Undo puts back only what this run set.
    let path = format!("~/flow-runs/{id}/undo");
    let undo = w.post(ADMIN, &path, json!({})).await;
    assert_eq!(undo["trigger"], "undo");
    let undo = text(&undo["id"]);
    w.after(&undo).await;
    let ask = w
        .answer_action(
            json!({ "status": "done", "record": "lead-1", "before": after, "after": before }),
        )
        .await;
    assert_eq!(
        ask.data["values"]["values"],
        json!({ "name": "Sam", "phone": "12" })
    );
    assert_eq!(ask.data["values"]["person"], ADMIN);
    assert_eq!(w.after(&undo).await["status"], "succeeded");
    let (s, said) = w.refused(CEO, Method::POST, &path, json!({})).await;
    assert_eq!((s, said.contains("already undone")), (409, true), "{said}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_refused_change_fails_the_run_and_only_its_portal_answers() {
    let w = World::new().await;
    let run = w
        .whole(&single("change_record", change("update")), json!({}))
        .await;
    let id = text(&run["id"]);
    let ask = w
        .sent("workflows.record-actions.created")
        .await
        .pop()
        .unwrap();
    let source = format!("workflows.record-actions:{}", text(&ask.data["id"]));
    let data =
        json!({ "id": "r", "values": { "status": "done", "record": "x" }, "source": source });
    // Not another portal, nor another organization.
    for (portal, org) in [("hr", "acme"), ("crm", "globex")] {
        let kind = format!("{portal}.record-action-results.created");
        let forged = Envelope::new(&kind, portal, org, CEO, 1, data.clone());
        w.h.send(forged).await;
        assert_eq!(w.after(&id).await["status"], "waiting");
    }
    w.answer_action(json!({ "status": "failed", "error": "The record does not exist." }))
        .await;
    says(&w.after(&id).await, "does not exist");
    let path = format!("~/flow-runs/{id}/undo");
    let (s, said) = w.refused(CEO, Method::POST, &path, json!({})).await;
    assert_eq!((s, said.contains("no record")), (409, true), "{said}");
    // An empty id never leaves the portal.
    let mut empty = change("update");
    empty["record"] = json!("{{input.none}}");
    let d = with_inputs(
        single("change_record", empty),
        json!([{ "key": "none", "kind": "text" }]),
    );
    says(&w.whole(&d, json!({})).await, "empty");
    assert_eq!(w.sent("workflows.record-actions.created").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_delete_is_brought_back_and_what_a_run_created_is_deleted_by_an_undo() {
    let w = World::new().await;
    let gone =
        json!({ "portal": "crm", "module": "leads", "action": "delete", "record": "lead-9" });
    let d = draw(
        &[
            ("a", "change_record", gone),
            ("b", "change_record", change("create")),
        ],
        &["start>a", "a>b"],
    );
    let run = w.whole(&d, json!({})).await;
    let id = text(&run["id"]);
    let ask = w
        .answer_action(
            json!({ "status": "done", "record": "lead-9", "before": { "name": "Old" }, "after": null }),
        )
        .await;
    assert_eq!(ask.data["values"]["action"], "delete");
    assert_eq!(ask.data["values"]["record"], "lead-9");
    w.after(&id).await;
    let made =
        json!({ "status": "done", "record": "lead-2", "before": null, "after": { "name": "Sam" } });
    w.answer_action(made).await;
    let run = w.after(&id).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(run["undo"]["updates"][0]["changed"], "crm.leads:lead-9");
    assert_eq!(run["undo"]["created"][0]["record"], "lead-2");

    // Without the tick the record it created stays; with it, it goes after the deleted one is back.
    let path = format!("~/flow-runs/{id}/undo");
    let undo = w.post(ADMIN, &path, json!({ "deleteCreated": true })).await;
    let undo = text(&undo["id"]);
    w.after(&undo).await;
    let ask = w.answer_action(json!({ "status": "done", "record": "lead-9", "before": null, "after": { "name": "Old" } })).await;
    assert_eq!(ask.data["values"]["action"], "restore");
    assert_eq!(ask.data["values"]["record"], "lead-9");
    assert_eq!(ask.data["values"]["person"], ADMIN);
    w.after(&undo).await;
    let ask = w
        .answer_action(json!({ "status": "done", "record": "lead-2", "before": { "name": "Sam" }, "after": null }))
        .await;
    assert_eq!(ask.data["values"]["action"], "delete");
    assert_eq!(ask.data["values"]["record"], "lead-2");
    assert_eq!(w.after(&undo).await["status"], "succeeded");
    w.h.drop().await;
}

#[tokio::test]
async fn an_undo_without_the_tick_leaves_created_records_and_may_have_nothing_to_do() {
    let w = World::new().await;
    let run = w
        .whole(&single("change_record", change("create")), json!({}))
        .await;
    let id = text(&run["id"]);
    let made =
        json!({ "status": "done", "record": "lead-2", "before": null, "after": { "name": "Sam" } });
    w.answer_action(made).await;
    w.after(&id).await;
    let path = format!("~/flow-runs/{id}/undo");
    let (s, said) = w.refused(ADMIN, Method::POST, &path, json!({})).await;
    assert_eq!((s, said.contains("no record")), (409, true), "{said}");
    let undo = w.post(ADMIN, &path, json!({ "deleteCreated": true })).await;
    assert_eq!(undo["trigger"], "undo");
    w.h.drop().await;
}

async fn open_question(w: &World, who: &str) -> Value {
    let asks = w.get(who, "~/flow-approvals?status=open").await;
    asks["items"][0].clone()
}

#[tokio::test]
async fn workflows_run_each_other() {
    let w = World::new().await;
    let child = draw(
        &[
            (
                "ask",
                "approval",
                json!({ "title": "Go?", "approvers": [ADMIN] }),
            ),
            ("end", "finish", json!({ "output": "{{input.n}}" })),
        ],
        &["start>ask", "ask.approved>end"],
    );
    let child = with_inputs(
        child,
        json!([{ "key": "n", "kind": "number", "required": true }]),
    );
    let id = w.live("Child", &child).await;
    let parent = |n: &str| {
        single(
            "run_workflow",
            json!({ "workflow": id, "inputs": rows(json!({ "n": n })) }),
        )
    };
    let run = w.whole(&parent("4"), json!({})).await;
    assert_eq!(run["status"], "waiting", "{run}");
    assert_eq!(step(&run, "a")["wait"], "run");
    assert_eq!(run["children"][0]["name"], "Child");
    let ask = text(&open_question(&w, ADMIN).await["id"]);
    w.post(
        ADMIN,
        &format!("~/flow-approvals/{ask}"),
        json!({ "choice": "approved" }),
    )
    .await;
    let run = w.after(&text(&run["id"])).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(step(&run, "a")["output"]["output"], 4);
    // Wrong inputs fail the step with the reason.
    let run = w.whole(&parent("many"), json!({})).await;
    says(&run, "n: ");
    // Stopping the parent stops the child.
    let run = w.whole(&parent("5"), json!({})).await;
    let child = text(&run["children"][0]["id"]);
    let path = format!("~/flow-runs/{}/stop", text(&run["id"]));
    w.post(CEO, &path, json!({})).await;
    assert_eq!(w.after(&child).await["status"], "stopped");
    // A child that stops fails its parent.
    let run = w.whole(&parent("6"), json!({})).await;
    let child = text(&run["children"][0]["id"]);
    w.post(CEO, &format!("~/flow-runs/{child}/stop"), json!({}))
        .await;
    says(&w.after(&text(&run["id"])).await, "Child");
    w.h.drop().await;
}

#[tokio::test]
async fn approvals_are_answered_by_the_right_people_once() {
    let w = World::new().await;
    let d = draw(
        &[
            (
                "a",
                "approval",
                json!({ "title": "Pay {{input.n}}?", "approvers": [ASHA], "expiresHours": 5,
                    "whenExpired": "branch" }),
            ),
            ("yes", "merge", json!({})),
            ("no", "merge", json!({})),
            ("late", "merge", json!({})),
        ],
        &[
            "start>a",
            "a.approved>yes",
            "a.rejected>no",
            "a.expired>late",
        ],
    );
    let d = with_inputs(d, json!([{ "key": "n", "kind": "number" }]));
    let run = w.whole(&d, json!({ "n": 50 })).await;
    assert_eq!(run["status"], "waiting", "{run}");
    // Asha is asked by email, sees the question and is the only member who does.
    let mails = w.sent("workflows.messages.created").await;
    assert_eq!(mails[0].data["values"]["recipient"], ASHA);
    let ask = open_question(&w, ASHA).await;
    assert_eq!(ask["title"], "Pay 50?");
    assert_eq!(open_question(&w, RAVI).await, Value::Null);
    let path = format!("~/flow-approvals/{}", text(&ask["id"]));
    let yes = json!({ "choice": "approved", "comment": "Fine" });
    assert!(w.refused(RAVI, Method::POST, &path, yes.clone()).await.0 >= 403);
    let wrong = json!({ "choice": "maybe" });
    assert_eq!(w.refused(ASHA, Method::POST, &path, wrong).await.0, 400);
    w.post(ASHA, &path, yes.clone()).await;
    assert_eq!(w.refused(ASHA, Method::POST, &path, yes).await.0, 409);
    let run = w.after(&text(&run["id"])).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(step(&run, "a")["exit"], "approved");
    assert_eq!(run["approvals"][0]["by"], ASHA);
    let closed = w.get(ASHA, "~/flow-approvals?status=closed").await;
    assert_eq!(closed["items"][0]["comment"], "Fine");
    // Nobody answers in time.
    let run = w.whole(&d, json!({ "n": 60 })).await;
    let ask = text(&open_question(&w, ASHA).await["id"]);
    w.skip_time().await;
    let run = w.after(&text(&run["id"])).await;
    assert_eq!(step(&run, "a")["exit"], "expired", "{run}");
    let path = format!("~/flow-approvals/{ask}");
    let yes = json!({ "choice": "approved" });
    assert_eq!(w.refused(ASHA, Method::POST, &path, yes).await.0, 409);
    // A stopped run asks nobody any more.
    let run = w.whole(&d, json!({ "n": 70 })).await;
    let stop = format!("~/flow-runs/{}/stop", text(&run["id"]));
    w.post(CEO, &stop, json!({})).await;
    assert_eq!(open_question(&w, ASHA).await, Value::Null);
    w.h.drop().await;
}
