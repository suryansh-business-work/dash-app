//! The person behind a chat, tracked links, reviews, and what is sent by itself, against MongoDB.

use super::super::{DAY, HOUR, people, queue, review};
use crate::click_news;
use crate::common::SETTINGS;
use crate::tests::{BROWSER, ORG, World, world_of};
use crate::util::now_ms;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const BUSY: StatusCode = StatusCode::CONFLICT;
const GONE: StatusCode = StatusCode::NOT_FOUND;

/// One chat of Asha with an account that may answer her; gives its id.
async fn asha(w: &World, says: &str, at: i64) -> String {
    w.account("c1", "instagram", json!({})).await;
    w.message("m1", "u1", says, false, at).await;
    let id = w.see("/chats").await["chats"][0]["id"].clone();
    id.as_str().unwrap().to_owned()
}

#[tokio::test]
async fn the_person_of_a_chat_is_judged_kept_and_passed_on() {
    let w = world_of(true).await;
    let says = "I need a table for 20. Menu: https://food.test/menu?x=1, call +91 90000 00000";
    let id = asha(&w, says, now_ms() - HOUR).await;
    let path = format!("/chats/{id}/details");
    let d = w.see(&path).await;
    assert_eq!(d["links"][0]["url"], "https://food.test/menu?x=1");
    assert_eq!((&d["contact"], &d["linked"]), (&Value::Null, &json!(false)));
    assert_eq!(
        (&d["messages"], &d["chat"]["judged"]),
        (&json!(1), &Value::Null)
    );

    let verdict = json!({ "score": 91, "lead": "hot", "mood": "positive", "reason": "Wants a table", "need": "A table for 20",
        "name": "Asha Rao", "email": "Asha@Home.test", "phone": "+919000000000" })
    .to_string();
    let judge = format!("/chats/{id}/judge");
    let (d, _) = tokio::join!(w.act(&judge, json!({})), w.h.ai_reply(ORG, Ok(&verdict), 9));
    let j = &d["chat"]["judged"];
    assert_eq!(d["chat"]["moods"][0]["mood"], j["mood"]);
    assert_eq!(
        (&j["score"], &j["mood"], &j["email"]),
        (&json!(91), &json!("positive"), &json!("asha@home.test"))
    );
    assert_eq!(
        (&d["chat"]["lead"], &d["chat"]["leadReason"]),
        (&json!("hot"), &json!("Wants a table"))
    );

    let keep = format!("/chats/{id}/contact");
    for (body, field) in [
        (json!({ "name": " " }), "name"),
        (json!({ "name": "A", "email": "x" }), "email"),
        (json!({ "name": "A", "need": "x".repeat(2001) }), "need"),
        (json!({ "contact": "nobody" }), "contact"),
    ] {
        let v = w.bar(&keep, body, BAD).await;
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let person = json!({ "name": "Asha Rao", "email": "asha@home.test", "phone": "+919000000000", "city": "Pune", "need": "20 seats", "pass_on": true });
    let d = w.act(&keep, person.clone()).await;
    assert_eq!(
        (&d["contact"]["name"], &d["linked"]),
        (&json!("Asha Rao"), &json!(true))
    );
    let contact = d["contact"]["id"].as_str().unwrap().to_owned();
    let v = w.values("contacts", &contact).await;
    assert_eq!(
        (&v["origin"], &v["handle"], &v["score"], &v["city"]),
        (&json!("social"), &json!("asha"), &json!(91), &json!("Pune"))
    );
    let told = w.h.told(people::LEAD).await;
    assert_eq!(told.len(), 1);
    assert_eq!(
        (&told[0]["contact"], &told[0]["need"], &told[0]["score"]),
        (&json!(contact), &json!("20 seats"), &json!(91))
    );
    // The same person again is tied, not made twice, and passed on once.
    w.bar(&keep, person, BUSY).await;
    let again = json!({ "contact": contact, "pass_on": true });
    w.bar(&keep, again, BUSY).await;

    // Somebody without an address or number stays here.
    w.message("m2", "u2", "Hello", false, now_ms()).await;
    let list = w.see("/chats").await;
    let ben = list["chats"][0]["id"].as_str().unwrap().to_owned();
    let keep = format!("/chats/{ben}/contact");
    let nameless = w
        .seed("contacts", json!({ "name": "Ben", "stage": "new" }))
        .await;
    let body = json!({ "contact": nameless, "pass_on": true });
    w.bar(&keep, body, BAD).await;
    let d = w.act(&keep, json!({ "contact": nameless })).await;
    assert_eq!(d["contact"]["name"], "Ben");
    assert_eq!(w.h.told(people::LEAD).await.len(), 1);
    w.strangers(&[&path, "/chats/reviews"]).await;
    w.h.drop().await;
}

#[tokio::test]
async fn links_in_messages_say_when_they_were_opened() {
    let w = world_of(true).await;
    let id = asha(&w, "Hi", now_ms() - HOUR).await;
    let path = format!("/chats/{id}/send");
    let many: Vec<String> = (0..6)
        .map(|n| format!("https://shop.example.com/{n}"))
        .collect();
    let body = json!({ "text": many.join(" "), "track": true });
    assert!(w.bar(&path, body, BAD).await["fields"]["text"].is_string());
    let text = "Look: https://shop.example.com/a and https://shop.example.com/a/b.";
    w.act(&path, json!({ "text": text, "track": true })).await;
    let told = w.h.told(queue::REQUEST).await;
    let sent = told[0]["text"].as_str().unwrap().to_owned();
    assert!(!sent.contains("shop.example.com"), "{sent}");
    let ours: Vec<&str> = people::addresses(&sent).collect();
    assert_eq!(ours.len(), 2);

    let d = w.see(&format!("/chats/{id}/details")).await;
    let tracked = d["tracked"].as_array().unwrap();
    assert_eq!(tracked.len(), 2);
    assert!(tracked.iter().all(|t| t["clicks"] == 0));
    let open = &ours[1][ours[1].find("/api/r/").unwrap()..];
    let (status, ..) = w.public(open, &[("user-agent", BROWSER)]).await;
    assert!(status.is_redirection(), "{status}");
    let d = w.see(&format!("/chats/{id}/details")).await;
    let hit = d["tracked"].as_array().unwrap();
    let hit = hit.iter().find(|t| t["clicks"] == 1).unwrap();
    assert_eq!(hit["url"], "https://shop.example.com/a/b");
    assert!(hit["opened"][0]["at"].as_i64().unwrap() > 0);
    assert_eq!(click_news::tick(&w.h.records, now_ms()).await.unwrap(), 1);

    // Our own short link stays as it is, and an address a link cannot have is refused.
    w.answer(true, json!({ "ids": ["s1"] })).await;
    w.act(&path, json!({ "text": ours[0], "track": true }))
        .await;
    assert_eq!(w.h.told(queue::REQUEST).await[1]["text"], ours[0]);
    w.h.drop().await;
}

#[tokio::test]
async fn ai_looks_back_on_the_messages_of_some_days() {
    let w = world_of(true).await;
    let now = now_ms();
    let id = asha(&w, "Is there a table?", now - 2 * HOUR).await;
    w.message("m2", "u2", "Still waiting", false, now - HOUR)
        .await;
    let time = json!({ "from": now - DAY, "to": now });
    let path = "/chats/reviews";
    for (body, field) in [
        (json!({ "from": now, "to": now - DAY }), "to"),
        (json!({ "from": now - 100 * DAY, "to": now }), "from"),
    ] {
        assert!(w.bar(path, body, BAD).await["fields"][field].is_string());
    }
    w.bar(
        path,
        json!({ "from": now - 3 * DAY, "to": now - 2 * DAY }),
        BAD,
    )
    .await;
    let said = json!({ "overview": "Two people wrote.", "hot": [{ "number": 2, "text": "Wants a table" }, { "number": 0, "text": "?" }],
        "missed": [{ "number": 1, "text": "No answer yet" }, { "number": 9, "text": "?" }], "complaints": [],
        "questions": ["Is there a table?", ""], "next": ["Answer both"] })
    .to_string();
    let (r, _) = tokio::join!(w.act(path, time.clone()), w.h.ai_reply(ORG, Ok(&said), 12));
    assert_eq!(
        (&r["chats"], &r["read"], &r["messages"]),
        (&json!(2), &json!(2), &json!(2))
    );
    assert_eq!(
        r["hot"],
        json!([{ "chat": id, "person": "Asha Rao", "text": "Wants a table" }])
    );
    assert_eq!(
        (r["missed"].as_array().unwrap().len(), &r["questions"]),
        (1, &json!(["Is there a table?"]))
    );
    assert_eq!(w.see(path).await["reviews"][0]["id"], r["id"]);

    let file = format!("/chats/messages.csv?from={}&to={now}&account=c1", now - DAY);
    let call = w.call(&w.member, Method::GET, &file, None).await;
    assert_eq!(call.0, StatusCode::OK);
    let time: review::Period = serde_json::from_value(time).unwrap();
    let mut texts = Vec::new();
    for kind in ["csv", "txt", "json"] {
        let path = file.replace(".csv", &format!(".{kind}"));
        let call = w.call(&w.member, Method::GET, &path, None).await;
        assert_eq!(call.0, StatusCode::OK, "{kind}");
        let bytes = review::file(&w.h.records, ORG, &time, kind).await.unwrap();
        texts.push(String::from_utf8(bytes).unwrap());
    }
    assert!(
        texts[1].contains("Asha Rao (instagram) They: Is there a table?"),
        "{}",
        texts[1]
    );
    let whole: Value = serde_json::from_str(&texts[2]).unwrap();
    assert_eq!(whole["messages"].as_array().unwrap().len(), 2);
    let text = &texts[0];
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[1].contains("Is there a table?") && lines[1].contains("They"));

    let one = format!("{path}/{}", r["id"].as_str().unwrap());
    w.ok(&w.member, Method::DELETE, &one, None).await;
    w.refused(&w.member, Method::DELETE, &one, None, GONE).await;
    w.h.drop().await;
}

