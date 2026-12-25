//! The Admin API end to end against MongoDB (`TEST_MONGODB_URI`): an organization owner manages roles, approvals,
//! settings, categories and email checks; a plain member may read but not write, and nobody approves their own
//! request. Email checks run through a fake verifier, so no test touches the network.

use crate::Admin;
use crate::email::tests::Fake;
use crate::email::{Rcpt, SmtpAnswer};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use portal_engine::seal::{DEV_KEY, Sealer};
use portal_engine::setup;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

mod access_requests;
mod addresses;
mod areas;
mod awards;
mod call_records;
mod chat;
mod chat_files;
mod code_channels;
mod export;
mod health;
mod identity;
mod live;
mod onboarding;
mod payments;
mod people;
mod place;
mod places;
mod plans;
mod requests;
mod roles;
mod share;
mod signals;
mod signup;
mod waitlist;

const DEFINITION: &str = include_str!("../../portal.json");
const ORG: &str = "acme";

struct World {
    h: Harness,
    owner: String,
    admin: String,
    member: String,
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
                &format!("/api/o/{ORG}/admin{path}"),
                body,
                Some(who),
            )
            .await
    }

    async fn seed(&self, module: &str, by: &str, values: Value) -> (String, i64) {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        let v = self
            .h
            .records
            .create(ORG, module, &values, None, &Actor::person(by))
            .await
            .unwrap_or_else(|e| panic!("seed {module}: {} {:?}", e.message, e.extra));
        (v.id, v.version)
    }
}

async fn world() -> World {
    world_with(false).await
}

