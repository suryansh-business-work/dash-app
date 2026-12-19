//! The desk's rules around people, leave and payroll, and its MCP tools, end to end (see `tests.rs` for the world).

use crate::rules::today;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::{add_days, shift_month};
use portal_engine::events::Envelope;
use portal_engine::records::RecordView;
use portal_engine::testing::member_event;
use serde_json::{Map, Value, json};

const OK: StatusCode = StatusCode::OK;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

impl World {
    pub async fn get(&self, path: &str) -> Value {
        let (s, v) = self.call(&self.hr, Method::GET, path, None).await;
        assert_eq!(s, OK, "{path}: {v}");
        v
    }

    pub async fn values(&self, module: &str, id: &str) -> Map<String, Value> {
        let rec: RecordView = self.h.records.get(ORG, module, id).await.unwrap().unwrap();
        rec.values
    }

    /// The settings with `values` changed.
    pub async fn settings(&self, values: Value) {
        let body = Some(json!({ "values": values }));
        let (s, v) = self.call(&self.hr, Method::PUT, "/settings", body).await;
        assert_eq!(s, OK, "{v}");
    }

    /// Asha reports to nobody; Ravi and Meera as given.
    pub async fn report_to(&self, id: &str, manager: &str) {
        let job = json!({ "jobTitle": "Engineer", "employmentType": "full-time", "managerId": manager,
            "effectiveDate": "2025-01-01", "reason": "manager-change" });
        let (s, v) = self.post(&format!("/employees/{id}/job"), job).await;
        assert_eq!(s, OK, "{v}");
    }

    pub async fn leave_type(&self, code: &str, paid: bool, quota: i64) {
        self.seed("leave-types", json!({ "name": code, "code": code, "paid": paid, "annualQuota": quota, "accrual": "yearly", "active": true }))
            .await;
    }

    async fn leave(&self, code: &str, from: &str, to: &str, status: &str) -> String {
        self.seed("leave", json!({ "employee": "asha@acme.com", "leaveType": code, "startDate": from, "endDate": to, "status": status }))
            .await
    }

    /// Prepares March 2024 and answers the run's id.
    async fn march(&self) -> String {
        let (s, r) = self
            .post("/payroll/runs", json!({ "month": "2024-03" }))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{r}");
        r["run"]["id"].as_str().unwrap().to_owned()
    }
}

fn exit_on(day: &str) -> Value {
    json!({ "exitType": "resignation", "exitDate": day, "eligibleForRehire": true })
}

#[tokio::test]
async fn the_overview_counts_this_months_moves_departments_and_unrecorded_members() {
    let w = world().await;
    let day = today();
    for (name, email, department, join) in [
        ("Asha", "asha@acme.com", "Sales", day.as_str()),
        ("Ravi", "ravi@acme.com", "Sales", "2024-01-01"),
        ("Meera", "meera@acme.com", "", "2024-01-01"),
        ("Dev", "dev@acme.com", "Design", "2999-01-01"),
    ] {
        let (s, v) = w
            .post("/hire", json!({ "name": name, "email": email, "jobTitle": "Lead", "employmentType": "full-time", "department": department, "joinDate": join }))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
    }
    w.seed("employees", json!({ "name": "Old", "email": "old@acme.com", "jobTitle": "Lead", "employmentType": "full-time", "department": "Sales", "status": "exited", "joinDate": "2020-01-01", "exitDate": format!("{}-01", &day[..7]) }))
        .await;
    w.h.send(member_event(
        ORG,
        "nia@acme.com",
        "member",
        &["employee"],
        1,
    ))
    .await;
    w.h.send(member_event(
        ORG,
        "asha@acme.com",
        "member",
        &["hr", "employee"],
        2,
    ))
    .await;
    let o = w.get("/overview").await;
    assert_eq!(o["counts"]["joinedThisMonth"], 1, "{o}");
    assert_eq!(o["counts"]["exitedThisMonth"], 1);
    assert_eq!(
        o["departments"],
        json!([{ "name": "Sales", "count": 2 }, { "name": "", "count": 1 }, { "name": "Design", "count": 1 }])
    );
    assert_eq!(o["unrecorded"], json!(["nia@acme.com"]));
    w.h.drop().await;
}

