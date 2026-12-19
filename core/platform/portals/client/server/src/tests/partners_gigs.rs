//! Gigs a partner posts: the address is always the signed-in person's, a post is seen and changed by that person alone,
//! and what Website says lands only where it belongs, whatever the order.

use super::partners::{Site, admin_says, application};
use crate::partners::{GIGS, coll, gigs, now};
use axum::http::{Method, StatusCode};
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use portal_engine::testing::said;
use serde_json::{Value, json};

const GITA: &str = "gita@rao.test";
const RAVI: &str = "ravi@rao.test";

fn website(kind: &str, org: &str, values: Value) -> Envelope {
    let data = json!({ "title": "x", "values": values });
    Envelope::new(kind, "website", org, "system@website", 0, data)
}

fn settings(org: &str, posts: &str) -> Envelope {
    let photo =
        json!({ "id": "photo", "name": "Photo", "description": "", "roles": ["Photographer"] });
    let v =
        json!({ "version": 1, "partnerPosts": posts, "categories": [photo], "currency": "INR" });
    website("website.gig-setup.snapshot", org, v)
}

fn gig(extra: Value) -> Value {
    let mut v = json!({ "title": "Shoot our fair", "category": "photo", "roles": ["Photographer"], "city": "Pune", "budget": 5000, "openings": 2 });
    let more = extra.as_object().unwrap().clone();
    v.as_object_mut().unwrap().extend(more);
    v
}

fn state(org: &str, email: &str, post: &str, status: &str) -> Envelope {
    let person = json!({ "id": "i1", "freelancer": "f1", "name": "Asha", "skills": ["Light"], "city": "Pune", "message": "I am free", "available": true,
        "experienceYears": 3, "portfolioUrl": "javascript:alert(1)", "phone": "+91 98765 43210", "email": "asha@x.test", "at": null });
    let mut kept = gig(json!({ "status": status, "poster": "Gita", "workEnd": null }));
    kept["title"] = json!("Shoot our big fair");
    let v = json!({ "email": email, "post": post, "ok": true, "status": status, "note": "Say more", "gig": kept, "interests": [person] });
    website("website.gig-posts.snapshot", org, v)
}

/// Website's answer to a request it heard.
fn answer(org: &str, asked: &Value, more: Value) -> Envelope {
    let mut v = json!({ "email": asked["email"], "post": asked["post"], "request": asked["request"], "action": asked["action"], "ok": true });
    v.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    website("website.gig-posts.snapshot", org, v)
}

impl Site {
    async fn with_gigs() -> Self {
        let w = Self::new().await;
        w.partner("acme", "rao", true, &[GITA, RAVI]).await;
        w.partner("globex", "rao", true, &[GITA, "gil@globex.test"])
            .await;
        for org in ["acme", "globex"] {
            w.h.send(settings(org, "review")).await;
        }
        w
    }

