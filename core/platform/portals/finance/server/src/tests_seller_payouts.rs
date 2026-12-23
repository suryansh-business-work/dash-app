//! A payout the shop owes a seller arrives as a payout record waiting for review, once.

use crate::rules::text;
use crate::tests::world;
use serde_json::json;

#[tokio::test]
async fn a_seller_payout_of_the_shop_waits_for_review_once() {
    let w = world().await;
    let told = json!({
        "number": "SP-1001", "payee": "Zed Ceramics", "payeeEmail": "sofia@acme.com", "amount": 160.5, "gross": 200,
        "commission": 20, "fee": 19.5, "periodStart": "2026-12-01", "periodEnd": "2026-12-20",
        "description": "Seller payout SP-1001 for 2 orders",
    });
    for _ in 0..2 {
        w.event("ecomm.vendor-payouts.created", "vp1", told.clone(), &[])
            .await;
    }
    let all = w.rows("payouts").await;
    assert_eq!(all.len(), 1);
    let v = &all[0].values;
    assert_eq!(all[0].source.as_deref(), Some("ecomm.vendor-payouts:vp1"));
    assert_eq!(
        (
            v["amountRequested"].clone(),
            v["commission"].clone(),
            v["gross"].clone()
        ),
        (json!(160.5), json!(39.5), json!(200.0))
    );
    assert_eq!(text(v, "status").as_deref(), Some("pending"));
    assert_eq!(text(v, "payee").as_deref(), Some("Zed Ceramics"));
    assert_eq!(text(v, "request").as_deref(), Some("SP-1001"));
    w.event("ecomm.vendor-payouts.created", "vp2", json!({}), &[])
        .await;
    let all = w.rows("payouts").await;
    assert_eq!(all.len(), 2);
    assert!(
        all.iter()
            .any(|r| text(&r.values, "payee").as_deref() == Some("Seller"))
    );
}
