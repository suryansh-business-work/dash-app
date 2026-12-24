//! What leaves the HR desk for its people, end to end: payslips and messages by email, codes that confirm an address,
//! accounts asked of Admin, papers of Legal, letters and the reports (see `tests.rs` for the world).

use crate::desk_tests::assert_private;
use crate::tests::{ORG, World, world, world_with};
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::testing::{member_event, org_event};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const MADE: StatusCode = StatusCode::CREATED;
const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const NOT_FOUND: StatusCode = StatusCode::NOT_FOUND;
const ASHA: &str = "asha@acme.com";
const RAVI: &str = "ravi@acme.com";
const MAILS: &str = "hr.mails.created";
const ASKED: &str = "hr.approval-requests.asked";

impl World {
    /// All that the last event of a kind says, with its id.
    async fn event(&self, kind: &str) -> Value {
        let outbox = self.h.records.db.collection::<Document>(OUTBOX);
        let last = outbox
            .find_one(doc! { "routingKey": kind })
            .sort(doc! { "createdAt": -1, "_id": -1 });
        let body = last.await.unwrap().expect("an event");
        let e: Value = serde_json::from_str(body.get_str("body").unwrap()).unwrap();
        e["data"].clone()
    }

    /// The last email to someone.
    async fn mail_to(&self, email: &str) -> Value {
        let all = self.h.told(MAILS).await;
        all.into_iter().rfind(|v| v["email"] == email).unwrap()
    }

    /// Another portal tells that a record of its own changed.
    async fn hear(&self, kind: &str, data: Value) {
        self.hear_in(ORG, kind, data).await;
    }

    async fn hear_in(&self, org: &str, kind: &str, data: Value) {
        let source = kind.split('.').next().unwrap();
        let ev = Envelope::new(kind, source, org, "someone@acme.com", 0, data);
        self.h.send(ev).await;
    }

    async fn bytes(&self, path: &str, cookie: Option<&str>) -> (StatusCode, Vec<u8>) {
        let sent = self.h.raw(Method::GET, path, Body::empty(), None, cookie);
        let r = sent.await;
        let status = r.status();
        let bytes = to_bytes(r.into_body(), 10_000_000).await.unwrap();
        (status, bytes.to_vec())
    }

    async fn released(&self, month: &str) -> String {
        let run = self.run_month(month).await;
        let id = run["run"]["id"].as_str().unwrap().to_owned();
        for step in ["approve", "release"] {
            let path = format!("/payroll/runs/{id}/{step}");
            let (s, v) = self.post(&path, json!({})).await;
            assert_eq!(s, OK, "{v}");
        }
        id
    }

    async fn delete(&self, path: &str) -> (StatusCode, Value) {
        self.call(&self.hr, Method::DELETE, path, None).await
    }
}

/// The path of the file that an email attaches.
fn file_of(mail: &Value) -> &str {
    let at = mail["attachments"].as_str().unwrap();
    &at[at.find("/api/mail-files/").unwrap()..]
}

#[tokio::test]
async fn payslips_go_out_by_email_once_each_with_a_private_file() {
    let w = world_with(true).await;
    w.hire("Asha Rao", ASHA, true).await;
    w.hire("Ravi Kumar", RAVI, true).await;
    let draft = w.run_month("2024-02").await;
    let path = format!(
        "/payroll/runs/{}/payslips/email",
        draft["run"]["id"].as_str().unwrap()
    );
    let early = w.post(&path, json!({})).await.0;
    assert_eq!(early, CONFLICT, "a draft has no payslips");

    let run = w.released("2024-03").await;
    let none = w.h.told(MAILS).await.is_empty();
    assert!(none, "the organization did not ask for it");
    let path = format!("/payroll/runs/{run}/payslips/email");
    let (s, v) = w.post(&path, json!({})).await;
    assert_eq!((s, &v["queued"]), (OK, &json!(2)), "{v}");
    let mail = w.mail_to(RAVI).await;
    assert_eq!(mail["secret"], true);
    assert_eq!(mail["subject"], "Your payslip for March 2024");
    let (s, pdf) = w.bytes(file_of(&mail), None).await;
    assert!(s == OK && pdf.starts_with(b"%PDF-"));
    let other = w.bytes("/api/mail-files/other", None).await.0;
    assert_eq!(other, NOT_FOUND);

    let (_, v) = w.post(&path, json!({})).await;
    assert_eq!(v["queued"], 0);
    let left = json!({ "name": "Asha Rao", "why": "Already sent" });
    assert_eq!(v["skipped"][0], left);

    // The mail service could not send Ravi's: only his goes out again.
    let his = async || {
        let all = w.get("/mails").await["items"].as_array().unwrap().clone();
        all.into_iter().find(|m| m["to"] == RAVI).unwrap()
    };
    let became = |id: &Value, status: &str| {
        json!({ "source": format!("hr.mails:{}", id.as_str().unwrap()),
        "values": { "status": status, "error": "Mailbox full" } })
    };
    let failed = became(&his().await["id"], "failed");
    let told = "communications.messages.updated";
    w.hear_in("other", told, failed.clone()).await;
    assert_eq!(his().await["status"], "queued", "not their email");
    w.hear(told, failed).await;
    let state = w.get(&path).await;
    let lines = state["lines"].as_object().unwrap();
    let of = |email: &str| lines.values().find(|x| x["to"] == email).unwrap();
    assert_eq!(of(ASHA)["status"], "queued");
    assert_eq!(of(RAVI)["error"], "Mailbox full");
    let (_, v) = w.post(&path, json!({})).await;
    assert_eq!(v["queued"], 1);
    w.hear(told, became(&his().await["id"], "delivered")).await;
    assert_eq!(his().await["status"], "sent");
    let nobody = json!({ "again": true, "lines": [] });
    assert_eq!(w.post(&path, nobody).await.1["queued"], 0);

    // With the setting on, a release sends them by itself.
    w.settings(json!({ "emailPayslips": true })).await;
    let before = w.h.told(MAILS).await.len();
    w.released("2024-04").await;
    assert_eq!(w.h.told(MAILS).await.len(), before + 2);
    w.h.drop().await;
}

