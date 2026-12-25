//! Emails and the bell of what is due.

use super::due;
use super::support::{Crew, ORG};
use axum::http::Method;
use portal_engine::kit::{now_ms, stamp};
use serde_json::{Value, json};

fn at(minutes: i64) -> String {
    stamp(now_ms() + minutes * 60_000)
}

/// The emails that wait to go: `(recipient, subject, body)`.
async fn mails(c: &Crew) -> Vec<(String, String, String)> {
    let all = c
        .raw_ok(
            &c.owner,
            Method::GET,
            "/m/broadcast-messages?pageSize=50",
            None,
        )
        .await;
    let get = |m: &Value, k: &str| m["values"][k].as_str().unwrap_or_default().to_owned();
    let list = all["items"].as_array().unwrap();
    list.iter()
        .map(|m| (get(m, "recipient"), get(m, "subject"), get(m, "body")))
        .collect()
}

async fn make(c: &Crew, who: &str, module: &str, values: Value) -> Value {
    let body = Some(json!({ "values": values }));
    c.raw_ok(who, Method::POST, &format!("/m/{module}"), body)
        .await
}

#[tokio::test]
async fn what_falls_due_is_mailed_once_and_stands_in_the_bell() {
    let c = Crew::new(false, false).await;
    let r = json!({ "title": "Call Asha", "dueAt": at(-2), "status": "pending", "notes": "Price <list>" });
    let mine = make(&c, &c.member, "reminders", r).await;
    make(
        &c,
        &c.owner,
        "reminders",
        json!({ "title": "Later", "dueAt": at(60), "status": "pending" }),
    )
    .await;
    make(
        &c,
        &c.owner,
        "reminders",
        json!({ "title": "Old", "dueAt": at(-600), "status": "pending" }),
    )
    .await;
    make(&c, &c.owner, "reminders", json!({ "title": "Ex", "dueAt": at(-2), "status": "pending", "assignedTo": "gone@acme.com" })).await;
    let company = make(&c, &c.owner, "companies", json!({ "name": "Blue" })).await;
    let task = json!({ "title": "Send offer", "kind": "task", "dueAt": at(-1), "assignedTo": "sam@acme.com", "account": company["id"] });
    make(&c, &c.owner, "activities", task).await;
    for _ in 0..2 {
        due::due_now(&c.h.records).await.unwrap();
    }
    let sent = mails(&c).await;
    assert_eq!(sent.len(), 2, "{sent:?}");
    let call = sent.iter().find(|m| m.1 == "Reminder: Call Asha").unwrap();
    assert_eq!(call.0, "sam@acme.com");
    assert!(call.2.contains("Price &lt;list&gt;") && call.2.contains("/o/acme/reminders"));
    let offer = sent.iter().find(|m| m.1 == "Reminder: Send offer").unwrap();
    let page = format!("/o/acme/companies/{}", company["id"].as_str().unwrap());
    assert!(offer.2.contains(&page), "{}", offer.2);

    let bell = c.ok(&c.member, Method::GET, "/due", None).await;
    assert_eq!(bell["unread"], 2);
    assert_eq!(bell["items"][0]["title"], "Send offer");
    let seen = json!({ "at": bell["items"][0]["at"] });
    let bell = c.ok(&c.member, Method::PUT, "/due", Some(seen)).await;
    assert_eq!(
        (&bell["unread"], bell["items"].as_array().unwrap().len()),
        (&json!(0), 2)
    );

    // Moved to a new time, it is told of again; ticked off, it leaves the bell.
    let path = format!("/m/reminders/{}", mine["id"].as_str().unwrap());
    let mut v = mine["values"].clone();
    v["dueAt"] = json!(at(-1));
    let moved = c
        .raw_ok(
            &c.member,
            Method::PUT,
            &path,
            Some(json!({ "values": v, "version": 1 })),
        )
        .await;
    due::due_now(&c.h.records).await.unwrap();
    assert_eq!(mails(&c).await.len(), 3);
    let mut v = moved["values"].clone();
    v["status"] = json!("done");
    c.raw_ok(
        &c.member,
        Method::PUT,
        &path,
        Some(json!({ "values": v, "version": 2 })),
    )
    .await;
    let bell = c.ok(&c.member, Method::GET, "/due", None).await;
    assert_eq!(bell["items"].as_array().unwrap().len(), 1);
    // The bell is one's own.
    let bell = c.ok(&c.owner, Method::GET, "/due", None).await;
    let titles: Vec<&str> = bell["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["title"].as_str())
        .collect();
    assert_eq!(titles, ["Old"]);
}

#[tokio::test]
async fn each_person_gets_one_email_of_their_day() {
    let c = Crew::new(false, false).await;
    let lead = |name: &str, day: &str, stage: &str| json!({ "name": name, "nextFollowUp": day, "assignee": "sam@acme.com", "stage": stage, "pipelineStage": stage });
    make(&c, &c.owner, "leads", lead("Late <b>", "2026-03-01", "new")).await;
    make(&c, &c.owner, "leads", lead("Today", "2026-03-03", "new")).await;
    make(
        &c,
        &c.owner,
        "leads",
        lead("Won", "2026-03-03", "converted"),
    )
    .await;
    make(&c, &c.owner, "leads", lead("Tomorrow", "2026-03-04", "new")).await;
    let task = json!({ "title": "Meet", "kind": "meeting", "dueAt": "2026-03-03T10:00:00Z" });
    make(&c, &c.owner, "activities", task).await;
    for i in 0..30 {
        let r = json!({ "title": format!("R{i}"), "dueAt": "2026-03-03T09:00:00Z", "status": "pending", "assignedTo": "sam@acme.com" });
        make(&c, &c.owner, "reminders", r).await;
    }
    for _ in 0..2 {
        due::day_mail(&c.h.records, ORG, "2026-03-03")
            .await
            .unwrap();
    }
    let sent = mails(&c).await;
    assert_eq!(sent.len(), 2, "{sent:?}");
    let sam = &sent.iter().find(|m| m.0 == "sam@acme.com").unwrap();
    assert!(sam.1.starts_with("Your CRM day: 32 due"), "{}", sam.1);
    assert!(sam.2.contains("Late &lt;b&gt;</a> (since "), "{}", sam.2);
    assert!(sam.2.contains("And 2 more") && !sam.2.contains("Won") && !sam.2.contains("Tomorrow"));
    // Whatever the clock says, the check itself runs.
    due::morning(&c.h.records, ORG).await.unwrap();
}
