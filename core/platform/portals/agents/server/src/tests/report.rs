//! The numbers of the bots over a range of days.

use super::*;

#[tokio::test]
async fn the_report_counts_how_conversations_end_and_who_reached_each_step() {
    let w = world().await;
    let name = w.bot("Name", json!({ "keywords": ["name"] }), asks()).await;
    let gives = graph(
        &[(
            "person",
            "handover",
            json!({ "text": "", "note": "Help", "hours": 0.001 }),
        )],
        &[("start", "next", "person")],
    );
    w.bot("Gives", json!({ "keywords": ["help"] }), gives).await;
    let smart = graph(
        &[("ai", "ai_answer", json!({ "instruction": "Be kind" }))],
        &[("start", "next", "ai")],
    );
    w.bot("Smart", json!({ "keywords": ["smart"] }), smart)
        .await;
    let tried = json!({ "keywords": ["try"], "testMode": true, "testContacts": [ASHA] });
    w.bot("Tried", tried, says("hi")).await;

    // Asha answers once and once she does not; a bot in test mode is not counted.
    w.says("m1", "name").await;
    w.says("m2", "Asha").await;
    w.says("m3", "name").await;
    w.later(3 * store::HOUR_MS).await;
    w.sweep().await;
    w.says("m4", "try").await;
    // Ravi is given to a person, Mira talks with the model.
    w.says_with("m5", "help", json!({ "from": "+919800000001" }))
        .await;
    w.says_with("m6", "smart", json!({ "from": "+919800000002" }))
        .await;
    w.h.ai_reply(ORG, Ok("Hello!"), 40).await;
    w.settle().await;
    w.says_with("m7", "smart", json!({ "from": "+919800000002" }))
        .await;
    w.h.ai_reply(ORG, Err("Out of credit"), 0).await;
    w.settle().await;

    let v = w.get("/report").await;
    let t = &v["totals"];
    let of = |k: &str| t[k].as_i64().unwrap();
    assert_eq!((of("started"), of("people"), of("chats")), (5, 3, 3), "{t}");
    assert_eq!(
        (
            of("completed"),
            of("handover"),
            of("abandoned"),
            of("failed"),
            of("active")
        ),
        (2, 1, 1, 1, 0)
    );
    assert_eq!(t["rate"], 60.0);
    assert!(of("avgSteps") >= 2 && of("avgSeconds") >= 0);
    let days = v["days"].as_array().unwrap();
    assert_eq!(
        (days.len(), &days[29]["started"], &days[0]["rate"]),
        (30, &json!(5), &Value::Null)
    );
    let ai = &v["ai"];
    assert_eq!(
        (&ai["calls"], &ai["failed"], &ai["tokens"]),
        (&json!(2), &json!(1), &json!(40))
    );
    assert!(ai["avgMs"].as_i64().unwrap() > 0);
    let bots: Vec<&str> = v["bots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["name"].as_str().unwrap())
        .collect();
    assert!(bots.len() == 3 && !bots.contains(&"Tried"), "{bots:?}");
    assert_eq!(v["steps"], Value::Null);

    // One bot: who came how far, in the order of the drawing.
    let v = w.get(&format!("/report?bot={name}")).await;
    assert_eq!(
        (&v["totals"]["started"], &v["ai"]["calls"]),
        (&json!(2), &json!(0))
    );
    let steps: Vec<(&str, i64, i64, i64)> = v["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let n = |k: &str| s[k].as_i64().unwrap();
            (
                s["node"]["id"].as_str().unwrap(),
                n("people"),
                n("runs"),
                n("left"),
            )
        })
        .collect();
    assert_eq!(
        steps,
        [
            ("start", 1, 2, 0),
            ("ask", 1, 2, 0),
            ("hi", 1, 1, 0),
            ("late", 1, 1, 1)
        ]
    );

    let get = async |who: &str, path: &str| w.call(who, Method::GET, path, None).await.0;
    assert_eq!(
        get(&w.member, "/report?from=2020-01-01&to=2020-01-31").await,
        StatusCode::OK
    );
    assert_eq!(
        get(&w.member, "/report?from=never").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get(&w.member, "/report?bot=nobody").await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get(&w.stranger, "/report").await, StatusCode::FORBIDDEN);
    let mut mcp = w.h.mcp_as(ORG, "olga@acme.com", false).await;
    let told = mcp
        .call("get_bot_report", json!({ "org": ORG, "bot": name }))
        .await
        .unwrap();
    assert_eq!(told["totals"]["started"], 2, "{told}");
    w.h.drop().await;
}
