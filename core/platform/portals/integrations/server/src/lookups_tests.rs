//! Portals' lookups: each provider's request and answer, and a question's whole way from the asking portal's event to
//! the answer event, against MongoDB and a local mock provider.

use crate::ai_tests::acme;
use crate::dispatch;
use crate::lookups::{Fault, run, test};
use crate::mock_tests::{Reply, Seen, conn, mock, mock_live, ok};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::testing::{Harness, sso};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

fn key() -> Value {
    json!({ "api_key": "k-123" })
}

async fn ask(
    provider: &str,
    path: &'static str,
    reply: Reply,
    kind: &str,
    query: &str,
) -> (Result<Value, Fault>, Vec<Seen>) {
    let (ctx, seen) = mock(vec![(path, reply)]).await;
    let c = conn(provider, json!({}), key());
    let r = run(&ctx, &c, kind, query, 2).await;
    let seen = seen.lock().unwrap().clone();
    (r, seen)
}

#[tokio::test]
async fn serper_finds_places_and_pages() {
    let (r, seen) = ask(
        "serper",
        "/places",
        ok(json!({ "places": [
            { "title": "Blue Cafe", "address": "FC Road, Pune", "category": "Cafe", "phoneNumber": "+91 98765 43210",
              "website": "https://blue.example", "rating": 4.5, "ratingCount": 312, "cid": "42" },
            { "title": " " },
            { "title": "Blue Bar", "cid": 7 },
            { "title": "Third" },
        ] })),
        "places",
        " Blue Cafe Pune ",
    )
    .await;
    let items = r.unwrap()["items"].as_array().unwrap().clone();
    assert_eq!(items.len(), 2, "at most what was asked, and none unnamed");
    assert_eq!(
        items[0],
        json!({ "title": "Blue Cafe", "address": "FC Road, Pune", "category": "Cafe", "phoneNumber": "+91 98765 43210",
            "website": "https://blue.example", "rating": 4.5, "ratingCount": 312, "url": "https://maps.google.com/?cid=42",
            "lat": null, "lng": null })
    );
    assert_eq!(items[1]["url"], "https://maps.google.com/?cid=7");
    assert_eq!(
        serde_json::from_str::<Value>(&seen[0].body).unwrap(),
        json!({ "q": "Blue Cafe Pune" })
    );

    let (r, _) = ask(
        "serper",
        "/search",
        ok(json!({ "organic": [{ "title": "Blue", "link": "https://blue.example", "snippet": "12K Followers", "position": 1 }] })),
        "web",
        "blue cafe",
    )
    .await;
    assert_eq!(
        r.unwrap(),
        json!({ "items": [{ "title": "Blue", "link": "https://blue.example", "snippet": "12K Followers" }] })
    );
}

#[tokio::test]
async fn serpapi_finds_places_and_pages() {
    let place = json!({ "title": "Blue Cafe", "address": "Pune", "type": "Cafe", "phone": "+91 1", "website": "https://b.example",
        "rating": 4.1, "reviews": 9, "place_id": "abc", "gps_coordinates": { "latitude": 18.5, "longitude": 73.8 } });
    let (r, seen) = ask(
        "serpapi",
        "/search.json",
        ok(json!({ "local_results": [place] })),
        "places",
        "Blue Cafe",
    )
    .await;
    assert_eq!(
        r.unwrap()["items"][0],
        json!({ "title": "Blue Cafe", "address": "Pune", "category": "Cafe", "phoneNumber": "+91 1", "website": "https://b.example",
            "rating": 4.1, "ratingCount": 9, "url": "https://www.google.com/maps/place/?q=place_id:abc", "lat": 18.5, "lng": 73.8 })
    );
    assert!(
        seen[0].query.contains("engine=google_maps") && seen[0].query.contains("api_key=k-123"),
        "{}",
        seen[0].query
    );

    // One exact match comes alone, with its types as a list.
    let (r, _) = ask(
        "serpapi",
        "/search.json",
        ok(json!({ "place_results": { "title": "Blue Cafe", "type": ["Cafe", "Bar"] } })),
        "places",
        "Blue Cafe",
    )
    .await;
    assert_eq!(r.unwrap()["items"][0]["category"], "Cafe");

    let (r, _) = ask(
        "serpapi",
        "/search.json",
        ok(json!({ "organic_results": [{ "title": "Blue", "link": "https://b.example" }] })),
        "web",
        "blue",
    )
    .await;
    assert_eq!(r.unwrap()["items"][0]["link"], "https://b.example");

    // Nothing found is an empty list, not trouble.
    let (r, _) = ask(
        "serpapi",
        "/search.json",
        ok(json!({ "error": "Google hasn't returned any results for this query." })),
        "web",
        "zzzz",
    )
    .await;
    assert_eq!(r.unwrap(), json!({ "items": [] }));
    let (r, _) = ask(
        "serpapi",
        "/search.json",
        ok(json!({ "error": "Your account has run out of searches." })),
        "web",
        "blue",
    )
    .await;
    assert!(r.unwrap_err().message.contains("run out of searches"));
}

