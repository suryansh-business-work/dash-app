//! Records of another portal with a key, end to end: this portal, and the CRM behind it with a database of its own, as
//! on the private network. Above all, a key never reaches the records of another organization.

use crate::tests::{ORG, World, world, world_at};
use axum::Router;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::internal;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};

const CRM: &str = include_str!("../../../crm/portal.json");
const DEALS: &str = "/records/crm/deals";
const OLGA: &str = "olga@acme.com";

struct Two {
    w: World,
    crm: Harness,
}

/// This portal and the CRM, both knowing Acme (Olga owns it, Adam is an admin) and Beta (Bea owns it).
async fn two() -> Two {
    let crm = Harness::new(CRM, true, true).await;
    let inside = Router::new()
        .nest("/api", internal::routes())
        .with_state(crm.state.clone())
        .fallback_service(crm.app.clone());
    let app = Router::new().nest_service("/crm", inside);
    let at = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = at.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(at, app).await });
    let w = world_at(None, Some(format!("http://{address}/{{id}}"))).await;
    w.h.hear_definitions().await;
    crm.send(org_event(ORG, 1, "Acme")).await;
    crm.send(org_event("beta", 1, "Beta")).await;
    crm.send(member_event(ORG, OLGA, "owner", &["crm"], 1))
        .await;
    crm.send(member_event("beta", "bea@beta.com", "owner", &["crm"], 1))
        .await;
    for h in [&w.h, &crm] {
        h.send(member_event(ORG, "adam@acme.com", "admin", &["crm"], 1))
            .await;
    }
    Two { w, crm }
}

impl Two {
    async fn key(&self, records: Value) -> String {
        let body = json!({ "name": "App", "records": records });
        self.w.make_key(body).await.1
    }

    async fn call(&self, key: &str, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let (s, _, body) = self.w.api(method, path, Some(key), body).await;
        (s.as_u16(), body)
    }

    async fn drop(self) {
        self.w.h.drop().await;
        self.crm.drop().await;
    }
}

fn deal(name: &str) -> Value {
    json!({ "values": { "name": name, "company": "Asha Traders", "value": 1000 } })
}

#[tokio::test]
async fn a_key_uses_records_only_where_it_was_allowed() {
    let t = two().await;
    let (id, plain) =
        t.w.make_key(json!({ "name": "Plain", "scopes": ["read", "write", "events", "webhooks"] }))
            .await;
    for (method, body) in [("GET", None), ("POST", Some(deal("x")))] {
        let (s, no) = t.call(&plain, method, DEALS, body).await;
        assert_eq!((s, &no["code"]), (403, &json!("insufficient_scope")));
    }
    let (_, me) = t.call(&plain, "GET", "/whoami", None).await;
    assert_eq!(me["key"]["records"], json!({}));

    let reads = t.key(json!({ "crm": "read", "hr": "write" })).await;
    let (s, page) = t.call(&reads, "GET", DEALS, None).await;
    assert_eq!((s, &page["total"]), (200, &json!(0)), "{page}");
    let (s, no) = t.call(&reads, "POST", DEALS, Some(deal("x"))).await;
    assert_eq!((s, &no["code"]), (403, &json!("insufficient_scope")));

    // Opened later, and closed again: it counts with the next call.
    let path = format!("/keys/{id}/records");
    let set = async |who: &str, body: Value| t.w.call(who, Method::PUT, &path, Some(body)).await;
    let open = json!({ "records": { "crm": "write" }, "version": 1 });
    assert_eq!(
        set(&t.w.member, open.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, saved) = set(&t.w.owner, open.clone()).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["key"]["values"]["recordsBy"], OLGA);
    assert_eq!(set(&t.w.owner, open).await.0, StatusCode::CONFLICT);
    assert_eq!(t.call(&plain, "POST", DEALS, Some(deal("x"))).await.0, 201);
    let shut = json!({ "records": {}, "version": 2 });
    let (_, saved) = set(&t.w.owner, shut).await;
    assert_eq!(saved["key"]["values"]["recordsBy"], Value::Null);
    assert_eq!(t.call(&plain, "GET", DEALS, None).await.0, 403);
    t.drop().await;
}