#[tokio::test]
async fn generated_codes_step_over_codes_already_given() {
    let w = world().await;
    for code in ["EMP-0001", "emp-0002"] {
        let (s, v) = w
            .post("/hire", json!({ "name": code, "email": format!("{code}@acme.com"), "employeeCode": code, "jobTitle": "Lead", "employmentType": "full-time", "joinDate": "2024-01-01" }))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
    }
    assert_eq!(w.get("/settings").await["nextCode"], "EMP-0003");
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    assert_eq!(
        w.values("employees", &asha).await["employeeCode"],
        "EMP-0003"
    );
    let s = w.get("/settings").await;
    assert_eq!(s["settings"]["values"]["nextCode"], 4.0, "{s}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_job_change_needs_a_change_a_working_manager_and_no_circle() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    let ravi = w.hire("Ravi Kumar", "ravi@acme.com", false).await;
    let meera = w.hire("Meera Shah", "meera@acme.com", false).await;
    w.report_to(&ravi, &asha).await;
    w.report_to(&meera, &ravi).await;
    let job = |manager: &str, title: &str| {
        json!({ "jobTitle": title, "employmentType": "full-time", "managerId": manager, "effectiveDate": "2025-02-01",
            "reason": "promotion", "note": "After the spring review", "probationEndDate": "2024-07-01" })
    };
    let path = format!("/employees/{asha}/job");
    let (s, v) = w.post(&path, job(&asha, "Engineer")).await;
    assert_eq!(s, INVALID, "{v}");
    let (s, v) = w.post(&path, job(&meera, "Engineer")).await;
    assert_eq!(s, INVALID, "{v}");
    assert_eq!(
        v["fields"]["managerId"],
        "Meera Shah already reports up to this person, so this would go round in a circle"
    );
    let (s, v) = w.post(&path, job("", "Engineer")).await;
    assert_eq!(s, CONFLICT, "{v}");
    assert_eq!(v["error"], "Nothing in the job changed");

    let (s, _) = w
        .post(&format!("/employees/{meera}/exit"), exit_on("2024-02-01"))
        .await;
    assert_eq!(s, OK);
    let (s, v) = w.post(&path, job(&meera, "Engineer")).await;
    assert_eq!(s, INVALID);
    assert_eq!(
        v["fields"]["managerId"],
        "This manager has left. Choose someone who still works here"
    );

    let (s, v) = w.post(&path, job("", "Head of engineering")).await;
    assert_eq!(s, OK, "{v}");
    let p = w.get(&format!("/employees/{asha}/profile")).await;
    let entry = &p["history"][0]["values"];
    assert_eq!(entry["kind"], "job-changed");
    assert_eq!(entry["note"], "After the spring review");
    let long = json!({ "jobTitle": "X", "employmentType": "full-time", "effectiveDate": "2025-02-01", "reason": "promotion", "note": "x".repeat(1001) });
    let (s, v) = w.post(&path, long).await;
    assert_eq!(s, INVALID);
    assert_eq!(v["fields"]["note"], "Must be at most 1000 characters");
    w.h.drop().await;
}

#[tokio::test]
async fn an_exit_hands_the_direct_reports_over() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    let ravi = w.hire("Ravi Kumar", "ravi@acme.com", false).await;
    let meera = w.hire("Meera Shah", "meera@acme.com", false).await;
    let dev = w.hire("Dev Patel", "dev@acme.com", false).await;
    let nia = w.hire("Nia Roy", "nia@acme.com", false).await;
    w.report_to(&ravi, &asha).await;
    w.report_to(&meera, &ravi).await;
    w.report_to(&dev, &ravi).await;
    w.report_to(&nia, &dev).await;
    let path = format!("/employees/{ravi}/exit");
    let (s, v) = w.post(&path, exit_on("2999-01-31")).await;
    assert_eq!(s, INVALID, "{v}");
    assert_eq!(
        v["fields"]["handOverTo"],
        "2 people report to Ravi Kumar. Choose who they report to next"
    );
    let to = |id: &str| {
        let mut body = exit_on("2999-01-31");
        body["handOverTo"] = json!(id);
        body
    };
    for bad in [&ravi, "nobody"] {
        let (s, v) = w.post(&path, to(bad)).await;
        assert_eq!(s, INVALID, "{v}");
        assert_eq!(
            v["fields"]["handOverTo"],
            "Choose someone else who still works here"
        );
    }
    let (s, v) = w.post(&path, to(&nia)).await;
    assert_eq!(s, INVALID, "{v}");
    assert_eq!(
        v["fields"]["handOverTo"],
        "Nia Roy works under Dev Patel, so they cannot take over. Choose someone else"
    );
    assert_eq!(w.values("employees", &ravi).await["status"], "active");

    // One of the reports takes over and reports to the leaver's own manager.
    let (s, v) = w.post(&path, to(&meera)).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["handedOver"], 2);
    assert_eq!(v["employee"]["values"]["status"], "on-notice");
    let dev_now = w.values("employees", &dev).await;
    assert_eq!(dev_now["manager"], json!(meera));
    assert_eq!(dev_now["managerEmail"], "meera@acme.com");
    assert_eq!(w.values("employees", &meera).await["manager"], json!(asha));
    let p = w.get(&format!("/employees/{dev}/profile")).await;
    assert_eq!(
        p["history"][0]["values"]["summary"],
        "Moved from Ravi Kumar, who is leaving"
    );

    let (s, v) = w
        .post(&format!("/employees/{dev}/exit"), exit_on("2999-01-31"))
        .await;
    assert_eq!(s, INVALID);
    assert_eq!(
        v["fields"]["handOverTo"],
        "1 person reports to Dev Patel. Choose who they report to next"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_rehire_sets_the_whole_job_and_keeps_what_is_left_out() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    let ravi = w.hire("Ravi Kumar", "ravi@acme.com", false).await;
    w.report_to(&asha, &ravi).await;
    let exit = format!("/employees/{asha}/exit");
    let rehire = format!("/employees/{asha}/rehire");
    assert_eq!(w.post(&exit, exit_on("2024-06-30")).await.0, OK);
    let (s, v) = w
        .post(&rehire, json!({ "joinDate": "2024-07-01", "reason": "Back", "managerId": "nobody", "noticePeriodDays": -1, "probationEndDate": "2024-06-01", "employmentType": "x" }))
        .await;
    assert_eq!(s, INVALID, "{v}");
    for f in [
        "managerId",
        "noticePeriodDays",
        "probationEndDate",
        "employmentType",
    ] {
        assert!(v["fields"][f].is_string(), "{f}: {v}");
    }
    let (s, v) = w
        .post(&rehire, json!({ "joinDate": "2024-07-01", "reason": "Came back", "jobTitle": "Lead", "location": "Pune", "department": "Tech", "probationEndDate": "2024-09-30", "noticePeriodDays": 60 }))
        .await;
    assert_eq!(s, OK, "{v}");
    let now = &v["employee"]["values"];
    assert_eq!(now["manager"], json!(ravi), "the old manager stays");
    assert_eq!(now["location"], "Pune");
    assert_eq!(now["probationEndDate"], "2024-09-30");
    assert_eq!(now["noticePeriodDays"], 60.0);
    assert_eq!(now["employmentType"], "full-time");
    assert!(now["exitDate"].is_null());

    // Again, after the manager left: nobody, and a chosen manager wins.
    assert_eq!(w.post(&exit, exit_on("2024-10-31")).await.0, OK);
    assert_eq!(
        w.post(&format!("/employees/{ravi}/exit"), exit_on("2024-10-31"))
            .await
            .0,
        OK
    );
    let (s, v) = w
        .post(
            &rehire,
            json!({ "joinDate": "2024-12-01", "reason": "Third time", "department": "" }),
        )
        .await;
    assert_eq!(s, OK, "{v}");
    assert!(v["employee"]["values"]["manager"].is_null());
    assert!(v["employee"]["values"]["department"].is_null());
    assert_eq!(v["employee"]["values"]["jobTitle"], "Lead");
    w.h.drop().await;
}

