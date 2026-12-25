//! The Employee API end to end against MongoDB (`TEST_MONGODB_URI`): members sign in with cookies and act only on
//! their own records; HR's records arrive through the module API as the reactions would put them.

use crate::Employee;
use crate::rules::today;
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::extension::Extension;
use portal_engine::records::{Actor, RecordView};
use portal_engine::seal::{BANK_TRANSIT_VAR, DEV_KEY, Sealer, bank_transit_place};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");
pub const ORG: &str = "acme";

/// The extension with the transit key that the HR portal would hold too.
pub fn test_employee() -> Employee {
    Employee {
        transit: Sealer::from_base64(DEV_KEY, BANK_TRANSIT_VAR).unwrap(),
    }
}

pub struct World {
    pub h: Harness,
    pub asha: String,
    pub ravi: String,
    pub meera: String,
}

impl World {
    pub async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/o/{ORG}{path}"), body, Some(who))
            .await
    }

    /// The one record of `module` whose `field` holds `value`.
    pub async fn only(&self, module: &str, field: &str, value: &str) -> RecordView {
        let matching: Map<String, Value> = [(field.to_owned(), json!(value))].into_iter().collect();
        let mut all = self
            .h
            .records
            .all(ORG, module, &matching)
            .await
            .unwrap_or_default();
        assert_eq!(all.len(), 1, "{module} of {value}");
        all.remove(0)
    }

    /// An admin of the organization.
    pub async fn boss(&self) -> String {
        self.h
            .send(member_event(ORG, "boss@acme.com", "admin", &[], 1))
            .await;
        sso("boss@acme.com", false)
    }

    /// Plain members may use AI apps too.
    pub async fn ai_for_everyone(&self) {
        let all = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
        let ev = Envelope::new("mcp.access.snapshot", "mcp", "platform", "system", 0, all);
        self.h.send(ev).await;
    }

    /// The subjects of a person's notices, oldest first.
    pub async fn told(&self, email: &str) -> Vec<String> {
        let matching: Map<String, Value> = [("to".to_owned(), json!(email))].into_iter().collect();
        self.h
            .records
            .all(ORG, "notices", &matching)
            .await
            .unwrap_or_default()
            .iter()
            .map(|n| n.values["subject"].as_str().unwrap().to_owned())
            .collect()
    }

    /// An event of another portal about a record that came from one of ours.
    pub async fn event(
        &self,
        kind: &str,
        changed: &[&str],
        source: Option<String>,
        values: Value,
    ) -> Envelope {
        let portal = kind.split('.').next().unwrap();
        let ev = Envelope::new(
            kind,
            portal,
            ORG,
            "hr@acme.com",
            0,
            json!({ "id": "x1", "title": values["title"], "changed": changed, "source": source, "values": values }),
        );
        self.h.send(ev.clone()).await;
        ev
    }

    /// A record as a reaction (from HR) would write it.
    pub async fn seed(&self, module: &str, values: Value) -> String {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(ORG, module, &values, None, &Actor::person("hr@events"))
            .await
            .unwrap_or_else(|e| panic!("seed {module}: {} {:?}", e.message, e.extra))
            .id
    }
}

/// Asha reports to Meera, Ravi too; Saturdays and Sundays off; casual leave with 2 days left, unpaid leave.
pub async fn world() -> World {
    world_that(false).await
}

