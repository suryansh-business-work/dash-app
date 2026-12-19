//! What Communications asks about the WhatsApp connections, and templates written at each provider, against MongoDB and
//! local stand-ins for the providers.

use crate::asks_tests::{answered, please};
use crate::dispatch;
use crate::inbound_tests::{harness, sent};
use crate::mock_tests::{Replies, Reply, Seen, answer, conn, mock_live, ok};
use crate::routes_tests::add;
use crate::store;
use crate::template_new::{self, New};
use mongodb::bson::{DateTime, doc};
use portal_engine::records::Actor;
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const LIST: &str = "/v27.0/900/message_templates";
const PROJECT: &str = "/project-apis/v1/project/p1";

struct Desk {
    h: Harness,
    seen: Arc<Mutex<Vec<Seen>>>,
    replies: Replies,
    asked: Mutex<u32>,
}

impl Desk {
    async fn new(replies: Vec<(&'static str, Reply)>) -> Self {
        let (ctx, seen, replies) = mock_live(replies).await;
        let h = harness(ctx).await;
        Self {
            h,
            seen,
            replies,
            asked: Mutex::new(0),
        }
    }

    async fn ask_as(&self, org: &str, what: &str, args: Value) -> Value {
        let id = {
            let mut n = self.asked.lock().unwrap();
            *n += 1;
            format!("w{n}")
        };
        let kind = format!("whatsapp.{what}");
        self.h.send(please(&id, org, &kind, &args)).await;
        answered(&self.h, org, &id).await
    }

    async fn ask(&self, what: &str, args: Value) -> Value {
        let v = self.ask_as("demo", what, args).await;
        assert_eq!(v["status"], "completed", "{v}");
        v["data"].clone()
    }

    async fn refused(&self, what: &str, args: Value) -> String {
        let v = self.ask_as("demo", what, args).await;
        assert_eq!(v["status"], "failed", "{v}");
        v["error"].as_str().unwrap().to_owned()
    }

    fn calls(&self, method: &str, path: &str) -> Vec<Seen> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .filter(|s| s.method == method && s.path == path)
            .cloned()
            .collect()
    }

    async fn set(&self, id: &str, set: mongodb::bson::Document) {
        store::coll(&self.h.records.db)
            .update_one(doc! { "_id": id }, doc! { "$set": set })
            .await
            .unwrap();
    }

    async fn meta(&self) -> String {
        let keys = json!({ "access_token": "EAAG", "phone_number_id": "77", "business_account_id": "900" });
        add(&self.h, "meta-whatsapp", "Main", keys).await
    }

    async fn aisensy(&self) -> String {
        let keys = json!({ "api_key": "campaignkey", "campaign_name": "hello", "project_id": "p1", "project_key": "projectkey" });
        add(&self.h, "aisensy", "Shop", keys).await
    }
}

fn order(more: Value) -> Value {
    let mut v = json!({ "name": "order_update", "language": "en", "category": "utility", "header": "none",
        "body": "Hi {{1}}, order {{2}} left.", "samples": ["Asha", " 1042 "], "footer": "Thank you", "buttons": [] });
    v.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    v
}

fn lines(v: &Value) -> Vec<String> {
    let all = v.as_array().unwrap().iter();
    all.map(|l| {
        format!(
            "{}:{}",
            l["id"].as_str().unwrap(),
            l["state"].as_str().unwrap()
        )
    })
    .collect()
}

