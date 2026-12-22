//! What starts a run: events of any portal, schedules, templates that really run.

use super::*;
use portal_engine::testing::definition_event;

fn on_lead(rules: Value, once: bool) -> Drawing {
    let mut d = with_inputs(
        single("set_values", set(json!({ "who": "{{event.values.name}}" }))),
        json!([{ "key": "name", "kind": "text" }, { "key": "n", "kind": "number", "default": 7 }]),
    );
    d.starts.events = serde_json::from_value(
        json!([{ "event": "crm.leads.updated", "rules": rules, "once": once }]),
    )
    .unwrap();
    d
}

fn lead(org: &str, hops: u32, id: &str, name: &str) -> Envelope {
    let values = json!({ "name": name, "city": "Pune" });
    event("crm.leads.updated", org, hops, id, values, json!(["city"]))
}

async fn runs_of(w: &World, id: &str) -> Vec<Value> {
    let v = w
        .get(CEO, &format!("~/flow-runs?workflow={id}&pageSize=50"))
        .await;
    v["items"].as_array().unwrap().clone()
}

#[tokio::test]
async fn an_event_starts_a_run_once_when_its_values_match() {
    let w = World::new().await;
    let rules = json!([{ "left": "city", "op": "changed" }, { "left": "name", "op": "contains", "right": "sam" }]);
    let id = w.live("Leads", &on_lead(rules, false)).await;
    w.draft(CEO, "Not live", &on_lead(json!([]), false)).await;
    let ev = lead("acme", 0, "l1", "Sam");
    // The same event twice, a value that does not fit, another organization.
    w.h.send(ev.clone()).await;
    w.h.send(ev).await;
    w.h.send(lead("acme", 0, "l2", "Tara")).await;
    w.h.send(lead("globex", 0, "l3", "Sam")).await;
    let all = w.get(CEO, "~/flow-runs?pageSize=50").await;
    assert_eq!(all["total"], 1, "{all}");
    let run = runs_of(&w, &id).await.remove(0);
    assert_eq!(run["trigger"], "event");
    let run = w.after(&text(&run["id"])).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(step(&run, "a")["output"], json!({ "who": "Sam" }));
    // An input takes the field of the same name, else its own default.
    assert_eq!(run["inputs"], json!({ "name": "Sam", "n": 7 }));
    assert_eq!(run["event"]["id"], "l1");
    // It is offered to the pickers from now on, with its fields.
    let catalog = w.get(ASHA, "~/flow-catalog").await;
    let seen = catalog["seen"].to_string();
    assert!(
        seen.contains("crm.leads.updated") && seen.contains("city"),
        "{seen}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn chains_of_events_end_and_a_workflow_does_not_start_itself() {
    let w = World::new().await;
    let id = w.live("Leads", &on_lead(json!([]), false)).await;
    w.h.send(lead("acme", 4, "far", "Sam")).await;
    assert!(runs_of(&w, &id).await.is_empty());
    w.h.send(lead("acme", 2, "near", "Sam")).await;
    assert_eq!(runs_of(&w, &id).await.len(), 1);
    // Its own change of a lead comes back as an event: no new run.
    let mut d = on_lead(json!([]), false);
    d.nodes[1].kind = "change_record".into();
    d.nodes[1].config =
        json!({ "portal": "crm", "module": "leads", "action": "update", "record": "{{event.id}}",
        "values": rows(json!({ "city": "Goa" })) })
        .as_object()
        .unwrap()
        .clone();
    let own = w.live("Mover", &d).await;
    w.h.send(lead("acme", 0, "l7", "Sam")).await;
    w.work().await;
    let ask = w
        .sent("workflows.record-actions.created")
        .await
        .pop()
        .unwrap();
    assert_eq!(ask.data["values"]["record"], "l7");
    assert_eq!(ask.hops, 1);
    w.h.send(lead("acme", 2, "l7", "Sam")).await;
    assert_eq!(runs_of(&w, &own).await.len(), 1);
    // A person's change later does start it.
    w.h.send(lead("acme", 0, "l7", "Sam")).await;
    assert_eq!(runs_of(&w, &own).await.len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn one_run_per_record_and_private_values_stay_out() {
    let w = World::new().await;
    let id = w.live("Once", &on_lead(json!([]), true)).await;
    w.h.send(lead("acme", 0, "l1", "Sam")).await;
    w.h.send(lead("acme", 0, "l1", "Sam")).await;
    w.h.send(lead("acme", 0, "l2", "Sam")).await;
    assert_eq!(runs_of(&w, &id).await.len(), 2);
    let mut d = single("merge", json!({}));
    d.starts.events = serde_json::from_value(json!([{ "event": "hr.leave.created" }])).unwrap();
    let id = w.live("Leave", &d).await;
    let values = json!({ "employee": ASHA, "reason": "A private matter", "mood": "A newer field" });
    w.h.send(event(
        "hr.leave.created",
        "acme",
        0,
        "x1",
        values,
        json!([]),
    ))
    .await;
    let run = text(&runs_of(&w, &id).await[0]["id"]);
    let run = w.after(&run).await;
    assert!(run.to_string().contains(ASHA), "{run}");
    assert!(!run.to_string().contains("private matter"), "{run}");
    assert!(!run.to_string().contains("newer field"), "{run}");
    // A start that a limit refuses is said on the workflow.
    let mut d = on_lead(json!([]), false);
    d.limits.runs_per_day = 1;
    let id = w.live("Few", &d).await;
    w.h.send(lead("acme", 0, "l8", "Sam")).await;
    w.h.send(lead("acme", 0, "l9", "Sam")).await;
    assert_eq!(runs_of(&w, &id).await.len(), 1);
    let v = w.get(CEO, &format!("~/flows/{id}")).await;
    assert!(text(&v["live"]["skipped"]).contains("24 hours"), "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_portal_starts_nothing_until_it_says_what_it_is_made_of() {
    let w = World::silent(None).await;
    let id = w.live("Leads", &on_lead(json!([]), false)).await;
    let on = |kind: &str| {
        let mut d = single("merge", json!({}));
        d.starts.events = serde_json::from_value(json!([{ "event": kind }])).unwrap();
        d
    };
    w.h.send(lead("acme", 0, "l1", "Sam")).await;
    assert!(runs_of(&w, &id).await.is_empty());
    let v = w.get(CEO, &format!("~/flows/{id}")).await;
    assert!(
        text(&v["live"]["skipped"]).starts_with("crm did not say"),
        "{v}"
    );
    // The picker learns that the event exists, not what is in it.
    let seen = w.get(ASHA, "~/flow-catalog").await["seen"].to_string();
    assert!(
        seen.contains("crm.leads.updated") && !seen.contains("city"),
        "{seen}"
    );

    let mut crm = definition_event("crm");
    let leads = crm.data["modules"].as_array_mut().unwrap();
    let leads = leads.iter_mut().find(|m| m["id"] == "leads").unwrap();
    let key = leads["titleField"].clone();
    let fields = leads["fields"].as_array_mut().unwrap();
    fields.iter_mut().find(|f| f["key"] == key).unwrap()["private"] = json!(true);
    w.h.send(definition_event("crm")).await;
    w.h.send(lead("acme", 0, "l2", "Sam")).await;
    let run = text(&runs_of(&w, &id).await[0]["id"]);
    let run = w.after(&run).await;
    assert_eq!(
        (&run["event"]["id"], &run["event"]["title"]),
        (&json!("l2"), &json!("Cafe Blue"))
    );
    assert_eq!(run["event"]["values"]["city"], "Pune");

    // Its name is private from now on: neither the field nor the title made of it gets out.
    crm.data["since"] = json!(crm.data["since"].as_i64().unwrap() + 1000);
    w.h.send(crm).await;
    w.h.send(lead("acme", 0, "l3", "Sam")).await;
    let all = runs_of(&w, &id).await;
    assert_eq!(all.len(), 2);
    let mut last = Value::Null;
    for r in &all {
        let run = w.after(&text(&r["id"])).await;
        if run["event"]["id"] == "l3" {
            last = run;
        }
    }
    assert_eq!(last["event"]["values"], json!({ "city": "Pune" }), "{last}");
    assert!(!last.to_string().contains("Cafe Blue"), "{last}");

    // An event of a module its portal did not name starts a run without its values.
    let id = w.live("Quotes", &on("crm.quote-links.created")).await;
    let values = json!({ "amount": "Rs 47 only" });
    w.h.send(event(
        "crm.quote-links.created",
        "acme",
        0,
        "q1",
        values,
        json!([]),
    ))
    .await;
    let run = text(&runs_of(&w, &id).await[0]["id"]);
    let run = w.after(&run).await;
    assert_eq!(run["event"]["values"], json!({}), "{run}");
    assert!(!run.to_string().contains("Rs 47 only"), "{run}");
    w.h.drop().await;
}

async fn due_now(w: &World, id: &str, seconds: i64) {
    store::of(&w.h.records)
        .schedules()
        .update_one(
            doc! { "_id": id },
            doc! { "$set": { "nextAt": later(-seconds) } },
        )
        .await
        .unwrap();
    w.tick().await;
}

#[tokio::test]
async fn schedules_start_runs_in_their_own_time_zone() {
    let w = World::new().await;
    let d = with_inputs(
        single("merge", json!({})),
        json!([{ "key": "n", "kind": "number", "required": true }]),
    );
    let id = w.live("Daily", &d).await;
    let plan = json!({ "workflow": id, "name": "Morning", "cron": "30 9 * * mon-fri", "zone": "Asia/Kolkata",
        "inputs": { "n": 3 }, "enabled": true, "maxRuns": 2 });
    assert_eq!(
        w.refused(ASHA, Method::POST, "~/flow-schedules", plan.clone())
            .await
            .0,
        403
    );
    let mut bad = plan.clone();
    for (key, v) in [
        ("name", json!(" ")),
        ("cron", json!("99 * * * *")),
        ("zone", json!("Mars/Base")),
        ("workflow", json!("nope")),
        ("startsOn", json!("2027-13-01")),
        ("maxRuns", json!(-1)),
    ] {
        bad[key] = v;
    }
    let (s, v) = w
        .call(CEO, Method::POST, "~/flow-schedules", Some(bad))
        .await;
    assert!(s.is_client_error());
    for key in ["name", "cron", "zone", "workflow", "startsOn", "maxRuns"] {
        assert!(v["fields"][key].is_string(), "{key}: {v}");
    }
    let mut without = plan.clone();
    without["inputs"] = json!({});
    assert!(
        w.call(CEO, Method::POST, "~/flow-schedules", Some(without))
            .await
            .0
            .is_client_error()
    );
    let made = w.post(ADMIN, "~/flow-schedules", plan.clone()).await;
    // 09:30 in India is 04:00 UTC.
    assert!(text(&made["nextAt"]).contains("T04:00:00"), "{made}");
    let seen = w
        .get(
            CEO,
            "~/flow-schedules/preview?cron=30%209%20*%20*%20mon-fri&zone=Asia/Kolkata",
        )
        .await;
    assert_eq!(seen["next"].as_array().unwrap().len(), 5);
    assert!(text(&seen["next"][0]["local"]).contains("09:30"), "{seen}");
    assert_eq!(
        w.call(
            CEO,
            Method::GET,
            "~/flow-schedules/preview?cron=x&zone=UTC",
            None
        )
        .await
        .0,
        400
    );
    let plan_id = text(&made["id"]);
    w.tick().await;
    assert!(runs_of(&w, &id).await.is_empty());
    due_now(&w, &plan_id, 5).await;
    let run = runs_of(&w, &id).await.remove(0);
    assert_eq!(
        (&run["trigger"], &run["triggerLabel"]),
        (&json!("schedule"), &json!("Morning"))
    );
    assert_eq!(
        w.after(&text(&run["id"])).await["inputs"],
        json!({ "n": 3 })
    );
    // Missed by hours: skipped, and said so.
    due_now(&w, &plan_id, 9000).await;
    assert_eq!(runs_of(&w, &id).await.len(), 1);
    let all = w.get(ASHA, "~/flow-schedules").await;
    assert!(text(&all["items"][0]["note"]).contains("Skipped"), "{all}");
    // The second run is its last.
    due_now(&w, &plan_id, 5).await;
    let all = w.get(CEO, "~/flow-schedules").await;
    assert_eq!(all["items"][0]["enabled"], false, "{all}");
    assert_eq!(all["items"][0]["runs"], 2);
    // Changing one needs the version it was read with.
    let path = format!("~/flow-schedules/{plan_id}");
    let mut next = plan.clone();
    next["version"] = json!(0);
    assert_eq!(
        w.refused(CEO, Method::PUT, &path, next.clone()).await.0,
        409
    );
    next["version"] = all["items"][0]["version"].clone();
    next["maxRuns"] = json!(0);
    next["endsOn"] = json!("2020-01-01");
    let saved = w.put(CEO, &path, next).await;
    assert_eq!(saved["enabled"], false, "{saved}");
    for (who, code) in [(ASHA, 403), (BOSS, 403)] {
        let (s, _) = w.call(who, Method::DELETE, &path, None).await;
        assert_eq!(s, code);
    }
    let (s, _) = w.call(CEO, Method::DELETE, &path, None).await;
    assert!(s.is_success());
    assert_eq!(w.get(CEO, "~/flow-schedules").await["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn a_schedule_of_a_paused_workflow_says_why_it_did_not_start() {
    let w = World::new().await;
    let id = w.live("Daily", &single("merge", json!({}))).await;
    let plan = json!({ "workflow": id, "name": "Hourly", "cron": "0 * * * *", "zone": "UTC", "enabled": true });
    let plan = text(&w.post(CEO, "~/flow-schedules", plan).await["id"]);
    let (s, _) = w
        .call(CEO, Method::DELETE, &format!("~/flows/{id}/live"), None)
        .await;
    assert!(s.is_success());
    due_now(&w, &plan, 5).await;
    let all = w.get(CEO, "~/flow-schedules").await;
    assert!(text(&all["items"][0]["note"]).contains("not live"), "{all}");
    assert_eq!(all["items"][0]["enabled"], true);
    // Deleting the workflow takes its schedules along.
    let (s, _) = w
        .call(CEO, Method::DELETE, &format!("~/flows/{id}"), None)
        .await;
    assert!(s.is_success());
    assert_eq!(w.get(CEO, "~/flow-schedules").await["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn a_run_says_which_call_it_is_about() {
    let w = World::new().await;
    let on = |kind: &str| {
        let mut d = single("set_values", set(json!({ "x": 1 })));
        d.starts.events = serde_json::from_value(json!([{ "event": kind }])).unwrap();
        d
    };
    w.live("Calls", &on("communications.calls.created")).await;
    w.live("Lines", &on("communications.call-events.created"))
        .await;
    w.live("Leads", &on_lead(json!([]), false)).await;
    let ring = json!({ "contact": "Asha", "reference": "CA77" });
    w.h.send(event(
        "communications.calls.created",
        "acme",
        0,
        "call1",
        ring,
        json!([]),
    ))
    .await;
    let line = json!({ "call": "call2", "message": "Routed" });
    w.h.send(event(
        "communications.call-events.created",
        "acme",
        0,
        "e1",
        line,
        json!([]),
    ))
    .await;
    w.h.send(lead("acme", 0, "l1", "Sam")).await;
    w.work().await;
    let told = w.sent("workflows.runs.updated").await;
    let call = |name: &str| {
        let ev = told.iter().find(|e| e.data["values"]["name"] == name);
        ev.unwrap().data["values"]["call"].clone()
    };
    assert_eq!(call("Calls"), "call1");
    assert_eq!(call("Lines"), "call2");
    // A run that has nothing to do with a call does not say so.
    assert!(call("Leads").is_null());
    // A person can hand a call to a run as an input: the carrier's reference works too.
    let d = with_inputs(
        single("set_values", set(json!({ "x": 1 }))),
        json!([{ "key": "call", "kind": "text" }]),
    );
    w.whole(&d, json!({ "call": " CA88 " })).await;
    let told = w.sent("workflows.runs.updated").await;
    assert_eq!(told.last().unwrap().data["values"]["call"], "CA88");
    w.h.drop().await;
}
