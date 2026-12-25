//! Apps in stores, release notes, closed portals, the code before the server's keys and DashApp's own errors end to end.

use crate::Tech;
use crate::clock::{DAY_MS, format, now_ms, today};
use crate::people_tests::why;
use crate::secrets::SecretsFile;
use crate::status_tests::{DELETE, GET, POST, PUT, REFUSED, online};
use crate::tests::{ORG, World, world_of, world_with};
use axum::http::StatusCode;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::setup::SNAPSHOT_REQUEST;
use portal_engine::testing::{member_event, org_event};
use serde_json::{Value, json};

const CLOSED: StatusCode = StatusCode::FORBIDDEN;
const CLASH: StatusCode = StatusCode::CONFLICT;

fn shop() -> Value {
    json!({ "name": "Shop", "platform": "android", "identifier": "com.acme.shop", "storeUrl": "https://store.test/shop", "minimumVersion": "", "notice": "" })
}

fn build(number: i64, version: &str) -> Value {
    json!({ "version": version, "number": number, "environment": "production", "identifier": "com.acme.shop", "url": "https://files.test/a.aab",
        "signingExpires": add_days(&today(), 300), "notes": "Faster start" })
}

impl World {
    /// An app; the path of its page.
    async fn app(&self) -> String {
        let v = self.ok(&self.owner, POST, "/apps", Some(shop())).await;
        format!("/apps/{}", v["app"]["id"].as_str().unwrap())
    }

    async fn built(&self, app: &str, values: Value) -> String {
        let path = format!("{app}/builds");
        let v = self.ok(&self.dev, POST, &path, Some(values)).await;
        v["build"]["id"].as_str().unwrap().to_owned()
    }

    /// Another organization of the same owner, and its answer to a call.
    async fn elsewhere(&self, path: &str) -> (StatusCode, Value) {
        self.h.send(org_event("other", 1, "Other")).await;
        let olga = member_event("other", "olga@acme.com", "owner", &["tech"], 1);
        self.h.send(olga).await;
        let path = format!("/api/o/other/tech{path}");
        self.h.call(GET, &path, None, Some(&self.owner)).await
    }
}

