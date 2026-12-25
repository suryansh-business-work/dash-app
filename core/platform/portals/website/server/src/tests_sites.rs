//! Sites, content, previews, pictures, search engines, the schedule and the MCP tools, end to end against MongoDB.

use crate::tests::{ADMIN, MEMBER, ORG, World, world};
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode, header};
use axum::response::Response;
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use portal_engine::testing::{McpClient, member_event, org_event, sso};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const MISSING: StatusCode = StatusCode::NOT_FOUND;
const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;

impl World {
    pub async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(&self.member, Method::GET, path, None).await
    }

    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&self.member, Method::POST, path, Some(body))
            .await
    }

    /// Creates a record as the portal's pages do, with every rule.
    pub async fn make(&self, module: &str, values: Value) -> (StatusCode, Value) {
        self.post(&format!("/m/{module}"), json!({ "values": values }))
            .await
    }

    /// Changes some of a record's values the same way.
    pub async fn change(&self, module: &str, id: &str, set: Value) -> (StatusCode, Value) {
        let r = self.record(module, id).await;
        let mut values = r["values"].clone();
        for (k, v) in set.as_object().unwrap() {
            values[k] = v.clone();
        }
        let body = json!({ "values": values, "version": r["version"] });
        let path = format!("/m/{module}/{id}");
        self.call(&self.member, Method::PUT, &path, Some(body))
            .await
    }

    pub async fn delete(&self, module: &str, id: &str) -> (StatusCode, Value) {
        let path = format!("/m/{module}/{id}");
        self.call(&self.member, Method::DELETE, &path, None).await
    }

    /// Saves `html` as the draft of a page or component and puts it live.
    pub async fn publish(&self, kind: &str, id: &str, html: &str) {
        let at = format!("/documents/{kind}/{id}");
        let (_, now) = self.get(&at).await;
        let body = json!({ "html": html, "baseUpdatedAt": now["updatedAt"] });
        let draft = format!("{at}/draft");
        let (s, b) = self
            .call(&self.member, Method::PUT, &draft, Some(body))
            .await;
        assert_eq!(s, OK, "{b}");
        let (s, b) = self.post(&format!("{at}/publish"), json!({})).await;
        assert_eq!(s, OK, "{b}");
    }

    pub async fn raw_get(&self, path: &str) -> Response {
        self.h
            .raw(Method::GET, path, Body::empty(), None, None)
            .await
    }

    /// What a preview link made by the API answers to someone without an account.
    async fn open(&self, link: &Value) -> Response {
        let url = link["url"].as_str().unwrap();
        self.raw_get(&url[url.find("/api/").unwrap()..]).await
    }

    /// A site with two pages, a component and the blog.
    pub async fn site(&self) -> Site {
        let site = self
            .seed(
                "sites",
                json!({ "name": "Main", "key": "main", "domains": ["www.acme.com"], "collections": ["blog", "careers", "case-studies"], "blogPath": "/journal" }),
            )
            .await;
        let page = |title: &str, path: &str| json!({ "title": title, "site": site, "path": path, "kind": "page" });
        let home = self.seed("pages", page("Home", "/")).await;
        let about = self.seed("pages", page("About", "/about")).await;
        let offer = json!({ "name": "Offer", "site": site, "key": "offer", "kind": "section" });
        let offer = self.seed("fragments", offer).await;
        Site {
            id: site,
            home,
            about,
            offer,
        }
    }
}

pub struct Site {
    pub id: String,
    pub home: String,
    pub about: String,
    offer: String,
}

