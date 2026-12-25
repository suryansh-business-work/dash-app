//! Notices of the other portals as emails, end to end against MongoDB.

use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Value, json};

impl World {
    /// An event of another portal.
    async fn hear(&self, kind: &str, id: &str, values: Value) {
        self.hear_after(kind, id, values, 0).await;
    }

    async fn hear_after(&self, kind: &str, id: &str, values: Value, hops: u32) {
        let source = kind.split('.').next().unwrap();
        let data =
            json!({ "id": id, "title": "x", "values": values, "changed": [], "source": null });
        self.h
            .send(Envelope::new(
                kind,
                source,
                ORG,
                "boss@acme.com",
                hops,
                data,
            ))
            .await;
    }

    async fn written(&self) -> Vec<Value> {
        let mut all: Vec<Value> = self
            .messages()
            .await
            .iter()
            .map(|m| m["values"].clone())
            .collect();
        all.sort_by_key(|v| v["recipient"].to_string());
        all
    }
}

fn leave(text: &str) -> Value {
    json!({
        "subject": "Leave approved", "to": "ravi@acme.com", "kind": "leave", "channel": "email", "status": "queued",
        "text": text, "link": "https://employee.dashapp.cloud/o/acme/leave", "body": "old",
    })
}

#[tokio::test]
async fn a_notice_becomes_one_email() {
    let (w, _, _) = world().await;
    for _ in 0..2 {
        w.hear(
            "employee.notices.created",
            "n1",
            leave("Your leave <12 Jan>\nwas approved."),
        )
        .await;
    }
    let all = w.written().await;
    assert_eq!(all.len(), 1, "once, however often the event comes");
    let m = &all[0];
    assert_eq!(
        (&m["recipient"], &m["channel"], &m["status"], &m["origin"]),
        (
            &json!("ravi@acme.com"),
            &json!("email"),
            &json!("queued"),
            &json!("automation")
        )
    );
    assert_eq!(
        (&m["subject"], &m["category"]),
        (&json!("Leave approved"), &json!("internal"))
    );
    let body = m["body"].as_str().unwrap();
    assert!(
        body.contains("Your leave &lt;12 Jan&gt;<br>was approved."),
        "{body}"
    );
    assert!(body.contains("https://employee.dashapp.cloud/o/acme/leave"));
    assert!(
        body.contains("<header>Acme</header>"),
        "the organization's own header: {body}"
    );
    // A row removed from the log does not bring the email back.
    w.h.records
        .coll("messages")
        .update_many(
            doc! {},
            doc! { "$set": { "deletedAt": mongodb::bson::DateTime::now() } },
        )
        .await
        .unwrap();
    w.hear("employee.notices.created", "n1", leave("Again"))
        .await;
    assert!(w.written().await.is_empty());
    // Nothing for a notice that stays in its portal, a wrong address, an unknown kind or an endless chain.
    for (id, key, value) in [
        ("n2", "channel", "none"),
        ("n3", "to", "nobody"),
        ("n4", "kind", "lottery"),
    ] {
        let mut v = leave("x");
        v[key] = json!(value);
        w.hear("employee.notices.created", id, v).await;
    }
    w.hear_after("employee.notices.created", "n5", leave("x"), 4)
        .await;
    assert!(w.written().await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn people_hear_about_their_access_and_never_the_reason() {
    let (w, _, _) = world().await;
    let change = |action: &str, status: &str| {
        json!({ "email": "ravi@acme.com", "name": "Ravi", "action": action, "status": status, "role": "member",
            "portals": ["crm"], "reason": "Private remark", "requestedBy": "boss@acme.com" })
    };
    w.hear(
        "admin.member-changes.created",
        "c1",
        change("invite", "waiting"),
    )
    .await;
    assert!(w.written().await.is_empty(), "not before it happened");
    for (id, action, words) in [
        ("c1", "invite", "You were added to Acme"),
        ("c2", "access", "Your access at Acme changed"),
        ("c3", "suspend", "Your access at Acme is paused"),
        ("c4", "restore", "Your access at Acme is back"),
        ("c5", "remove", "You no longer have access at Acme"),
    ] {
        w.hear("admin.member-changes.updated", id, change(action, "done"))
            .await;
        w.hear("admin.member-changes.updated", id, change(action, "done"))
            .await;
        let mine: Vec<Value> = w
            .written()
            .await
            .into_iter()
            .filter(|m| m["subject"] == words)
            .collect();
        assert_eq!(mine.len(), 1, "{words}");
        let body = mine[0]["body"].to_string();
        assert!(
            body.contains("Ravi") && !mine[0].to_string().contains("Private remark"),
            "{body}"
        );
    }
    w.h.drop().await;
}

#[tokio::test]
async fn decisions_go_to_who_asked_and_alerts_to_who_runs_it() {
    let (w, _, _) = world().await;
    for (email, role) in [("boss@acme.com", "owner"), ("meera@acme.com", "admin")] {
        w.h.send(member_event(ORG, email, role, &["communications"], 1))
            .await;
    }
    let ask = |status: &str, by: &str| json!({ "title": "Refund REF-1", "status": status, "requestedBy": "ravi@acme.com", "reviewedBy": by, "reviewNotes": "Private remark" });
    w.hear("admin.approvals.updated", "a1", ask("pending", ""))
        .await;
    w.hear(
        "admin.approvals.updated",
        "a2",
        ask("approved", "ravi@acme.com"),
    )
    .await;
    w.hear(
        "admin.approvals.updated",
        "a1",
        ask("denied", "boss@acme.com"),
    )
    .await;
    let all = w.written().await;
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["recipient"], "ravi@acme.com");
    assert_eq!(all[0]["subject"], "Refund REF-1: denied");
    assert!(!all[0].to_string().contains("Private remark"));

    let alert = json!({ "kind": "failed", "title": "Email: Main", "message": "The sign-in was refused.", "connectionName": "Main", "link": "https://integrations.dashapp.cloud/o/acme" });
    for _ in 0..2 {
        w.hear("integrations.alerts.created", "x1", alert.clone())
            .await;
    }
    let to: Vec<Value> = w
        .written()
        .await
        .iter()
        .filter(|m| m["template"] == "connection_alert")
        .map(|m| m["recipient"].clone())
        .collect();
    assert_eq!(
        to,
        ["boss@acme.com", "meera@acme.com"],
        "owners and admins, one each"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn each_kind_has_a_switch_and_a_template_of_its_own() {
    let (w, general, _) = world().await;
    let (s, r) = w.get("/notices").await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let items = r["items"].as_array().unwrap();
    assert_eq!(items.len(), 26);
    let (outside, usual): (Vec<&Value>, Vec<&Value>) =
        items.iter().partition(|i| i["group"] == "To applicants");
    assert!(
        usual
            .iter()
            .all(|i| i["enabled"] == true && i["version"] == 0 && i["templateId"].is_null())
    );
    assert!(outside.len() == 3 && outside.iter().all(|i| i["enabled"] == false));

    // Only an owner or admin decides.
    let off = json!({ "version": 0, "enabled": false });
    let (s, _) = w
        .call(Method::PUT, "/notices/employee-leave", Some(off.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, r) = w
        .boss(Method::PUT, "/notices/employee-leave", Some(off.clone()))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        (&r["items"][0]["enabled"], &r["items"][0]["version"]),
        (&json!(false), &json!(1))
    );
    let (s, _) = w
        .boss(Method::PUT, "/notices/employee-leave", Some(off.clone()))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = w.boss(Method::PUT, "/notices/lottery", Some(off)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.hear("employee.notices.created", "n1", leave("x")).await;
    assert!(w.written().await.is_empty());
    let mut expense = leave("Paid");
    expense["kind"] = json!("expense");
    w.hear("employee.notices.created", "n2", expense.clone())
        .await;
    assert_eq!(w.written().await.len(), 1, "the other kinds go on");
    // The rules cannot be written past this route.
    let (s, _) = w
        .post(
            "/m/notice-rules",
            json!({ "values": { "name": "x", "kind": "employee-bank", "enabled": false } }),
        )
        .await;
    assert!(s.is_client_error());

    // The organization's own wording, and its switch.
    let (_, p) = w.get("/notices/employee-expense/preview").await;
    assert_eq!((&p["own"], &p["stopped"]), (&json!(false), &Value::Null));
    assert_eq!(p["subject"], "Your leave was approved");
    let mine = w
        .seed(
            "templates",
            json!({ "name": "employee_notice", "channel": "email", "category": "internal", "subject": "{{company}}: {{subject}}", "body": "<p>Dear colleague, {{text}}</p>",
                "fragment": general, "status": "approved", "active": true }),
        )
        .await;
    let (_, p) = w.get("/notices/employee-expense/preview").await;
    assert_eq!(p["own"], true);
    assert!(
        p["html"]
            .as_str()
            .unwrap()
            .contains("<header>Acme</header>")
    );
    w.hear("employee.notices.created", "n3", expense.clone())
        .await;
    let all = w.written().await;
    assert!(all.iter().any(|m| m["subject"] == "Acme: Leave approved"));
    let (_, r) = w.get(&format!("/m/templates/{mine}")).await;
    let mut values = r["values"].clone();
    values["active"] = json!(false);
    let (s, _) = w
        .call(
            Method::PUT,
            &format!("/m/templates/{mine}"),
            Some(json!({ "version": 1, "values": values })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    w.hear("employee.notices.created", "n4", expense).await;
    let skipped: Vec<Value> = w
        .written()
        .await
        .into_iter()
        .filter(|m| m["status"] == "skipped")
        .collect();
    assert_eq!(
        skipped[0]["error"],
        "Template \"employee_notice\" is not active"
    );
    let (_, p) = w.get("/notices/employee-expense/preview").await;
    assert_eq!(p["stopped"], "Template \"employee_notice\" is not active");
    let (s, _) = w.get("/notices/lottery/preview").await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Another organization has its own switches.
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "zoe@other.com",
        "owner",
        &["communications"],
        1,
    ))
    .await;
    let zoe = sso("zoe@other.com", false);
    let (_, r) =
        w.h.call(Method::GET, "/api/o/other/notices", None, Some(&zoe))
            .await;
    assert_eq!(r["items"][0]["enabled"], true);
    for path in ["notices", "notices/employee-leave/preview"] {
        let (s, _) =
            w.h.call(
                Method::GET,
                &format!("/api/o/acme/{path}"),
                None,
                Some(&zoe),
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn the_tools_read_and_switch_notices() {
    let (w, _, _) = world().await;
    let mut mcp = w.h.mcp().await;
    let r = mcp
        .call("get_notice_rules", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(r["items"][0]["kind"], "employee-leave");
    let r = mcp
        .call(
            "preview_notice",
            json!({ "org": ORG, "kind": "member-invited" }),
        )
        .await
        .unwrap();
    assert_eq!(r["subject"], "You were added to Acme");
    let change = json!({ "org": ORG, "reason": "asked by the team", "kind": "member-invited", "enabled": false });
    assert!(
        mcp.call("update_notice_rule", change.clone())
            .await
            .is_err()
    );
    let mut sure = change;
    sure["confirm"] = json!(true);
    let r = mcp.call("update_notice_rule", sure).await.unwrap();
    let items = r["items"].as_array().unwrap();
    let invited = items.iter().find(|i| i["kind"] == "member-invited");
    assert_eq!(invited.unwrap()["enabled"], false);
    w.h.drop().await;
}

#[tokio::test]
async fn the_shops_emails_go_out_once_they_are_queued() {
    let (w, _, _) = world().await;
    let mut mail = json!({
        "subject": "Order SO-1001", "email": "asha@example.com", "kind": "order-placed",
        "body": "<p>Thank you, Asha.</p>", "status": "draft",
    });
    w.hear("ecomm.notices.created", "n0", mail.clone()).await;
    mail["status"] = json!("queued");
    w.hear("ecomm.notices.created", "n1", mail).await;
    let all = w.written().await;
    assert_eq!(all.len(), 1);
    let m = &all[0];
    assert_eq!(
        json!([
            m["recipient"],
            m["channel"],
            m["category"],
            m["subject"],
            m["status"]
        ]),
        json!([
            "asha@example.com",
            "email",
            "transactional",
            "Order SO-1001",
            "queued"
        ])
    );
    assert!(m["body"].as_str().unwrap().contains("Thank you, Asha."));
    w.h.drop().await;
}

#[tokio::test]
async fn the_website_emails_go_out_under_their_own_category() {
    let (w, _, _) = world().await;
    for (id, kind, category) in [
        ("n1", "applicant", "transactional"),
        ("n2", "hr-alert", "internal"),
    ] {
        let notice = json!({
            "subject": "Application received", "email": "asha@example.com", "kind": kind, "category": category,
            "message": "<p>Thank you, Asha.</p>", "status": "queued",
        });
        w.hear("website.notices.created", id, notice).await;
    }
    let all = w.written().await;
    let mut kinds: Vec<&str> = all.iter().filter_map(|m| m["category"].as_str()).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, ["internal", "transactional"]);
    assert!(
        all.iter()
            .all(|m| m["status"] == "queued" && m["body"].as_str().unwrap().contains("Thank you"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn what_only_tells_an_employee_obeys_their_preferences() {
    let (w, _, _) = world().await;
    let told = |kind: &str| {
        let mut v = leave("The office is closed on Friday.");
        (v["kind"], v["channel"], v["status"]) = (json!(kind), json!("none"), json!("none"));
        v
    };
    for (i, kind) in ["request", "growth", "record", "checklist", "news"]
        .iter()
        .enumerate()
    {
        w.hear("employee.notices.created", &format!("t{i}"), told(kind))
            .await;
    }
    let all = w.written().await;
    assert_eq!(all.len(), 5);
    assert!(
        all.iter()
            .all(|m| m["category"] == "notification" && m["status"] == "queued")
    );
    let body = all[0]["body"].as_str().unwrap();
    assert!(
        body.contains("closed on Friday") && !body.contains("{{"),
        "{body}"
    );
    // Ravi does not want them: the next one is not sent, a decision on his leave is.
    let no = json!({ "email": "ravi@acme.com", "category": "notification", "subscribed": false });
    let (s, r) = w.post("/preferences", no).await;
    assert!(s.is_success(), "{r}");
    w.hear("employee.notices.created", "t9", told("news")).await;
    w.hear("employee.notices.created", "t10", leave("Approved"))
        .await;
    let by = |status: &str, all: &[Value]| all.iter().filter(|m| m["status"] == status).count();
    let all = w.written().await;
    assert_eq!((by("queued", &all), by("skipped", &all)), (6, 1));
    w.h.drop().await;
}

#[tokio::test]
async fn applicants_hear_from_hr_once_it_is_switched_on() {
    let (w, _, _) = world().await;
    let moved = async |id: &str, stage: &str, day: &str, changed: &[&str]| {
        let values = json!({ "name": "Meera", "email": "meera@mail.com", "role": "Designer", "stage": stage, "interviewDate": day,
            "stageNote": "Private remark", "notes": "Private remark" });
        let data = json!({ "id": id, "title": "Meera", "values": values, "changed": changed });
        let kind = "hr.candidates.updated";
        w.h.send(Envelope::new(kind, "hr", ORG, "boss@acme.com", 0, data))
            .await;
    };
    moved("c1", "interview", "2027-01-14", &["stage"]).await;
    assert!(w.written().await.is_empty(), "off until someone decides");
    for kind in ["interview", "offer", "rejected"] {
        let on = json!({ "version": 0, "enabled": true });
        let path = format!("/notices/applicant-{kind}");
        let (s, r) = w.boss(Method::PUT, &path, Some(on)).await;
        assert_eq!(s, StatusCode::OK, "{r}");
    }
    for _ in 0..2 {
        moved("c1", "interview", "2027-01-14", &["stage", "interviewDate"]).await;
    }
    moved("c1", "interview", "2027-01-20", &["interviewDate"]).await;
    moved("c1", "interview", "2027-01-20", &["notes"]).await;
    moved("c1", "offer", "", &["stage"]).await;
    moved("c1", "screening", "", &["stage"]).await;
    moved("c2", "rejected", "", &["stage"]).await;
    moved("c2", "interview", "", &["stage"]).await;
    let all = w.written().await;
    let said = |words: &str| {
        all.iter()
            .filter(|m| m["body"].to_string().contains(words))
            .count()
    };
    assert_eq!(all.len(), 5);
    assert_eq!((said("on 2027-01-14"), said("on 2027-01-20")), (1, 1));
    assert_eq!((said("the day soon"), said("other applicants")), (1, 1));
    assert!(
        all.iter()
            .any(|m| m["subject"] == "Designer at Acme: we would like you to join")
    );
    assert_eq!(said("Private remark"), 0);
    w.h.drop().await;
}
