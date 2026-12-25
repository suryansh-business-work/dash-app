//! The Marketing extension end to end against MongoDB (`TEST_MONGODB_URI`): owners manage, members work, anyone may
//! follow a short link or read the live pop-ups.

use crate::Marketing;
use crate::common::{CLICKS, POPUP_SEEN, STAGE_MOVES};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use tower::ServiceExt;

const DEFINITION: &str = include_str!("../../portal.json");
pub const ORG: &str = "acme";

pub struct World {
    pub h: Harness,
    pub owner: String,
    pub member: String,
}

impl World {
    pub async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/o/{ORG}{path}"), body, Some(who))
            .await
    }

    pub async fn seed(&self, module: &str, values: Value) -> String {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(ORG, module, &values, None, &Actor::person("owner@acme.com"))
            .await
            .unwrap_or_else(|e| panic!("seed {module}: {} {:?}", e.message, e.extra))
            .id
    }

    /// The owner of another organization.
    pub async fn eve(&self) -> String {
        self.h.send(org_event("other", 1, "Other")).await;
        let owner = member_event("other", "eve@other.com", "owner", &["marketing"], 1);
        self.h.send(owner).await;
        sso("eve@other.com", false)
    }

    /// Nobody of another organization does it, here or with the id of something from here.
    pub async fn foreign(&self, method: Method, path: &str, body: Value) {
        let eve = self.eve().await;
        for (org, expect) in [
            (ORG, StatusCode::FORBIDDEN),
            ("other", StatusCode::NOT_FOUND),
        ] {
            let path = format!("/api/o/{org}{path}");
            let body = Some(body.clone());
            let (s, v) = self.h.call(method.clone(), &path, body, Some(&eve)).await;
            assert_eq!(s, expect, "{path}: {v}");
        }
    }

    pub async fn values(&self, module: &str, id: &str) -> Map<String, Value> {
        self.h
            .records
            .get(ORG, module, id)
            .await
            .unwrap()
            .unwrap()
            .values
    }

    /// A request without a session, with extra headers; returns status, headers and body text.
    pub async fn public(
        &self,
        path: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, axum::http::HeaderMap, String) {
        let mut req = Request::builder().uri(path);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = self
            .h
            .app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let h = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, h, String::from_utf8_lossy(&bytes).into_owned())
    }
}

pub async fn world() -> World {
    world_of(false).await
}

/// `events`: whether the portal tells other portals things (AI requests go out only then).
pub async fn world_of(events: bool) -> World {
    let h = Harness::with_ext(
        DEFINITION,
        true,
        events,
        Some(Arc::new(Marketing { origin: None })),
    )
    .await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(
        ORG,
        "owner@acme.com",
        "owner",
        &["marketing"],
        1,
    ))
    .await;
    h.send(member_event(
        ORG,
        "sam@acme.com",
        "member",
        &["marketing"],
        2,
    ))
    .await;
    World {
        h,
        owner: sso("owner@acme.com", false),
        member: sso("sam@acme.com", false),
    }
}

pub const BROWSER: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";

