//! Steps an owner or admin trusts, and AI's ideas for a workflow.

use super::agent::{lead, turn};
use super::thinking::with_ai;
use super::*;

fn change(city: &str) -> Value {
    json!({ "portal": "crm", "module": "leads", "action": "update", "record": "l1",
        "values": rows(json!({ "city": city })) })
}

async fn asks_first(w: &World) {
    let mut settings = w.get(CEO, "~/flow-settings").await["settings"].clone();
    settings["askFirst"] = json!(["crm"]);
    w.put(CEO, "~/flow-settings", settings).await;
}

/// What the only step waits for in a new run.
async fn waits(w: &World, flow: &str) -> Value {
    let run = w.run(CEO, flow, json!({})).await;
    step(&w.after(&run).await, "a")["wait"].clone()
}

#[tokio::test]
async fn a_trusted_step_does_not_ask_until_it_is_changed() {
    let w = World::new().await;
    asks_first(&w).await;
    let d = single("change_record", change("Goa"));
    let flow = w.live("Sort", &d).await;
    let path = format!("~/flows/{flow}/trust");
    assert_eq!(waits(&w, &flow).await, "allow");
    let ask = w.get(ADMIN, "~/flow-approvals").await["items"][0].clone();
    let answer = format!("~/flow-approvals/{}", text(&ask["id"]));
    w.post(ADMIN, &answer, json!({ "choice": "allow" })).await;
    let yes = json!({ "node": "a", "trusted": true, "revision": 1 });
    // Only a person who manages the organization gives it, to a step that is there.
    assert_eq!(
        w.refused(ASHA, Method::PUT, &path, yes.clone()).await.0,
        403
    );
    for node in ["start", "gone"] {
        let odd = json!({ "node": node, "trusted": true, "revision": 1 });
        assert_eq!(w.refused(ADMIN, Method::PUT, &path, odd).await.0, 400);
    }
    let v = w.get(ASHA, &path).await;
    assert_eq!(
        (&v["mayChange"], &v["items"][0]["trusted"]),
        (&json!(false), &json!(false))
    );
    let v = w.put(ADMIN, &path, yes.clone()).await;
    let one = &v["items"][0];
    assert_eq!((&one["trusted"], &one["by"]), (&json!(true), &json!(ADMIN)));
    assert_eq!((&one["allowed"], &one["refused"]), (&json!(1), &json!(0)));
    assert_eq!(waits(&w, &flow).await, "record");
    // Another name is the same step; other settings are not.
    let save = async |base: i64, d: &Drawing| {
        let body = json!({ "base": base, "drawing": d });
        w.put(CEO, &format!("~/flows/{flow}/drawing"), body).await;
        w.post(CEO, &format!("~/flows/{flow}/live"), json!({}))
            .await;
    };
    let mut named = d.clone();
    named.nodes[1].title = "Move the lead".into();
    save(1, &named).await;
    assert_eq!(waits(&w, &flow).await, "record");
    save(2, &single("change_record", change("Pune"))).await;
    assert_eq!(waits(&w, &flow).await, "allow");
    let v = w.get(CEO, &path).await;
    let one = &v["items"][0];
    assert_eq!(
        (&one["trusted"], &one["changed"]),
        (&json!(false), &json!(true))
    );
    // Nobody trusts a version they did not look at.
    assert_eq!(w.refused(ADMIN, Method::PUT, &path, yes).await.0, 409);
    let no = json!({ "node": "a", "trusted": false, "revision": 3 });
    let v = w.put(ADMIN, &path, no).await;
    assert_eq!(v["items"][0]["by"], Value::Null);
    w.h.drop().await;
}

