//! The automatic check of listing text: what apps with a key, the team and AI apps ask, what is kept, what the
//! organization's own words and sites change, and the AI's second look.

use super::{ORG, World, world, world_with};
use axum::http::{Method, StatusCode};
use serde_json::{Map, Value, json};

const OK: StatusCode = StatusCode::OK;
const FLAGGED: &str = "Quiet room. Call 98765 43210 or write to me@shop.in, pay by GPay.";

impl World {
    async fn reports_key(&self) -> String {
        let body = json!({ "name": "Listing app", "opens": ["reports"] });
        let (s, k) = self.post(&self.owner, "/legal/api-keys", body).await;
        assert_eq!(s, StatusCode::CREATED, "{k}");
        k["key"].as_str().unwrap().to_owned()
    }

    async fn app_check(&self, key: &str, body: Value) -> (StatusCode, Value) {
        let bearer = format!("Bearer {key}");
        let from = [("authorization", bearer.as_str())];
        let path = "/api/legal/v1/content/check";
        self.h
            .call_with(Method::POST, path, Some(body), None, &from)
            .await
    }

    async fn kept(&self) -> Vec<Map<String, Value>> {
        let all = self
            .h
            .records
            .all(ORG, "content-checks", &Map::new())
            .await
            .unwrap();
        all.into_iter().map(|r| r.values).collect()
    }
}

