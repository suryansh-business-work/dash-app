//! The payroll rules and what they do to pay, end to end: pay types, deductions by rule and income tax (see `tests.rs`
//! for the world).

use crate::desk_tests::assert_private;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::testing::{member_event, org_event};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const MADE: StatusCode = StatusCode::CREATED;
const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const ASHA: &str = "asha@acme.com";

impl World {
    pub async fn rule(&self, part: &str, value: Value) -> String {
        let (s, v) = self
            .post(&format!("/pay-rules/{part}"), json!({ "value": value }))
            .await;
        assert_eq!(s, MADE, "{v}");
        v["id"].as_str().unwrap_or_default().to_owned()
    }

    /// Someone with a pay revision of this type, with a bank account.
    async fn paid(&self, name: &str, email: &str, joined: &str, pay: Value) -> String {
        let mut compensation =
            json!({ "effectiveFrom": joined, "reason": "hire", "currency": "INR" });
        compensation
            .as_object_mut()
            .unwrap()
            .extend(pay.as_object().unwrap().clone());
        let body = json!({
            "name": name, "email": email, "jobTitle": "Engineer", "employmentType": "full-time", "joinDate": joined,
            "bank": { "accountName": name, "accountNumber": "123456789012", "ifsc": "HDFC0001234", "bankName": "HDFC" },
            "compensation": compensation,
        });
        let (s, v) = self.post("/hire", body).await;
        assert_eq!(s, MADE, "{v}");
        v["employee"]["id"].as_str().unwrap().to_owned()
    }

    pub async fn run_month(&self, month: &str) -> Value {
        let (s, v) = self.post("/payroll/runs", json!({ "month": month })).await;
        assert_eq!(s, MADE, "{v}");
        v
    }
}

/// Someone's line in an answer with lines.
pub fn line_of<'a>(answer: &'a Value, email: &str) -> &'a Value {
    let lines = answer["lines"].as_array().unwrap();
    lines
        .iter()
        .find(|l| l["values"]["employeeEmail"] == email)
        .unwrap()
}

fn entries(line: &Value) -> Vec<Value> {
    serde_json::from_str(line["values"]["breakdown"].as_str().unwrap()).unwrap()
}

fn basic(amount: i64) -> Value {
    json!({ "lines": [{ "label": "Basic", "kind": "earning", "amount": amount }] })
}