#[tokio::test]
async fn email_checks_answer_in_one_shape() {
    let (r, seen) = ask(
        "reacher",
        "/v1/check_email",
        ok(json!({ "is_reachable": "safe", "syntax": { "is_valid_syntax": true, "suggestion": null },
            "mx": { "accepts_mail": true }, "misc": { "is_disposable": false, "is_role_account": true },
            "smtp": { "can_connect_smtp": true, "is_deliverable": true, "is_catch_all": false, "has_full_inbox": false, "is_disabled": false } })),
        "email",
        "info@blue.example",
    )
    .await;
    assert_eq!(
        r.unwrap(),
        json!({ "status": "valid", "validFormat": true, "hasMailServer": true, "canConnectSmtp": true, "deliverable": true,
            "catchAll": false, "fullInbox": false, "disabled": false, "disposable": false, "roleAccount": true, "suggestion": null })
    );
    assert_eq!(seen[0].auth, "k-123");

    let zero = |body: Value| async move {
        ask(
            "zerobounce",
            "/v2/validate",
            ok(body),
            "email",
            "a@b.example",
        )
        .await
        .0
    };
    let v = zero(
        json!({ "status": "valid", "sub_status": "", "mx_found": "true", "did_you_mean": null }),
    )
    .await
    .unwrap();
    assert_eq!(
        (
            &v["status"],
            &v["deliverable"],
            &v["hasMailServer"],
            &v["catchAll"]
        ),
        (&json!("valid"), &json!(true), &json!(true), &Value::Null)
    );
    let v = zero(json!({ "status": "invalid", "sub_status": "possible_typo", "mx_found": false, "did_you_mean": "a@be.example" }))
        .await
        .unwrap();
    assert_eq!(
        (
            &v["status"],
            &v["deliverable"],
            &v["hasMailServer"],
            &v["suggestion"],
            &v["validFormat"]
        ),
        (
            &json!("invalid"),
            &json!(false),
            &json!(false),
            &json!("a@be.example"),
            &json!(true)
        )
    );
    for (status, sub, want, flag) in [
        ("catch-all", "", "risky", "catchAll"),
        ("do_not_mail", "disposable", "risky", "disposable"),
        ("do_not_mail", "role_based", "risky", "roleAccount"),
        ("invalid", "mailbox_quota_exceeded", "invalid", "fullInbox"),
        ("unknown", "role_based", "unknown", "roleAccount"),
    ] {
        let v = zero(json!({ "status": status, "sub_status": sub }))
            .await
            .unwrap();
        assert_eq!(
            (&v["status"], &v[flag]),
            (&json!(want), &json!(true)),
            "{status}/{sub}"
        );
        assert_eq!(v["hasMailServer"], Value::Null);
    }
    // ZeroBounce refuses with HTTP 200.
    let e = zero(json!({ "error": "Invalid API key or your account ran out of credits" }))
        .await
        .unwrap_err();
    assert_eq!(e.http, Some(401));
    assert!(e.message.contains("ran out of credits"));
    let (r, _) = ask(
        "reacher",
        "/v1/check_email",
        ok(json!({ "ok": 1 })),
        "email",
        "a@b.example",
    )
    .await;
    assert!(r.unwrap_err().message.contains("unreadable"));
}

