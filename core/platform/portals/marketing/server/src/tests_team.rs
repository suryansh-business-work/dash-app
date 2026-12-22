//! Who works on a social account, and the profile links of the accounts in the footer of emails, against MongoDB.

use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const NO: StatusCode = StatusCode::FORBIDDEN;

impl World {
    /// Saves the account again with these values changed, as `who`, from the version it has.
    async fn change(&self, who: &str, id: &str, more: Value, status: StatusCode) {
        let version = self
            .h
            .records
            .get(ORG, "channels", id)
            .await
            .unwrap()
            .unwrap()
            .version;
        let mut values = self.values("channels", id).await;
        for (k, v) in more.as_object().unwrap() {
            values.insert(k.clone(), v.clone());
        }
        let body = json!({ "values": values, "version": version });
        let path = format!("/m/channels/{id}");
        self.refused(who, Method::PUT, &path, Some(body), status)
            .await;
    }

    async fn post_on(&self, who: &str, account: &str, status: StatusCode) {
        let values = json!({ "title": "News", "network": "x", "text": "Hi", "account": account });
        let body = Some(json!({ "values": values }));
        let status = if status == StatusCode::OK {
            StatusCode::CREATED
        } else {
            status
        };
        self.refused(who, Method::POST, "/m/posts", body, status)
            .await;
    }
}

#[tokio::test]
async fn the_profile_links_of_the_accounts_close_every_email() {
    let w = world().await;
    let pages = [
        ("Page", "instagram", "https://instagram.com/acme", true),
        ("Gone", "x", "https://x.com/old", false),
        ("Blog", "", "https://blog.example/acme?a=1&b=2", true),
        ("Without", "threads", "", true),
    ];
    for (name, network, url, active) in pages {
        let mut v = json!({ "name": name, "profileUrl": url, "active": active });
        if !network.is_empty() {
            v["network"] = json!(network);
        }
        w.seed("channels", v).await;
    }
    let body = json!({ "design": { "blocks": [{ "kind": "title", "title": "Hello" }] } });
    let p = w
        .ok(&w.member, Method::POST, "/email-design/preview", Some(body))
        .await;
    let page = p["html"].as_str().unwrap();
    assert!(
        page.contains("href=\"https://instagram.com/acme\">Instagram</a>"),
        "{page}"
    );
    assert!(
        page.contains("href=\"https://blog.example/acme?a=1&amp;b=2\">Blog</a>"),
        "{page}"
    );
    assert!(!page.contains("x.com/old") && !page.contains("Threads"));
    let kept = w
        .ok(&w.owner, Method::PUT, "/email-theme", Some(json!({})))
        .await;
    assert!(kept["theme"].get("profiles").is_none());
    w.h.drop().await;
}

#[tokio::test]
async fn a_limited_account_is_worked_on_by_its_owner_and_team() {
    let w = world().await;
    let mine =
        json!({ "name": "Page", "network": "x", "owner": "ann@acme.com", "team": ["bo@acme.com"] });
    let id = w.seed("channels", mine).await;
    // Anybody makes an account; its team decides after that.
    let made = json!({ "values": { "name": "New" } });
    w.refused(
        &w.member,
        Method::POST,
        "/m/channels",
        Some(made),
        StatusCode::CREATED,
    )
    .await;
    // Open to every member until its owner limits it.
    w.post_on(&w.member, &id, StatusCode::OK).await;
    w.change(&w.owner, &id, json!({ "limited": true }), StatusCode::OK)
        .await;
    w.post_on(&w.member, &id, NO).await;
    w.post_on(&w.owner, &id, StatusCode::OK).await;
    w.change(&w.member, &id, json!({ "monthlyBudget": 5 }), NO)
        .await;

    // A member on the team works on it, but does not decide who does.
    let mut team = w.values("channels", &id).await["team"].clone();
    team.as_array_mut().unwrap().push(json!("sam@acme.com"));
    w.change(&w.owner, &id, json!({ "team": team }), StatusCode::OK)
        .await;
    w.post_on(&w.member, &id, StatusCode::OK).await;
    w.change(
        &w.member,
        &id,
        json!({ "monthlyBudget": 5 }),
        StatusCode::OK,
    )
    .await;
    w.change(&w.member, &id, json!({ "limited": false }), NO)
        .await;
    w.change(&w.member, &id, json!({ "owner": "sam@acme.com" }), NO)
        .await;

    // The inbox follows the account.
    let item = json!({ "message": "Nice", "kind": "comment", "network": "x", "account": id, "status": "open" });
    let item = w.seed("inbox", item).await;
    let other = w
        .seed("channels", json!({ "name": "Other", "limited": true }))
        .await;
    let mut values = w.values("inbox", &item).await;
    values.insert("account".into(), json!(other));
    let body = json!({ "values": values, "version": 1 });
    let path = format!("/m/inbox/{item}");
    w.refused(&w.member, Method::PUT, &path, Some(body), NO)
        .await;
    let reply = json!({ "text": "Thanks", "private": false });
    let path = format!("/inbox/{item}/reply");
    let (status, _) = w.call(&w.member, Method::POST, &path, Some(reply)).await;
    assert_ne!(status, NO);
    let item = w
        .seed("inbox", json!({ "message": "Hm", "kind": "comment", "network": "x", "account": other, "status": "open" }))
        .await;
    let reply = json!({ "text": "Thanks", "private": false });
    let path = format!("/inbox/{item}/reply");
    w.refused(&w.member, Method::POST, &path, Some(reply), NO)
        .await;
    let path = format!("/inbox/{item}/moderate");
    w.refused(
        &w.member,
        Method::POST,
        &path,
        Some(json!({ "action": "hide" })),
        NO,
    )
    .await;
    w.h.drop().await;
}
