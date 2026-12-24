//! The portal as its team, riders, customers, the other portals, apps outside and AI apps use it, against a real MongoDB.

use crate::kit::{Get, now_ms, patch, stamp, vals};
use crate::{DEFINITION, Fleet};
use axum::http::{Method, StatusCode};
use dashapp_sdui::testing::{Link, follow};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

const ORG: &str = "acme";
const BOSS: &str = "owner@acme.test";
const HAND: &str = "desk@acme.test";
const RAVI: &str = "ravi@acme.test";
const ASHA: &str = "asha@acme.test";

type Said = (StatusCode, Value);

fn ok(said: Said) -> Value {
    assert!(said.0.is_success(), "{} {}", said.0, said.1);
    said.1
}

fn id(v: &Value) -> String {
    let id = v["id"].as_str();
    id.unwrap_or_else(|| panic!("no id in {v}")).to_owned()
}

/// The problem with one field of a 422.
fn field(said: &Said, name: &str) -> String {
    assert_eq!(said.0, 422, "{}", said.1);
    let why = said.1["fields"][name].as_str();
    why.unwrap_or_else(|| panic!("no {name} in {}", said.1))
        .to_owned()
}

/// A round from the shop to Ida, who lives about two kilometres away.
fn round() -> Value {
    json!({ "reference": "S-7", "email": "ida@example.test", "stops": [
        { "kind": "pickup", "name": "Casa", "address": "1 Hill Road", "lat": 26.85, "lng": 80.95 },
        { "kind": "drop", "name": "Ida Moe", "phone": "+919876543210", "address": "2 Lake Road, 226001", "lat": 26.8635, "lng": 80.95, "cod": 250 },
    ] })
}

/// A fleet with two riders on duty: Ravi next to the shop, Asha a bit further.
struct World {
    h: Harness,
    ravi: String,
    asha: String,
}

