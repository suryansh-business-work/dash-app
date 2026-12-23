//! The Communications API end to end against MongoDB (`TEST_MONGODB_URI`): a member signs in with a cookie and the
//! records the routes read are written as the module API (or a reaction) would write them.

use crate::Communications;
use axum::http::{Method, StatusCode};
use portal_engine::records::Actor;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");
pub const ORG: &str = "acme";

pub struct World {
    pub h: Harness,
    pub asha: String,
}

impl World {
    pub async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(
                method,
                &format!("/api/o/{ORG}{path}"),
                body,
                Some(&self.asha),
            )
            .await
    }

    pub async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(Method::GET, path, None).await
    }

    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, path, Some(body)).await
    }

    pub async fn seed(&self, module: &str, values: Value) -> String {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(ORG, module, &values, None, &Actor::person("asha@acme.com"))
            .await
            .unwrap_or_else(|e| panic!("seed {module}: {} {:?}", e.message, e.extra))
            .id
    }

    pub async fn messages(&self) -> Vec<Value> {
        let (_, page) = self.get("/m/messages?pageSize=100").await;
        page["items"].as_array().unwrap().clone()
    }
}

/// Asha is a member of Acme with this portal; Acme has a general fragment and a welcome and a promo template.
pub async fn world() -> (World, String, String) {
    let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Communications))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(
        ORG,
        "asha@acme.com",
        "member",
        &["communications"],
        1,
    ))
    .await;
    let w = World {
        h,
        asha: sso("asha@acme.com", false),
    };
    let general = w
        .seed(
            "fragments",
            json!({ "name": "General", "key": "general", "header": "<header>{{company}}</header>", "footer": "<footer>{{footer_note}}</footer>", "active": true }),
        )
        .await;
    let welcome = w
        .seed(
            "templates",
            json!({ "name": "welcome", "channel": "email", "category": "utility", "subject": "Welcome, {{name}}", "body": "<p>Hi {{name}}</p>",
                "fragment": general, "footerNote": "You joined {{company}}.", "status": "approved", "active": true,
                "variables": "[{\"key\":\"name\",\"sample\":\"Sample\"},{\"key\":\"company\",\"sample\":\"Acme\"}]" }),
        )
        .await;
    w.seed(
        "templates",
        json!({ "name": "promo", "channel": "email", "category": "marketing", "subject": "Offers", "body": "<p>Sale</p>", "status": "approved", "active": true }),
    )
    .await;
    w.seed(
        "templates",
        json!({ "name": "old_news", "channel": "email", "category": "marketing", "subject": "Old", "body": "<p>Old</p>", "status": "approved", "active": false }),
    )
    .await;
    (w, general, welcome)
}

#[test]
fn it_hears_every_event_it_works_with() {
    use portal_engine::extension::Extension;
    let heard = crate::Communications.bindings();
    for event in [
        "hr.candidates.updated",
        "marketing.mails.created",
        "integrations.provider-answers.created",
        "integrations.templates.deleted",
        "ecomm.orders.updated",
        "support.mailboxes.created",
        "*.otp-requests.created",
        "integrations.otp-results.created",
    ] {
        assert!(heard.iter().any(|e| e == event), "{event}");
    }
}

#[tokio::test]
async fn only_members_of_the_organization_get_in() {
    let (w, _, _) = world().await;
    let outsider = sso("x@other.com", false);
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/email/dashboard"),
            None,
            Some(&outsider),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/calls/stats"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    w.h.drop().await;
}

