//! The WhatsApp connections, templates sent for approval and scenarios, end to end against MongoDB; Integrations is
//! played by the test.

use crate::desk_tests::id;
use crate::slack_tests::reply;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::testing::{member_event, org_event, said, sso};
use serde_json::{Value, json};

fn of_integrations(kind: &str, org: &str, id: &str, values: Value) -> Envelope {
    let data = json!({ "id": id, "title": "x", "values": values, "changed": [], "source": null });
    Envelope::new(kind, "integrations", org, "integrations@events", 1, data)
}

fn at_provider(name: &str, status: &str, more: Value) -> Value {
    let mut v = json!({ "name": name, "templateId": "T1", "language": "en", "category": "utility", "status": status, "reason": "",
        "header": "none", "body": "Hi {{1}}, order {{2}} left.", "footer": "Bye", "variables": 2, "connection": "c1", "connectionName": "Main",
        "provider": "WhatsApp Cloud API (Meta)" });
    v.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    v
}

impl World {
    async fn provider_says(&self, kind: &str, id: &str, values: Value) {
        let kind = format!("integrations.templates.{kind}");
        self.h.send(of_integrations(&kind, ORG, id, values)).await;
    }

    async fn approved(&self) -> String {
        self.provider_says(
            "created",
            "t1",
            at_provider("order_update", "approved", json!({})),
        )
        .await;
        let (_, v) = self.get("/whatsapp/catalogue").await;
        id(&v["items"][0])
    }

    async fn own_template(&self, more: Value) -> String {
        let mut v = json!({ "name": "order_update", "channel": "whatsapp", "category": "service", "language": "en", "header": "none",
            "body": "Hi {{1}}, order {{2}} left.", "variables": "[{\"key\":\"1\",\"sample\":\"Asha\"},{\"key\":\"2\",\"sample\":\"1042\"}]",
            "buttons": "[{\"text\":\"Open\",\"kind\":\"url\",\"value\":\"https://x.example\"}]", "status": "draft", "active": true });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.seed("templates", v).await
    }

    async fn values(&self, module: &str, id: &str) -> Value {
        self.get(&format!("/m/{module}/{id}")).await.1["values"].clone()
    }

    async fn happens(&self, kind: &str, record: &str, changed: Value, values: Value) {
        let source = kind.split('.').next().unwrap();
        let data = json!({ "id": record, "title": "x", "values": values, "changed": changed, "source": null });
        let ev = Envelope::new(kind, source, ORG, "boss@acme.com", 0, data);
        self.h.send(ev).await;
    }
}

#[tokio::test]
async fn shows_the_connections_and_asks_their_provider() {
    let (w, _, _) = world().await;
    let items = json!({ "items": [{ "id": "c1", "name": "Main" }] });
    let ((s, v), asked) = tokio::join!(
        w.get("/whatsapp/accounts"),
        reply(&w, ORG, Ok(items.clone()))
    );
    assert_eq!((s, &v), (StatusCode::OK, &items));
    assert_eq!(asked["kind"], "whatsapp.accounts");
    for (action, kind) in [
        ("look", "whatsapp.look"),
        ("reconcile", "whatsapp.reconcile"),
        ("templates", "whatsapp.read-templates"),
    ] {
        let path = format!("/whatsapp/accounts/c1/{action}");
        // Who does not manage the organization only looks.
        let (s, _) = w.post(&path, json!({})).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        let ((s, v), asked) = tokio::join!(
            w.boss(Method::POST, &path, Some(json!({}))),
            reply(&w, ORG, Ok(json!({ "done": action })))
        );
        assert_eq!((s, &v["done"]), (StatusCode::OK, &json!(action)));
        assert_eq!(
            (&asked["kind"], &asked["args"]),
            (&json!(kind), &json!({ "connection": "c1" }))
        );
    }
    let (s, _) = w
        .boss(Method::POST, "/whatsapp/accounts/c1/dance", Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let ((s, v), _) = tokio::join!(
        w.boss(
            Method::POST,
            "/whatsapp/accounts/c1/reconcile",
            Some(json!({}))
        ),
        reply(&w, ORG, Err("It only reports by itself."))
    );
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "It only reports by itself.");
    w.h.drop().await;
}

