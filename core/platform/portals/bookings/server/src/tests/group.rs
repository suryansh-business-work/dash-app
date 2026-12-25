//! The group chat of an event.

use super::*;

impl World {
    async fn chat(&self, key: &str) -> Said {
        self.visit(Method::GET, "/my/group", Value::Null, key).await
    }
    async fn in_chat(&self, key: &str, step: Value) -> Said {
        self.visit(Method::POST, "/my/group", step, key).await
    }
}

#[tokio::test]
async fn people_who_booked_write_to_each_other() {
    let w = World::new().await;
    w.settings(json!({ "teamEmail": "desk@x.test" })).await;
    let e = w.open_event(json!({ "price": 0, "chat": true })).await;
    let of = json!({ "event": e });
    let ann = ok(w.book("ann@x.test", of.clone()).await);
    let mut other = of.clone();
    other["name"] = json!("Olaf Berg");
    let olaf = ok(w.book("olaf@x.test", other).await);
    let (a, o) = (ann["key"].as_str().unwrap(), olaf["key"].as_str().unwrap());
    assert_eq!(
        ok(w.visit(Method::GET, "/my", Value::Null, a).await)["chat"],
        true
    );
    let first = ok(w.chat(a).await);
    assert_eq!(
        (
            &first["messages"],
            &first["open"],
            &first["muted"],
            &first["name"]
        ),
        (&json!([]), &json!(true), &json!(false), &json!("Nina"))
    );
    assert!(!field(&w.in_chat(o, json!({ "say": " " })).await, "text").is_empty());
    ok(w.in_chat(o, json!({ "say": "Who brings clay?" })).await);
    let seen = ok(w.chat(a).await)["messages"].clone();
    assert_eq!(
        (
            &seen[0]["name"],
            &seen[0]["text"],
            &seen[0]["mine"],
            &seen[0]["team"]
        ),
        (
            &json!("Olaf"),
            &json!("Who brings clay?"),
            &json!(false),
            &json!(false)
        )
    );
    let whole = seen.to_string();
    assert!(
        !whole.contains("Berg") && !whole.contains("olaf@"),
        "{whole}"
    );

    // A notice reaches everybody who did not mute the chat.
    assert_eq!(
        ok(w.in_chat(o, json!({ "mute": true })).await)["muted"],
        true
    );
    let path = format!("bookings/events/{e}/group");
    ok(
        w.hand(Method::POST, &path, json!({ "text": "Doors open at six." }))
            .await,
    );
    assert_eq!(w.mails("message", "ann@x.test").await.len(), 1);
    assert!(w.mails("message", "olaf@x.test").await.is_empty());
    assert_eq!(ok(w.chat(o).await)["messages"][1]["team"], true);

    // A report is told to the team once, and only the team takes messages away.
    let id = seen[0]["id"].clone();
    let report = json!({ "report": id });
    assert_eq!(w.in_chat(o, report.clone()).await.0, 404, "their own");
    for _ in 0..2 {
        let after = ok(w.in_chat(a, report.clone()).await);
        assert_eq!(after["messages"][0]["reported"], true);
    }
    let told = w.mails("team", "desk@x.test").await;
    let told = told
        .iter()
        .filter(|m| m.s("subject").starts_with("Reported"));
    assert_eq!(told.count(), 1);
    let team = w.get(&path).await["messages"].clone();
    assert_eq!(
        (&team[0]["reports"], &team[0]["booking"]),
        (&json!(1), &json!(w.booked(&olaf).await))
    );
    let off = format!("{path}/{}/remove", id.as_str().unwrap());
    let after = ok(w.hand(Method::POST, &off, json!({})).await);
    assert!(!after["messages"][0]["removed"].as_str().unwrap().is_empty());
    assert_eq!(w.hand(Method::POST, &off, json!({})).await.0, 404);
    assert_eq!(ok(w.chat(a).await)["messages"].as_array().unwrap().len(), 1);
    assert_eq!(w.in_chat(a, report).await.0, 404);

    // Who cancelled is out, and long after the event it is closed.
    ok(w.visit(Method::POST, "/my/cancel", json!({}), o).await);
    assert_eq!(w.chat(o).await.0, 404);
    let past = iso(now() - 15 * DAY);
    w.set("events", &e, doc! { "values.endsAt": past }).await;
    assert_eq!(w.in_chat(a, json!({ "say": "Bye" })).await.0, 409);
    assert_eq!(ok(w.chat(a).await)["open"], false);
    w.h.drop().await;
}

#[tokio::test]
async fn there_is_no_chat_unless_it_is_switched_on() {
    let w = World::new().await;
    let e = w.open_event(json!({ "price": 0 })).await;
    let ann = ok(w.book("ann@x.test", json!({ "event": e })).await);
    let key = ann["key"].as_str().unwrap();
    assert_eq!(
        ok(w.visit(Method::GET, "/my", Value::Null, key).await)["chat"],
        false
    );
    assert_eq!(w.chat(key).await.0, 404);
    let path = format!("bookings/events/{e}/group");
    let no = w.hand(Method::POST, &path, json!({ "text": "Hi" })).await;
    assert_eq!(no.0, 409);
    w.h.drop().await;
}
