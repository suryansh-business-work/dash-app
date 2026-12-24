//! The Note Taker's prompts in the prompt library: found there with what they cost, and tuned there like any other.

use super::*;

const GENERAL: &str = "notetaker.notes.general";
const RULES: &str = "notetaker.notes.rules";

/// The Integrations portal says that a note taker call is done.
fn delivered() -> Envelope {
    Envelope::new(
        "integrations.deliveries.created",
        "integrations",
        ORG,
        "asha@acme.com",
        1,
        json!({ "id": "n1", "title": "AI", "changed": [], "source": "ai.ai-requests:n1",
            "values": { "channel": "ai", "status": "completed", "feature": GENERAL, "requestedBy": "AI",
                "person": "asha@acme.com", "provider": "OpenAI", "model": "gpt-4o-mini", "tokensIn": 1000,
                "tokensOut": 500, "durationMs": 640, "sentAt": iso(now_ms() - 1000) } }),
    )
}

impl World {
    /// The prompt of the engine, as the AI calls of the Note Taker send it.
    async fn engine_prompt(&self, key: &str) -> Value {
        let (s, p) = self.get(&self.admin, &format!("/ai/prompts/{key}")).await;
        assert_eq!(s, StatusCode::OK, "{p}");
        p
    }

    /// The library's row of a Note Taker prompt.
    async fn row(&self, key: &str) -> Value {
        let (s, list) = self
            .get(&self.asha, "/prompts?tab=feature&pageSize=50")
            .await;
        assert_eq!(s, StatusCode::OK, "{list}");
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["key"] == key)
            .unwrap_or_else(|| panic!("{key} in {list}"))
            .clone()
    }

    async fn feature_of(&self, key: &str) -> Value {
        let key = json!({ "key": format!("ai.{key}") });
        let found = self
            .h
            .records
            .all(ORG, "features", key.as_object().unwrap())
            .await
            .unwrap();
        json!(found.first().expect("a feature").values)
    }
}

#[tokio::test]
async fn shows_the_note_taker_prompts_in_the_library_and_what_they_cost() {
    let w = world().await;
    let (s, list) = w.get(&w.asha, "/prompts?tab=feature&pageSize=50").await;
    assert_eq!(s, StatusCode::OK, "{list}");
    let keys: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["key"].as_str())
        .filter(|k| k.starts_with("notetaker."))
        .collect();
    assert_eq!(keys.len(), 6, "{keys:?}");
    // Asking again adds nothing: each prompt is there once.
    let (_, again) = w.get(&w.asha, "/prompts?tab=feature&pageSize=50").await;
    assert_eq!(again["total"], list["total"]);

    let rules = w.row(RULES).await;
    let general = w.row(GENERAL).await;
    let shipped = w.engine_prompt(GENERAL).await;
    assert_eq!(
        (
            &rules["role"],
            &general["role"],
            &general["kind"],
            &general["status"]
        ),
        (
            &json!("system"),
            &json!("user"),
            &json!("feature"),
            &json!("approved")
        )
    );
    assert_eq!(
        (&general["prompt"], &general["title"], &general["canEdit"]),
        (&shipped["content"], &shipped["name"], &json!(false))
    );
    let (_, detail) = w
        .get(
            &w.asha,
            &format!("/prompts/{}", general["id"].as_str().unwrap()),
        )
        .await;
    assert_eq!(detail["defaultPrompt"], shipped["defaultContent"]);
    assert!(detail.get("totals").is_none(), "money is for admins");

    // The AI feature of the request names its prompt and the rules, which is how the library knows what it cost.
    let feature = w.feature_of(GENERAL).await;
    assert_eq!(
        (&feature["userPrompt"], &feature["systemPrompt"]),
        (&general["id"], &rules["id"])
    );
    assert_eq!(
        feature["description"],
        "Writes the notes of a recorded meeting from its transcript."
    );

    w.h.send(delivered()).await;
    let (_, cost) = w
        .get(
            &w.admin,
            &format!("/prompts/{}", general["id"].as_str().unwrap()),
        )
        .await;
    assert_eq!(cost["totals"]["calls"], 1, "{cost}");
    assert_eq!(cost["totals"]["costUsd"], json!(0.00045), "{cost}");
    assert_eq!(cost["features"][0]["key"], "ai.notetaker.notes.general");
    // The rules are part of every request, so they carry the same call.
    let (_, shared) = w
        .get(
            &w.admin,
            &format!("/prompts/{}", rules["id"].as_str().unwrap()),
        )
        .await;
    assert_eq!(shared["totals"]["calls"], 1, "{shared}");
    let (s, board) = w.get(&w.admin, "/prompts/dashboard").await;
    assert_eq!(s, StatusCode::OK, "{board}");
    assert_eq!(board["featurePrompts"], 6, "{board}");
    let there = board["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["key"] == GENERAL)
        .unwrap()
        .clone();
    assert_eq!(
        (&there["calls"], &there["costUsd"]),
        (&json!(1), &json!(0.00045))
    );
}

