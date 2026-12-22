//! The logs, dashboards, sending rules, ready-made templates, the public preferences page and the MCP tools, end to
//! end against MongoDB.

use crate::tests::{ORG, World, world};
use crate::{routes, rules, secrets};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Value, json};

const HOUR_MS: i64 = 3_600_000;

impl World {
    /// The same call as an admin of the organization.
    pub async fn boss(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .send(member_event(
                ORG,
                "boss@acme.com",
                "admin",
                &["communications"],
                1,
            ))
            .await;
        let cookie = sso("boss@acme.com", false);
        self.h
            .call(method, &format!("/api/o/{ORG}{path}"), body, Some(&cookie))
            .await
    }

    /// Queues a message through the module API, the way any sender does.
    pub async fn queue(&self, channel: &str, category: &str, to: &str) -> Value {
        let values = json!({ "recipient": to, "channel": channel, "category": category, "subject": "Hello", "body": "Hi there", "status": "queued", "origin": "manual" });
        let (s, r) = self.post("/m/messages", json!({ "values": values })).await;
        assert_eq!(s, StatusCode::CREATED, "{r}");
        r
    }

    /// Integrations' answer about a message.
    pub async fn answer(&self, module: &str, id: &str, version: i64, values: Value) {
        let data = json!({ "id": format!("d-{id}"), "title": "x", "values": values, "source": format!("communications.{module}:{id}") });
        let kind = "integrations.deliveries.updated";
        let ev = Envelope::new(kind, "integrations", ORG, "integrations@events", 1, data);
        assert!(version >= 0);
        self.h.send(ev).await;
    }

    pub async fn message(&self, id: &str) -> Value {
        let (s, r) = self.get(&format!("/m/messages/{id}")).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        r["values"].clone()
    }

    /// Makes every row of a module look `hours` old.
    pub async fn age(&self, module: &str, hours: i64) {
        let at = DateTime::from_millis(routes::now_ms() - hours * HOUR_MS);
        self.h
            .records
            .coll(module)
            .update_many(
                doc! {},
                doc! { "$set": { "createdAt": at, "updatedAt": at } },
            )
            .await
            .unwrap();
    }
}

pub fn id(r: &Value) -> String {
    r["id"].as_str().unwrap().to_owned()
}

pub fn at(hours_ago: i64) -> String {
    rules::iso(routes::now_ms() - hours_ago * HOUR_MS)
}

