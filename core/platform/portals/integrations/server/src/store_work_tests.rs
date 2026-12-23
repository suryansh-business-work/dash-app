//! Tech's work on its apps in the stores: what App Store Connect and Google Play are asked, the listing files read
//! from the code host, and a version sent to App Review step by step. Against a local stand-in for each.

use crate::app_stores::{Picture, locale_ok, path_ok, work};
use crate::inbound_tests::harness_with;
use crate::mock_tests::{Reply, Seen, answer, conn, mock_live, ok};
use crate::probe_tests::P8;
use crate::routes_tests::add;
use crate::store::{self, Conn};
use crate::{Integrations, requests_in};
use mongodb::bson::doc;
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

type Seen2 = Arc<Mutex<Vec<Seen>>>;

fn png(body: &'static str) -> Reply {
    (200, json!(body), vec![("content-type", "image/png")])
}

fn raw(body: &'static str) -> Reply {
    (200, json!(body), vec![("content-type", "text/plain")])
}

fn apple() -> Conn {
    let mut c = conn(
        "app-store-connect",
        json!({ "key_id": "K1", "issuer_id": "iss" }),
        json!({ "private_key": P8 }),
    );
    c.org = "demo".into();
    c
}

fn play() -> Conn {
    let mut c = conn(
        "google-play",
        json!({ "package_name": "com.acme.app" }),
        json!({ "play_token": "ya29", "play_until": 9_999_999_999_u64 }),
    );
    c.org = "demo".into();
    c
}

/// App Store Connect with one app, an open version 1.1.0 and a live 1.0.0.
fn store() -> Vec<(&'static str, Reply)> {
    vec![
        (
            "/v1/apps",
            ok(json!({ "data": [{ "id": "A1", "attributes": { "name": "Cafe" } }] })),
        ),
        (
            "/v1/apps/A1/appStoreVersions",
            ok(json!({ "data": [
                { "id": "V2", "attributes": { "versionString": "1.1.0", "appStoreState": "PREPARE_FOR_SUBMISSION", "createdDate": "2026-12-01" } },
                { "id": "V1", "attributes": { "versionString": "1.0.0", "appStoreState": "READY_FOR_SALE" } }] })),
        ),
        (
            "/v1/appStoreVersions/V2/appStoreReviewDetail",
            ok(
                json!({ "data": { "id": "R1", "attributes": { "contactFirstName": "Asha", "contactLastName": "Rao",
                "contactEmail": "asha@acme.example", "contactPhone": "" } } }),
            ),
        ),
        (
            "/v1/appStoreVersions/V2/appStoreVersionLocalizations",
            ok(
                json!({ "data": [{ "id": "L1", "attributes": { "locale": "en-US", "description": "Coffee", "keywords": "cafe" } }] }),
            ),
        ),
        (
            "/v1/appStoreVersionLocalizations/L1/appScreenshotSets",
            ok(
                json!({ "data": [{ "id": "S1", "attributes": { "screenshotDisplayType": "APP_IPHONE_67" },
                "relationships": { "appScreenshots": { "data": [{ "id": "P1" }] } } }],
                "included": [{ "id": "P1", "attributes": { "fileName": "old.png", "fileSize": 3 } }] }),
            ),
        ),
        (
            "/v1/apps/A1/appInfos",
            ok(json!({ "data": [{ "id": "I1" }] })),
        ),
        (
            "/v1/appInfos/I1/appInfoLocalizations",
            ok(json!({ "data": [
                { "id": "N1", "attributes": { "locale": "en-US", "name": "Cafe", "subtitle": "", "privacyPolicyUrl": "https://acme.example/privacy" } },
                { "id": "N2", "attributes": { "locale": "fr-FR", "name": "Café" } }] })),
        ),
        (
            "/v1/appInfos/I1/ageRatingDeclaration",
            ok(json!({ "data": { "attributes": { "gambling": null, "violence": "NONE" } } })),
        ),
        (
            "/v1/apps/A1/appAvailabilityV2",
            ok(json!({ "data": { "id": "AV" } })),
        ),
        (
            "/v2/appAvailabilities/AV/territoryAvailabilities",
            ok(json!({ "data": [
                { "id": "T1", "attributes": { "available": true }, "relationships": { "territory": { "data": { "id": "IND" } } } },
                { "id": "T2", "attributes": { "available": false }, "relationships": { "territory": { "data": { "id": "USA" } } } }] })),
        ),
        // What a change writes to.
        ("/v1/appScreenshots/P1", (204, Value::Null, vec![])),
        (
            "/v1/territoryAvailabilities/T1",
            ok(json!({ "data": { "id": "T1" } })),
        ),
        (
            "/v1/territoryAvailabilities/T2",
            ok(json!({ "data": { "id": "T2" } })),
        ),
        (
            "/v1/appStoreVersionLocalizations/L1",
            ok(json!({ "data": { "id": "L1" } })),
        ),
        (
            "/v1/appStoreVersionLocalizations",
            ok(json!({ "data": { "id": "L9" } })),
        ),
        (
            "/v1/appInfoLocalizations/N1",
            ok(json!({ "data": { "id": "N1" } })),
        ),
        (
            "/v1/appInfoLocalizations/N2",
            ok(json!({ "data": { "id": "N2" } })),
        ),
        (
            "/v1/appInfoLocalizations",
            ok(json!({ "data": { "id": "N9" } })),
        ),
    ]
}

