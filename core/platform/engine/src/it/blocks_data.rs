//! Building blocks through the CRM-like portal of `blocks.rs`: AI calls, the staff directory, mention emails, saved
//! views and layouts, map points and spreadsheets.

use super::blocks::{ASHA, BOSS, OUTSIDER, RAVI, cookie, harness, sso_named};
use super::member_event;
use crate::ai::AiAsk;
use crate::auth::User;
use crate::lookups::{Lookup, LookupError};
use crate::mail::{Mail, Mention};
use crate::records::Actor;
use axum::body::Body;
use axum::http::{Method, StatusCode};
use http_body_util::BodyExt;
use mongodb::bson::{Document, doc};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize, JsonSchema, PartialEq)]
struct Score {
    score: u8,
    reason: String,
}

/// A picked model and pictures travel in a part of their own; an Integrations portal that does not know it refuses the
/// question, and the person reads that it is not available yet.
#[tokio::test]
async fn a_question_with_a_picked_model_and_a_picture() {
    let h = harness().await;
    let png = b"\x89PNG\r\n\x1a\n....".to_vec();
    let ask = || {
        AiAsk::new("score.user")
            .var("lead", "Cafe Blue")
            .var("city", "Pune")
            .model("big-1")
            .image(png.clone())
    };
    let outbox = h.records.db.collection::<Document>(crate::events::OUTBOX);
    let asked = doc! { "routingKey": "crm.ai-requests.created" };
    let (r, a) = (h.records.clone(), ask());
    let task = tokio::spawn(async move { r.ai().ask_text("acme", a).await });
    h.ai_reply("acme", Ok("8"), 4).await;
    assert_eq!(task.await.unwrap().unwrap().text, "8");
    let sent = outbox.find_one(asked.clone()).await.unwrap().unwrap();
    let ev: Value = serde_json::from_str(sent.get_str("body").unwrap()).unwrap();
    let v = &ev["data"]["values"];
    assert_eq!(
        (&v["prompt"], &v["ask"]["prompt"], &v["ask"]["model"]),
        (
            &json!(""),
            &json!("Score Cafe Blue in Pune."),
            &json!("big-1")
        )
    );
    assert_eq!(v["ask"]["images"][0]["mime"], "image/png");

    let (r, a) = (h.records.clone(), ask());
    let task = tokio::spawn(async move { r.ai().ask_text("acme", a).await });
    h.ai_reply("acme", Err("The question is empty."), 0).await;
    let e = task.await.unwrap().unwrap_err();
    assert_eq!(e.status, StatusCode::NOT_IMPLEMENTED);
    assert!(e.message.contains("not available yet"), "{}", e.message);

    // Nothing is sent or counted for a question that cannot be asked.
    let bad = ask().image(b"<svg/>".to_vec());
    let e = h.records.ai().ask_text("acme", bad).await.unwrap_err();
    assert_eq!(e.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(outbox.count_documents(asked).await.unwrap(), 2);
    assert_eq!(h.records.ai().usage("acme", None).await.unwrap().calls, 2);
    h.drop().await;
}

/// AI from an extension: prompts with placeholders go out as `<portal>.ai-requests.created`, Integrations'
/// delivery brings the answer back; JSON answers are checked; usage is counted and limited; prompts and settings
/// are edited by admins.
#[tokio::test]
async fn ai_calls_go_through_integrations_with_limits() {
    let h = harness().await;
    let records = h.records.clone();
    let ask = |who: &'static str| {
        AiAsk::new("score.user")
            .system("score.system")
            .var("lead", "Cafe Blue")
            .var("city", "Lucknow")
            .by(who)
    };

    // A JSON answer in a fenced block, checked against the type's schema.
    let r = records.clone();
    let a = ask(ASHA);
    let task = tokio::spawn(async move { r.ai().ask_json::<Score>("acme", a).await });
    let request = h
        .ai_reply(
            "acme",
            Ok("Here you go:\n```json\n{ \"score\": 7, \"reason\": \"Busy street\" }\n```"),
            120,
        )
        .await;
    let score = task.await.unwrap().unwrap();
    assert_eq!(
        score,
        Score {
            score: 7,
            reason: "Busy street".into()
        }
    );
    let sent = h
        .records
        .db
        .collection::<Document>(crate::events::OUTBOX)
        .find_one(doc! { "routingKey": "crm.ai-requests.created" })
        .await
        .unwrap()
        .unwrap();
    let ev: Value = serde_json::from_str(sent.get_str("body").unwrap()).unwrap();
    assert_eq!(ev["data"]["id"], json!(request));
    let v = &ev["data"]["values"];
    assert_eq!(
        (
            v["status"].as_str(),
            v["channel"].as_str(),
            v["feature"].as_str()
        ),
        (Some("queued"), Some("ai"), Some("score.user"))
    );
    assert_eq!(v["prompt"], "Score Cafe Blue in Lucknow.");
    assert_eq!(v["responseFormat"], "json_schema");
    assert_eq!(v["person"], ASHA);
    let system = v["system"].as_str().unwrap();
    assert!(
        system.starts_with("You score leads from 0 to 10."),
        "{system}"
    );
    assert!(system.contains("JSON Schema"), "{system}");

    // Not JSON: 502, but the call still counts.
    let r = records.clone();
    let a = ask(ASHA);
    let task = tokio::spawn(async move { r.ai().ask_json::<Score>("acme", a).await });
    h.ai_reply("acme", Ok("I think it is a seven."), 10).await;
    assert_eq!(
        task.await.unwrap().unwrap_err().status,
        StatusCode::BAD_GATEWAY
    );

    // A failed delivery: 502 with the reason.
    let r = records.clone();
    let a = ask(RAVI);
    let task = tokio::spawn(async move { r.ai().ask_text("acme", a).await });
    h.ai_reply("acme", Err("No AI provider is set up."), 0)
        .await;
    let err = task.await.unwrap().unwrap_err();
    assert_eq!(err.status, StatusCode::BAD_GATEWAY);
    assert!(err.message.contains("No AI provider"), "{}", err.message);

    // Usage: the organization's and the person's; admins see everyone's.
    let (s, mine) = h
        .call(
            Method::GET,
            "/api/o/acme/ai/usage",
            None,
            Some(&cookie(ASHA)),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{mine}");
    assert_eq!(mine["org"], json!({ "calls": 3, "tokens": 130 }));
    assert_eq!(mine["me"], json!({ "calls": 2, "tokens": 130 }));
    assert_eq!(mine["people"], json!([]));
    let (_, all) = h
        .call(
            Method::GET,
            "/api/o/acme/ai/usage",
            None,
            Some(&cookie(BOSS)),
        )
        .await;
    assert_eq!(
        all["people"],
        json!([{ "email": ASHA, "calls": 2, "tokens": 130 }, { "email": RAVI, "calls": 1, "tokens": 0 }])
    );

    // Limits per person: Asha is over hers at once; Ravi's call waits and times out.
    let mut settings = json!({
        "enabled": true, "period": "month", "utcOffsetMinutes": 330, "orgCalls": 0, "personCalls": 2,
        "orgTokens": 0, "personTokens": 0, "timeoutSeconds": 5, "version": 0
    });
    let (s, _) = h
        .call(
            Method::PUT,
            "/api/o/acme/ai/settings",
            Some(settings.clone()),
            Some(&cookie(ASHA)),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, saved) = h
        .call(
            Method::PUT,
            "/api/o/acme/ai/settings",
            Some(settings.clone()),
            Some(&cookie(BOSS)),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["version"], 1);
    let (s, _) = h
        .call(
            Method::PUT,
            "/api/o/acme/ai/settings",
            Some(settings.clone()),
            Some(&cookie(BOSS)),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "stale version");
    let err = records.ai().ask_text("acme", ask(ASHA)).await.unwrap_err();
    assert_eq!(err.status, StatusCode::TOO_MANY_REQUESTS);
    let err = records.ai().ask_text("acme", ask(RAVI)).await.unwrap_err();
    assert_eq!(err.status, StatusCode::GATEWAY_TIMEOUT);

    // Switched off for the organization, then one prompt switched off.
    settings["enabled"] = json!(false);
    settings["personCalls"] = json!(0);
    settings["version"] = json!(1);
    h.call(
        Method::PUT,
        "/api/o/acme/ai/settings",
        Some(settings.clone()),
        Some(&cookie(BOSS)),
    )
    .await;
    let err = records.ai().ask_text("acme", ask(RAVI)).await.unwrap_err();
    assert_eq!(err.status, StatusCode::FORBIDDEN);
    settings["enabled"] = json!(true);
    settings["version"] = json!(2);
    let (s, _) = h
        .call(
            Method::PUT,
            "/api/o/acme/ai/settings",
            Some(settings),
            Some(&cookie(BOSS)),
        )
        .await;
    assert_eq!(s, StatusCode::OK);

    // Prompts: listed, edited by admins (keeping the required placeholders), previewed by anyone, reset.
    let (_, list) = h
        .call(
            Method::GET,
            "/api/o/acme/ai/prompts",
            None,
            Some(&cookie(ASHA)),
        )
        .await;
    // The portal's two, the two of the global search and the two of the table search, which every portal has.
    assert_eq!(list["items"].as_array().unwrap().len(), 6);
    assert_eq!(list["items"][1]["placeholders"], json!(["lead", "city"]));
    let path = "/api/o/acme/ai/prompts/score.user";
    let edit = |content: &str, version: i64| json!({ "content": content, "version": version });
    assert_eq!(
        h.call(
            Method::PUT,
            path,
            Some(edit("Rate {{lead}}.", 0)),
            Some(&cookie(ASHA))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (s, bad) = h
        .call(
            Method::PUT,
            path,
            Some(edit("Rate it.", 0)),
            Some(&cookie(BOSS)),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        bad["fields"]["content"]
            .as_str()
            .unwrap()
            .contains("{{lead}}")
    );
    let (s, p) = h
        .call(
            Method::PUT,
            path,
            Some(edit("Rate {{lead}} please.", 0)),
            Some(&cookie(BOSS)),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(
        (p["version"].as_i64(), p["isDefault"].as_bool()),
        (Some(1), Some(false))
    );
    assert_eq!(p["updatedBy"], BOSS);
    assert_eq!(
        h.call(
            Method::PUT,
            path,
            Some(edit("Rate {{lead}}!", 0)),
            Some(&cookie(BOSS))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let (_, preview) = h
        .call(
            Method::POST,
            &format!("{path}/preview"),
            Some(json!({ "vars": {} })),
            Some(&cookie(RAVI)),
        )
        .await;
    assert_eq!(
        preview,
        json!({ "text": "Rate {{lead}} please.", "missing": ["lead"] })
    );
    let r = records.clone();
    let a = ask(RAVI);
    let task = tokio::spawn(async move { r.ai().ask_text("acme", a).await });
    h.ai_reply("acme", Ok("8"), 4).await;
    assert_eq!(task.await.unwrap().unwrap().text, "8");
    let latest = h
        .records
        .db
        .collection::<Document>(crate::events::OUTBOX)
        .find(doc! { "routingKey": "crm.ai-requests.created" })
        .sort(doc! { "createdAt": -1 })
        .limit(1)
        .await
        .unwrap();
    let latest: Vec<Document> = futures::TryStreamExt::try_collect(latest).await.unwrap();
    let ev: Value = serde_json::from_str(latest[0].get_str("body").unwrap()).unwrap();
    assert_eq!(ev["data"]["values"]["prompt"], "Rate Cafe Blue please.");
    let (s, reset) = h
        .call(
            Method::POST,
            &format!("{path}/reset"),
            None,
            Some(&cookie(BOSS)),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(reset["isDefault"], json!(true));
    assert_eq!(reset["content"], "Score {{lead}} in {{city}}.");
    let (s, _) = h
        .call(
            Method::PUT,
            "/api/o/acme/ai/prompts/score.system",
            Some(json!({ "content": "Rules.", "enabled": false, "version": 0 })),
            Some(&cookie(BOSS)),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let err = records.ai().ask_text("acme", ask(RAVI)).await.unwrap_err();
    assert_eq!(err.status, StatusCode::FORBIDDEN);
    assert!(err.message.contains("Scoring rules"), "{}", err.message);
    assert_eq!(
        h.call(
            Method::GET,
            "/api/o/acme/ai/prompts/nope",
            None,
            Some(&cookie(ASHA))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call(
            Method::GET,
            "/api/o/acme/ai/prompts",
            None,
            Some(&cookie(OUTSIDER))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    h.drop().await;
}

/// The staff directory: members who may open the portal, with the names they signed in with.
#[tokio::test]
async fn staff_directory_lists_colleagues_with_names() {
    let h = harness().await;
    h.send(member_event("acme", "new@acme.com", "member", &["crm"], 1))
        .await;
    for who in [ASHA, RAVI, BOSS, OUTSIDER] {
        let (s, _) = h
            .call(Method::GET, "/api/session", None, Some(&cookie(who)))
            .await;
        assert_eq!(s, StatusCode::OK);
    }
    let staff = |q: &str, who: &str| {
        let path = format!("/api/o/acme/staff{q}");
        let c = cookie(who);
        let h = &h;
        async move { h.call(Method::GET, &path, None, Some(&c)).await }
    };
    let (s, all) = staff("", RAVI).await;
    assert_eq!(s, StatusCode::OK, "{all}");
    let names: Vec<&str> = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["Asha", "Boss", "new@acme.com", "Ravi"]);
    assert_eq!(all["items"][1]["role"], "admin");
    assert_eq!(staff("?q=RAV", ASHA).await.1["items"][0]["email"], RAVI);
    assert_eq!(
        staff("?q=acme.com&limit=2", ASHA).await.1["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let (_, picked) = staff(&format!("?emails={RAVI},{OUTSIDER},x@y.com"), ASHA).await;
    assert_eq!(
        picked["items"],
        json!([{ "email": RAVI, "name": "Ravi", "role": "member" }])
    );
    assert_eq!(staff("", OUTSIDER).await.0, StatusCode::FORBIDDEN);

    // A new name is picked up at the next sign-in.
    h.call(
        Method::GET,
        "/api/session",
        None,
        Some(&sso_named(RAVI, "Ravi Kumar", false)),
    )
    .await;
    assert_eq!(staff("?q=kumar", ASHA).await.1["items"][0]["email"], RAVI);
    let dir = h.records.staff();
    assert!(dir.is_staff("acme", RAVI).await.unwrap());
    assert!(!dir.is_staff("acme", OUTSIDER).await.unwrap());
    assert_eq!(dir.name_of(RAVI).await.unwrap(), "Ravi Kumar");
    assert_eq!(dir.name_of("x@y.com").await.unwrap(), "x@y.com");
    h.drop().await;
}

/// @mentions email each newly mentioned colleague once, through the portal's outbox module.
#[tokio::test]
async fn mentions_email_colleagues_through_the_outbox() {
    let h = harness().await;
    let asha = User {
        email: ASHA.into(),
        name: "Asha".into(),
        admin: false,
    };
    let span = |email: &str| {
        format!(r#"<span class="mention" data-type="mention" data-id="{email}">@{email}</span>"#)
    };
    let first = format!(
        "<p>{} and {} and {} and {}: call <b>Cafe Blue</b> &amp; report.</p>",
        span(RAVI),
        span(OUTSIDER),
        span(ASHA),
        span("stranger@else.com")
    );
    let sent = h
        .records
        .mail()
        .notify_mentions(
            "acme",
            &Mention {
                by: &asha,
                before: None,
                after: &first,
                about: "Cafe Blue",
                link: "https://crm.example/leads/1",
            },
        )
        .await;
    assert_eq!(
        sent,
        vec![RAVI.to_owned()],
        "only colleagues, never the author"
    );
    let second = format!("{first}<p>{}</p>", span(BOSS));
    let sent = h
        .records
        .mail()
        .notify_mentions(
            "acme",
            &Mention {
                by: &asha,
                before: Some(&first),
                after: &second,
                about: "Cafe Blue",
                link: "https://crm.example/leads/1",
            },
        )
        .await;
    assert_eq!(sent, vec![BOSS.to_owned()], "Ravi was mentioned before");

    let (_, mails) = h
        .call(
            Method::GET,
            "/api/o/acme/m/mails?sort=createdAt&dir=asc",
            None,
            Some(&cookie(BOSS)),
        )
        .await;
    assert_eq!(mails["total"], 2, "{mails}");
    let m = &mails["items"][0]["values"];
    assert_eq!(m["recipient"], RAVI);
    assert_eq!(m["subject"], "Asha mentioned you on Cafe Blue");
    assert_eq!(
        (m["status"].as_str(), m["channel"].as_str()),
        (Some("queued"), Some("email"))
    );
    let body = m["body"].as_str().unwrap();
    assert!(body.contains("<blockquote>"), "{body}");
    assert!(body.contains("call Cafe Blue &amp; report."), "{body}");
    assert!(
        body.contains("href=\"https://crm.example/leads/1\""),
        "{body}"
    );
    assert_eq!(
        h.records
            .db
            .collection::<Document>(crate::events::OUTBOX)
            .count_documents(doc! { "routingKey": "crm.mails.created" })
            .await
            .unwrap(),
        2,
        "Communications hears of each"
    );

    // Any mail, with extra values; a bad address is refused.
    let view = h
        .records
        .mail()
        .send(
            "acme",
            Mail::new(" Ravi@Acme.com ", "Weekly report", "<p>Hi</p>").value("status", "sent"),
            &Actor::person(BOSS),
        )
        .await
        .unwrap();
    assert_eq!(view.values["recipient"], RAVI);
    assert_eq!(view.values["status"], "sent");
    let err = h
        .records
        .mail()
        .send("acme", Mail::new("nobody", "x", "y"), &Actor::person(BOSS))
        .await
        .unwrap_err();
    assert_eq!(err.status, StatusCode::BAD_REQUEST);
    h.drop().await;
}

/// Saved table views and dashboard layouts are per person.
#[tokio::test]
async fn views_and_layouts_are_per_person() {
    let h = harness().await;
    let (a, r) = (cookie(ASHA), cookie(RAVI));
    let views = "/api/o/acme/views/leads";
    let new = |name: &str, default: bool| json!({ "name": name, "state": { "filters": { "city": "lko" }, "columns": ["name"] }, "isDefault": default });
    let (s, hot) = h
        .call(Method::POST, views, Some(new("Hot leads", true)), Some(&a))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{hot}");
    assert_eq!(
        (hot["version"].as_i64(), hot["isDefault"].as_bool()),
        (Some(1), Some(true))
    );
    assert_eq!(hot["state"]["filters"]["city"], "lko");
    let (s, dup) = h
        .call(
            Method::POST,
            views,
            Some(new(" hot LEADS ", false)),
            Some(&a),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(dup["fields"]["name"].is_string());
    let (s, _) = h
        .call(Method::POST, views, Some(new("Cold", true)), Some(&a))
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, mine) = h.call(Method::GET, views, None, Some(&a)).await;
    let listed: Vec<(&str, bool)> = mine["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["name"].as_str().unwrap(),
                v["isDefault"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(listed, vec![("Cold", true), ("Hot leads", false)]);
    assert_eq!(
        h.call(Method::GET, views, None, Some(&r)).await.1["items"],
        json!([])
    );

    // Changes need the version read (the default moving bumped it).
    let one = format!("{views}/{}", hot["id"].as_str().unwrap());
    let (s, stale) = h
        .call(
            Method::PUT,
            &one,
            Some(json!({ "name": "Warm", "version": 1 })),
            Some(&a),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(stale["current"]["version"], 2);
    let (s, warm) = h
        .call(
            Method::PUT,
            &one,
            Some(json!({ "name": "Warm", "state": { "sort": "score" }, "version": 2 })),
            Some(&a),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{warm}");
    assert_eq!(
        (warm["name"].as_str(), warm["version"].as_i64()),
        (Some("Warm"), Some(3))
    );
    assert_eq!(warm["state"], json!({ "sort": "score" }));
    assert_eq!(
        h.call(
            Method::PUT,
            &one,
            Some(json!({ "name": "Mine", "version": 3 })),
            Some(&r)
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call(Method::DELETE, &one, None, Some(&r)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call(Method::DELETE, &one, None, Some(&a)).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        h.call(Method::DELETE, &one, None, Some(&a)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call(Method::GET, "/api/o/acme/views/Leads", None, Some(&a))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.call(Method::GET, views, None, Some(&cookie(OUTSIDER)))
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    // Layouts: any JSON, per person, reset to the default.
    let board = "/api/o/acme/layouts/crm.dashboard";
    let (_, empty) = h.call(Method::GET, board, None, Some(&a)).await;
    assert_eq!(
        empty,
        json!({ "board": "crm.dashboard", "layout": null, "updatedAt": null })
    );
    let layout = json!({ "widgets": [{ "id": "funnel", "x": 0, "y": 0, "w": 6, "h": 4 }] });
    let (s, saved) = h
        .call(
            Method::PUT,
            board,
            Some(json!({ "layout": layout })),
            Some(&a),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["layout"], layout);
    assert!(saved["updatedAt"].is_string());
    assert_eq!(
        h.call(Method::GET, board, None, Some(&a)).await.1["layout"],
        layout
    );
    assert_eq!(
        h.call(Method::GET, board, None, Some(&r)).await.1["layout"],
        Value::Null
    );
    assert_eq!(
        h.call(Method::DELETE, board, None, Some(&a)).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        h.call(Method::GET, board, None, Some(&a)).await.1["layout"],
        Value::Null
    );
    h.drop().await;
}

/// Map points of records, and the records near a point with their distance.
#[tokio::test]
async fn records_near_a_point() {
    let h = harness().await;
    let a = cookie(ASHA);
    let mut ids = Vec::new();
    for name in [
        "Hazratganj Cafe",
        "Airport Cafe",
        "Somewhere Cafe",
        "Delhi Cafe",
    ] {
        let (s, lead) = h
            .call(
                Method::POST,
                "/api/o/acme/m/leads",
                Some(json!({ "values": { "name": name, "city": "lko" } })),
                Some(&a),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{lead}");
        ids.push(lead["id"].as_str().unwrap().to_owned());
    }
    let geo = |i: usize| format!("/api/o/acme/m/leads/{}/geo", ids[i]);
    let (s, put) = h
        .call(
            Method::PUT,
            &geo(0),
            Some(json!({ "lat": 26.85, "lng": 80.9462 })),
            Some(&a),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{put}");
    assert_eq!(
        put["geo"],
        json!({ "lat": 26.85, "lng": 80.9462, "precision": "pin" })
    );
    h.call(
        Method::PUT,
        &geo(1),
        Some(json!({ "lat": 26.7606, "lng": 80.8893, "precision": "area" })),
        Some(&a),
    )
    .await;
    h.call(
        Method::PUT,
        &geo(3),
        Some(json!({ "lat": 28.6139, "lng": 77.209 })),
        Some(&a),
    )
    .await;
    assert_eq!(
        h.call(
            Method::PUT,
            &geo(2),
            Some(json!({ "lat": 0.0, "lng": 0.0 })),
            Some(&a)
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.call(
            Method::PUT,
            &geo(2),
            Some(json!({ "lat": 91.0, "lng": 1.0 })),
            Some(&a)
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.call(Method::GET, &geo(2), None, Some(&a)).await.1,
        json!({ "geo": null })
    );
    assert_eq!(
        h.call(Method::GET, &geo(1), None, Some(&a)).await.1["geo"]["precision"],
        "area"
    );

    let near = |q: &str| {
        let path = format!("/api/o/acme/m/leads/near?lat=26.8467&lng=80.9462{q}");
        let h = &h;
        let a = a.clone();
        async move { h.call(Method::GET, &path, None, Some(&a)).await }
    };
    let (s, close) = near("&radiusKm=5").await;
    assert_eq!(s, StatusCode::OK, "{close}");
    assert_eq!(
        (close["total"].as_u64(), close["unlocated"].as_u64()),
        (Some(1), Some(1))
    );
    assert_eq!(close["items"][0]["id"], json!(ids[0]));
    assert_eq!(close["items"][0]["values"]["name"], "Hazratganj Cafe");
    assert!(close["items"][0]["distanceKm"].as_f64().unwrap() < 0.5);
    let (_, city) = near("&radiusKm=20").await;
    let found: Vec<&str> = city["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["values"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        found,
        vec!["Hazratganj Cafe", "Airport Cafe"],
        "nearest first"
    );
    let far = city["items"][1]["distanceKm"].as_f64().unwrap();
    assert!((10.0..13.0).contains(&far), "{far}");
    assert_eq!(city["items"][1]["geo"]["precision"], "area");
    assert_eq!(near("&radiusKm=20&q=airport").await.1["total"], 1);
    let (_, second) = near("&radiusKm=20&pageSize=10&page=2").await;
    assert_eq!(
        (second["items"].clone(), second["total"].as_u64()),
        (json!([]), Some(2))
    );
    assert_eq!(
        near("&radiusKm=20&pageSize=7").await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(near("&radiusKm=100").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(
        h.call(
            Method::GET,
            "/api/o/acme/m/leads/near?lat=x&lng=80",
            None,
            Some(&a)
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.call(
            Method::GET,
            "/api/o/acme/m/notes/near?lat=26.8&lng=80.9",
            None,
            Some(&a)
        )
        .await
        .0,
        StatusCode::NOT_FOUND,
        "notes have no map points"
    );
    assert_eq!(
        h.call(Method::GET, "/api/o/acme/m/leads/nope/geo", None, Some(&a))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call(Method::DELETE, &geo(0), None, Some(&a)).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(near("&radiusKm=5").await.1["unlocated"], 2);
    h.drop().await;
}

/// Spreadsheets: CSV and xlsx files read for an import preview; a module's list exported as xlsx or CSV.
#[tokio::test]
async fn spreadsheets_are_read_and_written() {
    let h = harness().await;
    let a = cookie(ASHA);
    let inspect = "/api/o/acme/sheets/inspect";
    let (s, csv) = h
        .upload(
            &format!("{inspect}?rows=1"),
            "leads.csv",
            "Name;Contact\nCafe Blue;a@x.io\nTea House;b@x.io\n".as_bytes(),
            Some(&a),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{csv}");
    assert_eq!(
        csv,
        json!({ "sheet": "CSV", "headers": ["Name", "Contact"], "rows": [["Cafe Blue", "a@x.io"]], "total": 2,
            "truncated": false, "emailColumn": 1 })
    );
    let book = crate::sheets::write_xlsx(
        "Leads",
        &["Name", "Email", "Score"],
        &[
            vec![json!("Cafe Blue"), json!("a@x.io"), json!(7)],
            vec![json!("Tea House"), Value::Null, json!(4.5)],
        ],
    )
    .unwrap();
    let (s, xlsx) = h.upload(inspect, "leads.xlsx", &book, Some(&a)).await;
    assert_eq!(s, StatusCode::OK, "{xlsx}");
    assert_eq!(xlsx["sheet"], "Leads");
    assert_eq!(xlsx["headers"], json!(["Name", "Email", "Score"]));
    assert_eq!(
        xlsx["rows"],
        json!([["Cafe Blue", "a@x.io", "7"], ["Tea House", "", "4.5"]])
    );
    assert_eq!(xlsx["emailColumn"], 1);
    let (s, bad) = h
        .upload(inspect, "fake.xlsx", b"Name\nCafe", Some(&a))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(bad["fields"]["file"].is_string());
    assert_eq!(
        h.upload(inspect, "empty.csv", b"", Some(&a)).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        h.upload(inspect, "x.csv", b"a,b\n1,2", Some(&cookie(OUTSIDER)))
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    // Export: labels for options, lists joined, the list's filters applied.
    for (name, city, tags) in [
        ("=Cafe Blue", "lko", json!(["vip", "new"])),
        ("Tea House", "del", json!([])),
    ] {
        h.call(
            Method::POST,
            "/api/o/acme/m/leads",
            Some(json!({ "values": { "name": name, "city": city, "score": 7, "tags": tags } })),
            Some(&a),
        )
        .await;
    }
    let download = |q: &str| {
        let path = format!("/api/o/acme/m/leads/export{q}");
        let h = &h;
        let a = a.clone();
        async move {
            let res = h
                .raw(Method::GET, &path, Body::empty(), None, Some(&a))
                .await;
            let status = res.status();
            let head = res.headers().clone();
            let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
            (status, head, bytes)
        }
    };
    let (s, head, bytes) = download("?format=csv&sort=name&dir=asc").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(head["content-type"], "text/csv; charset=utf-8");
    let disposition = head["content-disposition"].to_str().unwrap();
    assert!(
        disposition.starts_with("attachment; filename=\"leads-") && disposition.ends_with(".csv\""),
        "{disposition}"
    );
    let text = String::from_utf8(bytes).unwrap();
    let mut lines = text.lines();
    assert_eq!(
        lines.next().unwrap(),
        "\u{feff}Name,City,Score,Tags,Created,Updated"
    );
    assert!(
        lines
            .next()
            .unwrap()
            .starts_with("'=Cafe Blue,Lucknow,7,vip; new,"),
        "{text}"
    );
    assert!(
        lines.next().unwrap().starts_with("Tea House,Delhi,7,,"),
        "{text}"
    );
    let (s, head, bytes) = download("?f.city=lko").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(head["content-type"], crate::sheets::XLSX_MIME);
    let sheet = crate::sheets::read(&bytes, "export.xlsx").unwrap();
    assert_eq!(sheet.sheet, "Leads");
    assert_eq!(
        sheet.headers,
        vec!["Name", "City", "Score", "Tags", "Created", "Updated"]
    );
    assert_eq!(sheet.rows.len(), 1);
    assert_eq!(
        sheet.rows[0][..4],
        ["=Cafe Blue", "Lucknow", "7", "vip; new"]
    );
    assert_eq!(download("?format=pdf").await.0, StatusCode::BAD_REQUEST);
    h.drop().await;
}

/// Lookups go out as `<portal>.lookup-requests.created` and come back as `integrations.lookup-answers.created`; what
/// is connected is remembered for a minute.
#[tokio::test]
async fn lookups_go_through_integrations() {
    let h = harness().await;
    let records = h.records.clone();
    assert!(
        records.lookups().available("acme").await.is_empty(),
        "Integrations did not answer"
    );
    h.connect_lookups("acme", &["places"]);
    assert!(records.lookups().available("acme").await.contains("places"));
    assert!(records.lookups().available("other").await.is_empty());

    let ask = |query: &'static str| {
        let r = records.clone();
        tokio::spawn(async move {
            r.lookups()
                .ask("acme", Lookup::new("places", query).limit(99).by(ASHA))
                .await
        })
    };
    let task = ask("Blue Cafe Pune");
    let sent = h
        .lookup_reply("acme", Ok(json!({ "items": [{ "title": "Blue Cafe" }] })))
        .await;
    assert_eq!(
        sent,
        json!({ "status": "queued", "channel": "lookup", "kind": "places", "query": "Blue Cafe Pune", "limit": 20, "person": ASHA })
    );
    assert_eq!(
        task.await.unwrap().unwrap()["items"][0]["title"],
        "Blue Cafe"
    );

    let task = ask("Blue Cafe");
    h.lookup_reply("acme", Err((401, "Wrong key"))).await;
    let e = task.await.unwrap().unwrap_err();
    assert_eq!(
        e,
        LookupError {
            http: Some(401),
            message: "Wrong key".into()
        }
    );
    assert_eq!(e.to_string(), "Wrong key");
    h.drop().await;
}

/// The whole way for "what is connected": the question is in the outbox and the answer event is believed.
#[tokio::test]
async fn what_is_connected_is_asked_once_a_minute() {
    let h = harness().await;
    h.records
        .lookup_state
        .status_wait_ms
        .store(5_000, std::sync::atomic::Ordering::Relaxed);
    let r = h.records.clone();
    let task = tokio::spawn(async move { r.lookups().available("acme").await });
    let coll = h
        .records
        .db
        .collection::<Document>(crate::lookups::REQUESTS);
    let mut id = None;
    for _ in 0..250 {
        if let Some(row) = coll.find_one(doc! { "kind": "status" }).await.unwrap() {
            id = Some(row.get_str("_id").unwrap().to_owned());
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let answer = |org: &str, from: &str| {
        crate::events::Envelope::new(
            "integrations.lookup-answers.created",
            from,
            org,
            "integrations@events",
            1,
            json!({ "id": "a1", "values": { "status": "completed", "data": { "kinds": ["web", "email"] } },
                "source": format!("crm.lookup-requests:{}", id.clone().unwrap()) }),
        )
    };
    // Neither another organization's answer nor another portal's is believed.
    h.send(answer("other", "integrations")).await;
    h.send(answer("acme", "marketing")).await;
    let row = coll.find_one(doc! {}).await.unwrap().unwrap();
    assert_eq!(row.get_str("status").unwrap(), "queued");
    h.send(answer("acme", "integrations")).await;
    let kinds: Vec<String> = task.await.unwrap().into_iter().collect();
    assert_eq!(kinds, ["email", "web"]);
    h.records.lookups().available("acme").await;
    assert_eq!(coll.count_documents(doc! {}).await.unwrap(), 1);
    h.drop().await;
}