#[tokio::test]
async fn tells_of_the_connections_without_a_key() {
    let d = Desk::new(vec![]).await;
    let (meta, shop) = (d.meta().await, d.aisensy().await);
    let wati = add(
        &d.h,
        "wati",
        "Desk",
        json!({ "api_host": "https://w.example", "api_token": "watikey" }),
    )
    .await;
    let hidden = d.meta().await;
    d.set(&hidden, doc! { "portals": ["marketing"] }).await;
    d.set(&shop, doc! { "status": "error", "statusMessage": "The key is wrong", "portals": ["communications"],
        "balance": { "amount": 4.5, "currency": "INR", "low": true, "at": DateTime::now() } }).await;
    d.set(&wati, doc! { "active": false }).await;
    let before = d.seen.lock().unwrap().len();
    let v = d.ask("accounts", json!({})).await;
    assert_eq!(
        d.seen.lock().unwrap().len(),
        before,
        "no provider was asked"
    );
    let of = |id: &str| {
        let all = v["items"].as_array().unwrap();
        all.iter()
            .find(|a| a["id"] == id)
            .cloned()
            .unwrap_or_default()
    };
    assert_eq!(v["items"].as_array().unwrap().len(), 3, "{v}");
    assert_eq!(of(&hidden), Value::Null);
    let m = of(&meta);
    assert_eq!(
        (&m["works"], &m["balance"], &m["templates"]["writes"]),
        (&json!(true), &Value::Null, &json!(""))
    );
    assert_eq!(
        m["tells"],
        json!({ "number": true, "balance": false, "status": false })
    );
    let s = of(&shop);
    assert_eq!(
        (
            &s["works"],
            &s["problem"],
            &s["balance"]["amount"],
            &s["balance"]["low"]
        ),
        (
            &json!(false),
            &json!("The key is wrong"),
            &json!(4.5),
            &json!(true)
        )
    );
    let w = of(&wati);
    assert!(w["problem"].as_str().unwrap().contains("switched off"));
    assert!(
        w["templates"]["writes"]
            .as_str()
            .unwrap()
            .contains("own dashboard")
    );
    let all = v.to_string();
    for key in ["EAAG", "campaignkey", "projectkey", "watikey"] {
        assert!(!all.contains(key), "{key}");
    }
    // Another organization has none, and cannot name one of this.
    let none = d.ask_as("other", "accounts", json!({})).await;
    assert_eq!(none["data"]["items"], json!([]));
    for what in [
        "look",
        "reconcile",
        "read-templates",
        "create-template",
        "delete-template",
    ] {
        let args = order(json!({ "connection": meta, "templateId": "1" }));
        let no = d.ask_as("other", what, args).await;
        assert!(
            no["error"]
                .as_str()
                .unwrap()
                .contains("no longer in Integrations"),
            "{what}: {no}"
        );
    }
    assert_eq!(d.seen.lock().unwrap().len(), before);
    assert!(
        d.refused("dance", json!({}))
            .await
            .contains("does not know")
    );
    d.h.drop().await;
}

#[tokio::test]
async fn looks_at_the_number_the_credit_and_the_rest() {
    let shop = json!({ "wa_display_name": "Shop", "wa_number": "919800000001", "status": "CONNECTED", "wa_quality_rating": "YELLOW",
        "wa_messaging_tier": "TIER_10K", "credit": 250_000, "billing_currency": "INR" });
    let d = Desk::new(vec![(PROJECT, ok(json!({ "data": shop })))]).await;
    let id = d.aisensy().await;
    let v = d.ask("look", json!({ "connection": id })).await;
    assert_eq!(
        lines(&v["number"]),
        ["name:info", "status:ok", "quality:warn", "limit:ok"],
        "{v}"
    );
    assert_eq!(v["account"]["balance"]["amount"], 2.5);
    let checks = lines(&v["checks"]);
    assert!(checks.contains(&"on:ok".to_owned()), "{checks:?}");
    assert!(checks.iter().any(|c| c.starts_with("address:")));
    assert!(!checks.iter().any(|c| c.starts_with("balance")));
    // The provider does not answer: both are said, the rest is still there.
    answer(
        &d.replies,
        PROJECT,
        (401, json!({ "message": "Wrong password" }), vec![]),
    );
    let v = d.ask("look", json!({ "connection": id })).await;
    assert_eq!(lines(&v["number"]), ["number:bad"]);
    assert!(lines(&v["checks"]).contains(&"credit:warn".to_owned()));
    assert!(v.to_string().contains("Wrong password"));
    // One that does not tell.
    let keys = json!({ "api_host": "https://w.example", "api_token": "k" });
    let wati = add(&d.h, "wati", "Desk", keys).await;
    let v = d.ask("look", json!({ "connection": wati })).await;
    assert_eq!(lines(&v["number"]), ["number:info"]);
    assert!(
        d.refused("reconcile", json!({ "connection": wati }))
            .await
            .contains("only reports by itself")
    );
    d.h.drop().await;
}

