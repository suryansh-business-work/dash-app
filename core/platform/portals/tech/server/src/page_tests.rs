//! The pages for everybody end to end: asking for a deletion, status emails, and what other portals hold.

use crate::accounts;
use crate::clock::{DAY_MS, format, now_ms, today};
use crate::mails::MAILS;
use crate::status_tests::{DELETE, GET, POST, PUT, REFUSED, online};
use crate::tests::{ORG, World};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Value, json};

impl World {
    /// The letters asked for so far, oldest first.
    pub async fn letters(&self) -> Vec<Value> {
        let outbox = self.h.records.db.collection::<Document>("_outbox");
        let which = doc! { "routingKey": "tech.mails.created" };
        let rows = outbox.find(which).sort(doc! { "createdAt": 1 });
        let rows: Vec<Document> = rows.await.unwrap().try_collect().await.unwrap();
        let body = |d: &Document| serde_json::from_str::<Value>(d.get_str("body").unwrap());
        rows.iter()
            .map(|d| body(d).unwrap()["data"].clone())
            .collect()
    }

    /// The code in the newest letter.
    pub async fn code(&self) -> String {
        let all = self.letters().await;
        let text = all.last().unwrap()["values"]["body"]
            .as_str()
            .unwrap()
            .to_owned();
        let at = text.find("code on the page: ").unwrap() + 18;
        text[at..at + 6].to_owned()
    }

    /// Opens a public page, or sends something to it.
    pub async fn visit(&self, page: &str, body: Option<Value>) -> (StatusCode, Value) {
        let method = if body.is_some() { POST } else { GET };
        self.h.call(method, page, body, None).await
    }

    async fn count(&self, table: &str, which: Document) -> u64 {
        let table = self.h.records.db.collection::<Document>(table);
        table.count_documents(which).await.unwrap()
    }
}

/// The address the server answers for a link such as `https://tech.dashapp.cloud/s/<token>`.
fn page_of(url: &str) -> String {
    format!("/api/t/{}", url.rsplit_once("/s/").unwrap().1)
}

async fn with_page() -> (World, String) {
    let (w, _) = online().await;
    let v = w.ok(&w.owner, POST, "/deletions/page", None).await;
    let page = page_of(v["link"]["url"].as_str().unwrap());
    (w, page)
}

fn asks(email: &str) -> Option<Value> {
    Some(json!({ "step": "ask", "email": email, "name": "Ana", "reason": "Moving on" }))
}

