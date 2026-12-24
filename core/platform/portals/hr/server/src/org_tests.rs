//! The directory, the org chart, analytics, what managers and employees answer from their own portal, and the tools
//! for them, end to end (see `tests.rs` for the world).

use crate::desk_tests::assert_private;
use crate::rules::today;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Map, Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

impl World {
    /// The engine's own record API, as the HR person.
    async fn records(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let path = format!("/api/o/{ORG}/m/{path}");
        self.h.call(method, &path, body, Some(&self.hr)).await
    }

    pub async fn team(&self, name: &str) -> String {
        self.seed("team-structures", json!({ "name": name, "active": true }))
            .await
    }

    /// Adds a seat through the record API.
    async fn seat(&self, team: &str, title: &str, more: Value) -> (StatusCode, Value) {
        let mut values =
            json!({ "title": title, "structure": team, "kind": "role", "status": "vacant" });
        values
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let body = Some(json!({ "values": values }));
        self.records(Method::POST, "team-seats", body).await
    }

    pub async fn seated(&self, team: &str, title: &str, more: Value) -> String {
        let (s, v) = self.seat(team, title, more).await;
        assert_eq!(s, CREATED, "{v}");
        v["id"].as_str().unwrap().to_owned()
    }

    /// Changes `changes` of a record, keeping the rest.
    pub async fn change(&self, module: &str, id: &str, changes: Value) -> (StatusCode, Value) {
        let rec = self.h.records.get(ORG, module, id).await.unwrap().unwrap();
        let mut values: Map<String, Value> = rec.values;
        values.extend(changes.as_object().unwrap().clone());
        let body = Some(json!({ "version": rec.version, "values": values }));
        self.records(Method::PUT, &format!("{module}/{id}"), body)
            .await
    }

    async fn live(&self, module: &str, id: &str) -> bool {
        let rec = self.h.records.get(ORG, module, id).await.unwrap();
        rec.is_some_and(|r| r.deleted_at.is_none())
    }
}

