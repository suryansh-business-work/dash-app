//! Blocks that fill themselves, the pages of collections, whole HTML documents, products, offers, videos, fonts and the
//! history of a site's settings, end to end against MongoDB.

use crate::tests::{ADMIN, MEMBER, ORG, World, world};
use crate::tests_sites::{call, text_of, tool};
use axum::body::Body;
use axum::http::{Method, StatusCode, header};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const MISSING: StatusCode = StatusCode::NOT_FOUND;
const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;

fn tag(kind: &str, options: Value) -> String {
    crate::live::tag(kind, &options)
}

impl World {
    /// What the site answers at an address, as the JSON of its parts.
    pub async fn at(&self, address: &str) -> (StatusCode, Value) {
        let path = format!("/sites/main/page?path={address}");
        self.public(Method::GET, &path, None).await
    }

    async fn html_at(&self, address: &str) -> String {
        let (st, b) = self.at(address).await;
        assert_eq!(st, OK, "{address}: {b}");
        b["html"].as_str().unwrap().to_owned()
    }

    async fn posts(&self) {
        for (title, slug, date, tags) in [
            ("Old news", "old-news", "2026-01-01", json!(["Team"])),
            ("New & shiny", "new-shiny", "2026-05-01", json!([])),
        ] {
            let post = json!({ "title": title, "slug": slug, "status": "published", "publishDate": date, "tags": tags,
                "excerpt": "Some words", "body": "<p>Hello</p>", "author": "Asha", "imageUrl": "https://cdn.acme.com/a.png" });
            self.seed("posts", post).await;
        }
        let draft = json!({ "title": "Secret", "slug": "secret", "status": "draft" });
        self.seed("posts", draft).await;
    }

    async fn role(&self) {
        let values = json!({
            "title": "QA Tester", "slug": "qa-tester", "department": "Engineering", "summary": "Own quality.",
            "description": "Test things.", "employmentType": "full-time", "workMode": "remote", "location": "Pune",
            "published": true, "responsibilities": "Write tests\nFind <bugs>", "experienceMin": 2,
        });
        self.seed("jobs", values).await;
    }
}