#[tokio::test]
async fn rates_pay_the_hours_and_days_of_attendance_or_what_hr_enters() {
    let w = world().await;
    let hour = json!({ "payType": "hourly", "rate": 200 });
    let asha = w.paid("Asha Rao", ASHA, "2024-01-01", hour).await;
    w.paid(
        "Ravi Kumar",
        "ravi@acme.com",
        "2024-01-01",
        json!({ "payType": "daily", "rate": 1500 }),
    )
    .await;
    let fixed = json!({ "payType": "fixed", "lines": basic(9000)["lines"] });
    w.paid("Meera Iyer", "meera@acme.com", "2024-03-21", fixed)
        .await;
    for (who, day, status, hours) in [
        (ASHA, "2024-03-04", "present", json!(7.5)),
        (ASHA, "2024-03-05", "remote", json!(8)),
        (ASHA, "2024-04-01", "present", json!(9)),
        ("ravi@acme.com", "2024-03-04", "present", Value::Null),
        ("ravi@acme.com", "2024-03-05", "half-day", Value::Null),
        ("ravi@acme.com", "2024-03-06", "absent", Value::Null),
    ] {
        w.seed(
            "attendance",
            json!({ "employee": who, "day": day, "status": status, "hours": hours }),
        )
        .await;
    }
    let r = w.run_month("2024-03").await;
    let run = r["run"]["id"].as_str().unwrap().to_owned();
    let line = line_of(&r, ASHA);
    assert_eq!(line["values"]["gross"], 3100.0);
    assert_eq!(line["values"]["units"], 15.5);
    assert_eq!(line["values"]["payType"], "Hourly rate");
    assert_eq!(entries(line)[0]["note"], "15.5 hours at 200.00");
    assert_eq!(line_of(&r, "ravi@acme.com")["values"]["gross"], 2250.0);
    let meera = &line_of(&r, "meera@acme.com")["values"];
    assert_eq!(
        meera["gross"], 9000.0,
        "a fixed amount is not shared by days"
    );

    // HR enters the hours; they stay when the run is worked out again, and go when cleared.
    let path = format!("/payroll/lines/{}/units", line["id"].as_str().unwrap());
    w.wrong(&path, vec![(json!({ "units": 745 }), "units")])
        .await;
    let (s, v) = w.post(&path, json!({ "units": 160.25 })).await;
    assert_eq!(
        (s, &v["line"]["values"]["gross"]),
        (OK, &json!(32050.0)),
        "{v}"
    );
    assert_eq!(v["run"]["values"]["gross"], 43300.0);
    let again = format!("/payroll/runs/{run}/recompute");
    let (_, v) = w.post(&again, json!({})).await;
    assert_eq!(line_of(&v, ASHA)["values"]["units"], 160.25);
    let (_, v) = w.post(&path, json!({})).await;
    assert_eq!(v["line"]["values"]["units"], 15.5);
    let other = line_of(&r, "meera@acme.com")["id"].as_str().unwrap();
    let path = format!("/payroll/lines/{other}/units");
    assert_eq!(w.post(&path, json!({ "units": 5 })).await.0, CONFLICT);

    // Nobody said how much was worked in May: that stops the run instead of paying nothing.
    let may = w.run_month("2024-05").await;
    let line = &line_of(&may, ASHA)["values"];
    assert_eq!(line["issues"], json!(["no-units"]));
    assert_eq!(line["units"], Value::Null);
    let run = may["run"]["id"].as_str().unwrap();
    assert_eq!(
        w.post(&format!("/payroll/runs/{run}/approve"), json!({}))
            .await
            .0,
        CONFLICT
    );

    let pay =
        w.get(&format!("/employees/{asha}/profile")).await["compensation"][0]["values"].clone();
    assert_eq!(
        (&pay["basis"], &pay["rate"]),
        (&json!("hour"), &json!(200.0))
    );
    w.wrong(
        &format!("/employees/{asha}/compensation"),
        vec![
            (json!({ "effectiveFrom": "2024-06-01", "reason": "revision", "currency": "INR", "payType": "hourly" }), "rate"),
            (json!({ "effectiveFrom": "2024-06-01", "reason": "revision", "currency": "INR", "payType": "gone", "rate": 5 }), "payType"),
            (json!({ "effectiveFrom": "2024-06-01", "reason": "revision", "currency": "INR" }), "lines"),
        ],
    )
    .await;
    w.h.drop().await;
}

#[tokio::test]
async fn pay_types_are_the_organizations_own_list() {
    let w = world().await;
    let all = w.get("/pay-rules").await;
    assert_eq!(all["payTypes"].as_array().unwrap().len(), 4);
    assert_eq!(
        all["marks"][0],
        json!({ "mark": "present", "label": "Present", "part": 1.0 })
    );
    let shift = w
        .rule(
            "pay-types",
            json!({ "name": "Night shift", "basis": "day", "active": true }),
        )
        .await;
    w.wrong(
        "/pay-rules/pay-types",
        vec![
            (json!({ "value": { "name": "night SHIFT" } }), "name"),
            (json!({ "value": { "name": " " } }), "name"),
        ],
    )
    .await;
    w.paid(
        "Asha Rao",
        ASHA,
        "2024-01-01",
        json!({ "payType": shift, "rate": 900 }),
    )
    .await;
    let path = format!("/pay-rules/pay-types/{shift}");
    let off = json!({ "value": { "name": "Nights", "basis": "hour", "active": false } });
    let (s, v) = w.put(&path, off).await;
    assert_eq!(
        (s, &v["basis"]),
        (OK, &json!("day")),
        "the basis of a type stays"
    );
    assert_eq!(w.call(&w.hr, Method::DELETE, &path, None).await.0, CONFLICT);
    let (s, v) = w
        .call(&w.hr, Method::DELETE, "/pay-rules/pay-types/daily", None)
        .await;
    assert_eq!(s, OK, "{v}");
    let gone = w
        .call(&w.hr, Method::DELETE, "/pay-rules/pay-types/daily", None)
        .await;
    assert_eq!(gone.0, StatusCode::NOT_FOUND);
    for (method, path) in [
        (Method::PUT, "/pay-rules/pay-types/none"),
        (Method::POST, "/pay-rules/else"),
    ] {
        let (s, v) = w
            .call(
                &w.hr,
                method,
                path,
                Some(json!({ "value": { "name": "X" } })),
            )
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    }
    let (s, _) = w
        .post("/pay-rules/pay-types", json!({ "value": { "name": 5 } }))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = w
        .put(
            "/pay-rules/marks/rule",
            json!({ "value": [{ "mark": "absent", "part": 0.25 }, { "mark": "gone", "part": 1 }] }),
        )
        .await;
    assert_eq!((s, v), (OK, json!([{ "mark": "absent", "part": 0.25 }])));
    let (s, _) = w
        .put(
            "/pay-rules/marks/rule",
            json!({ "value": [{ "mark": "absent", "part": 2 }] }),
        )
        .await;
    assert_eq!(s, WRONG);
    // Two people with the page open: the second one reads it again first.
    let old = all["version"].as_i64().unwrap();
    let (s, _) = w
        .post(
            "/pay-rules/pay-types",
            json!({ "version": old, "value": { "name": "Late" } }),
        )
        .await;
    assert_eq!(s, CONFLICT);
    let log = w.get("/pay-rules").await["log"].clone();
    assert_eq!(log[0]["what"], "What a day counts for saved");
    assert_eq!(log[0]["by"], "hr@acme.com");
    w.h.drop().await;
}