async fn world(
    replies: Vec<(&'static str, Reply)>,
) -> (
    Harness,
    Arc<Integrations>,
    Seen2,
    crate::mock_tests::Replies,
) {
    let (ctx, seen, live) = mock_live(replies).await;
    let (h, ext) = harness_with(ctx).await;
    (h, ext, seen, live)
}

fn calls(seen: &Seen2, method: &str) -> Vec<String> {
    seen.lock()
        .unwrap()
        .iter()
        .filter(|s| s.method == method)
        .map(|s| s.path.clone())
        .collect()
}

#[test]
fn only_tech_works_on_the_stores() {
    use crate::ops::{changes, slot_for};
    for kind in requests_in::STORE_WORK {
        assert!(requests_in::allowed("tech", kind), "{kind}");
        assert!(!requests_in::allowed("intel", kind), "{kind}");
    }
    assert!(!requests_in::allowed("tech", "googleplay.availability"));
    assert_eq!(slot_for("appstore.readiness"), Some("app-store"));
    assert_eq!(slot_for("googleplay.readiness"), Some("play-store"));
    assert!(changes("appstore.review-submit") && !changes("appstore.readiness"));
    assert!(locale_ok("en-US") && locale_ok("zh-Hans") && locale_ok("fr"));
    assert!(!locale_ok("review_information") && !locale_ok("EN") && !locale_ok("a-b-c-d"));
    assert!(path_ok("fastlane/metadata") && !path_ok("../x") && !path_ok("/x") && !path_ok("a b"));
    assert!(Picture::new(b"x".to_vec(), true).name.ends_with(".jpg"));
}

#[tokio::test]
async fn the_app_store_says_where_an_app_stands() {
    let (h, ext, seen, live) = world(store()).await;
    let mut c = apple();
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.readiness",
        &json!({ "bundleId": "com.acme.app" }),
    )
    .await
    .unwrap();
    assert_eq!(
        (said["found"].as_bool(), said["name"].as_str()),
        (Some(true), Some("Cafe"))
    );
    assert_eq!(said["open"]["version"], "1.1.0");
    assert_eq!(said["live"], "1.0.0");
    // No build is attached (Apple answers 404); the contact has no phone; the age rating was answered.
    assert_eq!(said["build"], "none");
    assert_eq!(
        (
            said["contact"]["name"].as_bool(),
            said["contact"]["phone"].as_bool()
        ),
        (Some(true), Some(false))
    );
    assert_eq!(said["ageRating"], "set");
    assert_eq!(said["privacyUrl"], true);
    let en = said["locales"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["locale"] == "en-US")
        .unwrap()
        .clone();
    assert_eq!(
        (en["name"].as_str(), en["screenshots"].as_u64()),
        (Some("Cafe"), Some(1))
    );
    assert_eq!(
        said["territories"],
        json!([{ "id": "IND", "available": true }, { "id": "USA", "available": false }])
    );
    assert!(
        calls(&seen, "POST").is_empty() && calls(&seen, "PATCH").is_empty(),
        "reading writes nothing"
    );

    // An app Apple does not know, a bundle ID that is no name, and another provider's connection.
    answer(&live, "/v1/apps", ok(json!({ "data": [] })));
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.readiness",
        &json!({ "bundleId": "com.acme.none" }),
    )
    .await;
    assert_eq!(said.unwrap()["found"], false);
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.readiness",
        &json!({}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("bundle ID"), "{e}");
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.unknown",
        &json!({ "bundleId": "a.b" }),
    )
    .await
    .unwrap_err();
    assert!(e.contains("does not know"), "{e}");
    let e = work(
        &ext,
        &h.records,
        &mut play(),
        "asha",
        "appstore.readiness",
        &json!({ "bundleId": "a.b" }),
    )
    .await
    .unwrap_err();
    assert!(e.contains("app-store-connect"), "{e}");
    let e = work(
        &ext,
        &h.records,
        &mut apple(),
        "asha",
        "googleplay.readiness",
        &json!({}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("google-play"), "{e}");
    // An age rating nobody answered, and no version open for changes.
    answer(
        &live,
        "/v1/apps",
        ok(json!({ "data": [{ "id": "A1", "attributes": { "name": "Cafe" } }] })),
    );
    answer(
        &live,
        "/v1/appInfos/I1/ageRatingDeclaration",
        ok(json!({ "data": { "attributes": { "gambling": null } } })),
    );
    answer(
        &live,
        "/v1/apps/A1/appStoreVersions",
        ok(json!({ "data": [] })),
    );
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.readiness",
        &json!({ "bundleId": "com.acme.app" }),
    )
    .await
    .unwrap();
    assert_eq!(
        (said["ageRating"].as_str(), said["build"].as_str()),
        (Some("unset"), Some("no-version"))
    );
}

