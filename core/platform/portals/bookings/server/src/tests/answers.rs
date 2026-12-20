//! What waits for a yes: money back a member asks for, and the result of a visit.

use super::*;
use portal_engine::events::Envelope;

const ASKED: &str = "bookings.approval-requests.asked";
const CLOSED: &str = "bookings.approval-requests.closed";

impl World {
    /// All that the last event of a kind says.
    async fn news(&self, kind: &str) -> Value {
        let outbox = self.h.records.db.collection::<Document>("_outbox");
        let last = outbox
            .find_one(doc! { "routingKey": kind })
            .sort(doc! { "createdAt": -1, "_id": -1 });
        let last = last.await.unwrap().expect("an event");
        let e: Value = serde_json::from_str(last.get_str("body").unwrap()).unwrap();
        e["data"].clone()
    }

    /// A paid haircut with "Hand", who works here; its id.
    async fn paid(&self) -> String {
        let hand = self.person("Hand").await;
        let cut = self
            .service(
                "Haircut",
                json!({ "link": "https://meet.test/cut" }),
                &[&hand],
            )
            .await;
        let start = self.at(&monday(), "10:00").await;
        let wish =
            json!({ "service": cut, "start": start, "name": "Nina", "email": "nina@x.test" });
        let made = ok(self.hand(Method::POST, "bookings/book", wish).await);
        let id = made["record"]["id"].as_str().unwrap().to_owned();
        self.step(&id, "pay", json!({ "amount": 40, "method": "cash" }))
            .await;
        id
    }

    async fn step(&self, id: &str, step: &str, body: Value) -> Value {
        ok(self.try_step(id, step, body).await)
    }

    async fn try_step(&self, id: &str, step: &str, body: Value) -> Said {
        self.hand(
            Method::POST,
            &format!("bookings/bookings/{id}/{step}"),
            body,
        )
        .await
    }

    async fn answer(&self, org: &str, source: &Value, status: &str) {
        let values = json!({ "status": status, "reviewedBy": BOSS, "reviewNotes": "Fine by me" });
        let data = json!({ "id": "a1", "title": "x", "values": values, "changed": ["status"], "source": source });
        let ev = Envelope::new("admin.approvals.updated", "admin", org, BOSS, 0, data);
        self.h.send(ev).await;
    }

    async fn ask_of(&self, id: &str) -> Value {
        self.get(&format!("bookings/bookings/{id}")).await["ask"].clone()
    }
}

#[tokio::test]
async fn a_member_gives_money_back_after_a_yes() {
    let w = World::new().await;
    let id = w.paid().await;
    let back = |n: f64| json!({ "amount": n, "method": "cash" });
    let ask = |n: f64, why: &str| json!({ "amount": n, "note": why });
    assert_eq!(w.ask_of(&id).await, Value::Null);
    assert_eq!(w.try_step(&id, "refund", back(5.0)).await.0, 403);

    let bad = w.try_step(&id, "ask-refund", ask(0.0, "Ill")).await;
    assert_eq!(field(&bad, "amount"), "Enter an amount above 0.");
    let bad = w.try_step(&id, "ask-refund", ask(41.0, "Ill")).await;
    assert!(field(&bad, "amount").starts_with("At most"));
    let bad = w.try_step(&id, "ask-refund", ask(5.0, " ")).await;
    assert!(field(&bad, "note").starts_with("Say why"));
    assert_eq!(w.try_step(&id, "unask", json!({})).await.0, 409);

    let b = w.step(&id, "ask-refund", ask(25.0, "She was ill")).await;
    assert_eq!(
        (&b["ask"]["status"], &b["ask"]["amount"], &b["ask"]["by"]),
        (&json!("pending"), &json!(25.0), &json!(HAND))
    );
    let asked = w.news(ASKED).await;
    assert_eq!(
        (&asked["type"], &asked["requestedBy"], &asked["summary"]),
        (&json!("refund"), &json!(HAND), &json!("She was ill"))
    );
    assert_eq!(asked["link"], format!("/o/{ORG}/bookings/{id}"));
    assert!(asked["title"].as_str().unwrap().contains("25"));
    let again = w.try_step(&id, "ask-refund", ask(5.0, "Again")).await;
    assert_eq!(again.0, 409);
    // It waits: still no money.
    assert_eq!(w.try_step(&id, "refund", back(5.0)).await.0, 403);

    let source = json!(format!("bookings:{}", asked["ref"].as_str().unwrap()));
    for (org, source, status) in [
        (ORG, &json!("hr:1"), "approved"),
        (ORG, &json!(null), "approved"),
        (ORG, &json!("bookings:nobody"), "approved"),
        ("other", &source, "approved"),
        (ORG, &source, "pending"),
    ] {
        w.answer(org, source, status).await;
        assert_eq!(
            w.ask_of(&id).await["status"],
            "pending",
            "{source} {status}"
        );
    }
    w.answer(ORG, &source, "approved").await;
    w.answer(ORG, &source, "denied").await;
    let b = w.get(&format!("bookings/bookings/{id}")).await;
    assert_eq!(
        (
            &b["ask"]["status"],
            &b["ask"]["decidedBy"],
            &b["ask"]["answer"]
        ),
        (&json!("approved"), &json!(BOSS), &json!("Fine by me")),
        "the first answer counts"
    );
    assert_eq!(b["record"]["values"]["refundDue"], 25.0);

    // Up to what was approved, in as many parts as they like.
    assert_eq!(w.try_step(&id, "refund", back(26.0)).await.0, 403);
    w.step(&id, "refund", back(20.0)).await;
    assert_eq!(w.try_step(&id, "refund", back(6.0)).await.0, 403);
    let b = w.step(&id, "refund", back(5.0)).await;
    assert_eq!(b["record"]["values"]["refunded"], 25.0);
    assert_eq!(w.try_step(&id, "refund", back(1.0)).await.0, 403);
    w.h.drop().await;
}

