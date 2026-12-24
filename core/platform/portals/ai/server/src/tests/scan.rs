//! Uploaded pictures looked at by the model, which is played by `ai_reply`.

use super::*;
use crate::scan::waiting;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDATx\x9cc\xf8\xcf\xc0\xf0\x1f\0\x05\0\x01\xff\x89\x99=\x1d\0\0\0\0IEND\xaeB`\x82";

impl World {
    /// A check that waits, with the picture Asha uploaded.
    async fn waits(&self, name: &str, bytes: &[u8]) -> String {
        let path = format!("/api/o/{ORG}/files");
        let (s, f) = self.h.upload(&path, name, bytes, Some(&self.asha)).await;
        assert_eq!(s, StatusCode::CREATED, "{f}");
        let image =
            json!({ "id": f["id"], "name": f["name"], "mime": f["mime"], "size": f["size"] });
        let check = json!({ "fileName": name, "image": image, "uploadedBy": "asha@acme.com" });
        self.seed("checks", check).await
    }

    async fn check(&self, id: &str) -> Value {
        let path = format!("/m/checks/{id}");
        self.get(&self.admin, &path).await.1["values"].clone()
    }
}

#[tokio::test]
async fn looks_at_waiting_pictures_and_again_when_asked() {
    let w = world_with_events().await;
    let id = w.waits("shop.png", PNG).await;
    let said = r#"{"risk":"medium","summary":"A card may be seen."}"#;
    let (round, _) = tokio::join!(
        waiting(w.h.records.clone()),
        w.h.ai_reply(ORG, Ok(said), 80)
    );
    round.unwrap();
    let seen = w.check(&id).await;
    assert_eq!(
        (
            &seen["status"],
            &seen["risk"],
            &seen["action"],
            &seen["model"]
        ),
        (
            &json!("completed"),
            &json!("medium"),
            &json!("flagged"),
            &json!("test-model")
        ),
        "{seen}"
    );
    waiting(w.h.records.clone()).await.unwrap();

    let again = format!("/checks/{id}/look");
    assert_eq!(
        w.post(&w.asha, &again, json!({})).await.0,
        StatusCode::FORBIDDEN
    );
    let said = r#"{"risk":"low","summary":"Only a shop front."}"#;
    let ((s, seen), _) = tokio::join!(
        w.post(&w.admin, &again, json!({})),
        w.h.ai_reply(ORG, Ok(said), 80)
    );
    assert_eq!(s, StatusCode::OK, "{seen}");
    assert_eq!(seen["values"]["action"], "allowed");

    let settle = format!("/checks/{id}/settle");
    let (_, blocked) = w.post(&w.admin, &settle, json!({ "allow": false })).await;
    assert_eq!(blocked["values"]["action"], "blocked");
    let mut app = w.h.mcp_as(ORG, "dev@acme.com", true).await;
    let args =
        json!({ "org": ORG, "id": id, "allow": true, "reason": "Looked at it", "confirm": true });
    let done = app.call("settle_upload_check", args).await.unwrap();
    assert_eq!(done["action"], "allowed");
    w.h.drop().await;
}

#[tokio::test]
async fn never_guesses_a_risk() {
    let w = world_with_events().await;
    let odd = w.waits("odd.png", PNG).await;
    let (round, _) = tokio::join!(
        waiting(w.h.records.clone()),
        w.h.ai_reply(ORG, Ok("It looks fine to me."), 80)
    );
    round.unwrap();
    let seen = w.check(&odd).await;
    assert_eq!(
        (&seen["status"], &seen["risk"], &seen["action"]),
        (&json!("failed"), &json!("pending"), &json!("none"))
    );
    let (round, _) = tokio::join!(
        async {
            w.post(&w.admin, &format!("/checks/{odd}/look"), json!({}))
                .await
        },
        w.h.ai_reply(ORG, Err("The provider is down."), 0)
    );
    let error = round.1["values"]["error"].as_str().unwrap().to_owned();
    assert!(error.contains("provider is down"), "{error}");

    // Nothing to look at: a person is told, and the schedule leaves it alone.
    let bare = json!({ "fileName": "a.png" });
    let bare = w.seed("checks", bare).await;
    let (s, e) = w
        .post(&w.admin, &format!("/checks/{bare}/look"), json!({}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["error"].as_str().unwrap().contains("no picture"), "{e}");
    let moving = w.waits("party.gif", b"GIF89a\x01\0\x01\0\0\0\0;").await;
    waiting(w.h.records.clone()).await.unwrap();
    assert_eq!(w.check(&bare).await["status"], "pending");
    let skipped = w.check(&moving).await;
    assert_eq!(skipped["status"], "skipped", "{skipped}");
    assert!(skipped["error"].as_str().unwrap().contains("Only PNG"));
    w.h.drop().await;
}

const CRM: &str = include_str!("../../../../crm/portal.json");

/// The CRM behind this portal, as on the private network.
async fn crm() -> Harness {
    let crm = Harness::new(CRM, true, true).await;
    crm.send(org_event(ORG, 1, "Acme")).await;
    for (who, role) in [("olu@acme.com", "owner"), ("asha@acme.com", "member")] {
        crm.send(member_event(ORG, who, role, &["crm"], 1)).await;
    }
    let inside = axum::Router::new()
        .nest("/api", portal_engine::file_checks::routes())
        .with_state(crm.state.clone());
    let at = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = at.local_addr().unwrap();
    let app = axum::Router::new().nest("/crm", inside);
    tokio::spawn(async move { axum::serve(at, app).await });
    *crate::watch::INSIDE.lock().unwrap() = Some(format!("http://{address}/{{id}}"));
    crm
}

#[tokio::test]
async fn checks_a_picture_as_it_is_uploaded_in_another_portal() {
    let w = world_with_events().await;
    let crm = crm().await;
    let path = format!("/api/o/{ORG}/files");
    let (_, f) = crm.upload(&path, "shop.png", PNG, Some(&w.asha)).await;
    let file = f["id"].as_str().unwrap();
    let told = crm.told("crm.files.created").await.remove(0);
    let news = |values: Value| {
        let mut data = json!({ "id": file, "values": {
            "name": "shop.png", "mime": "image/png", "uploadedBy": "asha@acme.com", "module": "leads",
            "storedAt": told["storedAt"], "url": "https://crm.dashapp.cloud/x",
        } });
        let more = values.as_object().unwrap().clone();
        data["values"].as_object_mut().unwrap().extend(more);
        Envelope::new("crm.files.created", "crm", ORG, "asha@acme.com", 0, data)
    };
    let all = async || w.get(&w.admin, "/m/checks").await.1;
    // Off until an owner or admin turns it on; then only new pictures, and each one once.
    w.h.send(news(json!({}))).await;
    assert_eq!(all().await["total"], 0);
    let put = |body: Value| w.call(&w.admin, Method::PUT, "/monitoring/settings", Some(body));
    let (s, on) = put(json!({ "autoCheck": true })).await;
    assert_eq!(
        (s, &on["values"]["autoCheck"]),
        (StatusCode::OK, &json!(true))
    );
    for not in [
        json!({ "mime": "application/pdf" }),
        json!({ "storedAt": "2026-01-01T00:00:00Z" }),
        json!({ "storedAt": null }),
    ] {
        w.h.send(news(not)).await;
    }
    assert_eq!(all().await["total"], 0);
    w.h.send(news(json!({}))).await;
    w.h.send(news(json!({}))).await;
    let found = all().await;
    assert_eq!(found["total"], 1);
    let check = &found["items"][0];
    assert_eq!(check["values"]["folder"], "crm / leads");
    let id = check["id"].as_str().unwrap().to_owned();

    let said = r#"{"risk":"high","summary":"A card can be read."}"#;
    let (round, _) = tokio::join!(
        waiting(w.h.records.clone()),
        w.h.ai_reply(ORG, Ok(said), 80)
    );
    round.unwrap();
    let seen = w.check(&id).await;
    assert_eq!(seen["action"], "flagged", "{seen}");

    // Its portal hears of it and holds the picture back until somebody decides, who is no plain member.
    let hears = async || {
        let values = w.h.told("ai.checks.updated").await.pop().unwrap();
        let data = json!({ "id": id, "source": format!("crm.files:{file}"), "values": values });
        crm.send(Envelope::new(
            "ai.checks.updated",
            "ai",
            ORG,
            "olu@acme.com",
            0,
            data,
        ))
        .await;
    };
    hears().await;
    let theirs = format!("{path}/{file}");
    let opens = async |who: &str| crm.call(Method::GET, &theirs, None, Some(who)).await.0;
    assert_eq!(opens(&w.asha).await, StatusCode::NOT_FOUND);
    let one = format!("/m/checks/{id}");
    let (_, now) = w.get(&w.admin, &one).await;
    let mut values = now["values"].clone();
    values["action"] = json!("allowed");
    let change = json!({ "values": values, "version": now["version"] });
    let (s, _) = w.call(&w.asha, Method::PUT, &one, Some(change)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, no) = w.call(&w.admin, Method::DELETE, &one, None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{no}");
    let settle = format!("/checks/{id}/settle");
    w.post(&w.admin, &settle, json!({ "allow": true })).await;
    hears().await;
    assert_eq!(opens(&w.asha).await, StatusCode::OK);
    let (s, _) = w.call(&w.admin, Method::DELETE, &one, None).await;
    assert!(s.is_success(), "{s}");

    // Gone before it was looked at: skipped, with what its portal said.
    let gone = Actor::person("asha@acme.com");
    let values = json!({ "fileName": "gone.png" });
    let from = Some("crm.files:nope".to_owned());
    let made =
        w.h.records
            .create(ORG, "checks", values.as_object().unwrap(), from, &gone);
    let gone = made.await.unwrap().id;
    waiting(w.h.records.clone()).await.unwrap();
    let seen = w.check(&gone).await;
    assert_eq!(seen["status"], "skipped");
    assert_eq!(seen["error"], "The picture is no longer there.");
    crm.drop().await;
    w.h.drop().await;
}
