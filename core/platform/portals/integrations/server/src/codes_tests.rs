//! One-time codes from the request to the page: sent, typed, sent again, refused, forgotten. Providers are stand-ins.

use crate::codes;
use crate::inbound_tests::{harness_with, sent};
use crate::mock_tests::{Reply, Seen, answer, mock_live, ok};
use crate::routes_tests::add;
use crate::{Integrations, store};
use axum::http::StatusCode;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::{Harness, said};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const SMS: &str = "/2010-04-01/Accounts/AC1/Messages.json";
const PHONE: &str = "+919876543210";

struct World {
    h: Harness,
    ext: Arc<Integrations>,
    seen: Arc<Mutex<Vec<Seen>>>,
    live: crate::mock_tests::Replies,
}

async fn world(replies: Vec<(&'static str, Reply)>) -> World {
    let (ctx, seen, live) = mock_live(replies).await;
    let (h, ext) = harness_with(ctx).await;
    World { h, ext, seen, live }
}

/// A connection that passed its test.
async fn works(h: &Harness, provider: &str, values: Value) -> String {
    let id = add(h, provider, provider, values).await;
    store::coll(&h.records.db)
        .update_one(
            doc! { "_id": &id },
            doc! { "$set": { "status": "connected" } },
        )
        .await
        .unwrap();
    id
}

async fn sms(replies: Vec<(&'static str, Reply)>) -> World {
    let w = world(replies).await;
    let keys = json!({ "account_sid": "AC1", "auth_token": "tok", "from": "+15550001111" });
    works(&w.h, "twilio-sms", keys).await;
    w
}

fn text_sent() -> (&'static str, Reply) {
    (SMS, ok(json!({ "sid": "SM1" })))
}

fn ask(id: &str, more: Value) -> Envelope {
    let mut values =
        json!({ "status": "queued", "identifier": PHONE, "channel": "sms", "purpose": "Sign-in" });
    values
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    Envelope::new(
        "communications.otp-logs.created",
        "communications",
        "demo",
        "asha@example.com",
        0,
        json!({ "id": id, "title": "Code", "changed": ["status"], "source": null, "values": values }),
    )
}

impl World {
    async fn delivery(&self, id: &str) -> Value {
        let source = format!("communications.otp-logs:{id}");
        let d = self.h.records.find_by_source("demo", "deliveries", &source);
        json!(d.await.unwrap().unwrap().values)
    }

    /// Asks for a code: the path of its page.
    async fn start(&self, id: &str, more: Value) -> String {
        self.h.send(ask(id, more)).await;
        let d = self.delivery(id).await;
        assert_eq!(d["status"], "sent", "{d}");
        let link = d["link"].as_str().unwrap().to_owned();
        format!("/api/t/{}", link.rsplit('/').next().unwrap())
    }

    /// The code as the person's phone shows it.
    fn code(&self) -> String {
        let seen = self.seen.lock().unwrap();
        let body = &seen.iter().rev().find(|s| s.path == SMS).unwrap().body;
        let words: std::collections::HashMap<String, String> =
            url::form_urlencoded::parse(body.as_bytes())
                .into_owned()
                .collect();
        words["Body"].split(' ').next().unwrap().to_owned()
    }

    fn texts(&self) -> usize {
        let seen = self.seen.lock().unwrap();
        seen.iter().filter(|s| s.path == SMS).count()
    }

    async fn type_in(&self, page: &str, code: &str) -> (StatusCode, Value) {
        self.h.post(page, json!({ "code": code })).await
    }

    /// Moves the clock of every request: what is due then is due now.
    async fn after(&self, key: &str) {
        let past = DateTime::from_millis(DateTime::now().timestamp_millis() - 1000);
        self.codes()
            .update_many(doc! {}, doc! { "$set": { key: past } })
            .await
            .unwrap();
    }

    fn codes(&self) -> mongodb::Collection<Document> {
        self.h.records.db.collection("_codes")
    }

    async fn told(&self) -> Vec<Value> {
        let all = sent(&self.h, codes::RESULT).await;
        all.iter().map(|e| e["data"]["values"].clone()).collect()
    }
}

fn other(code: &str) -> &'static str {
    if code == "000000" { "111111" } else { "000000" }
}

#[tokio::test]
async fn a_code_is_sent_typed_and_then_forgotten() {
    let w = sms(vec![text_sent()]).await;
    let back = format!("{}/me", portal_engine::config::portal_url("bookings"));
    let page = w.start("o1", json!({ "returnUrl": back })).await;
    let code = w.code();
    assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
    let (s, v) = w.h.get(&page).await;
    assert_eq!(s, StatusCode::OK);
    let p = &v["page"];
    assert_eq!(
        json!([
            p["state"],
            p["to"],
            p["length"],
            p["triesLeft"],
            p["sendsLeft"],
            p["back"],
            p["ways"]
        ]),
        json!(["open", "•••• 3210", 6, 5, 3, back, []])
    );

    // A slip is not a try; a wrong code is.
    let (s, v) = w.type_in(&page, "12").await;
    assert_eq!(
        (s, &v["fields"]["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("The code has 6 digits.")
        )
    );
    let (s, v) = w.type_in(&page, other(&code)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["fields"]["code"], "That is not the code. 4 tries left.");

    // Typed with a space, as many write it.
    let spaced = format!("{} {}", &code[..3], &code[3..]);
    let (s, v) = w.type_in(&page, &spaced).await;
    assert_eq!(
        (s, &v["state"]),
        (StatusCode::OK, &json!("verified")),
        "{v}"
    );
    let told = w.told().await;
    assert_eq!(told.len(), 2);
    assert_eq!(
        json!([
            told[0]["status"],
            told[0]["tries"],
            told[1]["status"],
            told[1]["tries"]
        ]),
        json!(["sent", 1, "verified", 2])
    );
    // It is told once, and the code works no second time.
    let (_, v) = w.type_in(&page, &code).await;
    assert_eq!(v["state"], "verified");
    assert_eq!(w.told().await.len(), 2);
    assert!(
        w.codes()
            .find_one(doc! { "hash": { "$exists": true } })
            .await
            .unwrap()
            .is_none()
    );

    // The same request again is the same send.
    w.h.send(ask("o1", json!({}))).await;
    assert_eq!(w.texts(), 1);
    w.h.drop().await;
}

/// The whole database, as whoever reads a backup sees it.
async fn everything(h: &Harness) -> String {
    use futures::TryStreamExt;
    let mut all = String::new();
    for name in h.records.db.list_collection_names().await.unwrap() {
        let rows: Vec<Document> = h
            .records
            .db
            .collection::<Document>(&name)
            .find(doc! {})
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        for r in rows {
            all += &said(&json!(r));
        }
    }
    all
}

#[tokio::test]
async fn the_code_is_nowhere_but_with_the_person() {
    let w = sms(vec![text_sent()]).await;
    // Eight digits: no number in the database looks like it by chance.
    let page = w.start("o1", json!({ "rules": "{\"length\":8}" })).await;
    let code = w.code();
    assert_eq!(code.len(), 8);
    let wrong = if code == "00000000" {
        "11111111"
    } else {
        "00000000"
    };
    w.type_in(&page, wrong).await;
    for path in ["/api/o/demo/m/deliveries", "/api/o/demo/calls", &page] {
        let (_, v) = w.h.get(path).await;
        assert!(!said(&v).contains(&code), "{path}");
    }
    assert!(!everything(&w.h).await.contains(&code));
    let (s, v) = w.type_in(&page, &code).await;
    assert_eq!((s, &v["state"]), (StatusCode::OK, &json!("verified")));
    assert!(!said(&v).contains(&code) && !everything(&w.h).await.contains(&code));
    w.h.drop().await;
}

#[tokio::test]
async fn a_fixed_number_of_tries_ends_it() {
    let w = sms(vec![text_sent()]).await;
    let page = w.start("o1", json!({ "rules": "{\"tries\":3}" })).await;
    let code = w.code();
    let no = other(&code);
    for left in ["2 tries", "1 try"] {
        let (_, v) = w.type_in(&page, no).await;
        assert!(v["fields"]["code"].as_str().unwrap().contains(left), "{v}");
    }
    let (s, v) = w.type_in(&page, no).await;
    assert_eq!((s, &v["state"]), (StatusCode::OK, &json!("failed")));
    // The right one comes too late, and no new one is sent.
    w.after("nextSendAt").await;
    let (_, v) = w.type_in(&page, &code).await;
    assert_eq!(v["state"], "failed");
    let (_, v) = w.h.post(&page, json!({ "again": true })).await;
    assert_eq!((v["state"].as_str(), w.texts()), (Some("failed"), 1));
    let told = w.told().await;
    assert_eq!(told.last().unwrap()["why"], "Too many wrong codes.");
    w.h.drop().await;
}

/// Many guesses at the same moment count as many.
#[tokio::test]
async fn guesses_at_once_are_counted_one_by_one() {
    let w = sms(vec![text_sent()]).await;
    let page = w.start("o1", json!({ "rules": "{\"tries\":3}" })).await;
    let no = other(&w.code());
    let all = (0..10).map(|_| w.type_in(&page, no));
    futures::future::join_all(all).await;
    let row = w.codes().find_one(doc! {}).await.unwrap().unwrap();
    assert_eq!(
        (row.get_i64("tries"), row.get_str("state")),
        (Ok(3), Ok("failed"))
    );
    let failed = w.told().await;
    assert_eq!(failed.iter().filter(|t| t["status"] == "failed").count(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn another_code_comes_after_the_wait_and_only_so_often() {
    let w = sms(vec![text_sent()]).await;
    let page = w.start("o1", json!({ "rules": "{\"resends\":1}" })).await;
    let first = w.code();
    let again = || w.h.post(&page, json!({ "again": true }));
    let (s, v) = again().await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert!(v["error"].as_str().unwrap().contains("Wait a little"));
    let (s, _) =
        w.h.post(&page, json!({ "again": true, "by": "voice" }))
            .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.after("nextSendAt").await;
    let (s, v) = again().await;
    assert_eq!((s, &v["sendsLeft"]), (StatusCode::OK, &json!(0)), "{v}");
    let second = w.code();
    assert_eq!(w.texts(), 2);
    // The first one no longer works. (One time in a million both are the same.)
    if first != second {
        assert_eq!(
            w.type_in(&page, &first).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    w.after("nextSendAt").await;
    let (s, v) = again().await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("as often as it can be")
    );
    let (_, v) = w.type_in(&page, &second).await;
    assert_eq!(v["state"], "verified");
    assert_eq!(w.told().await[0]["resends"], 1);

    // A provider that says no: the person hears that nothing came.
    let page = w.start("o2", json!({ "purpose": "Pickup" })).await;
    w.after("nextSendAt").await;
    answer(
        &w.live,
        SMS,
        (400, json!({ "message": "No credit" }), vec![]),
    );
    let (s, v) = w.h.post(&page, json!({ "again": true })).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert!(!v.to_string().contains("credit"));
    w.h.drop().await;
}

#[tokio::test]
async fn codes_run_out_and_a_newer_one_replaces_an_older() {
    let w = sms(vec![text_sent()]).await;
    let old = w.start("o1", json!({})).await;
    let code = w.code();
    let new = w.start("o2", json!({})).await;
    // Another purpose is another matter.
    let else_ = w.start("o3", json!({ "purpose": "Pickup" })).await;
    assert_eq!(w.type_in(&old, &code).await.1["state"], "expired");
    assert_eq!(w.told().await[0]["why"], "A newer code was asked for.");
    w.after("expiresAt").await;
    // One ends as its page is opened, the other by the schedule.
    let (_, v) = w.h.get(&new).await;
    assert_eq!(v["page"]["state"], "expired");
    codes::sweep(&w.h.records).await.unwrap();
    codes::sweep(&w.h.records).await.unwrap();
    assert_eq!(w.h.get(&else_).await.1["page"]["state"], "expired");
    assert_eq!(w.told().await.len(), 3, "each is told once");
    w.h.drop().await;
}

#[tokio::test]
async fn a_code_goes_by_email_and_by_an_approved_whatsapp_template() {
    let w = world(vec![
        ("/emails", ok(json!({ "id": "re-1" }))),
        (
            "/v27.0/77/messages",
            ok(json!({ "messages": [{ "id": "wamid.1" }] })),
        ),
    ])
    .await;
    works(
        &w.h,
        "resend",
        json!({ "api_key": "re_x", "from_email": "hi@example.com" }),
    )
    .await;
    let meta = json!({ "access_token": "tok", "phone_number_id": "77", "app_secret": "shh" });
    works(&w.h, "meta-whatsapp", meta).await;
    let email = json!({ "channel": "email", "identifier": "asha@example.com" });
    let page = w.start("e1", email).await;
    let mail = w.seen.lock().unwrap().last().unwrap().json();
    let html = mail["html"].as_str().unwrap();
    let code: String = html
        .split("6px\">")
        .nth(1)
        .unwrap()
        .chars()
        .take(6)
        .collect();
    assert!(!mail["subject"].to_string().contains(&code));
    assert_eq!(w.type_in(&page, &code).await.1["state"], "verified");

    w.h.send(ask("w0", json!({ "channel": "whatsapp" }))).await;
    let d = w.delivery("w0").await;
    assert!(
        d["error"]
            .as_str()
            .unwrap()
            .contains("approved sign-in template"),
        "{d}"
    );
    let named = json!({ "channel": "whatsapp", "template": "sign_in", "templateLanguage": "en" });
    let page = w.start("w1", named).await;
    let sent = w.seen.lock().unwrap().last().unwrap().json();
    let t = &sent["template"];
    assert_eq!(
        (&t["name"], &t["language"]["code"]),
        (&json!("sign_in"), &json!("en"))
    );
    let code = t["components"][0]["parameters"][0]["text"]
        .as_str()
        .unwrap();
    assert_eq!(w.type_in(&page, code).await.1["state"], "verified");

    for (id, more, says) in [
        ("x1", json!({ "channel": "voice" }), "reads a code out"),
        (
            "x2",
            json!({ "returnUrl": "https://evil.example/" }),
            "not a page of this platform",
        ),
        ("x3", json!({}), "No default"),
    ] {
        w.h.send(ask(id, more)).await;
        let d = w.delivery(id).await;
        assert!(d["error"].as_str().unwrap().contains(says), "{d}");
        assert_eq!((&d["status"], &d["link"]), (&json!("failed"), &Value::Null));
    }
    w.h.drop().await;
}

#[tokio::test]
async fn msg91_makes_and_checks_its_own_code() {
    const CHECK: &str = "/api/v5/widget/verifyOtp";
    let yes = || ok(json!({ "type": "success", "message": "a-token" }));
    let w = world(vec![
        (
            "/api/v5/widget/sendOtp",
            ok(json!({ "type": "success", "message": "req-77" })),
        ),
        ("/api/v5/widget/retryOtp", yes()),
        (
            CHECK,
            ok(json!({ "type": "error", "message": "OTP not match" })),
        ),
    ])
    .await;
    works(
        &w.h,
        "msg91-otp",
        json!({ "authkey": "k", "widget_id": "w1" }),
    )
    .await;
    let page = w.start("o1", json!({})).await;
    let (_, v) = w.h.get(&page).await;
    assert_eq!(
        (&v["page"]["length"], &v["page"]["ways"]),
        (&Value::Null, &json!(["sms", "whatsapp", "voice"]))
    );
    let (s, v) = w.type_in(&page, "1234").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["fields"]["code"], "That is not the code. 4 tries left.");
    assert!(w.type_in(&page, "12a4").await.1["fields"]["code"].is_string());
    // MSG91 is away: nobody loses a try for it.
    answer(&w.live, CHECK, (503, json!({}), vec![]));
    assert_eq!(w.type_in(&page, "4821").await.0, StatusCode::BAD_GATEWAY);
    assert_eq!(w.h.get(&page).await.1["page"]["triesLeft"], 4);
    w.after("nextSendAt").await;
    let (s, _) =
        w.h.post(&page, json!({ "again": true, "by": "voice" }))
            .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.told().await.last().unwrap()["by"], "voice");
    answer(&w.live, CHECK, yes());
    let (_, v) = w.type_in(&page, "4821").await;
    assert_eq!(v["state"], "verified");
    let asked = w.seen.lock().unwrap().last().unwrap().json();
    assert_eq!(
        (&asked["reqId"], &asked["otp"]),
        (&json!("req-77"), &json!("4821"))
    );
    let events = everything(&w.h).await;
    assert!(
        !events.contains("a-token") && !w.told().await.iter().any(|t| said(t).contains("4821"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_page_belongs_to_its_organization() {
    let w = sms(vec![text_sent()]).await;
    let page = w.start("o1", json!({})).await;
    let code = w.code();
    w.codes()
        .update_many(doc! {}, doc! { "$set": { "org": "other" } })
        .await
        .unwrap();
    assert_eq!(w.h.get(&page).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.type_in(&page, &code).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        w.h.get("/api/t/nobody-has-this-token").await.0,
        StatusCode::NOT_FOUND
    );
    let _ = &w.ext;
    w.h.drop().await;
}
