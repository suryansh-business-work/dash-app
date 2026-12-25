//! Risks and audits: what the pages may write, the overview and the reminders of what is late.

use super::{ORG, World, world};
use crate::work;
use axum::http::StatusCode;
use portal_engine::calendar::add_days;
use portal_engine::testing::sso;
use serde_json::{Value, json};

const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const NISHA: &str = "nisha@acme.com";

fn day(days: i64) -> String {
    add_days(&crate::rules::now_rfc3339()[..10], days)
}

impl World {
    async fn add(&self, who: &str, module: &str, values: Value) -> (StatusCode, Value) {
        let body = json!({ "values": values });
        self.post(who, &format!("/m/{module}"), body).await
    }

    async fn added(&self, module: &str, values: Value) -> Value {
        let (s, r) = self.add(&self.nisha, module, values).await;
        assert_eq!(s, StatusCode::CREATED, "{r}");
        r
    }

    /// Saves `record` with `values` changed, as the record page does.
    async fn edit(
        &self,
        who: &str,
        module: &str,
        record: &Value,
        values: Value,
    ) -> (StatusCode, Value) {
        let mut all = record["values"].clone();
        for (key, value) in values.as_object().unwrap() {
            all[key] = value.clone();
        }
        let id = record["id"].as_str().unwrap();
        let body = json!({ "values": all, "version": record["version"] });
        self.put(who, &format!("/m/{module}/{id}"), body).await
    }
}

