//! The portal as its team, the build machine, phones and AI apps use it, against a real MongoDB. Integrations is played by
//! `asks::serve`.

use crate::kit::{Get, now_ms, patch, stamp, vals};
use crate::machine::LINE;
use crate::{DEFINITION, Mobile, round, version};
use axum::body::Body;
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::asks::serve;
use portal_engine::records::{Actor, RecordView};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

const ORG: &str = "acme";
const BOSS: &str = "owner@acme.test";
const HAND: &str = "hand@acme.test";
/// The smallest PNG: one point.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\nIDATx\x9cc\0\x01\0\0\x05\0\x01\r\n-\xb4\0\0\0\0IEND\xaeB`\x82";

type Said = (StatusCode, Value);

fn ok(said: Said) -> Value {
    assert!(said.0.is_success(), "{} {}", said.0, said.1);
    said.1
}

fn id(v: &Value) -> String {
    let id = v["id"].as_str();
    id.unwrap_or_else(|| panic!("no id in {v}")).to_owned()
}

/// A food app with its icon, ready to be made.
struct World {
    h: Harness,
    app: String,
}

impl World {
    async fn new() -> Self {
        let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Mobile))).await;
        h.send(org_event(ORG, 1, ORG)).await;
        h.send(member_event(ORG, BOSS, "owner", &["mobile"], 1))
            .await;
        h.send(member_event(ORG, HAND, "member", &["mobile"], 1))
            .await;
        let mut w = Self {
            h,
            app: String::new(),
        };
        let cookie = sso(BOSS, false);
        let icon = ok(w
            .h
            .upload(
                &format!("/api/o/{ORG}/files"),
                "icon.png",
                PNG,
                Some(&cookie),
            )
            .await);
        let icon = icon.get("file").cloned().unwrap_or(icon);
        let v = json!({ "name": "Casa", "kind": "food", "icon": icon, "color": "#aa3300", "androidId": "in.casa.food", "iosId": "in.casa.food", "account": "dashapp", "playUrl": "https://play.google.com/store/apps/details?id=in.casa.food", "active": true, "code": "mine", "devices": 9 });
        w.app = id(&ok(w.save(BOSS, v).await));
        w
    }

    async fn save(&self, who: &str, v: Value) -> Said {
        self.call(who, Method::POST, "m/apps", json!({ "values": v }))
            .await
    }

    async fn call(&self, who: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        self.h
            .call(
                method,
                &format!("/api/o/{ORG}/{path}"),
                body,
                Some(&sso(who, false)),
            )
            .await
    }

    async fn post(&self, who: &str, path: &str, body: Value) -> Said {
        self.call(who, Method::POST, &format!("mobile/{path}"), body)
            .await
    }

    /// Something that starts the machine: its answer, and the inputs GitHub got.
    async fn starts(&self, path: &str, body: Value) -> (Said, Vec<Value>) {
        let brain = |_: &Value| Ok(json!({ "dispatched": true }));
        serve(&LINE, &self.h, ORG, self.post(BOSS, path, body), brain).await
    }

    async fn one(&self, module: &str, id: &str) -> RecordView {
        self.h.records.get(ORG, module, id).await.unwrap().unwrap()
    }

    /// The machine calls with the key of its work.
    async fn machine(
        &self,
        inputs: &Value,
        method: Method,
        path: &str,
        body: Vec<u8>,
    ) -> (StatusCode, Vec<u8>) {
        let (what, key) = (
            inputs["work"].as_str().unwrap(),
            inputs["key"].as_str().unwrap(),
        );
        let what = what.strip_prefix("acme/").unwrap();
        let kind = if path.starts_with("/files") {
            "application/octet-stream"
        } else {
            "application/json"
        };
        let headers = [("x-build-key", key), ("content-type", kind)];
        let at = format!("/api/public/mobile/{ORG}/work/{what}{path}");
        self.h
            .with_headers(method, &at, Body::from(body), &headers)
            .await
    }

    async fn says(&self, inputs: &Value, body: Value) -> StatusCode {
        self.machine(inputs, Method::POST, "", body.to_string().into_bytes())
            .await
            .0
    }

    /// A signed Android build of a version.
    async fn built(&self, name: &str) -> String {
        let (made, asked) = self
            .starts(
                "builds",
                json!({ "app": self.app, "platform": "android", "version": name }),
            )
            .await;
        let inputs = &asked[0]["args"]["inputs"];
        assert_eq!(
            self.machine(inputs, Method::PUT, "/files/aab", b"PK..".to_vec())
                .await
                .0,
            200
        );
        assert_eq!(
            self.says(inputs, json!({ "status": "built", "signed": true }))
                .await,
            200
        );
        id(&ok(made)["items"][0])
    }

    async fn hello(&self, device: &str, platform: &str, have: &str) -> Value {
        let code = self.one("apps", &self.app).await.s("code").to_owned();
        let body = json!({ "device": format!("{device}-0123456789abcdef"), "platform": platform, "version": have, "language": "hi-IN" });
        ok(self
            .h
            .call(
                Method::POST,
                &format!("/api/public/mobile/{ORG}/apps/{code}/hello"),
                Some(body),
                None,
            )
            .await)
    }
}

