//! "Download my data": the person gets all of what Admin holds about them, with their private values, and nobody else does.

use super::*;
use mongodb::bson::{DateTime, doc};

const FILE: &str = "/members/member@acme.com/export";

#[tokio::test]
async fn a_person_downloads_everything_admin_holds_about_them() {
    let w = world_with(true).await;
    let own = json!({ "values": { "name": "Asha", "dateOfBirth": "1990-05-04", "address": "12 Park Road", "phone": "+91 98765 43210" } });
    let (s, v) = w
        .call(
            &w.member,
            Method::PUT,
            "/members/member@acme.com/profile",
            Some(own),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let address = json!({ "line1": "1 High St", "city": "Pune" });
    w.call(
        &w.member,
        Method::POST,
        "/members/member@acme.com/addresses",
        Some(address),
    )
    .await;
    let star = w
        .seed(
            "badges",
            "owner@acme.com",
            json!({ "title": "Star", "condition": "manual" }),
        )
        .await
        .0;
    let give = json!({ "badge": star, "email": "member@acme.com", "reason": "Great quarter" });
    let (s, v) = w
        .call(&w.owner, Method::POST, "/badge-awards", Some(give))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    w.seed(
        "membership-subscribers",
        "owner@acme.com",
        json!({ "email": "member@acme.com", "status": "subscribed" }),
    )
    .await;
    let messages = w.h.records.coll("_chat_messages");
    for (id, from, text) in [
        ("m1", "member@acme.com", "Hello team"),
        ("m2", "admin@acme.com", "Not yours"),
    ] {
        let row = doc! { "_id": id, "orgId": ORG, "thread": "t", "from": from, "text": text, "at": DateTime::now() };
        messages.insert_one(row).await.unwrap();
    }

    let (s, all) = w.call(&w.member, Method::GET, FILE, None).await;
    assert_eq!(s, StatusCode::OK, "{all}");
    assert_eq!(
        (&all["person"], &all["organization"]),
        (&json!("member@acme.com"), &json!("Acme"))
    );
    assert_eq!(
        all["profile"]["values"]["address"], "12 Park Road",
        "their own private values are theirs"
    );
    assert_eq!(all["profile"]["values"]["dateOfBirth"], "1990-05-04");
    assert_eq!(all["addresses"][0]["line1"], "1 High St");
    assert_eq!(
        (&all["access"]["role"], &all["alsoAsk"]),
        (&json!("member"), &json!([]))
    );
    assert_eq!(all["badges"][0]["badge"], "Star");
    assert_eq!(
        all["plansYouWaitFor"][0]["values"]["email"],
        "member@acme.com"
    );
    let history = all["history"].as_array().unwrap();
    assert!(
        history.iter().any(|h| h["values"]["action"] == "profile"),
        "{history:?}"
    );
    let said = all["teamChatMessages"].as_array().unwrap();
    assert_eq!(said.len(), 1, "only what they wrote");
    assert_eq!(said[0]["text"], "Hello team");
    assert_eq!(all["accountHealth"]["score"], 100);
    assert_eq!(all["signInCodes"]["check"], Value::Null);
    assert!(all["daysYouWereHere"]["days"].is_array());
    assert!(all["identityDocuments"]["items"].is_array());
    let text = all.to_string();
    for secret in ["admin@acme.com\",\"text", "Not yours"] {
        assert!(!text.contains(secret), "{secret}");
    }

    // Nobody else downloads it, owners included.
    for who in [&w.owner, &w.admin] {
        let (s, _) = w.call(who, Method::GET, FILE, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
    }
    w.opens_mcp().await;
    let mut mcp = w.h.mcp_as(ORG, "member@acme.com", false).await;
    let v = mcp.call("export_my_data", json!({})).await.unwrap();
    assert_eq!(v["person"], "member@acme.com");
    w.h.drop().await;
}
