//! The Finance API end to end against MongoDB (`TEST_MONGODB_URI`): an admin (Priya) makes the money decisions, a
//! member (Dev) can read and keep the ledger but not decide. Records other portals send arrive as reactions would
//! write them.

use crate::Finance;
use crate::rules::today;
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::records::Actor;
use portal_engine::seal::{DEV_KEY, Sealer};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");
pub(crate) const ORG: &str = "acme";

/// The extension with a fixed sealing key.
fn test_finance() -> Finance {
    Finance {
        sealer: Sealer::from_base64(DEV_KEY, crate::bank::KEY_VAR).unwrap(),
        transit: Some(Sealer::from_base64(DEV_KEY, crate::gateway::KEY_VAR).unwrap()),
        payee: Some(Sealer::from_base64(DEV_KEY, crate::payee_accounts::KEY_VAR).unwrap()),
    }
}

pub(crate) struct World {
    pub h: Harness,
    pub priya: String,
    pub dev: String,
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
            .call(method, &format!("/api/o/{ORG}{path}"), body, Some(who))
            .await
    }

    pub async fn seed(&self, module: &str, values: Value) -> String {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(ORG, module, &values, None, &Actor::person("events@acme"))
            .await
            .unwrap_or_else(|e| panic!("seed {module}: {} {:?}", e.message, e.extra))
            .id
    }

    pub async fn values(&self, module: &str, id: &str) -> Map<String, Value> {
        self.h
            .records
            .get(ORG, module, id)
            .await
            .unwrap()
            .unwrap()
            .values
    }
}

pub(crate) async fn world() -> World {
    world_of(false).await
}

/// With `events`, Finance's own events wait in the outbox (`Harness::told`).
pub(crate) async fn world_of(events: bool) -> World {
    let ext = Arc::new(test_finance());
    let h = Harness::with_ext(DEFINITION, true, events, Some(ext)).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(
        ORG,
        "priya@acme.com",
        "admin",
        &["finance"],
        1,
    ))
    .await;
    h.send(member_event(ORG, "dev@acme.com", "member", &["finance"], 1))
        .await;
    World {
        h,
        priya: sso("priya@acme.com", false),
        dev: sso("dev@acme.com", false),
    }
}

