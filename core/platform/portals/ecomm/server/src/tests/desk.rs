//! The shipping desk: orders whose parcel is called back, parcels that need somebody, many orders at once, and the
//! money couriers collect.

use super::parcels::{at_courier, prices, sending};
use super::tools::Tools;
use super::*;

impl World {
    /// What the timeline of an order says last.
    async fn last_said(&self, id: &str) -> (String, String) {
        let o = self.order_now(id).await;
        let e = o["events"].as_array().unwrap().last().unwrap().clone();
        let text = |k: &str| e[k].as_str().unwrap().to_owned();
        (text("text"), text("note"))
    }

    /// Writes on a kept parcel as if time went by.
    async fn age(&self, id: &str, set: Document) {
        let rows = self.h.records.db.collection::<Document>("_shop_parcels");
        let done = rows.update_one(doc! { "_id": id }, doc! { "$set": set });
        assert_eq!(done.await.unwrap().matched_count, 1);
    }
}

#[tokio::test]
async fn cancelling_an_order_calls_its_parcel_back() {
    let w = sending().await;
    w.settings(json!({ "teamEmail": "team@acme.com" })).await;
    let mug = w.list("products").await;
    assert_eq!(mug[0]["stock"], 10);
    let (id, _) = w.to_send(false).await;
    w.booked(&id, "AWB1").await;
    let stop = format!("/orders/{id}/cancel");
    let why = json!({ "why": "other", "note": "Wrong size" });

    let o = w.done(&stop, why.clone()).await;
    assert_eq!(o["record"]["values"]["status"], "packed");
    assert_eq!(
        (&o["parcel"]["cancelling"], &o["parcel"]["waiting"]),
        (&json!(true), &json!("cancel"))
    );
    let again = w.refused(&stop, why.clone(), CONFLICT, "").await;
    assert!(again.contains("not answered yet"), "{again}");

    // The courier says no: the order goes on, and the team hears why.
    w.answer(Err("It was already fetched.")).await;
    let o = w.order_now(&id).await;
    assert_eq!(o["record"]["values"]["status"], "packed");
    assert_eq!(o["parcel"]["cancelling"], false);
    let said = w.last_said(&id).await;
    assert_eq!(said.0, "The order could not be cancelled");
    assert_eq!(said.1, "It was already fetched.");
    let letters = w.list("notices").await;
    assert_eq!(letters.len(), 1);

    // The courier says yes, also twice: the order is cancelled once, with its stock.
    w.done(&stop, why).await;
    for _ in 0..2 {
        w.answer(Ok(at_courier("cancelled", "AWB1"))).await;
    }
    let v = w.values("orders", &id).await;
    assert_eq!(
        (&v["status"], &v["cancelReason"]),
        (&json!("cancelled"), &json!("other"))
    );
    assert_eq!(w.list("products").await[0]["stock"], 10);
    let o = w.order_now(&id).await;
    let by = &o["events"].as_array().unwrap().last().unwrap()["by"];
    assert_eq!(by, "mina@acme.com", "who wanted it");

    // Only the parcel: the order stays, also when somebody wanted to cancel it before.
    let (id, _) = w.to_send(false).await;
    w.booked(&id, "AWB2").await;
    w.done(&format!("/orders/{id}/parcel/cancel"), json!({}))
        .await;
    w.answer(Ok(at_courier("cancelled", "AWB2"))).await;
    assert_eq!(w.values("orders", &id).await["status"], "packed");
    w.booked(&id, "AWB3").await;
    let (_, number) = (0, w.values("orders", &id).await["number"].clone());
    w.news(number.as_str().unwrap(), "picked-up", "AWB3").await;
    let stop = format!("/orders/{id}/cancel");
    let why = w
        .refused(&stop, json!({ "why": "other" }), CONFLICT, "")
        .await;
    assert!(why.contains("already sent"), "{why}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_refund_that_no_longer_fits_keeps_the_order() {
    let w = sending().await;
    let (id, _) = w.to_send(false).await;
    w.booked(&id, "AWB1").await;
    let all = json!({ "why": "other", "refund": { "method": "card", "amount": 200 } });
    w.managed(&format!("/orders/{id}/cancel"), all).await;
    let ten = json!({ "method": "card", "amount": 10 });
    w.managed(&format!("/orders/{id}/refunds"), ten).await;
    w.answer(Ok(at_courier("cancelled", "AWB1"))).await;
    let v = w.values("orders", &id).await;
    assert_eq!(v["status"], "packed");
    let said = w.last_said(&id).await;
    assert_eq!(said.0, "The order could not be cancelled");
    let o = w.order_now(&id).await;
    assert_eq!(o["parcel"]["status"], "cancelled");
    w.h.drop().await;
}

#[tokio::test]
async fn a_shopper_calls_the_parcel_back() {
    let w = sending().await;
    w.settings(json!({ "pageOn": true })).await;
    let (id, number) = w.to_send(false).await;
    w.booked(&id, "AWB1").await;
    let mine = json!({ "order": number, "email": "asha@example.com", "phone": "9876543210" });
    let at = |what: &str| format!("/api/public/shop/{ORG}/orders/{what}");
    let (s, o) =
        w.h.call(Method::POST, &at("find"), Some(mine.clone()), None)
            .await;
    assert_eq!((s, &o["canCancel"]), (OK, &json!(true)), "{o}");
    let stop = Some(json!({ "proof": mine }));
    let (s, o) =
        w.h.call(Method::POST, &at("cancel"), stop.clone(), None)
            .await;
    assert_eq!(s, OK, "{o}");
    assert_eq!(
        (&o["parcel"]["cancelling"], &o["canCancel"]),
        (&json!(true), &json!(false))
    );
    let (s, _) = w.h.call(Method::POST, &at("cancel"), stop, None).await;
    assert_eq!(s, CONFLICT);
    w.answer(Ok(at_courier("cancelled", "AWB1"))).await;
    assert_eq!(w.values("orders", &id).await["status"], "cancelled");
    w.h.drop().await;
}

#[tokio::test]
async fn parcels_that_need_somebody_are_listed() {
    let w = sending().await;
    let needs = async |q: &str| w.get(&format!("/shipping{q}")).await;
    assert_eq!(needs("").await["total"], 0);

    // Not booked: the courier refused; another one was booked again and waits too long for the courier.
    let (failed, _) = w.to_send(false).await;
    w.done(&format!("/orders/{failed}/parcel/rates"), json!({}))
        .await;
    w.answer(Ok(prices("INR"))).await;
    w.done(&format!("/orders/{failed}/parcel/book"), json!({}))
        .await;
    w.answer(Err("The wallet is empty.")).await;
    let (late, _) = w.to_send(false).await;
    w.booked(&late, "AWB2").await;
    let (away, number) = w.to_send(false).await;
    w.booked(&away, "AWB3").await;
    w.news(&number, "in-transit", "AWB3").await;
    assert_eq!(
        needs("").await["total"],
        1,
        "what was booked just now waits for nobody"
    );
    w.age(&late, doc! { "since": 1_i64 }).await;
    w.news(&number, "failed-delivery", "AWB3").await;

    let all = needs("").await;
    assert_eq!(
        all["counts"],
        json!({ "booking": 1, "pickup": 1, "delivery": 1, "back": 0 })
    );
    let todo = w.get("/dashboard").await["todo"].clone();
    assert_eq!((&todo["booking"], &todo["back"]), (&json!(1), &json!(0)));
    assert_eq!(all["items"][0]["case"], "pickup", "the oldest first");
    let one = needs("?status=booking&q=asha").await;
    assert_eq!(
        (&one["total"], &one["items"][0]["error"]),
        (&json!(1), &json!("The wallet is empty."))
    );
    assert_eq!(needs("?q=AWB3").await["items"][0]["id"], json!(away));
    let (s, _) = w
        .call(&w.member, Method::GET, "/shipping?status=odd", None)
        .await;
    assert_eq!(s, INVALID);

    // Only a failed delivery can be answered, and only with a day.
    let path = |what: &str| format!("/orders/{away}/parcel/{what}");
    let early = format!("/orders/{late}/parcel/retry");
    let why = w.refused(&early, json!({}), CONFLICT, "").await;
    assert!(why.contains("could not be delivered"), "{why}");
    let odd = json!({ "date": "2026-13-40" });
    w.refused(&path("retry"), odd, INVALID, "date").await;
    let long = json!({ "note": "x".repeat(301) });
    w.refused(&path("return"), long, INVALID, "note").await;
    let gate = json!({ "note": "Gate 3", "date": "2026-12-28" });
    let o = w.done(&path("retry"), gate).await;
    assert_eq!(o["parcel"]["dealt"]["how"], "retry");
    let (_, asked) = w.asked().await;
    assert_eq!(
        (&asked["kind"], &asked["note"], &asked["date"]),
        (&json!("retry"), &json!("Gate 3"), &json!("2026-12-28"))
    );
    assert_eq!(needs("?status=delivery").await["total"], 0);
    // Refused: somebody has to look again.
    w.answer(Err("Not possible.")).await;
    let one = needs("?status=delivery").await;
    assert_eq!(one["items"][0]["error"], "Not possible.");
    w.done(&path("return"), json!({})).await;
    w.answer(Ok(at_courier("returning", "AWB3"))).await;
    assert_eq!(needs("").await["counts"]["back"], 1);
    w.done(&path("done"), json!({ "note": "Refunded" })).await;
    assert_eq!(needs("?status=back").await["total"], 0);
    w.news(&number, "returned", "AWB3").await;
    assert_eq!(needs("?status=back").await["total"], 1, "news opens it");
    let (fresh, _) = w.to_send(false).await;
    let none = format!("/orders/{fresh}/parcel/done");
    w.refused(&none, json!({}), CONFLICT, "").await;

    // Cancelled orders need no courier.
    w.done(
        &format!("/orders/{failed}/cancel"),
        json!({ "why": "other" }),
    )
    .await;
    assert_eq!(needs("").await["counts"]["booking"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn many_orders_go_out_at_once() {
    let w = sending().await;
    let (a, number) = w.to_send(false).await;
    let (b, _) = w.to_send(false).await;
    let unpaid = id_of(&w.order(&[("MUG", 1)], false).await);
    for bad in [json!([]), json!(vec!["x"; 1]), json!(null)] {
        let (s, v) = w.post("/shipping/book", json!({ "orders": bad })).await;
        assert!(s == BAD || v["results"][0]["ok"] == json!(false), "{v}");
    }
    let (s, _) = w
        .post("/shipping/paint", json!({ "orders": [a.clone()] }))
        .await;
    assert_eq!(s, NOT_FOUND);

    let all = json!({ "orders": [a, unpaid, a] });
    let out = w.done("/shipping/book", all).await;
    let lines = out["results"].as_array().unwrap();
    assert_eq!(lines.len(), 2, "each order once");
    let of = |id: &str| lines.iter().find(|l| l["id"] == json!(id)).unwrap();
    assert_eq!(
        (&of(&a)["ok"], &of(&a)["number"]),
        (&json!(true), &json!(number))
    );
    assert!(of(&unpaid)["error"].as_str().unwrap().contains("not paid"));
    // The prices come, and the courier is booked by itself.
    w.answer(Ok(prices("INR"))).await;
    let (_, asked) = w.asked().await;
    assert_eq!(
        (&asked["kind"], &asked["courier"]),
        (&json!("book"), &json!("7"))
    );
    w.answer(Ok(at_courier("booked", "AWB1"))).await;
    assert_eq!(w.order_now(&a).await["parcel"]["status"], "booked");

    // No prices, or none in the shop's money: it is on the list of those that need somebody.
    let one = json!({ "orders": [b] });
    for answer in [
        Err("No courier account."),
        Ok(json!({ "currency": "USD", "rates": [] })),
    ] {
        w.done("/shipping/book", one.clone()).await;
        w.answer(answer).await;
        let o = w.order_now(&b).await;
        assert_eq!(o["parcel"]["status"], "failed", "{o}");
        assert_ne!(o["parcel"]["error"], "");
    }
    assert_eq!(w.get("/shipping?status=booking").await["total"], 1);
    // Prices that are still good are used at once.
    w.done(&format!("/orders/{b}/parcel/rates"), json!({}))
        .await;
    w.answer(Ok(prices("INR"))).await;
    w.done("/shipping/book", one.clone()).await;
    assert_eq!(w.asked().await.1["kind"], "book");
    let mut bare = at_courier("booked", "AWB2");
    bare["labelUrl"] = json!("");
    w.answer(Ok(bare)).await;

    let both = json!({ "orders": [a, b, unpaid] });
    let out = w.done("/shipping/labels", both.clone()).await;
    let lines = out["results"].as_array().unwrap().clone();
    let of = |id: &str| lines.iter().find(|l| l["id"] == json!(id)).unwrap();
    assert_eq!(of(&a)["done"]["url"], "https://label.example/1.pdf");
    assert_eq!(of(&b)["done"]["waiting"], true);
    assert_eq!(of(&unpaid)["ok"], false);
    let asked = w.events("ecomm.shipping-requests.created").await;
    w.done("/shipping/labels", both.clone()).await;
    assert_eq!(
        w.events("ecomm.shipping-requests.created").await,
        asked,
        "asked once"
    );
    let papers = w.done("/shipping/papers", both).await;
    let numbers: Vec<&Value> = papers["orders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| &o["record"]["values"]["number"])
        .collect();
    assert_eq!(numbers, ["ORD-1001", "ORD-1002", "ORD-1003"]);
    let gone = json!({ "orders": ["nobody"] });
    w.refused("/shipping/papers", gone, NOT_FOUND, "").await;
    w.h.drop().await;
}

#[tokio::test]
async fn couriers_pass_on_what_they_collected() {
    let w = sending().await;
    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.push(w.to_send(true).await.0);
    }
    for (id, status) in [
        (&ids[0], "delivered"),
        (&ids[1], "delivered"),
        (&ids[2], "shipped"),
    ] {
        let step = json!({ "status": status, "courier": "own-delivery", "trackingNumber": "T1" });
        w.done(&format!("/orders/{id}/status"), step).await;
    }
    let l = w.get("/cod").await;
    assert_eq!(
        l["totals"],
        json!({
            "on-the-way": { "orders": 1, "amount": 200 }, "with-courier": { "orders": 2, "amount": 400 },
            "received": { "orders": 0, "amount": 0 },
        })
    );
    // Only the shipped order carries the courier; the list order between orders shipped in the same second is not fixed.
    let shipped = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == json!(ids[2]))
        .unwrap();
    assert_eq!(shipped["courier"], "Own delivery");
    let payout = |orders: Value| json!({ "orders": orders, "method": "bank-transfer", "reference": "UTR1", "date": "2026-12-18" });
    let no = payout(json!([ids[0], ids[2]]));
    let why = w.refused("/cod/payouts", no, CONFLICT, "").await;
    assert!(why.contains("not delivered"), "{why}");
    assert_eq!(
        w.values("orders", &ids[0]).await["due"],
        200.0,
        "all or nothing"
    );
    w.refused("/cod/payouts", payout(json!([])), BAD, "").await;
    let mut odd = payout(json!([ids[0]]));
    odd["date"] = json!("yesterday");
    w.refused("/cod/payouts", odd, INVALID, "date").await;
    let mut more = payout(json!([ids[0]]));
    more["received"] = json!(200.01);
    w.refused("/cod/payouts", more, INVALID, "received").await;
    let mut how = payout(json!([ids[0]]));
    how["method"] = json!("shells");
    w.refused("/cod/payouts", how, INVALID, "method").await;

    // Two people write the same payout down: it counts once.
    let mut two = payout(json!([ids[0], ids[1]]));
    two["received"] = json!(380.5);
    let (x, y) = tokio::join!(
        w.post("/cod/payouts", two.clone()),
        w.post("/cod/payouts", two)
    );
    let done = [&x, &y].into_iter().filter(|r| r.0 == OK).count();
    assert_eq!(done, 1, "{x:?} {y:?}");
    let v = w.values("orders", &ids[1]).await;
    assert_eq!(
        (&v["paymentStatus"], &v["due"]),
        (&json!("paid"), &json!(0.0))
    );
    assert_eq!(w.list("payments").await.len(), 2);
    let all = w.get("/cod/payouts?q=ORD-1001").await;
    let p = &all["items"][0];
    assert_eq!(
        (&p["amount"], &p["received"], &p["kept"]),
        (&json!(400), &json!(380.5), &json!(19.5))
    );
    let l = w.get("/cod?status=received&q=asha&days=7").await;
    assert_eq!(
        (&l["total"], &l["items"][0]["reference"]),
        (&json!(2), &json!("UTR1"))
    );
    for bad in ["/cod?days=3", "/cod?status=lost"] {
        let (s, _) = w.call(&w.member, Method::GET, bad, None).await;
        assert_eq!(s, INVALID, "{bad}");
    }
    for path in ["/cod", "/cod/payouts", "/shipping"] {
        let (s, _) = w.call(&w.other, Method::GET, path, None).await;
        assert_eq!(s, FORBIDDEN, "{path}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn tools_run_the_desk() {
    let w = sending().await;
    let (id, number) = w.to_send(true).await;
    let mut t = Tools(w.h.mcp().await);
    let one = json!({ "orders": [id] });
    let out = t.confirmed("book_parcels", one.clone()).await;
    assert_eq!(out[0]["ok"], true);
    w.answer(Ok(prices("INR"))).await;
    w.answer(Ok(at_courier("booked", "AWB1"))).await;
    let l = t.write("get_parcel_labels", one.clone()).await;
    assert_eq!(l[0]["done"]["awb"], "AWB1");
    w.news(&number, "failed-delivery", "AWB1").await;
    let all = t
        .read(
            "list_parcels_needing_action",
            json!({ "status": "delivery" }),
        )
        .await;
    assert_eq!(all["total"], 1);
    for (answer, how) in [("retry", "retry"), ("return", "return"), ("done", "done")] {
        let a = json!({ "order": number, "answer": answer, "tell": { "note": "Gate 3" } });
        let o = t.confirmed("answer_parcel_problem", a).await;
        assert_eq!(o["parcel"]["dealt"]["how"], how);
        if how != "done" {
            w.answer(Err("No.")).await;
        }
    }
    w.news(&number, "delivered", "AWB1").await;
    let l = t.read("list_cod_orders", json!({})).await;
    assert_eq!(l["totals"]["with-courier"]["amount"], 200);
    let paid = json!({ "orders": [id], "method": "cash" });
    t.confirmed("record_cod_payout", paid).await;
    let l = t.read("list_cod_payouts", json!({})).await;
    assert_eq!(l["total"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn one_shop_that_fails_does_not_keep_the_others_waiting() {
    let w = world().await;
    let seen = std::sync::Mutex::new(Vec::new());
    let failed = crate::own::every_shop(&w.h.records, |_, org| {
        seen.lock().unwrap().push(org.to_owned());
        Box::pin(async move { Err(crate::util::conflict(format!("{org} is broken"))) })
    })
    .await;
    let mut seen = seen.into_inner().unwrap();
    let last = seen.last().unwrap().clone();
    seen.sort();
    assert_eq!(seen, [ORG, "other"]);
    assert_eq!(failed, Err(format!("{last}: {last} is broken")));
    let fine = crate::own::every_shop(&w.h.records, |_, _| Box::pin(async { Ok(()) })).await;
    assert_eq!(fine, Ok(()));
}
