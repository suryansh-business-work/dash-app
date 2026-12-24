//! One-time codes end to end on this side: who may ask, what is refused, and how the results of Integrations settle a
//! row. No test here knows a code, because this portal never does.

use crate::desk_tests::id;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Value, json};

impl World {
    async fn codes(&self) -> Vec<Value> {
        let (s, page) = self.get("/m/otp-logs?pageSize=100").await;
        assert_eq!(s, StatusCode::OK, "{page}");
        page["items"].as_array().unwrap().clone()
    }

    async fn code(&self, id: &str) -> Value {
        let (s, r) = self.get(&format!("/m/otp-logs/{id}")).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        r["values"].clone()
    }

    /// Another portal asks for a code.
    async fn asked(&self, kind: &str, from: &str, n: &str, values: Value) {
        let data = json!({ "id": n, "title": "x", "values": values, "source": null });
        let ev = Envelope::new(kind, from, ORG, &format!("{from}@events"), 0, data);
        self.h.send(ev).await;
    }

    async fn result(&self, from: &str, org: &str, id: &str, values: Value) {
        let data = json!({ "id": uuid(), "title": "Code", "values": values, "source": format!("communications.otp-logs:{id}") });
        let kind = "integrations.otp-results.created";
        let ev = Envelope::new(kind, from, org, "integrations@events", 2, data);
        self.h.send(ev).await;
    }
}

fn uuid() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    format!("r{}", N.fetch_add(1, Ordering::Relaxed))
}

fn sms(to: &str) -> Value {
    json!({ "identifier": to, "channel": "sms", "purpose": "Confirm your booking" })
}