#[tokio::test]
async fn ai_answers_chats_and_follows_up_when_it_may() {
    let w = world_of(true).await;
    let now = now_ms();
    w.account("c1", "instagram", json!({})).await;
    let s = w.see("/social/automation").await["settings"].clone();
    assert_eq!(
        (&s["answerChats"], &s["followUp"]),
        (&json!(false), &json!(false))
    );
    let all_day = json!({ "answerChats": true, "approve": false, "accounts": ["c1"], "delay": 0, "quietOn": false });
    w.set(all_day).await;
    on_since(&w, now - DAY).await;

    // One answer by itself, one left to people.
    w.message("m1", "u1", "When do you open?", false, now_ms())
        .await;
    let good = json!({ "answer": "Every day at nine.", "person": false, "reason": "" }).to_string();
    tokio::join!(w.minute(), w.h.ai_reply(ORG, Ok(&good), 7));
    w.minute().await;
    let a = &w.actions().await[0].data;
    assert_eq!(
        (a.source.as_str(), a.text.as_str(), a.state.as_str()),
        ("ai", "Every day at nine.", "sending")
    );
    w.answer(true, json!({ "ids": ["s1"] })).await;
    w.message("m2", "u2", "You broke my cup", false, now_ms())
        .await;
    let left = json!({ "answer": "", "person": true, "reason": "A complaint" }).to_string();
    tokio::join!(w.minute(), w.h.ai_reply(ORG, Ok(&left), 7));
    w.minute().await;
    assert_eq!(w.actions().await.len(), 1);
    // It stays out of that chat until somebody lets it go on.
    w.message("m2b", "u2", "Hello?", false, now_ms()).await;
    w.minute().await;
    assert_eq!(w.actions().await.len(), 1);
    let chats = w.see("/chats").await;
    let of = |p: &str| {
        let all = chats["chats"].as_array().unwrap();
        all.iter().find(|c| c["person"] == p).unwrap().clone()
    };
    assert_eq!(of("u2")["paused"], "Left to people: A complaint");
    assert_eq!(of("u1")["paused"], "");
    let path = format!("/chats/{}", of("u2")["id"].as_str().unwrap());
    assert_eq!(w.act(&path, json!({ "ai": true })).await["paused"], "");
    let by_hand = w.act(&path, json!({ "ai": false })).await;
    assert_eq!(by_hand["paused"], "Switched off for this chat.");
    // It says what it is in its first message, and only then.
    let line =
        json!({ "assistantLine": "I am the assistant.", "tone": "Warm", "language": "Hindi" });
    w.set(line).await;
    w.act(&path, json!({ "ai": true })).await;
    w.message("m2c", "u2", "Are you there?", false, now_ms())
        .await;
    tokio::join!(w.minute(), w.h.ai_reply(ORG, Ok(&good), 7));
    let all = w.actions().await;
    assert!(
        all.iter()
            .any(|a| a.data.text == "I am the assistant.\n\nEvery day at nine."),
        "{all:?}"
    );
    let n = all.len();
    // An error rests AI for a while instead of asking every minute.
    w.message("m3", "u3", "Hi", false, now_ms()).await;
    tokio::join!(w.minute(), w.h.ai_reply(ORG, Err("No credit left"), 0));
    w.minute().await;
    assert_eq!(w.actions().await.len(), n);
    w.h.drop().await;

    // One message after hours of silence, once; nothing to somebody who answered or asked for quiet.
    let w = world_of(true).await;
    w.account("c1", "instagram", json!({})).await;
    let on = json!({ "followUp": true, "followAfter": 3, "followText": "Still there, {first_name}?", "accounts": ["c1"],
        "delay": 0, "quietOn": false });
    w.set(on).await;
    on_since(&w, now - DAY).await;
    for (id, person, out, ago) in [
        ("a1", "u1", false, 6),
        ("a2", "u1", true, 5),
        ("b1", "u2", true, 6),
        ("b2", "u2", false, 5),
        ("c1", "u3", false, 6),
        ("c2", "u3", true, 1),
    ] {
        w.message(id, person, "Hello", out, now - ago * HOUR).await;
    }
    w.minute().await;
    w.minute().await;
    let done = w.actions().await;
    assert_eq!(done.len(), 1, "{done:?}");
    let a = &done[0].data;
    assert_eq!(
        (a.source.as_str(), a.text.as_str(), a.person.as_str()),
        ("follow-up", "Still there, Asha?", "u1")
    );
    w.answer(true, json!({ "ids": ["f1"] })).await;
    w.minute().await;
    assert_eq!(w.actions().await.len(), 1, "one follow-up is enough");

    // Quiet chats close by themselves; who waits for an answer stays.
    let mut s = w.see("/social/automation").await["settings"].clone();
    s["closeAfter"] = json!(91);
    w.refused(
        &w.owner,
        Method::PUT,
        "/social/automation",
        Some(s),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    w.message("d1", "u4", "Hi", false, now - 9 * DAY).await;
    w.message("d2", "u4", "Hello", true, now - 8 * DAY).await;
    w.message("e1", "u5", "Hi?", false, now - 8 * DAY).await;
    let on = json!({ "followUp": false, "closeAfter": 7, "accounts": ["c1"] });
    w.set(on).await;
    w.minute().await;
    let done = mongodb::bson::doc! { "data.status": "done" };
    let all = crate::store::find::<crate::social::chats::Chat>(&w.h.records, ORG, done)
        .await
        .unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].data.person, "u4");
    w.h.drop().await;
}

