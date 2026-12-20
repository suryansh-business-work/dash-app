//! Found contacts end to end: searching, the review list, and what a decision does.

use crate::tests::{ORG, World, world, world_of};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const LIST: &str = "/found-contacts";
const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

impl World {
    async fn found(&self, query: &str) -> Value {
        let path = format!("{LIST}?{query}");
        self.ok(&self.member, Method::GET, &path, None).await
    }

    async fn decides(&self, body: Value) -> Value {
        let path = format!("{LIST}/decide");
        self.ok(&self.member, Method::POST, &path, Some(body)).await
    }

    /// A search for yoga studios on the map that finds these.
    async fn looks(&self, places: Value) -> Value {
        let path = format!("{LIST}/search");
        let ask = json!({ "source": "places", "what": "yoga studios", "area": "Berlin" });
        let (said, _) = tokio::join!(
            self.ok(&self.owner, Method::POST, &path, Some(ask)),
            self.h.lookup_reply(ORG, Ok(json!({ "items": places })))
        );
        said
    }
}

fn id(v: &Value, name: &str) -> String {
    let all = v["items"].as_array().unwrap();
    let one = all.iter().find(|i| i["name"] == name);
    one.unwrap_or_else(|| panic!("{name}: {v}"))["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn businesses_are_found_once_and_become_contacts() {
    let w = world_of(true).await;
    let path = format!("{LIST}/search");
    for (ask, field) in [
        (json!({ "source": "places" }), "what"),
        (json!({ "source": "news", "what": "x" }), "source"),
        (
            json!({ "source": "web", "what": "x", "owner": "me" }),
            "owner",
        ),
        (
            json!({ "source": "web", "what": "x", "area": "x".repeat(121) }),
            "area",
        ),
    ] {
        let v = w
            .refused(&w.owner, Method::POST, &path, Some(ask), BAD)
            .await;
        assert!(v["fields"][field].is_string(), "{v}");
    }
    w.h.connect_lookups(ORG, &["places"]);
    let web = json!({ "source": "web", "what": "x" });
    w.refused(&w.owner, Method::POST, &path, Some(web.clone()), BAD)
        .await;
    let (s, _) = w.call(&w.member, Method::POST, &path, Some(web)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let places = json!([
        { "title": "Blue Yoga", "address": "Main Street 1", "category": "Yoga studio", "phoneNumber": "+49 30 1234567", "website": "https://blue.example" },
        { "title": "Red Yoga", "phoneNumber": "030 7654321" },
        { "title": "" },
    ]);
    assert_eq!(
        w.looks(places.clone()).await,
        json!({ "added": 2, "again": 0 })
    );
    assert_eq!(w.looks(places).await, json!({ "added": 0, "again": 2 }));
    // Red Yoga is a contact already.
    let there = json!({ "name": "Ria", "phone": "030 7654321", "stage": "new" });
    let there = w.seed("contacts", there).await;
    let l = w.found("q=yoga&source=places&owner=owner@acme.com").await;
    assert_eq!(
        (&l["total"], &l["counts"]["new"], &l["connected"]),
        (&json!(2), &json!(2), &json!(["places"]))
    );
    let (blue, red) = (id(&l, "Blue Yoga"), id(&l, "Red Yoga"));
    let of = |name: &str| {
        let all = l["items"].as_array().unwrap();
        all.iter().find(|i| i["name"] == name).unwrap().clone()
    };
    assert_eq!(of("Red Yoga")["same"]["name"], "Ria");
    assert_eq!(of("Blue Yoga")["same"], Value::Null);
    assert_eq!(of("Blue Yoga")["about"], "Yoga studio · Main Street 1");
    assert_eq!(w.found("q=.*&owner=none").await["total"], 0);

    let (list, _) = w.audience().await;
    let before = w.rows("contacts").await.len();
    let add = json!({ "ids": [blue, red, "gone"], "action": "add", "audience": list, "tags": ["yoga"], "passOn": true });
    let d = w.decides(add.clone()).await;
    assert_eq!((&d["done"], &d["failed"]), (&json!(2), &json!(1)), "{d}");
    assert_eq!(
        (&d["results"][0]["result"], &d["results"][1]["result"]),
        (&json!("added"), &json!("tied"))
    );
    let all = w.rows("contacts").await;
    assert_eq!(all.len(), before + 1);
    let new = all.iter().find(|c| c["name"] == "Blue Yoga").unwrap();
    assert_eq!(
        (&new["origin"], &new["owner"], &new["tags"]),
        (
            &json!("outreach"),
            &json!("owner@acme.com"),
            &json!(["yoga"])
        )
    );
    let told = w.h.told("marketing.chat-leads.created").await;
    assert_eq!(told.len(), 2);
    assert!(told.iter().any(|t| t["contact"] == json!(there)));
    let l = w.found("status=added").await;
    assert_eq!(l["total"], 2);
    // Decided is decided.
    let d = w.decides(add).await;
    assert_eq!(d["done"], 0, "{d}");
    w.h.drop().await;
}

#[tokio::test]
async fn interested_people_of_the_inbox_wait_for_a_decision() {
    let w = world().await;
    for (name, handle, lead) in [
        ("Mira", "@Mira", true),
        ("", "sol", true),
        ("Tom", "tom", false),
    ] {
        let v = json!({ "message": "How much is it?", "kind": "comment", "network": "instagram", "status": "open",
            "author": name, "authorHandle": handle, "lead": lead });
        w.seed("inbox", v).await;
    }
    let path = format!("{LIST}/search");
    let ask = json!({ "source": "comments", "owner": "Mia@acme.com" });
    let said = w.ok(&w.owner, Method::POST, &path, Some(ask.clone())).await;
    assert_eq!(said, json!({ "added": 2, "again": 0 }));
    let l = w.found("owner=mia@acme.com").await;
    let (mira, sol) = (id(&l, "Mira"), id(&l, "sol"));

    // The CRM needs a way to reach them.
    let d = w
        .decides(json!({ "ids": [mira], "action": "add", "passOn": true }))
        .await;
    assert!(
        d["results"][0]["error"]
            .as_str()
            .unwrap()
            .contains("email or a phone"),
        "{d}"
    );
    let edit = format!("{LIST}/{mira}");
    let v = w
        .refused(
            &w.member,
            Method::PUT,
            &edit,
            Some(json!({ "name": " ", "email": "x" })),
            BAD,
        )
        .await;
    assert!(
        v["fields"]["name"].is_string() && v["fields"]["email"].is_string(),
        "{v}"
    );
    let set = json!({ "email": "Mira@x.example", "city": "Oslo", "website": "" });
    let v = w.ok(&w.member, Method::PUT, &edit, Some(set)).await;
    assert_eq!(v["email"], "mira@x.example");
    let read = format!("{edit}/read");
    w.refused(&w.member, Method::POST, &read, None, BAD).await;
    let set = json!({ "website": "http://127.0.0.1/" });
    w.ok(&w.member, Method::PUT, &edit, Some(set)).await;
    w.refused(&w.member, Method::POST, &read, None, BAD).await;

    let left = json!({ "ids": [sol], "action": "leave", "note": "A competitor" });
    assert_eq!(w.decides(left).await["done"], 1);
    assert_eq!(
        w.found("status=left").await["items"][0]["note"],
        "A competitor"
    );
    // The next search does not bring them back, only a person does.
    assert_eq!(
        w.ok(&w.owner, Method::POST, &path, Some(ask)).await["added"],
        0
    );
    for (ids, action, done) in [
        (&sol, "restore", 1),
        (&sol, "restore", 0),
        (&sol, "owner", 1),
        (&mira, "add", 1),
        (&mira, "owner", 0),
    ] {
        let d = w.decides(json!({ "ids": [ids], "action": action })).await;
        assert_eq!(d["done"], done, "{action}: {d}");
    }
    assert_eq!(w.found("owner=none").await["total"], 1);
    let decide = format!("{LIST}/decide");
    for body in [
        json!({ "ids": [], "action": "add" }),
        json!({ "ids": [sol], "action": "dance" }),
        json!({ "ids": [sol], "action": "owner", "owner": "x" }),
        json!({ "ids": [sol], "action": "add", "audience": "gone" }),
    ] {
        w.refused(&w.member, Method::POST, &decide, Some(body), BAD)
            .await;
    }
    w.foreign(
        Method::PUT,
        &format!("{LIST}/{sol}"),
        json!({ "name": "x" }),
    )
    .await;
    let eve = w.eve().await;
    let l =
        w.h.call(Method::GET, "/api/o/other/found-contacts", None, Some(&eve))
            .await
            .1;
    assert_eq!(l["total"], 0);
    w.h.drop().await;
}
