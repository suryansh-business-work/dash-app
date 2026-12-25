//! Team chat and calls: channels and direct conversations between the people of the organization, what each may read
//! and change, unread counts, and calls rung and signalled through the server.

use super::*;
use crate::chat_links;
use mongodb::bson::DateTime;

impl World {
    async fn chat(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.call(who, method, &format!("/chat{path}"), body).await
    }

    async fn chat_ok(&self, who: &str, method: Method, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.chat(who, method, path, body).await;
        assert_eq!(s, StatusCode::OK, "{path}: {v}");
        v
    }

    async fn thread_of(&self, who: &str, id: &str) -> Value {
        let all = self.chat_ok(who, Method::GET, "", None).await;
        all["threads"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .cloned()
            .unwrap_or(Value::Null)
    }
}

#[tokio::test]
async fn people_talk_in_channels_and_direct_conversations() {
    let w = world().await;
    let ch = w
        .chat_ok(
            &w.owner,
            Method::POST,
            "/channels",
            Some(json!({ "name": "Sales", "topic": "Deals", "members": ["admin@acme.com"] })),
        )
        .await;
    let id = ch["id"].as_str().unwrap().to_owned();
    let (s, v) = w
        .chat(
            &w.member,
            Method::POST,
            "/channels",
            Some(json!({ "name": "sales" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "one name once: {v}");
    let (s, _) = w
        .chat(
            &w.owner,
            Method::POST,
            "/channels",
            Some(json!({ "name": "Ops", "members": ["x@else.com"] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // A public channel is seen by everyone; writing in it joins.
    let seen = w.thread_of(&w.member, &id).await;
    assert_eq!(
        (seen["joined"].as_bool(), seen["unread"].as_i64()),
        (Some(false), Some(0))
    );
    let first = w
        .chat_ok(
            &w.owner,
            Method::POST,
            &format!("/threads/{id}/messages"),
            Some(json!({ "text": "Hello @admin and @member@acme.com" })),
        )
        .await;
    assert_eq!(
        first["mentions"],
        json!(["admin@acme.com", "member@acme.com"])
    );
    assert_eq!(w.thread_of(&w.admin, &id).await["unread"], 1);
    let reply = json!({ "text": "Hi!", "replyTo": first["id"] });
    let mine = w
        .chat_ok(
            &w.member,
            Method::POST,
            &format!("/threads/{id}/messages"),
            Some(reply),
        )
        .await;
    assert_eq!(w.thread_of(&w.member, &id).await["joined"], true);
    let (s, _) = w
        .chat(
            &w.member,
            Method::POST,
            &format!("/threads/{id}/messages"),
            Some(json!({ "text": " " })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = w
        .chat(
            &w.member,
            Method::POST,
            &format!("/threads/{id}/messages"),
            Some(json!({ "text": "x", "replyTo": "nope" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.chat_ok(&w.admin, Method::POST, &format!("/threads/{id}/read"), None)
        .await;
    assert_eq!(w.thread_of(&w.admin, &id).await["unread"], 0);

    // Only the writer edits, and the earlier wording is kept; reactions and pins toggle.
    let mid = mine["id"].as_str().unwrap();
    let (s, _) = w
        .chat(
            &w.owner,
            Method::PUT,
            &format!("/messages/{mid}"),
            Some(json!({ "text": "Changed" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let edited = w
        .chat_ok(
            &w.member,
            Method::PUT,
            &format!("/messages/{mid}"),
            Some(json!({ "text": "Hi all!" })),
        )
        .await;
    assert_eq!(
        (edited["text"].as_str(), edited["edits"].as_i64()),
        (Some("Hi all!"), Some(1))
    );
    let edits = w
        .chat_ok(
            &w.owner,
            Method::GET,
            &format!("/messages/{mid}/edits"),
            None,
        )
        .await;
    assert_eq!(edits["edits"][0]["text"], "Hi!");
    let r = w
        .chat_ok(
            &w.owner,
            Method::POST,
            &format!("/messages/{mid}/reactions"),
            Some(json!({ "emoji": "👍" })),
        )
        .await;
    assert_eq!(
        r["reactions"],
        json!([{ "by": "owner@acme.com", "emoji": "👍" }])
    );
    let r = w
        .chat_ok(
            &w.owner,
            Method::POST,
            &format!("/messages/{mid}/reactions"),
            Some(json!({ "emoji": "👍" })),
        )
        .await;
    assert_eq!(r["reactions"], json!([]));
    let (s, _) = w
        .chat(
            &w.owner,
            Method::POST,
            &format!("/messages/{mid}/reactions"),
            Some(json!({ "emoji": "no emoji" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.chat_ok(
        &w.admin,
        Method::POST,
        &format!("/messages/{mid}/pin"),
        None,
    )
    .await;
    let page = w
        .chat_ok(
            &w.owner,
            Method::GET,
            &format!("/threads/{id}/messages"),
            None,
        )
        .await;
    assert_eq!(
        (
            page["messages"].as_array().unwrap().len(),
            page["pinned"].as_array().unwrap().len()
        ),
        (2, 1)
    );

    // Search finds words in what one reads; export writes the thread out.
    let found = w
        .chat_ok(&w.admin, Method::GET, "/search?q=hi%20all", None)
        .await;
    assert_eq!(found["items"].as_array().unwrap().len(), 1);
    let (s, _) = w.chat(&w.admin, Method::GET, "/search?q=h", None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let out = w
        .chat_ok(
            &w.admin,
            Method::GET,
            &format!("/threads/{id}/export"),
            None,
        )
        .await;
    assert!(
        out["text"]
            .as_str()
            .unwrap()
            .contains("member@acme.com: Hi all! (edited)"),
        "{out}"
    );

    // The writer or a manager takes a message back.
    let fid = first["id"].as_str().unwrap();
    let (s, _) = w
        .chat(&w.member, Method::DELETE, &format!("/messages/{fid}"), None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let gone = w
        .chat_ok(&w.admin, Method::DELETE, &format!("/messages/{mid}"), None)
        .await;
    assert_eq!(
        (gone["text"].as_str(), gone["deletedAt"].is_null()),
        (Some(""), false)
    );
    let page = w
        .chat_ok(
            &w.owner,
            Method::GET,
            &format!("/threads/{id}/messages"),
            None,
        )
        .await;
    assert_eq!(
        page["pinned"].as_array().unwrap().len(),
        0,
        "a taken-back message is no longer pinned"
    );

    // A direct conversation is between two people; nobody else reads it.
    let d = w
        .chat_ok(
            &w.owner,
            Method::POST,
            "/direct",
            Some(json!({ "email": "member@acme.com" })),
        )
        .await;
    let again = w
        .chat_ok(
            &w.member,
            Method::POST,
            "/direct",
            Some(json!({ "email": "owner@acme.com" })),
        )
        .await;
    assert_eq!(d["id"], again["id"]);
    assert_eq!(again["with"], "owner@acme.com");
    let did = d["id"].as_str().unwrap();
    w.chat_ok(
        &w.owner,
        Method::POST,
        &format!("/threads/{did}/messages"),
        Some(json!({ "text": "Just us" })),
    )
    .await;
    let (s, _) = w
        .chat(
            &w.admin,
            Method::GET,
            &format!("/threads/{did}/messages"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w
        .chat(
            &w.owner,
            Method::POST,
            "/direct",
            Some(json!({ "email": "stranger@else.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(w.thread_of(&w.member, did).await["unread"], 1);
    w.chat_ok(
        &w.member,
        Method::POST,
        &format!("/threads/{did}/typing"),
        None,
    )
    .await;
    w.h.drop().await;
}

#[tokio::test]
async fn private_channels_are_for_their_members_and_their_maker_changes_them() {
    let w = world().await;
    let ch = w
        .chat_ok(
            &w.member,
            Method::POST,
            "/channels",
            Some(json!({ "name": "Secret", "private": true })),
        )
        .await;
    let id = ch["id"].as_str().unwrap().to_owned();
    assert!(
        w.thread_of(&w.admin, &id).await.is_null(),
        "others do not see a private channel"
    );
    let (s, _) = w
        .chat(
            &w.admin,
            Method::POST,
            &format!("/channels/{id}/members"),
            Some(json!({ "action": "join" })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.chat_ok(
        &w.member,
        Method::POST,
        &format!("/channels/{id}/members"),
        Some(json!({ "action": "add", "email": "admin@acme.com" })),
    )
    .await;
    assert_eq!(w.thread_of(&w.admin, &id).await["joined"], true);
    let (s, _) = w
        .chat(
            &w.admin,
            Method::POST,
            &format!("/channels/{id}/members"),
            Some(json!({ "action": "remove", "email": "member@acme.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "a manager removes");
    let (s, _) = w
        .chat(
            &w.member,
            Method::GET,
            &format!("/threads/{id}/messages"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.chat_ok(
        &w.admin,
        Method::POST,
        &format!("/channels/{id}/members"),
        Some(json!({ "action": "leave" })),
    )
    .await;
    let (s, _) = w
        .chat(
            &w.admin,
            Method::POST,
            &format!("/channels/{id}/members"),
            Some(json!({ "action": "wave" })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "nobody is left to see it");

    let open = w
        .chat_ok(
            &w.member,
            Method::POST,
            "/channels",
            Some(json!({ "name": "Lunch" })),
        )
        .await;
    let oid = open["id"].as_str().unwrap().to_owned();
    let (s, _) = w
        .chat(
            &w.admin,
            Method::POST,
            &format!("/channels/{oid}/members"),
            Some(json!({ "action": "add", "email": "owner@acme.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "add only from inside");
    let (s, _) = w
        .chat(
            &w.admin,
            Method::PUT,
            &format!("/channels/{oid}"),
            Some(json!({ "name": "Food" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "a manager renames");
    let renamed = w
        .chat_ok(
            &w.member,
            Method::PUT,
            &format!("/channels/{oid}"),
            Some(json!({ "name": "Lunch club", "topic": "Fridays" })),
        )
        .await;
    assert_eq!(renamed["topic"], "Fridays");
    w.chat_ok(
        &w.member,
        Method::PUT,
        &format!("/channels/{oid}/archive"),
        Some(json!({ "archived": true })),
    )
    .await;
    let (s, _) = w
        .chat(
            &w.member,
            Method::POST,
            &format!("/threads/{oid}/messages"),
            Some(json!({ "text": "late" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let d = w
        .chat_ok(
            &w.owner,
            Method::POST,
            "/direct",
            Some(json!({ "email": "admin@acme.com" })),
        )
        .await;
    let (s, _) = w
        .chat(
            &w.owner,
            Method::PUT,
            &format!("/channels/{}", d["id"].as_str().unwrap()),
            Some(json!({ "name": "Us" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // The DashApp team looks in, but has no chat of its own here.
    let team = sso("ops@dashapp.cloud", true);
    let (s, _) = w.chat(&team, Method::GET, "", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn calls_ring_pass_signals_and_end() {
    let w = world().await;
    let d = w
        .chat_ok(
            &w.owner,
            Method::POST,
            "/direct",
            Some(json!({ "email": "member@acme.com" })),
        )
        .await;
    let thread = d["id"].as_str().unwrap().to_owned();
    let call = w
        .chat_ok(
            &w.owner,
            Method::POST,
            "/calls",
            Some(json!({ "thread": thread, "video": true })),
        )
        .await;
    assert_eq!(
        (call["status"].as_str(), call["joined"].clone()),
        (Some("ringing"), json!(["owner@acme.com"]))
    );
    let id = call["id"].as_str().unwrap().to_owned();
    let (s, _) = w
        .chat(&w.admin, Method::POST, &format!("/calls/{id}/join"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "not in this call");

    // Calling again while it rings joins the same call.
    let same = w
        .chat_ok(
            &w.member,
            Method::POST,
            "/calls",
            Some(json!({ "thread": thread })),
        )
        .await;
    assert_eq!(
        (same["id"].as_str(), same["status"].as_str()),
        (Some(id.as_str()), Some("live"))
    );
    let offer = json!({ "to": "member@acme.com", "kind": "offer", "data": { "type": "offer", "sdp": "v=0" } });
    w.chat_ok(
        &w.owner,
        Method::POST,
        &format!("/calls/{id}/signal"),
        Some(offer),
    )
    .await;
    let (s, _) = w
        .chat(
            &w.owner,
            Method::POST,
            &format!("/calls/{id}/signal"),
            Some(json!({ "to": "admin@acme.com", "kind": "offer", "data": {} })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = w
        .chat(
            &w.owner,
            Method::POST,
            &format!("/calls/{id}/signal"),
            Some(json!({ "to": "member@acme.com", "kind": "wave", "data": {} })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let big = json!({ "to": "member@acme.com", "kind": "candidate", "data": "x".repeat(70_000) });
    let (s, _) = w
        .chat(
            &w.owner,
            Method::POST,
            &format!("/calls/{id}/signal"),
            Some(big),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let ended = w
        .chat_ok(&w.member, Method::POST, &format!("/calls/{id}/leave"), None)
        .await;
    assert_eq!(ended["status"], "ended");
    let (s, _) = w
        .chat(&w.owner, Method::POST, &format!("/calls/{id}/join"), None)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "it is over");

    // Declined by everyone it rang; missed when the caller gives up.
    let c2 = w
        .chat_ok(
            &w.owner,
            Method::POST,
            "/calls",
            Some(json!({ "thread": thread })),
        )
        .await;
    let declined = w
        .chat_ok(
            &w.member,
            Method::POST,
            &format!("/calls/{}/decline", c2["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(declined["status"], "declined");
    let c3 = w
        .chat_ok(
            &w.owner,
            Method::POST,
            "/calls",
            Some(json!({ "thread": thread })),
        )
        .await;
    let missed = w
        .chat_ok(
            &w.owner,
            Method::POST,
            &format!("/calls/{}/leave", c3["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(missed["status"], "missed");

    let list = w.chat_ok(&w.member, Method::GET, "/calls", None).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 3);
    assert!(list["ice"].is_array());

    // A channel with one person has nobody to call.
    let alone = w
        .chat_ok(
            &w.admin,
            Method::POST,
            "/channels",
            Some(json!({ "name": "Me" })),
        )
        .await;
    let (s, _) = w
        .chat(
            &w.admin,
            Method::POST,
            "/calls",
            Some(json!({ "thread": alone["id"] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn chat_tools_act_as_the_person() {
    let w = world().await;
    w.opens_mcp().await;
    let mut c = w.h.mcp_as(ORG, "member@acme.com", true).await;
    let made = c
        .call(
            "create_chat_channel",
            json!({ "org": ORG, "name": "Support", "reason": "A place for support talk" }),
        )
        .await
        .unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    c.call(
        "send_chat_message",
        json!({ "org": ORG, "thread": id, "text": "Ready", "reason": "Say we are ready" }),
    )
    .await
    .unwrap();
    let page = c
        .call("read_chat_thread", json!({ "org": ORG, "thread": id }))
        .await
        .unwrap();
    assert_eq!(page["messages"][0]["text"], "Ready");
    let found = c
        .call("search_chat", json!({ "org": ORG, "q": "ready" }))
        .await
        .unwrap();
    assert_eq!(found["items"].as_array().unwrap().len(), 1);
    let threads = c
        .call("list_chat_threads", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(threads["me"], "member@acme.com");
    c.call(
        "open_direct_chat",
        json!({ "org": ORG, "email": "owner@acme.com", "reason": "Talk to the owner" }),
    )
    .await
    .unwrap();
    let calls = c
        .call("list_team_calls", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(calls["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn messages_are_forwarded_and_taken_back_together() {
    let w = world().await;
    let post = |who: &str, path: String, body: Value| {
        let (w, who) = (&w, who.to_owned());
        async move { w.chat(&who, Method::POST, &path, Some(body)).await }
    };
    let with = |email: &str| json!({ "email": email });
    let (_, us) = post(&w.owner, "/direct".into(), with("member@acme.com")).await;
    let us = us["id"].as_str().unwrap().to_owned();
    let at = |t: &str| format!("/threads/{t}/messages");
    let (_, file) =
        w.h.upload(
            &format!("/api/o/{ORG}/admin/chat/threads/{us}/files"),
            "plan.txt",
            b"the plan",
            Some(&w.member),
        )
        .await;
    let (_, first) = post(
        &w.member,
        at(&us),
        json!({ "text": "Read this", "files": [file["id"]] }),
    )
    .await;
    let (_, second) = post(&w.owner, at(&us), json!({ "text": "I will" })).await;
    let ids = json!([second["id"], first["id"]]);

    // To a person and to a public channel one is not in yet, oldest first, with the file.
    let (_, ch) = post(&w.admin, "/channels".into(), json!({ "name": "Plans" })).await;
    let cid = ch["id"].as_str().unwrap().to_owned();
    let to = json!({ "messages": ids, "threads": [cid, cid], "people": ["admin@acme.com"] });
    let (s, v) = post(&w.owner, "/messages/forward".into(), to).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (v["forwarded"].as_i64(), v["to"].as_array().map(Vec::len)),
        (Some(2), Some(2))
    );
    let page = w.chat_ok(&w.admin, Method::GET, &at(&cid), None).await;
    let got = page["messages"].as_array().unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(
        (
            &got[0]["text"],
            &got[0]["from"],
            &got[0]["forwardedFrom"],
            &got[1]["text"]
        ),
        (
            &json!("Read this"),
            &json!("owner@acme.com"),
            &json!("member@acme.com"),
            &json!("I will")
        )
    );
    // Its file is one of this conversation now, and outlives the first message.
    let copy = got[0]["files"][0]["id"].as_str().unwrap().to_owned();
    assert_ne!(copy, file["id"].as_str().unwrap());
    let gone = format!("/messages/{}", first["id"].as_str().unwrap());
    w.chat_ok(&w.member, Method::DELETE, &gone, None).await;
    let path = format!("/api/o/{ORG}/admin/chat/files/{copy}");
    let res =
        w.h.raw(
            Method::GET,
            &path,
            axum::body::Body::empty(),
            None,
            Some(&w.admin),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    // Forwarded again, it still says who wrote it first.
    let on = json!({ "messages": [got[0]["id"]], "threads": [us] });
    post(&w.admin, "/messages/forward".into(), on.clone()).await;
    let (s, _) = post(&w.admin, "/messages/forward".into(), on).await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "a conversation one does not read takes nothing"
    );
    let on = json!({ "messages": [got[0]["id"]], "people": ["member@acme.com"] });
    let (_, sent) = post(&w.admin, "/messages/forward".into(), on).await;
    let there = sent["to"][0].as_str().unwrap();
    let page = w.chat_ok(&w.member, Method::GET, &at(there), None).await;
    assert_eq!(page["messages"][0]["forwardedFrom"], "member@acme.com");

    for bad in [
        json!({ "messages": [], "threads": [cid] }),
        json!({ "messages": [second["id"]] }),
        json!({ "messages": [first["id"]], "threads": [cid] }),
    ] {
        let (s, v) = post(&w.owner, "/messages/forward".into(), bad.clone()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {v}");
    }

    // All or none: a member may not take back what the owner wrote.
    let (_, mine) = post(&w.member, at(&cid), json!({ "text": "Mine" })).await;
    let both = json!({ "messages": [mine["id"], got[1]["id"]] });
    let (s, _) = post(&w.member, "/messages/take-back".into(), both.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let page = w.chat_ok(&w.member, Method::GET, &at(&cid), None).await;
    assert!(
        page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["deletedAt"].is_null())
    );
    let (s, v) = post(&w.admin, "/messages/take-back".into(), both).await;
    assert_eq!((s, v["takenBack"].as_i64()), (StatusCode::OK, Some(2)));
    w.h.drop().await;
}

#[tokio::test]
async fn the_writer_sees_who_got_and_read_a_message() {
    let w = world().await;
    let us = w
        .chat_ok(
            &w.owner,
            Method::POST,
            "/direct",
            Some(json!({ "email": "member@acme.com" })),
        )
        .await;
    let id = us["id"].as_str().unwrap().to_owned();
    let at = format!("/threads/{id}/messages");
    let sent = w
        .chat_ok(
            &w.owner,
            Method::POST,
            &at,
            Some(json!({ "text": "Are you there?" })),
        )
        .await;
    let when = sent["at"].as_str().unwrap();
    let marks = async || w.chat_ok(&w.owner, Method::GET, &at, None).await["marks"].clone();
    let after = |v: &Value| {
        let of = |s: &str| DateTime::parse_rfc3339_str(s).unwrap();
        v.as_str().is_some_and(|v| of(v) >= of(when))
    };
    assert_eq!(marks().await, json!([]), "sent only");

    // It reached a page of theirs; asked again nothing is new.
    let got = w.chat_ok(&w.member, Method::POST, "/received", None).await;
    assert_eq!(got["conversations"], 1);
    let got = w.chat_ok(&w.member, Method::POST, "/received", None).await;
    assert_eq!(got["conversations"], 0);
    let m = marks().await;
    assert_eq!(m[0]["email"], "member@acme.com");
    assert!(after(&m[0]["gotAt"]) && m[0]["readAt"].is_null(), "{m}");

    let mut heard = w.h.records.live.subscribe();
    let read = format!("/threads/{id}/read");
    w.chat_ok(&w.member, Method::POST, &read, None).await;
    let told = heard.try_recv().unwrap();
    assert_eq!(told.data["type"], "mark");
    assert_eq!(told.data["mark"]["email"], "member@acme.com");
    // Reading again tells nobody.
    w.chat_ok(&w.member, Method::POST, &read, None).await;
    assert!(heard.try_recv().is_err());
    let m = marks().await;
    assert!(after(&m[0]["readAt"]) && after(&m[0]["gotAt"]), "{m}");
    w.h.drop().await;
}

#[tokio::test]
async fn people_choose_how_they_show_to_colleagues() {
    let w = world().await;
    let us = w
        .chat_ok(
            &w.owner,
            Method::POST,
            "/direct",
            Some(json!({ "email": "member@acme.com" })),
        )
        .await;
    let typing = format!("/threads/{}/typing", us["id"].as_str().unwrap());
    let seen = async |who: &str| {
        let all = w.chat_ok(who, Method::GET, "", None).await;
        let of = all["people"].as_array().unwrap().iter();
        let m = of.clone().find(|p| p["email"] == "member@acme.com");
        (m.unwrap()["status"].clone(), all["status"].clone())
    };
    assert_eq!(
        seen(&w.owner).await,
        (json!("offline"), json!("available")),
        "nobody saw them yet"
    );
    let who = json!({ "people": ["member@acme.com"], "total": 1 });
    w.h.send(Envelope::new(
        "crm.presence.snapshot",
        "crm",
        ORG,
        "crm@events",
        0,
        who,
    ))
    .await;
    assert_eq!(seen(&w.owner).await.0, "available");
    let choose = async |status: &str| {
        w.chat(
            &w.member,
            Method::PUT,
            "/status",
            Some(json!({ "status": status })),
        )
        .await
        .0
    };
    let mut heard = w.h.records.live.subscribe();
    assert_eq!(choose("busy").await, StatusCode::OK);
    let told = heard.try_recv().unwrap();
    assert_eq!(told.data, json!({ "type": "status", "thread": "" }));
    assert_eq!(seen(&w.owner).await.0, "busy");
    let told = w.chat_ok(&w.member, Method::POST, &typing, None).await;
    assert_eq!(told["told"], true);

    // Someone who appears offline looks as if nobody was there, also while they type; they see their own choice.
    choose("offline").await;
    assert_eq!(seen(&w.owner).await.0, "offline");
    assert_eq!(seen(&w.member).await.1, "offline");
    let told = w.chat_ok(&w.member, Method::POST, &typing, None).await;
    assert_eq!(told["told"], false);
    assert_eq!(choose("dancing").await, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn one_person_at_a_time_shows_their_screen_in_a_call() {
    let w = world().await;
    let with = Some(json!({ "email": "member@acme.com" }));
    let us = w.chat_ok(&w.owner, Method::POST, "/direct", with).await;
    let start = Some(json!({ "thread": us["id"] }));
    let call = w.chat_ok(&w.owner, Method::POST, "/calls", start).await;
    let at = |what: &str| format!("/calls/{}/{what}", call["id"].as_str().unwrap());
    let show = async |who: &str, on: bool| {
        w.chat(who, Method::POST, &at("screen"), Some(json!({ "on": on })))
            .await
    };
    assert_eq!(
        show(&w.member, true).await.0,
        StatusCode::BAD_REQUEST,
        "not in the call yet"
    );
    w.chat_ok(&w.member, Method::POST, &at("join"), None).await;
    let (s, v) = show(&w.owner, true).await;
    assert_eq!(
        (s, v["sharing"].as_str()),
        (StatusCode::OK, Some("owner@acme.com"))
    );
    assert_eq!(
        show(&w.owner, true).await.0,
        StatusCode::OK,
        "again is fine"
    );
    assert_eq!(show(&w.member, true).await.0, StatusCode::CONFLICT);
    let (_, v) = show(&w.member, false).await;
    assert_eq!(v["sharing"], "owner@acme.com", "nobody stops another's");
    let (_, v) = show(&w.owner, false).await;
    assert!(v["sharing"].is_null());
    show(&w.member, true).await;
    let left = w.chat_ok(&w.member, Method::POST, &at("leave"), None).await;
    assert!(left["sharing"].is_null(), "leaving stops it");
    w.h.drop().await;
}

#[tokio::test]
async fn any_emoji_is_a_reaction_and_a_person_gives_twenty() {
    let w = world().await;
    let t = w
        .chat_ok(
            &w.owner,
            Method::POST,
            "/direct",
            Some(json!({ "email": "member@acme.com" })),
        )
        .await;
    let path = format!("/threads/{}/messages", t["id"].as_str().unwrap());
    let m = w
        .chat_ok(&w.owner, Method::POST, &path, Some(json!({ "text": "Hi" })))
        .await;
    let react = format!("/messages/{}/reactions", m["id"].as_str().unwrap());
    for i in 0..20 {
        let emoji = char::from_u32(0x1F600 + i).unwrap().to_string();
        w.chat_ok(
            &w.owner,
            Method::POST,
            &react,
            Some(json!({ "emoji": emoji })),
        )
        .await;
    }
    let more = Some(json!({ "emoji": "🦄" }));
    let (s, _) = w.chat(&w.owner, Method::POST, &react, more.clone()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let r = w.chat_ok(&w.member, Method::POST, &react, more).await;
    assert_eq!(r["reactions"].as_array().unwrap().len(), 21);
    w.h.drop().await;
}

#[tokio::test]
async fn chat_works_as_each_person_set_it_up() {
    let w = world().await;
    let of = async |who: &str| w.chat_ok(who, Method::GET, "", None).await["settings"].clone();
    let usual = json!({ "enterSends": false, "textSize": "normal", "sounds": true });
    assert_eq!(of(&w.member).await, usual);
    let mine = json!({ "enterSends": true, "textSize": "large", "sounds": false });
    let v = w
        .chat_ok(&w.member, Method::PUT, "/settings", Some(mine.clone()))
        .await;
    assert_eq!(v, mine);
    assert_eq!(of(&w.member).await, mine);
    assert_eq!(of(&w.owner).await, usual);
    let odd = json!({ "enterSends": true, "textSize": "giant", "sounds": false });
    let (s, _) = w.chat(&w.member, Method::PUT, "/settings", Some(odd)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn link_cards_never_lead_inside() {
    let w = world().await;
    let kept = chat_links::tests::keeps(&w.h.records, ORG, "https://tea.example/tea").await;
    assert_eq!(kept["title"], "Tea");
    let of = async |who: &str, url: &str| {
        w.chat(who, Method::GET, &format!("/link-card?url={url}"), None)
            .await
    };
    let (s, v) = of(&w.member, "https://tea.example/tea%23top").await;
    assert_eq!((s, &v["card"]), (StatusCode::OK, &kept));
    for inside in [
        "https://localhost/",
        "http://tea.example/tea",
        "https://169.254.169.254/x",
        "nonsense",
        "https://nothing-here.invalid/",
    ] {
        let (s, v) = of(&w.member, inside).await;
        assert_eq!((s, &v["card"]), (StatusCode::OK, &Value::Null), "{inside}");
    }
    // What could not be read is remembered too.
    let (_, v) = of(&w.member, "https://nothing-here.invalid/").await;
    assert_eq!(v["card"], Value::Null);
    let (s, _) = of("", "https://tea.example/tea").await;
    assert_ne!(s, StatusCode::OK);
    w.h.drop().await;
}

#[tokio::test]
async fn a_place_is_sent_forwarded_exported_and_taken_back() {
    let w = world().await;
    let to = async |email: &str| {
        let body = Some(json!({ "email": email }));
        let t = w.chat_ok(&w.owner, Method::POST, "/direct", body).await;
        t["id"].as_str().unwrap().to_owned()
    };
    let (a, b) = (to("member@acme.com").await, to("admin@acme.com").await);
    let path = format!("/threads/{a}/messages");
    for bad in [
        json!({ "lat": 91, "lng": 0 }),
        json!({ "lat": 0, "lng": -181 }),
        json!({ "lat": 1, "lng": 1, "label": "x".repeat(201) }),
    ] {
        let (s, v) = w
            .chat(&w.owner, Method::POST, &path, Some(json!({ "place": bad })))
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    }
    let place = json!({ "lat": 26.85, "lng": 80.95, "label": "Head office" });
    let m = w
        .chat_ok(
            &w.owner,
            Method::POST,
            &path,
            Some(json!({ "place": place })),
        )
        .await;
    assert_eq!((&m["place"], &m["text"]), (&place, &json!("")));
    assert_eq!(
        w.thread_of(&w.member, &a).await["lastText"],
        "Place: Head office"
    );
    let unnamed = Some(json!({ "place": { "lat": 1, "lng": 2 } }));
    w.chat_ok(&w.owner, Method::POST, &path, unnamed).await;
    assert_eq!(
        w.thread_of(&w.member, &a).await["lastText"],
        "Place: on the map"
    );

    let id = m["id"].as_str().unwrap();
    let f = json!({ "messages": [id], "threads": [b] });
    w.chat_ok(&w.owner, Method::POST, "/messages/forward", Some(f))
        .await;
    let there = w
        .chat_ok(
            &w.admin,
            Method::GET,
            &format!("/threads/{b}/messages"),
            None,
        )
        .await;
    assert_eq!(there["messages"][0]["place"], place);
    let text = w
        .chat_ok(
            &w.member,
            Method::GET,
            &format!("/threads/{a}/export"),
            None,
        )
        .await;
    assert!(
        text["text"]
            .as_str()
            .unwrap()
            .contains("[place: Head office 26.85, 80.95]")
    );
    let gone = w
        .chat_ok(&w.owner, Method::DELETE, &format!("/messages/{id}"), None)
        .await;
    assert_eq!(gone["place"], Value::Null);
    w.h.drop().await;
}