#[tokio::test]
async fn settings_start_from_defaults_and_only_admins_change_them() {
    let w = world().await;
    let (s, got) = w.call(&w.dev, Method::GET, "/finance/settings", None).await;
    assert_eq!(s, StatusCode::OK, "{got}");
    assert_eq!(got["settings"]["gstPct"], 18);
    assert_eq!(got["settings"]["minWithdrawalPartner"], 1000);
    assert_eq!(got["id"], Value::Null);
    let (s, _) = w
        .call(
            &w.dev,
            Method::PUT,
            "/finance/settings",
            Some(json!({ "gstPct": 12 })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, bad) = w
        .call(
            &w.priya,
            Method::PUT,
            "/finance/settings",
            Some(json!({ "gstRegistered": true, "platformFeePct": 40 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(bad["fields"]["gstin"].is_string() && bad["fields"]["platformFeePct"].is_string());
    let (s, ok) = w
        .call(
            &w.priya,
            Method::PUT,
            "/finance/settings",
            Some(json!({ "gstRegistered": true, "gstin": "27aaaaa0000a1z2", "gstPct": 12 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{ok}");
    assert_eq!(ok["settings"]["gstin"], "27AAAAA0000A1Z2");
    assert_eq!(ok["settings"]["platformFeePct"], 5);
    let (_, again) = w
        .call(
            &w.priya,
            Method::PUT,
            "/finance/settings",
            Some(json!({ "partnerPayoutMode": "month-end" })),
        )
        .await;
    assert_eq!(again["settings"]["gstPct"], 12, "one save keeps the others");
    assert_eq!(again["id"], ok["id"]);
}

#[tokio::test]
async fn the_ledger_derives_compensation_and_takes_refunds() {
    let w = world().await;
    let body = json!({ "description": "Venue deposit", "date": "2026-12-01", "category": "event material", "amount": 1000,
        "paymentMethod": "UPI", "paidBy": "Dev", "compensatedAmount": 400, "compensationMethod": "bank transfer" });
    let (s, made) = w
        .call(&w.dev, Method::POST, "/finance/ledger", Some(body.clone()))
        .await;
    assert_eq!(s, StatusCode::OK, "{made}");
    let id = made["record"]["id"].as_str().unwrap().to_owned();
    assert_eq!(made["record"]["values"]["category"], "EVENT_MATERIAL");
    assert_eq!(made["record"]["values"]["compensationStatus"], "partial");
    assert_eq!(made["record"]["values"]["pendingCompensation"], 600.0);
    let (s, refund) = w
        .call(
            &w.dev,
            Method::POST,
            &format!("/finance/ledger/{id}/refunds"),
            Some(json!({ "date": "2026-12-03", "amount": 250, "note": "Part back" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{refund}");
    assert_eq!(refund["record"]["values"]["refundTotal"], 250.0);
    assert_eq!(refund["record"]["values"]["netAmount"], 750.0);
    let (s, too_much) = w
        .call(
            &w.dev,
            Method::POST,
            &format!("/finance/ledger/{id}/refunds"),
            Some(json!({ "date": "2026-12-03", "amount": 800 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        too_much["fields"]["amount"],
        "Refund cannot exceed the remaining expense amount."
    );
    // Shrinking the expense below its refunds is refused; paying it back in full marks it full.
    let version = refund["record"]["version"].as_i64().unwrap();
    let mut smaller = body.clone();
    smaller["amount"] = json!(200);
    smaller["compensatedAmount"] = json!(0);
    smaller["version"] = json!(version);
    let (s, _) = w
        .call(
            &w.dev,
            Method::PUT,
            &format!("/finance/ledger/{id}"),
            Some(smaller),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let mut full = body;
    full["compensatedAmount"] = json!(1000);
    full["version"] = json!(version);
    let (s, updated) = w
        .call(
            &w.dev,
            Method::PUT,
            &format!("/finance/ledger/{id}"),
            Some(full),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{updated}");
    assert_eq!(updated["record"]["values"]["compensationStatus"], "full");
    assert_eq!(
        updated["record"]["values"]["refundTotal"], 250.0,
        "refunds survive an edit"
    );
    let refund_id = updated["record"]["values"]["refunds"]
        .as_str()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap()[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (s, removed) = w
        .call(
            &w.dev,
            Method::DELETE,
            &format!("/finance/ledger/{id}/refunds/{refund_id}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{removed}");
    assert_eq!(removed["record"]["values"]["netAmount"], 1000.0);
    let (s, dash) = w
        .call(
            &w.dev,
            Method::GET,
            "/finance/ledger/dashboard?today=2026-12-12",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{dash}");
    assert_eq!(dash["dashboard"]["byStatus"]["full"]["count"], 1);
    assert_eq!(dash["dashboard"]["currentMonth"], 1000.0);
    assert_eq!(dash["summary"]["gross"], 1000.0);
}

#[tokio::test]
async fn expense_options_merge_saved_ones_over_the_defaults() {
    let w = world().await;
    w.seed("expense-options", json!({ "label": "Office rent", "kind": "category", "key": "RENT", "active": true, "sortOrder": 1 })).await;
    let (s, o) = w
        .call(&w.dev, Method::GET, "/finance/expense-options", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{o}");
    let rent = o["category"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == "RENT")
        .unwrap()
        .clone();
    assert_eq!(rent["label"], "Office rent");
    assert_eq!(rent["active"], true);
}

#[tokio::test]
async fn refunding_a_payment_logs_the_refund_and_updates_the_payment() {
    let w = world().await;
    let id = w.seed("payments", json!({ "reference": "PAY-1", "customer": "Kiran", "total": 1180, "roundOff": 0.4, "status": "success", "paidAt": "2026-12-02T10:00:00Z" })).await;
    let (s, _) = w
        .call(
            &w.dev,
            Method::POST,
            &format!("/finance/payments/{id}/refund"),
            Some(json!({ "amount": 100, "note": "Late delivery" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, bad) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/payments/{id}/refund"),
            Some(json!({ "amount": 2000, "note": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(bad["fields"]["amount"].is_string() && bad["fields"]["note"].is_string());
    let (s, done) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/payments/{id}/refund"),
            Some(json!({ "amount": 180, "note": "Late delivery" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(done["payment"]["values"]["status"], "partially-refunded");
    assert_eq!(done["refund"]["values"]["amount"], 180.0);
    assert_eq!(done["refund"]["values"]["payment"], id.as_str());
    let (_, rest) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/payments/{id}/refund"),
            Some(json!({ "amount": 1000, "note": "Cancelled" })),
        )
        .await;
    assert_eq!(rest["payment"]["values"]["status"], "refunded");
    let (s, offs) = w
        .call(
            &w.dev,
            Method::GET,
            "/finance/round-offs?from=2026-12-01&to=2026-12-31",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{offs}");
    assert_eq!(offs["total"], 0.4);
    assert_eq!(offs["rows"][0]["reference"], "PAY-1");
}

#[tokio::test]
async fn a_failed_payment_is_reviewed_then_refunded() {
    let w = world().await;
    let id = w.seed("failed-payments", json!({ "customer": "Kiran", "amount": 499, "verification": "captured", "mode": "refundable", "status": "open" })).await;
    let (s, bad) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/failed-payments/{id}/review"),
            Some(json!({ "decision": "rejected" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(bad["fields"]["note"].is_string());
    let (s, ok) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/failed-payments/{id}/review"),
            Some(json!({ "decision": "approved" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{ok}");
    assert_eq!(ok["record"]["values"]["status"], "approved");
    let (s, refunded) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/failed-payments/{id}/refund"),
            Some(json!({ "reference": "RF-9", "note": "Bank captured it twice" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{refunded}");
    assert_eq!(refunded["record"]["values"]["status"], "refunded");
    assert_eq!(refunded["refund"]["values"]["kind"], "failed-payment");
    assert_eq!(refunded["refund"]["values"]["amount"], 499.0);
}

#[tokio::test]
async fn a_payment_release_needs_a_funding_note_for_a_shortfall() {
    let w = world().await;
    let id = w.seed("payouts", json!({ "payee": "Studio Nine", "kind": "partner", "collected": 4000, "amountRequested": 5000, "status": "pending" })).await;
    let (s, _) = w
        .call(
            &w.dev,
            Method::POST,
            &format!("/finance/payouts/{id}/review"),
            Some(json!({ "status": "approved", "approvalType": "full" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, bad) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/payouts/{id}/review"),
            Some(json!({ "status": "approved", "approvalType": "full" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(bad["fields"]["fundingNote"].is_string());
    let (s, ok) = w.call(&w.priya, Method::POST, &format!("/finance/payouts/{id}/review"), Some(json!({ "status": "approved", "approvalType": "full", "fundingNote": "Marketing budget covers the gap" }))).await;
    assert_eq!(s, StatusCode::OK, "{ok}");
    assert_eq!(ok["record"]["values"]["fundingShortfall"], 1000.0);
    assert_eq!(ok["record"]["values"]["approvedAmount"], 5000.0);
    let (s, paid) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/payouts/{id}/paid"),
            Some(json!({ "reference": "UTR123" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{paid}");
    assert_eq!(paid["record"]["values"]["status"], "paid");
}

#[tokio::test]
async fn a_withdrawal_decision_is_logged_and_settled() {
    let w = world().await;
    let id = w.seed("withdrawals", json!({ "payee": "Ravi", "payeeType": "partner", "amountRequested": 3000, "method": "imps",
        "accountHolder": "Ravi Kumar", "accountNumber": "123456789012", "ifsc": "HDFC0001234", "accountVerified": false, "status": "pending" })).await;
    let (s, bad) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/withdrawals/{id}/decide"),
            Some(json!({ "decision": "partial", "approvedAmount": "3000", "reason": "Half now" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        bad["fields"]["approvedAmount"].is_string()
            && bad["fields"]["acknowledgeUnverifiedAccount"].is_string()
    );
    let (s, ok) = w.call(&w.priya, Method::POST, &format!("/finance/withdrawals/{id}/decide"), Some(json!({ "decision": "partial", "approvedAmount": "1500", "reason": "Half now", "acknowledgeUnverifiedAccount": true }))).await;
    assert_eq!(s, StatusCode::OK, "{ok}");
    assert_eq!(ok["record"]["values"]["status"], "partially-approved");
    assert_eq!(ok["record"]["values"]["approvedAmount"], 1500.0);
    let (s, _) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/withdrawals/{id}/decide"),
            Some(json!({ "decision": "reject", "reason": "Again" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "decided once");
    let (s, paid) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/withdrawals/{id}/settle"),
            Some(json!({ "outcome": "paid", "reference": "UTR77" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{paid}");
    let log: Value =
        serde_json::from_str(paid["record"]["values"]["log"].as_str().unwrap()).unwrap();
    assert_eq!(log.as_array().unwrap().len(), 2);
    assert_eq!(log[1]["action"], "paid");
}

#[tokio::test]
async fn send_money_goes_to_verified_accounts_or_checked_ones_once() {
    let w = world().await;
    let account = w.seed("withdrawals", json!({ "payee": "Studio Nine", "payeeType": "supplier", "amountRequested": 100, "method": "neft",
        "accountHolder": "Studio Nine LLP", "accountNumber": "99887766", "ifsc": "SBIN0000001", "accountVerified": true, "status": "paid" })).await;
    // The number was kept in full before sealing: the start seals it, once.
    let sealer = test_finance().sealer;
    assert_eq!(
        crate::bank::migrate(&w.h.records, &sealer).await.unwrap(),
        1
    );
    assert_eq!(
        crate::bank::migrate(&w.h.records, &sealer).await.unwrap(),
        0
    );
    let (_, list) = w.call(&w.dev, Method::GET, "/finance/accounts", None).await;
    assert_eq!(list["accounts"][0]["account"], "•••• 7766");
    let body = json!({ "requestId": "req-1", "recipient": "Studio Nine", "accountId": account, "amount": "2500", "category": "adjustment", "reason": "Overcharged in November" });
    let (s, _) = w
        .call(
            &w.dev,
            Method::POST,
            "/finance/transfers",
            Some(body.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, sent) = w
        .call(
            &w.priya,
            Method::POST,
            "/finance/transfers",
            Some(body.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{sent}");
    assert_eq!(sent["record"]["values"]["accountNumber"], "•••• 7766");
    let show = format!(
        "/finance/transfers/{}/account",
        sent["record"]["id"].as_str().unwrap()
    );
    let (s, _) = w.call(&w.dev, Method::POST, &show, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "members see only the tail");
    let (s, full) = w.call(&w.priya, Method::POST, &show, None).await;
    assert_eq!(s, StatusCode::OK, "{full}");
    assert_eq!(full["accountNumber"], "99887766");
    let seen =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(portal_engine::vault::REVEALS)
            .find_one(mongodb::bson::doc! { "by": "priya@acme.com", "module": "transfers" })
            .await
            .unwrap();
    assert!(seen.is_some(), "every look is recorded");
    assert_eq!(sent["record"]["values"]["customAccount"], false);
    let (_, again) = w
        .call(&w.priya, Method::POST, "/finance/transfers", Some(body))
        .await;
    assert_eq!(again["repeated"], true);
    assert_eq!(again["record"]["id"], sent["record"]["id"]);
    let custom = json!({ "requestId": "req-2", "recipient": "Asha", "method": "upi", "upiId": "asha@okbank", "amount": "10",
        "category": "reimbursement", "reason": "Cab to client", "acknowledgeCustom": false });
    let (s, bad) = w
        .call(&w.priya, Method::POST, "/finance/transfers", Some(custom))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(bad["fields"]["acknowledgeCustom"].is_string());
    let id = sent["record"]["id"].as_str().unwrap();
    let (s, settled) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/transfers/{id}/settle"),
            Some(json!({ "outcome": "paid", "reference": "UTR1" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{settled}");
    assert_eq!(settled["record"]["values"]["status"], "paid");
    let (s, _) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/transfers/{id}/settle"),
            Some(json!({ "outcome": "failed", "note": "x" })),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a paid transfer can only be reversed"
    );
}

#[tokio::test]
async fn payroll_from_hr_is_released_or_sent_back() {
    let w = world().await;
    let run = json!({ "month": "2026-12", "status": "awaiting-release", "employees": 12, "held": 1, "gross": 900000, "deductions": 90000, "net": 810000, "employer": 30000 });
    let id = w.seed("payroll", run.clone()).await;
    let (s, bad) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/payroll/{id}/release"),
            Some(json!({ "payOn": add_days(&today(), 61) })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(bad["fields"]["payOn"].is_string());
    let (s, ok) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/payroll/{id}/release"),
            Some(json!({ "payOn": today(), "note": "On time" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{ok}");
    assert_eq!(ok["record"]["values"]["status"], "released");
    assert_eq!(ok["record"]["values"]["releasedBy"], "priya@acme.com");
    let other = w.seed("payroll", run).await;
    let (s, _) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/payroll/{other}/return"),
            Some(json!({ "note": "" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, back) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/payroll/{other}/return"),
            Some(json!({ "note": "Two held salaries are wrong" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{back}");
    assert_eq!(w.values("payroll", &other).await["status"], "returned");
}

#[tokio::test]
async fn closing_a_rental_settles_its_money_with_the_settings() {
    let w = world().await;
    let id = w.seed("rentals", json!({ "item": "Projector", "rentAmount": 333, "depositAmount": 1000, "status": "booked" })).await;
    w.call(
        &w.priya,
        Method::PUT,
        "/finance/settings",
        Some(json!({ "rentalCommissionPct": 12.5 })),
    )
    .await;
    let (s, bad) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/rentals/{id}/close"),
            Some(json!({ "outcome": "damaged" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    let (s, closed) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/rentals/{id}/close"),
            Some(json!({ "outcome": "damaged", "damageClaim": 250 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{closed}");
    let v = &closed["record"]["values"];
    assert_eq!(v["commissionAmount"], 41.63);
    assert_eq!(v["refundDue"], 750.0);
    assert_eq!(v["ownerAmount"], 541.37);
    // With no payment to go back to, it waits for a person.
    assert_eq!(v["refundStatus"], "in-payment");
}

#[tokio::test]
async fn the_profit_calculator_computes_and_saves() {
    let w = world().await;
    let (s, r) = w
        .call(
            &w.dev,
            Method::POST,
            "/finance/profit/calculate",
            // The money.rs sample: 30 units at 1000, one free, and three expenses.
            Some(json!({ "entries": [{ "freeUnits": 1, "expenses": [
                { "key": "e1", "label": "Refreshments", "amount": 600, "borneBy": "business" },
                { "key": "e2", "label": "Travel", "amount": 1000.5, "borneBy": "partner" },
                { "key": "e3", "label": "Cleaning", "amount": 100, "borneBy": "supplier" }
            ] }] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["results"][0]["collectionTotal"], 29000.0);
    assert_eq!(r["results"][0]["businessNet"], 3593.93);
    let (s, saved) = w
        .call(
            &w.dev,
            Method::POST,
            "/finance/profit-scenarios",
            Some(json!({ "name": "Workshop x3", "entries": [{ "batches": 3 }, {}] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["record"]["values"]["kind"], "multi");
    assert_eq!(saved["record"]["values"]["batches"], 4);
    let (s, _) = w
        .call(
            &w.dev,
            Method::POST,
            "/finance/profit-scenarios",
            Some(json!({ "name": "", "entries": [] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn the_startup_dashboard_reads_payments_and_spend() {
    let w = world().await;
    w.seed("payments", json!({ "reference": "P1", "customerEmail": "a@x.com", "total": 2000, "fee": 100, "status": "success", "paidAt": "2026-12-03T09:00:00Z" })).await;
    w.seed("payments", json!({ "reference": "P2", "customerEmail": "b@x.com", "total": 500, "status": "failed", "paidAt": "2026-12-04T09:00:00Z" })).await;
    w.seed("ledger", json!({ "description": "Ads", "date": "2026-12-05", "category": "MARKETING", "amount": 700, "paymentMethod": "CARD", "compensationStatus": "full" })).await;
    w.call(
        &w.priya,
        Method::PUT,
        "/finance/settings",
        Some(json!({ "cashInBank": 50000, "fixedExpensesMonthly": 10000 })),
    )
    .await;
    let (s, d) = w
        .call(
            &w.dev,
            Method::GET,
            "/finance/startup?from=2026-12-01&to=2026-12-31&today=2026-12-12",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(d["metrics"]["total_revenue"]["value"], 2000.0);
    assert_eq!(d["metrics"]["failed_payments"]["value"], 1.0);
    assert_eq!(d["metrics"]["total_expenses"]["value"], 700.0);
    assert_eq!(
        d["metrics"]["gross_profit"]["value"], 100.0,
        "the platform fee kept"
    );
    assert_eq!(d["settings"]["cashInBank"], 50000.0);
    let (s, _) = w
        .call(
            &w.dev,
            Method::GET,
            "/finance/startup?from=2026-12-31&to=2026-12-01",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn less_than_was_claimed_can_be_approved_with_a_reason() {
    let w = world().await;
    let id = w.seed("expenses", json!({ "description": "Dinner", "amount": 1200.5, "category": "meals", "date": "2026-12-01", "submittedBy": "asha@acme.com", "status": "submitted" })).await;
    let url = format!("/finance/expenses/{id}/review");
    for (body, field) in [
        (
            json!({ "decision": "approved", "approvedAmount": 1200.51, "note": "x" }),
            "approvedAmount",
        ),
        (
            json!({ "decision": "approved", "approvedAmount": 0, "note": "x" }),
            "approvedAmount",
        ),
        (
            json!({ "decision": "approved", "approvedAmount": 1000.1 }),
            "note",
        ),
    ] {
        let (s, bad) = w.call(&w.priya, Method::POST, &url, Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(bad["fields"][field].is_string(), "{bad}");
    }
    let part = json!({ "decision": "approved", "approvedAmount": 1000.1, "note": "No alcohol" });
    let (s, ok) = w.call(&w.priya, Method::POST, &url, Some(part)).await;
    assert_eq!(s, StatusCode::OK, "{ok}");
    let v = &ok["record"]["values"];
    assert_eq!(
        (&v["amount"], &v["approvedAmount"]),
        (&json!(1200.5), &json!(1000.1))
    );
    let note = v["reviewNote"].as_str().unwrap();
    assert!(
        note.starts_with("Approved ") && note.ends_with(". No alcohol"),
        "{note}"
    );
    // What is left to pay is the approved part.
    let (_, sums) = w
        .call(&w.priya, Method::GET, "/finance/expenses/summary", None)
        .await;
    assert_eq!(sums["approved"]["total"], 1000.1);
    w.h.drop().await;
}

#[tokio::test]
async fn expense_claims_are_reviewed_then_paid_by_admins() {
    let w = world().await;
    let id = w.seed("expenses", json!({ "description": "Client lunch", "amount": 1200, "category": "meals", "date": "2026-12-01", "submittedBy": "asha@acme.com", "status": "submitted" })).await;
    let (s, _) = w
        .call(
            &w.dev,
            Method::POST,
            &format!("/finance/expenses/{id}/review"),
            Some(json!({ "decision": "approved" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, bad) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/expenses/{id}/review"),
            Some(json!({ "decision": "rejected" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(bad["fields"]["note"].is_string());
    let (s, ok) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/expenses/{id}/review"),
            Some(json!({ "decision": "approved" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{ok}");
    let (s, paid) = w
        .call(
            &w.priya,
            Method::POST,
            &format!("/finance/expenses/{id}/paid"),
            Some(json!({ "paidOn": "2026-12-10", "reference": "NEFT-1" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{paid}");
    assert_eq!(paid["record"]["values"]["status"], "paid");
}

#[tokio::test]
async fn alert_rules_queue_alert_messages_and_take_the_send_result() {
    use portal_engine::events::Envelope;
    let w = world().await;
    w.seed(
        "alert-rules",
        json!({ "name": "Big withdrawals", "event": "withdrawal-requested", "channel": "slack", "destination": "#finance", "minAmount": 1000 }),
    )
    .await;
    w.seed(
        "alert-rules",
        json!({ "name": "Off", "event": "withdrawal-requested", "channel": "email", "destination": "cfo@acme.com", "enabled": false }),
    )
    .await;
    let withdrawal = |id: &str, amount: f64| {
        Envelope::new(
            "finance.withdrawals.created",
            "finance",
            ORG,
            "dev@acme.com",
            0,
            json!({ "id": id, "title": "Ravi", "values": { "payee": "Ravi", "amountRequested": amount, "status": "pending" }, "changed": ["payee", "amountRequested", "status"], "source": null }),
        )
    };
    w.h.send(withdrawal("w-small", 500.0)).await;
    w.h.send(withdrawal("w-big", 2500.0)).await;
    w.h.send(withdrawal("w-big", 2500.0)).await;
    let queued =
        w.h.records
            .all(ORG, "alert-messages", &Map::new())
            .await
            .unwrap();
    assert_eq!(queued.len(), 1, "one rule, above its minimum, once");
    let a = &queued[0];
    assert_eq!(a.values["channel"], "slack");
    assert_eq!(a.values["to"], "#finance");
    assert_eq!(a.values["event"], "withdrawal-requested");
    assert_eq!(a.values["status"], "queued");
    assert_eq!(a.values["record"], "withdrawals:w-big");
    assert_eq!(a.values["rule"], "Big withdrawals");

    // Communications posted it and says so.
    w.h.send(Envelope::new(
        "communications.slack-messages.updated",
        "communications",
        ORG,
        "integrations@events",
        0,
        json!({ "id": "m1", "title": "x", "values": { "status": "sent", "sentAt": "2026-12-12T10:00:00Z" }, "changed": ["status"], "source": format!("finance.alert-messages:{}", a.id) }),
    ))
    .await;
    let sent = w.values("alert-messages", &a.id).await;
    assert_eq!(sent["status"], "sent");
    assert!(
        sent["sentAt"]
            .as_str()
            .unwrap()
            .starts_with("2026-12-12T10:00:00")
    );
}

/// Payment releases, withdrawals, failed payments and rentals take no generic writes: a status or a decision set by
/// hand is refused, and a new request starts undecided whatever it says.
#[tokio::test]
async fn requests_start_undecided_and_take_no_generic_writes() {
    let w = world().await;
    let forged = json!({ "values": { "payee": "Asha", "payeeEmail": "asha@acme.com", "kind": "partner",
        "description": "November", "amountRequested": 5000, "status": "paid", "approvedAmount": 5000,
        "payoutReference": "UTR-FAKE" } });
    let (s, err) = w
        .call(&w.dev, Method::POST, "/m/payouts", Some(forged.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{err}");
    let (s, made) = w
        .call(&w.dev, Method::POST, "/finance/new/payouts", Some(forged))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    assert_eq!(made["values"]["status"], "pending");
    assert!(made["values"]["payoutReference"].is_null());
    let id = made["id"].as_str().unwrap();
    let mut values = made["values"].clone();
    values["status"] = json!("approved");
    let (s, _) = w
        .call(
            &w.priya,
            Method::PUT,
            &format!("/m/payouts/{id}"),
            Some(json!({ "values": values, "version": made["version"] })),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "even an admin decides through the review"
    );
    let (s, _) = w
        .call(
            &w.dev,
            Method::POST,
            &format!("/m/payouts/{id}/restore"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let w_req = json!({ "values": { "payee": "Ravi", "payeeEmail": "ravi@acme.com", "payeeType": "partner",
        "amountRequested": 2000, "method": "upi", "upiId": "ravi@upi", "accountVerified": true, "status": "approved" } });
    let (s, member_made) = w
        .call(
            &w.dev,
            Method::POST,
            "/finance/new/withdrawals",
            Some(w_req.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{member_made}");
    assert_eq!(member_made["values"]["status"], "pending");
    assert_eq!(
        member_made["values"]["accountVerified"], false,
        "only admins vouch for an account"
    );
    let (_, admin_made) = w
        .call(
            &w.priya,
            Method::POST,
            "/finance/new/withdrawals",
            Some(w_req),
        )
        .await;
    assert_eq!(admin_made["values"]["accountVerified"], true);
    let (s, _) = w
        .call(
            &w.dev,
            Method::POST,
            "/finance/new/ledger",
            Some(json!({ "values": {} })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn a_withdrawal_keeps_only_the_tail_of_its_account() {
    let w = world().await;
    let ask = |number: &str| {
        json!({ "values": { "payee": "Ravi", "payeeEmail": "ravi@acme.com", "payeeType": "partner", "amountRequested": 2000,
        "method": "imps", "accountHolder": "Ravi Kumar", "accountNumber": number, "ifsc": "HDFC0001234" } })
    };
    let (s, e) = w
        .call(
            &w.dev,
            Method::POST,
            "/finance/new/withdrawals",
            Some(ask("•••• 9012")),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "a masked number: {e}");
    assert!(e["fields"]["accountNumber"].is_string());
    let (s, made) = w
        .call(
            &w.dev,
            Method::POST,
            "/finance/new/withdrawals",
            Some(ask("123456789012")),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    assert_eq!(made["values"]["accountNumber"], "•••• 9012");
    let id = made["id"].as_str().unwrap();
    let show = format!("/finance/withdrawals/{id}/account");
    let (s, full) = w.call(&w.priya, Method::POST, &show, None).await;
    assert_eq!(
        (s, full["accountNumber"].clone()),
        (StatusCode::OK, json!("123456789012"))
    );

    // A payout account without a number on file cannot be opened or paid into.
    let empty = w.seed("withdrawals", json!({ "payee": "Old", "payeeType": "partner", "amountRequested": 100, "method": "imps",
        "accountHolder": "Old Payee", "accountNumber": "•••• 1111", "ifsc": "HDFC0001234", "accountVerified": true, "status": "paid" })).await;
    let show = format!("/finance/withdrawals/{empty}/account");
    let (s, _) = w.call(&w.priya, Method::POST, &show, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, e) = w
        .call(
            &w.priya,
            Method::POST,
            "/finance/transfers",
            Some(json!({ "requestId": "r1", "recipient": "Old", "accountId": empty, "amount": "10", "category": "other", "reason": "Test payment" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(e["fields"]["accountId"].is_string());
    w.h.drop().await;
}

#[tokio::test]
async fn finance_people_do_not_decide_their_own_money_when_someone_else_can() {
    let w = world().await;
    w.h.send(member_event(ORG, "omar@acme.com", "owner", &[], 1))
        .await;
    let claim = w.seed("expenses", json!({ "description": "Cab", "amount": 300, "category": "travel", "date": "2026-12-01", "submittedBy": "Priya@acme.com", "status": "submitted" })).await;
    let release = w.seed("payouts", json!({ "payee": "Priya", "payeeEmail": "priya@acme.com", "kind": "partner", "collected": 4000, "amountRequested": 100, "status": "pending" })).await;
    let withdrawal = w.seed("withdrawals", json!({ "payee": "Priya", "payeeEmail": "priya@acme.com", "payeeType": "partner", "amountRequested": 3000, "method": "upi", "upiId": "priya@upi", "accountVerified": true, "status": "pending" })).await;
    let omar = sso("omar@acme.com", false);
    let paid = json!({ "outcome": "paid", "reference": "UTR1" });
    for (path, body) in [
        (
            format!("/finance/expenses/{claim}/review"),
            json!({ "decision": "approved" }),
        ),
        (
            format!("/finance/expenses/{claim}/paid"),
            json!({ "paidOn": "2026-12-10" }),
        ),
        (
            format!("/finance/payouts/{release}/review"),
            json!({ "status": "approved", "approvalType": "full" }),
        ),
        (format!("/finance/payouts/{release}/paid"), paid.clone()),
        (
            format!("/finance/withdrawals/{withdrawal}/decide"),
            json!({ "decision": "approve" }),
        ),
        (format!("/finance/withdrawals/{withdrawal}/settle"), paid),
    ] {
        let (s, e) = w
            .call(&w.priya, Method::POST, &path, Some(body.clone()))
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}: {e}");
        let (s, e) = w.call(&omar, Method::POST, &path, Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{path}: {e}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn an_approved_failed_payment_is_refunded_over_mcp() {
    let w = world().await;
    let id = w.seed("failed-payments", json!({ "customer": "Kiran", "amount": 499, "verification": "captured", "mode": "refundable", "status": "approved" })).await;
    let mut mcp = w.h.mcp().await;
    let done = mcp
        .call("refund_failed_payment", json!({ "org": "acme", "reason": "Captured twice", "confirm": true, "id": id, "reference": "RF-1", "note": "Sent back" }))
        .await
        .unwrap();
    assert_eq!(done["record"]["values"]["status"], "refunded");
    w.h.drop().await;
}