#[tokio::test]
async fn reads_a_log_with_counts_filters_window_and_sort() {
    let (w, _, _) = world().await;
    for (to, channel, status, template) in [
        ("a@acme.com", "email", "sent", "welcome"),
        ("b@acme.com", "email", "failed", "welcome"),
        ("+919876543210", "whatsapp", "read", "wa_update"),
        ("+919876543211", "whatsapp", "failed", "wa_reminder"),
    ] {
        w.seed(
            "messages",
            json!({ "recipient": to, "channel": channel, "status": status, "template": template }),
        )
        .await;
    }
    let (s, r) = w.get("/logs/messages?f.channel=whatsapp").await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!((&r["total"], &r["pageSize"]), (&json!(2), &json!(25)));
    assert_eq!(r["counts"], json!({ "failed": 1, "read": 1 }));
    // A tab narrows the rows, not the counts of the other tabs.
    let (_, r) = w
        .get("/logs/messages?f.channel=whatsapp&f.status=failed")
        .await;
    assert_eq!(r["total"], 1);
    assert_eq!(r["items"][0]["values"]["template"], "wa_reminder");
    assert_eq!(r["counts"], json!({ "failed": 1, "read": 1 }));
    let (_, r) = w
        .get("/logs/messages?eq.template=welcome&sort=recipient&dir=asc&pageSize=10")
        .await;
    assert_eq!(r["total"], 2);
    assert_eq!(r["items"][0]["values"]["recipient"], "a@acme.com");
    let (_, r) = w.get("/logs/messages?q=b%40acme&sort=createdAt").await;
    assert_eq!(r["total"], 1);
    // The Slack workspace reads one channel at a time.
    for channel in ["#support", "#ops"] {
        w.seed(
            "slack-messages",
            json!({ "title": "Hi", "channel": channel, "text": "Hi", "status": "sent" }),
        )
        .await;
    }
    let (s, r) = w
        .get("/logs/slack-messages?eq.channel=%23support&sort=createdAt&dir=desc&pageSize=100")
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["total"], 1);
    assert_eq!(r["items"][0]["values"]["channel"], "#support");
    // The window goes by when the row was logged.
    let future = at(-1);
    let (_, r) = w.get(&format!("/logs/messages?from={future}")).await;
    assert_eq!(r["total"], 0);
    let (_, r) = w
        .get(&format!("/logs/messages?from={}&to={future}", at(1)))
        .await;
    assert_eq!(r["total"], 4);

    for bad in [
        "from=yesterday",
        "sort=nope",
        "eq.status=sent",
        "eq.nope=1",
        "pageSize=7",
        "f.status=lost",
    ] {
        let (s, _) = w.get(&format!("/logs/messages?{bad}")).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
    }
    let (s, _) = w.get("/logs/templates").await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Call events count by level and name their call.
    let call = w
        .seed(
            "calls",
            json!({ "contact": "Ravi", "phone": "+919876543210", "status": "completed", "direction": "outbound" }),
        )
        .await;
    w.seed(
        "call-events",
        json!({ "message": "Call failed", "call": call, "kind": "error", "level": "error" }),
    )
    .await;
    let (_, r) = w.get("/logs/call-events").await;
    assert_eq!(r["counts"], json!({ "error": 1 }));
    assert_eq!(r["items"][0]["refs"]["call"]["title"], "Ravi", "{r}");

    // Another organization sees nothing of it.
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "zoe@other.com",
        "owner",
        &["communications"],
        1,
    ))
    .await;
    let zoe = sso("zoe@other.com", false);
    let (_, r) =
        w.h.call(Method::GET, "/api/o/other/logs/messages", None, Some(&zoe))
            .await;
    assert_eq!(r["total"], 0);
    let (s, _) =
        w.h.call(Method::GET, "/api/o/acme/logs/messages", None, Some(&zoe))
            .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn admins_clean_up_the_logs() {
    let (w, _, _) = world().await;
    let sent = w
        .seed(
            "messages",
            json!({ "recipient": "a@acme.com", "channel": "email", "status": "sent" }),
        )
        .await;
    let waiting = w.queue("email", "billing", "b@acme.com").await;
    let body = json!({ "ids": [sent, id(&waiting)] });
    let (s, _) = w.post("/logs/messages/delete", body.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "members cannot delete logs");
    let (s, r) = w
        .boss(Method::POST, "/logs/messages/delete", Some(body))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r, json!({ "deleted": 1, "kept": 1, "remaining": 0 }));
    assert_eq!(w.messages().await.len(), 1);

    // Everything older than a moment, one channel only.
    w.seed(
        "messages",
        json!({ "recipient": "+919876543210", "channel": "sms", "status": "failed" }),
    )
    .await;
    w.seed(
        "messages",
        json!({ "recipient": "c@acme.com", "channel": "email", "status": "failed" }),
    )
    .await;
    w.age("messages", 48).await;
    let body = json!({ "before": at(24), "channel": "email" });
    let (_, r) = w
        .boss(Method::POST, "/logs/messages/delete", Some(body))
        .await;
    assert_eq!(r, json!({ "deleted": 1, "kept": 1, "remaining": 0 }));
    w.seed("call-events", json!({ "message": "x", "call": w.seed("calls", json!({ "contact": "R", "status": "completed" })).await, "kind": "status", "level": "info" })).await;
    let (_, r) = w
        .boss(
            Method::POST,
            "/logs/call-events/delete",
            Some(json!({ "before": at(-1) })),
        )
        .await;
    assert_eq!(r["deleted"], 1);

    let many: Vec<String> = (0..201).map(|i| i.to_string()).collect();
    for bad in [
        json!({}),
        json!({ "before": "soon" }),
        json!({ "ids": many }),
    ] {
        let (s, _) = w
            .boss(Method::POST, "/logs/messages/delete", Some(bad))
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_message_tells_its_story_and_goes_again() {
    let (w, _, _) = world().await;
    let m = w.queue("whatsapp", "billing", "+919876543210").await;
    assert_eq!(m["values"]["attempts"], 1);
    let m = id(&m);
    w.answer(
        "messages",
        &m,
        1,
        json!({ "status": "failed", "error": "No default WhatsApp connection: choose one in Integrations." }),
    )
    .await;
    let (s, r) = w.get(&format!("/messages/{m}/delivery")).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let states: Vec<&Value> = r["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["state"])
        .collect();
    assert_eq!(states, ["created", "queued", "failed"]);
    assert_eq!(r["failure"]["code"], "no-connection");
    assert_eq!(r["retryBlock"], Value::Null);

    let code = w
        .seed("messages", json!({ "recipient": "+919876543210", "channel": "sms", "category": "authentication", "status": "failed", "body": "123456" }))
        .await;
    let (s, r) = w
        .post("/messages/retry", json!({ "ids": [m, code, "gone"] }))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!((&r["queued"], &r["refused"]), (&json!(1), &json!(2)));
    let v = w.message(&m).await;
    assert_eq!(
        (&v["status"], &v["attempts"]),
        (&json!("queued"), &json!(2))
    );
    assert!(v["failedAt"].is_null());

    // Reports can come out of order: read stays read, and every step keeps its time.
    for status in ["read", "delivered", "sent"] {
        w.answer(
            "messages",
            &m,
            2,
            json!({ "status": status, "provider": "Meta" }),
        )
        .await;
    }
    let v = w.message(&m).await;
    assert_eq!(v["status"], "read");
    for key in ["queuedAt", "deliveredAt", "readAt"] {
        assert!(v[key].is_string(), "{key}: {v}");
    }
    let (_, r) = w.get(&format!("/messages/{m}/delivery")).await;
    assert_eq!(r["failure"], Value::Null);
    assert!(r["retryBlock"].is_string());
    let (s, _) = w.get("/messages/gone/delivery").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w.post("/messages/retry", json!({ "ids": [] })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

#[tokio::test]
async fn a_paused_channel_holds_messages_until_it_runs_again() {
    let (w, _, _) = world().await;
    let (_, r) = w.get("/sending-rules").await;
    assert_eq!(r["items"].as_array().unwrap().len(), 3);
    assert_eq!(r["items"][2]["version"], 0);
    let pause =
        json!({ "version": 0, "rules": { "paused": true, "pauseReason": "Number under review" } });
    let (s, _) = w
        .call(Method::PUT, "/sending-rules/whatsapp", Some(pause.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, r) = w
        .boss(Method::PUT, "/sending-rules/whatsapp", Some(pause.clone()))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["items"][2]["rules"]["paused"], true);

    let held = w.queue("whatsapp", "billing", "+919876543210").await;
    assert_eq!(held["values"]["status"], "held");
    assert_eq!(
        held["values"]["error"],
        "WhatsApp sending is paused: Number under review"
    );
    // A code cannot wait, and the other channels go on.
    let code = w.queue("whatsapp", "authentication", "+919876543210").await;
    assert_eq!(code["values"]["status"], "skipped");
    assert_eq!(
        w.queue("sms", "billing", "+919876543210").await["values"]["status"],
        "queued"
    );
    // Nothing is let go while it is paused.
    w.h.run_schedules().await;
    assert_eq!(w.message(&id(&held)).await["status"], "held");

    // Someone else saved first.
    let (s, r) = w
        .boss(Method::PUT, "/sending-rules/whatsapp", Some(pause))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{r}");
    let (_, r) = w
        .boss(
            Method::PUT,
            "/sending-rules/whatsapp",
            Some(json!({ "version": 1, "rules": { "paused": false } })),
        )
        .await;
    assert_eq!(r["released"], 1, "{r}");
    let v = w.message(&id(&held)).await;
    assert_eq!(
        (&v["status"], &v["error"]),
        (&json!("queued"), &Value::Null)
    );

    let (s, r) = w
        .boss(
            Method::PUT,
            "/sending-rules/whatsapp",
            Some(json!({ "version": 2, "rules": { "dailyCap": -1 } })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r["fields"]["dailyCap"].is_string());
    let (s, _) = w
        .boss(
            Method::PUT,
            "/sending-rules/fax",
            Some(json!({ "version": 0, "rules": {} })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn limits_per_person_and_day_and_what_a_message_costs() {
    let (w, _, _) = world().await;
    let set = json!({ "version": 0, "rules": { "personWeeklyCap": 1, "dailyCap": 3, "rateMarketing": 0.8, "rateUtility": 0.12 } });
    let (s, r) = w
        .boss(Method::PUT, "/sending-rules/whatsapp", Some(set))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let first = w.queue("whatsapp", "marketing", "+91 98765 43210").await;
    assert_eq!(first["values"]["status"], "queued");
    let again = w.queue("whatsapp", "marketing", "9876543210").await;
    assert_eq!(again["values"]["status"], "skipped");
    assert!(
        again["values"]["error"]
            .as_str()
            .unwrap()
            .starts_with("Weekly limit")
    );
    // Only the person who had enough is taken out, and a receipt is not counted.
    let both = w
        .queue("whatsapp", "marketing", "9876543210, 9876543211")
        .await;
    assert_eq!(both["values"]["recipient"], "9876543211");
    let bill = w.queue("whatsapp", "billing", "9876543210").await;
    assert_eq!(bill["values"]["status"], "queued");
    // Three went out today: the next waits, and goes when there is room.
    let waits = w.queue("whatsapp", "billing", "9876543212").await;
    assert_eq!(waits["values"]["status"], "held");
    let old = rules::iso(routes::now_ms() - 30 * HOUR_MS);
    w.h.records
        .coll("messages")
        .update_many(
            doc! { "values.status": "queued" },
            doc! { "$set": { "values.queuedAt": old } },
        )
        .await
        .unwrap();
    assert!(
        w.h.run_schedules()
            .await
            .contains(&"communications.release-held".to_owned())
    );
    assert_eq!(w.message(&id(&waits)).await["status"], "queued");

    w.answer("messages", &id(&first), 1, json!({ "status": "sent" }))
        .await;
    w.answer("messages", &id(&bill), 1, json!({ "status": "sent" }))
        .await;
    assert_eq!(w.message(&id(&first)).await["cost"], 0.8);
    assert_eq!(w.message(&id(&bill)).await["cost"], 0.12);
    w.h.drop().await;
}

#[tokio::test]
async fn a_preference_link_stays_only_until_the_message_is_out() {
    let (w, _, _) = world().await;
    // Links of other portals are hidden from the start: secrets_tests.rs.
    let link = format!("{}s/{}", secrets::own_base(), "a".repeat(43));
    let body = format!("Your choices: {link}");
    let m = w
        .seed(
            "messages",
            json!({ "recipient": "a@acme.com", "channel": "email", "category": "transactional", "status": "queued", "body": body }),
        )
        .await;
    // The provider's portal reads it from here, and a failed one can be sent again.
    for (version, status) in [(1, "failed"), (2, "queued")] {
        w.answer("messages", &m, version, json!({ "status": status }))
            .await;
        assert_eq!(w.message(&m).await["body"], body);
    }
    w.answer("messages", &m, 3, json!({ "status": "sent" }))
        .await;
    let sent = w.message(&m).await;
    assert_eq!(
        sent["body"],
        format!("Your choices: {}s/…", secrets::own_base())
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_dashboard_compares_periods_and_spots_a_dead_channel() {
    let (w, _, _) = world().await;
    for status in ["sent", "read"] {
        w.seed("messages", json!({ "recipient": "a@acme.com", "channel": "email", "category": "marketing", "template": "promo", "status": status, "cost": 1.5 })).await;
    }
    w.age("messages", 24 * 8).await;
    for _ in 0..3 {
        w.seed("messages", json!({ "recipient": "+919876543210", "channel": "whatsapp", "category": "billing", "status": "failed", "error": "The default WhatsApp connection \"Main\" is not working: token expired" })).await;
    }
    w.seed(
        "otp-logs",
        json!({ "identifier": "+919876543210", "channel": "sms", "status": "failed" }),
    )
    .await;
    let today: String = at(0).chars().take(10).collect();
    let week = portal_engine::calendar::add_days(&today, -6);
    let (s, _) = w
        .boss(
            Method::PUT,
            "/sending-rules/whatsapp",
            Some(json!({ "version": 0, "rules": { "monthlyTarget": 100 } })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, r) = w.get(&format!("/traffic?from={week}&to={today}")).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        (&r["totals"]["total"], &r["totals"]["failed"]),
        (&json!(3), &json!(3))
    );
    assert_eq!(
        (&r["previous"]["sent"], &r["previous"]["cost"]),
        (&json!(2), &json!(3.0))
    );
    assert_eq!(r["daily"].as_array().unwrap().len(), 7);
    assert_eq!(r["daily"][6]["failed"], 3);
    assert_eq!(r["channels"][0]["key"], "whatsapp");
    assert_eq!(r["failures"][0]["code"], "connection-broken");
    assert_eq!(
        r["targets"],
        json!([{ "channel": "whatsapp", "goal": 100, "sent": 0 }])
    );
    assert_eq!(r["others"]["otp"], json!({ "total": 1, "failed": 1 }));
    assert_eq!(
        (&r["alerts"][0]["channel"], &r["alerts"][0]["kind"]),
        (&json!("whatsapp"), &json!("failing"))
    );
    let (_, r) = w.get("/traffic?channel=email").await;
    assert_eq!(r["days"], 30);
    assert_eq!(r["templates"][0]["key"], "promo");
    assert_eq!((&r["others"], &r["alerts"]), (&Value::Null, &json!([])));
    for bad in ["channel=fax", "from=x", "to=x"] {
        let (s, _) = w.get(&format!("/traffic?{bad}")).await;
        assert!(s.is_client_error(), "{bad}");
    }

    // Email that nobody picks up: the email dashboard says so.
    w.queue("email", "billing", "a@acme.com").await;
    let (_, r) = w.get("/email/dashboard").await;
    assert_eq!(r["alerts"], json!([]));
    w.age("messages", 1).await;
    let (_, r) = w.get("/email/dashboard").await;
    assert_eq!(
        (&r["alerts"][0]["kind"], &r["alerts"][0]["count"]),
        (&json!("stuck"), &json!(1))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn ready_made_templates_install_reset_and_share_a_fragment() {
    let (w, general, welcome) = world().await;
    let (_, r) = w.get("/library").await;
    assert_eq!(r["items"][0]["id"], json!(welcome));
    assert_eq!(r["items"][0]["changed"], true);
    assert_eq!(r["items"][1]["id"], Value::Null);
    let (s, r) = w
        .post("/library", json!({ "names": ["reminder", "welcome"] }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    assert_eq!(r["added"], json!(["reminder"]), "what exists stays");
    let (_, r) = w.post("/library", json!({})).await;
    assert_eq!(r["added"].as_array().unwrap().len(), 22);
    let (s, _) = w.post("/library", json!({ "names": ["nope"] })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, page) = w.get("/m/templates?pageSize=100").await;
    let by = |name: &str| {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["values"]["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(by("reminder")["values"]["fragment"], json!(general));
    assert_eq!(by("wa_update")["values"]["status"], "draft");

    // Back to the original, texts only.
    let (s, r) = w
        .post(&format!("/library/templates/{welcome}/reset"), json!({}))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["values"]["subject"], "Welcome to {{company}}, {{name}}");
    assert_eq!(r["values"]["fragment"], json!(general));
    let (s, _) = w
        .post(
            &format!("/library/templates/{}/reset", id(&by("promo"))),
            json!({}),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, r) = w
        .post(&format!("/library/fragments/{general}/reset"), json!({}))
        .await;
    assert!(
        r["values"]["header"]
            .as_str()
            .unwrap()
            .contains("max-width:600px"),
        "{r}"
    );
    let (_, r) = w.get("/library").await;
    assert_eq!(r["fragment"]["changed"], false);

    // One fragment around many templates.
    let mine = w
        .seed(
            "fragments",
            json!({ "name": "Plain", "key": "plain", "header": "<p>", "footer": "</p>", "active": true }),
        )
        .await;
    let (s, _) = w
        .post(&format!("/library/fragments/{mine}/reset"), json!({}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let path = format!("/library/fragments/{mine}/connect");
    let (_, r) = w
        .post(&path, json!({ "allWithout": true, "dryRun": true }))
        .await;
    assert_eq!(r["added"].as_array().unwrap().len(), 2, "{r}");
    let (_, r) = w.post(&path, json!({ "allWithout": true })).await;
    assert_eq!(r["added"].as_array().unwrap().len(), 2, "{r}");
    let (_, r) = w.post(&path, json!({ "templates": [welcome] })).await;
    assert_eq!(r["added"], json!(["welcome"]));
    assert_eq!(r["removed"].as_array().unwrap().len(), 2);
    let (s, _) = w.post(&path, json!({ "templates": ["nope"] })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = w.post("/library/fragments/nope/connect", json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // A fragment in use stays; a free one goes.
    let delete = |id: String| async move { (id.clone(), format!("/m/fragments/{id}?version=1")) };
    let (_, used) = delete(mine.clone()).await;
    let (s, r) = w.call(Method::DELETE, &used, None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    w.post(&path, json!({ "templates": [] })).await;
    let (s, r) = w.call(Method::DELETE, &used, None).await;
    assert!(s.is_success(), "{s} {r}");
    w.h.drop().await;
}

#[tokio::test]
async fn an_organization_without_a_fragment_gets_one_with_its_first_email() {
    use portal_engine::testing::{member_event, org_event, sso};
    let (w, _, _) = world().await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    let eve = member_event("globex", "eve@globex.com", "owner", &["communications"], 1);
    w.h.send(eve).await;
    let eve = sso("eve@globex.com", false);
    let body = json!({ "names": ["welcome"] });
    let (s, v) =
        w.h.call(
            Method::POST,
            "/api/o/globex/library",
            Some(body),
            Some(&eve),
        )
        .await;
    assert_eq!((s, &v["added"]), (StatusCode::CREATED, &json!(["welcome"])));
    let list = async |module: &str| {
        let at = format!("/api/o/globex/m/{module}");
        let (_, v) = w.h.call(Method::GET, &at, None, Some(&eve)).await;
        v["items"].as_array().unwrap().clone()
    };
    let wraps = list("fragments").await;
    assert_eq!(wraps.len(), 1);
    assert_eq!(wraps[0]["values"]["active"], true);
    let made = list("templates").await;
    assert_eq!(made[0]["values"]["fragment"], wraps[0]["id"]);
    w.h.drop().await;
}

#[tokio::test]
async fn a_test_message_carries_one_value_per_line() {
    let (w, _, welcome) = world().await;
    w.post("/library", json!({ "names": ["wa_update"] })).await;
    let (_, r) = w.get("/library").await;
    let wa = r["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "wa_update")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/library/templates/{wa}/test-message");
    let (s, r) = w
        .post(
            &path,
            json!({ "to": "+91 98765 43210", "vars": { "2": "REF-7\nx" } }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let v = &r["record"]["values"];
    assert_eq!(v["body"], "Asha\nREF-7 x\nready");
    assert_eq!(
        (&v["template"], &v["origin"], &v["status"]),
        (&json!("wa_update"), &json!("test"), &json!("queued"))
    );
    let (s, r) = w
        .post(&path, json!({ "to": "12", "vars": { "1": " " } }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r["fields"]["to"].is_string() && r["fields"]["vars"].is_string());
    let (s, _) = w
        .post(
            &format!("/library/templates/{welcome}/test-message"),
            json!({ "to": "+919876543210" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn the_ai_writes_a_draft_and_saves_nothing() {
    let (w, _, _) = world().await;
    let ask = |answer: &'static str| {
        let w = &w;
        async move {
            let (r, _) = tokio::join!(
                w.post("/library/draft", json!({ "instruction": "Invite people to our open day", "category": "marketing" })),
                w.h.ai_reply(ORG, Ok(answer), 100)
            );
            r
        }
    };
    let (s, r) = ask(r#"{"subject":"Open day, {{name}}","html":"<p>Hi {{name}}, see you on {{date}}. <a href=\"{{unsubscribe_url}}\">Unsubscribe</a></p>","variables":[{"key":"name","sample":"Asha"}]}"#).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["subject"], "Open day, {{name}}");
    assert_eq!(
        r["variables"],
        json!([{ "key": "name", "sample": "Asha" }, { "key": "date", "sample": "" }])
    );
    let (s, _) = ask(r#"{"subject":"x","html":"  ","variables":[]}"#).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    let (s, r) = w
        .post("/library/draft", json!({ "instruction": " " }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r["fields"]["instruction"].is_string());
    let (_, page) = w.get("/m/templates").await;
    assert_eq!(page["total"], 3);
    w.h.drop().await;
}

/// The link in an email's body.
fn token(body: &Value) -> String {
    let body = body.as_str().unwrap();
    let from = body.find("/s/").expect("a link") + 3;
    body[from..].split('"').next().unwrap().to_owned()
}

#[tokio::test]
async fn people_choose_what_they_get_from_the_link_in_an_email() {
    let (w, _, _) = world().await;
    let (_, r) = w
        .post(
            "/email/send",
            json!({ "template": "promo", "to": "ravi@acme.com" }),
        )
        .await;
    let body = &r["message"]["values"]["body"];
    assert!(body.as_str().unwrap().contains("Unsubscribe"), "{body}");
    let link = format!("/api/t/{}", token(body));
    let (s, r) = w.h.call(Method::GET, &link, None, None).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let text = r.to_string();
    assert!(text.contains("ravi@acme.com") && text.contains("Offers and news"));

    let answer =
        json!({ "choices": { "marketing": false, "support": true }, "reason": "too-many" });
    let (s, r) =
        w.h.call(Method::POST, &link, Some(answer.clone()), None)
            .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (_, p) = w.get("/preferences/person?email=ravi@acme.com").await;
    let marketing = p["categories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "marketing")
        .unwrap();
    assert_eq!(marketing["subscribed"], false);
    assert_eq!(p["history"].as_array().unwrap().len(), 1);
    assert_eq!(p["history"][0]["values"]["reason"], "too-many");
    // One email confirms it, with the way back; saying the same again changes nothing.
    let confirmations = async || {
        w.messages()
            .await
            .into_iter()
            .filter(|m| {
                m["values"]["subject"]
                    .as_str()
                    .is_some_and(|s| s.contains("message choices at Acme"))
            })
            .collect::<Vec<_>>()
    };
    let sent = confirmations().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["values"]["status"], "queued");
    assert!(!token(&sent[0]["values"]["body"]).is_empty());
    w.h.call(Method::POST, &link, Some(answer), None).await;
    assert_eq!(confirmations().await.len(), 1);

    for bad in [json!({ "choices": { "billing": false } }), json!({})] {
        let (s, _) = w.h.call(Method::POST, &link, Some(bad), None).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    // Staff can have the same email sent for a change they record.
    let (s, _) = w
        .post(
            "/preferences",
            json!({ "email": "meera@acme.com", "category": "service", "subscribed": false, "confirm": true }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(confirmations().await.len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn a_call_writes_its_own_event_log() {
    let (w, _, _) = world().await;
    let report = |id: &str, kind: &str, status: &str, channel: &str| {
        Envelope::new(
            &format!("integrations.deliveries.{kind}"),
            "integrations",
            ORG,
            "integrations@events",
            1,
            json!({ "id": id, "title": "Call", "values": { "channel": channel, "status": status, "summary": "Ravi", "recipient": "+919876543210", "provider": "Twilio", "error": "Busy" } }),
        )
    };
    w.h.send(report("c1", "created", "initiated", "call")).await;
    w.h.send(report("c1", "updated", "failed", "call")).await;
    w.h.send(report("c1", "updated", "failed", "call")).await;
    w.h.send(report("c2", "updated", "completed", "call")).await;
    w.h.send(report("c3", "created", "sent", "sms")).await;
    let (_, r) = w.get("/logs/call-events?sort=createdAt&dir=asc").await;
    let lines: Vec<&Value> = r["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["values"]["message"])
        .collect();
    assert_eq!(
        lines,
        ["Call placed through Twilio", "Call failed: Busy"],
        "one line per status, only for calls that are logged"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_tools_do_what_the_pages_do() {
    let (w, general, welcome) = world().await;
    let mut mcp = w.h.mcp().await;
    let failed = w
        .seed("messages", json!({ "recipient": "a@acme.com", "channel": "email", "category": "billing", "status": "failed", "body": "Hi", "error": "421 try later" }))
        .await;
    let org = |mut v: Value| {
        v["org"] = json!(ORG);
        v
    };
    for (tool, args) in [
        ("get_messaging_dashboard", json!({})),
        ("get_email_deliverability", json!({ "days": 7 })),
        ("get_email_template_usage", json!({})),
        ("get_sending_rules", json!({})),
        ("list_starter_templates", json!({})),
        ("get_person_preferences", json!({ "email": "a@acme.com" })),
        ("get_preference_summary", json!({ "channel": "whatsapp" })),
        ("get_call_statistics", json!({})),
        (
            "test_call_routing",
            json!({ "to": "+919876500001", "from": "+919000011111" }),
        ),
        ("get_slack_summary", json!({})),
        ("get_message_delivery", json!({ "message_id": failed })),
        (
            "search_message_log",
            json!({ "log": "messages", "filters": { "status": "failed" } }),
        ),
        (
            "preview_email",
            json!({ "body": "<p>{{x}}</p>", "vars": { "x": "1" } }),
        ),
    ] {
        let r = mcp.call(tool, org(args)).await;
        assert!(r.is_ok(), "{tool}: {r:?}");
    }
    let today: String = at(0).chars().take(10).collect();
    let r = mcp
        .call(
            "get_otp_analytics",
            org(json!({ "start": today, "end": today })),
        )
        .await;
    assert!(r.is_ok(), "{r:?}");

    let sure = |mut v: Value| {
        v["org"] = json!(ORG);
        v["reason"] = json!("asked by the team");
        v["confirm"] = json!(true);
        v
    };
    let why = |mut v: Value| {
        v["org"] = json!(ORG);
        v["reason"] = json!("asked by the team");
        v
    };
    // What cannot be undone needs the confirmation.
    let args = json!({ "message_ids": [failed] });
    assert!(mcp.call("retry_messages", why(args.clone())).await.is_err());
    let r = mcp.call("retry_messages", sure(args)).await.unwrap();
    assert_eq!(r["queued"], 1);
    for (tool, args, key) in [
        (
            "update_sending_rules",
            json!({ "channel": "sms", "rules": { "paused": true } }),
            "released",
        ),
        (
            "send_template_email",
            json!({ "template": "welcome", "to": "a@acme.com" }),
            "message",
        ),
        (
            "send_template_test",
            json!({ "template_id": welcome, "to": "a@acme.com" }),
            "record",
        ),
        (
            "reset_to_original",
            json!({ "kind": "template", "id": welcome }),
            "values",
        ),
        (
            "reset_to_original",
            json!({ "kind": "fragment", "id": general }),
            "values",
        ),
        (
            "delete_log_rows",
            json!({ "log": "messages", "what": { "before": at(-1) } }),
            "deleted",
        ),
    ] {
        let r = mcp.call(tool, sure(args)).await;
        assert!(r.as_ref().is_ok_and(|r| !r[key].is_null()), "{tool}: {r:?}");
    }
    let r = mcp
        .call(
            "reset_to_original",
            sure(json!({ "kind": "page", "id": "x" })),
        )
        .await;
    assert!(r.is_err());
    for (tool, args) in [
        (
            "install_starter_templates",
            json!({ "names": ["sms_reminder"] }),
        ),
        (
            "connect_fragment",
            json!({ "fragment_id": general, "which": { "allWithout": true } }),
        ),
        (
            "record_preference_change",
            json!({ "change": { "email": "a@acme.com", "category": "marketing", "subscribed": false } }),
        ),
    ] {
        let r = mcp.call(tool, why(args)).await;
        assert!(r.is_ok(), "{tool}: {r:?}");
    }
    // SMS is paused, so its test waits.
    let (_, r) = w.get("/library").await;
    let sms = r["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "sms_reminder")
        .unwrap()["id"]
        .clone();
    let r = mcp
        .call(
            "send_template_test",
            sure(json!({ "template_id": sms, "to": "+919876543210" })),
        )
        .await
        .unwrap();
    assert_eq!(r["record"]["values"]["status"], "held");
    let draft = why(json!({ "instruction": "Say hello" }));
    let (r, _) = tokio::join!(
        mcp.call("draft_email", draft),
        w.h.ai_reply(
            ORG,
            Ok(r#"{"subject":"Hello","html":"<p>Hello</p>","variables":[]}"#),
            50
        )
    );
    assert_eq!(r.unwrap()["body"], "<p>Hello</p>");
    w.h.drop().await;
}
