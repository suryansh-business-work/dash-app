//! Apps in the stores end to end: the status table, the checklist with its fixes, the countries, the listing, the
//! listing files of the repository and App Review. Integrations is played by `asks::serve`.

use crate::Tech;
use crate::apps::App;
use crate::appstores::checklist;
use crate::people_tests::why;
use crate::status_tests::{DELETE, GET, POST, PUT, REFUSED};
use crate::tests::{ORG, World, world_with};
use axum::http::StatusCode;
use mongodb::bson::{Document, doc};
use portal_engine::asks::serve;
use serde_json::{Value, json};

const CLOSED: StatusCode = StatusCode::FORBIDDEN;
const CLASH: StatusCode = StatusCode::CONFLICT;

fn ios_said() -> Value {
    json!({ "store": "app-store", "found": true, "open": { "id": "V2", "version": "1.1.0", "state": "PREPARE_FOR_SUBMISSION" },
        "live": "1.0.0", "build": "none", "ageRating": "set", "privacyUrl": true,
        "contact": { "name": true, "email": true, "phone": false, "demoRequired": true, "demo": false },
        "locales": [{ "locale": "en-US", "name": "Cafe", "description": "Coffee", "keywords": "", "screenshots": 0 }],
        "territories": [{ "id": "IND", "available": true }, { "id": "USA", "available": false }] })
}

fn play_said() -> Value {
    json!({ "store": "play-store", "found": true, "defaultLanguage": "en-US", "contactEmail": "",
        "listings": [{ "locale": "en-US", "title": "Shop", "shortDescription": "", "fullDescription": "All of it" }],
        "images": { "icon": 1, "featureGraphic": 0, "phoneScreenshots": 1 }, "live": "2.0.0",
        "tracks": [{ "track": "production", "releases": [{ "name": "2.0.0", "status": "completed" }] }],
        "countries": ["IN"], "restOfWorld": false })
}

/// Integrations as far as the stores go; it remembers nothing.
fn stores(asked: &Value) -> Result<Value, String> {
    let kind = asked["kind"].as_str().unwrap_or_default();
    match kind {
        "appstore.readiness" => Ok(ios_said()),
        "googleplay.readiness" => Ok(play_said()),
        "appstore.availability-set" => Ok(json!({ "changed": 1, "already": false })),
        "appstore.listing-save" | "googleplay.listing-save" => Ok(json!({ "locales": [] })),
        "appstore.assets-sync" | "googleplay.assets-sync" => {
            Ok(json!({ "languages": 2, "locales": [] }))
        }
        "appstore.review-submit" => Ok(match asked["args"]["version"].as_str() {
            Some("1.1.0") => {
                json!({ "status": "submitted", "steps": [{ "key": "submit", "status": "done", "detail": "" }] })
            }
            Some("1.2.0") => {
                json!({ "status": "waiting", "steps": [{ "key": "build", "status": "waiting", "detail": "processing" }] })
            }
            _ => {
                json!({ "status": "failed", "steps": [{ "key": "contact", "status": "failed", "detail": "no contact" }] })
            }
        }),
        other => Err(format!("not asked: {other}")),
    }
}

async fn world() -> World {
    world_with(Tech::default(), true).await
}

impl World {
    async fn ask(
        &self,
        who: &str,
        method: axum::http::Method,
        path: &str,
        body: Option<Value>,
    ) -> ((StatusCode, Value), Vec<Value>) {
        serve(
            &crate::connect::LINE,
            &self.h,
            ORG,
            self.call(who, method, path, body),
            stores,
        )
        .await
    }

    async fn new_app(&self, platform: &str, identifier: &str) -> String {
        let body = json!({ "name": "Cafe", "platform": platform, "identifier": identifier });
        let (s, v) = self.call(&self.owner, POST, "/apps", Some(body)).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v["app"]["id"].as_str().unwrap().to_owned()
    }
}

fn keys(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "{}:{}",
                c["key"].as_str().unwrap(),
                c["state"].as_str().unwrap()
            )
        })
        .collect()
}