#[tokio::test]
async fn a_request_ends_with_a_no_or_when_it_is_not_needed() {
    let w = World::new().await;
    let id = w.paid().await;
    let ask = json!({ "amount": 10, "note": "Too cold" });
    w.step(&id, "ask-refund", ask.clone()).await;
    let source = |v: Value| json!(format!("bookings:{}", v["ref"].as_str().unwrap()));
    w.answer(ORG, &source(w.news(ASKED).await), "denied").await;
    assert_eq!(w.ask_of(&id).await["status"], "denied");
    let refund = json!({ "amount": 10, "method": "cash" });
    assert_eq!(w.try_step(&id, "refund", refund.clone()).await.0, 403);

    // They may ask again, and take it back.
    w.step(&id, "ask-refund", ask.clone()).await;
    let b = w.step(&id, "unask", json!({})).await;
    assert_eq!(b["ask"]["status"], "withdrawn");
    assert_eq!(w.news(CLOSED).await["ref"], w.news(ASKED).await["ref"]);

    // An admin who gives it back at once leaves nothing to decide.
    w.step(&id, "ask-refund", ask).await;
    let path = format!("bookings/bookings/{id}/refund");
    let b = w.post(&path, refund).await;
    assert_eq!(b["ask"]["status"], "withdrawn");
    assert_eq!(w.news(CLOSED).await["ref"], w.news(ASKED).await["ref"]);
    w.h.drop().await;
}

#[tokio::test]
async fn the_result_of_a_visit_is_told() {
    let w = World::new().await;
    let id = w.paid().await;
    let yes = json!({ "reason": "approved", "note": "Good fit" });
    let early = w.try_step(&id, "decide", yes.clone()).await;
    assert!(early.1["error"].as_str().unwrap().contains("not started"));
    w.set(
        "bookings",
        &id,
        doc! { "values.startsAt": iso(now() - 60_000) },
    )
    .await;
    let odd = w
        .try_step(&id, "decide", json!({ "reason": "maybe" }))
        .await;
    assert!(field(&odd, "reason").contains("options"));
    let no = w
        .try_step(&id, "decide", json!({ "reason": "denied" }))
        .await;
    assert_eq!(field(&no, "note"), "Say why.");

    let b = w.step(&id, "decide", yes).await;
    assert_eq!(
        (&b["outcome"]["result"], &b["outcome"]["by"]),
        (&json!("approved"), &json!(HAND)),
        "whoever it was with decides"
    );
    assert_eq!(b["record"]["values"]["status"], "completed");
    let told = w.h.told("bookings.outcomes.created").await;
    assert_eq!(
        (&told[0]["email"], &told[0]["result"], &told[0]["booking"]),
        (&json!("nina@x.test"), &json!("approved"), &json!(id))
    );

    // A second look changes the one result.
    let path = format!("bookings/bookings/{id}/decide");
    w.post(&path, json!({ "reason": "denied", "note": "No room" }))
        .await;
    let told = w.h.told("bookings.outcomes.updated").await;
    assert_eq!((told.len(), &told[0]["result"]), (1, &json!("denied")));
    let all = w.get("m/outcomes").await;
    assert_eq!(all["total"], 1);

    // Somebody else of the team may not, and nobody decides about a visit that was called off.
    w.set(
        "bookings",
        &id,
        doc! { "detail.crew": Vec::<String>::new() },
    )
    .await;
    let other = json!({ "reason": "approved" });
    assert_eq!(w.try_step(&id, "decide", other.clone()).await.0, 403);
    w.set("bookings", &id, doc! { "values.status": "no-show" })
        .await;
    assert_eq!(w.boss(Method::POST, &path, other).await.0, 409);
    w.h.drop().await;
}