/// Pension on the basic with a ceiling and off before tax, insurance for small wages, and a levy by bands.
async fn three_rules(w: &World) -> [String; 3] {
    let pension = json!({ "name": "Pension", "how": "percent", "base": "basic", "employee": 12, "employer": 13,
        "ceiling": 15000, "beforeTax": true, "active": true });
    let insurance = json!({ "name": "Health insurance", "how": "percent", "base": "gross", "employee": 0.75, "employer": 3.25,
        "limit": 21000, "rounding": "whole-up", "active": true });
    let levy = json!({ "name": "City levy", "how": "bands", "base": "gross", "active": true,
        "bands": [{ "upTo": 15000, "employee": 0 }, { "upTo": null, "employee": 200 }] });
    [
        w.rule("deductions", pension).await,
        w.rule("deductions", insurance).await,
        w.rule("deductions", levy).await,
    ]
}

#[tokio::test]
async fn deductions_follow_the_rules_for_full_short_and_empty_months() {
    let w = world().await;
    let [pension, _, levy] = three_rules(&w).await;
    let asha = w.paid("Asha Rao", ASHA, "2024-01-01", basic(21000)).await;
    // Joined in the middle of a month of 30 days.
    w.paid("Ravi Kumar", "ravi@acme.com", "2024-04-16", basic(30000))
        .await;
    let r = w.run_month("2024-04").await;
    let line = line_of(&r, ASHA);
    // 12% of the ceiling, 0.75% of 21,000 rounded up, and the levy.
    assert_eq!(line["values"]["deductions"], 1800.0 + 158.0 + 200.0);
    assert_eq!(line["values"]["employer"], 1950.0 + 683.0);
    assert_eq!(line["values"]["taxable"], 19200.0);
    let shown = entries(line);
    assert_eq!(shown[1]["label"], "Pension");
    assert_eq!(shown[1]["note"], "12% of 15,000.00");
    assert_eq!(shown[2]["kind"], "employer");
    let ravi = &line_of(&r, "ravi@acme.com")["values"];
    // 15,000 earned: exactly the pension ceiling and the end of the first levy band. His full wage is over the limit.
    assert_eq!(ravi["gross"], 15000.0);
    assert_eq!(ravi["deductions"], 1800.0);

    // A whole month of unpaid leave: no pay, so no deductions.
    w.leave_type("unpaid", false, 0).await;
    w.seed("leave", json!({ "employee": ASHA, "leaveType": "unpaid", "startDate": "2024-05-01", "endDate": "2024-05-31", "status": "approved" }))
        .await;
    w.settings(json!({ "weeklyOffDays": [] })).await;
    let may = w.run_month("2024-05").await;
    let line = &line_of(&may, ASHA)["values"];
    assert_eq!(
        (&line["gross"], &line["deductions"]),
        (&json!(0.0), &json!(0.0))
    );

    // Switched off for one person; a changed rule makes the draft ask for a new look.
    let path = format!("/employees/{asha}/pay-rules");
    let (s, v) = w
        .put(&path, json!({ "skip": [levy], "note": "Pays it at home" }))
        .await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["choice"]["note"], "Pays it at home");
    let run = r["run"]["id"].as_str().unwrap();
    let read = w.get(&format!("/payroll/runs/{run}")).await;
    assert_eq!(read["stale"], json!(["Asha Rao"]));
    let (s, _) = w
        .call(
            &w.hr,
            Method::DELETE,
            &format!("/pay-rules/deductions/{pension}"),
            None,
        )
        .await;
    assert_eq!(s, OK);
    let (_, v) = w
        .post(&format!("/payroll/runs/{run}/recompute"), json!({}))
        .await;
    assert_eq!(line_of(&v, ASHA)["values"]["deductions"], 158.0);
    w.h.drop().await;
}