fn kinds(answer: &Value) -> Vec<String> {
    answer["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["kind"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn an_app_with_a_key_asks_before_it_publishes() {
    let w = world().await;
    let key = w.reports_key().await;
    let (s, clear) = w
        .app_check(
            &key,
            json!({ "text": "A quiet room near the station, two beds." }),
        )
        .await;
    assert_eq!(s, OK, "{clear}");
    assert_eq!(
        (
            clear["ok"].clone(),
            clear["decision"].clone(),
            clear["ai"]["state"].clone()
        ),
        (json!(true), json!("clear"), json!("off"))
    );
    assert!(w.kept().await.is_empty(), "a clear text is not kept");

    let (s, warn) = w
        .app_check(&key, json!({ "text": FLAGGED, "subject": "Room 4" }))
        .await;
    assert_eq!(s, OK, "{warn}");
    assert_eq!(
        (warn["ok"].clone(), warn["decision"].clone()),
        (json!(false), json!("warn"))
    );
    assert_eq!(kinds(&warn), ["phone", "email", "payment"]);
    let kept = w.kept().await;
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (
            kept[0]["subject"].as_str(),
            kept[0]["origin"].as_str(),
            kept[0]["flagCount"].as_f64()
        ),
        (Some("Room 4"), Some("app"), Some(3.0))
    );
    assert!(kept[0]["flags"].as_str().unwrap().contains("98765 43210"));

    let (s, e) = w.app_check(&key, json!({ "text": "  " })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["text"], "Enter the text to check");
    let (s, e) = w
        .app_check(&key, json!({ "text": "x".repeat(20_001) }))
        .await;
    assert_eq!(
        (s, e["fields"]["text"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("Use at most 20000 characters")
        )
    );
    let (s, _) = w.app_check(&key, json!({ "text": ["not", "text"] })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = w.app_check("wrong", json!({ "text": "hello" })).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // A key that opens only policies is not a key for this.
    let (_, k) = w
        .post(
            &w.owner,
            "/legal/api-keys",
            json!({ "name": "Policies", "opens": ["policies"] }),
        )
        .await;
    let (s, _) = w
        .app_check(k["key"].as_str().unwrap(), json!({ "text": "hello" }))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    w.h.drop().await;
}

#[tokio::test]
async fn the_team_tries_a_text_and_the_organizations_own_rules_apply() {
    let w = world().await;
    let try_it = |text: &str| json!({ "text": text, "subject": "" });
    let (s, found) = w
        .post(
            &w.nisha,
            "/legal/content-check",
            try_it("see https://pay.shop.example.com and shopping.in, cash only"),
        )
        .await;
    assert_eq!(s, OK, "{found}");
    assert_eq!(kinds(&found), ["link", "link"]);
    assert_eq!(w.kept().await[0]["subject"], "A pasted text");
    assert_eq!(w.kept().await[0]["origin"], "person");

    let mine = json!({ "settings": { "allowedDomains": ["Shop.Example.com", " shop.example.com "], "blockedWords": ["Cash only", "cash only", ""] } });
    let (s, saved) = w.put(&w.owner, "/legal/settings", mine).await;
    assert_eq!(s, OK, "{saved}");
    assert_eq!(
        saved["settings"]["allowedDomains"],
        json!(["shop.example.com"])
    );
    assert_eq!(saved["settings"]["blockedWords"], json!(["cash only"]));
    let (_, found) = w
        .post(
            &w.nisha,
            "/legal/content-check",
            try_it("see https://pay.shop.example.com and shopping.in, cash only"),
        )
        .await;
    assert_eq!(kinds(&found), ["link", "word"]);

    let too_many: Vec<String> = (0..201).map(|n| format!("word{n}")).collect();
    let (s, e) = w
        .put(
            &w.owner,
            "/legal/settings",
            json!({ "settings": { "blockedWords": too_many } }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert_eq!(e["fields"]["blockedWords"], "List at most 200");
    let long = vec!["x".repeat(81)];
    let (s, e) = w
        .put(
            &w.owner,
            "/legal/settings",
            json!({ "settings": { "allowedDomains": long } }),
        )
        .await;
    assert_eq!(
        (s, e["fields"]["allowedDomains"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("Keep each to 80 characters")
        )
    );
    let (s, _) = w.post(&w.nisha, "/legal/content-check", json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn the_ai_reads_the_text_when_the_organization_asks_for_it() {
    let w = world_with(true).await;
    let (s, _) = w
        .put(
            &w.owner,
            "/legal/settings",
            json!({ "settings": { "checkWithAi": true } }),
        )
        .await;
    assert_eq!(s, OK);
    let text = "Quiet room. nine eight seven six five four three two one zero";
    let plain = json!({ "text": "Message me on the app, my number is the same as my name length times a million" });
    let ask = w.post(&w.nisha, "/legal/content-check", plain);
    let reply = w.h.ai_reply(
        ORG,
        Ok(r#"{ "concern": true, "reasons": ["Hides a number in a riddle", ""] }"#),
        30,
    );
    let ((s, found), _) = tokio::join!(ask, reply);
    assert_eq!(s, OK, "{found}");
    assert_eq!(
        (
            found["ok"].clone(),
            found["ai"]["state"].clone(),
            kinds(&found)
        ),
        (json!(false), json!("concern"), vec!["ai".to_owned()])
    );
    assert_eq!(found["flags"][0]["message"], "Hides a number in a riddle");

    let ask = w.post(
        &w.nisha,
        "/legal/content-check",
        json!({ "text": "A quiet room" }),
    );
    let reply =
        w.h.ai_reply(ORG, Ok(r#"{ "concern": false, "reasons": [] }"#), 30);
    let ((_, found), _) = tokio::join!(ask, reply);
    assert_eq!(
        (found["ok"].clone(), found["ai"]["state"].clone()),
        (json!(true), json!("clear"))
    );

    let ask = w.post(
        &w.nisha,
        "/legal/content-check",
        json!({ "text": "A quiet room" }),
    );
    let reply =
        w.h.ai_reply(ORG, Ok(r#"{ "concern": true, "reasons": [] }"#), 30);
    let ((_, found), _) = tokio::join!(ask, reply);
    assert_eq!(
        found["flags"][0]["message"],
        "The AI found something it would not publish."
    );

    // The AI failing never hides what the rules found.
    let ask = w.post(&w.nisha, "/legal/content-check", json!({ "text": text }));
    let reply = w.h.ai_reply(ORG, Err("No AI is connected"), 0);
    let ((_, found), _) = tokio::join!(ask, reply);
    assert_eq!(
        (found["ai"]["state"].clone(), kinds(&found)),
        (json!("unavailable"), vec!["phone".to_owned()])
    );
    assert!(
        found["ai"]["error"]
            .as_str()
            .unwrap()
            .contains("No AI is connected"),
        "{found}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_organization_without_events_still_gets_the_rules() {
    let w = world().await;
    let (_, _) = w
        .put(
            &w.owner,
            "/legal/settings",
            json!({ "settings": { "checkWithAi": true } }),
        )
        .await;
    let (_, found) = w
        .post(
            &w.nisha,
            "/legal/content-check",
            json!({ "text": "Call 98765 43210" }),
        )
        .await;
    assert_eq!(
        (found["ai"]["state"].clone(), kinds(&found)),
        (json!("unavailable"), vec!["phone".to_owned()])
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_app_checks_a_text_with_a_reason() {
    let w = world().await;
    let mut ai = w.h.mcp_as(ORG, "boss@acme.com", true).await;
    let found = ai.call("check_listing_text", json!({ "org": ORG, "reason": "Before publishing", "text": FLAGGED, "subject": "Room 4" })).await.unwrap();
    assert_eq!(kinds(&found), ["phone", "email", "payment"]);
    assert_eq!(w.kept().await[0]["origin"], "assistant");
    assert!(
        ai.call("check_listing_text", json!({ "org": ORG, "text": FLAGGED }))
            .await
            .is_err(),
        "a reason is needed"
    );
    w.h.drop().await;
}

/// What Legal tells the other portals when it decides an appeal: the portal that holds the penalty (Admin's member
/// health) lifts it by this event, so it must say whose account, what was taken and how the appeal ended.
#[tokio::test]
async fn deciding_an_appeal_tells_the_other_portals_what_to_lift() {
    let w = world_with(true).await;
    let new = json!({ "subject": "Late cancellation (HP-000007)", "appellantEmail": "c@x.com", "account": "c@x.com", "accountType": "customer",
        "action": "deduction", "points": -5, "reason": "incorrect", "message": "I cancelled in time" });
    let (s, a) = w.post(&w.nisha, "/legal/appeals", new).await;
    assert_eq!(s, StatusCode::CREATED, "{a}");
    let id = a["id"].as_str().unwrap();
    let (s, d) = w
        .post(
            &w.owner,
            &format!("/legal/appeals/{id}/decide"),
            json!({ "decision": "accept", "note": "You were right" }),
        )
        .await;
    assert_eq!(s, OK, "{d}");

    let told = w.queued(r"^legal\.appeals\.updated$").await;
    let v = &told.last().expect("the decision is told").data["values"];
    assert_eq!(
        (
            v["status"].as_str(),
            v["account"].as_str(),
            v["accountType"].as_str(),
            v["action"].as_str()
        ),
        (
            Some("accepted"),
            Some("c@x.com"),
            Some("customer"),
            Some("deduction")
        )
    );
    assert_eq!(
        (
            v["points"].as_f64(),
            v["appealNo"].as_str(),
            v["decidedBy"].as_str()
        ),
        (Some(-5.0), Some("APL-000001"), Some("boss@acme.com"))
    );
    assert!(v["subject"].as_str().unwrap().contains("HP-000007"));
    w.h.drop().await;
}
