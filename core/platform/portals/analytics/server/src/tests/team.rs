//! Monthly targets of people, their reminders, and the growth planner.

use super::*;
use crate::target_reminders;

const TARGETS: &str = "/analytics/team-targets";
const PLANNER: &str = "/analytics/planner";

fn goals() -> Value {
    json!([
        { "title": "Deals won", "unit": "deals", "target": 10 },
        { "title": "Write the handbook" },
    ])
}

/// An instant, for the reminders' clock.
fn at(iso: &str) -> i64 {
    crate::period::parse_instant(iso).unwrap()
}

impl World {
    async fn put(&self, who: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::PUT, path, Some(body)).await
    }

    async fn assign(&self, month: &str) -> Value {
        let body = json!({ "person": "max@acme.com", "month": month, "goals": goals() });
        let (s, t) = self.post(&self.owner, TARGETS, body).await;
        assert_eq!(s, StatusCode::CREATED, "{t}");
        t
    }

    /// Who opens another organization, and what they see under the same address.
    async fn stranger(&self) -> String {
        self.h.send(org_event("other", 1, "Other")).await;
        self.h
            .send(member_event(
                "other",
                "eve@other.com",
                "owner",
                &["analytics"],
                1,
            ))
            .await;
        sso("eve@other.com", false)
    }
}