#[tokio::test]
async fn one_pay_revision_a_day() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    let pay = |from: &str| {
        json!({ "effectiveFrom": from, "reason": "revision", "currency": "INR",
            "lines": [{ "label": "Basic", "kind": "earning", "amount": 120000 }] })
    };
    let path = format!("/employees/{asha}/compensation");
    let (s, v) = w.post(&path, pay("2024-01-01")).await;
    assert_eq!(s, INVALID, "{v}");
    assert!(
        v["fields"]["effectiveFrom"]
            .as_str()
            .unwrap()
            .starts_with("There is already a pay revision from this day"),
        "{v}"
    );
    assert_eq!(
        w.post(&path, pay("2024-02-01")).await.0,
        StatusCode::CREATED
    );
    w.h.drop().await;
}

#[tokio::test]
async fn hr_cancels_waiting_and_approved_leave_with_a_reason() {
    let w = world().await;
    w.hire("Asha Rao", "asha@acme.com", false).await;
    w.leave_type("casual", true, 12).await;
    let id = w
        .leave("casual", "2025-03-03", "2025-03-04", "approved")
        .await;
    let path = format!("/leave/{id}/cancel");
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "note": "No" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w.post(&path, json!({ "note": "no" })).await;
    assert_eq!(s, INVALID);
    assert_eq!(v["fields"]["note"], "Say why the leave is cancelled");
    let (s, v) = w.post(&path, json!({ "note": "Booked twice" })).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["leave"]["values"]["status"], "cancelled");
    assert_eq!(v["leave"]["values"]["decisionNote"], "Booked twice");
    assert_eq!(v["leave"]["values"]["approver"], "hr@acme.com");
    assert_eq!(
        w.post(&path, json!({ "note": "Again" })).await.0,
        CONFLICT,
        "only once"
    );
    let waiting = w
        .leave("casual", "2025-03-05", "2025-03-05", "pending")
        .await;
    let (s, _) = w
        .post(
            &format!("/leave/{waiting}/cancel"),
            json!({ "note": "Not needed" }),
        )
        .await;
    assert_eq!(s, OK);
    let (s, _) = w
        .post("/leave/nothing/cancel", json!({ "note": "Not here" }))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let own = w
        .seed("leave", json!({ "employee": "hr@acme.com", "leaveType": "casual", "startDate": "2025-03-05", "endDate": "2025-03-05", "status": "pending" }))
        .await;
    let (s, _) = w
        .post(
            &format!("/leave/{own}/cancel"),
            json!({ "note": "My own leave" }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn approval_checks_the_balance_again_and_payroll_locks_unpaid_leave() {
    let w = world().await;
    w.hire("Asha Rao", "asha@acme.com", true).await;
    w.settings(json!({ "trackingStartYear": 2024 })).await;
    w.leave_type("casual", true, 3).await;
    w.leave_type("unpaid", false, 0).await;
    let yes = json!({ "approve": true });
    // 2 of 3 days, then 2 more: both were asked for while the balance still had them.
    let first = w
        .leave("casual", "2024-04-01", "2024-04-02", "pending")
        .await;
    let second = w
        .leave("casual", "2024-04-03", "2024-04-04", "pending")
        .await;
    let (s, v) = w
        .post(&format!("/leave/{first}/decision"), yes.clone())
        .await;
    assert_eq!(s, OK, "the first one decided gets the days: {v}");
    let (s, v) = w
        .post(&format!("/leave/{second}/decision"), yes.clone())
        .await;
    assert_eq!(s, CONFLICT, "{v}");
    assert_eq!(
        v["error"],
        "Asha Rao has 1 of the 2 days of casual this request takes. Adjust the balance first, or decline it."
    );
    let (s, _) = w
        .post(
            &format!("/leave/{second}/decision"),
            json!({ "approve": false, "note": "No days left" }),
        )
        .await;
    assert_eq!(s, OK);
    // A kind of leave without a leave type has no quota to check.
    let other = w.leave("sick", "2024-04-08", "2024-04-12", "pending").await;
    let (s, v) = w
        .post(&format!("/leave/{other}/decision"), yes.clone())
        .await;
    assert_eq!(s, OK, "{v}");

    let before = w
        .leave("unpaid", "2024-03-04", "2024-03-04", "pending")
        .await;
    let (s, v) = w
        .post(&format!("/leave/{before}/decision"), yes.clone())
        .await;
    assert_eq!(s, OK, "{v}");
    let late = w
        .leave("unpaid", "2024-03-28", "2024-04-01", "pending")
        .await;
    let run = w.march().await;
    let (s, v) = w
        .post(&format!("/payroll/runs/{run}/approve"), json!({}))
        .await;
    assert_eq!(s, OK, "{v}");
    for (path, body) in [
        (format!("/leave/{late}/decision"), yes.clone()),
        (
            format!("/leave/{before}/cancel"),
            json!({ "note": "Came to work" }),
        ),
    ] {
        let (s, v) = w.post(&path, body).await;
        assert_eq!(s, CONFLICT, "{path}: {v}");
        assert!(
            v["error"]
                .as_str()
                .unwrap()
                .starts_with("The payroll for 2024-03 is already approved"),
            "{v}"
        );
    }
    // Back in draft, the month is open again.
    let (s, _) = w
        .post(
            &format!("/payroll/runs/{run}/return"),
            json!({ "note": "More leave" }),
        )
        .await;
    assert_eq!(s, OK);
    assert_eq!(w.post(&format!("/leave/{late}/decision"), yes).await.0, OK);
    w.h.drop().await;
}

#[tokio::test]
async fn unpaid_leave_has_no_balance_to_adjust() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    w.leave_type("unpaid", false, 0).await;
    let body = |code: &str| json!({ "employeeId": asha, "leaveType": code, "leaveYear": 2025, "days": 1, "note": "Extra day" });
    let (s, v) = w.post("/leave/adjustments", body("unpaid")).await;
    assert_eq!(s, INVALID);
    assert_eq!(
        v["fields"]["leaveType"],
        "Unpaid leave has no balance to adjust"
    );
    let (s, v) = w.post("/leave/adjustments", body("casual")).await;
    assert_eq!(s, INVALID);
    assert_eq!(v["fields"]["leaveType"], "Choose a leave type");
    w.h.drop().await;
}

#[tokio::test]
async fn payroll_is_prepared_at_most_a_month_ahead() {
    let w = world().await;
    let this = &today()[..7];
    let (s, v) = w
        .post("/payroll/runs", json!({ "month": shift_month(this, 2) }))
        .await;
    assert_eq!(s, INVALID, "{v}");
    assert_eq!(
        v["fields"]["month"],
        "Prepare payroll at most one month ahead"
    );
    let (s, _) = w
        .post("/payroll/runs", json!({ "month": shift_month(this, 1) }))
        .await;
    assert_eq!(s, StatusCode::CREATED);
    w.h.drop().await;
}

#[tokio::test]
async fn a_run_is_approved_only_with_todays_figures() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", true).await;
    let run = w.march().await;
    let path = format!("/payroll/runs/{run}");
    let fresh = w.get(&path).await;
    assert_eq!(fresh["stale"], json!([]));
    assert_eq!(fresh["lines"].as_array().unwrap().len(), 1);

    let pay = json!({ "effectiveFrom": "2024-03-01", "reason": "revision", "currency": "INR",
        "lines": [{ "label": "Basic", "kind": "earning", "amount": 120000 }] });
    let (s, v) = w
        .post(&format!("/employees/{asha}/compensation"), pay)
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    w.hire("Ravi Kumar", "ravi@acme.com", true).await;
    assert_eq!(
        w.get(&path).await["stale"],
        json!(["Asha Rao", "Ravi Kumar"]),
        "a raise, and someone new in the month"
    );
    let (s, v) = w.post(&format!("{path}/approve"), json!({})).await;
    assert_eq!(s, CONFLICT, "{v}");
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("Asha Rao, Ravi Kumar"),
        "{v}"
    );
    let (s, v) = w.post(&format!("{path}/recompute"), json!({})).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["run"]["values"]["gross"], 220000.0);
    assert_eq!(w.get(&path).await["stale"], json!([]));
    assert_eq!(w.post(&format!("{path}/approve"), json!({})).await.0, OK);

    // An approved run keeps its figures: nothing is compared any more.
    let (s, _) = w
        .post(&format!("/employees/{asha}/exit"), exit_on("2024-03-10"))
        .await;
    assert_eq!(s, OK);
    assert_eq!(w.get(&path).await["stale"], json!([]));
    w.h.drop().await;
}