#[tokio::test]
async fn refusals_keep_their_status_and_never_show_the_key() {
    for (provider, path, kind) in [
        ("serper", "/places", "places"),
        ("serpapi", "/search.json", "web"),
        ("reacher", "/v1/check_email", "email"),
        ("zerobounce", "/v2/validate", "email"),
    ] {
        let (r, _) = ask(
            provider,
            path,
            (429, json!({ "message": "Slow down" }), vec![]),
            kind,
            "x",
        )
        .await;
        let e = r.unwrap_err();
        assert_eq!(e.http, Some(429), "{provider}");
        assert!(
            e.message.ends_with("answered 429 Slow down"),
            "{}",
            e.message
        );
        let (r, _) = ask(provider, path, ok(json!({})), kind, "  ").await;
        assert!(r.unwrap_err().message.contains("empty"));

        let (mut ctx, _) = mock(vec![]).await;
        ctx.base = Some("http://127.0.0.1:1".into());
        let e = run(&ctx, &conn(provider, json!({}), key()), kind, "x", 5)
            .await
            .unwrap_err();
        assert_eq!(e.http, None);
        assert!(!e.message.contains("k-123"), "{}", e.message);
    }
    let (r, _) = ask("serper", "/places", ok(json!({})), "email", "a@b.example").await;
    assert_eq!(r.unwrap_err().message, "Serper does not answer this.");
    let (r, _) = ask("serper", "/places", ok(Value::Null), "places", "x").await;
    assert_eq!(
        r.unwrap_err().message,
        "Serper answered something unreadable."
    );
}

#[tokio::test]
async fn a_test_reads_the_balance() {
    for (provider, path, body, want) in [
        (
            "serper",
            "/account",
            json!({ "balance": 2497 }),
            "2497 credits left",
        ),
        ("serper", "/account", json!({}), "The key works."),
        (
            "serpapi",
            "/account.json",
            json!({ "total_searches_left": 88 }),
            "88 searches left",
        ),
        (
            "reacher",
            "/v1/check_email",
            json!({ "is_reachable": "unknown" }),
            "one address was checked",
        ),
        (
            "zerobounce",
            "/v2/getcredits",
            json!({ "Credits": "120" }),
            "120 credits left",
        ),
    ] {
        let (ctx, _) = mock(vec![(path, ok(body))]).await;
        let r = test(&ctx, &conn(provider, json!({}), key())).await.unwrap();
        assert!(r.contains(want), "{r}");
    }
    let (ctx, _) = mock(vec![("/v2/getcredits", ok(json!({ "Credits": -1 })))]).await;
    let e = test(&ctx, &conn("zerobounce", json!({}), key()))
        .await
        .unwrap_err();
    assert!(e.contains("does not know"), "{e}");
    for provider in ["serper", "serpapi", "reacher", "zerobounce"] {
        let (ctx, _) = mock(vec![]).await;
        assert!(test(&ctx, &conn(provider, json!({}), key())).await.is_err());
    }
    let (ctx, _) = mock(vec![]).await;
    assert!(test(&ctx, &conn("mapbox", json!({}), key())).await.is_err());
}

const ORG: &str = "acme";

struct World {
    h: Harness,
    seen: Arc<Mutex<Vec<Seen>>>,
}

async fn world() -> World {
    let (ctx, seen) = mock(vec![
        ("/account", ok(json!({ "balance": 10 }))),
        (
            "/places",
            ok(json!({ "places": [{ "title": "Blue Cafe" }] })),
        ),
        ("/v2/getcredits", ok(json!({ "Credits": 5 }))),
        (
            "/v2/validate",
            (403, json!({ "message": "Not allowed" }), vec![]),
        ),
    ])
    .await;
    let h = acme(ctx).await;
    World { h, seen }
}