#[tokio::test]
async fn countries_are_set_one_territory_at_a_time() {
    let (h, ext, seen, live) = world(store()).await;
    let mut c = apple();
    let go = async |c: &mut Conn, args: Value| {
        work(
            &ext,
            &h.records,
            c,
            "asha",
            "appstore.availability-set",
            &args,
        )
        .await
    };
    let said = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "territories": ["usa"] }),
    )
    .await
    .unwrap();
    assert_eq!(said, json!({ "changed": 2, "already": false }));
    let mut patched = calls(&seen, "PATCH");
    patched.sort();
    assert_eq!(
        patched,
        [
            "/v1/territoryAvailabilities/T1",
            "/v1/territoryAvailabilities/T2"
        ]
    );
    let said = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "territories": ["IND"] }),
    )
    .await
    .unwrap();
    assert_eq!(said, json!({ "changed": 0, "already": true }));
    let e = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "territories": [] }),
    )
    .await
    .unwrap_err();
    assert!(e.contains("at least one country"), "{e}");
    // An app without a record yet gets one with every territory there is.
    answer(
        &live,
        "/v1/apps/A1/appAvailabilityV2",
        (404, json!({ "errors": [{ "detail": "none" }] }), vec![]),
    );
    answer(
        &live,
        "/v1/territories",
        ok(json!({ "data": [{ "id": "IND" }, { "id": "USA" }, { "id": "FRA" }] })),
    );
    answer(
        &live,
        "/v2/appAvailabilities",
        ok(json!({ "data": { "id": "AV2" } })),
    );
    let said = go(&mut c, json!({ "bundleId": "com.acme.app", "all": true }))
        .await
        .unwrap();
    assert_eq!(said, json!({ "changed": 3, "already": false }));
    let made = seen
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|s| s.path == "/v2/appAvailabilities")
        .unwrap()
        .json();
    assert_eq!(made["included"].as_array().unwrap().len(), 3);
    assert_eq!(
        made["data"]["attributes"]["availableInNewTerritories"],
        true
    );
    let said = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "territories": ["IND"] }),
    )
    .await
    .unwrap();
    assert_eq!(said["changed"], 1);
    // An app Apple does not know cannot be sold anywhere.
    answer(&live, "/v1/apps", ok(json!({ "data": [] })));
    let e = go(&mut c, json!({ "bundleId": "com.acme.app", "all": true }))
        .await
        .unwrap_err();
    assert!(e.contains("no app with the bundle ID"), "{e}");
}

fn uploads() -> Vec<(&'static str, Reply)> {
    let mut all = store();
    all.extend([
        ("/shot.png", png("PNGDATA")),
        (
            "/doc.pdf",
            (
                200,
                json!("%PDF"),
                vec![("content-type", "application/pdf")],
            ),
        ),
        (
            "/v1/appStoreVersionLocalizations",
            ok(json!({ "data": { "id": "L2" } })),
        ),
        (
            "/v1/appInfoLocalizations",
            ok(json!({ "data": { "id": "N3" } })),
        ),
        (
            "/v1/appScreenshots/P9",
            ok(json!({ "data": { "id": "P9" } })),
        ),
        (
            "/v1/appScreenshots",
            ok(
                json!({ "data": { "id": "P9", "attributes": { "uploadOperations": [
                { "method": "PUT", "url": "https://upload.example/up1", "offset": 0, "length": 7,
                  "requestHeaders": [{ "name": "Content-Type", "value": "image/png" }] }] } } }),
            ),
        ),
        ("/up1", ok(json!({}))),
    ]);
    all
}