#[tokio::test]
async fn a_customer_asks_for_a_deletion_with_a_code() {
    let (w, page) = with_page().await;
    let words = json!({ "retentionDays": 10, "places": [], "autoComplete": false, "pageTitle": "Leave us", "pageIntro": "Sad to see you go." });
    w.ok(&w.owner, PUT, "/settings/deletions", Some(words))
        .await;
    let (_, v) = w.visit(&page, None).await;
    assert_eq!(v["kind"], "account-deletion");
    let shown = json!({ "title": "Leave us", "intro": "Sad to see you go.", "days": 10 });
    assert_eq!(v["page"], shown);
    for (body, field) in [
        (json!({ "step": "ask", "email": "nobody" }), "email"),
        (
            json!({ "step": "ask", "email": "a@x.test", "name": "x".repeat(201) }),
            "name",
        ),
    ] {
        let (s, v) = w.visit(&page, Some(body)).await;
        assert_eq!(s, REFUSED);
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let (s, _) = w.visit(&page, Some(json!({ "step": "jump" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // A robot hears the same and nothing happens.
    let robot = json!({ "step": "ask", "email": "a@x.test", "website": "http://spam" });
    let (_, v) = w.visit(&page, Some(robot)).await;
    assert_eq!(v["sent"], true);
    assert_eq!(w.letters().await.len(), 0);
    // A code goes to the address; neither it nor its question is in the database.
    let (_, v) = w.visit(&page, asks(" Ana@Example.com ")).await;
    let ask = v["ask"].as_str().unwrap().to_owned();
    let letter = &w.letters().await[0]["values"];
    assert_eq!(letter["email"], "ana@example.com");
    assert_eq!(
        (&letter["secret"], &letter["category"]),
        (&json!(true), &json!("authentication"))
    );
    let code = w.code().await;
    for table in ["tech_codes", MAILS] {
        let kept = w.h.records.db.collection::<Document>(table);
        let kept = kept.find_one(doc! {}).await.unwrap().unwrap().to_string();
        assert!(!kept.contains(&code) && !kept.contains(&ask), "{kept}");
    }
    assert_eq!(w.rows("deletion-requests").await.len(), 0);
    let says = |ask: &str, code: &str| Some(json!({ "step": "confirm", "ask": ask, "code": code }));
    let (s, v) = w.visit(&page, says(&ask, "12345")).await;
    assert_eq!(s, REFUSED);
    assert!(v["fields"]["code"].is_string());
    let spaced = format!("{} {}", &code[..3], &code[3..]);
    let (s, v) = w.visit(&page, says(&ask, &spaced)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let day = add_days(&today(), 10);
    assert_eq!(v, json!({ "state": "asked", "day": day }));
    let made = &w.rows("deletion-requests").await[0].values;
    assert_eq!(
        (&made["channel"], &made["name"], &made["reason"]),
        (&json!("website"), &json!("Ana"), &json!("Moving on"))
    );
    // The code worked once.
    assert_eq!(w.visit(&page, says(&ask, &code)).await.0, REFUSED);
    // Asked again: the same request waits. Taken back: it is cancelled, and once more there is nothing.
    let (_, v) = w.visit(&page, asks("ana@example.com")).await;
    let (_, v) = w
        .visit(&page, says(v["ask"].as_str().unwrap(), &w.code().await))
        .await;
    assert_eq!(v, json!({ "state": "waiting", "day": day }));
    let keep = json!({ "step": "ask", "email": "ana@example.com", "keep": true });
    let (_, v) = w.visit(&page, Some(keep.clone())).await;
    let (_, v) = w
        .visit(&page, says(v["ask"].as_str().unwrap(), &w.code().await))
        .await;
    assert_eq!(v["state"], "kept");
    assert_eq!(
        w.rows("deletion-requests").await[0].values["status"],
        "cancelled"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn codes_stop_after_five_tries_and_three_letters_an_hour() {
    let (w, page) = with_page().await;
    let (_, first) = w.visit(&page, asks("bo@example.com")).await;
    let code = w.code().await;
    let wrong = if code == "000000" { "111111" } else { "000000" };
    for _ in 0..5 {
        let guess = json!({ "step": "confirm", "ask": first["ask"], "code": wrong });
        assert_eq!(w.visit(&page, Some(guess)).await.0, REFUSED);
    }
    let right = json!({ "step": "confirm", "ask": first["ask"], "code": code });
    assert_eq!(w.visit(&page, Some(right)).await.0, REFUSED);
    // The fourth question in an hour reads the same, but writes nothing.
    let mut last = Value::Null;
    for _ in 0..3 {
        last = w.visit(&page, asks("bo@example.com")).await.1;
    }
    assert_eq!(last["sent"], true);
    assert_eq!(
        last["ask"].as_str().unwrap().len(),
        first["ask"].as_str().unwrap().len()
    );
    assert_eq!(w.letters().await.len(), 3);
    w.h.drop().await;
}

#[tokio::test]
async fn the_deletion_page_belongs_to_its_organization() {
    let (w, page) = with_page().await;
    let link = "/deletions/page";
    assert_eq!(
        w.status(&w.dev, POST, link, None).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.status(&w.dev, DELETE, link, None).await,
        StatusCode::FORBIDDEN
    );
    assert!(w.ok(&w.dev, GET, link, None).await["link"]["url"].is_string());
    // A code of one organization opens nothing in another one, which sees nothing of it.
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "olga@acme.com",
        "owner",
        &["tech"],
        1,
    ))
    .await;
    let there = |path: &str| format!("/api/o/other/tech{path}");
    let (_, v) = w.h.call(POST, &there(link), None, Some(&w.owner)).await;
    let other = page_of(v["link"]["url"].as_str().unwrap());
    let (_, v) = w.visit(&page, asks("ana@example.com")).await;
    let says = Some(json!({ "step": "confirm", "ask": v["ask"], "code": w.code().await }));
    assert_eq!(w.visit(&other, says.clone()).await.0, REFUSED);
    assert_eq!(w.visit(&page, says).await.0, StatusCode::OK);
    let (_, v) =
        w.h.call(GET, &there("/deletions"), None, Some(&w.owner))
            .await;
    assert_eq!(v["items"], json!([]));
    // Offline: the link is gone, and taking it offline twice is fine.
    for _ in 0..2 {
        w.ok(&w.owner, DELETE, link, None).await;
    }
    assert_eq!(w.visit(&page, None).await.0, StatusCode::GONE);
    let mut mcp = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    let why = json!({ "org": ORG, "reason": "the user asked", "confirm": true });
    let v = mcp.call("publish_deletion_page", why).await.unwrap();
    assert!(v["link"]["url"].is_string(), "{v}");
    let v = mcp
        .call("deletion_page", json!({ "org": ORG }))
        .await
        .unwrap();
    assert!(v["link"]["url"].is_string(), "{v}");
    w.h.drop().await;
}

/// What the CRM would tell of a contact.
fn contact(org: &str, verb: &str, id: &str, email: &str, at: i64) -> Envelope {
    let data = json!({ "id": id, "title": "Ana", "values": { "email": email, "notes": "knows bob@x.test" }, "changed": [] });
    let kind = format!("crm.contacts.{verb}");
    let mut ev = Envelope::new(&kind, "crm", org, "someone@acme.com", 0, data);
    ev.occurred_at = format(at);
    ev
}

#[tokio::test]
async fn a_request_says_what_other_portals_still_hold() {
    let (w, _) = online().await;
    w.h.hear_definitions().await;
    let now = now_ms();
    let ana = "Ana@Example.com";
    for ev in [
        contact(ORG, "created", "c1", ana, now - 5000),
        contact(ORG, "created", "c2", ana, now - 5000),
        contact(ORG, "deleted", "c2", ana, now - 4000),
        contact(ORG, "created", "c3", ana, now - 5000),
        contact(ORG, "updated", "c3", "new@example.com", now - 3000),
        // Late: an older word about c3 changes nothing.
        contact(ORG, "updated", "c3", ana, now - 4000),
        contact("other", "created", "c9", ana, now - 5000),
        contact(ORG, "moved", "c4", ana, now),
    ] {
        w.h.send(ev).await;
    }
    let asked = Some(json!({ "email": "ana@example.com" }));
    let v = w.ok(&w.dev, POST, "/deletions", asked).await;
    let path = format!("/deletions/{}", v["request"]["id"].as_str().unwrap());
    let v = w.ok(&w.dev, GET, &path, None).await;
    assert!(v["elsewhere"]["since"].is_string());
    let items = &v["elsewhere"]["items"];
    assert_eq!(items.as_array().unwrap().len(), 1, "{items}");
    let (count, deleted) = (&items[0]["count"], &items[0]["deleted"]);
    assert_eq!((count, deleted), (&json!(1), &json!(1)));
    assert_eq!(
        (&items[0]["portal"], &items[0]["list"]),
        (&json!("CRM"), &json!("Contacts"))
    );
    assert!(
        items[0]["url"]
            .as_str()
            .unwrap()
            .ends_with("/o/acme/contacts")
    );
    assert!(v["stays"].as_array().unwrap().len() > 2);
    // Only a hash of the address is kept.
    let plain = doc! { "$or": [{ "who": "ana@example.com" }, { "_id": { "$regex": "ana@" } }] };
    assert_eq!(w.count("tech_holdings", plain).await, 0);
    // It does not close by itself while something is known to be left, and says so when somebody closes it.
    let wishes = json!({ "retentionDays": 30, "places": ["Shop"], "autoComplete": true });
    w.ok(&w.owner, PUT, "/settings/deletions", Some(wishes))
        .await;
    let tick = Some(json!({ "place": "Shop", "done": true }));
    w.ok(&w.owner, POST, &format!("{path}/places"), tick).await;
    let day = Some(json!({ "date": today(), "reason": "Now" }));
    w.ok(&w.owner, PUT, &format!("{path}/schedule"), day).await;
    accounts::sweep(&w.h.records).await.unwrap();
    let v = w.ok(&w.dev, GET, &path, None).await;
    assert_eq!(v["request"]["values"]["status"], "pending");
    let v = w
        .ok(&w.owner, POST, &format!("{path}/complete"), Some(json!({})))
        .await;
    let log = v["request"]["values"]["purgeLog"].as_str().unwrap();
    assert!(
        log.contains("Records still there: CRM, Contacts: 1"),
        "{log}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn visitors_hear_of_incidents_by_email() {
    let (w, _) = online().await;
    let page = w.published().await;
    let asks = |email: &str| Some(json!({ "step": "subscribe", "email": email }));
    assert_eq!(w.visit(&page, asks("no")).await.0, REFUSED);
    let robot = json!({ "step": "subscribe", "email": "a@x.test", "website": "x" });
    let same = json!({ "sent": true });
    assert_eq!(w.visit(&page, Some(robot)).await.1, same);
    for email in ["Ana@Example.com", "bo@example.com", "ana@example.com"] {
        assert_eq!(w.visit(&page, asks(email)).await.1, same);
    }
    let letters = w.letters().await;
    assert_eq!(
        letters.len(),
        2,
        "an address is not written to twice in a row"
    );
    let body = letters[0]["values"]["body"].as_str().unwrap();
    let at = body.find("/s/").unwrap() + 3;
    let end = body[at..].find('"').unwrap();
    let mine = format!("/api/t/{}", &body[at..at + end]);
    let (_, v) = w.visit(&mine, None).await;
    assert_eq!(
        v["page"],
        json!({ "state": "waiting", "email": "ana@example.com" })
    );
    let incident = json!({ "title": "Shop is slow", "severity": "sev2", "status": "investigating", "impact": "Pages load slowly.", "public": true, "startedAt": format(now_ms()) });
    let id = w.seed("incidents", incident).await;
    let hidden = json!({ "title": "Inside", "severity": "sev2", "status": "investigating", "public": false });
    w.seed("incidents", hidden).await;
    // Nobody confirmed yet.
    w.runs("tech.status-emails").await;
    assert_eq!(w.letters().await.len(), 2);
    let (_, v) = w.visit(&mine, Some(json!({ "get": true }))).await;
    assert_eq!(v["state"], "confirmed");
    // A confirmed address asks again: the same answer, no letter.
    assert_eq!(w.visit(&page, asks("ana@example.com")).await.1, same);
    for _ in 0..2 {
        w.runs("tech.status-emails").await;
    }
    let letters = w.letters().await;
    assert_eq!(letters.len(), 3, "once, and only to who confirmed");
    let new = &letters[2]["values"];
    assert_eq!(
        (&new["email"], &new["subject"]),
        (&json!("ana@example.com"), &json!("Shop is slow"))
    );
    let text = new["body"].as_str().unwrap();
    assert!(text.contains("Pages load slowly.") && text.contains("Stop these emails"));
    let path = format!("/incidents/{id}/updates");
    for (status, said, subject) in [
        ("identified", "We found it.", "Shop is slow"),
        ("resolved", "All is well.", "Solved: Shop is slow"),
    ] {
        let step = Some(json!({ "status": status, "message": said }));
        w.ok(&w.dev, POST, &path, step).await;
        w.runs("tech.status-emails").await;
        let last = w.letters().await.pop().unwrap();
        assert_eq!(last["values"]["subject"], subject);
        assert!(last["values"]["body"].as_str().unwrap().contains(said));
    }
    assert_eq!(w.letters().await.len(), 5);
    // How a letter went comes back from Communications.
    let sent = format!("/status/mails/{id}");
    let v = w.ok(&w.owner, GET, &sent, None).await;
    let first = v["items"][0]["id"].as_str().unwrap();
    assert_eq!(v["items"][0]["status"], "queued");
    for (status, error) in [("queued", None), ("failed", Some("No such mailbox"))] {
        let data = json!({ "id": "m1", "source": format!("tech.mails:{first}"), "values": { "status": status, "error": error } });
        let ev = Envelope::new(
            "communications.messages.updated",
            "communications",
            ORG,
            "",
            0,
            data,
        );
        w.h.send(ev).await;
    }
    let v = w.ok(&w.owner, GET, &sent, None).await;
    let item = &v["items"][0];
    assert_eq!(
        (&item["status"], &item["error"]),
        (&json!("failed"), &json!("No such mailbox"))
    );
    // The team's list; members do not see addresses.
    assert_eq!(
        w.status(&w.dev, GET, "/status/subscribers", None).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.status(&w.dev, GET, &sent, None).await,
        StatusCode::FORBIDDEN
    );
    let v = w.ok(&w.owner, GET, "/status/subscribers", None).await;
    assert_eq!(
        (
            v["confirmed"].as_u64(),
            v["items"].as_array().unwrap().len()
        ),
        (Some(1), 2)
    );
    assert_eq!(w.ok(&w.dev, GET, "/status", None).await["subscribers"], 1);
    w.h.send(org_event("other", 1, "Other")).await;
    let root = sso("root@dashapp.cloud", true);
    let elsewhere = "/api/o/other/tech/status/subscribers";
    let (_, none) = w.h.call(GET, elsewhere, None, Some(&root)).await;
    assert_eq!(none["items"], json!([]));
    let bo = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["confirmed"] == false)
        .unwrap();
    let one = format!("/status/subscribers/{}", bo["id"].as_str().unwrap());
    assert_eq!(
        w.status(&w.dev, DELETE, &one, None).await,
        StatusCode::FORBIDDEN
    );
    w.ok(&w.owner, DELETE, &one, None).await;
    assert_eq!(
        w.status(&w.owner, DELETE, &one, None).await,
        StatusCode::NOT_FOUND
    );
    // The link in the email stops it.
    let (_, v) = w.visit(&mine, Some(json!({ "get": false }))).await;
    assert_eq!(v["state"], "gone");
    let off = json!({ "title": "Status", "intro": "", "acceptReports": true, "acceptSubscribers": false });
    w.ok(&w.owner, PUT, "/settings/status-page", Some(off))
        .await;
    assert_eq!(
        w.visit(&page, asks("c@example.com")).await.0,
        StatusCode::FORBIDDEN
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_old_incident_is_no_news_and_erasing_takes_the_address_out() {
    let (w, _) = online().await;
    let page = w.published().await;
    let email = "ana@example.com";
    w.visit(&page, Some(json!({ "step": "subscribe", "email": email })))
        .await;
    let people = w.h.records.db.collection::<Document>("tech_subscribers");
    // Ten minutes later the same address may be written to again, at the same link.
    let before = doc! { "$set": { "askedAt": mongodb::bson::DateTime::from_millis(now_ms() - DAY_MS / 24) } };
    people.update_one(doc! {}, before).await.unwrap();
    w.visit(&page, Some(json!({ "step": "subscribe", "email": email })))
        .await;
    let (a, b) = (w.letters().await[0].clone(), w.letters().await[1].clone());
    assert_eq!(a["values"]["body"], b["values"]["body"]);
    let yes = doc! { "$set": { "confirmedAt": mongodb::bson::DateTime::now() } };
    people.update_one(doc! {}, yes).await.unwrap();
    for (title, ago) in [("Just over", DAY_MS / 2), ("Long over", 3 * DAY_MS)] {
        let over = json!({ "title": title, "severity": "sev3", "status": "resolved", "public": true, "resolvedAt": format(now_ms() - ago) });
        w.seed("incidents", over).await;
    }
    w.runs("tech.status-emails").await;
    assert_eq!(w.letters().await.len(), 2);
    let asked = Some(json!({ "email": email }));
    let v = w.ok(&w.dev, POST, "/deletions", asked).await;
    let path = format!("/deletions/{}", v["request"]["id"].as_str().unwrap());
    let v = w.ok(&w.dev, GET, &path, None).await;
    let found = |what: &str| {
        v["traces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["what"] == what)
            .unwrap()["count"]
            .clone()
    };
    assert_eq!(found("status emails asked for"), 1);
    assert_eq!(found("notes of emails sent"), 2);
    w.ok(&w.owner, POST, &format!("{path}/complete"), Some(json!({})))
        .await;
    assert_eq!(w.count("tech_subscribers", doc! {}).await, 0);
    assert_eq!(w.count(MAILS, doc! {}).await, 0);
    let mut mcp = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    let v = mcp
        .call("status_subscribers", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(v["confirmed"], 0);
    let gone = json!({ "org": ORG, "reason": "the user asked", "confirm": true, "id": "x" });
    assert!(mcp.call("remove_status_subscriber", gone).await.is_err());
    w.h.drop().await;
}

#[tokio::test]
async fn followers_hear_of_planned_work_too() {
    let (w, _) = online().await;
    let page = w.published().await;
    let ask = json!({ "step": "subscribe", "email": "ana@example.com" });
    w.visit(&page, Some(ask)).await;
    let people = w.h.records.db.collection::<Document>("tech_subscribers");
    let yes = doc! { "$set": { "confirmedAt": mongodb::bson::DateTime::now() } };
    people.update_one(doc! {}, yes).await.unwrap();
    let hour = DAY_MS / 24;
    let work = |title: &str, status: &str, from: i64, public: bool| {
        json!({ "title": title, "status": status, "startsAt": format(now_ms() + from),
        "endsAt": format(now_ms() + from + hour), "public": public, "services": [], "details": "Sign-in is closed." })
    };
    let id = w
        .seed(
            "maintenance",
            work("New disks", "scheduled", 5 * hour, true),
        )
        .await;
    for quiet in [
        work("Inside", "scheduled", hour, false),
        work("Over", "completed", -2 * hour, true),
        work("Long over", "completed", -40 * hour, true),
    ] {
        w.seed("maintenance", quiet).await;
    }
    let mut seen = 1;
    let mut next = async |subject: &str, says: &str| {
        for _ in 0..2 {
            w.runs("tech.status-emails").await;
        }
        seen += 1;
        let all = w.letters().await;
        assert_eq!(all.len(), seen, "{subject}");
        let last = &all[seen - 1]["values"];
        assert_eq!(last["subject"], subject);
        assert!(last["body"].as_str().unwrap().contains(says), "{last}");
    };
    next("Planned work: New disks", "Sign-in is closed.").await;
    let change = async |more: Value| {
        let r = w.h.records.get(ORG, "maintenance", &id).await.unwrap();
        let more = more.as_object().cloned().unwrap();
        let r = r.unwrap();
        portal_engine::writes::save(&w.h.records, ORG, "maintenance", &r, more, "dev@acme.com")
            .await
            .unwrap();
    };
    // Moved, begun, done.
    change(json!({ "startsAt": format(now_ms() + hour / 2) })).await;
    next("Planned work: New disks", "From ").await;
    change(json!({ "startsAt": format(now_ms() - hour) })).await;
    next("Planned work has begun: New disks", "From ").await;
    change(json!({ "status": "completed" })).await;
    next(
        "Planned work is done: New disks",
        "Everything is open again.",
    )
    .await;
    change(json!({ "status": "cancelled" })).await;
    next(
        "Planned work is called off: New disks",
        "It does not take place.",
    )
    .await;
    let mails = format!("/status/mails/maintenance:{id}");
    let v = w.ok(&w.owner, GET, &mails, None).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 5);
    w.h.drop().await;
}

#[tokio::test]
async fn a_visitor_follows_the_report_by_its_number() {
    let (w, _) = online().await;
    let page = w.published().await;
    let report = json!({ "summary": "Cart is empty", "email": "a@b.com" });
    let (_, v) = w.visit(&page, Some(report)).await;
    let number = v["number"].as_str().unwrap().to_owned();
    let ask = |number: &str| Some(json!({ "step": "look-up", "number": number }));
    for wrong in ["", "PR-AAAA-AAAA-AAAA"] {
        assert_eq!(w.visit(&page, ask(wrong)).await.0, REFUSED);
    }
    let (_, v) = w
        .visit(&page, ask(&format!(" {} ", number.to_lowercase())))
        .await;
    assert_eq!(
        (&v["status"], &v["summary"], &v["said"]),
        (&json!("open"), &json!("Cart is empty"), &Value::Null)
    );
    let r =
        w.h.records
            .all(ORG, "status-reports", &serde_json::Map::new())
            .await
            .unwrap()
            .remove(0);
    let path = format!("/reports/{}", r.id);
    let done = json!({ "status": "resolved", "resolution": "Fixed it" });
    w.ok(&w.dev, PUT, &path, Some(done)).await;
    let (_, v) = w.visit(&page, ask(&number)).await;
    assert_eq!(
        (&v["status"], &v["said"]),
        (&json!("resolved"), &json!("Fixed it"))
    );
    // The email about it: once, and not to who moved it or without a new state.
    let mut values = json!(r.values);
    values["status"] = json!("resolved");
    values["resolution"] = json!("Fixed it");
    let moved = |changed: &str, by: &str, values: &Value| {
        let data = json!({ "id": r.id, "title": "", "values": values, "changed": [changed], "source": null });
        Envelope::new(crate::reports::HEARD, "tech", ORG, by, 0, data)
    };
    let ev = moved("status", "dev@acme.com", &values);
    for one in [
        ev.clone(),
        ev,
        moved("severity", "dev@acme.com", &values),
        moved("status", "A@b.com", &values),
    ] {
        crate::reports::heard(&w.h.records, &one).await.unwrap();
    }
    let letters = w.letters().await;
    assert_eq!(letters.len(), 1);
    let v = &letters[0]["values"];
    assert_eq!(v["email"], "a@b.com");
    let body = v["body"].as_str().unwrap();
    assert!(
        body.contains("Fixed it") && body.contains(&format!("report={number}")),
        "{body}"
    );
    for (status, says) in [
        ("open", "open again"),
        ("investigating", "looking into it"),
        ("dismissed", "closed it"),
    ] {
        values["status"] = json!(status);
        let ev = moved("status", "dev@acme.com", &values);
        crate::reports::heard(&w.h.records, &ev).await.unwrap();
        let last = w.letters().await.pop().unwrap();
        assert!(last["values"]["subject"].as_str().unwrap().contains(says));
    }
    w.h.drop().await;
}
