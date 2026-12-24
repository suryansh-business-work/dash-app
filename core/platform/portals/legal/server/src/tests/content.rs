//! Reported content and its verdicts, the keys of the organization's own apps and what they open, blocked accounts,
//! the archive by type, and what is written on the acceptances of a deleted account.

use super::{ORG, World, world};
use crate::apps::CHANGED;
use crate::reports::ALREADY;
use crate::routes::MANAGERS_ONLY;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::testing::org_event;
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const MADE: StatusCode = StatusCode::CREATED;
const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const NO_KEY: StatusCode = StatusCode::UNAUTHORIZED;
const NONE: StatusCode = StatusCode::NOT_FOUND;

impl World {
    /// A key of the organization that opens `opens`.
    async fn key(&self, opens: &[&str]) -> String {
        let body = json!({ "name": "Shop app", "opens": opens });
        let (s, k) = self.post(&self.owner, "/legal/api-keys", body).await;
        assert_eq!(s, MADE, "{k}");
        k["key"].as_str().unwrap().to_owned()
    }

    async fn app(&self, key: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let method = if body.is_null() {
            Method::GET
        } else {
            Method::POST
        };
        let bearer = format!("Bearer {key}");
        let from = [("authorization", bearer.as_str())];
        let body = Some(body).filter(|b| !b.is_null());
        let path = format!("/api/legal/v1/{path}");
        self.h.call_with(method, &path, body, None, &from).await
    }

    async fn report(&self, who: &str, content: &str, more: Value) -> Value {
        let mut body = json!({ "contentKind": "post", "contentId": content, "contentText": "Buy now\nvery cheap",
            "reason": "spam", "reporterName": who, "reporterEmail": format!("{who}@x.com"),
            "ownerId": "u9", "ownerName": "Olga", "ownerEmail": "olga@x.com" });
        body.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let (s, r) = self.post(&self.nisha, "/legal/reports", body).await;
        assert_eq!(s, MADE, "{r}");
        r
    }

    async fn on_report(&self, who: &str, r: &Value, act: &str, body: Value) -> (StatusCode, Value) {
        let id = r["id"].as_str().unwrap();
        self.post(who, &format!("/legal/reports/{id}/{act}"), body)
            .await
    }

    async fn seen(&self, r: &Value) -> Value {
        let path = format!("/legal/reports/{}/detail", r["id"].as_str().unwrap());
        let (s, v) = self.get(&self.nisha, &path).await;
        assert_eq!(s, OK, "{v}");
        v
    }

    async fn subjects(&self, to: &str) -> Vec<String> {
        let all = self.emails(to, "report").await;
        all.into_iter().map(|(subject, _)| subject).collect()
    }
}

