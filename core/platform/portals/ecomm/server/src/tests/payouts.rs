//! Seller payouts: what is owed after delivery, the payout and its settled orders, Finance's word and the tools.

use super::tools::Tools;
use super::vendors::num;
use super::*;
use portal_engine::events::Envelope;

const SOFIA: &str = "sofia@acme.com";

impl World {
    /// A seller with one product on sale (price 100, commission 10%) and one delivered order of two pieces.
    async fn owed_seller(&self) -> (String, String) {
        let (cookie, id) = self.seller(SOFIA, "Zed Ceramics").await;
        self.listed(&cookie, "Mug", "ZM", 100).await;
        self.delivered(&[("ZM", 2)]).await;
        (cookie, id)
    }

    async fn finance_says(&self, payout: &str, values: Value, source: &str) {
        let data = json!({ "id": "fp1", "title": "x", "values": values, "changed": ["status"],
            "source": format!("ecomm.vendor-payouts:{payout}") });
        self.h
            .send(Envelope::new(
                "finance.payouts.updated",
                source,
                ORG,
                "ravi@acme.com",
                0,
                data,
            ))
            .await;
    }
}

#[tokio::test]
async fn a_seller_is_paid_what_delivered_orders_owe_once() {
    let w = shop().await;
    let (cookie, id) = w.owed_seller().await;
    w.order(&[("ZM", 1)], true).await;
    let owed = w.get(&format!("/vendors/{id}/owed")).await;
    assert_eq!(
        (
            owed["count"].clone(),
            num(&owed["sales"]),
            num(&owed["commission"]),
            num(&owed["net"])
        ),
        (json!(1), 200.0, 20.0, 180.0)
    );
    let past = w.get(&format!("/vendors/{id}/owed?until=2000-01-01")).await;
    assert_eq!(past["count"], json!(0));
    let pay = format!("/vendors/{id}/payouts");
    let (s, v) = w
        .call(
            &w.owner,
            Method::GET,
            &format!("/vendors/{id}/owed?until=x"),
            None,
        )
        .await;
    assert_eq!(s, INVALID, "{v}");
    let (s, _) = w.post(&pay, json!({})).await;
    assert_eq!(s, FORBIDDEN);
    for (body, field) in [
        (json!({ "fee": 500 }), "fee"),
        (json!({ "fee": -1 }), "fee"),
        (json!({ "until": "31/12" }), "until"),
    ] {
        let (s, v) = w.call(&w.owner, Method::POST, &pay, Some(body)).await;
        assert_eq!(s, INVALID, "{v}");
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let p = w
        .managed(&pay, json!({ "fee": 5, "note": "December" }))
        .await;
    assert_eq!(
        (
            p["status"].clone(),
            num(&p["net"]),
            num(&p["fee"]),
            p["count"].clone()
        ),
        (json!("pending"), 175.0, 5.0, json!(1))
    );
    assert!(p["number"].as_str().unwrap().starts_with("SP-"));
    assert_eq!(w.events("ecomm.vendor-payouts.created").await, 1);
    let (s, v) = w.call(&w.owner, Method::POST, &pay, Some(json!({}))).await;
    assert_eq!(s, CONFLICT, "{v}");
    assert_eq!(
        w.get(&format!("/vendors/{id}/owed")).await["count"],
        json!(0)
    );

    let pid = p["id"].as_str().unwrap().to_owned();
    let all = w.get("/vendor-payouts?status=pending").await;
    assert_eq!(
        (all["total"].clone(), all["counts"]["pending"].clone()),
        (json!(1), json!(1))
    );
    assert_eq!(
        w.get(&format!("/vendor-payouts/{pid}")).await["note"],
        json!("December")
    );
    let (s, _) = w
        .call(&w.member, Method::GET, "/vendor-payouts/nope", None)
        .await;
    assert_eq!(s, NOT_FOUND);

    // The seller reads their own statement.
    let (s, mine) = w.call(&cookie, Method::GET, "/seller/payouts", None).await;
    assert_eq!(
        (s, mine["total"].clone(), mine["counts"].clone()),
        (OK, json!(1), json!({}))
    );
    let (s, one) = w
        .call(
            &cookie,
            Method::GET,
            &format!("/seller/payouts/{pid}"),
            None,
        )
        .await;
    assert_eq!((s, one["orders"][0]["payout"].as_f64()), (OK, Some(180.0)));
    let (s, owed) = w.call(&cookie, Method::GET, "/seller/owed", None).await;
    assert_eq!((s, owed["count"].clone()), (OK, json!(0)));

    let mark = format!("/vendor-payouts/{pid}/status");
    for (body, status) in [
        (json!({ "status": "paid" }), INVALID),
        (json!({ "status": "pending" }), INVALID),
        (json!({ "status": "lost" }), INVALID),
    ] {
        let (s, v) = w.call(&w.owner, Method::POST, &mark, Some(body)).await;
        assert_eq!(s, status, "{v}");
    }
    let (s, _) = w.post(&mark, json!({ "status": "processing" })).await;
    assert_eq!(s, FORBIDDEN);
    let v = w
        .managed(&mark, json!({ "status": "processing", "note": "Sent" }))
        .await;
    assert_eq!(v["history"][0]["text"], json!("On its way: Sent"));
    let (s, v) = w
        .call(
            &w.owner,
            Method::POST,
            &mark,
            Some(json!({ "status": "cancelled" })),
        )
        .await;
    assert_eq!(s, CONFLICT, "{v}");

    // Finance's word: only Finance counts, and only what moves it on.
    w.finance_says(
        &pid,
        json!({ "status": "paid", "payoutReference": "UTR9" }),
        "crm",
    )
    .await;
    w.finance_says(&pid, json!({ "status": "pending" }), "finance")
        .await;
    w.finance_says(&pid, json!({ "status": "approved" }), "finance")
        .await;
    assert_eq!(
        w.get(&format!("/vendor-payouts/{pid}")).await["status"],
        json!("processing")
    );
    w.finance_says(
        &pid,
        json!({ "status": "paid", "payoutReference": "UTR9" }),
        "finance",
    )
    .await;
    let v = w.get(&format!("/vendor-payouts/{pid}")).await;
    assert_eq!(
        (
            v["status"].clone(),
            v["reference"].clone(),
            v["finance"].clone()
        ),
        (json!("paid"), json!("UTR9"), json!("fp1"))
    );
    assert!(v["paidAt"].is_string());
    w.finance_says("nope", json!({ "status": "paid" }), "finance")
        .await;
    w.finance_says(&pid, json!({ "status": "failed" }), "finance")
        .await;
    assert_eq!(
        w.get(&format!("/vendor-payouts/{pid}")).await["status"],
        json!("paid")
    );
}

#[tokio::test]
async fn a_cancelled_payout_lets_its_orders_be_paid_again_and_tools_pay_too() {
    let w = shop().await;
    let (_, id) = w.owed_seller().await;
    let mut t = Tools(w.h.mcp().await);
    let owed = t.read("get_seller_owed", json!({ "id": id })).await;
    assert_eq!(owed["count"], json!(1));
    let p = t
        .confirmed("create_seller_payout", json!({ "id": id, "fee": 0 }))
        .await;
    let pid = p["id"].as_str().unwrap().to_owned();
    assert_eq!(num(&p["net"]), 180.0);
    let failed = json!({ "id": pid, "status": "failed", "note": "Wrong account" });
    assert_eq!(
        t.confirmed("set_seller_payout_status", failed).await["status"],
        json!("failed")
    );
    w.finance_says(&pid, json!({ "status": "paid" }), "finance")
        .await;
    let v = t.read("get_seller_payout", json!({ "id": pid })).await;
    assert_eq!(
        (v["status"].clone(), v["reference"].clone()),
        (json!("paid"), json!("Finance fp1"))
    );

    w.delivered(&[("ZM", 1)]).await;
    let p = t
        .confirmed("create_seller_payout", json!({ "id": id }))
        .await;
    let second = p["id"].as_str().unwrap().to_owned();
    let cancel = json!({ "id": second, "status": "cancelled" });
    assert_eq!(
        t.confirmed("set_seller_payout_status", cancel).await["status"],
        json!("cancelled")
    );
    assert_eq!(
        t.read("get_seller_owed", json!({ "id": id })).await["count"],
        json!(1)
    );
    let list = t.read("list_seller_payouts", json!({ "seller": id })).await;
    assert_eq!(list["total"], json!(2));
    let list = t
        .read("list_seller_payouts", json!({ "status": "paid" }))
        .await;
    assert_eq!(list["total"], json!(1));
    w.finance_says(&second, json!({ "status": "paid" }), "finance")
        .await;
    assert_eq!(
        t.read("get_seller_payout", json!({ "id": second })).await["status"],
        json!("cancelled")
    );
    let (s, _) = w
        .call(&w.owner, Method::GET, "/vendors/nope/owed", None)
        .await;
    assert_eq!(s, NOT_FOUND);
}
