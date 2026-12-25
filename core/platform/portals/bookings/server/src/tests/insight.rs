//! What people thought of a visit, and how many open a page and book.

use super::*;

#[tokio::test]
async fn people_rate_a_visit_and_the_team_sees_the_average() {
    let w = World::new().await;
    let e = w.open_event(json!({ "price": 0 })).await;
    let mut all = Vec::new();
    for who in ["a", "b", "c"] {
        let mine = ok(w
            .book(&format!("{who}@x.test"), json!({ "event": e }))
            .await);
        all.push((
            w.booked(&mine).await,
            mine["key"].as_str().unwrap().to_owned(),
        ));
    }
    let (id, k) = &all[0];
    let five = json!({ "stars": 5, "comment": "Lovely" });
    assert_eq!(w.my("/rate", five.clone(), k).await.0, 409, "not over yet");
    let over = |h: i64| doc! { "values.status": "completed", "values.endsAt": iso(now() - h * crate::cx::HOUR) };
    for (id, _) in &all {
        w.set("bookings", id, over(5)).await;
    }
    w.tick().await;
    assert!(w.mails("rating", "a@x.test").await.is_empty(), "off");
    // Who has said it is not asked.
    ok(w.my("/rate", five, k).await);
    w.settings(json!({ "ratingHours": 3 })).await;
    w.set("bookings", &all[2].0, over(24 * 5)).await;
    w.tick().await;
    w.tick().await;
    assert!(w.mails("rating", "a@x.test").await.is_empty());
    let asked = w.mails("rating", "b@x.test").await;
    assert_eq!(asked.len(), 1, "once");
    assert!(
        w.mails("rating", "c@x.test").await.is_empty(),
        "too long ago"
    );
    let k2 = key(&asked[0]);
    let said = w.my("/rate", json!({ "stars": 6 }), &k2).await;
    assert_eq!(field(&said, "stars"), "Give 1 to 5 stars.");
    ok(w.my("/rate", json!({ "stars": 1 }), &k2).await);
    let seen = ok(w.my("/rate", json!({ "stars": 4 }), &k2).await);
    assert_eq!(seen["rating"]["stars"], 4, "the second one counts");
    let page = w.get(&format!("bookings/events/{e}")).await;
    assert_eq!(page["rating"], json!({ "average": 4.5, "count": 2 }));
    let full = w.get(&format!("bookings/bookings/{id}")).await;
    assert_eq!(full["rating"]["comment"], "Lovely");
    w.h.drop().await;
}

#[tokio::test]
async fn a_visit_is_rated_in_the_app() {
    let w = World::new().await;
    let e = w.open_event(json!({ "price": 0 })).await;
    let nina = w.signed("Nina", app::NINA).await;
    let wish = json!({ "event": e, "email": "n@x.test", "accepted": true });
    let made = ok(w.app(&nina, Method::POST, "/book", wish).await);
    let id = made["id"].as_str().unwrap();
    let form = format!("/screens/rate/{id}");
    let early = w.app(&nina, Method::GET, &form, Value::Null).await;
    assert_eq!(early.0, 404);
    w.set("bookings", id, doc! { "values.status": "completed" })
        .await;
    let route = format!("booking/{id}");
    assert!(w.screen(&nina, &route).await.contains("Rate it"));
    let shown = w.screen(&nina, &format!("rate/{id}")).await;
    assert!(shown.contains("5 of 5 stars"), "{shown}");
    let path = format!("/bookings/{id}/rate");
    let said = json!({ "stars": "3", "comment": "Cold room" });
    ok(w.app(&nina, Method::POST, &path, said).await);
    let shown = w.screen(&nina, &route).await;
    assert!(shown.contains("3 of 5 stars") && shown.contains("Cold room"));
    w.h.drop().await;
}

