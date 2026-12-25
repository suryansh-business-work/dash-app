//! What people ask for in the employee app (see `screens_asks.rs`): each form is filled in and sent as the phone does.

use crate::tests::{ORG, World, world};
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode};
use dashapp_sdui::testing::{pressed, submit, words};
use portal_engine::testing::sso;
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";
const GONE: StatusCode = StatusCode::NOT_FOUND;
const KINDS: [(&str, &str); 4] = [
    ("team", "requests"),
    ("expense", "expense-claims"),
    ("bank", "bank-changes"),
    ("help", "tickets"),
];

impl World {
    async fn sees(&self, who: &str, route: &str) -> Value {
        let (s, v) = self.opens(who, route).await;
        assert_eq!(s, StatusCode::OK, "{route}: {v}");
        v
    }

    async fn opens(&self, who: &str, route: &str) -> (StatusCode, Value) {
        let path = format!("/employee/screens/{route}");
        self.call(who, Method::GET, &path, None).await
    }

    /// Types into a screen of Asha's and presses its button.
    async fn sends(&self, route: &str, label: &str, typed: Value) -> (StatusCode, Value) {
        let screen = self.sees(&self.asha, route).await;
        let (method, url, body) = submit(&screen, label, &typed);
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        self.h
            .call(method, &url, Some(body), Some(&self.asha))
            .await
    }

    async fn sends_well(&self, route: &str, label: &str, typed: Value) -> Value {
        let (s, v) = self.sends(route, label, typed).await;
        assert!(s.is_success(), "{route}, {label}: {s} {v}");
        v
    }

    /// The route of her newest request of a kind, from the button in the list.
    async fn newest(&self, kind: &str, module: &str) -> String {
        let (_, all) = self
            .call(
                &self.asha,
                Method::GET,
                &format!("/me/records/{module}"),
                None,
            )
            .await;
        let route = format!(
            "requests/{kind}/{}",
            all["items"][0]["id"].as_str().unwrap()
        );
        let list = words(&self.sees(&self.asha, "requests").await);
        assert!(list.contains(&route), "{list}");
        route
    }

    /// A picture taken for the `capture` field of a form.
    async fn photo(&self, route: &str) -> Value {
        let screen = words(&self.sees(&self.asha, route).await);
        let url = screen.split('"').find(|p| p.contains("/files?"));
        let (s, kept) = self
            .h
            .upload(url.unwrap(), "photo.png", PNG, Some(&self.asha))
            .await;
        assert!(s.is_success(), "{kept}");
        kept
    }

    /// How opening an address of a screen ends, and how the file begins.
    async fn file(&self, who: &str, url: &str) -> (StatusCode, Vec<u8>) {
        let res = self
            .h
            .raw(Method::GET, url, Body::empty(), None, Some(who))
            .await;
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        (status, bytes[..4.min(bytes.len())].to_vec())
    }
}

fn url_of(screen: &Value, label: &str) -> String {
    let press = pressed(screen, label);
    assert_eq!(press[0]["type"], "openUrl");
    press[0]["url"].as_str().unwrap().to_owned()
}

fn has(screen: &Value, parts: &[&str]) {
    let shown = words(screen);
    for part in parts {
        assert!(shown.contains(part), "{part}: {shown}");
    }
}

