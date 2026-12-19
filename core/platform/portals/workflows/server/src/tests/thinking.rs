//! Steps that ask AI, decisions and what people think of them, changes that ask first, and the AI builder.

use super::*;

/// Runs a workflow while AI answers each question in turn.
pub async fn with_ai(w: &World, run: &str, answers: &[Result<&str, &str>]) -> Value {
    let reply = async {
        for a in answers {
            w.h.ai_reply("acme", *a, 40).await;
        }
    };
    tokio::join!(w.work(), reply);
    w.after(run).await
}

pub async fn start(w: &World, d: &Drawing) -> String {
    let id = w.live("Think", d).await;
    w.run(CEO, &id, json!({})).await
}

#[tokio::test]
async fn ai_writes_text_and_data() {
    let w = World::new().await;
    let shape = rows(json!({ "city": "Where they live" }));
    let d = draw(
        &[
            ("a", "ai_write", json!({ "prompt": "Greet Sam" })),
            (
                "b",
                "ai_write",
                json!({ "prompt": "Read {{steps.a.text}}", "format": "json", "shape": shape }),
            ),
            (
                "c",
                "set_values",
                set(json!({ "x": "{{steps.b.data.city}}" })),
            ),
        ],
        &["start>a", "a>b", "b>c"],
    );
    let run = start(&w, &d).await;
    let answers = [Ok(" Hello Sam "), Ok("Sure: {\"city\": \"Pune\"}")];
    let run = with_ai(&w, &run, &answers).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(step(&run, "a")["output"], json!({ "text": "Hello Sam" }));
    assert_eq!(step(&run, "c")["output"], json!({ "x": "Pune" }));
    assert_eq!(run["tokens"], 80);
    // AI that cannot answer fails the step with its reason.
    let d = single("ai_write", json!({ "prompt": "Greet" }));
    let run = start(&w, &d).await;
    let run = with_ai(&w, &run, &[Err("No AI provider is connected")]).await;
    says(&run, "No AI provider");
    // More tokens than one run may use.
    let mut d = draw(
        &[
            ("a", "ai_write", json!({ "prompt": "One" })),
            ("b", "ai_write", json!({ "prompt": "Two" })),
        ],
        &["start>a", "a>b"],
    );
    d.limits.max_tokens = 30;
    let run = start(&w, &d).await;
    let run = with_ai(&w, &run, &[Ok("One")]).await;
    assert_eq!(run["status"], "failed", "{run}");
    says(&run, "token");
    w.h.drop().await;
}

fn decide(unsure: &str) -> Drawing {
    let config = json!({ "question": "Is it urgent?", "context": "The shop is on fire", "minConfidence": 70,
        "whenUnsure": unsure,
        "options": [{ "key": "yes", "label": "Yes" }, { "key": "no", "label": "No" }] });
    let mut edges = vec!["start>a", "a.yes>hot", "a.no>cold"];
    if unsure == "branch" {
        edges.push("a.unsure>cold");
    }
    draw(
        &[
            ("a", "ai_decide", config),
            ("hot", "merge", json!({})),
            ("cold", "merge", json!({})),
        ],
        &edges,
    )
}