#[tokio::test]
async fn previews_a_template_through_its_fragment() {
    let (w, general, _) = world().await;
    let (s, r) = w
        .post(
            "/email/render",
            json!({ "body": "<p>Hi {{name}}</p>", "subject": "Hello {{name}}", "fragment": general, "footerNote": "Thanks, {{company}}.", "vars": { "name": "Asha", "company": "Acme" } }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        r["html"],
        "<header>Acme</header>\n<p>Hi Asha</p>\n<footer>Thanks, Acme.</footer>"
    );
    assert_eq!(r["subject"], "Hello Asha");
    assert_eq!(r["wrapped"], true);
    assert_eq!(r["variables"], json!(["name", "company", "footer_note"]));

    // A fragment that is gone sends bare and says so; variables may come as JSON text; broken JSON is refused.
    let (_, r) = w
        .post(
            "/email/render",
            json!({ "body": "<p>{{x}}</p>", "fragment": "nope", "vars": "{\"x\":\"1\"}" }),
        )
        .await;
    assert_eq!(r["html"], "<p>1</p>");
    assert!(r["warnings"][0].as_str().unwrap().contains("missing"));
    let (s, r) = w
        .post("/email/render", json!({ "body": "x", "vars": "{broken" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r["fields"]["vars"].is_string());
    w.h.drop().await;
}

#[tokio::test]
async fn the_general_fragment_gives_way_to_the_organizations_brand() {
    let (w, general, _) = world().await;
    let mut email = json!({ "body": "<p>Hi {{name}}</p>", "subject": "Hello", "fragment": general, "footerNote": "You joined {{company}}.",
        "vars": { "name": "Asha", "company": "Acme" } });
    let html = async |email: &Value| {
        let (s, r) = w.post("/email/render", email.clone()).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r["warnings"], json!([]));
        r["html"].as_str().unwrap().to_owned()
    };
    let brand = json!({ "values": { "name": "Acme Ltd", "primary": "#1d4ed8", "emailFooter": "1 Main Road" } });
    for org in [ORG, "globex"] {
        let mut theirs = brand.clone();
        if org != ORG {
            theirs["values"]["name"] = json!("Globex");
        }
        w.h.send(portal_engine::events::Envelope::new(
            portal_engine::brand::EVENT,
            "admin",
            org,
            "",
            0,
            theirs,
        ))
        .await;
    }
    // A general fragment somebody wrote themselves is their design.
    assert_eq!(
        html(&email).await,
        "<header>Acme</header>\n<p>Hi Asha</p>\n<footer>You joined Acme.</footer>"
    );

    // The ready-made one makes room: one frame, the brand's, with the footer sentence under the email.
    let path = format!("/library/fragments/{general}/reset");
    let (s, _) = w.post(&path, json!({})).await;
    assert_eq!(s, StatusCode::OK);
    let framed = html(&email).await;
    for part in [
        "Acme Ltd",
        "#1d4ed8",
        "1 Main Road",
        "<p>Hi Asha</p>",
        "You joined Acme.",
    ] {
        assert!(framed.contains(part), "{part} in {framed}");
    }
    assert_eq!(framed.matches("<!doctype html>").count(), 1);
    assert_eq!(framed.matches("</html>").count(), 1);
    assert!(
        !framed.contains("Globex")
            && !framed.contains("background:#ffffff\">\n<p style=\"font-size:18px")
    );
    assert!(
        framed.find("Hi Asha") < framed.find("You joined")
            && framed.find("You joined") < framed.find("1 Main Road")
    );
    // A notice of the library uses it too, and what is sent is what was shown.
    let (_, notice) = w.get("/notices/employee-leave/preview").await;
    let shown = notice["html"].as_str().unwrap_or_default();
    assert!(shown.contains("1 Main Road"), "{notice}");

    // Without a brand the ready-made header and footer stay.
    w.h.records
        .db
        .collection::<mongodb::bson::Document>(portal_engine::brand::BRANDS)
        .delete_one(mongodb::bson::doc! { "_id": ORG })
        .await
        .unwrap();
    email["vars"]["company"] = json!("Plain Co");
    let plain = html(&email).await;
    assert!(
        plain.contains("font-weight:bold;margin:0 0 24px\">Plain Co</p>"),
        "{plain}"
    );
    assert!(!plain.contains("1 Main Road"));
    w.h.drop().await;
}

#[tokio::test]
async fn sends_a_test_to_one_address() {
    let (w, _, welcome) = world().await;
    for bad in [
        "a@acme.com, b@acme.com",
        "a@acme.com;b@acme.com",
        "   ",
        "asha at acme",
    ] {
        let (s, r) = w
            .post(
                &format!("/email/templates/{welcome}/test"),
                json!({ "to": bad }),
            )
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert_eq!(
            r["fields"]["to"],
            "Enter one valid email address to send the test to"
        );
    }
    assert!(w.messages().await.is_empty(), "nothing was queued");

    // No values typed: the samples fill the preview.
    let (s, r) = w
        .post(
            &format!("/email/templates/{welcome}/test"),
            json!({ "to": "ravi@acme.com" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let v = &r["record"]["values"];
    assert_eq!(v["status"], "queued");
    assert_eq!(v["origin"], "test");
    assert_eq!(v["channel"], "email");
    assert_eq!(v["category"], "transactional");
    assert_eq!(v["subject"], "[Test] Welcome, Sample");
    assert_eq!(
        v["body"],
        "<header>Acme</header>\n<p>Hi Sample</p>\n<footer>You joined Acme.</footer>"
    );
    assert_eq!(v["template"], "welcome");

    let (s, _) = w
        .post(
            "/email/templates/missing/test",
            json!({ "to": "ravi@acme.com" }),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let sms = w
        .seed("templates", json!({ "name": "otp", "channel": "sms", "category": "authentication", "body": "{{1}}", "status": "approved" }))
        .await;
    let (s, _) = w
        .post(
            &format!("/email/templates/{sms}/test"),
            json!({ "to": "ravi@acme.com" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn sends_log_what_was_not_sent_and_why() {
    let (w, _, _) = world().await;
    // Ravi opted out of marketing; Meera opted out and back in.
    for (email, subscribed) in [
        ("ravi@acme.com", false),
        ("meera@acme.com", false),
        ("meera@acme.com", true),
    ] {
        let (s, r) = w
            .post("/preferences", json!({ "email": email, "category": "marketing", "subscribed": subscribed, "trigger": "unsubscribe-link" }))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{r}");
    }
    let send = |template: &str, to: &str| json!({ "template": template, "to": to, "vars": { "name": "Ravi", "company": "Acme" } });
    let (s, r) = w
        .post("/email/send", send("welcome", "ravi@acme.com"))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    assert_eq!(
        r["message"]["values"]["status"], "queued",
        "transactional mail ignores preferences"
    );
    let (_, r) = w.post("/email/send", send("promo", "ravi@acme.com")).await;
    assert_eq!(r["message"]["values"]["status"], "skipped");
    assert_eq!(
        r["message"]["values"]["error"],
        "Opted out of marketing email"
    );
    assert!(
        r["message"]["values"]["body"].is_null(),
        "nothing to send, nothing kept"
    );
    let (_, r) = w.post("/email/send", send("promo", "meera@acme.com")).await;
    assert_eq!(
        r["message"]["values"]["status"], "queued",
        "Meera came back"
    );
    let (_, r) = w
        .post("/email/send", send("old_news", "meera@acme.com"))
        .await;
    assert_eq!(r["message"]["values"]["status"], "skipped");
    assert_eq!(
        r["message"]["values"]["error"],
        "Template \"old_news\" is not active"
    );
    let (_, r) = w
        .post("/email/send", send("nothing", "meera@acme.com"))
        .await;
    assert_eq!(r["message"]["values"]["status"], "failed");
    assert_eq!(
        r["message"]["values"]["error"],
        "Template \"nothing\" does not exist"
    );
    let (_, r) = w.post("/email/send", send("welcome", " ")).await;
    assert_eq!(r["message"]["values"]["status"], "failed");
    assert_eq!(r["message"]["values"]["error"], "No recipient address");
    let (s, _) = w.post("/email/send", json!({ "to": "a@acme.com" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // The dashboard counts attempts once Integrations has answered; the queue is not an attempt yet.
    let (_, d) = w.get("/email/dashboard?days=7").await;
    assert_eq!(d["range_days"], 7);
    assert_eq!(
        (
            d["attempts"].as_i64(),
            d["skipped"].as_i64(),
            d["failed"].as_i64()
        ),
        (Some(4), Some(2), Some(2))
    );
    assert_eq!(d["sent"], 0);
    let (_, u) = w.get("/email/usage").await;
    let promo = u["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["slug"] == "promo")
        .unwrap();
    assert_eq!(
        (promo["skipped"].as_i64(), promo["total"].as_i64()),
        (Some(1), Some(1))
    );
    assert!(promo["last_sent_at"].is_null());
    let (_, d) = w.get("/email/dashboard?days=5000").await;
    assert_eq!(d["range_days"], 90);
    w.h.drop().await;
}

/// Campaigns, sequences, retries and hand-written messages: whoever queues it, an opt-out is obeyed.
#[tokio::test]
async fn every_queued_message_obeys_the_opt_outs() {
    let (w, _, _) = world().await;
    for body in [
        json!({ "email": "ravi@acme.com", "category": "marketing", "subscribed": false }),
        json!({ "email": "ravi@acme.com", "phone": "+91 98765 43210", "channel": "whatsapp", "category": "marketing", "subscribed": false }),
    ] {
        let (s, r) = w.post("/preferences", body).await;
        assert_eq!(s, StatusCode::CREATED, "{r}");
    }
    let values = |channel: &str, category: &str, to: &str, status: &str| json!({ "recipient": to, "channel": channel, "category": category, "subject": "Sale", "body": "Hello", "status": status, "origin": "manual" });
    let post = async |v: Value| {
        let (s, r) = w.post("/m/messages", json!({ "values": v })).await;
        assert_eq!(s, StatusCode::CREATED, "{r}");
        r
    };
    let r = post(values("email", "marketing", "ravi@acme.com", "queued")).await;
    assert_eq!(r["values"]["status"], "skipped");
    assert_eq!(r["values"]["error"], "Opted out of marketing email");
    // The others still get it; Ravi is taken out.
    let r = post(values(
        "email",
        "marketing",
        "asha@acme.com, Ravi@acme.com; meera@acme.com",
        "queued",
    ))
    .await;
    assert_eq!(r["values"]["status"], "queued");
    assert_eq!(r["values"]["recipient"], "asha@acme.com, meera@acme.com");
    // WhatsApp goes by the number, however it is written; other numbers and required kinds are untouched.
    let r = post(values("whatsapp", "marketing", "9876543210", "queued")).await;
    assert_eq!(r["values"]["status"], "skipped");
    assert_eq!(
        r["values"]["error"],
        "Opted out of marketing WhatsApp messages"
    );
    for (channel, category, to) in [
        ("whatsapp", "marketing", "+919876500000"),
        ("whatsapp", "billing", "+919876543210"),
        ("email", "billing", "ravi@acme.com"),
        ("sms", "marketing", "+919876543210"),
    ] {
        let r = post(values(channel, category, to, "queued")).await;
        assert_eq!(r["values"]["status"], "queued", "{channel} {category} {to}");
    }
    // A draft is not a send; queuing it is.
    let draft = post(values("email", "marketing", "ravi@acme.com", "draft")).await;
    assert_eq!(draft["values"]["status"], "draft");
    let (s, r) = w
        .call(
            Method::PUT,
            &format!("/m/messages/{}", draft["id"].as_str().unwrap()),
            Some(json!({ "version": draft["version"], "values": values("email", "marketing", "ravi@acme.com", "queued") })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["values"]["status"], "skipped");
    // A campaign of another portal comes in through a reaction.
    w.h.send(portal_engine::events::Envelope::new(
        "crm.broadcast-messages.created",
        "crm",
        ORG,
        "asha@acme.com",
        0,
        json!({ "id": "b1", "title": "Sale", "values": { "recipient": "ravi@acme.com", "channel": "email", "subject": "Sale", "body": "Hello", "status": "queued" } }),
    ))
    .await;
    let from_crm = w
        .messages()
        .await
        .into_iter()
        .find(|m| m["source"] == "crm.broadcast-messages:b1")
        .expect("the campaign's message is logged");
    assert_eq!(from_crm["values"]["status"], "skipped");

    // A WhatsApp change needs the number it is about.
    let (s, r) = w
        .post(
            "/preferences",
            json!({ "email": "ravi@acme.com", "channel": "whatsapp", "category": "marketing", "subscribed": false }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r["fields"]["phone"].is_string(), "{r}");
    w.h.drop().await;
}

#[tokio::test]
async fn records_preference_changes_and_reports_them() {
    let (w, _, _) = world().await;
    let (s, r) = w
        .post("/preferences", json!({ "email": "Ravi@Acme.com", "category": "marketing", "subscribed": false, "reason": "too-many", "ref": " campaign:diwali-2026 ", "origin": "email" }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    assert_eq!(r["values"]["email"], "ravi@acme.com");
    assert_eq!(r["values"]["ref"], "campaign:diwali-2026");
    assert_eq!(r["values"]["reason"], "too-many");
    // A mangled ref is dropped, not refused; a reason goes only with an opt-out.
    let (s, r) = w
        .post("/preferences", json!({ "email": "ravi@acme.com", "category": "service", "subscribed": true, "reason": "privacy", "ref": "javascript:alert(1)" }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    assert!(r["values"]["ref"].is_null() && r["values"]["reason"].is_null());
    assert_eq!(r["values"]["origin"], "portal");
    // Mail sent whatever the preference says cannot be switched off; staff-only mail is no choice at all.
    let (s, r) = w
        .post(
            "/preferences",
            json!({ "email": "ravi@acme.com", "category": "billing", "subscribed": false }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r["fields"]["category"]
            .as_str()
            .unwrap()
            .contains("cannot be switched off")
    );
    let (s, _) = w
        .post(
            "/preferences",
            json!({ "email": "ravi@acme.com", "category": "internal", "subscribed": true }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, r) = w
        .post(
            "/preferences",
            json!({ "email": "not an address", "category": "marketing" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r["fields"]["email"].is_string());

    let (_, s) = w.get("/preferences/summary?days=30").await;
    assert_eq!(
        (
            s["people_opted_out"].as_i64(),
            s["opt_outs"].as_i64(),
            s["opt_ins"].as_i64()
        ),
        (Some(1), Some(1), Some(1))
    );
    let (_, p) = w.get("/preferences/person?email=RAVI@acme.com").await;
    let cat = |c: &str| {
        p["categories"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["category"] == c)
            .unwrap()
            .clone()
    };
    assert_eq!(cat("marketing")["subscribed"], false);
    assert_eq!(cat("service")["subscribed"], true);
    assert_eq!(cat("billing")["optional"], false);
    assert_eq!(p["history"].as_array().unwrap().len(), 2);
    assert_eq!(
        p["history"][0]["values"]["category"], "service",
        "newest first"
    );
    let (s, _) = w.get("/preferences/person").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn otp_analytics_over_a_window() {
    let (w, _, _) = world().await;
    for (at, verified, retries) in [
        ("2026-12-10T05:00:00Z", true, 0),
        ("2026-12-10T06:00:00Z", false, 2),
        ("2026-12-12T07:00:00Z", true, 1),
    ] {
        w.seed("otp-logs", json!({ "identifier": "+91 98765 43210", "channel": "sms", "status": if verified { "verified" } else { "sent" }, "verified": verified, "retries": retries, "smsCount": 1, "requestedAt": at }))
            .await;
    }
    let (s, a) = w
        .get("/otp/analytics?start=2026-12-10&end=2026-12-12&today=2026-12-12")
        .await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(a["days"].as_array().unwrap().len(), 3);
    assert_eq!(a["total"]["total"], 3);
    assert_eq!(a["total"]["verified"], 2);
    assert_eq!(a["total"]["retries"], 3.0);
    assert_eq!(a["verify_rate"], 67);
    let (s, e) = w
        .get("/otp/analytics?start=2026-12-12&end=2026-12-10&today=2026-12-12")
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["start"].is_string());
    let (s, e) = w
        .get("/otp/analytics?start=2026-12-10&end=2026-12-13&today=2026-12-12")
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["end"].is_string());
    w.h.drop().await;
}

#[tokio::test]
async fn calls_dashboard_by_carrier_with_ai_latency() {
    let (w, _, _) = world().await;
    let a = w
        .seed("calls", json!({ "contact": "Asha", "provider": "Vobiz", "status": "completed", "mode": "ai", "durationSeconds": 60, "cost": 1.5 }))
        .await;
    w.seed(
        "calls",
        json!({ "contact": "Ravi", "provider": "Vobiz", "status": "busy", "mode": "portal" }),
    )
    .await;
    w.seed("calls", json!({ "contact": "Meera", "provider": "Vobiz", "status": "completed", "mode": "device", "durationSeconds": 99 }))
        .await;
    for total in [400, 800] {
        w.seed("call-events", json!({ "message": "AI turn", "call": a, "kind": "ai-turn", "level": "info", "sttMs": 100, "totalMs": total }))
            .await;
    }
    w.seed("call-events", json!({ "message": "Placed", "call": a, "kind": "placed", "level": "info", "totalMs": 9999 }))
        .await;
    let (s, r) = w.get("/calls/stats?days=7").await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["days"], 7);
    let v = &r["providers"][0];
    assert_eq!(
        (
            v["provider"].as_str(),
            v["calls"].as_i64(),
            v["answered"].as_i64(),
            v["failed"].as_i64(),
            v["ai_calls"].as_i64()
        ),
        (Some("Vobiz"), Some(2), Some(1), Some(1), Some(1))
    );
    assert_eq!(v["avg_cost_per_call"], 1.5);
    assert_eq!(r["aiLatency"]["turns"], 2);
    assert_eq!(r["aiLatency"]["avg_total_ms"], 600.0);
    assert_eq!(r["aiLatency"]["p95_total_ms"], 800.0);
    w.h.drop().await;
}

#[tokio::test]
async fn slack_summary_counts_the_log() {
    let (w, _, _) = world().await;
    for (status, origin) in [
        ("sent", "support"),
        ("failed", "support"),
        ("queued", "finance"),
    ] {
        w.seed("slack-messages", json!({ "title": "Alert", "channel": "#support", "text": "New ticket", "status": status, "origin": origin }))
            .await;
    }
    let (s, r) = w.get("/slack/summary").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            r["total"].as_i64(),
            r["sent"].as_i64(),
            r["failed"].as_i64(),
            r["waiting"].as_i64()
        ),
        (Some(3), Some(1), Some(1), Some(1))
    );
    assert_eq!(r["by_origin"][0], json!({ "key": "support", "count": 2 }));
    w.h.drop().await;
}

/// A WhatsApp template of a CRM broadcast or of an AI flow reaches the outbox with its language, values and picture.
#[tokio::test]
async fn whatsapp_templates_of_other_portals_keep_their_parts() {
    let (w, _, _) = world().await;
    let send = async |source: &str, module: &str, id: &str, values: Value| {
        w.h.send(portal_engine::events::Envelope::new(
            &format!("{source}.{module}.created"),
            source,
            ORG,
            "asha@acme.com",
            0,
            json!({ "id": id, "title": "x", "values": values }),
        ))
        .await;
        w.messages()
            .await
            .into_iter()
            .find(|m| m["source"] == format!("{source}.{module}:{id}"))
            .expect("the message is logged")
    };
    let b = send("crm", "broadcast-messages", "b2", json!({ "recipient": "919876500000", "channel": "whatsapp", "body": "Hi Asha", "template": "diwali", "templateLanguage": "en", "variables": "[\"Asha\"]", "mediaUrl": "https://acme.com/a.png", "status": "queued" })).await;
    let v = &b["values"];
    assert_eq!(v["template"], "diwali");
    assert_eq!(v["templateLanguage"], "en");
    assert_eq!(v["variables"], "[\"Asha\"]");
    assert_eq!(v["mediaUrl"], "https://acme.com/a.png");
    assert_eq!(v["origin"], "campaign");
    let f = send("ai", "flow-messages", "f1", json!({ "recipient": "919876500000", "body": "Asha\n1042", "template": "order_update", "templateLanguage": "en_US", "mediaUrl": "https://acme.com/b.pdf", "status": "queued", "run": "r1", "flow": "fl" })).await;
    let v = &f["values"];
    assert_eq!(
        (
            v["channel"].as_str(),
            v["category"].as_str(),
            v["origin"].as_str()
        ),
        (Some("whatsapp"), Some("service"), Some("automation"))
    );
    assert_eq!(v["template"], "order_update");
    assert_eq!(v["templateLanguage"], "en_US");
    assert_eq!(v["mediaUrl"], "https://acme.com/b.pdf");
    // Free text and a message that was already handled are taken as they are.
    let t = send(
        "ai",
        "flow-messages",
        "f2",
        json!({ "recipient": "919876500000", "body": "Thanks!", "status": "queued" }),
    )
    .await;
    assert!(t["values"]["template"].is_null() && t["values"]["body"] == "Thanks!");
    // A broadcast of one shape for every channel: the WhatsApp parts are left out of an email.
    let e = send("crm", "broadcast-messages", "b3", json!({ "recipient": "asha@acme.com", "channel": "email", "subject": "Hi", "body": "Hi Asha", "templateLanguage": "en", "mediaUrl": "https://acme.com/a.png", "status": "queued" })).await;
    assert!(e["values"]["templateLanguage"].is_null() && e["values"]["mediaUrl"].is_null());
    assert_eq!(e["values"]["channel"], "email");
    w.h.send(portal_engine::events::Envelope::new(
        "ai.flow-messages.created",
        "ai",
        ORG,
        "asha@acme.com",
        0,
        json!({ "id": "f3", "title": "x", "values": { "recipient": "919876500000", "body": "No", "status": "failed" } }),
    ))
    .await;
    assert!(
        w.messages()
            .await
            .iter()
            .all(|m| m["source"] != "ai.flow-messages:f3")
    );
    w.h.drop().await;
}
