//! The Website API end to end against MongoDB (`TEST_MONGODB_URI`): staff sign in with cookies; the public routes
//! take no sign-in. Records the generic module API would make are seeded through `Records`.

use crate::Website;
use axum::http::{Method, StatusCode};
use portal_engine::records::Actor;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");
pub const ORG: &str = "acme";
pub const ADMIN: &str = "meera@acme.com";
pub const MEMBER: &str = "ravi@acme.com";

pub struct World {
    pub h: Harness,
    pub admin: String,
    pub member: String,
}

impl World {
    pub async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/o/{ORG}{path}"), body, Some(who))
            .await
    }

    pub async fn public(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/public/o/{ORG}{path}"), body, None)
            .await
    }

    pub async fn seed(&self, module: &str, values: Value) -> String {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(ORG, module, &values, None, &Actor::person(ADMIN))
            .await
            .unwrap_or_else(|e| panic!("seed {module}: {} {:?}", e.message, e.extra))
            .id
    }

    pub async fn record(&self, module: &str, id: &str) -> Value {
        let (status, body) = self
            .call(&self.admin, Method::GET, &format!("/m/{module}/{id}"), None)
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }
}

pub async fn world() -> World {
    world_with(false).await
}

/// The same with its events queued, for `Harness::told`.
pub async fn world_with(events: bool) -> World {
    let h = Harness::with_ext(DEFINITION, true, events, Some(Arc::new(Website))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, ADMIN, "admin", &["website"], 1))
        .await;
    h.send(member_event(ORG, MEMBER, "member", &["website"], 1))
        .await;
    World {
        h,
        admin: sso(ADMIN, false),
        member: sso(MEMBER, false),
    }
}

fn job(extra: Value) -> Value {
    let mut v = json!({
        "title": "QA Tester", "department": "Engineering", "summary": "Own quality.", "description": "Test things.",
        "employmentType": "full-time", "workMode": "remote", "location": "Bengaluru", "published": true
    });
    v.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    v
}

