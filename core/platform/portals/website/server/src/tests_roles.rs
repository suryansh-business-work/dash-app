//! Who may open which page: a content manager, a careers or support colleague and a viewer are members limited by the
//! owner or an admin (the engine's "Who may do what"); every page of this portal can be given on its own.

use crate::tests::{ADMIN, MEMBER, World, world};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const NO: StatusCode = StatusCode::FORBIDDEN;

impl World {
    async fn limit(&self, limits: Value) -> StatusCode {
        let path = format!("/access/{MEMBER}");
        self.call(&self.admin, Method::PUT, &path, Some(limits))
            .await
            .0
    }

    async fn ravi(&self, method: Method, path: &str) -> StatusCode {
        let body = (method != Method::GET).then(|| json!({}));
        self.call(&self.member, method, path, body).await.0
    }
}

#[tokio::test]
async fn every_page_can_be_given_on_its_own() {
    let w = world().await;
    let (s, all) = w.call(&w.admin, Method::GET, "/access", None).await;
    assert_eq!(s, OK, "{all}");
    let pages: Vec<&str> = all["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    for id in [
        "overview",
        "sites",
        "pages",
        "entries",
        "error-pages",
        "navigation",
        "blog",
        "newsroom",
        "solutions",
        "products",
        "offers",
        "videos",
        "images",
        "careers",
        "applications",
        "career-settings",
        "gigs",
        "freelancers",
        "gig-settings",
        "submissions",
        "newsletter",
        "form-settings",
        "emails",
    ] {
        assert!(pages.contains(&id), "{id} cannot be given: {pages:?}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_content_manager_writes_content_and_nothing_else() {
    let w = world().await;
    let blog = ["blog", "newsroom", "solutions", "products", "images"];
    assert_eq!(w.limit(json!({ "pages": blog })).await, OK);
    let post = json!({ "values": { "title": "Hello", "body": "<p>Hi</p>" } });
    let (s, made) = w
        .call(&w.member, Method::POST, "/m/posts", Some(post))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    for (method, path) in [
        (Method::GET, "/m/posts"),
        (Method::GET, "/m/press-releases"),
    ] {
        assert_eq!(w.ravi(method.clone(), path).await, OK, "{method} {path}");
    }
    for (method, path) in [
        (Method::GET, "/m/sites"),
        (Method::GET, "/m/jobs"),
        (Method::GET, "/m/submissions"),
        (Method::GET, "/sites-overview"),
        (Method::GET, "/careers/jobs"),
        (Method::GET, "/careers/settings"),
        (Method::GET, "/forms/settings"),
        (Method::GET, "/gigs"),
        (Method::GET, "/freelancers"),
        (Method::POST, "/navigation/reorder"),
        (Method::PUT, "/sites/x/code"),
    ] {
        assert_eq!(w.ravi(method.clone(), path).await, NO, "{method} {path}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn careers_and_support_colleagues_open_their_own_pages() {
    let w = world().await;
    let hr = ["careers", "applications", "career-settings"];
    assert_eq!(w.limit(json!({ "pages": hr })).await, OK);
    for path in [
        "/careers/jobs",
        "/careers/applications/totals",
        "/careers/settings",
        "/m/applications",
    ] {
        assert_eq!(w.ravi(Method::GET, path).await, OK, "{path}");
    }
    for path in [
        "/m/posts",
        "/forms/settings",
        "/submissions/x/held",
        "/gigs",
    ] {
        assert_eq!(w.ravi(Method::GET, path).await, NO, "{path}");
    }

    let support = ["submissions", "newsletter", "form-settings"];
    assert_eq!(w.limit(json!({ "pages": support })).await, OK);
    for path in ["/m/submissions", "/m/subscribers", "/forms/settings"] {
        assert_eq!(w.ravi(Method::GET, path).await, OK, "{path}");
    }
    for path in ["/careers/jobs", "/m/posts", "/sites-overview"] {
        assert_eq!(w.ravi(Method::GET, path).await, NO, "{path}");
    }

    let gigs = ["gigs", "freelancers", "gig-settings"];
    assert_eq!(w.limit(json!({ "pages": gigs })).await, OK);
    for path in ["/gigs", "/gig-setup", "/freelancers"] {
        assert_ne!(w.ravi(Method::GET, path).await, NO, "{path}");
    }
    assert_eq!(w.ravi(Method::GET, "/careers/jobs").await, NO);
    w.h.drop().await;
}

#[tokio::test]
async fn a_viewer_reads_every_page_and_changes_nothing() {
    let w = world().await;
    assert_eq!(w.limit(json!({ "readOnly": true })).await, OK);
    for path in ["/m/posts", "/careers/jobs", "/sites-overview", "/gigs"] {
        assert_ne!(w.ravi(Method::GET, path).await, NO, "{path}");
    }
    let post = json!({ "values": { "title": "Hello" } });
    let (s, _) = w
        .call(&w.member, Method::POST, "/m/posts", Some(post))
        .await;
    assert_eq!(s, NO);
    for path in [
        "/careers/jobs",
        "/gigs",
        "/navigation/reorder",
        "/forms/settings",
    ] {
        let method = if path == "/forms/settings" {
            Method::PUT
        } else {
            Method::POST
        };
        assert_eq!(w.ravi(method, path).await, NO, "{path}");
    }
    // Owners and admins are never limited.
    let (s, _) = w
        .call(
            &w.admin,
            Method::PUT,
            &format!("/access/{ADMIN}"),
            Some(json!({ "readOnly": true })),
        )
        .await;
    assert_ne!(s, OK);
    w.h.drop().await;
}