#[tokio::test]
async fn a_target_is_assigned_reported_reviewed_and_opened_again() {
    let w = world_with(true).await;
    let t = w.assign("2026-11").await;
    let path = format!("{TARGETS}/{}", t["id"].as_str().unwrap());
    assert_eq!(
        (&t["status"], &t["mayChange"], &t["mayReport"]),
        (&json!("assigned"), &json!(true), &json!(false))
    );
    let mail = &w.deliveries().await[0]["values"];
    assert_eq!(
        (&mail["recipient"], &mail["kind"], &mail["subject"]),
        (
            &json!("max@acme.com"),
            &json!("target"),
            &json!("Your target for November 2026")
        )
    );
    assert!(
        mail["body"]
            .as_str()
            .unwrap()
            .contains("Deals won: 10 deals")
    );
    assert!(
        mail["body"]
            .as_str()
            .unwrap()
            .contains("/o/acme/team-targets")
    );

    // The goals change while nobody reported, from the version that was read.
    let first = t["goals"][0].clone();
    let change = json!({ "version": 1, "goals": [first], "notes": "Mind the holidays" });
    let (s, t) = w.put(&w.owner, &path, change.clone()).await;
    assert_eq!((s, &t["version"]), (StatusCode::OK, &json!(2)), "{t}");
    assert_eq!(t["goals"][0]["id"], first["id"], "a goal keeps its id");
    assert_eq!(w.put(&w.owner, &path, change).await.0, StatusCode::CONFLICT);

    // Only the person reports, with something to say.
    let report = |version: i64, percent: i64, note: &str| {
        json!({ "version": version, "percent": percent, "comment": "",
            "outcomes": [{ "goal": first["id"], "reached": null, "note": note }, { "goal": "gone", "note": "x" }] })
    };
    let to = format!("{path}/report");
    assert_eq!(
        w.post(&w.owner, &to, report(2, 50, "x")).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, bad) = w.post(&w.member, &to, report(2, 101, "")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad["fields"]["percent"], "Use 0 to 100.");
    assert!(bad["fields"]["comment"].is_string());
    let review = format!("{path}/review");
    assert_eq!(
        w.post(&w.owner, &review, json!({ "version": 2 })).await.0,
        StatusCode::BAD_REQUEST,
        "nothing to review yet"
    );
    let (s, t) = w.post(&w.member, &to, report(2, 60, "Six deals")).await;
    assert_eq!(
        (s, &t["status"]),
        (StatusCode::OK, &json!("submitted")),
        "{t}"
    );
    assert_eq!(t["report"]["outcomes"].as_array().unwrap().len(), 1);
    let (_, t) = w.post(&w.member, &to, report(3, 70, "Seven deals")).await;
    assert_eq!(
        (&t["report"]["times"], &t["percent"]),
        (&json!(2), &json!(70))
    );
    assert_eq!(
        w.put(&w.owner, &path, json!({ "version": 4, "goals": goals() }))
            .await
            .0,
        StatusCode::BAD_REQUEST,
        "goals are fixed now"
    );

    // Reviewed, it is closed; opened again only with a reason.
    let body = json!({ "version": 4, "percent": 65, "comment": "One came back" });
    assert_eq!(
        w.post(&w.member, &review, body.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let (_, t) = w.post(&w.owner, &review, body).await;
    assert_eq!(
        (&t["status"], &t["percent"], &t["mayReopen"]),
        (&json!("reviewed"), &json!(65), &json!(true))
    );
    assert_eq!(
        w.post(&w.member, &to, report(5, 80, "x")).await.0,
        StatusCode::BAD_REQUEST
    );
    let again = format!("{path}/reopen");
    let why = |reason: &str| json!({ "version": 5, "reason": reason });
    assert_eq!(
        w.post(&w.owner, &again, why(" ")).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        w.post(&w.member, &again, why("my mistake")).await.0,
        StatusCode::FORBIDDEN
    );
    let (_, t) = w.post(&w.owner, &again, why("Wrong figure")).await;
    assert_eq!(
        (&t["status"], &t["review"], &t["percent"]),
        (&json!("submitted"), &Value::Null, &json!(70))
    );
    assert_eq!(
        w.post(&w.owner, &again, why("Twice")).await.0,
        StatusCode::BAD_REQUEST
    );
    let did: Vec<&str> = t["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["did"].as_str().unwrap())
        .collect();
    assert_eq!(
        did,
        [
            "assigned", "changed", "reported", "reported", "reviewed", "reopened"
        ]
    );
    assert_eq!(t["history"][5]["note"], "Wrong figure");

    assert_eq!(
        w.call(&w.member, Method::DELETE, &path, None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.call(&w.owner, Method::DELETE, &path, None).await.0,
        StatusCode::OK
    );
    assert_eq!(w.get(&path).await.0, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn a_target_is_checked_and_there_is_one_a_person_and_month() {
    let w = world().await;
    let body = json!({ "person": "max@acme.com", "month": "2026-11", "goals": goals() });
    assert_eq!(
        w.post(&w.member, TARGETS, body.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let wrong = json!({ "person": "who@else.com", "month": "2026-13", "notes": "n".repeat(2001),
        "goals": [{ "title": " ", "unit": "u".repeat(41), "target": -1 }] });
    let (s, e) = w.post(&w.owner, TARGETS, wrong).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    for key in [
        "person",
        "month",
        "notes",
        "goals.0.title",
        "goals.0.unit",
        "goals.0.target",
    ] {
        assert!(e["fields"][key].is_string(), "{key}: {e}");
    }
    let (_, e) = w.post(&w.owner, TARGETS, json!({})).await;
    assert_eq!(e["fields"]["goals"], "Give 1 to 20 goals.");
    w.assign("2026-11").await;
    let (s, e) = w.post(&w.owner, TARGETS, body).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["month"].as_str().unwrap().contains("already"));
    w.h.drop().await;
}

#[tokio::test]
async fn members_see_their_own_targets_and_another_organization_none() {
    let w = world().await;
    let mine = w.assign("2026-11").await;
    let body = json!({ "person": "olga@acme.com", "month": "2026-12", "goals": goals() });
    let (_, theirs) = w.post(&w.owner, TARGETS, body).await;
    let (_, all) = w.get(TARGETS).await;
    assert_eq!(all["targets"].as_array().unwrap().len(), 2);
    assert_eq!(all["targets"][0]["month"], "2026-12", "the newest first");
    assert_eq!(all["usedGoals"].as_array().unwrap().len(), 2);
    for (query, n) in [
        ("month=2026-11", 1),
        ("person=olga@acme.com", 1),
        ("status=submitted", 0),
    ] {
        let (_, some) = w.get(&format!("{TARGETS}?{query}")).await;
        assert_eq!(some["targets"].as_array().unwrap().len(), n, "{query}");
    }
    let (_, own) = w.call(&w.member, Method::GET, TARGETS, None).await;
    assert_eq!(own["targets"].as_array().unwrap().len(), 1);
    assert_eq!(own["targets"][0]["id"], mine["id"]);
    assert_eq!(own["usedGoals"], json!([]));
    let path = format!("{TARGETS}/{}", theirs["id"].as_str().unwrap());
    assert_eq!(
        w.call(&w.member, Method::GET, &path, None).await.0,
        StatusCode::NOT_FOUND
    );
    let eve = w.stranger().await;
    assert_eq!(
        w.call(&eve, Method::GET, TARGETS, None).await.0,
        StatusCode::FORBIDDEN
    );
    let there = |path: &str| format!("/api/o/other{path}");
    let (_, none) =
        w.h.call(Method::GET, &there(TARGETS), None, Some(&eve))
            .await;
    assert_eq!(none["targets"], json!([]));
    assert_eq!(
        w.h.call(Method::GET, &there(&path), None, Some(&eve))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    w.h.drop().await;
}

#[tokio::test]
async fn people_are_reminded_once_a_day_around_the_end_of_the_month() {
    let w = world().await;
    let settings = format!("{TARGETS}/settings");
    let (_, r) = w.get(&settings).await;
    assert_eq!(
        r,
        json!({ "enabled": true, "daysBefore": 3, "daysAfter": 3 })
    );
    let next = json!({ "enabled": true, "daysBefore": 2, "daysAfter": 1 });
    assert_eq!(
        w.put(&w.member, &settings, next.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let bad = json!({ "enabled": true, "daysBefore": 0, "daysAfter": 16 });
    let (_, e) = w.put(&w.owner, &settings, bad).await;
    assert_eq!(e["fields"]["daysBefore"], "Use 1 to 15 days.");
    assert_eq!(e["fields"]["daysAfter"], "Use 0 to 15 days.");
    assert_eq!(w.put(&w.owner, &settings, next).await.0, StatusCode::OK);

    let t = w.assign("2026-11").await;
    let run = async |when: &str| {
        target_reminders::run_due(&w.h.records, at(when), |org| {
            format!("https://a.test/o/{org}")
        })
        .await
    };
    for (when, sent) in [
        ("2026-11-28T10:00:00Z", 0),
        ("2026-11-29T08:59:00Z", 0),
        ("2026-11-29T09:00:00Z", 1),
        ("2026-11-29T18:00:00Z", 0),
        ("2026-12-01T09:00:00Z", 1),
        ("2026-12-02T09:00:00Z", 0),
    ] {
        assert_eq!(run(when).await, sent, "{when}");
    }
    let mails = w.deliveries().await;
    let mail = mails
        .iter()
        .map(|m| &m["values"])
        .find(|v| v["subject"] == "Report on your target for November 2026")
        .expect("a reminder");
    assert!(mail["body"].as_str().unwrap().contains("1 December 2026"));

    // Who reported is left alone, and so is who left.
    let path = format!("{TARGETS}/{}/report", t["id"].as_str().unwrap());
    let report = json!({ "version": 1, "percent": 10, "comment": "A start" });
    assert_eq!(w.post(&w.member, &path, report).await.0, StatusCode::OK);
    assert_eq!(run("2026-11-30T09:00:00Z").await, 0);
    w.assign("2026-12").await;
    w.h.send(member_event(ORG, "max@acme.com", "member", &[], 2))
        .await;
    assert_eq!(run("2026-12-31T09:00:00Z").await, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn the_summary_counts_the_month_and_queues_what_waits() {
    let w = world().await;
    let month = crate::period::day_key(store::now(), 0)[..7].to_owned();
    let summary = format!("{TARGETS}/summary");
    let (_, none) = w.get(&summary).await;
    assert_eq!(none["team"]["averagePercent"], Value::Null);
    assert_eq!(none["team"]["plans"]["latest"], Value::Null);
    let all = json!({ "enabled": true, "daysBefore": 15, "daysAfter": 15 });
    w.put(&w.owner, &format!("{TARGETS}/settings"), all).await;
    let t = w.assign(&month).await;
    let (_, own) = w.call(&w.member, Method::GET, &summary, None).await;
    assert_eq!(own["team"], Value::Null);
    // With 15 days on each side a month is due from its middle: early in a month, this one is not yet.
    let due = target_reminders::Reminders {
        enabled: true,
        days_before: 15,
        days_after: 15,
    }
    .months_on(&crate::period::day_key(store::now(), 0))
    .contains(&month);
    let owed = own["owed"].as_array().unwrap();
    assert_eq!(
        owed.iter().any(|o| o["id"] == t["id"]),
        due,
        "the month is due from its middle"
    );
    let (_, now) = w.get(&summary).await;
    assert_eq!(
        (
            &now["team"]["people"],
            &now["team"]["targets"],
            &now["team"]["assigned"],
            &now["team"]["reportsDue"]
        ),
        (&json!(2), &json!(1), &json!(1), &json!(u8::from(due)))
    );
    let path = format!("{TARGETS}/{}/report", t["id"].as_str().unwrap());
    let report = json!({ "version": 1, "percent": 45, "comment": "Nearly half" });
    w.post(&w.member, &path, report).await;
    let plan = json!({ "name": "Next year", "modelId": "leads", "currency": "eur" });
    let (s, p) = w.post(&w.member, &format!("{PLANNER}/plans"), plan).await;
    assert_eq!(s, StatusCode::CREATED, "{p}");
    let (_, now) = w.get(&summary).await;
    let team = &now["team"];
    assert_eq!(
        (
            &team["submitted"],
            &team["waiting"],
            &team["averagePercent"],
            &team["reportsDue"]
        ),
        (&json!(1), &json!(1), &json!(45.0), &json!(0))
    );
    assert_eq!(team["queue"][0]["person"], "max@acme.com");
    assert_eq!(team["plans"]["count"], 1);
    assert_eq!(team["plans"]["latest"]["main"][0]["key"], "customers");
    w.h.drop().await;
}

#[tokio::test]
async fn plans_are_calculated_saved_copied_and_changed_by_their_maker() {
    let w = world().await;
    let (_, m) = w.get(&format!("{PLANNER}/models")).await;
    let ids: Vec<&str> = m["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["leads", "capacity", "subscriptions"]);
    let sum = format!("{PLANNER}/calculate");
    let body = json!({ "modelId": "leads", "values": { "win_rate": 25 } });
    let (s, a) = w.post(&w.member, &sum, body).await;
    assert_eq!(
        (s, &a["results"][2]["value"]),
        (StatusCode::OK, &json!(2000.0)),
        "{a}"
    );
    let huge = json!({ "modelId": "leads", "values": { "win_rate": 1e13 } });
    let (_, e) = w.post(&w.member, &sum, huge).await;
    assert!(e["fields"]["values.win_rate"].is_string());
    assert_eq!(
        w.post(&w.member, &sum, json!({ "modelId": "no" })).await.0,
        StatusCode::NOT_FOUND
    );

    let plans = format!("{PLANNER}/plans");
    let (_, e) = w
        .post(
            &w.member,
            &plans,
            json!({ "modelId": "leads", "currency": "euro" }),
        )
        .await;
    assert!(e["fields"]["name"].is_string() && e["fields"]["currency"].is_string());
    let mine = json!({ "name": "Spring", "notes": "First try", "currency": "eur", "modelId": "leads", "values": { "win_rate": 25 } });
    let (_, p) = w.post(&w.member, &plans, mine.clone()).await;
    assert_eq!(
        (
            &p["currency"],
            &p["values"]["win_rate"],
            &p["values"]["lead_cost"]
        ),
        (&json!("EUR"), &json!(25.0), &json!(10.0)),
        "{p}"
    );
    let one = format!("{plans}/{}", p["id"].as_str().unwrap());
    // Anybody opens it; its maker, owners and admins change it.
    let (_, seen) = w.get(&one).await;
    assert_eq!(seen["results"][2]["value"], 2000.0);
    let copy = json!({ "name": "Copy of Spring", "planId": p["id"], "values": p["values"] });
    let (_, c) = w.post(&w.owner, &plans, copy).await;
    assert_eq!(
        (&c["madeBy"], &c["modelName"]),
        (&json!("olga@acme.com"), &json!("Leads to revenue"))
    );
    let copied = format!("{plans}/{}", c["id"].as_str().unwrap());
    assert_eq!(
        w.put(&w.member, &copied, mine.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.call(&w.member, Method::DELETE, &copied, None).await.0,
        StatusCode::FORBIDDEN
    );
    let mut next = mine;
    next["version"] = json!(1);
    next["name"] = json!("Spring, again");
    assert_eq!(w.put(&w.member, &one, next.clone()).await.1["version"], 2);
    assert_eq!(w.put(&w.owner, &one, next).await.0, StatusCode::CONFLICT);
    let (_, all) = w.get(&plans).await;
    assert_eq!(all["plans"][0]["name"], "Spring, again", "the newest first");

    let eve = w.stranger().await;
    let there = |path: &str| format!("/api/o/other{path}");
    let (_, none) =
        w.h.call(Method::GET, &there(&plans), None, Some(&eve))
            .await;
    assert_eq!(none["plans"], json!([]));
    assert_eq!(
        w.h.call(Method::GET, &there(&one), None, Some(&eve))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.call(&w.member, Method::DELETE, &one, None).await.0,
        StatusCode::OK
    );
    assert_eq!(w.get(&one).await.0, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn an_organization_writes_its_own_models_and_plans_outlive_them() {
    let w = world().await;
    let models = format!("{PLANNER}/models");
    let body = |formula: &str| {
        json!({ "model": { "name": "Workshops", "inputs": [{ "key": "seats", "label": "Seats", "value": 12 }],
            "results": [{ "key": "tables", "label": "Tables", "formula": formula, "main": true }] } })
    };
    assert_eq!(
        w.post(&w.member, &models, body("seats")).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, e) = w.post(&w.owner, &models, body("chairs / 4")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        e["fields"]["results.0.formula"]
            .as_str()
            .unwrap()
            .contains("chairs")
    );
    let (s, m) = w.post(&w.owner, &models, body("ceil(seats / 5)")).await;
    assert_eq!(s, StatusCode::CREATED, "{m}");
    let id = m["id"].as_str().unwrap();
    let one = format!("{models}/{id}");
    let plan = json!({ "name": "May", "modelId": id });
    let (_, p) = w.post(&w.member, &format!("{PLANNER}/plans"), plan).await;
    assert_eq!(p["results"][0]["value"], 3.0);
    let mut next = body("ceil(seats / 4) + 1");
    next["version"] = json!(1);
    assert_eq!(w.put(&w.owner, &one, next.clone()).await.1["version"], 2);
    assert_eq!(w.put(&w.owner, &one, next).await.0, StatusCode::CONFLICT);
    let calc = format!("{PLANNER}/calculate");
    // A model that is tried out before it is saved, and the model a plan kept.
    let (_, tried) = w.post(&w.owner, &calc, body("seats * 2")).await;
    assert_eq!(tried["results"][0]["value"], 24.0);
    assert_eq!(
        w.call(&w.owner, Method::DELETE, &one, None).await.0,
        StatusCode::OK
    );
    let kept = json!({ "planId": p["id"], "values": { "seats": 20 } });
    let (_, still) = w.post(&w.member, &calc, kept).await;
    assert_eq!(still["results"][0]["value"], 4.0);
    assert_eq!(
        w.call(&w.owner, Method::DELETE, &format!("{models}/leads"), None)
            .await
            .0,
        StatusCode::NOT_FOUND,
        "a ready model stays"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn assistants_work_on_targets_and_plans_as_their_person() {
    let w = world().await;
    let all = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    let kind = "mcp.access.snapshot";
    w.h.send(Envelope::new(kind, "mcp", "platform", "system", 0, all))
        .await;
    let mut owner = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    let mut member = w.h.mcp_as(ORG, "max@acme.com", true).await;
    let args = |mut v: Value| {
        v["org"] = json!(ORG);
        v["reason"] = json!("asked for it");
        v
    };
    let read = |mut v: Value| {
        v["org"] = json!(ORG);
        v
    };
    let new = json!({ "person": "max@acme.com", "month": "2026-11", "goals": goals() });
    assert!(
        member
            .call("assign_team_target", args(new.clone()))
            .await
            .is_err()
    );
    let t = owner.call("assign_team_target", args(new)).await.unwrap();
    let id = t["id"].as_str().unwrap();
    let change = json!({ "target_id": id, "change": { "version": 1, "goals": goals() } });
    owner
        .call("update_team_target", args(change))
        .await
        .unwrap();
    let mine = member
        .call("list_team_targets", read(json!({})))
        .await
        .unwrap();
    assert_eq!(mine["targets"][0]["id"], id);
    let report =
        json!({ "target_id": id, "report": { "version": 2, "percent": 80, "comment": "Eight" } });
    member
        .call("report_on_my_target", args(report))
        .await
        .unwrap();
    let sum = owner.call("get_team_target_summary", read(json!({}))).await;
    assert_eq!(sum.unwrap()["team"]["waiting"], 1);
    let review = json!({ "target_id": id, "review": { "version": 3 } });
    let t = owner
        .call("review_team_target", args(review))
        .await
        .unwrap();
    assert_eq!(t["review"]["percent"], 80);
    let again = json!({ "target_id": id, "version": 4, "why": "A typo" });
    owner.call("reopen_team_target", args(again)).await.unwrap();
    let one = member
        .call("get_team_target", read(json!({ "id": id })))
        .await;
    assert_eq!(one.unwrap()["status"], "submitted");
    let days = json!({ "enabled": false, "daysBefore": 5, "daysAfter": 0 });
    owner
        .call("set_target_reminders", args(days.clone()))
        .await
        .unwrap();
    let kept = owner.call("get_target_reminders", read(json!({}))).await;
    assert_eq!(kept.unwrap(), days);

    let models = member.call("list_growth_models", read(json!({}))).await;
    assert_eq!(models.unwrap()["models"].as_array().unwrap().len(), 3);
    let sum = json!({ "modelId": "capacity", "values": { "places": 10 } });
    let a = member.call("calculate_growth", read(sum)).await.unwrap();
    assert_eq!(a["results"][0]["value"], 40_000.0);
    let plan = json!({ "plan": { "name": "Ten places", "modelId": "capacity", "values": { "places": 10 } } });
    let p = member.call("save_growth_plan", args(plan)).await.unwrap();
    let model = json!({ "body": { "model": { "name": "Own", "inputs": [{ "key": "a", "label": "A" }],
        "results": [{ "key": "b", "label": "B", "formula": "a + 1" }] } } });
    let m = owner.call("save_growth_model", args(model)).await.unwrap();
    let plans = owner.call("list_growth_plans", read(json!({}))).await;
    assert_eq!(plans.unwrap()["plans"][0]["id"], p["id"]);
    let open = read(json!({ "id": p["id"] }));
    let shown = owner.call("get_growth_plan", open).await.unwrap();
    assert_eq!(shown["values"]["places"], 10.0);
    for (tool, id) in [
        ("delete_team_target", &t["id"]),
        ("delete_growth_plan", &p["id"]),
        ("delete_growth_model", &m["id"]),
    ] {
        let mut a = args(json!({ "id": id }));
        assert!(
            owner.call(tool, a.clone()).await.is_err(),
            "{tool} asks first"
        );
        a["confirm"] = json!(true);
        assert_eq!(
            owner.call(tool, a).await.unwrap()["deleted"],
            true,
            "{tool}"
        );
    }
    w.h.drop().await;
}