#[tokio::test]
async fn a_listing_is_written_with_its_screenshots() {
    let (h, ext, seen, live) = world(uploads()).await;
    let mut c = apple();
    let args = json!({ "bundleId": "com.acme.app", "locales": [
        { "locale": "en-US", "name": "Cafe Pro", "subtitle": "Coffee", "description": "Order coffee", "keywords": "",
          "screenshots": ["https://cdn.example/shot.png"] },
        { "locale": "de-DE", "name": "Café", "description": "Kaffee" }] });
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.listing-save",
        &args,
    )
    .await
    .unwrap();
    assert_eq!(said["version"], "1.1.0");
    assert_eq!(
        said["locales"][0],
        json!({ "locale": "en-US", "texts": 3, "screenshots": "uploaded" })
    );
    assert_eq!(
        said["locales"][1],
        json!({ "locale": "de-DE", "texts": 2, "screenshots": "kept" })
    );
    let sent: Vec<Seen> = seen.lock().unwrap().clone();
    let find = |m: &str, p: &str| {
        sent.iter()
            .find(|s| s.method == m && s.path == p)
            .cloned()
            .unwrap()
    };
    // An empty text is left as it is; the old screenshot goes and the new one is uploaded to Apple's address.
    assert_eq!(
        find("PATCH", "/v1/appStoreVersionLocalizations/L1").json()["data"]["attributes"],
        json!({ "description": "Order coffee" })
    );
    assert_eq!(
        find("PATCH", "/v1/appInfoLocalizations/N1").json()["data"]["attributes"],
        json!({ "name": "Cafe Pro", "subtitle": "Coffee" })
    );
    assert_eq!(
        find("POST", "/v1/appStoreVersionLocalizations").json()["data"]["attributes"]["locale"],
        "de-DE"
    );
    assert_eq!(
        find("POST", "/v1/appInfoLocalizations").json()["data"]["relationships"]["appInfo"]["data"]
            ["id"],
        "I1"
    );
    find("DELETE", "/v1/appScreenshots/P1");
    let up = find("PUT", "/up1");
    assert_eq!(
        (up.body.as_str(), up.header("content-type")),
        ("PNGDATA", "image/png")
    );
    assert_eq!(
        find("PATCH", "/v1/appScreenshots/P9").json()["data"]["attributes"]["uploaded"],
        true
    );
    let name = find("POST", "/v1/appScreenshots").json()["data"]["attributes"]["fileName"]
        .as_str()
        .unwrap()
        .to_owned();

    // The same picture again is not uploaded twice.
    let set = json!({ "data": [{ "id": "S1", "attributes": { "screenshotDisplayType": "APP_IPHONE_67" },
        "relationships": { "appScreenshots": { "data": [{ "id": "P9" }] } } }],
        "included": [{ "id": "P9", "attributes": { "fileName": name, "fileSize": 7 } }] });
    answer(
        &live,
        "/v1/appStoreVersionLocalizations/L1/appScreenshotSets",
        ok(set),
    );
    let one = json!({ "bundleId": "com.acme.app", "locales": [{ "locale": "en-US", "screenshots": ["https://cdn.example/shot.png"] }] });
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.listing-save",
        &one,
    )
    .await
    .unwrap();
    assert_eq!(said["locales"][0]["screenshots"], "same");
    // A language without a set gets one.
    answer(
        &live,
        "/v1/appStoreVersionLocalizations/L1/appScreenshotSets",
        ok(json!({ "data": [] })),
    );
    answer(
        &live,
        "/v1/appScreenshotSets",
        ok(json!({ "data": { "id": "S2" } })),
    );
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.listing-save",
        &one,
    )
    .await
    .unwrap();
    assert_eq!(said["locales"][0]["screenshots"], "uploaded");

    // What is refused before Apple is asked.
    for (args, why) in [
        (json!({ "locales": [] }), "from 1 to"),
        (
            json!({ "locales": [{ "locale": "english" }] }),
            "not a language",
        ),
        (
            json!({ "locales": [{ "locale": "en-US", "screenshots": ["http://cdn.example/shot.png"] }] }),
            "not an https",
        ),
        (
            json!({ "locales": [{ "locale": "en-US", "screenshots": ["https://cdn.example/doc.pdf"] }] }),
            "not a PNG",
        ),
        (
            json!({ "locales": [{ "locale": "en-US", "screenshots": ["https://cdn.example/gone.png"] }] }),
            "answered 404",
        ),
        (
            json!({ "locales": [{ "locale": "en-US", "screenshots": vec!["https://cdn.example/shot.png"; 11] }] }),
            "at most 10",
        ),
    ] {
        let mut a = args.clone();
        a["bundleId"] = json!("com.acme.app");
        let e = work(
            &ext,
            &h.records,
            &mut c,
            "asha",
            "appstore.listing-save",
            &a,
        )
        .await
        .unwrap_err();
        assert!(e.contains(why), "{why}: {e}");
    }
    // Apple refuses an upload; no version is open for changes.
    answer(&live, "/up1", (500, json!({}), vec![]));
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.listing-save",
        &one,
    )
    .await
    .unwrap_err();
    assert!(e.contains("did not take"), "{e}");
    answer(
        &live,
        "/v1/apps/A1/appStoreVersions",
        ok(json!({ "data": [] })),
    );
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.listing-save",
        &one,
    )
    .await
    .unwrap_err();
    assert!(e.contains("add the next version"), "{e}");
}