impl World {
    async fn connect(&self, provider: &str, portals: &[&str]) {
        let (s, r) = self
            .h
            .call(
                Method::POST,
                &format!("/api/o/{ORG}/connections"),
                Some(json!({ "provider": provider, "name": format!("Main {provider}"), "portals": portals, "values": key() })),
                Some(&sso("root@dashapp.cloud", true)),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{r}");
    }

    /// The CRM asks, as `records.lookups()` there does; waits for what it gets back.
    async fn ask(&self, id: &str, kind: &str, more: Value) -> Value {
        self.h.send(request(id, kind, more)).await;
        for _ in 0..200 {
            if let Some(v) = self.answers(id).await.first() {
                return v.clone();
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        panic!("lookup {id} was never answered");
    }

    async fn answers(&self, id: &str) -> Vec<Value> {
        use futures::TryStreamExt;
        let docs: Vec<Document> = self
            .h
            .records
            .db
            .collection::<Document>(OUTBOX)
            .find(doc! { "routingKey": dispatch::LOOKUP_ANSWER })
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        docs.iter()
            .map(|d| serde_json::from_str::<Value>(d.get_str("body").unwrap()).unwrap())
            .filter(|e| e["data"]["source"] == json!(format!("crm.lookup-requests:{id}")))
            .map(|e| e["data"]["values"].clone())
            .collect()
    }

    /// The log entry, which follows the answer.
    async fn delivery(&self, id: &str) -> Value {
        for _ in 0..400 {
            let d = self
                .h
                .records
                .find_by_source(ORG, dispatch::MODULE, &format!("crm.lookup-requests:{id}"))
                .await
                .unwrap();
            if let Some(d) = d {
                return Value::Object(d.values);
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        Value::Null
    }

    fn asked(&self, path: &str) -> usize {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.path == path)
            .count()
    }
}

fn request(id: &str, kind: &str, more: Value) -> Envelope {
    let mut values = json!({ "status": "queued", "channel": "lookup", "kind": kind, "query": "Blue Cafe", "limit": 5, "person": "asha@acme.com" });
    for (k, v) in more.as_object().unwrap() {
        values[k] = v.clone();
    }
    Envelope::new(
        "crm.lookup-requests.created",
        "crm",
        ORG,
        "asha@acme.com",
        0,
        json!({ "id": id, "title": kind, "values": values, "changed": [] }),
    )
}

#[tokio::test]
async fn places_are_asked_around_a_point() {
    let near = json!({ "lat": 26.85, "lng": 80.95, "metres": 2000.0, "page": 2 });
    let of = |provider: &'static str, path: &'static str, answer: Value| {
        let near = near.clone();
        async move {
            let (ctx, seen, _) = mock_live(vec![(path, ok(answer))]).await;
            let c = conn(provider, json!({}), json!({ "api_key": "k" }));
            let v = crate::lookups::around(&ctx, &c, " cafe ", 5, &near)
                .await
                .unwrap();
            let asked = seen.lock().unwrap()[0].clone();
            (v["items"][0].clone(), asked)
        }
    };
    let found = json!({ "places": [{ "title": "Blue Cafe", "type": "Cafe", "latitude": 26.851, "longitude": 80.951 }] });
    let (item, asked) = of("serper", "/maps", found).await;
    assert_eq!(
        (&item["lat"], &item["lng"], &item["category"]),
        (&json!(26.851), &json!(80.951), &json!("Cafe"))
    );
    assert_eq!(
        serde_json::from_str::<Value>(&asked.body).unwrap(),
        json!({ "q": "cafe", "ll": "@26.850000,80.950000,14z", "page": 2 })
    );
    let found = json!({ "local_results": [{ "title": "Blue Cafe", "gps_coordinates": { "latitude": 26.851, "longitude": 80.951 } }] });
    let (item, asked) = of("serpapi", "/search.json", found).await;
    assert_eq!(item["lng"], 80.951);
    assert!(
        asked.query.contains("start=20") && asked.query.contains("14z"),
        "{}",
        asked.query
    );

    let (ctx, _, _) = mock_live(vec![]).await;
    let c = conn("serper", json!({}), json!({ "api_key": "k" }));
    for (q, at) in [
        ("", near.clone()),
        ("cafe", json!({ "lat": 99.0, "lng": 1.0, "metres": 5 })),
        ("cafe", json!({})),
    ] {
        assert!(crate::lookups::around(&ctx, &c, q, 5, &at).await.is_err());
    }
    let other = conn("reacher", json!({}), json!({ "api_key": "k" }));
    assert!(
        crate::lookups::around(&ctx, &other, "cafe", 5, &near)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_portal_learns_what_is_connected() {
    let w = world().await;
    assert_eq!(
        w.ask("s1", "status", json!({})).await["data"],
        json!({ "kinds": [] })
    );
    w.connect("serper", &[]).await;
    assert_eq!(
        w.ask("s2", "status", json!({})).await["data"],
        json!({ "kinds": ["places", "web"] })
    );
    // Shared with another portal only: not the CRM's to use.
    w.connect("zerobounce", &["marketing"]).await;
    assert_eq!(
        w.ask("s3", "status", json!({})).await["data"],
        json!({ "kinds": ["places", "web"] })
    );
    let log =
        w.h.records
            .find_by_source(ORG, dispatch::MODULE, "crm.lookup-requests:s3")
            .await
            .unwrap();
    assert!(log.is_none(), "asking what is connected is not logged");
    w.h.drop().await;
}

#[tokio::test]
async fn a_lookup_is_answered_once_and_what_it_found_is_not_kept() {
    let w = world().await;
    let back = w.ask("early", "places", json!({})).await;
    assert_eq!(back["status"], "failed");
    assert!(
        back["error"]
            .as_str()
            .unwrap()
            .contains("No default Web search"),
        "{back}"
    );

    w.connect("serper", &[]).await;
    let back = w.ask("q1", "places", json!({})).await;
    assert_eq!(back["status"], "completed");
    assert_eq!(back["data"]["items"][0]["title"], "Blue Cafe");
    let d = w.delivery("q1").await;
    for (k, v) in [
        ("status", "completed"),
        ("channel", "lookup"),
        ("summary", "Places search"),
        ("person", "asha@acme.com"),
        ("requestedBy", "CRM"),
        ("provider", "Serper"),
        ("connection", "Main serper"),
    ] {
        assert_eq!(d[k], v, "{k}");
    }
    assert!(
        !d.to_string().contains("Blue Cafe"),
        "the log keeps no question or answer"
    );

    // The queue may deliver an event twice: the provider is asked once.
    w.h.send(request("q1", "places", json!({}))).await;
    w.ask("q2", "places", json!({})).await;
    w.delivery("q2").await;
    assert_eq!((w.asked("/places"), w.answers("q1").await.len()), (2, 1));

    // One that is not waiting any more is left alone.
    w.h.send(request("done", "places", json!({ "status": "answered" })))
        .await;
    let back = w.ask("odd", "horoscope", json!({})).await;
    assert!(
        back["error"].as_str().unwrap().contains("Unknown lookup"),
        "{back}"
    );
    assert!(w.answers("done").await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn a_refusal_goes_back_with_its_status_and_an_old_question_is_not_asked() {
    let w = world().await;
    w.connect("zerobounce", &["crm"]).await;
    let back = w
        .ask("q1", "email", json!({ "query": "a@b.example" }))
        .await;
    assert_eq!(
        (&back["status"], &back["http"]),
        (&json!("failed"), &json!(403))
    );
    let d = w.delivery("q1").await;
    assert_eq!(d["status"], "failed");
    assert_eq!(d["error"], "ZeroBounce answered 403 Not allowed");

    let mut old = request("q2", "email", json!({}));
    old.occurred_at = DateTime::from_millis(DateTime::now().timestamp_millis() - 120_000)
        .try_to_rfc3339_string()
        .unwrap();
    w.h.send(old).await;
    assert!(
        w.delivery("q2").await["error"]
            .as_str()
            .unwrap()
            .contains("waited too long")
    );
    assert_eq!(w.asked("/v2/validate"), 1);
    w.h.drop().await;
}