#[tokio::test]
async fn writes_a_template_at_meta_once_and_deletes_one_language() {
    let made = json!({ "id": "T9", "status": "PENDING", "category": "UTILITY", "data": [
        { "id": "T9", "name": "order_update", "language": "en", "status": "PENDING", "category": "UTILITY",
            "components": [{ "type": "BODY", "text": "Hi {{1}}, order {{2}} left." }] }] });
    let d = Desk::new(vec![(LIST, ok(made))]).await;
    let id = d.meta().await;
    let buttons = json!([{ "text": "Open", "kind": "url", "value": "https://x.example/o" }, { "text": "Thanks", "kind": "reply", "value": "" },
        { "text": "Call", "kind": "phone", "value": "+911234567890" }]);
    let args = order(
        json!({ "connection": id, "header": "text", "headerText": "Your order", "buttons": buttons }),
    );
    let v = d.ask("create-template", args.clone()).await;
    assert_eq!(
        v,
        json!({ "templateId": "T9", "reason": "", "status": "pending" })
    );
    let posts = d.calls("POST", LIST);
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].auth, "Bearer EAAG");
    let body = posts[0].json();
    assert_eq!(
        (&body["name"], &body["language"], &body["category"]),
        (&json!("order_update"), &json!("en"), &json!("UTILITY"))
    );
    assert_eq!(
        body["components"],
        json!([
            { "type": "HEADER", "format": "TEXT", "text": "Your order" },
            { "type": "BODY", "text": "Hi {{1}}, order {{2}} left.", "example": { "body_text": [["Asha", "1042"]] } },
            { "type": "FOOTER", "text": "Thank you" },
            { "type": "BUTTONS", "buttons": [{ "type": "QUICK_REPLY", "text": "Thanks" },
                { "type": "URL", "text": "Open", "url": "https://x.example/o" },
                { "type": "PHONE_NUMBER", "text": "Call", "phone_number": "+911234567890" }] },
        ])
    );
    // The list was read again, so the portals hear of it.
    let told = sent(&d.h, "integrations.templates.created").await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["data"]["values"]["status"], "pending");

    // WhatsApp writes the text of a code itself.
    let code = order(
        json!({ "connection": id, "category": "authentication", "body": "{{1}} is your code", "samples": ["1234"] }),
    );
    d.ask("create-template", code).await;
    let body = d.calls("POST", LIST)[1].json();
    assert_eq!(body["components"][1]["buttons"][0]["otp_type"], "COPY_CODE");
    assert_eq!(
        body["components"][0],
        json!({ "type": "BODY", "add_security_recommendation": true })
    );

    let gone = json!({ "connection": id, "name": "order_update", "templateId": "T9" });
    answer(&d.replies, LIST, ok(json!({ "success": true, "data": [] })));
    assert_eq!(
        d.ask("delete-template", gone.clone()).await["deleted"],
        true
    );
    assert_eq!(
        d.calls("DELETE", LIST)[0].query,
        "hsm_id=T9&name=order_update"
    );
    assert_eq!(sent(&d.h, "integrations.templates.deleted").await.len(), 1);
    assert_eq!(
        d.ask("read-templates", json!({ "connection": id })).await,
        json!({ "count": 0, "busy": false })
    );

    // What Meta says no to, and what is wrong before anybody is asked.
    let no = (
        400,
        json!({ "error": { "message": "Content in this language already exists" } }),
        vec![],
    );
    answer(&d.replies, LIST, no);
    assert!(
        d.refused("create-template", args)
            .await
            .contains("already exists")
    );
    assert!(
        d.refused("delete-template", gone)
            .await
            .contains("already exists")
    );
    let asked = d.seen.lock().unwrap().len();
    for (wrong, why) in [
        (json!({ "name": "Order Update" }), "small letters"),
        (json!({ "language": "" }), "language"),
        (json!({ "category": "service" }), "utility"),
        (json!({ "body": "" }), "Write the message"),
        (json!({ "samples": ["Asha"] }), "sample"),
        (json!({ "samples": ["Asha", " "] }), "sample"),
    ] {
        let mut args = order(json!({ "connection": id }));
        args.as_object_mut()
            .unwrap()
            .extend(wrong.as_object().unwrap().clone());
        let said = d.refused("create-template", args).await;
        assert!(said.contains(why), "{why}: {said}");
    }
    for wrong in [
        json!({ "connection": id, "name": "a", "templateId": "../1" }),
        json!({ "connection": id, "name": "A", "templateId": "1" }),
    ] {
        assert!(
            d.refused("delete-template", wrong)
                .await
                .contains("Choose a template")
        );
    }
    assert_eq!(d.seen.lock().unwrap().len(), asked);
    // A connection that does not work writes nothing.
    d.set(&id, doc! { "status": "error", "statusMessage": "Expired" })
        .await;
    let args = order(json!({ "connection": id }));
    assert!(
        d.refused("create-template", args)
            .await
            .contains("not working")
    );
    d.h.drop().await;
}