#[tokio::test]
async fn short_links_redirect_count_clicks_and_report_stats() {
    let w = world().await;
    let (s, err) = w
        .call(
            &w.member,
            Method::POST,
            "/links/new",
            Some(json!({ "label": "x", "destination": "", "channel": "nope", "medium": "other" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        err["fields"]["label"],
        "Label must be at least 3 characters"
    );
    assert_eq!(err["fields"]["destination"], "Destination is required");
    assert_eq!(err["fields"]["channel"], "Pick where this link is going");
    assert_eq!(err["fields"]["mediumOther"], "Say what the medium is");

    let (s, made) = w
        .call(&w.member, Method::POST, "/links/new", Some(json!({ "label": "Spring sale", "destination": "https://shop.example.com/sale?ref=bio", "channel": "instagram", "medium": "organic-social", "code": "spring-sale" })))
        .await;
    assert_eq!(s, StatusCode::OK, "{made}");
    let id = made["link"]["id"].as_str().unwrap().to_owned();
    assert_eq!(made["link"]["values"]["kind"], "external");
    assert_eq!(made["link"]["values"]["utmSource"], "instagram");

    let (s, taken) = w
        .call(
            &w.member,
            Method::GET,
            "/links/check?code=spring-sale",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(taken["available"], false);

    // A crawler gets the card or a plain redirect, and is not counted.
    let (s, _, _) = w
        .public(
            &format!("/api/r/{ORG}/spring-sale"),
            &[("user-agent", "facebookexternalhit/1.1")],
        )
        .await;
    assert!(s.is_redirection());
    // A person is sent on with the tags, and counted.
    let (s, h, _) = w
        .public(
            &format!("/api/r/{ORG}/spring-sale"),
            &[
                ("user-agent", BROWSER),
                ("referer", "https://l.instagram.com/"),
                ("x-forwarded-for", "203.0.113.7"),
                ("cf-ipcountry", "in"),
            ],
        )
        .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let to = h["location"].to_str().unwrap();
    assert!(
        to.starts_with(
            "https://shop.example.com/sale?ref=bio&utm_source=instagram&utm_medium=organic_social"
        ),
        "{to}"
    );
    assert!(
        !to.contains("dl="),
        "external links carry no click id: {to}"
    );
    // Global Privacy Control: counted, but minimised.
    w.public(
        &format!("/api/r/{ORG}/spring-sale"),
        &[("user-agent", BROWSER), ("sec-gpc", "1")],
    )
    .await;

    let v = w.values("links", &id).await;
    assert_eq!(v["clicks"].as_f64(), Some(2.0));
    assert!(v["firstClickAt"].is_string() && v["lastClickAt"].is_string());
    let stored =
        w.h.records
            .db
            .collection::<Document>(CLICKS)
            .find_one(doc! { "orgId": ORG, "country": "IN" })
            .await
            .unwrap()
            .unwrap();
    assert_eq!(stored.get_str("platform").unwrap(), "Instagram");
    assert_eq!(stored.get_str("ipHash").unwrap().len(), 64);

    let (s, stats) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/links/{id}/stats?days=30"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(stats["stats"]["totalClicks"], 2);
    assert_eq!(stats["stats"]["minimised"], 1);
    assert!(
        stats["shortUrl"]
            .as_str()
            .unwrap()
            .ends_with("/api/r/acme/spring-sale")
    );

    // Erasing clicks needs a manager.
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/links/{id}/erase"),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, erased) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/links/{id}/erase"),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(erased["erased"], 2);

    // A retired link says so.
    let mut retired = w.values("links", &id).await;
    retired.insert("active".into(), json!(false));
    let version =
        w.h.records
            .get(ORG, "links", &id)
            .await
            .unwrap()
            .unwrap()
            .version;
    w.h.records
        .update(
            ORG,
            "links",
            &id,
            &retired,
            version,
            &Actor::person("owner@acme.com"),
        )
        .await
        .unwrap();
    let (s, _, body) = w
        .public(
            &format!("/api/r/{ORG}/spring-sale"),
            &[("user-agent", BROWSER)],
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(body.contains("no longer active"));
    w.h.drop().await;
}

#[tokio::test]
async fn link_privacy_settings_are_checked() {
    let w = world().await;
    let (s, p) = w.call(&w.member, Method::GET, "/links/policy", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(p["retentionDays"], 395);
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/links/policy",
            Some(json!({ "retentionDays": 90 })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, err) = w
        .call(
            &w.owner,
            Method::PUT,
            "/links/policy",
            Some(json!({ "retentionDays": 10 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{err}");
    w.h.drop().await;
}

#[tokio::test]
async fn audience_lists_preview_add_and_stay_fixed() {
    let w = world().await;
    let asha = w.seed("contacts", json!({ "name": "Asha", "email": "asha@example.com", "city": "Pune", "stage": "new", "origin": "website" })).await;
    w.seed("contacts", json!({ "name": "Ben", "phone": "+919800000001", "city": "Delhi", "stage": "qualified", "origin": "crm" })).await;
    let rules = json!([{ "match": "all", "rules": [{ "field": "city", "op": "contains", "value": "pune" }] }]);
    let (s, preview) = w
        .call(
            &w.member,
            Method::POST,
            "/audiences/preview",
            Some(json!({ "kind": "segment", "rules": rules })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{preview}");
    assert_eq!(preview["counts"]["total"], 1);
    assert_eq!(preview["sample"][0]["id"], asha);

    let (s, err) = w
        .call(
            &w.member,
            Method::POST,
            "/audiences/preview",
            Some(json!({ "rules": [{ "rules": [{ "field": "shoe", "op": "in" }] }] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        err["error"]
            .as_str()
            .unwrap()
            .starts_with("Group 1, filter 1"),
        "{err}"
    );

    let crm = w.seed("audiences", json!({ "name": "From the CRM", "kind": "crm", "mode": "live", "match": "all", "rules": "[]" })).await;
    let (s, m) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/audiences/{crm}/members"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        m["counts"]["total"], 1,
        "crm lists hold only contacts from the CRM: {m}"
    );

    let picked = w
        .seed(
            "audiences",
            json!({ "name": "VIPs", "kind": "list", "mode": "growing", "match": "all" }),
        )
        .await;
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/audiences/{picked}/members"),
            Some(json!({ "add": [asha] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["list"]["values"]["memberCount"], 1);

    let (s, copy) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/audiences/{picked}/duplicate"),
            Some(json!({ "name": "VIPs (fixed)" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{copy}");
    let fixed = copy["list"]["id"].as_str().unwrap();
    let (s, err) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/audiences/{fixed}/members"),
            Some(json!({ "add": [asha] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        err["error"],
        "A fixed list never changes: nobody can be added or removed"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn sequences_enroll_send_within_limits_and_wait_for_dm_tasks() {
    let w = world().await;
    let asha = w.seed("contacts", json!({ "name": "Asha", "email": "asha@example.com", "company": "Acme", "stage": "new", "handle": "@asha.k" })).await;
    w.seed(
        "contacts",
        json!({ "name": "Lost Larry", "email": "larry@example.com", "stage": "lost" }),
    )
    .await;
    let steps = json!([{ "kind": "email", "subject": "Hi {name}", "body": "Hello from {company}" }, { "kind": "task", "body": "Say hi on Instagram" }]).to_string();
    let seq = w.seed("sequences", json!({ "name": "Welcome", "steps": steps, "dailyLimit": 10, "quietStart": 21, "quietEnd": 9, "utcOffsetMinutes": 330, "stopOnReply": true, "active": true })).await;

    let (s, err) = w.call(&w.owner, Method::POST, "/sequences/check", Some(json!({ "steps": [{ "kind": "email", "subject": "Hi" }, { "kind": "wait", "waitDays": 2 }] }))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(err["error"].as_str().is_some());

    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/sequences/{seq}/enroll"),
            Some(json!({ "stage": "new" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, err) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/sequences/{seq}/enroll"),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["error"], "Pick the contacts to enroll, or a filter.");
    let all: Vec<String> =
        w.h.records
            .all(ORG, "contacts", &Map::new())
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect();
    let (s, r) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/sequences/{seq}/enroll"),
            Some(json!({ "contacts": all })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        (
            r["enrolled"].as_i64(),
            r["already"].as_i64(),
            r["skipped"].as_i64()
        ),
        (Some(1), Some(0), Some(1))
    );

    // In quiet hours (22:30 in India) nothing goes out; at noon the email is queued.
    let night = crate::util::parse_instant("2030-01-01T17:00:00Z").unwrap();
    assert_eq!(
        crate::api_outreach::run(
            &w.h.records,
            ORG,
            night,
            "https://marketing.example.com",
            "test"
        )
        .await
        .unwrap(),
        0
    );
    let noon = crate::util::parse_instant("2030-01-02T06:30:00Z").unwrap();
    assert_eq!(
        crate::api_outreach::run(
            &w.h.records,
            ORG,
            noon,
            "https://marketing.example.com",
            "test"
        )
        .await
        .unwrap(),
        1
    );
    let tasks = w.h.records.all(ORG, "tasks", &Map::new()).await.unwrap();
    let email = tasks.iter().find(|t| t.values["kind"] == "email").unwrap();
    assert_eq!(email.values["status"], "queued");
    assert_eq!(email.values["subject"], "Hi Asha");
    assert!(
        email.values["body"]
            .as_str()
            .unwrap()
            .contains("/api/p/acme/unsubscribe?e=asha%40example.com&t=")
    );
    assert_eq!(w.values("contacts", &asha).await["stage"], "contacted");

    // The DM step waits for its task; finishing it ends the sequence.
    assert_eq!(
        crate::api_outreach::run(
            &w.h.records,
            ORG,
            noon + 60_000,
            "https://marketing.example.com",
            "test"
        )
        .await
        .unwrap(),
        1
    );
    let dm =
        w.h.records
            .all(ORG, "tasks", &Map::new())
            .await
            .unwrap()
            .into_iter()
            .find(|t| t.values["kind"] == "dm")
            .unwrap();
    assert_eq!(dm.values["link"], "https://www.instagram.com/asha.k/");
    let (s, err) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/tasks/{}/complete", dm.id),
            Some(json!({ "note": "x".repeat(501) })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["error"], "Keep the note under 500 characters.");
    // A sequence waits for it, so it cannot be left out; other work can.
    let skip = json!({ "note": "Too old", "skipped": true });
    let path = format!("/tasks/{}/complete", dm.id);
    let (s, _) = w
        .call(&w.member, Method::POST, &path, Some(skip.clone()))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let by_hand = json!({ "title": "Add to the highlight", "kind": "social", "status": "open" });
    let id = w.seed("tasks", by_hand).await;
    let path = format!("/tasks/{id}/complete");
    let (s, left) = w.call(&w.member, Method::POST, &path, Some(skip)).await;
    assert_eq!(s, StatusCode::OK, "{left}");
    let v = &left["task"]["values"];
    assert_eq!(
        (&v["status"], &v["note"]),
        (&json!("skipped"), &json!("Too old"))
    );
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/tasks/{}/complete", dm.id),
            Some(json!({ "note": "Sent" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, err) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/tasks/{}/complete", dm.id),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(err["error"], "This task is already closed.");
    let e =
        w.h.records
            .all(ORG, "enrollments", &Map::new())
            .await
            .unwrap()
            .remove(0);
    assert_eq!(e.values["status"], "done");

    let (s, o) = w
        .call(&w.member, Method::GET, "/sequences/overview", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(o["items"][0]["counts"]["done"], 1);
    let (s, runs) = w.call(&w.member, Method::GET, "/runs", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(runs["total"].as_u64().unwrap() >= 2);
    w.h.drop().await;
}

#[tokio::test]
async fn coupons_quote_redeem_and_stop_at_their_limit() {
    let w = world().await;
    let id = w.seed("coupons", json!({ "code": "TEN", "discountPct": 10, "maxUses": 1, "minOrder": 100, "active": true })).await;
    let (s, err) = w
        .call(
            &w.member,
            Method::POST,
            "/coupons/check",
            Some(json!({ "discountPct": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["fields"]["discountPct"], "Min 1%");
    let (s, q) = w
        .call(
            &w.member,
            Method::POST,
            "/coupons/quote",
            Some(json!({ "code": " ten ", "amount": 500 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{q}");
    assert_eq!(
        (q["discount"].as_f64(), q["total"].as_f64()),
        (Some(50.0), Some(450.0))
    );
    let (s, err) = w
        .call(
            &w.member,
            Method::POST,
            "/coupons/quote",
            Some(json!({ "code": "TEN", "amount": 50 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["error"], "Minimum order of ₹100 required");
    let (s, _) = w.call(&w.member, Method::POST, "/coupons/redeem", Some(json!({ "code": "TEN", "amount": 500, "email": "a@example.com", "reference": "order-1" }))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, err) = w
        .call(
            &w.member,
            Method::POST,
            "/coupons/redeem",
            Some(json!({ "code": "TEN", "amount": 500 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["error"], "Coupon usage limit reached");
    let (s, u) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/coupons/{id}/usage"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            u["redeemed"].as_i64(),
            u["members"].as_i64(),
            u["discountGiven"].as_f64(),
            u["left"].as_i64()
        ),
        (Some(1), Some(1), Some(50.0), Some(0))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn posts_go_through_approval_and_move_on_the_calendar() {
    let w = world().await;
    let later = crate::util::instant(crate::util::now_ms() + 3 * crate::util::DAY_MS);
    let post = w.seed("posts", json!({ "title": "Launch", "network": "instagram", "text": "Hello", "status": "draft", "scheduledAt": later })).await;
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/posts/{post}/submit"),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let approval = r["approval"]["id"].as_str().unwrap().to_owned();
    assert_eq!(w.values("posts", &post).await["status"], "pending-approval");
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/approvals/{approval}/decide"),
            Some(json!({ "decision": "approved" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, err) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/approvals/{approval}/decide"),
            Some(json!({ "decision": "rejected" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(err["error"].as_str().unwrap().starts_with("Say why"));
    let (s, d) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/approvals/{approval}/decide"),
            Some(json!({ "decision": "approved" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(d["post"]["values"]["status"], "scheduled");

    // A scheduled post moves only for a manager.
    let (s, err) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/calendar/posts/{post}/move"),
            Some(json!({ "amount": 1, "unit": "days" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        err["error"],
        "Only a manager can move a post that is already cleared to go out."
    );
    let (s, m) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/calendar/posts/{post}/move"),
            Some(json!({ "amount": 1, "unit": "days" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{m}");
    let moved =
        crate::util::parse_instant(m["post"]["values"]["scheduledAt"].as_str().unwrap()).unwrap();
    assert_eq!(
        moved - crate::util::parse_instant(&later).unwrap(),
        crate::util::DAY_MS
    );

    let from = crate::util::day_key(crate::util::now_ms(), 330);
    let to = portal_engine::calendar::add_days(&from, 30);
    let (s, cal) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/calendar?from={from}&to={to}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(cal["items"][0]["id"], post);
    assert_eq!(cal["connectedAccounts"], 0);

    // When its time comes the clock sends it to the publishing queue.
    crate::jobs::publish_due(&w.h.records, ORG, moved + 1)
        .await
        .unwrap();
    assert_eq!(w.values("posts", &post).await["status"], "queued");
    w.h.drop().await;
}

#[tokio::test]
async fn the_inbox_counts_and_replies_within_the_network_limit() {
    let w = world().await;
    let id = w
        .seed(
            "inbox",
            json!({ "message": "Love it", "network": "x", "status": "open", "flagged": true }),
        )
        .await;
    w.seed("inbox", json!({ "message": "Mine", "network": "instagram", "status": "open", "assignee": "sam@acme.com" })).await;
    let (s, c) = w.call(&w.member, Method::GET, "/inbox/summary", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        c,
        json!({ "open": 2, "flagged": 1, "unassigned": 1, "mine": 1 })
    );
    let (s, err) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/inbox/{id}/reply"),
            Some(json!({ "text": "a".repeat(281) })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["error"], "A reply on X is at most 280 characters.");
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/inbox/{id}/reply"),
            Some(json!({ "text": "Thank you!" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(r["item"]["values"]["status"], "replied");
    assert_eq!(r["item"]["values"]["repliedBy"], "sam@acme.com");
    w.h.drop().await;
}

#[tokio::test]
async fn unsubscribe_links_are_signed_and_change_preferences() {
    let w = world().await;
    let id = w
        .seed(
            "contacts",
            json!({ "name": "Asha", "email": "Asha@Example.com" }),
        )
        .await;
    let (s, l) = w
        .call(
            &w.member,
            Method::GET,
            "/preferences/link?email=asha@example.com",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let url = url::Url::parse(l["url"].as_str().unwrap()).unwrap();
    let path = format!("{}?{}", url.path(), url.query().unwrap());
    let (s, _, page) = w.public(&path, &[]).await;
    assert_eq!(s, StatusCode::OK);
    assert!(page.contains("Stop all optional email"));
    assert!(
        w.values("contacts", &id)
            .await
            .get("optedOut")
            .is_none_or(|v| v.as_array().is_none_or(Vec::is_empty)),
        "opening the page changes nothing"
    );
    let (s, _, _) = w
        .public(&format!("{path}&c=marketing&confirm=1"), &[])
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        w.values("contacts", &id).await["optedOut"],
        json!(["marketing"])
    );
    let (s, _, _) = w
        .public(
            &format!("/api/p/{ORG}/unsubscribe?e=asha@example.com&t=deadbeef&confirm=1"),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, sum) = w
        .call(&w.member, Method::GET, "/preferences/summary?days=30", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (sum["optOuts"].as_i64(), sum["peopleOptedOut"].as_i64()),
        (Some(1), Some(1))
    );
    assert_eq!(sum["log"][0]["via"], "link");
    let (s, err) = w
        .call(
            &w.owner,
            Method::POST,
            "/preferences/set",
            Some(json!({ "email": "asha@example.com", "category": "billing", "enabled": false })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        err["error"]
            .as_str()
            .unwrap()
            .starts_with("billing email cannot be switched off")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn popups_show_once_per_visitor() {
    let w = world().await;
    let start = crate::util::instant(crate::util::now_ms() - 60_000);
    let id = w.seed("notifications", json!({ "title": "Winter sale", "kind": "popup", "body": "Twenty percent off", "platform": "all", "startAt": start, "enabled": true, "status": "live", "ctaLabel": "Shop", "ctaUrl": "/sale" })).await;
    w.seed("notifications", json!({ "title": "Push only", "kind": "push", "body": "Not shown in the app", "startAt": start, "enabled": true })).await;
    let (s, headers, body) = w
        .public(&format!("/api/p/{ORG}/popups?platform=web&visitor=v1"), &[])
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(headers["access-control-allow-origin"], "*");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["popup"]["id"], id);
    assert_eq!(v["messages"], json!([]));
    // A site on another origin marks it seen from the browser: no x-portal-request, CORS answered.
    let seen = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/p/{ORG}/popups/{id}/seen"))
        .header("origin", "https://shop.example.test")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "visitor": "v1" }).to_string()))
        .unwrap();
    let res = w.h.app.clone().oneshot(seen).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["access-control-allow-origin"], "*");
    assert_eq!(
        w.h.records
            .db
            .collection::<Document>(POPUP_SEEN)
            .count_documents(doc! {})
            .await
            .unwrap(),
        1
    );
    let (_, _, body) = w
        .public(&format!("/api/p/{ORG}/popups?platform=web&visitor=v1"), &[])
        .await;
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["popup"],
        Value::Null
    );
    let (_, _, body) = w
        .public(&format!("/api/p/{ORG}/popups?platform=ios&visitor=v2"), &[])
        .await;
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["popup"]["id"],
        id
    );
    w.h.drop().await;
}

#[tokio::test]
async fn crm_leads_become_contacts_and_stage_moves_feed_the_funnel() {
    let w = world().await;
    w.h.send(Envelope::new("crm.leads.created", "crm", ORG, "rep@acme.com", 0, json!({ "id": "lead1", "title": "Ravi", "values": { "name": "Ravi", "email": "ravi@example.com", "stage": "new" }, "changed": ["name"] }))).await;
    let contacts = w.h.records.all(ORG, "contacts", &Map::new()).await.unwrap();
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].values["origin"], "crm");
    let id = contacts[0].id.clone();

    let created = |stage: &str, action: &str| {
        Envelope::new(
            &format!("marketing.contacts.{action}"),
            "marketing",
            ORG,
            "owner@acme.com",
            0,
            json!({ "id": id, "title": "Ravi", "values": { "name": "Ravi", "stage": stage }, "changed": ["stage"] }),
        )
    };
    w.h.send(created("new", "created")).await;
    w.h.send(created("contacted", "updated")).await;
    w.h.send(created("qualified", "updated")).await;
    let moves: Vec<Document> = {
        use futures::TryStreamExt;
        w.h.records
            .db
            .collection::<Document>(STAGE_MOVES)
            .find(doc! { "contact": &id })
            .sort(doc! { "at": 1, "_id": 1 })
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap()
    };
    assert_eq!(moves.len(), 3);
    assert_eq!(moves[1].get_str("from").unwrap(), "new");
    assert_eq!(moves[2].get_str("from").unwrap(), "contacted");
    assert_eq!(moves[2].get_str("to").unwrap(), "qualified");

    let today = crate::util::day_key(crate::util::now_ms(), 330);
    let from = portal_engine::calendar::add_days(&today, -6);
    let (s, a) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/analytics?from={from}&to={today}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(a["overview"]["newContacts"], 1);
    assert_eq!(a["funnel"]["steps"][3]["reached"], 1);
    let (s, err) = w
        .call(
            &w.member,
            Method::GET,
            "/analytics?from=2026-12-02&to=2026-12-01",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["error"], "The window ends before it starts.");
    let (s, i) = w.call(&w.member, Method::GET, "/insights", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(i["insights"][0]["key"], "connectAccount");
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_app_enrolls_contacts_after_a_preview() {
    let w = world().await;
    let asha = w
        .seed(
            "contacts",
            json!({ "name": "Asha", "email": "asha@example.com", "city": "Pune", "stage": "new" }),
        )
        .await;
    let steps = json!([{ "kind": "task", "body": "Say hi" }]).to_string();
    let seq = w.seed("sequences", json!({ "name": "Welcome", "steps": steps, "dailyLimit": 10, "quietStart": 21, "quietEnd": 9, "utcOffsetMinutes": 330, "stopOnReply": true, "active": true })).await;
    let mut mcp = w.h.mcp().await;
    let ask = json!({ "org": ORG, "sequence_id": seq, "contacts": [asha] });
    mcp.call("preview_sequence_enrollment", ask.clone())
        .await
        .unwrap();
    assert!(
        w.h.records
            .all(ORG, "enrollments", &Map::new())
            .await
            .unwrap()
            .is_empty()
    );
    let mut go = ask;
    go["reason"] = json!("New leads");
    go["confirm"] = json!(true);
    let done = mcp.call("enroll_in_sequence", go).await.unwrap();
    assert_eq!(done["enrolled"], 1);
    w.h.drop().await;
}