impl World {
    async fn new() -> Self {
        let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Fleet))).await;
        for org in [ORG, "other"] {
            h.send(org_event(org, 1, org)).await;
        }
        h.send(member_event(ORG, BOSS, "owner", &["fleet"], 1))
            .await;
        for who in [HAND, RAVI, ASHA] {
            h.send(member_event(ORG, who, "member", &["fleet"], 1))
                .await;
        }
        let mut w = Self {
            h,
            ravi: String::new(),
            asha: String::new(),
        };
        w.ravi = w.make("riders", json!({ "name": "Ravi Kumar", "email": RAVI, "phone": "+919876500001", "vehicle": "bike", "active": true })).await;
        w.asha = w.make("riders", json!({ "name": "Asha", "email": ASHA, "phone": "+919876500002", "vehicle": "bike", "active": true, "payPerJob": 50, "payPerKm": 0 })).await;
        w.make("fees", json!({ "name": "Standard", "base": 40, "freeKm": 1, "perKm": 10, "perStop": 15, "codFee": 5, "active": true })).await;
        w
    }

    async fn on_duty(&self) {
        ok(self
            .ride(
                RAVI,
                "duty",
                json!({ "on": true, "lat": 26.851, "lng": 80.95 }),
            )
            .await);
        ok(self
            .ride(
                ASHA,
                "duty",
                json!({ "on": true, "lat": 26.87, "lng": 80.95 }),
            )
            .await);
    }

    async fn call(&self, who: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        let path = format!("/api/o/{ORG}/{path}");
        self.h
            .call(method, &path, body, Some(&sso(who, false)))
            .await
    }

    async fn post(&self, who: &str, path: &str, body: Value) -> Said {
        self.call(who, Method::POST, &format!("fleet/{path}"), body)
            .await
    }

    async fn ride(&self, who: &str, path: &str, body: Value) -> Said {
        self.post(who, &format!("ride/{path}"), body).await
    }

    async fn get(&self, who: &str, path: &str) -> Value {
        ok(self
            .call(who, Method::GET, &format!("fleet/{path}"), json!({}))
            .await)
    }

    async fn save(&self, module: &str, v: Value) -> Said {
        self.call(
            BOSS,
            Method::POST,
            &format!("m/{module}"),
            json!({ "values": v }),
        )
        .await
    }

    async fn make(&self, module: &str, v: Value) -> String {
        id(&ok(self.save(module, v).await))
    }

    async fn rules(&self, more: Value) {
        let mut rules = self.get(BOSS, "settings").await;
        for (k, v) in more.as_object().unwrap() {
            rules[k] = v.clone();
        }
        ok(self.call(BOSS, Method::PUT, "fleet/settings", rules).await);
    }

    async fn all(&self, module: &str) -> Vec<RecordView> {
        let records = &self.h.records;
        records
            .all(ORG, module, &serde_json::Map::new())
            .await
            .unwrap()
    }

    async fn one(&self, module: &str, id: &str) -> RecordView {
        self.h.records.get(ORG, module, id).await.unwrap().unwrap()
    }

    async fn set(&self, module: &str, id: &str, v: Value) {
        let who = Actor::person("test");
        patch(&self.h.records, ORG, module, id, &vals(v), &who)
            .await
            .unwrap();
    }

    async fn public(&self, method: Method, url: &str, more: &str, body: Value) -> Said {
        let code = url.rsplit('/').next().unwrap();
        let body = (method != Method::GET).then_some(body);
        let path = format!("/api/public/fleet/{ORG}/track/{code}{more}");
        self.h.call(method, &path, body, None).await
    }

    async fn tell(&self, kind: &str, record: &str, v: Value) {
        let data =
            json!({ "id": record, "title": "x", "values": v, "changed": [], "source": null });
        let from = kind.split('.').next().unwrap();
        self.h
            .send(Envelope::new(kind, from, ORG, "system", 0, data))
            .await;
    }

    /// The first offer in a rider's app.
    async fn offer(&self, who: &str) -> Option<String> {
        self.get(who, "ride").await["offers"][0]["id"]
            .as_str()
            .map(str::to_owned)
    }

    /// A job given to Ravi, with the ids of its stops.
    async fn given(&self, job: Value) -> (String, Vec<String>) {
        let page = ok(self.post(HAND, "jobs", job).await);
        let job = id(&page["job"]);
        let to = json!({ "rider": self.ravi });
        ok(self.post(HAND, &format!("jobs/{job}/assign"), to).await);
        let stops = page["stops"].as_array().unwrap().iter().map(id).collect();
        (job, stops)
    }

    async fn code(&self, job: &str) -> String {
        let page = self.get(BOSS, &format!("jobs/{job}")).await;
        page["stops"][1]["code"].as_str().unwrap().to_owned()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_finds_its_rider_and_is_delivered() {
    let w = World::new().await;
    w.on_duty().await;
    let page = ok(w.post(HAND, "jobs", round()).await);
    let job = id(&page["job"]);
    let v = &page["job"]["values"];
    assert_eq!(
        (v["number"].as_str(), v["status"].as_str()),
        (Some("J1001"), Some("offered"))
    );
    // 1.5 km as the crow flies is 2 km by road: 40 + 1 × 10 + 5 for cash.
    assert_eq!(
        (v["km"].as_f64(), v["price"].as_f64(), v["cod"].as_f64()),
        (Some(2.0), Some(55.0), Some(250.0))
    );
    assert!(
        page["stops"][1]["code"].is_null(),
        "a member sees no code: {page}"
    );

    // The nearest is asked first. Their no sends it to the next one.
    assert!(w.offer(ASHA).await.is_none());
    let offer = w.offer(RAVI).await.unwrap();
    assert_eq!(
        w.ride(ASHA, &format!("offers/{offer}"), json!({ "yes": true }))
            .await
            .0,
        404
    );
    ok(
        w.ride(RAVI, &format!("offers/{offer}"), json!({ "yes": false }))
            .await,
    );
    assert_eq!(
        w.ride(RAVI, &format!("offers/{offer}"), json!({ "yes": true }))
            .await
            .0,
        409
    );
    let offer = w.offer(ASHA).await.unwrap();
    let day = ok(w
        .ride(ASHA, &format!("offers/{offer}"), json!({ "yes": true }))
        .await);
    ok(
        w.ride(ASHA, &format!("offers/{offer}"), json!({ "yes": true }))
            .await,
    );
    assert_eq!(day["jobs"][0]["status"], "assigned");
    assert_eq!(
        w.ride(ASHA, "duty", json!({ "on": false })).await.0,
        409,
        "not with a job"
    );

    // First the pickup; then Ida gets her code and the link.
    let (pick, drop) = (
        id(&day["jobs"][0]["stops"][0]),
        id(&day["jobs"][0]["stops"][1]),
    );
    let done = json!({ "status": "done" });
    let early = w.ride(ASHA, &format!("stops/{drop}"), done.clone()).await;
    assert_eq!(early.0, 409, "{}", early.1);
    assert_eq!(
        w.ride(RAVI, &format!("stops/{pick}"), done.clone()).await.0,
        403
    );
    for _ in 0..2 {
        ok(w.ride(ASHA, &format!("stops/{pick}/arrive"), json!({}))
            .await);
        ok(w.ride(ASHA, &format!("stops/{pick}"), done.clone()).await);
    }
    assert_eq!(w.one("jobs", &job).await.s("status"), "picked-up");
    let code = w.code(&job).await;
    let notices = w.all("notices").await;
    let [note] = &notices[..] else {
        panic!("one message")
    };
    let url = w.one("jobs", &job).await.s("trackUrl").to_owned();
    assert!(
        note.s("body").contains(&code) && note.s("body").contains(&url),
        "{}",
        note.s("body")
    );

    // Everybody with the link sees where Asha is, and nothing private.
    ok(
        w.ride(ASHA, "place", json!({ "lat": 26.855, "lng": 80.95 }))
            .await,
    );
    assert_eq!(
        w.ride(ASHA, "place", json!({ "lat": 155, "lng": 80.95 }))
            .await
            .0,
        422
    );
    let seen = ok(w.public(Method::GET, &url, "", json!({})).await);
    assert_eq!(
        (&seen["number"], &seen["rider"]["lat"], &seen["minutes"]),
        (&json!("S-7"), &json!(26.855), &json!(4.0))
    );
    let text = seen.to_string();
    assert!(!text.contains("Lake Road") && !text.contains(&code) && !text.contains("98765432"));
    let early = json!({ "rating": 5 });
    assert_eq!(w.public(Method::POST, &url, "/rate", early).await.0, 409);
    assert_eq!(
        w.public(Method::GET, "x/nothere", "", json!({})).await.0,
        404
    );

    // The door: exact cash, how it was paid, the right code. Then the same again, from an app that heard no answer.
    let at = format!("stops/{drop}");
    let mut proof = json!({ "status": "done", "code": code, "collected": 200, "method": "cash", "receivedBy": "Ida" });
    assert_eq!(
        field(&w.ride(ASHA, &at, proof.clone()).await, "collected"),
        "Collect 250."
    );
    proof["collected"] = json!(250);
    proof["method"] = json!("gold");
    field(&w.ride(ASHA, &at, proof.clone()).await, "method");
    proof["method"] = json!("cash");
    proof["code"] = json!("none");
    field(&w.ride(ASHA, &at, proof.clone()).await, "code");
    proof["code"] = json!(code);
    ok(w.ride(ASHA, &at, proof.clone()).await);
    let day = ok(w.ride(ASHA, &at, proof.clone()).await);
    assert_eq!(
        (&day["rider"]["cash"], &day["today"], &day["open"]),
        (&json!(250.0), &json!(50.0), &json!(50.0))
    );
    proof["status"] = json!("failed");
    proof["why"] = json!("Refused");
    assert_eq!(w.ride(ASHA, &at, proof).await.0, 409);
    let done = w.one("jobs", &job).await;
    assert_eq!(
        (done.s("status"), done.f("collected"), done.f("stopsDone")),
        ("delivered", 250.0, 2.0)
    );
    assert_eq!(w.all("notices").await.len(), 2);

    // Ida rates it, once.
    field(
        &w.public(Method::POST, &url, "/rate", json!({ "rating": 9 }))
            .await,
        "rating",
    );
    ok(w.public(
        Method::POST,
        &url,
        "/rate",
        json!({ "rating": 4, "note": "Quick" }),
    )
    .await);
    assert_eq!(
        w.public(Method::POST, &url, "/rate", json!({ "rating": 1 }))
            .await
            .0,
        409
    );
    let asha = w.one("riders", &w.asha).await;
    assert_eq!((asha.f("rating"), asha.f("ratings")), (4.0, 1.0));
    let seen = ok(w.public(Method::GET, &url, "", json!({})).await);
    assert!(seen["rider"].is_null() && seen["rated"] == true);

    // Only an owner settles, never for more cash than there is.
    let at = format!("riders/{}/settle", w.asha);
    assert_eq!(w.post(HAND, &at, json!({ "cashIn": 250 })).await.0, 403);
    field(&w.post(BOSS, &at, json!({ "cashIn": 251 })).await, "cashIn");
    let made = ok(w.post(BOSS, &at, json!({ "cashIn": 200 })).await);
    assert_eq!(
        (&made["values"]["earned"], &made["values"]["jobs"]),
        (&json!(50.0), &json!(1))
    );
    assert_eq!(w.one("riders", &w.asha).await.f("cash"), 50.0);
    assert_eq!(w.all("earnings").await[0].s("status"), "settled");
    assert_eq!(w.post(BOSS, &at, json!({ "cashIn": 0 })).await.0, 409);
    assert_eq!(w.h.told("fleet.settlements.created").await.len(), 1);
    ok(w.ride(ASHA, "duty", json!({ "on": false })).await);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn offers_run_out_and_the_team_decides() {
    let w = World::new().await;
    let page = ok(w.post(HAND, "jobs", round()).await);
    let job = id(&page["job"]);
    assert_eq!(page["job"]["values"]["status"], "new", "nobody is on duty");
    w.on_duty().await;
    w.h.run_schedules().await;
    assert!(w.offer(RAVI).await.is_some());

    // A second job goes to the other one: one question at a time.
    let other = id(&ok(w.post(HAND, "jobs", round()).await)["job"]);
    assert!(w.offer(ASHA).await.is_some());
    // No answer in time: Ravi's goes to nobody, because Asha is being asked something else.
    let open = w.all("offers").await;
    let mine = open.iter().find(|o| o.s("job") == job).unwrap();
    let past = stamp(now_ms() - 1000);
    w.set("offers", &mine.id, json!({ "until": past })).await;
    w.set("jobs", &job, json!({ "dueAt": past })).await;
    crate::round(w.h.records.clone()).await.unwrap();
    assert_eq!(w.one("offers", &mine.id).await.s("status"), "expired");
    let late = w.one("jobs", &job).await;
    assert!(late.s("status") == "new" && late.yes("late"));

    // The team gives it to Ravi, takes it back, and calls it off.
    let at = |what: &str| format!("jobs/{job}/{what}");
    let page = ok(w
        .post(HAND, &at("assign"), json!({ "rider": w.ravi }))
        .await);
    assert_eq!(page["job"]["values"]["riderName"], "Ravi Kumar");
    let page = ok(w.post(HAND, &at("assign"), json!({})).await);
    assert_eq!(page["job"]["values"]["status"], "new");
    ok(w.post(HAND, &at("offer"), json!({})).await);
    assert_eq!(
        w.post(HAND, &at("assign"), json!({ "rider": "nobody" }))
            .await
            .0,
        404
    );
    ok(
        w.post(HAND, &at("cancel"), json!({ "why": "Changed their mind" }))
            .await,
    );
    assert_eq!(w.post(HAND, &at("cancel"), json!({})).await.0, 409);
    assert_eq!(w.post(HAND, &at("again"), json!({})).await.0, 409);

    // Taking the offered one for somebody else ends the open question.
    ok(w.post(
        HAND,
        &format!("jobs/{other}/assign"),
        json!({ "rider": w.ravi }),
    )
    .await);
    assert!(w.offer(ASHA).await.is_none());
    let board = w.get(HAND, "board").await;
    assert_eq!(
        (
            board["live"].as_array().unwrap().len(),
            board["done"].as_array().unwrap().len()
        ),
        (1, 1)
    );
    let ravi = board["riders"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == json!(w.ravi))
        .unwrap();
    assert_eq!((&ravi["jobs"], &ravi["duty"]), (&json!(1), &json!("on")));
    let map = w.get(HAND, "map").await;
    assert_eq!(
        (
            map["riders"].as_array().unwrap().len(),
            map["stops"].as_array().unwrap().len()
        ),
        (2, 2)
    );
    let stranger =
        w.h.call(
            Method::GET,
            "/api/o/other/fleet/board",
            None,
            Some(&sso(HAND, false)),
        )
        .await;
    assert!(stranger.0.is_client_error(), "{}", stranger.0);
    assert!(w.get(HAND, "ride").await["rider"].is_null(), "no rider");
    let on = json!({ "on": true });
    assert_eq!(w.ride(HAND, "duty", on).await.0, 403);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_goes_wrong_on_the_way() {
    let w = World::new().await;
    w.rules(json!({ "autoOffer": false })).await;
    let (job, stops) = w.given(round()).await;
    let done = json!({ "status": "done" });
    ok(w.ride(RAVI, &format!("stops/{}", stops[0]), done.clone())
        .await);
    // With the goods on the way only an owner calls it off, and nobody else gets it.
    let at = |what: &str| format!("jobs/{job}/{what}");
    assert_eq!(w.post(HAND, &at("cancel"), json!({})).await.0, 403);
    assert_eq!(
        w.post(HAND, &at("assign"), json!({ "rider": w.asha }))
            .await
            .0,
        409
    );

    // Five wrong codes, and only the team can finish the stop.
    let drop = format!("stops/{}", stops[1]);
    let wrong = json!({ "status": "done", "code": "x", "collected": 250, "method": "upi" });
    for _ in 0..5 {
        field(&w.ride(RAVI, &drop, wrong.clone()).await, "code");
    }
    let right =
        json!({ "status": "done", "code": w.code(&job).await, "collected": 250, "method": "upi" });
    assert_eq!(w.ride(RAVI, &drop, right).await.0, 403);
    field(
        &w.ride(RAVI, &drop, json!({ "status": "failed" })).await,
        "why",
    );
    field(
        &w.ride(RAVI, &drop, json!({ "status": "lost" })).await,
        "status",
    );
    let page = ok(w
        .post(
            HAND,
            &drop,
            json!({ "status": "failed", "why": "Nobody home" }),
        )
        .await);
    let v = &page["job"]["values"];
    assert_eq!(
        (&v["status"], &v["why"]),
        (&json!("failed"), &json!("Nobody home"))
    );
    assert_eq!(
        w.all("earnings").await.len(),
        1,
        "the ride is paid all the same"
    );

    // It goes out again, and this time the team says it arrived, paid by UPI.
    let page = ok(w.post(HAND, &at("again"), json!({})).await);
    assert_eq!(
        (
            &page["job"]["values"]["status"],
            &page["stops"][1]["values"]["status"]
        ),
        (&json!("new"), &json!("waiting"))
    );
    ok(w.post(HAND, &at("assign"), json!({ "rider": w.ravi }))
        .await);
    ok(w.post(HAND, &format!("stops/{}", stops[0]), done).await);
    let page = ok(w.post(HAND, &drop, wrong).await);
    assert_eq!(page["job"]["values"]["status"], "delivered");
    assert_eq!(
        w.one("riders", &w.ravi).await.f("cash"),
        0.0,
        "UPI is no cash"
    );

    // Nothing at the shop: the job is over at once, and a rule says that it is not paid.
    w.rules(json!({ "payFailed": false })).await;
    let (_, stops) = w.given(round()).await;
    let shut = json!({ "status": "failed", "why": "The shop is shut" });
    let page = ok(w.post(HAND, &format!("stops/{}", stops[0]), shut).await);
    assert_eq!(page["job"]["values"]["status"], "failed");
    assert_eq!(w.all("earnings").await.len(), 2);

    // A photo or a signature as proof, and a photo where no code could be sent.
    for (rule, key) in [
        ("photo", "photo"),
        ("signature", "signature"),
        ("code", "photo"),
    ] {
        w.rules(json!({ "proof": rule })).await;
        let mut ask = round();
        ask["stops"][1]["cod"] = json!(0);
        ask["stops"][1]["phone"] = json!("");
        let (_, stops) = w.given(ask).await;
        ok(w.ride(
            RAVI,
            &format!("stops/{}", stops[0]),
            json!({ "status": "done" }),
        )
        .await);
        let said = w
            .ride(
                RAVI,
                &format!("stops/{}", stops[1]),
                json!({ "status": "done" }),
            )
            .await;
        field(&said, key);
        let png = [
            0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R',
        ];
        let sso = sso(RAVI, false);
        let up = format!("/api/o/{ORG}/files");
        let file = ok(w.h.upload(&up, "door.png", &png, Some(&sso)).await);
        let mut proof = json!({ "status": "done" });
        proof[key] = file;
        ok(w.ride(RAVI, &format!("stops/{}", stops[1]), proof).await);
        let stop = w.one("stops", &stops[1]).await;
        assert_eq!(stop.s("proof"), key);
        assert!(!stop.values[key].is_null());
    }
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn zones_fees_and_rules() {
    let w = World::new().await;
    let quote = async |j: Value| w.post(HAND, "quote", j).await;
    let plain = ok(quote(round()).await);
    assert_eq!(
        (&plain["price"], &plain["minutes"], &plain["outside"]),
        (&json!(55.0), &json!(14.0), &json!(false))
    );
    w.make("zones", json!({ "name": "Not drawn yet", "active": true }))
        .await;
    assert_eq!(ok(quote(round()).await)["outside"], false);
    let zone = w
        .make(
            "zones",
            json!({ "name": "Centre", "pincodes": ["226001"], "active": true }),
        )
        .await;
    w.make(
        "zones",
        json!({ "name": "Circle", "lat": 26.8635, "lng": 80.95, "radiusKm": 1, "active": true }),
    )
    .await;
    w.make("fees", json!({ "name": "Centre", "zone": zone, "base": 20, "rushFrom": "00:00", "rushUntil": "23:59", "rushPercent": 50, "active": true })).await;
    let near = ok(quote(round()).await);
    assert_eq!(
        (&near["zone"], &near["price"]),
        (&json!("Centre"), &json!(30.0))
    );
    let mut far = round();
    far["stops"][1]["address"] = json!("9 Lake Road");
    assert_eq!(ok(quote(far.clone()).await)["zone"], "Circle");
    far["stops"][1]["lat"] = json!(27.5);
    assert_eq!(ok(quote(far.clone()).await)["outside"], true);
    assert_eq!(
        field(&w.post(HAND, "jobs", far).await, "stops"),
        "This place lies outside your zones."
    );

    // What a job must be.
    for (path, v, name) in [
        ("/stops", json!([]), "stops"),
        ("/stops/0/kind", json!("drop"), "stops"),
        ("/stops/1/kind", json!("door"), "stops"),
        ("/stops/1/name", json!(" "), "stops"),
        ("/stops/1/address", json!(""), "stops"),
        ("/stops/1/lat", Value::Null, "stops"),
        ("/stops/0/cod", json!(10), "stops"),
        ("/stops/1/note", json!("x".repeat(501)), "stops"),
        ("/email", json!("ida"), "email"),
        ("/reference", json!("x".repeat(201)), "reference"),
    ] {
        let mut j = round();
        if path == "/stops/0/cod" {
            j["stops"][0]["cod"] = json!(0);
        }
        if path == "/stops/1/note" {
            j["stops"][1]["note"] = json!("");
        }
        *j.pointer_mut(path).unwrap() = v;
        field(&quote(j).await, name);
    }
    for (key, v) in [("vehicle", json!("rocket")), ("dueAt", json!("soon"))] {
        let mut j = round();
        j[key] = v;
        field(&quote(j).await, key);
    }

    // What an owner may set, and what the generic screens refuse.
    let rules = w.get(BOSS, "settings").await;
    for (key, v) in [
        ("offerSeconds", json!(5)),
        ("mostJobs", json!(0)),
        ("radiusKm", json!(0)),
        ("proof", json!("trust")),
        ("payPerKm", json!(-1)),
    ] {
        let mut r = rules.clone();
        r[key] = v;
        field(&w.call(BOSS, Method::PUT, "fleet/settings", r).await, key);
    }
    field(
        &w.save("fees", json!({ "name": "Odd", "base": -1 })).await,
        "base",
    );
    w.set("riders", &w.ravi, json!({ "cash": 90 })).await;
    let mut v = json!({ "values": w.one("riders", &w.ravi).await.values });
    v["values"]["cash"] = json!(0);
    v["values"]["duty"] = json!("on");
    v["values"]["name"] = json!("Ravi K");
    v["version"] = json!(w.one("riders", &w.ravi).await.version);
    ok(
        w.call(BOSS, Method::PUT, &format!("m/riders/{}", w.ravi), v)
            .await,
    );
    let ravi = w.one("riders", &w.ravi).await;
    assert_eq!(
        (ravi.s("name"), ravi.f("cash"), ravi.s("duty")),
        ("Ravi K", 90.0, "off")
    );
    w.h.drop().await;
}

fn order(status: &str, due: f64) -> Value {
    json!({ "number": "D1001", "kind": "delivery", "status": status, "branch": "b1", "guestName": "Ida Moe", "guestPhone": "+919876543210",
        "address": "2 Lake Road", "lat": 26.8635, "lng": 80.95, "items": "2 × Pizza", "due": due, "cashOnDelivery": true })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restaurant_sends_its_orders() {
    let w = World::new().await;
    w.rules(json!({ "autoOffer": false, "notifyCustomers": true }))
        .await;
    let casa = json!({ "name": "Casa", "address": "1 Hill Road", "phone": "+919876500009", "lat": 26.85, "lng": 80.95 });
    w.tell("dine.branches.created", "b1", casa).await;
    w.tell("dine.orders.created", "o1", order("placed", 500.0))
        .await;
    let mut table = order("accepted", 0.0);
    table["kind"] = json!("dine-in");
    w.tell("dine.orders.created", "o0", table).await;
    assert!(w.all("jobs").await.is_empty());
    for status in ["accepted", "preparing", "ready"] {
        w.tell("dine.orders.updated", "o1", order(status, 743.0))
            .await;
    }
    let jobs = w.all("jobs").await;
    let [job] = &jobs[..] else {
        panic!("one job, not {}", jobs.len())
    };
    assert_eq!(
        (
            job.s("portal"),
            job.s("record"),
            job.s("reference"),
            job.yes("ready"),
            job.f("cod")
        ),
        ("dine", "o1", "D1001", true, 743.0)
    );
    assert_eq!(w.all("stops").await.len(), 2);

    // Paid online meanwhile: nothing to collect.
    w.tell("dine.orders.updated", "o1", order("ready", 0.0))
        .await;
    assert_eq!(w.one("jobs", &job.id).await.f("cod"), 0.0);
    ok(w.post(
        HAND,
        &format!("jobs/{}/assign", job.id),
        json!({ "rider": w.ravi }),
    )
    .await);
    let page = w.get(HAND, &format!("jobs/{}", job.id)).await;
    for s in page["stops"].as_array().unwrap() {
        ok(w.post(
            HAND,
            &format!("stops/{}", id(s)),
            json!({ "status": "done" }),
        )
        .await);
    }
    assert_eq!(w.one("jobs", &job.id).await.s("status"), "delivered");
    assert_eq!(
        w.all("notices").await.len(),
        1,
        "Dine says itself that it arrived"
    );
    assert!(w.h.told("fleet.jobs.updated").await.len() >= 3);

    // A cancelled order takes its job along, also from a restaurant nobody told about.
    let mut gone = order("accepted", 0.0);
    gone["branch"] = json!("b2");
    gone["lat"] = Value::Null;
    w.tell("dine.orders.updated", "o2", gone.clone()).await;
    gone["status"] = json!("cancelled");
    w.tell("dine.orders.updated", "o2", gone).await;
    let last = w.all("jobs").await;
    let last = last.iter().find(|j| j.s("record") == "o2").unwrap();
    assert_eq!(last.s("status"), "cancelled");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_outside_asks_for_deliveries() {
    let w = World::new().await;
    w.on_duty().await;
    let ask = |kind: &str, reference: &str, data: String| json!({ "name": kind, "type": kind, "reference": reference, "client": "c1", "data": data });
    let event = "developers.incoming-events.created";
    for n in ["e1", "e2"] {
        w.tell(
            event,
            n,
            ask("delivery.requested", "X-1", round().to_string()),
        )
        .await;
    }
    w.tell(event, "e3", ask("order.paid", "X-1", "{}".into()))
        .await;
    let jobs = w.all("jobs").await;
    let [job] = &jobs[..] else {
        panic!("one job, not {}", jobs.len())
    };
    assert_eq!(
        (job.s("status"), job.s("reference"), job.s("portal")),
        ("offered", "X-1", "api")
    );

    w.tell(event, "e4", ask("delivery.cancelled", "X-1", String::new()))
        .await;
    w.tell(event, "e5", ask("delivery.cancelled", "X-9", String::new()))
        .await;
    assert_eq!(w.one("jobs", &job.id).await.s("status"), "cancelled");
    assert!(w.offer(RAVI).await.is_none());

    // What is wrong comes back as a failed job with the reason.
    w.tell(event, "e6", ask("delivery.requested", "X-2", "{".into()))
        .await;
    w.tell(
        event,
        "e7",
        ask(
            "delivery.requested",
            "X-3",
            json!({ "stops": [] }).to_string(),
        ),
    )
    .await;
    let failed: Vec<RecordView> = w
        .all("jobs")
        .await
        .into_iter()
        .filter(|j| j.s("status") == "failed")
        .collect();
    assert_eq!(failed.len(), 2);
    assert!(
        failed.iter().any(|j| j.s("why").starts_with("Use 2 to 30")),
        "{:?}",
        failed.iter().map(|j| j.s("why")).collect::<Vec<_>>()
    );
    let again = format!("jobs/{}/again", failed[0].id);
    assert_eq!(w.post(HAND, &again, json!({})).await.0, 409);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ai_apps_dispatch() {
    let w = World::new().await;
    w.rules(json!({ "autoOffer": false })).await;
    let mut mcp = w.h.mcp().await;
    let with = |mut v: Value| {
        v["org"] = json!(ORG);
        v["reason"] = json!("Asked by the owner");
        v
    };
    let ask = |mut v: Value| {
        v["org"] = json!(ORG);
        v
    };
    assert_eq!(
        mcp.call("fleet_quote", ask(round())).await.unwrap()["price"],
        55.0
    );
    let page = mcp.call("fleet_deliver", with(round())).await.unwrap();
    let job = id(&page["job"]);
    mcp.call("fleet_assign", with(json!({ "id": job, "rider": w.ravi })))
        .await
        .unwrap();
    let (pick, drop) = (id(&page["stops"][0]), id(&page["stops"][1]));
    mcp.call(
        "fleet_finish_stop",
        with(json!({ "id": pick, "proof": { "status": "done" } })),
    )
    .await
    .unwrap();
    let seen = mcp
        .call("fleet_track", ask(json!({ "id": job })))
        .await
        .unwrap();
    assert_eq!(seen["status"], "picked-up");
    let failed = json!({ "id": drop, "proof": { "status": "failed", "why": "Refused" } });
    mcp.call("fleet_finish_stop", with(failed)).await.unwrap();
    mcp.call("fleet_again", with(json!({ "id": job })))
        .await
        .unwrap();
    mcp.call("fleet_cancel", with(json!({ "id": job, "confirm": true })))
        .await
        .unwrap();
    let page = mcp
        .call("fleet_job", ask(json!({ "id": job })))
        .await
        .unwrap();
    assert_eq!(page["job"]["values"]["status"], "cancelled");
    let board = mcp.call("fleet_board", ask(json!({}))).await.unwrap();
    assert_eq!(board["riders"].as_array().unwrap().len(), 2);
    let made = mcp
        .call(
            "fleet_settle",
            with(json!({ "rider": w.ravi, "cashIn": 0, "confirm": true })),
        )
        .await
        .unwrap();
    assert_eq!(made["values"]["earned"], 40.0);
    w.h.drop().await;
}

/// The `onClick` of the button with this label, wherever it is in a screen.
fn press<'a>(node: &'a Value, label: &str) -> Option<&'a Value> {
    if node["label"] == label && node["type"] == "button" {
        return node["onClick"].get(0);
    }
    let children = node["children"].as_array()?;
    children.iter().find_map(|c| press(c, label))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_shows_a_rider_their_day_in_their_language() {
    let w = World::new().await;
    let show = async |who: &str, route: &str| w.get(who, &format!("screens/{route}")).await;
    let nobody = show(HAND, "home").await;
    assert_eq!(nobody["root"]["title"], "You are no rider yet");

    let home = show(RAVI, "home").await;
    let start = press(&home["root"], "Start duty").unwrap();
    assert_eq!(start["body"], json!({ "on": true }));
    w.on_duty().await;
    ok(w.post(HAND, "jobs", round()).await);
    let home = show(RAVI, "home").await;
    let yes = press(&home["root"], "Accept").unwrap();
    assert!(home["root"].to_string().contains("Cash to collect"));
    let url = yes["url"].as_str().unwrap().replace("/api/o/acme/", "");
    ok(w.call(RAVI, Method::POST, &url, yes["body"].clone()).await);

    // The pick-up has a map and no phone; the door asks for the money and the code.
    let jobs = show(RAVI, "jobs").await;
    let go = press(&jobs["root"], "Open the next stop").unwrap()["route"].clone();
    let stop = show(RAVI, go.as_str().unwrap()).await;
    assert!(press(&stop["root"], "Call").is_none());
    let map = press(&stop["root"], "Map").unwrap()["url"]
        .as_str()
        .unwrap();
    assert!(map.ends_with("destination=26.85,80.95"), "{map}");
    let have = press(&stop["root"], "I have the goods").unwrap();
    let url = have["url"].as_str().unwrap().replace("/api/o/acme/", "");
    ok(w.call(RAVI, Method::POST, &url, have["body"].clone()).await);
    let over = show(RAVI, go.as_str().unwrap()).await;
    assert!(over["root"].to_string().contains("This stop is finished."));

    let jobs = show(RAVI, "jobs").await;
    let door = press(&jobs["root"], "Open the next stop").unwrap()["route"].clone();
    let door = door.as_str().unwrap();
    let stop = show(RAVI, door).await;
    let call = press(&stop["root"], "Call").unwrap();
    assert_eq!(call["url"], "tel:+919876543210");
    let done = press(&stop["root"], "Delivered").unwrap();
    assert_eq!(
        (&done["body"]["collected"], &done["body"]["code"]),
        (&json!(250.0), &json!("$signal:stop.code"))
    );
    let asha = w
        .call(
            ASHA,
            Method::GET,
            &format!("fleet/screens/{door}"),
            json!({}),
        )
        .await;
    assert_eq!(asha.0, 403);

    // Another way to prove it asks for that instead.
    for (proof, mode) in [("photo", "photo"), ("signature", "signature")] {
        w.rules(json!({ "proof": proof })).await;
        let text = show(RAVI, door).await.to_string();
        assert!(text.contains(&format!("\"mode\":\"{mode}\"")), "{text}");
        assert!(text.contains(&format!("files?module=stops&field={mode}")));
    }
    w.rules(json!({ "proof": "none" })).await;
    let url = format!("fleet/ride/stops/{}", door.split('/').next_back().unwrap());
    let body = json!({ "status": "done", "collected": 250, "method": "cash" });
    ok(w.call(RAVI, Method::POST, &url, body).await);
    assert_eq!(show(RAVI, "jobs").await["root"]["title"], "No jobs");
    let earned = show(RAVI, "earnings").await["root"].to_string();
    assert!(
        earned.contains("Last jobs") && earned.contains("₹250"),
        "{earned}"
    );
    ok(w.post(
        BOSS,
        &format!("riders/{}/settle", w.ravi),
        json!({ "cashIn": 250 }),
    )
    .await);
    let earned = show(RAVI, "earnings").await["root"].to_string();
    assert!(earned.contains("\"Paid\""), "{earned}");

    // A phone in Hindi reads Hindi.
    let sso = format!("{}={}", portal_engine::auth::COOKIE, sso(RAVI, false));
    let headers = [("cookie", sso.as_str()), ("accept-language", "hi-IN")];
    let at = "/api/o/acme/fleet/screens/home";
    let (status, bytes) =
        w.h.with_headers(Method::GET, at, axum::body::Body::empty(), &headers)
            .await;
    assert_eq!(status, 200);
    assert!(String::from_utf8(bytes).unwrap().contains("ड्यूटी ख़त्म करें"));
    let gone = w
        .call(RAVI, Method::GET, "fleet/screens/nothing", json!({}))
        .await;
    assert_eq!(gone.0, 404);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn every_link_of_the_app_opens() {
    let w = World::new().await;
    w.on_duty().await;
    let (_, stops) = w.given(round()).await;
    ok(w.post(HAND, "jobs", round()).await);
    let open = async |who: &str, link: &Link| match link {
        Link::Screen(route) => w.get(who, &format!("screens/{route}")).await,
        Link::List(url) => panic!("the riders' app has no list, yet {url}"),
    };
    let tabs = ["home", "jobs", "earnings"];
    let to = |id: &str| Link::Screen(format!("stop/{id}"));
    let seen = follow(&tabs, |_| false, async |l| open(RAVI, l).await).await;
    assert!(seen.contains(&to(&stops[0])), "{seen:?}");
    let done = json!({ "status": "done" });
    ok(w.ride(RAVI, &format!("stops/{}", stops[0]), done).await);
    let seen = follow(&tabs, |_| false, async |l| open(RAVI, l).await).await;
    assert!(seen.contains(&to(&stops[1])), "{seen:?}");
    // Somebody who is no rider.
    follow(&tabs, |_| false, async |l| open(HAND, l).await).await;
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rider_is_refused_in_their_language() {
    let w = World::new().await;
    w.on_duty().await;
    let (_, stops) = w.given(round()).await;
    let told = async |who: &str, method: Method, path: &str, body: Value| -> Value {
        let key = format!("{}={}", portal_engine::auth::COOKIE, sso(who, false));
        let body = (method != Method::GET).then_some(body);
        let head = [("cookie", key.as_str()), ("accept-language", "hi-IN")];
        let path = format!("/api/o/{ORG}/fleet/{path}");
        let said = w.h.call_with(method, &path, body, None, &head).await;
        assert!(said.0.is_client_error(), "{path}: {} {}", said.0, said.1);
        said.1
    };
    let hindi = |v: &Value| {
        let text = v.as_str().unwrap_or_default();
        assert!(
            text.chars().any(|c| ('\u{900}'..='\u{97f}').contains(&c)),
            "{v}"
        );
    };
    let (pick, drop) = (
        format!("ride/stops/{}", stops[0]),
        format!("ride/stops/{}", stops[1]),
    );
    let done =
        |code: &str| json!({ "status": "done", "code": code, "collected": 250, "method": "cash" });
    for (who, path, body) in [
        (RAVI, "ride/duty", json!({ "on": false })),
        (HAND, "ride/duty", json!({ "on": true })),
        (RAVI, "ride/offers/none", json!({ "yes": true })),
        (RAVI, "ride/stops/none", done("")),
        (ASHA, pick.as_str(), done("")),
        (ASHA, "ride/stops/none/arrive", json!({})),
        (RAVI, drop.as_str(), done("")),
    ] {
        hindi(&told(who, Method::POST, path, body).await["error"]);
    }
    let first = told(RAVI, Method::POST, &drop, done("")).await;
    assert_eq!(first["error"], "पहले Casa से सामान लें।");
    hindi(&told(RAVI, Method::GET, "screens/nothing", json!({})).await["error"]);

    let taken = json!({ "status": "done" });
    ok(w.ride(RAVI, &format!("stops/{}", stops[0]), taken).await);
    let wrong = told(RAVI, Method::POST, &drop, done("no")).await;
    hindi(&wrong["error"]);
    hindi(&wrong["fields"]["code"]);
    let mut less = done("no");
    less["collected"] = json!(1);
    let less = told(RAVI, Method::POST, &drop, less).await;
    assert_eq!(less["fields"]["collected"], "250 लें।");
    // English stays English.
    let plain = w
        .ride(RAVI, &format!("stops/{}", stops[1]), done("no"))
        .await;
    assert!(field(&plain, "code").contains("customer's code"));
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_the_team_gives_away_is_not_offered_as_well() {
    let w = World::new().await;
    w.rules(json!({ "autoOffer": false })).await;
    w.on_duty().await;
    for _ in 0..5 {
        let page = ok(w.post(HAND, "jobs", round()).await);
        let job = id(&page["job"]);
        let to = json!({ "rider": w.ravi });
        let give = format!("jobs/{job}/assign");
        let offer = format!("jobs/{job}/offer");
        let (given, _) = tokio::join!(w.post(HAND, &give, to), w.post(HAND, &offer, json!({})));
        ok(given);
        let now = w.one("jobs", &job).await;
        assert_eq!(now.s("status"), "assigned");
        assert_eq!(now.s("rider"), w.ravi);
        ok(w.post(
            HAND,
            &format!("jobs/{job}/cancel"),
            json!({ "why": "Test" }),
        )
        .await);
    }
}
