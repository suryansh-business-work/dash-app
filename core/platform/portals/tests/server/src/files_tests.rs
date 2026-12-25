//! Deleting a case with its files: the ones nothing else holds go at once, the others stay, and the reason is kept and
//! told to the Uploads portal.

use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::files;
use portal_engine::testing::sso;
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n and more";

impl World {
    /// A file uploaded to the files of a case; its id.
    async fn picture(&self, name: &str) -> String {
        let path = format!("/api/o/{ORG}/files?module=cases&field=attachments");
        let (s, f) = self.h.upload(&path, name, PNG, Some(&self.member)).await;
        assert_eq!(s, StatusCode::CREATED, "{f}");
        f["id"].as_str().unwrap().to_owned()
    }

    async fn case_with(&self, project: &str, title: &str, ids: &[&str]) -> Value {
        let files: Vec<Value> = ids.iter().map(|id| json!({ "id": id })).collect();
        let (s, v) = self
            .call(
                &self.member,
                Method::POST,
                "/m/cases",
                json!({ "values": { "title": title, "project": project, "priority": "low", "attachments": files } }),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v
    }

    async fn stored(&self, ids: &[&str]) -> usize {
        let ids: Vec<String> = ids.iter().map(|s| (*s).to_owned()).collect();
        files::lookup(&self.h.records.db, ORG, &ids)
            .await
            .unwrap()
            .len()
    }
}

#[tokio::test]
async fn a_case_has_at_most_ten_files() {
    let w = world().await;
    let project = w.project("Shop").await;
    let mut ids = Vec::new();
    for i in 0..11 {
        ids.push(w.picture(&format!("shot-{i}.png")).await);
    }
    let all: Vec<&str> = ids.iter().map(String::as_str).collect();
    let files: Vec<Value> = all.iter().map(|id| json!({ "id": id })).collect();
    let body = json!({ "values": { "title": "Pay", "project": project, "priority": "low", "attachments": files } });
    let (s, v) = w.call(&w.member, Method::POST, "/m/cases", body).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["fields"]["attachments"].as_str().unwrap().contains("10"));
    let case = w.case_with(&project, "Pay", &all[..10]).await;
    let page = w
        .get(&format!("/cases/{}/page", case["id"].as_str().unwrap()))
        .await;
    let kept = page["case"]["values"]["attachments"].as_array().unwrap();
    assert_eq!(kept.len(), 10);
    assert_eq!(kept[0]["mime"], "image/png");
    w.h.drop().await;
}

#[tokio::test]
async fn a_case_takes_a_screen_recording() {
    let w = world().await;
    let path = format!("/api/o/{ORG}/files?module=cases&field=attachments");
    let mp4 = b"\0\0\0\x18ftypisom\0\0\x02\0isom";
    let (s, f) = w.h.upload(&path, "run.mp4", mp4, Some(&w.member)).await;
    assert_eq!((s, &f["mime"]), (StatusCode::CREATED, &json!("video/mp4")));
    let project = w.project("Shop").await;
    let case = w
        .case_with(&project, "Pay", &[f["id"].as_str().unwrap()])
        .await;
    assert_eq!(case["values"]["attachments"][0]["mime"], "video/mp4");
    // A field that does not name videos takes none.
    let plain = format!("/api/o/{ORG}/files?module=case-results&field=evidence");
    let (s, _) = w.h.upload(&plain, "run.mp4", mp4, Some(&w.member)).await;
    assert_ne!(s, StatusCode::CREATED);
    w.h.drop().await;
}