#[tokio::test]
async fn the_checklist_reads_the_store_and_names_each_fix() {
    let w = world().await;
    let ios = w.new_app("ios", "com.acme.cafe").await;
    let ((s, v), asked) = w
        .ask(&w.dev, GET, &format!("/apps/{ios}/store"), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (asked[0]["kind"].as_str(), &asked[0]["args"]),
        (
            Some("appstore.readiness"),
            &json!({ "bundleId": "com.acme.cafe" })
        )
    );
    assert_eq!(v["canManage"], false);
    assert_eq!(
        keys(&v["checklist"]),
        [
            "version:pass",
            "build:stop",
            "listing:stop",
            "screenshots:stop",
            "privacy:pass",
            "age-rating:pass",
            "review-contact:stop",
            "demo-account:stop",
            "countries:warn"
        ]
    );
    let listing = &v["checklist"][2];
    assert_eq!(listing["detail"], "Missing en-US: keywords.");
    assert!(listing["fix"].as_str().unwrap().contains("Store listing"));
    // Kept for a while: the next look asks nobody; Refresh asks again.
    let ((_, again), asked) = w
        .ask(&w.dev, GET, &format!("/apps/{ios}/store"), None)
        .await;
    assert!(asked.is_empty() && again["readAt"] == v["readAt"]);
    let (_, asked) = w
        .ask(
            &w.dev,
            GET,
            &format!("/apps/{ios}/store?refresh=true"),
            None,
        )
        .await;
    assert_eq!(asked.len(), 1);

    // The contact written here is good enough; a custom app and countries that differ are warnings.
    let settings = json!({ "countries": "only", "territories": ["usa", "IND"], "distribution": "custom",
        "contactFirstName": "Asha", "contactLastName": "Rao", "contactEmail": "asha@acme.example", "contactPhone": "+911234567890" });
    let ((s, v), _) = w
        .ask(&w.owner, PUT, &format!("/apps/{ios}/store"), Some(settings))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["settings"]["territories"], json!(["IND", "USA"]));
    let ((_, v), _) = w
        .ask(&w.owner, GET, &format!("/apps/{ios}/store"), None)
        .await;
    let k = keys(&v["checklist"]);
    assert!(
        k.contains(&"review-contact:warn".into())
            && k.contains(&"countries:warn".into())
            && k.contains(&"custom-app:warn".into()),
        "{k:?}"
    );

    // Google Play: the default language, the pictures, the contact email and the countries that cannot be pushed.
    let android = w.new_app("android", "com.acme.shop").await;
    let ((_, v), asked) = w
        .ask(&w.owner, GET, &format!("/apps/{android}/store"), None)
        .await;
    assert_eq!(asked[0]["args"], json!({ "package": "com.acme.shop" }));
    assert_eq!(
        keys(&v["checklist"]),
        [
            "listing:stop",
            "icon:pass",
            "featureGraphic:stop",
            "phoneScreenshots:stop",
            "contact-email:stop",
            "release:pass",
            "countries:warn"
        ]
    );
    assert_eq!(
        v["checklist"][0]["detail"],
        "The en-US listing has no short description."
    );
    let (s, v) = w
        .call(
            &w.owner,
            POST,
            &format!("/apps/{android}/store/availability"),
            None,
        )
        .await;
    assert_eq!(s, CLASH);
    assert!(v["error"].as_str().unwrap().contains("Play Console"), "{v}");
    let only_in = json!({ "countries": "only", "territories": ["IN"] });
    let ((s, _), _) = w
        .ask(
            &w.owner,
            PUT,
            &format!("/apps/{android}/store"),
            Some(only_in),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let ((_, v), _) = w
        .ask(&w.owner, GET, &format!("/apps/{android}/store"), None)
        .await;
    assert_eq!(v["checklist"][6]["state"], "pass");

    // A desktop app is in no store; a store that cannot be asked says why.
    let desk = w.new_app("desktop", "cafe-desktop").await;
    assert_eq!(
        w.call(&w.owner, GET, &format!("/apps/{desk}/store"), None)
            .await
            .0,
        CLASH
    );
    let ((s, v), _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(
            &w.owner,
            GET,
            &format!("/apps/{ios}/store?refresh=true"),
            None,
        ),
        |_| Err("No default Apple App Store connection.".into()),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(keys(&v["checklist"]), ["connection:stop"]);
    assert_eq!(v["error"], "No default Apple App Store connection.");
}

#[tokio::test]
async fn every_app_in_one_table() {
    let w = world().await;
    let ios = w.new_app("ios", "com.acme.cafe").await;
    let android = w.new_app("android", "com.acme.shop").await;
    w.new_app("desktop", "cafe-desktop").await;
    let build = json!({ "version": "1.1.0", "number": 7, "environment": "production" });
    let (s, _) = w
        .call(&w.dev, POST, &format!("/apps/{ios}/builds"), Some(build))
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let ((s, v), asked) = w.ask(&w.dev, GET, "/stores/status", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(asked.len(), 2);
    let rows = v["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "the desktop app is in no store");
    let cafe = rows.iter().find(|r| r["id"] == ios.as_str()).unwrap();
    assert_eq!(
        (
            cafe["store"].as_str(),
            cafe["version"].as_str(),
            cafe["storeState"].as_str()
        ),
        (
            Some("App Store"),
            Some("1.1.0 (7)"),
            Some("PREPARE_FOR_SUBMISSION")
        )
    );
    assert_eq!(cafe["liveVersion"], "1.0.0");
    assert!(cafe["lastSent"].is_null() && cafe["version"].is_string());
    assert_eq!(cafe["blockers"].as_array().unwrap().len(), 5);
    let shop = rows.iter().find(|r| r["id"] == android.as_str()).unwrap();
    assert_eq!(
        (shop["storeState"].as_str(), shop["warnings"].as_u64()),
        (Some("completed"), Some(1))
    );
    assert!(shop["version"].is_null());
    // Kept: the table asks nobody until Refresh.
    let (_, asked) = w.ask(&w.dev, GET, "/stores/status", None).await;
    assert!(asked.is_empty());
    let (_, asked) = w
        .ask(&w.dev, GET, "/stores/status?refresh=true", None)
        .await;
    assert_eq!(asked.len(), 2);
    // Removing an app forgets what its store said.
    assert_eq!(
        w.call(&w.owner, DELETE, &format!("/apps/{ios}"), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let left =
        w.h.records
            .db
            .collection::<Document>(crate::appstores::READS)
            .count_documents(doc! { "app": &ios })
            .await
            .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn store_settings_are_checked() {
    let w = world().await;
    let ios = w.new_app("ios", "com.acme.cafe").await;
    let android = w.new_app("android", "com.acme.shop").await;
    let path = format!("/apps/{ios}/store");
    assert_eq!(w.call(&w.dev, PUT, &path, Some(json!({}))).await.0, CLOSED);
    for (app, body, field) in [
        (&ios, json!({ "countries": "some" }), "countries"),
        (&ios, json!({ "countries": "only" }), "territories"),
        (&ios, json!({ "territories": ["IN"] }), "territories"),
        (&android, json!({ "territories": ["IND"] }), "territories"),
        (&ios, json!({ "distribution": "secret" }), "distribution"),
        (
            &android,
            json!({ "distribution": "custom" }),
            "distribution",
        ),
        (&ios, json!({ "repo": "a/b/c" }), "repo"),
        (&ios, json!({ "path": "../up" }), "path"),
        (&ios, json!({ "ref": "a b" }), "ref"),
        (
            &ios,
            json!({ "contactFirstName": "Asha" }),
            "contactLastName",
        ),
        (
            &ios,
            json!({ "contactFirstName": "A", "contactLastName": "R", "contactEmail": "nope", "contactPhone": "+911234567890" }),
            "contactEmail",
        ),
        (
            &ios,
            json!({ "contactFirstName": "A", "contactLastName": "R", "contactEmail": "a@b.c", "contactPhone": "12345" }),
            "contactPhone",
        ),
        (
            &ios,
            json!({ "contactFirstName": "A".repeat(101), "contactLastName": "R", "contactEmail": "a@b.c", "contactPhone": "+911234567890" }),
            "contactFirstName",
        ),
    ] {
        let (s, v) = w
            .call(&w.owner, PUT, &format!("/apps/{app}/store"), Some(body))
            .await;
        assert_eq!(
            (s, v["fields"][field].is_string()),
            (REFUSED, true),
            "{field}: {v}"
        );
    }
    let (s, v) = w
        .call(
            &w.owner,
            PUT,
            &path,
            Some(json!({ "repo": "acme/app", "path": "/store/", "ref": "release" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (
            v["settings"]["path"].as_str(),
            v["settings"]["countries"].as_str()
        ),
        (Some("store"), Some("all"))
    );
    let desk = w.new_app("desktop", "cafe-desktop").await;
    assert_eq!(
        w.call(
            &w.owner,
            PUT,
            &format!("/apps/{desk}/store"),
            Some(json!({}))
        )
        .await
        .0,
        CLASH
    );
}

#[tokio::test]
async fn countries_are_pushed_to_the_app_store() {
    let w = world().await;
    let ios = w.new_app("ios", "com.acme.cafe").await;
    w.call(
        &w.owner,
        PUT,
        &format!("/apps/{ios}/store"),
        Some(json!({ "countries": "only", "territories": ["IND"] })),
    )
    .await;
    let push = format!("/apps/{ios}/store/availability");
    assert_eq!(w.call(&w.dev, POST, &push, None).await.0, CLOSED);
    let ((s, v), asked) = w.ask(&w.owner, POST, &push, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        asked[0]["args"],
        json!({ "bundleId": "com.acme.cafe", "all": false, "territories": ["IND"] })
    );
    assert_eq!(
        v["message"],
        "Countries pushed to the App Store (1 changed)"
    );
    let ((_, v), _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(&w.owner, POST, &push, None),
        |_| Ok(json!({ "changed": 0, "already": true })),
    )
    .await;
    assert!(v["message"].as_str().unwrap().contains("had them already"));
}

#[tokio::test]
async fn a_listing_is_written_here_and_pushed() {
    let w = world().await;
    let ios = w.new_app("ios", "com.acme.cafe").await;
    let android = w.new_app("android", "com.acme.shop").await;
    let en = format!("/apps/{ios}/store/listings/en-US");
    let good = json!({ "title": "Cafe", "subtitle": "Coffee", "description": "Order coffee", "keywords": "cafe,coffee",
        "screenshots": ["https://cdn.example/1.png", " "] });
    assert_eq!(w.call(&w.dev, PUT, &en, Some(good.clone())).await.0, CLOSED);
    for (path, body, field) in [
        (en.clone(), json!({ "title": "x".repeat(31) }), "title"),
        (
            en.clone(),
            json!({ "shortDescription": "Short" }),
            "shortDescription",
        ),
        (
            en.clone(),
            json!({ "icon": "https://cdn.example/i.png" }),
            "icon",
        ),
        (
            en.clone(),
            json!({ "screenshots": ["http://cdn.example/1.png"] }),
            "screenshots",
        ),
        (
            en.clone(),
            json!({ "screenshots": vec!["https://cdn.example/1.png"; 11] }),
            "screenshots",
        ),
        (
            format!("/apps/{ios}/store/listings/English"),
            json!({}),
            "locale",
        ),
        (
            format!("/apps/{android}/store/listings/en-US"),
            json!({ "keywords": "a" }),
            "keywords",
        ),
        (
            format!("/apps/{android}/store/listings/en-US"),
            json!({ "featureGraphic": "ftp://x" }),
            "featureGraphic",
        ),
    ] {
        let (s, v) = w.call(&w.owner, PUT, &path, Some(body)).await;
        assert_eq!(
            (s, v["fields"][field].is_string()),
            (REFUSED, true),
            "{field}: {v}"
        );
    }
    // Nothing to push yet; then two languages, read back and pushed with the App Store's names.
    let push = format!("/apps/{ios}/store/listings/push");
    assert_eq!(w.call(&w.owner, POST, &push, None).await.0, CLASH);
    let (s, v) = w.call(&w.owner, PUT, &en, Some(good)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["listing"]["screenshots"],
        json!(["https://cdn.example/1.png"])
    );
    w.call(
        &w.owner,
        PUT,
        &format!("/apps/{ios}/store/listings/de-DE"),
        Some(json!({ "title": "Café" })),
    )
    .await;
    let ((s, v), asked) = w.ask(&w.owner, POST, &push, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["message"], "Store listing pushed (2 languages)");
    let sent = &asked[0]["args"]["locales"];
    assert_eq!(
        (sent[0]["locale"].as_str(), sent[1]["name"].as_str()),
        (Some("de-DE"), Some("Cafe"))
    );
    assert!(sent[0]["screenshots"].is_null() && sent[1]["keywords"] == "cafe,coffee");
    let ((_, v), _) = w
        .ask(&w.dev, GET, &format!("/apps/{ios}/store"), None)
        .await;
    assert!(v["listings"][0]["pushedAt"].is_string(), "{v}");
    // Google Play gets its own names, with the pictures.
    let play = json!({ "title": "Shop", "shortDescription": "Buy", "description": "All", "icon": "https://cdn.example/i.png",
        "featureGraphic": "https://cdn.example/g.png", "screenshots": ["https://cdn.example/1.png"] });
    assert_eq!(
        w.call(
            &w.owner,
            PUT,
            &format!("/apps/{android}/store/listings/en-US"),
            Some(play)
        )
        .await
        .0,
        StatusCode::OK
    );
    let ((_, _), asked) = w
        .ask(
            &w.owner,
            POST,
            &format!("/apps/{android}/store/listings/push"),
            None,
        )
        .await;
    assert_eq!(asked[0]["args"]["locales"][0]["fullDescription"], "All");
    assert_eq!(
        asked[0]["args"]["locales"][0]["featureGraphic"],
        "https://cdn.example/g.png"
    );
    // A language is taken away once.
    let de = format!("/apps/{ios}/store/listings/de-DE");
    assert_eq!(w.call(&w.dev, DELETE, &de, None).await.0, CLOSED);
    assert_eq!(
        w.call(&w.owner, DELETE, &de, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        w.call(&w.owner, DELETE, &de, None).await.0,
        StatusCode::NOT_FOUND
    );
    // At most twelve languages.
    for l in [
        "fr-FR", "es-ES", "it", "ja", "ko", "nl-NL", "pt-BR", "ru", "sv", "tr", "zh-Hans",
    ] {
        w.call(
            &w.owner,
            PUT,
            &format!("/apps/{ios}/store/listings/{l}"),
            Some(json!({})),
        )
        .await;
    }
    let (s, v) = w
        .call(
            &w.owner,
            PUT,
            &format!("/apps/{ios}/store/listings/pl"),
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (s, v["fields"]["locale"].as_str()),
        (REFUSED, Some("Keep at most 12 languages."))
    );
}

#[tokio::test]
async fn listing_files_are_synced_from_the_repository() {
    let w = world().await;
    let ios = w.new_app("ios", "com.acme.cafe").await;
    let sync = format!("/apps/{ios}/store/assets-sync");
    assert_eq!(w.call(&w.dev, POST, &sync, None).await.0, CLOSED);
    let (s, v) = w.call(&w.owner, POST, &sync, None).await;
    assert_eq!((s, v["fields"]["repo"].is_string()), (REFUSED, true));
    w.call(
        &w.owner,
        PUT,
        &format!("/apps/{ios}/store"),
        Some(json!({ "repo": "acme/app" })),
    )
    .await;
    let ((s, v), asked) = w.ask(&w.owner, POST, &sync, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        asked[0]["args"],
        json!({ "bundleId": "com.acme.cafe", "repo": "acme/app", "path": "fastlane", "ref": "main" })
    );
    assert_eq!(
        v["message"],
        "Listing files synced from acme/app (2 languages)"
    );
    let (s, _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(&w.owner, POST, &sync, None),
        |_| Err("No language folder".into()),
    )
    .await;
    assert_eq!(s.0, StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn a_version_goes_to_app_review_with_its_log() {
    let w = world().await;
    let ios = w.new_app("ios", "com.acme.cafe").await;
    let android = w.new_app("android", "com.acme.shop").await;
    let made = |v: &str, env: &str, status: &str| json!({ "version": v, "number": v.replace('.', "").parse::<i64>().unwrap(), "environment": env, "status": status });
    let mut ids = Vec::new();
    for (v, env, status) in [
        ("1.1.0", "production", "built"),
        ("1.2.0", "production", "built"),
        ("1.3.0", "production", "built"),
        ("1.4.0", "staging", "built"),
        ("1.5.0", "production", "failed"),
    ] {
        let (_, b) = w
            .call(
                &w.dev,
                POST,
                &format!("/apps/{ios}/builds"),
                Some(made(v, env, status)),
            )
            .await;
        ids.push(b["build"]["id"].as_str().unwrap().to_owned());
    }
    let review = format!("/apps/{ios}/store/review");
    assert_eq!(
        w.call(&w.dev, POST, &review, Some(json!({ "build": ids[0] })))
            .await
            .0,
        CLOSED
    );
    assert_eq!(
        w.call(
            &w.owner,
            POST,
            &format!("/apps/{android}/store/review"),
            Some(json!({ "build": "x" }))
        )
        .await
        .0,
        CLASH
    );
    for build in ["nope", ids[3].as_str(), ids[4].as_str()] {
        let (s, v) = w
            .call(&w.owner, POST, &review, Some(json!({ "build": build })))
            .await;
        assert_eq!(
            (s, v["fields"]["build"].is_string()),
            (REFUSED, true),
            "{v}"
        );
    }
    w.call(
        &w.owner,
        PUT,
        &format!("/apps/{ios}/store"),
        Some(
            json!({ "contactFirstName": "Asha", "contactLastName": "Rao",
        "contactEmail": "asha@acme.example", "contactPhone": "+911234567890" }),
        ),
    )
    .await;
    let ((s, v), asked) = w
        .ask(&w.owner, POST, &review, Some(json!({ "build": ids[0] })))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(asked[0]["args"]["build"], "110");
    assert_eq!(asked[0]["args"]["contact"]["contactPhone"], "+911234567890");
    assert_eq!(
        (v["review"]["status"].as_str(), v["message"].as_str()),
        (Some("submitted"), Some("1.1.0 (110) sent to App Review"))
    );
    let ((_, v), _) = w
        .ask(&w.owner, POST, &review, Some(json!({ "build": ids[1] })))
        .await;
    assert!(v["message"].as_str().unwrap().contains("waits"));
    let ((_, v), _) = w
        .ask(&w.owner, POST, &review, Some(json!({ "build": ids[2] })))
        .await;
    assert!(v["message"].as_str().unwrap().contains("could not"));
    let (s, log) = w.call(&w.dev, GET, &review, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(log["items"][0]["steps"][0]["detail"], "no contact");
    assert_eq!(log["items"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn the_assistant_does_what_the_pages_do() {
    let w = world().await;
    let ios = w.new_app("ios", "com.acme.cafe").await;
    let mut mcp = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    let (table, _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        mcp.call("store_status", json!({ "org": ORG })),
        stores,
    )
    .await;
    assert_eq!(table.unwrap()["items"][0]["id"], ios.as_str());
    let (one, _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        mcp.call(
            "store_checklist",
            json!({ "org": ORG, "app": ios, "refresh": true }),
        ),
        stores,
    )
    .await;
    assert_eq!(one.unwrap()["checklist"][0]["key"], "version");
    let saved = mcp
        .call(
            "save_store_settings",
            why(json!({ "app": ios, "settings": { "repo": "acme/app" } })),
        )
        .await
        .unwrap();
    assert_eq!(saved["settings"]["repo"], "acme/app");
    let saved = mcp
        .call(
            "save_store_listing",
            why(json!({ "app": ios, "locale": "en-US", "listing": { "title": "Cafe" } })),
        )
        .await
        .unwrap();
    assert_eq!(saved["listing"]["title"], "Cafe");
    for (tool, args) in [
        ("push_store_listing", json!({ "app": ios })),
        ("sync_store_files", json!({ "app": ios })),
        ("push_store_countries", json!({ "app": ios })),
    ] {
        let mut a = why(args);
        a["confirm"] = json!(true);
        let (said, asked) =
            serve(&crate::connect::LINE, &w.h, ORG, mcp.call(tool, a), stores).await;
        assert!(said.is_ok() && asked.len() == 1, "{tool}: {said:?}");
    }
    let (_, b) = w
        .call(
            &w.dev,
            POST,
            &format!("/apps/{ios}/builds"),
            Some(json!({ "version": "1.1.0", "number": 3 })),
        )
        .await;
    let mut a = why(json!({ "app": ios, "build": b["build"]["id"] }));
    a["confirm"] = json!(true);
    let (said, _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        mcp.call("send_to_app_review", a),
        stores,
    )
    .await;
    assert_eq!(said.unwrap()["review"]["status"], "submitted");
}

fn app(platform: &str) -> App {
    App {
        id: "a1".into(),
        name: "Cafe".into(),
        platform: platform.into(),
        identifier: "com.acme.cafe".into(),
        store_url: None,
        minimum: None,
        notice: String::new(),
        store: Document::new(),
    }
}

#[test]
fn checklist_without_a_store_app_or_with_gaps() {
    let ios = app("ios");
    assert_eq!(
        keys(&json!(checklist(&ios, &json!({ "found": false }), ""))),
        ["store-app:stop"]
    );
    assert!(checklist(&app("desktop"), &json!({}), "").is_empty());
    // No open version; age rating not known; everything else in place; every country.
    let said = json!({ "found": true, "open": null, "ageRating": "?", "privacyUrl": false,
        "locales": [{ "locale": "en-US", "name": "Cafe", "description": "d", "keywords": "k", "screenshots": 3 }],
        "territories": [{ "id": "IND", "available": true }] });
    assert_eq!(
        keys(&json!(checklist(&ios, &said, ""))),
        [
            "version:stop",
            "listing:pass",
            "screenshots:pass",
            "privacy:stop",
            "age-rating:unknown",
            "countries:pass"
        ]
    );
    let mut attached = said.clone();
    attached["open"] = json!({ "version": "1.0.0", "state": "PREPARE_FOR_SUBMISSION" });
    attached["build"] = json!("attached");
    attached["ageRating"] = json!("unset");
    attached["locales"] = json!([]);
    attached["contact"] = json!({ "name": true, "email": true, "phone": true });
    attached["territories"] = json!([]);
    assert_eq!(
        keys(&json!(checklist(&ios, &attached, ""))),
        [
            "version:pass",
            "build:pass",
            "listing:stop",
            "screenshots:stop",
            "privacy:stop",
            "age-rating:stop",
            "review-contact:pass",
            "countries:warn"
        ]
    );
    // Google Play with everything, sold everywhere.
    let play = json!({ "found": true, "defaultLanguage": "en-US", "contactEmail": "a@b.c",
        "listings": [{ "locale": "en-US", "title": "T", "shortDescription": "S", "fullDescription": "F" }],
        "images": { "icon": 1, "featureGraphic": 1, "phoneScreenshots": 4 }, "tracks": [], "restOfWorld": true });
    assert_eq!(
        keys(&json!(checklist(&app("android"), &play, ""))),
        [
            "listing:pass",
            "icon:pass",
            "featureGraphic:pass",
            "phoneScreenshots:pass",
            "contact-email:pass",
            "release:warn",
            "countries:pass"
        ]
    );
}