#[tokio::test]
async fn an_app_reads_makes_and_changes_records() {
    let t = two().await;
    let key = t.key(json!({ "crm": "write" })).await;
    let mut new = deal("Asha Rao");
    new["reference"] = json!(1042);
    let (s, made) = t.call(&key, "POST", DEALS, Some(new.clone())).await;
    assert_eq!((s, &made["repeated"]), (201, &json!(false)), "{made}");
    new["reference"] = json!("1042");
    let (s, again) = t.call(&key, "POST", DEALS, Some(new)).await;
    assert_eq!((s, &again["id"]), (200, &made["id"]), "{again}");
    let path = format!("{DEALS}/{}", made["id"].as_str().unwrap());
    let (_, found) = t
        .call(&key, "GET", &format!("{DEALS}?q=Asha&f.stage=nope"), None)
        .await;
    assert_eq!(found["code"], "bad_request", "{found}");
    let (_, found) = t.call(&key, "GET", &format!("{DEALS}?q=Asha"), None).await;
    assert_eq!(found["total"], 1);

    let change = json!({ "values": { "value": 2000 }, "version": 1 });
    let (s, two) = t.call(&key, "POST", &path, Some(change.clone())).await;
    assert_eq!((s, &two["version"]), (200, &json!(2)), "{two}");
    assert_eq!(two["values"]["name"], "Asha Rao");
    let (s, stale) = t.call(&key, "POST", &path, Some(change)).await;
    assert_eq!((s, &stale["code"]), (409, &json!("conflict")));
    let (_, one) = t.call(&key, "GET", &path, None).await;
    assert_eq!(one["values"]["value"], two["values"]["value"]);
    // It is a write like any other there, by the person who allowed the key.
    let id = made["id"].as_str().unwrap();
    let kept = t.crm.records.get(ORG, "deals", id).await.unwrap().unwrap();
    assert_eq!((kept.created_by.as_str(), kept.version), (OLGA, 2));
    assert_eq!(t.crm.told("crm.deals.created").await.len(), 1);

    for (path, body, status, field) in [
        (DEALS, json!({ "values": { "name": "" } }), 422, "name"),
        (DEALS, json!({ "values": { "nope": 1 } }), 422, "nope"),
        (DEALS, json!({ "name": "x" }), 422, "values"),
        (
            DEALS,
            json!({ "values": {}, "reference": "" }),
            422,
            "reference",
        ),
        (path.as_str(), json!({ "values": {} }), 422, "version"),
    ] {
        let (s, e) = t.call(&key, "POST", path, Some(body)).await;
        assert_eq!(s, status, "{e}");
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }
    for path in [
        "/records/crm/none",
        "/records/crm/deals/..",
        "/records/crm/deals/none",
    ] {
        assert_eq!(t.call(&key, "GET", path, None).await.0, 404, "{path}");
    }
    assert_eq!(t.call(&key, "DELETE", &path, None).await.0, 405);

    // The log says which calls, not what stood in the records.
    let logged = json!(t.w.requests().await).to_string();
    assert!(logged.contains(&format!("/api/v1{path}")));
    for value in ["Asha", "Traders"] {
        assert!(!logged.contains(value), "{value}");
    }
    t.drop().await;
}