/// `events`: a world that speaks to other portals, which asking the AI needs.
async fn world_with(events: bool) -> World {
    let mut fake = Fake::with(
        "acme.com",
        Some(SmtpAnswer {
            mailbox: Rcpt::Accepted,
            catch_all: false,
        }),
    );
    let gone = Fake::with(
        "gone.com",
        Some(SmtpAnswer {
            mailbox: Rcpt::Rejected,
            catch_all: false,
        }),
    );
    fake.servers.extend(gone.servers);
    fake.answers.extend(gone.answers);
    let ext = Admin {
        verifier: Arc::new(fake),
        sealer: Some(Sealer::from_base64(DEV_KEY, "DEV_KEY").unwrap()),
    };
    let h = Harness::with_ext(DEFINITION, true, events, Some(Arc::new(ext))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    for (email, role) in [
        ("owner@acme.com", "owner"),
        ("admin@acme.com", "admin"),
        ("member@acme.com", "member"),
    ] {
        h.send(member_event(ORG, email, role, &["admin"], 1)).await;
    }
    World {
        h,
        owner: sso("owner@acme.com", false),
        admin: sso("admin@acme.com", false),
        member: sso("member@acme.com", false),
    }
}

#[tokio::test]
async fn roles_keep_a_clean_permission_matrix() {
    let w = world().await;
    let (id, version) = w
        .seed(
            "roles",
            "owner@acme.com",
            json!({ "name": "Finance team", "key": "finance", "status": "active" }),
        )
        .await;
    let path = format!("/roles/{id}/permissions");

    let body = json!({ "permissions": { "finance": "manage", "hr": "view", "crm": "none" }, "version": version });
    let (s, _) = w
        .call(&w.member, Method::PUT, &path, Some(body.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "members cannot change roles");

    let (s, v) = w.call(&w.owner, Method::PUT, &path, Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["values"]["permissionCount"], 2, "none is not stored");
    let stored: Value = serde_json::from_str(v["values"]["permissions"].as_str().unwrap()).unwrap();
    assert_eq!(stored, json!({ "finance": "manage", "hr": "view" }));

    let bad =
        json!({ "permissions": { "nowhere": "view", "hr": "owner" }, "version": v["version"] });
    let (s, e) = w.call(&w.owner, Method::PUT, &path, Some(bad)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");

    let stale = json!({ "permissions": { "hr": "edit" }, "version": version });
    let (s, _) = w.call(&w.owner, Method::PUT, &path, Some(stale)).await;
    assert_eq!(s, StatusCode::CONFLICT, "an old version is refused");

    let (s, a) = w
        .call(&w.member, Method::GET, "/access?keys=finance", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(a["portals"]["finance"], "manage");
    assert_eq!(a["portals"]["crm"], "none");
    w.h.drop().await;
}

#[tokio::test]
async fn a_system_role_stays() {
    let w = world().await;
    let (sys, _) = w
        .seed(
            "roles",
            "owner@acme.com",
            json!({ "name": "Owner", "key": "owner", "system": true }),
        )
        .await;
    let (custom, version) = w
        .seed(
            "roles",
            "owner@acme.com",
            json!({ "name": "Support", "key": "support" }),
        )
        .await;
    let (s, _) = w
        .call(&w.owner, Method::DELETE, &format!("/roles/{sys}"), None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/roles/{custom}?version={version}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    w.h.drop().await;
}

#[tokio::test]
async fn approvals_are_decided_once_and_never_by_the_requester() {
    let w = world().await;
    let (mine, v1) = w
        .seed(
            "approvals",
            "owner@acme.com",
            json!({ "title": "New laptop", "type": "purchase", "requestedBy": "admin@acme.com" }),
        )
        .await;
    let path = format!("/approvals/{mine}/decide");
    let approve =
        |version: i64| json!({ "decision": "approve", "notes": "  ok  ", "version": version });

    let (s, _) = w
        .call(&w.member, Method::POST, &path, Some(approve(v1)))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "members cannot decide");
    let (s, e) = w
        .call(&w.admin, Method::POST, &path, Some(approve(v1)))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "own request: {e}");

    let (s, v) = w
        .call(&w.owner, Method::POST, &path, Some(approve(v1)))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["values"]["status"], "approved");
    assert_eq!(v["values"]["reviewedBy"], "owner@acme.com");
    assert_eq!(v["values"]["reviewNotes"], "ok");

    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            &path,
            Some(json!({ "decision": "deny", "version": v["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "already reviewed");
    w.h.drop().await;
}

#[tokio::test]
async fn settings_records_are_created_then_kept() {
    let w = world().await;
    let (s, v) = w
        .call(&w.member, Method::GET, "/settings/branding", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["record"].is_null());

    let bad = json!({ "values": { "appName": "", "primaryColor": "blue", "website": "ftp://x" } });
    let (s, e) = w
        .call(&w.owner, Method::PUT, "/settings/branding", Some(bad))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");

    let good = json!({ "values": { "appName": "Acme", "primaryColor": "#5B3DF5", "website": "https://acme.com" } });
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/settings/branding",
            Some(good.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w
        .call(&w.owner, Method::PUT, "/settings/branding", Some(good))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let version = v["record"]["version"].as_i64().unwrap();
    let again =
        json!({ "values": { "appName": "Acme Co", "tagline": "Hello" }, "version": version });
    let (s, v) = w
        .call(&w.owner, Method::PUT, "/settings/branding", Some(again))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["record"]["values"]["appName"], "Acme Co");
    assert_eq!(v["record"]["values"]["primaryColor"], "#5B3DF5", "kept");

    let (s, e) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings/app",
            Some(json!({ "values": { "minSignupAge": 0 } })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    let (s, v) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings/app",
            Some(json!({ "values": { "minSignupAge": 16, "currency": "INR" } })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["record"]["values"]["minSignupAge"], 16);
    w.h.drop().await;
}

/// The Uploads portal owns the upload limits now: what was saved here can still be read, but never changed.
#[tokio::test]
async fn old_upload_settings_are_only_read() {
    let w = world().await;
    let old = json!({ "name": "Portals", "surface": "portals", "maxImageMb": 40 });
    let (id, version) = w.seed("upload-settings", "owner@acme.com", old).await;
    let one = format!("/api/o/{ORG}/m/upload-settings/{id}");
    let (s, v) = w.h.call(Method::GET, &one, None, Some(&w.owner)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["values"]["maxImageMb"], 40);
    let body = json!({ "values": { "name": "Portals", "surface": "portals" }, "version": version });
    let (s, _) =
        w.h.call(Method::PUT, &one, Some(body), Some(&w.owner))
            .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(&w.owner, Method::GET, "/settings/uploads", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn categories_follow_their_levels_and_go_together() {
    let w = world().await;
    let post = |values: Value| Some(json!({ "values": values }));
    let (s, e) = w
        .call(
            &w.owner,
            Method::POST,
            "/categories",
            post(json!({ "name": "Loose", "level": "category" })),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a category needs a parent: {e}"
    );

    let (s, top) = w
        .call(
            &w.owner,
            Method::POST,
            "/categories",
            post(json!({ "name": "Arts & Crafts", "level": "super" })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{top}");
    assert_eq!(top["values"]["slug"], "arts-crafts");
    let top_id = top["id"].as_str().unwrap();

    let (s, mid) = w
        .call(
            &w.owner,
            Method::POST,
            "/categories",
            post(json!({ "name": "Pottery", "level": "category", "parent": top_id })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{mid}");
    let mid_id = mid["id"].as_str().unwrap();
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            "/categories",
            post(json!({ "name": "Wheel", "level": "sub", "parent": mid_id })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);

    let (s, e) = w
        .call(
            &w.owner,
            Method::POST,
            "/categories",
            post(json!({ "name": "pottery", "level": "category", "parent": top_id })),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "sibling with that name: {e}"
    );
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            "/categories",
            post(json!({ "name": "Glaze", "level": "sub", "parent": top_id })),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a sub-category's parent is a category"
    );

    let (s, v) = w
        .call(&w.owner, Method::PUT, &format!("/categories/{mid_id}"), Some(json!({ "values": { "name": "Ceramics", "level": "super" }, "version": mid["version"] })))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["values"]["slug"], "ceramics");
    assert_eq!(v["values"]["level"], "category", "the level stays");

    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/categories/{top_id}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, d) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/categories/{top_id}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(d["deleted"], 3);
    let left =
        w.h.records
            .all(ORG, "categories", &Map::new())
            .await
            .unwrap();
    assert!(left.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn email_checks_are_logged_and_counted() {
    let w = world().await;
    let check = |email: &str| Some(json!({ "email": email }));
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/email-validations",
            check("a@acme.com"),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = w
        .call(
            &w.owner,
            Method::POST,
            "/email-validations",
            check("not an email"),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");

    let (s, ok) = w
        .call(
            &w.owner,
            Method::POST,
            "/email-validations",
            check(" Asha@Acme.com "),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{ok}");
    assert_eq!(ok["record"]["values"]["email"], "asha@acme.com");
    assert_eq!(ok["record"]["values"]["verdict"], "valid");
    assert_eq!(ok["checks"].as_array().unwrap().len(), 9);

    let (s, bad) = w
        .call(
            &w.owner,
            Method::POST,
            "/email-validations",
            check("nobody@gone.com"),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(bad["record"]["values"]["verdict"], "invalid");

    let (s, nomx) = w
        .call(
            &w.admin,
            Method::POST,
            "/email-validations",
            check("x@nowhere.example"),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(nomx["record"]["values"]["acceptsMail"], false);

    let id = ok["record"]["id"].as_str().unwrap();
    let (s, again) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/email-validations/{id}/revalidate"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{again}");
    assert_eq!(again["record"]["values"]["revalidatedFrom"], id);

    let (s, stats) = w
        .call(
            &w.member,
            Method::GET,
            "/email-validations/stats?days=7",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(stats["total"], 4);
    assert_eq!(stats["verdicts"]["valid"], 2);
    assert_eq!(stats["verdicts"]["invalid"], 2);

    // What the latest check says about each address, for the badge in a table; owners and admins only.
    let ask = "/email-validations/statuses?emails=ASHA@acme.com,nobody@gone.com,never@acme.com";
    let (s, _) = w.call(&w.member, Method::GET, ask, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, said) = w.call(&w.admin, Method::GET, ask, None).await;
    assert_eq!(s, StatusCode::OK, "{said}");
    let want = json!({ "asha@acme.com": { "status": "verified" }, "nobody@gone.com": { "status": "invalid" } });
    assert_eq!(said["statuses"], want);
    let many = vec!["a@acme.com"; 201].join(",");
    let (s, _) = w
        .call(
            &w.admin,
            Method::GET,
            &format!("/email-validations/statuses?emails={many}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, none) = w
        .call(&w.admin, Method::GET, "/email-validations/statuses", None)
        .await;
    assert!(
        s == StatusCode::OK && none["statuses"] == json!({}),
        "{none}"
    );
    w.h.drop().await;
}

/// Roles, approvals, settings, categories and email checks change only through the Admin API: the generic module
/// API refuses them (a member could otherwise forge a role with every permission, or an approved request).
#[tokio::test]
async fn admin_records_change_only_through_the_admin_api() {
    let w = world().await;
    for (module, values) in [
        (
            "roles",
            json!({ "name": "Root", "key": "root", "permissions": "{\"admin\":\"manage\"}" }),
        ),
        (
            "approvals",
            json!({ "title": "Raise", "type": "other", "status": "approved" }),
        ),
        ("categories", json!({ "name": "Food", "level": "super" })),
        ("email-validations", json!({ "email": "a@acme.com" })),
    ] {
        let (s, e) =
            w.h.call(
                Method::POST,
                &format!("/api/o/{ORG}/m/{module}"),
                Some(json!({ "values": values })),
                Some(&w.owner),
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{module}: {e}");
    }

    // Roles: managers create and edit them; the key stays, a system role keeps its name, permissions start empty.
    let body = json!({ "values": { "name": "Ops", "key": "ops", "status": "active", "permissions": "{\"admin\":\"manage\"}", "system": true } });
    let (s, _) = w
        .call(&w.member, Method::POST, "/roles", Some(body.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, ops) = w.call(&w.owner, Method::POST, "/roles", Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{ops}");
    assert_eq!(ops["values"]["permissionCount"], 0);
    assert_eq!(ops["values"]["system"], false);
    let (s, ops2) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/roles/{}", ops["id"].as_str().unwrap()),
            Some(json!({ "values": { "name": "Operations", "key": "hacked", "permissionCount": 9 }, "version": ops["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{ops2}");
    assert_eq!(
        (
            ops2["values"]["name"].as_str(),
            ops2["values"]["key"].as_str(),
            ops2["values"]["permissionCount"].as_i64()
        ),
        (Some("Operations"), Some("ops"), Some(0))
    );
    let (sys, version) = w
        .seed(
            "roles",
            "owner@acme.com",
            json!({ "name": "Owner", "key": "owner", "system": true }),
        )
        .await;
    let (_, kept) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/roles/{sys}"),
            Some(
                json!({ "values": { "name": "Me", "description": "Runs it" }, "version": version }),
            ),
        )
        .await;
    assert_eq!(kept["values"]["name"], "Owner");
    assert_eq!(kept["values"]["description"], "Runs it");

    // Approvals: any member raises one; it starts pending and asked by them, whatever they send.
    let (s, raised) = w
        .call(
            &w.member,
            Method::POST,
            "/approvals",
            Some(json!({ "values": { "title": "New chair", "type": "purchase", "status": "approved", "requestedBy": "owner@acme.com", "reviewedBy": "owner@acme.com" } })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{raised}");
    assert_eq!(raised["values"]["status"], "pending");
    assert_eq!(raised["values"]["requestedBy"], "member@acme.com");
    assert!(raised["values"]["reviewedBy"].is_null());
    w.h.drop().await;
}

/// A portal that starts asks for a snapshot: it gets the currency of the organizations that chose their own.
#[tokio::test]
async fn a_portal_that_starts_hears_the_organizations_currency() {
    let w = world().await;
    let ask = || Envelope::new(setup::SNAPSHOT_REQUEST, "crm", "", "", 0, json!({}));
    let outbox = w.h.records.coll("_outbox");
    w.h.send(ask()).await;
    assert!(outbox.find_one(Default::default()).await.unwrap().is_none());

    let body = json!({ "values": { "name": "App settings", "dateFormat": "dd MMM yyyy", "timeFormat": "HH:mm",
        "timeZone": "Asia/Dubai", "currency": "AED", "minSignupAge": 18 } });
    let (s, v) = w
        .call(&w.owner, Method::PUT, "/settings/app", Some(body))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    w.h.send(ask()).await;
    w.h.send(ask()).await; // the same version of the settings is one event, however often portals ask
    assert_eq!(outbox.count_documents(Default::default()).await.unwrap(), 1);
    let row = outbox.find_one(Default::default()).await.unwrap().unwrap();
    let ev: Envelope = serde_json::from_str(row.get_str("body").unwrap()).unwrap();
    assert_eq!(ev.kind, "admin.app-settings.snapshot");
    assert_eq!(
        (ev.org_id.as_str(), &ev.data["values"]),
        (ORG, &json!({ "currency": "AED" }))
    );
    w.h.send(ev).await;
    assert_eq!(w.h.records.currency(ORG), "AED");
    w.h.drop().await;
}