#[tokio::test]
async fn the_file_of_a_header_goes_to_meta_first() {
    let file = |status: u16, mime: &'static str| -> Reply {
        (status, json!("PICTURE"), vec![("content-type", mime)])
    };
    let (ctx, seen, replies) = mock_live(vec![
        ("/a.png", file(200, "image/png")),
        ("/v27.0/app", ok(json!({ "id": "555" }))),
        ("/v27.0/555/uploads", ok(json!({ "id": "upload:s1" }))),
        ("/v27.0/upload:s1", ok(json!({ "h": "4::handle" }))),
        (LIST, ok(json!({ "id": "T1", "status": "APPROVED" }))),
    ])
    .await;
    let c = conn(
        "meta-whatsapp",
        json!({ "business_account_id": "900" }),
        json!({ "access_token": "EAAG" }),
    );
    let new = New::read(&order(
        json!({ "header": "image", "mediaUrl": "https://files.example/a.png" }),
    ))
    .unwrap();
    let v = template_new::create(&ctx, &c, &new).await.unwrap();
    assert_eq!(v["status"], "approved");
    {
        let seen = seen.lock().unwrap();
        let of = |p: &str| seen.iter().find(|s| s.path == p).unwrap().clone();
        assert_eq!(
            of("/v27.0/555/uploads").query,
            "file_length=7&file_type=image%2Fpng"
        );
        let up = of("/v27.0/upload:s1");
        assert_eq!(
            (up.auth.as_str(), up.body.as_str(), up.header("file_offset")),
            ("OAuth EAAG", "PICTURE", "0")
        );
        assert_eq!(
            of(LIST).json()["components"][0],
            json!({ "type": "HEADER", "format": "IMAGE", "example": { "header_handle": ["4::handle"] } })
        );
        assert_eq!(of("/a.png").auth, "", "the key goes to Meta only");
    }
    let plain = New::read(&order(
        json!({ "header": "image", "mediaUrl": "http://files.example/a.png" }),
    ))
    .unwrap();
    let why = template_new::create(&ctx, &c, &plain).await.unwrap_err();
    assert!(why.contains("https://"), "{why}");
    for (path, reply, why) in [
        ("/v27.0/upload:s1", ok(json!({})), "did not keep"),
        (
            "/v27.0/555/uploads",
            ok(json!({ "id": "x" })),
            "did not open",
        ),
        ("/v27.0/app", ok(json!({ "id": "../me" })), "which app"),
        ("/a.png", file(200, "text/html"), "JPEG or PNG"),
        ("/a.png", file(404, "image/png"), "could not be read (404"),
    ] {
        answer(&replies, path, reply);
        let said = template_new::create(&ctx, &c, &new).await.unwrap_err();
        assert!(said.contains(why), "{why}: {said}");
    }
}