pub async fn text_of(res: Response) -> String {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

const OFFER: &str = "<h1>Hi</h1><cms-fragment data-key=\"offer\"></cms-fragment>";

#[tokio::test]
async fn a_domain_belongs_to_one_site_and_a_site_in_use_stays() {
    let w = world().await;
    let s = w.site().await;
    let shop = json!({ "name": "Shop", "key": "shop", "domains": ["https://WWW.acme.com/shop"] });
    let (st, b) = w.make("sites", shop).await;
    assert_eq!(st, REFUSED);
    assert_eq!(
        b["fields"]["domains"],
        "www.acme.com already belongs to the site “Main”."
    );
    let wrong = json!({ "name": "Shop", "key": "shop", "domains": ["not a domain"], "blockedPaths": ["thanks"], "jsonLd": "{",
        "collections": ["blog", "newsroom"], "blogPath": "/news", "newsroomPath": "/news" });
    let (_, b) = w.make("sites", wrong).await;
    for field in ["domains", "blockedPaths", "jsonLd", "newsroomPath"] {
        assert!(b["fields"][field].is_string(), "{field}: {b}");
    }
    let shop = json!({ "name": "Shop", "key": "shop", "domains": ["https://Shop.acme.com/", "shop.acme.com"] });
    let (st, b) = w.make("sites", shop).await;
    assert_eq!(st, CREATED, "{b}");
    assert_eq!(b["values"]["domains"], json!(["shop.acme.com"]));
    let shop = b["id"].as_str().unwrap().to_owned();

    // The header must be a header of the same site.
    let (st, b) = w
        .change("sites", &s.id, json!({ "headerFragment": s.offer }))
        .await;
    assert_eq!(st, REFUSED);
    assert_eq!(
        b["fields"]["headerFragment"],
        "Choose a header of this site."
    );

    let (st, b) = w.delete("sites", &s.id).await;
    assert_eq!(st, REFUSED);
    assert_eq!(
        b["error"],
        "Delete what this site holds first: 2 pages, 1 component."
    );
    // A deleted site gives its domain free, and cannot come back while another one has it.
    assert!(w.delete("sites", &shop).await.0.is_success());
    let again = json!({ "name": "New shop", "key": "shop-2", "domains": ["shop.acme.com"] });
    assert_eq!(w.make("sites", again).await.0, CREATED);
    let (st, b) = w.post(&format!("/m/sites/{shop}/restore"), json!({})).await;
    assert_eq!(st, REFUSED, "{b}");

    let (st, b) = w.get("/sites-overview").await;
    assert_eq!(st, OK);
    assert_eq!(b["sites"][&s.id]["pages"], 2);
    assert_eq!(b["sites"][&s.id]["components"], 1);
    w.publish("pages", &s.home, "<h1>Hi</h1>").await;
    let (_, b) = w.get("/sites-overview").await;
    assert_eq!(b["sites"][&s.id]["published"], 1);
    assert!(b["sites"][&s.id]["lastPublishedAt"].is_string());
    w.h.drop().await;
}

#[tokio::test]
async fn a_component_in_use_keeps_its_key_and_stays() {
    let w = world().await;
    let s = w.site().await;
    w.publish("fragments", &s.offer, "<a>Go</a>").await;
    w.publish("pages", &s.home, OFFER).await;
    let (st, b) = w.get(&format!("/sites/{}/component-uses", s.id)).await;
    assert_eq!(st, OK);
    assert_eq!(
        b["uses"][&s.offer],
        json!([{ "kind": "page", "id": s.home, "title": "Home", "live": true }])
    );
    assert_eq!(w.get("/sites/nothing/component-uses").await.0, MISSING);

    let (st, b) = w.delete("fragments", &s.offer).await;
    assert_eq!(st, REFUSED);
    assert_eq!(
        b["error"],
        "This component is used by the page “Home”. Take it out there first."
    );
    let (st, b) = w
        .change("fragments", &s.offer, json!({ "key": "deal" }))
        .await;
    assert_eq!(st, REFUSED);
    assert!(b["fields"]["key"].is_string(), "{b}");
    let (st, _) = w
        .change("fragments", &s.offer, json!({ "name": "Best offer" }))
        .await;
    assert_eq!(st, OK, "its name may change");

    w.publish("pages", &s.home, "<h1>Hi</h1>").await;
    assert!(w.delete("fragments", &s.offer).await.0.is_success());

    // A page goes live from its design screen, not from its settings.
    let (st, b) = w
        .change("pages", &s.about, json!({ "status": "published" }))
        .await;
    assert_eq!(st, REFUSED);
    assert!(b["fields"]["status"].is_string());
    let (st, b) = w
        .change("pages", &s.home, json!({ "jsonLd": "nope" }))
        .await;
    assert_eq!(st, REFUSED);
    assert_eq!(b["fields"]["jsonLd"], "This is not valid JSON.");
    let (st, _) = w
        .change(
            "pages",
            &s.home,
            json!({ "status": "archived", "hiddenReason": "Out of date" }),
        )
        .await;
    assert_eq!(st, OK);
    w.h.drop().await;
}

#[tokio::test]
async fn versions_are_looked_at_and_restored_live_and_head_code_is_the_admins() {
    let w = world().await;
    let s = w.site().await;
    w.publish("pages", &s.home, "<h1>One</h1>").await;
    w.publish("pages", &s.home, "<h1>Two</h1>").await;
    let at = format!("/documents/pages/{}", s.home);
    let (st, b) = w.get(&format!("{at}/versions/1")).await;
    assert_eq!((st, b["html"].as_str()), (OK, Some("<h1>One</h1>")));
    assert_eq!(b["publishedBy"], MEMBER);
    assert_eq!(w.get(&format!("{at}/versions/9")).await.0, MISSING);
    let (st, b) = w
        .post(&format!("{at}/versions/1/restore?publish=true"), json!({}))
        .await;
    assert_eq!(st, OK, "{b}");
    assert_eq!(b["published"]["version"], 3);
    let (_, page) = w.public(Method::GET, "/sites/main/page?path=/", None).await;
    assert_eq!(page["html"], "<main><h1>One</h1></main>");

    let head = json!({ "headHtml": "<meta name=\"x\" content=\"1\">" });
    let path = format!("{at}/head");
    let (st, _) = w
        .call(&w.member, Method::PUT, &path, Some(head.clone()))
        .await;
    assert_eq!(st, FORBIDDEN);
    let (st, _) = w.call(&w.admin, Method::PUT, &path, Some(head)).await;
    assert_eq!(st, OK);
    let long = json!({ "headHtml": "x".repeat(crate::rules::MAX_CODE + 1) });
    let (st, b) = w.call(&w.admin, Method::PUT, &path, Some(long)).await;
    assert_eq!(st, REFUSED);
    assert!(b["fields"]["headHtml"].is_string());
    let (_, page) = w.public(Method::GET, "/sites/main/page?path=/", None).await;
    assert_eq!(page["headHtml"], "<meta name=\"x\" content=\"1\">");
    assert_eq!(page["seo"]["twitterCard"], "summary");
    let (_, doc) = w.get(&at).await;
    assert_eq!(doc["headHtml"], "<meta name=\"x\" content=\"1\">");
    // A page never designed takes head code too, and opens as before.
    let path = format!("/documents/pages/{}/head", s.about);
    let body = json!({ "headHtml": "<!-- a -->" });
    let (st, _) = w.call(&w.admin, Method::PUT, &path, Some(body)).await;
    assert_eq!(st, OK);
    let (st, doc) = w.get(&format!("/documents/pages/{}", s.about)).await;
    assert_eq!((st, doc["updatedAt"].is_null()), (OK, true));
    w.h.drop().await;
}

#[tokio::test]
async fn a_preview_link_shows_the_draft_until_it_ends() {
    let w = world().await;
    let s = w.site().await;
    w.publish("fragments", &s.offer, "<a>Go</a>").await;
    w.publish("pages", &s.home, OFFER).await;
    let at = format!("/documents/pages/{}", s.home);
    let (_, now) = w.get(&at).await;
    let draft =
        json!({ "html": "<h1>Next</h1>", "css": "h1{}", "baseUpdatedAt": now["updatedAt"] });
    let (st, _) = w
        .call(&w.member, Method::PUT, &format!("{at}/draft"), Some(draft))
        .await;
    assert_eq!(st, OK);

    let links = format!("{at}/previews");
    let (st, b) = w.post(&links, json!({ "hours": 0 })).await;
    assert_eq!(st, REFUSED);
    assert!(b["fields"]["hours"].is_string());
    assert_eq!(w.post(&links, json!({ "version": 7 })).await.0, MISSING);
    let (st, _) = w.post("/documents/posts/x/previews", json!({})).await;
    assert_eq!(st, MISSING);
    let (st, made) = w.post(&links, json!({ "hours": 2 })).await;
    assert_eq!(st, CREATED, "{made}");
    let res = w.open(&made).await;
    assert_eq!(res.status(), OK);
    let h = res.headers().clone();
    let csp = h[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(csp.contains("sandbox allow-scripts") && !csp.contains("allow-same-origin"));
    assert_eq!(h["x-robots-tag"], "noindex, nofollow");
    let html = text_of(res).await;
    assert!(html.contains("<main><h1>Next</h1></main>"), "{html}");
    assert!(html.contains("Preview: the draft of “Home”"));

    // An earlier version, with the component in place; a component alone.
    let (_, old) = w.post(&links, json!({ "version": 1 })).await;
    let html = text_of(w.open(&old).await).await;
    assert!(html.contains("<div data-cms-fragment=\"offer\"><a>Go</a></div>"));
    let part = format!("/documents/fragments/{}/previews", s.offer);
    let (_, alone) = w.post(&part, json!({})).await;
    let html = text_of(w.open(&alone).await).await;
    assert!(html.contains("<main><a>Go</a></main>") && html.contains("“Offer”"));

    let (st, all) = w.get(&links).await;
    assert_eq!(st, OK);
    let items = all["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(items[0]["url"].is_null(), "a link is shown once");
    let stop = format!("/previews/{}/revoke", made["id"].as_str().unwrap());
    assert_eq!(w.post(&stop, json!({})).await.0, OK);
    assert_eq!(w.post(&stop, json!({})).await.0, MISSING);
    let res = w.open(&made).await;
    assert_eq!(res.status(), MISSING);
    assert!(text_of(res).await.contains("no longer works"));

    // Past its time the other one is gone too.
    w.h.records
        .db
        .collection::<mongodb::bson::Document>(crate::store::PREVIEWS)
        .update_many(doc! {}, doc! { "$set": { "expiresAt": 1_i64 } })
        .await
        .unwrap();
    assert_eq!(w.open(&old).await.status(), MISSING);
    assert_eq!(w.get(&links).await.1["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn content_gets_its_address_and_goes_live_on_time() {
    let w = world().await;
    let post = json!({ "title": "Why we moved", "status": "published", "body": "One\n\nTwo & three", "tags": ["Team"] });
    let (st, b) = w.make("posts", post).await;
    assert_eq!(st, CREATED, "{b}");
    assert_eq!(b["values"]["slug"], "why-we-moved");
    assert!(b["values"]["publishDate"].is_string(), "today unless said");
    let first = b["id"].as_str().unwrap().to_owned();
    let script = json!({ "body": "<p onclick=\"x()\">Hi</p>" });
    let (st, b) = w.change("posts", &first, script).await;
    assert_eq!(st, REFUSED);
    assert!(b["fields"]["body"].is_string());

    let at = |t: Value| json!({ "title": "Soon", "status": "scheduled", "publishAt": t });
    let (_, b) = w.make("posts", at(Value::Null)).await;
    assert_eq!(b["fields"]["publishAt"], "Choose when it goes live.");
    let (_, b) = w.make("posts", at(json!("2020-01-01T10:00:00Z"))).await;
    assert_eq!(b["fields"]["publishAt"], "Choose a time in the future.");
    let (st, b) = w.make("posts", at(json!("2099-01-01T10:00:00Z"))).await;
    assert_eq!(st, CREATED, "{b}");
    assert_eq!(b["values"]["publishDate"], "2099-01-01");
    let soon = b["id"].as_str().unwrap().to_owned();

    w.h.run_schedules().await;
    let r = w.record("posts", &soon).await;
    assert_eq!(r["values"]["status"], "scheduled");
    let (_, list) = w.public(Method::GET, "/content/blog", None).await;
    assert_eq!(list["total"], 1, "what is scheduled is not public");
    w.h.records
        .coll("posts")
        .update_one(
            doc! { "_id": &soon },
            doc! { "$set": { "values.publishAt": "2020-01-01T10:00:00.000Z" } },
        )
        .await
        .unwrap();
    crate::content::publish_due(&w.h.records).await.unwrap();
    let r = w.record("posts", &soon).await;
    assert_eq!(r["values"]["status"], "published");
    assert_eq!(r["updatedBy"], MEMBER, "for whoever scheduled it");
    w.h.drop().await;
}

#[tokio::test]
async fn hiding_what_is_public_needs_a_reason_that_is_kept() {
    let w = world().await;
    let post = json!({ "title": "Old news", "status": "published" });
    let (_, b) = w.make("posts", post).await;
    let id = b["id"].as_str().unwrap().to_owned();
    let (st, b) = w.change("posts", &id, json!({ "status": "draft" })).await;
    assert_eq!(st, REFUSED);
    assert_eq!(b["fields"]["hiddenReason"], "Say why it is hidden.");
    let by_hand = json!({ "status": "draft", "hiddenReason": "Out of date", "visibilityLog": "nothing happened" });
    let (st, b) = w.change("posts", &id, by_hand).await;
    assert_eq!(st, OK, "{b}");
    assert_eq!(b["values"]["hiddenReason"], "Out of date");
    let log = b["values"]["visibilityLog"].as_str().unwrap();
    assert!(
        log.contains("hid it: Out of date") && !log.contains("nothing happened"),
        "{log}"
    );
    // Editing a hidden post keeps its reason and its log.
    let (_, b) = w.change("posts", &id, json!({ "excerpt": "Words" })).await;
    assert_eq!(b["values"]["hiddenReason"], "Out of date");
    let (_, b) = w
        .change("posts", &id, json!({ "status": "published" }))
        .await;
    assert_eq!(b["values"]["hiddenReason"].as_str().unwrap_or(""), "");
    let log = b["values"]["visibilityLog"].as_str().unwrap();
    assert_eq!(log.lines().count(), 2);
    assert!(log.contains("showed it again"), "{log}");
    // A page that was never hidden is shown without a line.
    let (_, b) = w
        .make("posts", json!({ "title": "Fresh", "status": "draft" }))
        .await;
    let fresh = b["id"].as_str().unwrap().to_owned();
    let (_, b) = w
        .change("posts", &fresh, json!({ "status": "published" }))
        .await;
    assert_eq!(b["values"]["visibilityLog"].as_str().unwrap_or(""), "");
    w.h.drop().await;
}

#[tokio::test]
async fn the_live_site_reads_published_content() {
    let w = world().await;
    let s = w.site().await;
    for (title, slug, date, tags) in [
        ("Old", "old", "2026-01-01", json!(["Team"])),
        ("New", "new", "2026-05-01", json!([])),
    ] {
        let post = json!({ "title": title, "slug": slug, "status": "published", "publishDate": date, "tags": tags,
            "excerpt": format!("{title} words"), "body": "Hello", "ctaUrl": "https://acme.com", "author": "Asha" });
        w.seed("posts", post).await;
    }
    let draft = json!({ "title": "Draft", "slug": "draft", "status": "draft" });
    w.seed("posts", draft).await;
    let (st, b) = w.public(Method::GET, "/content/blog", None).await;
    assert_eq!((st, b["total"].as_i64()), (OK, Some(2)));
    assert_eq!(b["items"][0]["slug"], "new");
    assert_eq!(b["items"][0]["button"]["label"], "Read more");
    assert!(b["items"][0]["html"].is_null());
    for (query, total) in [
        ("?q=old", 1),
        ("?tag=team", 1),
        ("?category=none", 0),
        ("?pageSize=1&page=9", 2),
    ] {
        let path = format!("/content/blog{query}");
        let (_, b) = w.public(Method::GET, &path, None).await;
        assert_eq!(b["total"], total, "{query}");
    }
    let (_, b) = w
        .public(Method::GET, "/content/blog?pageSize=1&page=2", None)
        .await;
    assert_eq!(b["items"][0]["slug"], "old");
    let (st, b) = w.public(Method::GET, "/content/blog/New", None).await;
    assert_eq!((st, b["html"].as_str()), (OK, Some("<p>Hello</p>")));
    assert_eq!(b["seo"]["description"], "New words");
    for path in [
        "/content/blog/draft",
        "/content/secrets",
        "/content/secrets/x",
    ] {
        assert_eq!(w.public(Method::GET, path, None).await.0, MISSING, "{path}");
    }

    // Solutions come in their order; a category tells two with the same address apart.
    let (audience, name) = w.h.records.offered(ORG, "solutions", "audience")[0].clone();
    for (title, category, order) in [("B", "two", 2), ("A", "one", 1)] {
        let solution = json!({ "title": title, "slug": "start", "category": category, "audience": audience, "status": "published", "sortOrder": order });
        w.seed("solutions", solution).await;
    }
    let (_, b) = w.public(Method::GET, "/content/solutions", None).await;
    assert_eq!(b["items"][0]["title"], "A");
    assert_eq!(b["items"][0]["audienceLabel"], name);
    assert_eq!(b["categories"][0]["count"], 1);
    let (_, b) = w
        .public(Method::GET, "/content/solutions/start?category=two", None)
        .await;
    assert_eq!(b["title"], "B");
    let path = "/content/newsroom?kind=announcement&audience=x";
    let (_, b) = w.public(Method::GET, path, None).await;
    assert_eq!(b["total"], 0);

    // A collection's entries, only when the site publishes it.
    let entry = json!({ "title": "Acme saves time", "site": s.id, "collection": "case-studies", "slug": "acme", "status": "published",
        "customFields": "Client: Acme\nnothing", "body": "<p>Yes</p>" });
    w.seed("entries", entry).await;
    let base = "/sites/main/collections/case-studies";
    let (_, b) = w.public(Method::GET, base, None).await;
    assert_eq!(b["items"][0]["fields"], json!({ "Client": "Acme" }));
    let path = format!("{base}/acme");
    let (_, b) = w.public(Method::GET, &path, None).await;
    assert_eq!(b["html"], "<p>Yes</p>");
    for path in [
        &format!("{base}/none"),
        "/sites/main/collections/newsroom",
        "/sites/other/collections/blog",
    ] {
        assert_eq!(w.public(Method::GET, path, None).await.0, MISSING, "{path}");
    }
    let path = "/api/public/o/nobody/content/blog";
    assert_eq!(w.h.call(Method::GET, path, None, None).await.0, MISSING);
    w.h.drop().await;
}

#[tokio::test]
async fn search_engines_get_what_is_live() {
    let w = world().await;
    let s = w.site().await;
    for id in [&s.home, &s.about] {
        w.publish("pages", id, "<h1>Hi</h1>").await;
    }
    let (st, _) = w
        .change("pages", &s.about, json!({ "noindex": true }))
        .await;
    assert_eq!(st, OK);
    for (title, path, status, canonical) in [
        ("Later", "/later", "draft", Value::Null),
        ("Gone", "/gone", "archived", Value::Null),
        ("Twin", "/twin", "published", json!("https://acme.com/a")),
        ("Not found", "/404", "published", Value::Null),
    ] {
        let page = json!({ "title": title, "site": s.id, "path": path, "kind": "page", "status": status, "canonicalUrl": canonical });
        w.seed("pages", page).await;
    }
    let post = json!({ "title": "Why & how", "slug": "why", "status": "published" });
    w.seed("posts", post).await;
    let kept = json!({ "title": "Kept back", "site": s.id, "collection": "case-studies", "slug": "kept", "status": "published", "noindex": true });
    w.seed("entries", kept).await;
    let job = json!({ "title": "QA", "slug": "qa", "department": "Eng", "summary": "x", "description": "x", "employmentType": "full-time",
        "workMode": "remote", "location": "Pune", "published": true });
    w.seed("jobs", job).await;

    let (st, b) = w.get(&format!("/sites/{}/search-engines", s.id)).await;
    assert_eq!(st, OK, "{b}");
    let column = |list: &str, key: &str| -> Vec<String> {
        let rows = b[list].as_array().unwrap();
        rows.iter()
            .map(|a| a[key].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        column("addresses", "path"),
        ["/", "/careers/qa", "/journal/why"]
    );
    assert_eq!(b["origin"], "https://www.acme.com");
    assert_eq!(
        column("leftOut", "reason"),
        [
            "Hidden from search engines",
            "Archived",
            "Not published",
            "Names another address as the original"
        ]
    );
    assert_eq!(w.get("/sites/nothing/search-engines").await.0, MISSING);

    let sitemap = format!("/api/public/o/{ORG}/sites/main/sitemap.xml");
    let robots = format!("/api/public/o/{ORG}/sites/main/robots.txt");
    let res = w.raw_get(&sitemap).await;
    assert_eq!(
        res.headers()[header::CONTENT_TYPE],
        "application/xml; charset=utf-8"
    );
    let xml = text_of(res).await;
    assert!(xml.contains("<loc>https://www.acme.com/journal/why</loc>"));
    let (st, _) = w
        .change("sites", &s.id, json!({ "blockedPaths": ["/thank-you"] }))
        .await;
    assert_eq!(st, OK);
    assert_eq!(
        text_of(w.raw_get(&robots).await).await,
        "User-agent: *\nAllow: /\nDisallow: /thank-you\n\nSitemap: https://www.acme.com/sitemap.xml\n"
    );

    let (st, _) = w
        .change("sites", &s.id, json!({ "hideFromSearch": true }))
        .await;
    assert_eq!(st, OK);
    let xml = text_of(w.raw_get(&sitemap).await).await;
    assert!(!xml.contains("<loc>"));
    assert_eq!(
        text_of(w.raw_get(&robots).await).await,
        "User-agent: *\nDisallow: /\n"
    );
    let (_, page) = w.public(Method::GET, "/sites/main/page?path=/", None).await;
    assert_eq!(page["seo"]["noindex"], true);
    let (st, _) = w.change("sites", &s.id, json!({ "domains": [] })).await;
    assert_eq!(st, OK);
    assert_eq!(w.raw_get(&sitemap).await.status(), REFUSED);
    w.h.drop().await;
}

#[tokio::test]
async fn a_picture_is_public_while_its_record_is_there() {
    let w = world().await;
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06";
    let upload = format!("/api/o/{ORG}/files?module=images&field=file");
    let (st, file) = w.h.upload(&upload, "hero.png", png, Some(&w.member)).await;
    assert!(st.is_success(), "{file}");
    let file = if file["file"].is_object() {
        file["file"].clone()
    } else {
        file
    };
    let (st, made) = w
        .make("images", json!({ "name": "Hero", "file": file }))
        .await;
    assert_eq!(st, CREATED, "{made}");
    let id = made["id"].as_str().unwrap().to_owned();
    let path = format!("/media/{ORG}/{id}");
    let res = w.raw_get(&path).await;
    assert_eq!(res.status(), OK);
    let h = res.headers().clone();
    assert_eq!(h[header::CONTENT_TYPE], "image/png");
    assert_eq!(h[header::CACHE_CONTROL], "public, max-age=300");
    assert_eq!(h["cross-origin-resource-policy"], "cross-origin");
    let csp = h[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(csp.contains("sandbox"));
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    assert_eq!(&bytes[..], png);
    let known = [("if-none-match", h[header::ETAG].to_str().unwrap())];
    let (st, _) = w.h.call_with(Method::GET, &path, None, None, &known).await;
    assert_eq!(st, StatusCode::NOT_MODIFIED);

    assert!(w.delete("images", &id).await.0.is_success());
    for path in [
        path,
        format!("/media/{ORG}/nope"),
        format!("/media/nobody/{id}"),
        format!("/media/{ORG}/{}", file["id"].as_str().unwrap()),
    ] {
        assert_eq!(w.raw_get(&path).await.status(), MISSING, "{path}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn submissions_go_to_colleagues_and_subscribers_keep_one_form() {
    let w = world().await;
    let ana = json!({ "name": "Ana", "email": "ana@x.com", "formType": "contact" });
    let path = format!("/submissions/{}", w.seed("submissions", ana).await);
    let answer = |values: Value| {
        w.call(
            &w.member,
            Method::PUT,
            &path,
            Some(json!({ "values": values })),
        )
    };
    let (st, b) = answer(json!({ "assignee": "stranger@x.com" })).await;
    assert_eq!(st, REFUSED);
    assert!(b["fields"]["assignee"].is_string());
    let (st, b) = answer(json!({ "assignee": MEMBER.to_uppercase(), "note": "Called back" })).await;
    assert_eq!((st, b["values"]["assignee"].as_str()), (OK, Some(MEMBER)));
    let (st, _) = answer(json!({ "status": "resolved", "assignee": MEMBER })).await;
    assert_eq!(st, OK);

    let (st, b) = w
        .post("/subscribers", json!({ "email": " Ana@X.com" }))
        .await;
    assert_eq!(st, CREATED, "{b}");
    assert_eq!(b["values"]["email"], "ana@x.com");
    let path = format!("/subscribers/{}/status", b["id"].as_str().unwrap());
    let (_, off) = w.post(&path, json!({ "subscribed": false })).await;
    assert!(off["values"]["unsubscribedAt"].is_string());
    let (_, again) = w.post(&path, json!({ "subscribed": false })).await;
    assert_eq!(again["version"], off["version"], "already off");
    let (_, b) = w.post(&path, json!({ "subscribed": true })).await;
    assert!(b["values"]["unsubscribedAt"].is_null());
    let (st, _) = w
        .post("/subscribers", json!({ "email": "ANA@x.com" }))
        .await;
    assert_ne!(st, CREATED, "one address signs up once");
    w.h.drop().await;
}

#[tokio::test]
async fn another_organization_reaches_nothing() {
    let w = world().await;
    let s = w.site().await;
    w.publish("pages", &s.home, "<h1>Hi</h1>").await;
    let home = format!("/documents/pages/{}", s.home);
    let (_, link) = w.post(&format!("{home}/previews"), json!({})).await;
    let id = link["id"].as_str().unwrap();
    w.h.send(org_event("rival", 1, "Rival")).await;
    w.h.send(member_event("rival", "eve@x.com", "owner", &["website"], 1))
        .await;
    let eve = sso("eve@x.com", false);
    for (method, path) in [
        (Method::GET, home.clone()),
        (Method::GET, format!("{home}/versions/1")),
        (Method::GET, format!("{home}/previews")),
        (Method::POST, format!("{home}/publish")),
        (Method::POST, format!("{home}/unpublish")),
        (Method::POST, format!("{home}/versions/1/restore")),
        (Method::POST, format!("/previews/{id}/revoke")),
        (Method::GET, format!("/sites/{}/search-engines", s.id)),
        (Method::GET, format!("/sites/{}/component-uses", s.id)),
    ] {
        let own = format!("/api/o/rival{path}");
        let (st, _) = w.h.call(method.clone(), &own, None, Some(&eve)).await;
        assert_eq!(st, MISSING, "{path} in her own organization");
        let theirs = format!("/api/o/{ORG}{path}");
        let (st, _) = w.h.call(method, &theirs, None, Some(&eve)).await;
        assert!(st == FORBIDDEN || st == MISSING, "{path} in theirs: {st}");
    }
    let token = link["url"].as_str().unwrap().rsplit('/').next().unwrap();
    let path = format!("/api/public/o/rival/preview/{token}");
    assert_eq!(w.raw_get(&path).await.status(), MISSING);
    w.h.drop().await;
}

/// A tool call that must work, as someone who is sure and says why.
pub async fn tool(c: &mut McpClient, name: &str, args: Value) -> Value {
    call(c, name, args)
        .await
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

pub async fn call(c: &mut McpClient, name: &str, mut args: Value) -> Result<Value, String> {
    args["org"] = json!(ORG);
    if args["reason"].is_null() {
        args.as_object_mut().unwrap().remove("reason");
    }
    c.call(name, args).await
}

#[tokio::test]
async fn the_tools_do_what_the_screens_do() {
    let w = world().await;
    let s = w.site().await;
    // Members may use AI apps once the organization allows it.
    let access = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    let kind = "mcp.access.snapshot";
    w.h.send(Envelope::new(kind, "mcp", "platform", "system", 0, access))
        .await;
    let mut ravi = w.h.mcp_as(ORG, MEMBER, true).await;
    let mut boss = w.h.mcp_as(ORG, ADMIN, true).await;
    let page = |extra: Value| {
        let mut v = json!({ "kind": "pages", "id": s.home });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };
    let sure = json!({ "reason": "Asked to", "confirm": true });
    let save = |extra: Value| {
        let mut v = page(sure.clone());
        v["html"] = json!(OFFER);
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };

    let o = tool(&mut ravi, "website_overview", json!({})).await;
    assert_eq!(o["sites"][&s.id]["pages"], 2);
    let script = save(json!({ "js": "alert(1)" }));
    let no = call(&mut ravi, "save_design", script.clone()).await;
    assert!(no.is_err(), "a script is the admins'");
    tool(&mut boss, "save_design", script).await;
    let d = tool(&mut ravi, "get_design", page(json!({}))).await;
    assert_eq!(d["draft"]["js"], "alert(1)");
    let stale = call(&mut ravi, "save_design", save(json!({}))).await;
    assert!(stale.is_err(), "a save must build on the last one");
    let next = save(json!({ "baseUpdatedAt": d["updatedAt"] }));
    tool(&mut ravi, "save_design", next).await;
    let unsure = page(json!({ "reason": "Asked to" }));
    assert!(call(&mut ravi, "publish_design", unsure).await.is_err());
    let p = tool(&mut ravi, "publish_design", page(sure.clone())).await;
    assert_eq!(p["published"]["version"], 1);
    let site = json!({ "site": s.id });
    let uses = tool(&mut ravi, "list_component_uses", site.clone()).await;
    assert_eq!(uses["uses"][&s.offer][0]["title"], "Home");
    let seo = tool(&mut ravi, "site_search_engines", site).await;
    assert_eq!(seo["addresses"][0]["path"], "/");

    let back =
        page(json!({ "version": 1, "publish": true, "reason": "Asked to", "confirm": true }));
    let r = tool(&mut ravi, "restore_design_version", back).await;
    assert_eq!(r["published"]["version"], 2);
    let ask = page(json!({ "reason": "For Asha", "hours": 48 }));
    let link = tool(&mut ravi, "create_preview_link", ask).await;
    assert!(link["url"].as_str().unwrap().contains("/preview/"));
    let links = tool(&mut ravi, "list_preview_links", page(json!({}))).await;
    assert_eq!(links["items"][0]["id"], link["id"]);
    let stop = json!({ "id": link["id"], "reason": "Seen" });
    tool(&mut ravi, "revoke_preview_link", stop).await;
    tool(&mut ravi, "unpublish_design", page(sure)).await;

    let copy = json!({ "page": s.home, "title": "Copy", "path": "/copy", "reason": "Asked to" });
    let made = tool(&mut ravi, "duplicate_page", copy).await;
    assert_eq!(made["page"]["values"]["status"], "draft");
    let mut ids = Vec::new();
    for label in ["One", "Two"] {
        let link =
            json!({ "label": label, "site": s.id, "area": "header", "url": "/", "sortOrder": 0 });
        ids.push(w.seed("nav-items", link).await);
    }
    let order = json!({ "ids": [ids[1], ids[0]], "reason": "Asked to" });
    let done = tool(&mut ravi, "reorder_navigation", order).await;
    assert_eq!(done["changed"], 1);
    w.h.drop().await;
}