#[tokio::test]
async fn a_request_to_the_team_is_sent_answered_and_taken_back() {
    let w = world().await;
    has(
        &w.sees(&w.asha, "requests").await,
        &["No requests yet", "Claim an expense", "Ask for leave"],
    );
    // The attendance page opens the form for a corrected day.
    let days = w.sees(&w.asha, "attendance").await;
    let go = pressed(&days, "Correct my attendance");
    assert_eq!(go[0]["route"], "requests/new/team/attendance");
    let form = "requests/new/team/attendance";
    let first = w.sees(&w.asha, form).await;
    assert_eq!(first["state"]["ask.type"], "attendance");
    let plain = w.sees(&w.asha, "requests/new/team").await;
    assert_eq!(plain["state"]["ask.type"], "");
    let (s, v) = w
        .sends("requests/new/team", "Send request", json!({}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["fields"]["title"].is_string() && v["fields"]["type"].is_string());

    let typed = json!({ "ask.title": "I was here on Monday", "ask.neededBy": "2099-01-05", "ask.details": "Forgot to mark" });
    w.sends_well(form, "Send request", typed).await;
    let route = w.newest("team", "requests").await;
    let one = w.sees(&w.asha, &route).await;
    has(
        &one,
        &[
            "I was here on Monday",
            "Open",
            "Correct my attendance",
            "5 January 2099",
            "Forgot to mark",
        ],
    );
    // The manager's answer shows.
    let id = route.rsplit('/').next().unwrap();
    let no = json!({ "decision": "declined", "note": "Ask HR first" });
    let path = format!("/me/team/requests/{id}/decision");
    let (s, v) = w.call(&w.meera, Method::POST, &path, Some(no)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    has(
        &w.sees(&w.asha, &route).await,
        &["Declined", "Manager: Ask HR first"],
    );

    w.sends_well(&route, "Take it back", json!({})).await;
    let done = w.sees(&w.asha, &route).await;
    has(&done, &["Withdrawn"]);
    assert!(!words(&done).contains("Take it back"));
    has(&w.sees(&w.asha, "requests").await, &["Withdrawn"]);
    w.h.drop().await;
}

#[tokio::test]
async fn an_expense_is_claimed_with_a_photo_and_taken_back() {
    let w = world().await;
    let form = "requests/new/expense";
    let typed = json!({ "claim.description": "Cab", "claim.date": "2024-05-02", "claim.amount": "0", "claim.category": "travel" });
    let (s, v) = w.sends(form, "Send claim", typed.clone()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["fields"]["amount"], "Enter an amount greater than 0");

    let mut typed = typed;
    typed["claim.amount"] = json!("1,250.50");
    typed["claim.bill"] = w.photo(form).await;
    let made = w.sends_well(form, "Send claim", typed).await;
    assert_eq!(made["values"]["amount"], 1250.5);
    assert_eq!(made["values"]["employee"], "asha@acme.com");
    has(
        &w.sees(&w.asha, "requests").await,
        &["Expense claims", "Submitted · ₹1,250.50"],
    );
    let route = w.newest("expense", "expense-claims").await;
    let one = w.sees(&w.asha, &route).await;
    has(
        &one,
        &["EXP-00001", "Travel", "2 May 2024", "Finance is told"],
    );
    let bill = url_of(&one, "Open the file");
    assert!(bill.starts_with(&format!("/api/o/{ORG}/files/")), "{bill}");
    let (s, bytes) = w.file(&w.asha, &bill).await;
    assert_eq!((s, &bytes[..]), (StatusCode::OK, &PNG[..4]));
    assert_eq!(w.file(&w.ravi, &bill).await.0, GONE);

    w.sends_well(&route, "Take it back", json!({})).await;
    let done = w.sees(&w.asha, &route).await;
    has(&done, &["Withdrawn"]);
    assert!(!words(&done).contains("Take it back"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_new_salary_account_is_asked_for_once_and_taken_back() {
    let w = world().await;
    let form = "requests/new/bank";
    let ask = "Ask HR to change it";
    let (s, v) = w.sends(form, ask, json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["fields"]["proof"].is_string(), "{v}");
    let typed = json!({ "bank.accountName": "Asha Rao", "bank.accountNumber": "999988887777", "bank.confirmNumber": "999988887777",
        "bank.ifsc": "ICIC0004321", "bank.proof": w.photo(form).await });
    w.sends_well(form, ask, typed).await;
    let route = w.newest("bank", "bank-changes").await;
    let one = w.sees(&w.asha, &route).await;
    has(&one, &["•••• 7777", "ICIC0004321", "Pending"]);
    assert!(!one.to_string().contains("999988887777"));
    has(
        &w.sees(&w.asha, form).await,
        &["You already have a change that waits for HR"],
    );
    w.sends_well(&route, "Take it back", json!({})).await;
    has(&w.sees(&w.asha, &route).await, &["Withdrawn"]);
    assert!(words(&w.sees(&w.asha, form).await).contains(ask));

    // Who left keeps their account, and somebody without a record has none.
    w.change(
        ("profiles", "email", "asha@acme.com"),
        "status",
        json!("exited"),
    )
    .await;
    has(&w.sees(&w.asha, form).await, &["read-only"]);
    let boss = w.boss().await;
    has(&w.sees(&boss, form).await, &["Not set up yet"]);
    w.h.drop().await;
}

#[tokio::test]
async fn a_help_ticket_is_asked_answered_escalated_and_closed() {
    let w = world().await;
    let boss = w.boss().await;
    let form = "requests/new/help";
    let typed = json!({ "help.subject": "The laptop beeps", "help.category": "it", "help.description": "Since today" });
    w.sends_well(form, "Send", typed).await;
    let route = w.newest("help", "tickets").await;
    let first = w.sees(&w.asha, &route).await;
    has(&first, &["TKT-00001", "Since today", "Is it urgent?"]);
    assert!(!words(&first).contains("Take it back"));

    let urgent = "Tell the whole help desk";
    let why = json!({ "urgent.reason": "I cannot work" });
    w.sends_well(&route, urgent, why).await;
    let told = w.sees(&w.asha, &route).await;
    has(&told, &["This cannot wait", "I cannot work"]);
    assert!(!words(&told).contains(urgent));

    // The desk gives it to Ravi and takes it back, answers with a file, and adds a note for itself.
    let id = route.rsplit('/').next().unwrap();
    let (s, kept) =
        w.h.upload(&format!("/api/o/{ORG}/files"), "how.png", PNG, Some(&boss))
            .await;
    assert!(s.is_success(), "{kept}");
    for (what, body) in [
        ("handler", json!({ "assignee": "ravi@acme.com" })),
        ("handler", json!({ "assignee": "" })),
        (
            "replies",
            json!({ "text": "Press the button", "files": [kept] }),
        ),
        (
            "replies",
            json!({ "text": "Old battery", "internal": true }),
        ),
    ] {
        let path = format!("/me/tickets/{id}/{what}");
        let (s, v) = w.call(&boss, Method::POST, &path, Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    let now = w.sees(&w.asha, &route).await;
    has(
        &now,
        &[
            "Given to Ravi Kumar",
            "Given back to the help desk",
            "Press the button",
        ],
    );
    assert!(!words(&now).contains("Old battery"), "the desk's own note");
    let file = url_of(&now, "how.png");
    assert_eq!(w.file(&w.asha, &file).await.1, &PNG[..4]);
    assert_eq!(w.file(&w.meera, &file).await.0, GONE);

    let thanks = json!({ "reply.text": "It works" });
    w.sends_well(&route, "Send", thanks).await;
    w.sends_well(&route, "Close the ticket", json!({})).await;
    let closed = w.sees(&w.asha, &route).await;
    has(&closed, &["It works", "Now closed", "Open it again"]);
    assert!(!words(&closed).contains("Your answer"));
    w.sends_well(&route, "Open it again", json!({})).await;
    has(&w.sees(&w.asha, &route).await, &["Your answer"]);
    w.h.drop().await;
}

#[tokio::test]
async fn nobody_opens_the_requests_of_somebody_else() {
    let w = world().await;
    let boss = w.boss().await;
    let of = [
        json!({ "title": "Secret", "type": "it", "priority": "medium", "status": "open" }),
        json!({ "description": "Secret", "amount": 5, "category": "travel", "date": "2024-01-01", "status": "submitted" }),
        json!({ "accountName": "Secret", "accountNumber": "•••• 1", "ifsc": "ICIC0004321", "status": "pending" }),
        json!({ "subject": "Secret", "category": "it", "priority": "low", "description": "Secret", "status": "open" }),
    ];
    for ((kind, module), mut mine) in KINDS.into_iter().zip(of) {
        mine["employee"] = json!("asha@acme.com");
        let id = w.seed(module, mine).await;
        let route = format!("requests/{kind}/{id}");
        w.sees(&w.asha, &route).await;
        for who in [&w.ravi, &w.meera, &boss] {
            assert_eq!(w.opens(who, &route).await.0, GONE, "{route}");
        }
        if module != "tickets" {
            let back = format!("/me/{module}/{id}/withdraw");
            let (s, _) = w.call(&w.ravi, Method::POST, &back, None).await;
            assert_eq!(s, GONE, "{back}");
        }
        let missing = format!("requests/{kind}/none");
        assert_eq!(w.opens(&w.asha, &missing).await.0, GONE);
    }
    let others = words(&w.sees(&w.ravi, "requests").await);
    assert!(others.contains("No requests yet"), "{others}");
    for route in ["requests/x/1", "requests/new/x", "requests/team/1/2"] {
        assert_eq!(w.opens(&w.asha, route).await.0, GONE, "{route}");
    }
    let stranger = sso("x@other.com", false);
    assert!(w.opens(&stranger, "requests").await.0.is_client_error());
    w.h.drop().await;
}

#[tokio::test]
async fn the_pay_screen_opens_the_own_published_payslip_only() {
    let w = world().await;
    let line = |published: bool| {
        json!({ "title": "Asha Rao", "month": "2026-11", "employeeEmail": "asha@acme.com", "employeeCode": "EMP-1",
            "published": published, "gross": 50_000, "net": 45_000, "deductions": 5_000, "payOn": "2026-11-30" })
    };
    let changed = "hr.payroll-lines.updated";
    // A draft of HR's never reaches the app.
    w.event(changed, &["gross"], None, line(false)).await;
    has(&w.sees(&w.asha, "pay").await, &["No payslips yet"]);
    w.event(changed, &["published"], None, line(true)).await;
    let url = url_of(&w.sees(&w.asha, "pay").await, "Open PDF");
    assert!(url.starts_with(&format!("/api/o/{ORG}/me/payslips/")));
    let (s, bytes) = w.file(&w.asha, &url).await;
    assert_eq!((s, &bytes[..]), (StatusCode::OK, &b"%PDF"[..]));
    let boss = w.boss().await;
    for who in [&w.ravi, &w.meera, &boss] {
        assert_eq!(w.file(who, &url).await.0, GONE);
        assert!(!words(&w.sees(who, "pay").await).contains("payslips/"));
    }
    w.h.drop().await;
}
