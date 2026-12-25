//! Help tickets, policies and papers to sign, and tracked hours (see `tests.rs`). Asha asks, Ravi is given the ticket,
//! the boss runs the desk; what Legal and the Time Tracker do arrives as their events.

use crate::tests::{ORG, World, world, world_that};
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode};
use portal_engine::records::Actor;
use portal_engine::testing::{member_event, org_event};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const MADE: StatusCode = StatusCode::CREATED;
const GONE: StatusCode = StatusCode::NOT_FOUND;
const CLASH: StatusCode = StatusCode::CONFLICT;
const NEVER: StatusCode = StatusCode::FORBIDDEN;
const ASHA: &str = "asha@acme.com";
const RAVI: &str = "ravi@acme.com";
const BOSS: &str = "boss@acme.com";

impl World {
    async fn txt(&self, who: &str, name: &str) -> Value {
        let path = format!("/api/o/{ORG}/files?module=tickets&field=files");
        let (s, v) = self.h.upload(&path, name, b"It beeps\n", Some(who)).await;
        assert!(s.is_success(), "{v}");
        v
    }

    async fn ticket(&self, files: Value) -> String {
        let body = json!({ "subject": "The laptop beeps", "category": "it", "description": "Since Monday", "files": files });
        let (s, v) = self.post(&self.asha, "/me/tickets", body).await;
        assert_eq!(s, MADE, "{v}");
        v["ticket"]["id"].as_str().unwrap().to_owned()
    }

    /// HR changes one value of the record whose field holds a value.
    pub async fn change(&self, (module, field, value): (&str, &str, &str), key: &str, to: Value) {
        let mut r = self.only(module, field, value).await;
        r.values.insert(key.into(), to);
        let by = Actor::person("hr@events");
        let saved = self
            .h
            .records
            .update(ORG, module, &r.id, &r.values, r.version, &by);
        saved.await.unwrap_or_else(|e| panic!("{}", e.message));
    }

    /// Another organization with the same person in it, and what she sees at `path` there.
    pub async fn elsewhere(&self, path: &str) -> (StatusCode, Value) {
        self.h.send(org_event("other", 1, "Other")).await;
        let her = member_event("other", ASHA, "owner", &["employee"], 1);
        self.h.send(her).await;
        let path = format!("/api/o/other{path}");
        self.h
            .call(Method::GET, &path, None, Some(&self.asha))
            .await
    }
}