#[tokio::test]
async fn trust_stays_in_its_organization_and_goes_with_the_workflow() {
    let w = World::new().await;
    asks_first(&w).await;
    let flow = w
        .draft(CEO, "Sort", &single("change_record", change("Goa")))
        .await;
    let yes = json!({ "node": "a", "trusted": true, "revision": 1 });
    w.put(CEO, &format!("~/flows/{flow}/trust"), yes.clone())
        .await;
    let other = format!("/api/o/globex/flows/{flow}/trust");
    assert_eq!(w.refused(BOSS, Method::PUT, &other, yes).await.0, 404);
    assert_eq!(w.call(BOSS, Method::GET, &other, None).await.0, 404);
    w.call(CEO, Method::DELETE, &format!("~/flows/{flow}"), None)
        .await;
    let left = store::of(&w.h.records)
        .trust()
        .count_documents(doc! {})
        .await;
    assert_eq!(left.unwrap(), 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_trusted_agent_acts_without_asking() {
    let w = World::new().await;
    asks_first(&w).await;
    let config = json!({ "goal": "Sort it", "records": ["crm.leads"], "message": true });
    let flow = w.live("Agent", &single("agent", config)).await;
    let yes = json!({ "node": "a", "trusted": true, "revision": 1 });
    w.put(CEO, &format!("~/flows/{flow}/trust"), yes).await;
    let run = w.run(CEO, &flow, json!({})).await;
    let mail =
        json!({ "channel": "email", "to": "sam@cafe.com", "subject": "Hi", "message": "Hello" });
    let answers = [
        turn("send_message", mail),
        turn("change_record", lead("Goa")),
    ];
    let run = with_ai(&w, &run, &[Ok(&answers[0]), Ok(&answers[1])]).await;
    assert_eq!(step(&run, "a")["wait"], "record", "{run}");
    assert_eq!(super::agent::mails(&w, "sam@cafe.com").await.len(), 1);
    assert_eq!(w.get(CEO, "~/flow-approvals").await["items"], json!([]));
    w.h.drop().await;
}

fn idea(title: &str) -> Value {
    json!({ "title": title, "detail": "It failed twice", "impact": "high", "request": "Try the request again three times" })
}

#[tokio::test]
async fn ideas_are_asked_for_applied_once_and_dismissed() {
    let w = World::new().await;
    let d = single("send_message", json!({ "to": "{{input.x}}", "body": "Hi" }));
    let d = with_inputs(d, json!([{ "key": "x", "kind": "text" }]));
    let flow = w.live("Mail", &d).await;
    let path = format!("~/flows/{flow}/ideas");
    // Nothing has run, so there is nothing to learn from.
    assert_eq!(w.refused(CEO, Method::POST, &path, json!({})).await.0, 409);
    let run = w.run(CEO, &flow, json!({ "x": "nobody" })).await;
    says(&w.after(&run).await, "not an email");
    assert_eq!(w.refused(ASHA, Method::POST, &path, json!({})).await.0, 403);
    let said =
        json!({ "ideas": [idea("Check the address"), idea("Try again"), { "title": "Empty" }] })
            .to_string();
    let (v, _) = tokio::join!(
        w.post(CEO, &path, json!({})),
        w.h.ai_reply("acme", Ok(&said), 10)
    );
    assert_eq!(v["items"].as_array().unwrap().len(), 2, "{v}");
    let asked = w.sent("workflows.ai-requests.created").await.pop().unwrap();
    let asked = asked.data.to_string();
    assert!(asked.contains("1 times at a"), "{asked}");
    let of = |title: &str, v: &Value| {
        let all = v["items"].as_array().unwrap().clone();
        all.into_iter().find(|i| i["title"] == title).unwrap()
    };
    let first = format!("{path}/{}", text(&of("Check the address", &v)["id"]));
    // A drawing that does not work is not saved, and the idea can be used again.
    let mut bad = serde_json::to_value(&d).unwrap();
    bad["name"] = json!("Mail");
    bad["nodes"][1]["config"] = json!({});
    let bad = bad.to_string();
    let ((s, why), ()) = tokio::join!(w.refused(CEO, Method::POST, &first, json!({})), async {
        w.h.ai_reply("acme", Ok(&bad), 10).await;
        w.h.ai_reply("acme", Ok(&bad), 10).await;
    });
    assert_eq!(s, 502, "{why}");
    // Two presses at once: one draws, the other is told.
    let mut good = serde_json::to_value(&d).unwrap();
    good["name"] = json!("Mail");
    good["nodes"][1]["config"]["retries"] = json!(3);
    let good = good.to_string();
    let press = || w.call(CEO, Method::POST, &first, Some(json!({})));
    let (one, two, _) = tokio::join!(press(), press(), w.h.ai_reply("acme", Ok(&good), 10));
    let mut codes = [one.0.as_u16(), two.0.as_u16()];
    codes.sort_unstable();
    assert_eq!(codes, [200, 409], "{one:?} {two:?}");
    let v = w.get(CEO, &format!("~/flows/{flow}")).await;
    assert_eq!(
        (&v["revision"], &v["live"]["revision"]),
        (&json!(2), &json!(1))
    );
    let v = w.get(CEO, &format!("~/flows/{flow}/revisions")).await;
    assert_eq!(v["items"][0]["note"], "Idea: Check the address");
    let v = w.get(CEO, &path).await;
    let used = of("Check the address", &v);
    assert_eq!(
        (&used["status"], &used["revision"]),
        (&json!("applied"), &json!(2))
    );
    // Dismissed once; not from another organization.
    let second = format!("{path}/{}", text(&of("Try again", &v)["id"]));
    let other = second.replacen('~', "/api/o/globex", 1);
    assert_eq!(w.call(BOSS, Method::DELETE, &other, None).await.0, 404);
    assert_eq!(w.call(CEO, Method::DELETE, &second, None).await.0, 200);
    assert_eq!(w.call(CEO, Method::DELETE, &second, None).await.0, 409);
    let (s, ()) = tokio::join!(w.refused(CEO, Method::POST, &path, json!({})), async {
        w.h.ai_reply("acme", Ok("No idea"), 10).await;
    });
    assert_eq!(s.0, 502);
    w.h.drop().await;
}