/// What Finance sends when it decides on the payroll of `run`.
fn finance_says(run: &str, status: &str, note: Value) -> Envelope {
    Envelope::new(
        "finance.payroll.updated",
        "finance",
        ORG,
        "fin@acme.com",
        0,
        json!({ "id": "f1", "title": "2024-03", "changed": ["status"], "source": format!("hr.payroll-runs:{run}"),
            "values": { "month": "2024-03", "status": status, "releasedAt": "2024-03-30T10:00:00Z", "returnNote": note } }),
    )
}

#[tokio::test]
async fn finance_releasing_or_returning_a_run_does_what_hrs_own_button_does() {
    let w = world().await;
    w.hire("Asha Rao", "asha@acme.com", true).await;
    w.hire("Ravi Kumar", "ravi@acme.com", false).await;
    let run = w.march().await;
    let path = format!("/payroll/runs/{run}");
    let lines = w.get(&path).await["lines"].clone();
    let ravi = lines[1]["id"].as_str().unwrap();
    let (s, _) = w
        .post(
            &format!("/payroll/lines/{ravi}/hold"),
            json!({ "reason": "No bank yet" }),
        )
        .await;
    assert_eq!(s, OK);
    assert_eq!(w.post(&format!("{path}/approve"), json!({})).await.0, OK);

    w.h.send(finance_says(&run, "returned", json!("Wrong pay date")))
        .await;
    let back = w.get(&path).await;
    assert_eq!(back["run"]["values"]["status"], "draft", "{back}");
    let last = |v: &Value| -> Value {
        let h: Vec<Value> =
            serde_json::from_str(v["run"]["values"]["history"].as_str().unwrap()).unwrap();
        h.last().unwrap().clone()
    };
    assert_eq!(last(&back)["action"], "returned");
    assert_eq!(last(&back)["note"], "Wrong pay date");
    assert_eq!(last(&back)["by"], "fin@acme.com");

    assert_eq!(w.post(&format!("{path}/approve"), json!({})).await.0, OK);
    w.h.send(finance_says(&run, "released", Value::Null)).await;
    let done = w.get(&path).await;
    assert_eq!(done["run"]["values"]["status"], "released");
    assert_eq!(last(&done)["note"], "Released by Finance");
    assert_eq!(done["lines"][0]["values"]["published"], true, "{done}");
    assert_eq!(
        done["lines"][1]["values"]["published"], false,
        "held salaries stay back"
    );
    // Told again, or about a payroll that is not ours: nothing more happens.
    w.h.send(finance_says(&run, "released", Value::Null)).await;
    let again = w.get(&path).await;
    assert_eq!(
        again["run"]["values"]["history"],
        done["run"]["values"]["history"]
    );
    w.h.send(finance_says("gone", "released", Value::Null))
        .await;

    // Each salary says how its payment went, and the run when all of them are paid.
    let asha = done["lines"][0]["id"].as_str().unwrap().to_owned();
    let salary = |values: Value| {
        Envelope::new(
            "finance.salaries.updated",
            "finance",
            ORG,
            "fin@acme.com",
            0,
            json!({ "id": "s1", "title": "Asha Rao", "changed": ["status"], "source": format!("hr.payroll-lines:{asha}"), "values": values }),
        )
    };
    w.h.send(salary(
        json!({ "status": "failed", "error": "Account closed" }),
    ))
    .await;
    let line = w.get(&path).await["lines"][0]["values"].clone();
    assert_eq!(
        (&line["payStatus"], &line["payNote"]),
        (&json!("failed"), &json!("Account closed"))
    );
    let paid = json!({ "status": "paid", "paidAt": "2024-03-31T10:00:00Z", "reference": "UTR-7", "error": null });
    w.h.send(salary(paid)).await;
    let mut completed = finance_says(&run, "completed", Value::Null);
    completed.data["values"]["completedAt"] = json!("2024-03-31T10:00:00Z");
    completed.data["values"]["paymentReference"] = json!("BATCH-7");
    w.h.send(completed).await;
    let after = w.get(&path).await;
    let line = &after["lines"][0]["values"];
    assert_eq!(
        (&line["payStatus"], &line["payReference"], &line["payNote"]),
        (&json!("paid"), &json!("UTR-7"), &Value::Null)
    );
    assert_eq!(after["run"]["values"]["payReference"], "BATCH-7");
    assert_eq!(after["run"]["values"]["status"], "released");
    w.h.drop().await;
}

