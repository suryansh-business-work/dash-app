//! The mailboxes of people: signing in, sending from them, and what nobody else sees of them.

use crate::inbound_tests::sent;
use crate::mailbox_work_tests::{Desk, ME, WHO, who};
use crate::mock_tests::{answer, ok};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const SEND: &str = "/gmail/v1/users/me/messages/send";

impl Desk {
    /// Asks for an email in the name of `person`; what became of it.
    async fn mail(&self, id: &str, person: &str) -> Value {
        let values = json!({ "recipient": "b@x.example", "channel": "email", "subject": "Hi", "body": "<p>Hello</p>", "status": "queued",
            "sendAs": person });
        let data =
            json!({ "id": id, "title": "x", "values": values, "changed": [], "source": null });
        let kind = "communications.messages.created";
        let ev = Envelope::new(kind, "communications", "demo", person, 1, data);
        self.h.send(ev).await;
        let all = sent(&self.h, "integrations.deliveries.created").await;
        all.last().unwrap()["data"]["values"].clone()
    }
}

#[tokio::test]
async fn a_person_sends_from_their_own_mailbox() {
    let (d, app) = Desk::new().await;
    answer(&d.replies, SEND, ok(json!({ "id": "g1" })));
    let start = d.ask("own-accounts", json!({})).await;
    assert_eq!(start["items"], json!([]));
    assert_eq!(start["apps"][0]["id"], json!(app));
    let why = d.mail("m1", ME).await;
    assert!(
        why["error"]
            .as_str()
            .unwrap_or_default()
            .contains("no mailbox of their own"),
        "{why}"
    );

    // The permission to read is not asked for, and one that was begun and left alone is no mailbox.
    let args = json!({ "like": app, "name": "Mine" });
    d.ask("own-add", args.clone()).await;
    let going = d.ask("own-add", args.clone()).await;
    let url = going["url"].as_str().unwrap();
    assert!(
        url.contains("gmail.send") && !url.contains("gmail.readonly"),
        "{url}"
    );
    assert_eq!(d.ask("own-accounts", json!({})).await["items"], json!([]));
    let to = d.sign_in(&going["url"]).await;
    assert!(to.contains("/o/demo/my-mailboxes?connected="), "{to}");
    let mine = d.ask("own-accounts", json!({})).await["items"].clone();
    assert_eq!(mine.as_array().unwrap().len(), 1);
    assert_eq!(
        (
            &mine[0]["address"],
            &mine[0]["state"],
            &mine[0]["reads"],
            &mine[0]["usual"]
        ),
        (
            &json!("help@acme.example"),
            &json!("connected"),
            &json!(false),
            &json!(true)
        )
    );
    let own = mine[0]["id"].clone();

    // Nobody else sees it, uses it or sends through it, not even an admin of Integrations.
    let theirs = d
        .ask_as("demo", "ravi@acme.example", "own-accounts", json!({}))
        .await;
    assert_eq!(theirs["data"]["items"], json!([]));
    let args_own = json!({ "connection": own });
    let refused = d
        .ask_as("demo", "ravi@acme.example", "own-test", args_own.clone())
        .await;
    assert_eq!(refused["status"], "failed");
    let all = d.ask("accounts", json!({})).await;
    assert!(
        all["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["id"] != own)
    );
    let (s, all) = d.h.get("/api/o/demo/connections").await;
    assert_eq!(s, StatusCode::OK);
    assert!(!all.to_string().contains(own.as_str().unwrap()), "{all}");
    let path = format!("/api/o/demo/connections/{}", own.as_str().unwrap());
    assert_eq!(
        d.h.call(Method::DELETE, &path, None, None).await.0,
        StatusCode::NOT_FOUND
    );

    assert_eq!(
        d.ask("own-test", args_own.clone()).await["to"],
        "help@acme.example"
    );
    let went = d.mail("m2", ME).await;
    assert_eq!(
        (&went["status"], &went["connectionId"]),
        (&json!("sent"), &own),
        "{went}"
    );
    let bodies = d
        .seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.path == SEND)
        .count();
    assert_eq!(bodies, 2);

    // A second one with another account, which becomes the usual one, until it is disconnected.
    let twin = d.ask("own-add", args.clone()).await;
    assert!(d.sign_in(&twin["url"]).await.contains("connected+already"));
    answer(&d.replies, WHO, who("asha@gmail.example"));
    let second = d.ask("own-add", args).await;
    d.sign_in(&second["url"]).await;
    let which = json!({ "connection": second["id"] });
    d.ask("own-usual", which.clone()).await;
    assert_eq!(d.mail("m3", ME).await["connectionId"], second["id"]);
    d.ask("own-disconnect", which).await;
    assert_eq!(d.mail("m4", ME).await["connectionId"], own);
    assert!(
        d.refused("own-dance", args_own.clone())
            .await
            .contains("does not know")
    );

    // A new sign-in address keeps it; who leaves the organization takes it along.
    const NEW: &str = "dev@acme.example";
    let moved = json!({ "org": "demo", "from": ME, "to": NEW });
    let ev = Envelope::new(
        "superadmin.member.email-changed",
        "superadmin",
        "demo",
        "boss@acme.example",
        0,
        moved,
    );
    d.h.send(ev).await;
    assert_eq!(d.mail("m5", NEW).await["connectionId"], own);
    let gone = json!({ "org": "demo", "email": NEW, "version": 99 });
    let ev = Envelope::new(
        "superadmin.member.removed",
        "superadmin",
        "demo",
        "boss@acme.example",
        0,
        gone,
    );
    d.h.send(ev).await;
    assert!(d.kept(own.as_str().unwrap()).await.is_none());
    assert!(d.revoked().iter().any(|b| b.contains("tok-r")));
    d.h.drop().await;
}