#[test]
fn versions_are_compared_by_their_numbers() {
    assert!(version("1.10.0") > version("1.9.9"));
    assert_eq!(version("1.2"), version("1.2.0"));
    for wrong in ["1", "1.2.3.4", "1.x", "", "1.99999"] {
        assert_eq!(version(wrong), None, "{wrong}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_is_made_and_put_on_a_phone() {
    let w = World::new().await;
    let app = w.one("apps", &w.app).await;
    assert_eq!(
        (app.s("code").len(), app.f("devices")),
        (12, 0.0),
        "kept by the portal"
    );
    assert_eq!(w.post(HAND, "builds", json!({ "app": w.app })).await.0, 403);
    let (made, asked) = w.starts("builds", json!({ "app": w.app })).await;
    let made = ok(made)["items"].clone();
    assert_eq!(
        (
            made[0]["values"]["label"].as_str(),
            made[1]["values"]["platform"].as_str()
        ),
        (Some("Casa 1.0.0 (1)"), Some("ios"))
    );
    assert_eq!(
        (
            &asked[0]["args"]["owner"],
            &asked[0]["args"]["repo"],
            &asked[0]["args"]["workflow"]
        ),
        (&json!("dash"), &json!("app"), &json!("mobile-app.yml"))
    );
    let inputs = asked[0]["args"]["inputs"].clone();
    assert_eq!(
        (&inputs["task"], &inputs["platform"], &inputs["account"]),
        (&json!("build"), &json!("android"), &json!("mobile"))
    );
    assert_eq!(
        w.post(BOSS, "builds", json!({ "app": w.app })).await.0,
        409,
        "one at a time"
    );

    // The machine reads what to make with its key, and only with it.
    let (status, what) = w.machine(&inputs, Method::GET, "", vec![]).await;
    let what: Value = serde_json::from_slice(&what).unwrap();
    assert_eq!(
        (
            status.as_u16(),
            &what["id"],
            &what["version"],
            &what["app"]["color"],
            &what["app"]["kind"]
        ),
        (
            200,
            &json!("in.casa.food"),
            &json!("1.0.0"),
            &json!("#aa3300"),
            &json!("food")
        )
    );
    assert_eq!(
        w.machine(&inputs, Method::GET, "/icon", vec![]).await.1,
        PNG
    );
    let mut other = inputs.clone();
    other["key"] = json!("wrong");
    assert_eq!(w.machine(&other, Method::GET, "", vec![]).await.0, 403);
    let mut other = inputs.clone();
    other["work"] = asked[1]["args"]["inputs"]["work"].clone();
    assert_eq!(
        w.machine(&other, Method::GET, "", vec![]).await.0,
        403,
        "a key is for one work"
    );

    assert_eq!(
        w.says(
            &inputs,
            json!({ "status": "running", "runUrl": "https://github.com/dash/app/actions/runs/1" })
        )
        .await,
        200
    );
    let build = id(&made[0]);
    assert_eq!(w.one("builds", &build).await.s("status"), "running");
    assert_eq!(
        w.machine(&inputs, Method::PUT, "/files/apk", b"<html>".to_vec())
            .await
            .0,
        422
    );
    assert_eq!(
        w.machine(&inputs, Method::PUT, "/files/exe", b"PK..".to_vec())
            .await
            .0,
        422
    );
    for again in [b"PK-1", b"PK-2"] {
        assert_eq!(
            w.machine(&inputs, Method::PUT, "/files/apk", again.to_vec())
                .await
                .0,
            200
        );
    }
    assert_eq!(
        w.says(&inputs, json!({ "status": "built", "log": "done" }))
            .await,
        200
    );
    let b = w.one("builds", &build).await;
    assert_eq!(
        (b.s("status"), b.s("log"), b.yes("signed"), b.s("runUrl")),
        (
            "built",
            "done",
            false,
            "https://github.com/dash/app/actions/runs/1"
        )
    );
    assert_eq!(
        w.says(&inputs, json!({ "status": "failed" })).await,
        403,
        "its key is over"
    );

    let url = ok(w
        .post(HAND, &format!("builds/{build}/link/apk"), json!({}))
        .await)["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = &url[url.find("/api/").unwrap()..];
    let (status, bytes) =
        w.h.with_headers(Method::GET, path, Body::empty(), &[])
            .await;
    assert_eq!(
        (status.as_u16(), bytes.as_slice()),
        (200, b"PK-2".as_slice())
    );
    assert_eq!(w.h.get("/api/public/mobile/files/nothing").await.0, 404);
    assert_eq!(
        w.post(HAND, &format!("builds/{build}/link/ipa"), json!({}))
            .await
            .0,
        409
    );

    // The iPhone build makes no file; a cancelled one hears nothing more.
    let ios = asked[1]["args"]["inputs"].clone();
    assert_eq!(w.says(&ios, json!({ "status": "built" })).await, 200);
    assert_eq!(
        w.one("builds", &id(&made[1])).await.s("error"),
        "The machine made no file."
    );
    let (made, asked) = w
        .starts(
            "builds",
            json!({ "app": w.app, "platform": "ios", "version": "1.1" }),
        )
        .await;
    let next = id(&ok(made)["items"][0]);
    assert_eq!(w.one("builds", &next).await.f("number"), 2.0);
    ok(w.post(BOSS, &format!("builds/{next}/cancel"), json!({}))
        .await);
    assert_eq!(
        w.post(BOSS, &format!("builds/{next}/cancel"), json!({}))
            .await
            .0,
        409
    );
    assert_eq!(
        w.says(&asked[0]["args"]["inputs"], json!({ "status": "failed" }))
            .await,
        403
    );
    let studio = ok(w.call(HAND, Method::GET, "mobile/studio", json!({})).await);
    assert_eq!(
        (
            studio["apps"].as_array().unwrap().len(),
            studio["builds"].as_array().unwrap().len()
        ),
        (1, 3)
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_made_says_why() {
    let w = World::new().await;
    for (more, field) in [
        (json!({ "platform": "web" }), "platform"),
        (json!({ "version": "one" }), "version"),
    ] {
        let mut ask = json!({ "app": w.app });
        ask.as_object_mut().unwrap().extend(vals(more));
        assert!(w.post(BOSS, "builds", ask).await.1["fields"][field].is_string());
    }
    let bare = id(&ok(w
        .save(
            BOSS,
            json!({ "name": "Bare", "kind": "crm", "account": "own", "active": true }),
        )
        .await));
    assert_eq!(
        w.post(BOSS, "builds", json!({ "app": bare })).await.1["fields"]["app"],
        "First give the app its icon under Apps."
    );
    assert_eq!(
        w.save(
            HAND,
            json!({ "name": "Mine", "kind": "shop", "account": "own" })
        )
        .await
        .0,
        403
    );
    let turned = json!({ "name": "Odd", "kind": "shop", "account": "own", "minVersion": "2.0", "latest": "1.9" });
    assert!(w.save(BOSS, turned).await.1["fields"]["minVersion"].is_string());

    let who = Actor::person(BOSS);
    let icon = w.one("apps", &w.app).await.values["icon"].clone();
    patch(
        &w.h.records,
        ORG,
        "apps",
        &bare,
        &vals(json!({ "icon": icon })),
        &who,
    )
    .await
    .unwrap();
    for (platform, what) in [
        ("ios", "iPhone bundle ID"),
        ("android", "Android application ID"),
    ] {
        let said = w
            .post(BOSS, "builds", json!({ "app": bare, "platform": platform }))
            .await;
        assert_eq!(
            said.1["fields"]["platform"],
            format!("First give the app its {what} under Apps.")
        );
    }

    // GitHub says no: the build says so.
    let no = |_: &Value| Err("GitHub: 404".to_owned());
    let ask = w.post(
        BOSS,
        "builds",
        json!({ "app": w.app, "platform": "android" }),
    );
    let made = ok(serve(&LINE, &w.h, ORG, ask, no).await.0);
    assert_eq!(
        (
            &made["items"][0]["values"]["status"],
            &made["items"][0]["values"]["error"]
        ),
        (&json!("failed"), &json!("GitHub: 404"))
    );

    // The machine says it broke, or never says anything.
    let (made, asked) = w
        .starts("builds", json!({ "app": w.app, "platform": "android" }))
        .await;
    let broken = id(&ok(made)["items"][0]);
    let long = "x".repeat(20_000);
    assert_eq!(w.says(&asked[0]["args"]["inputs"], json!({ "status": "failed", "error": "No key", "log": long, "runUrl": "https://evil.test" })).await, 200);
    let b = w.one("builds", &broken).await;
    assert_eq!(
        (b.s("error"), b.s("log").len(), b.s("runUrl")),
        ("No key", 15_000, "")
    );
    let (made, _) = w
        .starts("builds", json!({ "app": w.app, "platform": "android" }))
        .await;
    let lost = id(&ok(made)["items"][0]);
    round(&w.h.records, ORG).await.unwrap();
    assert_eq!(w.one("builds", &lost).await.s("status"), "queued");
    let old = mongodb::bson::DateTime::from_millis(now_ms() - 5 * 3_600_000);
    w.h.records
        .coll("builds")
        .update_one(doc! { "_id": &lost }, doc! { "$set": { "createdAt": old } })
        .await
        .unwrap();
    round(&w.h.records, ORG).await.unwrap();
    let b = w.one("builds", &lost).await;
    assert_eq!(
        (b.s("status"), b.s("error")),
        ("failed", "The machine never answered. Start it again."),
        "{}",
        b.created_at
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_release_needs_a_yes_and_can_be_halted() {
    let w = World::new().await;
    let build = w.built("1.2.0").await;
    let ask = |track: &str, percent: u8| json!({ "build": build, "track": track, "percent": percent, "note": "Faster" });

    // Testers get it at once.
    let (r, asked) = w.starts("releases", ask("internal", 0)).await;
    let r = id(&ok(r));
    let inputs = asked[0]["args"]["inputs"].clone();
    assert_eq!(inputs["task"], "send");
    let what: Value =
        serde_json::from_slice(&w.machine(&inputs, Method::GET, "", vec![]).await.1).unwrap();
    assert_eq!(
        (
            &what["track"],
            &what["id"],
            &what["version"],
            &what["number"]
        ),
        (
            &json!("internal"),
            &json!("in.casa.food"),
            &json!("1.2.0"),
            &json!(1.0)
        )
    );
    assert_eq!(
        w.machine(&inputs, Method::GET, "/file", vec![]).await.1,
        b"PK.."
    );
    assert_eq!(w.says(&inputs, json!({ "status": "running" })).await, 200);
    assert_eq!(w.says(&inputs, json!({ "status": "live" })).await, 200);
    assert_eq!(w.one("releases", &r).await.s("status"), "live");
    assert_eq!(
        w.one("apps", &w.app).await.s("latest"),
        "",
        "testers are not everyone"
    );
    assert_eq!(w.post(HAND, "releases", ask("internal", 0)).await.0, 409);

    // Everyone: a member asks, an owner decides.
    for (n, field) in [
        (ask("beta", 10), "track"),
        (ask("production", 0), "percent"),
        (
            json!({ "build": build, "track": "internal", "note": "x".repeat(501) }),
            "note",
        ),
    ] {
        assert!(w.post(HAND, "releases", n).await.1["fields"][field].is_string());
    }
    let r = id(&ok(w.post(HAND, "releases", ask("production", 10)).await));
    let at = |what: &str| format!("releases/{r}/{what}");
    assert_eq!(
        w.post(HAND, &at("decide"), json!({ "yes": true })).await.0,
        403
    );
    ok(w.post(
        BOSS,
        &at("decide"),
        json!({ "yes": false, "why": "Not on a Friday" }),
    )
    .await);
    assert_eq!(
        w.post(BOSS, &at("decide"), json!({ "yes": true })).await.0,
        409
    );
    let r = id(&ok(w.post(HAND, "releases", ask("production", 10)).await));
    let at = |what: &str| format!("releases/{r}/{what}");
    let (said, asked) = w.starts(&at("decide"), json!({ "yes": true })).await;
    assert_eq!(ok(said)["values"]["decidedBy"], BOSS);
    assert_eq!(
        w.says(&asked[0]["args"]["inputs"], json!({ "status": "live" }))
            .await,
        200
    );
    assert_eq!(
        w.one("apps", &w.app).await.s("latest"),
        "",
        "only a tenth has it"
    );

    // To half, halted, on again, to everyone.
    for (percent, task, word) in [
        (50, "percent", "live"),
        (0, "halt", "halted"),
        (100, "percent", "live"),
    ] {
        let (said, asked) = w
            .starts(&at("percent"), json!({ "percent": percent }))
            .await;
        ok(said);
        assert_eq!(asked[0]["args"]["inputs"]["task"], task);
        assert_eq!(
            w.says(&asked[0]["args"]["inputs"], json!({ "status": word }))
                .await,
            200
        );
        assert_eq!(w.one("releases", &r).await.s("status"), word);
    }
    assert_eq!(w.one("apps", &w.app).await.s("latest"), "1.2.0");
    assert_eq!(
        w.post(BOSS, &at("percent"), json!({ "percent": 0 }))
            .await
            .0,
        409,
        "everyone has it"
    );
    assert!(
        w.post(BOSS, &at("percent"), json!({ "percent": 20 }))
            .await
            .1["fields"]["percent"]
            .is_string()
    );

    // The store says no; an unsigned build never gets there.
    let next = w.built("1.3.0").await;
    let (r, asked) = w
        .starts("releases", json!({ "build": next, "track": "internal" }))
        .await;
    let r = id(&ok(r));
    assert_eq!(
        w.says(
            &asked[0]["args"]["inputs"],
            json!({ "status": "failed", "error": "Version code 2 has already been used." })
        )
        .await,
        200
    );
    assert_eq!(
        w.one("releases", &r).await.s("error"),
        "Version code 2 has already been used."
    );
    assert_eq!(
        w.post(
            BOSS,
            &format!("releases/{r}/percent"),
            json!({ "percent": 50 })
        )
        .await
        .0,
        409
    );
    let no = |_: &Value| Err("GitHub: 401".to_owned());
    let said = serve(
        &LINE,
        &w.h,
        ORG,
        w.post(
            BOSS,
            "releases",
            json!({ "build": next, "track": "internal" }),
        ),
        no,
    )
    .await
    .0;
    assert_eq!(ok(said)["values"]["error"], "GitHub: 401");
    let who = Actor::person(BOSS);
    patch(
        &w.h.records,
        ORG,
        "builds",
        &next,
        &vals(json!({ "signed": false })),
        &who,
    )
    .await
    .unwrap();
    assert_eq!(
        w.post(
            BOSS,
            "releases",
            json!({ "build": next, "track": "internal" })
        )
        .await
        .0,
        409
    );
    patch(
        &w.h.records,
        ORG,
        "releases",
        &r,
        &vals(json!({ "platform": "ios" })),
        &who,
    )
    .await
    .unwrap();
    assert_eq!(
        w.post(
            BOSS,
            &format!("releases/{r}/percent"),
            json!({ "percent": 50 })
        )
        .await
        .0,
        409
    );

    // The id of a made app stays.
    let mut v = w.one("apps", &w.app).await;
    v.values.insert("androidId".into(), json!("in.casa.other"));
    let body = json!({ "values": v.values, "version": v.version });
    assert_eq!(
        w.call(BOSS, Method::PUT, &format!("m/apps/{}", w.app), body)
            .await
            .0,
        409
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn phones_say_hello_and_hear_of_updates() {
    let w = World::new().await;
    let who = Actor::person(BOSS);
    let new = json!({ "latest": "1.4.0", "minVersion": "1.2.0", "updateNote": "Pay by UPI" });
    patch(&w.h.records, ORG, "apps", &w.app, &vals(new), &who)
        .await
        .unwrap();
    for (have, update) in [
        ("1.1.9", "must"),
        ("1.2.0", "offer"),
        ("1.4.0", "none"),
        ("1.10.0", "none"),
    ] {
        assert_eq!(
            w.hello("one", "android", have).await["update"],
            update,
            "{have}"
        );
    }
    let said = w.hello("two", "ios", "1.4.0").await;
    assert_eq!(
        (&said["kind"], &said["note"], &said["storeUrl"]),
        (&json!("food"), &json!("Pay by UPI"), &json!(""))
    );
    // Something that is no version is answered, but not kept.
    w.hello("three", "android", "next").await;
    round(&w.h.records, ORG).await.unwrap();
    assert_eq!(w.one("apps", &w.app).await.f("devices"), 2.0);
    let phones = w.h.records.db.collection::<Document>("devices");
    phones
        .update_many(
            doc! { "values.platform": "ios" },
            doc! { "$set": { "values.seenAt": stamp(now_ms() - 100 * crate::DAY_MS) } },
        )
        .await
        .unwrap();
    round(&w.h.records, ORG).await.unwrap();
    assert_eq!(
        (
            phones.count_documents(doc! {}).await.unwrap(),
            w.one("apps", &w.app).await.f("devices")
        ),
        (1, 1.0)
    );
    let missing = json!({ "device": "x", "platform": "ios", "version": "1.0" });
    assert_eq!(
        w.h.call(
            Method::POST,
            "/api/public/mobile/acme/apps/none/hello",
            Some(missing),
            None
        )
        .await
        .0,
        404
    );

    let mut mcp = w.h.mcp().await;
    let studio = mcp
        .call("mobile_studio", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(studio["apps"][0]["values"]["name"], "Casa");
    let build = mcp.call(
        "mobile_build",
        json!({ "org": ORG, "reason": "A new version", "app": w.app, "platform": "android" }),
    );
    let build = serve(&LINE, &w.h, ORG, build, |_| Ok(json!({})))
        .await
        .0
        .unwrap();
    let ask = json!({ "org": ORG, "reason": "Testers wait", "confirm": true, "build": id(&build["items"][0]), "track": "internal" });
    assert!(
        mcp.call("mobile_release", ask).await.is_err(),
        "it is not ready"
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn phones_tell_what_broke_without_saying_who() {
    let w = World::new().await;
    let code = w.one("apps", &w.app).await.s("code").to_owned();
    let tell = async |code: &str, body: Value| {
        let path = format!("/api/public/mobile/{ORG}/apps/{code}/crashes");
        let ip = [("x-real-ip", "203.0.113.7")];
        w.h.call_with(Method::POST, &path, Some(body), None, &ip)
            .await
            .0
    };
    let one = json!({ "name": "java.lang.IllegalStateException", "message": "No \"Asha Rao\" at asha@x.test, call 9876543210", "screen": "orders/a1b2?q=asha",
        "stack": "java.lang.IllegalStateException: Asha Rao\n\tat cloud.dashapp.mobile.Shell.draw(Shell.kt:88)\nCaused by: java.io.IOException: 9876543210", "fatal": true, "times": 2 });
    let odd = json!({ "name": " " });
    let body = |version: &str, errors: Vec<Value>| json!({ "device": "d-1", "platform": "ios", "version": version, "model": "iPhone15,3", "os": "iOS 18.1", "errors": errors });
    let step = json!({ "name": "ActionFailed", "message": "The server answered 503 to POST public/dine/acme/me/orders/:id/pay.", "screen": "cart" });
    let many = [vec![odd.clone()], vec![one; 3], vec![step; 6]].concat();
    assert_eq!(tell(&code, body("1.4.0", many)).await, 202);
    // Nothing to pass on: no version, no kind of error. A stranger's app and unknown fields are refused.
    assert_eq!(tell(&code, body("next", vec![odd.clone()])).await, 202);
    assert_eq!(tell(&code, body("1.4.0", vec![odd])).await, 202);
    assert_eq!(tell("none", body("1.4.0", vec![])).await, 404);
    let typed =
        json!({ "device": "d", "platform": "ios", "version": "1.0", "errors": [], "typed": "x" });
    assert_eq!(tell(&code, typed).await, 422);
    // Five calls a minute from one address; one that cannot be read is not counted.
    assert_eq!(tell(&code, body("1.4.0", vec![])).await, 202);
    assert_eq!(tell(&code, body("1.4.0", vec![])).await, 429);

    let sent = w.h.told("mobile.screen-errors.created").await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["platform"], "ios");
    let errors = sent[0]["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 4);
    assert_eq!(
        errors[0],
        json!({
            "name": "java.lang.IllegalStateException", "message": "No [value] at [email], call #", "component": "phone app", "page": "orders/:id", "release": "1.4.0",
            "stack": "Casa (acme), food app · iPhone15,3 · iOS 18.1 · ended the app, 2 times\nat cloud.dashapp.mobile.Shell.draw(Shell.kt:88)\nCaused by: java.io.IOException",
        })
    );
    assert_eq!(
        (&errors[3]["message"], &errors[3]["stack"]),
        (
            &json!("The server answered 503 to POST public/dine/acme/me/orders/:id/pay."),
            &json!(
                "Casa (acme), food app · iPhone15,3 · iOS 18.1 · a step failed and somebody reported it, 1 times"
            )
        )
    );
    let all = sent[0].to_string();
    for secret in ["Asha", "asha@", "q=", "9876543210", "d-1"] {
        assert!(!all.contains(secret), "{secret}: {all}");
    }
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn links_open_an_app_only_when_its_business_said_all_that_is_needed() {
    let w = World::new().await;
    let code = w.one("apps", &w.app).await.s("code").to_owned();
    let at = |file: &str| format!("/api/public/mobile/{ORG}/apps/{code}/{file}");
    let (play, apple) = (at("assetlinks.json"), at("apple-app-site-association"));
    let set = async |v: Value| {
        let app = w.one("apps", &w.app).await;
        let (version, mut all) = (app.version, json!(app.values));
        for (k, v) in v.as_object().unwrap() {
            all[k] = v.clone();
        }
        w.call(
            BOSS,
            Method::PUT,
            &format!("m/apps/{}", w.app),
            json!({ "values": all, "version": version }),
        )
        .await
    };
    let cert = vec!["aB"; 32].join(":");
    // The keys without an address, and the address without keys, are not enough.
    for v in [
        json!({ "androidCert": cert, "iosTeam": "A1B2C3D4E5" }),
        json!({ "linkHost": "shop.casa.in", "androidCert": null, "iosTeam": null }),
    ] {
        ok(set(v).await);
        assert_eq!(w.h.get(&play).await.0, 404);
        assert_eq!(w.h.get(&apple).await.0, 404);
    }
    ok(set(json!({ "androidCert": format!("{cert}, {cert}"), "iosTeam": "A1B2C3D4E5" })).await);
    let said = ok(w.h.get(&play).await);
    let target = &said[0]["target"];
    assert_eq!(target["package_name"], "in.casa.food");
    let upper = cert.to_uppercase();
    assert_eq!(target["sha256_cert_fingerprints"], json!([upper, upper]));
    let said = ok(w.h.get(&apple).await);
    assert_eq!(
        said["applinks"]["details"],
        json!([{ "appIDs": ["A1B2C3D4E5.in.casa.food"], "components": [{ "/": "/app/*" }] }])
    );
    assert_eq!(
        w.h.get("/api/public/mobile/acme/apps/none/assetlinks.json")
            .await
            .0,
        404
    );
    // A build brings both kinds of links along.
    let inputs = w.starts("builds", json!({ "app": w.app })).await.1;
    let work = w
        .machine(&inputs[0]["args"]["inputs"], Method::GET, "", vec![])
        .await
        .1;
    let work: Value = serde_json::from_slice(&work).unwrap();
    assert_eq!(
        (&work["app"]["scheme"], &work["app"]["linkHost"]),
        (
            &json!(format!("dashapp-acme-{code}").to_lowercase()),
            &json!("shop.casa.in")
        )
    );
    // Addresses that are none, or DashApp's own.
    for host in [
        "https://shop.casa.in",
        "casa",
        "dashapp.cloud",
        "mobile.dashapp.cloud",
    ] {
        let said = set(json!({ "linkHost": host })).await;
        assert!(said.1["fields"]["linkHost"].is_string(), "{host} {said:?}");
    }
    w.h.drop().await;
}