#[tokio::test]
async fn a_help_ticket_goes_from_the_question_to_the_answer() {
    let w = world().await;
    let boss = w.boss().await;
    w.refused(
        &w.asha,
        "/me/tickets",
        json!({ "subject": " ", "category": "it" }),
        &["subject", "description"],
    )
    .await;
    let odd = json!({ "subject": "Hm", "category": "moon", "description": "Hm" });
    w.refused(&w.asha, "/me/tickets", odd, &["category"]).await;
    let photo = w.txt(&w.asha, "beep.txt").await;
    let id = w.ticket(json!([photo])).await;
    assert_eq!(
        w.says(BOSS, "Asha Rao needs help: The laptop beeps").await,
        1
    );
    let path = format!("/me/tickets/{id}");
    let at = |rest: &str| format!("{path}/{rest}");

    let all = w.see(&w.asha, "/me/tickets").await;
    assert_eq!(all["mine"][0]["values"]["number"], "TKT-00001");
    assert_eq!((&all["handled"], &all["desk"]), (&json!([]), &json!(false)));
    let desk = w.see(&boss, "/me/tickets").await;
    assert_eq!(desk["handled"][0]["id"], id.as_str());
    assert_eq!((&desk["mine"], &desk["desk"]), (&json!([]), &json!(true)));
    assert_eq!(w.see(&w.ravi, "/me/tickets").await["handled"], json!([]));
    for (who, rest, body) in [
        (&w.ravi, "replies", json!({ "text": "Hi" })),
        (&w.ravi, "status", json!({ "status": "closed" })),
        (&w.ravi, "handler", json!({ "assignee": RAVI })),
        (&w.ravi, "escalate", json!({ "reason": "Now" })),
    ] {
        assert_eq!(w.post(who, &at(rest), body).await.0, GONE, "{rest}");
    }

    // The desk gives it to Ravi, a plain member, who sees the file and answers.
    let give = at("handler");
    let (s, _) = w.post(&w.asha, &give, json!({ "assignee": ASHA })).await;
    assert_eq!(s, NEVER);
    w.refused(
        &boss,
        &give,
        json!({ "assignee": "x@other.com" }),
        &["assignee"],
    )
    .await;
    let (s, v) = w.post(&boss, &give, json!({ "assignee": RAVI })).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["ticket"]["values"]["assigneeName"], "Ravi Kumar");
    assert_eq!(w.says(RAVI, "gave you a help ticket").await, 1);
    let file = at(&format!("files/{}", photo["id"].as_str().unwrap()));
    let full = format!("/api/o/{ORG}{file}");
    let res =
        w.h.raw(Method::GET, &full, Body::empty(), None, Some(&w.ravi))
            .await;
    assert_eq!(res.status(), OK);
    let bytes = to_bytes(res.into_body(), 1000).await.unwrap();
    assert_eq!(&bytes[..], b"It beeps\n");
    assert_eq!(
        w.call(&w.ravi, Method::GET, &at("files/none"), None)
            .await
            .0,
        GONE
    );
    assert_eq!(w.call(&w.meera, Method::GET, &file, None).await.0, GONE);

    let replies = at("replies");
    w.refused(&w.ravi, &replies, json!({ "text": " " }), &["text"])
        .await;
    w.refused(
        &w.asha,
        &replies,
        json!({ "text": "x", "internal": true }),
        &["internal"],
    )
    .await;
    let note = json!({ "text": "She drops it a lot", "internal": true });
    let mut with_file = note.clone();
    with_file["files"] = json!([photo]);
    w.refused(&w.ravi, &replies, with_file, &["files"]).await;
    assert_eq!(w.post(&w.ravi, &replies, note).await.0, OK);
    let guide = w.txt(&w.ravi, "guide.txt").await;
    let answer = json!({ "text": "Try this", "files": [guide] });
    let (s, v) = w.post(&w.ravi, &replies, answer).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["ticket"]["values"]["status"], "in-progress");
    assert_eq!(w.says(ASHA, "Ravi Kumar answered").await, 1);
    let hers = w.see(&w.asha, &path).await;
    assert!(!hers.to_string().contains("drops"), "{hers}");
    assert_eq!(hers["files"].as_array().unwrap().len(), 1);
    assert_eq!(hers["messages"][1]["files"][0]["id"], guide["id"]);
    assert_eq!(
        (&hers["asks"], &hers["handles"]),
        (&json!(true), &json!(false))
    );
    let his = w.see(&w.ravi, &path).await;
    assert_eq!(his["messages"][1]["kind"], "note");

    // Resolved, not quite, and closed by the person.
    let status = at("status");
    let set = async |who: &str, to: &str| w.post(who, &status, json!({ "status": to })).await.0;
    assert_eq!(set(&w.asha, "resolved").await, NEVER);
    assert_eq!(set(&w.ravi, "moon").await, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(set(&w.asha, "open").await, CLASH, "it is open");
    assert_eq!(set(&w.ravi, "resolved").await, OK);
    assert_eq!(set(&w.ravi, "resolved").await, CLASH);
    assert_eq!(w.says(ASHA, "Help ticket now resolved").await, 1);
    let (s, v) = w
        .post(&w.asha, &replies, json!({ "text": "It beeps again" }))
        .await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["ticket"]["values"]["status"], "in-progress");
    assert_eq!(v["ticket"]["values"]["resolvedAt"], Value::Null);
    assert_eq!(w.says(RAVI, "Asha Rao answered").await, 1);
    assert_eq!(set(&w.asha, "closed").await, OK);
    assert_eq!(
        w.post(&w.asha, &replies, json!({ "text": "Hm" })).await.0,
        CLASH
    );
    let (s, _) = w.post(&boss, &give, json!({ "assignee": "" })).await;
    assert_eq!(s, CLASH, "a closed one");
    assert_eq!(set(&w.asha, "open").await, OK);
    let (_, v) = w.post(&boss, &give, json!({ "assignee": "" })).await;
    assert_eq!(v["ticket"]["values"]["assignee"], Value::Null);

    let (_, none) = w.elsewhere("/me/tickets").await;
    assert_eq!(none["handled"], json!([]));
    assert_eq!(w.elsewhere(&path).await.0, GONE);
    w.h.drop().await;
}

