//! The screens of the employee app (see `tests.rs`).

use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::testing::{member_event, sso};
use serde_json::{Value, json};

impl World {
    async fn screen(&self, who: &str, route: &str) -> Value {
        let path = format!("/employee/screens/{route}");
        let (s, v) = self.call(who, Method::GET, &path, None).await;
        assert_eq!(s, StatusCode::OK, "{route}: {v}");
        v
    }
}

#[tokio::test]
async fn the_app_shows_and_changes_the_persons_own_days_leave_and_pay() {
    let w = world().await;
    let day = crate::rules::today();
    w.seed(
        "payslips",
        json!({ "month": "2026-11", "employee": "asha@acme.com", "gross": 50000, "deductions": 2000, "net": 48000, "payStatus": "paid" }),
    )
    .await;
    w.seed(
        "holidays",
        json!({ "name": "Founders day", "date": add_days(&day, 3) }),
    )
    .await;
    w.seed(
        "notices",
        json!({ "to": "asha@acme.com", "subject": "Welcome", "text": "Good to have you", "kind": "leave" }),
    )
    .await;

    let home = w.screen(&w.asha, "home").await.to_string();
    for part in [
        "Hello Asha Rao",
        "not marked today",
        "Founders day",
        "Good to have you",
    ] {
        assert!(home.contains(part), "{part}: {home}");
    }

    // The form's own request marks the day, and the screen says so.
    let form = w.screen(&w.asha, "attendance").await;
    let mark = &form["root"]["children"][0]["children"][2]["onClick"][0];
    assert_eq!(mark["url"], format!("/api/o/{ORG}/me/attendance"));
    let status = form["state"]["mark.status"].clone();
    assert!(!status.as_str().unwrap().is_empty());
    let (s, v) = w
        .call(
            &w.asha,
            Method::POST,
            "/me/attendance",
            Some(json!({ "status": status, "note": "" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(
        w.screen(&w.asha, "attendance")
            .await
            .to_string()
            .contains("Change today")
    );
    assert!(
        w.screen(&w.asha, "home")
            .await
            .to_string()
            .contains("Marked:")
    );
    let past = w.screen(&w.asha, "attendance/2020-01").await.to_string();
    assert!(
        past.contains("January 2020") && past.contains("Month after"),
        "{past}"
    );

    let start = add_days(&day, 10);
    w.seed(
        "leave-requests",
        json!({ "summary": "Family wedding", "employee": "asha@acme.com", "leaveType": "casual", "startDate": start,
            "endDate": start, "days": 1, "status": "pending", "managerNote": "Enjoy" }),
    )
    .await;
    let asked = w.screen(&w.asha, "leave").await;
    assert_eq!(asked["state"]["ask.leaveType"], "casual");
    let asked = asked.to_string();
    for part in ["Family wedding", "Manager: Enjoy", "/cancel", "days left"] {
        assert!(asked.contains(part), "{part}: {asked}");
    }
    let coming = w.screen(&w.asha, "home").await.to_string();
    assert!(coming.contains("Leave coming up"));

    let pay = w.screen(&w.asha, "pay").await.to_string();
    assert!(pay.contains("₹48,000") && pay.contains("/pdf"), "{pay}");
    // Ravi sees nothing of hers.
    let other = w.screen(&w.ravi, "pay").await.to_string();
    assert!(other.contains("No payslips yet") && !other.contains("48,000"));
    assert!(
        !w.screen(&w.ravi, "leave")
            .await
            .to_string()
            .contains("wedding")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn people_without_a_record_unknown_screens_and_strangers() {
    let w = world().await;
    w.h.send(member_event(
        ORG,
        "new@acme.com",
        "member",
        &["employee"],
        1,
    ))
    .await;
    let new = sso("new@acme.com", false);
    for route in ["home", "attendance", "leave", "pay"] {
        w.screen(&new, route).await;
    }
    assert!(
        w.screen(&new, "leave")
            .await
            .to_string()
            .contains("Not set up yet")
    );
    let status = async |who: &str, route: &str| {
        let path = format!("/employee/screens/{route}");
        w.call(who, Method::GET, &path, None).await.0
    };
    assert_eq!(status(&w.asha, "nothing").await, StatusCode::NOT_FOUND);
    assert_eq!(
        status(&w.asha, "attendance/x").await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let stranger = sso("x@other.com", false);
    assert!(status(&stranger, "home").await.is_client_error());
    w.h.drop().await;
}
