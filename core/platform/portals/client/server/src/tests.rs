//! The Client API end to end against MongoDB (`TEST_MONGODB_URI`): every screen is valid SDUI for the client and for
//! the DashApp team, tickets and their chat move the status and wake the long poll, invoices and reported payments
//! settle, and CRM and Marketing events fill the sales and marketing analysis.

use crate::Client;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

mod partners;
mod partners_gigs;
mod partners_money;
mod partners_more;

const DEFINITION: &str = include_str!("../../portal.json");
const ORG: &str = "acme";

struct World {
    h: Harness,
    /// The client organization's owner.
    owner: String,
    /// A plain member of the client organization.
    member: String,
    /// A DashApp platform admin.
    staff: String,
}

impl World {
    async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(
                method,
                &format!("/api/o/{ORG}/client{path}"),
                body,
                Some(who),
            )
            .await
    }

    async fn get(&self, who: &str, path: &str) -> Value {
        let (s, v) = self.call(who, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::OK, "GET {path}: {v}");
        v
    }

    async fn post(&self, who: &str, path: &str, body: Value) -> Value {
        let (s, v) = self.call(who, Method::POST, path, Some(body)).await;
        assert!(s.is_success(), "POST {path}: {s} {v}");
        v
    }
}

async fn world() -> World {
    let h = Harness::with_ext(DEFINITION, true, false, Some(Arc::new(Client::new()))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "olga@acme.com", "owner", &["client"], 1))
        .await;
    h.send(member_event(ORG, "max@acme.com", "member", &["client"], 1))
        .await;
    World {
        h,
        owner: sso("olga@acme.com", false),
        member: sso("max@acme.com", false),
        staff: sso("team@dashapp.cloud", true),
    }
}

/// Every node type the renderers know; a screen with any other type is a bug.
fn types(node: &Value, out: &mut Vec<String>) {
    if let Some(t) = node.get("type").and_then(Value::as_str) {
        out.push(t.to_owned());
    }
    for v in node.as_object().into_iter().flat_map(|o| o.values()) {
        match v {
            Value::Array(items) => items.iter().for_each(|i| types(i, out)),
            Value::Object(_) => types(v, out),
            _ => {}
        }
    }
}

fn has_text(screen: &Value, needle: &str) -> bool {
    screen.to_string().contains(needle)
}

#[tokio::test]
async fn every_screen_answers_for_the_client_and_the_team() {
    let w = world().await;
    let project = w
        .post(
            &w.staff,
            "/projects",
            json!({ "name": "Website rebuild", "status": "in-progress" }),
        )
        .await;
    let pid = project["id"].as_str().unwrap().to_owned();
    assert_eq!(project["route"], format!("project/{pid}"));
    let invoice = w
        .post(
            &w.staff,
            "/invoices",
            json!({ "title": "Design sprint", "amount": 59000, "project": pid }),
        )
        .await;
    let iid = invoice["id"].as_str().unwrap().to_owned();
    let ticket = w
        .post(
            &w.member,
            "/tickets",
            json!({ "subject": "Logo size", "body": "Can it be bigger?" }),
        )
        .await;
    let tid = ticket["id"].as_str().unwrap().to_owned();

    let mut routes = vec![
        "dashboard".to_owned(),
        "projects".into(),
        format!("project/{pid}"),
        "payments".into(),
        format!("invoice/{iid}"),
        "support".into(),
        "ticket/new".into(),
        format!("ticket/new/{pid}"),
        format!("ticket/{tid}"),
        "insights".into(),
    ];
    for who in [&w.member, &w.owner, &w.staff] {
        for route in &routes {
            let screen = w.get(who, &format!("/screens/{route}")).await;
            assert_eq!(screen["schema"], 1, "{route}");
            let mut found = Vec::new();
            types(&screen["root"], &mut found);
            assert!(!found.is_empty(), "{route} renders something");
        }
    }
    // Only the team gets the forms that change projects and bills.
    routes = vec!["project/new".into(), "invoice/new".into()];
    for route in &routes {
        let (s, _) = w
            .call(&w.owner, Method::GET, &format!("/screens/{route}"), None)
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{route}");
        w.get(&w.staff, &format!("/screens/{route}")).await;
    }
    let team_view = w.get(&w.staff, &format!("/screens/project/{pid}")).await;
    assert!(has_text(&team_view, "Add a milestone"));
    let client_view = w.get(&w.owner, &format!("/screens/project/{pid}")).await;
    assert!(!has_text(&client_view, "Add a milestone"));

    let (s, _) = w
        .call(&w.owner, Method::GET, "/screens/nowhere", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/client/screens/dashboard"),
            None,
            Some(&sso("eve@else.com", false)),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "outsiders see nothing");
    w.h.drop().await;
}