#[tokio::test]
async fn a_version_goes_to_app_review_step_by_step() {
    let mut replies = store();
    replies.extend([
        ("/v1/builds", ok(json!({ "data": [{ "id": "B5", "attributes": { "processingState": "PROCESSING" } }] }))),
        ("/v1/appStoreVersions/V2/relationships/build", (204, Value::Null, vec![])),
        ("/v1/appStoreVersions/V3/relationships/build", (204, Value::Null, vec![])),
        ("/v1/appStoreReviewDetails/R1", ok(json!({ "data": { "id": "R1" } }))),
        ("/v1/reviewSubmissions", ok(json!({ "data": { "id": "SUB" } }))),
        ("/v1/reviewSubmissions/SUB/items", ok(json!({ "data": [] }))),
        ("/v1/reviewSubmissionItems", ok(json!({ "data": { "id": "IT" } }))),
        ("/v1/reviewSubmissions/SUB", ok(json!({ "data": { "id": "SUB" } }))),
        ("/v1/appStoreVersions", ok(json!({ "data": { "id": "V3" } }))),
        ("/v1/appStoreReviewDetails", ok(json!({ "data": { "id": "R2" } }))),
    ]);
    let (h, ext, seen, live) = world(replies).await;
    let mut c = apple();
    let contact = json!({ "contactFirstName": "Asha", "contactLastName": "Rao", "contactEmail": "asha@acme.example", "contactPhone": "+911234567890" });
    let go = async |c: &mut Conn, args: Value| {
        work(&ext, &h.records, c, "asha", "appstore.review-submit", &args)
            .await
            .unwrap()
    };
    let keys = |v: &Value| {
        v["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                format!(
                    "{}:{}",
                    s["key"].as_str().unwrap(),
                    s["status"].as_str().unwrap()
                )
            })
            .collect::<Vec<_>>()
    };
    // The build is still processing: the push waits.
    let said = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "version": "1.1.0", "build": "5", "contact": contact }),
    )
    .await;
    assert_eq!(said["status"], "waiting");
    assert_eq!(keys(&said), ["app:done", "version:done", "build:waiting"]);
    // Processed: attached, the missing phone written, a submission made and sent.
    answer(
        &live,
        "/v1/builds",
        ok(json!({ "data": [{ "id": "B5", "attributes": { "processingState": "VALID" } }] })),
    );
    let said = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "version": "1.1.0", "build": "5", "contact": contact }),
    )
    .await;
    assert_eq!(said["status"], "submitted", "{said}");
    assert_eq!(
        keys(&said),
        [
            "app:done",
            "version:done",
            "build:done",
            "contact:done",
            "submission:done",
            "item:done",
            "submit:done"
        ]
    );
    let body = |m: &str, p: &str| {
        let sent: Vec<Seen> = seen.lock().unwrap().clone();
        sent.iter()
            .rev()
            .find(|s| s.method == m && s.path == p)
            .unwrap_or_else(|| panic!("no {m} {p}"))
            .json()
    };
    assert_eq!(
        body("PATCH", "/v1/appStoreVersions/V2/relationships/build")["data"]["id"],
        "B5"
    );
    assert_eq!(
        body("PATCH", "/v1/appStoreReviewDetails/R1")["data"]["attributes"]["contactPhone"],
        "+911234567890"
    );
    assert_eq!(
        body("POST", "/v1/reviewSubmissionItems")["data"]["relationships"]["appStoreVersion"]["data"]
            ["id"],
        "V2"
    );
    assert_eq!(
        body("PATCH", "/v1/reviewSubmissions/SUB")["data"]["attributes"]["submitted"],
        true
    );

    // A new version is made; the open submission and its item are used again; a contact with no record is created.
    answer(
        &live,
        "/v1/reviewSubmissions",
        ok(json!({ "data": [{ "id": "SUB" }] })),
    );
    answer(
        &live,
        "/v1/reviewSubmissions/SUB/items",
        ok(
            json!({ "data": [{ "relationships": { "appStoreVersion": { "data": { "id": "V3" } } } }] }),
        ),
    );
    answer(
        &live,
        "/v1/appStoreVersions/V3/appStoreReviewDetail",
        (404, json!({}), vec![]),
    );
    let said = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "version": "1.2.0", "build": "6", "contact": contact }),
    )
    .await;
    assert_eq!(said["status"], "submitted", "{said}");
    assert_eq!(
        body("POST", "/v1/appStoreVersions")["data"]["attributes"]["versionString"],
        "1.2.0"
    );
    assert_eq!(
        seen.lock()
            .unwrap()
            .iter()
            .filter(|s| s.path == "/v1/reviewSubmissionItems")
            .count(),
        1
    );
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|s| s.method == "POST" && s.path == "/v1/appStoreReviewDetails")
    );

    // What stops it, with the step that stopped.
    let last = |v: &Value| v["steps"].as_array().unwrap().last().unwrap().clone();
    let said = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "version": "1.2.0", "build": "6" }),
    )
    .await;
    assert_eq!(
        (said["status"].as_str(), last(&said)["key"].as_str()),
        (Some("failed"), Some("contact"))
    );
    let said = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "version": "1.0.0", "build": "4" }),
    )
    .await;
    assert!(
        last(&said)["detail"]
            .as_str()
            .unwrap()
            .contains("READY_FOR_SALE"),
        "{said}"
    );
    answer(
        &live,
        "/v1/builds",
        ok(json!({ "data": [{ "id": "B5", "attributes": { "processingState": "INVALID" } }] })),
    );
    let said = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "version": "1.1.0", "build": "5" }),
    )
    .await;
    assert_eq!(last(&said)["key"], "build");
    answer(&live, "/v1/builds", ok(json!({ "data": [] })));
    let said = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "version": "1.1.0", "build": "5" }),
    )
    .await;
    assert_eq!(
        (said["status"].as_str(), last(&said)["status"].as_str()),
        (Some("waiting"), Some("waiting"))
    );
    answer(&live, "/v1/apps", ok(json!({ "data": [] })));
    let said = go(
        &mut c,
        json!({ "bundleId": "com.acme.app", "version": "1.1.0", "build": "5" }),
    )
    .await;
    assert_eq!(keys(&said), ["app:failed"]);
}