async fn tax_table(w: &World, year: i32) -> String {
    w.rule("tax-tables", json!({ "name": "Standard", "year": year, "active": true, "standardDeduction": 12000, "cess": 4,
        "rebateLimit": 100000, "rebateMax": 5000,
        "slabs": [{ "upTo": 120000, "percent": 0 }, { "upTo": 240000, "percent": 10 }, { "upTo": null, "percent": 20 }] }))
        .await
}

#[tokio::test]
async fn income_tax_spreads_the_years_tax_over_its_months() {
    let w = world().await;
    let table = tax_table(&w, 2024).await;
    let tax =
        json!({ "mode": "slabs", "label": "Income tax", "regime": "Standard", "startMonth": 4 });
    let (s, v) = w.put("/pay-rules/tax/rule", json!({ "value": tax })).await;
    assert_eq!(s, OK, "{v}");
    let asha = w.paid("Asha Rao", ASHA, "2024-04-01", basic(31000)).await;
    // 372,000 a year less 12,000: 12,000 + 24,000 of tax and 4% on it, over twelve months.
    let april = w.run_month("2024-04").await;
    let line = line_of(&april, ASHA);
    assert_eq!(line["values"]["tax"], 3120.0);
    assert_eq!(line["values"]["net"], 27880.0);
    assert_eq!(entries(line)[1]["label"], "Income tax");
    let workings: Value =
        serde_json::from_str(line["values"]["workings"].as_str().unwrap()).unwrap();
    assert_eq!(
        (&workings["yearIncome"], &workings["yearTax"]),
        (&json!(372000.0), &json!(37440.0))
    );

    // A bonus in May is spread over the months left; money back for a ticket is not taxed.
    let may = w.run_month("2024-05").await;
    let id = line_of(&may, ASHA)["id"].as_str().unwrap().to_owned();
    let path = format!("/payroll/lines/{id}/adjustments");
    let (_, v) = w
        .post(
            &path,
            json!({ "label": "Bonus", "kind": "earning", "amount": 11000 }),
        )
        .await;
    assert_eq!(v["line"]["values"]["tax"], 3328.0, "3,120 and 2,288 / 11");
    let (_, v) = w
        .post(
            &path,
            json!({ "label": "Train ticket", "kind": "earning", "amount": 500, "taxFree": true }),
        )
        .await;
    assert_eq!(v["line"]["values"]["tax"], 3328.0);
    assert_eq!(v["line"]["values"]["taxable"], 42000.0);
    let (_, v) = w
        .call(&w.hr, Method::DELETE, &format!("{path}/0"), None)
        .await;
    assert_eq!(v["line"]["values"]["tax"], 3120.0);

    // Their own rate, then no tax at all; the history says only that it changed.
    let path = format!("/employees/{asha}/pay-rules");
    let (s, v) = w.put(&path, json!({ "taxPercent": 10 })).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["choice"]["taxPercent"], 10.0);
    assert_eq!(v["tables"], json!(["Standard"]));
    let (s, _) = w
        .put(&path, json!({ "version": 0, "taxExempt": true }))
        .await;
    assert_eq!(s, CONFLICT);
    for (body, field) in [
        (json!({ "taxPercent": 101 }), "taxPercent"),
        (json!({ "regime": "Gone" }), "regime"),
        (json!({ "skip": ["gone"] }), "skip"),
    ] {
        let (s, v) = w.put(&path, body).await;
        assert_eq!(s, WRONG);
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let run = may["run"]["id"].as_str().unwrap();
    let (_, v) = w
        .post(&format!("/payroll/runs/{run}/recompute"), json!({}))
        .await;
    assert_eq!(line_of(&v, ASHA)["values"]["tax"], 3100.0);
    w.put(&path, json!({ "taxExempt": true })).await;
    let (_, v) = w
        .post(&format!("/payroll/runs/{run}/recompute"), json!({}))
        .await;
    assert_eq!(line_of(&v, ASHA)["values"]["tax"], 0.0);
    let p = w.get(&format!("/employees/{asha}/profile")).await;
    assert_eq!(
        p["history"][0]["values"]["summary"],
        "Tax and deductions changed"
    );
    w.put(&path, json!({})).await;

    // The next tax year has no table yet: the line says so.
    let next = w.run_month("2025-04").await;
    let line = &line_of(&next, ASHA)["values"];
    assert_eq!(line["issues"], json!(["no-tax-table"]));
    tax_table(&w, 2025).await;
    let path = format!("/pay-rules/tax-tables/{table}");
    assert_eq!(
        w.call(&w.hr, Method::DELETE, &path, None).await.0,
        OK,
        "there is another year of it"
    );
    let all = w.get("/pay-rules").await;
    let left = all["taxTables"][0]["id"].as_str().unwrap();
    let last = w
        .call(
            &w.hr,
            Method::DELETE,
            &format!("/pay-rules/tax-tables/{left}"),
            None,
        )
        .await;
    assert_eq!(last.0, CONFLICT, "{}", last.1);
    w.h.drop().await;
}

