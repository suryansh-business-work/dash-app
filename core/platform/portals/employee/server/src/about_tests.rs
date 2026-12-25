//! How people work, what they show of themselves, their exit and their choice of notices (see `people.rs`,
//! `notices.rs` and `tests.rs`). What HR says arrives as its events.

use crate::tests::{ORG, World, world, world_that};
use axum::body::Body;
use axum::http::{Method, StatusCode};
use portal_engine::calendar::{add_days, weekday};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView};
use portal_engine::testing::sso;
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const GONE: StatusCode = StatusCode::NOT_FOUND;
const ASHA: &str = "asha@acme.com";
const RAVI: &str = "ravi@acme.com";
const MEERA: &str = "meera@acme.com";
const DETAILS: &str = "hr.people-details.updated";
/// One transparent pixel.
const PHOTO: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

impl World {
    async fn put(&self, who: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::PUT, path, Some(body)).await
    }

    /// The status and the type of somebody's photo.
    async fn photo_of(&self, who: Option<&str>, email: &str) -> (StatusCode, String) {
        let path = format!("/api/o/{ORG}/me/people/{email}/photo");
        let res = self
            .h
            .raw(Method::GET, &path, Body::empty(), None, who)
            .await;
        let kind = res.headers().get("content-type");
        let kind = kind.map_or("", |k| k.to_str().unwrap()).to_owned();
        (res.status(), kind)
    }

    /// Changes a record as a reaction (from HR) would.
    pub async fn set(&self, module: &str, r: &RecordView, set: Value) {
        let mut values = r.values.clone();
        values.extend(set.as_object().unwrap().clone());
        let by = Actor::person("hr@events");
        let saved = self
            .h
            .records
            .update(ORG, module, &r.id, &values, r.version, &by);
        saved.await.unwrap();
    }
}

fn details(values: Value) -> Value {
    let mut all = json!({ "employee": ASHA, "position": "Designer", "team": "Brand", "shift": "Early",
        "hoursPerDay": 8, "workDays": ["sun", "mon", "tue", "wed", "thu"], "country": "ae", "city": "Dubai",
        "workFrom": "hybrid", "bio": "I draw", "links": [], "photo": "", "leaveNotOffered": ["unpaid"] });
    for (key, value) in values.as_object().unwrap() {
        all[key] = value.clone();
    }
    all
}

/// A Friday at least a week away, with its Sunday in the same year.
fn friday(today: &str) -> String {
    let mut d = add_days(today, 7);
    while weekday(&d) != Some(5) || add_days(&d, 2)[..4] != d[..4] {
        d = add_days(&d, 1);
    }
    d
}