/// The code host connection that holds the listing files.
async fn github(h: &Harness) {
    let id = add(
        h,
        "github",
        "Code",
        json!({ "token": "gh-t", "owner": "acme" }),
    )
    .await;
    store::coll(&h.records.db)
        .update_one(
            doc! { "_id": &id },
            doc! { "$set": { "status": "connected" } },
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn listing_files_come_from_the_repository() {
    let dir = |v: Value| ok(v);
    let mut replies = uploads();
    replies.extend([
        ("/repos/acme/app/contents/fastlane/metadata", dir(json!([{ "name": "en-US", "type": "dir" }, { "name": "review_information", "type": "dir" }]))),
        ("/repos/acme/app/contents/fastlane/metadata/en-US", dir(json!([{ "name": "name.txt", "type": "file" }, { "name": "description.txt", "type": "file" }]))),
        ("/repos/acme/app/contents/fastlane/metadata/en-US/name.txt", raw("Cafe\n")),
        ("/repos/acme/app/contents/fastlane/metadata/en-US/description.txt", raw("Order coffee")),
        ("/repos/acme/app/contents/fastlane/screenshots/en-US", dir(json!([{ "name": "1.png", "type": "file" }, { "name": "notes.txt", "type": "file" }]))),
        ("/repos/acme/app/contents/fastlane/screenshots/en-US/1.png", png("PNGDATA")),
    ]);
    let (h, ext, seen, live) = world(replies).await;
    let mut c = apple();
    let args = json!({ "bundleId": "com.acme.app", "repo": "app", "ref": "main" });
    // No code host connection yet.
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.assets-sync",
        &args,
    )
    .await
    .unwrap_err();
    assert!(e.contains("connection"), "{e}");
    github(&h).await;
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.assets-sync",
        &args,
    )
    .await
    .unwrap();
    assert_eq!(said["languages"], 1);
    assert_eq!(
        said["locales"][0],
        json!({ "locale": "en-US", "texts": 2, "screenshots": "uploaded" })
    );
    let sent = seen.lock().unwrap().clone();
    let read = sent.iter().find(|s| s.path.ends_with("/name.txt")).unwrap();
    assert_eq!(
        (read.auth.as_str(), read.query.as_str()),
        ("Bearer gh-t", "ref=main")
    );
    assert_eq!(read.header("accept"), "application/vnd.github.raw+json");
    // A repository of another owner, a wrong name, and a folder with no language in it.
    for (args, why) in [
        (json!({ "repo": "a b" }), "owner/repository"),
        (
            json!({ "repo": "app", "path": "../etc" }),
            "not a valid name",
        ),
        (json!({ "repo": "other/app" }), "No language folder"),
    ] {
        let mut a = args;
        a["bundleId"] = json!("com.acme.app");
        let e = work(&ext, &h.records, &mut c, "asha", "appstore.assets-sync", &a)
            .await
            .unwrap_err();
        assert!(e.contains(why), "{why}: {e}");
    }
    answer(
        &live,
        "/repos/acme/app/contents/fastlane/metadata/en-US/name.txt",
        (500, json!({}), vec![]),
    );
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.assets-sync",
        &args,
    )
    .await
    .unwrap_err();
    assert!(e.contains("GitHub: 500"), "{e}");
    answer(
        &live,
        "/repos/acme/app/contents/fastlane/metadata",
        (401, json!({ "message": "Bad credentials" }), vec![]),
    );
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "appstore.assets-sync",
        &args,
    )
    .await
    .unwrap_err();
    assert!(e.contains("Bad credentials"), "{e}");
}

const PLAY: &str = "/androidpublisher/v3/applications/com.acme.app";

