//! Identity documents: asking, sending, the review, what is sealed, who may see it, and the log.

use super::*;
use axum::body::Body;
use mongodb::bson::{Document, doc};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really a picture";
const GITA: &str = "gita@rao.test";

impl World {
    async fn identity(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.call(who, method, &format!("/identity{path}"), body)
            .await
    }

    /// Sends the bytes of a file in one piece; its id.
    async fn file(&self, who: &str, name: &str, bytes: &'static [u8]) -> String {
        let (id, s) = self.piece(who, name, bytes, bytes.len()).await;
        assert_eq!(s, StatusCode::NO_CONTENT);
        id
    }

    async fn piece(
        &self,
        who: &str,
        name: &str,
        bytes: &'static [u8],
        size: usize,
    ) -> (String, StatusCode) {
        let new = json!({ "name": name, "size": size });
        let (s, v) = self.identity(who, Method::POST, "/files", Some(new)).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        let id = v["id"].as_str().unwrap().to_owned();
        let path = format!("/api/o/{ORG}/admin/identity/files/{id}/0");
        let octets = Some("application/octet-stream");
        let body = Body::from(bytes);
        let res = self
            .h
            .raw(Method::POST, &path, body, octets, Some(who))
            .await;
        (id, res.status())
    }

    async fn opened(&self, who: &str, file: &str) -> (StatusCode, usize) {
        let path = format!("/api/o/{ORG}/admin/identity/files/{file}");
        let res = self
            .h
            .raw(Method::GET, &path, Body::empty(), None, Some(who))
            .await;
        let (status, safe) = (res.status(), res.headers().clone());
        if status == StatusCode::OK {
            assert_eq!(safe["x-content-type-options"], "nosniff");
            assert!(safe["cache-control"].to_str().unwrap().contains("no-store"));
        }
        let body = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        (status, body.len())
    }

    async fn sends(&self, who: &str, change: Value) -> (StatusCode, Value) {
        let mut all = json!({ "kind": "passport", "number": "k-1234 567", "nameOn": "Asha Rao", "expiresOn": "2090-01-31" });
        all.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        self.identity(who, Method::POST, "/send", Some(all)).await
    }

    async fn decides(&self, who: &str, id: &str, body: Value) -> (StatusCode, Value) {
        let path = format!("/documents/{id}");
        self.identity(who, Method::POST, &path, Some(body)).await
    }

    async fn letters(&self) -> Vec<(String, String)> {
        let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let sent = self.h.told("admin.mails.created").await;
        assert!(sent.iter().all(|m| m["secret"] == true
            && m["channel"] == "email"
            && m["category"] == "transactional"));
        sent.iter()
            .map(|m| (word(&m["email"]), word(&m["body"])))
            .collect()
    }

    /// Everything the database holds, as text, to look for what may not be there.
    async fn everything(&self) -> String {
        let db = &self.h.records.db;
        let mut all = String::new();
        for name in db.list_collection_names().await.unwrap() {
            let mut rows = db
                .collection::<Document>(&name)
                .find(doc! {})
                .await
                .unwrap();
            while rows.advance().await.unwrap() {
                all += &format!("{:?}", rows.deserialize_current().unwrap());
            }
        }
        all
    }
}

