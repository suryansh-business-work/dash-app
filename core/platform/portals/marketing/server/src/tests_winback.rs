//! The win-back desk and the team's workload end to end.

use crate::common::MEMBERS;
use crate::store::Row;
use crate::tests::{ORG, World, world};
use crate::util::{DAY_MS, day_key, instant, now_ms};
use crate::winback::HEARD;
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

fn ago(days: i64) -> String {
    instant(now_ms() - days * DAY_MS)
}

impl World {
    /// Another portal tells something, `days` ago.
    pub async fn tells(&self, kind: &str, days: i64, data: Value) {
        let mut ev = Envelope::new(kind, "elsewhere", ORG, "somebody", 1, data);
        ev.occurred_at = ago(days);
        self.h.send(ev).await;
    }

    async fn customer(&self, id: &str, values: Value) {
        let data = json!({ "id": id, "values": values });
        self.tells("customers.customers.updated", 1, data).await;
    }

    async fn desk(&self, query: &str) -> Value {
        let path = format!("/winback?{query}");
        self.ok(&self.member, Method::GET, &path, None).await
    }

    async fn names(&self, query: &str) -> Vec<String> {
        let d = self.desk(query).await;
        let all = d["items"].as_array().unwrap();
        all.iter()
            .map(|i| i["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

#[tokio::test]
async fn customers_nobody_saw_for_a_while_are_on_the_desk() {
    let w = world().await;
    for (name, more) in [
        (
            "Asha",
            json!({ "email": "asha@example.com", "phone": "+91 98765 43210", "lastActivity": ago(2) }),
        ),
        (
            "Ben",
            json!({ "email": "ben@example.com", "stage": "converted", "lastActivity": ago(100) }),
        ),
        (
            "Cara",
            json!({ "email": "cara@example.com", "stage": "converted" }),
        ),
        (
            "Dev",
            json!({ "email": "dev@example.com", "lastActivity": ago(300) }),
        ),
        (
            "Eli",
            json!({ "stage": "converted", "lastActivity": ago(200) }),
        ),
    ] {
        let mut v = more;
        v["name"] = json!(name);
        w.seed("contacts", v).await;
    }
    // Asha is told of twice; the same phone number, written another way. Our own message two days ago is no visit.
    let asha = json!({ "name": "Asha R", "phone": "098765 43210", "city": "Pune", "lastSeen": ago(120), "visits": 3, "spent": 50 });
    w.customer("1", asha).await;
    w.customer("2", json!({ "name": "A", "email": "ASHA@example.com", "lastSeen": ago(95), "visits": 1, "spent": 20.5 }))
        .await;
    w.customer("3", json!({ "name": "Fay", "phone": "555 0100 200", "firstSeen": ago(150), "marketing": false }))
        .await;
    assert_eq!(w.names("").await, ["Asha", "Ben", "Eli", "Fay"]);
    assert_eq!(w.names("days=110").await, ["Eli", "Fay"]);
    assert_eq!(w.names("days=250&everyone=true").await, ["Dev"]);
    assert_eq!(w.names("days=1&q=pune").await, ["Asha"]);
    let d = w.desk("page=2").await;
    assert_eq!((&d["total"], &d["items"]), (&json!(4), &json!([])));
    let all = w.desk("").await;
    let a = &all["items"][0];
    assert_eq!(
        (
            &a["days"],
            &a["visits"],
            &a["spent"],
            &a["city"],
            &a["held"]
        ),
        (
            &json!(95),
            &json!(4),
            &json!(70.5),
            &json!("Pune"),
            &Value::Null
        )
    );
    assert_eq!(
        all["items"][2]["held"],
        "No email address or phone number is known."
    );
    let fay = &all["items"][3];
    assert_eq!(
        (&fay["held"], &fay["lastSeen"], &fay["id"], &fay["contact"]),
        (
            &json!("Asked not to get offers."),
            &Value::Null,
            &json!("c-3"),
            &Value::Null
        )
    );
    for q in ["days=0", "days=366", "called=x"] {
        w.refused(&w.member, Method::GET, &format!("/winback?{q}"), None, BAD)
            .await;
    }

    // Older news changes nothing, and who is gone does not come back by late news.
    let old = json!({ "id": "1", "values": { "name": "Old", "phone": "9876543210", "visits": 9 } });
    w.tells("customers.customers.updated", 5, old).await;
    assert_eq!(w.desk("q=asha").await["items"][0]["visits"], 4);
    let fay = json!({ "id": "3", "values": { "name": "Fay" } });
    w.tells("customers.customers.deleted", 0, fay.clone()).await;
    w.tells("customers.customers.updated", 1, fay).await;
    assert_eq!(w.names("q=fay").await, [""; 0]);
    let eve = w.eve().await;
    let path = "/api/o/other/winback?everyone=true&days=1";
    let theirs = w.h.call(Method::GET, path, None, Some(&eve)).await.1;
    assert_eq!(theirs["total"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn customers_and_what_people_did_are_an_audience() {
    let w = world().await;
    let asha = json!({ "name": "Asha", "email": "asha@example.com", "more": "size: XL\npet: Dog" });
    let asha = w.seed("contacts", asha).await;
    let ben = json!({ "name": "Ben", "email": "ben@example.com" });
    let ben = w.seed("contacts", ben).await;
    let c = json!({ "name": "Spring", "channel": "email", "status": "completed" });
    let c = w.seed("campaigns", c).await;
    for (who, what) in [(&asha, "openedAt"), (&ben, "sentAt")] {
        let r = json!({ "title": "x", "campaign": c, "channel": "email", "contact": who, "status": "sent", what: ago(3) });
        w.seed("campaign-recipients", r).await;
    }
    for (id, v) in [
        (
            "1",
            json!({ "name": "Asha", "email": "Asha@example.com", "lastSeen": ago(20), "visits": 3, "spent": 90 }),
        ),
        (
            "2",
            json!({ "name": "Fay", "email": "fay@example.com", "lastSeen": ago(5), "visits": 1, "spent": 10 }),
        ),
        (
            "3",
            json!({ "name": "Gil", "email": "gil@example.com", "marketing": false }),
        ),
        ("4", json!({ "name": "Nobody" })),
    ] {
        w.customer(id, v).await;
    }
    let count = async |field: &str, op: &str, value: &str, pair: Value| {
        let rule = json!({ "field": field, "op": op, "value": value, "values": pair });
        let ask = json!({ "rules": [{ "match": "all", "rules": [rule] }] });
        let v = w
            .ok(&w.member, Method::POST, "/audiences/preview", Some(ask))
            .await;
        v["counts"]["total"].as_i64().unwrap()
    };
    assert_eq!(count("customer", "is_true", "", json!([])).await, 1);
    let made = w
        .ok(&w.member, Method::POST, "/winback/contacts", None)
        .await;
    assert_eq!(made, json!({ "made": 1, "leftOut": 2, "left": 0 }));
    let made = w
        .ok(&w.member, Method::POST, "/winback/contacts", None)
        .await;
    assert_eq!(made["made"], 0);
    for (field, op, value, pair, n) in [
        ("customer", "is_true", "", json!([]), 2),
        ("customer", "is_false", "", json!([]), 1),
        ("customerSeen", "last_days", "10", json!([]), 1),
        ("customerSeen", "never", "", json!([]), 1),
        ("visits", "gte", "2", json!([]), 1),
        ("spent", "between", "", json!(["5", "50"]), 1),
        ("campaignOpened", "last_days", "7", json!([]), 1),
        ("campaignSent", "ever", "", json!([]), 1),
        ("campaignClicked", "never", "", json!([]), 3),
        ("campaignReplied", "not_last_days", "7", json!([]), 3),
        ("own:pet", "contains", "dog", json!([]), 1),
        ("own:pet", "not_set", "", json!([]), 2),
    ] {
        assert_eq!(count(field, op, value, pair).await, n, "{field} {op}");
    }
    // A campaign asks the same of its list and of the lists it leaves out.
    let of = |name: &str, field: &str| {
        json!({ "name": name, "kind": "segment", "mode": "live", "match": "all",
        "rules": json!([{ "match": "all", "rules": [{ "field": field, "op": "is_true" }] }]).to_string() })
    };
    let buyers = w.seed("audiences", of("Buyers", "customer")).await;
    let c = w.email(&buyers).await;
    let people = format!("/campaigns/{c}/people");
    let all = w.ok(&w.member, Method::GET, &people, None).await;
    assert_eq!(all["reached"], 2);
    let mut mcp = w.h.mcp().await;
    let more = mcp
        .call(
            "add_customers_as_contacts",
            json!({ "org": ORG, "reason": "Reach them" }),
        )
        .await;
    assert_eq!(more.unwrap()["made"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn buying_booking_and_paying_count_as_seen() {
    let w = world().await;
    for name in ["ann", "bob", "col", "dan"] {
        let v = json!({ "name": name, "email": format!("{name}@example.com"), "stage": "converted", "lastActivity": ago(400) });
        w.seed("contacts", v).await;
    }
    let order = |who: &str, test: bool| json!({ "id": "o", "values": { "email": format!("{who}@example.com"), "test": test } });
    w.tells("ecomm.orders.created", 10, order("ann", false))
        .await;
    w.tells("ecomm.orders.created", 10, order("dan", true))
        .await;
    let done = json!({ "id": "b", "changed": ["status"], "values": { "email": "bob@example.com", "phone": "1", "status": "completed" } });
    w.tells("bookings.bookings.updated", 20, done).await;
    for (status, days) in [("success", 30), ("failed", 3)] {
        let paid = json!({ "id": "p", "changed": ["status"], "values": { "customerEmail": "col@example.com", "status": status } });
        w.tells("finance.payments.updated", days, paid).await;
    }
    w.tells("bookings.bookings.created", 25, json!({ "id": "b" }))
        .await;
    assert_eq!(w.names("").await, ["dan"]);
    assert_eq!(w.names("days=15").await, ["bob", "col", "dan"]);
    assert_eq!(w.names("days=5").await, ["ann", "bob", "col", "dan"]);
    // Only the address and the time are kept.
    let kept = w.h.records.db.collection::<Document>(HEARD);
    let one = kept
        .find_one(doc! { "kind": "seen" })
        .await
        .unwrap()
        .unwrap();
    let mut keys: Vec<&String> = one.keys().collect();
    keys.sort();
    assert_eq!(keys, ["_id", "at", "expireAt", "key", "kind", "orgId"]);
    w.h.drop().await;
}

#[tokio::test]
async fn calls_are_written_down_and_people_go_on_a_list() {
    let w = world().await;
    let ann = json!({ "name": "Ann", "email": "ann@example.com", "stage": "converted", "lastActivity": ago(100) });
    let ann = w.seed("contacts", ann).await;
    let no = json!({ "name": "Nor", "email": "nor@example.com", "stage": "converted", "optedOut": ["marketing"], "lastActivity": ago(100) });
    let no = w.seed("contacts", no).await;
    let guy = json!({ "name": "Guy", "email": "guy@example.com", "phone": "555 0100 300", "city": "Rome", "whatsapp": false, "lastSeen": ago(100), "spent": 5 });
    w.customer("g", guy).await;

    let calls = "/winback/c-g/calls";
    let long = "x".repeat(1001);
    for (body, field) in [
        (json!({ "outcome": "sold" }), "outcome"),
        (json!({ "outcome": "note", "text": " " }), "text"),
        (json!({ "outcome": "reached", "text": long }), "text"),
    ] {
        let v = w
            .refused(&w.member, Method::POST, calls, Some(body), BAD)
            .await;
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let said = json!({ "outcome": "call-back", "text": "On Monday" });
    w.ok(&w.member, Method::POST, calls, Some(said.clone()))
        .await;
    w.foreign(Method::POST, calls, said).await;
    let gone = "/winback/nobody/calls";
    w.refused(&w.member, Method::GET, gone, None, StatusCode::NOT_FOUND)
        .await;
    assert_eq!(w.names("called=yes").await, ["Guy"]);
    assert_eq!(w.names("called=never").await, ["Ann", "Nor"]);

    let seed = |v: Value| w.seed("audiences", v);
    let list = seed(json!({ "name": "Back", "kind": "list", "mode": "live" })).await;
    let fixed = seed(json!({ "name": "Fixed", "kind": "list", "mode": "fixed" })).await;
    let crm = seed(json!({ "name": "CRM", "kind": "crm", "mode": "live" })).await;
    let send = "/winback/audience";
    let ask = |ids: &[&str], list: &str| Some(json!({ "ids": ids, "audience": list }));
    for body in [
        ask(&[], &list),
        ask(&["c-g"], "gone"),
        ask(&["c-g"], &fixed),
    ] {
        w.refused(&w.member, Method::POST, send, body, BAD).await;
    }
    let r = w
        .ok(&w.member, Method::POST, send, ask(&["c-g"], &crm))
        .await;
    assert_eq!(
        r["results"][0]["error"],
        "This list takes only contacts of the CRM."
    );
    let ids = [ann.as_str(), &no, "c-g", "nobody"];
    let r = w.ok(&w.member, Method::POST, send, ask(&ids, &list)).await;
    assert_eq!((&r["done"], &r["failed"]), (&json!(2), &json!(2)));
    assert_eq!(r["results"][1]["error"], "Asked not to get offers.");
    let on = w.h.records.db.collection::<Document>(MEMBERS);
    let mine = doc! { "orgId": ORG, "list": &list, "mark": "manual" };
    assert_eq!(on.count_documents(mine).await.unwrap(), 2);

    // Hal opted out as a contact that is in the bin now: that still counts.
    let hal = json!({ "name": "Hal", "email": "hal@example.com", "optedOut": ["marketing"] });
    let hal = w.seed("contacts", hal).await;
    let bin = format!("/m/contacts/{hal}");
    let (s, _) = w.call(&w.owner, Method::DELETE, &bin, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    w.customer("h", json!({ "name": "Hal", "email": "hal@example.com" }))
        .await;
    let r = w
        .ok(&w.member, Method::POST, send, ask(&["c-h"], &list))
        .await;
    assert_eq!(r["results"][0]["error"], "Asked not to get offers.");

    // Guy is a contact now, with what he said about WhatsApp, and keeps his calls.
    let d = w.desk("q=guy").await;
    let guy = &d["items"][0];
    let id = guy["contact"].as_str().unwrap();
    assert_eq!((&guy["id"], &guy["calls"]), (&json!(id), &json!(1)));
    let v = w.values("contacts", id).await;
    assert_eq!(
        (&v["whatsappOptedOut"], &v["stage"], &v["city"]),
        (&json!(true), &json!("converted"), &json!("Rome"))
    );
    let log = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/winback/{id}/calls"),
            None,
        )
        .await;
    assert_eq!(log["notes"][0]["text"], "On Monday");
    assert_eq!(log["notes"][0]["by"], "sam@acme.com");
    let eve = w.eve().await;
    for (org, expect) in [(ORG, StatusCode::FORBIDDEN), ("other", BAD)] {
        let path = format!("/api/o/{org}{send}");
        let body = ask(&["c-g"], &list);
        let r = w.h.call(Method::POST, &path, body, Some(&eve)).await;
        assert_eq!(r.0, expect, "{}", r.1);
    }
    w.h.drop().await;
}

#[tokio::test]
async fn ai_clients_work_the_desk_and_see_the_workload() {
    let w = world().await;
    let ann = json!({ "name": "Ann", "email": "ann@example.com", "stage": "converted", "lastActivity": ago(100), "followUp": "2020-01-01", "owner": "Mo@acme.com" });
    let ann = w.seed("contacts", ann).await;
    let list = json!({ "name": "Back", "kind": "list", "mode": "live" });
    let list = w.seed("audiences", list).await;
    let today = day_key(now_ms(), 330);
    for (who, due, status) in [
        (Some("mo@acme.com"), "2020-01-01", "open"),
        (Some("mo@acme.com"), today.as_str(), "open"),
        (Some("mo@acme.com"), "2020-01-01", "done"),
        (None, "2090-01-01", "open"),
    ] {
        let t = json!({ "title": "Call", "kind": "todo", "status": status, "assignee": who, "dueDate": due });
        w.seed("tasks", t).await;
    }
    let ask =
        json!({ "title": "Look", "kind": "post", "status": "pending", "reviewer": "mo@acme.com" });
    w.seed("approvals", ask).await;
    for status in ["open", "done"] {
        let c = json!({ "message": "Hi", "kind": "comment", "network": "instagram", "status": status, "assignee": "zoe@acme.com" });
        w.seed("inbox", c).await;
    }
    let chat = Row {
        id: "chat".into(),
        org: ORG.into(),
        rev: 1,
        by: String::new(),
        at: 1,
        updated: 1,
        data: crate::social::chats::Chat {
            status: "open".into(),
            ..Default::default()
        },
    };
    let chats =
        w.h.records
            .db
            .collection::<Row<crate::social::chats::Chat>>(crate::social::chats::CHATS);
    chats.insert_one(chat).await.unwrap();
    let load = w.ok(&w.member, Method::GET, "/workload", None).await;
    let row = |email: &str, n: [usize; 7]| json!({ "email": email, "tasks": n[0], "overdue": n[1], "approvals": n[2], "comments": n[3], "chats": n[4], "followUps": n[5], "all": n[6] });
    assert_eq!(
        load["people"],
        json!([
            row("", [1, 0, 0, 0, 1, 0, 2]),
            row("mo@acme.com", [2, 1, 1, 0, 0, 1, 4]),
            row("zoe@acme.com", [0, 0, 0, 1, 0, 0, 1]),
        ])
    );
    let eve = w.eve().await;
    let other =
        w.h.call(Method::GET, "/api/o/other/workload", None, Some(&eve));
    assert_eq!(other.await.1["people"], json!([]));

    let mut mcp = w.h.mcp().await;
    let load = mcp
        .call("get_team_workload", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(load["people"].as_array().unwrap().len(), 3);
    let found = mcp
        .call("list_inactive_customers", json!({ "org": ORG, "days": 60 }))
        .await
        .unwrap();
    assert_eq!(found["items"][0]["id"], json!(ann));
    let call = json!({ "org": ORG, "person_id": ann, "call": { "outcome": "reached" }, "reason": "Asked" });
    let made = mcp.call("log_customer_call", call).await.unwrap();
    assert_eq!(made["outcome"], "reached");
    let put = json!({ "org": ORG, "ids": [ann], "audience": list, "reason": "Asked" });
    let put = mcp
        .call("add_inactive_customers_to_audience", put)
        .await
        .unwrap();
    assert_eq!(put["done"], 1);
    w.h.drop().await;
}