#[tokio::test]
async fn otp_a_person_sends_a_code_and_hears_how_it_went() {
    let (w, _, _) = world().await;
    let (s, r) = w.post("/otp/send", sms("+44 7946 095-800")).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let v = &r["record"]["values"];
    assert_eq!(
        (&v["identifier"], &v["status"], &v["requestedBy"]),
        (
            &json!("+447946095800"),
            &json!("queued"),
            &json!("asha@acme.com")
        )
    );
    let rules: Value = serde_json::from_str(v["rules"].as_str().unwrap()).unwrap();
    assert_eq!((&rules["length"], &rules["tries"]), (&json!(6), &json!(5)));
    let id = id(&r["record"]);
    let sent = json!({ "status": "sent", "sentAt": "2026-12-19T10:00:00Z", "reference": "SM1", "link": "https://integrations.dashapp.cloud/s/tok" });
    w.answer("otp-logs", &id, 1, sent.clone()).await;
    let v = w.code(&id).await;
    assert_eq!((&v["status"], &v["smsCount"]), (&json!("sent"), &json!(1)));
    assert_eq!(v["page"], "https://integrations.dashapp.cloud/s/tok");
    // A wrong code, then the right one; the sending is reported once more after that.
    let at = "2026-12-19T10:01:00Z";
    w.result(
        "integrations",
        ORG,
        &id,
        json!({ "status": "sent", "tries": 1, "resends": 0, "at": at }),
    )
    .await;
    assert_eq!(w.code(&id).await["verifyAttempts"], 1);
    let done = json!({ "status": "verified", "tries": 2, "resends": 0, "at": at });
    w.result("integrations", ORG, &id, done.clone()).await;
    w.result("integrations", ORG, &id, done).await;
    w.answer("otp-logs", &id, 1, sent).await;
    let v = w.code(&id).await;
    assert_eq!(
        (
            &v["status"],
            &v["verified"],
            &v["verifyAttempts"],
            &v["smsCount"]
        ),
        (&json!("verified"), &json!(true), &json!(2), &json!(1))
    );
    assert_eq!(v["verifiedAt"], "2026-12-19T10:01:00Z");
    // Nobody can write the log by hand, so "verified" always comes from Integrations.
    let row = json!({ "values": { "identifier": "+447946095800", "channel": "sms", "status": "verified", "verified": true } });
    let (s, _) = w.post("/m/otp-logs", row).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn otp_refuses_what_cannot_arrive_and_too_many() {
    let (w, _, _) = world().await;
    for (body, field) in [
        (sms("asha"), "identifier"),
        (
            json!({ "identifier": "a@x.com, b@x.com", "channel": "email" }),
            "identifier",
        ),
        (
            json!({ "identifier": "+447946095800", "channel": "pigeon" }),
            "channel",
        ),
        (
            json!({ "identifier": "a@x.com", "channel": "email", "returnUrl": "javascript:alert(1)" }),
            "returnUrl",
        ),
        (
            json!({ "identifier": "a@x.com", "channel": "email", "purpose": "x".repeat(121) }),
            "purpose",
        ),
    ] {
        let (s, r) = w.post("/otp/send", body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
        assert!(r["fields"][field].is_string(), "{field}: {r}");
    }
    let (s, r) = w
        .boss(
            Method::PUT,
            "/otp/rules",
            Some(json!({ "version": 0, "rules": { "perHour": 2 } })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    for to in ["+447946095800", "+44 7946 095800"] {
        assert_eq!(w.post("/otp/send", sms(to)).await.0, StatusCode::CREATED);
    }
    let (s, r) = w.post("/otp/send", sms("+447946095800")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    assert!(
        r["fields"]["identifier"]
            .as_str()
            .unwrap()
            .contains("last hour")
    );
    // Somebody else still gets one, and so does the same person an hour later.
    assert_eq!(
        w.post("/otp/send", sms("+447946095801")).await.0,
        StatusCode::CREATED
    );
    w.age("otp-logs", 2).await;
    assert_eq!(
        w.post("/otp/send", sms("+447946095800")).await.0,
        StatusCode::CREATED
    );
    // A stopped channel refuses: a code on hold would come too late.
    let stop = json!({ "version": 0, "rules": { "paused": true, "pauseReason": "Wrong sender" } });
    assert_eq!(
        w.boss(Method::PUT, "/sending-rules/sms", Some(stop))
            .await
            .0,
        StatusCode::OK
    );
    let (s, r) = w.post("/otp/send", sms("+447946095802")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r["fields"]["channel"]
            .as_str()
            .unwrap()
            .contains("SMS is stopped")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn otp_other_portals_ask_by_event_once_and_hear_why_not() {
    let (w, _, _) = world().await;
    let ask = json!({ "identifier": "+447946095800", "channel": "sms", "purpose": "Book", "returnUrl": "https://bookings.dashapp.cloud/b/1", "userIp": "203.0.113.9" });
    for _ in 0..2 {
        w.asked(
            "bookings.otp-requests.created",
            "bookings",
            "q1",
            ask.clone(),
        )
        .await;
    }
    let rows = w.codes().await;
    assert_eq!(rows.len(), 1);
    let v = &rows[0]["values"];
    assert_eq!(
        (&v["status"], &v["requestedBy"], &v["userIp"]),
        (&json!("queued"), &json!("bookings"), &json!("203.0.113.9"))
    );
    assert_eq!(rows[0]["source"], "bookings.otp-requests:q1");
    // An event that claims to be another portal's is nobody's.
    w.asked("bookings.otp-requests.created", "website", "q2", ask)
        .await;
    assert_eq!(w.codes().await.len(), 1);
    // What cannot be sent is a failed row, so that portal hears it.
    w.asked(
        "bookings.otp-requests.created",
        "bookings",
        "q3",
        json!({ "identifier": "", "channel": "fax" }),
    )
    .await;
    let rows = w.codes().await;
    let bad = rows
        .iter()
        .find(|r| r["source"] == "bookings.otp-requests:q3")
        .unwrap();
    assert_eq!(
        (&bad["values"]["status"], &bad["values"]["error"]),
        (&json!("failed"), &json!("Choose how the code goes out"))
    );
    let told = w.h.told("communications.otp-logs.created").await;
    let outcomes: Vec<_> = told.iter().map(|v| v["status"].clone()).collect();
    assert_eq!(outcomes, [json!("queued"), json!("failed")]);
    w.h.drop().await;
}

#[tokio::test]
async fn otp_another_organization_sees_and_changes_nothing() {
    let (w, _, _) = world().await;
    let (_, r) = w.post("/otp/send", sms("+447946095800")).await;
    let id = id(&r["record"]);
    w.h.send(org_event("globex", 1, "Globex")).await;
    w.h.send(member_event(
        "globex",
        "gil@globex.com",
        "admin",
        &["communications"],
        1,
    ))
    .await;
    let gil = sso("gil@globex.com", false);
    let get = |path: String| {
        w.h.call(
            Method::GET,
            Box::leak(path.into_boxed_str()),
            None,
            Some(&gil),
        )
    };
    assert_eq!(
        get(format!("/api/o/{ORG}/otp/rules")).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, r) = get("/api/o/globex/m/otp-logs".into()).await;
    assert_eq!((s, &r["total"]), (StatusCode::OK, &json!(0)));
    assert_eq!(
        get(format!("/api/o/globex/m/otp-logs/{id}")).await.0,
        StatusCode::NOT_FOUND
    );
    // A result of another organization, or from another portal, does not touch the row.
    let yes = json!({ "status": "verified", "tries": 1, "at": "2026-12-19T10:01:00Z" });
    w.result("integrations", "globex", &id, yes.clone()).await;
    w.result("bookings", ORG, &id, yes).await;
    assert_eq!(w.code(&id).await["status"], "queued");
    // Its rules are its own.
    let save = json!({ "version": 0, "rules": { "length": 8 } });
    let (s, _) =
        w.h.call(
            Method::PUT,
            "/api/o/globex/otp/rules",
            Some(save),
            Some(&gil),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.get("/otp/rules").await.1["rules"]["length"], 6);
    w.h.drop().await;
}

#[tokio::test]
async fn otp_rules_are_for_admins_and_stay_sensible() {
    let (w, _, _) = world().await;
    let (s, r) = w.get("/otp/rules").await;
    assert_eq!(
        (s, &r["version"], &r["rules"]["minutes"]),
        (StatusCode::OK, &json!(0), &json!(10))
    );
    let change = json!({ "version": 0, "rules": { "length": 4, "template": "login_code", "templateLanguage": "en_US" } });
    let (s, _) = w
        .call(Method::PUT, "/otp/rules", Some(change.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, r) = w
        .boss(Method::PUT, "/otp/rules", Some(change.clone()))
        .await;
    assert_eq!(
        (s, &r["rules"]["length"], &r["version"]),
        (StatusCode::OK, &json!(4), &json!(1))
    );
    let wild = json!({ "version": 1, "rules": { "length": 3, "tries": 99, "template": "x".repeat(121), "templateLanguage": "en US" } });
    let (s, r) = w.boss(Method::PUT, "/otp/rules", Some(wild)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r["fields"].as_object().unwrap().len(), 4, "{r}");
    let (s, _) = w
        .boss(
            Method::PUT,
            "/otp/rules",
            Some(json!({ "version": 1, "rules": { "wait": 60 } })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = w.boss(Method::PUT, "/otp/rules", Some(change)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    // What is sent from now on follows them.
    let (_, r) = w
        .post(
            "/otp/send",
            json!({ "identifier": "+447946095800", "channel": "whatsapp" }),
        )
        .await;
    let v = &r["record"]["values"];
    assert_eq!(
        (&v["template"], &v["templateLanguage"]),
        (&json!("login_code"), &json!("en_US"))
    );
    assert!(v["rules"].as_str().unwrap().contains(r#""wait":60"#));
    w.h.drop().await;
}

#[tokio::test]
async fn otp_tools_follow_the_same_rules() {
    let (w, _, _) = world().await;
    // Signs the admin in, so that the portal knows them.
    w.boss(Method::GET, "/otp/rules", None).await;
    let args = |mut v: Value, sure: bool| {
        v["reason"] = json!("asked by the team");
        if sure {
            v["confirm"] = json!(true);
        }
        v
    };
    let mut mcp = w.h.mcp_as(ORG, "boss@acme.com", true).await;
    let code = json!({ "code": { "identifier": "a@x.com", "channel": "email" } });
    let unsure = mcp.call("send_code", args(code.clone(), false)).await;
    assert!(unsure.is_err(), "{unsure:?}");
    let r = mcp
        .call("send_code", args(code.clone(), true))
        .await
        .unwrap();
    assert_eq!(r["record"]["values"]["status"], "queued");
    let change = json!({ "rules": { "minutes": 5, "perHour": 1 } });
    let r = mcp
        .call("update_code_rules", args(change, true))
        .await
        .unwrap();
    assert_eq!(r["rules"]["minutes"], 5);
    let r = mcp.call("get_code_rules", json!({})).await.unwrap();
    assert_eq!(r["rules"]["perHour"], 1);
    let more = mcp.call("send_code", args(code.clone(), true)).await;
    assert!(more.is_err(), "{more:?}");
    // Members whom the organization lets use AI apps still cannot send codes with them.
    let everyone = doc! { "_id": ORG, "who": "everyone", "version": 1_i64 };
    let settings = w.h.records.db.collection::<Document>("_mcp_settings");
    settings.insert_one(everyone).await.unwrap();
    let mut asha = w.h.mcp_as(ORG, "asha@acme.com", true).await;
    assert!(asha.call("send_code", args(code, true)).await.is_err());
    w.h.drop().await;
}

#[tokio::test]
async fn otp_the_log_names_the_codes_other_portals_check_themselves() {
    let (w, _, _) = world().await;
    let told = |n: &str, from: &str, status: &str, category: &str| {
        let values = json!({ "recipient": "asha@x.com", "channel": "email", "category": category, "status": status,
            "subject": "123456 is your code", "sentAt": "2026-12-19T10:00:00Z", "secret": true });
        let data = json!({ "id": n, "title": "x", "values": values, "source": from });
        let kind = "communications.messages.updated";
        Envelope::new(kind, "communications", ORG, "x@events", 1, data)
    };
    w.h.send(told("m1", "ecomm.notices:n1", "queued", "authentication"))
        .await;
    w.h.send(told("m2", "ecomm.notices:n2", "sent", "transactional"))
        .await;
    assert!(w.codes().await.is_empty());
    for status in ["failed", "sent", "delivered", "sent"] {
        w.h.send(told("m1", "ecomm.notices:n1", status, "authentication"))
            .await;
    }
    let rows = w.codes().await;
    assert_eq!(rows.len(), 1);
    let v = &rows[0]["values"];
    assert_eq!(
        (&v["identifier"], &v["status"], &v["emailCount"]),
        (&json!("asha@x.com"), &json!("sent"), &json!(1))
    );
    assert_eq!(
        (&v["requestedBy"], &v["ownCode"]),
        (&json!("ecomm"), &json!(true))
    );
    assert!(!rows[0].to_string().contains("123456"));
    // It is in the numbers, but not among those that could have been verified here.
    let day = &rows[0]["createdAt"].as_str().unwrap()[..10];
    let (s, a) = w
        .get(&format!(
            "/otp/analytics?start=2026-12-19&end=2026-12-19&today={day}"
        ))
        .await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(
        (&a["total"]["total"], &a["verify_rate"]),
        (&json!(1), &Value::Null)
    );
    w.h.drop().await;
}