/// Automation looks only at what came after it was switched on: it was switched on yesterday.
async fn on_since(w: &World, at: i64) {
    let coll =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(SETTINGS);
    let set = mongodb::bson::doc! { "$set": { "settings.since": at } };
    let done = coll.update_many(mongodb::bson::doc! {}, set).await.unwrap();
    assert!(done.matched_count > 0);
}

#[tokio::test]
async fn several_comments_change_at_once() {
    let w = world_of(true).await;
    w.account("c1", "instagram", json!({})).await;
    w.comment("k1", "asha", "Hi", now_ms()).await;
    w.comment("k2", "ben", "Buy now", now_ms()).await;
    let ids = json!([w.item("k1").await["id"], w.item("k2").await["id"]]);
    let path = "/inbox/bulk";
    for body in [
        json!({ "ids": ids }),
        json!({ "ids": [], "status": "done" }),
        json!({ "ids": ids, "status": "replied" }),
        json!({ "ids": ids, "assignee": "sam" }),
    ] {
        w.bar(path, body, BAD).await;
    }
    w.bar(path, json!({ "ids": ["gone"], "status": "done" }), GONE)
        .await;
    let set = json!({ "ids": ids, "status": "spam", "assignee": "Sam@acme.com", "flagged": false });
    assert_eq!(w.act(path, set).await["changed"], 2);
    let v = w.item("k2").await["values"].clone();
    assert_eq!(
        (&v["status"], &v["assignee"]),
        (&json!("spam"), &json!("sam@acme.com"))
    );
    w.act(path, json!({ "ids": ids, "assignee": "" })).await;
    assert!(w.item("k1").await["values"]["assignee"].is_null());
    w.h.drop().await;
}