#[tokio::test]
async fn the_directory_answers_one_page_for_hr_only() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", true).await;
    let ravi = w.hire("Ravi Kumar", "ravi@acme.com", false).await;
    w.report_to(&ravi, &asha).await;
    let all = w.get("/employees").await;
    assert_eq!(all["total"], 2, "{all}");
    assert_eq!(all["items"][1]["manager"]["name"], "Asha Rao");
    assert_private(&all);
    let one = w
        .get(&format!("/employees?manager={asha}&sort=joinDate&dir=desc"))
        .await;
    assert_eq!(one["items"][0]["id"], json!(ravi));
    let (s, _) = w
        .call(&w.hr, Method::GET, "/employees?sort=pan", None)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "no sorting by a private field");
    for path in ["/employees", "/analytics", "/org/teams"] {
        let (s, _) = w.call(&w.member, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn seats_keep_to_their_team_and_their_pay_gives_the_cost() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    let (sales, design) = (w.team("Sales").await, w.team("Design").await);
    let pay = json!([
        { "label": "Salary", "kind": "fixed", "every": "month", "amount": 50000 },
        { "label": "Incentive", "kind": "variable", "every": "month", "amount": 5000, "min": 0, "max": 9000 },
    ]);
    let scorecard = json!([{ "title": "Revenue", "weight": 100, "kpis": [{ "name": "Deals", "every": "month", "weight": 100 }] }]);
    let head = w
        .seated(&sales, "Head", json!({ "kind": "head", "status": "filled", "person": asha, "employmentType": "full-time", "payLines": pay.to_string(), "kras": scorecard.to_string() }))
        .await;
    assert_eq!(w.values("team-seats", &head).await["monthlyCost"], 55000.0);
    let rep = w
        .seated(&sales, "Rep", json!({ "parent": head, "monthlyCost": 20000, "employmentType": "contract", "payLines": "[]", "kras": "[]" }))
        .await;
    let rep_now = w.values("team-seats", &rep).await;
    assert_eq!(
        rep_now["monthlyCost"], 20000.0,
        "a plain cost without pay lines stays"
    );
    assert!(rep_now.get("payLines").is_none_or(Value::is_null));
    w.seated(
        &sales,
        "Trainee",
        json!({ "parent": rep, "status": "optional", "monthlyCost": 9000 }),
    )
    .await;
    let bot = json!({ "kind": "ai-agent", "status": "filled", "parent": rep });
    w.seated(&sales, "Dialler", bot).await;

    let bad_pay = json!([{ "label": "", "kind": "fixed", "every": "month", "amount": 1 }]);
    for (more, field) in [
        (json!({ "status": "filled" }), "person"),
        (json!({ "payLines": bad_pay.to_string() }), "payLines"),
        (json!({ "kras": "{" }), "kras"),
    ] {
        let (s, v) = w.seat(&sales, "Other", more).await;
        assert_eq!(s, INVALID, "{v}");
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let (s, v) = w.seat(&design, "Artist", json!({ "parent": head })).await;
    assert_eq!(s, INVALID, "{v}");
    assert_eq!(v["fields"]["parent"], "Choose a seat of the same team");
    let (s, v) = w
        .change("team-seats", &head, json!({ "parent": rep }))
        .await;
    assert_eq!(s, INVALID, "{v}");
    assert_eq!(
        v["fields"]["parent"],
        "A seat cannot sit under itself or its own team"
    );
    let (s, v) = w
        .change(
            "team-seats",
            &rep,
            json!({ "structure": design, "parent": null }),
        )
        .await;
    assert_eq!(s, INVALID, "{v}");
    assert!(v["fields"]["structure"].is_string(), "{v}");

    let teams = w.get("/org/teams").await;
    let (first, second) = (&teams["teams"][0], &teams["teams"][1]);
    assert_eq!(first["name"], "Design");
    assert_eq!(first["seats"], 0);
    assert_eq!(second["filled"], 2, "{second}");
    assert_eq!(second["open"], 1);
    assert_eq!(second["optional"], 1);
    assert_eq!(second["filledCost"], 55000.0);
    assert_eq!(second["openCost"], 20000.0);
    let by_type = second["byEmployment"].as_array().unwrap();
    assert!(
        by_type
            .contains(&json!({ "employmentType": "contract", "seats": 1, "monthlyCost": 20000.0 }))
    );
    let p = w.get(&format!("/employees/{asha}/profile")).await;
    assert_eq!(
        p["seats"],
        json!([{ "id": head, "title": "Head", "structure": { "id": sales, "name": "Sales" } }])
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_seat_goes_alone_or_with_its_team() {
    let w = world().await;
    let team = w.team("Sales").await;
    let head = w.seated(&team, "Head", json!({})).await;
    let lead = w.seated(&team, "Lead", json!({ "parent": head })).await;
    let rep = w.seated(&team, "Rep", json!({ "parent": lead })).await;
    for (path, what) in [
        (format!("team-seats/{lead}"), "Other seats report"),
        (format!("team-structures/{team}"), "still has seats"),
    ] {
        let (s, v) = w.records(Method::DELETE, &path, None).await;
        assert_eq!(s, CONFLICT, "{v}");
        assert!(v["error"].as_str().unwrap().contains(what), "{v}");
    }
    let (s, v) = w
        .post(&format!("/org/seats/{lead}/remove"), json!({}))
        .await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v, json!({ "removed": [lead], "moved": [rep] }));
    assert_eq!(w.values("team-seats", &rep).await["parent"], json!(head));
    // What went comes back through the record API, as undo does.
    let (s, v) = w
        .records(Method::POST, &format!("team-seats/{lead}/restore"), None)
        .await;
    assert_eq!(s, OK, "{v}");
    let (s, _) = w
        .change("team-seats", &rep, json!({ "parent": lead }))
        .await;
    assert_eq!(s, OK);
    let (s, v) = w
        .post(
            &format!("/org/seats/{lead}/remove"),
            json!({ "withTeam": true }),
        )
        .await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["removed"], json!([lead, rep]));
    assert!(!w.live("team-seats", &rep).await);
    let (s, _) = w
        .post(&format!("/org/seats/{lead}/remove"), json!({}))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // A seat with nobody under it may be deleted as any record.
    let gone = w.seated(&team, "Spare", json!({})).await;
    let (s, v) = w
        .records(Method::DELETE, &format!("team-seats/{gone}"), None)
        .await;
    assert!(s.is_success(), "{s} {v}");

    let path = format!("/org/teams/{team}");
    let (s, _) = w.call(&w.member, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w.call(&w.hr, Method::DELETE, &path, None).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["seats"], 1);
    assert!(!w.live("team-seats", &head).await);
    assert!(!w.live("team-structures", &team).await);
    w.h.drop().await;
}

#[tokio::test]
async fn analytics_count_the_period_asked_for() {
    let w = world().await;
    w.leave_type("casual", true, 12).await;
    let day = today();
    let new = json!({ "name": "Nia Roy", "email": "nia@acme.com", "jobTitle": "Lead", "employmentType": "contract", "department": "Design", "joinDate": day });
    assert_eq!(w.post("/hire", new).await.0, CREATED);
    w.hire("Asha Rao", "asha@acme.com", false).await;
    let leave = w
        .seed("leave", json!({ "employee": "asha@acme.com", "leaveType": "casual", "startDate": day, "endDate": day, "status": "pending" }))
        .await;
    let (s, v) = w
        .post(
            &format!("/leave/{leave}/decision"),
            json!({ "approve": true }),
        )
        .await;
    assert_eq!(s, OK, "{v}");
    assert!(v["leave"]["values"]["decidedAt"].is_string());
    let a = w.get("/analytics").await;
    assert_eq!(a["days"], 90, "{a}");
    assert_eq!(a["to"], json!(day));
    assert_eq!(a["current"]["headcount"], 2);
    assert_eq!(a["current"]["joiners"], 1);
    assert_eq!(a["current"]["approvalRate"], 1.0);
    assert_eq!(a["current"]["decisionDays"], 0.0);
    assert_eq!(a["previous"]["headcount"], 1);
    assert_eq!(w.get("/analytics?days=30").await["days"], 30);
    let (s, _) = w.call(&w.hr, Method::GET, "/analytics?days=7", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

/// What the Employee portal publishes about the leave request `id`.
fn asked(id: &str, day: &str) -> Envelope {
    Envelope::new(
        "employee.leave-requests.created",
        "employee",
        ORG,
        "asha@acme.com",
        0,
        json!({ "id": id, "title": "Family event", "changed": [], "source": null, "values": {
            "employee": "asha@acme.com", "employeeName": "Asha Rao", "leaveType": "casual",
            "startDate": day, "endDate": day, "days": 1, "status": "pending" } }),
    )
}

fn answered(id: &str, day: &str, by: &str, decision: &str) -> Envelope {
    Envelope::new(
        "employee.leave-requests.updated",
        "employee",
        ORG,
        by,
        0,
        json!({ "id": id, "title": "Family event", "changed": ["managerDecision"], "source": null, "values": {
            "employee": "asha@acme.com", "employeeName": "Asha Rao", "leaveType": "casual",
            "startDate": day, "endDate": day, "days": 1, "status": "pending",
            "managerDecision": decision, "managerNote": "Fine by me", "managerBy": "Ravi Kumar",
            "managerAt": "2025-03-01T10:00:00Z" } }),
    )
}

#[tokio::test]
async fn a_managers_answer_settles_leave_only_where_managers_decide() {
    let w = world().await;
    w.leave_type("casual", true, 1).await;
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    let ravi = w.hire("Ravi Kumar", "ravi@acme.com", false).await;
    w.report_to(&asha, &ravi).await;
    let leave = async |id: &str| {
        let source = format!("employee.leave-requests:{id}");
        let found = w.h.records.find_by_source(ORG, "leave", &source).await;
        found.unwrap().unwrap().values
    };
    // Off by default: HR sees the answer and decides.
    w.h.send(asked("l1", "2025-03-03")).await;
    w.h.send(answered("l1", "2025-03-03", "ravi@acme.com", "declined"))
        .await;
    let one = leave("l1").await;
    assert_eq!(one["status"], "pending");
    assert_eq!(one["managerDecision"], "declined");
    assert_eq!(one["managerNote"], "Fine by me");

    w.settings(json!({ "managerDecides": true })).await;
    w.h.send(answered("l1", "2025-03-03", "ravi@acme.com", "declined"))
        .await;
    let one = leave("l1").await;
    assert_eq!(one["status"], "rejected", "{one:?}");
    assert_eq!(one["approver"], "ravi@acme.com");
    assert_eq!(one["decisionNote"], "Fine by me");

    // Someone who is not the manager on the HR record decides nothing.
    w.h.send(asked("l2", "2025-03-04")).await;
    w.h.send(answered("l2", "2025-03-04", "olga@acme.com", "approved"))
        .await;
    assert_eq!(leave("l2").await["status"], "pending");
    w.h.send(answered("l2", "2025-03-04", "Ravi@acme.com", "approved"))
        .await;
    assert_eq!(leave("l2").await["status"], "approved");

    // The year's only day is gone, so this one waits for HR.
    w.h.send(asked("l3", "2025-03-05")).await;
    w.h.send(answered("l3", "2025-03-05", "ravi@acme.com", "approved"))
        .await;
    let three = leave("l3").await;
    assert_eq!(three["status"], "pending");
    assert_eq!(three["managerDecision"], "approved");
    w.h.drop().await;
}

#[tokio::test]
async fn a_bank_change_taken_back_closes_at_hr_unless_decided() {
    let w = world().await;
    w.hire("Asha Rao", "asha@acme.com", false).await;
    let change = |kind: &str, id: &str, status: &str| {
        Envelope::new(
            &format!("employee.bank-changes.{kind}"),
            "employee",
            ORG,
            "asha@acme.com",
            0,
            json!({ "id": id, "title": "asha@acme.com", "changed": ["status"], "source": null, "values": {
                "employee": "asha@acme.com", "employeeName": "Asha Rao", "accountName": "Asha Rao",
                "accountNumber": "999988887777", "ifsc": "ICIC0000001", "status": status } }),
        )
    };
    let request = async |id: &str| {
        let source = format!("employee.bank-changes:{id}");
        let found =
            w.h.records
                .find_by_source(ORG, "bank-requests", &source)
                .await;
        found.unwrap().unwrap()
    };
    w.h.send(change("created", "b1", "pending")).await;
    w.h.send(change("updated", "b1", "pending")).await;
    assert_eq!(request("b1").await.values["status"], "pending");
    w.h.send(change("updated", "b1", "withdrawn")).await;
    let gone = request("b1").await;
    assert_eq!(gone.values["status"], "withdrawn");
    let decide = format!("/bank-requests/{}/decision", gone.id);
    let (s, _) = w.post(&decide, json!({ "approve": true })).await;
    assert_eq!(s, CONFLICT);

    w.h.send(change("created", "b2", "pending")).await;
    let id = request("b2").await.id;
    let (s, v) = w
        .post(
            &format!("/bank-requests/{id}/decision"),
            json!({ "approve": true }),
        )
        .await;
    assert_eq!(s, OK, "{v}");
    w.h.send(change("updated", "b2", "withdrawn")).await;
    assert_eq!(request("b2").await.values["status"], "approved");
    w.h.send(change("updated", "never-seen", "withdrawn")).await;
    w.h.drop().await;
}

#[tokio::test]
async fn personal_details_and_the_salary_template_are_checked() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    let path = format!("/employees/{asha}/personal");
    let (s, v) = w
        .post(&path, json!({ "name": "Asha Rao", "email": "asha@acme.com", "gender": "robot", "permanentAddress": "x".repeat(501) }))
        .await;
    assert_eq!(s, INVALID, "{v}");
    assert_eq!(v["fields"]["gender"], "Choose a gender from the list");
    assert!(v["fields"]["permanentAddress"].is_string());
    let good = json!({ "name": "Asha Rao", "email": "asha@acme.com", "gender": "female", "permanentAddress": "12 Lake Road", "emergencyContact": "Anil Rao (father), +91 98765 43210" });
    let (s, v) = w.post(&path, good).await;
    assert_eq!(s, OK, "{v}");
    let now = w.values("employees", &asha).await;
    assert_eq!(now["gender"], "female");
    assert_eq!(now["permanentAddress"], "12 Lake Road");
    let p = w.get(&format!("/employees/{asha}/profile")).await;
    let details = p["history"][0]["values"]["details"].as_str().unwrap();
    assert!(details.contains("Lake Road"), "HR reads what changed");
    let mut c = w.h.mcp().await;
    let told = c
        .call(
            "list_records",
            json!({ "org": ORG, "module": "employee-history" }),
        )
        .await
        .unwrap()
        .to_string();
    assert!(told.contains("Personal details changed"), "{told}");
    assert!(!told.contains("Lake Road"), "{told}");

    let template =
        |lines: Value| Some(json!({ "values": { "salaryTemplate": lines.to_string() } }));
    let basic =
        json!({ "label": "Basic", "kind": "earning", "calc": "percent-of-ctc", "amount": 40 });
    let rest = json!({ "label": "Special", "kind": "earning", "calc": "balance", "amount": 0 });
    let (s, v) = w
        .call(
            &w.hr,
            Method::PUT,
            "/settings",
            template(json!([rest, basic])),
        )
        .await;
    assert_eq!(s, INVALID, "{v}");
    assert!(
        v["fields"]["salaryTemplate"]
            .as_str()
            .unwrap()
            .contains("basic")
    );
    let (s, v) = w
        .call(
            &w.hr,
            Method::PUT,
            "/settings",
            template(json!([basic, rest])),
        )
        .await;
    assert_eq!(s, OK, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn tools_find_people_read_analytics_and_prune_the_chart() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", true).await;
    let ravi = w.hire("Ravi Kumar", "ravi@acme.com", false).await;
    w.report_to(&ravi, &asha).await;
    let team = w.team("Sales").await;
    let head = w
        .seated(
            &team,
            "Head",
            json!({ "status": "filled", "person": asha, "monthlyCost": 100_000 }),
        )
        .await;
    let rep = w.seated(&team, "Rep", json!({ "parent": head })).await;
    let mut c = w.h.mcp().await;
    let read = |more: Value| {
        let mut args = json!({ "org": ORG });
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        args
    };
    let found = c
        .call(
            "find_employees",
            read(json!({ "manager_id": asha, "descending": true, "sort": "name" })),
        )
        .await
        .unwrap();
    assert_eq!(found["total"], 1);
    assert_eq!(found["items"][0]["name"], "Ravi Kumar");
    let figures = c
        .call("get_hr_analytics", read(json!({ "days": 365 })))
        .await
        .unwrap();
    assert_eq!(figures["current"]["headcount"], 2);
    let teams = c
        .call("list_team_structures", read(json!({})))
        .await
        .unwrap();
    assert_eq!(teams["teams"][0]["filled"], 1);
    assert!(!teams.to_string().contains("ost"), "no costs: {teams}");
    let profile = c
        .call("get_employee_profile", read(json!({ "employee_id": asha })))
        .await
        .unwrap();
    assert_eq!(profile["seats"][0]["title"], "Head");
    for answer in [&found, &figures, &teams, &profile] {
        assert_private(answer);
    }
    let seat = json!({ "seat_id": head, "reason": "Role closed" });
    let no = c
        .call("remove_team_seat", read(seat.clone()))
        .await
        .unwrap_err();
    assert!(no.contains("confirm"), "{no}");
    let mut seat = read(seat);
    seat["confirm"] = json!(true);
    let gone = c.call("remove_team_seat", seat).await.unwrap();
    assert_eq!(gone["moved"], json!([rep]));
    let gone = c
        .call(
            "remove_team_structure",
            read(json!({ "team_id": team, "reason": "Team closed", "confirm": true })),
        )
        .await
        .unwrap();
    assert_eq!(gone["seats"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn an_hr_manager_by_a_role_runs_the_desk_without_being_an_admin() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", true).await;
    let ravi = w.hire("Ravi Shah", "ravi@acme.com", true).await;
    let as_member =
        async |m: Method, path: &str, body: Option<Value>| w.call(&w.member, m, path, body).await.0;
    let goal = async || {
        let body = json!({ "values": { "title": "Sell", "employee": "ravi@acme.com", "status": "active" } });
        let path = format!("/api/o/{ORG}/m/goals");
        let (s, _) =
            w.h.call(Method::POST, &path, Some(body), Some(&w.member))
                .await;
        s
    };
    assert_eq!(
        as_member(Method::GET, "/overview", None).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(goal().await, StatusCode::FORBIDDEN);
    let data = json!({ "title": "Roles", "values": { "readers": {}, "managers": { "hr": ["asha@acme.com"] } } });
    let ev = portal_engine::events::Envelope::new(
        "admin.role-readers.snapshot",
        "admin",
        ORG,
        "",
        0,
        data,
    );
    w.h.send(ev).await;
    assert_eq!(
        as_member(Method::GET, "/overview", None).await,
        StatusCode::OK
    );
    assert_eq!(goal().await, StatusCode::CREATED);
    let reveal = |id: &str| format!("/employees/{id}/bank/reveal");
    assert_eq!(
        as_member(Method::POST, &reveal(&ravi), Some(json!({}))).await,
        StatusCode::OK
    );
    // Nothing about themselves, as for an admin.
    let raise = json!({ "effectiveFrom": "2025-01-01", "reason": "revision", "currency": "INR", "lines": [{ "label": "Basic", "kind": "earning", "amount": 900_000 }] });
    let pay = |id: &str| format!("/employees/{id}/compensation");
    let own = as_member(Method::POST, &pay(&asha), Some(raise.clone())).await;
    assert_eq!(own, StatusCode::FORBIDDEN);
    let (s, v) = w
        .call(&w.member, Method::POST, &pay(&ravi), Some(raise))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    w.h.drop().await;
}
