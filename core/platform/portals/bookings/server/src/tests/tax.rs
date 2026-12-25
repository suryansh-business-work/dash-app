//! The tax on bookings: on the quote, the booking, its payments and the ticket.

use super::*;

fn gst(included: bool) -> Value {
    json!({ "tax": { "on": true, "rate": 18, "included": included, "number": "27aaaca1234a1z5" } })
}

#[tokio::test]
async fn gst_comes_on_top_and_is_in_each_payment() {
    let w = World::new().await;
    w.settings(gst(false)).await;
    assert_eq!(w.see("").await["taxExtra"], "+ 18% GST");
    let coupon = json!({ "code": "TEN", "discountPct": 10, "active": true });
    w.add("coupons", coupon).await;
    let e = w
        .open_event(json!({ "price": 100, "payment": "before" }))
        .await;
    let wish = json!({ "event": e, "coupon": "TEN" });
    let q = ok(w.visit(Method::POST, "/quote", wish.clone(), "").await);
    assert_eq!(
        (&q["discount"], &q["tax"], &q["total"], &q["now"]),
        (&json!(10.0), &json!(16.2), &json!(106.2), &json!(106.2))
    );
    assert_eq!(q["taxIncluded"], false);
    let mine = ok(w.book("a@x.test", wish).await);
    assert_eq!(
        (&mine["price"], &mine["tax"], &mine["taxName"]),
        (&json!(106.2), &json!(16.2), &json!("GST"))
    );
    let mail = w.mails("pending", "a@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("(18%) in the price"), "{mail:?}");

    // Two parts and a refund: the tax in them adds up to the whole.
    let id = w.booked(&mine).await;
    ok(w.act(&id, "pay", json!({ "amount": 53.1 })).await);
    ok(w.act(&id, "pay", json!({ "amount": 53.1 })).await);
    let back = json!({ "amount": 106.2 });
    let path = format!("bookings/bookings/{id}/refund");
    let full = w.post(&path, back).await;
    let taxes: Vec<f64> = full["payments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["tax"].as_f64().unwrap())
        .collect();
    assert_eq!(taxes, [8.1, 8.1, 16.2]);
    let told = w.h.told("bookings.payments.created").await;
    assert_eq!(told[0]["tax"], 8.1);
    let k = mine["key"].as_str().unwrap();
    let ticket = w.visit(Method::GET, "/my/tickets", Value::Null, k).await;
    assert_eq!(ticket.0, 200);

    // A price that was agreed stays when the tax changes.
    w.settings(json!({ "tax": { "on": false } })).await;
    assert_eq!(w.values("bookings", &id).await.cents("price"), 10_620);
    w.h.drop().await;
}

#[tokio::test]
async fn the_app_shows_the_tax() {
    let w = World::new().await;
    w.settings(gst(false)).await;
    let e = w.open_event(json!({ "price": 100 })).await;
    let nina = w.signed("Nina", app::NINA).await;
    let shown = w.screen(&nina, &format!("event/{e}")).await;
    assert!(shown.contains("+ 18% GST"), "{shown}");
    assert!(shown.contains("With GST"), "{shown}");
    w.settings(gst(true)).await;
    let shown = w.screen(&nina, &format!("event/{e}")).await;
    assert!(shown.contains("GST in it"), "{shown}");
    let wish = json!({ "event": e, "email": "n@x.test", "accepted": true });
    let made = ok(w.app(&nina, Method::POST, "/book", wish).await);
    assert_eq!(made["price"], 100.0);
    let route = made["route"].as_str().unwrap();
    let shown = w.screen(&nina, route).await;
    assert!(shown.contains("(18%) in the price"), "{shown}");
    let id = made["id"].as_str().unwrap();
    let path = format!("/bookings/{id}/tickets.pdf");
    let pdf = w.app(&nina, Method::GET, &path, Value::Null).await;
    assert_eq!(pdf.0, 200);
    w.h.drop().await;
}

#[tokio::test]
async fn a_tax_needs_a_rate() {
    let w = World::new().await;
    let mut s = w.get("bookings/settings").await;
    for extra in ["usedName", "usedZone", "address", "canEdit"] {
        s.as_object_mut().unwrap().remove(extra);
    }
    s["tax"]["on"] = json!(true);
    let said = w.boss(Method::PUT, "bookings/settings", s.clone()).await;
    assert!(field(&said, "tax.rate").contains("above 0"));
    s["tax"]["on"] = json!(false);
    s["upiId"] = json!("aurora");
    let said = w.boss(Method::PUT, "bookings/settings", s).await;
    assert!(field(&said, "upiId").contains("name@bank"));
    w.h.drop().await;
}
