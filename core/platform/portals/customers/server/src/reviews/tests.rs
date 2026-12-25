//! Reviews as guests, the team, Google (through Integrations) and an AI meet them, against a real MongoDB.

use super::google::LINE;
use crate::kit::{Get, now_ms, stamp};
use crate::tests::{BOSS, HAND, ORG, Said, World, day, field, id, ok};
use axum::http::Method;
use mongodb::bson::{Document, doc};
use portal_engine::asks::serve;
use portal_engine::records::RecordView;
use serde_json::{Value, json};

impl World {
    async fn place(&self, more: Value) -> String {
        let mut v = json!({ "name": "Casa", "city": "Pune" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        id(&ok(self.save("places", v).await))
    }

    async fn link(&self, place: &str) -> RecordView {
        let v = json!({ "name": "Tables", "place": place, "active": true });
        let made = id(&ok(self.save("review-links", v).await));
        let all = self.all("review-links").await;
        all.into_iter().find(|l| l.id == made).unwrap()
    }

    async fn page(&self, method: Method, path: &str, body: Value) -> Said {
        self.app(method, &format!("/reviews/{path}"), body, "")
            .await
    }
}

/// What Google has: a happy review, a bad one of today, and an old bad one that has an answer.
fn google_says(asked: &Value) -> Result<Value, String> {
    let args = &asked["args"];
    match asked["kind"].as_str().unwrap() {
        "googlebusiness.locations" => Ok(json!({ "locations": [
            { "location": "accounts/1/locations/2", "name": "Casa Pune", "placeId": "ChIJ1", "reviewLink": "https://evil.example/x" },
        ] })),
        "googlebusiness.reviews" => {
            assert_eq!(args["location"], "accounts/1/locations/2");
            let one = |n: u32, stars: u32, text: &str, at: i64| json!({ "review": format!("accounts/1/locations/2/reviews/r{n}"), "author": "Ida", "stars": stars, "text": text, "at": stamp(at), "changedAt": stamp(at), "reply": null });
            let mut old = one(3, 1, "Dirty", now_ms() - 90 * 86_400_000);
            old["reply"] = json!({ "text": "Sorry", "at": stamp(now_ms() - 80 * 86_400_000) });
            if args["pageToken"] == "p2" {
                return Ok(
                    json!({ "reviews": [old, { "review": "broken" }], "nextPageToken": "" }),
                );
            }
            Ok(
                json!({ "reviews": [one(1, 5, "Tasty food, friendly staff", now_ms()), one(2, 1, "Waited an hour", now_ms())], "nextPageToken": "p2" }),
            )
        }
        _ if args["text"] == "Refuse me" => Err("Quota exceeded".into()),
        _ => Ok(json!({ "text": args["text"] })),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_guest_gets_the_google_link_and_can_complain_privately() {
    let w = World::new().await;
    for (key, bad) in [
        ("googlePlace", "a b"),
        ("reviewLink", "https://evil.example/review"),
        ("owner", "nobody@else.test"),
    ] {
        field(
            &w.save("places", json!({ "name": "X", key: bad })).await,
            key,
        );
    }
    let place = w
        .place(json!({ "googlePlace": "ChIJ1", "owner": HAND, "googleLocation": "accounts/9" }))
        .await;
    let kept = &w.all("places").await[0];
    assert_eq!(
        kept.s("googleLocation"),
        "",
        "only Google's list fills this in"
    );
    let link = w.link(&place).await;
    let code = link.s("code").to_owned();
    assert_eq!(code.len(), 10);

    let seen = ok(w.page(Method::GET, &code, json!({})).await);
    assert_eq!(
        (seen["business"].as_str(), seen["place"].as_str()),
        (Some("Acme"), Some("Casa"))
    );
    assert_eq!(
        seen["google"],
        "https://search.google.com/local/writereview?placeid=ChIJ1"
    );
    for what in ["scans", "scans", "stars", "google"] {
        ok(w.page(
            Method::POST,
            &format!("{code}/count"),
            json!({ "what": what }),
        )
        .await);
    }
    field(
        &w.page(
            Method::POST,
            &format!("{code}/count"),
            json!({ "what": "private" }),
        )
        .await,
        "what",
    );

    let told = format!("{code}/private");
    for (body, key) in [
        (json!({ "text": " " }), "text"),
        (json!({ "text": "x", "stars": 6 }), "stars"),
        (json!({ "text": "x", "contact": "12" }), "contact"),
    ] {
        field(&w.page(Method::POST, &told, body).await, key);
    }
    w.sale("s1", "9876543210", 10.0, "completed").await;
    let ida = w.all("customers").await.remove(0).id;
    let said = json!({ "text": "Cold tea\nand rude", "stars": 5, "name": "Ida", "contact": "98765 43210" });
    ok(w.page(Method::POST, &told, said).await);
    let c = w.all("complaints").await.remove(0);
    assert_eq!(
        (c.s("title"), c.s("origin"), c.s("owner")),
        ("Cold tea", "guest", HAND)
    );
    assert_eq!(
        (c.s("customer"), c.s("due")),
        (ida.as_str(), day(3).as_str())
    );
    let mail = w.all("notices").await.pop().unwrap();
    assert_eq!((mail.s("email"), mail.s("kind")), (HAND, "complaint"));

    let links = ok(w.get(HAND, "review-links").await);
    assert_eq!(
        links["links"][0]["counts"],
        json!({ "scans": 2, "stars": 1, "google": 1, "private": 1 })
    );

    // A link that is out of use, and one that never was.
    let v = json!({ "values": { "name": "Tables", "place": place, "active": false, "code": "MINE" }, "version": link.version });
    let after = ok(w
        .call(BOSS, Method::PUT, &format!("m/review-links/{}", link.id), v)
        .await);
    assert_eq!(after["values"]["code"], json!(code));
    for gone in [code.as_str(), "NOPE"] {
        assert_eq!(w.page(Method::GET, gone, json!({})).await.0, 404);
    }
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn complaints_have_an_owner_a_state_and_a_day() {
    let w = World::new().await;
    let place = w.place(json!({})).await;
    let heard =
        |text: &str| json!({ "place": place, "text": text, "name": "Bo", "phone": "9876543210" });
    field(&w.post(HAND, "complaints", heard("")).await, "text");
    let c = id(&ok(w.post(HAND, "complaints", heard("Lost my coat")).await));
    assert!(
        w.all("notices").await.is_empty(),
        "nobody takes care of it yet"
    );
    let path = format!("complaints/{c}");
    for (body, key) in [
        (json!({ "status": "gone" }), "status"),
        (json!({ "status": "solved" }), "outcome"),
        (json!({ "due": "soon" }), "due"),
        (json!({ "owner": "nobody@else.test" }), "owner"),
    ] {
        field(&w.post(HAND, &path, body).await, key);
    }
    ok(w.post(
        BOSS,
        &path,
        json!({ "owner": HAND, "status": "working", "due": day(-1) }),
    )
    .await);
    assert_eq!(w.all("notices").await.len(), 1);
    let who = portal_engine::records::Actor::person("system@customers");
    for _ in 0..2 {
        super::round(&w.h.records, ORG, &who).await.unwrap();
    }
    let sent = w.all("notices").await;
    assert_eq!(sent.len(), 2, "a late one is told once");
    assert!(sent[1].s("subject").contains("late"));
    let over = ok(w
        .post(
            HAND,
            &path,
            json!({ "status": "solved", "outcome": "Found it" }),
        )
        .await);
    assert!(over["values"]["solvedAt"].is_string());
    let again = ok(w.post(HAND, &path, json!({ "status": "working" })).await);
    assert!(again["values"]["solvedAt"].is_null());
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reviews_are_written_down_and_brought_in_once() {
    let w = World::new().await;
    let rules = ok(w.get(HAND, "reviews/rules").await);
    for (key, v) in [
        ("lowStars", json!(5)),
        ("dueDays", json!(0)),
        ("owner", json!("nobody")),
        ("tone", json!("x".repeat(301))),
    ] {
        let mut bad = rules.clone();
        bad[key] = v;
        field(
            &w.call(BOSS, Method::PUT, "customers/reviews/rules", bad)
                .await,
            key,
        );
    }
    let mut mine = rules;
    mine["owner"] = json!(BOSS);
    ok(w.call(BOSS, Method::PUT, "customers/reviews/rules", mine)
        .await);

    let place = w.place(json!({})).await;
    let one = |stars: u32, day: &str| json!({ "place": place, "author": "Zed", "stars": stars, "text": "Slow and rude", "day": day });
    field(
        &w.post(HAND, "reviews/written", one(0, &day(0))).await,
        "stars",
    );
    field(
        &w.post(HAND, "reviews/written", one(2, &day(9))).await,
        "day",
    );
    for added in [1, 0] {
        let said = ok(w.post(HAND, "reviews/written", one(2, &day(0))).await);
        assert_eq!(said["added"], added);
    }
    let r = w.all("reviews").await.remove(0);
    assert_eq!(
        (r.s("sentiment"), r.list("themes")),
        ("negative", vec!["staff".to_owned(), "waiting".to_owned()])
    );
    let c = w.all("complaints").await;
    assert_eq!(
        (c.len(), c[0].s("review"), c[0].s("owner")),
        (1, r.id.as_str(), BOSS)
    );

    let csv = format!(
        "Name,Rating,Review,Date\nIda,5,Lovely food,{}\nBo,9,Bad,{}\nCy,1,,2020-01-01\n",
        day(0),
        day(0)
    );
    let bring = |csv: &str| json!({ "place": place, "csv": csv });
    field(
        &w.post(HAND, "reviews/import", bring("a,b\n1,2")).await,
        "csv",
    );
    let said = ok(w.post(HAND, "reviews/import", bring(&csv)).await);
    assert_eq!(
        (said["added"].as_u64(), said["known"].as_u64()),
        (Some(2), Some(0))
    );
    assert_eq!(
        said["problems"],
        json!([{ "row": 3, "why": "Choose 1 to 5." }])
    );
    assert_eq!(
        ok(w.post(HAND, "reviews/import", bring(&csv)).await)["known"],
        2
    );
    assert_eq!(
        w.all("complaints").await.len(),
        1,
        "a review of 2020 is no new complaint"
    );

    // An answer to a review that is not on Google is only written down here.
    let at = format!("reviews/one/{}", r.id);
    ok(
        w.post(HAND, &format!("{at}/draft"), json!({ "text": "Sorry" }))
            .await,
    );
    assert_eq!(w.all("reviews").await[0].s("status"), "draft");
    field(
        &w.post(HAND, &format!("{at}/reply"), json!({ "text": " " }))
            .await,
        "text",
    );
    field(
        &w.post(
            HAND,
            &format!("{at}/reply"),
            json!({ "text": "x".repeat(4001) }),
        )
        .await,
        "text",
    );
    let done = ok(w
        .post(
            HAND,
            &format!("{at}/reply"),
            json!({ "text": "Sorry, Zed." }),
        )
        .await);
    assert_eq!(
        (
            done["values"]["status"].as_str(),
            done["values"]["repliedBy"].as_str()
        ),
        (Some("answered"), Some(HAND))
    );
    assert_eq!(w.post(HAND, &format!("{at}/close"), json!({})).await.0, 409);
    let other = w.all("reviews").await[1].id.clone();
    ok(
        w.post(HAND, &format!("reviews/one/{other}/close"), json!({}))
            .await,
    );

    let f = ok(w.get(HAND, "reviews/figures?months=1").await);
    assert_eq!(
        (
            f["reviews"].as_u64(),
            f["average"].as_f64(),
            f["answered"].as_u64()
        ),
        (Some(2), Some(3.5), Some(1))
    );
    assert_eq!(
        (f["stars"].clone(), f["months"].as_array().unwrap().len()),
        (json!([0, 1, 0, 0, 1]), 1)
    );
    assert_eq!(f["places"][0]["complaints"], 1);
    assert_eq!(f["themes"].as_array().unwrap().len(), 3);
    assert_eq!(
        ok(w.get(HAND, "reviews/figures?place=nope").await)["reviews"],
        0
    );
    field(&w.get(HAND, "reviews/figures?months=99").await, "months");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn google_reviews_are_read_and_answered_through_integrations() {
    let w = World::new().await;
    let place = w.place(json!({})).await;
    assert_eq!(
        w.post(HAND, &format!("places/{place}/read"), json!({}))
            .await
            .0,
        409
    );
    let tie = format!("places/{place}/google");
    let location = json!({ "location": "accounts/1/locations/2" });
    assert_eq!(w.post(HAND, &tie, location.clone()).await.0, 403);
    assert_eq!(w.get(HAND, "google/places").await.0, 403);
    let (said, _) = serve(&LINE, &w.h, ORG, w.get(BOSS, "google/places"), google_says).await;
    assert_eq!(ok(said)["locations"][0]["name"], "Casa Pune");
    let wrong = w.post(BOSS, &tie, json!({ "location": "accounts/1/locations/9" }));
    field(
        &serve(&LINE, &w.h, ORG, wrong, google_says).await.0,
        "location",
    );

    let work = w.post(BOSS, &tie, location.clone());
    let (said, asked) = serve(&LINE, &w.h, ORG, work, google_says).await;
    let v = &ok(said)["values"];
    assert_eq!(
        (v["googleName"].as_str(), v["googlePlace"].as_str()),
        (Some("Casa Pune"), Some("ChIJ1"))
    );
    assert!(v["reviewLink"].is_null() && v["readAt"].is_string(), "{v}");
    assert_eq!(asked.len(), 3, "the places and two pages of reviews");
    let all = w.all("reviews").await;
    let states: Vec<_> = all
        .iter()
        .map(|r| (r.f("rating"), r.s("status").to_owned()))
        .collect();
    assert_eq!(
        states,
        [
            (5.0, "new".to_owned()),
            (1.0, "new".to_owned()),
            (1.0, "answered".to_owned())
        ]
    );
    assert_eq!(w.all("complaints").await.len(), 1, "only the fresh one");

    // Nothing new: one page is enough. A second place cannot take the same one.
    let again = format!("places/{place}/read");
    let work = w.post(HAND, &again, json!({}));
    let (said, asked) = serve(&LINE, &w.h, ORG, work, google_says).await;
    assert_eq!((ok(said)["changed"].as_u64(), asked.len()), (Some(0), 1));
    let second = w.place(json!({ "name": "Casa 2" })).await;
    let other = format!("places/{second}/google");
    let work = w.post(BOSS, &other, location);
    assert_eq!(serve(&LINE, &w.h, ORG, work, google_says).await.0.0, 409);

    let path = format!("reviews/one/{}/reply", all[1].id);
    let work = w.post(HAND, &path, json!({ "text": "Refuse me" }));
    assert_eq!(serve(&LINE, &w.h, ORG, work, google_says).await.0.0, 502);
    let r = w.all("reviews").await.remove(1);
    assert_eq!(
        (r.s("status"), r.s("draft"), r.s("reply")),
        ("failed", "Refuse me", "")
    );
    assert!(r.s("problem").contains("Quota"));
    let work = w.post(HAND, &path, json!({ "text": "Sorry, Ida." }));
    let (said, asked) = serve(&LINE, &w.h, ORG, work, google_says).await;
    assert_eq!(ok(said)["values"]["status"], "answered");
    assert_eq!(
        asked[0]["args"],
        json!({ "review": "accounts/1/locations/2/reviews/r2", "text": "Sorry, Ida." })
    );

    // The round says on the place what went wrong; letting go ends it.
    let who = portal_engine::records::Actor::person("system@customers");
    let work = super::round(&w.h.records, ORG, &who);
    let (said, _) = serve(&LINE, &w.h, ORG, work, |_| {
        Err("Press Authorize again.".into())
    })
    .await;
    said.unwrap();
    assert!(
        w.all("places").await[0]
            .s("readProblem")
            .contains("Authorize")
    );
    let free = ok(w.post(BOSS, &tie, json!({ "location": "" })).await);
    assert!(free["values"]["googleLocation"].is_null() && free["values"]["readProblem"].is_null());
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_drafts_and_sorts_but_a_person_sends() {
    let w = World::new().await;
    let place = w.place(json!({})).await;
    assert_eq!(
        ok(w.post(HAND, "reviews/sort", json!({})).await),
        json!({ "sorted": 0, "left": 0 })
    );
    let review = json!({ "place": place, "author": "Zed", "stars": 4, "text": "Nice but loud", "day": day(0) });
    ok(w.post(HAND, "reviews/written", review).await);
    let r = w.all("reviews").await.remove(0);
    let path = format!("reviews/one/{}/suggest", r.id);
    let work = w.post(HAND, &path, json!({}));
    let (said, _) = tokio::join!(work, w.h.ai_reply(ORG, Ok(" Thank you, Zed. "), 40));
    let v = &ok(said)["values"];
    assert_eq!(
        (
            v["draft"].as_str(),
            v["draftBy"].as_str(),
            v["status"].as_str()
        ),
        (Some("Thank you, Zed."), Some("ai"), Some("draft"))
    );
    assert!(v["reply"].is_null(), "a person has to say yes");

    let answer = r#"{"reviews":[{"number":0,"feeling":"mixed","themes":["place","magic"]},{"number":7,"feeling":"mixed","themes":[]},{"number":0,"feeling":"angry","themes":[]}]}"#;
    let work = w.post(HAND, "reviews/sort", json!({}));
    let (said, _) = tokio::join!(work, w.h.ai_reply(ORG, Ok(answer), 40));
    assert_eq!(ok(said), json!({ "sorted": 1, "left": 0 }));
    let r = w.all("reviews").await.remove(0);
    assert_eq!(
        (r.s("sentiment"), r.list("themes"), r.s("sortedBy")),
        ("mixed", vec!["place".to_owned()], "ai")
    );

    let mut mcp = w.h.mcp().await;
    let figures = mcp
        .call("customers_review_figures", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(figures["feelings"]["mixed"], 1);
    let links = mcp
        .call("customers_review_links", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(links["links"], json!([]));
    let args = json!({ "org": ORG, "reason": "a test", "id": r.id, "text": "Thanks" });
    let first = mcp.call("customers_reply_to_review", args).await;
    assert!(
        first.is_err() || first.unwrap()["values"]["status"].is_null(),
        "it asks before it sends"
    );
    assert_eq!(w.all("reviews").await[0].s("status"), "draft");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn joined_customers_keep_their_complaints() {
    let w = World::new().await;
    let place = w.place(json!({ "googlePlace": "ChIJ1" })).await;
    let code = w.link(&place).await.s("code").to_owned();
    w.sale("s1", "9000000001", 10.0, "completed").await;
    w.sale("s2", "9000000002", 10.0, "completed").await;
    let said = json!({ "text": "Cold", "contact": "9000000002" });
    ok(w.page(Method::POST, &format!("{code}/private"), said).await);
    let ids: Vec<String> = w
        .all("customers")
        .await
        .iter()
        .map(|c| c.id.clone())
        .collect();
    ok(w.post(
        BOSS,
        &format!("people/{}/merge", ids[0]),
        json!({ "from": ids[1] }),
    )
    .await);
    assert_eq!(w.all("complaints").await[0].s("customer"), ids[0]);
    let counts = w.h.records.db.collection::<Document>(super::links::COUNTS);
    assert_eq!(
        counts.count_documents(doc! { "orgId": ORG }).await.unwrap(),
        1
    );
    w.h.drop().await;
}