/// The same; `tells` queues the events it has for others.
pub async fn world_that(tells: bool) -> World {
    let h = Harness::with_ext(DEFINITION, true, tells, Some(Arc::new(test_employee()))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    for (email, role) in [
        ("asha@acme.com", "member"),
        ("ravi@acme.com", "member"),
        ("meera@acme.com", "member"),
    ] {
        h.send(member_event(ORG, email, role, &["employee"], 1))
            .await;
    }
    let w = World {
        h,
        asha: sso("asha@acme.com", false),
        ravi: sso("ravi@acme.com", false),
        meera: sso("meera@acme.com", false),
    };
    // The balances are of the leave year that the tests ask leave in.
    let monday = next_monday();
    let year = &monday[..4];
    let balances = json!({ "year": year.parse::<i64>().unwrap(), "from": format!("{year}-01-01"), "to": format!("{year}-12-31"), "balances": [
        { "code": "casual", "name": "Casual", "paid": true, "granted": 12, "carried": 0, "adjusted": 0, "taken": 10, "pending": 0, "available": 2, "closing": 2 },
        { "code": "unpaid", "name": "Unpaid", "paid": false, "granted": 0, "carried": 0, "adjusted": 0, "taken": 0, "pending": 0, "available": null, "closing": 0 }
    ]});
    w.seed("profiles", json!({ "name": "Asha Rao", "email": "asha@acme.com", "managerEmail": "meera@acme.com", "status": "active",
        "joinDate": "2020-01-01", "ifsc": "HDFC0001234", "bankAccountMasked": "••••9012", "leaveBalances": balances.to_string() })).await;
    w.seed("profiles", json!({ "name": "Ravi Kumar", "email": "ravi@acme.com", "managerEmail": "meera@acme.com", "status": "active", "joinDate": "2020-01-01" })).await;
    w.seed("profiles", json!({ "name": "Meera Iyer", "email": "meera@acme.com", "status": "active", "joinDate": "2020-01-01" })).await;
    w.seed("work-rules", json!({ "name": "default", "weeklyOffDays": ["sat", "sun"], "leaveYearStartMonth": "1", "backdateDays": 30 })).await;
    w.seed("leave-types", json!({ "name": "Casual", "code": "casual", "paid": true, "annualQuota": 12, "allowHalfDay": true, "active": true })).await;
    w.seed("leave-types", json!({ "name": "Unpaid", "code": "unpaid", "paid": false, "annualQuota": 0, "allowHalfDay": false, "active": true })).await;
    w.seed("leave-types", json!({ "name": "Sick", "code": "sick", "paid": true, "annualQuota": 6, "allowHalfDay": true, "active": false })).await;
    w
}

/// The next Monday at least a week away (so the backdate window and weekends never get in the way), in a week that
/// does not run into the next leave year.
fn next_monday() -> String {
    let mut d = add_days(&today(), 7);
    while portal_engine::calendar::weekday(&d) != Some(1) || add_days(&d, 8)[..4] != d[..4] {
        d = add_days(&d, 1);
    }
    d
}

fn leave(start: &str, end: &str, kind: &str) -> Value {
    json!({ "summary": "Family wedding", "leaveType": kind, "startDate": start, "endDate": end })
}

#[tokio::test]
async fn me_answers_the_record_rules_types_and_reports() {
    let w = world().await;
    let (s, me) = w.call(&w.asha, Method::GET, "/me", None).await;
    assert_eq!(s, StatusCode::OK, "{me}");
    assert_eq!(me["profile"]["values"]["name"], "Asha Rao");
    assert_eq!(me["balances"]["balances"][0]["available"], 2);
    assert_eq!(me["rules"]["weeklyOffs"], json!([6, 0]));
    assert_eq!(
        me["leaveTypes"].as_array().unwrap().len(),
        2,
        "the inactive type is left out"
    );
    assert_eq!(me["reports"], 0);
    let (_, boss) = w.call(&w.meera, Method::GET, "/me", None).await;
    assert_eq!(boss["reports"], 2);
    // Someone HR has not added yet.
    w.h.send(member_event(
        ORG,
        "new@acme.com",
        "member",
        &["employee"],
        1,
    ))
    .await;
    let (s, none) = w
        .call(&sso("new@acme.com", false), Method::GET, "/me", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(none["profile"], Value::Null);
    // Not a member of the organization.
    let (s, _) = w
        .call(&sso("x@other.com", false), Method::GET, "/me", None)
        .await;
    assert!(
        s == StatusCode::FORBIDDEN || s == StatusCode::NOT_FOUND,
        "{s}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn contact_details_change_only_on_the_own_record() {
    let w = world().await;
    let (s, bad) = w
        .call(
            &w.asha,
            Method::PUT,
            "/me/contact",
            Some(json!({ "personalEmail": "nope" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        bad["fields"]["personalEmail"],
        "Enter a valid personal email"
    );
    let (s, ok) = w
        .call(&w.asha, Method::PUT, "/me/contact", Some(json!({ "phone": "+91 98765 43210", "address": "12 MG Road", "emergencyName": "Ravi", "emergencyRelation": "brother", "emergencyPhone": "+91 98765 00000" })))
        .await;
    assert_eq!(s, StatusCode::OK, "{ok}");
    assert_eq!(ok["profile"]["values"]["phone"], "+91 98765 43210");
    assert!(ok["profile"]["values"]["contactUpdatedAt"].is_string());
    assert_eq!(
        ok["profile"]["values"]["emergencyContact"],
        "Ravi (brother), +91 98765 00000"
    );
    // A form opened before that change is refused; then HR's own wording wins over the parts typed here.
    let (s, _) = w
        .call(
            &w.asha,
            Method::PUT,
            "/me/contact",
            Some(json!({ "phone": "+91 1", "version": 1 })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let mut p = w.only("profiles", "email", "asha@acme.com").await;
    p.values
        .insert("emergencyContact".into(), json!("Her mother"));
    w.h.records
        .update(
            ORG,
            "profiles",
            &p.id,
            &p.values,
            p.version,
            &Actor::person("hr@events"),
        )
        .await
        .unwrap_or_else(|e| panic!("{}", e.message));
    let (_, seen) = w.call(&w.asha, Method::GET, "/me", None).await;
    assert_eq!(seen["profile"]["values"]["emergencyName"], Value::Null);
    let (s, kept) = w
        .call(
            &w.asha,
            Method::PUT,
            "/me/contact",
            Some(json!({ "phone": "+91 98765 43210" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        kept["profile"]["values"]["emergencyContact"], "Her mother",
        "what HR wrote is not wiped by an empty form"
    );
    let (_, ravi) = w.call(&w.ravi, Method::GET, "/me", None).await;
    assert_eq!(
        ravi["profile"]["values"]["phone"],
        Value::Null,
        "Ravi's record is untouched"
    );
    w.h.send(member_event(
        ORG,
        "new@acme.com",
        "member",
        &["employee"],
        1,
    ))
    .await;
    let (s, none) = w
        .call(
            &sso("new@acme.com", false),
            Method::PUT,
            "/me/contact",
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(none["error"], "HR has not added your employee record yet");
    w.h.drop().await;
}

#[tokio::test]
async fn leave_is_previewed_applied_checked_and_cancelled() {
    let w = world().await;
    let monday = next_monday();
    let friday = add_days(&monday, 4);
    let sunday = add_days(&monday, 6);
    w.seed("holidays", json!({ "name": "Founders' day", "date": add_days(&monday, 2), "optional": false, "cancelled": false })).await;

    // Monday to Sunday with a holiday on Wednesday: four working days.
    let (s, p) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/leave/preview",
            Some(leave(&monday, &sunday, "unpaid")),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["days"], 4.0);
    assert_eq!(p["holidays"][0]["name"], "Founders' day");

    let (s, e) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/leave",
            Some(leave(&friday, &monday, "casual")),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["endDate"],
        "The last day cannot be before the first day"
    );

    // More casual leave than is left.
    let (s, e) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/leave",
            Some(leave(&monday, &friday, "casual")),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["error"],
        "Not enough Casual left: 2 day(s) available, this needs 4"
    );

    let (s, e) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/leave",
            Some(leave(&monday, &monday, "sick")),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], "Sick is no longer offered");

    let mut half = leave(&monday, &monday, "unpaid");
    half["halfDay"] = json!("first-half");
    let (s, e) = w.call(&w.asha, Method::POST, "/me/leave", Some(half)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], "Unpaid cannot be taken as a half day");

    let saturday = add_days(&monday, 5);
    let (s, e) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/leave",
            Some(leave(&saturday, &sunday, "casual")),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["error"],
        "Every date you picked is a weekly off or a holiday"
    );

    let long_ago = add_days(&today(), -60);
    let (s, e) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/leave",
            Some(leave(&long_ago, &long_ago, "unpaid")),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], "Leave can be asked for at most 30 days back");

    // Two casual days: created for HR with the days counted.
    let tuesday = add_days(&monday, 1);
    let mut body = leave(&monday, &tuesday, "casual");
    body["handover"] = json!("Ravi covers");
    let (s, made) = w.call(&w.asha, Method::POST, "/me/leave", Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let v = &made["request"]["values"];
    assert_eq!(v["employee"], "asha@acme.com");
    assert_eq!(v["employeeName"], "Asha Rao");
    assert_eq!(v["days"], 2);
    assert_eq!(v["status"], "pending");
    assert_eq!(v["handover"], "Ravi covers");

    let (s, e) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/leave",
            Some(leave(&tuesday, &tuesday, "unpaid")),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(e["error"], format!("You already have leave on {tuesday}"));

    let id = made["request"]["id"].as_str().unwrap();
    let (s, _) = w
        .call(
            &w.ravi,
            Method::POST,
            &format!("/me/leave/{id}/cancel"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "Ravi cannot cancel Asha's leave");
    let (s, c) = w
        .call(
            &w.asha,
            Method::POST,
            &format!("/me/leave/{id}/cancel"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["request"]["values"]["status"], "cancelled");
    let (s, e) = w
        .call(
            &w.asha,
            Method::POST,
            &format!("/me/leave/{id}/cancel"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], "This request is already closed");
    w.h.drop().await;
}

#[tokio::test]
async fn managers_see_their_team_and_the_calendar_shows_colleagues() {
    let w = world().await;
    let monday = next_monday();
    let (s, _) = w
        .call(
            &w.ravi,
            Method::POST,
            "/me/leave",
            Some(leave(&monday, &monday, "unpaid")),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, team) = w.call(&w.meera, Method::GET, "/me/team", None).await;
    assert_eq!(team["members"].as_array().unwrap().len(), 2);
    assert_eq!(team["leave"][0]["values"]["employee"], "ravi@acme.com");
    let (_, none) = w.call(&w.asha, Method::GET, "/me/team", None).await;
    assert_eq!(none["members"], json!([]));

    let month = &monday[..7];
    let (s, cal) = w
        .call(
            &w.asha,
            Method::GET,
            &format!("/me/calendar?month={month}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{cal}");
    assert_eq!(cal["weeklyOffs"], json!([6, 0]));
    let event = &cal["leave"][0];
    assert_eq!(
        event["name"], "Ravi Kumar",
        "a colleague with the same manager"
    );
    assert_eq!(event["mine"], false);
    let (s, e) = w
        .call(&w.asha, Method::GET, "/me/calendar?month=2026-13", None)
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["month"], "Use a YYYY-MM month");
    w.h.drop().await;
}

#[tokio::test]
async fn targets_are_reported_by_their_owner_until_reviewed() {
    let w = world().await;
    let id = w
        .seed("targets", json!({ "title": "Close 10 deals", "employee": "asha@acme.com", "month": "2026-12", "status": "assigned", "goals": "New customers: 10\nCalls: 200 calls" }))
        .await;
    let path = format!("/me/targets/{id}/submit");
    let (s, e) = w
        .call(
            &w.asha,
            Method::POST,
            &path,
            Some(json!({ "selfPercent": 120, "selfComment": "ok" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["selfPercent"],
        "Completion must be between 0 and 100"
    );
    assert_eq!(e["fields"]["selfComment"], "Say what you achieved");
    let wrong = json!([{ "goal": "Calls", "achieved": -1 }, { "goal": "Mails", "achieved": 2 }]);
    let wrong =
        json!({ "selfPercent": 80, "selfComment": "Closed eight deals", "goalResults": wrong });
    let (s, e) = w.call(&w.asha, Method::POST, &path, Some(wrong)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["goalResults.0.achieved"], "Enter 0 or more");
    assert_eq!(e["fields"]["goalResults.1.goal"], "There is no such goal");
    let reached = json!([{ "goal": "Calls", "achieved": 180.5 }, { "goal": "New customers", "achieved": null }]);
    let body = json!({ "selfPercent": 80, "achievedValue": 8, "selfComment": "Closed eight deals", "goalResults": reached });
    let (s, _) = w
        .call(&w.ravi, Method::POST, &path, Some(body.clone()))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, t) = w
        .call(&w.asha, Method::POST, &path, Some(body.clone()))
        .await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(t["target"]["values"]["status"], "submitted");
    assert_eq!(t["target"]["values"]["selfPercent"], 80);
    assert_eq!(
        t["target"]["values"]["goalResults"],
        "Calls: 180.5 of 200 calls"
    );
    assert!(t["target"]["values"]["submittedAt"].is_string());
    assert_eq!(t["target"]["values"]["submissions"], 1);

    // Until HR reviews it the report can be corrected, but not from a form opened before the last change.
    let mut again = json!({ "selfPercent": 90, "version": 1, "selfComment": "Nine deals",
        "achievements": [{ "title": "Big client", "details": "signed for a year" }] });
    let (s, _) = w
        .call(&w.asha, Method::POST, &path, Some(again.clone()))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    again["version"] = t["target"]["version"].clone();
    let (s, t) = w.call(&w.asha, Method::POST, &path, Some(again)).await;
    assert_eq!(s, StatusCode::OK, "{t}");
    let v = &t["target"]["values"];
    assert_eq!(v["submissions"], 2);
    assert_eq!(
        v["selfComment"],
        "Nine deals\n1. Big client: signed for a year"
    );

    let mut reviewed = w.only("targets", "employee", "asha@acme.com").await;
    reviewed.values.insert("status".into(), json!("reviewed"));
    w.h.records
        .update(
            ORG,
            "targets",
            &id,
            &reviewed.values,
            reviewed.version,
            &Actor::person("hr@events"),
        )
        .await
        .unwrap_or_else(|e| panic!("{}", e.message));
    let (s, e) = w.call(&w.asha, Method::POST, &path, Some(body)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(e["error"], "This target is no longer open for a report");
    w.h.drop().await;
}

#[tokio::test]
async fn a_bank_change_waits_for_hr_one_at_a_time() {
    let w = world().await;
    let proof =
        |id: &str| json!({ "id": id, "name": "cheque.png", "mime": "image/png", "size": 10 });
    let (s, e) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/bank-changes",
            Some(json!({ "accountName": "Asha Rao", "accountNumber": "12", "ifsc": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["accountNumber"],
        "Account number is 6 to 18 digits"
    );
    assert_eq!(
        e["fields"]["proof"],
        "Upload a cancelled cheque or the first page of your passbook"
    );
    let (s, e) = w
        .call(&w.asha, Method::POST, "/me/bank-changes", Some(json!({ "accountName": "Asha Rao", "accountNumber": "123456789012", "confirmNumber": "123456789012", "ifsc": "HDFC0001234", "proof": proof("a") })))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], "This is already your salary account");
    // A proof that was never uploaded is refused by the engine; with a real upload the change is saved.
    let (s, _) = w
        .call(&w.asha, Method::POST, "/me/bank-changes", Some(json!({ "accountName": "Asha Rao", "accountNumber": "999988887777", "confirmNumber": "999988887777", "ifsc": "ICIC0004321", "proof": proof("0123456789abcdef0123456789abcdef") })))
        .await;
    assert!(s.is_client_error(), "{s}");
    w.seed("bank-changes", json!({ "accountName": "Asha Rao", "employee": "asha@acme.com", "accountNumber": "999988887777", "ifsc": "ICIC0004321", "status": "pending" })).await;
    let (s, e) = w
        .call(&w.asha, Method::POST, "/me/bank-changes", Some(json!({ "accountName": "Asha Rao", "accountNumber": "111122223333", "confirmNumber": "111122223333", "ifsc": "SBIN0000001", "proof": proof("b") })))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(e["error"], "You already have a bank change waiting for HR");
    w.h.drop().await;
}

#[tokio::test]
async fn own_records_come_back_for_any_role_in_their_order() {
    let w = world().await;
    let boss = w.boss().await;
    for (who, month) in [
        ("asha@acme.com", "2026-10"),
        ("asha@acme.com", "2026-11"),
        ("boss@acme.com", "2026-11"),
    ] {
        w.seed(
            "payslips",
            json!({ "month": month, "employee": who, "net": 1000 }),
        )
        .await;
    }
    let (s, mine) = w
        .call(&w.asha, Method::GET, "/me/records/payslips", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{mine}");
    let months: Vec<&str> = mine["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["values"]["month"].as_str().unwrap())
        .collect();
    assert_eq!(months, ["2026-11", "2026-10"], "newest month first");
    let (_, theirs) = w
        .call(&boss, Method::GET, "/me/records/payslips", None)
        .await;
    assert_eq!(
        theirs["items"].as_array().unwrap().len(),
        1,
        "an admin sees only their own here"
    );
    let (s, _) = w
        .call(&w.asha, Method::GET, "/me/records/leave-types", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "leave types have no owner");
    w.h.drop().await;
}

#[tokio::test]
async fn a_bank_change_keeps_the_tail_and_seals_the_number_for_hr() {
    let w = world().await;
    w.boss().await;
    let png = [
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R',
    ];
    let (s, file) =
        w.h.upload(
            &format!("/api/o/{ORG}/files?module=bank-changes&field=proof"),
            "cheque.png",
            &png,
            Some(&w.asha),
        )
        .await;
    assert!(s.is_success(), "{file}");
    let proof = if file["file"].is_object() {
        file["file"].clone()
    } else {
        file
    };
    let (s, made) = w
        .call(&w.asha, Method::POST, "/me/bank-changes", Some(json!({ "accountName": "Asha Rao", "accountNumber": "999988887777", "confirmNumber": "999988887777", "ifsc": "ICIC0004321", "proof": proof })))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    assert!(!made.to_string().contains("999988887777"));
    assert_eq!(made["change"]["values"]["accountNumber"], "•••• 7777");
    let sealed = made["change"]["values"]["accountSealed"].as_str().unwrap();
    let key = test_employee().transit;
    let place = bank_transit_place(ORG, "asha@acme.com");
    assert_eq!(key.open_text(sealed, &place).unwrap(), "999988887777");

    // HR is told without the number; the owner, and nobody else, takes it back.
    assert_eq!(
        w.told("boss@acme.com").await,
        ["Asha Rao: salary account change asked"]
    );
    let id = made["change"]["id"].as_str().unwrap();
    let path = format!("/me/bank-changes/{id}/withdraw");
    let (s, _) = w.call(&w.ravi, Method::POST, &path, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, back) = w.call(&w.asha, Method::POST, &path, None).await;
    assert_eq!(s, StatusCode::OK, "{back}");
    assert_eq!(back["change"]["values"]["status"], "withdrawn");
    let (s, _) = w.call(&w.asha, Method::POST, &path, None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(w.told("boss@acme.com").await.len(), 2);

    // HR turning down the withdrawn change leaves it withdrawn and says nothing.
    let source = Some(format!("employee.bank-changes:{id}"));
    w.event(
        "hr.bank-requests.updated",
        &["status"],
        source.clone(),
        json!({ "status": "rejected" }),
    )
    .await;
    let now = w.only("bank-changes", "employee", "asha@acme.com").await;
    assert_eq!(now.values["status"], "withdrawn");
    assert!(w.told("asha@acme.com").await.is_empty());
    w.event(
        "hr.bank-requests.updated",
        &["status"],
        source,
        json!({ "status": "approved" }),
    )
    .await;
    assert_eq!(
        w.told("asha@acme.com").await,
        ["Your bank account change was approved"]
    );
    w.h.drop().await;
}

#[tokio::test]
async fn numbers_kept_in_full_by_earlier_versions_are_masked_at_start() {
    let w = world().await;
    let id = w.seed("bank-changes", json!({ "accountName": "Asha Rao", "employee": "asha@acme.com", "accountNumber": "999988887777", "ifsc": "ICIC0004321", "status": "approved" })).await;
    test_employee().init(&w.h.records).await.unwrap();
    let r =
        w.h.records
            .get(ORG, "bank-changes", &id)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(r.values["accountNumber"], "•••• 7777");
    w.h.drop().await;
}

#[tokio::test]
async fn an_expense_claim_is_the_employees_only_until_finance_decides() {
    let w = world().await;
    let claim = |status: &str, amount: i64| json!({ "description": "Cab", "employee": "asha@acme.com", "amount": amount, "category": "travel", "date": "2026-12-01", "status": status });
    let (s, _) = w
        .call(
            &w.asha,
            Method::POST,
            "/m/expense-claims",
            Some(json!({ "values": claim("approved", 400) })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "nobody approves their own claim");
    let (s, made) = w
        .call(
            &w.asha,
            Method::POST,
            "/m/expense-claims",
            Some(json!({ "values": claim("submitted", 400) })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let path = format!("/m/expense-claims/{}", made["id"].as_str().unwrap());
    let (s, _) = w
        .call(
            &w.asha,
            Method::PUT,
            &path,
            Some(json!({ "values": claim("paid", 400), "version": made["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, edited) = w
        .call(
            &w.asha,
            Method::PUT,
            &path,
            Some(json!({ "values": claim("submitted", 450), "version": made["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{edited}");

    // Finance approves it: the claim follows, and is then closed to its owner.
    w.h.send(Envelope::new(
        "finance.expenses.updated",
        "finance",
        ORG,
        "finance@acme.com",
        0,
        json!({ "id": "e1", "title": "Cab", "changed": ["status"],
            "source": format!("employee.expense-claims:{}", made["id"].as_str().unwrap()), "values": { "status": "approved" } }),
    ))
    .await;
    let (_, now) = w.call(&w.asha, Method::GET, &path, None).await;
    assert_eq!(now["values"]["status"], "approved", "{now}");
    let (s, e) = w
        .call(
            &w.asha,
            Method::PUT,
            &path,
            Some(json!({ "values": claim("submitted", 9000), "version": now["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    let (s, _) = w.call(&w.asha, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    w.h.drop().await;
}

const PDF: &[u8] = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF";

fn cab() -> Value {
    json!({ "description": "Cab", "employee": "x@acme.com", "amount": 400, "category": "travel", "date": "2026-12-01",
        "merchant": "City Cabs", "paymentMethod": "cash", "status": "submitted" })
}

#[tokio::test]
async fn a_claim_gets_a_number_a_receipt_link_and_can_be_withdrawn() {
    let w = world().await;
    let (s, file) =
        w.h.upload(
            &format!("/api/o/{ORG}/files?module=expense-claims&field=bill"),
            "bill.pdf",
            PDF,
            Some(&w.asha),
        )
        .await;
    assert!(s.is_success(), "{file}");
    let bill = if file["file"].is_object() {
        file["file"].clone()
    } else {
        file
    };
    let mut first = cab();
    first["bill"] = bill.clone();
    first["claimNumber"] = json!("EXP-99999");
    first["paidOn"] = json!("2026-12-02");
    let send = |values: Value| {
        let w = &w;
        async move {
            w.call(
                &w.asha,
                Method::POST,
                "/m/expense-claims",
                Some(json!({ "values": values })),
            )
            .await
        }
    };
    let (s, made) = send(first).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let v = &made["values"];
    assert_eq!(v["employee"], "asha@acme.com", "never who the form says");
    assert_eq!(v["claimNumber"], "EXP-00001", "the portal numbers claims");
    assert_eq!(v["paidOn"], Value::Null);
    assert!(v["receipt"].as_str().unwrap().ends_with(&format!(
        "/api/o/{ORG}/files/{}",
        bill["id"].as_str().unwrap()
    )));
    let (_, second) = send(cab()).await;
    assert_eq!(second["values"]["claimNumber"], "EXP-00002");
    let mut bad = cab();
    bad["amount"] = json!(0);
    bad["date"] = json!(add_days(&today(), 5));
    let (s, e) = send(bad).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["amount"], "Enter an amount greater than 0");
    assert_eq!(
        e["fields"]["date"],
        "The spend date cannot be in the future"
    );

    // Without its bill the claim loses the link; its number stays.
    let id = made["id"].as_str().unwrap();
    let path = format!("/m/expense-claims/{id}");
    let mut edited = v.clone();
    edited["bill"] = Value::Null;
    edited["claimNumber"] = json!("mine");
    let (s, edited) = w
        .call(
            &w.asha,
            Method::PUT,
            &path,
            Some(json!({ "values": edited, "version": made["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{edited}");
    assert_eq!(edited["values"]["receipt"], Value::Null);
    assert_eq!(edited["values"]["claimNumber"], "EXP-00001");

    let (s, _) = w.call(&w.asha, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::CONFLICT, "Finance has it already");
    let back = format!("/me/expense-claims/{id}/withdraw");
    let (s, _) = w.call(&w.ravi, Method::POST, &back, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, gone) = w.call(&w.asha, Method::POST, &back, None).await;
    assert_eq!(s, StatusCode::OK, "{gone}");
    assert_eq!(gone["claim"]["values"]["status"], "withdrawn");
    assert!(
        gone["claim"]["values"]["notes"]
            .as_str()
            .unwrap()
            .ends_with("Do not pay.")
    );
    let (s, e) = w.call(&w.asha, Method::POST, &back, None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(
        e["error"],
        "You withdrew this claim, so it cannot change. Send a new claim instead."
    );

    // Finance turning the withdrawn one down changes nothing; a decision on the other one is told once.
    let source = |id: &str| Some(format!("employee.expense-claims:{id}"));
    w.event(
        "finance.expenses.updated",
        &["status"],
        source(id),
        json!({ "status": "rejected" }),
    )
    .await;
    let (_, now) = w.call(&w.asha, Method::GET, &path, None).await;
    assert_eq!(now["values"]["status"], "withdrawn");
    let paid = w
        .event("finance.expenses.updated", &["status"], source(second["id"].as_str().unwrap()),
            json!({ "status": "paid", "reviewNote": "Thanks", "paidOn": "2026-12-05", "paymentReference": "UTR1" }))
        .await;
    w.h.send(paid).await;
    assert_eq!(
        w.told("asha@acme.com").await,
        ["Your expense claim was paid: Cab"]
    );
    let (_, now) = w
        .call(
            &w.asha,
            Method::GET,
            &format!("/m/expense-claims/{}", second["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(now["values"]["reviewNote"], "Thanks");
    assert_eq!(now["values"]["paidOn"], "2026-12-05");
    w.h.drop().await;
}

#[tokio::test]
async fn a_manager_answers_only_their_own_team_and_everybody_is_told() {
    let w = world().await;
    let boss = w.boss().await;
    let monday = next_monday();
    let (_, p) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/leave/preview",
            Some(leave(&monday, &monday, "casual")),
        )
        .await;
    assert_eq!(
        (&p["available"], &p["after"], &p["problem"]),
        (&json!(2.0), &json!(1.0), &Value::Null)
    );
    let (_, p) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/leave/preview",
            Some(leave(&monday, &add_days(&monday, 4), "casual")),
        )
        .await;
    assert_eq!(
        p["problem"],
        "Not enough Casual left: 2 day(s) available, this needs 5"
    );

    let (s, made) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/leave",
            Some(leave(&monday, &monday, "casual")),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    for to in ["meera@acme.com", "boss@acme.com"] {
        assert_eq!(w.told(to).await, ["Asha Rao asked for leave"], "{to}");
    }
    assert!(w.told("ravi@acme.com").await.is_empty());

    let id = made["request"]["id"].as_str().unwrap();
    let path = format!("/me/team/leave/{id}/decision");
    let yes = json!({ "decision": "approved" });
    for who in [&w.asha, &w.ravi, &boss] {
        let (s, _) = w.call(who, Method::POST, &path, Some(yes.clone())).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "not their report");
    }
    let (s, e) = w
        .call(
            &w.meera,
            Method::POST,
            &path,
            Some(json!({ "decision": "declined" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["note"], "Say why you decline it");
    let (_, h) = w.call(&w.meera, Method::GET, "/me/home", None).await;
    assert_eq!(h["teamWaiting"], 1);
    let (s, r) = w
        .call(&w.meera, Method::POST, &path, Some(yes.clone()))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let v = &r["request"]["values"];
    assert_eq!(v["managerDecision"], "approved");
    assert_eq!(v["managerBy"], "Meera Iyer");
    assert_eq!(v["status"], "pending", "HR still decides");
    assert_eq!(
        w.told("asha@acme.com").await,
        ["Your manager approved your leave"]
    );
    assert_eq!(w.told("boss@acme.com").await.len(), 2);

    // HR decides: the request closes, Asha is told once, and the manager can no longer answer.
    let ev = w
        .event(
            "hr.leave.updated",
            &["status"],
            Some(format!("employee.leave-requests:{id}")),
            json!({ "status": "rejected", "decisionNote": "Stock taking" }),
        )
        .await;
    w.h.send(ev).await;
    assert_eq!(w.told("asha@acme.com").await.len(), 2);
    let (s, _) = w.call(&w.meera, Method::POST, &path, Some(yes)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn two_quick_leave_requests_cannot_take_the_same_day() {
    let w = world().await;
    let monday = next_monday();
    let ask = || {
        w.call(
            &w.asha,
            Method::POST,
            "/me/leave",
            Some(leave(&monday, &monday, "unpaid")),
        )
    };
    let (a, b, c) = futures::join!(ask(), ask(), ask());
    let made = [&a, &b, &c]
        .iter()
        .filter(|r| r.0 == StatusCode::CREATED)
        .count();
    assert_eq!(made, 1, "{a:?} {b:?} {c:?}");
    for r in [a, b, c] {
        assert!(
            r.0 == StatusCode::CREATED || r.0 == StatusCode::CONFLICT,
            "{r:?}"
        );
    }
    w.h.drop().await;
}

#[tokio::test]
async fn notices_and_home_are_the_persons_own() {
    let w = world().await;
    let boss = w.boss().await;
    let month = today()[..7].to_owned();
    w.event("hr.targets.created", &[], None, json!({ "title": "Ten deals", "employee": "asha@acme.com", "month": month, "status": "assigned" }))
        .await;
    let line = json!({ "title": "Asha Rao", "month": month, "employeeEmail": "asha@acme.com", "published": true, "gross": 50000, "net": 45000, "payOn": today() });
    w.event(
        "hr.payroll-lines.updated",
        &["published"],
        None,
        line.clone(),
    )
    .await;
    // A later change of a released line is not a new payslip.
    w.event("hr.payroll-lines.updated", &["net"], None, line)
        .await;
    w.seed("holidays", json!({ "name": "New office day", "date": add_days(&today(), 3), "optional": false, "cancelled": false })).await;

    let (s, mine) = w.call(&w.asha, Method::GET, "/me/notices", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(mine["unread"], 2);
    assert!(
        !portal_engine::testing::said(&mine).contains("45000"),
        "no amounts in notices"
    );
    let first = &mine["items"][0]["values"];
    assert_eq!(
        (&first["channel"], &first["status"]),
        (&json!("email"), &json!("queued"))
    );
    let id = mine["items"][0]["id"].as_str().unwrap();
    for who in [&w.ravi, &boss] {
        let (_, none) = w.call(who, Method::GET, "/me/notices", None).await;
        assert_eq!(none["items"], json!([]));
        let (s, _) = w
            .call(who, Method::POST, &format!("/me/notices/{id}/read"), None)
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }

    let (s, h) = w.call(&w.asha, Method::GET, "/me/home", None).await;
    assert_eq!(s, StatusCode::OK, "{h}");
    assert_eq!(h["unread"], 2);
    assert_eq!(h["targets"][0]["values"]["title"], "Ten deals");
    assert_eq!(h["payslip"]["values"]["net"], 45000);
    assert_eq!(h["nextHoliday"]["name"], "New office day");
    assert_eq!(h["balances"]["balances"][0]["available"], 2);
    let (_, other) = w.call(&w.ravi, Method::GET, "/me/home", None).await;
    assert_eq!(
        (&other["payslip"], &other["targets"]),
        (&Value::Null, &json!([]))
    );

    let (_, r) = w
        .call(
            &w.asha,
            Method::POST,
            &format!("/me/notices/{id}/read"),
            None,
        )
        .await;
    assert_eq!(r["unread"], 1);
    let (_, r) = w
        .call(&w.asha, Method::POST, "/me/notices/read", None)
        .await;
    assert_eq!(r["unread"], 0);
    w.event("hr.targets.updated", &["status"], None, json!({ "title": "Ten deals", "employee": "asha@acme.com", "month": month, "status": "reviewed" }))
        .await;
    assert_eq!(w.told("asha@acme.com").await.len(), 3);
    w.h.drop().await;
}

#[tokio::test]
async fn ai_apps_do_a_persons_own_work_and_see_no_salary() {
    let w = world().await;
    let monday = next_monday();
    w.seed("payslips", json!({ "month": "2026-11", "employee": "asha@acme.com", "net": 45123, "gross": 50123, "breakdown": "[45123]" })).await;
    let target = w
        .seed("targets", json!({ "title": "Ten deals", "employee": "asha@acme.com", "month": "2026-12", "status": "assigned" }))
        .await;
    w.ai_for_everyone().await;
    let mut asha = w.h.mcp_as(ORG, "asha@acme.com", true).await;
    let ask = json!({ "org": ORG, "leaveType": "casual", "startDate": monday });
    let p = asha.call("preview_my_leave", ask).await.unwrap();
    assert_eq!(p["after"], 1.0);
    let made = asha
        .call("apply_for_leave", json!({ "org": ORG, "reason": "Asked to", "summary": "Wedding", "leaveType": "casual", "startDate": monday }))
        .await
        .unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(
        asha.call("list_my_leave", json!({ "org": ORG }))
            .await
            .unwrap()["requests"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let cal = asha
        .call(
            "get_my_calendar",
            json!({ "org": ORG, "month": &monday[..7] }),
        )
        .await
        .unwrap();
    assert_eq!(cal["leave"][0]["mine"], true);
    let slips = asha
        .call("list_my_payslips", json!({ "org": ORG }))
        .await
        .unwrap();
    let home = asha
        .call("get_my_home", json!({ "org": ORG }))
        .await
        .unwrap();
    for answer in [slips, home] {
        let text = portal_engine::testing::said(&answer);
        assert!(
            text.contains("2026-11") && !text.contains("45123") && !text.contains(" 9012"),
            "{text}"
        );
    }
    asha.call("report_my_target", json!({ "org": ORG, "reason": "Asked to", "id": target, "percent": 70, "comment": "Seven deals", "achievements": [{ "title": "Big client" }] }))
        .await
        .unwrap();
    assert_eq!(
        asha.call("list_my_targets", json!({ "org": ORG }))
            .await
            .unwrap()["targets"][0]["values"]["status"],
        "submitted"
    );
    let claim = asha
        .call("file_expense_claim", json!({ "org": ORG, "reason": "Asked to", "description": "Cab", "amount": 400, "category": "travel", "date": "2026-12-01" }))
        .await
        .unwrap();
    assert_eq!(claim["values"]["claimNumber"], "EXP-00001");
    let back = json!({ "org": ORG, "reason": "Asked to", "id": claim["id"] });
    assert!(
        asha.call("withdraw_expense_claim", back.clone())
            .await
            .is_err(),
        "needs a yes"
    );
    let mut sure = back;
    sure["confirm"] = json!(true);
    asha.call("withdraw_expense_claim", sure).await.unwrap();
    assert_eq!(
        asha.call("list_my_expense_claims", json!({ "org": ORG }))
            .await
            .unwrap()["claims"][0]["values"]["status"],
        "withdrawn"
    );
    let change = w.seed("bank-changes", json!({ "accountName": "Asha Rao", "employee": "asha@acme.com", "accountNumber": "•••• 7777", "ifsc": "ICIC0004321", "status": "pending" })).await;
    let gone = asha
        .call(
            "withdraw_bank_change",
            json!({ "org": ORG, "reason": "Asked to", "id": change, "confirm": true }),
        )
        .await
        .unwrap();
    assert_eq!(gone["values"]["status"], "withdrawn");
    assert!(!gone.to_string().contains(" 7777"));

    let mut meera = w.h.mcp_as(ORG, "meera@acme.com", true).await;
    assert_eq!(
        meera
            .call("list_team_leave", json!({ "org": ORG }))
            .await
            .unwrap()["requests"][0]["id"],
        json!(id)
    );
    let yes = json!({ "org": ORG, "reason": "Asked to", "id": id, "decision": "approved", "confirm": true });
    let mut ravi = w.h.mcp_as(ORG, "ravi@acme.com", true).await;
    assert!(ravi.call("decide_team_leave", yes.clone()).await.is_err());
    meera.call("decide_team_leave", yes).await.unwrap();
    assert_eq!(
        asha.call("list_my_notices", json!({ "org": ORG }))
            .await
            .unwrap()["unread"],
        1
    );
    assert_eq!(
        asha.call(
            "mark_notices_read",
            json!({ "org": ORG, "reason": "Asked to" })
        )
        .await
        .unwrap()["unread"],
        0
    );
    asha.call(
        "cancel_my_leave",
        json!({ "org": ORG, "reason": "Asked to", "id": id, "confirm": true }),
    )
    .await
    .unwrap();
    let nobody =
        w.h.mcp()
            .await
            .call("get_my_home", json!({ "org": ORG }))
            .await;
    assert!(
        nobody
            .unwrap_err()
            .contains("acts for the signed-in employee")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_request_is_seen_only_by_who_asked_and_by_admins() {
    let w = world().await;
    let boss = w.boss().await;
    let ask = json!({ "values": { "title": "A quieter desk", "type": "hr", "priority": "high", "status": "open",
        "details": "For health reasons", "employee": "ravi@acme.com" } });
    let (s, made) = w
        .call(&w.asha, Method::POST, "/m/requests", Some(ask))
        .await;
    assert!(s.is_success(), "{made}");
    assert_eq!(
        made["values"]["employee"], "asha@acme.com",
        "nobody asks in another person's name"
    );
    let path = format!("/m/requests/{}", made["id"].as_str().unwrap());
    for (who, sees) in [(&w.asha, true), (&boss, true), (&w.ravi, false)] {
        let (_, list) = w.call(who, Method::GET, "/m/requests", None).await;
        assert_eq!(list["items"].as_array().unwrap().len(), usize::from(sees));
        let (s, _) = w.call(who, Method::GET, &path, None).await;
        assert_eq!(s == StatusCode::OK, sees);
    }
    w.h.drop().await;
}
