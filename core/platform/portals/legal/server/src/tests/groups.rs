//! Groups of papers: who keeps them, and handing a whole group to one person.

use super::{ORG, world};
use axum::http::{Method, StatusCode};
use portal_engine::records::Actor;
use serde_json::json;

const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

#[tokio::test]
async fn a_group_of_papers_is_handed_to_a_person_at_once() {
    let w = world().await;
    let made = |module: &str, values: serde_json::Value| {
        let module = module.to_owned();
        let w = &w;
        async move {
            let by = Actor::person("nisha@acme.com");
            let values = values.as_object().unwrap();
            let made = w.h.records.create(ORG, &module, values, None, &by).await;
            made.expect("create").id
        }
    };
    let contract = made(
        "contracts",
        json!({ "title": "Employment", "status": "draft", "content": "<p>We agree.</p>", "type": "employment" }),
    )
    .await;
    let empty = made("documents", json!({ "title": "Empty", "documentType": "Letter", "category": "business", "active": true })).await;
    let old = made(
        "contracts",
        json!({ "title": "Old", "status": "terminated", "type": "employment" }),
    )
    .await;

    let body = json!({ "name": " Joining   papers ", "papers": [contract, empty] });
    let path = "/legal/paper-groups";
    let (s, _) = w.post(&w.nisha, path, body.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for (wrong, field) in [
        (json!({ "papers": [contract] }), "name"),
        (json!({ "name": "x", "papers": [] }), "papers"),
        (json!({ "name": "x", "papers": [old] }), "papers"),
        (
            json!({ "name": "x", "papers": vec![contract.clone(); 31] }),
            "papers",
        ),
        (
            json!({ "name": "x", "papers": [contract], "description": "a".repeat(501) }),
            "description",
        ),
    ] {
        let (s, e) = w.post(&w.owner, path, wrong).await;
        assert_eq!(s, REFUSED, "{e}");
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }
    let (s, group) = w.post(&w.owner, path, body).await;
    assert_eq!(s, StatusCode::CREATED, "{group}");
    assert_eq!(group["values"]["name"], "Joining papers");
    let one = format!("{path}/{}", group["id"].as_str().unwrap());

    let (s, all) = w.get(&w.nisha, path).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(all["groups"][0]["papers"].as_array().unwrap().len(), 2);
    assert_eq!(all["papers"].as_array().unwrap().len(), 2, "{all}");

    let hand = format!("{one}/hand");
    let person =
        json!({ "person": { "name": "Asha Rao", "email": "asha@acme.com" }, "message": "Welcome" });
    let (s, _) = w.post(&w.nisha, &hand, person.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let nameless = json!({ "person": { "email": "asha@acme.com" } });
    assert_eq!(w.post(&w.owner, &hand, nameless).await.0, REFUSED);
    let (s, v) = w.post(&w.owner, &hand, person.clone()).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["asked"], json!(["Employment"]));
    assert_eq!(v["left"][0]["title"], "Empty");
    let (_, again) = w.post(&w.owner, &hand, person).await;
    assert_eq!(again["asked"], json!([]));
    assert_eq!(
        again["left"][0]["why"],
        "This person has already been asked"
    );

    let less = json!({ "name": "Joining papers", "papers": [contract], "version": 99 });
    assert_eq!(w.put(&w.owner, &one, less).await.0, StatusCode::CONFLICT);
    let less =
        json!({ "name": "Joining papers", "papers": [contract], "version": group["version"] });
    let (s, v) = w.put(&w.owner, &one, less).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let gone = async |who: &str| w.call(who, Method::DELETE, &one, None).await.0;
    assert_eq!(gone(&w.nisha).await, StatusCode::FORBIDDEN);
    assert_eq!(gone(&w.owner).await, StatusCode::NO_CONTENT);
    assert_eq!(gone(&w.owner).await, StatusCode::NOT_FOUND);
    w.h.drop().await;
}