#[tokio::test]
async fn ai_clients_work_with_the_people_of_chats() {
    let w = world_of(true).await;
    let now = now_ms();
    let id = asha(&w, "Hi", now).await;
    w.comment("k1", "asha", "Hi", now).await;
    let item = w.item("k1").await["id"].clone();
    let mut mcp = w.h.mcp().await;
    let verdict = json!({ "score": 10 }).to_string();
    let review = json!({ "overview": "Quiet." }).to_string();
    let person = json!({ "name": "Asha" });
    for (tool, args, answer, asks) in [
        ("get_chat_person", json!({ "chat_id": id }), None, false),
        (
            "judge_chat",
            json!({ "chat_id": id }),
            Some(&verdict),
            false,
        ),
        (
            "keep_chat_person",
            json!({ "chat_id": id, "person": person }),
            None,
            true,
        ),
        (
            "review_chats",
            json!({ "from": now - DAY, "to": now + DAY }),
            Some(&review),
            false,
        ),
        (
            "update_comments",
            json!({ "ids": [item], "status": "done" }),
            None,
            false,
        ),
    ] {
        let mut args = args;
        args["org"] = json!(ORG);
        if tool != "get_chat_person" {
            args["reason"] = json!("The user asked for it");
        }
        if asks {
            assert!(mcp.call(tool, args.clone()).await.is_err(), "{tool}");
            args["confirm"] = json!(true);
        }
        let done = match answer {
            Some(a) => tokio::join!(mcp.call(tool, args), w.h.ai_reply(ORG, Ok(a), 5)).0,
            None => mcp.call(tool, args).await,
        };
        done.unwrap_or_else(|e| panic!("{tool}: {e}"));
    }
    let all = mcp.call("list_chat_reviews", json!({ "org": ORG })).await;
    let review = all.unwrap()["reviews"][0]["id"].clone();
    let gone = json!({ "org": ORG, "id": review, "reason": "Old", "confirm": true });
    mcp.call("remove_chat_review", gone).await.unwrap();
    w.h.drop().await;
}