#[tokio::test]
async fn a_report_is_checked_numbered_and_taken_once() {
    let w = world().await;
    let settings = json!({ "settings": { "alertEmails": ["team@acme.com"], "detailsReasons": ["fraud", ""] } });
    let (s, saved) = w.put(&w.owner, "/legal/settings", settings).await;
    assert_eq!(s, OK, "{saved}");
    assert_eq!(saved["settings"]["detailsReasons"], json!(["fraud"]));
    for (body, field) in [
        (json!({ "reason": "spam" }), "contentUrl"),
        (
            json!({ "reason": "spam", "contentUrl": "javascript:x" }),
            "contentUrl",
        ),
        (
            json!({ "reason": "spam", "contentId": "1", "contentImage": "x" }),
            "contentImage",
        ),
        (
            json!({ "reason": "spam", "contentId": "1".repeat(201) }),
            "contentId",
        ),
        (json!({ "reason": "boring", "contentId": "1" }), "reason"),
        (json!({ "reason": "other", "contentId": "1" }), "details"),
        (json!({ "reason": "fraud", "contentId": "1" }), "details"),
        (
            json!({ "reason": "spam", "contentId": "1", "details": "x".repeat(2001) }),
            "details",
        ),
        (
            json!({ "reason": "spam", "contentId": "1", "ownerEmail": "x" }),
            "ownerEmail",
        ),
        (
            json!({ "reason": "spam", "contentId": "1", "reporterEmail": "x" }),
            "reporterEmail",
        ),
    ] {
        let (s, e) = w.post(&w.nisha, "/legal/reports", body).await;
        assert_eq!(s, WRONG, "{field}");
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }

    let r = w.report("ravi", "p1", json!({})).await;
    assert_eq!(r["values"]["reportNo"], "RPT-000001");
    assert_eq!(r["values"]["title"], "Buy now");
    assert_eq!(r["values"]["status"], "received");
    let again = w.report("ravi", "p1", json!({ "reason": "hate" })).await;
    assert_eq!(again["id"], r["id"], "one open report a person");
    let second = w.report("sara", "p1", json!({})).await;
    assert_eq!(second["values"]["reportNo"], "RPT-000002");
    assert_eq!(
        w.subjects("ravi@x.com").await,
        ["We received your report RPT-000001"]
    );
    assert_eq!(
        w.emails("team@acme.com", "alert").await.len(),
        1,
        "once for a piece of content"
    );
    // Nobody to answer, an unknown kind, and an address instead of an id.
    let quiet = json!({ "contentKind": "hologram", "contentId": "", "contentUrl": "https://acme.com/p/2", "contentText": "",
        "reporterEmail": "", "reporterName": "" });
    let r = w.report("", "", quiet).await;
    assert_eq!(r["values"]["contentKind"], "other");
    assert_eq!(r["values"]["title"], "https://acme.com/p/2");
    let alerts = w.emails("team@acme.com", "alert").await;
    assert!(
        alerts.iter().any(|(_, body)| body.contains("Somebody")),
        "{alerts:?}"
    );

    let d = w.seen(&second).await;
    assert_eq!(
        (&d["sameCount"], &d["ownerTakenDown"]),
        (&json!(1), &json!(0))
    );
    assert_eq!(d["same"][0]["reportNo"], "RPT-000001");
    assert_eq!(d["history"], json!([]));
    let (s, e) = w.get(&w.nisha, "/legal/reports/nope/detail").await;
    assert_eq!(
        (s, &e["error"]),
        (StatusCode::NOT_FOUND, &json!("Report not found"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_verdict_answers_every_report_about_the_content() {
    let w = world().await;
    let opened = json!({ "settings": { "publicAppeals": true } });
    w.put(&w.owner, "/legal/settings", opened).await;
    let first = w.report("ravi", "p1", json!({})).await;
    let second = w.report("sara", "p1", json!({})).await;
    let elsewhere = w.report("ravi", "p2", json!({ "ownerId": "" })).await;

    // Any member looks at it and writes notes; only owners and admins decide and write to people.
    let (s, e) = w.on_report(&w.nisha, &first, "review", json!({})).await;
    assert_eq!((s, e["fields"]["note"].is_string()), (WRONG, true));
    let long = json!({ "note": "x".repeat(5001) });
    let (s, _) = w.on_report(&w.nisha, &first, "review", long).await;
    assert_eq!(s, WRONG);
    let look = json!({ "looking": true, "note": "On it" });
    let (_, r) = w.on_report(&w.nisha, &first, "review", look).await;
    assert_eq!(r["values"]["status"], "in-review");
    let back = json!({ "looking": false });
    let (_, r) = w.on_report(&w.nisha, &first, "review", back).await;
    assert_eq!(r["values"]["status"], "received");
    let down = json!({ "verdict": "take-down", "note": "Clear spam", "message": "No adverts", "tellReporters": true, "tellOwner": true });
    for act in ["verdict", "mail"] {
        let (s, e) = w
            .on_report(&w.nisha, &first, act, json!({ "to": "owner" }))
            .await;
        assert_eq!(
            (s, &e["error"]),
            (StatusCode::FORBIDDEN, &json!(MANAGERS_ONLY))
        );
    }
    for (body, field) in [
        (json!({ "verdict": "maybe" }), "verdict"),
        (
            json!({ "verdict": "keep", "note": "x".repeat(5001) }),
            "note",
        ),
        (
            json!({ "verdict": "keep", "message": "x".repeat(1001) }),
            "message",
        ),
    ] {
        let (s, e) = w.on_report(&w.owner, &first, "verdict", body).await;
        assert_eq!(s, WRONG);
        assert!(e["fields"][field].is_string(), "{e}");
    }
    let (s, v) = w.on_report(&w.owner, &first, "verdict", down.clone()).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["closed"], 2);
    assert_eq!(v["report"]["values"]["status"], "taken-down");
    assert_eq!(v["report"]["values"]["decidedBy"], "boss@acme.com");
    let d = w.seen(&second).await;
    assert_eq!(d["report"]["values"]["status"], "taken-down");
    assert_eq!(d["ownerTakenDown"], 1);
    assert_eq!(d["history"][0]["note"], "Clear spam");
    assert_eq!(
        w.seen(&elsewhere).await["report"]["values"]["status"],
        "received"
    );
    let (s, e) = w.on_report(&w.owner, &second, "verdict", down).await;
    assert_eq!((s, &e["error"]), (StatusCode::CONFLICT, &json!(ALREADY)));
    let look = json!({ "looking": true });
    let (s, _) = w.on_report(&w.nisha, &first, "review", look).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let told = w.emails("olga@x.com", "report").await;
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, "Your content was taken down");
    assert!(told[0].1.contains("No adverts") && told[0].1.contains("/p/acme/appeal"));
    assert!(!told[0].1.contains("Clear spam"), "the note is internal");
    assert!(
        w.subjects("sara@x.com")
            .await
            .contains(&"About your report RPT-000002".to_owned())
    );

    // Looked at again: it was fine after all, and both reports say so.
    let keep = json!({ "verdict": "keep", "tellOwner": true });
    let (_, v) = w
        .on_report(&w.owner, &second, "verdict", keep.clone())
        .await;
    assert_eq!(v["closed"], 2);
    assert_eq!(
        w.seen(&first).await["report"]["values"]["status"],
        "dismissed"
    );
    assert_eq!(w.subjects("olga@x.com").await[1], "Your content is back");
    // Content that was never down tells its owner nothing.
    w.on_report(&w.owner, &elsewhere, "verdict", keep).await;
    assert_eq!(w.subjects("olga@x.com").await.len(), 2);
    let note = json!({ "note": "Asked the editor" });
    let (_, r) = w.on_report(&w.nisha, &first, "review", note).await;
    assert_eq!(r["values"]["status"], "dismissed");
    w.h.drop().await;
}

#[tokio::test]
async fn the_team_writes_to_the_reporter_or_the_owner() {
    let w = world().await;
    let r = w.report("ravi", "p1", json!({ "ownerEmail": "" })).await;
    let mail = |to: &str| json!({ "to": to, "subject": "A question", "message": "Which picture?\n\nThank you" });
    let (s, e) = w.on_report(&w.owner, &r, "mail", mail("owner")).await;
    assert_eq!(s, WRONG);
    assert_eq!(e["fields"]["to"], "We do not have their email address");
    let (s, _) = w.on_report(&w.owner, &r, "mail", mail("everybody")).await;
    assert_eq!(s, WRONG);
    let empty = json!({ "to": "reporter" });
    let (s, e) = w.on_report(&w.owner, &r, "mail", empty).await;
    assert_eq!(s, WRONG);
    assert!(e["fields"]["subject"].is_string() && e["fields"]["message"].is_string());
    let (s, v) = w.on_report(&w.owner, &r, "mail", mail("reporter")).await;
    assert_eq!(s, OK, "{v}");
    let sent = w.emails("ravi@x.com", "report").await;
    assert_eq!(sent[1].0, "A question");
    assert!(sent[1].1.contains("Which picture?") && sent[1].1.contains("RPT-000001"));
    let d = w.seen(&r).await;
    assert_eq!(d["history"][0]["action"], "mail-reporter");
    assert_eq!(d["history"][0]["by"], "boss@acme.com");
    // However long the notes are, the history goes on.
    for _ in 0..22 {
        let note = json!({ "note": "n".repeat(5000) });
        let (s, e) = w.on_report(&w.nisha, &r, "review", note).await;
        assert_eq!(s, OK, "{e}");
    }
    let kept = w.seen(&r).await["history"].as_array().unwrap().len();
    assert!((10..22).contains(&kept), "{kept}");
    w.h.drop().await;
}

#[tokio::test]
async fn keys_are_for_owners_shown_once_and_open_only_what_they_say() {
    let w = world().await;
    let (s, _) = w.get(&w.nisha, "/legal/api-keys").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let bad = json!({ "name": " ", "opens": ["everything"] });
    let (s, e) = w.post(&w.owner, "/legal/api-keys", bad).await;
    assert_eq!(s, WRONG);
    assert!(e["fields"]["name"].is_string() && e["fields"]["opens"].is_string());
    let key = w.key(&["policies"]).await;
    let who = json!({ "email": "ravi@x.com" });
    let (s, v) = w.app(&key, "policies/pending", who.clone()).await;
    assert_eq!((s, &v["policies"]), (OK, &json!([])));
    let (_, all) = w.get(&w.owner, "/legal/api-keys").await;
    let shown = &all["keys"][0];
    assert!(
        shown["usedAt"].is_string() && shown["key"].is_null(),
        "{all}"
    );
    assert_eq!(shown["opens"], json!(["policies"]));
    assert!(key.ends_with(shown["ending"].as_str().unwrap()));
    for (key, path) in [
        ("lgk_wrong", "policies/pending"),
        ("other", "policies/pending"),
        (key.as_str(), "blocks"),
    ] {
        assert_eq!(w.app(key, path, who.clone()).await.0, NO_KEY, "{path}");
    }
    assert_eq!(w.app(&key, "reports/reasons", Value::Null).await.0, NO_KEY);
    let path = "/api/legal/v1/policies/pending";
    assert_eq!(w.h.post(path, who.clone()).await.0, NO_KEY);
    let own = [("x-api-key", key.as_str())];
    let (s, _) =
        w.h.call_with(Method::POST, path, Some(who.clone()), None, &own)
            .await;
    assert_eq!(s, OK);

    // A suspended organization's keys rest; a revoked key is over.
    let mut gone = org_event(ORG, 2, "Acme");
    gone.data["status"] = json!("suspended");
    w.h.send(gone).await;
    assert_eq!(w.app(&key, "policies/pending", who.clone()).await.0, NO_KEY);
    w.h.send(org_event(ORG, 3, "Acme")).await;
    assert_eq!(w.app(&key, "policies/pending", who.clone()).await.0, OK);
    let path = format!("/legal/api-keys/{}", shown["id"].as_str().unwrap());
    let (s, _) = w.call(&w.nisha, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.call(&w.owner, Method::DELETE, &path, None).await;
    assert_eq!(s, OK);
    let (s, _) = w.call(&w.owner, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(w.app(&key, "policies/pending", who).await.0, NO_KEY);
    for _ in 0..20 {
        w.key(&["blocks"]).await;
    }
    let more = json!({ "name": "One more", "opens": ["blocks"] });
    assert_eq!(w.post(&w.owner, "/legal/api-keys", more).await.0, WRONG);
    w.h.drop().await;
}

#[tokio::test]
async fn an_app_asks_for_the_policies_a_person_must_accept() {
    let w = world().await;
    let key = w.key(&["policies"]).await;
    for (title, order, more) in [
        ("Terms", 2, json!({})),
        ("Privacy", 1, json!({})),
        ("Photo consent", 0, json!({ "category": "consent" })),
        ("Cookies", 0, json!({ "requiresAcceptance": false })),
        ("Draft", 0, json!({ "status": "draft" })),
    ] {
        let mut body = json!({ "title": title, "status": "published", "category": "terms", "sortOrder": order, "content": format!("The words of {title}.") });
        body.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        w.make("policies", body).await;
    }
    let who = json!({ "email": " Ravi@X.com " });
    let (s, v) = w.app(&key, "policies/pending", who.clone()).await;
    assert_eq!(s, OK, "{v}");
    let left = v["policies"].as_array().unwrap();
    let titles: Vec<&Value> = left.iter().map(|p| &p["title"]).collect();
    assert_eq!(titles, ["Privacy", "Terms"]);
    assert_eq!(left[0]["content"], "The words of Privacy.");
    assert_eq!(left[0]["acceptedBefore"], false);
    let (s, e) = w.app(&key, "policies/pending", json!({})).await;
    assert_eq!((s, e["fields"]["email"].is_string()), (WRONG, true));
    let (s, _) = w
        .app(&key, "policies/accept", json!({ "policies": 5 }))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let yes = |p: &Value| {
        json!({ "email": "ravi@x.com", "name": "Ravi", "method": "signup", "surface": "app",
        "policies": [{ "id": p["id"], "contentHash": p["contentHash"] }] })
    };
    let (s, v) = w.app(&key, "policies/accept", yes(&left[0])).await;
    assert_eq!(s, MADE, "{v}");
    assert_eq!(
        (&v["accepted"], &v["policies"][0]["title"]),
        (&json!(1), &json!("Terms"))
    );
    let kept = &w.all("acceptances").await[0].values;
    assert_eq!(
        (&kept["method"], &kept["surface"]),
        (&json!("signup"), &json!("app"))
    );

    // The wording changes while the person reads it: what they saw is not what they would accept.
    let path = format!("/legal/policies/{}", left[1]["id"].as_str().unwrap());
    w.put(&w.nisha, &path, json!({ "content": "Newer words." }))
        .await;
    let (s, e) = w.app(&key, "policies/accept", yes(&left[1])).await;
    assert_eq!((s, &e["error"]), (StatusCode::CONFLICT, &json!(CHANGED)));
    let path = format!("/legal/policies/{}", left[0]["id"].as_str().unwrap());
    w.put(
        &w.nisha,
        &path,
        json!({ "content": "Newer privacy words." }),
    )
    .await;
    let (_, v) = w.app(&key, "policies/pending", who).await;
    assert_eq!(v["policies"][0]["acceptedBefore"], true);
    let mut staff = yes(&v["policies"][1]);
    staff["method"] = json!("manual");
    let (s, _) = w.app(&key, "policies/accept", staff).await;
    assert_eq!(s, MADE);
    let all = w.all("acceptances").await;
    assert!(all.iter().all(|a| a.values["method"] != "manual"));
    let nobody =
        json!({ "email": "ravi@x.com", "policies": [{ "id": "gone", "contentHash": "x" }] });
    assert_eq!(w.app(&key, "policies/accept", nobody).await.0, WRONG);
    w.h.drop().await;
}

#[tokio::test]
async fn an_app_reports_content_and_hears_the_verdicts() {
    let w = world().await;
    let key = w.key(&["reports"]).await;
    let (s, v) = w.app(&key, "reports/reasons", Value::Null).await;
    assert_eq!(s, OK, "{v}");
    let reasons = v["reasons"].as_array().unwrap();
    assert_eq!(
        reasons[0],
        json!({ "value": "spam", "label": "Spam", "needsDetails": false })
    );
    assert_eq!(reasons.last().unwrap()["needsDetails"], true);
    assert_eq!(v["contentKinds"][0]["value"], "post");
    let one = json!({ "contentKind": "comment", "contentId": "c1", "reason": "spam", "reporterId": "u1" });
    let (s, r) = w.app(&key, "reports", one.clone()).await;
    assert_eq!((s, &r["reference"]), (MADE, &json!("RPT-000001")));
    let (_, r) = w.app(&key, "reports", one).await;
    assert_eq!(r["reference"], "RPT-000001", "the same person again");
    let (s, _) = w.app(&key, "reports", json!({ "reason": "spam" })).await;
    assert_eq!(s, WRONG);
    let r = w.all("reports").await.remove(0);
    assert_eq!(r.values["raisedVia"], "app");
    let (_, v) = w.app(&key, "reports/verdicts", Value::Null).await;
    assert_eq!((&v["verdicts"], &v["next"]), (&json!([]), &json!("")));
    let down = json!({ "verdict": "take-down" });
    w.on_report(&w.owner, &r.json(), "verdict", down).await;

    // A verdict is told once its second is over.
    let mut v = Value::Null;
    for _ in 0..100 {
        v = w.app(&key, "reports/verdicts", Value::Null).await.1;
        if v["verdicts"] != json!([]) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(v["verdicts"][0]["contentId"], "c1");
    assert_eq!(v["verdicts"][0]["takenDown"], true);
    assert_eq!(v["more"], false);
    let path = format!("reports/verdicts?after={}", v["next"].as_str().unwrap());
    let (_, v) = w.app(&key, &path, Value::Null).await;
    assert_eq!(v["verdicts"], json!([]));

    // The public form: closed, then open, and only about an address.
    let form = json!({ "contentUrl": "https://acme.com/p/1", "contentId": "c1", "ownerEmail": "olga@x.com", "reason": "spam", "reporterEmail": "a@x.com" });
    let path = format!("/api/public/legal/{ORG}/forms/report");
    assert_eq!(w.h.post(&path, form.clone()).await.0, StatusCode::NOT_FOUND);
    let opened = json!({ "settings": { "publicReports": true } });
    w.put(&w.owner, "/legal/settings", opened).await;
    let (_, centre) = w.h.get(&format!("/api/public/legal/{ORG}")).await;
    assert_eq!(centre["forms"]["report"], true);
    assert_eq!(centre["reporting"]["reasons"][0]["value"], "spam");
    let (s, r) = w.h.post(&path, form).await;
    assert_eq!((s, &r["reference"]), (MADE, &json!("RPT-000002")));
    let all = w.all("reports").await;
    let made = all.iter().find(|r| r.values["reportNo"] == "RPT-000002");
    let made = &made.unwrap().values;
    assert_eq!(made["raisedVia"], "website");
    assert!(made["ownerEmail"].is_null() && made["contentId"].is_null());
    let (s, _) =
        w.h.post(&path, json!({ "contentId": "c1", "reason": "spam" }))
            .await;
    assert_eq!(s, WRONG);
    w.h.drop().await;
}

#[tokio::test]
async fn an_app_writes_down_who_blocked_whom() {
    let w = world().await;
    let key = w.key(&["blocks"]).await;
    let say = |action: &str| json!({ "action": action, "blockerId": "u1", "blockerName": "Ravi", "blockedId": "u2", "blockedEmail": "Olga@x.com" });
    for (body, field) in [
        (json!({ "action": "ban" }), "action"),
        (json!({ "action": "block", "blockerId": "u1" }), "blockedId"),
        (
            json!({ "action": "block", "blockerId": "u1", "blockedId": "u1" }),
            "blockedId",
        ),
        (
            json!({ "action": "block", "blockerId": "u1", "blockedId": "u2", "blockedEmail": "x" }),
            "blockedEmail",
        ),
        (
            json!({ "action": "block", "blockerId": "u1", "blockedId": "u2", "blockerName": "x".repeat(201) }),
            "blockerName",
        ),
    ] {
        let (s, e) = w.app(&key, "blocks", body).await;
        assert_eq!(s, WRONG);
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }
    for action in ["unblock", "block", "block"] {
        let (s, v) = w.app(&key, "blocks", say(action)).await;
        assert_eq!((s, v["blocked"] == true), (OK, action == "block"), "{v}");
    }
    let all = w.all("blocked-accounts").await;
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].values["title"], "Ravi blocked u2");
    assert_eq!(all[0].values["blockedEmail"], "olga@x.com");
    w.app(&key, "blocks", say("unblock")).await;
    w.app(&key, "blocks", say("block")).await;
    let (_, listed) = w.get(&w.nisha, "/m/blocked-accounts?f.active=false").await;
    assert_eq!(listed["total"], 1, "{listed}");
    assert!(listed["items"][0]["values"]["unblockedAt"].is_string());
    assert_eq!(w.all("blocked-accounts").await.len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn the_archive_is_counted_by_type() {
    let w = world().await;
    for title in ["One", "Two"] {
        let body = json!({ "title": title, "documentType": "Lease", "category": "business" });
        w.make("documents", body).await;
    }
    let body =
        json!({ "title": "Terms", "status": "published", "category": "terms", "content": "Words" });
    w.make("policies", body).await;
    let (s, v) = w.get(&w.nisha, "/legal/types").await;
    assert_eq!(s, OK, "{v}");
    let rows: Vec<Value> = v["types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| json!([t["module"], t["type"], t["count"], t["done"]]))
        .collect();
    let expected = [
        json!(["documents", "Lease", 2, 0]),
        json!(["policies", "Terms", 1, 1]),
    ];
    assert_eq!(rows, expected);
    assert_eq!(v["types"][1]["items"][0]["number"], "POL-000001");
    // The list of documents says who changed one last.
    let all = w.all("documents").await;
    assert_eq!(all[0].values["editedBy"], "nisha@acme.com");
    let path = format!("/legal/documents/{}/active", all[0].id);
    let (_, off) = w.post(&w.owner, &path, json!({ "active": false })).await;
    assert_eq!(off["values"]["editedBy"], "boss@acme.com");
    w.h.drop().await;
}

#[tokio::test]
async fn a_deleted_account_is_written_on_what_it_accepted() {
    let w = world().await;
    let body =
        json!({ "title": "Terms", "status": "published", "category": "terms", "content": "Words" });
    let p = w.make("policies", body).await;
    for email in ["ravi@x.com", "sara@x.com"] {
        w.make(
            "acceptances",
            json!({ "email": email, "policyIds": [p["id"]] }),
        )
        .await;
    }
    let said = |status: &str| {
        let data = json!({ "id": "d1", "title": "x", "changed": ["status"], "values": { "email": "Ravi@x.com", "status": status } });
        Envelope::new(
            "tech.deletion-requests.updated",
            "tech",
            ORG,
            "tech@acme.com",
            0,
            data,
        )
    };
    let of = async |email: &str| {
        let all = w.all("acceptances").await;
        all.into_iter()
            .find(|a| a.values["email"] == email)
            .unwrap()
    };
    w.h.send(said("pending")).await;
    assert!(of("ravi@x.com").await.values["accountDeletedAt"].is_null());
    w.h.send(said("completed")).await;
    w.h.send(said("completed")).await;
    let ravi = of("ravi@x.com").await;
    assert!(ravi.values["accountDeletedAt"].is_string());
    assert!(of("sara@x.com").await.values["accountDeletedAt"].is_null());
    // Who else accepted the same wording.
    let path = format!("/legal/acceptances/{}/detail", ravi.id);
    let (_, d) = w.get(&w.nisha, &path).await;
    assert_eq!(d["sameWordingCount"], 1, "{d}");
    assert_eq!(d["sameWording"][0]["values"]["email"], "sara@x.com");
    w.h.drop().await;
}

#[tokio::test]
async fn a_policy_for_staff_or_for_hr_stays_inside() {
    let w = world().await;
    let key = w.key(&["policies"]).await;
    let open = json!({ "settings": { "publicPages": true } });
    assert_eq!(w.put(&w.owner, "/legal/settings", open).await.0, OK);
    let mut made = Vec::new();
    for (title, audience) in [
        ("Terms", "public"),
        ("Travel", "staff"),
        ("Pay bands", "hr"),
    ] {
        let body = json!({ "title": title, "status": "published", "category": "terms", "audience": audience, "content": format!("The words of {title}.") });
        made.push(w.make("policies", body).await);
    }
    let odd = json!({ "title": "Odd", "audience": "friends" });
    let (s, e) = w.post(&w.nisha, "/legal/policies", odd).await;
    assert_eq!((s, e["fields"]["audience"].is_string()), (WRONG, true));

    // The public pages and the organization's apps know of the first one alone.
    let public = |path: &str| format!("/api/public/legal/{ORG}{path}");
    let (_, v) = w.h.get(&public("")).await;
    assert_eq!(v["policies"].as_array().unwrap().len(), 1, "{v}");
    for (slug, status) in [("terms", OK), ("travel", NONE), ("pay-bands", NONE)] {
        let page = public(&format!("/policies/{slug}"));
        assert_eq!(w.h.get(&page).await.0, status, "{slug}");
        assert_eq!(w.download(&format!("{page}/pdf"), None).await.0, status);
    }
    let who = json!({ "email": "ravi@x.com" });
    let (_, v) = w.app(&key, "policies/pending", who).await;
    let left = v["policies"].as_array().unwrap();
    assert_eq!((left.len(), &left[0]["title"]), (1, &json!("Terms")));
    let hash = crate::rules::content_hash("The words of Travel.");
    let yes = json!({ "email": "ravi@x.com", "policies": [{ "id": made[1]["id"], "contentHash": hash }] });
    let (s, e) = w.app(&key, "policies/accept", yes).await;
    assert_eq!((s, e["fields"]["policyIds"].is_string()), (WRONG, true));

    // What somebody still has to accept: a customer never the internal ones, nobody the ones of HR.
    for (email, titles) in [
        ("ravi@x.com", vec!["Travel"; 0]),
        ("nisha@acme.com", vec!["Travel"]),
    ] {
        let yes = json!({ "email": email, "policyIds": [made[0]["id"]] });
        let (s, a) = w.post(&w.nisha, "/legal/acceptances", yes).await;
        assert_eq!(s, MADE, "{a}");
        let path = format!(
            "/legal/acceptances/{}/detail",
            a["items"][0]["id"].as_str().unwrap()
        );
        let (_, d) = w.get(&w.nisha, &path).await;
        let left = d["outstanding"].as_array().unwrap().iter();
        let left: Vec<&str> = left
            .map(|p| p["values"]["title"].as_str().unwrap())
            .collect();
        assert_eq!(left, titles, "{email}");
    }

    // A notice about an internal one has no link to a public page.
    let path = format!("/legal/policies/{}/notify", made[1]["id"].as_str().unwrap());
    let yes = json!({ "email": "nisha@acme.com", "policyIds": [made[1]["id"]] });
    w.post(&w.nisha, "/legal/acceptances", yes).await;
    assert_eq!(w.post(&w.owner, &path, json!({})).await.0, OK);
    let notice = w.all("notices").await.into_iter();
    let notice = notice
        .filter(|n| n.values["kind"] == "policy")
        .last()
        .unwrap();
    assert!(notice.values.get("policyUrl").is_none_or(Value::is_null));
    w.h.drop().await;
}
