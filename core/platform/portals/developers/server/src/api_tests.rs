//! The key API end to end: one form for every answer, scopes that hold, limits per client, the feed, events sent in,
//! and clients made with their key.

use crate::catalogue::ENDPOINTS;
use crate::common::FEED;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::org_event;
use serde_json::{Value, json};

const CLOSED: StatusCode = StatusCode::FORBIDDEN;

async fn key(w: &World, scopes: &[&str]) -> String {
    let body = json!({ "name": "Test key", "scopes": scopes });
    w.make_key(body).await.1
}

/// Something that happened to a lead of the CRM, with one field nobody described.
pub fn lead(org: &str, id: &str, action: &str) -> Envelope {
    let mut ev = Envelope::new(
        &format!("crm.leads.{action}"),
        "crm",
        org,
        "olga@acme.com",
        0,
        json!({
            "id": id, "title": "Asha Rao", "source": null, "changed": ["name", "nothing-we-know"],
            "values": { "name": "Asha Rao", "email": "asha@example.com", "nothing-we-know": "secret" },
        }),
    );
    ev.id = format!("ev-{id}-{action}");
    ev
}

#[tokio::test]
async fn the_index_is_open_and_every_answer_has_one_form() {
    let w = world().await;
    let (s, h, index) = w.api("GET", "", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        index["endpoints"].as_array().unwrap().len(),
        ENDPOINTS.len()
    );
    assert_eq!(h["access-control-allow-origin"], "*");
    assert_eq!(
        h["access-control-expose-headers"],
        "x-correlation-id, retry-after"
    );
    assert_eq!(w.api("GET", "/", None, None).await.0, StatusCode::OK);

    let (s, h, body) = w.api("GET", "/portals", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "missing_key");
    assert_eq!(
        h["x-correlation-id"],
        body["correlationId"].as_str().unwrap()
    );

    let secret = key(&w, &["read", "write"]).await;
    let post = "/incoming-events";
    for (method, path, body, status, code) in [
        ("GET", "/nope", None, 404, "not_found"),
        ("DELETE", "/whoami", None, 405, "method_not_allowed"),
        ("GET", "/events", None, 403, "insufficient_scope"),
        ("POST", post, Some(json!("{oops")), 400, "bad_request"),
        ("POST", post, Some(json!({})), 422, "invalid"),
        ("GET", "/portals/none/modules", None, 404, "not_found"),
    ] {
        let (s, h, answer) = w.api(method, path, Some(&secret), body).await;
        assert_eq!(s.as_u16(), status, "{path}: {answer}");
        assert_eq!(answer["code"], code, "{path}");
        assert!(answer["error"].is_string());
        // The id in the answer finds the call in the log.
        let id = h["x-correlation-id"].to_str().unwrap().to_owned();
        let find = format!("/m/api-requests?q={id}");
        let (_, page) = w.call(&w.owner, Method::GET, &find, None).await;
        assert_eq!(page["total"], 1, "{path}: {page}");
        assert_eq!(page["items"][0]["values"]["statusCode"], status);
    }
    // A browser on another site may ask first.
    let (s, h, _) = w.api("OPTIONS", "/whoami", None, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let allowed = h["access-control-allow-headers"].to_str().unwrap();
    assert!(allowed.contains("x-api-key"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_closed_organization_has_no_api() {
    let w = world().await;
    let secret = key(&w, &["read"]).await;
    let mut closed = org_event(ORG, 2, "Acme");
    closed.data["status"] = json!("suspended");
    w.h.send(closed).await;
    let (s, _, body) = w.api("GET", "/whoami", Some(&secret), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["code"], "invalid_key");
    w.h.drop().await;
}

#[tokio::test]
async fn the_data_model_leaves_out_what_is_private() {
    let w = world().await;
    w.h.hear_definitions().await;
    let secret = key(&w, &["read"]).await;
    let (s, _, body) = w.api("GET", "/portals", Some(&secret), None).await;
    assert_eq!(s, StatusCode::OK);
    let ids: Vec<&str> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert!(
        ids.contains(&"crm") && !ids.contains(&"developers"),
        "{ids:?}"
    );
    let (_, _, body) = w
        .api("GET", "/portals/hr/modules", Some(&secret), None)
        .await;
    let shown = |module: &Value, field: &Value| {
        let items = body["items"].as_array().unwrap();
        let m = items.iter().find(|m| m["id"] == *module);
        m.is_some_and(|m| {
            let fields = m["fields"].as_array().unwrap();
            fields.iter().any(|f| f["key"] == *field)
        })
    };
    let hr = portal_engine::testing::definition_event("hr");
    let (mut open, mut private) = (0, 0);
    for m in hr.data["modules"].as_array().unwrap() {
        for f in m["fields"].as_array().unwrap() {
            if f["private"] == true || m["adminOnly"] == true {
                assert!(!shown(&m["id"], &f["key"]), "{} {}", m["id"], f["key"]);
                private += 1;
            } else {
                assert!(shown(&m["id"], &f["key"]), "{} {}", m["id"], f["key"]);
                open += 1;
            }
        }
    }
    assert!(open > 0 && private > 0);
    let (_, _, body) = w
        .api("GET", "/event-types?portal=crm", Some(&secret), None)
        .await;
    let items = body["items"].as_array().unwrap();
    assert!(items.iter().all(|e| e["portal"] == "crm"));
    assert!(items.iter().any(|e| e["type"] == "crm.leads.created"));
    w.h.drop().await;
}

#[tokio::test]
async fn the_limit_of_a_client_counts_all_its_keys_together() {
    let w = world().await;
    let form =
        json!({ "name": "Tight", "environment": "sandbox", "status": "active", "rateLimit": 3 });
    let client = w.seed("api-clients", form).await;
    let (_, one) = w.make_key(json!({ "name": "One", "client": client })).await;
    let (_, two) = w.make_key(json!({ "name": "Two", "client": client })).await;
    for k in [&one, &two, &one] {
        let (s, ..) = w.api("GET", "/whoami", Some(k), None).await;
        assert_eq!(s, StatusCode::OK);
    }
    let (s, h, body) = w.api("GET", "/whoami", Some(&two), None).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["code"], "rate_limited");
    assert_eq!(h["retry-after"], "60");
    let free = key(&w, &["read"]).await;
    let (s, ..) = w.api("GET", "/whoami", Some(&free), None).await;
    assert_eq!(s, StatusCode::OK);
    let path = format!("/m/api-clients/{client}");
    let (_, client) = w.call(&w.owner, Method::GET, &path, None).await;
    let v = &client["values"];
    assert!(v["lastSuccessAt"].is_string());
    assert!(v["lastError"].as_str().unwrap().starts_with("429"));
    w.h.drop().await;
}

#[tokio::test]
async fn the_feed_keeps_events_for_organizations_that_read_it() {
    let w = world().await;
    w.h.hear_definitions().await;
    let table = || w.h.records.db.collection::<Document>(FEED);
    w.h.send(lead(ORG, "l0", "created")).await;
    let kept = table().count_documents(doc! {}).await.unwrap();
    assert_eq!(kept, 0, "nobody reads");
    let secret = key(&w, &["events"]).await;
    for (id, action) in [("l1", "created"), ("l2", "created"), ("l1", "deleted")] {
        w.h.send(lead(ORG, id, action)).await;
    }
    w.h.send(lead("beta", "b1", "created")).await;
    w.h.send(lead(ORG, "l1", "created")).await; // told twice: kept once

    // They arrived a moment ago; a reader gets them once a second has passed.
    // Recent, and not a fixed day: the database drops what is older than the feed keeps.
    let lately = DateTime::now().timestamp_millis() - 10_000;
    for (id, ms) in [
        ("ev-l1-created", 1),
        ("ev-l2-created", 1),
        ("ev-l1-deleted", 2),
    ] {
        let at = DateTime::from_millis(lately + ms);
        let row = doc! { "_id": format!("{ORG}|{id}") };
        let set = doc! { "$set": { "at": at } };
        table().update_one(row, set).await.unwrap();
    }
    let read = async |query: &str| {
        let path = format!("/events{query}");
        let (s, _, body) = w.api("GET", &path, Some(&secret), None).await;
        assert_eq!(s, StatusCode::OK, "{body}");
        body
    };
    let count = |v: &Value| v["items"].as_array().unwrap().len();
    let first = read("?limit=2").await;
    assert_eq!((count(&first), &first["more"]), (2, &json!(true)));
    let data = &first["items"][0]["data"];
    assert_eq!(data["values"]["name"], "Asha Rao");
    assert!(
        data["values"].get("nothing-we-know").is_none(),
        "only known fields"
    );
    assert_eq!(data["changed"], json!(["name"]));
    let next = first["next"].as_str().unwrap();
    let rest = read(&format!("?limit=2&after={next}")).await;
    assert_eq!((count(&rest), &rest["more"]), (1, &json!(false)));
    let end = rest["next"].as_str().unwrap();
    let none = read(&format!("?after={end}")).await;
    assert_eq!(count(&none), 0);
    assert_eq!(none["next"], end, "the same place again");
    assert_eq!(count(&read("?type=crm.leads.deleted").await), 1);
    assert_eq!(count(&read("?type=crm.leads.*").await), 3);
    assert_eq!(count(&read("?type=crm.deals.*").await), 0);
    let (s, ..) = w
        .api("GET", "/events?after=nonsense", Some(&secret), None)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

#[tokio::test]
async fn events_sent_in_are_kept_once_per_reference() {
    let w = world().await;
    let secret = key(&w, &["write"]).await;
    let send = async |body: Value| {
        w.api("POST", "/incoming-events", Some(&secret), Some(body))
            .await
    };
    let body = json!({ "type": "order.paid", "title": "Order 1042", "reference": "1042", "data": { "total": 1200 } });
    let (s, _, first) = send(body.clone()).await;
    assert_eq!(s, StatusCode::CREATED, "{first}");
    assert_eq!(first["repeated"], false);
    // A number is the same reference as its digits.
    for same in [body, json!({ "type": "order.paid", "reference": 1042 })] {
        let (_, _, again) = send(same).await;
        assert_eq!(
            (&again["id"], &again["repeated"]),
            (&first["id"], &json!(true))
        );
    }
    let (_, _, plain) = send(json!({ "type": "ping" })).await;
    assert_ne!(plain["id"], first["id"]);
    let (_, page) = w
        .call(&w.owner, Method::GET, "/m/incoming-events", None)
        .await;
    assert_eq!(page["total"], 2);
    let (s, _, body) = send(json!({ "type": "x", "data": "y".repeat(10_001) })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["fields"]["data"].is_string());
    // People cannot write them by hand.
    let hand = json!({ "values": { "name": "x", "type": "y" } });
    let (s, _) = w
        .call(&w.owner, Method::POST, "/m/incoming-events", Some(hand))
        .await;
    assert_eq!(s, CLOSED);
    w.h.drop().await;
}

#[tokio::test]
async fn what_the_log_keeps_is_masked() {
    let w = world().await;
    let secret = key(&w, &["write"]).await;
    let data =
        json!({ "email": "asha@example.com", "phone": "+91 98765 43210", "password": "hunter2" });
    let body = json!({ "type": "signup", "data": data });
    let path = "/incoming-events?token=abc";
    w.api("POST", path, Some(&secret), Some(body)).await;
    let logged = w.requests().await;
    let row = &logged[0]["values"];
    let request = row["request"].as_str().unwrap();
    for real in ["asha@", "98765", "hunter2", "abc"] {
        assert!(!request.contains(real), "{real}: {request}");
    }
    assert!(request.contains("a•••@example.com"));
    assert!(row["response"].as_str().unwrap().contains("signup"));
    // Nobody edits or deletes a log.
    let id = logged[0]["id"].as_str().unwrap();
    for (module, id) in [
        ("api-requests", id),
        ("integration-logs", "x"),
        ("webhook-deliveries", "x"),
    ] {
        let path = format!("/m/{module}/{id}");
        let (s, _) = w.call(&w.owner, Method::DELETE, &path, None).await;
        assert_eq!(s, CLOSED, "{module}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_client_comes_with_its_key_and_takes_it_along() {
    let w = world().await;
    let form = json!({ "name": " Billing sync ", "environment": "production", "scopes": ["read"], "rateLimit": 120,
        "contactEmail": "dev@partner.com", "owner": "Partner Ltd" });
    let create = async |who: &str, body: &Value| {
        w.call(who, Method::POST, "/clients", Some(body.clone()))
            .await
    };
    assert_eq!(create(&w.member, &form).await.0, CLOSED);
    let (s, body) = create(&w.owner, &json!({ "name": "" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["fields"]["name"].is_string() && body["fields"]["environment"].is_string());
    let (s, made) = create(&w.owner, &form).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    assert_eq!(made["client"]["values"]["name"], "Billing sync");
    assert_eq!(made["key"]["values"]["name"], "Billing sync key");
    let secret = made["secret"].as_str().unwrap();
    let whoami = async || w.api("GET", "/whoami", Some(secret), None).await;
    let (s, _, me) = whoami().await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(me["key"]["client"], "Billing sync");
    // The same name and environment again: nothing is left half made.
    let (s, _) = create(&w.owner, &form).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let id = made["client"]["id"].as_str().unwrap().to_owned();
    // A key of this client may not have more than the client.
    let more = json!({ "name": "More", "client": id, "scopes": ["events"] });
    let (s, body) = w.call(&w.owner, Method::POST, "/keys", Some(more)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["fields"]["scopes"],
        "The API client may not use: events"
    );

    let mut edited = form.clone();
    edited["rateLimit"] = json!(10);
    edited["version"] = json!(99);
    let path = format!("/clients/{id}");
    let (s, _) = w
        .call(&w.owner, Method::PUT, &path, Some(edited.clone()))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    edited.as_object_mut().unwrap().remove("version");
    let (s, body) = w.call(&w.owner, Method::PUT, &path, Some(edited)).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["client"]["values"]["rateLimit"], 10);

    let status = format!("{path}/status");
    let set = async |s: &str| {
        let body = json!({ "status": s });
        w.call(&w.owner, Method::POST, &status, Some(body)).await.0
    };
    assert_eq!(set("off").await, StatusCode::BAD_REQUEST);
    assert_eq!(set("suspended").await, StatusCode::OK);
    let (s, _, body) = whoami().await;
    assert_eq!((s, &body["code"]), (CLOSED, &json!("client_blocked")));
    let late = json!({ "name": "Late", "client": id });
    let (s, _) = w.call(&w.owner, Method::POST, "/keys", Some(late)).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "no new key for a suspended client"
    );
    assert_eq!(set("active").await, StatusCode::OK);
    assert_eq!(whoami().await.0, StatusCode::OK);
    assert_eq!(set("revoked").await, StatusCode::OK);
    assert_eq!(whoami().await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(set("active").await, StatusCode::BAD_REQUEST, "for good");
    // Another organization does not reach it.
    let (s, _) =
        w.h.call(
            Method::POST,
            &format!("/api/o/beta/clients/{id}/status"),
            Some(json!({ "status": "active" })),
            Some(&w.other),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn endpoints_are_tested_from_the_server_and_logged() {
    let w = world().await;
    w.h.hear_definitions().await;
    let test =
        async |who: &str, body: Value| w.call(who, Method::POST, "/api/test", Some(body)).await;
    let id = |id: &str| json!({ "id": id });
    assert_eq!(test(&w.member, id("whoami")).await.0, CLOSED);
    assert_eq!(test(&w.owner, id("nope")).await.0, StatusCode::NOT_FOUND);
    let (s, _) = test(&w.owner, id("create-webhook")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let modules = |p: &str| json!({ "id": "modules", "params": { "portal": p } });
    let (s, done) = test(&w.owner, modules("hr")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((&done["ok"], &done["status"]), (&json!(true), &json!(200)));
    assert_eq!(done["path"], "/api/v1/portals/hr/modules");
    let (_, failed) = test(&w.owner, modules("none")).await;
    assert_eq!(
        (&failed["ok"], &failed["status"]),
        (&json!(false), &json!(404))
    );
    let (s, all) = w.call(&w.owner, Method::POST, "/api/test-all", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(all["failed"], 0, "{all}");
    let safe = ENDPOINTS.iter().filter(|e| e.safe()).count();
    assert_eq!(all["passed"], safe);
    let id = done["correlationId"].as_str().unwrap();
    let find = format!("/m/integration-logs?q={id}");
    let (_, page) = w.call(&w.member, Method::GET, &find, None).await;
    assert_eq!(page["total"], 1, "{page}");
    assert_eq!(page["items"][0]["values"]["kind"], "api-request");

    let (s, docs) = w.call(&w.member, Method::GET, "/api/catalogue", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(docs["endpoints"].as_array().unwrap().len() > ENDPOINTS.len());
    for list in ["events", "model"] {
        let portals = docs[list].as_array().unwrap();
        assert!(portals.iter().any(|p| p["id"] == "crm"), "{list}");
    }
    let path = "/api/o/acme/api/catalogue";
    let (s, _) = w.h.call(Method::GET, path, None, Some(&w.other)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}