#[tokio::test]
async fn aisensy_and_gupshup_take_their_own_shape() {
    let (ctx, seen, replies) = mock_live(vec![
        (
            "/project-apis/v1/project/p1/wa_template/",
            ok(json!({ "_id": "a1" })),
        ),
        (
            "/project-apis/v1/project/p1/wa_template/a1",
            ok(json!({ "success": true })),
        ),
        (
            "/wa/app/app1/template",
            ok(
                json!({ "status": "success", "template": { "id": "g1", "status": "REJECTED", "reason": "NONE" } }),
            ),
        ),
        (
            "/wa/app/app1/template/order_update",
            ok(json!({ "status": "success" })),
        ),
    ])
    .await;
    let last = || seen.lock().unwrap().last().unwrap().clone();
    let a = conn(
        "aisensy",
        json!({ "project_id": "p1" }),
        json!({ "project_key": "pk" }),
    );
    let new = |more: Value| New::read(&order(more)).unwrap();
    let v = template_new::create(
        &ctx,
        &a,
        &new(json!({ "header": "text", "headerText": "News" })),
    )
    .await
    .unwrap();
    assert_eq!(
        (&v["templateId"], &v["status"]),
        (&json!("a1"), &json!("pending"))
    );
    let (body, key) = (
        last().json(),
        last().header("x-aisensy-project-api-pwd").to_owned(),
    );
    assert_eq!(key, "pk");
    assert_eq!(
        body,
        json!({ "label": "order_update", "name": "order_update", "category": "UTILITY", "language": "en", "type": "TEXT",
        "text": "Hi {{1}}, order {{2}} left.", "sample_text": "Hi [Asha], order [1042] left.", "header_text": "News", "header_type": "TEXT",
        "footer_text": "Thank you" })
    );
    template_new::create(
        &ctx,
        &a,
        &new(json!({ "header": "document", "footer": "" })),
    )
    .await
    .unwrap();
    assert_eq!(
        (&last().json()["type"], &last().json()["header_type"]),
        (&json!("FILE"), &json!("FILE"))
    );
    template_new::delete(&ctx, &a, "order_update", "a1")
        .await
        .unwrap();
    assert_eq!(last().method, "DELETE");

    let g = conn(
        "gupshup",
        json!({ "app_id": "app1" }),
        json!({ "api_key": "gk" }),
    );
    let reply = json!([{ "text": "Yes", "kind": "reply", "value": "" }]);
    let v = template_new::create(
        &ctx,
        &g,
        &new(json!({ "header": "text", "headerText": "News", "buttons": reply })),
    )
    .await
    .unwrap();
    assert_eq!(
        (&v["status"], &v["reason"]),
        (&json!("rejected"), &json!(""))
    );
    let form = last().body;
    for part in [
        "elementName=order_update",
        "example=Hi+%5BAsha%5D",
        "header=News",
        "QUICK_REPLY",
        "footer=Thank",
    ] {
        assert!(form.contains(part), "{part}: {form}");
    }
    template_new::delete(&ctx, &g, "order_update", "g1")
        .await
        .unwrap();
    assert_eq!(
        (last().method.as_str(), last().header("apikey")),
        ("DELETE", "gk")
    );

    let count = seen.lock().unwrap().len();
    let code = new(
        json!({ "category": "authentication", "body": "{{1}} is your code", "samples": ["1234"] }),
    );
    for (c, t, why) in [
        (&a, code, "shape of its own"),
        (&a, new(json!({ "buttons": reply })), "without buttons"),
        (
            &g,
            new(json!({ "header": "video", "mediaUrl": "https://x.example/a.mp4" })),
            "own dashboard",
        ),
    ] {
        let said = template_new::create(&ctx, c, &t).await.unwrap_err();
        assert!(said.contains(why), "{said}");
    }
    assert_eq!(seen.lock().unwrap().len(), count);
    // A no with a 200.
    answer(
        &replies,
        "/wa/app/app1/template",
        ok(json!({ "status": "error", "message": "Template already exists" })),
    );
    let said = template_new::create(&ctx, &g, &new(json!({}))).await;
    assert_eq!(said.unwrap_err(), "Template already exists");
    let bare = conn("aisensy", json!({}), json!({}));
    assert!(template_new::missing(&bare).contains("project id"));
}

