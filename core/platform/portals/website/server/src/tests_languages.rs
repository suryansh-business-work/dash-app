//! A site in several languages, end to end: its addresses, links and alternate tags, the texts people and the AI
//! translate, and what the settings refuse.

use crate::languages::kept;
use crate::tests::{ORG, World, world, world_with};
use crate::tests_sites::{Site, text_of};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

impl World {
    /// The document a visitor gets at `path`.
    async fn document(&self, path: &str) -> String {
        let at = format!("/api/public/o/{ORG}/sites/main/html?path={path}");
        text_of(self.raw_get(&at).await).await
    }

    async fn open_texts(&self, s: &Site, language: &str, query: &str) -> Value {
        let (st, b) = self
            .get(&format!("/sites/{}/languages/{language}?{query}", s.id))
            .await;
        assert_eq!(st, OK, "{b}");
        b
    }
}

/// The same site in Austrian German, Indian English and Arabic.
async fn abroad(w: &World) -> Site {
    let s = w.site().await;
    let home = "<h1>Welcome &amp; hello</h1><p>We <b>build</b> 24/7</p><a href=\"/about\">About us</a>\
                <a href=\"https://x.co/a\" title=\"Our friends\">Acme</a>";
    w.publish("pages", &s.home, home).await;
    w.publish("pages", &s.about, "<p>Since 1999</p>").await;
    let (st, b) = w
        .change(
            "sites",
            &s.id,
            json!({ "markets": ["de-AT", "en-in", "ar"] }),
        )
        .await;
    assert_eq!(st, OK, "{b}");
    s
}