#[tokio::test]
async fn a_booking_has_its_own_link_to_join() {
    let w = World::new().await;
    let id = w.paid().await;
    let path = format!("bookings/bookings/{id}");
    assert_eq!(w.get(&path).await["link"], "https://meet.test/cut");
    let mail = w.mails("booked", "nina@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("https://meet.test/cut"));
    let told = w.h.told("bookings.bookings.created").await;
    assert!(
        told[0].get("link").is_none(),
        "only they and the team get it"
    );

    let new = json!({ "link": "https://meet.test/new" });
    let b = ok(w.hand(Method::PUT, &path, new.clone()).await);
    assert_eq!(b["link"], "https://meet.test/new");
    ok(w.hand(Method::PUT, &path, new).await);
    let mails = w.mails("message", "nina@x.test").await;
    assert_eq!(mails.len(), 1, "told once");
    assert!(mails[0].s("body").contains("https://meet.test/new"));
    assert_eq!(
        w.hand(Method::PUT, &path, json!({ "link": "not a link" }))
            .await
            .0,
        422
    );

    // What older bookings kept still works, until there is another.
    let old = doc! { "values.link": null, "detail.link": "https://meet.test/old" };
    w.set("bookings", &id, old).await;
    assert_eq!(w.get(&path).await["link"], "https://meet.test/old");
    let b = ok(w.hand(Method::PUT, &path, json!({ "link": "" })).await);
    assert_eq!(b["link"], "");
    w.h.drop().await;
}

#[tokio::test]
async fn a_new_link_of_an_event_reaches_everybody() {
    let w = World::new().await;
    let id = w.open_event(json!({ "link": "https://meet.test/a" })).await;
    ok(w.book("a@x.test", json!({ "event": id })).await);
    let path = format!("bookings/events/{id}");
    let page = w.get(&path).await;
    let mut plan = page["plan"].clone();
    plan["link"] = json!("https://meet.test/b");
    let body = json!({ "version": page["record"]["version"], "plan": plan });
    ok(w.boss(Method::PUT, &path, body).await);
    let mail = w.mails("message", "a@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("https://meet.test/b"));
    w.h.drop().await;
}

#[tokio::test]
async fn assistants_ask_and_decide_too() {
    let w = World::new().await;
    let id = w.paid().await;
    let mut boss = w.h.mcp_as(ORG, BOSS, true).await;
    let with = |more: Value| {
        let mut v = json!({ "org": ORG, "id": id, "reason": "Asked to" });
        v.as_object_mut().unwrap().extend(values(more));
        v
    };
    let ask = with(json!({ "amount": 5, "why": "Late" }));
    let b = boss.call("ask_booking_refund", ask).await.unwrap();
    assert_eq!(b["ask"]["status"], "pending");
    let b = boss.call("withdraw_refund_request", with(json!({}))).await;
    assert_eq!(b.unwrap()["ask"]["status"], "withdrawn");
    w.set(
        "bookings",
        &id,
        doc! { "values.startsAt": iso(now() - 60_000) },
    )
    .await;
    let yes = with(json!({ "result": "approved", "confirm": true }));
    let b = boss.call("decide_booking_result", yes).await.unwrap();
    assert_eq!(b["outcome"]["result"], "approved");
    w.h.drop().await;
}