#[tokio::test]
async fn one_production_release_at_a_time_after_its_checks() {
    let (w, _) = online().await;
    let made = w.status(&w.dev, POST, "/apps", Some(shop())).await;
    assert_eq!(made, CLOSED);
    let app = w.app().await;
    for (key, value) in [
        ("name", json!(" ")),
        ("name", json!("x".repeat(81))),
        ("platform", json!("toaster")),
        ("identifier", json!("a b")),
        ("storeUrl", json!("http://store.test")),
        ("minimumVersion", json!("new")),
        ("notice", json!("x".repeat(301))),
        ("identifier", json!("com.acme.shop")),
    ] {
        let mut v = shop();
        v[key] = value;
        let (s, v) = w.call(&w.owner, POST, "/apps", Some(v)).await;
        assert_eq!(s, REFUSED, "{key}");
        assert!(v["fields"][key].is_string(), "{key}: {v}");
    }
    let one = w.built(&app, build(1, "1.0.0")).await;
    for (key, value) in [
        ("version", json!("one")),
        ("number", json!(0)),
        ("number", json!(1)),
        ("environment", json!("moon")),
        ("status", json!("lost")),
        ("url", json!("ftp://x")),
        ("signingExpires", json!("soon")),
        ("commit", json!("x".repeat(81))),
    ] {
        let mut v = build(2, "1.0.1");
        v[key] = value;
        let path = format!("{app}/builds");
        let (s, v) = w.call(&w.dev, POST, &path, Some(v)).await;
        assert_eq!(s, REFUSED, "{key}");
        assert!(v["fields"][key].is_string(), "{key}: {v}");
    }
    // Testers first: any member. Everyone: an owner, who reads the warnings and types the version.
    let (check, send) = (format!("{app}/check"), format!("{app}/releases"));
    let plan = |build: &str, track: &str| json!({ "build": build, "track": track });
    let (s, v) = w.call(&w.dev, POST, &check, Some(plan(&one, "moon"))).await;
    assert_eq!((s, v["fields"]["track"].is_string()), (REFUSED, true));
    let (s, v) = w
        .call(&w.dev, POST, &check, Some(plan("x", "testing")))
        .await;
    assert_eq!((s, v["fields"]["build"].is_string()), (REFUSED, true));
    let v = w
        .ok(&w.dev, POST, &check, Some(plan(&one, "production")))
        .await;
    assert_eq!(v["verdict"], "warn", "{v}");
    let mut real = plan(&one, "production");
    assert_eq!(
        w.status(&w.dev, POST, &send, Some(real.clone())).await,
        CLOSED
    );
    let (_, v) = w.call(&w.owner, POST, &send, Some(real.clone())).await;
    assert!(v["fields"]["accept"].is_string(), "{v}");
    let v = w.ok(&w.dev, POST, &send, Some(plan(&one, "testing"))).await;
    assert_eq!(v["releases"][0]["state"], "submitted");
    let (_, v) = w.call(&w.owner, POST, &send, Some(real.clone())).await;
    assert_eq!(v["fields"]["confirm"], "Type 1.0.0 to go on.");
    real["confirm"] = json!("1.0.0");
    let v = w.ok(&w.owner, POST, &send, Some(real)).await;
    assert_eq!(v["releases"][0]["notes"], "Faster start");
    // The next one waits until this one is over.
    let two = w.built(&app, build(2, "1.1.0")).await;
    let mut next = plan(&two, "production");
    next["accept"] = json!(true);
    next["confirm"] = json!("1.1.0");
    let (s, e) = w.call(&w.owner, POST, &send, Some(next.clone())).await;
    assert_eq!(s, CLASH);
    assert!(
        e["error"]
            .as_str()
            .unwrap()
            .contains("1.0.0 is not over yet"),
        "{e}"
    );
    let first = v["releases"][0]["id"].as_str().unwrap();
    let step = format!("{send}/{first}");
    assert_eq!(
        w.status(&w.dev, PUT, &step, Some(json!({ "state": "live" })))
            .await,
        CLOSED
    );
    for (body, expected) in [
        (json!({ "state": "halted", "why": "x" }), CLASH),
        (json!({ "state": "rolling-out", "percent": 100 }), REFUSED),
        (json!({ "state": "cancelled" }), REFUSED),
    ] {
        assert_eq!(w.status(&w.owner, PUT, &step, Some(body)).await, expected);
    }
    for body in [
        json!({ "state": "rolling-out", "percent": 20 }),
        json!({ "state": "halted", "why": "Crashes" }),
        json!({ "state": "rolling-out", "percent": 50 }),
        json!({ "state": "live" }),
    ] {
        w.ok(&w.owner, PUT, &step, Some(body)).await;
    }
    assert_eq!(
        w.status(&w.owner, PUT, &step, Some(json!({ "state": "live" })))
            .await,
        CLASH
    );
    let gone = format!("{send}/nope");
    let gone = w
        .status(&w.owner, PUT, &gone, Some(json!({ "state": "live" })))
        .await;
    assert_eq!(gone, StatusCode::NOT_FOUND);
    let v = w.ok(&w.owner, POST, &send, Some(next)).await;
    assert_eq!(v["installs"]["latest"], "1.0.0");
    let said: Vec<&str> = v["history"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|l| l["what"].as_str())
        .collect();
    assert!(
        said.contains(&"1.0.0 for production: halted. Crashes"),
        "{said:?}"
    );
    assert!(
        said.contains(&"1.0.0 for production: rolling out to 50%"),
        "{said:?}"
    );
    assert_eq!(w.told("tech.app-releases.created").await, 7);
    assert_eq!(w.told("tech.app-builds.created").await, 2);
    // Two at once: the database lets one through.
    let three = w.built(&app, build(3, "1.2.0")).await;
    let running = v["releases"][0]["id"].as_str().unwrap();
    let stop = json!({ "state": "cancelled", "why": "Wrong build" });
    w.ok(&w.owner, PUT, &format!("{send}/{running}"), Some(stop))
        .await;
    let last = json!({ "build": three, "track": "production", "accept": true, "confirm": "1.2.0" });
    let (a, b) = tokio::join!(
        w.status(&w.owner, POST, &send, Some(last.clone())),
        w.status(&w.owner, POST, &send, Some(last)),
    );
    assert!(
        [a, b].contains(&StatusCode::OK) && [a, b].contains(&CLASH),
        "{a} {b}"
    );
    let v = w.ok(&w.dev, GET, "/apps", None).await;
    assert_eq!(v["canManage"], false);
    assert_eq!(v["items"][0]["running"]["version"], "1.2.0");
    // Nothing of it in another organization.
    assert_eq!(w.elsewhere("/apps").await.1["items"], json!([]));
    assert_eq!(w.elsewhere(&app).await.0, StatusCode::NOT_FOUND);
    let mut other = shop();
    other["name"] = json!("Shop app");
    let v = w.ok(&w.owner, PUT, &app, Some(other)).await;
    assert_eq!(v["app"]["name"], "Shop app");
    assert_eq!(w.status(&w.dev, DELETE, &app, None).await, CLOSED);
    w.ok(&w.owner, DELETE, &app, None).await;
    assert_eq!(
        w.status(&w.dev, GET, &app, None).await,
        StatusCode::NOT_FOUND
    );
    w.h.drop().await;
}