#[tokio::test]
async fn a_risk_gets_a_number_a_score_and_a_band() {
    let w = world().await;
    // What the portal works out is never taken from outside.
    let risk = w
        .added(
            "risks",
            json!({ "title": "Data leak", "standard": "iso-27001", "likelihood": "4", "impact": "5", "riskNo": "MINE", "score": 1, "band": "low" }),
        )
        .await;
    let v = &risk["values"];
    assert_eq!(v["riskNo"], "RSK-000001");
    assert_eq!(
        (v["score"].as_f64(), &v["band"]),
        (Some(20.0), &json!("critical"))
    );
    assert_eq!(
        (v["scoreAfter"].as_f64(), &v["bandAfter"]),
        (Some(20.0), &json!("critical"))
    );

    let (s, e) = w
        .edit(&w.nisha, "risks", &risk, json!({ "likelihoodAfter": "2" }))
        .await;
    assert_eq!((s, e["fields"]["impactAfter"].is_string()), (REFUSED, true));
    let (s, e) = w
        .edit(
            &w.nisha,
            "risks",
            &risk,
            json!({ "impactAfter": "2", "ownerEmail": "who@else.com" }),
        )
        .await;
    assert_eq!(
        (s, e["fields"]["likelihoodAfter"].is_string()),
        (REFUSED, true)
    );
    assert_eq!(
        e["fields"]["ownerEmail"],
        "Choose someone of your organization"
    );

    let set = json!({ "likelihoodAfter": "2", "impactAfter": "4", "riskNo": "X", "ownerEmail": "Nisha@acme.com" });
    let (s, saved) = w.edit(&w.nisha, "risks", &risk, set).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    let v = &saved["values"];
    assert_eq!(
        (&v["riskNo"], &v["ownerEmail"]),
        (&json!("RSK-000001"), &json!(NISHA))
    );
    assert_eq!(
        (v["scoreAfter"].as_f64(), &v["bandAfter"]),
        (Some(8.0), &json!("medium"))
    );

    let plain = w.added("risks", json!({ "title": "Fire" })).await;
    assert_eq!(plain["values"]["riskNo"], "RSK-000002");
    assert_eq!(plain["values"]["bandAfter"], "medium");

    // Deleting asks for nothing.
    let id = plain["id"].as_str().unwrap();
    let path = format!("/m/risks/{id}?version={}", plain["version"]);
    let (s, e) = w
        .call(&w.nisha, axum::http::Method::DELETE, &path, None)
        .await;
    assert!(s.is_success(), "{e}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_finding_closes_once_somebody_else_checked_the_fix() {
    let w = world().await;
    let audit = w
        .added("audits", json!({ "title": "Stores", "plannedOn": day(0) }))
        .await;
    let finding = w
        .added(
            "findings",
            json!({ "title": "No fire drill", "audit": audit["id"], "ownerEmail": NISHA, "status": "open", "checkedBy": "boss@acme.com" }),
        )
        .await;
    assert_eq!(finding["values"]["findingNo"], "FND-000001");
    assert!(finding["values"]["checkedBy"].is_null());

    let (s, e) = w
        .edit(
            &w.owner,
            "findings",
            &finding,
            json!({ "status": "closed" }),
        )
        .await;
    assert_eq!(s, REFUSED);
    for key in ["rootCause", "action", "checkNote"] {
        assert!(e["fields"][key].is_string(), "{key}: {e}");
    }

    let close = json!({ "status": "closed", "rootCause": "Nobody planned one", "action": "One every quarter", "checkNote": "Saw the drill" });
    let (s, e) = w.edit(&w.nisha, "findings", &finding, close.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{e}");
    // Handing it over in the same step does not help.
    let mut handed = close.clone();
    handed["ownerEmail"] = json!("boss@acme.com");
    let (s, _) = w.edit(&w.nisha, "findings", &finding, handed).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let (s, closed) = w.edit(&w.owner, "findings", &finding, close).await;
    assert_eq!(s, StatusCode::OK, "{closed}");
    assert_eq!(closed["values"]["checkedBy"], "boss@acme.com");
    let at = closed["values"]["checkedAt"].clone();
    assert!(at.is_string());

    // Who checked stays when it is edited, and goes when it opens again.
    let edit = json!({ "clause": "8.5.1", "checkedBy": NISHA });
    let (s, edited) = w.edit(&w.nisha, "findings", &closed, edit).await;
    assert_eq!(s, StatusCode::OK, "{edited}");
    assert_eq!(edited["values"]["checkedBy"], "boss@acme.com");
    assert_eq!(edited["values"]["checkedAt"], at);
    let (_, open) = w
        .edit(&w.nisha, "findings", &edited, json!({ "status": "open" }))
        .await;
    assert!(open["values"]["checkedBy"].is_null() && open["values"]["checkedAt"].is_null());

    // An idea needs no cause, but the check all the same.
    let idea = json!({ "title": "Use labels", "kind": "opportunity", "status": "closed", "action": "Labels", "checkNote": "They are on" });
    assert_eq!(
        w.added("findings", idea).await["values"]["checkedBy"],
        NISHA
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_audit_is_done_with_a_conclusion_and_an_objective_counts_both_ways() {
    let w = world().await;
    let audit = w
        .added(
            "audits",
            json!({ "title": "Supplier X", "type": "supplier", "plannedOn": day(-3) }),
        )
        .await;
    assert_eq!(audit["values"]["auditNo"], "AUD-000001");
    let (s, e) = w
        .edit(
            &w.nisha,
            "audits",
            &audit,
            json!({ "status": "done", "doneOn": day(2) }),
        )
        .await;
    assert_eq!(s, REFUSED);
    assert!(
        e["fields"]["conclusion"].is_string() && e["fields"]["doneOn"].is_string(),
        "{e}"
    );
    let (s, done) = w
        .edit(
            &w.nisha,
            "audits",
            &audit,
            json!({ "status": "done", "conclusion": "Fit to supply" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(done["values"]["doneOn"], day(0));

    let same = json!({ "title": "Complaints", "baseline": 20, "target": 20 });
    let (s, e) = w.add(&w.nisha, "objectives", same).await;
    assert_eq!((s, e["fields"]["target"].is_string()), (REFUSED, true));
    let down = json!({ "title": "Complaints", "baseline": 20, "target": 5, "percent": 99 });
    let objective = w.added("objectives", down).await;
    assert!(objective["values"]["percent"].is_null());
    let (_, now) = w
        .edit(&w.nisha, "objectives", &objective, json!({ "actual": 11 }))
        .await;
    assert_eq!(now["values"]["percent"].as_f64(), Some(60.0));

    let review = w
        .added("management-reviews", json!({ "title": "H2", "heldOn": day(-9), "attendees": "Boss\nNisha", "decisions": "Buy a scanner" }))
        .await;
    let action = w
        .added("review-actions", json!({ "title": "Scanner", "review": review["id"], "dueDate": day(5), "doneOn": day(-1) }))
        .await;
    assert!(action["values"]["doneOn"].is_null());
    let (_, done) = w
        .edit(
            &w.nisha,
            "review-actions",
            &action,
            json!({ "status": "done" }),
        )
        .await;
    assert_eq!(done["values"]["doneOn"], day(0));
    let (_, again) = w
        .edit(
            &w.nisha,
            "review-actions",
            &done,
            json!({ "notes": "Thanks", "doneOn": day(-4) }),
        )
        .await;
    assert_eq!(again["values"]["doneOn"], day(0));
    w.h.drop().await;
}

#[tokio::test]
async fn the_overview_and_the_reminders_say_what_is_late() {
    let w = world().await;
    let (_, empty) = w.get(&w.nisha, "/legal/risk-overview").await;
    assert!(empty["lastReview"].is_null());
    assert_eq!(empty["findings"], json!({ "count": 0, "items": [] }));

    let set = json!({ "settings": { "alertEmails": ["team@acme.com"] } });
    let (s, _) = w.put(&w.owner, "/legal/settings", set).await;
    assert_eq!(s, StatusCode::OK);
    let review = w
        .added(
            "management-reviews",
            json!({ "title": "H1", "heldOn": day(-200), "attendees": "Boss" }),
        )
        .await;
    w.added(
        "management-reviews",
        json!({ "title": "H2", "heldOn": day(-9), "attendees": "Boss" }),
    )
    .await;
    for (module, values) in [
        (
            "risks",
            json!({ "title": "Late risk", "likelihood": "5", "impact": "3", "likelihoodAfter": "1", "impactAfter": "2", "nextReview": day(-2), "ownerEmail": NISHA }),
        ),
        (
            "risks",
            json!({ "title": "Due today", "nextReview": day(0) }),
        ),
        (
            "risks",
            json!({ "title": "Closed", "status": "closed", "nextReview": day(-2) }),
        ),
        (
            "findings",
            json!({ "title": "Late finding", "dueDate": day(-1) }),
        ),
        (
            "review-actions",
            json!({ "title": "Late action", "review": review["id"], "dueDate": day(-4) }),
        ),
        (
            "audits",
            json!({ "title": "Old", "standard": "iso-9001", "plannedOn": day(-500), "doneOn": day(-500), "status": "done", "conclusion": "Fine" }),
        ),
        (
            "audits",
            json!({ "title": "New", "standard": "iso-9001", "plannedOn": day(-5), "doneOn": day(-5), "status": "done", "conclusion": "Fine" }),
        ),
        ("audits", json!({ "title": "Next", "plannedOn": day(30) })),
    ] {
        w.added(module, values).await;
    }
    let (s, seen) = w.get(&w.nisha, "/legal/risk-overview").await;
    assert_eq!(s, StatusCode::OK, "{seen}");
    assert_eq!(seen["risks"]["count"], 1);
    assert_eq!(seen["risks"]["items"][0]["title"], "Late risk");
    assert_eq!(seen["risks"]["items"][0]["number"], "RSK-000001");
    assert_eq!(seen["findings"]["count"], 1);
    assert_eq!(seen["actions"]["items"][0]["due"], day(-4));
    assert_eq!(seen["lastReview"]["title"], "H2");
    let on = |map: &str, l: i64, i: i64| {
        let all = seen[map].as_array().unwrap();
        let at = all
            .iter()
            .find(|c| c["likelihood"] == l && c["impact"] == i);
        at.unwrap()["count"].clone()
    };
    assert_eq!(
        (on("before", 5, 3), on("before", 3, 3)),
        (json!(1), json!(1))
    );
    assert_eq!((on("after", 1, 2), on("after", 3, 3)), (json!(1), json!(1)));
    let audits = seen["audits"].as_array().unwrap();
    assert_eq!(
        (&audits[0]["standard"], &audits[0]["done"]),
        (&json!("iso-9001"), &json!(1))
    );
    let last = audits.last().unwrap();
    assert_eq!(
        (&last["label"], &last["planned"]),
        (&json!("No standard"), &json!(1))
    );

    // The owner and the team are told once, however often the clock comes round.
    let now = crate::rules::now_rfc3339();
    for _ in 0..2 {
        work::sweep(&w.h.records, ORG, &now).await.unwrap();
    }
    let mine = w.emails(NISHA, "reminder").await;
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].0, format!("Late since {}: Late risk", day(-2)));
    assert!(mine[0].1.contains("RSK-000001"));
    assert_eq!(w.emails("team@acme.com", "reminder").await.len(), 3);

    // Nobody of another organization reads it.
    let stranger = sso("someone@else.com", false);
    let (s, _) = w.get(&stranger, "/legal/risk-overview").await;
    assert!(!s.is_success());
    w.h.drop().await;
}