#[tokio::test]
async fn what_hr_says_about_a_persons_work_decides_their_days() {
    let w = world().await;
    let fri = friday(&w.day().await);
    let sun = add_days(&fri, 2);
    let late = Envelope::new(
        DETAILS,
        "hr",
        ORG,
        "hr@acme.com",
        0,
        json!({ "id": "p1", "values": details(json!({ "team": "Old" })) }),
    );
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    w.hears(DETAILS, "p1", &[], details(json!({}))).await;
    w.h.send(late).await;
    let me = w.see(&w.asha, "/me").await;
    assert_eq!(me["work"]["team"], "Brand", "an older event comes too late");
    assert_eq!(me["work"]["position"], "Designer");
    assert_eq!(me["rules"]["weeklyOffs"], json!([5, 6]));
    let codes = me["leaveTypes"].to_string();
    assert!(
        codes.contains("casual") && !codes.contains("unpaid"),
        "{codes}"
    );

    let ask = |kind: &str| json!({ "leaveType": kind, "startDate": fri, "endDate": sun });
    let (_, p) = w.post(&w.asha, "/me/leave/preview", ask("casual")).await;
    assert_eq!(p["days"], 1.0, "only the Sunday is a working day: {p}");
    let (_, p) = w.post(&w.ravi, "/me/leave/preview", ask("casual")).await;
    assert_eq!(p["days"], 1.0, "only the Friday for Ravi: {p}");
    assert_eq!(p["dates"][0][0], json!(fri));
    let (_, p) = w.post(&w.asha, "/me/leave/preview", ask("unpaid")).await;
    assert_eq!(p["problem"], "Unpaid is not offered where you work");

    let local = json!({ "title": "City day", "date": sun, "optional": false, "cancelled": false, "cities": ["Dubai"] });
    w.hears("hr.holidays.created", "h1", &[], local).await;
    let path = format!("/me/calendar?month={}", &sun[..7]);
    for (who, days) in [(&w.asha, 1), (&w.ravi, 0)] {
        let cal = w.see(who, &path).await;
        assert_eq!(cal["holidays"].as_array().unwrap().len(), days, "{cal}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn colleagues_see_what_a_person_shows_and_nothing_private() {
    let w = world().await;
    let secret = details(json!({ "photo": PHOTO, "workNote": "Cares for a parent" }));
    w.hears(DETAILS, "p1", &[], secret).await;
    w.hears(DETAILS, "p9", &[], json!({ "team": "Nobody" }))
        .await;
    let all = w.see(&w.ravi, "/me/directory").await;
    assert_eq!(all["teams"], json!(["Brand"]));
    let names: Vec<&str> = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["name"].as_str())
        .collect();
    assert_eq!(names, ["Asha Rao", "Meera Iyer", "Ravi Kumar"]);
    let asha = &all["items"][0];
    assert_eq!(asha["manager"], "Meera Iyer");
    assert_eq!(asha["bio"], "I draw");
    assert!(asha["photo"].is_string());
    assert_eq!(all["items"][2]["photo"], Value::Null);
    let text = portal_engine::testing::said(&all);
    for private in ["Cares for", "HDFC", "9012", "base64", "hoursPerDay"] {
        assert!(!text.contains(private), "{private}");
    }
    let seen = w.photo_of(Some(&w.ravi), ASHA).await;
    assert_eq!(seen, (OK, "image/png".to_owned()));
    assert_eq!(w.photo_of(Some(&w.ravi), MEERA).await.0, GONE);
    assert_ne!(w.photo_of(None, ASHA).await.0, OK);
    let stranger = sso("eve@else.com", false);
    assert_ne!(w.photo_of(Some(&stranger), ASHA).await.0, OK);
    let (s, _) = w.call(&stranger, Method::GET, "/me/directory", None).await;
    assert_ne!(s, OK, "another organization's people stay out");
    w.h.drop().await;
}

#[tokio::test]
async fn a_person_changes_what_they_show_and_hr_hears_it() {
    let w = world_that(true).await;
    let link = |label: &str, url: &str| json!({ "label": label, "url": url });
    let many: Vec<Value> = (0..9).map(|_| link("A", "https://a.example")).collect();
    for (body, fields) in [
        (json!({ "bio": "x".repeat(601) }), &["bio"][..]),
        (
            json!({ "links": [link("", "http://a.example")] }),
            &["links.0.label", "links.0.url"],
        ),
        (json!({ "links": many }), &["links"]),
        (
            json!({ "photo": "data:image/png;base64,SGVsbG8=" }),
            &["photo"],
        ),
        (json!({ "photo": "hello" }), &["photo"]),
    ] {
        let (s, v) = w.put(&w.asha, "/me/about", body).await;
        assert_eq!(s, WRONG, "{v}");
        for f in fields {
            assert!(v["fields"][f].is_string(), "{f}: {v}");
        }
    }
    let body = json!({ "bio": " I draw ", "links": [link("Work", "https://a.example/asha")], "photo": PHOTO });
    let (s, v) = w.put(&w.asha, "/me/about", body).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["work"]["bio"], "I draw");
    assert!(v["work"]["photo"].is_string());
    let (_, v) = w.put(&w.asha, "/me/about", json!({ "photo": "" })).await;
    assert_eq!(v["work"]["photo"], Value::Null);
    assert_eq!(
        v["work"]["links"][0]["label"], "Work",
        "what is left out stays"
    );
    let told = w.h.told("employee.about-me.updated").await;
    assert_eq!(told.len(), 2);
    let last = told.iter().find(|v| v.get("bio").is_none());
    assert_eq!(last, Some(&json!({ "employee": ASHA, "photo": "" })));

    let gone = w.only("profiles", "email", RAVI).await;
    w.set("profiles", &gone, json!({ "status": "exited" }))
        .await;
    let (s, _) = w.put(&w.ravi, "/me/about", json!({ "bio": "Bye" })).await;
    assert_ne!(s, OK, "who left changes nothing");
    w.h.drop().await;
}