#[tokio::test]
async fn the_rules_can_be_tried_on_made_up_pay() {
    let w = world().await;
    three_rules(&w).await;
    tax_table(&w, 2024).await;
    let tax = json!({ "value": { "mode": "slabs", "label": "Tax", "regime": "Standard", "startMonth": 1 } });
    w.put("/pay-rules/tax/rule", tax).await;
    let (s, v) = w
        .post(
            "/pay-rules/try",
            json!({ "month": "2024-06", "gross": 32800, "basic": 15000 }),
        )
        .await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(
        v["deductions"].as_array().unwrap().len(),
        2,
        "above the insurance limit"
    );
    assert_eq!(
        (&v["taxable"], &v["tax"]),
        (&json!(31000.0), &json!(3120.0))
    );
    assert_eq!(
        (&v["net"], &v["employer"]),
        (&json!(27680.0), &json!(1950.0))
    );
    let (_, v) = w
        .post(
            "/pay-rules/try",
            json!({ "month": "2023-06", "gross": 100, "taxExempt": false }),
        )
        .await;
    assert_eq!((&v["noTable"], &v["taxYear"]), (&json!(true), &json!(2023)));
    w.wrong(
        "/pay-rules/try",
        vec![
            (json!({ "month": "June", "gross": 5 }), "month"),
            (json!({ "month": "2024-06", "gross": 0 }), "gross"),
            (
                json!({ "month": "2024-06", "gross": 5, "basic": 6 }),
                "basic",
            ),
        ],
    )
    .await;
    w.h.drop().await;
}