#[tokio::test]
async fn tunes_a_note_taker_prompt_from_the_library_for_the_organization() {
    let w = world().await;
    let general = w.row(GENERAL).await;
    let id = general["id"].as_str().unwrap().to_owned();
    let shipped = w.engine_prompt(GENERAL).await;
    let text = shipped["content"].as_str().unwrap().to_owned();

    // Members read it and admins change it.
    let (s, _) = w
        .save(
            &w.asha,
            &id,
            json!({ "prompt": format!("{text} Be brief.") }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(w.engine_prompt(GENERAL).await["isDefault"], true);
    // The request must keep what the notes are made from; the library says so on its own field.
    let (s, e) = w
        .save(&w.admin, &id, json!({ "prompt": "Write the notes." }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(
        e["fields"]["prompt"]
            .as_str()
            .unwrap()
            .contains("{{transcript}}"),
        "{e}"
    );
    assert_eq!(w.engine_prompt(GENERAL).await["isDefault"], true);

    // A change in the library is the organization's prompt at once: the next meeting is written with it.
    let tuned = format!("{text} Be brief.");
    let (s, e) = w
        .save(
            &w.admin,
            &id,
            json!({ "prompt": tuned, "model": "gpt-4o-mini" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{e}");
    let now = w.engine_prompt(GENERAL).await;
    assert_eq!(
        (
            &now["content"],
            &now["model"],
            &now["isDefault"],
            &now["updatedBy"],
            &now["version"]
        ),
        (
            &json!(tuned),
            &json!("gpt-4o-mini"),
            &json!(false),
            &json!("dev@acme.com"),
            &json!(1)
        )
    );
    let row = w.row(GENERAL).await;
    assert_eq!(
        (&row["prompt"], &row["edited"], &row["model"]),
        (&json!(tuned), &json!(true), &json!("gpt-4o-mini"))
    );
    // Other organizations keep the shipped text.
    w.h.send(org_event("beta", 1, "Beta")).await;
    w.h.send(member_event("beta", "dev@acme.com", "admin", &["ai"], 1))
        .await;
    let (_, theirs) =
        w.h.call(
            Method::GET,
            &format!("/api/o/beta/ai/prompts/{GENERAL}"),
            None,
            Some(&w.admin),
        )
        .await;
    assert_eq!(theirs["isDefault"], true, "{theirs}");

    // Saving it unchanged asks the engine nothing; the text of the shipped prompt takes the organization back.
    let (s, _) = w
        .save(&w.admin, &id, json!({ "title": "Meeting notes: general" }))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.engine_prompt(GENERAL).await["version"], 1);
    let (s, back) = w
        .save(&w.admin, &id, json!({ "prompt": text, "model": "" }))
        .await;
    assert_eq!(s, StatusCode::OK, "{back}");
    assert_eq!(w.engine_prompt(GENERAL).await["isDefault"], true);

    // The reset button of the library does the same, and an old version comes back through the engine too.
    let (s, _) = w.save(&w.admin, &id, json!({ "prompt": tuned })).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.engine_prompt(GENERAL).await["content"], json!(tuned));
    let reset = format!("/prompts/{id}/reset");
    assert_eq!(
        w.post(&w.asha, &reset, json!({})).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, back) = w.post(&w.admin, &reset, json!({})).await;
    assert_eq!(
        (s, &back["values"]["prompt"]),
        (StatusCode::OK, &json!(text))
    );
    assert_eq!(w.engine_prompt(GENERAL).await["isDefault"], true);
}

#[tokio::test]
async fn follows_the_text_the_engine_has_when_it_is_changed_there() {
    let w = world().await;
    let general = w.row(GENERAL).await;
    let shipped = w.engine_prompt(GENERAL).await;
    let tuned = format!("{} Name every owner.", shipped["content"].as_str().unwrap());
    // The prompt page of the organization (the engine's own route) is another way to tune it.
    let (s, saved) = w
        .call(
            &w.admin,
            Method::PUT,
            &format!("/ai/prompts/{GENERAL}"),
            Some(json!({ "content": tuned, "model": "gpt-4o-mini", "version": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    let row = w.row(GENERAL).await;
    assert_eq!(
        (&row["id"], &row["prompt"], &row["model"], &row["edited"]),
        (
            &general["id"],
            &json!(tuned),
            &json!("gpt-4o-mini"),
            &json!(true)
        )
    );
    // The text before is kept as a version of the prompt, next to the one it has now.
    let (s, versions) = w
        .get(
            &w.admin,
            &format!("/prompts/{}/versions", general["id"].as_str().unwrap()),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{versions}");
    assert_eq!(versions["items"].as_array().unwrap().len(), 2, "{versions}");
    // And back to the shipped text there.
    let (s, _) = w
        .post(&w.admin, &format!("/ai/prompts/{GENERAL}/reset"), json!({}))
        .await;
    assert_eq!(s, StatusCode::OK);
    let row = w.row(GENERAL).await;
    assert_eq!(
        (&row["prompt"], &row["model"]),
        (&shipped["content"], &json!(""))
    );
}

#[tokio::test]
async fn gives_ai_clients_the_note_taker_prompts_and_lets_admins_reset_them() {
    let w = world().await;
    w.opens_mcp().await;
    let mut asha = w.h.mcp_as(ORG, "asha@acme.com", true).await;
    let mut dev = w.h.mcp_as(ORG, "dev@acme.com", true).await;
    let listed = call(&mut asha, "list_ai_prompts", json!({ "tab": "feature" }))
        .await
        .unwrap();
    assert!(
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["key"] == GENERAL),
        "{listed}"
    );
    let general = w.row(GENERAL).await;
    let id = general["id"].as_str().unwrap().to_owned();
    let shipped = w.engine_prompt(GENERAL).await;
    let (s, _) = w
        .save(
            &w.admin,
            &id,
            json!({ "prompt": format!("{} Be brief.", shipped["content"].as_str().unwrap()) }),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert!(
        call(
            &mut asha,
            "reset_ai_prompt",
            json!({ "id": id, "reason": "Back to normal", "confirm": true })
        )
        .await
        .is_err()
    );
    let back = call(
        &mut dev,
        "reset_ai_prompt",
        json!({ "id": id, "reason": "Back to normal", "confirm": true }),
    )
    .await
    .unwrap();
    assert_eq!(back["values"]["prompt"], shipped["content"]);
    assert_eq!(w.engine_prompt(GENERAL).await["isDefault"], true);
}