#[tokio::test]
async fn an_escalated_ticket_is_urgent_until_the_desk_answers() {
    let w = world().await;
    let boss = w.boss().await;
    let id = w.ticket(json!([])).await;
    let up = format!("/me/tickets/{id}/escalate");
    w.refused(&w.asha, &up, json!({}), &["reason"]).await;
    let why = json!({ "reason": "I cannot work" });
    let (s, v) = w.post(&w.asha, &up, why.clone()).await;
    assert_eq!(s, OK, "{v}");
    let t = &v["ticket"]["values"];
    assert_eq!(
        (&t["priority"], &t["escalated"]),
        (&json!("high"), &json!(true))
    );
    assert_eq!(w.says(BOSS, "Asha Rao escalated a help ticket").await, 1);
    assert_eq!(w.post(&w.asha, &up, why.clone()).await.0, CLASH, "once");

    // The first of the desk who answers takes it; after that it may be escalated again.
    let text = json!({ "text": "On my way" });
    let replies = format!("/me/tickets/{id}/replies");
    let (_, v) = w.post(&boss, &replies, text.clone()).await;
    let t = &v["ticket"]["values"];
    assert_eq!(
        (&t["assignee"], &t["escalated"]),
        (&json!(BOSS), &json!(false))
    );
    let (_, v) = w.post(&w.asha, &up, why.clone()).await;
    assert_eq!(v["ticket"]["values"]["escalationLevel"].as_f64(), Some(2.0));
    let said = w.see(&w.asha, &format!("/me/tickets/{id}")).await;
    assert_eq!(said["messages"][0]["kind"], "escalation");
    assert_eq!(said["messages"][0]["text"], "I cannot work");

    let status = format!("/me/tickets/{id}/status");
    let (s, v) = w
        .post(&boss, &status, json!({ "status": "resolved" }))
        .await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["ticket"]["values"]["escalated"], false);
    assert_eq!(w.post(&w.asha, &up, why).await.0, CLASH, "it is done");

    // Someone of the desk asks too; nobody else hears of their own answer.
    let own = json!({ "subject": "A key", "category": "facilities", "priority": "low", "description": "Lost it" });
    let (_, v) = w.post(&boss, "/me/tickets", own).await;
    let id = v["ticket"]["id"].as_str().unwrap().to_owned();
    assert_eq!(v["ticket"]["values"]["number"], "TKT-00002");
    let (_, v) = w
        .post(&boss, &format!("/me/tickets/{id}/replies"), text)
        .await;
    assert_eq!(
        v["ticket"]["values"]["status"], "open",
        "an answer of who asked"
    );
    assert_eq!(w.says(BOSS, "A key").await, 0);
    w.h.drop().await;
}

pub fn policy(category: &str, hash: &str) -> Value {
    json!({ "title": "Code of conduct", "category": category, "status": "published", "revision": "2",
        "content": format!("<p>Wording {hash}</p>"), "contentHash": hash, "requiresAcceptance": true })
}

pub fn request(kind: &str, of: &str, status: &str) -> Value {
    json!({ "title": "To sign", "kind": kind, kind: of, "signerEmail": "Asha@acme.com", "status": status,
        "message": "By Friday", "sentAt": "2026-12-01T09:00:00Z", "expiresAt": "2999-12-20T09:00:00Z" })
}

