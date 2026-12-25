//! Salary structures, payment status, pay days, target reminders and the organization's own day (see `tests.rs`).

use crate::store::today;
use crate::tests::{ORG, World, world};
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode, header};
use portal_engine::calendar::{add_days, shift_month};
use portal_engine::records::Actor;
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;

impl World {
    async fn read(&self, who: &str, path: &str) -> Value {
        let (s, v) = self.call(who, Method::GET, path, None).await;
        assert_eq!(s, OK, "{path}: {v}");
        v
    }

    /// The work rules with `more` changed, as HR's settings event would leave them.
    async fn rules(&self, more: Value) {
        let mut rec = self.only("work-rules", "name", "default").await;
        rec.values.extend(more.as_object().unwrap().clone());
        let by = Actor::person("hr@events");
        self.h
            .records
            .update(ORG, "work-rules", &rec.id, &rec.values, rec.version, &by)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn the_salary_structure_reaches_only_its_person() {
    let w = world().await;
    let boss = w.boss().await;
    let day = crate::rules::today();
    let pay = |from: &str, gross: i64| {
        json!({ "title": format!("Pay from {from}"), "employeeEmail": "asha@acme.com", "effectiveFrom": from, "reason": "revision", "currency": "INR",
            "grossMonthly": gross, "netMonthly": gross - 1000, "annualCtc": gross * 12,
            "lines": "[{\"label\":\"Basic\",\"kind\":\"earning\",\"amount\":50000}]" })
    };
    let created = "hr.compensation.created";
    // Each revision is its own record of HR.
    for (id, from, gross) in [
        ("c1", "2020-01-01".to_owned(), 40_000),
        ("c2", "2024-01-01".to_owned(), 50_000),
        ("c3", add_days(&day, 40), 60_000),
        ("c4", "2024-06-01".to_owned(), 99_000),
    ] {
        let data = json!({ "id": id, "title": format!("Pay from {from}"), "changed": null, "source": null, "values": pay(&from, gross) });
        let ev = portal_engine::events::Envelope::new(created, "hr", ORG, "hr@acme.com", 0, data);
        w.h.send(ev).await;
    }
    // One that HR withdrew, and one from before HR named the employee.
    let gone = json!({ "id": "c4", "title": "Pay", "values": pay("2024-06-01", 99_000) });
    w.h.send(portal_engine::events::Envelope::new(
        "hr.compensation.deleted",
        "hr",
        ORG,
        "hr@acme.com",
        0,
        gone,
    ))
    .await;
    w.event(created, &[], None, json!({ "title": "Old", "effectiveFrom": "2019-01-01", "employee": "e1", "employeeEmail": null }))
        .await;

    let mine = w.read(&w.asha, "/me/pay").await;
    assert_eq!(mine["current"]["values"]["grossMonthly"], 50_000);
    assert_eq!(mine["next"]["values"]["grossMonthly"], 60_000);
    assert_eq!(mine["past"].as_array().unwrap().len(), 1, "{mine}");
    for who in [&w.ravi, &boss] {
        let none = w.read(who, "/me/pay").await;
        assert_eq!(
            (&none["current"], &none["past"]),
            (&Value::Null, &json!([]))
        );
    }
    let listed = w.read(&w.ravi, "/m/pay-structures").await;
    assert_eq!(listed["total"], 0);

    // Tax numbers are kept as their tail.
    w.event("hr.employees.updated", &["pan"], None, json!({ "title": "Dev Patel", "email": "dev@acme.com", "pan": "ABCDE1234F", "uan": "100200300400" }))
        .await;
    let dev = w.only("profiles", "email", "dev@acme.com").await;
    assert_eq!(dev.values["panMasked"], "•••• 234F");
    assert_eq!(dev.values["uanMasked"], "•••• 0400");
    w.h.drop().await;
}

#[tokio::test]
async fn a_payslip_says_when_the_money_came_and_tells_once() {
    let w = world().await;
    let line = |status: Value| {
        json!({ "title": "Asha Rao", "month": "2026-11", "employeeEmail": "asha@acme.com", "published": true, "gross": 50_000, "net": 45_000,
            "payOn": "2026-11-30", "payStatus": status, "paidAt": "2026-11-30T09:00:00Z", "payReference": "UTR-7" })
    };
    let changed = "hr.payroll-lines.updated";
    w.event(changed, &["published"], None, line(Value::Null))
        .await;
    w.event(changed, &["payStatus"], None, line(json!("processing")))
        .await;
    w.event(changed, &["payStatus"], None, line(json!("paid")))
        .await;
    let slip = w.only("payslips", "employee", "asha@acme.com").await;
    assert_eq!(slip.values["payStatus"], "paid");
    assert_eq!(slip.values["payReference"], "UTR-7");
    assert_eq!(
        w.told("asha@acme.com").await,
        [
            "Your payslip for November 2026 is ready",
            "Your salary for November 2026 is paid"
        ]
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_payslip_is_a_pdf_for_its_own_person_only() {
    let w = world().await;
    let boss = w.boss().await;
    let slip = |who: &str, name: &str| {
        json!({ "month": "2026-11", "employee": who, "employeeName": name, "employeeCode": "EMP-0042", "gross": 50_000, "net": 45_000,
            "deductions": 5_000, "payOn": "2026-11-30", "daysInMonth": 30, "payableDays": 30,
            "breakdown": json!([{ "label": "Basic", "kind": "earning", "amount": 50_000 }]).to_string() })
    };
    w.rules(json!({ "payslipAddress": "12 Park Road", "payslipContact": "hr@acme.com" }))
        .await;
    let asha = w.seed("payslips", slip("asha@acme.com", "Asha Rao")).await;
    let ravi = w.seed("payslips", slip("ravi@acme.com", "रवि कुमार")).await;

    let path = format!("/api/o/{ORG}/me/payslips/{asha}/pdf");
    let res =
        w.h.raw(Method::GET, &path, Body::empty(), None, Some(&w.asha))
            .await;
    assert_eq!(res.status(), OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "application/pdf");
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    let named = res.headers()[header::CONTENT_DISPOSITION].to_str().unwrap();
    assert!(named.starts_with("attachment"), "{named}");
    assert!(named.contains("payslip-2026-11-EMP-0042.pdf"), "{named}");
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    for said in ["(Park)", "(hr@acme.com)"] {
        let found = bytes.windows(said.len()).any(|w| w == said.as_bytes());
        assert!(found, "{said}");
    }

    // Nobody else's: not a colleague's, not for the manager, not for an admin.
    for who in [&w.ravi, &w.meera, &boss] {
        let path = format!("/me/payslips/{asha}/pdf");
        let (s, v) = w.call(who, Method::GET, &path, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
        assert_eq!(v["error"], "Payslip not found");
    }
    let (s, _) = w
        .call(&w.asha, Method::GET, "/me/payslips/nothing/pdf", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let res = w.h.raw(Method::GET, &path, Body::empty(), None, None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // A name the PDF cannot print yet says so and what to do.
    let path = format!("/me/payslips/{ravi}/pdf");
    let (s, v) = w.call(&w.ravi, Method::GET, &path, None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("Print in your browser"),
        "{v}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn owners_and_admins_hear_about_payroll_runs() {
    let w = world().await;
    w.boss().await;
    let run = |status: &str, more: Value| {
        let mut v = json!({ "title": "November 2026", "month": "2026-11", "status": status });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    let send = |kind: &'static str, actor: &'static str, changed: &[&str], values: Value| {
        let data =
            json!({ "id": "r1", "title": "November 2026", "changed": changed, "values": values });
        w.h.send(portal_engine::events::Envelope::new(
            kind, "hr", ORG, actor, 0, data,
        ))
    };
    let (made, updated) = ("hr.payroll-runs.created", "hr.payroll-runs.updated");
    send(made, "boss@acme.com", &[], run("draft", json!({}))).await;
    assert_eq!(w.told("boss@acme.com").await.len(), 0, "made by a person");
    send(made, "hr@schedule", &[], run("draft", json!({}))).await;
    let note = json!({ "returnNote": "Wrong days" });
    send(
        updated,
        "finance@events",
        &["status", "returnNote"],
        run("draft", note),
    )
    .await;
    let paid = json!({ "paidAt": "2026-11-30T09:00:00Z", "payReference": "B-1" });
    send(
        updated,
        "finance@events",
        &["paidAt"],
        run("released", paid),
    )
    .await;
    send(
        updated,
        "hr@acme.com",
        &["history"],
        run("draft", json!({})),
    )
    .await;
    assert_eq!(
        w.told("boss@acme.com").await,
        [
            "The payroll of November 2026 is drafted",
            "The payroll of November 2026 came back",
            "Every salary of November 2026 is paid"
        ]
    );
    assert_eq!(w.told("asha@acme.com").await.len(), 0);
    w.h.drop().await;
}

#[tokio::test]
async fn the_calendar_has_pay_days_and_targets_to_report_on() {
    let w = world().await;
    let month = crate::rules::today()[..7].to_owned();
    let last = shift_month(&month, -1);
    let path = format!("/me/calendar?month={month}");
    assert_eq!(
        w.read(&w.asha, &path).await["payDays"],
        json!([]),
        "HR has not told the pay day"
    );
    w.rules(json!({ "payDay": 5, "payTiming": "next-month" }))
        .await;
    let expected = json!([{ "date": format!("{month}-05"), "month": last, "status": "expected" }]);
    assert_eq!(w.read(&w.asha, &path).await["payDays"], expected);
    w.seed("payslips", json!({ "month": last, "employee": "asha@acme.com", "payOn": format!("{month}-07"), "payStatus": "paid" })).await;
    let paid = json!([{ "date": format!("{month}-07"), "month": last, "status": "paid" }]);
    assert_eq!(w.read(&w.asha, &path).await["payDays"], paid);
    // Before joining there is no pay day; a visitor without a record has none at all.
    let early = w.read(&w.ravi, "/me/calendar?month=2019-06").await;
    assert_eq!(early["payDays"], json!([]));
    let boss = w.boss().await;
    assert_eq!(w.read(&boss, &path).await["payDays"], json!([]));

    w.seed("targets", json!({ "title": "Ten deals", "employee": "asha@acme.com", "month": month, "dueDate": format!("{month}-10"), "status": "assigned" })).await;
    w.seed("targets", json!({ "title": "Done", "employee": "asha@acme.com", "month": month, "status": "submitted" })).await;
    w.seed("targets", json!({ "title": "Later", "employee": "asha@acme.com", "month": shift_month(&month, 1), "status": "assigned" })).await;
    let cal = w.read(&w.asha, &path).await;
    assert_eq!(cal["targets"].as_array().unwrap().len(), 1, "{cal}");
    assert_eq!(cal["targets"][0]["title"], "Ten deals");
    assert_eq!(cal["targets"][0]["date"], format!("{month}-10"));
    assert_eq!(w.read(&w.ravi, &path).await["targets"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn targets_are_reminded_once_a_day_around_the_due_day() {
    let w = world().await;
    let day = crate::rules::today();
    let target = |title: &str, who: &str, due: &str, status: &str| json!({ "title": title, "employee": who, "month": &day[..7], "dueDate": due, "status": status });
    w.seed("profiles", json!({ "name": "Old Hand", "email": "old@acme.com", "status": "exited", "joinDate": "2020-01-01" })).await;
    for t in [
        target("Soon", "asha@acme.com", &add_days(&day, 2), "assigned"),
        target("Late", "asha@acme.com", &add_days(&day, -2), "assigned"),
        target("Far", "asha@acme.com", &add_days(&day, 20), "assigned"),
        target("Sent", "asha@acme.com", &day, "submitted"),
        target("Gone", "old@acme.com", &day, "assigned"),
    ] {
        w.seed("targets", t).await;
    }
    let due = w.read(&w.asha, "/me/home").await["targetsDue"].clone();
    assert_eq!(
        (&due[0]["title"], &due[0]["late"], &due[1]["title"], &due[2]),
        (&json!("Late"), &json!(true), &json!("Soon"), &Value::Null)
    );
    w.h.run_schedules().await;
    w.h.run_schedules().await;
    let mut told = w.told("asha@acme.com").await;
    told.sort();
    assert_eq!(
        told,
        ["Report on your target: Late", "Report on your target: Soon"]
    );
    assert_eq!(w.told("old@acme.com").await.len(), 0);
    w.rules(json!({ "targetReminders": false })).await;
    assert_eq!(w.read(&w.asha, "/me/home").await["targetsDue"], json!([]));
    w.seed("targets", target("New", "ravi@acme.com", &day, "assigned"))
        .await;
    w.h.run_schedules().await;
    assert_eq!(w.told("ravi@acme.com").await.len(), 0, "switched off");
    w.h.drop().await;
}

#[tokio::test]
async fn the_day_is_where_the_organization_is() {
    let w = world().await;
    assert_eq!(today(&w.h.records, ORG).await, crate::rules::today());
    // 26 hours apart: never the same day.
    w.rules(json!({ "timeZone": "Pacific/Kiritimati" })).await;
    let early = today(&w.h.records, ORG).await;
    w.rules(json!({ "timeZone": "Etc/GMT+12" })).await;
    let late = today(&w.h.records, ORG).await;
    assert!(late < early, "{late} {early}");
    assert_eq!(
        w.read(&w.asha, "/me/calendar").await["today"],
        late.as_str()
    );
    w.rules(json!({ "timeZone": "Nowhere/Land" })).await;
    assert_eq!(today(&w.h.records, ORG).await, crate::rules::today());
    // Until HR has a zone the day is the one of Admin's app settings.
    w.rules(json!({ "timeZone": "" })).await;
    let admin = json!({ "title": "App settings", "timeZone": "Pacific/Kiritimati" });
    w.event("admin.app-settings.updated", &["timeZone"], None, admin)
        .await;
    assert_eq!(today(&w.h.records, ORG).await, early);
    // HR's settings bring the zone and the pay day.
    w.event("hr.settings.updated", &["timeZone"], None, json!({ "title": "default", "timeZone": "Asia/Kolkata", "payDay": 7, "targetReminders": true, "targetRemindBefore": 1, "targetRemindAfter": 2 }))
        .await;
    w.h.drop().await;
}