#[tokio::test]
async fn a_key_never_reaches_another_organization() {
    let t = two().await;
    let acme = t.key(json!({ "crm": "write" })).await;
    let body = json!({ "name": "Theirs", "records": { "crm": "write" } });
    let made =
        t.w.h
            .call(
                Method::POST,
                "/api/o/beta/keys",
                Some(body),
                Some(&t.w.other),
            )
            .await
            .1;
    let beta = made["secret"].as_str().unwrap();
    let mut new = deal("Secret plan");
    new["reference"] = json!("1");
    let (_, ours) = t.call(&acme, "POST", DEALS, Some(new.clone())).await;
    let id = ours["id"].as_str().unwrap();
    let path = format!("{DEALS}/{id}");

    // By id, by list, by search, by a name of the organization anywhere, and by the same reference.
    let change = json!({ "values": { "name": "Mine now" }, "version": 1, "org": ORG });
    assert_eq!(t.call(beta, "GET", &path, None).await.0, 404);
    assert_eq!(t.call(beta, "POST", &path, Some(change)).await.0, 404);
    for query in ["", "?q=Secret", "?org=acme&orgId=acme", "?deleted=1"] {
        let (s, page) = t.call(beta, "GET", &format!("{DEALS}{query}"), None).await;
        assert_eq!((s, &page["total"]), (200, &json!(0)), "{query}: {page}");
    }
    let sly = format!("/records/crm/deals/..%2f..%2f..%2facme%2fm%2fdeals%2f{id}");
    assert_eq!(t.call(beta, "GET", &sly, None).await.0, 404);
    let (s, theirs) = t.call(beta, "POST", DEALS, Some(new)).await;
    assert_eq!((s, &theirs["repeated"]), (201, &json!(false)));
    assert_ne!(theirs["id"], ours["id"]);
    let (_, page) = t.call(&acme, "GET", DEALS, None).await;
    assert_eq!(
        (&page["total"], &page["items"][0]["id"]),
        (&json!(1), &json!(id))
    );
    let kept = t.crm.records.get(ORG, "deals", id).await.unwrap().unwrap();
    assert_eq!(
        (kept.version, &kept.values["name"]),
        (1, &json!("Secret plan"))
    );

    // Nor can an owner of one organization change the key of another.
    let key = made["key"]["id"].as_str().unwrap();
    let access = json!({ "records": {}, "version": 1 });
    let to = format!("/keys/{key}/records");
    let (s, _) = t.w.call(&t.w.owner, Method::PUT, &to, Some(access)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    t.drop().await;
}

#[tokio::test]
async fn a_key_is_worth_no_more_than_the_person_who_allowed_it() {
    let t = two().await;
    let (_, key) =
        t.w.make_key(json!({ "name": "App", "scopes": ["events"], "records": { "crm": "read" } }))
            .await;
    assert_eq!(t.call(&key, "GET", DEALS, None).await.0, 200);
    // The CRM decides for itself, also when this portal has not heard of it yet.
    let gone = Envelope::new(
        "superadmin.member.removed",
        "superadmin",
        ORG,
        "root@dashapp.cloud",
        0,
        json!({ "org": ORG, "email": OLGA }),
    );
    t.crm.send(gone.clone()).await;
    let (s, no) = t.call(&key, "GET", DEALS, None).await;
    assert_eq!((s, &no["code"]), (403, &json!("not_allowed")), "{no}");
    t.crm
        .send(member_event(ORG, OLGA, "owner", &["crm"], 3))
        .await;
    assert_eq!(t.call(&key, "GET", DEALS, None).await.0, 200);

    // No longer an owner here: records are closed, the rest of the key goes on, and the checks say what to do.
    t.w.h
        .send(member_event(ORG, OLGA, "member", &["developers"], 2))
        .await;
    let (s, no) = t.call(&key, "GET", DEALS, None).await;
    assert_eq!((s, &no["code"]), (403, &json!("not_allowed")));
    assert_eq!(t.call(&key, "GET", "/events", None).await.0, 200);
    let adam = sso("adam@acme.com", false);
    let (_, checks) = t.w.call(&adam, Method::POST, "/health/checks", None).await;
    let all = checks["checks"].as_array().unwrap();
    let of_key = all.iter().find(|c| c["name"] == "App").unwrap();
    assert_eq!(of_key["result"], "fail", "{of_key}");

    // Another admin takes it over by rotating it.
    let (_, page) = t.w.call(&adam, Method::GET, "/m/api-keys", None).await;
    let id = page["items"][0]["id"].as_str().unwrap();
    let to = format!("/keys/{id}/rotate");
    let (s, fresh) = t.w.call(&adam, Method::POST, &to, None).await;
    assert_eq!(s, StatusCode::OK, "{fresh}");
    assert_eq!(fresh["key"]["values"]["recordsBy"], "adam@acme.com");
    let secret = fresh["secret"].as_str().unwrap();
    assert_eq!(t.call(secret, "GET", DEALS, None).await.0, 200);
    t.drop().await;
}

#[tokio::test]
async fn access_is_checked_when_it_is_given() {
    let w = world().await;
    w.h.hear_definitions().await;
    let make = async |who: &str, records: Value| {
        let body = json!({ "name": "App", "records": records });
        w.call(who, Method::POST, "/keys", Some(body)).await
    };
    for records in [
        json!({ "nope": "read" }),
        json!({ "developers": "read" }),
        json!({ "crm": "delete" }),
    ] {
        let (s, body) = make(&w.owner, records).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(body["fields"]["records"].is_string(), "{body}");
    }
    let crm = || json!({ "crm": "read" });
    assert_eq!(make(&w.member, crm()).await.0, StatusCode::FORBIDDEN);
    // The platform team is in no organization's member list, so a key could not work as them.
    let team = sso("root@dashapp.cloud", true);
    let (s, body) = make(&team, crm()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(make(&team, json!({})).await.0, StatusCode::CREATED);
    w.h.drop().await;
}

#[tokio::test]
async fn the_limits_hold_and_a_silent_portal_is_said_so() {
    // Nobody listens on port 1.
    let w = world_at(None, Some("http://127.0.0.1:1".into())).await;
    w.h.hear_definitions().await;
    let form =
        json!({ "name": "Tight", "environment": "sandbox", "status": "active", "rateLimit": 2 });
    let client = w.seed("api-clients", form).await;
    let body = json!({ "name": "App", "client": client, "records": { "crm": "read" } });
    let (_, key) = w.make_key(body).await;
    for (status, code) in [
        (503, "unavailable"),
        (503, "unavailable"),
        (429, "rate_limited"),
    ] {
        let (s, _, e) = w.api("GET", DEALS, Some(&key), None).await;
        assert_eq!((s.as_u16(), &e["code"]), (status, &json!(code)));
    }
    assert_eq!(w.requests().await.len(), 3, "every one is logged");
    w.h.drop().await;
}