#[tokio::test]
async fn a_policy_is_read_and_signed_once_for_each_wording() {
    let w = world_that(true).await;
    let on = "legal.policies.updated";
    w.hears(on, "p1", &[], policy("security", "h1")).await;
    let page = async |who: &str| w.see(who, "/me/policies").await;
    assert_eq!(
        page(&w.asha).await["policies"][0]["waits"],
        false,
        "to read"
    );
    assert_eq!(w.says(ASHA, "To read and sign").await, 0);

    // HR says that everyone accepts security policies.
    w.change(
        ("work-rules", "name", "default"),
        "staffPolicies",
        json!(["security"]),
    )
    .await;
    assert_eq!(page(&w.asha).await["policies"][0]["waits"], true);
    let home = w.see(&w.asha, "/me/home").await;
    assert_eq!(home["toDo"][0]["kind"], "policy");
    w.hears(on, "p1", &[], policy("security", "h2")).await;
    assert_eq!(w.says(RAVI, "To read and sign: Code of conduct").await, 1);

    let read = w.see(&w.asha, "/me/policies/p1").await;
    assert_eq!(read["content"], "<p>Wording h2</p>");
    let path = "/me/policies/p1/accept";
    let sign = |hash: &str| json!({ "contentHash": hash, "signedName": " Asha Rao " });
    w.refused(
        &w.asha,
        path,
        json!({ "contentHash": "h2" }),
        &["signedName"],
    )
    .await;
    assert_eq!(
        w.post(&w.asha, path, sign("h1")).await.0,
        CLASH,
        "old wording"
    );
    for _ in 0..2 {
        let (s, v) = w.post(&w.asha, path, sign("h2")).await;
        assert_eq!(s, OK, "{v}");
        assert_eq!(
            (&v["waits"], &v["signedName"]),
            (&json!(false), &json!("Asha Rao"))
        );
    }
    let told = w.h.told("employee.policy-acceptances.created").await;
    assert_eq!(told.len(), 1, "told once");
    assert_eq!(
        (&told[0]["employee"], &told[0]["contentHash"]),
        (&json!(ASHA), &json!("h2"))
    );
    assert_eq!(
        page(&w.ravi).await["policies"][0]["waits"],
        true,
        "only hers"
    );

    // Another wording waits again; one accepted with Legal's link counts too.
    w.hears(on, "p1", &[], policy("security", "h3")).await;
    let v = page(&w.asha).await["policies"][0].clone();
    assert_eq!((&v["waits"], &v["changed"]), (&json!(true), &json!(true)));
    let there = json!({ "email": ASHA, "policy": "p1", "contentHash": "h3", "acceptedAt": "2026-12-02T09:00:00Z" });
    w.hears("legal.acceptances.created", "a1", &[], there).await;
    let guest = json!({ "email": "guest@web.com", "policy": "p1", "contentHash": "h3" });
    w.hears("legal.acceptances.created", "a2", &[], guest).await;
    assert_eq!(page(&w.asha).await["policies"][0]["waits"], false);

    // A small correction asks nobody again and tells nobody again.
    let told = w.says(ASHA, "To read and sign: Code of conduct").await;
    let mut fixed = policy("security", "h4");
    fixed["stillAccepted"] = json!("h3");
    w.hears(on, "p1", &[], fixed).await;
    let v = page(&w.asha).await["policies"][0].clone();
    assert_eq!((&v["waits"], &v["changed"]), (&json!(false), &json!(false)));
    assert_eq!(page(&w.ravi).await["policies"][0]["waits"], true);
    let again = w.says(ASHA, "To read and sign: Code of conduct").await;
    assert_eq!(told, again);

    let (_, none) = w.elsewhere("/me/policies").await;
    assert_eq!(none["policies"], json!([]));
    assert_eq!(w.elsewhere("/me/policies/p1").await.0, GONE);
    w.hears("legal.policies.deleted", "p1", &[], json!({}))
        .await;
    assert_eq!(page(&w.asha).await["policies"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn papers_to_sign_are_shown_to_whom_legal_asked() {
    let w = world().await;
    let on = "legal.signature-requests.created";
    w.hears("legal.policies.created", "p1", &[], policy("consent", "h1"))
        .await;
    let page = async |who: &str| w.see(who, "/me/policies").await;
    assert_eq!(page(&w.asha).await["policies"], json!([]), "not for staff");
    w.hears(on, "r1", &[], request("policy", "p1", "sent"))
        .await;
    w.hears(on, "r2", &[], request("contract", "c1", "sent"))
        .await;
    w.hears(on, "r3", &[], request("document", "d1", "cancelled"))
        .await;
    assert_eq!(w.says(ASHA, "To read and sign: To sign").await, 2);
    let v = page(&w.asha).await;
    let p = &v["policies"][0];
    assert_eq!(
        (&p["waits"], &p["message"]),
        (&json!(true), &json!("By Friday"))
    );
    assert_eq!(v["papers"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["papers"][0]["kind"], "contract");
    let home = w.see(&w.asha, "/me/home").await;
    let kinds: Vec<&Value> = home["toDo"].as_array().unwrap().iter().collect();
    assert_eq!(kinds.len(), 2, "{home}");
    assert_eq!(
        (&kinds[0]["kind"], &kinds[1]["kind"]),
        (&json!("policy"), &json!("paper"))
    );
    assert_eq!(kinds[1]["date"], "2999-12-20");
    assert_eq!(page(&w.ravi).await["papers"], json!([]), "only hers");

    w.hears(
        "legal.signature-requests.updated",
        "r2",
        &[],
        request("contract", "c1", "signed"),
    )
    .await;
    assert_eq!(page(&w.asha).await["papers"][0]["status"], "signed");
    w.hears("legal.signature-requests.deleted", "r2", &[], json!({}))
        .await;
    assert_eq!(page(&w.asha).await["papers"], json!([]));

    // Who left signs nothing here any more.
    w.change(("profiles", "email", ASHA), "status", json!("exited"))
        .await;
    let sign = json!({ "contentHash": "h1", "signedName": "Asha Rao" });
    let (s, _) = w.post(&w.asha, "/me/policies/p1/accept", sign).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn tracked_hours_are_counted_by_month() {
    let w = world().await;
    let day = |day: &str, worked: u32| {
        json!({ "employee": ASHA, "day": day, "workedMinutes": worked, "activeMinutes": worked - 30,
            "offComputerMinutes": 30, "idleMinutes": 5, "targetMinutes": 480 })
    };
    let made = "tracker.daily-totals.created";
    w.hears(made, "d1", &[], day("2026-11-02", 300)).await;
    w.hears(made, "d2", &[], day("2026-11-03", 500)).await;
    w.hears(made, "d3", &[], day("2026-12-01", 60)).await;
    w.hears(
        "tracker.daily-totals.updated",
        "d1",
        &[],
        day("2026-11-02", 420),
    )
    .await;
    let november = "/me/tracked?month=2026-11";
    let v = w.see(&w.asha, november).await;
    assert_eq!(v["total"]["workedMinutes"].as_f64(), Some(920.0));
    assert_eq!(v["total"]["targetMinutes"].as_f64(), Some(960.0));
    assert_eq!(v["days"][0]["day"], "2026-11-03", "newest first");
    assert_eq!(v["details"], Value::Null, "no Time Tracker for her");
    assert_eq!(v["earned"], Value::Null, "no rate");
    let paid = "tracker.pay-rates.updated";
    let rate = |rate: Value| json!({ "employee": ASHA, "rate": rate, "currency": "INR" });
    w.hears(paid, ASHA, &[], rate(json!(300))).await;
    assert_eq!(
        w.see(&w.asha, november).await["earned"],
        json!({ "rate": 300.0, "currency": "INR", "amount": 4600.0 })
    );
    assert_eq!(w.see(&w.ravi, november).await["earned"], Value::Null);
    w.hears(paid, ASHA, &[], rate(Value::Null)).await;
    assert_eq!(w.see(&w.asha, november).await["earned"], Value::Null);
    w.h.send(member_event(
        ORG,
        ASHA,
        "member",
        &["employee", "tracker"],
        2,
    ))
    .await;
    let v = w.see(&w.asha, november).await;
    assert!(v["details"].as_str().unwrap().ends_with("/o/acme/my-time"));
    assert_eq!(
        w.see(&w.ravi, november).await["days"],
        json!([]),
        "only hers"
    );
    let this = w.see(&w.asha, "/me/tracked").await;
    assert_eq!(this["month"], w.day().await[..7]);
    let (s, _) = w
        .call(&w.asha, Method::GET, "/me/tracked?month=soon", None)
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.hears(
        "tracker.daily-totals.deleted",
        "d2",
        &[],
        day("2026-11-03", 500),
    )
    .await;
    assert_eq!(
        w.see(&w.asha, november).await["days"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (s, none) = w.elsewhere(november).await;
    assert_eq!((s, &none["days"]), (OK, &json!([])));
    w.h.drop().await;
}

#[tokio::test]
async fn ai_apps_do_the_same() {
    let w = world().await;
    w.boss().await;
    w.ai_for_everyone().await;
    w.hears(
        "legal.policies.created",
        "p1",
        &[],
        policy("security", "h1"),
    )
    .await;
    let mut asha = w.h.mcp_as(ORG, ASHA, true).await;
    let mut boss = w.h.mcp_as(ORG, BOSS, true).await;
    let why = "They asked me to";
    let ask = json!({ "subject": "Payslip", "category": "payroll", "description": "My pay looks wrong", "reason": why });
    let made = asha.call("open_help_ticket", ask).await.unwrap();
    assert!(!made.to_string().contains("looks wrong"), "{made}");
    let id = made["id"].clone();
    let list = asha.call("list_my_help_tickets", json!({})).await.unwrap();
    assert_eq!(list["mine"][0]["id"], id);
    assert!(!list.to_string().contains("looks wrong"), "{list}");
    for (tool, args) in [
        (
            "give_help_ticket",
            json!({ "id": id, "assignee": RAVI, "reason": why }),
        ),
        (
            "answer_help_ticket",
            json!({ "id": id, "text": "We look", "reason": why }),
        ),
        (
            "set_help_ticket_status",
            json!({ "id": id, "status": "in-progress", "reason": why }),
        ),
    ] {
        let out = boss.call(tool, args).await;
        if tool == "set_help_ticket_status" {
            assert!(out.is_err(), "the answer did that");
        } else {
            out.unwrap_or_else(|e| panic!("{tool}: {e}"));
        }
    }
    let up = json!({ "id": id, "why": "Rent is due", "reason": why, "confirm": true });
    asha.call("escalate_help_ticket", up).await.unwrap();
    let one = asha
        .call("get_help_ticket", json!({ "id": id }))
        .await
        .unwrap();
    assert_eq!(one["messages"].as_array().unwrap().len(), 3, "{one}");
    let closed = json!({ "id": id, "status": "closed", "reason": why });
    asha.call("set_help_ticket_status", closed).await.unwrap();

    let all = asha.call("list_my_policies", json!({})).await.unwrap();
    let read = json!({ "id": all["policies"][0]["id"] });
    let policy = asha.call("read_policy", read).await.unwrap();
    let mut sign = json!({ "id": policy["id"], "contentHash": policy["contentHash"], "signedName": "Asha Rao", "reason": why });
    assert!(asha.call("accept_policy", sign.clone()).await.is_err());
    sign["confirm"] = json!(true);
    let done = asha.call("accept_policy", sign).await.unwrap();
    assert_eq!(done["signedName"], "Asha Rao");
    let hours = asha.call("get_my_tracked_hours", json!({})).await.unwrap();
    assert_eq!(hours["days"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn a_policy_for_hr_only_is_shown_to_whom_legal_asked() {
    let w = world_that(true).await;
    w.change(
        ("work-rules", "name", "default"),
        "staffPolicies",
        json!(["security"]),
    )
    .await;
    let mut p = policy("security", "h1");
    p["audience"] = json!("hr");
    w.hears("legal.policies.created", "p1", &[], p).await;
    let page = async |who: &str| w.see(who, "/me/policies").await["policies"].clone();
    assert_eq!(page(&w.asha).await, json!([]));
    assert_eq!(w.says(ASHA, "To read and sign").await, 0);
    let on = "legal.signature-requests.created";
    w.hears(on, "r1", &[], request("policy", "p1", "sent"))
        .await;
    assert_eq!(page(&w.asha).await[0]["waits"], true);
    assert_eq!(page(&w.ravi).await, json!([]));

    // For all staff, it is there for everybody.
    let mut p = policy("security", "h1");
    p["audience"] = json!("staff");
    w.hears("legal.policies.updated", "p1", &[], p).await;
    assert_eq!(page(&w.ravi).await[0]["waits"], true);
    w.h.drop().await;
}
