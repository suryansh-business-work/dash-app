//! The prompt library: its rules, versions, reviews, numbers and public pages.

use super::*;

async fn library_prompt(w: &World) -> String {
    w.seed(
        "prompts",
        json!({ "title": "Follow-up", "kind": "library", "role": "user", "category": "sales", "status": "approved",
            "prompt": "Write to {{name}} about {{topic}}", "description": "A friendly follow-up", "tags": ["email"] }),
    )
    .await
}

async fn feature_prompt(w: &World) -> String {
    w.seed(
        "prompts",
        json!({ "title": "Reply", "key": "support.reply", "kind": "feature", "role": "system", "category": "support",
            "status": "approved", "prompt": "Answer {{name}}", "defaultPrompt": "Answer {{name}}" }),
    )
    .await
}

impl World {
    /// The record form of the portal: the generic API.
    pub(super) async fn save(&self, who: &str, id: &str, changes: Value) -> (StatusCode, Value) {
        let rec = self
            .h
            .records
            .get(ORG, "prompts", id)
            .await
            .unwrap()
            .unwrap();
        let mut values = rec.values.clone();
        values.extend(changes.as_object().unwrap().clone());
        self.call(
            who,
            Method::PUT,
            &format!("/m/prompts/{id}"),
            Some(json!({ "values": values, "version": rec.version })),
        )
        .await
    }
}