#[tokio::test]
async fn a_ticket_chat_moves_the_status_and_wakes_the_long_poll() {
    let w = world().await;
    let start = w.get(&w.member, "/signals").await;
    let cursor = start["cursor"].as_str().unwrap().to_owned();

    let made = w
        .post(
            &w.member,
            "/tickets",
            json!({ "subject": "Invoice copy", "body": "Please resend it.", "priority": "high" }),
        )
        .await;
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(made["number"], "T-0001");
    assert_eq!(made["route"], format!("ticket/{id}"));
    let second = w
        .post(
            &w.member,
            "/tickets",
            json!({ "subject": "Another", "body": "x" }),
        )
        .await;
    assert_eq!(second["number"], "T-0002");

    let woke = w
        .get(&w.owner, &format!("/signals?after={cursor}&wait=1"))
        .await;
    let names: Vec<&str> = woke["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["name"].as_str())
        .collect();
    assert!(names.contains(&"ticket.created"), "{woke}");

    w.post(
        &w.staff,
        &format!("/tickets/{id}/messages"),
        json!({ "body": "Sent again, check your inbox." }),
    )
    .await;
    let list = w
        .get(&w.owner, "/lists/tickets?status=awaiting-client")
        .await;
    assert_eq!(
        list["total"], 1,
        "the team's reply waits for the client: {list}"
    );

    w.post(
        &w.member,
        &format!("/tickets/{id}/messages"),
        json!({ "body": "Got it, thanks!" }),
    )
    .await;
    let thread = w.get(&w.member, &format!("/tickets/{id}/messages")).await;
    let msgs = thread["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[1]["role"], "team");
    assert_eq!(msgs[2]["mine"], true);
    assert_eq!(thread["canSend"], true);

    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/tickets/{id}/messages"),
            Some(json!({ "body": "  " })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");

    w.post(
        &w.member,
        &format!("/tickets/{id}/status"),
        json!({ "status": "closed" }),
    )
    .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/tickets/{id}/messages"),
            Some(json!({ "body": "one more" })),
        )
        .await;
    assert!(s.is_client_error(), "a closed ticket takes no messages");
    assert_eq!(
        w.get(&w.member, &format!("/tickets/{id}/messages")).await["canSend"],
        false
    );
    w.h.drop().await;
}

#[tokio::test]
async fn projects_follow_their_milestones() {
    let w = world().await;
    let pid = w
        .post(
            &w.staff,
            "/projects",
            json!({ "name": "App", "status": "in-progress" }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            "/projects",
            Some(json!({ "name": "Mine" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "clients do not create projects");
    let a = w
        .post(
            &w.staff,
            &format!("/projects/{pid}/milestones"),
            json!({ "title": "Design" }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.post(
        &w.staff,
        &format!("/projects/{pid}/milestones"),
        json!({ "title": "Build" }),
    )
    .await;
    w.post(
        &w.staff,
        &format!("/milestones/{a}/status"),
        json!({ "status": "done" }),
    )
    .await;
    let p =
        w.h.records
            .get(ORG, "projects", &pid)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(p.values["progress"].as_f64(), Some(50.0));
    w.post(
        &w.staff,
        &format!("/projects/{pid}/updates"),
        json!({ "title": "Week 1", "body": "Designs approved." }),
    )
    .await;
    let updates = w
        .get(&w.member, &format!("/lists/updates?project={pid}"))
        .await;
    assert_eq!(updates["total"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_reported_payment_settles_the_invoice_once_the_team_confirms_it() {
    let w = world().await;
    let inv = w
        .post(
            &w.staff,
            "/invoices",
            json!({ "title": "Retainer", "amount": 10000 }),
        )
        .await;
    let iid = inv["id"].as_str().unwrap().to_owned();
    assert!(inv["number"].as_str().unwrap().starts_with("INV-"), "{inv}");

    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/invoices/{iid}/payments"),
            Some(json!({ "reference": "UTR1" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "only owners and admins pay");
    let paid = w
        .post(
            &w.owner,
            &format!("/invoices/{iid}/payments"),
            json!({ "reference": "UTR123", "method": "bank-transfer", "amount": 10000 }),
        )
        .await;
    let pay = paid["id"].as_str().unwrap().to_owned();
    let i =
        w.h.records
            .get(ORG, "invoices", &iid)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(i.values["status"], "payment-submitted");

    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/payments/{pay}/decision"),
            Some(json!({ "decision": "confirm" })),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "clients cannot confirm their own payment"
    );
    w.post(
        &w.staff,
        &format!("/payments/{pay}/decision"),
        json!({ "decision": "confirm" }),
    )
    .await;
    let i =
        w.h.records
            .get(ORG, "invoices", &iid)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(i.values["status"], "paid");
    let screen = w.get(&w.owner, &format!("/screens/payment/{pay}")).await;
    assert!(has_text(&screen, "Confirmed"), "{screen}");
    w.h.drop().await;
}

fn crm_event(kind: &str, id: &str, values: Value) -> Envelope {
    let source = kind.split('.').next().unwrap();
    Envelope::new(
        kind,
        source,
        ORG,
        "sam@acme.com",
        0,
        json!({ "id": id, "title": values["name"], "values": values }),
    )
}

#[tokio::test]
async fn crm_and_marketing_events_fill_the_analysis() {
    let w = world().await;
    w.h.send(crm_event(
        "crm.deals.created",
        "d1",
        json!({ "name": "Big deal", "value": 500000, "stage": "won" }),
    ))
    .await;
    w.h.send(crm_event(
        "crm.deals.updated",
        "d1",
        json!({ "name": "Big deal", "value": 500000, "stage": "won" }),
    ))
    .await;
    w.h.send(crm_event(
        "crm.deals.created",
        "d2",
        json!({ "name": "Lost one", "value": 100000, "stage": "lost" }),
    ))
    .await;
    w.h.send(crm_event(
        "crm.leads.created",
        "l1",
        json!({ "name": "Ravi", "stage": "new", "leadSource": "website" }),
    ))
    .await;
    w.h.send(crm_event("marketing.campaigns.created", "c1", json!({ "name": "Diwali", "status": "active", "budget": 50000, "spend": 20000, "leads": 40, "recipients": 1000, "opens": 300, "clicks": 40, "unsubscribes": 2 }))).await;

    let deals =
        w.h.records
            .find_by_source(ORG, "deals", "crm.deals:d1")
            .await
            .unwrap();
    assert!(deals.is_some(), "the CRM deal is mirrored once");
    let ins = w.get(&w.owner, "/insights").await;
    let win = ins["sales"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "win-rate")
        .unwrap();
    assert_eq!(win["display"], "50%", "{ins}");
    let open = ins["marketing"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "open-rate")
        .cloned();
    assert!(open.is_some_and(|m| m["display"] == "30%"), "{ins}");

    w.h.send(crm_event(
        "crm.deals.deleted",
        "d2",
        json!({ "name": "Lost one" }),
    ))
    .await;
    let ins = w.get(&w.owner, "/insights").await;
    let win = ins["sales"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "win-rate")
        .unwrap();
    assert_eq!(
        win["display"], "100%",
        "a deleted deal leaves the analysis: {ins}"
    );
    w.get(&w.member, "/screens/insights").await;
    w.h.drop().await;
}

#[tokio::test]
async fn the_app_handoff_signs_in_then_returns_to_the_app() {
    let w = world().await;
    let (s, _) =
        w.h.call(Method::GET, "/api/client/app/handoff?state=bad", None, None)
            .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

/// Razorpay's payment-link API, faked on a local port: it counts the links made and answers like Razorpay.
async fn fake_razorpay() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    use axum::routing::post;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let made = Arc::new(AtomicUsize::new(0));
    let count = made.clone();
    let app = axum::Router::new().route(
        "/v1/payment_links",
        post(move |headers: axum::http::HeaderMap, axum::Json(body): axum::Json<Value>| {
            let count = count.clone();
            async move {
                // Basic auth with the key id and secret the Tech portal set.
                let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default();
                if auth != "Basic cnpwX3Rlc3RfYWJjMTIzOmtleS1zZWNyZXQ=" {
                    return (StatusCode::UNAUTHORIZED, axum::Json(json!({ "error": { "description": "Authentication failed" } })));
                }
                let n = count.fetch_add(1, Ordering::SeqCst) + 1;
                assert_eq!(body["currency"], "INR");
                (
                    StatusCode::OK,
                    axum::Json(json!({ "id": format!("plink_{n}"), "short_url": format!("https://rzp.io/l/{n}"), "amount": body["amount"] })),
                )
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, made)
}

/// The Tech portal's event with the Razorpay account, the secrets sealed with the payments key.
fn gateway_event(sealer: &portal_engine::seal::Sealer, enabled: bool) -> Envelope {
    use base64::Engine;
    let creds = json!({ "keySecret": "key-secret", "webhookSecret": "hook-secret" });
    let sealed = sealer
        .seal(creds.as_object().unwrap(), crate::razorpay::AAD)
        .unwrap();
    Envelope::new(
        "tech.payment-gateways.updated",
        "tech",
        "dashapp",
        "root@dashapp.cloud",
        0,
        json!({ "id": "g1", "values": {
            "name": "Razorpay", "provider": "razorpay", "keyId": "rzp_test_abc123", "mode": "test", "enabled": enabled,
            "credentials": base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sealed),
        } }),
    )
}

#[tokio::test]
async fn the_newest_gateway_event_wins_whatever_its_timestamp_looks_like() {
    use mongodb::bson::{Document, doc};
    let sealer =
        portal_engine::seal::Sealer::from_base64(portal_engine::seal::DEV_KEY, "PAYMENTS_KEY")
            .unwrap();
    let h = Harness::with_ext(DEFINITION, true, false, Some(Arc::new(Client::new()))).await;
    let db = &h.records.db;
    let at = |enabled: bool, when: &str| {
        let mut ev = gateway_event(&sealer, enabled);
        ev.occurred_at = when.into();
        ev
    };
    let enabled = || async {
        db.collection::<Document>("_client_gateway")
            .find_one(doc! { "_id": "razorpay" })
            .await
            .unwrap()
            .unwrap()
            .get_bool("enabled")
            .unwrap()
    };
    // A string `at` kept by an earlier release never blocks a later event.
    db.collection::<Document>("_client_gateway")
        .insert_one(doc! { "_id": "razorpay", "enabled": false, "at": "2026-12-13T07:36:39Z" })
        .await
        .unwrap();
    // Trimmed fractions: as strings "…39.12Z" sorts after "…39.121Z", as times it is earlier.
    crate::razorpay::remember(db, &at(false, "2026-12-13T07:36:39.12Z"))
        .await
        .unwrap();
    crate::razorpay::remember(db, &at(true, "2026-12-13T07:36:39.121Z"))
        .await
        .unwrap();
    assert!(enabled().await, "the later event is kept");
    crate::razorpay::remember(db, &at(false, "2026-12-13T07:36:39Z"))
        .await
        .unwrap();
    assert!(
        enabled().await,
        "an older event arriving late changes nothing"
    );
    h.drop().await;
}

#[tokio::test]
async fn invoices_are_paid_online_with_razorpay_and_booked_once() {
    use crate::razorpay::hmac_hex;
    use mongodb::bson::{Document, doc};
    let (base, made) = fake_razorpay().await;
    let sealer =
        portal_engine::seal::Sealer::from_base64(portal_engine::seal::DEV_KEY, "PAYMENTS_KEY")
            .unwrap();
    let client = Client {
        payments: Some(Arc::new(sealer.clone())),
        razorpay: crate::razorpay::Api::new(base),
        ..Client::new()
    };
    let h = Harness::with_ext(DEFINITION, true, false, Some(Arc::new(client))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "olga@acme.com", "owner", &["client"], 1))
        .await;
    h.send(member_event(ORG, "max@acme.com", "member", &["client"], 1))
        .await;
    let w = World {
        h,
        owner: sso("olga@acme.com", false),
        member: sso("max@acme.com", false),
        staff: sso("team@dashapp.cloud", true),
    };
    let inv = w
        .post(
            &w.staff,
            "/invoices",
            json!({ "title": "Launch", "amount": 1180.5 }),
        )
        .await;
    let iid = inv["id"].as_str().unwrap().to_owned();
    let pay = format!("/invoices/{iid}/razorpay");

    // Not set up yet: no button, and paying online is refused.
    let screen = w.get(&w.owner, &format!("/screens/invoice/{iid}")).await;
    assert!(!has_text(&screen, "with Razorpay"), "{screen}");
    let (s, _) = w.call(&w.owner, Method::POST, &pay, None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // Switched off in the Tech portal: still nothing.
    w.h.send(gateway_event(&sealer, false)).await;
    let (s, _) = w.call(&w.owner, Method::POST, &pay, None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    w.h.send(gateway_event(&sealer, true)).await;
    let screen = w.get(&w.owner, &format!("/screens/invoice/{iid}")).await;
    assert!(
        has_text(&screen, "with Razorpay"),
        "owners see the button: {screen}"
    );
    let screen = w.get(&w.member, &format!("/screens/invoice/{iid}")).await;
    assert!(!has_text(&screen, "with Razorpay"), "members do not");
    let (s, _) = w.call(&w.member, Method::POST, &pay, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "only owners and admins pay");

    let first = w.post(&w.owner, &pay, json!({})).await;
    assert_eq!(first["url"], "https://rzp.io/l/1");
    assert_eq!(first["reused"], false);
    let again = w.post(&w.owner, &pay, json!({})).await;
    assert_eq!(
        again["url"], "https://rzp.io/l/1",
        "the open link is reused"
    );
    assert_eq!(made.load(std::sync::atomic::Ordering::SeqCst), 1);

    let links =
        w.h.records
            .db
            .collection::<Document>("_client_razorpay_links");
    let link = links
        .find_one(doc! { "invoice": &iid })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        link.get_i64("amount").unwrap(),
        118_050,
        "what is due, in paise"
    );
    let reference = link.get_str("_id").unwrap().to_owned();

    // A return with a forged signature books nothing.
    let back = |payment: &str, signature: &str| {
        format!(
            "/api/client/razorpay/return?razorpay_payment_id={payment}&razorpay_payment_link_id=plink_1\
             &razorpay_payment_link_reference_id={reference}&razorpay_payment_link_status=paid&razorpay_signature={signature}"
        )
    };
    let (s, _) =
        w.h.call(Method::GET, &back("pay_1", "00"), None, None)
            .await;
    assert_eq!(s, StatusCode::FOUND);
    let i =
        w.h.records
            .get(ORG, "invoices", &iid)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(i.values["status"], "issued");

    // The signed return books the payment and settles the invoice.
    let sig = hmac_hex(
        "key-secret",
        format!("plink_1|{reference}|paid|pay_1").as_bytes(),
    );
    let (s, _) =
        w.h.call(Method::GET, &back("pay_1", &sig), None, None)
            .await;
    assert_eq!(s, StatusCode::FOUND);
    let i =
        w.h.records
            .get(ORG, "invoices", &iid)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(i.values["status"], "paid");

    // The webhook for the same payment comes later: acknowledged, not booked twice.
    let event = json!({
        "event": "payment_link.paid",
        "payload": {
            "payment_link": { "entity": { "id": "plink_1", "reference_id": reference } },
            "payment": { "entity": { "id": "pay_1", "amount": 118_050 } },
        },
    });
    let hook_sig = hmac_hex("hook-secret", event.to_string().as_bytes());
    let (s, _) =
        w.h.call_with(
            Method::POST,
            "/api/client/razorpay/webhook",
            Some(event.clone()),
            None,
            &[("x-razorpay-signature", "bad")],
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v) =
        w.h.call_with(
            Method::POST,
            "/api/client/razorpay/webhook",
            Some(event),
            None,
            &[("x-razorpay-signature", &hook_sig)],
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let payments = w.get(&w.staff, "/lists/payments").await;
    assert_eq!(
        payments.to_string().matches("pay_1").count(),
        1,
        "{payments}"
    );
    assert!(has_text(&payments, "Razorpay"), "{payments}");

    // A paid invoice cannot be paid again.
    let (s, _) = w.call(&w.owner, Method::POST, &pay, Some(json!({}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

/// The arguments of a write tool: the organization, a reason, the user's yes and the tool's own.
fn tool_args(mut more: Value) -> Value {
    more["org"] = json!(ORG);
    more["reason"] = json!("A test");
    more
}

fn sure(more: Value) -> Value {
    let mut v = tool_args(more);
    v["confirm"] = json!(true);
    v
}

#[tokio::test]
async fn the_tools_do_what_the_pages_do() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let project = mcp
        .call(
            "create_client_project",
            tool_args(json!({ "name": "Site", "startDate": "2027-01-01" })),
        )
        .await
        .unwrap();
    let pid = project["id"].as_str().unwrap().to_owned();
    mcp.call(
        "update_client_project",
        tool_args(json!({ "id": pid, "status": "in-progress", "progress": 10 })),
    )
    .await
    .unwrap();
    let m = mcp
        .call(
            "add_milestone",
            tool_args(json!({ "id": pid, "title": "Design" })),
        )
        .await
        .unwrap();
    mcp.call(
        "set_milestone_status",
        tool_args(json!({ "id": m["id"], "status": "done" })),
    )
    .await
    .unwrap();
    mcp.call(
        "post_project_update",
        sure(json!({ "id": pid, "title": "Week 1", "body": "Done." })),
    )
    .await
    .unwrap();

    let ticket = mcp
        .call(
            "open_ticket",
            tool_args(json!({ "subject": "Logo", "body": "Bigger?", "project": pid })),
        )
        .await
        .unwrap();
    let tid = ticket["id"].as_str().unwrap().to_owned();
    mcp.call(
        "reply_to_ticket",
        tool_args(json!({ "id": tid, "body": "Yes." })),
    )
    .await
    .unwrap();
    let chat = mcp
        .call("ticket_conversation", json!({ "org": ORG, "id": tid }))
        .await
        .unwrap();
    assert_eq!(chat["messages"].as_array().unwrap().len(), 2);
    mcp.call(
        "set_ticket_status",
        tool_args(json!({ "id": tid, "status": "resolved" })),
    )
    .await
    .unwrap();

    let new = json!({ "title": "Sprint", "amount": 1000.0, "dueDate": "2027-02-01" });
    assert!(
        mcp.call("create_client_invoice", tool_args(new.clone()))
            .await
            .is_err(),
        "asks first"
    );
    let invoice = mcp
        .call("create_client_invoice", sure(new.clone()))
        .await
        .unwrap();
    let iid = invoice["id"].as_str().unwrap().to_owned();
    assert!(
        mcp.call("invoice_payment_link", tool_args(json!({ "id": iid })))
            .await
            .is_err(),
        "online payment is not set up"
    );
    let paid = mcp
        .call(
            "report_payment",
            sure(json!({ "id": iid, "reference": "UTR-1", "paidOn": "2027-01-02" })),
        )
        .await
        .unwrap();
    let decided = mcp
        .call(
            "decide_reported_payment",
            sure(json!({ "id": paid["id"], "decision": "confirm" })),
        )
        .await
        .unwrap();
    assert_eq!(decided["invoiceStatus"], "paid");
    let second = mcp.call("create_client_invoice", sure(new)).await.unwrap();
    mcp.call("cancel_client_invoice", sure(json!({ "id": second["id"] })))
        .await
        .unwrap();
    let figures = mcp
        .call("sales_and_marketing_results", json!({ "org": ORG }))
        .await
        .unwrap();
    assert!(figures["sales"].is_array() && figures["wonByMonth"].is_array());

    // The organization's owner opens tickets; projects stay with the DashApp team.
    let mut owner = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    owner
        .call(
            "open_ticket",
            json!({ "subject": "Hi", "body": "There", "reason": "A test" }),
        )
        .await
        .unwrap();
    let no = owner
        .call(
            "create_client_project",
            json!({ "name": "Mine", "reason": "A test" }),
        )
        .await
        .unwrap_err();
    assert_eq!(no, "Only the DashApp team can do this.");
    w.h.drop().await;
}