#[tokio::test]
async fn a_template_goes_for_approval_and_follows_whatsapp() {
    let (w, _, welcome) = world().await;
    let t = w.own_template(json!({})).await;
    let path = format!("/whatsapp/templates/{t}/submit");
    let body = json!({ "connection": "c1" });
    let (s, _) = w.post(&path, body.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let send = || w.boss(Method::POST, &path, Some(body.clone()));
    // Refused by the provider: it stays a draft.
    let ((s, v), _) = tokio::join!(send(), reply(&w, ORG, Err("The name is taken")));
    assert_eq!(
        (s, &v["error"]),
        (StatusCode::BAD_REQUEST, &json!("The name is taken"))
    );
    assert_eq!(w.values("templates", &t).await["status"], "draft");
    let made = json!({ "templateId": "T1", "status": "pending", "reason": "" });
    let ((s, v), asked) = tokio::join!(send(), reply(&w, ORG, Ok(made)));
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["values"]["status"], &v["values"]["submittedTo"]),
        (&json!("pending-approval"), &json!("c1"))
    );
    assert!(v["values"]["submittedAt"].is_string());
    assert_eq!(asked["kind"], "whatsapp.create-template");
    assert_eq!(
        asked["args"],
        json!({ "connection": "c1", "name": "order_update", "language": "en", "category": "utility", "header": "none", "headerText": "",
            "mediaUrl": "", "body": "Hi {{1}}, order {{2}} left.", "samples": ["Asha", "1042"], "footer": "",
            "buttons": [{ "text": "Open", "kind": "url", "value": "https://x.example" }] })
    );

    // What WhatsApp decides arrives by itself; other connections, languages and senders are not this template's.
    let said = |status: &str, more: Value| at_provider("order_update", status, more);
    w.provider_says(
        "created",
        "t2",
        said("approved", json!({ "connection": "c2" })),
    )
    .await;
    w.provider_says(
        "created",
        "t3",
        said("approved", json!({ "language": "hi" })),
    )
    .await;
    let mut forged = of_integrations(
        "integrations.templates.updated",
        ORG,
        "t1",
        said("approved", json!({})),
    );
    forged.source = "marketing".into();
    w.h.send(forged).await;
    w.h.send(of_integrations(
        "integrations.templates.updated",
        "globex",
        "t1",
        said("approved", json!({})),
    ))
    .await;
    assert_eq!(
        w.values("templates", &t).await["status"],
        "pending-approval"
    );
    w.provider_says("created", "t1", said("pending", json!({})))
        .await;
    w.provider_says(
        "updated",
        "t1",
        said("rejected", json!({ "reason": "Promotional" })),
    )
    .await;
    let v = w.values("templates", &t).await;
    assert_eq!(
        (&v["status"], &v["approvalNote"]),
        (&json!("rejected"), &json!("Promotional"))
    );
    w.provider_says("updated", "t1", said("approved", json!({})))
        .await;
    let v = w.values("templates", &t).await;
    assert_eq!(v["status"], "approved");
    assert!(v["approvalNote"].as_str().unwrap_or_default().is_empty());
    w.provider_says("updated", "t1", said("other", json!({})))
        .await;
    assert_eq!(w.values("templates", &t).await["status"], "approved");
    w.provider_says("deleted", "t1", said("approved", json!({})))
        .await;
    assert_eq!(w.values("templates", &t).await["status"], "draft");

    // What WhatsApp would refuse is said here, and nobody is asked.
    let bad = w
        .own_template(json!({ "name": "bad", "variables": "", "footerNote": "x".repeat(61) }))
        .await;
    let path = format!("/whatsapp/templates/{bad}/submit");
    let (s, v) = w.boss(Method::POST, &path, Some(body.clone())).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        v["fields"]["variables"].is_string() && v["fields"]["footerNote"].is_string(),
        "{v}"
    );
    let path = format!("/whatsapp/templates/{t}/submit");
    let (s, v) = w
        .boss(Method::POST, &path, Some(json!({ "connection": " " })))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["fields"]["connection"].is_string());
    for (one, status) in [
        (welcome.as_str(), StatusCode::UNPROCESSABLE_ENTITY),
        ("none", StatusCode::NOT_FOUND),
    ] {
        let path = format!("/whatsapp/templates/{one}/submit");
        let (s, _) = w.boss(Method::POST, &path, Some(body.clone())).await;
        assert_eq!(s, status);
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_template_is_deleted_at_the_provider() {
    let (w, _, _) = world().await;
    let row = w.approved().await;
    let path = format!("/whatsapp/catalogue/{row}");
    let asha = Some(w.asha.as_str());
    let at = format!("/api/o/{ORG}{path}");
    let (s, _) = w.h.call(Method::DELETE, &at, None, asha).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let ((s, _), _) = tokio::join!(
        w.boss(Method::DELETE, &path, None),
        reply(&w, ORG, Err("Not now"))
    );
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let there = async || {
        let (_, v) = w.get("/whatsapp/catalogue").await;
        v["items"].as_array().unwrap().len()
    };
    assert_eq!(there().await, 1);
    let ((s, _), asked) = tokio::join!(
        w.boss(Method::DELETE, &path, None),
        reply(&w, ORG, Ok(json!({ "deleted": true })))
    );
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        asked["args"],
        json!({ "connection": "c1", "name": "order_update", "templateId": "T1" })
    );
    assert_eq!(there().await, 0);
    // The news of it finds nothing left to do.
    w.provider_says(
        "deleted",
        "t1",
        at_provider("order_update", "approved", json!({})),
    )
    .await;
    let (s, _) = w.boss(Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

fn shipping(template: &str, more: Value) -> Value {
    let mut v = json!({ "name": "Order shipped", "event": "order-shipped", "enabled": true, "template": template,
        "vars": { "1": "{{name}}", "2": "no. {{number}}" }, "audience": "person" });
    v.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    v
}

fn order(more: Value) -> Value {
    let mut v = json!({ "number": "1042", "customerName": "Asha", "phone": "+91 98765 43210", "status": "shipped", "total": 1250 });
    v.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    v
}

#[tokio::test]
async fn a_scenario_writes_once_for_what_happened() {
    let (w, _, _) = world().await;
    let template = w.approved().await;
    const AT: &str = "/whatsapp/scenarios";
    let (s, _) = w.post(AT, shipping(&template, json!({}))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w
        .boss(Method::POST, AT, Some(shipping(&template, json!({}))))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["items"][0]["templateName"], "order_update");
    assert_eq!(v["happenings"].as_array().unwrap().len(), 34);
    let team = shipping(
        &template,
        json!({ "name": "Tell the team", "audience": "team", "numbers": "+91 90000 00001, +91 90000 00002" }),
    );
    w.boss(Method::POST, AT, Some(team)).await;
    let off = shipping(&template, json!({ "name": "Off", "enabled": false }));
    w.boss(Method::POST, AT, Some(off)).await;

    let changed = json!(["status"]);
    for _ in 0..2 {
        w.happens(
            "ecomm.orders.updated",
            "o1",
            changed.clone(),
            order(json!({})),
        )
        .await;
    }
    let all = w.messages().await;
    assert_eq!(all.len(), 3, "{all:?}");
    let to = |n: &str| {
        all.iter()
            .find(|m| m["values"]["recipient"] == n)
            .unwrap()
            .clone()
    };
    let m = to("+91 98765 43210")["values"].clone();
    assert_eq!(
        (&m["channel"], &m["status"], &m["template"], &m["origin"]),
        (
            &json!("whatsapp"),
            &json!("queued"),
            &json!("order_update"),
            &json!("automation")
        )
    );
    assert_eq!(m["body"], "Hi Asha, order no. 1042 left.");
    assert_eq!(m["variables"], "{\"1\":\"Asha\",\"2\":\"no. 1042\"}");
    to("+91 90000 00002");

    // Something else of the order, a trial order, one without a number, another organization: nothing.
    w.happens(
        "ecomm.orders.updated",
        "o1",
        json!(["note"]),
        order(json!({})),
    )
    .await;
    w.happens(
        "ecomm.orders.updated",
        "o2",
        changed.clone(),
        order(json!({ "test": true })),
    )
    .await;
    let globex = json!({ "id": "o1", "title": "x", "values": order(json!({})), "changed": ["status"], "source": null });
    w.h.send(Envelope::new(
        "ecomm.orders.updated",
        "ecomm",
        "globex",
        "eve@globex.com",
        0,
        globex,
    ))
    .await;
    assert_eq!(w.messages().await.len(), 3);
    // One without a name is not sent half empty, and the log says why.
    w.happens(
        "ecomm.orders.updated",
        "o3",
        changed.clone(),
        order(json!({ "customerName": "", "phone": "+91 91111 11111" })),
    )
    .await;
    let all = w.messages().await;
    let m = all
        .iter()
        .find(|m| m["values"]["recipient"] == "+91 91111 11111")
        .unwrap();
    assert_eq!(m["values"]["status"], "failed");
    assert!(
        m["values"]["error"].as_str().unwrap().contains("name"),
        "{m}"
    );
    // So does one whose template is gone.
    w.provider_says(
        "deleted",
        "t1",
        at_provider("order_update", "approved", json!({})),
    )
    .await;
    w.happens(
        "ecomm.orders.updated",
        "o4",
        changed,
        order(json!({ "phone": "+91 92222 22222" })),
    )
    .await;
    let all = w.messages().await;
    let m = all
        .iter()
        .find(|m| m["values"]["recipient"] == "+91 92222 22222")
        .unwrap();
    assert!(
        m["values"]["error"]
            .as_str()
            .unwrap()
            .contains("no longer has this template"),
        "{m}"
    );
    let (_, v) = w.get(AT).await;
    let mine = |name: &str| {
        let items = v["items"].as_array().unwrap();
        items.iter().find(|i| i["name"] == name).unwrap().clone()
    };
    assert_eq!(mine("Order shipped")["sent"], 3);
    assert!(mine("Order shipped")["lastAt"].is_string());
    assert_eq!(
        (&mine("Off")["sent"], &mine("Off")["lastAt"]),
        (&json!(0), &Value::Null)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_refund_reaches_the_number_customers_has_for_the_address() {
    let (w, _, _) = world().await;
    let template = w.approved().await;
    let refund = json!({ "name": "Refund", "event": "refund-paid", "vars": { "1": "{{name}}", "2": "{{number}}" } });
    let (s, v) = w
        .boss(
            Method::POST,
            "/whatsapp/scenarios",
            Some(shipping(&template, refund)),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let all = v["happenings"].as_array().unwrap();
    let by_email = |id: &str| all.iter().find(|h| h["id"] == id).unwrap()["byEmail"].clone();
    assert_eq!(by_email("refund-paid"), true);
    assert_eq!(by_email("order-shipped"), false);

    let customer = |kind: &'static str, values: Value| w.happens(kind, "k1", json!([]), values);
    let paid = |id: &'static str| {
        let v = json!({ "customer": "Asha", "customerEmail": "Asha@x.example", "reference": "RF-1", "status": "refunded" });
        w.happens("finance.refunds.updated", id, json!(["status"]), v)
    };
    let known = json!({ "email": "asha@x.example", "phone": "+91 98765 43210" });
    // Nobody is known by the address yet.
    paid("r1").await;
    assert!(w.messages().await.is_empty());
    customer("customers.customers.created", known.clone()).await;
    paid("r2").await;
    let sent = w.messages().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["values"]["recipient"], "+91 98765 43210");
    // An approved template only exists at the connection it was approved for.
    assert_eq!(sent[0]["values"]["connection"], "c1");

    let mut no_whatsapp = known.clone();
    no_whatsapp["whatsapp"] = json!(false);
    customer("customers.customers.updated", no_whatsapp).await;
    paid("r3").await;
    customer("customers.customers.updated", known.clone()).await;
    customer("customers.customers.deleted", known).await;
    paid("r4").await;
    assert_eq!(w.messages().await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_scenario_is_checked_changed_and_deleted() {
    let (w, _, _) = world().await;
    let template = w.approved().await;
    const AT: &str = "/whatsapp/scenarios";
    let good = shipping(&template, json!({}));
    let (s, v) = w.post(&format!("{AT}/preview"), good.clone()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (&v["preview"]["text"], &v["errors"]),
        (&json!("Hi Asha, order no. 1042 left."), &json!({}))
    );
    let code = at_provider(
        "code",
        "approved",
        json!({ "category": "authentication", "body": "{{1}} is it" }),
    );
    w.provider_says("created", "t5", code).await;
    w.provider_says("created", "t6", at_provider("waits", "pending", json!({})))
        .await;
    let (_, all) = w.get("/whatsapp/catalogue").await;
    let named = |n: &str| {
        id(all["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == n)
            .unwrap())
    };
    for (wrong, field) in [
        (json!({ "name": "" }), "name"),
        (json!({ "event": "full-moon" }), "event"),
        (json!({ "template": "" }), "template"),
        (json!({ "template": "gone" }), "template"),
        (json!({ "template": named("waits") }), "template"),
        (
            json!({ "template": named("code"), "vars": { "1": "{{number}}" } }),
            "template",
        ),
        (json!({ "vars": { "1": "{{name}}" } }), "vars"),
        (
            json!({ "vars": { "1": "{{name}}", "2": "{{iban}}" } }),
            "vars",
        ),
        (json!({ "audience": "all" }), "audience"),
        (json!({ "audience": "team" }), "numbers"),
        (
            json!({ "audience": "team", "numbers": "+91 98765 43210, me" }),
            "numbers",
        ),
    ] {
        let (s, v) = w
            .boss(Method::POST, AT, Some(shipping(&template, wrong.clone())))
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}: {v}");
        assert!(v["fields"][field].is_string(), "{wrong}: {v}");
    }
    let (_, v) = w.boss(Method::POST, AT, Some(good.clone())).await;
    let (one, version) = (id(&v["items"][0]), v["items"][0]["version"].clone());
    let path = format!("{AT}/{one}");
    // Switched off it may miss its template, so it can always be stopped.
    let off =
        json!({ "version": version, "scenario": shipping("gone", json!({ "enabled": false })) });
    let (s, v) = w.boss(Method::PUT, &path, Some(off.clone())).await;
    assert_eq!(
        (s, &v["items"][0]["enabled"]),
        (StatusCode::OK, &json!(false)),
        "{v}"
    );
    let (s, _) = w.boss(Method::PUT, &path, Some(off.clone())).await;
    assert_eq!(s, StatusCode::CONFLICT, "somebody else changed it");
    let (s, _) = w.boss(Method::PUT, &format!("{AT}/none"), Some(off)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // The generic pages write none.
    let (s, _) = w
        .boss(
            Method::POST,
            "/m/whatsapp-scenarios",
            Some(json!({ "values": { "name": "x", "event": "order-shipped" } })),
        )
        .await;
    assert!(s.is_client_error());

    // Another organization neither sees nor touches it.
    w.h.send(org_event("globex", 1, "Globex")).await;
    w.h.send(member_event(
        "globex",
        "eve@globex.com",
        "owner",
        &["communications"],
        1,
    ))
    .await;
    let eve = sso("eve@globex.com", false);
    let hers = |p: &str| format!("/api/o/globex{p}");
    let (_, v) = w.h.call(Method::GET, &hers(AT), None, Some(&eve)).await;
    assert_eq!(v["items"], json!([]));
    let t = w.own_template(json!({})).await;
    for (method, p, body) in [
        (
            Method::PUT,
            path.clone(),
            json!({ "version": 1, "scenario": good }),
        ),
        (Method::DELETE, path.clone(), json!({})),
        (
            Method::DELETE,
            format!("/whatsapp/catalogue/{template}"),
            json!({}),
        ),
        (
            Method::POST,
            format!("/whatsapp/templates/{t}/submit"),
            json!({ "connection": "c1" }),
        ),
    ] {
        let (s, v) = w.h.call(method, &hers(&p), Some(body), Some(&eve)).await;
        assert!(
            matches!(s, StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY),
            "{p}: {v}"
        );
        assert!(!said(&v).contains("order_update"));
    }
    let (s, v) = w.boss(Method::DELETE, &path, None).await;
    assert_eq!((s, &v["items"]), (StatusCode::OK, &json!([])));
    let (s, _) = w.boss(Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn a_scenario_needs_a_number_and_there_are_at_most_a_hundred() {
    let (w, _, _) = world().await;
    let template = w.approved().await;
    const AT: &str = "/whatsapp/scenarios";
    let good = shipping(&template, json!({}));
    w.boss(Method::POST, AT, Some(good.clone())).await;
    for (record, values) in [
        ("o1", order(json!({ "phone": "" }))),
        ("o2", order(json!({ "phone": "call me" }))),
        ("", order(json!({}))),
        ("o3", json!("nothing to read")),
    ] {
        w.happens("ecomm.orders.updated", record, json!(["status"]), values)
            .await;
    }
    assert!(w.messages().await.is_empty());
    for n in 1..100 {
        let values = json!({ "name": format!("No. {n}"), "event": "order-shipped", "enabled": false, "vars": "{}" });
        let boss = portal_engine::records::Actor::person("boss@acme.com");
        let made =
            w.h.records
                .create(
                    ORG,
                    "whatsapp-scenarios",
                    values.as_object().unwrap(),
                    None,
                    &boss,
                )
                .await;
        assert!(made.is_ok());
    }
    let (s, v) = w.boss(Method::POST, AT, Some(good)).await;
    assert!(s.is_client_error(), "{v}");
    assert!(v["error"].as_str().unwrap().contains("at most 100"), "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_ready_made_scenario_switches_itself_on_once_it_is_approved() {
    let (w, _, _) = world().await;
    const AT: &str = "/whatsapp/scenarios/ready";
    let picture = json!({ "picture": "https://acme.com/a.png" });
    let to = "/whatsapp/scenarios/picture";
    let (s, _) = w.call(Method::PUT, to, Some(picture.clone())).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let bad = json!({ "picture": "http://acme.com/a.png" });
    let (s, _) = w.boss(Method::PUT, to, Some(bad)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, v) = w.boss(Method::PUT, to, Some(picture)).await;
    assert_eq!(v["picture"], "https://acme.com/a.png");
    let words =
        "Hello Asha, your order 1042 is on its way to you. Reply here if you have a question.";
    let all = v["happenings"].as_array().unwrap();
    let ready = all.iter().find(|h| h["id"] == "order-shipped").unwrap();
    assert_eq!(ready["ready"], words);

    let body = json!({ "event": "order-shipped", "connection": "c1" });
    let (s, _) = w.post(AT, body.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for wrong in [
        json!({ "event": "order-shipped", "connection": "" }),
        json!({ "event": "full-moon", "connection": "c1" }),
    ] {
        let (s, _) = w.boss(Method::POST, AT, Some(wrong)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let send = || w.boss(Method::POST, AT, Some(body.clone()));
    // Refused at first: nothing waits, and the same template is sent again.
    let ((s, _), _) = tokio::join!(send(), reply(&w, ORG, Err("Try later")));
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let pending = json!({ "templateId": "T1", "status": "pending", "reason": "" });
    let ((s, v), asked) = tokio::join!(send(), reply(&w, ORG, Ok(pending)));
    assert_eq!(s, StatusCode::OK, "{v}");
    let args = &asked["args"];
    assert_eq!(
        (
            &args["name"],
            &args["header"],
            &args["samples"],
            &args["footer"]
        ),
        (
            &json!("ready_order_shipped"),
            &json!("image"),
            &json!(["Asha", "1042"]),
            &json!("Acme")
        )
    );
    let one = &v["items"][0];
    assert_eq!(
        (&one["enabled"], &one["waiting"]["status"]),
        (&json!(false), &json!("pending-approval"))
    );
    // Saved while it waits: it goes on waiting. Asked again: nothing is sent twice.
    let named = json!({ "name": "On its way", "event": "order-shipped", "vars": one["vars"], "audience": "person" });
    let path = format!("/whatsapp/scenarios/{}", id(one));
    let change = json!({ "version": one["version"], "scenario": named });
    let (s, _) = w.boss(Method::PUT, &path, Some(change)).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = send().await;
    assert_eq!(
        (s, v["items"].as_array().unwrap().len()),
        (StatusCode::OK, 1)
    );

    let theirs = json!({ "header": "image", "body": args["body"] });
    let theirs = at_provider("ready_order_shipped", "approved", theirs);
    w.provider_says("created", "t1", theirs).await;
    let (_, v) = w.get("/whatsapp/scenarios").await;
    let one = &v["items"][0];
    assert_eq!(
        (&one["enabled"], &one["waiting"], &one["name"]),
        (&json!(true), &Value::Null, &json!("On its way"))
    );
    w.happens(
        "ecomm.orders.updated",
        "o1",
        json!(["status"]),
        order(json!({})),
    )
    .await;
    let sent = w.messages().await[0]["values"].clone();
    assert_eq!(
        (&sent["status"], &sent["body"], &sent["mediaUrl"]),
        (
            &json!("queued"),
            &json!(words),
            &json!("https://acme.com/a.png")
        )
    );
    let (s, v) = send().await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn agents_work_with_whatsapp_for_admins() {
    let (w, _, _) = world().await;
    let template = w.approved().await;
    let t = w.own_template(json!({ "name": "order_late" })).await;
    w.boss(Method::GET, "/whatsapp/scenarios", None).await;
    let mut mcp = w.h.mcp_as(ORG, "boss@acme.com", true).await;
    let why = json!({ "reason": "Asked for", "confirm": true });
    let with = |more: Value| {
        let mut v = more;
        v.as_object_mut()
            .unwrap()
            .extend(why.as_object().unwrap().clone());
        v
    };
    for (tool, args, kind) in [
        ("list_whatsapp_accounts", json!({}), "whatsapp.accounts"),
        (
            "check_whatsapp_account",
            json!({ "connection": "c1" }),
            "whatsapp.look",
        ),
        (
            "ask_whatsapp_deliveries",
            json!({ "connection": "c1", "reason": "Asked for" }),
            "whatsapp.reconcile",
        ),
        (
            "submit_whatsapp_template",
            with(json!({ "templateId": t, "connection": "c1" })),
            "whatsapp.create-template",
        ),
        (
            "delete_provider_template",
            with(json!({ "templateId": template })),
            "whatsapp.delete-template",
        ),
    ] {
        let (v, asked) = tokio::join!(mcp.call(tool, args), reply(&w, ORG, Ok(json!({}))));
        assert!(v.is_ok(), "{tool}: {v:?}");
        assert_eq!(asked["kind"], kind);
    }
    w.provider_says(
        "created",
        "t9",
        at_provider("order_update", "approved", json!({})),
    )
    .await;
    let (_, v) = w.get("/whatsapp/catalogue").await;
    let scenario = shipping(&id(&v["items"][0]), json!({}));
    let v = mcp
        .call("preview_whatsapp_scenario", json!({ "scenario": scenario }))
        .await
        .unwrap();
    assert_eq!(v["errors"], json!({}));
    let v = mcp
        .call(
            "save_whatsapp_scenario",
            with(json!({ "scenario": scenario })),
        )
        .await
        .unwrap();
    let one = id(&v["items"][0]);
    let mut changed = scenario;
    changed["name"] = json!("Shipped");
    let v = mcp
        .call(
            "save_whatsapp_scenario",
            with(json!({ "id": one, "scenario": changed })),
        )
        .await
        .unwrap();
    assert_eq!(v["items"][0]["name"], "Shipped");
    let v = mcp
        .call("list_whatsapp_scenarios", json!({}))
        .await
        .unwrap();
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    let v = mcp
        .call("delete_whatsapp_scenario", with(json!({ "id": one })))
        .await
        .unwrap();
    assert_eq!(v["items"], json!([]));
    let ready = with(json!({ "event": "order-paid", "connection": "c1" }));
    let pending = Ok(json!({ "status": "pending" }));
    let (v, _) = tokio::join!(
        mcp.call("set_up_ready_whatsapp_scenario", ready),
        reply(&w, ORG, pending)
    );
    assert_eq!(v.unwrap()["items"][0]["name"], "An order is paid");
    w.h.drop().await;
}