#[tokio::test]
async fn lists_the_library_by_tab_with_words_and_filters() {
    let w = world().await;
    let library = library_prompt(&w).await;
    feature_prompt(&w).await;
    // The six prompts of the Note Taker are in the library too, as AI feature prompts.
    for (query, found) in [
        ("", 8),
        ("tab=library", 1),
        ("tab=feature", 7),
        ("tab=archived", 0),
        ("q=friendly", 1),
        ("q=EMAIL", 1),
        ("category=support", 1),
        ("role=user&sort=title", 6),
        ("q=(nothing", 0),
    ] {
        let (s, got) = w.get(&w.asha, &format!("/prompts?{query}")).await;
        assert_eq!(
            (s, &got["total"]),
            (StatusCode::OK, &json!(found)),
            "{query}"
        );
    }
    let (s, _) = w
        .post(
            &w.asha,
            &format!("/prompts/{library}/archive"),
            json!({ "archived": true }),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (_, got) = w.get(&w.asha, "/prompts?tab=archived").await;
    assert_eq!(
        got["counts"],
        json!({ "feature": 7, "library": 0, "archived": 1 })
    );
    let row = &got["items"][0];
    assert_eq!(
        (
            &row["archived"],
            &row["variables"],
            &row["tokens"],
            &row["score"]
        ),
        (
            &json!(true),
            &json!(["name", "topic"]),
            &json!(9),
            &Value::Null
        )
    );
}

#[tokio::test]
async fn a_feature_prompt_changes_only_by_admins_and_keeps_what_the_feature_fills_in() {
    let w = world().await;
    let id = feature_prompt(&w).await;
    let (s, e) = w
        .save(&w.asha, &id, json!({ "prompt": "Hi {{name}}" }))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{e}");
    let (s, e) = w.save(&w.admin, &id, json!({ "prompt": "Hello" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["prompt"],
        "Keep {{name}}: the AI feature fills this in."
    );
    let (s, saved) = w
        .save(
            &w.admin,
            &id,
            json!({ "prompt": "Dear {{name}}", "defaultPrompt": "Anything" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    let (_, p) = w.get(&w.asha, &format!("/prompts/{id}")).await;
    assert_eq!(
        (
            &p["edited"],
            &p["required"],
            &p["defaultPrompt"],
            &p["canEdit"]
        ),
        (
            &json!(true),
            &json!(["name"]),
            &json!("Answer {{name}}"),
            &json!(false)
        )
    );
    // Money is for admins.
    assert!(p.get("totals").is_none());

    let reset = format!("/prompts/{id}/reset");
    assert_eq!(
        w.post(&w.asha, &reset, json!({})).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, back) = w.post(&w.admin, &reset, json!({})).await;
    assert_eq!(
        (s, &back["values"]["prompt"]),
        (StatusCode::OK, &json!("Answer {{name}}"))
    );
    let (s, _) = w
        .call(&w.admin, Method::DELETE, &format!("/m/prompts/{id}"), None)
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let library = library_prompt(&w).await;
    assert_eq!(
        w.post(&w.admin, &format!("/prompts/{library}/reset"), json!({}))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn keeps_every_version_and_brings_one_back() {
    let w = world().await;
    let id = library_prompt(&w).await;
    w.save(&w.asha, &id, json!({ "prompt": "Write to {{name}}" }))
        .await;
    // A change that is not part of the text makes no version.
    w.save(&w.asha, &id, json!({ "tags": ["email", "short"] }))
        .await;
    w.save(
        &w.admin,
        &id,
        json!({ "title": "Nudge", "model": "gpt-4o-mini" }),
    )
    .await;
    let path = format!("/prompts/{id}/versions");
    let (s, got) = w.get(&w.asha, &path).await;
    assert_eq!(s, StatusCode::OK);
    let list = got["items"].as_array().unwrap();
    assert_eq!(list.len(), 3, "{got}");
    assert_eq!(
        (&list[0]["current"], &list[0]["changed"], &list[0]["by"]),
        (
            &json!(true),
            &json!(["title", "model"]),
            &json!("dev@acme.com")
        )
    );
    assert_eq!(list[1]["changed"], json!(["prompt"]));
    assert_eq!(list[2]["by"], "seed@acme.com");

    let restore = format!("/prompts/{id}/restore");
    let (s, back) = w
        .post(&w.asha, &restore, json!({ "version": list[2]["version"] }))
        .await;
    assert_eq!(s, StatusCode::OK, "{back}");
    assert_eq!(
        (&back["values"]["title"], &back["values"]["prompt"]),
        (
            &json!("Follow-up"),
            &json!("Write to {{name}} about {{topic}}")
        )
    );
    let (_, got) = w.get(&w.asha, &path).await;
    assert_eq!(got["items"].as_array().unwrap().len(), 4);
    assert_eq!(
        w.post(&w.asha, &restore, json!({ "version": 99 })).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn duplicates_a_prompt_into_the_library() {
    let w = world().await;
    let id = feature_prompt(&w).await;
    let (s, copy) = w
        .post(&w.asha, &format!("/prompts/{id}/duplicate"), json!({}))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{copy}");
    let v = &copy["values"];
    assert_eq!(
        (&v["title"], &v["kind"], &v["status"], &v["owner"]),
        (
            &json!("Reply (copy)"),
            &json!("library"),
            &json!("draft"),
            &json!("asha@acme.com")
        )
    );
    assert!(v.get("key").is_none_or(Value::is_null));
}

#[tokio::test]
async fn counts_views_copies_and_opens() {
    let w = world().await;
    let id = library_prompt(&w).await;
    let events = format!("/prompts/{id}/events");
    for e in [
        json!({ "action": "view" }),
        json!({ "action": "copy" }),
        json!({ "action": "open", "target": "claude" }),
        json!({ "action": "open", "target": "somewhere" }),
    ] {
        assert_eq!(w.post(&w.asha, &events, e).await.0, StatusCode::OK);
    }
    let (s, _) = w.post(&w.asha, &events, json!({ "action": "steal" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let numbers = format!("/prompts/{id}/analytics?days=7");
    let (_, got) = w.get(&w.admin, &numbers).await;
    assert_eq!((&got["total"], &got["people"]), (&json!(4), &json!(1)));
    assert_eq!(got["byAction"][0], json!({ "key": "open", "count": 2 }));
    assert_eq!(got["byTarget"], json!([{ "key": "claude", "count": 1 }]));
    assert_eq!(got["byPerson"][0]["key"], "asha@acme.com");
    assert_eq!(got["daily"].as_array().unwrap().last().unwrap()["count"], 4);
    let (_, plain) = w.get(&w.asha, &numbers).await;
    assert_eq!(
        (&plain["total"], &plain["byPerson"]),
        (&json!(4), &json!([]))
    );
    let (_, list) = w.get(&w.asha, "/prompts?tab=library").await;
    assert_eq!(list["items"][0]["hits"], 4);
}

#[tokio::test]
async fn shares_a_library_prompt_on_a_public_page_until_it_is_archived() {
    let w = world().await;
    let id = library_prompt(&w).await;
    let share = format!("/prompts/{id}/share");
    assert_eq!(
        w.post(&w.asha, &share, json!({})).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, link) = w.post(&w.admin, &share, json!({ "days": 7 })).await;
    assert_eq!(s, StatusCode::CREATED, "{link}");
    assert!(link["expiresAt"].is_string());
    let token = link["url"].as_str().unwrap().rsplit('/').next().unwrap();
    let page = format!("/api/t/{token}");
    let (s, got) = w.h.get(&page).await;
    assert_eq!(s, StatusCode::OK, "{got}");
    assert_eq!(got["kind"], "prompt");
    let p = &got["page"];
    assert_eq!(
        (&p["title"], &p["variables"]),
        (&json!("Follow-up"), &json!(["name", "topic"]))
    );
    assert!(p.get("owner").is_none() && p.get("updatedBy").is_none());
    assert_eq!(
        w.h.post(&page, json!({ "target": "chatgpt" })).await.0,
        StatusCode::OK
    );
    let (_, numbers) = w.get(&w.admin, &format!("/prompts/{id}/analytics")).await;
    assert_eq!(
        (&numbers["total"], &numbers["people"]),
        (&json!(2), &json!(0))
    );

    w.post(
        &w.admin,
        &format!("/prompts/{id}/archive"),
        json!({ "archived": true }),
    )
    .await;
    assert_eq!(w.h.get(&page).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        w.post(&w.admin, &share, json!({})).await.0,
        StatusCode::CONFLICT
    );
    let feature = feature_prompt(&w).await;
    let (s, e) = w
        .post(&w.admin, &format!("/prompts/{feature}/share"), json!({}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
}

const VERDICT: &str = r#"{"score": 74, "summary": "Clear, but says nothing about length.", "strengths": ["Names the person"], "improvements": ["Say how long the message should be"]}"#;

#[tokio::test]
async fn the_ai_reviews_a_prompt_once_per_text() {
    let w = world_with_events().await;
    let id = library_prompt(&w).await;
    let path = format!("/prompts/{id}/review");
    let (asked, _) = tokio::join!(
        w.post(&w.asha, &path, json!({})),
        w.h.ai_reply(ORG, Ok(VERDICT), 300)
    );
    let (s, review) = asked;
    assert_eq!(s, StatusCode::OK, "{review}");
    assert_eq!(
        (&review["score"], &review["stale"]),
        (&json!(74), &json!(false))
    );
    // The same text is not judged twice: this answers without a model.
    let (_, again) = w.post(&w.asha, &path, json!({})).await;
    assert_eq!(again["summary"], review["summary"]);
    w.save(
        &w.asha,
        &id,
        json!({ "prompt": "Write to {{name}} in 50 words" }),
    )
    .await;
    let (_, p) = w.get(&w.asha, &format!("/prompts/{id}")).await;
    assert_eq!(p["review"]["stale"], true);

    let (failed, _) = tokio::join!(
        w.post(&w.asha, &path, json!({})),
        w.h.ai_reply(ORG, Ok("I like it"), 10)
    );
    assert_eq!(failed.0, StatusCode::BAD_GATEWAY);
    let feature = feature_prompt(&w).await;
    assert_eq!(
        w.post(&w.asha, &format!("/prompts/{feature}/review"), json!({}))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn a_switched_off_review_asks_no_model() {
    let w = world_with_events().await;
    w.seed(
        "features",
        json!({ "name": "Prompt review", "key": "ai.prompt.review", "area": "general", "enabled": false }),
    )
    .await;
    let id = library_prompt(&w).await;
    let (s, e) = w
        .post(&w.admin, &format!("/prompts/{id}/review"), json!({}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], "Prompt review is switched off.");
    let (_, log) = w.get(&w.admin, "/calls?status=skipped").await;
    assert_eq!(log["total"], 1);
}
