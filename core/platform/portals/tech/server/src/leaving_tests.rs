//! Deletions that customers ask for in an app, with only a phone; the Customers portal is played by its events.

use crate::accounts;
use crate::clock::{format, now_ms, today};
use crate::deletions::RequestInput;
use crate::status_tests::{GET, POST, PUT, REFUSED, online};
use crate::tests::{ORG, World};
use axum::http::StatusCode;
use mongodb::bson::{Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::testing::org_event;
use serde_json::{Value, json};

const IDA: &str = "+919876543210";

fn told(org: &str, kind: &str, id: &str, values: Value, at: i64) -> Envelope {
    let from = kind.split('.').next().unwrap();
    let data = json!({ "id": id, "title": "x", "values": values, "changed": [], "source": null });
    let mut ev = Envelope::new(kind, from, org, "app@customers", 0, data);
    ev.occurred_at = format(at);
    ev
}

fn wish(status: &str) -> Value {
    json!({ "name": "Ida", "customer": "c1", "phone": IDA, "reason": "Moving", "status": status })
}

impl World {
    async fn wished(&self, verb: &str, id: &str, status: &str) {
        let kind = format!("customers.account-deletions.{verb}");
        self.h
            .send(told(ORG, &kind, id, wish(status), now_ms()))
            .await;
    }

    /// The path of the request with this source.
    async fn wanted(&self, id: &str) -> String {
        let source = format!("customers.account-deletions:{id}");
        let r = self
            .h
            .records
            .find_by_source(ORG, accounts::DELETIONS, &source)
            .await
            .unwrap()
            .unwrap();
        format!("/deletions/{}", r.id)
    }
}

#[tokio::test]
async fn a_wish_from_an_app_waits_the_days_and_nobody_hurries_it() {
    let (w, _) = online().await;
    w.h.hear_definitions().await;
    let old = now_ms() - 5000;
    for ev in [
        told(
            ORG,
            "pos.sales.created",
            "s1",
            json!({ "customerPhone": "98765 43210" }),
            old,
        ),
        told(
            ORG,
            "pos.sales.created",
            "s2",
            json!({ "customerPhone": "9000000001" }),
            old,
        ),
        told(
            "other",
            "pos.sales.created",
            "s3",
            json!({ "customerPhone": IDA }),
            old,
        ),
    ] {
        w.h.send(ev).await;
    }
    for _ in 0..2 {
        w.wished("created", "a1", "waiting").await;
    }
    // Without a phone, with a status that says nothing new, or in another's name: no request.
    let kind = "customers.account-deletions.created";
    let mut fake = told(ORG, kind, "a7", wish("waiting"), old);
    fake.source = "crm".into();
    let nobody = json!({ "status": "waiting" });
    for ev in [
        fake,
        told(ORG, kind, "a8", nobody, old),
        told(ORG, kind, "a9", wish("done"), old),
    ] {
        w.h.send(ev).await;
    }
    let all = w.rows("deletion-requests").await;
    assert_eq!(all.len(), 1);
    let day = add_days(&today(), 30);
    let v = &all[0].values;
    assert_eq!(
        [
            &v["email"],
            &v["name"],
            &v["channel"],
            &v["scheduledDeleteAt"]
        ],
        [&json!(IDA), &json!("Ida"), &json!("app"), &json!(day)]
    );
    // What other portals hold under this phone, however it was typed, and the customer's own record.
    let path = w.wanted("a1").await;
    let v = w.ok(&w.owner, GET, &path, None).await;
    let lists: Vec<String> = v["elsewhere"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| format!("{} {}", i["list"], i["count"]))
        .collect();
    assert_eq!(lists, ["\"Customers\" 1", "\"Sales\" 1"]);

    // Nobody deletes the account before the day the customer was shown, and nobody moves that day nearer.
    let done = format!("{path}/complete");
    let (s, v) = w.call(&w.owner, POST, &done, Some(json!({}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let schedule = format!("{path}/schedule");
    let on = |date: String| Some(json!({ "date": date, "reason": "Busy" }));
    let near = w.status(&w.owner, PUT, &schedule, on(today())).await;
    assert_eq!(near, REFUSED);
    w.ok(&w.owner, PUT, &schedule, on(add_days(&day, 1))).await;
    accounts::sweep(&w.h.records).await.unwrap();
    assert_eq!(
        w.rows("deletion-requests").await[0].values["status"],
        "pending"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn on_the_day_only_the_asker_goes_and_records_stay() {
    let (w, _) = online().await;
    w.h.send(org_event("other", 1, "Other")).await;
    let issue = |by: &str| json!({ "title": "It broke", "type": "bug", "priority": "low", "status": "backlog", "reportedBy": by });
    for by in [IDA, "+919000000001", ""] {
        w.seed("issues", issue(by)).await;
    }
    let there = issue(IDA).as_object().unwrap().clone();
    let who = portal_engine::records::Actor::person("seed@acme.com");
    let theirs =
        w.h.records
            .create("other", "issues", &there, None, &who)
            .await
            .unwrap();
    w.wished("created", "a1", "waiting").await;
    let path = w.wanted("a1").await;
    // Time passes.
    let rows = w.h.records.db.collection::<Document>("deletion-requests");
    let came = doc! { "$set": { "values.scheduledDeleteAt": today() } };
    rows.update_one(doc! {}, came).await.unwrap();
    // It does not close by itself while the customer's record is still in the Customers portal.
    let wishes = json!({ "retentionDays": 30, "places": ["Shop"], "autoComplete": true });
    w.ok(&w.owner, PUT, "/settings/deletions", Some(wishes))
        .await;
    let tick = Some(json!({ "place": "Shop", "done": true }));
    w.ok(&w.owner, POST, &format!("{path}/places"), tick).await;
    accounts::sweep(&w.h.records).await.unwrap();
    let v = w.ok(&w.owner, GET, &path, None).await;
    assert_eq!(v["request"]["values"]["status"], "pending");
    assert_eq!(v["traces"].as_array().unwrap()[2]["count"], 1);
    let gone = told(
        ORG,
        "customers.customers.deleted",
        "c1",
        json!({}),
        now_ms() + 1000,
    );
    w.h.send(gone).await;
    accounts::sweep(&w.h.records).await.unwrap();
    let v = w.ok(&w.owner, GET, &path, None).await;
    assert_eq!(v["request"]["values"]["status"], "completed");
    assert_eq!(v["request"]["source"], "customers.account-deletions:a1");
    // The issue stays for the team, without who sent it; nobody else's changed.
    let mut by: Vec<String> = w
        .rows("issues")
        .await
        .iter()
        .map(|r| r.values["reportedBy"].to_string())
        .collect();
    by.sort();
    assert_eq!(by.len(), 3);
    assert!(by.contains(&"\"+919000000001\"".to_owned()) && !by.contains(&format!("\"{IDA}\"")));
    let other = w.h.records.get("other", "issues", &theirs.id).await;
    assert_eq!(other.unwrap().unwrap().values["reportedBy"], IDA);
    // Too late to take it back: the history says so.
    w.wished("updated", "a1", "kept").await;
    let v = w.ok(&w.owner, GET, &path, None).await;
    assert_eq!(v["request"]["values"]["status"], "completed");
    assert!(
        v["history"]
            .to_string()
            .contains("after the request was closed")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_customer_takes_it_back_whichever_word_comes_first() {
    let (w, _) = online().await;
    w.wished("created", "a1", "waiting").await;
    for _ in 0..2 {
        w.wished("updated", "a1", "kept").await;
    }
    w.wished("updated", "a2", "kept").await;
    w.wished("created", "a2", "waiting").await;
    let all = w.rows("deletion-requests").await;
    assert_eq!(all.len(), 2);
    for r in &all {
        assert_eq!(r.values["status"], "cancelled");
        assert_eq!(r.values["note"], "Taken back in the app");
    }
    // A phone never comes in by a request's body.
    let body = json!({ "email": "", "phone": IDA });
    assert_eq!(
        w.status(&w.dev, POST, "/deletions", Some(body)).await,
        REFUSED
    );
    let nobody = RequestInput::default();
    assert!(
        accounts::values_for(&w.h.records, ORG, &nobody)
            .await
            .is_err()
    );
    let none = crate::traces::erase(&w.h.records, ORG, " ", "x").await;
    assert!(none.unwrap().is_empty());
    w.h.drop().await;
}