#[tokio::test]
async fn a_person_sends_a_document_and_an_admin_approves_it() {
    let w = world_with(true).await;
    let ask = json!({ "people": ["Member@acme.com "], "kinds": ["passport", "address"], "note": "For the <visit>.", "dueOn": "2090-01-01" });
    let (s, v) = w
        .identity(&w.admin, Method::POST, "/ask", Some(ask.clone()))
        .await;
    assert_eq!((s, &v["asked"]), (StatusCode::OK, &json!(2)), "{v}");
    let letters = w.letters().await;
    assert_eq!(letters.len(), 1, "one email for both documents");
    let (to, body) = &letters[0];
    assert!(to == "member@acme.com" && body.contains("Passport, Proof of address"));
    assert!(body.contains("&lt;visit&gt;") && body.contains("/o/acme/identity"));

    let (_, mine) = w.identity(&w.member, Method::GET, "/mine", None).await;
    assert_eq!((&mine["ready"], &mine["left"]), (&json!(true), &json!(10)));
    let passport = &mine["items"][0];
    assert_eq!(passport["kind"]["key"], "passport");
    assert_eq!(passport["document"]["status"], "asked");

    let file = w.file(&w.member, "pass.png", PNG).await;
    let (s, v) = w.sends(&w.member, json!({ "files": [file] })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["status"], &v["number"], &v["full"]),
        (&json!("sent"), &json!("•••• 4567"), &json!(true))
    );
    let id = v["id"].as_str().unwrap().to_owned();
    let all = w.everything().await;
    assert!(
        !all.contains("K1234567") && !all.contains("not really a picture"),
        "only sealed"
    );

    let todo = "?state=todo&kind=passport&q=MEMBER";
    let (_, list) = w.identity(&w.owner, Method::GET, todo, None).await;
    assert_eq!((&list["total"], &list["todo"]), (&json!(1), &json!(1)));
    assert!(!list.to_string().contains("K1234567"));

    let number = format!("/documents/{id}/number");
    for (who, status) in [(&w.owner, 200), (&w.member, 200)] {
        let (s, v) = w.identity(who, Method::POST, &number, None).await;
        assert_eq!((s.as_u16(), &v["number"]), (status, &json!("K1234567")));
    }
    assert_eq!(w.opened(&w.admin, &file).await, (StatusCode::OK, PNG.len()));

    let (s, _) = w
        .decides(&w.member, &id, json!({ "action": "approve" }))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a member decides nothing");
    let old = json!({ "action": "approve", "version": 1 });
    assert_eq!(w.decides(&w.admin, &id, old).await.0, StatusCode::CONFLICT);
    let (s, v) = w
        .decides(&w.admin, &id, json!({ "action": "approve", "version": 2 }))
        .await;
    assert_eq!(
        (s, &v["status"]),
        (StatusCode::OK, &json!("approved")),
        "{v}"
    );
    let did: Vec<_> = v["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["what"].clone())
        .collect();
    assert_eq!(
        json!(did),
        json!([
            "asked",
            "sent",
            "saw-number",
            "saw-number",
            "saw-file",
            "approved"
        ])
    );
    assert!(w.letters().await.last().unwrap().1.contains("is approved"));

    // What others hear of it.
    let told = w.h.told("admin.identity-documents.updated").await;
    assert_eq!(
        told.last(),
        Some(&json!({ "person": "member@acme.com", "kind": "passport", "status": "approved" }))
    );

    // Approved, so it is neither asked nor sent again.
    let (_, v) = w.identity(&w.admin, Method::POST, "/ask", Some(ask)).await;
    assert_eq!(
        (&v["asked"], &v["skipped"][0]["label"]),
        (&json!(1), &json!("Passport"))
    );
    let (s, _) = w.sends(&w.member, json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // The log.
    let (_, log) = w
        .identity(&w.owner, Method::GET, "/log?what=saw-number&q=owner", None)
        .await;
    assert_eq!(
        (&log["total"], &log["items"][0]["by"]),
        (&json!(1), &json!("owner@acme.com"))
    );
    let (_, log) = w.identity(&w.owner, Method::GET, "/log", None).await;
    assert!(log["total"].as_i64().unwrap() >= 8);
}

#[tokio::test]
async fn rejected_asked_again_taken_back_and_erased() {
    let w = world_with(true).await;
    let file = w.file(&w.member, "a.png", PNG).await;
    let (_, v) = w.sends(&w.member, json!({ "files": [file] })).await;
    let id = v["id"].as_str().unwrap().to_owned();
    for (body, field) in [
        (json!({ "action": "reject" }), "text"),
        (
            json!({ "action": "again", "text": "x".repeat(1001) }),
            "text",
        ),
        (json!({ "action": "shred" }), "action"),
    ] {
        let (s, v) = w.decides(&w.admin, &id, body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let (_, v) = w
        .decides(
            &w.admin,
            &id,
            json!({ "action": "reject", "text": "Too dark." }),
        )
        .await;
    assert_eq!(
        (&v["status"], &v["reason"], &v["canSend"]),
        (&json!("rejected"), &json!("Too dark."), &json!(false))
    );
    let (s, _) = w
        .decides(&w.admin, &id, json!({ "action": "approve" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "decided already");
    let (s, _) = w.sends(&w.member, json!({})).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "waits until it is asked for again"
    );
    let (_, v) = w
        .decides(
            &w.admin,
            &id,
            json!({ "action": "again", "text": "Use more light." }),
        )
        .await;
    assert_eq!(v["status"], "again");
    assert!(
        w.letters()
            .await
            .last()
            .unwrap()
            .1
            .contains("Use more light.")
    );

    // The new picture takes the place of the old one.
    let next = w.file(&w.member, "b.png", PNG).await;
    let (s, v) = w.sends(&w.member, json!({ "files": [next] })).await;
    assert_eq!(
        (s, &v["id"], &v["reason"]),
        (StatusCode::OK, &json!(id), &json!(""))
    );
    assert_eq!(w.opened(&w.member, &file).await.0, StatusCode::NOT_FOUND);

    // The person takes it back; nobody else can.
    let back = json!({ "action": "withdraw" });
    assert_eq!(
        w.decides(&w.owner, &id, back.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, v) = w.decides(&w.member, &id, back).await;
    assert_eq!(
        (s, &v["status"], &v["files"]),
        (StatusCode::OK, &json!("withdrawn"), &json!([]))
    );
    assert_eq!(
        v["history"],
        json!([]),
        "who looked at it is for owners and admins"
    );

    // Sent once more and erased for good: the log stays.
    let third = w.file(&w.member, "c.png", PNG).await;
    w.sends(&w.member, json!({ "files": [third] })).await;
    let (s, v) = w
        .decides(
            &w.admin,
            &id,
            json!({ "action": "erase", "text": "No longer needed." }),
        )
        .await;
    assert_eq!(
        (s, &v["status"], &v["number"], &v["full"]),
        (StatusCode::OK, &json!("erased"), &json!(""), &json!(false))
    );
    let gone = w
        .identity(
            &w.admin,
            Method::POST,
            &format!("/documents/{id}/number"),
            None,
        )
        .await;
    assert_eq!(gone.0, StatusCode::NOT_FOUND);
    let parts = w.h.records.db.collection::<Document>("_identity_parts");
    assert_eq!(parts.count_documents(doc! {}).await.unwrap(), 0);
    assert!(v["history"].as_array().unwrap().len() >= 6);
}

#[tokio::test]
async fn what_is_sent_is_checked() {
    let w = world().await;
    let file = w.file(&w.member, "a.png", PNG).await;
    for (change, field) in [
        (json!({ "kind": "voter-id" }), "kind"),
        (json!({ "number": "12" }), "number"),
        (json!({ "nameOn": " " }), "nameOn"),
        (json!({ "expiresOn": "2020-01-01" }), "expiresOn"),
        (json!({ "expiresOn": "soon" }), "expiresOn"),
        (json!({ "files": [] }), "files"),
        (json!({ "files": ["nothing"] }), "files"),
    ] {
        let mut all = json!({ "files": [file] });
        all.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let (s, v) = w.sends(&w.member, all).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{change}");
        assert!(v["fields"][field].is_string(), "{change}: {v}");
    }
    // Somebody else's file is not there.
    let (s, _) = w.sends(&w.admin, json!({ "files": [file] })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // No scripts, no empty or huge files, and nothing that did not arrive whole.
    let html = b"<html><script>alert(1)</script></html>";
    let (_, s) = w.piece(&w.member, "a.png", html, html.len()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, s) = w.piece(&w.member, "a.png", PNG, 20).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "not the size it said");
    for size in [0, 11 * 1024 * 1024] {
        let new = json!({ "name": "a.png", "size": size });
        let (s, _) = w
            .identity(&w.member, Method::POST, "/files", Some(new))
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let new = json!({ "name": "a.png", "size": 10 });
    let (_, half) = w
        .identity(&w.member, Method::POST, "/files", Some(new.clone()))
        .await;
    let (s, v) = w.sends(&w.member, json!({ "files": [half["id"]] })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    for _ in 0..20 {
        w.identity(&w.member, Method::POST, "/files", Some(new.clone()))
            .await;
    }
    let (s, v) = w
        .identity(&w.member, Method::POST, "/files", Some(new))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
}

#[tokio::test]
async fn a_day_has_a_limit_and_the_log_says_when_it_was_hit() {
    let w = world_with(true).await;
    let (_, mut s) = w.identity(&w.owner, Method::GET, "/settings", None).await;
    s["perDay"] = json!(1);
    s["kinds"][0]["file"] = json!(false);
    let (status, saved) = w
        .identity(&w.owner, Method::PUT, "/settings", Some(s.clone()))
        .await;
    assert_eq!(
        (status, &saved["version"]),
        (StatusCode::OK, &json!(1)),
        "{saved}"
    );
    let (status, _) = w
        .identity(&w.admin, Method::PUT, "/settings", Some(s.clone()))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "somebody saved meanwhile");

    assert_eq!(w.sends(&w.member, json!({})).await.0, StatusCode::OK);
    let (status, v) = w.sends(&w.member, json!({ "number": "K7654321" })).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{v}");
    let (_, log) = w
        .identity(&w.owner, Method::GET, "/log?what=limit&days=1", None)
        .await;
    assert_eq!(log["total"], 1);
    let (_, mine) = w.identity(&w.member, Method::GET, "/mine", None).await;
    assert_eq!(mine["left"], 0);
    // The team adds one for somebody else, which does not count.
    let theirs = json!({ "person": "Member@acme.com", "number": "K7654321" });
    let (status, v) = w.sends(&w.admin, theirs.clone()).await;
    assert_eq!(
        (status, &v["sentBy"]),
        (StatusCode::OK, &json!("admin@acme.com")),
        "{v}"
    );
    let (status, _) = w
        .sends(&w.member, json!({ "person": "owner@acme.com" }))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = w
        .sends(&w.admin, json!({ "person": "who@else.test" }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn the_kinds_are_the_organizations_own() {
    let w = world().await;
    let (_, s) = w.identity(&w.owner, Method::GET, "/settings", None).await;
    let with = |change: Value| {
        let mut next = s.clone();
        next.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        next
    };
    let own = json!({ "label": "Guide licence ", "on": true, "number": "last", "format": "AA-9999", "file": false });
    for (change, field) in [
        (json!({ "perDay": 0 }), "perDay"),
        (json!({ "intro": "x".repeat(2001) }), "intro"),
        (json!({ "kinds": vec![own.clone(); 31] }), "kinds"),
        (
            json!({ "kinds": [{ "label": "", "number": "full" }] }),
            "kinds.0.label",
        ),
        (
            json!({ "kinds": [{ "label": "x", "number": "some" }] }),
            "kinds.0.number",
        ),
        (
            json!({ "kinds": [{ "label": "x", "number": "none", "on": true }] }),
            "kinds.0.file",
        ),
        (
            json!({ "kinds": [{ "label": "x", "number": "full", "hint": "x".repeat(301), "format": "9".repeat(41) }] }),
            "kinds.0.hint",
        ),
    ] {
        let (status, v) = w
            .identity(&w.owner, Method::PUT, "/settings", Some(with(change)))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let off = json!({ "key": "passport", "label": "Passport", "number": "full", "on": false });
    let next = with(json!({ "intro": " We check who guides people. ", "kinds": [own, off] }));
    let (status, v) = w
        .identity(&w.owner, Method::PUT, "/settings", Some(next))
        .await;
    assert_eq!(
        (status, &v["kinds"][0]["key"]),
        (StatusCode::OK, &json!("guide-licence")),
        "{v}"
    );
    let (_, mine) = w.identity(&w.member, Method::GET, "/mine", None).await;
    assert_eq!(
        (mine["items"].as_array().unwrap().len(), &mine["intro"]),
        (1, &json!("We check who guides people."))
    );
    let sent = json!({ "kind": "guide-licence", "number": "ab 1234", "expiresOn": "" });
    let (status, v) = w.sends(&w.member, sent).await;
    assert_eq!(
        (status, &v["number"], &v["full"]),
        (StatusCode::OK, &json!("•••• 234"), &json!(false)),
        "{v}"
    );
    let id = v["id"].as_str().unwrap();
    let (status, _) = w
        .identity(
            &w.owner,
            Method::POST,
            &format!("/documents/{id}/number"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "only its end was kept");
    let (status, _) = w.sends(&w.member, json!({})).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the passport is off"
    );
}

#[tokio::test]
async fn only_the_person_and_those_who_review_see_it() {
    let w = world().await;
    let file = w.file(&w.owner, "a.png", PNG).await;
    let (_, v) = w.sends(&w.owner, json!({ "files": [file] })).await;
    let one = format!("/documents/{}", v["id"].as_str().unwrap());
    let number = format!("{one}/number");
    for (method, path, body) in [
        (Method::GET, "", None),
        (Method::GET, "/log", None),
        (Method::GET, "/settings", None),
        (Method::PUT, "/settings", Some(json!({}))),
        (Method::POST, "/ask", Some(json!({}))),
    ] {
        let (s, _) = w
            .identity(&w.member, method.clone(), path, body.clone())
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method} {path}");
    }
    for (method, path) in [(Method::GET, &one), (Method::POST, &number)] {
        let (s, _) = w.identity(&w.member, method.clone(), path, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{method} {path}");
    }
    assert_eq!(w.opened(&w.member, &file).await.0, StatusCode::NOT_FOUND);
    // An admin of another organization finds nothing.
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "boss@other.test",
        "owner",
        &["admin"],
        1,
    ))
    .await;
    let boss = sso("boss@other.test", false);
    let at = |path: &str| format!("/api/o/other/admin/identity{path}");
    let get = |path: String| {
        w.h.call(
            Method::GET,
            Box::leak(path.into_boxed_str()),
            None,
            Some(&boss),
        )
    };
    let (s, v) = get(at("")).await;
    assert_eq!((s, &v["total"]), (StatusCode::OK, &json!(0)));
    assert_eq!(get(at("/log")).await.1["total"], 0);
    assert_eq!(get(at(&one)).await.0, StatusCode::NOT_FOUND);
    let (s, _) =
        w.h.call(Method::POST, &at(&number), None, Some(&boss))
            .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Nobody decides about their own while somebody else could.
    let id = v_id(&one);
    let (s, _) = w
        .decides(&w.owner, id, json!({ "action": "approve" }))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, v) = w.identity(&w.owner, Method::GET, &one, None).await;
    assert_eq!(v["canReview"], false);
    let (_, v) = w.identity(&w.admin, Method::GET, &one, None).await;
    assert_eq!(
        (&v["canReview"], &v["person"]),
        (&json!(true), &json!("owner@acme.com"))
    );
}

fn v_id(path: &str) -> &str {
    path.rsplit('/').next().unwrap()
}

#[tokio::test]
async fn people_of_a_partner_hand_it_over_and_the_team_adds_it() {
    let w = world_with(true).await;
    let partner =
        json!({ "name": "Rao Foods", "email": GITA, "status": "active", "type": ["supplier"] });
    w.seed("partners", "owner@acme.com", partner).await;
    for (change, field) in [
        (json!({ "people": [] }), "people"),
        (json!({ "people": ["who@else.test"] }), "people"),
        (json!({ "kinds": [] }), "kinds"),
        (json!({ "kinds": ["voter-id"] }), "kinds"),
        (json!({ "dueOn": "2020-01-01" }), "dueOn"),
        (json!({ "note": "x".repeat(1001) }), "note"),
    ] {
        let mut ask = json!({ "people": [GITA], "kinds": ["tax-number"] });
        ask.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let (s, v) = w.identity(&w.admin, Method::POST, "/ask", Some(ask)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"][field].is_string(), "{change}: {v}");
    }
    let ask = json!({ "people": [GITA], "kinds": ["tax-number"] });
    let (s, _) = w.identity(&w.admin, Method::POST, "/ask", Some(ask)).await;
    assert_eq!(s, StatusCode::OK);
    let (to, body) = w.letters().await.remove(0);
    assert!(
        to == GITA && body.contains("do not send it by email") && body.contains("admin@acme.com")
    );
    assert!(!body.contains("/identity"), "they cannot sign in here");
    let file = w.file(&w.admin, "a.png", PNG).await;
    let sent = json!({ "person": GITA, "kind": "tax-number", "files": [file] });
    assert_eq!(w.sends(&w.admin, sent).await.0, StatusCode::OK);
    let (_, v) = w
        .identity(
            &w.admin,
            Method::GET,
            &format!("?person={GITA}&state=todo"),
            None,
        )
        .await;
    assert_eq!(v["total"], 1);
}

#[tokio::test]
async fn documents_follow_a_person_to_a_new_address() {
    let w = world().await;
    let (_, mut s) = w.identity(&w.owner, Method::GET, "/settings", None).await;
    s["kinds"][0]["file"] = json!(false);
    w.identity(&w.owner, Method::PUT, "/settings", Some(s))
        .await;
    w.sends(&w.member, json!({})).await;
    crate::identity::rename(&w.h.records, ORG, "member@acme.com", "asha@acme.com")
        .await
        .unwrap();
    let (_, v) = w
        .identity(&w.owner, Method::GET, "?person=asha@acme.com", None)
        .await;
    let id = v["items"][0]["id"].as_str().unwrap().to_owned();
    let (_, v) = w
        .identity(
            &w.owner,
            Method::POST,
            &format!("/documents/{id}/number"),
            None,
        )
        .await;
    assert_eq!(v["number"], "K1234567");
    let (_, log) = w
        .identity(&w.owner, Method::GET, "/log?what=moved", None)
        .await;
    assert_eq!(log["items"][0]["text"], "member@acme.com");
}

#[tokio::test]
async fn an_ai_app_never_gets_a_number_or_a_file() {
    let w = world_with(true).await;
    let file = w.file(&w.member, "my-passport.png", PNG).await;
    let (_, v) = w.sends(&w.member, json!({ "files": [file] })).await;
    let id = v["id"].as_str().unwrap().to_owned();
    let mut admin = w.h.mcp_as(ORG, "admin@acme.com", true).await;
    let mut said = String::new();
    for (tool, args) in [
        ("list_identity_documents", json!({ "state": "todo" })),
        ("get_identity_document", json!({ "id": id })),
        ("list_identity_log", json!({})),
        ("my_identity_documents", json!({})),
    ] {
        said += &admin.call(tool, args).await.unwrap().to_string();
    }
    let settings = admin
        .call("get_identity_settings", json!({}))
        .await
        .unwrap();
    let mut next = settings.clone();
    next["reason"] = json!("Fewer a day");
    next["perDay"] = json!(3);
    assert!(
        admin
            .call("set_identity_settings", next.clone())
            .await
            .is_err(),
        "needs a yes"
    );
    next["confirm"] = json!(true);
    assert_eq!(
        admin.call("set_identity_settings", next).await.unwrap()["perDay"],
        3
    );
    let ask = json!({ "people": ["owner@acme.com"], "kinds": ["address"], "reason": "Audit" });
    assert_eq!(
        admin.call("ask_identity_documents", ask).await.unwrap()["asked"],
        1
    );
    let review = json!({ "id": id, "action": "approve", "reason": "Seen", "confirm": true });
    let done = admin
        .call("review_identity_document", review)
        .await
        .unwrap();
    assert_eq!(
        (&done["status"], &done["files"]),
        (&json!("approved"), &json!(1))
    );
    said += &done.to_string();
    for secret in ["•••• 4567", "Asha", "my-passport"] {
        assert!(!said.contains(secret), "{secret}: {said}");
    }
    w.opens_mcp().await;
    let mut member = w.h.mcp_as(ORG, "member@acme.com", true).await;
    let mine = member
        .call("my_identity_documents", json!({}))
        .await
        .unwrap();
    assert!(mine.to_string().contains("approved") && !mine.to_string().contains("4567"));
    assert!(
        member
            .call("list_identity_documents", json!({}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn without_a_key_nothing_is_taken() {
    let ext = Admin {
        verifier: Arc::new(Fake::with("acme.com", None)),
        sealer: None,
    };
    let h = Harness::with_ext(DEFINITION, true, false, Some(Arc::new(ext))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "owner@acme.com", "owner", &["admin"], 1))
        .await;
    let owner = sso("owner@acme.com", false);
    let path = format!("/api/o/{ORG}/admin/identity");
    let (_, v) = h
        .call(Method::GET, &format!("{path}/mine"), None, Some(&owner))
        .await;
    assert_eq!(v["ready"], false);
    let body = json!({ "kind": "passport" });
    let (s, _) = h
        .call(
            Method::POST,
            &format!("{path}/send"),
            Some(body),
            Some(&owner),
        )
        .await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
}