fn id_of(list: &Value, text: &str) -> String {
    let items = list["items"].as_array().unwrap();
    let found = items.iter().find(|i| i["text"] == text);
    found.unwrap_or_else(|| panic!("{text}: {list}"))["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn a_site_is_shown_in_the_language_its_address_names() {
    let w = world().await;
    let s = abroad(&w).await;
    let look = format!("/sites/{}/languages/look", s.id);
    let (st, b) = w.post(&look, json!({})).await;
    assert_eq!(st, OK, "{b}");
    let of = |b: &Value| {
        let l = b["languages"].as_array().unwrap();
        l.iter()
            .map(|l| l["language"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    // Indian English needs no translation.
    assert_eq!(of(&b), ["de", "ar"]);
    assert_eq!(b["languages"][0]["missing"], b["texts"]);
    assert_eq!(b["markets"][0]["url"], "https://www.acme.com/de-at");
    assert!(b["lookedAt"].is_string());

    let list = w.open_texts(&s, "de", "q=welcome&state=missing").await;
    let id = id_of(&list, "Welcome & hello");
    let save = |id: &str, text: &str| {
        let path = format!("/sites/{}/languages/de/{id}", s.id);
        let body = json!({ "translation": text });
        let w = &w;
        async move { w.call(&w.member, Method::PUT, &path, Some(body)).await }
    };
    let (st, b) = save(&id, " Servus\n <alle> ").await;
    assert_eq!(
        (st, &b["translation"]),
        (OK, &json!("Servus <alle>")),
        "{b}"
    );
    let list = w.open_texts(&s, "de", "state=translated").await;
    assert_eq!(
        (&list["total"], &list["items"][0]["by"]),
        (&json!(1), &json!("ravi@acme.com"))
    );

    let page = w.document("/de-AT").await;
    for part in [
        "<html lang=\"de-AT\" dir=\"ltr\">",
        "<h1>Servus &lt;alle&gt;</h1>",
        // What has no translation stays as it was written.
        "<b>build</b> 24/7",
        "href=\"/de-at/about\"",
        "href=\"https://x.co/a\"",
        "<link rel=\"alternate\" hreflang=\"de-AT\" href=\"https://www.acme.com/de-at\">",
        "<link rel=\"alternate\" hreflang=\"x-default\" href=\"https://www.acme.com/\">",
        "data-market=\"de-at\" aria-current=\"true\">Deutsch (AT)</a>",
        "cms_market=",
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
    assert!(
        w.document("/ar/about")
            .await
            .contains("<html lang=\"ar\" dir=\"rtl\">")
    );
    let page = w.document("/").await;
    assert!(page.contains("<h1>Welcome &amp; hello</h1>") && page.contains("href=\"/about\""));
    let (_, b) = w
        .public(Method::GET, "/sites/main/page?path=/en-in/about", None)
        .await;
    assert_eq!(
        (&b["language"], b["alternates"].as_array().unwrap().len()),
        (&json!("en-IN"), 5)
    );
    let map = w
        .raw_get(&format!("/api/public/o/{ORG}/sites/main/sitemap.xml"))
        .await;
    let map = text_of(map).await;
    assert!(
        map.contains("<loc>https://www.acme.com/de-at/about</loc>"),
        "{map}"
    );
    assert!(map.contains("hreflang=\"en-IN\" href=\"https://www.acme.com/en-in/about\"/>"));
    let gone = w
        .raw_get(&format!(
            "/api/public/o/{ORG}/sites/main/html?path=/de-at/nothing"
        ))
        .await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);

    // Nothing written: the text is shown as it was written again.
    let (_, b) = save(&id, " ").await;
    assert!(b["translation"].is_null(), "{b}");
    assert_eq!(save("nope", "x").await.0, StatusCode::NOT_FOUND);
    assert_eq!(save(&id, &"x".repeat(4001)).await.0, REFUSED);
    let other = format!("/sites/{}/languages/fr", s.id);
    assert_eq!(w.get(&other).await.0, StatusCode::NOT_FOUND);

    let (st, b) = w
        .change("sites", &s.id, json!({ "markets": ["german"] }))
        .await;
    assert_eq!(
        (st, b["fields"]["markets"].is_string()),
        (REFUSED, true),
        "{b}"
    );
    let page = json!({ "title": "Arabic", "site": s.id, "path": "/ar/more", "kind": "page" });
    let (st, b) = w.make("pages", page).await;
    assert_eq!(
        (st, b["fields"]["path"].is_string()),
        (REFUSED, true),
        "{b}"
    );
    w.h.drop().await;
}

/// An answer to a question of up to 25 texts.
fn answer(word: &str) -> String {
    let all: Vec<Value> = (1..=25)
        .map(|n| json!({ "n": n, "text": format!("{word} {n}") }))
        .collect();
    json!({ "translations": all }).to_string()
}

#[tokio::test]
async fn the_ai_translates_what_nobody_wrote() {
    let w = world_with(true).await;
    let s = abroad(&w).await;
    let mut mcp = w.h.mcp().await;
    let site = json!({ "org": ORG, "site": s.id });
    let with = |more: Value| {
        let mut args = site.clone();
        let own = json!({ "reason": "Go abroad.", "confirm": true });
        for part in [own, more] {
            args.as_object_mut()
                .unwrap()
                .extend(part.as_object().unwrap().clone());
        }
        args
    };
    mcp.call("look_for_site_texts", with(json!({})))
        .await
        .unwrap();
    let list = w.open_texts(&s, "de", "").await;
    let own =
        json!({ "language": "de", "text": id_of(&list, "About us"), "translation": "Über uns" });
    mcp.call("save_site_text", with(own)).await.unwrap();

    // It costs credit, so a member asks an admin.
    let path = format!("/sites/{}/languages/translate", s.id);
    let (st, _) = w.post(&path, json!({})).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let go = |body: Value| w.call(&w.admin, Method::POST, &path, Some(body));
    assert_eq!(
        go(json!({ "language": "fr" })).await.0,
        StatusCode::NOT_FOUND
    );
    let (st, b) = go(json!({ "language": "de" })).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(go(json!({})).await.0, StatusCode::BAD_REQUEST);
    let said = answer("Wort");
    let work = async {
        for _ in 0..4 {
            w.h.run_jobs().await;
        }
    };
    futures::join!(work, w.h.ai_reply(ORG, Ok(&said), 100));
    let now = mcp.call("list_site_languages", site.clone()).await.unwrap();
    let de = &now["languages"][0];
    assert_eq!(
        (&de["missing"], &de["byPeople"]),
        (&json!(0), &json!(1)),
        "{now}"
    );
    assert_eq!(now["languages"][1]["translated"], 0);
    let list = mcp
        .call(
            "list_site_texts",
            with(json!({ "language": "de", "q": "wort" })),
        )
        .await
        .unwrap();
    assert_eq!(list["items"][0]["by"], "ai");
    let page = w.document("/de-at").await;
    assert!(
        page.contains(">Über uns</a>") && page.contains("<h1>Wort "),
        "{page}"
    );

    // By itself: only where the site asks for it, and the same texts once.
    let r = &w.h.records;
    let jobs = async || {
        let (_, b) = w.call(&w.admin, Method::GET, "/jobs", None).await;
        b["items"].as_array().unwrap().len()
    };
    kept::due(r).await.unwrap();
    assert_eq!(jobs().await, 1);
    w.change("sites", &s.id, json!({ "autoTranslate": true }))
        .await;
    kept::due(r).await.unwrap();
    assert_eq!(jobs().await, 2);
    futures::join!(
        w.h.run_jobs(),
        w.h.ai_reply(ORG, Err("No model is connected."), 0)
    );
    kept::due(r).await.unwrap();
    assert_eq!(jobs().await, 2);
    // A new text is a new reason.
    w.publish("pages", &s.about, "<p>Since 1999, still here</p>")
        .await;
    kept::due(r).await.unwrap();
    assert_eq!(jobs().await, 3);
    w.h.drop().await;
}
