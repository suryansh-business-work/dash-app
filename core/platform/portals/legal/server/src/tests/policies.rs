//! The class of a policy, who approved it, small corrections and the reminder of its next review.

use super::{ORG, World, world};
use crate::work;
use axum::http::StatusCode;
use portal_engine::calendar::add_days;
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const NISHA: &str = "nisha@acme.com";

impl World {
    async fn edits(&self, who: &str, policy: &Value, set: Value) -> (StatusCode, Value) {
        let path = format!("/legal/policies/{}", policy["id"].as_str().unwrap());
        self.put(who, &path, set).await
    }

    /// The policies `email` still has to accept, and whether their first acceptance counts for the wording now.
    async fn owes(&self, email: &str) -> (usize, bool) {
        let mut all = self.all("acceptances").await;
        all.retain(|a| a.values["email"] == email);
        all.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        let path = format!("/legal/acceptances/{}/detail", all[0].id);
        let (s, d) = self.get(&self.nisha, &path).await;
        assert_eq!(s, OK, "{d}");
        let left = d["outstanding"].as_array().unwrap().len();
        (left, d["stillCounts"].as_bool().unwrap())
    }
}

#[tokio::test]
async fn a_class_follows_who_sees_a_policy_unless_it_is_chosen() {
    let w = world().await;
    let class_of =
        async |body: Value| w.make("policies", body).await["values"]["classification"].clone();
    assert_eq!(class_of(json!({ "title": "Terms" })).await, "public");
    let staff = json!({ "title": "Travel", "audience": "staff", "classification": "" });
    assert_eq!(class_of(staff).await, "internal");
    let hr = json!({ "title": "Pay bands", "audience": "hr" });
    assert_eq!(class_of(hr).await, "confidential");

    for (body, field) in [
        (
            json!({ "title": "A", "classification": "secret" }),
            "classification",
        ),
        (
            json!({ "title": "B", "classification": "confidential" }),
            "classification",
        ),
        (
            json!({ "title": "C", "ownerEmail": "who@else.com" }),
            "ownerEmail",
        ),
    ] {
        let (s, e) = w.post(&w.nisha, "/legal/policies", body).await;
        assert_eq!((s, e["fields"][field].is_string()), (REFUSED, true), "{e}");
    }
    // Opening a confidential one to everyone needs another class.
    let secret = json!({ "title": "Plans", "audience": "staff", "classification": "confidential", "ownerEmail": "Nisha@acme.com" });
    let plans = w.make("policies", secret).await;
    assert_eq!(plans["values"]["ownerEmail"], NISHA);
    let (s, e) = w
        .edits(&w.nisha, &plans, json!({ "audience": "public" }))
        .await;
    assert_eq!(
        (s, e["fields"]["classification"].is_string()),
        (REFUSED, true)
    );
    let open = json!({ "audience": "public", "classification": "public" });
    assert_eq!(w.edits(&w.nisha, &plans, open).await.0, OK);
    w.h.drop().await;
}

#[tokio::test]
async fn publishing_approves_and_a_small_correction_asks_nobody_again() {
    let w = world().await;
    let draft = w
        .make(
            "policies",
            json!({ "title": "Terms", "content": "Be kind." }),
        )
        .await;
    assert!(draft["values"]["approvedBy"].is_null());
    // Rewording a draft is no correction of anything people accepted.
    let set = json!({ "content": "Be kindd.", "status": "published", "smallFix": true });
    let (s, v) = w.edits(&w.nisha, &draft, set).await;
    assert_eq!(s, OK, "{v}");
    let first = &v["policy"]["values"];
    assert_eq!(first["approvedBy"], NISHA);
    assert!(first["stillAccepted"].is_null());
    let (approved, first) = (first["approvedAt"].clone(), first["contentHash"].clone());

    let yes = json!({ "email": "ravi@x.com", "policyIds": [draft["id"]] });
    let (s, _) = w.post(&w.nisha, "/legal/acceptances", yes).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(w.owes("ravi@x.com").await, (0, true));

    let small = |content: &str| json!({ "content": content, "smallFix": true });
    let (s, _) = w.edits(&w.nisha, &draft, small("Be kind.")).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "only owners and admins decide that"
    );
    for content in ["Be kind.", "Be kind!"] {
        let (s, v) = w.edits(&w.owner, &draft, small(content)).await;
        assert_eq!(s, OK, "{v}");
        let now = &v["policy"]["values"];
        assert_eq!(
            (&now["approvedBy"], &now["approvedAt"]),
            (&json!(NISHA), &approved)
        );
        let still = now["stillAccepted"].as_str().unwrap();
        assert!(still.starts_with(first.as_str().unwrap()), "{still}");
        assert_eq!(w.owes("ravi@x.com").await, (0, true));
    }
    // Asking everybody leaves out who accepted before the correction.
    let ask = format!("policies/{}/ask", draft["id"].as_str().unwrap());
    let everyone = json!({ "people": [{ "email": "ravi@x.com" }, { "email": "new@x.com" }] });
    let (s, v) = w.post(&w.owner, &format!("/legal/{ask}"), everyone).await;
    assert!(s.is_success(), "{v}");
    assert_eq!((&v["asked"], &v["skipped"]), (&json!(1), &json!(1)));

    let (s, v) = w
        .edits(
            &w.owner,
            &draft,
            json!({ "content": "Be kind and pay on time." }),
        )
        .await;
    assert_eq!(s, OK, "{v}");
    let now = &v["policy"]["values"];
    assert_eq!(now["approvedBy"], "boss@acme.com");
    assert!(now["stillAccepted"].is_null());
    assert_eq!(w.owes("ravi@x.com").await, (1, false));

    // The history says who approved each wording.
    let path = format!("/legal/policies/{}/versions", draft["id"].as_str().unwrap());
    let (_, all) = w.get(&w.nisha, &path).await;
    let all = all["items"].as_array().unwrap();
    assert_eq!(all[0]["approvedBy"], "boss@acme.com");
    assert_eq!(all[1]["approvedBy"], NISHA);
    assert_eq!(all.last().unwrap()["approvedBy"], "");
    w.h.drop().await;
}

#[tokio::test]
async fn the_owner_and_the_team_hear_of_a_review_before_and_after_its_day() {
    let w = world().await;
    let set = json!({ "settings": { "alertEmails": ["team@acme.com"] } });
    assert_eq!(w.put(&w.owner, "/legal/settings", set).await.0, OK);
    let today = crate::rules::now_rfc3339()[..10].to_owned();
    let day = |n: i64| add_days(&today, n);
    for (title, status, days) in [
        ("Leave", "published", 20),
        ("Draft", "draft", 0),
        ("No day", "published", 999),
    ] {
        let mut body = json!({ "title": title, "status": status, "ownerEmail": NISHA });
        if days < 999 {
            body["nextReview"] = json!(day(days));
        }
        w.make("policies", body).await;
    }
    let mut heard = Vec::new();
    for days in [0, 6, 7, 20, 21, 22] {
        let at = format!("{}T10:00:00Z", day(days));
        work::sweep(&w.h.records, ORG, &at).await.unwrap();
        let mine = w.emails(NISHA, "reminder").await.len();
        assert_eq!(w.emails("team@acme.com", "reminder").await.len(), mine);
        heard.push(mine);
    }
    assert_eq!(heard, [0, 1, 1, 1, 2, 2]);
    let last = w.emails(NISHA, "reminder").await.pop().unwrap();
    assert_eq!(
        last.0,
        format!("Leave should have been reviewed by {}", day(20))
    );
    w.h.drop().await;
}
