//! The HR desk's API end to end against MongoDB (`TEST_MONGODB_URI`): HR people sign in with cookies; members are
//! turned away; records that other portals would send arrive through the store as the reactions would put them.

use crate::Hr;
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use portal_engine::seal::{BANK_TRANSIT_VAR, Sealer, bank_transit_place};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");
pub const ORG: &str = "acme";

pub struct World {
    pub h: Harness,
    pub hr: String,
    pub member: String,
    pub owner: String,
}

/// The key the Employee portal seals with.
pub fn transit() -> Sealer {
    Sealer::from_base64(&STANDARD.encode([5_u8; 32]), BANK_TRANSIT_VAR).unwrap()
}

/// The extension with fixed test keys.
fn test_hr() -> Hr {
    Hr {
        sealer: Sealer::from_base64(&STANDARD.encode([9_u8; 32]), crate::bank::KEY_VAR).unwrap(),
        transit: transit(),
    }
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
            .call(method, &format!("/api/o/{ORG}/hr{path}"), body, Some(who))
            .await
    }

    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&self.hr, Method::POST, path, Some(body)).await
    }

    /// A record as a reaction (from the Employee portal) would write it.
    pub async fn seed(&self, module: &str, values: Value) -> String {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(
                ORG,
                module,
                &values,
                None,
                &Actor::person("employee@events"),
            )
            .await
            .unwrap_or_else(|e| panic!("seed {module}: {} {:?}", e.message, e.extra))
            .id
    }

    /// Hires someone who joined on 2024-01-01 with ₹1,00,000 a month (and bank details when `bank`).
    pub async fn hire(&self, name: &str, email: &str, bank: bool) -> String {
        let mut body = json!({
            "name": name, "email": email, "jobTitle": "Engineer", "employmentType": "full-time", "joinDate": "2024-01-01",
            "compensation": { "effectiveFrom": "2024-01-01", "reason": "hire", "currency": "INR",
                "lines": [{ "label": "Basic", "kind": "earning", "amount": 100000 }] },
        });
        if bank {
            body["bank"] = json!({ "accountName": name, "accountNumber": "123456789012", "ifsc": "HDFC0001234", "bankName": "HDFC" });
        }
        let (s, v) = self.post("/hire", body).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v["employee"]["id"].as_str().unwrap().to_owned()
    }
}

pub async fn world() -> World {
    world_with(false).await
}

/// `events`: what the desk tells other portals is kept in the outbox.
pub async fn world_with(events: bool) -> World {
    let h = Harness::with_ext(DEFINITION, true, events, Some(Arc::new(test_hr()))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "hr@acme.com", "admin", &["hr"], 1))
        .await;
    h.send(member_event(ORG, "asha@acme.com", "member", &["hr"], 1))
        .await;
    h.send(member_event(ORG, "olga@acme.com", "owner", &[], 1))
        .await;
    World {
        h,
        hr: sso("hr@acme.com", false),
        member: sso("asha@acme.com", false),
        owner: sso("olga@acme.com", false),
    }
}

