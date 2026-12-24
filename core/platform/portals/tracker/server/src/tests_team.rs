//! The pages of the team: who sees what, claims, reports, billing, settings of an organization, and the AI tools.

use crate::store::{ACCESS, DAYS, HOUR, MINUTE, coll, now};
use crate::tests::*;
use crate::tests_device::{set, shoot};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::{Harness, member_event, org_event};
use serde_json::{Value, json};

const ROOT: &str = "root@dashapp.test";

/// Ana worked two intervals today, the second on the project; her token and the day.
pub async fn worked(h: &Harness) -> (String, String, String) {
    let t = connect(h, ANA, "m1").await;
    consent(h, &t).await;
    let body = json!({ "values": { "name": "Website", "client": "Globex", "status": "open" } });
    let (status, made) = ask(h, OWNER, "POST", "/m/projects", Some(body)).await;
    assert!(status < 300, "{made}");
    let (_, list) = app(h, &t, "/projects", None).await;
    let project = list["projects"][0]["id"].as_str().unwrap().to_owned();
    let start = now() - 2 * HOUR;
    let mut on_project = session(2, start + 20 * MINUTE, Some(start + HOUR));
    on_project["project"] = json!(project);
    let sessions = vec![session(1, start, Some(start + 10 * MINUTE)), on_project];
    let (_, out) = sync(
        h,
        &t,
        sessions,
        vec![interval(3, 1, start), interval(4, 2, start + 20 * MINUTE)],
    )
    .await;
    assert_eq!(said(&out["intervals"]), ["stored", "stored"]);
    let day = out["today"]["day"].as_str().unwrap().to_owned();
    (t, day, project)
}

pub async fn events(h: &Harness, kind: &str) -> Vec<Document> {
    let found = coll(&h.records.db, "_outbox").find(doc! {}).await.unwrap();
    let all: Vec<Document> = found.try_collect().await.unwrap();
    all.into_iter()
        .filter(|d| d.to_string().contains(&format!("\"{kind}\"")))
        .collect()
}