#[tokio::test]
async fn ai_decides_and_people_judge_it() {
    let w = World::new().await;
    let run = start(&w, &decide("ask")).await;
    let sure = r#"{"choice":"yes","confidence":93.4,"reason":"Fire"}"#;
    let run = with_ai(&w, &run, &[Ok(sure)]).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    let out = &step(&run, "a")["output"];
    assert_eq!(
        (&out["choice"], &out["madeBy"]),
        (&json!("yes"), &json!("ai"))
    );
    assert_eq!(out["confidence"].as_f64(), Some(93.0));
    assert_eq!(step(&run, "hot")["status"], "succeeded");
    let kept = w.get(CEO, "~/m/decisions").await;
    let one = &kept["items"][0];
    assert_eq!(one["values"]["verdict"], "pending", "{kept}");
    // Members see what AI chose in their own runs only.
    let theirs = w.get(ASHA, "~/m/decisions").await;
    assert_eq!(theirs["total"], 0, "{theirs}");
    let path = format!("~/flow-decisions/{}", text(&one["id"]));
    let wrong = json!({ "right": false, "better": "no", "lesson": "Small fires can wait" });
    assert_eq!(
        w.refused(ASHA, Method::POST, &path, wrong.clone()).await.0,
        403
    );
    let odd = json!({ "right": false, "better": "maybe" });
    assert_eq!(w.refused(CEO, Method::POST, &path, odd).await.0, 400);
    let v = w.post(CEO, &path, wrong).await;
    assert_eq!(v["values"]["verdict"], "wrong");
    assert_eq!(v["values"]["better"], "no");
    // The next decision hears the lesson.
    let run = start(&w, &decide("ask")).await;
    let run = with_ai(
        &w,
        &run,
        &[Ok(r#"{"choice":"no","confidence":99,"reason":"x"}"#)],
    )
    .await;
    assert_eq!(step(&run, "a")["exit"], "no");
    let asked =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(portal_engine::ai::REQUESTS)
            .find_one(doc! {})
            .sort(doc! { "createdAt": -1 })
            .await
            .unwrap()
            .unwrap();
    // A lesson belongs to the workflow it was written for, and this is another one.
    assert!(!asked.to_string().contains("Small fires"), "{asked}");
    w.h.drop().await;
}

#[tokio::test]
async fn an_unsure_ai_asks_a_person_leaves_or_stops() {
    let w = World::new().await;
    let unsure = r#"{"choice":"yes","confidence":40,"reason":"Maybe"}"#;
    let run = start(&w, &decide("ask")).await;
    let run = with_ai(&w, &run, &[Ok(unsure)]).await;
    assert_eq!(run["status"], "waiting", "{run}");
    assert_eq!(w.get(ASHA, "~/flow-approvals").await["items"], json!([]));
    let ask = w.get(ADMIN, "~/flow-approvals").await;
    let ask = &ask["items"][0];
    assert_eq!(ask["kind"], "unsure");
    assert!(text(&ask["message"]).contains("40%"), "{ask}");
    let path = format!("~/flow-approvals/{}", text(&ask["id"]));
    w.post(ADMIN, &path, json!({ "choice": "no", "comment": "Drill" }))
        .await;
    let run = w.after(&text(&run["id"])).await;
    let out = &step(&run, "a")["output"];
    assert_eq!(
        (&out["choice"], &out["madeBy"], &out["by"]),
        (&json!("no"), &json!("person"), &json!(ADMIN))
    );
    let kept = w.get(CEO, "~/m/decisions").await;
    assert_eq!(kept["items"][0]["values"]["verdict"], "wrong", "{kept}");
    let run = start(&w, &decide("branch")).await;
    let run = with_ai(&w, &run, &[Ok(unsure)]).await;
    assert_eq!(step(&run, "a")["exit"], "unsure", "{run}");
    let run = start(&w, &decide("stop")).await;
    let run = with_ai(&w, &run, &[Ok(unsure)]).await;
    says(&run, "40%");
    // An answer that is none of the choices.
    let run = start(&w, &decide("stop")).await;
    let run = with_ai(&w, &run, &[Ok("Who knows")]).await;
    says(&run, "did not pick");
    w.h.drop().await;
}

#[tokio::test]
async fn some_portals_ask_before_they_are_changed() {
    let w = World::new().await;
    let mut settings = w.get(CEO, "~/flow-settings").await["settings"].clone();
    settings["askFirst"] = json!(["crm"]);
    w.put(CEO, "~/flow-settings", settings).await;
    let d = single(
        "change_record",
        json!({ "portal": "crm", "module": "leads", "action": "update", "record": "l1",
            "values": rows(json!({ "city": "Goa" })) }),
    );
    let mut asked = Vec::new();
    for choice in ["allow", "refuse"] {
        let run = text(&w.whole(&d, json!({})).await["id"]);
        let ask = w.get(ADMIN, "~/flow-approvals").await["items"][0].clone();
        assert_eq!(ask["kind"], "allow", "{ask}");
        assert_eq!(
            w.sent("workflows.record-actions.created").await.len(),
            asked.len()
        );
        let options = ask["options"].as_array().unwrap();
        let key = if choice == "allow" {
            "allow".to_owned()
        } else {
            let no = options.iter().find(|o| o["key"] != "allow").unwrap();
            text(&no["key"])
        };
        let path = format!("~/flow-approvals/{}", text(&ask["id"]));
        w.post(ADMIN, &path, json!({ "choice": key })).await;
        let run = w.after(&run).await;
        if choice == "allow" {
            asked.push(run.clone());
            assert_eq!(step(&run, "a")["wait"], "record", "{run}");
        } else {
            says(&run, "refused the change");
        }
    }
    assert_eq!(w.sent("workflows.record-actions.created").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn ai_draws_a_workflow_and_repairs_it_once() {
    let w = World::new().await;
    let good = json!({ "name": "Hello", "description": "Says hello", "nodes": [{ "id": "start", "kind": "start" },
        { "id": "say", "kind": "notify", "config": { "subject": "Hi", "message": "There" } }],
        "edges": [{ "from": "start", "exit": "next", "to": "say" }] });
    let mut bad = good.clone();
    bad["nodes"][1]["config"] = json!({});
    let (good, bad) = (good.to_string(), bad.to_string());
    let ask = json!({ "request": "Say hello to the owner every time" });
    let cookie = portal_engine::testing::sso(ASHA, false);
    let call = |body: Value| {
        w.h.call(
            Method::POST,
            "/api/o/acme/flow-drafts",
            Some(body),
            Some(&cookie),
        )
    };
    let ((s, v), ()) = tokio::join!(call(ask.clone()), async {
        w.h.ai_reply("acme", Ok(&bad), 10).await;
        w.h.ai_reply("acme", Ok(&good), 10).await;
    });
    assert_eq!(s, 200, "{v}");
    assert_eq!((&v["name"], &v["issues"]), (&json!("Hello"), &json!([])));
    assert_eq!(v["drawing"]["nodes"][1]["config"]["subject"], "Hi");
    // What it cannot repair is still shown, with its problems.
    let ((_, v), ()) = tokio::join!(call(ask.clone()), async {
        w.h.ai_reply("acme", Ok(&bad), 10).await;
        w.h.ai_reply("acme", Err("Busy"), 0).await;
    });
    assert_eq!(v["issues"][0]["node"], "say", "{v}");
    let ((s, _), ()) = tokio::join!(call(ask), async {
        w.h.ai_reply("acme", Ok("I cannot"), 10).await;
        w.h.ai_reply("acme", Ok("Really"), 10).await;
    });
    assert_eq!(s, 502);
    assert_eq!(call(json!({ "request": "Hi" })).await.0, 400);
    // Nothing was saved.
    assert_eq!(w.get(CEO, "~/flows").await["items"], json!([]));
    w.h.drop().await;
}