#[tokio::test]
async fn blocks_fill_themselves_when_the_page_is_served() {
    let w = world().await;
    let s = w.site().await;
    w.posts().await;
    w.role().await;
    let design = [
        tag("posts", json!({ "source": "blog", "count": 1 })),
        tag("posts", json!({ "tag": "team", "layout": "list", "summary": false, "date": false, "picture": false })),
        tag("posts", json!({ "source": "products", "empty": "No products <yet>" })),
        tag("jobs", json!({ "category": "Engineering" })),
        tag("jobs", json!({ "category": "Sales" })),
        tag("offers", json!({})),
        tag("video", json!({ "url": "https://youtu.be/dQw4w9WgXcQ", "title": "Tour" })),
        tag("video", json!({ "url": "https://evil.example/page" })),
        tag("form", json!({ "form": "contact", "phone": true, "company": true, "button": "Talk to us" })),
        tag("form", json!({ "form": "newsletter", "name": true })),
        tag("form", json!({ "form": "application", "job": "qa-tester" })),
        tag("items", json!({})),
        tag("nothing", json!({})),
    ]
    .join("\n");
    w.publish("pages", &s.home, &design).await;
    let (_, b) = w.at("/").await;
    assert_eq!(b["kind"], "page");
    let html = b["html"].as_str().unwrap();
    for part in [
        "<a href=\"/journal/new-shiny\">New &amp; shiny</a>",
        "1 May 2026 · Asha",
        "cms-cards cms-rows",
        "<a href=\"/journal/old-news\">Old news</a>",
        "No products &lt;yet&gt;",
        "<a href=\"/careers/qa-tester\">QA Tester</a>",
        "Engineering · Pune · Full-time · Remote",
        "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
        "title=\"Tour\"",
        "name=\"company\"",
        "Talk to us</button>",
        "/api/public/o/acme/newsletter\"",
        "/api/public/o/acme/jobs/qa-tester/apply\"",
        "name=\"website\"",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    assert!(!html.contains("cms-live") && !html.contains("evil.example"));
    assert!(!html.contains("Secret"), "a draft stays out");
    assert_eq!(
        html.matches("New &amp; shiny").count(),
        1,
        "one was asked for"
    );
    // Styles and the form's script come along only where they are used.
    assert!(b["css"].as_str().unwrap().contains(".cms-cards{"));
    assert!(b["js"].as_str().unwrap().contains("data-cms-form"));
    w.publish("pages", &s.home, "<h1>Plain</h1>").await;
    let (_, b) = w.at("/").await;
    assert!(!b["css"].as_str().unwrap().contains(".cms-") && b["js"] == "");

    // The designer sees the same before it is published.
    let ask = json!({ "site": s.id, "blocks": [
        { "kind": "posts", "options": { "count": 1 } }, { "kind": "field", "options": { "field": "title" } }, { "kind": "nothing" },
    ] });
    let (st, b) = w.post("/live-blocks", ask).await;
    assert_eq!(st, OK, "{b}");
    assert!(b["blocks"][0].as_str().unwrap().contains("New &amp; shiny"));
    assert_eq!((&b["blocks"][1], &b["blocks"][2]), (&json!(""), &json!("")));
    let many: Vec<Value> = (0..41).map(|_| json!({ "kind": "jobs" })).collect();
    let (st, _) = w.post("/live-blocks", json!({ "blocks": many })).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

#[tokio::test]
async fn a_collection_has_a_list_and_a_page_for_each_item() {
    let w = world().await;
    let s = w.site().await;
    w.posts().await;
    w.role().await;
    // Until a template is designed the standard pages are there.
    let (_, list) = w.at("/journal").await;
    assert_eq!(
        (list["kind"].as_str(), list["title"].as_str()),
        (Some("list"), Some("Blog"))
    );
    let html = list["html"].as_str().unwrap();
    assert!(html.contains("<h1 class=\"cms-title\">Blog</h1>") && html.contains("Old news"));
    let (_, item) = w.at("/journal/new-shiny").await;
    assert_eq!(item["kind"], "item");
    assert_eq!(item["title"], "New & shiny");
    assert_eq!(item["seo"]["description"], "Some words");
    let data: Value = serde_json::from_str(item["seo"]["jsonLd"].as_str().unwrap()).unwrap();
    assert_eq!(
        (&data["@type"], &data["author"]["name"]),
        (&json!("Article"), &json!("Asha"))
    );
    let html = item["html"].as_str().unwrap();
    assert!(
        html.contains("<div class=\"cms-body\"><p>Hello</p></div>"),
        "{html}"
    );
    assert!(html.contains("<a href=\"/journal\">← Blog</a>"));
    for nothing in [
        "/journal/secret",
        "/journal/none",
        "/journal/a/b",
        "/newsletter",
    ] {
        assert_eq!(w.at(nothing).await.0, MISSING, "{nothing}");
    }
    // A job's page says what people ask first and takes an application.
    let (_, job) = w.at("/careers/qa-tester").await;
    let html = job["html"].as_str().unwrap();
    for part in [
        "<dt>Experience</dt><dd>2 years or more</dd>",
        "<li>Find &lt;bugs&gt;</li>",
        "data-cms-form=\"application\"",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    assert!(
        job["seo"]["jsonLd"]
            .as_str()
            .unwrap()
            .contains("JobPosting")
    );

    // The site's own design of the list: one item a page.
    let template = |kind: &str, collection: &str| json!({ "title": "Blog list", "site": s.id, "path": format!("/template-{collection}-{kind}"), "kind": format!("collection-{kind}"), "collection": collection, "status": "draft" });
    let (st, made) = w.make("pages", template("list", "blog")).await;
    assert_eq!(st, CREATED, "{made}");
    let id = made["id"].as_str().unwrap().to_owned();
    let design = format!(
        "<h1>Our journal</h1>{}{}",
        tag("items", json!({ "pageSize": 1 })),
        tag("pager", json!({}))
    );
    w.publish("pages", &id, &design).await;
    let first = w.html_at("/journal").await;
    assert!(first.contains("Our journal") && first.contains("New &amp; shiny"));
    assert!(!first.contains("Old news"));
    assert!(
        first.contains("<a rel=\"next\" href=\"/journal?page=2\">Next</a>"),
        "{first}"
    );
    let second = w.html_at("/journal&page=2").await;
    assert!(second.contains("Old news") && second.contains("rel=\"prev\" href=\"/journal\""));
    assert!(
        w.html_at("/journal&category=none")
            .await
            .contains("Nothing here yet.")
    );
    // Its own address is no page of the site.
    assert_eq!(w.at("/template-blog-list").await.0, MISSING);

    let (st, b) = w.make("pages", template("list", "blog")).await;
    assert_eq!(
        (st, b["fields"]["collection"].is_string()),
        (REFUSED, true),
        "{b}"
    );
    let mut nameless = template("detail", "careers");
    nameless["collection"] = Value::Null;
    let (st, b) = w.make("pages", nameless).await;
    assert_eq!(
        (st, b["fields"]["collection"].is_string()),
        (REFUSED, true),
        "{b}"
    );

    // In the designer a template shows the collection's items, or a made-up one.
    let ask = json!({ "site": s.id, "page": id, "blocks": [{ "kind": "items", "options": { "pageSize": 1 } }, { "kind": "pager" }] });
    let (_, b) = w.post("/live-blocks", ask).await;
    assert!(b["blocks"][0].as_str().unwrap().contains("New &amp; shiny"));
    assert!(b["blocks"][1].as_str().unwrap().contains("Page 1 of 2"));
    let (_, made) = w.make("pages", template("detail", "case-studies")).await;
    let ask = json!({ "site": s.id, "page": made["id"], "blocks": [{ "kind": "field", "options": { "field": "title" } }, { "kind": "field", "options": { "field": "tags" } }] });
    let (_, b) = w.post("/live-blocks", ask).await;
    assert_eq!(
        b["blocks"][0],
        "<h1 class=\"cms-title\">A sample title</h1>"
    );
    assert_eq!(
        b["blocks"][1],
        "<ul class=\"cms-tags\"><li><span>sample</span></li></ul>"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_address_answers_as_a_whole_document() {
    let w = world().await;
    let s = w.site().await;
    w.posts().await;
    w.publish("pages", &s.home, "<h1>Welcome</h1>").await;
    let page = "/api/public/o/acme/sites/main/html?path=";
    let res = w.raw_get(&format!("{page}/")).await;
    assert_eq!(res.status(), OK);
    let policy = res.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(policy.contains("sandbox"), "{policy}");
    assert_eq!(res.headers()["x-robots-tag"], "noindex");
    let html = text_of(res).await;
    assert!(
        html.to_lowercase().starts_with("<!doctype html>") && html.contains("<h1>Welcome</h1>")
    );
    assert!(html.contains("<meta name=\"twitter:card\" content=\"summary\">"));
    let html = text_of(w.raw_get(&format!("{page}/journal/new-shiny")).await).await;
    assert!(
        html.contains("<title>New &amp; shiny</title>") && html.contains("application/ld+json")
    );
    assert_eq!(
        w.raw_get(&format!("{page}/nothing")).await.status(),
        MISSING
    );
    let missing = json!({ "title": "Lost", "site": s.id, "path": "/404", "kind": "page" });
    let id = w.seed("pages", missing).await;
    w.publish("pages", &id, "<h1>Lost?</h1>").await;
    let res = w.raw_get(&format!("{page}/nothing")).await;
    assert_eq!(res.status(), MISSING);
    assert!(text_of(res).await.contains("Lost?"));
    w.h.drop().await;
}

#[tokio::test]
async fn products_offers_and_videos_are_shown_while_they_should() {
    let w = world().await;
    let s = w.site().await;
    let (st, b) = w
        .change(
            "sites",
            &s.id,
            json!({ "collections": ["products"], "productsPath": "/shop" }),
        )
        .await;
    assert_eq!(st, OK, "{b}");
    let product = json!({ "title": "Acme Desk", "status": "published", "price": 4999, "priceNote": "one time", "summary": "A desk.",
        "features": "Fast\n\nQuiet", "body": "<p>Built to last.</p>", "ctaLabel": "Buy", "ctaUrl": "https://acme.com/buy",
        "secondUrl": "https://acme.com/mac", "secondLabel": "For Mac" });
    let (st, b) = w.make("products", product).await;
    assert_eq!(
        (st, b["values"]["slug"].as_str()),
        (CREATED, Some("acme-desk")),
        "{b}"
    );
    let currency = w.h.records.currency(ORG);
    let price = portal_engine::money::money(4999.0, &currency);
    let html = w.html_at("/shop/acme-desk").await;
    for part in [
        price.as_str(),
        "one time",
        "<ul class=\"cms-features\"><li>Fast</li><li>Quiet</li></ul>",
        "<a class=\"button\" href=\"https://acme.com/buy\">Buy</a>",
        "For Mac",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    let (_, b) = w
        .public(Method::GET, "/content/products/acme-desk", None)
        .await;
    assert_eq!(
        (b["price"].as_f64(), b["currency"].as_str()),
        (Some(4999.0), Some(currency.as_str()))
    );

    let wrong = json!({ "title": "Sale", "buttonUrl": "javascript:alert(1)", "startsAt": "2026-06-02T00:00:00.000Z", "endsAt": "2026-06-01T00:00:00.000Z" });
    let (st, b) = w.make("offers", wrong).await;
    assert_eq!(st, REFUSED);
    assert!(
        b["fields"]["buttonUrl"].is_string() && b["fields"]["endsAt"].is_string(),
        "{b}"
    );
    for (title, set) in [
        (
            "Now",
            json!({ "badge": "New", "code": "SAVE10", "buttonUrl": "/pricing", "endsAt": "2099-01-01T00:00:00.000Z" }),
        ),
        ("Over", json!({ "endsAt": "2020-01-01T00:00:00.000Z" })),
        ("Later", json!({ "startsAt": "2099-01-01T00:00:00.000Z" })),
        ("Off", json!({ "active": false })),
        ("Here", json!({ "site": s.id, "sortOrder": 1 })),
    ] {
        let mut v = json!({ "title": title, "active": true });
        v.as_object_mut()
            .unwrap()
            .extend(set.as_object().unwrap().clone());
        let (st, b) = w.make("offers", v).await;
        assert_eq!(st, CREATED, "{b}");
    }
    let names = |b: &Value| -> Vec<String> {
        b["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let (_, b) = w.public(Method::GET, "/offers", None).await;
    assert_eq!(names(&b), ["Now"]);
    let (_, b) = w.public(Method::GET, "/offers?site=main", None).await;
    assert_eq!(names(&b), ["Here", "Now"]);
    let blocks = [
        tag("offers", json!({})),
        tag("videos", json!({ "kind": "reel" })),
        tag("videos", json!({ "topic": "how-to", "summary": false })),
    ];
    w.publish("pages", &s.home, &blocks.concat()).await;
    let html = w.html_at("/").await;
    assert!(
        html.contains("<span class=\"cms-code\">SAVE10</span>")
            && html.contains("href=\"/pricing\"")
    );
    assert!(
        html.contains("Until 1 Jan 2099") && !html.contains("Over"),
        "{html}"
    );
    assert_eq!(html.matches("Nothing here yet.").count(), 2);

    let (st, b) = w.make("videos", json!({ "title": "Page", "kind": "video", "url": "https://acme.com/page", "status": "published" })).await;
    assert_eq!((st, b["fields"]["url"].is_string()), (REFUSED, true), "{b}");
    for v in [
        json!({ "title": "Quick tip", "kind": "reel", "url": "https://youtube.com/shorts/dQw4w9WgXcQ", "status": "published" }),
        json!({ "title": "Set up", "kind": "video", "topic": "how-to", "url": "https://cdn.acme.com/setup.mp4", "posterUrl": "https://cdn.acme.com/p.png", "summary": "Hidden", "status": "published" }),
        json!({ "title": "Unseen", "kind": "video", "url": "https://vimeo.com/123456789", "status": "draft" }),
    ] {
        let (st, b) = w.make("videos", v).await;
        assert_eq!(st, CREATED, "{b}");
    }
    let html = w.html_at("/").await;
    assert!(html.contains("cms-video cms-upright") && html.contains("<h3>Set up</h3>"));
    assert!(html.contains("poster=\"https://cdn.acme.com/p.png\"") && !html.contains("Hidden"));
    assert!(!html.contains("autoplay=1") && !html.contains(" muted"));
    let play = |url: &str| {
        tag(
            "video",
            json!({ "url": url, "autoplay": true, "loop": true }),
        )
    };
    let blocks = [
        play("https://youtu.be/dQw4w9WgXcQ"),
        play("https://vimeo.com/123456789"),
        play("https://cdn.acme.com/setup.mp4"),
    ];
    w.publish("pages", &s.home, &blocks.concat()).await;
    let html = w.html_at("/").await;
    for part in [
        "/dQw4w9WgXcQ?autoplay=1&amp;mute=1&amp;playsinline=1&amp;loop=1&amp;playlist=dQw4w9WgXcQ\"",
        "/123456789?autoplay=1&amp;muted=1&amp;playsinline=1&amp;loop=1\"",
        "preload=\"metadata\" autoplay muted loop>",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    let (_, b) = w.public(Method::GET, "/videos", None).await;
    assert_eq!(b["items"].as_array().unwrap().len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn an_uploaded_video_plays_from_its_own_address() {
    let w = world().await;
    let film = b"\0\0\0\x18ftypisom\0\0 and what is in it";
    let to = format!("/api/o/{ORG}/files?module=videos&field=file");
    let (st, f) = w.h.upload(&to, "tip.mp4", film, Some(&w.member)).await;
    assert!(st.is_success(), "{f}");
    let v = json!({ "title": "Tip", "kind": "reel", "file": f, "status": "published" });
    let (st, made) = w.make("videos", v).await;
    assert_eq!(st, CREATED, "{made}");
    let url = made["values"]["url"].as_str().unwrap().to_owned();
    assert!(url.ends_with(&format!(
        "/media/{ORG}/video/{}.mp4",
        f["id"].as_str().unwrap()
    )));
    let html = crate::live::player(&url);
    assert_eq!(html, Some(crate::live::Player::File(url.clone())));
    let path = &url[url.find("/media/").unwrap()..];
    let res = w.raw_get(path).await;
    assert_eq!(res.status(), OK);
    let h = res.headers();
    assert_eq!(h["content-type"], "video/mp4");
    assert_eq!(h["accept-ranges"], "bytes");
    assert_eq!(h["cross-origin-resource-policy"], "cross-origin");
    let part = [("range", "bytes=4-7")];
    let nothing = Body::empty();
    let (st, some) = w.h.with_headers(Method::GET, path, nothing, &part).await;
    assert_eq!((st, &some[..]), (StatusCode::PARTIAL_CONTENT, &b"ftyp"[..]));

    // Without the file its address plays nothing any more.
    let id = made["id"].as_str().unwrap();
    let change = json!({ "version": made["version"], "values": { "file": null } });
    let to = format!("/api/o/{ORG}/m/videos/{id}");
    let (st, b) =
        w.h.call(Method::PUT, &to, Some(change), Some(&w.member))
            .await;
    assert_eq!((st, b["fields"]["url"].is_string()), (REFUSED, true), "{b}");
    assert!(w.delete("videos", id).await.0.is_success());
    for gone in [path, "/media/acme/video/nope.mp4"] {
        assert_eq!(w.raw_get(gone).await.status(), MISSING, "{gone}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn fonts_of_the_organization_are_public_files() {
    let w = world().await;
    let site = w.site().await;
    let send = |who: &str, bytes: Vec<u8>| {
        let who = who.to_owned();
        let h = &w.h;
        async move {
            let path = "/api/o/acme/fonts?name=Acme%20Sans.woff2";
            h.raw(
                Method::POST,
                path,
                Body::from(bytes),
                Some("font/woff2"),
                Some(&who),
            )
            .await
        }
    };
    let font = b"wOF2 and the rest".to_vec();
    assert_eq!(send(&w.member, font.clone()).await.status(), FORBIDDEN);
    assert_eq!(
        send(&w.admin, b"MZ not a font".to_vec()).await.status(),
        REFUSED
    );
    let mut big = b"wOF2".to_vec();
    big.resize(251 * 1024, 0);
    assert_eq!(send(&w.admin, big).await.status(), REFUSED);
    let res = send(&w.admin, font.clone()).await;
    assert_eq!(res.status(), CREATED);
    let made: Value = serde_json::from_str(&text_of(res).await).unwrap();
    let url = made["url"].as_str().unwrap().to_owned();
    let path = url[url.find("/media/").unwrap()..].to_owned();
    let (_, b) = w.get("/fonts").await;
    assert_eq!(b["fonts"][0]["name"], "Acme Sans.woff2");
    let res = w.raw_get(&path).await;
    assert_eq!(res.headers()[header::CONTENT_TYPE], "font/woff2");
    assert_eq!(res.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
    assert_eq!(text_of(res).await.as_bytes(), font);
    // A site's design can use it.
    let design = json!({ "tokens": [], "fonts": [{ "family": "Acme Sans", "source": "custom", "weights": [400], "italic": false, "role": "body", "fallback": "serif", "url": url }], "fontUrls": [], "baseCss": "" });
    let at = format!("/sites/{}/design", site.id);
    let (st, b) = w.call(&w.admin, Method::PUT, &at, Some(design)).await;
    assert_eq!(st, OK, "{b}");
    let id = format!("/fonts/{}", made["id"].as_str().unwrap());
    assert_eq!(
        w.call(&w.member, Method::DELETE, &id, None).await.0,
        FORBIDDEN
    );
    assert_eq!(w.call(&w.admin, Method::DELETE, &id, None).await.0, OK);
    assert_eq!(w.call(&w.admin, Method::DELETE, &id, None).await.0, MISSING);
    assert_eq!(w.raw_get(&path).await.status(), MISSING);
    w.h.drop().await;
}

#[tokio::test]
async fn settings_have_a_history_and_broken_code_is_refused() {
    let w = world().await;
    let s = w.site().await;
    let history = format!("/sites/{}/settings-history", s.id);
    let (_, b) = w.get(&history).await;
    assert_eq!(b["items"], json!([]));
    w.change("sites", &s.id, json!({ "name": "Acme" })).await;
    w.change("sites", &s.id, json!({ "seoTitle": "Acme, for work" }))
        .await;
    let (_, b) = w.get(&history).await;
    assert_eq!(b["current"]["values"]["seoTitle"], "Acme, for work");
    let items = b["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{b}");
    assert_eq!(
        (&items[0]["values"]["name"], &items[1]["values"]["name"]),
        (&json!("Acme"), &json!("Main"))
    );
    assert!(items[0]["savedAt"].is_string() && items[0]["savedBy"].is_string());

    let code = format!("/sites/{}/code", s.id);
    let save = |css: &str, head: &str| json!({ "headHtml": head, "bodyEndHtml": "", "css": css, "js": "" });
    for (body, field, words) in [
        (save("a{color:red}\nb{", ""), "css", "Line 2"),
        (save("", "<meta>\n\n<script>x()"), "headHtml", "Line 3"),
    ] {
        let (st, b) = w.call(&w.admin, Method::PUT, &code, Some(body)).await;
        assert_eq!(st, REFUSED);
        assert!(b["fields"][field].as_str().unwrap().contains(words), "{b}");
    }
    let draft = format!("/documents/pages/{}/draft", s.home);
    let put = |who: String, body: Value| {
        let (w, draft) = (&w, draft.clone());
        async move { w.call(&who, Method::PUT, &draft, Some(body)).await }
    };
    let (st, b) = put(w.member.clone(), json!({ "html": "<p></p>", "css": "p{" })).await;
    assert_eq!((st, b["fields"]["css"].is_string()), (REFUSED, true), "{b}");
    // HTML that runs is for owners and admins, also when it hides in a block; a member may still save around it.
    let runs = "<img src=x onerror=\"a()\">";
    let (st, _) = put(w.member.clone(), json!({ "html": runs })).await;
    assert_eq!(st, FORBIDDEN);
    let blocks =
        json!([{ "type": "section", "children": [{ "type": "html", "html": runs }] }]).to_string();
    let (st, _) = put(
        w.member.clone(),
        json!({ "html": "<p></p>", "blocks": blocks }),
    )
    .await;
    assert_eq!(st, FORBIDDEN);
    let (st, b) = put(w.admin.clone(), json!({ "html": runs })).await;
    assert_eq!(st, OK, "{b}");
    w.h.drop().await;
}

#[tokio::test]
async fn the_tools_render_pages_and_read_the_rest() {
    let w = world().await;
    let s = w.site().await;
    w.posts().await;
    let access = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    w.h.send(Envelope::new(
        "mcp.access.snapshot",
        "mcp",
        "platform",
        "system",
        0,
        access,
    ))
    .await;
    let mut ravi = w.h.mcp_as(ORG, MEMBER, true).await;
    let mut boss = w.h.mcp_as(ORG, ADMIN, true).await;
    let page = tool(
        &mut ravi,
        "render_page",
        json!({ "site": s.id, "path": "/journal" }),
    )
    .await;
    assert_eq!(page["kind"], "list");
    let none = call(
        &mut ravi,
        "render_page",
        json!({ "site": s.id, "path": "/nothing" }),
    )
    .await;
    assert!(none.is_err());
    let kinds = tool(&mut ravi, "list_live_blocks", json!({})).await;
    assert!(kinds["kinds"]["posts"].is_string());
    w.change("sites", &s.id, json!({ "name": "Acme" })).await;
    let h = tool(&mut ravi, "site_settings_history", json!({ "site": s.id })).await;
    assert_eq!(h["items"][0]["values"]["name"], "Main");
    w.seed("offers", json!({ "title": "Now", "active": true }))
        .await;
    let o = tool(&mut ravi, "running_offers", json!({ "site": s.id })).await;
    assert_eq!(o["offers"][0]["title"], "Now");
    assert_eq!(
        tool(&mut ravi, "running_offers", json!({})).await["offers"][0]["title"],
        "Now"
    );
    assert_eq!(
        tool(&mut ravi, "list_fonts", json!({})).await["fonts"],
        json!([])
    );
    let gone = json!({ "id": "none", "reason": "Old", "confirm": true });
    assert!(call(&mut ravi, "delete_font", gone.clone()).await.is_err());
    assert!(
        call(&mut boss, "delete_font", gone).await.is_err(),
        "there is no such font"
    );
    w.h.drop().await;
}

#[test]
fn code_that_swallows_the_page_is_found_with_its_line() {
    use crate::rules::{css_problem, html_problem};
    for html in [
        "",
        "<p>One",
        "<script>if (a < b) \"<!--\"</script>",
        "<!-- <script> -->",
        "<STYLE>a{}</style>",
        "<script>\"<style>\"</script >",
        "<noscript><style>a{}</style></noscript>",
    ] {
        assert_eq!(html_problem(html), None, "{html}");
    }
    for (html, problem) in [
        (
            "<p>\n<!-- never",
            "Line 2: this comment never ends with -->",
        ),
        ("\n</script>", "Line 2: </script> closes nothing"),
        (
            "<script src=\"a\"",
            "Line 1: the tag <script never ends with >",
        ),
        ("<b>\n\n<style>a{}", "Line 3: <style> is never closed"),
    ] {
        assert_eq!(html_problem(html).as_deref(), Some(problem));
    }
    assert_eq!(css_problem("a{color:red}"), None);
    assert!(css_problem("a{\ncontent:\"x;\n}").is_some());
}

#[tokio::test]
async fn the_plans_of_admin_are_shown_as_it_said_them_last() {
    let w = world().await;
    let s = w.site().await;
    let said = |org: &str, at: &str, name: &str| {
        let plan = json!({ "key": "gold", "name": name, "price": 499, "billing": "monthly" });
        let data = json!({ "org": org, "at": at, "plans": [plan], "benefits": [{ "label": "Help", "cells": { "gold": true } }] });
        Envelope::new(crate::pricing::EVENT, "admin", "", "", 0, data)
    };
    let block = tag(
        "plans",
        json!({ "url": "/contact", "table": true, "empty": "Soon" }),
    );
    w.publish("pages", &s.home, &block).await;
    assert!(
        w.html_at("/")
            .await
            .contains("<p class=\"cms-empty\">Soon</p>")
    );
    for ev in [
        said(ORG, "2026-12-19T10:00:00.5Z", "Gold"),
        said(ORG, "2026-12-19T10:00:00.25Z", "Older"),
        said(ORG, "not a time", "Odd"),
        said("", "2026-12-19T11:00:00Z", "Nobody"),
        said("other", "2026-12-19T11:00:00Z", "Others"),
    ] {
        w.h.send(ev).await;
    }
    let html = w.html_at("/").await;
    assert!(
        html.contains("<h3>Gold</h3>")
            && html.contains("a month")
            && html.contains("href=\"/contact\""),
        "{html}"
    );
    assert!(html.contains("<th scope=\"row\">Help</th><td>Yes</td>"));
    w.h.send(said(ORG, "2026-12-19T10:00:01Z", "Platinum"))
        .await;
    assert!(w.html_at("/").await.contains("<h3>Platinum</h3>"));
    w.h.drop().await;
}

#[tokio::test]
async fn the_social_accounts_of_marketing_are_linked() {
    let w = world().await;
    let s = w.site().await;
    let tell = |org: &str, id: &str, action: &str, values: Value| {
        let data =
            json!({ "id": id, "title": "", "values": values, "changed": [], "source": null });
        let kind = format!("marketing.channels.{action}");
        w.h.send(Envelope::new(&kind, "marketing", org, "", 0, data))
    };
    let account = |network: &str, name: &str, url: &str| json!({ "network": network, "name": name, "profileUrl": url, "active": true });
    let block = tag("social", json!({}));
    w.publish("pages", &s.home, &block).await;
    assert!(!w.html_at("/").await.contains("cms-profiles"));
    let insta = account("instagram", "Acme <1>", "https://instagram.com/acme");
    tell(ORG, "a", "created", insta.clone()).await;
    tell(
        ORG,
        "b",
        "created",
        account("x", "Acme", "https://x.com/acme"),
    )
    .await;
    tell(
        ORG,
        "c",
        "created",
        account("", "Our blog", "https://blog.example/"),
    )
    .await;
    tell(ORG, "", "created", insta.clone()).await;
    tell(
        ORG,
        "d",
        "created",
        account("facebook", "Bad", "javascript:alert(1)"),
    )
    .await;
    tell(
        "other",
        "e",
        "created",
        account("facebook", "Others", "https://facebook.com/o"),
    )
    .await;
    let html = w.html_at("/").await;
    let link = |url: &str, label: &str| {
        format!(
            "<li><a href=\"{url}\" target=\"_blank\" rel=\"me noopener noreferrer\">{label}</a></li>"
        )
    };
    let shown = [
        link("https://instagram.com/acme", "Instagram"),
        link("https://x.com/acme", "X"),
        link("https://blog.example/", "Our blog"),
    ];
    assert!(
        html.contains(&format!(
            "<ul class=\"cms-tags cms-profiles\">{}</ul>",
            shown.concat()
        )),
        "{html}"
    );
    // Two of one network go by their names; one that is off or deleted is gone.
    tell(
        ORG,
        "f",
        "created",
        account("instagram", "Shop", "https://instagram.com/shop"),
    )
    .await;
    let mut off = account("x", "Acme", "https://x.com/acme");
    off["active"] = json!(false);
    tell(ORG, "b", "updated", off).await;
    tell(ORG, "c", "deleted", json!({})).await;
    let html = w.html_at("/").await;
    assert!(
        html.contains(">Instagram: Acme &lt;1&gt;</a>") && html.contains(">Instagram: Shop</a>"),
        "{html}"
    );
    assert!(!html.contains("x.com") && !html.contains("Our blog"));
    w.h.drop().await;
}