#[tokio::test]
async fn hr_writes_an_email_to_people() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    let cases = [
        (json!([asha]), " ", "Hi", "subject"),
        (json!([asha]), "Hi", "", "message"),
        (json!([]), "Hi", "Hi", "employees"),
        (json!(["gone"]), "Hi", "Hi", "employees"),
    ];
    let cases = cases.map(|(to, subject, message, field)| {
        let body = json!({ "employees": to, "subject": subject, "message": message });
        (body, field)
    });
    w.wrong("/mails", cases.into()).await;
    let mut body = json!({ "employees": [asha], "subject": "News of {{organization}}",
        "message": "Hello {{name}},\n\n<b>Welcome</b>" });
    let (s, v) = w.post("/mails", body.clone()).await;
    assert_eq!((s, &v["queued"]), (MADE, &json!(1)), "{v}");
    let mail = w.mail_to(ASHA).await;
    assert_eq!(mail["subject"], "News of Acme");
    assert_eq!(
        mail["body"],
        "<p>Hello Asha Rao,</p><p>&lt;b&gt;Welcome&lt;/b&gt;</p>"
    );
    body["personal"] = json!(true);
    let (_, v) = w.post("/mails", body).await;
    assert_eq!(v["skipped"][0]["why"], "No personal email on record");
    let all = w.get(&format!("/mails?employee={asha}")).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 1);
    let text = all["items"][0]["text"].as_str().unwrap();
    assert!(text.contains("Welcome"));
    assert_eq!(w.get("/mails?employee=other").await["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn an_address_is_confirmed_with_a_code() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    let at = |which: &str, what: &str| format!("/employees/{asha}/emails/{which}/{what}");
    let sent = async |which: &str| w.post(&at(which, "code"), json!({})).await;
    assert_eq!(sent("personal").await.0, CONFLICT);
    assert_eq!(sent("home").await.0, NOT_FOUND);
    let (s, v) = sent("work").await;
    assert_eq!((s, &v["work"]["waiting"]), (OK, &json!(true)), "{v}");
    // The right code of the last email, and one that is not.
    let codes = async |email: &str| {
        let mail = w.mail_to(email).await;
        let body = mail["body"].as_str().unwrap();
        let at = body.find("Your code is ").unwrap() + 13;
        let right = body[at..at + 6].to_owned();
        let not = if right == "000000" {
            "000001"
        } else {
            "000000"
        };
        (json!({ "code": right }), json!({ "code": not }), right)
    };
    let check = at("work", "verify");
    let (_, not, right) = codes(ASHA).await;
    let short = json!({ "code": "12" });
    w.wrong(&check, vec![(short, "code"), (not, "code")]).await;
    let spaced = json!({ "code": format!("{} {}", &right[..3], &right[3..]) });
    let (s, v) = w.post(&check, spaced.clone()).await;
    assert_eq!((s, &v["work"]["verified"]), (OK, &json!(true)), "{v}");
    w.wrong(&check, vec![(spaced, "code")]).await;
    let profile = async || w.get(&format!("/employees/{asha}/profile")).await;
    let p = profile().await;
    assert_eq!(p["emails"]["work"]["verified"], true);
    assert_eq!(p["history"][0]["values"]["kind"], "email-verified");

    // Five wrong codes close it, also for the right one; five codes an hour are enough.
    sent("work").await;
    let (right, not, _) = codes(ASHA).await;
    w.wrong(&check, vec![(not, "code"); 5]).await;
    w.wrong(&check, vec![(right, "code")]).await;
    for _ in 0..3 {
        assert_eq!(sent("work").await.0, OK);
    }
    assert_eq!(sent("work").await.0, StatusCode::TOO_MANY_REQUESTS);

    // The stamp belongs to the address: with another one on the record it is gone.
    let personal = async |email: &str| {
        let body = json!({ "name": "Asha Rao", "personalEmail": email });
        let path = format!("/employees/{asha}/personal");
        assert_eq!(w.post(&path, body).await.0, OK);
    };
    personal("asha@home.com").await;
    sent("personal").await;
    let (right, ..) = codes("asha@home.com").await;
    let (_, v) = w.post(&at("personal", "verify"), right).await;
    assert_eq!(v["personal"]["verified"], true, "{v}");
    personal("rao@home.com").await;
    assert_eq!(profile().await["emails"]["personal"]["verified"], false);
    w.h.drop().await;
}

#[tokio::test]
async fn admin_is_asked_for_accounts_when_people_come_and_go() {
    let w = world_with(true).await;
    let mut body = json!({ "name": "Ravi Kumar", "email": RAVI, "jobTitle": "Engineer", "employmentType": "full-time",
        "joinDate": "2024-01-01", "account": { "role": "member", "portals": ["employee"] } });
    let (s, v) = w.post("/hire", body.clone()).await;
    assert_eq!((s, &v["access"]["asked"]), (MADE, &json!(true)), "{v}");
    let ravi = v["employee"]["id"].as_str().unwrap().to_owned();
    let asked = w.event(ASKED).await;
    assert_eq!(asked["type"], "access");
    assert_eq!(asked["dueDate"], "2024-01-01");
    let wish = json!({ "action": "invite", "email": RAVI, "name": "Ravi Kumar", "role": "member", "portals": ["employee"] });
    assert_eq!(asked["access"], wish);
    // The hire stands when the request cannot be made.
    body["email"] = json!("meera@acme.com");
    body["account"]["portals"] = json!(["nowhere"]);
    let (s, v) = w.post("/hire", body).await;
    let why = json!({ "asked": false, "why": "Choose portals from the list" });
    assert_eq!((s, &v["access"]), (MADE, &why));

    let path = format!("/employees/{ravi}/access");
    let twice = w.post(&path, wish).await.0;
    assert_eq!(twice, CONFLICT, "one request at a time");
    let cases = ["remove", "x"].map(|a| (json!({ "action": a }), "action"));
    w.wrong(&path, cases.into()).await;
    let answer = json!({ "source": format!("hr:{}", asked["ref"].as_str().unwrap()),
        "values": { "status": "denied", "reviewNotes": "No seat left", "reviewedBy": "olga@acme.com" } });
    let told = "admin.approvals.updated";
    w.hear_in("other", told, answer.clone()).await;
    assert_eq!(w.get(&path).await["requests"][0]["status"], "asked");
    w.hear(told, answer).await;
    let v = w.get(&path).await;
    assert_eq!(v["member"], Value::Null);
    assert_eq!(v["requests"][0]["status"], "declined");
    assert_eq!(v["requests"][0]["answer"], "No seat left");

    // They leave: the account goes on the last day, unless the exit is cancelled.
    let member = member_event(ORG, RAVI, "member", &["employee"], 1);
    w.h.send(member).await;
    let mut exit = json!({ "exitType": "resignation", "exitDate": "2999-01-31", "eligibleForRehire": true,
        "removeAccess": true });
    let leave = format!("/employees/{ravi}/exit");
    let (_, v) = w.post(&leave, exit.clone()).await;
    assert_eq!(v["access"]["asked"], true, "{v}");
    let asked = w.event(ASKED).await;
    assert_eq!(asked["access"]["action"], "remove");
    assert_eq!(asked["dueDate"], "2999-01-31");
    let stay = json!({ "reason": "They stay" });
    w.post(&format!("{leave}/cancel"), stay).await;
    let closed = w.event("hr.approval-requests.closed").await;
    assert_eq!(closed["ref"], asked["ref"]);
    assert_eq!(w.get(&path).await["requests"][0]["status"], "closed");
    assert_eq!(w.delete(&path).await.0, CONFLICT);

    // The same when an exit is approved stage by stage.
    let case = json!({ "employeeId": ravi, "resignedOn": "2024-05-01", "exitType": "resignation" });
    let (_, case) = w.post("/exits", case).await;
    let stage = format!("/exits/{}/stage", case["id"].as_str().unwrap());
    let approve = json!({ "stage": "approved", "exitDate": "2999-01-31", "eligibleForRehire": true, "removeAccess": true });
    let (_, v) = w.post(&stage, approve).await;
    assert_eq!(
        (&v["stage"], &v["access"]["asked"]),
        (&json!("approved"), &json!(true)),
        "{v}"
    );
    let stay = json!({ "stage": "withdrawn", "note": "They stay after all" });
    let (_, v) = w.post(&stage, stay).await;
    assert_eq!(v["stage"], "withdrawn", "{v}");
    assert_eq!(w.get(&path).await["requests"][0]["status"], "closed");

    // Gone and back with an account that was never taken away: nothing to ask.
    exit["exitDate"] = json!("2024-06-30");
    exit["removeAccess"] = json!(false);
    w.post(&leave, exit).await;
    let help = w.post(&format!("{path}/mail"), json!({})).await.0;
    assert_eq!(help, CONFLICT, "they left");
    let back = json!({ "joinDate": "2024-08-01", "reason": "Back again", "restoreAccess": true });
    let again = format!("/employees/{ravi}/rehire");
    let (s, v) = w.post(&again, back).await;
    assert_eq!((s, &v["access"]), (OK, &Value::Null), "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn what_became_of_an_approved_change_is_shown_and_a_plan_can_be_dropped() {
    let w = world_with(true).await;
    let ravi = w.hire("Ravi Kumar", RAVI, false).await;
    let member = member_event(ORG, RAVI, "member", &["employee"], 1);
    w.h.send(member).await;
    let path = format!("/employees/{ravi}/access");
    let leave = format!("/employees/{ravi}/exit");
    let told = async |org: &str, id: &str, access: &str, why: &str| {
        let values = json!({ "status": "approved", "reviewedBy": "olga@acme.com", "accessStatus": access,
            "accessAnswer": why });
        let data = json!({ "source": format!("hr:{id}"), "values": values });
        w.hear_in(org, "admin.approvals.updated", data).await;
    };
    let first = async || w.get(&path).await["requests"][0].clone();
    let open = async || w.event(ASKED).await["ref"].as_str().unwrap().to_owned();
    let closed = async || w.event("hr.approval-requests.closed").await["ref"].clone();
    let exit = |day: &str| json!({ "exitType": "resignation", "exitDate": day, "eligibleForRehire": true, "removeAccess": true });

    w.post(&leave, exit("2999-01-31")).await;
    let old = open().await;
    told(ORG, &old, "planned", "").await;
    let v = first().await;
    let seen = (&v["status"], &v["accessStatus"], &v["due"]);
    let want = [json!("approved"), json!("planned"), json!("2999-01-31")];
    assert_eq!(seen, (&want[0], &want[1], &want[2]));

    // Another last day: the approved removal must not happen on the old one.
    w.post(&leave, exit("2999-02-28")).await;
    assert_eq!(closed().await, old.as_str());
    let new = open().await;
    assert_ne!(new, old);
    told(ORG, &new, "planned", "").await;
    let stay = json!({ "reason": "They stay" });
    w.post(&format!("{leave}/cancel"), stay).await;
    assert_eq!(closed().await, new.as_str());
    let v = w.get(&path).await;
    let states = v["requests"].as_array().unwrap().iter();
    assert!(states.map(|r| &r["status"]).all(|s| s == "closed"), "{v}");
    assert_eq!(w.delete(&path).await.0, CONFLICT);

    // A change that went wrong after the approval says why, in its own organization only.
    let wish = json!({ "action": "access", "role": "member", "portals": ["employee", "crm"] });
    w.post(&path, wish.clone()).await;
    let id = open().await;
    told(ORG, &id, "asked", "").await;
    told("other", &id, "done", "").await;
    assert_eq!(first().await["accessStatus"], "asked");
    let one = format!("{path}?request={id}");
    assert_eq!(w.delete(&one).await.0, CONFLICT, "it is on its way");
    told(ORG, &id, "refused", "The plan is full").await;
    let v = first().await;
    assert_eq!(v["accessStatus"], "refused");
    assert_eq!(v["accessAnswer"], "The plan is full");
    let (s, _) = w.post(&path, wish).await;
    assert_eq!(s, OK, "it can be asked again");
    let one = format!("{path}?request={}", open().await);
    assert_eq!(w.delete(&one).await.0, OK);
    w.h.drop().await;
}

#[tokio::test]
async fn a_blocked_person_is_restored_and_a_removed_one_invited_again() {
    let w = world_with(true).await;
    let ravi = w.hire("Ravi Kumar", RAVI, false).await;
    let path = format!("/employees/{ravi}/access");
    let profile = async |org: &str, kind: &str, status: &str| {
        let values = json!({ "email": RAVI, "status": status, "heldRole": "member", "heldPortals": ["crm", "gone"] });
        let data = json!({ "id": "m1", "title": RAVI, "values": values });
        w.hear_in(org, &format!("admin.member-profiles.{kind}"), data)
            .await;
    };
    let restore = json!({ "action": "restore" });
    let invite = json!({ "action": "invite", "role": "member", "portals": ["crm"] });
    let wrong = async |body: &Value| w.wrong(&path, vec![(body.clone(), "action")]).await;
    profile("other", "created", "suspended").await;
    assert_eq!(w.get(&path).await["blocked"], false);
    wrong(&restore).await;

    profile(ORG, "created", "suspended").await;
    assert_eq!(w.get(&path).await["blocked"], true);
    wrong(&invite).await;
    wrong(&json!({ "action": "suspend" })).await;
    let mail = w.post(&format!("{path}/mail"), json!({})).await.0;
    assert_eq!(mail, CONFLICT);
    let (s, v) = w.post(&path, restore.clone()).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(w.event(ASKED).await["access"]["action"], "restore");
    w.delete(&path).await;

    // They leave and come back: blocked people get their account back, removed ones a new one like the old.
    for (year, status, action, portals) in [
        (2024, "suspended", "restore", json!([])),
        (2025, "left", "invite", json!(["crm"])),
    ] {
        profile(ORG, "updated", status).await;
        let exit = json!({ "exitType": "resignation", "exitDate": format!("{year}-06-30"), "eligibleForRehire": true });
        w.post(&format!("/employees/{ravi}/exit"), exit).await;
        let back = json!({ "joinDate": format!("{year}-08-01"), "reason": "Back again", "restoreAccess": true });
        let again = format!("/employees/{ravi}/rehire");
        let (_, v) = w.post(&again, back).await;
        assert_eq!(v["access"]["asked"], true, "{status}: {v}");
        let wish = w.event(ASKED).await["access"].clone();
        assert_eq!(
            (&wish["action"], &wish["portals"]),
            (&json!(action), &portals)
        );
        w.delete(&path).await;
    }

    // In again: nothing is remembered.
    let member = member_event(ORG, RAVI, "member", &["crm"], 1);
    w.h.send(member).await;
    profile(ORG, "updated", "active").await;
    assert_eq!(w.get(&path).await["blocked"], false);
    wrong(&restore).await;
    w.h.drop().await;
}

#[tokio::test]
async fn someone_without_an_account_gets_back_what_it_opened() {
    let w = world_with(true).await;
    let body = json!({ "name": "Ravi Kumar", "email": RAVI, "jobTitle": "Engineer", "employmentType": "full-time",
        "joinDate": "2024-01-01", "account": { "role": "admin", "portals": ["crm"] } });
    let (_, v) = w.post("/hire", body).await;
    let ravi = v["employee"]["id"].as_str().unwrap().to_owned();
    let answer = json!({ "source": format!("hr:{}", w.event(ASKED).await["ref"].as_str().unwrap()),
        "values": { "status": "approved" } });
    w.hear("admin.approvals.updated", answer).await;
    let exit =
        json!({ "exitType": "resignation", "exitDate": "2024-06-30", "eligibleForRehire": true });
    w.post(&format!("/employees/{ravi}/exit"), exit).await;
    let back = json!({ "joinDate": "2024-08-01", "reason": "Back again", "restoreAccess": true });
    w.post(&format!("/employees/{ravi}/rehire"), back).await;
    let wish = w.event(ASKED).await["access"].clone();
    assert_eq!(wish["action"], "invite");
    assert_eq!(
        (&wish["role"], &wish["portals"]),
        (&json!("admin"), &json!(["crm"]))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn sign_in_help_is_emailed_without_a_password() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    let ravi = w.hire("Ravi Kumar", RAVI, false).await;
    let help = async |id: &str| {
        w.post(&format!("/employees/{id}/access/mail"), json!({}))
            .await
    };
    assert_eq!(help(&ravi).await.0, CONFLICT, "no account yet");
    for _ in 0..5 {
        let (s, v) = help(&asha).await;
        assert_eq!((s, &v["to"]), (OK, &json!(ASHA)), "{v}");
    }
    let mail = w.mail_to(ASHA).await;
    assert!(mail["body"].as_str().unwrap().contains("/forgot-password"));
    assert_eq!(mail["category"], "authentication");
    assert_eq!(mail["secret"], true);
    assert_eq!(help(&asha).await.0, StatusCode::TOO_MANY_REQUESTS);

    let offer = w.get("/access").await;
    let free = offer["members"].as_array().unwrap().iter();
    let mut free: Vec<&str> = free.map(|m| m["email"].as_str().unwrap()).collect();
    free.sort_unstable();
    assert_eq!(free, ["hr@acme.com", "olga@acme.com"], "nobody's record");
    assert_eq!(offer["usual"], json!(["employee"]));
    w.h.drop().await;
}

#[tokio::test]
async fn papers_of_legal_are_handed_out_and_followed() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    let ravi = w.hire("Ravi Kumar", RAVI, false).await;
    for (org, kind, id, title, status) in [
        (
            ORG,
            "policies.created",
            "p1",
            "Code of conduct",
            "published",
        ),
        (ORG, "contracts.created", "c1", "Contract", "draft"),
        (ORG, "contracts.updated", "c1", "Contract", "terminated"),
        (ORG, "documents.created", "d1", "Handbook", ""),
        (ORG, "documents.deleted", "d1", "Handbook", ""),
        ("other", "policies.created", "p9", "Theirs", "published"),
    ] {
        let data = json!({ "id": id, "title": title, "values": { "status": status } });
        w.hear_in(org, &format!("legal.{kind}"), data).await;
    }
    let one = json!([{ "id": "p1", "kind": "policy", "title": "Code of conduct" }]);
    assert_eq!(w.get("/legal").await["papers"], one);
    // Groups of Legal come with the papers that are still in use.
    for (id, name, papers) in [
        ("g1", "Joining papers", json!(["c1", "p1"])),
        ("g2", "Old papers", json!(["c1"])),
        ("g3", "Gone", json!(["p1"])),
    ] {
        let data = json!({ "id": id, "title": name, "values": { "papers": papers } });
        w.hear_in(ORG, "legal.paper-groups.created", data).await;
    }
    let gone = json!({ "id": "g3", "title": "Gone", "values": {} });
    w.hear_in(ORG, "legal.paper-groups.deleted", gone).await;
    assert_eq!(
        w.get("/legal").await["groups"],
        json!([{ "id": "g1", "name": "Joining papers", "papers": ["p1"] }])
    );

    let cases = vec![
        (json!({ "papers": ["p1"] }), "employees"),
        (json!({ "employees": [asha] }), "papers"),
    ];
    w.wrong("/legal", cases).await;
    let ended = json!({ "employees": [asha], "papers": ["c1"] });
    assert_eq!(w.post("/legal", ended).await.0, CONFLICT);
    let both = json!({ "employees": [asha, ravi], "papers": ["p1"], "message": "Please sign" });
    let (s, v) = w.post("/legal", both.clone()).await;
    assert_eq!((s, v), (MADE, json!({ "asked": 2, "waiting": 0 })));
    let told = w.h.told("hr.legal-assignments.created").await;
    assert_eq!(told.len(), 2);
    for t in &told {
        assert_eq!(
            (&t["paper"], &t["kind"], &t["message"]),
            (&json!("p1"), &json!("policy"), &json!("Please sign"))
        );
    }
    let again = w.post("/legal", both.clone()).await.1;
    assert_eq!(again, json!({ "asked": 0, "waiting": 2 }));

    let request = |status: &str| {
        json!({ "id": "s1", "title": "Code of conduct", "values": { "kind": "policy", "policy": "p1",
        "signerEmail": "Asha@acme.com", "status": status, "closedAt": "2026-01-02", "declineReason": "Too long" } })
    };
    let hers = async || w.get(&format!("/employees/{asha}/legal")).await["asked"].clone();
    for status in ["sent", "declined"] {
        w.hear("legal.signature-requests.updated", request(status))
            .await;
        let asked = hers().await;
        assert_eq!(asked.as_array().unwrap().len(), 1);
        assert_eq!(asked[0]["status"], status);
    }
    assert_eq!(hers().await[0]["reason"], "Too long");
    let again = w.post("/legal", both).await.1;
    assert_eq!(again["asked"], 1, "a refusal can be asked again");
    // A request that Legal made itself is there too, and Ravi's is not touched by any of this.
    let mut own = request("signed");
    own["id"] = json!("s2");
    own["values"]["policy"] = json!("p7");
    w.hear("legal.signature-requests.created", own.clone())
        .await;
    assert_eq!(hers().await.as_array().unwrap().len(), 3);
    w.hear("legal.signature-requests.deleted", own).await;
    let gone = hers().await;
    let gone = gone.as_array().unwrap().iter();
    assert_eq!(gone.filter(|a| a["status"] == "cancelled").count(), 1);
    let his = w.get(&format!("/employees/{ravi}/legal")).await;
    assert_eq!(his["asked"][0]["status"], "asked");
    w.h.drop().await;
}

#[tokio::test]
async fn a_paper_is_given_only_to_read_and_taken_back() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    for (kind, id) in [("policies", "p1"), ("contracts", "c1")] {
        let paper = json!({ "id": id, "title": id, "values": {} });
        w.hear(&format!("legal.{kind}.created"), paper).await;
    }
    let give = |papers: Value| json!({ "employees": [asha], "papers": papers, "readOnly": true });
    w.wrong("/legal", vec![(give(json!(["p1", "c1"])), "papers")])
        .await;
    let (s, v) = w.post("/legal", give(json!(["c1"]))).await;
    assert_eq!((s, &v["asked"]), (MADE, &json!(1)));
    let sent = w.event("hr.legal-assignments.created").await;
    assert_eq!(sent["values"]["readOnly"], true);
    let id = sent["id"].as_str().unwrap().to_owned();
    let data = json!({ "id": "s1", "title": "c1", "source": format!("hr.legal-assignments:{id}"), "values": {
        "kind": "contract", "contract": "c1", "signerEmail": ASHA, "status": "to-read" } });
    w.hear("legal.signature-requests.created", data).await;
    let hers = async || w.get(&format!("/employees/{asha}/legal")).await["asked"].clone();
    let v = hers().await;
    assert_eq!(
        (&v[0]["status"], &v[0]["readOnly"]),
        (&json!("to-read"), &json!(true))
    );
    assert_eq!(w.post("/legal", give(json!(["c1"]))).await.1["waiting"], 1);
    // Asking for a signature is another matter.
    let sign = json!({ "employees": [asha], "papers": ["c1"] });
    assert_eq!(w.post("/legal", sign).await.1["asked"], 1);
    let back = format!("/legal/{id}/withdraw");
    assert_eq!(w.post(&back, json!({})).await.0, OK);
    let v = hers().await;
    let v = v
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id.as_str());
    assert_eq!(v.unwrap()["status"], "cancelled");
    w.h.drop().await;
}