fn play_store() -> Vec<(&'static str, Reply)> {
    vec![
        (
            "/androidpublisher/v3/applications/com.acme.app/edits",
            ok(json!({ "id": "E1" })),
        ),
        (
            "/androidpublisher/v3/applications/com.acme.app/edits/E1",
            (204, Value::Null, vec![]),
        ),
        (
            "/androidpublisher/v3/applications/com.acme.app/edits/E1/details",
            ok(json!({ "defaultLanguage": "en-US", "contactEmail": "help@acme.example" })),
        ),
        (
            "/androidpublisher/v3/applications/com.acme.app/edits/E1/listings",
            ok(
                json!({ "listings": [{ "language": "en-US", "title": "Cafe", "shortDescription": "Coffee", "fullDescription": "Order coffee" }] }),
            ),
        ),
        (
            "/androidpublisher/v3/applications/com.acme.app/edits/E1/tracks",
            ok(json!({ "tracks": [
                { "track": "production", "releases": [{ "name": "1.0.0", "status": "completed", "versionCodes": ["5"] }] },
                { "track": "internal", "releases": [{ "name": "1.1.0", "status": "draft", "versionCodes": ["6"] }] }] })),
        ),
        (
            "/androidpublisher/v3/applications/com.acme.app/edits/E1/listings/en-US/icon",
            ok(json!({ "images": [{ "sha256": "aa" }] })),
        ),
        (
            "/androidpublisher/v3/applications/com.acme.app/edits/E1/listings/en-US/featureGraphic",
            ok(json!({})),
        ),
        (
            "/androidpublisher/v3/applications/com.acme.app/edits/E1/listings/en-US/phoneScreenshots",
            ok(json!({ "images": [{ "sha256": "bb" }, { "sha256": "cc" }] })),
        ),
        (
            "/androidpublisher/v3/applications/com.acme.app/edits/E1/countryAvailability/production",
            ok(json!({ "countries": [{ "countryCode": "IN" }], "restOfWorld": false })),
        ),
        (
            "/androidpublisher/v3/applications/com.acme.app/edits/E1/listings/en-US",
            ok(json!({})),
        ),
        (
            "/androidpublisher/v3/applications/com.acme.app/edits/E1:commit",
            ok(json!({ "id": "E1" })),
        ),
        (
            "/upload/androidpublisher/v3/applications/com.acme.app/edits/E1/listings/en-US/phoneScreenshots",
            ok(json!({ "image": {} })),
        ),
        (
            "/upload/androidpublisher/v3/applications/com.acme.app/edits/E1/listings/en-US/icon",
            ok(json!({ "image": {} })),
        ),
        ("/shot.png", png("PNGDATA")),
    ]
}

#[tokio::test]
async fn google_play_says_where_an_app_stands() {
    let (h, ext, seen, live) = world(play_store()).await;
    let mut c = play();
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "googleplay.readiness",
        &json!({}),
    )
    .await
    .unwrap();
    assert_eq!(
        (said["found"].as_bool(), said["live"].as_str()),
        (Some(true), Some("1.0.0"))
    );
    assert_eq!(
        said["images"],
        json!({ "icon": 1, "featureGraphic": 0, "phoneScreenshots": 2 })
    );
    assert_eq!(
        (said["countries"].clone(), said["restOfWorld"].clone()),
        (json!(["IN"]), json!(false))
    );
    assert_eq!(said["listings"][0]["title"], "Cafe");
    assert_eq!(said["tracks"][1]["releases"][0]["status"], "draft");
    // The edit it opened to read is thrown away; the kept token is used.
    assert!(calls(&seen, "DELETE").contains(&format!("{PLAY}/edits/E1")));
    assert!(seen.lock().unwrap().iter().all(|s| s.auth == "Bearer ya29"));
    // An app Play does not know; a package name that is none; an unknown kind.
    answer(
        &live,
        "/androidpublisher/v3/applications/com.acme.app/edits",
        (
            404,
            json!({ "error": { "message": "Package not found" } }),
            vec![],
        ),
    );
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "googleplay.readiness",
        &json!({}),
    )
    .await
    .unwrap();
    assert_eq!(said["found"], false);
    answer(
        &live,
        "/androidpublisher/v3/applications/com.acme.app/edits",
        (403, json!({ "error": { "message": "No access" } }), vec![]),
    );
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "googleplay.readiness",
        &json!({}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("No access"), "{e}");
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "googleplay.readiness",
        &json!({ "package": "nodots" }),
    )
    .await
    .unwrap_err();
    assert!(e.contains("package name"), "{e}");
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "googleplay.coffee",
        &json!({}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("does not know"), "{e}");
    // Without a kept token the service account signs in; a damaged key says so.
    let mut fresh = conn(
        "google-play",
        json!({ "package_name": "com.acme.app" }),
        json!({ "service_account_json": json!({ "type": "service_account", "client_email": "a@b", "private_key": "x" }).to_string() }),
    );
    let e = work(
        &ext,
        &h.records,
        &mut fresh,
        "asha",
        "googleplay.readiness",
        &json!({}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("damaged"), "{e}");
}

