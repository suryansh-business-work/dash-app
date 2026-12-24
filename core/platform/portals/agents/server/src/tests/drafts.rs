//! Changes of a live bot wait until they are published.

use super::*;

impl World {
    async fn change(&self, id: &str, what: &str, mut body: Value) -> (StatusCode, Value) {
        let path = format!("/bots/{id}");
        body["version"] = self.get(&path).await["bot"]["version"].clone();
        let (method, path) = match what {
            "save" => (Method::PUT, path),
            _ => (Method::POST, format!("{path}/{what}")),
        };
        self.call(&self.owner, method, &path, Some(body)).await
    }
}

#[tokio::test]
async fn customers_keep_the_published_bot_until_the_changes_are_published() {
    let w = world().await;
    let id = w.bot("Desk", json!({}), says("old")).await;
    let path = format!("/bots/{id}");
    let read = w.get(&path).await;
    assert_eq!(
        (&read["published"]["version"], &read["draft"]),
        (&json!(1), &Value::Null)
    );
    for what in ["publish", "discard"] {
        assert_eq!(
            w.change(&id, what, json!({})).await.0,
            StatusCode::CONFLICT,
            "nothing to {what}"
        );
    }

    let edit = json!({ "values": { "name": "Desk two" }, "graph": says("new") });
    let (s, saved) = w.change(&id, "save", edit).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(
        (&saved["bot"]["values"]["name"], &saved["draft"]["by"]),
        (&json!("Desk two"), &json!("olga@acme.com"))
    );
    assert_eq!(saved["graph"]["nodes"][1]["config"]["text"], "new");
    let row = &w.get("/bots").await["items"][0];
    assert_eq!(
        row["values"]["name"], "Desk",
        "the list shows what customers have"
    );
    assert!(row["values"]["draftAt"].is_string());
    w.says("m1", "hello").await;
    assert_eq!(w.sent().await, ["old"]);
    // A test run and a copy take what is drawn.
    let run = w
        .put(
            Method::POST,
            &format!("{path}/test"),
            json!({ "input": { "text": "hi" } }),
        )
        .await;
    assert_eq!(run["steps"][1]["notes"], json!(["Sends: new"]));
    let copy = w
        .put(Method::POST, &format!("{path}/duplicate"), json!({}))
        .await;
    assert_eq!(copy["values"]["name"], "Desk two (copy)");
    assert_eq!(
        (
            &copy["values"]["draftAt"],
            &copy["values"]["publishedVersion"]
        ),
        (&Value::Null, &Value::Null)
    );

    // Broken changes are kept but not published, and the live bot goes on.
    let (_, saved) = w
        .change(&id, "save", json!({ "values": { "numbers": [] } }))
        .await;
    assert_eq!(saved["bot"]["values"]["status"], "live");
    let (s, e) = w.change(&id, "publish", json!({})).await;
    assert_eq!(
        (s, e["issues"].as_array().unwrap().len()),
        (StatusCode::UNPROCESSABLE_ENTITY, 1)
    );
    let (s, _) = w
        .change(&id, "save", json!({ "values": { "numbers": [NUMBER] } }))
        .await;
    assert_eq!(s, StatusCode::OK);

    // Linked to one more number meanwhile: publishing does not take that back.
    w.number("created", "c2", json!("+919800000009"), true)
        .await;
    let numbers = w.get("/numbers").await;
    let second = numbers["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["values"]["number"] == "+919800000009")
        .unwrap();
    let link = format!("/numbers/{}", second["id"].as_str().unwrap());
    w.put(
        Method::PUT,
        &link,
        json!({ "bots": [id], "defaultBot": id }),
    )
    .await;

    let body = Some(json!({ "version": 1 }));
    let stale = w
        .call(
            &w.owner,
            Method::POST,
            &format!("{path}/publish"),
            body.clone(),
        )
        .await;
    assert_eq!(stale.0, StatusCode::CONFLICT);
    for what in ["publish", "discard"] {
        let (s, _) = w
            .call(
                &w.member,
                Method::POST,
                &format!("{path}/{what}"),
                body.clone(),
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
    }
    let (s, done) = w.change(&id, "publish", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(
        (&done["published"]["version"], &done["draft"]),
        (&json!(2), &Value::Null)
    );
    assert_eq!(
        done["bot"]["values"]["numbers"].as_array().unwrap().len(),
        2
    );
    w.says("m2", "hello").await;
    assert_eq!(w.sent().await, ["old", "new"]);
    w.h.drop().await;
}

#[tokio::test]
async fn changes_are_thrown_away_and_a_paused_bot_counts_a_version_when_it_goes_live() {
    let w = world().await;
    let id = w.bot("Desk", json!({}), says("one")).await;
    w.change(&id, "save", json!({ "graph": says("two") })).await;
    // Paused and switched on again: the changes still wait.
    let status = async |s: &str| {
        w.put(
            Method::POST,
            &format!("/bots/{id}/status"),
            json!({ "status": s }),
        )
        .await
    };
    status("paused").await;
    let (_, v) = w
        .change(&id, "save", json!({ "graph": says("three") }))
        .await;
    assert!(v["draft"]["at"].is_string());
    let on = status("live").await;
    assert_eq!(on["values"]["publishedVersion"], 1);
    w.says("m1", "hello").await;
    assert_eq!(w.sent().await, ["one"]);
    let (s, v) = w.change(&id, "discard", json!({})).await;
    assert_eq!(
        (s, &v["draft"], &v["graph"]["nodes"][1]["config"]["text"]),
        (StatusCode::OK, &Value::Null, &json!("one"))
    );

    // Without a draft a paused bot is changed at once, and is a new version when it goes live.
    status("paused").await;
    let (_, v) = w
        .change(&id, "save", json!({ "graph": says("four") }))
        .await;
    assert_eq!(
        (&v["draft"], &v["published"]["version"]),
        (&Value::Null, &json!(1))
    );
    assert_eq!(status("live").await["values"]["publishedVersion"], 2);
    w.says("m2", "hello").await;
    assert_eq!(w.sent().await[1], "four");

    let mut mcp = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    let version = |v: &Value| json!({ "org": ORG, "reason": "Asked", "confirm": true, "bot": id, "version": v["bot"]["version"] });
    let (_, v) = w
        .change(&id, "save", json!({ "graph": says("five") }))
        .await;
    let done = mcp.call("publish_bot", version(&v)).await.unwrap();
    assert_eq!(done["published"]["version"], 3);
    let (_, v) = w.change(&id, "save", json!({ "graph": says("six") })).await;
    let done = mcp.call("discard_bot_changes", version(&v)).await.unwrap();
    assert_eq!(done["graph"]["nodes"][1]["config"]["text"], "five");
    w.h.drop().await;
}