#[tokio::test]
async fn due_months_are_drafted_on_schedule_when_asked_for() {
    let w = world().await;
    w.hire("Asha Rao", "asha@acme.com", true).await;
    // Due at once: the pay day is tomorrow or the month's end, drafted up to 28 days before it.
    let pay_day: u32 = add_days(&today(), 1)[8..].parse().unwrap();
    w.settings(json!({ "payDay": pay_day, "draftLeadDays": 28 }))
        .await;
    crate::draft_all(&w.h.records).await.unwrap();
    assert_eq!(
        w.get("/payroll/runs").await["runs"],
        json!([]),
        "off unless asked for"
    );
    w.settings(json!({ "autoDraft": true })).await;
    let due = w.get("/payroll/runs").await["dueMonths"].clone();
    assert!(!due.as_array().unwrap().is_empty());
    w.h.run_schedules().await;
    let after = w.get("/payroll/runs").await;
    assert_eq!(after["dueMonths"], json!([]), "{after}");
    let run = &after["runs"][0];
    assert_eq!(run["values"]["employees"], 1.0);
    assert!(
        run["values"]["history"]
            .as_str()
            .unwrap()
            .contains("On schedule")
    );
    assert_eq!(run["createdBy"], "hr@schedule");
    // HR deleted the drafts: they are not made again.
    for r in after["runs"].as_array().unwrap() {
        let path = format!("/payroll/runs/{}", r["id"].as_str().unwrap());
        let (s, _) = w.call(&w.hr, Method::DELETE, &path, None).await;
        assert_eq!(s, StatusCode::NO_CONTENT);
    }
    crate::draft_all(&w.h.records).await.unwrap();
    assert_eq!(w.get("/payroll/runs").await["runs"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn the_exit_sweep_runs_on_schedule() {
    let w = world().await;
    let asha = w
        .seed("employees", json!({ "name": "Asha Rao", "email": "asha@acme.com", "jobTitle": "Lead", "employmentType": "full-time", "status": "on-notice", "joinDate": "2020-01-01", "exitDate": "2024-01-31" }))
        .await;
    w.h.run_schedules().await;
    assert_eq!(w.values("employees", &asha).await["status"], "exited");
    w.h.drop().await;
}

/// Nothing a tool answers may hold an amount, an account, a tax number or a home detail.
pub fn assert_private(answer: &Value) {
    let text = portal_engine::testing::said(answer);
    for word in [
        "gross",
        "\"net\"",
        "deductions",
        "breakdown",
        "ifsc",
        "bankAccount",
        "\"pan\"",
        "uan",
        "100000",
        "9012",
        "dateOfBirth",
        "address",
        "ABCDE1234F",
    ] {
        assert!(!text.contains(word), "{word} in {text}");
    }
}

#[tokio::test]
async fn tools_run_the_desk_without_showing_pay_or_bank_details() {
    let w = world().await;
    w.leave_type("casual", true, 12).await;
    let mut c = w.h.mcp().await;
    let base = json!({ "org": ORG, "reason": "Asked by the owner" });
    let with = |extra: Value| {
        let mut args = base.clone();
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        args
    };
    let hired = c
        .call("hire_employee", with(json!({ "name": "Asha Rao", "email": "asha@acme.com", "job_title": "Engineer", "employment_type": "full-time", "join_date": "2024-01-01", "department": "Tech" })))
        .await
        .unwrap();
    assert_eq!(hired["employee"]["values"]["employeeCode"], "EMP-0001");
    assert_eq!(hired["employee"]["hasBankAccount"], false);
    let asha = hired["employee"]["id"].as_str().unwrap().to_owned();
    let ravi = w.hire("Ravi Kumar", "ravi@acme.com", true).await;
    let bank = json!({ "accountName": "Asha Rao", "accountNumber": "123456789012", "ifsc": "HDFC0001234", "pan": "ABCDE1234F", "reason": "First account" });
    assert_eq!(w.post(&format!("/employees/{asha}/bank"), bank).await.0, OK);

    let bad = c
        .call("hire_employee", with(json!({ "name": "", "email": "x", "job_title": "", "employment_type": "x", "join_date": "x" })))
        .await
        .unwrap_err();
    assert!(!bad.is_empty());
    let changed = c
        .call("change_employee_job", with(json!({ "employee_id": asha, "change_reason": "promotion", "effective_date": "2024-05-01", "job_title": "Lead", "manager_id": ravi })))
        .await
        .unwrap();
    assert_eq!(changed["employee"]["values"]["department"], "Tech", "kept");
    assert_eq!(changed["employee"]["hasBankAccount"], true);

    // A last day needs the user's yes, and Ravi's report needs a new manager.
    let exit = json!({ "employee_id": ravi, "exit_type": "resignation", "last_working_day": "2999-01-31", "eligible_for_rehire": true });
    let no = c
        .call("record_employee_exit", with(exit.clone()))
        .await
        .unwrap_err();
    assert!(no.contains("confirm"), "{no}");
    let mut exit = with(exit);
    exit["confirm"] = json!(true);
    let no = c
        .call("record_employee_exit", exit.clone())
        .await
        .unwrap_err();
    assert!(no.contains("report"), "{no}");
    exit["hand_over_to"] = json!(asha);
    let left = c.call("record_employee_exit", exit.clone()).await.unwrap();
    assert_eq!(left["handedOver"], 1);
    let stays = c
        .call("cancel_employee_exit", with(json!({ "employee_id": ravi })))
        .await
        .unwrap();
    assert_eq!(stays["employee"]["values"]["status"], "active");
    exit["last_working_day"] = json!("2024-06-30");
    c.call("record_employee_exit", exit).await.unwrap();
    let back = c
        .call(
            "rehire_employee",
            with(json!({ "employee_id": ravi, "join_date": "2024-07-01", "confirm": true })),
        )
        .await
        .unwrap();
    assert_eq!(back["employee"]["values"]["joinDate"], "2024-07-01");

    let leave = w
        .leave("casual", "2025-03-03", "2025-03-04", "pending")
        .await;
    let decided = c
        .call(
            "decide_leave_request",
            with(json!({ "leave_id": leave, "approve": true, "confirm": true })),
        )
        .await
        .unwrap();
    assert_eq!(decided["leave"]["values"]["status"], "approved");
    let cancelled = c
        .call(
            "cancel_leave_request",
            with(json!({ "leave_id": leave, "note": "Booked twice", "confirm": true })),
        )
        .await
        .unwrap();
    assert_eq!(cancelled["leave"]["values"]["status"], "cancelled");
    let year: i64 = today()[..4].parse().unwrap();
    let adjusted = c
        .call("adjust_leave_balance", with(json!({ "employee_id": asha, "leave_type": "casual", "leave_year": year, "days": 1.5, "confirm": true })))
        .await
        .unwrap();
    assert_eq!(adjusted["balances"]["balances"][0]["adjusted"], 1.5);
    let read = |extra: Value| {
        let mut args = json!({ "org": ORG });
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        args
    };
    let mine = c
        .call("list_leave_balances", read(json!({ "employee_id": asha })))
        .await
        .unwrap();
    assert_eq!(mine["rows"].as_array().unwrap().len(), 1);
    assert!(
        c.call("list_leave_balances", read(json!({ "employee_id": "x" })))
            .await
            .is_err()
    );

    let run = c
        .call("prepare_payroll_run", with(json!({ "month": "2024-08" })))
        .await
        .unwrap();
    let run_id = run["run"]["id"].as_str().unwrap().to_owned();
    let drafted = c
        .call("get_payroll_run", read(json!({ "run_id": run_id })))
        .await
        .unwrap();
    let line = drafted["lines"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(drafted["lines"][0]["values"]["employeeName"], "Ravi Kumar");
    let on_run = with(json!({ "run_id": run_id, "confirm": true }));
    let held = c
        .call(
            "hold_salary",
            with(json!({ "line_id": line, "confirm": true })),
        )
        .await
        .unwrap();
    assert_eq!(held["line"]["values"]["holdReason"], "Asked by the owner");
    c.call(
        "release_salary_hold",
        with(json!({ "line_id": line, "confirm": true })),
    )
    .await
    .unwrap();
    c.call("recompute_payroll_run", with(json!({ "run_id": run_id })))
        .await
        .unwrap();
    c.call("approve_payroll_run", on_run.clone()).await.unwrap();
    let returned = c.call("return_payroll_run", on_run.clone()).await.unwrap();
    assert_eq!(
        returned["run"]["values"]["returnNote"],
        "Asked by the owner"
    );
    c.call("approve_payroll_run", on_run.clone()).await.unwrap();
    let released = c.call("release_payroll_run", on_run.clone()).await.unwrap();
    assert_eq!(released["lines"][0]["values"]["published"], true);
    assert!(
        c.call("delete_payroll_draft", on_run).await.is_err(),
        "a released run stays"
    );
    let april = c
        .call("prepare_payroll_run", with(json!({ "month": "2024-09" })))
        .await
        .unwrap();
    let gone = c
        .call(
            "delete_payroll_draft",
            with(json!({ "run_id": april["run"]["id"], "confirm": true })),
        )
        .await
        .unwrap();
    assert_eq!(gone["deleted"], true);

    let overview = c.call("get_hr_overview", read(json!({}))).await.unwrap();
    assert_eq!(overview["counts"]["headcount"], 2);
    let profile = c
        .call("get_employee_profile", read(json!({ "employee_id": ravi })))
        .await
        .unwrap();
    assert_eq!(profile["hasPay"], true);
    assert!(!profile["history"].as_array().unwrap().is_empty());
    let runs = c.call("list_payroll_runs", read(json!({}))).await.unwrap();
    assert_eq!(runs["runs"][0]["values"]["status"], "released");
    let one = c
        .call("get_payroll_run", read(json!({ "run_id": run_id })))
        .await
        .unwrap();
    assert_eq!(one["changedSinceWorkedOut"], json!([]));
    for answer in [
        hired, changed, left, back, decided, adjusted, run, held, released, overview, profile,
        runs, one,
    ] {
        assert_private(&answer);
    }
    assert!(
        c.call(
            "get_employee_profile",
            json!({ "org": "other", "employee_id": ravi })
        )
        .await
        .is_err(),
        "another organization's people stay its own"
    );
    w.h.drop().await;
}
