//! Looking up a public profile: the handle, the pages it rests on, and what a day's lookup shows again.

use crate::profiles::{self, LOOKUPS};
use crate::tests::{ORG, world_of};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use serde_json::{Value, json};

const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const PATH: &str = "/profiles/lookup";

#[tokio::test]
async fn a_public_profile_is_read_from_the_pages_that_name_it() {
    let w = world_of(true).await;
    // The handle is checked first, and nothing is asked without a web search.
    for bad in [
        json!({ "network": "fax", "username": "cafe.one" }),
        json!({ "network": "instagram", "username": "not a handle" }),
        json!({ "network": "instagram", "username": "https://x.com/cafe.one" }),
        json!({ "network": "instagram", "username": "" }),
    ] {
        w.refused(&w.member, Method::POST, PATH, Some(bad), BAD)
            .await;
    }
    let ask = json!({ "network": "instagram", "username": "@Cafe.One" });
    let no = w
        .refused(
            &w.member,
            Method::POST,
            PATH,
            Some(ask.clone()),
            StatusCode::CONFLICT,
        )
        .await;
    assert!(
        no["error"].as_str().unwrap().contains("Integrations"),
        "{no}"
    );

    w.h.connect_lookups(ORG, &["web"]);
    let pages = json!({ "items": [
        { "title": "Cafe One (@cafe.one) on Instagram", "link": "https://www.instagram.com/cafe.one/", "snippet": "12.4K followers. Coffee and brunch in Pune. cafeone.example.com" },
        { "title": "Cafe One review", "link": "https://blog.example.com/cafe", "snippet": "We went to @cafe.one last week." },
        { "title": "Somebody else", "link": "https://www.instagram.com/other/", "snippet": "Not them" },
        { "title": "Again", "link": "https://www.instagram.com/cafe.one/", "snippet": "A second copy of the same page" },
        { "title": "Not a page", "link": "ftp://example.com/@cafe.one", "snippet": "@cafe.one" },
    ] });
    let read = json!({
        "name": "Cafe One", "bio": "Coffee and brunch", "website": "https://cafeone.example.com", "followers": "12.4K followers",
        "topics": ["coffee", "brunch", ""],
        "findings": [
            { "signal": "Offer", "summary": "A cafe with brunch.", "sources": [1, 2, 9, 0] },
            { "signal": "Made up", "summary": "No page says this.", "sources": [7] },
            { "signal": "", "summary": "No name", "sources": [1] },
        ],
    });
    let (r, (q, _)) = tokio::join!(
        w.ok(&w.member, Method::POST, PATH, Some(ask.clone())),
        async {
            let q = w.h.lookup_reply(ORG, Ok(pages.clone())).await;
            (q, w.h.ai_reply(ORG, Ok(&read.to_string()), 10).await)
        }
    );
    assert_eq!(q["query"], "Cafe.One instagram");
    assert_eq!(q["person"], "sam@acme.com");
    assert_eq!(
        (&r["status"], &r["fromCache"], &r["username"]),
        (&json!("found"), &json!(false), &json!("Cafe.One"))
    );
    assert_eq!(r["profile"]["followers"], "12.4K followers");
    assert_eq!(r["profile"]["website"], "https://cafeone.example.com");
    assert_eq!(r["profile"]["topics"], json!(["coffee", "brunch"]));
    let findings = r["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{r}");
    assert_eq!(
        findings[0]["sourceUrls"],
        json!([
            "https://www.instagram.com/cafe.one/",
            "https://blog.example.com/cafe"
        ])
    );
    let sources = r["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 2);
    assert_eq!(
        (&sources[0]["network"], &sources[1]["network"]),
        (&json!(true), &json!(false))
    );

    // The same question within a day shows what was found, without asking again; the address works too.
    let again = json!({ "network": "Instagram", "username": "https://instagram.com/cafe.one/" });
    let r = w.ok(&w.member, Method::POST, PATH, Some(again)).await;
    assert_eq!(
        (&r["fromCache"], &r["profile"]["name"]),
        (&json!(true), &json!("Cafe One"))
    );
    // Asking for a fresh look does ask: a figure that no page states is dropped, and so is a made-up website.
    let fresh =
        json!({ "network": "instagram", "username": "cafe.one", "place": "Pune", "refresh": true });
    let read = json!({ "name": "Cafe One", "bio": "", "website": "https://elsewhere.example.com", "followers": "1M followers", "topics": [], "findings": [] });
    let (r, (q, _)) = tokio::join!(w.ok(&w.member, Method::POST, PATH, Some(fresh)), async {
        let q = w.h.lookup_reply(ORG, Ok(pages.clone())).await;
        (q, w.h.ai_reply(ORG, Ok(&read.to_string()), 10).await)
    });
    assert_eq!(q["query"], "cafe.one instagram Pune");
    assert_eq!(
        (
            &r["profile"]["website"],
            &r["profile"]["followers"],
            &r["fromCache"]
        ),
        (&json!(""), &json!(""), &json!(false))
    );
    let kept =
        w.h.records
            .db
            .collection::<Document>(LOOKUPS)
            .count_documents(doc! { "orgId": ORG })
            .await
            .unwrap();
    assert_eq!(kept, 1);

    // No page about it: said plainly, and not kept.
    let none = json!({ "network": "x", "username": "nobody_here" });
    let (r, _) = tokio::join!(
        w.ok(&w.member, Method::POST, PATH, Some(none)),
        w.h.lookup_reply(ORG, Ok(json!({ "items": [] })))
    );
    assert_eq!(r["status"], "not-found");
    let (s, _) = {
        let broken = json!({ "network": "x", "username": "down_now" });
        let (r, _) = tokio::join!(
            w.call(&w.member, Method::POST, PATH, Some(broken)),
            w.h.lookup_reply(ORG, Err((429, "The quota is used up.")))
        );
        r
    };
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    let kept =
        w.h.records
            .db
            .collection::<Document>(LOOKUPS)
            .count_documents(doc! { "orgId": ORG })
            .await
            .unwrap();
    assert_eq!(kept, 1);

    // An AI client asks the same.
    let mut mcp = w.h.mcp().await;
    let args = json!({ "org": ORG, "network": "instagram", "username": "cafe.one", "reason": "A look at a rival" });
    let r: Value = mcp.call("look_up_public_profile", args).await.unwrap();
    assert_eq!(r["fromCache"], true);
    assert_eq!(profiles::tools().len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn handles_are_read_from_addresses() {
    let hosts = [
        (
            "instagram",
            "https://www.instagram.com/cafe.one/?hl=en",
            Some("cafe.one"),
        ),
        ("facebook", "facebook.com/cafe.one", Some("cafe.one")),
        ("youtube", "https://youtube.com/@cafe_one", Some("cafe_one")),
        (
            "linkedin",
            "https://uk.linkedin.com/company/cafe-one",
            Some("cafe-one"),
        ),
        ("x", "twitter.com/cafe", Some("cafe")),
        ("threads", "@cafe.one", Some("cafe.one")),
        ("x", "https://instagram.com/cafe", None),
        ("x", "https://x.com/", None),
        ("x", "bad handle!", None),
        ("fax", "cafe", None),
    ];
    let w = world_of(true).await;
    w.h.connect_lookups(ORG, &["web"]);
    for (network, typed, want) in hosts {
        let body = json!({ "network": network, "username": typed });
        match want {
            None => {
                w.refused(&w.member, Method::POST, PATH, Some(body), BAD)
                    .await;
            }
            Some(name) => {
                // Nothing is found for any of them; what matters is the handle that was searched for.
                let (r, q) = tokio::join!(
                    w.ok(&w.member, Method::POST, PATH, Some(body)),
                    w.h.lookup_reply(ORG, Ok(json!({ "items": [] })))
                );
                assert_eq!(r["username"], name, "{typed}");
                assert!(q["query"].as_str().unwrap().starts_with(name));
            }
        }
    }
    w.h.drop().await;
}