#[tokio::test]
async fn asks_aisensy_what_became_of_messages() {
    let now = DateTime::now().timestamp_millis();
    let iso = |ago: i64| {
        DateTime::from_millis(now - ago * 60_000)
            .try_to_rfc3339_string()
            .unwrap()
    };
    let path = "/project-apis/v1/project/p1/campaign/audience/c1";
    let who = |number: &str, ago: i64| json!({ "userNumber": number, "sentAt": iso(ago), "deliveredAt": iso(ago), "readAt": iso(ago), "reason": "Not on WhatsApp" });
    let d = Desk::new(vec![
        (
            "/project-apis/v1/project/p1/campaigns",
            ok(
                json!({ "data": [{ "_id": "c1", "name": "order_update" }, { "_id": "c2/..", "name": "evil" }] }),
            ),
        ),
        // The stand-in gives everyone for every outcome, so the strongest news stays.
        (
            path,
            ok(json!({ "data": [who("919800000001", 180), who("919800000002", 900)] })),
        ),
    ])
    .await;
    let id = d.aisensy().await;
    let log = async |reference: &str, to: &str, template: &str, org: &str| {
        let values = json!({ "summary": "x", "channel": "whatsapp", "status": "sent", "connectionId": id, "recipient": to,
            "reference": reference, "template": template, "sentAt": iso(180) });
        d.h.records
            .create(
                org,
                dispatch::MODULE,
                values.as_object().unwrap(),
                None,
                &Actor::person("integrations@events"),
            )
            .await
            .unwrap();
    };
    log("m1", "+91 98000 00001", "order_update", "demo").await;
    log("m2", "+91 98000 00002", "order_update", "demo").await;
    log("m3", "+91 98000 00003", "evil", "demo").await;
    log("m4", "+91 98000 00001", "", "demo").await;
    log("m9", "+91 98000 00001", "order_update", "other").await;
    let v = d.ask("reconcile", json!({ "connection": id })).await;
    assert_eq!(v, json!({ "asked": 2, "news": 1 }));
    assert_eq!(
        d.calls("GET", path).len(),
        4,
        "once for every outcome, for all messages of the campaign"
    );
    let status = async |reference: &str| {
        let row =
            d.h.records
                .coll(dispatch::MODULE)
                .find_one(doc! { "values.reference": reference })
                .await
                .unwrap()
                .unwrap();
        row.get_document("values")
            .unwrap()
            .get_str("status")
            .unwrap()
            .to_owned()
    };
    assert_eq!(status("m1").await, "read");
    assert_eq!(status("m2").await, "sent", "another send to that number");
    assert_eq!(
        status("m9").await,
        "sent",
        "another organization's is not touched"
    );
    // Nothing new the second time.
    let v = d.ask("reconcile", json!({ "connection": id })).await;
    assert_eq!(v["news"], 0);
    answer(
        &d.replies,
        "/project-apis/v1/project/p1/campaigns",
        (401, json!({ "message": "Wrong password" }), vec![]),
    );
    assert!(
        d.refused("reconcile", json!({ "connection": id }))
            .await
            .contains("Wrong password")
    );
    d.h.drop().await;
}