#[tokio::test]
async fn a_paper_is_taken_back_until_it_is_answered() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    let paper = json!({ "id": "p1", "title": "Code of conduct", "values": {} });
    w.hear("legal.policies.created", paper).await;
    let want = json!({ "employees": [asha], "papers": ["p1"] });
    let ask = async || {
        w.post("/legal", want.clone()).await;
        w.event("hr.legal-assignments.created").await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let legal = async |id: &str, source: Option<&str>, status: &str| {
        let source = source.map(|s| format!("hr.legal-assignments:{s}"));
        let data = json!({ "id": id, "title": "Code of conduct", "source": source, "values": { "kind": "policy",
            "policy": "p1", "signerEmail": ASHA, "status": status } });
        w.hear("legal.signature-requests.updated", data).await;
    };
    let hers = async || w.get(&format!("/employees/{asha}/legal")).await["asked"].clone();
    let back = async |id: &str| w.post(&format!("/legal/{id}/withdraw"), json!({})).await;

    let first = ask().await;
    let theirs = format!("/api/o/other/hr/legal/{first}/withdraw");
    w.h.send(org_event("other", 1, "Other")).await;
    let owner = member_event("other", "hr@acme.com", "owner", &["hr"], 1);
    w.h.send(owner).await;
    let post = Method::POST;
    let (s, _) = w.h.call(post.clone(), &theirs, None, Some(&w.hr)).await;
    assert_eq!(s, NOT_FOUND);
    let path = format!("/legal/{first}/withdraw");
    let (s, _) = w.call(&w.member, post, &path, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(back("none").await.0, NOT_FOUND);

    assert_eq!(back(&first).await.0, OK);
    let told = w.event("hr.legal-assignments.updated").await;
    assert_eq!(told["id"], first.as_str());
    assert_eq!(told["values"]["status"], "cancelled");
    let v = hers().await;
    assert_eq!(
        (&v[0]["status"], &v[0]["ours"]),
        (&json!("cancelled"), &json!(true))
    );
    assert_eq!(back(&first).await.0, CONFLICT, "once");
    // Legal had sent it just before: the news that crosses ours belongs to the same request.
    legal("s1", Some(&first), "sent").await;
    legal("s1", Some(&first), "cancelled").await;
    let v = hers().await;
    assert_eq!(
        (v.as_array().unwrap().len(), &v[0]["status"]),
        (1, &json!("cancelled"))
    );

    let second = ask().await;
    legal("s2", Some(&second), "signed").await;
    assert_eq!(back(&second).await.0, CONFLICT, "it is signed");
    legal("s3", None, "sent").await;
    let v = hers().await;
    let own = v.as_array().unwrap().iter().find(|a| a["id"] == "s3");
    assert_eq!(own.unwrap()["ours"], false);
    assert_eq!(back("s3").await.0, CONFLICT, "Legal asked for it");

    // She accepts the policy on the Employee portal; Legal's older news does not open it again.
    let yes = json!({ "id": "a1", "title": "Code of conduct", "values": { "employee": ASHA, "policy": "p1",
        "acceptedAt": "2026-12-01T10:00:00Z" } });
    w.hear("employee.policy-acceptances.created", yes).await;
    legal("s3", None, "opened").await;
    let v = hers().await;
    let own = v.as_array().unwrap().iter().find(|a| a["id"] == "s3");
    assert_eq!(own.unwrap()["status"], "signed");
    assert_eq!(v.as_array().unwrap().len(), 3);
    w.settings(json!({ "staffPolicies": ["security"] })).await;
    let set = w.get("/settings").await;
    assert_eq!(set["settings"]["values"]["staffPolicies"][0], "security");
    w.h.drop().await;
}

#[tokio::test]
async fn letters_are_made_from_the_organizations_templates() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, false).await;
    let all = w.get("/letters").await;
    assert_eq!(all["templates"].as_array().unwrap().len(), 3);
    let body = json!({ "version": 0, "name": "Raise", "kind": "letter", "title": "Your new pay",
        "text": "# Dear {{firstName}}\n\nYou now earn {{salaryMonthly}} until {{exitDate}}.\n- {{organization}}" });
    let (s, v) = w.post("/letter-templates", body.clone()).await;
    assert_eq!(s, MADE, "{v}");
    let id = v["id"].as_str().unwrap().to_owned();
    let (s, _) = w.post("/letter-templates", body.clone()).await;
    assert_eq!(s, CONFLICT, "changed meanwhile");
    let cases = [
        ("name", "RAISE"),
        ("kind", "x"),
        ("title", ""),
        ("text", "{{pan}}"),
    ];
    let cases = cases.map(|(key, value)| {
        let mut b = body.clone();
        b["version"] = Value::Null;
        b[key] = json!(value);
        (b, key)
    });
    w.wrong("/letter-templates", cases.into()).await;

    let draft = json!({ "employee": asha, "template": id });
    let (s, v) = w.post("/letters/draft", draft.clone()).await;
    assert_eq!((s, &v["missing"]), (OK, &json!(["exitDate"])), "{v}");
    let mut letter = v["letter"].clone();
    let text = letter["text"].as_str().unwrap().to_owned();
    assert_eq!(
        text,
        "# Dear Asha\n\nYou now earn INR 100,000.00 until {{exitDate}}.\n- Acme"
    );
    w.wrong("/letters", vec![(letter.clone(), "text")]).await;
    letter["text"] = json!(text.replace("{{exitDate}}", "the end of the year"));
    let shown = w.h.told(MAILS).await.len();
    let (s, _) = w.post("/letters/preview", letter.clone()).await;
    assert_eq!((s, w.h.told(MAILS).await.len()), (OK, shown));
    letter["share"] = json!(true);
    letter["email"] = json!(true);
    let (s, v) = w.post("/letters", letter).await;
    assert_eq!((s, &v["emailedTo"]), (MADE, &json!(ASHA)), "{v}");
    let id_of = v["document"].as_str().unwrap();
    let document = w.values("documents", id_of).await;
    assert_eq!(document["employee"], ASHA);
    assert_eq!(document["shared"], true);
    let (s, pdf) = w.bytes(file_of(&w.mail_to(ASHA).await), None).await;
    assert!(s == OK && pdf.starts_with(b"%PDF-"));

    let path = format!("/letter-templates/{id}");
    let other = json!({ "name": "Pay", "kind": "letter", "title": "Pay", "text": "Hi" });
    let (s, v) = w.put(&path, other).await;
    assert_eq!((s, &v["name"]), (OK, &json!("Pay")), "{v}");
    assert_eq!(w.delete(&path).await.0, OK);
    assert_eq!(w.delete(&path).await.0, NOT_FOUND);
    assert_eq!(w.post("/letters/draft", draft).await.0, NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn reports_are_read_and_kept_as_csv_without_pay() {
    let w = world().await;
    w.leave_type("casual", true, 12).await;
    let asha = w.hire("Asha Rao", ASHA, true).await;
    w.hire("Ravi Kumar", RAVI, true).await;
    let job = json!({ "jobTitle": "Lead", "department": "Design", "employmentType": "full-time",
        "effectiveDate": "2025-01-01", "reason": "promotion" });
    let (s, v) = w.post(&format!("/employees/{asha}/job"), job).await;
    assert_eq!(s, OK, "{v}");
    for day in ["2024-03-04", "2024-03-05"] {
        let mark = json!({ "employee": ASHA, "day": day, "status": "present", "hours": 8 });
        w.seed("attendance", mark).await;
    }
    let spring = json!({ "name": "Spring day", "date": "2024-03-20" });
    w.seed("holidays", spring).await;
    for (org, kind, id, who, status) in [
        (ORG, "created", "q1", ASHA, "open"),
        (ORG, "updated", "q1", ASHA, "in-progress"),
        (ORG, "updated", "q2", RAVI, "done"),
        (ORG, "created", "q3", RAVI, "open"),
        (ORG, "deleted", "q3", RAVI, "open"),
        ("other", "created", "q4", ASHA, "open"),
    ] {
        let values = json!({ "title": "A chair", "type": "admin", "priority": "high", "status": status, "employee": who,
            "details": "private words" });
        let data = json!({ "id": id, "title": "A chair", "values": values });
        w.hear_in(org, &format!("employee.requests.{kind}"), data)
            .await;
    }
    let all = w.get("/reports").await;
    for r in all["reports"].as_array().unwrap() {
        let path = format!("/reports/{}", r["id"].as_str().unwrap());
        let v = w.get(&path).await;
        let width = v["head"].as_array().unwrap().len();
        let mut rows = v["rows"].as_array().unwrap().iter();
        assert!(rows.all(|x| x.as_array().unwrap().len() == width), "{r}");
        let text = portal_engine::testing::said(&v);
        assert!(!text.contains("100000") && !text.contains("9012"), "{text}");
    }
    let total = async |path: &str| w.get(path).await["total"].clone();
    let march = w.get("/reports/attendance?from=2024-03-05&to=2024-03-31");
    let march = march.await;
    assert_eq!(march["total"], 1);
    let row = &march["rows"][0].as_array().unwrap()[..4];
    assert_eq!(row, ["Asha Rao", "Design", "2024-03-05", "Present"]);
    assert_eq!(total("/reports/employees?department=Design").await, 1);
    assert_eq!(total("/reports/exits").await, 0);
    assert_eq!(total("/reports/balances").await, 2);
    let asked = w.get("/reports/requests?from=2024-01-01").await;
    assert_eq!(asked["total"], 1, "the day of the other one is not known");
    let row = &asked["rows"][0].as_array().unwrap()[..6];
    let want = [
        "Asha Rao",
        "Design",
        "A chair",
        "Admin",
        "High",
        "In progress",
    ];
    assert_eq!(row, want);
    assert_eq!(total("/reports/requests").await, 2);
    assert_eq!(total("/reports/requests?department=Design").await, 1);
    let v = w
        .get("/reports/headcount?from=2024-01-01&to=2024-12-31")
        .await;
    let rows = json!([
        ["Design", 1, 0, 0, 1, 0],
        ["No department", 1, 0, 0, 1, 0],
        ["All departments", 2, 0, 0, 2, 0]
    ]);
    assert_eq!(v["rows"], rows);
    for (path, want) in [
        ("/reports/none", NOT_FOUND),
        ("/reports/goals?from=2024-02-01&to=2024-01-01", WRONG),
        ("/reports/goals?from=soon", WRONG),
    ] {
        let (s, _) = w.call(&w.hr, Method::GET, path, None).await;
        assert_eq!(s, want, "{path}");
    }
    let path = format!("/api/o/{ORG}/hr/reports/attendance?format=csv");
    let (s, csv) = w.bytes(&path, Some(&w.hr)).await;
    let csv = String::from_utf8(csv).unwrap();
    assert!(s == OK && csv.contains("Asha Rao,Design,2024-03-04,Present"));
    w.h.drop().await;
}

#[tokio::test]
async fn members_and_another_organization_see_none_of_it() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, true).await;
    let hi = json!({ "employees": [asha], "subject": "Hi", "message": "Hi" });
    w.post("/mails", hi).await;
    let paper = json!({ "id": "p1", "title": "Code", "values": {} });
    w.hear("legal.policies.created", paper).await;
    let own = json!({ "name": "Own", "kind": "letter", "title": "Own", "text": "Hi" });
    w.post("/letter-templates", own).await;
    w.h.send(org_event("other", 1, "Other")).await;
    let owner = member_event("other", "hr@acme.com", "owner", &["hr"], 1);
    w.h.send(owner).await;
    let there = async |method: Method, path: &str, body: Option<Value>| {
        let path = format!("/api/o/other/hr{path}");
        w.h.call(method, &path, body, Some(&w.hr)).await
    };
    for (path, key, want) in [
        ("/mails", "items", 0),
        ("/legal", "papers", 0),
        ("/letters", "templates", 3),
        ("/reports/employees", "rows", 0),
    ] {
        let (_, v) = there(Method::GET, path, None).await;
        assert_eq!(v[key].as_array().unwrap().len(), want, "{path}");
    }
    let of_asha = ["access", "legal"].map(|p| format!("/employees/{asha}/{p}"));
    for path in &of_asha {
        let (s, _) = there(Method::GET, path, None).await;
        assert_eq!(s, NOT_FOUND, "{path}");
    }
    let letter = json!({ "employee": asha, "kind": "letter", "title": "A", "text": "B" });
    for (path, body) in [
        ("/letters".to_owned(), letter),
        (format!("/employees/{asha}/access/mail"), json!({})),
        (format!("/employees/{asha}/emails/work/code"), json!({})),
    ] {
        let (s, _) = there(Method::POST, &path, Some(body)).await;
        assert_eq!(s, NOT_FOUND, "{path}");
    }
    let shared = [
        "/mails",
        "/legal",
        "/letters",
        "/reports",
        "/reports/employees",
        "/access",
    ];
    for path in shared.map(str::to_owned).iter().chain(&of_asha) {
        let (s, _) = w.call(&w.member, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn tools_write_ask_and_report_without_showing_pay_or_codes() {
    let w = world_with(true).await;
    let asha = w.hire("Asha Rao", ASHA, true).await;
    let ravi = w.hire("Ravi Kumar", RAVI, true).await;
    let paper = json!({ "id": "p1", "title": "Code", "values": {} });
    w.hear("legal.policies.created", paper).await;
    let run = w.released("2024-03").await;
    let mut c = w.h.mcp().await;
    let args = |extra: Value| {
        let mut all = json!({ "org": ORG, "reason": "HR asked for it" });
        let extra = extra.as_object().unwrap().clone();
        all.as_object_mut().unwrap().extend(extra);
        all
    };
    let own = args(
        json!({ "name": "Own", "kind": "letter", "title": "Pay", "text": "{{name}}: {{salaryMonthly}}" }),
    );
    let own = c.call("save_letter_template", own).await.unwrap();
    let invite = json!({ "employee_id": ravi, "action": "invite", "role": "member", "portals": ["employee"], "confirm": true });
    for (tool, extra) in [
        (
            "issue_letter",
            json!({ "employee_id": asha, "template_id": own["id"], "email": true, "confirm": true }),
        ),
        (
            "delete_letter_template",
            json!({ "template_id": own["id"], "confirm": true }),
        ),
        (
            "email_employees",
            json!({ "employee_ids": [asha], "subject": "Hi", "message": "Hello", "confirm": true }),
        ),
        ("email_payslips", json!({ "run_id": run, "confirm": true })),
        (
            "send_email_code",
            json!({ "employee_id": asha, "which": "work" }),
        ),
        ("request_employee_access", invite),
        ("withdraw_access_request", json!({ "employee_id": ravi })),
        ("send_sign_in_help", json!({ "employee_id": asha })),
        (
            "request_signatures",
            json!({ "employee_ids": [asha], "paper_ids": ["p1"], "confirm": true }),
        ),
    ] {
        let v = c.call(tool, args(extra)).await;
        assert_private(&v.unwrap_or_else(|e| panic!("{tool}: {e}")));
    }
    let papers = json!({ "org": ORG, "employee_id": asha });
    let papers = c.call("list_papers_to_sign", papers).await.unwrap();
    let back = args(json!({ "request_id": papers["asked"][0]["id"], "confirm": true }));
    let v = c.call("withdraw_signature_request", back).await.unwrap();
    assert_eq!(v["withdrawn"], true);
    let wrong = args(json!({ "employee_id": asha, "which": "work", "code": "12" }));
    assert!(c.call("confirm_email_code", wrong).await.is_err());
    let open = args(json!({ "employee_id": asha, "template_id": "experience", "confirm": true }));
    let why = c.call("issue_letter", open).await.unwrap_err();
    assert!(why.contains("exitDate"), "{why}");
    for (tool, key, mut extra) in [
        ("list_sent_emails", "items", json!({})),
        (
            "get_employee_access",
            "member",
            json!({ "employee_id": asha }),
        ),
        ("list_papers_to_sign", "papers", json!({})),
        ("list_letter_templates", "templates", json!({})),
        ("list_reports", "reports", json!({})),
        ("get_report", "rows", json!({ "report": "employees" })),
    ] {
        extra["org"] = json!(ORG);
        let v = c.call(tool, extra).await;
        let v = v.unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert!(!v[key].is_null(), "{tool}: {v}");
        assert!(
            !portal_engine::testing::said(&v).contains("100000"),
            "{tool}"
        );
    }
    w.h.drop().await;
}
