//! The Mail page against MongoDB (`TEST_MONGODB_URI`), with Integrations played by `portal_engine::asks::serve`.

use super::support::{Crew, ORG};
use crate::leads::calling::LINE;
use axum::http::{Method, StatusCode};
use portal_engine::asks::serve;
use serde_json::{Value, json};

fn integrations(asked: &Value) -> Result<Value, String> {
    let args = &asked["args"];
    let talk = json!({ "id": "t1", "subject": "Lunch", "messages": [
        { "id": "m1", "from": { "name": "Asha", "address": "Asha@blue.example" }, "to": ["shop@acme.com"], "cc": ["not an address"] },
        { "id": "m2", "from": { "name": "", "address": "shop@acme.com" }, "to": ["asha@blue.example"], "cc": [] } ] });
    match asked["kind"].as_str().unwrap() {
        "webmail.accounts" => Ok(json!({ "accounts": [
            { "id": "g1", "name": "Shop", "by": "owner@acme.com" }, { "id": "g2", "name": "Sam", "by": "sam@acme.com" } ] })),
        "webmail.threads" => Ok(json!({ "items": [args], "next": "" })),
        "webmail.thread" => Ok(talk),
        "webmail.file" if args["file"] == "bad" => Ok(json!({ "data": "???" })),
        "webmail.file" => Ok(json!({ "data": "SGVsbG8=" })),
        _ => Err("This mailbox may only be read.".into()),
    }
}

#[tokio::test]
async fn a_mailbox_is_read_by_managers_and_by_who_connected_it() {
    let w = Crew::new(true, true).await;
    let contacts = json!([{ "name": "Asha", "role": "Owner", "phone": "+91 98765 43210", "whatsapp": "", "email": "asha@blue.example" }]);
    let lead = json!({ "name": "Blue Cafe", "category": "Cafe", "city": "Lucknow", "leadType": "creator", "contacts": contacts });
    let lead = w.create(lead, json!({})).await;
    let work = async {
        let boxes = |v: &Value| -> Vec<String> {
            let all = v["mailboxes"].as_array().unwrap().iter();
            all.map(|b| b["id"].as_str().unwrap().to_owned()).collect()
        };
        let v = w.ok(&w.owner, Method::GET, "/mail", None).await;
        assert_eq!(
            (boxes(&v), &v["canManage"]),
            (vec!["g1".into(), "g2".into()], &json!(true))
        );
        let v = w.ok(&w.member, Method::GET, "/mail", None).await;
        assert_eq!(boxes(&v), ["g2"]);
        let (s, _) = w
            .call(&w.member, Method::GET, "/mail/g1?folder=inbox", None)
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        let (s, _) = w
            .call(&w.other, Method::GET, "/mail/g2/threads/t1", None)
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND);

        let v = w
            .ok(
                &w.member,
                Method::GET,
                "/mail/g2?folder=sent&search=%20menu",
                None,
            )
            .await;
        assert_eq!(
            v["items"][0],
            json!({ "folder": "sent", "search": "menu", "next": "" })
        );

        let v = w
            .ok(&w.member, Method::GET, "/mail/g2/threads/t1", None)
            .await;
        assert_eq!(
            v["leads"],
            json!([{ "id": lead, "name": "Blue Cafe", "email": "asha@blue.example" }])
        );

        let star = Some(json!({ "what": "star" }));
        let (s, v) = w
            .call(&w.owner, Method::POST, "/mail/g2/threads/t1", star)
            .await;
        assert_eq!(s, StatusCode::BAD_GATEWAY);
        assert!(v["error"].as_str().unwrap().contains("only be read"), "{v}");

        let (s, _) = w
            .call(
                &w.owner,
                Method::GET,
                "/mail/g1/file?mail=m1&file=f1&name=a.txt",
                None,
            )
            .await;
        assert_eq!(s, StatusCode::OK);
        let (s, _) = w
            .call(
                &w.owner,
                Method::GET,
                "/mail/g1/file?mail=m1&file=bad&name=a.txt",
                None,
            )
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    };
    let ((), asked) = serve(&LINE, &w.h, ORG, work, integrations).await;
    let last = asked.last().unwrap();
    assert_eq!(
        (&last["connection"], &last["args"]["mail"]),
        (&json!("g1"), &json!("m1"))
    );
    w.h.drop().await;
}