#[tokio::test]
async fn views_and_bookings_are_counted_without_who_it_was() {
    let w = World::new().await;
    let e = w
        .open_event(json!({ "price": 0, "linkName": "clay-night" }))
        .await;
    let cut = w.service("Haircut", json!({}), &[]).await;
    let see = |kind: &str, id: &str| json!({ "kind": kind, "id": id });
    for body in [
        see("event", "clay-night"),
        see("event", &e),
        see("service", &cut),
    ] {
        ok(w.visit(Method::POST, "/view", body, "").await);
    }
    let gone = w.visit(Method::POST, "/view", see("service", "x"), "");
    assert_eq!(gone.await.0, 404);
    let nina = w.signed("Nina", app::NINA).await;
    w.screen(&nina, &format!("event/{e}")).await;
    w.screen(&nina, &format!("service/{cut}")).await;
    let mine = ok(w.book("a@x.test", json!({ "event": e })).await);
    let desk = json!({ "event": e, "name": "Di", "email": "di@x.test" });
    w.post("bookings/book", desk).await;

    let all = w.get("bookings/insights").await;
    assert_eq!(all["days"].as_array().unwrap().len(), 30);
    assert_eq!(all["total"], json!({ "views": 5, "bookings": 1 }));
    assert_eq!(all["views"][29], 5);
    let top = &all["items"][0];
    assert_eq!(
        (&top["name"], &top["views"], &top["bookings"]),
        (&json!("Pottery evening"), &json!(3), &json!(1))
    );
    let id = w.booked(&mine).await;
    w.set("bookings", &id, doc! { "values.status": "completed" })
        .await;
    let k = mine["key"].as_str().unwrap();
    ok(w.my("/rate", json!({ "stars": 4 }), k).await);
    let one = w.get(&format!("bookings/insights?days=7&item={cut}")).await;
    assert_eq!(one["total"], json!({ "views": 2, "bookings": 0 }));
    assert_eq!(one["rating"]["count"], 0);
    let one = w.get(&format!("bookings/insights?item={e}")).await;
    assert_eq!(one["rating"], json!({ "average": 4.0, "count": 1 }));
    // Something that was deleted since has no name, and nothing breaks.
    let gone = doc! { "deletedAt": iso(now()) };
    w.set("services", &cut, gone).await;
    let all = w.get("bookings/insights").await;
    assert_eq!(all["items"][1]["name"], "");
    let wrong = "bookings/insights?days=999";
    let said = w.boss(Method::GET, wrong, Value::Null).await;
    assert!(field(&said, "days").contains("1 to 366"));

    // Nothing about anybody is kept.
    let kept = w.h.records.coll(crate::visits::COLL);
    let row = kept.find_one(doc! {}).await.unwrap().unwrap();
    let mut keys: Vec<&str> = row.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["_id", "at", "day", "item", "module", "orgId", "views"]
    );
    w.h.drop().await;
}

#[tokio::test]
async fn assistants_do_the_same() {
    let w = World::new().await;
    w.settings(json!({ "upiId": "aurora@okbank" })).await;
    let more = json!({ "payment": "before", "approval": true });
    let e = w.open_event(more).await;
    let mine = ok(w.book("a@x.test", json!({ "event": e })).await);
    let two = ok(w.book("b@x.test", json!({ "event": e })).await);
    let (id, k) = (w.booked(&mine).await, mine["key"].as_str().unwrap());
    let mut boss = w.h.mcp_as(ORG, BOSS, true).await;
    let no = json!({ "id": w.booked(&two).await, "note": "Sorry", "confirm": true, "org": ORG, "reason": "Asked to" });
    let said = boss.call("decline_booking", no).await.unwrap();
    assert_eq!(said["record"]["values"]["status"], "cancelled");
    boss.call(
        "confirm_booking",
        json!({ "org": ORG, "reason": "Asked to", "id": id }),
    )
    .await
    .unwrap();
    ok(w.my("/upi", json!({ "reference": "41234567" }), k).await);
    let no =
        json!({ "id": id, "note": "Not there", "confirm": true, "org": ORG, "reason": "Asked to" });
    let said = boss.call("reject_upi_payment", no).await.unwrap();
    assert_eq!(said["claims"][0]["note"], "Not there");
    ok(w.my("/upi", json!({ "reference": "41234568" }), k).await);
    let yes = json!({ "id": id, "confirm": true, "org": ORG, "reason": "Asked to" });
    let said = boss.call("confirm_upi_payment", yes).await.unwrap();
    assert_eq!(said["record"]["values"]["status"], "confirmed");
    let seen = boss
        .call("booking_insights", json!({ "org": ORG, "days": 7 }))
        .await;
    assert_eq!(seen.unwrap()["total"]["bookings"], 2);
    w.h.drop().await;
}