async fn mails(h: &Harness, kind: &str) -> Vec<String> {
    let found = h
        .records
        .coll("notices")
        .find(doc! { "values.kind": kind })
        .await
        .unwrap();
    let all: Vec<Document> = found.try_collect().await.unwrap();
    all.iter()
        .map(|d| {
            d.get_document("values")
                .unwrap()
                .get_str("email")
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn people_see_only_what_they_may_and_every_look_is_written_down() {
    let h = desk().await;
    let (t, day, _) = worked(&h).await;
    shoot(&h, &t, 20, now() - 115 * MINUTE).await;
    let one = format!("/day?day={day}&person={ANA}");
    assert_eq!(
        ask(&h, BOB, "GET", &one, None).await.0,
        404,
        "Bob is nobody's manager"
    );
    assert_eq!(ask(&h, BOB, "GET", "/team/live", None).await.0, 403);
    assert_eq!(
        ask(&h, BOB, "GET", "/me", None).await.1["access"],
        Value::Null
    );
    let (_, seen) = ask(&h, LEE, "GET", &one, None).await;
    assert_eq!(
        (
            seen["intervals"].as_array().unwrap().len(),
            &seen["screenshots"][0]["id"]
        ),
        (2, &json!(uuid(20)))
    );
    assert_eq!(
        seen["mayDelete"],
        json!(false),
        "a manager deletes nobody's pictures"
    );
    let picture = format!("/screenshots/{}?person={ANA}", uuid(20));
    let file = async |who: &str| {
        let cookie = portal_engine::testing::sso(who, false);
        let path = format!("/api/o/acme{picture}");
        h.raw(
            axum::http::Method::GET,
            &path,
            axum::body::Body::empty(),
            None,
            Some(&cookie),
        )
        .await
    };
    assert_eq!(file(BOB).await.status(), 404);
    let shown = file(LEE).await;
    assert_eq!(
        (shown.status().as_u16(), &shown.headers()["cache-control"]),
        (200, &"no-store".parse().unwrap())
    );
    file(LEE).await;
    file(ANA).await;
    let (_, me) = ask(&h, ANA, "GET", "/me", None).await;
    assert_eq!(
        me["looks"].as_array().unwrap().len(),
        1,
        "one's own look is nobody's matter"
    );
    assert_eq!(
        (&me["looks"][0]["by"], &me["looks"][0]["times"]),
        (&json!(LEE), &json!(2))
    );
    assert_eq!(ask(&h, LEE, "DELETE", &picture, None).await.0, 403);
    assert_eq!(
        ask(&h, ANA, "DELETE", &picture, None).await.0,
        403,
        "her hour is over"
    );
    assert_eq!(ask(&h, OWNER, "DELETE", &picture, None).await.0, 200);
    assert_eq!(file(ANA).await.status(), 404);

    let (_, live) = ask(&h, LEE, "GET", "/team/live", None).await;
    assert_eq!(
        (
            &live["people"][0]["online"],
            &live["people"][0]["today"]["activeMs"]
        ),
        (&json!(true), &json!(1_080_000))
    );
    let everything: Vec<Document> = coll(&h.records.db, "_outbox")
        .find(doc! {})
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    let everything = format!("{everything:?}");
    assert!(
        !everything.contains("Editor") && !everything.contains(&uuid(20)),
        "no details leave the portal"
    );
    h.drop().await;
}

#[tokio::test]
async fn attendance_and_daily_totals_are_told_once() {
    let h = desk().await;
    let (t, day, _) = worked(&h).await;
    assert_eq!(events(&h, "tracker.attendance.created").await.len(), 1);
    h.run_schedules().await;
    assert_eq!(events(&h, "tracker.daily-totals.created").await.len(), 1);
    crate::hours::publish(&h.records).await.unwrap();
    assert_eq!(
        events(&h, "tracker.daily-totals.updated").await.len(),
        0,
        "nothing changed"
    );
    sync(&h, &t, vec![], vec![interval(5, 2, now() - 80 * MINUTE)]).await;
    assert_eq!(crate::hours::publish(&h.records).await.unwrap(), 1);
    assert_eq!(events(&h, "tracker.daily-totals.updated").await.len(), 1);
    let same = json!({ "employee": ANA, "day": day })
        .as_object()
        .unwrap()
        .clone();
    let total = h.records.all("acme", "daily-totals", &same).await.unwrap();
    assert_eq!(total[0].values["activeMinutes"].as_f64(), Some(27.0));
    set(&h, |s| s["attendance"] = json!(false)).await;
    h.drop().await;
}

/// Makes a day a holiday of the organization.
pub async fn holiday(h: &Harness, day: &str) {
    let body = json!({ "values": { "name": "Founders day", "date": day } });
    let (status, made) = ask(h, OWNER, "POST", "/m/days-off", Some(body)).await;
    assert!(status < 300, "{made}");
}

#[tokio::test]
async fn an_organization_may_keep_days_off_free() {
    let h = desk().await;
    let (t, day, _) = worked(&h).await;
    let may = async || {
        let (_, b) = app(&h, &t, "/heartbeat", Some(beat("stopped"))).await;
        (b["mayRecord"]["ok"].clone(), b["mayRecord"]["code"].clone())
    };
    set(&h, |s| s["work"]["recordDaysOff"] = json!(false)).await;
    assert_eq!(may().await, (json!(true), Value::Null), "a working day");
    holiday(&h, &day).await;
    assert_eq!(may().await, (json!(false), json!("day-off")));
    set(&h, |s| s["work"]["recordDaysOff"] = json!(true)).await;
    assert_eq!(may().await, (json!(true), Value::Null));
    h.drop().await;
}

#[tokio::test]
async fn off_computer_time_counts_once_it_is_approved() {
    let h = desk().await;
    let (t, day, project) = worked(&h).await;
    let claim = |n: u32, minutes: i64| json!({ "id": uuid(n), "day": day, "from": "01:00", "minutes": minutes, "reason": "meeting", "project": project, "note": "Visit" });
    let (status, out) = app(&h, &t, "/claims", Some(claim(30, 45))).await;
    assert_eq!(
        (status, &out["claim"]["status"], &out["claim"]["minutes"]),
        (200, &json!("pending"), &json!(45))
    );
    let id = out["claim"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        app(&h, &t, "/claims", Some(claim(30, 45))).await.1["claim"]["id"],
        json!(id),
        "stored once"
    );
    let odd = json!({ "day": "2199-01-01", "from": "1", "minutes": 0, "reason": "nap", "project": "x", "task": "y", "note": "" });
    let (_, wrong) = ask(&h, ANA, "POST", "/me/claims", Some(odd)).await;
    let keys: Vec<&String> = wrong["fields"].as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "day", "from", "minutes", "note", "project", "reason", "task"
        ]
    );
    let mut on_task = claim(32, 5);
    on_task["task"] = json!("y");
    let (_, wrong) = app(&h, &t, "/claims", Some(on_task)).await;
    assert_eq!(
        wrong["fields"]["task"],
        "Choose an open task of the project."
    );
    let (_, mine) = ask(&h, ANA, "GET", "/me/claims", None).await;
    assert_eq!(
        (
            &mine["claims"][0]["projectName"],
            &mine["claims"][0]["taskTitle"]
        ),
        (&json!("Website"), &Value::Null)
    );
    let more = json!({ "day": portal_engine::calendar::add_days(&day, -1), "minutes": 900, "reason": "visit", "note": "Trade fair" });
    assert_eq!(
        ask(&h, ANA, "POST", "/me/claims", Some(more.clone()))
            .await
            .0,
        200
    );
    assert_eq!(
        ask(&h, ANA, "POST", "/me/claims", Some(more)).await.1["fields"]["minutes"],
        "All claims of a day together are at most 16 hours."
    );
    assert_eq!(
        ask(&h, BOB, "POST", "/me/claims", Some(claim(31, 5)))
            .await
            .0,
        404,
        "Bob has no access"
    );
    assert_eq!(
        mails(&h, "claim").await,
        [LEE, LEE],
        "her manager hears of each"
    );

    let decide = async |who: &str, id: &str, yes: bool, note: &str| {
        ask(
            &h,
            who,
            "POST",
            &format!("/team/claims/{id}/decision"),
            Some(json!({ "approve": yes, "note": note })),
        )
        .await
    };
    assert_eq!(decide(BOB, &id, true, "").await.0, 404);
    assert_eq!(
        decide(ANA, &id, true, "").await.0,
        404,
        "nobody decides on their own time"
    );
    assert_eq!(
        decide(LEE, &id, false, "").await.1["fields"]["note"],
        "Say why, in at least 3 characters."
    );
    assert_eq!(
        ask(&h, LEE, "GET", "/team/claims?status=pending", None)
            .await
            .1["claims"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        decide(LEE, &id, true, "").await.1["claim"]["status"],
        "approved"
    );
    assert_eq!(decide(LEE, &id, true, "").await.0, 409);
    let (_, days) = ask(&h, ANA, "GET", &format!("/days?from={day}&to={day}"), None).await;
    assert_eq!(
        (
            &days["days"][0]["offComputerMs"],
            &days["days"][0]["workedMs"]
        ),
        (&json!(45 * MINUTE), &json!(63 * MINUTE))
    );
    let rest = app(&h, &t, "/claims", None).await.1["claims"][1]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        app(&h, &t, &format!("/claims/{id}/withdraw"), Some(json!({})))
            .await
            .1["code"],
        "decided"
    );
    assert_eq!(
        app(&h, &t, &format!("/claims/{rest}/withdraw"), Some(json!({})))
            .await
            .1["claim"]["status"],
        "withdrawn"
    );
    set(&h, |s| s["offComputer"]["enabled"] = json!(false)).await;
    assert_eq!(
        app(&h, &t, "/claims", Some(claim(32, 5))).await.1["code"],
        "off"
    );
    assert_eq!(
        ask(&h, ANA, "POST", "/me/claims", Some(claim(33, 5)))
            .await
            .0,
        403
    );
    h.drop().await;
}

#[tokio::test]
async fn every_organization_sets_its_own_rules() {
    let h = desk().await;
    h.send(org_event("globex", 1, "Globex")).await;
    h.send(member_event("globex", "gina@x.test", "owner", &[], 1))
        .await;
    let (_, first) = ask(&h, OWNER, "GET", "/settings", None).await;
    assert_eq!(
        (&first["version"], &first["mayEdit"]),
        (&json!(0), &json!(true))
    );
    let body = |change: &dyn Fn(&mut Value)| {
        let mut s = first["settings"].clone();
        change(&mut s);
        Some(json!({ "settings": s, "version": 0 }))
    };
    let odd = body(&|s| s["intervalMinutes"] = json!(0));
    assert_eq!(
        ask(&h, OWNER, "PUT", "/settings", odd).await.1["fields"]["intervalMinutes"],
        "Use 1 to 60 minutes."
    );
    let own = || {
        body(&|s| {
            s["consentText"] =
                json!("<p>We <strong>bill</strong> projects.</p><ul><li>Ask Lee</li></ul>");
            s["loginLink"] = json!("https://app.dashapp.cloud/login/Acme-Team/");
            s["billing"]["currency"] = json!("eur");
        })
    };
    assert_eq!(
        ask(&h, LEE, "PUT", "/settings", own()).await.0,
        403,
        "a manager reads them only"
    );
    let preview =
        ask(&h, OWNER, "POST", "/settings/preview", own()).await.1["consent"]["text"].clone();
    assert_eq!(
        preview, "We bill projects.\n\nAsk Lee",
        "the app shows plain text"
    );
    let emptied = body(&|s| s["consentText"] = json!("<p></p>"));
    let emptied = ask(&h, OWNER, "POST", "/settings/preview", emptied).await.1;
    assert_eq!(emptied["consent"]["own"], "");
    let (status, saved) = ask(&h, OWNER, "PUT", "/settings", own()).await;
    assert_eq!(
        (
            status,
            &saved["settings"]["loginLink"],
            &saved["settings"]["billing"]["currency"]
        ),
        (200, &json!("acme-team"), &json!("EUR"))
    );
    assert_eq!(
        ask(&h, OWNER, "PUT", "/settings", own()).await.0,
        409,
        "somebody saved in between"
    );
    let other = call(&h, "gina@x.test", "GET", "/api/o/globex/settings", None)
        .await
        .1;
    assert_eq!(
        (&other["version"], &other["settings"]["consentText"]),
        (&json!(0), &json!("")),
        "another organization keeps its own"
    );
    assert!(
        other["consent"]["title"]
            .as_str()
            .unwrap()
            .contains("Globex")
    );
    assert_eq!(
        call(&h, "gina@x.test", "GET", "/api/o/acme/settings", None)
            .await
            .0,
        403
    );

    let t = connect(&h, ANA, "m1").await;
    let (_, b) = app(&h, &t, "/heartbeat", Some(beat("stopped"))).await;
    assert_eq!(
        b["org"]["login"], "acme-team",
        "the app opens this page at the next sign-in"
    );
    h.drop().await;
}

#[tokio::test]
async fn the_first_run_says_what_is_left_to_do() {
    let h = Harness::with_ext(
        crate::DEFINITION,
        true,
        true,
        Some(std::sync::Arc::new(crate::Tracker)),
    )
    .await;
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(member_event("acme", OWNER, "owner", &[], 1)).await;
    h.send(member_event("acme", ANA, "member", &["tracker"], 1))
        .await;
    let done = async || {
        let (status, s) = ask(&h, OWNER, "GET", "/setup", None).await;
        assert_eq!(status, 200, "{s}");
        s["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["done"].as_bool().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(done().await, [false; 4]);
    assert_eq!(ask(&h, ANA, "GET", "/setup", None).await.0, 403);
    set(&h, |s| s["work"]["targetMinutes"] = json!(420)).await;
    let version = ask(&h, OWNER, "GET", "/setup", None).await.1["consent"]["version"].clone();
    ask(
        &h,
        OWNER,
        "POST",
        "/setup",
        Some(json!({ "consent": version })),
    )
    .await;
    assert_eq!(done().await, [true, true, false, false]);
    ask(&h, OWNER, "POST", "/people", Some(json!({ "email": ANA }))).await;
    assert_eq!(mails(&h, "invite").await, [ANA]);
    connect(&h, ANA, "m1").await;
    assert_eq!(done().await, [true; 4]);
    set(&h, |s| s["location"]["enabled"] = json!(true)).await;
    assert_eq!(
        done().await,
        [true, false, true, true],
        "a new text is to be read again"
    );
    assert_eq!(
        ask(&h, OWNER, "POST", "/setup", Some(json!({ "hidden": true })))
            .await
            .1["hidden"],
        json!(true)
    );
    h.drop().await;
}

#[tokio::test]
async fn people_get_and_lose_access() {
    let h = desk().await;
    let give = async |who: &str, body: Value| ask(&h, who, "POST", "/people", Some(body)).await;
    assert_eq!(give(LEE, json!({ "email": BOB })).await.0, 403);
    assert_eq!(
        give(OWNER, json!({ "email": ANA })).await.1["fields"]["email"],
        "This person tracks time already."
    );
    let odd = json!({ "email": "who@x.test", "manager": "nobody", "targetMinutes": 2000, "days": ["day"], "note": "x".repeat(501) });
    assert_eq!(
        give(OWNER, odd).await.1["fields"]
            .as_object()
            .unwrap()
            .len(),
        5
    );
    assert_eq!(
        give(OWNER, json!({ "email": BOB, "manager": BOB })).await.1["fields"]["manager"],
        "Choose somebody else."
    );
    assert_eq!(give(OWNER, json!({ "email": BOB })).await.0, 200);
    let path = format!("/people/{BOB}");
    let (_, changed) = ask(
        &h,
        OWNER,
        "PUT",
        &path,
        Some(json!({ "manager": LEE, "targetMinutes": 240 })),
    )
    .await;
    assert_eq!(
        (
            &changed["person"]["manager"],
            &changed["person"]["targetMinutes"]
        ),
        (&json!(LEE), &json!(240))
    );
    let (_, team) = ask(&h, LEE, "GET", "/people", None).await;
    assert_eq!(
        (team["people"].as_array().unwrap().len(), &team["mayEdit"]),
        (2, &json!(false))
    );
    assert_eq!(ask(&h, LEE, "DELETE", &path, None).await.0, 403);
    assert_eq!(
        ask(&h, OWNER, "DELETE", &path, None).await.1["person"]["active"],
        json!(false)
    );
    assert_eq!(
        ask(
            &h,
            BOB,
            "POST",
            "/me/consent",
            Some(json!({ "version": "x", "accept": true }))
        )
        .await
        .0,
        403
    );

    let (_, me) = ask(&h, ANA, "GET", "/me", None).await;
    let version = me["consent"]["version"].clone();
    let say = async |v: Value, accept: bool| {
        ask(
            &h,
            ANA,
            "POST",
            "/me/consent",
            Some(json!({ "version": v, "accept": accept })),
        )
        .await
    };
    assert_eq!(say(json!("old"), true).await.0, 409);
    assert!(say(version.clone(), true).await.1["consent"]["acceptedAt"].is_i64());
    let (_, me) = say(version, false).await;
    assert_eq!(
        (
            &me["consent"]["acceptedAt"],
            me["consents"].as_array().unwrap().len()
        ),
        (&Value::Null, 1)
    );
    let zone = json!({ "timeZone": "Asia/Tokyo" });
    assert_eq!(
        ask(&h, ANA, "PUT", "/me/time-zone", Some(zone)).await.1["timeZone"],
        "Asia/Tokyo"
    );
    let state = json!({ "state": "meeting" });
    assert_eq!(
        ask(&h, ANA, "PUT", "/me/presence", Some(state)).await.1["presence"]["state"],
        "meeting"
    );
    h.drop().await;
}

#[tokio::test]
async fn reports_and_bills_add_up() {
    let h = desk().await;
    let (_, day, project) = worked(&h).await;
    let range = format!("from={day}&to={day}");
    let (_, r) = ask(&h, LEE, "GET", &format!("/reports/hours?{range}"), None).await;
    assert_eq!(
        (
            &r["total"]["activeMs"],
            r["projects"].as_array().unwrap().len()
        ),
        (&json!(18 * MINUTE), 2)
    );
    assert_eq!(
        (&r["apps"][0]["name"], &r["people"][0]["days"][0]["status"]),
        (&json!("Editor"), &json!("today"))
    );
    assert_eq!(
        ask(&h, BOB, "GET", &format!("/reports/hours?{range}"), None)
            .await
            .0,
        403
    );
    assert_eq!(
        ask(
            &h,
            ANA,
            "GET",
            &format!("/reports/hours?{range}&person={ANA}"),
            None
        )
        .await
        .0,
        200,
        "her own"
    );
    let file = async |who: &str, path: &str| {
        let cookie = portal_engine::testing::sso(who, false);
        let path = format!("/api/o/acme{path}?{range}");
        let res = h
            .raw(
                axum::http::Method::GET,
                &path,
                axum::body::Body::empty(),
                None,
                Some(&cookie),
            )
            .await;
        (
            res.status().as_u16(),
            res.headers()["content-type"].to_str().unwrap().to_owned(),
        )
    };
    assert_eq!(
        file(LEE, "/reports/hours/pdf").await,
        (200, "application/pdf".into())
    );
    assert_eq!(
        file(LEE, "/reports/hours/csv").await,
        (200, "text/csv; charset=utf-8".into())
    );
    assert_eq!(file(LEE, "/reports/hours/doc").await.0, 404);

    let rate = async |body: Value| ask(&h, OWNER, "PUT", "/billing/rates", Some(body)).await;
    assert_eq!(
        rate(json!({ "kind": "person", "id": ANA, "rate": 40 }))
            .await
            .0,
        200
    );
    assert_eq!(
        rate(json!({ "kind": "person", "id": BOB, "rate": 40 }))
            .await
            .0,
        404
    );
    assert_eq!(
        rate(json!({ "kind": "person", "id": ANA, "rate": -1 }))
            .await
            .0,
        422
    );
    let bill = async || {
        ask(&h, OWNER, "GET", &format!("/billing?{range}"), None)
            .await
            .1
    };
    let b = bill().await;
    assert_eq!(
        (
            &b["projects"][0]["name"],
            &b["projects"][0]["client"],
            &b["amount"]
        ),
        (&json!("Website"), &json!("Globex"), &json!(6.0))
    );
    assert_eq!(
        (&b["projects"][1]["billable"], &b["projects"][1]["amount"]),
        (&json!(false), &json!(0.0)),
        "time without a project"
    );
    rate(json!({ "kind": "project", "id": project, "rate": 100, "budgetHours": 10, "budgetAmount": 500 })).await;
    let b = bill().await;
    assert_eq!(
        (
            &b["amount"],
            &b["projects"][0]["usedAmount"],
            &b["projects"][0]["budgetHours"]
        ),
        (&json!(15.0), &json!(15.0), &json!(10.0))
    );
    rate(json!({ "kind": "project", "id": project, "rate": 100, "billable": false })).await;
    assert_eq!(bill().await["amount"], json!(0.0));
    assert_eq!(
        ask(&h, LEE, "GET", &format!("/billing?{range}"), None)
            .await
            .0,
        403,
        "rates are for owners and admins"
    );
    assert_eq!(file(OWNER, "/billing/file/pdf").await.0, 200);
    assert_eq!(file(OWNER, "/billing/file/csv").await.0, 200);
    assert_eq!(file(OWNER, "/billing/file/doc").await.0, 404);
    let excel = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
    assert_eq!(
        file(LEE, "/reports/hours/xlsx").await,
        (200, excel.to_owned())
    );
    assert_eq!(file(OWNER, "/billing/file/xlsx").await.0, 200);
    h.drop().await;
}

#[tokio::test]
async fn reports_by_email_go_out_once() {
    let h = desk().await;
    worked(&h).await;
    set(&h, |s| {
        s["digest"] = json!({ "daily": true, "weekly": true, "hour": 0, "to": ["boss@x.test"] });
        s["ownReport"] = json!({ "daily": true, "weekly": true, "monthly": true, "hour": 0 });
    })
    .await;
    crate::reports::send_due(&h.records, "https://tracker.x.test")
        .await
        .unwrap();
    let first = mails(&h, "report").await;
    assert!(
        first.contains(&"boss@x.test".to_owned()) && first.contains(&ANA.to_owned()),
        "{first:?}"
    );
    crate::reports::send_due(&h.records, "https://tracker.x.test")
        .await
        .unwrap();
    assert_eq!(mails(&h, "report").await.len(), first.len());
    coll(&h.records.db, crate::store::SENT)
        .delete_many(doc! {})
        .await
        .unwrap();
    set(&h, |s| {
        s["digest"]["to"] = json!([]);
        s["ownReport"]["daily"] = json!(false);
    })
    .await;
    crate::reports::send_due(&h.records, "https://tracker.x.test")
        .await
        .unwrap();
    assert!(
        mails(&h, "report").await.contains(&OWNER.to_owned()),
        "the owners without a list"
    );
    h.drop().await;
}

#[tokio::test]
async fn notices_reach_the_team_until_they_are_seen() {
    let h = desk().await;
    let t = connect(&h, ANA, "m1").await;
    let send =
        async |who: &str, body: Value| ask(&h, who, "POST", "/team/notices", Some(body)).await;
    assert_eq!(send(BOB, json!({ "title": "x", "text": "y" })).await.0, 403);
    assert_eq!(
        send(LEE, json!({ "title": "", "text": "", "to": [BOB] }))
            .await
            .1["fields"]
            .as_object()
            .unwrap()
            .len(),
        3
    );
    let (_, sent) = send(
        LEE,
        json!({ "title": "Maintenance", "text": "Tonight at eight." }),
    )
    .await;
    let id = sent["notice"]["id"].as_str().unwrap().to_owned();
    let waiting = async || {
        app(&h, &t, "/heartbeat", Some(beat("stopped"))).await.1["notices"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(waiting().await, 1);
    assert_eq!(
        app(&h, &t, &format!("/notices/{id}/seen"), Some(json!({})))
            .await
            .0,
        200
    );
    assert_eq!(waiting().await, 0);
    assert_eq!(
        ask(&h, LEE, "GET", "/team/notices", None).await.1["notices"][0]["seen"],
        json!([ANA])
    );
    let (_, more) = send(
        OWNER,
        json!({ "title": "Hello", "text": "All", "to": [ANA] }),
    )
    .await;
    let other = more["notice"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        ask(&h, LEE, "DELETE", &format!("/team/notices/{other}"), None)
            .await
            .0,
        404,
        "only one's own"
    );
    assert_eq!(
        ask(
            &h,
            ANA,
            "POST",
            &format!("/me/notices/{other}/seen"),
            Some(json!({}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        ask(&h, OWNER, "DELETE", &format!("/team/notices/{other}"), None)
            .await
            .0,
        200
    );
    let (_, mine) = ask(
        &h,
        ANA,
        "POST",
        "/me/messages",
        Some(json!({ "text": "Thanks" })),
    )
    .await;
    assert_eq!(mine["message"]["from"], "me");
    assert_eq!(
        ask(&h, ANA, "GET", "/me/messages", None).await.1["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    h.drop().await;
}

#[tokio::test]
async fn the_platform_team_keeps_the_releases() {
    let h = desk().await;
    let file = json!({ "platform": "win32", "arch": "x64", "name": "app.exe", "url": "https://x.test/app.exe", "size": 5, "sha256": "" });
    let release = |version: &str, minimum: &str, published: bool| {
        Some(
            json!({ "version": version, "minimumVersion": minimum, "notes": "Faster", "published": published, "files": [file.clone()] }),
        )
    };
    assert_eq!(
        call(
            &h,
            OWNER,
            "POST",
            "/api/releases",
            release("1.5.0", "", true)
        )
        .await
        .0,
        403
    );
    let (status, made) = call(
        &h,
        ROOT,
        "POST",
        "/api/releases",
        release("1.5.0", "", false),
    )
    .await;
    assert_eq!(status, 200, "{made}");
    let path = format!("/api/releases/{}", made["release"]["id"].as_str().unwrap());
    let newest = async |arch: &str, version: &str| {
        app(
            &h,
            "",
            &format!("/update?platform=win32&arch={arch}&version={version}"),
            None,
        )
        .await
        .1
    };
    assert_eq!(
        newest("x64", "1.4.0").await["version"],
        Value::Null,
        "a draft is nobody's update"
    );
    assert_eq!(
        call(&h, ROOT, "PUT", &path, release("1.5.0", "1.4.5", true))
            .await
            .0,
        200
    );
    assert_eq!(
        call(
            &h,
            ROOT,
            "POST",
            "/api/releases",
            release("1.5.0", "", true)
        )
        .await
        .0,
        422,
        "a version once"
    );
    let found = newest("x64", "1.4.0").await;
    assert_eq!(
        (
            &found["available"],
            &found["required"],
            &found["file"]["name"]
        ),
        (&json!(true), &json!(true), &json!("app.exe"))
    );
    assert_eq!(newest("arm64", "1.5.0").await["available"], json!(false));
    assert_eq!(app(&h, "", "/update?platform=amiga", None).await.0, 422);
    let (status, open) = h.get("/api/device/releases").await;
    assert_eq!(
        (
            status.as_u16(),
            &open["releases"][0]["version"],
            &open["releases"][0]["by"]
        ),
        (200, &json!("1.5.0"), &Value::Null)
    );
    let old = json!({ "codeChallenge": "a".repeat(43), "codeChallengeMethod": "S256", "device": facts("m") });
    assert_eq!(
        app(&h, "", "/pair", Some(old)).await.1["code"],
        "update-required"
    );
    assert_eq!(
        call(&h, ROOT, "GET", "/api/releases", None).await.1["releases"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(call(&h, ROOT, "DELETE", &path, None).await.0, 200);
    assert_eq!(call(&h, ROOT, "DELETE", &path, None).await.0, 404);
    h.drop().await;
}

#[tokio::test]
async fn installers_the_build_left_on_the_server_are_releases_without_anybody_adding_them() {
    use crate::releases::list_in;
    let h = desk().await;
    let dir =
        std::env::temp_dir().join(format!("tracker-builds-{}", portal_engine::seal::token(8)));
    for (version, system, arch, ext) in [
        ("1.8.0", "win", "x64", "exe"),
        ("1.9.0", "win", "x64", "exe"),
        ("1.9.0", "mac", "arm64", "dmg"),
    ] {
        let folder = dir.join(version);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join(format!(
                "DashApp-Time-Tracker-{version}-{system}-{arch}.{ext}"
            )),
            "installer",
        )
        .unwrap();
    }
    let one = async |platform: Option<&str>, published: bool| {
        list_in(&h.records, &dir, "https://t.test", published, platform)
            .await
            .unwrap()
    };
    let versions = |all: &[Value]| {
        all.iter()
            .map(|r| r["version"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        versions(&one(None, true).await),
        ["1.9.0", "1.8.0"],
        "newest first, nobody added them"
    );
    assert_eq!(
        versions(&one(Some("darwin"), true).await),
        ["1.9.0"],
        "only a version with a file for the system"
    );
    assert!(one(Some("linux"), true).await.is_empty());
    let newest = &one(Some("win32"), true).await[0];
    assert_eq!(
        newest["files"][1]["url"],
        "https://t.test/downloads/files/1.9.0/DashApp-Time-Tracker-1.9.0-win-x64.exe"
    );
    assert_eq!(newest["id"], "build-1.9.0");

    // A release written by hand for a version takes its place, even a withdrawn one.
    let file = json!({ "platform": "win32", "arch": "x64", "name": "app.exe", "url": "https://x.test/app.exe", "size": 5, "sha256": "" });
    let (status, made) = call(
        &h,
        ROOT,
        "POST",
        "/api/releases",
        Some(json!({ "version": "1.9.0", "minimumVersion": "1.8.5", "notes": "By hand", "published": false, "files": [file] })),
    )
    .await;
    assert_eq!(status, 200, "{made}");
    assert_eq!(
        versions(&one(None, true).await),
        ["1.8.0"],
        "withdrawn by hand stays withdrawn"
    );
    assert_eq!(versions(&one(None, false).await), ["1.9.0", "1.8.0"]);
    std::fs::remove_dir_all(dir).unwrap();
    h.drop().await;
}

#[tokio::test]
async fn projects_are_kept_by_owners_and_chosen_by_those_they_are_for() {
    let h = desk().await;
    let make = async |who: &str, module: &str, values: Value| {
        ask(
            &h,
            who,
            "POST",
            &format!("/m/{module}"),
            Some(json!({ "values": values })),
        )
        .await
    };
    assert_eq!(
        make(ANA, "projects", json!({ "name": "Mine", "status": "open" }))
            .await
            .0,
        403
    );
    assert_eq!(
        make(
            OWNER,
            "projects",
            json!({ "name": "A", "status": "open", "people": "nobody" })
        )
        .await
        .0,
        422
    );
    assert!(
        make(
            OWNER,
            "projects",
            json!({ "name": "Secret", "status": "open", "people": BOB })
        )
        .await
        .0 < 300
    );
    assert!(
        make(
            OWNER,
            "projects",
            json!({ "name": "Closed", "status": "closed" })
        )
        .await
        .0 < 300
    );
    let (_, open) = make(
        OWNER,
        "projects",
        json!({ "name": "Open", "status": "open" }),
    )
    .await;
    let id = open["record"]["id"]
        .as_str()
        .or(open["id"].as_str())
        .unwrap()
        .to_owned();
    assert!(
        make(
            OWNER,
            "tasks",
            json!({ "title": "Homepage", "project": id, "status": "open" })
        )
        .await
        .0 < 300
    );
    let t = connect(&h, ANA, "m1").await;
    let (_, list) = app(&h, &t, "/projects", None).await;
    assert_eq!(list["projects"].as_array().unwrap().len(), 1);
    assert_eq!(list["projects"][0]["tasks"][0]["title"], "Homepage");
    let before = list["version"].clone();
    make(
        OWNER,
        "tasks",
        json!({ "title": "Footer", "project": id, "status": "open" }),
    )
    .await;
    assert_ne!(app(&h, &t, "/projects", None).await.1["version"], before);
    assert_eq!(
        ask(&h, ANA, "GET", "/me/projects", None).await.1["projects"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    h.drop().await;
}

#[tokio::test]
async fn ai_apps_get_the_same_answers_without_details() {
    let h = desk().await;
    let (t, day, _) = worked(&h).await;
    shoot(&h, &t, 20, now() - 115 * MINUTE).await;
    // Without a word of the organization only its owners and admins may use AI apps.
    let rules = json!({ "keys": [], "connections": [], "settings": [{ "org": "acme", "who": "everyone", "version": 1 }] });
    h.send(Envelope::new(
        "mcp.access.snapshot",
        "mcp",
        "platform",
        "system",
        0,
        rules,
    ))
    .await;
    let range = json!({ "org": "acme", "from": day, "to": day });
    let mut ana = h.mcp_as("acme", ANA, true).await;
    assert_eq!(
        ana.call("my_tracked_time", range.clone()).await.unwrap()["total"]["activeMs"],
        json!(18 * MINUTE)
    );
    let org = json!({ "org": "acme" });
    assert_eq!(
        ana.call("list_my_projects", org.clone()).await.unwrap()["projects"][0]["name"],
        "Website"
    );
    let claim = json!({ "org": "acme", "day": day, "minutes": 5, "why": "call", "note": "Phone call", "reason": "Asked by Ana" });
    let made = ana.call("claim_off_computer_time", claim).await.unwrap();
    assert_eq!(
        ana.call("list_my_claims", org.clone()).await.unwrap()["claims"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for tool in [
        "who_is_tracking",
        "time_report",
        "list_team_claims",
        "list_tracked_people",
        "list_tracked_devices",
        "billing_by_project",
        "tracker_settings",
    ] {
        let args = if tool == "time_report" || tool == "billing_by_project" {
            range.clone()
        } else {
            org.clone()
        };
        assert!(ana.call(tool, args).await.is_err(), "{tool} is not for her");
    }
    let mut lee = h.mcp_as("acme", LEE, true).await;
    let report = lee
        .call("time_report", range.clone())
        .await
        .unwrap()
        .to_string();
    let live = lee
        .call("who_is_tracking", org.clone())
        .await
        .unwrap()
        .to_string();
    assert!(report.contains("Editor") && live.contains(ANA));
    assert!(
        !report.contains("plan.txt") && !live.contains("plan.txt") && !live.contains(&uuid(20))
    );
    assert_eq!(
        lee.call(
            "list_team_claims",
            json!({ "org": "acme", "status": "pending" })
        )
        .await
        .unwrap()["claims"][0]["person"],
        ANA
    );
    assert_eq!(
        lee.call("list_tracked_people", org.clone()).await.unwrap()["people"][0]["email"],
        ANA
    );
    let mut systems = async |p: &str| {
        lee.call(
            "list_tracked_devices",
            json!({ "org": "acme", "platform": p }),
        )
        .await
    };
    assert_eq!(systems("win32").await.unwrap()["devices"][0]["email"], ANA);
    assert_eq!(systems("android").await.unwrap()["devices"], json!([]));
    assert!(systems("beos").await.is_err());
    let yes = json!({ "org": "acme", "id": made["id"], "approve": true, "reason": "Lee said yes", "confirm": true });
    assert_eq!(
        lee.call("decide_claim", yes).await.unwrap()["status"],
        "approved"
    );
    let words = json!({ "org": "acme", "person": ANA, "text": "Well done", "reason": "Lee asked", "confirm": true });
    assert_eq!(
        lee.call("message_person", words).await.unwrap()["text"],
        "Well done"
    );
    let notice = json!({ "org": "acme", "title": "Hi", "text": "All", "reason": "Lee asked", "confirm": true });
    assert_eq!(
        lee.call("send_notice", notice).await.unwrap()["to"],
        json!([ANA])
    );
    let mut operator = h.mcp().await;
    assert!(
        operator
            .call("my_tracked_time", range.clone())
            .await
            .is_err(),
        "the operator has no time of their own"
    );
    assert!(operator.call("billing_by_project", range).await.unwrap()["currency"].is_string());
    assert!(
        operator
            .call("tracker_settings", org.clone())
            .await
            .unwrap()["consent"]["facts"]
            .is_array()
    );
    let status = |state: &str| json!({ "org": "acme", "state": state, "note": "Back soon", "reason": "Lunch" });
    let said = ana.call("set_my_status", status("lunch")).await.unwrap();
    assert_eq!(said["presence"]["state"], "lunch");
    let refused = ana.call("set_my_status", status("asleep")).await;
    assert!(!refused.unwrap_err().contains("missing field"));
    let gone = json!({ "org": "acme", "id": made["id"], "reason": "Too late" });
    assert!(
        ana.call("withdraw_my_claim", gone)
            .await
            .unwrap_err()
            .contains("decided")
    );
    coll(&h.records.db, ACCESS)
        .update_many(doc! {}, doc! { "$set": { "active": false } })
        .await
        .unwrap();
    assert!(
        ana.call("list_my_claims", org)
            .await
            .unwrap_err()
            .contains("ended")
    );
    assert_eq!(
        coll(&h.records.db, DAYS)
            .count_documents(doc! {})
            .await
            .unwrap(),
        1
    );
    h.drop().await;
}

#[tokio::test]
async fn time_of_a_project_becomes_a_draft_invoice_once() {
    let h = desk().await;
    let (_, day, project) = worked(&h).await;
    let ask_for = async |who: &str, project: &str| {
        let body = json!({ "project": project, "from": day, "to": day });
        ask(&h, who, "POST", "/billing/invoices", Some(body)).await
    };
    let rate = async |body: Value| ask(&h, OWNER, "PUT", "/billing/rates", Some(body)).await.0;
    assert_eq!(ask_for(LEE, &project).await.0, 403);
    assert_eq!(ask_for(OWNER, "nothing").await.0, 404);
    let (status, said) = ask_for(OWNER, &project).await;
    assert_eq!(status, 400, "{said}: no rate yet");
    assert_eq!(
        rate(json!({ "kind": "project", "id": project, "rate": 0 })).await,
        200
    );
    assert_eq!(ask_for(OWNER, &project).await.0, 400, "nothing to bill");
    assert_eq!(
        rate(json!({ "kind": "project", "id": project, "rate": 100 })).await,
        200
    );
    let (status, made) = ask_for(OWNER, &project).await;
    assert_eq!(status, 200, "{made}");
    let told = events(&h, "tracker.invoice-requests.created").await;
    assert_eq!(told.len(), 1);
    let told = told[0].to_string();
    assert!(
        told.contains("Globex") && told.contains("15"),
        "what Finance needs: {told}"
    );
    assert_eq!(ask_for(OWNER, &project).await.0, 409, "asked already");
    set_client(&h, &project, "").await;
    assert_eq!(ask_for(OWNER, &project).await.0, 400, "no client");

    let path = format!("/reports/project?project={project}&from={day}&to={day}");
    let (status, log) = ask(&h, LEE, "GET", &path, None).await;
    assert_eq!(status, 200, "{log}");
    assert_eq!(
        (
            &log["sessions"][0]["email"],
            &log["sessions"][0]["activeMs"]
        ),
        (&json!(ANA), &json!(9 * MINUTE))
    );
    assert_eq!(log["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(ask(&h, BOB, "GET", &path, None).await.0, 403);
    let other = path.replace(&project, "nothing");
    assert_eq!(ask(&h, LEE, "GET", &other, None).await.0, 404);
    h.drop().await;
}

async fn set_client(h: &Harness, project: &str, client: &str) {
    let set = doc! { "$set": { "values.client": client } };
    let found = h.records.coll("projects");
    found
        .update_one(doc! { "_id": project }, set)
        .await
        .unwrap();
}

#[tokio::test]
async fn pay_is_between_the_person_and_the_owners() {
    let h = desk().await;
    let (t, day, _) = worked(&h).await;
    let seen = async |who: &str| {
        let path = format!("/earnings?person={ANA}&from={day}&to={day}");
        ask(&h, who, "GET", &path, None).await.1["earnings"].clone()
    };
    assert_eq!(seen(OWNER).await, Value::Null, "not used");
    assert_eq!(app(&h, &t, "/earnings", None).await.1["rate"], Value::Null);
    let body = json!({ "kind": "pay", "id": ANA, "rate": 20 });
    assert_eq!(
        ask(&h, OWNER, "PUT", "/billing/rates", Some(body)).await.0,
        200
    );
    assert_eq!(events(&h, "tracker.pay-rates.updated").await.len(), 1);
    let started =
        |portal: &str| Envelope::new("platform.snapshot.requested", portal, "", "", 0, json!({}));
    h.send(started("hr")).await;
    h.send(started("employee")).await;
    let told = events(&h, "tracker.pay-rates.updated").await;
    assert_eq!(told.len(), 2, "again for a portal that starts");
    let body: Value = serde_json::from_str(told[1].get_str("body").unwrap()).unwrap();
    assert_eq!(
        body["data"]["values"],
        json!({ "employee": ANA, "rate": 20.0, "currency": "INR" })
    );
    assert_eq!(seen(ANA).await["amount"], json!(6.0));
    assert_eq!(seen(OWNER).await["rate"], json!(20.0));
    assert_eq!(seen(LEE).await, Value::Null, "her manager does not see it");
    let (_, mine) = app(&h, &t, "/earnings", None).await;
    assert_eq!(
        (&mine["today"]["amount"], &mine["month"]["workedMs"]),
        (&json!(6.0), &json!(18 * MINUTE))
    );
    let (_, bill) = ask(
        &h,
        OWNER,
        "GET",
        &format!("/billing?from={day}&to={day}"),
        None,
    )
    .await;
    let ana = bill["rates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["email"] == ANA);
    assert_eq!(
        (&ana.unwrap()["pay"], &ana.unwrap()["rate"]),
        (&json!(20.0), &Value::Null)
    );
    h.drop().await;
}