#[tokio::test]
async fn a_play_listing_is_written_in_one_edit() {
    let (h, ext, seen, live) = world(play_store()).await;
    let mut c = play();
    let args = json!({ "locales": [{ "locale": "en-US", "title": "Cafe Pro", "shortDescription": "", "fullDescription": "Order",
        "screenshots": ["https://cdn.example/shot.png"] }] });
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "googleplay.listing-save",
        &args,
    )
    .await
    .unwrap();
    assert_eq!(
        said["locales"][0],
        json!({ "locale": "en-US", "texts": 2, "pictures": { "phoneScreenshots": "uploaded" } })
    );
    let sent: Vec<Seen> = seen.lock().unwrap().clone();
    let listing = sent.iter().find(|s| s.method == "PATCH").unwrap();
    assert_eq!(
        listing.json(),
        json!({ "language": "en-US", "title": "Cafe Pro", "fullDescription": "Order" })
    );
    assert!(
        sent.iter()
            .any(|s| s.method == "DELETE" && s.path.ends_with("/phoneScreenshots"))
    );
    let up = sent
        .iter()
        .find(|s| s.path.starts_with("/upload/"))
        .unwrap();
    assert_eq!(
        (up.body.as_str(), up.header("content-type")),
        ("PNGDATA", "image/png")
    );
    assert!(sent.iter().any(|s| s.path.ends_with("E1:commit")));
    // The same picture is not sent again.
    let sha = Picture::new(b"PNGDATA".to_vec(), false).sha256();
    answer(
        &live,
        "/androidpublisher/v3/applications/com.acme.app/edits/E1/listings/en-US/phoneScreenshots",
        ok(json!({ "images": [{ "sha256": sha }] })),
    );
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "googleplay.listing-save",
        &args,
    )
    .await
    .unwrap();
    assert_eq!(said["locales"][0]["pictures"]["phoneScreenshots"], "same");
    // A refused step throws the edit away and commits nothing.
    seen.lock().unwrap().clear();
    answer(
        &live,
        "/androidpublisher/v3/applications/com.acme.app/edits/E1/listings/en-US",
        (
            400,
            json!({ "error": { "message": "Title too long" } }),
            vec![],
        ),
    );
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "googleplay.listing-save",
        &args,
    )
    .await
    .unwrap_err();
    assert!(e.contains("Title too long"), "{e}");
    let sent = seen.lock().unwrap().clone();
    assert!(
        sent.iter()
            .any(|s| s.method == "DELETE" && s.path == format!("{PLAY}/edits/E1"))
    );
    assert!(!sent.iter().any(|s| s.path.ends_with(":commit")));
    // The upload refused.
    answer(
        &live,
        "/androidpublisher/v3/applications/com.acme.app/edits/E1/listings/en-US",
        ok(json!({})),
    );
    answer(
        &live,
        "/androidpublisher/v3/applications/com.acme.app/edits/E1/listings/en-US/phoneScreenshots",
        ok(json!({})),
    );
    answer(
        &live,
        "/upload/androidpublisher/v3/applications/com.acme.app/edits/E1/listings/en-US/phoneScreenshots",
        (400, json!({ "error": { "message": "Too small" } }), vec![]),
    );
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "googleplay.listing-save",
        &args,
    )
    .await
    .unwrap_err();
    assert!(e.contains("Too small"), "{e}");
}

#[tokio::test]
async fn play_listing_files_come_from_the_repository() {
    let mut replies = play_store();
    replies.extend([
        ("/repos/acme/app/contents/store/metadata/android", ok(json!([{ "name": "en-US", "type": "dir" }, { "name": "README.md", "type": "file" }]))),
        ("/repos/acme/app/contents/store/metadata/android/en-US", ok(json!([{ "name": "title.txt", "type": "file" }, { "name": "images", "type": "dir" }]))),
        ("/repos/acme/app/contents/store/metadata/android/en-US/title.txt", raw("Cafe")),
        ("/repos/acme/app/contents/store/metadata/android/en-US/images", ok(json!([{ "name": "icon.png", "type": "file" }, { "name": "phoneScreenshots", "type": "dir" }]))),
        ("/repos/acme/app/contents/store/metadata/android/en-US/images/icon.png", png("ICON")),
    ]);
    let (h, ext, seen, _) = world(replies).await;
    github(&h).await;
    let mut c = play();
    let said = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "googleplay.assets-sync",
        &json!({ "repo": "acme/app", "path": "/store/" }),
    )
    .await
    .unwrap();
    assert_eq!(said["languages"], 1);
    assert_eq!(
        said["locales"][0],
        json!({ "locale": "en-US", "texts": 1, "pictures": { "icon": "uploaded" } })
    );
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|s| s.path.starts_with("/upload/")
                && s.path.ends_with("/en-US/icon")
                && s.body == "ICON")
    );
    let e = work(
        &ext,
        &h.records,
        &mut c,
        "asha",
        "googleplay.assets-sync",
        &json!({ "repo": "acme/other" }),
    )
    .await
    .unwrap_err();
    assert!(e.contains("No language folder"), "{e}");
}

#[tokio::test]
async fn tech_asks_through_an_event() {
    let (h, _, _, _) = world(vec![("/v1/apps", ok(json!({ "data": [] })))]).await;
    let id = add(
        &h,
        "app-store-connect",
        "Apple",
        json!({ "key_id": "K1", "private_key": P8 }),
    )
    .await;
    store::coll(&h.records.db)
        .update_one(
            doc! { "_id": &id },
            doc! { "$set": { "status": "connected" } },
        )
        .await
        .unwrap();
    h.send(crate::ops_tests::please(
        "tech",
        "q1",
        "demo",
        "appstore.readiness",
        &json!({ "bundleId": "com.acme.app" }),
        "",
    ))
    .await;
    let back = crate::ops_tests::answered(&h, "tech", "demo", "q1").await;
    assert_eq!(back["status"], "completed", "{back}");
    assert_eq!(back["data"]["found"], false);
}