    async fn gigs(&self, who: &str, org: &str) -> Value {
        let at = format!("/{org}/rao/gigs");
        let (s, v) = self.mine(who, Method::GET, &at, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    async fn post_gig(&self, who: &str, key: &str, extra: Value) -> (StatusCode, Value) {
        let body = json!({ "key": key, "gig": gig(extra) });
        self.mine(who, Method::POST, "/acme/rao/gigs", Some(body))
            .await
    }

    /// Does something with a gig: `act` is what follows its id.
    async fn act(
        &self,
        who: &str,
        (method, act): (Method, &str),
        id: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let path = format!("/acme/rao/gigs/{id}{act}");
        self.mine(who, method, &path, Some(body)).await
    }

    async fn last(&self) -> Value {
        let all = self.h.told(gigs::REQUEST).await;
        all.last().expect("a request").clone()
    }

    /// A gig of Gita's that Website put on the board.
    async fn on_board(&self) -> String {
        let (s, v) = self.post_gig(GITA, "key-00001", json!({})).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let id = v["id"].as_str().unwrap().to_owned();
        self.h.send(state("acme", GITA, &id, "open")).await;
        self.h
            .send(answer("acme", &self.last().await, json!({})))
            .await;
        id
    }
}

#[tokio::test]
async fn a_gig_goes_to_website_once_with_the_address_of_the_session() {
    let w = Site::with_gigs().await;
    // The name and the number come from the approved application.
    let key = w.key("acme", GITA).await;
    let (_, made) = w.post("acme/mine", &key, application()).await;
    let yes = json!({ "case": made["id"], "status": "approved", "partner": "rao" });
    w.h.send(admin_says("admin.partner-answers.created", "acme", yes))
        .await;

    let v = w.gigs(GITA, "acme").await;
    assert_eq!(
        (&v["review"], &v["currency"], &v["categories"][0]["roles"]),
        (&json!(true), &json!("INR"), &json!(["Photographer"]))
    );
    for (key, wrong, field) in [
        ("key-00001", json!({ "title": " " }), "title"),
        ("key-00001", json!({ "openings": 0 }), "openings"),
        ("x", json!({}), ""),
    ] {
        let (s, v) = w.post_gig(GITA, key, wrong).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(v["fields"][field].is_string(), !field.is_empty(), "{v}");
    }
    let other = json!({ "key": "key-00001", "gig": gig(json!({})), "email": RAVI });
    let (s, _) = w
        .mine(GITA, Method::POST, "/acme/rao/gigs", Some(other))
        .await;
    assert!(!s.is_success(), "an address is never taken from the call");
    assert!(w.h.told(gigs::REQUEST).await.is_empty());

    // Two clicks at once are one gig.
    let sly = json!({ "email": RAVI, "post": "p1" });
    let (a, b) = tokio::join!(
        w.post_gig(GITA, "key-00001", sly.clone()),
        w.post_gig(GITA, "key-00001", sly.clone())
    );
    assert_eq!((a.0, b.0), (StatusCode::OK, StatusCode::OK), "{a:?} {b:?}");
    assert_eq!(a.1["id"], b.1["id"]);
    let told = w.h.told(gigs::REQUEST).await;
    assert_eq!(told.len(), 1);
    let one = &told[0];
    assert_eq!(
        (&one["email"], &one["name"], &one["phone"], &one["action"]),
        (
            &json!(GITA),
            &json!("Gita Rao"),
            &json!("+91 98"),
            &json!("save")
        )
    );
    assert_eq!(
        (&one["post"], &one["gig"]["email"]),
        (&a.1["id"], &Value::Null)
    );
    assert_eq!(one["gig"]["title"], "Shoot our fair");
    let v = w.gigs(GITA, "acme").await;
    assert_eq!(
        (&v["posts"][0]["status"], &v["posts"][0]["ask"]["state"]),
        (&json!("new"), &json!("sent"))
    );

    // A colleague who never applied goes by the partner's name.
    w.post_gig(RAVI, "key-00001", json!({})).await;
    let theirs = w.last().await;
    assert_eq!(
        (&theirs["email"], &theirs["name"], &theirs["phone"]),
        (&json!(RAVI), &json!("rao Ltd"), &json!(""))
    );
    assert_ne!(theirs["post"], one["post"]);
    w.h.drop().await;
}

#[tokio::test]
async fn a_refusal_shows_at_its_fields_and_can_be_corrected() {
    let w = Site::with_gigs().await;
    let (_, v) = w.post_gig(GITA, "key-00001", json!({})).await;
    let id = v["id"].as_str().unwrap().to_owned();
    let put = || {
        w.act(
            GITA,
            (Method::PUT, ""),
            &id,
            json!({ "gig": gig(json!({ "title": "Shoot it" })) }),
        )
    };
    assert_eq!(
        put().await.0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "one thing after the other"
    );
    let no = json!({ "ok": false, "problem": "Check the highlighted fields.", "fields": { "city": "Leave it out", "a.b": "x", "n": 1 } });
    let first = w.last().await;
    w.h.send(answer("acme", &first, no.clone())).await;
    let ask = &w.gigs(GITA, "acme").await["posts"][0]["ask"];
    assert_eq!(
        (&ask["state"], &ask["fields"]),
        (&json!("refused"), &json!({ "city": "Leave it out" }))
    );
    let (s, v) = put().await;
    assert_eq!(
        (s, &v["gig"]["title"]),
        (StatusCode::OK, &json!("Shoot it"))
    );
    let second = w.last().await;
    assert_eq!(second["post"], first["post"]);
    // An answer to the first one comes again: it says nothing about the second.
    w.h.send(answer("acme", &first, no.clone())).await;
    assert_eq!(
        w.gigs(GITA, "acme").await["posts"][0]["ask"]["state"],
        "sent"
    );
    w.h.send(answer(
        "acme",
        &second,
        json!({ "ok": false, "fields": null }),
    ))
    .await;
    let v = w.gigs(GITA, "acme").await;
    assert_eq!(v["posts"][0]["ask"]["problem"], "This was not accepted.");
    // Website never took it, so it just goes.
    let (s, v) = w.act(GITA, (Method::DELETE, ""), &id, json!({})).await;
    assert_eq!((s, &v["deleted"]), (StatusCode::OK, &json!(true)));
    assert_eq!(w.gigs(GITA, "acme").await["posts"], json!([]));
    assert_eq!(w.h.told(gigs::REQUEST).await.len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn what_website_says_is_kept_without_contacts_and_never_goes_back_in_time() {
    let w = Site::with_gigs().await;
    let id = w.on_board().await;
    let one = w.gigs(GITA, "acme").await["posts"][0].clone();
    assert_eq!(
        (&one["status"], &one["note"], &one["ask"]),
        (&json!("open"), &json!("Say more"), &Value::Null)
    );
    assert_eq!(one["gig"]["title"], "Shoot our big fair");
    let who = &one["interests"][0];
    assert_eq!(
        (&who["name"], &who["portfolioUrl"], &who["contact"]),
        (&json!("Asha"), &json!(""), &json!(""))
    );
    let row = coll(&w.h.records, GIGS).find_one(doc! {}).await.unwrap();
    let row = row.unwrap().to_string();
    assert!(!row.contains("98765") && !row.contains("asha@x.test"));

    let mut late = state("acme", GITA, &id, "review");
    late.occurred_at = "2020-01-01T00:00:00Z".into();
    for other in [
        late,
        state("acme", RAVI, &id, "closed"),
        state("globex", GITA, &id, "closed"),
        state("acme", "", &id, "closed"),
    ] {
        w.h.send(other).await;
    }
    assert_eq!(w.gigs(GITA, "acme").await["posts"][0]["status"], "open");

    // Close, reopen, change, delete: each one request, each after the answer to the last.
    let does = |method: Method, act: &'static str, body: Value| {
        let (w, id) = (&w, &id);
        async move { w.act(GITA, (method, act), id, body).await.0 }
    };
    let no = StatusCode::UNPROCESSABLE_ENTITY;
    let post = || Method::POST;
    assert_eq!(does(post(), "/reopen", json!({})).await, no);
    for (method, act, body, action, then) in [
        (post(), "/close", json!({}), "close", "closed"),
        (post(), "/reopen", json!({}), "reopen", "open"),
        (
            Method::PUT,
            "",
            json!({ "gig": gig(json!({ "budget": null })) }),
            "save",
            "rejected",
        ),
    ] {
        assert_eq!(does(method, act, body).await, StatusCode::OK, "{action}");
        assert_eq!(does(Method::DELETE, "", json!({})).await, no);
        let asked = w.last().await;
        assert_eq!(asked["action"], action);
        w.h.send(state("acme", GITA, &id, then)).await;
        w.h.send(answer("acme", &asked, json!({}))).await;
        assert_eq!(w.gigs(GITA, "acme").await["posts"][0]["status"], then);
    }
    assert_eq!(w.last().await["gig"]["budget"], Value::Null);
    assert_eq!(does(post(), "/close", json!({})).await, no);
    assert_eq!(does(Method::DELETE, "", json!({})).await, StatusCode::OK);
    w.h.send(state("acme", GITA, &id, "deleted")).await;
    let mut late = state("acme", GITA, &id, "open");
    late.occurred_at = "2020-01-01T00:00:00Z".into();
    w.h.send(late).await;
    assert_eq!(w.gigs(GITA, "acme").await["posts"], json!([]));
    let row = coll(&w.h.records, GIGS).find_one(doc! {}).await.unwrap();
    let row = row.unwrap();
    assert!(row.get_datetime("until").is_ok() && !row.to_string().contains("Asha"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_contact_is_asked_for_with_a_reason_and_never_shown_here() {
    let w = Site::with_gigs().await;
    let id = w.on_board().await;
    let wish = |interest: &str, reason: &str| {
        let body = json!({ "interest": interest, "reason": reason });
        let (w, id) = (&w, &id);
        async move { w.act(GITA, (Method::POST, "/contacts"), id, body).await }
    };
    for (interest, reason) in [("i1", ""), ("i1", " a "), ("i1", &"x".repeat(501)[..])] {
        let (s, v) = wish(interest, reason).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"]["reason"].is_string(), "{v}");
    }
    assert_eq!(wish("i2", "To hire her").await.0, StatusCode::NOT_FOUND);
    let (s, v) = wish("i1", " To hire her ").await;
    assert_eq!(
        (s, &v["interests"][0]["contact"]),
        (StatusCode::OK, &json!("sent"))
    );
    assert_eq!(
        wish("i1", "To hire her").await.0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "asked already"
    );
    let asked = w.last().await;
    assert_eq!(
        (
            &asked["action"],
            &asked["email"],
            &asked["interest"],
            &asked["reason"]
        ),
        (
            &json!("contact"),
            &json!(GITA),
            &json!("i1"),
            &json!("To hire her")
        )
    );
    let no = json!({ "ok": false, "problem": "Go on tomorrow." });
    w.h.send(answer("acme", &asked, no)).await;
    let person = || async { w.gigs(GITA, "acme").await["posts"][0]["interests"][0].clone() };
    let p = person().await;
    assert_eq!(
        (&p["contact"], &p["problem"]),
        (&json!("refused"), &json!("Go on tomorrow."))
    );
    assert_eq!(wish("i1", "To hire her").await.0, StatusCode::OK);
    w.h.send(answer("acme", &w.last().await, json!({}))).await;
    let p = person().await;
    assert_eq!((&p["contact"], &p["problem"]), (&json!("done"), &json!("")));
    assert!(!said(&p).contains("98765"));
    w.h.drop().await;
}

#[tokio::test]
async fn nobody_else_sees_or_changes_a_post_and_off_hides_everything() {
    let w = Site::with_gigs().await;
    let id = w.on_board().await;
    // A colleague, and the same person at another organization, see none of it.
    assert_eq!(w.gigs(RAVI, "acme").await["posts"], json!([]));
    assert_eq!(w.gigs(GITA, "globex").await["posts"], json!([]));
    let before = w.h.told(gigs::REQUEST).await.len();
    for who in [RAVI, "gil@globex.test", "max@acme.com", "olga@acme.com"] {
        for (method, act, body) in [
            (Method::PUT, "", json!({ "gig": gig(json!({})) })),
            (Method::DELETE, "", json!({})),
            (Method::POST, "/close", json!({})),
            (Method::POST, "/reopen", json!({})),
            (
                Method::POST,
                "/contacts",
                json!({ "interest": "i1", "reason": "To hire her" }),
            ),
        ] {
            let (s, v) = w.act(who, (method, act), &id, body).await;
            assert_eq!(s, StatusCode::NOT_FOUND, "{who} {act}: {v}");
        }
    }
    let there = format!("/globex/rao/gigs/{id}/close");
    let (s, _) = w.mine(GITA, Method::POST, &there, Some(json!({}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    for who in ["gil@globex.test", "max@acme.com", "olga@acme.com"] {
        let (s, _) = w.mine(who, Method::GET, "/acme/rao/gigs", None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{who}");
    }
    let (s, _) = w.h.get("/api/partner/acme/rao/gigs").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    let home = || async { w.mine(GITA, Method::GET, "/acme/rao", None).await.1 };
    assert_eq!(home().await["gigs"], true);
    w.h.send(settings("acme", "off")).await;
    let mut late = settings("acme", "publish");
    late.occurred_at = "2020-01-01T00:00:00Z".into();
    w.h.send(late).await;
    assert_eq!(home().await["gigs"], false);
    let (s, _) = w.mine(GITA, Method::GET, "/acme/rao/gigs", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(
        w.post_gig(GITA, "key-00002", json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(w.gigs(GITA, "globex").await["posts"], json!([]));
    // Back on; but a partner that was paused is out at once.
    w.h.send(settings("acme", "publish")).await;
    assert_eq!(w.gigs(GITA, "acme").await["review"], false);
    w.partner("acme", "rao", false, &[GITA]).await;
    assert_eq!(
        w.post_gig(GITA, "key-00002", json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(w.h.told(gigs::REQUEST).await.len(), before);
    w.h.drop().await;
}

#[tokio::test]
async fn only_so_many_gigs_run_and_come_in_a_minute() {
    let w = Site::with_gigs().await;
    let rows = coll(&w.h.records, GIGS);
    let row = |n: usize, status: &str| {
        doc! { "_id": format!("acme:p{n}"), "orgId": "acme", "email": GITA, "post": format!("p{n}"), "status": status, "made": now(), "rev": 1_i64 }
    };
    rows.insert_many((0..20).map(|n| row(n, "open")))
        .await
        .unwrap();
    let (s, v) = w.post_gig(GITA, "key-00001", json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(said(&v).contains("20 gigs already"), "{v}");
    rows.insert_one(row(20, "closed")).await.unwrap();
    let (s, _) = w
        .act(GITA, (Method::POST, "/reopen"), "p20", json!({}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    rows.update_many(doc! {}, doc! { "$set": { "status": "closed" } })
        .await
        .unwrap();
    rows.insert_many((21..200).map(|n| row(n, "closed")))
        .await
        .unwrap();
    let (_, v) = w.post_gig(GITA, "key-00001", json!({})).await;
    assert!(said(&v).contains("Delete old ones"), "{v}");
    let mut last = StatusCode::OK;
    for n in 0..19 {
        last = w.post_gig(GITA, &format!("many-{n:04}"), json!({})).await.0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    assert!(w.h.told(gigs::REQUEST).await.is_empty());
    w.h.drop().await;
}
