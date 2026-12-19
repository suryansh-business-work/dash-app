//! Changes of access that HR asks for: made once, on their day, after an owner or admin said yes, and never around the
//! rules of the Members page.

use super::*;
use crate::access_requests::run_all;
use mongodb::bson::doc;
use portal_engine::records::RecordView;

const RAVI: &str = "ravi@acme.com";
const LATER: &str = "2999-01-31";

fn wish(action: &str, email: &str, role: &str, portals: &[&str]) -> Value {
    json!({ "action": action, "email": email, "name": "Ravi Rao", "role": role, "portals": portals })
}

impl World {
    async fn hr_says(&self, org: &str, what: &str, data: Value) {
        let kind = format!("hr.approval-requests.{what}");
        self.h
            .send(Envelope::new(&kind, "hr", org, "hr@acme.com", 0, data))
            .await;
    }

    /// HR asks for `access` on `day`; the request as it is in `org`.
    async fn hr_asks_in(&self, org: &str, reference: &str, day: &str, access: Value) -> RecordView {
        let data = json!({ "ref": reference, "type": "access", "title": format!("Access {reference}"), "requestedBy": "hr@acme.com",
            "subjectEmail": "someone-else@acme.com", "dueDate": day, "access": access });
        self.hr_says(org, "asked", data).await;
        let source = format!("hr:{reference}");
        let records = &self.h.records;
        let found = records.find_by_source(org, "approvals", &source).await;
        found.unwrap().expect("the request came in")
    }

    async fn hr_asks(&self, reference: &str, day: &str, access: Value) -> RecordView {
        self.hr_asks_in(ORG, reference, day, access).await
    }

    async fn approves(&self, who: &str, request: &RecordView) -> (StatusCode, Value) {
        let path = format!("/approvals/{}/decide", request.id);
        let body = json!({ "decision": "approve", "version": request.version });
        self.call(who, Method::POST, &path, Some(body)).await
    }

    async fn request(&self, id: &str) -> Value {
        let found = self.h.records.get(ORG, "approvals", id).await.unwrap();
        found.unwrap().json()["values"].clone()
    }

    async fn state(&self, id: &str) -> (String, String) {
        let v = self.request(id).await;
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        (text("accessStatus"), text("accessAnswer"))
    }

    async fn changes(&self) -> Vec<Value> {
        let all = self.h.records.all(ORG, "member-changes", &Map::new()).await;
        all.unwrap().iter().map(|c| c.json()).collect()
    }

    /// The day of a request comes.
    async fn day_comes(&self, id: &str) {
        let set = doc! { "$set": { "values.dueDate": crate::routes::today() } };
        let rows = self.h.records.coll("approvals");
        rows.update_one(doc! { "_id": id }, set).await.unwrap();
    }

    async fn member_event(&self, org: &str, email: &str, role: &str, version: i64) {
        self.h
            .send(member_event(org, email, role, &["crm"], version))
            .await;
    }

    async fn gone(&self, email: &str) {
        let data = json!({ "org": ORG, "email": email });
        self.h
            .send(Envelope::new(
                "superadmin.member.removed",
                "superadmin",
                ORG,
                "root@dashapp.cloud",
                0,
                data,
            ))
            .await;
    }
}