#[tokio::test]
async fn devices_say_their_version_and_hear_of_a_newer_one() {
    let (w, _) = online().await;
    let app = w.app().await;
    let (_, key) = w.key("installs").await;
    let path = "/api/tech/v1/apps/check-in";
    let device = |device: &str, version: &str| json!({ "platform": "android", "app": "com.acme.shop", "version": version, "device": device, "os": "Android 16" });
    let (s, _) = w
        .with_key(path, "dtk_no_no", device("phone-0001", "1.0.0"))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    for (key_, value) in [
        ("version", "new"),
        ("device", "short"),
        ("app", "com.other"),
    ] {
        let mut v = device("phone-0001", "1.0.0");
        v[key_] = json!(value);
        let (s, v) = w.with_key(path, &key, v).await;
        assert_eq!(s, REFUSED);
        assert!(v["fields"][key_].is_string(), "{v}");
    }
    let (_, v) = w.with_key(path, &key, device("phone-0001", "1.0.0")).await;
    assert_eq!((&v["update"], &v["notice"]), (&json!("none"), &Value::Null));
    // A newer version goes live: said once a day to each device.
    let deploy = w.key("releases").await.1;
    let mut report = build(5, "1.2.0");
    report["platform"] = json!("android");
    report["app"] = json!("com.acme.shop");
    report.as_object_mut().unwrap().remove("identifier");
    let builds = "/api/tech/v1/builds";
    let mut wrong = report.clone();
    wrong["app"] = json!("com.other");
    assert_eq!(w.with_key(builds, &deploy, wrong).await.0, REFUSED);
    let mut strange = report.clone();
    strange["colour"] = json!("red");
    assert_eq!(w.with_key(builds, &deploy, strange).await.0, REFUSED);
    let (s, v) = w.with_key(builds, &deploy, report).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let plan = json!({ "build": v["build"]["id"], "track": "production", "accept": true, "confirm": "1.2.0" });
    let v = w
        .ok(&w.owner, POST, &format!("{app}/releases"), Some(plan))
        .await;
    let step = format!(
        "{app}/releases/{}",
        v["releases"][0]["id"].as_str().unwrap()
    );
    w.ok(&w.owner, PUT, &step, Some(json!({ "state": "live" })))
        .await;
    let (_, v) = w.with_key(path, &key, device("phone-0001", "1.0.0")).await;
    assert_eq!(
        (&v["update"], &v["latest"]),
        (&json!("available"), &json!("1.2.0"))
    );
    assert_eq!(
        v["notice"],
        "A new version of Shop is ready. Please update."
    );
    let (_, v) = w.with_key(path, &key, device("phone-0001", "1.0.0")).await;
    assert_eq!(
        (&v["update"], &v["notice"]),
        (&json!("available"), &Value::Null)
    );
    w.with_key(path, &key, device("phone-0002", "1.2.0")).await;
    // Below the oldest version that still works: said every time.
    let mut strict = shop();
    strict["minimumVersion"] = json!("1.1.0");
    strict["notice"] = json!("Update to keep shopping.");
    w.ok(&w.owner, PUT, &app, Some(strict)).await;
    for _ in 0..2 {
        let mut old = device("phone-0003", "1.0.9");
        old.as_object_mut().unwrap().remove("os");
        let (_, v) = w.with_key(path, &key, old).await;
        assert_eq!(
            (&v["update"], &v["notice"]),
            (&json!("required"), &json!("Update to keep shopping."))
        );
    }
    let v = w.ok(&w.dev, GET, &app, None).await;
    let n = &v["installs"];
    let figures = ["devices", "outdated", "blocked", "noticed"].map(|k| n[k].as_u64().unwrap());
    assert_eq!(figures, [3, 2, 2, 2]);
    assert_eq!(
        n["versions"][0],
        json!({ "version": "1.2.0", "count": 1, "update": "none" })
    );
    assert_eq!(n["systems"][0], json!({ "name": "Android 16", "count": 2 }));
    assert_eq!(n["systems"][1]["name"], "Not said");
    let installs = w.h.records.db.collection::<Document>("tech_installs");
    let row = installs
        .find_one(doc! {})
        .await
        .unwrap()
        .unwrap()
        .to_string();
    assert!(!row.contains("phone-"), "only a hash of the device: {row}");
    // A device that was quiet for a month no longer counts.
    let old = doc! { "$set": { "last": DateTime::from_millis(now_ms() - 31 * DAY_MS) } };
    installs.update_many(doc! {}, old).await.unwrap();
    let v = w.ok(&w.dev, GET, "/apps", None).await;
    assert_eq!(
        (&v["items"][0]["devices"], &v["items"][0]["latest"]),
        (&json!(0), &json!("1.2.0"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn release_notes_are_drafted_checked_and_sent() {
    let w = world_with(Tech::default(), true).await;
    let values = json!({ "release": "1.4.0", "environment": "production", "status": "released", "releaseDate": today() });
    let id = w.seed("releases", values).await;
    let path = format!("/releases/{id}/notes");
    let (draft, send) = (format!("{path}/draft"), format!("{path}/send"));
    let commits = |ai: bool| Some(json!({ "commits": "feat: pay later\nchore: tidy", "ai": ai }));
    let v = w.ok(&w.dev, POST, &draft, commits(false)).await;
    assert_eq!(v, json!({ "notes": "New\n- Pay later", "by": "rules" }));
    let (s, v) = w
        .call(&w.dev, POST, &draft, Some(json!({ "commits": " " })))
        .await;
    assert_eq!((s, v["fields"]["commits"].is_string()), (REFUSED, true));
    for (answer, by, notes) in [
        (
            Ok(r#"{"notes":"You can pay later."}"#),
            "ai",
            "You can pay later.",
        ),
        (Ok(r#"{"notes":" "}"#), "rules", "New\n- Pay later"),
        (
            Err("No AI provider is connected."),
            "rules",
            "New\n- Pay later",
        ),
    ] {
        let (v, _) = tokio::join!(
            w.ok(&w.dev, POST, &draft, commits(true)),
            w.h.ai_reply(ORG, answer, 20)
        );
        assert_eq!((&v["by"], &v["notes"]), (&json!(by), &json!(notes)), "{v}");
        assert_eq!(v["why"].is_string(), by == "rules");
    }
    // Owners send it; the notes stay on the release.
    let post = |to: Value| json!({ "subject": "", "notes": "You can pay later.", "to": to });
    let no = w
        .status(&w.dev, POST, &send, Some(post(json!(["a@x.test"]))))
        .await;
    assert_eq!(no, CLOSED);
    let mut empty = post(json!(["a@x.test"]));
    empty["notes"] = json!("");
    let mut long = post(json!(["a@x.test"]));
    long["subject"] = json!("x".repeat(151));
    for (body, field) in [
        (post(json!([])), "to"),
        (post(json!(["no"])), "to"),
        (empty, "notes"),
        (long, "subject"),
    ] {
        let (s, v) = w.call(&w.owner, POST, &send, Some(body)).await;
        assert_eq!(s, REFUSED);
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let v = w
        .ok(
            &w.owner,
            POST,
            &send,
            Some(post(json!(["A@x.test", "a@x.test", "b@x.test"]))),
        )
        .await;
    assert_eq!(v["sent"], 2);
    let letters = w.letters().await;
    assert_eq!(letters[0]["values"]["subject"], "What is new in 1.4.0");
    assert!(
        letters[0]["values"]["body"]
            .as_str()
            .unwrap()
            .contains("You can pay later.")
    );
    let v = w.ok(&w.owner, GET, &path, None).await;
    assert_eq!(v["release"]["values"]["notes"], "You can pay later.");
    assert_eq!(v["mails"].as_array().unwrap().len(), 2);
    assert_eq!(w.ok(&w.dev, GET, &path, None).await["mails"], json!([]));
    assert_eq!(w.elsewhere(&path).await.0, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn a_deploy_sends_its_notes_once_when_the_settings_say_so() {
    let (w, _) = online().await;
    let wishes = |to: Value, auto: bool| Some(json!({ "recipients": to, "auto": auto }));
    let path = "/settings/releases";
    for to in [json!([]), json!(["no"])] {
        let (s, v) = w.call(&w.owner, PUT, path, wishes(to, true)).await;
        assert_eq!(s, REFUSED);
        assert!(v["fields"]["recipients"].is_string());
    }
    let (_, key) = w.key("releases").await;
    let api = "/api/tech/v1/releases";
    let deploy = |release: &str, environment: &str| json!({ "release": release, "environment": environment, "commits": ["feat: pay later"] });
    let (_, v) = w.with_key(api, &key, deploy("1.0.0", "production")).await;
    assert_eq!(v["emailed"], 0);
    w.ok(&w.owner, PUT, path, wishes(json!(["Team@x.test"]), true))
        .await;
    for (release, environment, sent) in [
        ("1.1.0", "staging", 0),
        ("1.1.0", "production", 1),
        ("1.1.0", "production", 0),
    ] {
        let (_, v) = w.with_key(api, &key, deploy(release, environment)).await;
        assert_eq!(v["emailed"], sent, "{v}");
    }
    let letter = &w.letters().await[0]["values"];
    assert_eq!(letter["email"], "team@x.test");
    assert!(letter["body"].as_str().unwrap().contains("- Pay later"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_portal_closes_and_every_portal_hears_it() {
    let (w, _) = online().await;
    let path = "/portal-modes";
    assert_eq!(w.status(&w.owner, GET, path, None).await, CLOSED);
    assert_eq!(
        w.status(
            &w.owner,
            PUT,
            "/portal-modes/crm",
            Some(json!({ "mode": "live" }))
        )
        .await,
        CLOSED
    );
    let v = w.ok(&w.root, GET, path, None).await;
    let items = v["items"].as_array().unwrap();
    assert!(
        items.len() > 10
            && items
                .iter()
                .all(|i| i["portal"] != "tech" && i["now"] == false)
    );
    for (portal, body, field) in [
        ("crm", json!({ "mode": "asleep" }), "mode"),
        (
            "crm",
            json!({ "mode": "maintenance", "message": "x".repeat(401) }),
            "message",
        ),
        (
            "crm",
            json!({ "mode": "maintenance", "startsAt": "later" }),
            "startsAt",
        ),
        (
            "crm",
            json!({ "mode": "maintenance", "endsAt": format(now_ms() - DAY_MS) }),
            "endsAt",
        ),
    ] {
        let path = format!("/portal-modes/{portal}");
        let (s, v) = w.call(&w.root, PUT, &path, Some(body)).await;
        assert_eq!(s, REFUSED);
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let itself = w
        .status(
            &w.root,
            PUT,
            "/portal-modes/tech",
            Some(json!({ "mode": "maintenance" })),
        )
        .await;
    assert_eq!(itself, StatusCode::NOT_FOUND);
    let heard = "tech.portal-modes.snapshot";
    w.runs("tech.portal-modes").await;
    assert_eq!(w.told(heard).await, 0, "nothing to say yet");
    let soon = json!({ "mode": "maintenance", "message": "Back soon", "startsAt": format(now_ms() + DAY_MS), "endsAt": format(now_ms() + 2 * DAY_MS) });
    let v = w.ok(&w.root, PUT, "/portal-modes/crm", Some(soon)).await;
    let crm = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["portal"] == "crm")
        .unwrap();
    assert_eq!(
        (&crm["now"], &crm["mode"]),
        (&json!(false), &json!("maintenance"))
    );
    assert!(
        v["history"][0]["what"]
            .as_str()
            .unwrap()
            .starts_with("CRM: maintenance from ")
    );
    assert_eq!(w.told(heard).await, 1);
    // Its time comes: said once, with who is closed.
    let modes = w.h.records.db.collection::<Document>("tech_portal_modes");
    let now = doc! { "$set": { "startsAt": DateTime::from_millis(now_ms() - 1000) } };
    modes.update_one(doc! { "_id": "crm" }, now).await.unwrap();
    for _ in 0..2 {
        w.runs("tech.portal-modes").await;
    }
    assert_eq!(w.told(heard).await, 2);
    assert_eq!(w.told("Back soon").await, 1);
    // A portal that starts asks.
    let ask = Envelope::new(SNAPSHOT_REQUEST, "crm", "", "", 0, json!({}));
    w.h.send(ask).await;
    assert_eq!(w.told(heard).await, 3);
    w.h.drop().await;
}

#[tokio::test]
async fn the_length_of_a_sign_in_is_told_to_the_accounts() {
    let w = world_of(Tech::default()).await;
    let heard = "tech.sign-in-length.snapshot";
    let ask = || Envelope::new(SNAPSHOT_REQUEST, "crm", "", "", 0, json!({}));
    w.h.send(ask()).await;
    assert_eq!(w.told(heard).await, 0, "nobody chose one yet");
    let path = "/settings/authentication";
    let short = json!({ "jwtExpiresIn": "5m", "jwtNoExpiry": false });
    assert_eq!(w.status(&w.root, PUT, path, Some(short)).await, REFUSED);
    let day = json!({ "jwtExpiresIn": "1d", "jwtNoExpiry": false });
    let v = w.ok(&w.root, PUT, path, Some(day)).await;
    assert_eq!(v["settings"]["authentication"]["jwtExpiresIn"], "1d");
    assert_eq!(w.told("\"minutes\":1440").await, 1);
    let never = json!({ "jwtNoExpiry": true });
    w.ok(&w.root, PUT, path, Some(never)).await;
    assert_eq!(w.told("\"minutes\":null").await, 1);
    w.h.send(ask()).await;
    assert_eq!(w.told(heard).await, 3);
    w.h.drop().await;
}

#[tokio::test]
async fn the_servers_keys_open_with_a_code() {
    let file = std::env::temp_dir().join(format!("tech-unlock-{}.list", std::process::id()));
    std::fs::write(&file, "platform/hr.env:HR_SEAL_KEY=abc\n").unwrap();
    let w = world_of(Tech {
        secrets: SecretsFile(Some(file.clone())),
        ..Tech::default()
    })
    .await;
    let path = "/secrets/unlock";
    assert_eq!(w.status(&w.owner, GET, path, None).await, CLOSED);
    let v = w.ok(&w.root, GET, "/secrets", None).await;
    let reveal = format!(
        "/secrets/{}/reveal",
        v["secrets"][0]["id"].as_str().unwrap()
    );
    // Off at first: nobody is locked out by a server without email.
    assert_eq!(w.ok(&w.root, GET, path, None).await["on"], false);
    w.ok(&w.root, POST, &reveal, None).await;
    let ask = w.ok(&w.root, POST, "/secrets/unlock/code", None).await["ask"].clone();
    let code = w.code().await;
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let proof = |code: &str, on: Value| Some(json!({ "ask": ask, "code": code, "on": on }));
    let (s, v) = w.call(&w.root, POST, path, proof(wrong, json!(true))).await;
    assert_eq!((s, v["fields"]["code"].is_string()), (REFUSED, true));
    let v = w.ok(&w.root, POST, path, proof(&code, json!(true))).await;
    assert_eq!((&v["on"], v["openUntil"].is_string()), (&json!(true), true));
    w.ok(&w.root, POST, &reveal, None).await;
    // Later it is locked again, and another platform admin needs a code of their own.
    let unlocks = w.h.records.db.collection::<Document>("tech_unlocks");
    let over = doc! { "$set": { "until": DateTime::from_millis(now_ms() - 1000) } };
    unlocks
        .update_many(doc! { "until": { "$exists": true } }, over)
        .await
        .unwrap();
    let (s, v) = w.call(&w.root, POST, &reveal, None).await;
    assert_eq!(s, CLOSED);
    assert!(v["error"].as_str().unwrap().contains("locked"));
    let ask = w.ok(&w.root, POST, "/secrets/unlock/code", None).await["ask"].clone();
    let mine = json!({ "ask": ask, "code": w.code().await });
    let ria = portal_engine::testing::sso("ria@dashapp.cloud", true);
    assert_eq!(w.status(&ria, POST, path, Some(mine)).await, REFUSED);
    let ask = w.ok(&w.root, POST, "/secrets/unlock/code", None).await["ask"].clone();
    let off = json!({ "ask": ask, "code": w.code().await, "on": false });
    assert_eq!(w.ok(&w.root, POST, path, Some(off)).await["on"], false);
    assert_eq!(
        w.status(&w.root, POST, "/secrets/unlock/code", None).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    let v = w.ok(&w.root, GET, path, None).await;
    assert_eq!(v["history"][0]["what"], "No code is asked for any more");
    std::fs::remove_file(&file).unwrap();
    w.h.drop().await;
}

#[tokio::test]
async fn dashapps_own_errors_are_counted_once() {
    let (w, _) = online().await;
    let errors = json!([{ "name": "TypeError", "message": "x is undefined", "page": "/o/:org/leads", "release": "abc" }, { "name": "", "message": " " }]);
    let data = json!({ "id": "1", "title": "", "values": { "errors": errors, "person": "hash" } });
    let page = Envelope::new(
        "crm.screen-errors.created",
        "crm",
        "platform",
        "",
        0,
        data.clone(),
    );
    let mut later = Envelope::new(
        "crm.screen-errors.created",
        "crm",
        "platform",
        "",
        0,
        data.clone(),
    );
    later.occurred_at = format(now_ms() - 1000);
    let server = Envelope::new(
        "hr.server-errors.created",
        "hr",
        "platform",
        "",
        0,
        data.clone(),
    );
    let liar = Envelope::new("crm.screen-errors.created", "hr", "platform", "", 0, data);
    for ev in [page.clone(), page, later, server, liar] {
        w.h.send(ev).await;
    }
    let path = "/runtime/own";
    assert_eq!(w.status(&w.owner, GET, path, None).await, CLOSED);
    let v = w.ok(&w.root, GET, path, None).await;
    assert_eq!(
        (v["total"].as_u64(), v["days"].as_array().unwrap().len()),
        (Some(3), 7)
    );
    assert_eq!(
        v["portals"][0],
        json!({ "name": "CRM", "page": 2, "server": 0 })
    );
    let top = &v["top"][0];
    assert_eq!(
        (&top["count"], &top["side"], &top["message"]),
        (&json!(2), &json!("page"), &json!("x is undefined"))
    );
    let v = w.ok(&w.root, GET, "/runtime/own?days=900", None).await;
    assert_eq!(v["days"].as_array().unwrap().len(), 30);
    w.h.drop().await;
}

#[tokio::test]
async fn assistants_follow_an_app_to_its_store() {
    let (w, _) = online().await;
    let app = w.app().await;
    let id = app.rsplit('/').next().unwrap();
    let release = w
        .seed(
            "releases",
            json!({ "release": "1.0.0", "environment": "production", "status": "released" }),
        )
        .await;
    let mut mcp = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    let build = why(
        json!({ "app": id, "version": "1.0.0", "number": 1, "environment": "production", "notes": "First" }),
    );
    let v = mcp.call("add_app_build", build).await.unwrap();
    let plan = json!({ "org": ORG, "app": id, "build": v["build"]["id"], "track": "production" });
    let v = mcp.call("check_app_release", plan.clone()).await.unwrap();
    assert_eq!(v["verdict"], "warn");
    let mut go = why(plan);
    go["accept_warnings"] = json!(true);
    go["version_again"] = json!("1.0.0");
    assert!(
        mcp.call("record_app_release", go.clone()).await.is_err(),
        "needs a yes"
    );
    go["confirm"] = json!(true);
    let v = mcp.call("record_app_release", go).await.unwrap();
    let one = &v["releases"][0]["id"];
    let live = why(json!({ "app": id, "release": one, "state": "live", "confirm": true }));
    mcp.call("move_app_release", live).await.unwrap();
    let v = mcp
        .call("apps_in_stores", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(v["items"][0]["latest"], "1.0.0");
    let v = mcp
        .call("app_in_stores", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(v["releases"][0]["percent"], 100);
    let draft = why(json!({ "id": release, "commits": "fix: it works" }));
    let v = mcp.call("draft_release_notes", draft).await.unwrap();
    let mail =
        why(json!({ "id": release, "notes": v["notes"], "to": ["a@x.test"], "confirm": true }));
    assert_eq!(
        mcp.call("email_release_notes", mail).await.unwrap()["sent"],
        1
    );
    w.h.drop().await;
}