#[tokio::test]
async fn members_cannot_use_the_desk() {
    let w = world().await;
    for path in ["/overview", "/settings", "/payroll/runs", "/leave/balances"] {
        let (s, _) = w.call(&w.member, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    let (s, _) = w
        .call(&w.member, Method::POST, "/hire", Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, o) = w.call(&w.hr, Method::GET, "/overview", None).await;
    assert_eq!(s, StatusCode::OK, "{o}");
    assert_eq!(o["counts"]["headcount"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn hiring_checks_fields_numbers_people_and_writes_history() {
    let w = world().await;
    let (s, bad) = w
        .post(
            "/hire",
            json!({ "name": "", "email": "nope", "employmentType": "x", "joinDate": "2024-13-01",
            "bank": { "accountNumber": "12", "ifsc": "bad" } }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    for f in [
        "name",
        "email",
        "jobTitle",
        "employmentType",
        "joinDate",
        "bank.accountNumber",
        "bank.ifsc",
    ] {
        assert!(bad["fields"][f].is_string(), "{f}: {bad}");
    }
    let asha = w.hire("Asha Rao", "asha@acme.com", true).await;
    let ravi = w.hire("Ravi Kumar", "ravi@acme.com", false).await;
    let (s, p) = w
        .call(
            &w.hr,
            Method::GET,
            &format!("/employees/{asha}/profile"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let v = &p["employee"]["values"];
    assert_eq!(v["employeeCode"], "EMP-0001");
    assert_eq!(v["status"], "active");
    assert_eq!(v["bankAccountMasked"], "•••• 9012");
    let (_, p2) = w
        .call(
            &w.hr,
            Method::GET,
            &format!("/employees/{ravi}/profile"),
            None,
        )
        .await;
    assert_eq!(
        p2["employee"]["values"]["employeeCode"], "EMP-0002",
        "the next code was taken"
    );
    assert!(!p["history"].as_array().unwrap().is_empty(), "{p}");
    w.h.drop().await;
}

#[tokio::test]
async fn exits_are_scheduled_cancelled_and_rehired() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", true).await;
    let path = format!("/employees/{asha}");
    let (s, e) = w
        .post(&format!("{path}/exit"), json!({ "exitType": "resignation", "exitDate": "2999-01-31", "eligibleForRehire": true }))
        .await;
    assert_eq!(s, StatusCode::OK, "{e}");
    assert_eq!(e["employee"]["values"]["status"], "on-notice");
    let (s, e) = w
        .post(
            &format!("{path}/exit/cancel"),
            json!({ "reason": "Stays on" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{e}");
    assert_eq!(e["employee"]["values"]["status"], "active");
    // Rehire is only for people who left.
    let (s, _) = w
        .post(
            &format!("{path}/rehire"),
            json!({ "joinDate": "2999-03-01", "reason": "Back" }),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    w.h.drop().await;
}

#[tokio::test]
async fn leave_is_decided_by_someone_else_and_balances_adjust() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", true).await;
    w.seed("leave-types", json!({ "name": "Casual", "code": "casual", "paid": true, "annualQuota": 12, "accrual": "yearly", "active": true }))
        .await;
    let own = w
        .seed("leave", json!({ "employee": "hr@acme.com", "leaveType": "casual", "startDate": "2999-01-04", "endDate": "2999-01-04", "status": "pending" }))
        .await;
    let (s, _) = w
        .post(
            &format!("/leave/{own}/decision"),
            json!({ "approve": true }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "nobody decides their own leave");
    let id = w
        .seed("leave", json!({ "employee": "asha@acme.com", "leaveType": "casual", "startDate": "2999-01-04", "endDate": "2999-01-04", "status": "pending" }))
        .await;
    let (s, bad) = w
        .post(
            &format!("/leave/{id}/decision"),
            json!({ "approve": false }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad["fields"]["note"], "Say why the request is declined");
    let (s, ok) = w
        .post(&format!("/leave/{id}/decision"), json!({ "approve": true }))
        .await;
    assert_eq!(s, StatusCode::OK, "{ok}");
    assert_eq!(ok["leave"]["values"]["status"], "approved");
    let (s, _) = w
        .post(&format!("/leave/{id}/decision"), json!({ "approve": true }))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);

    let year: i64 = crate::rules::today()[..4].parse().unwrap();
    let (s, a) = w
        .post("/leave/adjustments", json!({ "employeeId": asha, "leaveType": "casual", "leaveYear": year, "days": 2, "note": "Worked a holiday" }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{a}");
    let casual = a["balances"]["balances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["code"] == "casual")
        .unwrap();
    assert_eq!(casual["adjusted"], 2.0);
    w.h.drop().await;
}

#[tokio::test]
async fn bank_requests_are_approved_onto_the_record() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    let id = w
        .seed("bank-requests", json!({ "employee": "asha@acme.com", "accountName": "Asha Rao", "accountNumber": "999988887777", "ifsc": "ICIC0000001", "status": "pending" }))
        .await;
    let (s, bad) = w
        .post(
            &format!("/bank-requests/{id}/decision"),
            json!({ "approve": false }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad["fields"]["note"], "Say why the request is rejected");
    // The proof opens for owners and admins only, and who looked is kept.
    let proof = format!("/bank-requests/{id}/proof");
    let (s, _) = w.call(&w.member, Method::POST, &proof, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, none) = w.call(&w.hr, Method::POST, &proof, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{none}");
    let mut req =
        w.h.records
            .get(ORG, "bank-requests", &id)
            .await
            .unwrap()
            .unwrap();
    let url = "https://employee.dashapp.cloud/api/o/acme/files/f1";
    req.values.insert("proofUrl".into(), json!(url));
    let by = Actor::person("employee@events");
    w.h.records
        .update(ORG, "bank-requests", &id, &req.values, req.version, &by)
        .await
        .unwrap();
    let (s, seen) = w.call(&w.hr, Method::POST, &proof, None).await;
    assert_eq!((s, &seen["proofUrl"]), (StatusCode::OK, &json!(url)));
    assert!(
        seen["proofViews"].as_str().unwrap().contains("hr@acme.com"),
        "{seen}"
    );
    let (s, ok) = w
        .post(
            &format!("/bank-requests/{id}/decision"),
            json!({ "approve": true }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{ok}");
    assert_eq!(ok["request"]["values"]["status"], "approved");
    let (_, p) = w
        .call(
            &w.hr,
            Method::GET,
            &format!("/employees/{asha}/profile"),
            None,
        )
        .await;
    assert_eq!(p["employee"]["values"]["ifsc"], "ICIC0000001");
    assert_eq!(p["employee"]["values"]["bankAccountMasked"], "•••• 7777");
    assert!(
        p["history"]
            .to_string()
            .contains("Proof of a requested bank change viewed by hr@acme.com")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_payroll_run_is_held_approved_returned_and_released() {
    let w = world().await;
    w.hire("Asha Rao", "asha@acme.com", true).await;
    w.hire("Ravi Kumar", "ravi@acme.com", false).await;
    let (s, r) = w.post("/payroll/runs", json!({ "month": "2024-03" })).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let run = r["run"]["id"].as_str().unwrap().to_owned();
    let lines = r["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    let asha = lines
        .iter()
        .find(|l| l["values"]["employeeEmail"] == "asha@acme.com")
        .unwrap();
    let ravi = lines
        .iter()
        .find(|l| l["values"]["employeeEmail"] == "ravi@acme.com")
        .unwrap();
    assert_eq!(asha["values"]["gross"], 100000.0);
    assert!(
        ravi["values"]["issues"]
            .as_array()
            .unwrap()
            .contains(&json!("no-bank"))
    );
    let (asha_line, ravi_line) = (
        asha["id"].as_str().unwrap().to_owned(),
        ravi["id"].as_str().unwrap().to_owned(),
    );

    let (s, _) = w.post("/payroll/runs", json!({ "month": "2024-03" })).await;
    assert_eq!(s, StatusCode::CONFLICT, "one run a month");
    let (s, _) = w
        .post(&format!("/payroll/runs/{run}/approve"), json!({}))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "a blocking issue stops approval");

    let (s, bad) = w
        .post(&format!("/payroll/lines/{ravi_line}/hold"), json!({}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    let (s, _) = w
        .post(
            &format!("/payroll/lines/{ravi_line}/hold"),
            json!({ "reason": "No bank details yet" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, adj) = w
        .post(
            &format!("/payroll/lines/{asha_line}/adjustments"),
            json!({ "label": "Bonus", "kind": "earning", "amount": 5000 }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{adj}");
    assert_eq!(adj["line"]["values"]["gross"], 105000.0);

    let (s, a) = w
        .post(&format!("/payroll/runs/{run}/approve"), json!({}))
        .await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(a["run"]["values"]["status"], "approved");
    let (s, _) = w
        .post(&format!("/payroll/runs/{run}/return"), json!({}))
        .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "sending back needs a note"
    );
    let (s, back) = w
        .post(
            &format!("/payroll/runs/{run}/return"),
            json!({ "note": "Check the bonus" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{back}");
    assert_eq!(back["run"]["values"]["status"], "draft");
    w.post(&format!("/payroll/runs/{run}/approve"), json!({}))
        .await;
    let (s, done) = w
        .post(&format!("/payroll/runs/{run}/release"), json!({}))
        .await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(done["run"]["values"]["status"], "released");
    for l in done["lines"].as_array().unwrap() {
        let paid = l["values"]["employeeEmail"] == "asha@acme.com";
        assert_eq!(l["values"]["published"] == json!(true), paid, "{l}");
    }
    payslips_as_pdf(&w, &asha_line, &ravi_line).await;
    let (s, _) = w
        .call(&w.hr, Method::DELETE, &format!("/payroll/runs/{run}"), None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "a released run stays");
    w.h.drop().await;
}

/// The payslips of Asha (released) and Ravi (on hold) as PDF files, for HR only.
async fn payslips_as_pdf(w: &World, asha: &str, ravi: &str) {
    let on_paper = |address: &str| json!({ "values": { "payslipAddress": address, "payslipContact": "hr@acme.com" } });
    let (s, v) = w
        .call(&w.hr, Method::PUT, "/settings", Some(on_paper("पुणे")))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["fields"]["payslipAddress"].is_string(), "{v}");
    let (s, v) = w
        .call(
            &w.hr,
            Method::PUT,
            "/settings",
            Some(on_paper(&"a".repeat(401))),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (s, v) = w
        .call(
            &w.hr,
            Method::PUT,
            "/settings",
            Some(on_paper("12 Park Road\nPune")),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    for line in [asha, ravi] {
        let path = format!("/api/o/{ORG}/hr/payroll/lines/{line}/payslip");
        let res =
            w.h.raw(Method::GET, &path, Body::empty(), None, Some(&w.hr))
                .await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "application/pdf");
        let named = res.headers()[header::CONTENT_DISPOSITION].to_str().unwrap();
        assert!(named.contains("payslip-2024-03-EMP-000"), "{named}");
        let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        for said in ["(Park)", "(Pune)", "(hr@acme.com)"] {
            let found = bytes.windows(said.len()).any(|w| w == said.as_bytes());
            assert!(found, "{said}");
        }
        let (s, _) = w
            .call(
                &w.member,
                Method::GET,
                &format!("/payroll/lines/{line}/payslip"),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "not even the person's own here");
    }
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event("other", "hr@acme.com", "owner", &["hr"], 1))
        .await;
    for path in [
        format!("/api/o/other/hr/payroll/lines/{asha}/payslip"),
        format!("/api/o/{ORG}/hr/payroll/lines/nothing/payslip"),
    ] {
        let (s, v) = w.h.call(Method::GET, &path, None, Some(&w.hr)).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    }
}

/// Every stored record of `module` as raw BSON text, to check no full number is in it.
async fn stored_text(w: &World, module: &str) -> String {
    let rows: Vec<Document> =
        futures::TryStreamExt::try_collect(w.h.records.coll(module).find(doc! {}).await.unwrap())
            .await
            .unwrap();
    format!("{rows:?}")
}

async fn vault_text(w: &World) -> String {
    let rows: Vec<Document> = futures::TryStreamExt::try_collect(
        w.h.records
            .db
            .collection::<Document>(portal_engine::vault::VAULT)
            .find(doc! {})
            .await
            .unwrap(),
    )
    .await
    .unwrap();
    format!("{rows:?}")
}

#[tokio::test]
async fn bank_and_tax_ids_of_any_country_are_taken() {
    let w = world().await;
    let jo = w.hire("Jo Smith", "jo@acme.com", false).await;
    let path = format!("/employees/{jo}/bank");
    let uk = json!({ "accountName": "Jo Smith", "accountNumber": "12345678", "ifsc": "12-34-56", "pan": "qq 12 34 56 c",
        "uan": "123-45-6789", "reason": "New salary account" });
    let (s, p) = w.call(&w.hr, Method::POST, &path, Some(uk)).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let v = &p["employee"]["values"];
    assert_eq!(
        (&v["ifsc"], &v["pan"], &v["uan"]),
        (
            &json!("12-34-56"),
            &json!("QQ 12 34 56 C"),
            &json!("123-45-6789")
        )
    );
    let bad = json!({ "accountName": "Jo Smith", "accountNumber": "12345678", "ifsc": "12_34", "pan": "1", "uan": "-", "reason": "x" });
    let (s, b) = w.call(&w.hr, Method::POST, &path, Some(bad)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    for f in ["ifsc", "pan", "uan"] {
        assert!(b["fields"][f].is_string(), "{f}: {b}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn bank_numbers_are_sealed_and_revealed_only_to_owners_and_admins() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", true).await;
    let (_, p) = w
        .call(
            &w.hr,
            Method::GET,
            &format!("/employees/{asha}/profile"),
            None,
        )
        .await;
    assert_eq!(p["employee"]["values"]["bankAccountMasked"], "•••• 9012");
    assert!(p["employee"]["values"].get("bankAccountNumber").is_none());
    assert!(!stored_text(&w, "employees").await.contains("123456789012"));
    let vault = vault_text(&w).await;
    assert!(vault.contains("acme|employees|"), "{vault}");
    assert!(!vault.contains("123456789012"), "sealed, not plain");

    let reveal = format!("/employees/{asha}/bank/reveal");
    for who in [&w.member] {
        let (s, _) = w.call(who, Method::POST, &reveal, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "members cannot reveal");
    }
    let (s, r) = w.call(&w.owner, Method::POST, &reveal, None).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["accountNumber"], "123456789012");
    assert_eq!(r["ifsc"], "HDFC0001234");
    let root = sso("root@dashapp.cloud", true);
    let (s, r) = w.call(&root, Method::POST, &reveal, None).await;
    assert_eq!(s, StatusCode::OK, "platform admins: {r}");

    // Every reveal is audited: in the reveal log and in the person's history.
    let reveals =
        w.h.records
            .db
            .collection::<Document>(portal_engine::vault::REVEALS)
            .count_documents(doc! { "orgId": ORG, "record": &asha })
            .await
            .unwrap();
    assert_eq!(reveals, 2);
    let mut kind = Map::new();
    kind.insert("kind".into(), json!("bank-revealed"));
    let history =
        w.h.records
            .all(ORG, "employee-history", &kind)
            .await
            .unwrap();
    assert_eq!(history.len(), 2);
    assert!(history.iter().any(|h| {
        h.values["summary"]
            .as_str()
            .unwrap()
            .contains("olga@acme.com")
    }));

    // A changed account replaces the sealed number.
    let (s, b) = w
        .post(
            &format!("/employees/{asha}/bank"),
            json!({ "accountName": "Asha Rao", "accountNumber": "55554444", "ifsc": "SBIN0000001", "reason": "New salary account" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["employee"]["values"]["bankAccountMasked"], "•••• 4444");
    let (_, r) = w.call(&w.owner, Method::POST, &reveal, None).await;
    assert_eq!(r["accountNumber"], "55554444");

    // Someone without an account on file: nothing to reveal.
    let ravi = w.hire("Ravi Kumar", "ravi@acme.com", false).await;
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/employees/{ravi}/bank/reveal"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn bank_changes_from_the_employee_portal_are_sealed_on_arrival() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    let ev = Envelope::new(
        "employee.bank-changes.created",
        "employee",
        ORG,
        "asha@acme.com",
        0,
        json!({ "id": "bc1", "title": "asha@acme.com", "changed": [], "source": null, "values": {
            "employee": "asha@acme.com", "employeeName": "Asha Rao", "accountName": "Asha Rao",
            "accountNumber": "999988887777", "ifsc": "ICIC0000001", "status": "pending" } }),
    );
    w.h.send(ev).await;
    let req =
        w.h.records
            .find_by_source(ORG, "bank-requests", "employee.bank-changes:bc1")
            .await
            .unwrap()
            .expect("the reaction made the request");
    assert_eq!(req.values["accountNumber"], "•••• 7777");
    assert!(
        !stored_text(&w, "bank-requests")
            .await
            .contains("999988887777")
    );

    let reveal = format!("/bank-requests/{}/reveal", req.id);
    let (s, _) = w.call(&w.member, Method::POST, &reveal, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "members cannot reveal");
    let (s, r) = w.call(&w.owner, Method::POST, &reveal, None).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["accountNumber"], "999988887777");

    // Approving moves the sealed number onto the employee.
    let (s, ok) = w
        .post(
            &format!("/bank-requests/{}/decision", req.id),
            json!({ "approve": true }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{ok}");
    let (_, r) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/employees/{asha}/bank/reveal"),
            None,
        )
        .await;
    assert_eq!(r["accountNumber"], "999988887777");
    assert!(!stored_text(&w, "employees").await.contains("999988887777"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_number_the_employee_portal_sealed_opens_only_for_hr() {
    let w = world().await;
    w.hire("Asha Rao", "asha@acme.com", false).await;
    let change = |id: &str, sealed: &str| {
        Envelope::new(
            "employee.bank-changes.created",
            "employee",
            ORG,
            "asha@acme.com",
            0,
            json!({ "id": id, "title": "Asha Rao", "changed": [], "source": null, "values": {
                "employee": "asha@acme.com", "employeeName": "Asha Rao", "accountName": "Asha Rao",
                "accountNumber": "•••• 7777", "accountSealed": sealed, "ifsc": "ICIC0000001", "status": "pending" } }),
        )
    };
    let sealed = transit()
        .seal_text("999988887777", &bank_transit_place(ORG, "asha@acme.com"))
        .unwrap();
    w.h.send(change("bc1", &sealed)).await;
    let req =
        w.h.records
            .find_by_source(ORG, "bank-requests", "employee.bank-changes:bc1")
            .await
            .unwrap()
            .expect("the reaction made the request");
    assert_eq!(req.values["accountNumber"], "•••• 7777");
    let (s, r) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/bank-requests/{}/reveal", req.id),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["accountNumber"], "999988887777");

    // A number sealed for someone else does not open, and nothing is put on file.
    let other = transit()
        .seal_text("111122223333", &bank_transit_place(ORG, "ravi@acme.com"))
        .unwrap();
    let hr = test_hr();
    let moved = change("bc1", &other);
    assert!(
        crate::bank::on_change(&w.h.records, &hr.sealer, &hr.transit, &moved)
            .await
            .is_err()
    );
    let on_file = crate::bank::number(&w.h.records, &hr.sealer, ORG, "bank-requests", &req.id)
        .await
        .unwrap();
    assert_eq!(on_file.as_deref(), Some("999988887777"));
    w.h.drop().await;
}

#[tokio::test]
async fn plain_numbers_from_before_sealing_are_sealed_at_start() {
    let w = world().await;
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    let req = w
        .seed("bank-requests", json!({ "employee": "asha@acme.com", "accountName": "Asha Rao", "accountNumber": "111122223333", "ifsc": "ICIC0000001", "status": "pending" }))
        .await;
    w.h.records
        .coll("employees")
        .update_one(
            doc! { "_id": &asha },
            doc! { "$set": { "values.bankAccountNumber": "444455556666" } },
        )
        .await
        .unwrap();
    let hr = test_hr();
    assert_eq!(
        crate::bank::migrate(&w.h.records, &hr.sealer)
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        crate::bank::migrate(&w.h.records, &hr.sealer)
            .await
            .unwrap(),
        0,
        "only once"
    );
    let emp =
        w.h.records
            .get(ORG, "employees", &asha)
            .await
            .unwrap()
            .unwrap();
    assert!(emp.values.get("bankAccountNumber").is_none());
    assert_eq!(emp.values["bankAccountMasked"], "•••• 6666");
    let r =
        w.h.records
            .get(ORG, "bank-requests", &req)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(r.values["accountNumber"], "•••• 3333");
    let (_, shown) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/employees/{asha}/bank/reveal"),
            None,
        )
        .await;
    assert_eq!(shown["accountNumber"], "444455556666");
    let (_, shown) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/bank-requests/{req}/reveal"),
            None,
        )
        .await;
    assert_eq!(shown["accountNumber"], "111122223333");
    w.h.drop().await;
}

#[tokio::test]
async fn hr_people_do_not_decide_about_themselves_when_someone_else_can() {
    let w = world().await;
    let me = w.hire("Hema Das", "hr@acme.com", true).await;
    let bank = json!({ "accountName": "Hema Das", "accountNumber": "111122223333", "ifsc": "HDFC0001234", "reason": "New account" });
    let pay = json!({ "effectiveFrom": "2026-01-01", "reason": "revision", "currency": "INR",
        "lines": [{ "label": "Basic", "kind": "earning", "amount": 900000 }] });
    let (_, run) = w.post("/payroll/runs", json!({ "month": "2024-03" })).await;
    let line = run["lines"][0]["id"].as_str().unwrap().to_owned();
    let request = w
        .seed("bank-requests", json!({ "employee": "hr@acme.com", "accountName": "Hema Das", "accountNumber": "111122223333", "ifsc": "HDFC0001234", "status": "pending" }))
        .await;
    for (path, body) in [
        (format!("/employees/{me}/bank"), bank.clone()),
        (format!("/employees/{me}/compensation"), pay.clone()),
        (
            format!("/payroll/lines/{line}/adjustments"),
            json!({ "label": "Bonus", "kind": "earning", "amount": 5000 }),
        ),
        (
            format!("/payroll/lines/{line}/hold"),
            json!({ "reason": "Later" }),
        ),
        (
            format!("/bank-requests/{request}/decision"),
            json!({ "approve": true }),
        ),
    ] {
        let (s, e) = w.post(&path, body.clone()).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}: {e}");
        assert!(
            e["error"]
                .as_str()
                .unwrap()
                .contains("Another owner or admin"),
            "{e}"
        );
        // Someone else in charge may.
        let (s, e) = w.call(&w.owner, Method::POST, &path, Some(body)).await;
        assert!(s.is_success(), "{path}: {s} {e}");
    }
    // In a one-person business there is nobody else to ask.
    w.h.send(member_event(ORG, "olga@acme.com", "member", &["hr"], 2))
        .await;
    let (s, e) = w.post(&format!("/employees/{me}/bank"), bank).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    w.h.drop().await;
}