#[tokio::test]
async fn another_organization_and_members_see_nothing_of_the_rules() {
    let w = world().await;
    three_rules(&w).await;
    let asha = w.paid("Asha Rao", ASHA, "2024-01-01", basic(21000)).await;
    w.put(
        &format!("/employees/{asha}/pay-rules"),
        json!({ "taxPercent": 7 }),
    )
    .await;
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event("other", "hr@acme.com", "owner", &["hr"], 1))
        .await;
    let there = |path: &str| format!("/api/o/other/hr{path}");
    let (s, v) =
        w.h.call(Method::GET, &there("/pay-rules"), None, Some(&w.hr))
            .await;
    assert_eq!((s, &v["deductions"]), (OK, &json!([])));
    let (s, _) =
        w.h.call(
            Method::GET,
            &there(&format!("/employees/{asha}/pay-rules")),
            None,
            Some(&w.hr),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    for path in [
        "/pay-rules".to_owned(),
        format!("/employees/{asha}/pay-rules"),
    ] {
        let (s, _) = w.call(&w.member, Method::GET, &path, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn tools_read_and_change_the_rules() {
    let w = world().await;
    let mut c = w.h.mcp().await;
    let args = |extra: Value| {
        let mut all = json!({ "org": ORG, "reason": "The rates changed" });
        all.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        all
    };
    let saved = c
        .call(
            "save_payroll_rule",
            args(json!({ "part": "deductions", "confirm": true,
            "value": { "name": "Pension", "employee": 5, "active": true } })),
        )
        .await
        .unwrap();
    assert_eq!(saved["name"], "Pension");
    let all = c
        .call("get_payroll_rules", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(all["deductions"][0]["employee"], 5.0);
    let tried = c
        .call(
            "try_payroll_rules",
            json!({ "org": ORG, "month": "2024-06", "gross": 1000 }),
        )
        .await
        .unwrap();
    assert_eq!(tried["net"], 950.0);
    let id = saved["id"].as_str().unwrap();
    c.call(
        "delete_payroll_rule",
        args(json!({ "part": "deductions", "entry_id": id, "confirm": true })),
    )
    .await
    .unwrap();
    let asha = w
        .paid(
            "Asha Rao",
            ASHA,
            "2024-01-01",
            json!({ "payType": "hourly", "rate": 200 }),
        )
        .await;
    let done = c
        .call(
            "set_person_payroll_rules",
            args(json!({ "employee_id": asha, "tax_percent": 10.0 })),
        )
        .await
        .unwrap();
    assert_private(&done);
    let run = w.run_month("2024-03").await;
    let line = line_of(&run, ASHA)["id"].as_str().unwrap();
    let set = c
        .call(
            "set_worked_time",
            args(json!({ "line_id": line, "units": 10.0 })),
        )
        .await
        .unwrap();
    assert_private(&set);
    assert_eq!(set["line"]["values"]["units"], 10.0);
    w.h.drop().await;
}

#[tokio::test]
async fn an_organization_in_india_starts_from_the_usual_rules() {
    let w = world().await;
    let all = w.get("/pay-rules").await;
    assert_eq!(all["starter"], 2026);
    let path = "/pay-rules/starter";
    let (s, _) = w.call(&w.member, Method::POST, path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.post(path, json!({ "version": 7 })).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, all) = w.post(path, json!({ "version": all["version"] })).await;
    assert_eq!(s, StatusCode::OK, "{all}");
    assert!(all["starter"].is_null());
    assert_eq!(all["tax"]["mode"], "slabs");
    assert_eq!(all["taxTables"][0]["year"], all["taxYear"]);
    assert_eq!(all["deductions"].as_array().unwrap().len(), 3);
    assert_eq!(
        all["log"][0]["what"],
        "Started from the usual rules of India"
    );

    let month = format!("{}-04", all["taxYear"]);
    let trial = async |gross: f64, basic: f64, regime: &str| {
        let body = json!({ "month": month, "gross": gross, "basic": basic, "regime": regime });
        let (s, v) = w.post("/pay-rules/try", body).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    };
    // 18 lakh a year: 17.25 lakh are taxed with 1,45,000, and 4% on it.
    let v = trial(150_000.0, 75_000.0, "").await;
    assert_eq!(v["yearTax"], 150_800.0, "{v}");
    assert_eq!(v["tax"], 12_567.0);
    assert_eq!(v["deductions"][0]["employee"], 1800.0, "{v}");
    // 12 lakh a year is waived.
    assert_eq!(trial(100_000.0, 50_000.0, "").await["tax"], 0.0);
    // The old table: 11.5 lakh are taxed with 1,57,500, and 4% on it.
    let v = trial(100_000.0, 50_000.0, "Old regime").await;
    assert_eq!(v["yearTax"], 163_800.0, "{v}");
    // Below the wage limit the state insurance comes off too: 0.75% of 20,000 and 3.25% from the employer.
    let v = trial(20_000.0, 10_000.0, "").await;
    assert_eq!(v["deductions"][1]["employee"], 150.0, "{v}");
    assert_eq!(v["deductions"][1]["employer"], 650.0, "{v}");

    let (s, _) = w.post(path, json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT, "nothing is written over");
    w.h.drop().await;
}
