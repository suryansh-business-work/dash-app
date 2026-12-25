//! Integration tests against a real MongoDB (`TEST_MONGODB_URI`, default the local replica set). Each test uses its
//! own database and drops it at the end. Events are exercised through `events::handle`, without RabbitMQ.

mod access;
mod blobs;
mod blocks;
mod blocks_data;
mod blocks_send;
mod boards;
mod brand;
mod bulk;
mod cache;
mod definitions;
mod guards;
mod i18n;
mod imports;
mod mcp;
mod mcp_people;
mod modes;
mod outside;
mod own_fields;
mod portals;
mod revoked;
mod search;
mod setup;
mod writes;

use crate::auth::Auth;
use crate::events::{self, Envelope, EventStatus, OUTBOX};
use crate::records::{Actor, Outcome};
use crate::testdata::SAMPLE;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use mongodb::bson::{Document, doc};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

pub(crate) use crate::testing::{Harness, member_event, org_event, sso};

#[tokio::test]
async fn records_flow_end_to_end() {
    let h = Harness::new(crate::testdata::SAMPLE, false, true).await;
    let (s, session) = h.get("/api/session").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(session["orgs"][0]["slug"], "demo");
    assert_eq!(
        session["apps"].as_array().unwrap().len(),
        crate::catalog::catalog().apps.len()
    );

    // Create, with checks.
    let (s, err) = h
        .call(
            Method::POST,
            "/api/o/demo/m/deals",
            Some(json!({ "values": { "stage": "zzz" } })),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(err["fields"]["name"].is_string() && err["fields"]["stage"].is_string());
    let (s, a) = h
        .call(
            Method::POST,
            "/api/o/demo/m/deals",
            Some(json!({ "values": { "name": "Alpha", "value": 1000 } })),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{a}");
    assert_eq!(a["values"]["stage"], "new");
    assert_eq!(a["version"], 1);
    let (_, b) = h
        .call(
            Method::POST,
            "/api/o/demo/m/deals",
            Some(json!({ "values": { "name": "Beta", "stage": "won", "value": 2500.5 } })),
            None,
        )
        .await;
    let (s, dup) = h
        .call(
            Method::POST,
            "/api/o/demo/m/deals",
            Some(json!({ "values": { "name": "Alpha" } })),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        dup["fields"]["name"]
            .as_str()
            .unwrap()
            .contains("Another deal")
    );

    // List, search, filter, sort.
    let (_, list) = h.get("/api/o/demo/m/deals?pageSize=10").await;
    assert_eq!(list["total"], 2);
    assert_eq!(list["items"][0]["values"]["name"], "Beta");
    let (_, found) = h.get("/api/o/demo/m/deals?q=alp").await;
    assert_eq!(found["total"], 1);
    let (_, won) = h.get("/api/o/demo/m/deals?f.stage=won").await;
    assert_eq!(won["items"][0]["id"], b["id"]);
    let (_, sorted) = h.get("/api/o/demo/m/deals?sort=value&dir=asc").await;
    assert_eq!(sorted["items"][0]["id"], a["id"]);
    assert_eq!(
        h.get("/api/o/demo/m/deals?f.stage=zzz").await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(h.get("/api/o/demo/m/nope").await.0, StatusCode::NOT_FOUND);

    // Board.
    let (_, board) = h.get("/api/o/demo/m/deals/board").await;
    let cols = board["columns"].as_array().unwrap();
    assert_eq!(cols.len(), 2);
    assert_eq!(
        (cols[0]["value"].as_str(), cols[0]["total"].as_i64()),
        (Some("new"), Some(1))
    );

    // Update with optimistic concurrency.
    let id = a["id"].as_str().unwrap();
    let path = format!("/api/o/demo/m/deals/{id}");
    let (s, up) = h.call(Method::PUT, &path, Some(json!({ "values": { "name": "Alpha", "stage": "won", "value": 1200, "code": null }, "version": 1 })), None).await;
    assert_eq!(s, StatusCode::OK, "{up}");
    assert_eq!(up["version"], 2);
    let (s, stale) = h
        .call(
            Method::PUT,
            &path,
            Some(json!({ "values": { "name": "Alpha" }, "version": 1 })),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(stale["current"]["version"], 2);

    // Summary: won value KPI and the group chart.
    let (s, summary) = h
        .get("/api/o/demo/summary?tz=Asia/Kolkata&today=2026-12-12")
        .await;
    assert_eq!(s, StatusCode::OK, "{summary}");
    assert_eq!(summary["kpis"][0]["value"], 3700.5);
    assert_eq!(summary["kpis"][0]["currency"], "INR");
    assert_eq!(summary["charts"][0]["series"][0]["data"], json!([0.0, 2.0]));
    assert_eq!(
        h.get("/api/o/demo/summary?tz=bad;zone").await.0,
        StatusCode::BAD_REQUEST
    );

    // Delete and restore.
    let (s, _) = h
        .call(Method::DELETE, &format!("{path}?version=1"), None, None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = h
        .call(Method::DELETE, &format!("{path}?version=2"), None, None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(h.get("/api/o/demo/m/deals").await.1["total"], 1);
    assert_eq!(h.get("/api/o/demo/m/deals?deleted=1").await.1["total"], 1);
    let (s, back) = h
        .call(Method::POST, &format!("{path}/restore"), None, None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(back["deletedAt"], Value::Null);

    // Every write queued one event.
    let outbox = h.records.db.collection::<Document>(OUTBOX);
    assert_eq!(outbox.count_documents(doc! {}).await.unwrap(), 5);
    let kinds: Vec<String> = h
        .records
        .db
        .collection::<Document>(OUTBOX)
        .distinct("routingKey", doc! {})
        .await
        .unwrap()
        .iter()
        .filter_map(|b| b.as_str().map(str::to_owned))
        .collect();
    for k in [
        "crm.deals.created",
        "crm.deals.updated",
        "crm.deals.deleted",
        "crm.deals.restored",
    ] {
        assert!(kinds.contains(&k.to_owned()), "{k} missing");
    }
    h.drop().await;
}

#[tokio::test]
async fn changes_at_the_same_moment_are_a_conflict_and_never_an_error() {
    let h = Harness::new(SAMPLE, false, true).await;
    let (records, me) = (&h.records, Actor::person("asha@acme.com"));
    let values = |name: String| json!({ "name": name, "stage": "new" });
    let first = values("Deal".into());
    let first = first.as_object().unwrap();
    let deal = records.create("demo", "deals", first, None, &me).await;
    let deal = deal.unwrap_or_else(|e| panic!("{}", e.message));
    for round in 1..=5 {
        let change = |n: i32| {
            let (id, me, values) = (&deal.id, &me, values(format!("Deal {round} {n}")));
            async move {
                let values = values.as_object().unwrap();
                records
                    .update("demo", "deals", id, values, round, me)
                    .await
                    .unwrap_or_else(|e| panic!("{}", e.message))
            }
        };
        let all = futures::future::join_all((0..8).map(change)).await;
        let done = all.iter().filter(|o| matches!(o, Outcome::Done(_)));
        assert_eq!(done.count(), 1, "round {round}");
        assert!(!all.iter().any(|o| matches!(o, Outcome::NotFound)));
    }
    let drop = || records.set_deleted("demo", "deals", &deal.id, true, None, &me);
    let all = futures::future::join_all((0..6).map(|_| drop())).await;
    let done = all.iter().filter(|o| matches!(o, Ok(Outcome::Done(_))));
    assert_eq!(done.count(), 1);
    assert!(all.iter().all(Result::is_ok));
    h.drop().await;
}

#[tokio::test]
async fn guards_writes_and_org_access() {
    let h = Harness::new(crate::testdata::SAMPLE, true, false).await;
    assert_eq!(
        h.get("/api/session").await.1["login"],
        "http://localhost:4800/sso"
    );
    assert_eq!(h.get("/api/session").await.0, StatusCode::UNAUTHORIZED);
    h.send(org_event("acme", 2, "Acme")).await;
    h.send(org_event("acme", 1, "Old name")).await; // older versions never win
    h.send(org_event("globex", 1, "Globex")).await;
    h.send(member_event("acme", "Asha@Acme.com", "member", &["crm"], 1))
        .await;
    h.send(member_event(
        "globex",
        "asha@acme.com",
        "member",
        &["hr"],
        1,
    ))
    .await;

    let asha = sso("asha@acme.com", false);
    let (s, session) = h.call(Method::GET, "/api/session", None, Some(&asha)).await;
    assert_eq!(s, StatusCode::OK);
    let orgs = session["orgs"].as_array().unwrap();
    assert_eq!(orgs.len(), 1, "globex gave asha HR only: {session}");
    assert_eq!(orgs[0]["name"], "Acme");
    assert_eq!(orgs[0]["portals"], json!(["crm"]));
    assert_eq!(orgs[0]["logo"], "/api/orgs/acme/logo?v=2");
    assert_eq!(
        h.call(Method::GET, "/api/o/globex/m/deals", None, Some(&asha))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(Method::GET, "/api/o/acme/m/deals", None, Some(&asha))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        h.call(Method::GET, "/api/orgs/acme/logo", None, Some(&asha))
            .await
            .0,
        StatusCode::OK
    );
    let admin = sso("root@dashapp.cloud", true);
    assert_eq!(
        h.call(Method::GET, "/api/session", None, Some(&admin))
            .await
            .1["orgs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Writes need the header and the portal's own origin.
    let req = |headers: &[(&str, &str)]| {
        let mut r = Request::builder()
            .method(Method::POST)
            .uri("/api/o/acme/m/deals")
            .header("cookie", format!("dashapp_sso={asha}"))
            .header("content-type", "application/json");
        for (k, v) in headers {
            r = r.header(*k, *v);
        }
        r.body(Body::from(json!({ "values": { "name": "X" } }).to_string()))
            .unwrap()
    };
    assert_eq!(
        h.app.clone().oneshot(req(&[])).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.app
            .clone()
            .oneshot(req(&[
                ("x-portal-request", "1"),
                ("origin", "https://evil.example")
            ]))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.app
            .clone()
            .oneshot(req(&[
                ("x-portal-request", "1"),
                ("origin", "http://localhost:9105")
            ]))
            .await
            .unwrap()
            .status(),
        StatusCode::CREATED
    );

    // Removing the member and then the org takes access away.
    h.send(Envelope::new(
        "superadmin.member.removed",
        "superadmin",
        "acme",
        "",
        0,
        json!({ "org": "acme", "email": "asha@acme.com" }),
    ))
    .await;
    assert_eq!(
        h.call(Method::GET, "/api/o/acme/m/deals", None, Some(&asha))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    h.send(Envelope::new(
        "superadmin.org.deleted",
        "superadmin",
        "acme",
        "",
        0,
        json!({ "slug": "acme" }),
    ))
    .await;
    assert_eq!(
        h.call(Method::GET, "/api/session", None, Some(&admin))
            .await
            .1["orgs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(h.get("/health").await.1["events"], "off");
    // A portal cannot pass itself off as the super-admin.
    let forged = Envelope::new(
        "superadmin.member.upserted",
        "crm",
        "acme",
        "",
        0,
        json!({}),
    );
    assert!(
        events::handle_bytes(
            &h.records,
            "superadmin.member.upserted",
            serde_json::to_string(&forged).unwrap().as_bytes()
        )
        .await
        .is_err()
    );
    let ok = member_event("globex", "bo@globex.com", "admin", &[], 1);
    events::handle_bytes(
        &h.records,
        &ok.kind,
        serde_json::to_string(&ok).unwrap().as_bytes(),
    )
    .await
    .unwrap();
    events::handle_bytes(
        &h.records,
        &ok.kind,
        serde_json::to_string(&ok).unwrap().as_bytes(),
    )
    .await
    .unwrap(); // handled once
    h.drop().await;
}

fn portal(id: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../portals/{id}/portal.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[tokio::test]
async fn reactions_create_and_update_records() {
    let hr = Harness::new(&portal("hr"), false, false).await;
    let employee = Harness::new(&portal("employee"), false, false).await;
    // Employee asks for leave (made in the employee portal, delivered to HR as an event).
    let emp_def = employee.records.def.clone();
    let leave = emp_def.module("leave-requests").unwrap();
    let mut values = serde_json::Map::new();
    for f in leave.fields.iter().filter(|f| f.required) {
        let v = match f.kind {
            crate::def::FieldType::Date => json!("2026-12-20"),
            crate::def::FieldType::Number => json!(2),
            crate::def::FieldType::Email => json!("asha@acme.com"),
            crate::def::FieldType::Select => json!(
                f.default_value
                    .clone()
                    .unwrap_or_else(|| json!(f.options[0].value))
            ),
            _ => json!("Family wedding"),
        };
        values.insert(f.key.clone(), v);
    }
    let request = employee
        .records
        .create(
            "demo",
            "leave-requests",
            &values,
            None,
            &crate::records::Actor::person("asha@acme.com"),
        )
        .await
        .unwrap();
    let created = Envelope::new(
        "employee.leave-requests.created",
        "employee",
        "demo",
        "asha@acme.com",
        0,
        json!({ "id": request.id, "title": "Family wedding", "values": request.values, "changed": [], "source": null }),
    );
    hr.send(created.clone()).await;
    hr.send(created).await; // a repeat updates the same record instead of adding one
    let (_, list) = hr.get("/api/o/demo/m/leave").await;
    assert_eq!(list["total"], 1, "{list}");
    let approval = &list["items"][0];
    assert_eq!(approval["values"]["status"], "pending");
    assert_eq!(
        approval["source"],
        format!("employee.leave-requests:{}", request.id)
    );

    // HR approves through its own action (leave is "writes": "extension"); Employee's request follows.
    let mut v = approval["values"].as_object().unwrap().clone();
    v.insert("status".into(), json!("approved"));
    let approved = match hr
        .records
        .update(
            "demo",
            "leave",
            approval["id"].as_str().unwrap(),
            &v,
            approval["version"].as_i64().unwrap(),
            &crate::records::Actor::person("hr@acme.com"),
        )
        .await
        .unwrap()
    {
        crate::records::Outcome::Done(r) => serde_json::to_value(r).unwrap(),
        _ => panic!("the leave approval was not saved"),
    };
    employee.send(Envelope::new("hr.leave.updated", "hr", "demo", "hr@acme.com", 0, json!({
        "id": approved["id"], "title": "x", "values": approved["values"], "changed": ["status"], "source": approved["source"]
    }))).await;
    let after = employee
        .records
        .get("demo", "leave-requests", &request.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.values["status"], "approved");
    assert_eq!(after.updated_by, "hr@acme.com");

    // Too many hops: ignored.
    let mut looped = Envelope::new(
        "employee.leave-requests.created",
        "employee",
        "demo",
        "a@b.co",
        3,
        json!({ "id": "zzz", "title": "Loop", "values": request.values, "changed": [] }),
    );
    looped.hops = crate::events::MAX_HOPS;
    hr.send(looped).await;
    assert_eq!(hr.get("/api/o/demo/m/leave").await.1["total"], 1);
    hr.drop().await;
    employee.drop().await;
}

#[tokio::test]
async fn logs_and_analytics_keep_events() {
    let logs = Harness::new(&portal("logs"), false, false).await;
    let analytics = Harness::new(&portal("analytics"), false, false).await;
    for h in [&logs, &analytics] {
        h.send(org_event("demo", 5, "Demo")).await;
        h.send(Envelope::new(
            "crm.deals.created",
            "crm",
            "demo",
            "asha@acme.com",
            0,
            json!({ "id": "1", "title": "Big deal", "values": {}, "changed": [] }),
        ))
        .await;
        h.send(Envelope::new(
            "crm.deals.updated",
            "crm",
            "demo",
            "asha@acme.com",
            0,
            json!({ "id": "1", "title": "Big deal", "values": {}, "changed": [] }),
        ))
        .await;
    }
    let (s, ev) = logs
        .get("/api/o/demo/events?type=crm.deals&pageSize=10")
        .await;
    assert_eq!(s, StatusCode::OK, "{ev}");
    assert_eq!(ev["total"], 2);
    assert_eq!(ev["items"][0]["type"], "crm.deals.updated");
    assert_eq!(logs.get("/api/o/demo/events?q=org").await.1["total"], 1);
    let all = logs.get("/api/o/demo/events?source=superadmin").await.1;
    assert_eq!(all["items"][0]["data"]["logo"]["data"], "(image)");
    assert_eq!(
        logs.get("/api/o/demo/activity").await.0,
        StatusCode::NOT_FOUND
    );

    let (s, act) = analytics.get("/api/o/demo/activity?days=7").await;
    assert_eq!(s, StatusCode::OK, "{act}");
    let totals = act["totals"].as_array().unwrap();
    assert_eq!(
        totals[0],
        json!({ "source": "crm", "name": "CRM", "count": 2 })
    );
    assert_eq!(act["charts"][0]["labels"].as_array().unwrap().len(), 7);
    assert_eq!(
        analytics.get("/api/o/demo/members").await.0,
        StatusCode::NOT_FOUND
    );
    logs.drop().await;
    analytics.drop().await;
}

#[tokio::test]
async fn every_portal_serves_its_overview() {
    for app in &crate::catalog::catalog().apps {
        let h = Harness::new(&portal(&app.id), false, false).await;
        let (s, summary) = h.get("/api/o/demo/summary?tz=UTC&today=2026-12-12").await;
        assert_eq!(s, StatusCode::OK, "{}: {summary}", app.id);
        assert_eq!(
            summary["kpis"].as_array().unwrap().len(),
            h.records.def.kpis.len()
        );
        for m in &h.records.def.modules {
            assert_eq!(
                h.get(&format!("/api/o/demo/m/{}", m.id)).await.0,
                StatusCode::OK
            );
        }
        h.drop().await;
    }
}

#[tokio::test]
async fn health_check_mode_probes_the_server() {
    let h = Harness::new(crate::testdata::SAMPLE, false, false).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(axum::serve(listener, h.app.clone()).into_future());
    let ok = tokio::task::spawn_blocking(move || crate::healthcheck(port))
        .await
        .unwrap();
    assert_eq!(ok, std::process::ExitCode::SUCCESS);
    let closed = tokio::task::spawn_blocking(|| crate::healthcheck(1))
        .await
        .unwrap();
    assert_eq!(closed, std::process::ExitCode::FAILURE);
    h.drop().await;
}

#[test]
fn auth_rejects_without_key() {
    assert!(Auth::sso(b"").is_err());
}

/// A real RabbitMQ round trip (`TEST_AMQP_URL`, set in CI): CRM wins a deal, Finance gets a draft invoice.
#[tokio::test]
async fn events_travel_through_rabbitmq() {
    let Ok(url) = std::env::var("TEST_AMQP_URL") else {
        eprintln!("TEST_AMQP_URL not set: skipping the RabbitMQ round trip");
        return;
    };
    let crm = Harness::new(&portal("crm"), false, true).await;
    let finance = Harness::new(&portal("finance"), false, true).await;
    for h in [&crm, &finance] {
        tokio::spawn(events::run(
            h.records.clone(),
            url.clone(),
            Arc::new(EventStatus::default()),
        ));
    }
    tokio::time::sleep(std::time::Duration::from_secs(3)).await; // queues declared and bound
    let values = json!({ "name": "Website rebuild", "company": "Acme", "value": 150000, "stage": "proposal" });
    let actor = crate::records::Actor::person("asha@acme.com");
    let deal = crm
        .records
        .create("demo", "deals", values.as_object().unwrap(), None, &actor)
        .await
        .unwrap();
    let mut won = deal.values.clone();
    won.insert("stage".into(), json!("won"));
    crm.records
        .update("demo", "deals", &deal.id, &won, deal.version, &actor)
        .await
        .unwrap();
    let mut invoices = Value::Null;
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        invoices = finance.get("/api/o/demo/m/invoices").await.1;
        if invoices["total"] == 1 {
            break;
        }
    }
    assert_eq!(invoices["total"], 1, "{invoices}");
    assert_eq!(invoices["items"][0]["values"]["status"], "draft");
    assert_eq!(
        invoices["items"][0]["source"],
        format!("crm.deals:{}", deal.id)
    );
    assert_eq!(
        crm.records
            .db
            .collection::<Document>(OUTBOX)
            .count_documents(doc! {})
            .await
            .unwrap(),
        0
    );
    crm.drop().await;
    finance.drop().await;
}

/// `owner` modules: members see, change and count only their own records; admins see everyone's.
#[tokio::test]
async fn members_see_only_their_own_records_of_owned_modules() {
    let h = Harness::new(crate::testdata::OWNED, true, false).await;
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(member_event(
        "acme",
        "asha@acme.com",
        "member",
        &["employee"],
        1,
    ))
    .await;
    h.send(member_event(
        "acme",
        "ravi@acme.com",
        "member",
        &["employee"],
        1,
    ))
    .await;
    h.send(member_event("acme", "boss@acme.com", "admin", &[], 1))
        .await;
    let (asha, ravi, boss) = (
        sso("asha@acme.com", false),
        sso("ravi@acme.com", false),
        sso("boss@acme.com", false),
    );
    let base = "/api/o/acme/m/claims";
    let add = |who: &str, title: &str, for_whom: &str, amount: f64| {
        let who = who.to_owned();
        let body = json!({ "values": { "title": title, "employee": for_whom, "amount": amount } });
        let h = &h;
        async move { h.call(Method::POST, base, Some(body), Some(&who)).await }
    };
    // A member's own email goes in, whatever they send.
    let (s, mine) = add(&asha, "Taxi", "ravi@acme.com", 100.0).await;
    assert_eq!(s, StatusCode::CREATED, "{mine}");
    assert_eq!(mine["values"]["employee"], "asha@acme.com");
    let (_, theirs) = add(&ravi, "Lunch", "ravi@acme.com", 50.0).await;
    // An admin may write for anyone.
    let (_, by_boss) = add(&boss, "Hotel", "ravi@acme.com", 900.0).await;
    assert_eq!(by_boss["values"]["employee"], "ravi@acme.com");

    let list = |who: String| {
        let h = &h;
        async move { h.call(Method::GET, base, None, Some(&who)).await.1 }
    };
    assert_eq!(list(asha.clone()).await["total"], 1);
    assert_eq!(list(ravi.clone()).await["total"], 2);
    assert_eq!(list(boss.clone()).await["total"], 3);

    let other = format!("{base}/{}", theirs["id"].as_str().unwrap());
    for (method, body) in [
        (Method::GET, None),
        (
            Method::PUT,
            Some(
                json!({ "values": { "title": "Mine now", "employee": "asha@acme.com" }, "version": 1 }),
            ),
        ),
        (Method::DELETE, None),
    ] {
        let (s, _) = h.call(method.clone(), &other, body, Some(&asha)).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{method}");
    }
    // Editing their own record cannot hand it to someone else.
    let own = format!("{base}/{}", mine["id"].as_str().unwrap());
    let (s, edited) = h
        .call(
            Method::PUT,
            &own,
            Some(json!({ "values": { "title": "Taxi home", "employee": "ravi@acme.com", "amount": 120 }, "version": 1 })),
            Some(&asha),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{edited}");
    assert_eq!(edited["values"]["employee"], "asha@acme.com");

    let total = |who: String| {
        let h = &h;
        async move {
            h.call(
                Method::GET,
                "/api/o/acme/summary?today=2026-12-12",
                None,
                Some(&who),
            )
            .await
            .1["kpis"][0]["value"]
                .clone()
        }
    };
    assert_eq!(total(asha).await, json!(120.0));
    assert_eq!(total(ravi).await, json!(950.0));
    assert_eq!(total(boss).await, json!(1070.0));
    h.drop().await;
}

/// `"writes": "extension"`: the generic API refuses every write with 403 (reads still work); `Records` (what the
/// extension and reactions use) still writes.
#[tokio::test]
async fn extension_written_modules_refuse_generic_writes() {
    let locked = crate::testdata::SAMPLE.replacen(
        r#""titleField": "name""#,
        r#""titleField": "name", "writes": "extension""#,
        1,
    );
    let h = Harness::new(&locked, false, false).await;
    let base = "/api/o/demo/m/deals";
    let (s, err) = h
        .post(
            base,
            json!({ "values": { "name": "Forged", "stage": "won" } }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{err}");
    assert!(err["error"].as_str().unwrap().contains("Deals"), "{err}");
    let made = h
        .records
        .create(
            "demo",
            "deals",
            json!({ "name": "Real", "stage": "new" })
                .as_object()
                .unwrap(),
            None,
            &crate::records::Actor::person("ext@portal"),
        )
        .await
        .unwrap();
    let path = format!("{base}/{}", made.id);
    let (s, got) = h.get(&path).await;
    assert_eq!(s, StatusCode::OK, "{got}");
    assert_eq!(h.get(base).await.1["total"], 1);
    let (s, _) = h
        .put(
            &path,
            json!({ "values": { "name": "Real", "stage": "won" }, "version": 1 }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = h
        .call(Method::DELETE, &format!("{path}?version=1"), None, None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = h
        .call(Method::POST, &format!("{path}/restore"), None, None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let after = h
        .records
        .get("demo", "deals", &made.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (after.version, after.values["stage"].clone()),
        (1, json!("new"))
    );
    h.drop().await;
}

/// An extension with one guarded and one public write route.
struct Public;

impl crate::extension::Extension for Public {
    fn routes(self: Arc<Self>) -> axum::Router<crate::http::AppState> {
        axum::Router::new().route("/demo/guarded", axum::routing::post(|| async { "ok" }))
    }
    fn public_routes(self: Arc<Self>) -> axum::Router<crate::http::AppState> {
        axum::Router::new().route(
            "/demo/ping/{org}",
            axum::routing::post(
                |axum::extract::State(s): axum::extract::State<crate::http::AppState>,
                 axum::extract::Path(org): axum::extract::Path<String>,
                 headers: axum::http::HeaderMap| async move {
                    let ip = crate::ratelimit::client_ip(&headers);
                    s.limiter
                        .check(
                            "ping",
                            ip.as_deref(),
                            &org,
                            crate::ratelimit::Limit::per_minute(2, 100),
                        )
                        .map(|()| "pong")
                },
            ),
        )
    }
}

async fn raw(
    h: &Harness,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
) -> axum::response::Response {
    let mut req = Request::builder().method(method).uri(path);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    h.app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

/// Public write routes answer other sites (CORS, no write guard) and are rate limited per IP; the extension's other
/// routes keep the guard.
#[tokio::test]
async fn public_routes_take_other_origins_and_rate_limits() {
    let h = Harness::with_ext(
        crate::testdata::SAMPLE,
        false,
        false,
        Some(Arc::new(Public)),
    )
    .await;
    let evil = [
        ("origin", "https://elsewhere.example"),
        ("x-real-ip", "203.0.113.7"),
    ];
    let res = raw(&h, Method::POST, "/api/demo/ping/acme", &evil).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["access-control-allow-origin"], "*");
    assert!(
        res.headers()
            .get("access-control-allow-credentials")
            .is_none()
    );
    let pre = raw(&h, Method::OPTIONS, "/api/demo/ping/acme", &evil).await;
    assert_eq!(pre.status(), StatusCode::NO_CONTENT);
    assert!(
        pre.headers()["access-control-allow-methods"]
            .to_str()
            .unwrap()
            .contains("POST")
    );
    assert!(
        pre.headers()["access-control-allow-headers"]
            .to_str()
            .unwrap()
            .contains("x-analytics-key")
    );
    // The third call from one address in a minute is refused; another address still gets in.
    assert_eq!(
        raw(&h, Method::POST, "/api/demo/ping/acme", &evil)
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        raw(&h, Method::POST, "/api/demo/ping/acme", &evil)
            .await
            .status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    let other = [("x-real-ip", "203.0.113.8")];
    assert_eq!(
        raw(&h, Method::POST, "/api/demo/ping/acme", &other)
            .await
            .status(),
        StatusCode::OK
    );
    // Guarded routes stay guarded and send no CORS headers.
    let res = raw(&h, Method::POST, "/api/demo/guarded", &evil).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert!(res.headers().get("access-control-allow-origin").is_none());
    let res = raw(
        &h,
        Method::POST,
        "/api/demo/guarded",
        &[("x-portal-request", "1")],
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    // So do the engine's own writes.
    let res = raw(&h, Method::POST, "/api/o/demo/m/deals", &evil).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    h.drop().await;
}

#[tokio::test]
async fn the_plan_of_an_organization_decides_which_portals_open_and_until_when() {
    let h = Harness::new(crate::testdata::SAMPLE, true, false).await;
    let tell = async |version: i64, plan: Value| {
        let mut e = org_event("acme", version, "Acme");
        e.data["plan"] = plan;
        h.send(e).await;
    };
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(member_event("acme", "olu@acme.com", "owner", &[], 1))
        .await;
    let olu = sso("olu@acme.com", false);
    let open = async |who: &str| {
        let (status, body) = h
            .call(Method::GET, "/api/o/acme/m/deals", None, Some(who))
            .await;
        (
            status,
            body["error"].as_str().unwrap_or_default().to_owned(),
        )
    };
    assert_eq!(open(&olu).await.0, StatusCode::OK, "no plan, no limits");

    tell(
        2,
        json!({ "name": "Start", "portals": ["admin", "hr"], "endsAt": null, "aiMonthlyUsd": 5 }),
    )
    .await;
    let (status, why) = open(&olu).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        why.starts_with("This app is not in the Start plan"),
        "{why}"
    );
    let (_, session) = h.call(Method::GET, "/api/session", None, Some(&olu)).await;
    assert_eq!(session["orgs"], json!([]));
    let stopped = json!([{ "slug": "acme", "name": "Acme", "plan": "Start", "ended": false, "role": "owner" }]);
    assert_eq!(session["stopped"], stopped);
    let root = sso("root@dashapp.cloud", true);
    assert_eq!(open(&root).await.0, StatusCode::OK, "the platform team");
    let (_, stranger) = open(&sso("eve@globex.com", false)).await;
    assert!(stranger.starts_with("You do not have access"), "{stranger}");
    let plan = crate::tenancy::plan(&h.records.db, "acme").await.unwrap();
    assert_eq!(plan.unwrap().ai_monthly_usd, Some(5.0));

    tell(
        3,
        json!({ "name": "Start", "portals": ["admin", "crm"], "endsAt": "2099-01-01T00:00:00Z" }),
    )
    .await;
    assert_eq!(open(&olu).await.0, StatusCode::OK);
    let (_, session) = h.call(Method::GET, "/api/session", None, Some(&olu)).await;
    assert_eq!(session["orgs"][0]["portals"], json!(["admin", "crm"]));
    assert_eq!(session["stopped"], json!([]));
    tell(
        4,
        json!({ "name": "Start", "portals": null, "endsAt": "2020-01-01T00:00:00.000Z" }),
    )
    .await;
    let (status, why) = open(&olu).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        why.contains("Start plan of this organization has ended"),
        "{why}"
    );
    tell(5, Value::Null).await;
    assert_eq!(open(&olu).await.0, StatusCode::OK, "the plan was taken off");
    h.drop().await;
}
