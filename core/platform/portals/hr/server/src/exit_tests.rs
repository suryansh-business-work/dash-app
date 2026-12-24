//! Exits, notices, the payroll plan and the tools for them on the HR desk (see `tests.rs`).

use crate::company_tests::with;
use crate::desk_tests::assert_private;
use crate::store::today;
use crate::tests::{ORG, World, world, world_with};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use serde_json::{Map, Value, json};

const OK: StatusCode = StatusCode::OK;
const MADE: StatusCode = StatusCode::CREATED;
const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const ASHA: &str = "asha@acme.com";

impl World {
    /// Moves an exit and answers it.
    async fn moved(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.post(path, body).await;
        assert_eq!(s, OK, "{v}");
        v
    }

    /// Records the exit of someone on their employee record.
    async fn leaves(&self, id: &str, day: &str) {
        let exit = json!({ "exitType": "resignation", "exitDate": day, "eligibleForRehire": true });
        let (s, v) = self.post(&format!("/employees/{id}/exit"), exit).await;
        assert_eq!(s, OK, "{v}");
    }
}

fn says(v: &Value, what: &str) -> bool {
    v["error"].as_str().is_some_and(|e| e.contains(what))
}

#[tokio::test]
async fn an_exit_goes_stage_by_stage() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    let day = today(&w.h.records, ORG).await;
    let start = json!({ "employeeId": asha, "resignedOn": day, "exitType": "resignation", "reason": "Moves abroad" });
    w.wrong(
        "/exits",
        vec![
            (json!({}), "employeeId"),
            (
                with(start.clone(), &json!({ "resignedOn": "soon" })),
                "resignedOn",
            ),
            (
                with(start.clone(), &json!({ "exitType": "bored" })),
                "exitType",
            ),
        ],
    )
    .await;
    let (s, case) = w.post("/exits", start.clone()).await;
    assert_eq!(s, MADE, "{case}");
    let (s, _) = w.post("/exits", start.clone()).await;
    assert_eq!(s, CONFLICT, "one open exit a person");
    assert_eq!(w.values("employees", &asha).await["status"], "active");
    let one = format!("/exits/{}", case["id"].as_str().unwrap());
    let path = format!("{one}/stage");
    for (stage, status) in [
        ("gone", WRONG),
        ("resigned", WRONG),
        ("clearance", CONFLICT),
        ("approved", WRONG),
        ("withdrawn", WRONG),
    ] {
        let (s, v) = w.post(&path, json!({ "stage": stage })).await;
        assert_eq!(s, status, "{stage}: {v}");
    }
    let last = add_days(&day, 10);
    let approve = json!({ "stage": "approved", "exitDate": last, "eligibleForRehire": true, "note": "Agreed" });
    let case = w.moved(&path, approve).await;
    assert_eq!(
        (&case["daysLeft"], &case["stage"]),
        (&json!(10), &json!("approved"))
    );
    let log = case["log"].as_array().unwrap();
    assert_eq!((log.len(), &log[1]["note"]), (2, &json!("Agreed")));
    assert_eq!(w.values("employees", &asha).await["status"], "on-notice");
    let (s, _) = w.post(&path, json!({ "stage": "approved" })).await;
    assert_eq!(s, CONFLICT, "already there");
    let case = w.moved(&path, json!({ "stage": "settlement" })).await;
    let (s, v) = w.post(&path, json!({ "stage": "exited" })).await;
    assert!(s == CONFLICT && says(&v, "works until"), "{v}");

    let noted = json!({ "knowledgeTransferDone": true, "documentsIssued": true, "interviewNotes": " Liked the team ",
        "settlement": 1200.505, "version": case["version"] });
    let (s, v) = w.put(&one, noted.clone()).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(
        (&v["settlement"], &v["interviewNotes"]),
        (&json!(1200.51), &json!("Liked the team"))
    );
    let (s, _) = w.put(&one, noted).await;
    assert_eq!(s, CONFLICT);
    let (s, v) = w.put(&one, json!({ "settlement": 2e9 })).await;
    assert!(s == WRONG && v["fields"]["settlement"].is_string(), "{v}");
    let told = w.last("hr.exits.updated", ASHA).await;
    assert_eq!(
        (&told["stage"], &told["lastDay"]),
        (&json!("settlement"), &json!(last))
    );
    assert!(
        !portal_engine::testing::said(&told).contains("1200"),
        "{told}"
    );

    // They stay after all.
    let stays = json!({ "stage": "withdrawn", "note": "Stays after a talk" });
    let case = w.moved(&path, stays).await;
    assert_eq!(case["open"], false);
    assert_eq!(w.values("employees", &asha).await["status"], "active");
    let (s, _) = w.post(&path, json!({ "stage": "notice" })).await;
    assert_eq!(s, CONFLICT, "closed");
    let (s, _) = w.put(&one, json!({})).await;
    assert_eq!(s, CONFLICT);
    let (s, _) = w
        .post("/exits/none/stage", json!({ "stage": "notice" }))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // A resignation that was never approved is withdrawn without touching the record.
    let (_, case) = w.post("/exits", start).await;
    let path = format!("/exits/{}/stage", case["id"].as_str().unwrap());
    w.moved(&path, json!({ "stage": "withdrawn", "note": "A mistake" }))
        .await;
    let all = w.get("/exits").await;
    assert_eq!(all["exits"].as_array().unwrap().len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn an_exit_on_the_record_opens_a_case_that_waits_for_equipment() {
    let w = world().await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    let laptop = json!({ "title": "Laptop 14", "employee": ASHA, "area": "equipment", "issuedOn": "2025-01-10" });
    let laptop = w.made("documents", laptop).await;
    w.leaves(&asha, "2025-01-31").await;
    let all = w.get("/exits").await;
    let case = &all["exits"][0];
    assert_eq!(
        (&case["stage"], &case["lastDay"], &case["daysLeft"]),
        (&json!("clearance"), &json!("2025-01-31"), &Value::Null)
    );
    assert_eq!(case["held"].as_array().unwrap().len(), 1);
    let path = format!("/exits/{}/stage", case["id"].as_str().unwrap());
    let closed = json!({ "stage": "exited" });
    let (s, v) = w.post(&path, closed.clone()).await;
    assert!(s == CONFLICT && says(&v, "Laptop 14"), "{v}");
    let back = json!({ "stage": "withdrawn", "note": "Back" });
    let (s, v) = w.post(&path, back).await;
    assert!(s == CONFLICT && says(&v, "Rehire"), "{v}");
    let (s, v) = w
        .change("documents", &laptop, json!({ "returnedOn": "2025-01-31" }))
        .await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(w.moved(&path, closed).await["open"], false);
    let again =
        json!({ "employeeId": asha, "resignedOn": "2025-01-01", "exitType": "resignation" });
    let (s, v) = w.post("/exits", again).await;
    assert_eq!(s, CONFLICT, "gone already: {v}");
    w.h.drop().await;
}

#[tokio::test]
async fn cancelled_exits_and_rehires_close_the_case() {
    let w = world().await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    let ravi = w.hire("Ravi Shah", "ravi@acme.com", false).await;
    w.leaves(&asha, "2999-01-31").await;
    w.leaves(&ravi, "2025-01-31").await;
    let stays = json!({ "reason": "Stays" });
    let (s, v) = w
        .post(&format!("/employees/{asha}/exit/cancel"), stays)
        .await;
    assert_eq!(s, OK, "{v}");
    let back = json!({ "joinDate": "2025-06-01", "reason": "Back", "jobTitle": "Engineer", "employmentType": "full-time" });
    let (s, v) = w.post(&format!("/employees/{ravi}/rehire"), back).await;
    assert_eq!(s, OK, "{v}");
    let all = w.get("/exits").await;
    let stage = |id: &str| {
        let rows = all["exits"].as_array().unwrap();
        let found = rows.iter().find(|c| c["employeeId"] == id);
        found.unwrap()["stage"].clone()
    };
    assert_eq!(
        (stage(&asha), stage(&ravi)),
        (json!("withdrawn"), json!("exited"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn notices_reach_the_audience_that_works_here() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    w.hire("Ravi Shah", "ravi@acme.com", false).await;
    let plain = json!({ "kind": "event", "title": "Town hall", "text": "At four", "link": "", "audience": "all" });
    let notice = |more: Value| with(plain.clone(), &more);
    w.wrong(
        "/notices",
        vec![
            (notice(json!({ "kind": "gossip" })), "kind"),
            (notice(json!({ "title": " " })), "title"),
            (notice(json!({ "link": "javascript:alert(1)" })), "link"),
            (notice(json!({ "audience": "dogs" })), "audience"),
            (notice(json!({ "audience": "department" })), "department"),
            (notice(json!({ "audience": "people" })), "employees"),
        ],
    )
    .await;
    for (more, reached) in [
        (json!({ "link": "https://meet.example/1" }), 2),
        (json!({ "audience": "people", "employees": [asha] }), 1),
    ] {
        let (s, v) = w.post("/notices", notice(more)).await;
        assert_eq!((s, &v["sent"]), (MADE, &json!(reached)), "{v}");
    }
    let sales = json!({ "audience": "department", "department": "Sales" });
    let (s, _) = w.post("/notices", notice(sales)).await;
    assert_eq!(s, CONFLICT, "nobody there");
    let told = w.h.told("hr.notices.created").await;
    assert!(told.iter().any(|t| t["to"] == json!([ASHA])), "{told:?}");
    let sent = w.get("/notices").await;
    assert_eq!(sent["items"].as_array().unwrap().len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn an_announcement_is_drafted_published_changed_and_taken_down() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    let day = today(&w.h.records, ORG).await;
    let plain = json!({ "title": " Office moves ", "body": "To floor 4", "category": "event", "audience": "all", "status": "draft" });
    let one = |more: Value| with(plain.clone(), &more);
    let page = "/announcements";
    w.wrong(
        page,
        vec![
            (one(json!({ "title": "" })), "title"),
            (one(json!({ "body": " " })), "body"),
            (one(json!({ "category": "gossip" })), "category"),
            (one(json!({ "status": "gone" })), "status"),
            (one(json!({ "audience": "dogs" })), "audience"),
            (one(json!({ "audience": "department" })), "department"),
            (one(json!({ "audience": "people" })), "employees"),
            (
                one(json!({ "audience": "people", "employees": ["x"] })),
                "employees",
            ),
            (one(json!({ "publishDate": "soon" })), "publishDate"),
            (
                one(json!({ "publishDate": day, "expiresOn": "2020-01-01" })),
                "expiresOn",
            ),
        ],
    )
    .await;
    let member =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/hr{page}"),
            None,
            Some(&w.member),
        )
        .await;
    assert_eq!(member.0, StatusCode::FORBIDDEN);
    let (s, a) = w.post(page, plain.clone()).await;
    assert_eq!((s, &a["title"]), (MADE, &json!("Office moves")), "{a}");
    let path = format!("{page}/{}", a["id"].as_str().unwrap());
    let chosen = json!({ "status": "published", "audience": "people", "employees": [asha], "department": "Tech", "pinned": true, "version": a["version"] });
    let (s, b) = w.put(&path, one(chosen.clone())).await;
    assert_eq!((s, &b["publishDate"]), (OK, &json!(day)), "{b}");
    assert_eq!(
        (&b["department"], &b["editedBy"]),
        (&json!(""), &json!("hr@acme.com"))
    );
    let (s, _) = w.put(&path, one(chosen)).await;
    assert_eq!(s, CONFLICT, "somebody changed it meanwhile");
    let told = w.h.told("hr.announcements.updated").await;
    assert_eq!(
        (&told[0]["to"], &told[0]["audience"]),
        (&json!([ASHA]), &json!("people"))
    );
    assert_eq!(
        w.h.told("hr.announcements.created").await[0]["audience"],
        "employees"
    );
    assert_eq!(w.get(page).await["items"][0]["pinned"], true);
    let gone = async || w.call(&w.hr, Method::DELETE, &path, None).await.0;
    assert_eq!((gone().await, gone().await), (OK, StatusCode::NOT_FOUND));
    assert_eq!(w.get(page).await["items"], json!([]));
    assert_eq!(w.h.told("hr.announcements.deleted").await.len(), 1);
    w.h.drop().await;
}

/// Who a plan can pay, by name.
fn statuses(plan: &Value) -> Value {
    let rows = plan["people"].as_array().unwrap();
    let by_name = |r: &Value| (r["name"].as_str().unwrap().to_owned(), r["status"].clone());
    Value::Object(rows.iter().map(by_name).collect::<Map<_, _>>())
}

#[tokio::test]
async fn the_payroll_plan_says_who_can_be_paid() {
    let w = world().await;
    let asha = w.hire("Asha Rao", ASHA, true).await;
    let ravi = w.hire("Ravi Shah", "ravi@acme.com", true).await;
    for (name, email, of) in [
        ("Uma Iyer", "uma@acme.com", "intern"),
        ("Zed Low", "zed@acme.com", "full-time"),
    ] {
        let body = json!({ "name": name, "email": email, "jobTitle": "Help", "employmentType": of, "joinDate": "2024-01-01" });
        let (s, v) = w.post("/hire", body).await;
        assert_eq!(s, MADE, "{v}");
    }
    let switch =
        json!({ "values": { "payrollEligible": false, "description": "Paid by their school" } });
    let (s, v) = w.put("/setup/employment-type/intern", switch).await;
    assert_eq!(s, OK, "{v}");
    let all = w.get("/setup").await;
    let types = all["lists"]["employment-type"].as_array().unwrap();
    let intern = types.iter().find(|t| t["id"] == "intern").unwrap();
    assert_eq!(
        (&intern["people"], &intern["values"]["payrollEligible"]),
        (&json!(1), &json!(false))
    );

    let plan = w.get("/payroll/plan?month=2024-03").await;
    assert_eq!(plan["gross"], 200_000.0);
    let said = json!({ "Asha Rao": "ready", "Ravi Shah": "ready", "Uma Iyer": "not-in-payroll", "Zed Low": "no-salary" });
    assert_eq!(statuses(&plan), said);

    let run = |who: Value| json!({ "month": "2024-03", "employees": who });
    let wrong = vec![
        (run(json!([])), "employees"),
        (run(json!(["nobody"])), "employees"),
    ];
    w.wrong("/payroll/runs", wrong).await;
    let (s, first) = w.post("/payroll/runs", run(json!([asha]))).await;
    assert_eq!(s, MADE, "{first}");
    assert_eq!(first["run"]["values"]["employees"], 1.0);
    let plan = w.get("/payroll/plan?month=2024-03").await;
    assert_eq!(statuses(&plan)["Asha Rao"], "already-run");
    // Everyone else comes into a second run, and working the first out again does not take them.
    let (s, second) = w.post("/payroll/runs", json!({ "month": "2024-03" })).await;
    assert_eq!(s, MADE, "{second}");
    let lines = second["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["values"]["employeeEmail"], "ravi@acme.com");
    let path = format!(
        "/payroll/runs/{}/recompute",
        first["run"]["id"].as_str().unwrap()
    );
    let (s, again) = w.post(&path, json!({})).await;
    assert_eq!(
        (s, again["lines"].as_array().unwrap().len()),
        (OK, 1),
        "{again}"
    );
    let (s, _) = w.post("/payroll/runs", run(json!([ravi]))).await;
    assert_eq!(s, CONFLICT, "nobody left");
    let (s, _) = w.call(&w.hr, Method::GET, "/payroll/plan", None).await;
    assert_eq!(s, WRONG);
    w.h.drop().await;
}

#[tokio::test]
async fn payroll_opens_on_its_day_of_the_month() {
    let w = world().await;
    w.hire("Asha Rao", ASHA, true).await;
    let day = today(&w.h.records, ORG).await;
    let dom: u32 = day[8..].parse().unwrap();
    let path = format!("/payroll/plan?month={}", &day[..7]);
    for (from, opens) in [(dom, true), (dom + 1, false)] {
        if from <= 31 {
            w.settings(json!({ "runFromDay": from })).await;
            let (s, v) = w.call(&w.hr, Method::GET, &path, None).await;
            assert_eq!(s == OK, opens, "{from}: {v}");
        }
    }
    w.h.drop().await;
}

#[tokio::test]
async fn tools_set_the_company_up_without_showing_pay() {
    let w = world().await;
    let asha = w.hire("Asha Rao", ASHA, true).await;
    let pay = json!({ "minPay": 98765, "maxPay": 98766 });
    let grade = w.entry("grade", "G5", pay).await;
    let mut c = w.h.mcp().await;
    let read = json!({ "org": ORG });
    let ask = with(read.clone(), &json!({ "reason": "Asked by the owner" }));
    let with_reason = |more: Value| with(ask.clone(), &more);
    let yes = |more: Value| with(with_reason(more), &json!({ "confirm": true }));
    let setup = c.call("get_company_setup", read.clone()).await.unwrap();
    assert!(
        !portal_engine::testing::said(&setup).contains("9876"),
        "{setup}"
    );
    let ranged = json!({ "list": "grade", "name": "G6", "values": { "minPay": 1 } });
    let no = c.call("save_company_setup", with_reason(ranged)).await;
    let no = no.unwrap_err();
    assert!(no.contains("Company setup page"), "{no}");
    let renamed =
        json!({ "list": "grade", "entry_id": grade, "name": "G7", "values": { "level": 7 } });
    let out = c
        .call("save_company_setup", with_reason(renamed))
        .await
        .unwrap();
    assert!(
        !portal_engine::testing::said(&out).contains("9876"),
        "{out}"
    );
    let kept = w.named("grade", "G7").await;
    assert_eq!(kept["values"]["minPay"], 98765.0);
    let work = json!({ "employee_id": asha, "changes": { "grade": grade, "workFrom": "remote", "city": null } });
    let out = c
        .call("change_work_arrangement", with_reason(work))
        .await
        .unwrap();
    assert_eq!(
        (&out["names"]["grade"], &out["workFrom"]),
        (&json!("G7"), &json!("remote"))
    );
    let about = json!({ "employee_id": asha, "changes": { "bio": "x" } });
    let no = c.call("change_work_arrangement", with_reason(about)).await;
    assert!(no.is_err());
    let team = json!({ "list": "team", "name": "Core" });
    let team = c
        .call("save_company_setup", with_reason(team))
        .await
        .unwrap();
    let gone = json!({ "list": "team", "entry_id": team["id"] });
    c.call("delete_company_setup", yes(gone)).await.unwrap();

    let lines = c.call("get_reporting_lines", read.clone()).await.unwrap();
    assert_eq!(lines["people"][0]["name"], "Asha Rao");
    let notice = json!({ "kind": "general", "title": "Hello", "audience": "all" });
    c.call("send_staff_notice", yes(notice)).await.unwrap();
    let sent = c.call("list_staff_notices", read.clone()).await.unwrap();
    assert_eq!(sent["items"][0]["title"], "Hello");
    let words = json!({ "title": "Party", "body": "At six", "category": "event", "audience": "all", "status": "published" });
    let said = c.call(
        "save_staff_announcement",
        yes(json!({ "announcement": words })),
    );
    let id = said.await.unwrap()["id"].clone();
    let all = c
        .call("list_staff_announcements", read.clone())
        .await
        .unwrap();
    assert_eq!(all["items"][0]["title"], "Party");
    let down = yes(json!({ "announcement_id": id }));
    c.call("delete_staff_announcement", down).await.unwrap();
    let march = with(read.clone(), &json!({ "month": "2024-03" }));
    let plan = c.call("get_payroll_plan", march).await.unwrap();
    assert_eq!(plan["people"][0]["status"], "ready");
    assert_private(&plan);
    let chosen = json!({ "month": "2024-03", "employee_ids": [asha] });
    let run = c
        .call("prepare_payroll_run", with_reason(chosen))
        .await
        .unwrap();
    assert_private(&run);

    let start =
        json!({ "employee_id": asha, "resigned_on": "2025-01-01", "exit_type": "resignation" });
    let case = c.call("start_exit", with_reason(start)).await.unwrap();
    assert_eq!(case["reason"], Value::Null);
    let moved = json!({ "exit_id": case["id"], "stage": "approved", "last_day": "2999-01-31", "eligible_for_rehire": true });
    let case = c.call("move_exit", yes(moved)).await.unwrap();
    assert_eq!(case["stage"], "approved");
    let all = c.call("list_exits", read.clone()).await.unwrap()["exits"].to_string();
    for hidden in ["\"settlement\"", "interviewNotes", "Asked by the owner"] {
        assert!(!all.contains(hidden), "{hidden}: {all}");
    }
    let who = with(read, &json!({ "employee_id": asha }));
    let p = c.call("get_employee_profile", who).await.unwrap();
    assert_eq!(p["work"]["workFrom"], "remote");
    w.h.drop().await;
}