#[tokio::test]
async fn deleting_a_case_takes_its_own_files_and_leaves_the_shared_ones() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (own, shared) = (w.picture("own.png").await, w.picture("shared.png").await);
    let first = w.case_with(&project, "First", &[&own, &shared]).await;
    let second = w.case_with(&project, "Second", &[&shared]).await;
    let (first, second) = (
        first["id"].as_str().unwrap(),
        second["id"].as_str().unwrap(),
    );

    for (body, what) in [
        (json!({}), "a reason is needed"),
        (json!({ "reason": " ok " }), "and a real one"),
        (json!({ "reason": "x".repeat(501) }), "and not a long one"),
    ] {
        let (s, v) = w
            .call(
                &w.member,
                Method::POST,
                &format!("/cases/{first}/delete"),
                body,
            )
            .await;
        assert!(
            s == StatusCode::UNPROCESSABLE_ENTITY || s == StatusCode::BAD_REQUEST,
            "{what}: {s} {v}"
        );
    }
    assert_eq!(w.stored(&[&own, &shared]).await, 2, "nothing went yet");
    let (s, _) = w
        .call(
            &sso("sam@other.com", false),
            Method::POST,
            &format!("/cases/{first}/delete"),
            json!({ "reason": "Not mine" }),
        )
        .await;
    assert!(
        s == StatusCode::FORBIDDEN || s == StatusCode::NOT_FOUND,
        "{s}"
    );
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/cases/{first}/delete"),
            json!({ "reason": "Old version", "version": 99 }),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);

    let done = w
        .post(
            &format!("/cases/{first}/delete"),
            json!({ "reason": " Duplicate of another case " }),
        )
        .await;
    assert_eq!(done["filesRemoved"], json!(["own.png"]));
    assert_eq!(done["filesKept"], json!(["shared.png"]));
    assert_eq!(w.stored(&[&own]).await, 0);
    assert_eq!(w.stored(&[&shared]).await, 1);
    let (s, _) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/cases/{first}/page"),
            json!(null),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let told = w.h.told("tests.files.deleted").await;
    assert_eq!(told.len(), 1);
    assert_eq!(
        (&told[0]["name"], &told[0]["reason"]),
        (&json!("own.png"), &json!("Duplicate of another case"))
    );
    let list = w.get("/case-deletions").await;
    assert_eq!(list["items"][0]["reason"], "Duplicate of another case");
    assert_eq!(list["items"][0]["by"], "max@acme.com");
    assert_eq!(list["items"][0]["filesKept"], json!(["shared.png"]));

    // Deleted another way (here the generic API), the files still go when the portal hears of it.
    let (s, v) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/m/cases/{second}"),
            json!({ "version": 1 }),
        )
        .await;
    assert!(s.is_success(), "{v}");
    let heard = w.h.told("tests.cases.deleted").await;
    assert!(!heard.is_empty());
    let ev = Envelope::new(
        "tests.cases.deleted",
        "tests",
        ORG,
        "max@acme.com",
        0,
        json!({ "id": second, "values": { "attachments": [{ "id": shared, "name": "shared.png" }] }, "changed": [] }),
    );
    w.h.send(ev.clone()).await;
    w.h.send(ev).await;
    assert_eq!(w.stored(&[&shared]).await, 0, "nothing holds it now");
    let told = w.h.told("tests.files.deleted").await;
    assert_eq!(told.len(), 2, "told once, however often it is heard");
    assert_eq!(told[1]["reason"], "The test case was deleted.");

    // Other events are none of its business.
    w.h.send(Envelope::new(
        "tests.cases.updated",
        "tests",
        ORG,
        "x",
        0,
        json!({ "id": "x", "values": {} }),
    ))
    .await;
    w.h.send(Envelope::new(
        "tests.cases.deleted",
        "tests",
        ORG,
        "x",
        0,
        json!({ "id": "x" }),
    ))
    .await;

    let mut mcp = w.h.mcp().await;
    let other = w.case_with(&project, "Third", &[]).await;
    let said = mcp
        .call(
            "tests_delete_case",
            json!({ "org": ORG, "case": other["id"], "reason": "Not needed", "confirm": true }),
        )
        .await
        .unwrap();
    assert_eq!(said["reason"], "Not needed");
    let said = mcp
        .call("tests_case_deletions", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(said["items"][0]["reason"], "Not needed");
    w.h.drop().await;
}