#[tokio::test]
async fn careers_jobs_are_checked_addressed_and_counted() {
    let w = world().await;
    let (status, body) = w
        .call(
            &w.member,
            Method::POST,
            "/careers/jobs",
            Some(json!({ "values": {} })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["fields"]["title"], "Job title is required");
    assert_eq!(body["fields"]["workMode"], "Work mode is required");

    let (status, body) = w
        .call(
            &w.member,
            Method::POST,
            "/careers/jobs",
            Some(json!({ "values": job(json!({ "salaryMin": 900, "salaryMax": 100 })) })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["fields"]["salaryMax"],
        "Maximum salary cannot be below the minimum"
    );

    let (status, body) = w
        .call(
            &w.member,
            Method::POST,
            "/careers/jobs",
            Some(json!({ "values": job(json!({ "slug": "post" })) })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["fields"]["slug"],
        "Choose a different web address (slug) for this job"
    );

    let (status, body) = w
        .call(
            &w.member,
            Method::POST,
            "/careers/jobs",
            Some(json!({ "values": job(json!({})) })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["job"]["id"].as_str().unwrap().to_owned();
    assert_eq!(body["job"]["values"]["slug"], "qa-tester");

    let closed = w
        .seed(
            "jobs",
            job(json!({ "title": "Designer", "slug": "designer", "applicationsClosed": true })),
        )
        .await;
    let expired = w
        .seed(
            "jobs",
            job(json!({ "title": "Writer", "slug": "writer", "applyBy": "2020-01-01T00:00:00Z" })),
        )
        .await;
    let draft = w
        .seed(
            "jobs",
            job(json!({ "title": "Intern", "slug": "intern", "published": false })),
        )
        .await;
    for (email, status) in [
        ("a@x.co", "new"),
        ("A@X.co", "shortlisted"),
        ("b@x.co", "new"),
    ] {
        w.seed("applications", json!({ "name": "Applicant", "email": email, "job": id, "role": "QA Tester", "status": status })).await;
    }

    let (status, body) = w.call(&w.member, Method::GET, "/careers/jobs", None).await;
    assert_eq!(status, StatusCode::OK);
    let rows = body["rows"].as_array().unwrap();
    let row = |id: &str| rows.iter().find(|r| r["job"]["id"] == id).unwrap().clone();
    assert_eq!(row(&id)["status"], "open");
    assert_eq!(
        (
            row(&id)["applications"].as_u64(),
            row(&id)["applicants"].as_u64(),
            row(&id)["newApplications"].as_u64()
        ),
        (Some(3), Some(2), Some(2))
    );
    assert_eq!(row(&closed)["status"], "closed");
    assert_eq!(row(&expired)["status"], "expired");
    assert_eq!(row(&draft)["status"], "draft");

    // A view never counts as an edit, and a save from the editor keeps the counters.
    let (status, _) = w
        .public(
            Method::POST,
            "/jobs/qa-tester/view",
            Some(json!({ "first": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    w.public(
        Method::POST,
        "/jobs/qa-tester/view",
        Some(json!({ "first": false })),
    )
    .await;
    let saved = w.record("jobs", &id).await;
    assert_eq!(saved["values"]["viewCount"].as_f64(), Some(2.0));
    assert_eq!(saved["values"]["uniqueViewCount"].as_f64(), Some(1.0));
    let (status, body) = w
        .call(&w.member, Method::PUT, &format!("/careers/jobs/{id}"), Some(json!({ "values": job(json!({ "title": "QA Lead", "viewCount": 0 })), "version": saved["version"] })))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["job"]["values"]["slug"], "qa-tester",
        "the address it was shared at stays"
    );
    assert_eq!(body["job"]["values"]["viewCount"].as_f64(), Some(2.0));
    let (status, _) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/careers/jobs/{id}"),
            Some(json!({ "values": job(json!({})), "version": saved["version"] })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    w.h.drop().await;
}

#[tokio::test]
async fn careers_settings_default_then_save() {
    let w = world().await;
    let (status, body) = w
        .call(&w.member, Method::GET, "/careers/settings", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            body["settings"]["countryCode"].as_str(),
            body["settings"]["defaultExpiryDays"].as_i64()
        ),
        (Some("IN"), Some(30))
    );
    assert!(body["record"].is_null());
    let (status, body) = w
        .call(
            &w.member,
            Method::PUT,
            "/careers/settings",
            Some(json!({ "values": { "hrEmail": "hr@acme.com", "defaultExpiryDays": 400 } })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["fields"]["defaultExpiryDays"], "At most 365 days");
    let (status, body) = w
        .call(&w.member, Method::PUT, "/careers/settings", Some(json!({ "values": { "hrEmail": "hr@acme.com", "hrName": "Meera", "requirePhone": true, "defaultExpiryDays": 14 } })))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["settings"]["requirePhone"], true);
    let version = body["record"]["version"].clone();
    let (status, body) = w
        .call(
            &w.member,
            Method::PUT,
            "/careers/settings",
            Some(json!({ "values": { "hrEmail": "people@acme.com" }, "version": version })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (
            body["settings"]["hrEmail"].as_str(),
            body["settings"]["hrName"].as_str()
        ),
        (Some("people@acme.com"), Some("Meera"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_public_site_applies_subscribes_and_writes() {
    let w = world().await;
    let (status, _) =
        w.h.call(Method::GET, "/api/public/o/nobody/jobs", None, None)
            .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    w.seed("career-settings", json!({ "name": "default", "hrEmail": "hr@acme.com", "requirePhone": true, "showApplicantCount": true })).await;
    let open = w
        .seed(
            "jobs",
            job(json!({ "slug": "qa-tester", "salaryMin": 10, "salaryMax": 20 })),
        )
        .await;
    w.seed(
        "jobs",
        job(json!({ "title": "Designer", "slug": "designer", "applicationsClosed": true })),
    )
    .await;

    let (status, body) = w.public(Method::GET, "/jobs", None).await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "closed jobs stay off the list");
    assert!(items[0].get("salaryMin").is_none(), "salary hidden");
    assert_eq!(items[0]["hrEmail"], "hr@acme.com");
    let (status, body) = w.public(Method::GET, "/jobs/designer", None).await;
    assert_eq!(
        (status, body["status"].as_str()),
        (StatusCode::OK, Some("closed"))
    );

    let applicant = json!({ "name": "Asha Rao", "email": "Asha@Example.com", "resumeUrl": "https://cv.example/asha" });
    let (status, body) = w
        .public(
            Method::POST,
            "/jobs/qa-tester/apply",
            Some(applicant.clone()),
        )
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("A phone number is required for this role.")
        )
    );
    let (status, body) = w
        .public(
            Method::POST,
            "/jobs/designer/apply",
            Some(json!({ "name": "Asha", "email": "a@x.co", "phone": "+919876543210" })),
        )
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("Applications for this role are closed.")
        )
    );
    let (status, body) = w
        .public(
            Method::POST,
            "/jobs/qa-tester/apply",
            Some(json!({ "name": "A", "email": "nope" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["fields"]["email"], "Enter a valid email");
    let mut with_phone = applicant.clone();
    with_phone["phone"] = json!("+919876543210");
    let (status, body) = w
        .public(Method::POST, "/jobs/qa-tester/apply", Some(with_phone))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let app = w.record("applications", body["id"].as_str().unwrap()).await;
    assert_eq!(
        (
            app["values"]["job"].as_str(),
            app["values"]["role"].as_str()
        ),
        (Some(open.as_str()), Some("QA Tester"))
    );
    assert_eq!(
        (
            app["values"]["email"].as_str(),
            app["values"]["status"].as_str()
        ),
        (Some("asha@example.com"), Some("new"))
    );
    let (_, body) = w.public(Method::GET, "/jobs/qa-tester", None).await;
    assert_eq!(body["applicantCount"], 1);

    let (status, _) = w
        .public(
            Method::POST,
            "/newsletter",
            Some(json!({ "email": "Fan@Example.com", "source": "website-page" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    w.public(
        Method::POST,
        "/newsletter",
        Some(json!({ "email": "fan@example.com" })),
    )
    .await;
    let (_, page) = w.call(&w.admin, Method::GET, "/m/subscribers", None).await;
    assert_eq!(page["total"], 1, "signing up twice keeps one subscriber");
    assert_eq!(page["items"][0]["values"]["signupSource"], "website-page");
    let (_, body) = w
        .public(
            Method::POST,
            "/newsletter/unsubscribe",
            Some(json!({ "email": "fan@example.com" })),
        )
        .await;
    assert_eq!(body["ok"], true);
    let (_, page) = w.call(&w.admin, Method::GET, "/m/subscribers", None).await;
    assert_eq!(page["items"][0]["values"]["status"], "unsubscribed");
    w.public(
        Method::POST,
        "/newsletter",
        Some(json!({ "email": "fan@example.com" })),
    )
    .await;
    let (_, page) = w.call(&w.admin, Method::GET, "/m/subscribers", None).await;
    assert_eq!(page["items"][0]["values"]["status"], "subscribed");
    assert!(page["items"][0]["values"]["unsubscribedAt"].is_null());

    let (status, body) = w
        .public(Method::POST, "/contact", Some(json!({ "name": "Lee", "email": "lee@x.co", "subject": "Hello", "message": "Hi", "formType": "demo" })))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let s = w.record("submissions", body["id"].as_str().unwrap()).await;
    // Public forms are rate limited per address: five a minute, then 429; another address still gets through.
    let form = json!({ "name": "Bot", "email": "bot@x.co", "subject": "Spam", "message": "Hi", "formType": "demo" });
    let path = format!("/api/public/o/{ORG}/contact");
    let from = |ip: &'static str| {
        let (w, form, path) = (&w, form.clone(), path.clone());
        async move {
            w.h.call_with(Method::POST, &path, Some(form), None, &[("x-real-ip", ip)])
                .await
                .0
        }
    };
    for _ in 0..5 {
        assert_eq!(from("198.51.100.4").await, StatusCode::CREATED);
    }
    assert_eq!(from("198.51.100.4").await, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(from("198.51.100.5").await, StatusCode::CREATED);
    assert_eq!(
        (
            s["values"]["formType"].as_str(),
            s["values"]["status"].as_str()
        ),
        (Some("demo"), Some("new"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn designs_save_publish_restore_and_compose() {
    let w = world().await;
    let site = w
        .seed("sites", json!({ "name": "Main", "key": "main" }))
        .await;
    let header = w
        .seed(
            "fragments",
            json!({ "name": "Header", "site": site, "key": "header", "kind": "header" }),
        )
        .await;
    let cta = w
        .seed(
            "fragments",
            json!({ "name": "CTA", "site": site, "key": "cta", "kind": "section" }),
        )
        .await;
    let page = w
        .seed(
            "pages",
            json!({ "title": "Home", "site": site, "path": "/", "kind": "page" }),
        )
        .await;
    let mut values = w.record("sites", &site).await["values"].clone();
    values["headerFragment"] = json!(header);
    let version = w.record("sites", &site).await["version"].clone();
    let (status, _) = w
        .call(
            &w.admin,
            Method::PUT,
            &format!("/m/sites/{site}"),
            Some(json!({ "values": values, "version": version })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    let save = |kind: &str, id: &str, html: &str, base: Value| {
        (
            format!("/documents/{kind}/{id}/draft"),
            json!({ "blocks": "[]", "html": html, "css": "", "baseUpdatedAt": base }),
        )
    };
    for (kind, id, html) in [
        ("fragments", &header, "<nav>Menu</nav>"),
        ("fragments", &cta, "<a>Go</a>"),
    ] {
        let (path, body) = save(kind, id, html, Value::Null);
        let (status, b) = w.call(&w.member, Method::PUT, &path, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{b}");
        let (status, _) = w
            .call(
                &w.member,
                Method::POST,
                &format!("/documents/{kind}/{id}/publish"),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK);
    }

    let (status, doc) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/documents/pages/{page}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(doc["updatedAt"].is_null());
    assert_eq!(
        doc["components"].as_array().unwrap().len(),
        1,
        "only live sections can be placed"
    );
    assert_eq!(doc["canEditCode"], false);
    let (path, body) = save(
        "pages",
        &page,
        "<h1>Hi</h1><cms-fragment data-key=\"cta\"></cms-fragment>",
        Value::Null,
    );
    let (status, saved) = w.call(&w.member, Method::PUT, &path, Some(body)).await;
    assert_eq!(status, StatusCode::OK);
    let first = saved["updatedAt"].clone();
    let (status, _) = w
        .call(
            &w.member,
            Method::PUT,
            &path,
            Some(json!({ "html": "<h1>Mine</h1>", "baseUpdatedAt": Value::Null })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a save based on nothing after someone saved is stale"
    );
    let (status, _) = w
        .call(
            &w.member,
            Method::PUT,
            &path,
            Some(json!({ "html": "<h1>x</h1>", "js": "alert(1)", "baseUpdatedAt": first })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "only admins change a design's script"
    );

    let (status, body) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/documents/pages/{page}/publish"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (
            body["record"]["values"]["status"].as_str(),
            body["published"]["version"].as_i64()
        ),
        (Some("published"), Some(1))
    );

    let (status, out) = w.public(Method::GET, "/sites/main/page?path=/", None).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["status"], 200);
    assert_eq!(
        out["html"],
        "<header data-cms-site=\"header\"><nav>Menu</nav></header><main><h1>Hi</h1><div data-cms-fragment=\"cta\"><a>Go</a></div></main>"
    );
    let (status, _) = w
        .public(Method::GET, "/sites/main/page?path=/missing", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, now) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/documents/pages/{page}"),
            None,
        )
        .await;
    let (path, body) = save("pages", &page, "<h1>Second</h1>", now["updatedAt"].clone());
    w.call(&w.member, Method::PUT, &path, Some(body)).await;
    w.call(
        &w.member,
        Method::POST,
        &format!("/documents/pages/{page}/publish"),
        None,
    )
    .await;
    let (status, body) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/documents/pages/{page}/versions/1/restore"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body["draft"]["html"]
            .as_str()
            .unwrap()
            .starts_with("<h1>Hi</h1>")
    );
    let (_, doc) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/documents/pages/{page}"),
            None,
        )
        .await;
    assert_eq!(doc["versions"].as_array().unwrap().len(), 2);
    assert_eq!(
        doc["published"]["html"], "<h1>Second</h1>",
        "restoring changes the draft, not the live page"
    );

    let (status, body) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/pages/{page}/duplicate"),
            Some(json!({ "title": "Copy", "path": "/" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, body) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/pages/{page}/duplicate"),
            Some(json!({ "title": "Copy", "path": "/copy" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["page"]["values"]["status"], "draft");
    let copy = body["page"]["id"].as_str().unwrap().to_owned();
    let (_, doc) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/documents/pages/{copy}"),
            None,
        )
        .await;
    assert!(
        doc["draft"]["html"]
            .as_str()
            .unwrap()
            .starts_with("<h1>Hi</h1>")
    );

    let (status, body) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/documents/pages/{page}/unpublish"),
            None,
        )
        .await;
    assert_eq!(
        (status, body["record"]["values"]["status"].as_str()),
        (StatusCode::OK, Some("draft"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn site_design_and_code_need_an_admin_and_keep_revisions() {
    let w = world().await;
    let site = w
        .seed("sites", json!({ "name": "Main", "key": "main" }))
        .await;
    let design = json!({ "tokens": [{ "name": "--color-primary", "value": "#4f46e5", "group": "color" }], "fonts": [], "fontUrls": [], "baseCss": "" });
    let (status, _) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/sites/{site}/design"),
            Some(design.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = w
        .call(
            &w.admin,
            Method::PUT,
            &format!("/sites/{site}/design"),
            Some(json!({ "tokens": [{ "name": "color", "value": "red" }] })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["fields"]["tokens.0.name"],
        "A token is a CSS variable like --color-primary"
    );
    let (status, body) = w
        .call(
            &w.admin,
            Method::PUT,
            &format!("/sites/{site}/design"),
            Some(design),
        )
        .await;
    assert_eq!(
        (status, body["revision"].as_i64()),
        (StatusCode::OK, Some(1))
    );
    let (status, body) = w
        .call(
            &w.admin,
            Method::PUT,
            &format!("/sites/{site}/code"),
            Some(json!({ "css": "body{margin:0}" })),
        )
        .await;
    assert_eq!(
        (status, body["revision"].as_i64()),
        (StatusCode::OK, Some(2))
    );
    let (_, body) = w
        .call(
            &w.admin,
            Method::PUT,
            &format!("/sites/{site}/design"),
            Some(json!({ "tokens": [{ "name": "--color-primary", "value": "red" }] })),
        )
        .await;
    assert_eq!(body["revision"], 3);
    let (status, body) = w
        .call(
            &w.admin,
            Method::POST,
            &format!("/sites/{site}/revisions/1/restore"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (
            body["design"]["tokens"][0]["value"].as_str(),
            body["revision"].as_i64()
        ),
        (Some("#4f46e5"), Some(4))
    );
    let (status, body) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/sites/{site}/design"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["canEdit"], false);
    assert_eq!(body["revisions"][0]["restoredFrom"], 1);
    assert_eq!(
        body["css"],
        ":root{--color-primary:#4f46e5;}\nbody{margin:0}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn navigation_reorders_and_the_site_reads_it_grouped() {
    let w = world().await;
    let site = w
        .seed("sites", json!({ "name": "Main", "key": "main" }))
        .await;
    let a = w.seed("nav-items", json!({ "label": "About", "site": site, "area": "header", "group": "Company", "url": "/about", "sortOrder": 0 })).await;
    let b = w.seed("nav-items", json!({ "label": "Careers", "site": site, "area": "header", "group": "Company", "url": "/careers", "sortOrder": 1 })).await;
    w.seed("nav-items", json!({ "label": "Mail", "site": site, "area": "footer", "url": "mailto:hi@acme.com", "active": false })).await;
    let (status, body) = w
        .call(
            &w.member,
            Method::POST,
            "/navigation/reorder",
            Some(json!({ "ids": [b, a] })),
        )
        .await;
    assert_eq!(
        (status, body["changed"].as_i64()),
        (StatusCode::OK, Some(2))
    );
    let (status, body) = w.public(Method::GET, "/sites/main/navigation", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["header"][0]["group"], "Company");
    assert_eq!(body["header"][0]["links"][0]["label"], "Careers");
    assert_eq!(
        body["footer"].as_array().unwrap().len(),
        0,
        "inactive links stay off the site"
    );
    w.h.drop().await;
}