#[tokio::test]
async fn each_person_chooses_which_notices_come_and_how() {
    let w = world().await;
    let path = "/me/notices/settings";
    let all = w.see(&w.asha, path).await;
    let kind = |all: &Value, k: &str| {
        all["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == k)
            .unwrap()
            .clone()
    };
    let leave = kind(&all, "leave");
    assert_eq!(
        (&leave["bell"], &leave["email"], &leave["canEmail"]),
        (&json!(true), &json!(true), &json!(true))
    );
    assert_eq!(kind(&all, "news")["canEmail"], false);
    assert_eq!(kind(&all, "bank")["fixed"], true);
    let off = json!({ "bell": false, "email": false });
    for bad in ["bank", "weather"] {
        let (s, _) = w.put(&w.asha, path, json!({ "ways": { bad: off } })).await;
        assert_eq!(s, WRONG, "{bad}");
    }
    let mail = json!({ "bell": false, "email": true });
    let ways = json!({ "ways": { "target": off, "hr": mail, "news": mail } });
    let (s, v) = w.put(&w.asha, path, ways).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(
        kind(&v, "news")["email"],
        false,
        "news never comes by email"
    );
    assert_eq!(kind(&w.see(&w.ravi, path).await, "target")["bell"], true);

    let target = |who: &str| json!({ "title": "Ten deals", "employee": who, "month": "2026-12", "status": "assigned" });
    w.hears("hr.targets.created", "t1", &[], target(ASHA)).await;
    w.hears("hr.targets.created", "t2", &[], target(RAVI)).await;
    assert_eq!(w.told(ASHA).await.len(), 0, "switched off");
    assert_eq!(w.told(RAVI).await.len(), 1);

    let notice = json!({ "kind": "urgent", "title": "Office closed", "text": "Work from home", "to": [ASHA, RAVI, "someone@else.com"] });
    w.hears("hr.notices.created", "n1", &[], notice).await;
    let asha = w.only("notices", "to", ASHA).await;
    assert_eq!(asha.values["subject"], "Urgent: Office closed");
    assert_eq!(asha.values["channel"], "email");
    assert!(asha.values["readAt"].is_string(), "the bell stays quiet");
    assert_eq!(
        w.says(RAVI, "Office closed").await,
        1,
        "sent twice, told once"
    );
    assert_eq!(w.told("someone@else.com").await.len(), 0);
    let plain = json!({ "kind": "general", "title": "Picnic", "to": [RAVI] });
    w.hears("hr.notices.created", "n2", &[], plain).await;
    assert_eq!(w.says(RAVI, "Picnic").await, 1);
    let flow = json!({ "recipient": RAVI, "title": "Deal won", "text": "Say thanks", "link": "https://x.example/d" });
    w.hears("workflows.notices.created", "w1", &[], flow).await;
    assert_eq!(w.says(RAVI, "Deal won").await, 1);
    let outside = json!({ "recipient": "someone@else.com", "title": "Deal lost" });
    w.hears("workflows.notices.created", "w2", &[], outside)
        .await;
    assert_eq!(w.told("someone@else.com").await.len(), 0);
    w.h.drop().await;
}

#[tokio::test]
async fn an_exit_shows_how_far_it_is_and_hr_hears_of_a_finished_checklist() {
    let w = world().await;
    w.boss().await;
    let exit = |stage: &str| json!({ "employee": ASHA, "stage": stage, "resignedOn": "2026-12-01", "lastDay": "2026-12-31", "reason": "Moving away" });
    assert_eq!(w.see(&w.asha, "/me/checklists").await["exit"], Value::Null);
    w.hears("hr.exits.updated", "e1", &[], exit("resigned"))
        .await;
    w.hears("hr.exits.updated", "e1", &[], exit("approved"))
        .await;
    let page = w.see(&w.asha, "/me/checklists").await;
    assert_eq!(
        page["exit"],
        json!({ "stage": "approved", "resignedOn": "2026-12-01", "lastDay": "2026-12-31" })
    );
    assert_eq!(w.says(ASHA, "Your exit is approved").await, 1);
    assert_eq!(w.see(&w.ravi, "/me/checklists").await["exit"], Value::Null);
    w.hears("hr.exits.updated", "e1", &[], exit("withdrawn"))
        .await;
    assert_eq!(w.see(&w.asha, "/me/checklists").await["exit"], Value::Null);

    let list = |status: &str| json!({ "title": "Joining", "employee": ASHA, "employeeName": "Asha Rao", "purpose": "joining", "status": status, "items": "[]" });
    w.hears("hr.checklists.created", "c1", &[], list("open"))
        .await;
    assert_eq!(w.says("boss@acme.com", "Checklist finished").await, 0);
    w.hears("hr.checklists.updated", "c1", &["status"], list("done"))
        .await;
    assert_eq!(
        w.says("boss@acme.com", "Checklist finished for Asha Rao: Joining")
            .await,
        1
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_tools_show_colleagues_and_change_only_the_own_record() {
    let w = world().await;
    w.ai_for_everyone().await;
    w.hears(DETAILS, "p1", &[], details(json!({ "photo": PHOTO })))
        .await;
    let mut asha = w.h.mcp_as(ORG, ASHA, true).await;
    let own = json!({ "org": ORG });
    let all = asha.call("list_colleagues", own.clone()).await.unwrap();
    assert_eq!(all["items"].as_array().unwrap().len(), 3);
    assert!(!all.to_string().contains("base64"));
    let work = asha
        .call("get_my_work_arrangement", own.clone())
        .await
        .unwrap();
    assert_eq!(work["shift"], "Early");
    let bio = json!({ "org": ORG, "reason": "Asked to", "bio": "I paint", "links": [{ "label": "Work", "url": "https://a.example" }] });
    let v = asha.call("change_my_bio", bio).await.unwrap();
    assert_eq!(
        (&v["bio"], &v["links"][0]["label"]),
        (&json!("I paint"), &json!("Work"))
    );
    let change =
        json!({ "org": ORG, "reason": "Asked to", "kind": "leave", "bell": true, "email": false });
    asha.call("change_my_notice_settings", change)
        .await
        .unwrap();
    let ways = asha.call("get_my_notice_settings", own).await.unwrap();
    assert_eq!(ways["items"][0]["email"], false, "{ways}");
    w.h.drop().await;
}