#[tokio::test]
async fn an_approved_request_changes_the_access_and_hr_hears_how_it_went() {
    let w = world_with(true).await;
    let r = w
        .hr_asks(
            "h1",
            "2024-01-01",
            wish("invite", "Ravi@acme.com", "member", &["hr", "crm"]),
        )
        .await;
    assert_eq!(
        r.values["subjectEmail"], RAVI,
        "who it changes, not who the text names"
    );
    assert_eq!(r.values["accessPortals"], json!(["crm", "hr"]));
    assert!(
        w.changes().await.is_empty(),
        "nothing before somebody says yes"
    );

    let (s, v) = w.approves(&w.owner, &r).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["values"]["status"], &v["values"]["accessStatus"]),
        (&json!("approved"), &json!("asked"))
    );
    for _ in 0..2 {
        run_all(&w.h.records).await.unwrap();
    }
    let changes = w.changes().await;
    assert_eq!(changes.len(), 1, "once, however often it runs");
    let c = &changes[0]["values"];
    for (key, want) in [
        ("email", json!(RAVI)),
        ("name", json!("Ravi Rao")),
        ("action", json!("invite")),
        ("role", json!("member")),
        ("portals", json!(["crm", "hr"])),
        ("status", json!("waiting")),
        ("requestedBy", json!("owner@acme.com")),
        ("reason", json!("Approved request: Access h1")),
    ] {
        assert_eq!(c[key], want, "{key}");
    }
    w.h.send(member_event(ORG, RAVI, "member", &["crm", "hr"], 1))
        .await;
    assert_eq!(w.state(&r.id).await.0, "done");
    let told = w.h.told("admin.approvals.updated").await;
    let steps: Vec<&Value> = told.iter().map(|v| &v["accessStatus"]).collect();
    for step in ["planned", "asked", "done"] {
        assert!(steps.contains(&&json!(step)), "{step}: {steps:?}");
    }
    let (_, log) = w
        .call(
            &w.owner,
            Method::GET,
            &format!("/members/{RAVI}/history"),
            None,
        )
        .await;
    let lines: Vec<String> = log["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| format!("{} {} {}", l["action"], l["step"], l["by"]).replace('"', ""))
        .collect();
    assert_eq!(
        lines,
        ["invite done owner@acme.com", "invite asked owner@acme.com"]
    );

    // Already so: nothing is asked again.
    let same = w
        .hr_asks("h2", "", wish("access", RAVI, "member", &["crm", "hr"]))
        .await;
    let (_, v) = w.approves(&w.owner, &same).await;
    assert_eq!(v["values"]["accessStatus"], "done", "{v}");
    assert_eq!(w.changes().await.len(), 1);

    // What the super-admin refuses, such as a limit, reaches the portal that asked.
    let more = w
        .hr_asks("h3", "", wish("access", RAVI, "admin", &[]))
        .await;
    w.approves(&w.owner, &more).await;
    let change = w
        .changes()
        .await
        .into_iter()
        .find(|c| c["values"]["role"] == "admin")
        .unwrap();
    let no =
        json!({ "org": ORG, "id": change["id"], "status": "refused", "response": "No seat left" });
    w.h.send(Envelope::new(
        "superadmin.member-change.updated",
        "superadmin",
        ORG,
        "superadmin",
        0,
        no,
    ))
    .await;
    assert_eq!(
        w.state(&more.id).await,
        ("refused".into(), "No seat left".into())
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_later_day_waits_and_comes_once() {
    let w = world().await;
    let r = w
        .hr_asks("h1", LATER, wish("remove", "member@acme.com", "", &[]))
        .await;
    let (s, v) = w.approves(&w.admin, &r).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["values"]["accessStatus"], "planned");
    w.h.run_schedules().await;
    assert!(w.changes().await.is_empty(), "not before the day");

    // Another change of the same person waits: this one is tried again later.
    let body = json!({ "action": "access", "email": "member@acme.com", "role": "member", "portals": ["hr"], "reason": "New season" });
    let (s, other) = w
        .call(&w.owner, Method::POST, "/member-changes", Some(body))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{other}");
    w.day_comes(&r.id).await;
    run_all(&w.h.records).await.unwrap();
    assert_eq!(w.state(&r.id).await.0, "planned");
    let cancel = format!("/member-changes/{}/cancel", other["id"].as_str().unwrap());
    let why = json!({ "reason": "They leave" });
    w.call(&w.owner, Method::POST, &cancel, Some(why)).await;

    // Two runs at the same moment, and one after a restart.
    let (a, b) = tokio::join!(run_all(&w.h.records), run_all(&w.h.records));
    a.and(b).unwrap();
    run_all(&w.h.records).await.unwrap();
    let removals = async || {
        w.changes()
            .await
            .iter()
            .filter(|c| c["values"]["action"] == "remove")
            .count()
    };
    assert_eq!(removals().await, 1);
    assert_eq!(w.state(&r.id).await.0, "asked");
    w.gone("member@acme.com").await;
    assert_eq!(w.state(&r.id).await.0, "done");
    run_all(&w.h.records).await.unwrap();
    assert_eq!(removals().await, 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_run_that_stopped_halfway_is_finished() {
    let w = world().await;
    let rows = w.h.records.coll("approvals");
    let long_ago = mongodb::bson::DateTime::from_millis(0);
    let halfway = async |id: &str| {
        let set = doc! { "$set": { "values.accessStatus": "asked", "updatedAt": long_ago } };
        rows.update_one(doc! { "_id": id }, set).await.unwrap();
    };
    let r = w
        .hr_asks("h1", "", wish("suspend", "member@acme.com", "", &[]))
        .await;
    rows.update_one(
        doc! { "_id": &r.id },
        doc! { "$set": { "values.status": "approved", "values.reviewedBy": "owner@acme.com" } },
    )
    .await
    .unwrap();

    // It stopped before the change was made: the next run makes it.
    halfway(&r.id).await;
    run_all(&w.h.records).await.unwrap();
    assert_eq!(w.changes().await.len(), 1);
    // It stopped after: the change is not made again, and how it ended is taken over.
    halfway(&r.id).await;
    run_all(&w.h.records).await.unwrap();
    assert_eq!(w.changes().await.len(), 1);
    w.gone("member@acme.com").await;
    halfway(&r.id).await;
    run_all(&w.h.records).await.unwrap();
    assert_eq!(w.changes().await.len(), 1);
    assert_eq!(w.state(&r.id).await.0, "done");
    let restore = w
        .hr_asks("h2", "", wish("restore", "member@acme.com", "", &[]))
        .await;
    let (s, v) = w.approves(&w.owner, &restore).await;
    assert_eq!(
        (s, &v["values"]["accessStatus"]),
        (StatusCode::OK, &json!("asked")),
        "{v}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn only_those_who_may_say_yes() {
    let w = world().await;
    let root = sso("root@dashapp.cloud", true);
    let forbidden = async |who: &str, r: &RecordView| {
        let (s, e) = w.approves(who, r).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{e}");
        assert_eq!(
            w.request(&r.id).await["status"],
            "pending",
            "nothing is decided"
        );
        e["error"].as_str().unwrap().to_owned()
    };
    // Neither a plain member nor someone who belongs to another organization.
    let invite = w
        .hr_asks("h1", LATER, wish("invite", RAVI, "member", &["crm"]))
        .await;
    forbidden(&w.member, &invite).await;
    forbidden(&root, &invite).await;
    // Nobody about themselves, in any letters.
    let own = w
        .hr_asks(
            "h2",
            "",
            wish("access", "Admin@Acme.com", "member", &["crm"]),
        )
        .await;
    assert!(forbidden(&w.admin, &own).await.contains("your own"));
    let path = format!("/approvals/{}/decide", own.id);
    let no = json!({ "decision": "deny", "notes": "I stay", "version": own.version });
    let (s, _) = w.call(&w.admin, Method::POST, &path, Some(no)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "nor a no");
    // No role above the approver's own, for now and for later.
    for (id, day) in [("h3", ""), ("h4", LATER)] {
        let owner = w.hr_asks(id, day, wish("invite", RAVI, "owner", &[])).await;
        assert!(forbidden(&w.admin, &owner).await.contains("Only an owner"));
    }
    for (id, action) in [("h5", "remove"), ("h6", "suspend")] {
        let r = w
            .hr_asks(id, "", wish(action, "owner@acme.com", "", &[]))
            .await;
        assert!(forbidden(&w.admin, &r).await.contains("Only an owner"));
    }
    // The last owner stays, also when the other one's removal waits.
    w.member_event(ORG, "second@acme.com", "owner", 1).await;
    let second = sso("second@acme.com", false);
    let body = json!({ "action": "remove", "email": "second@acme.com", "reason": "Left" });
    let (s, _) = w
        .call(&w.owner, Method::POST, "/member-changes", Some(body))
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let last = w
        .hr_asks("h7", "", wish("remove", "owner@acme.com", "", &[]))
        .await;
    assert!(forbidden(&second, &last).await.contains("last owner"));
    assert_eq!(w.changes().await.len(), 1);

    // What is not clear is an ordinary request: a yes changes nobody.
    let odd = w
        .hr_asks("h8", "soon", wish("invite", RAVI, "member", &["crm"]))
        .await;
    assert!(odd.values.get("accessAction").is_none_or(Value::is_null));
    let (s, _) = w.approves(&w.owner, &odd).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.changes().await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn the_rules_hold_again_on_the_day() {
    let w = world().await;
    let demoted = w
        .hr_asks("h1", LATER, wish("invite", RAVI, "member", &["crm"]))
        .await;
    let last = w
        .hr_asks("h2", LATER, wish("remove", "second@acme.com", "", &[]))
        .await;
    w.member_event(ORG, "second@acme.com", "owner", 1).await;
    for (who, r) in [(&w.admin, &demoted), (&w.owner, &last)] {
        let (s, v) = w.approves(who, r).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    // Until then the approver is a plain member, and the other owner is the last one.
    w.member_event(ORG, "admin@acme.com", "member", 2).await;
    w.member_event(ORG, "second@acme.com", "owner", 2).await;
    for r in [&demoted, &last] {
        w.day_comes(&r.id).await;
    }
    w.member_event(ORG, "owner@acme.com", "admin", 2).await;
    run_all(&w.h.records).await.unwrap();
    let (status, why) = w.state(&demoted.id).await;
    assert_eq!(
        (status.as_str(), why.contains("no owner or admin any more")),
        ("refused", true),
        "{why}"
    );
    let (status, why) = w.state(&last.id).await;
    assert_eq!(
        (status.as_str(), why.contains("Only an owner")),
        ("refused", true),
        "{why}"
    );
    assert!(w.changes().await.is_empty());
    let (_, log) = w
        .call(
            &w.owner,
            Method::GET,
            "/members/second@acme.com/history",
            None,
        )
        .await;
    assert_eq!(log["items"][0]["step"], "refused", "{log}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_plan_is_taken_back() {
    let w = world().await;
    let mut plans = Vec::new();
    for id in ["h1", "h2"] {
        let r = w
            .hr_asks(id, LATER, wish("remove", "member@acme.com", "", &[]))
            .await;
        let (s, v) = w.approves(&w.owner, &r).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        plans.push(r.id);
    }
    // HR does not need it any more.
    w.hr_says(ORG, "closed", json!({ "ref": "h1" })).await;
    assert_eq!(w.state(&plans[0]).await.0, "cancelled");
    assert_eq!(w.request(&plans[0]).await["status"], "approved");
    // An owner or admin takes it back, with a reason, once, and never about themselves.
    let path = format!("/approvals/{}/cancel-access", plans[1]);
    let body = |why: &str| Some(json!({ "reason": why }));
    let (s, _) = w.call(&w.member, Method::POST, &path, body("No way")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.call(&w.admin, Method::POST, &path, body(" ")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let mine = w
        .hr_asks("h3", LATER, wish("suspend", "admin@acme.com", "", &[]))
        .await;
    w.approves(&w.owner, &mine).await;
    let own = format!("/approvals/{}/cancel-access", mine.id);
    let (s, _) = w.call(&w.admin, Method::POST, &own, body("I stay")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w
        .call(&w.admin, Method::POST, &path, body("They stay"))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        w.state(&plans[1]).await,
        ("cancelled".into(), "They stay".into())
    );
    let (s, _) = w
        .call(&w.admin, Method::POST, &path, body("They stay"))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    for id in &plans {
        w.day_comes(id).await;
    }
    run_all(&w.h.records).await.unwrap();
    assert!(w.changes().await.is_empty());

    // The same over MCP; the operator there is nobody's owner, so it approves no access.
    let mut mcp = w.h.mcp().await;
    let args = json!({ "org": ORG, "id": mine.id, "reason": "They stay", "confirm": true });
    let v = mcp.call("cancel_approved_access", args).await.unwrap();
    assert_eq!(v["values"]["accessStatus"], "cancelled");
    let r = w
        .hr_asks("h4", "", wish("invite", RAVI, "member", &["crm"]))
        .await;
    let yes = json!({ "org": ORG, "id": r.id, "decision": "approve", "reason": "Yes please", "confirm": true });
    let e = mcp.call("decide_approval", yes).await.unwrap_err();
    assert!(e.contains("Only an owner or admin"), "{e}");
    w.h.drop().await;
}

#[tokio::test]
async fn another_organization_changes_nobody_here() {
    let w = world().await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    w.member_event("globex", "boss@globex.com", "owner", 1)
        .await;
    let r = w
        .hr_asks_in(
            "globex",
            "h1",
            "",
            wish("remove", "member@acme.com", "", &[]),
        )
        .await;
    assert!(
        w.h.records
            .all(ORG, "approvals", &Map::new())
            .await
            .unwrap()
            .is_empty()
    );
    let boss = sso("boss@globex.com", false);
    let body = json!({ "decision": "approve", "version": r.version });
    for who in [&w.owner, &boss] {
        let (s, _) = w.approves(who, &r).await;
        assert!(
            s == StatusCode::NOT_FOUND || s == StatusCode::FORBIDDEN,
            "not from here"
        );
    }
    let path = format!("/api/o/globex/admin/approvals/{}/decide", r.id);
    let (s, v) = w.h.call(Method::POST, &path, Some(body), Some(&boss)).await;
    assert_eq!(
        (s, &v["values"]["accessStatus"]),
        (StatusCode::OK, &json!("done")),
        "they have nobody by that address"
    );
    // Nor does another one's "closed" drop a plan of here.
    let plan = w
        .hr_asks("h1", LATER, wish("remove", "member@acme.com", "", &[]))
        .await;
    w.approves(&w.owner, &plan).await;
    w.hr_says("globex", "closed", json!({ "ref": "h1" })).await;
    assert_eq!(w.state(&plan.id).await.0, "planned");
    assert!(w.changes().await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn a_new_address_does_not_dodge_a_plan() {
    let w = world().await;
    let r = w
        .hr_asks("h1", LATER, wish("remove", "admin@acme.com", "", &[]))
        .await;
    w.approves(&w.owner, &r).await;
    w.member_event(ORG, "anil@acme.com", "admin", 1).await;
    let moved = json!({ "org": ORG, "from": "admin@acme.com", "to": "anil@acme.com" });
    w.h.send(Envelope::new(
        "superadmin.member.email-changed",
        "superadmin",
        "",
        "root@dashapp.cloud",
        0,
        moved,
    ))
    .await;
    w.gone("admin@acme.com").await;
    w.day_comes(&r.id).await;
    run_all(&w.h.records).await.unwrap();
    let changes = w.changes().await;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["values"]["email"], "anil@acme.com");
    w.h.drop().await;
}
