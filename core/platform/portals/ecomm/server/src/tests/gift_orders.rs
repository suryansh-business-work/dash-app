//! The desk of gift card orders: cards bought, given or printed together, how they go out, and sending them again.

use super::tools::Tools;
use super::*;
use crate::util::day_in;

fn give(more: Value) -> Value {
    let mut card = json!({ "amount": 500, "toName": "Bela", "toEmail": "bela@example.com", "fromName": "Acme" });
    let mut body = json!({ "method": "", "reference": "" });
    for (k, v) in more.as_object().unwrap() {
        if ["method", "reference"].contains(&k.as_str()) {
            body[k] = v.clone();
        } else {
            card[k] = v.clone();
        }
    }
    body["card"] = card;
    body
}

#[tokio::test]
async fn gift_card_orders_say_how_their_cards_go_out() {
    let w = shop().await;
    let sent = w
        .managed(
            "/gift-cards",
            give(json!({ "quantity": 2, "method": "cash" })),
        )
        .await;
    let sent = sent["cards"][0]["purchase"].as_str().unwrap().to_owned();
    let later = json!({ "toEmail": "cara@example.com", "toName": "", "sendOn": day_in(3) });
    w.managed("/gift-cards", give(later)).await;
    let print = json!({ "amount": 250, "quantity": 2, "note": "Market" });
    let printed = w.managed("/gift-cards/print", print).await;
    let first = printed["cards"][0]["id"].as_str().unwrap().to_owned();

    let all = w.get("/gift-card-orders").await;
    assert_eq!(all["total"], json!(3));
    assert_eq!(
        (
            all["counts"]["sent"].clone(),
            all["counts"]["scheduled"].clone(),
            all["counts"]["printed"].clone()
        ),
        (json!(1), json!(1), json!(1))
    );
    let one = &all["items"][2];
    assert_eq!(
        (
            one["purchase"].clone(),
            one["cards"].clone(),
            one["amount"].as_f64(),
            one["paid"].clone(),
            one["delivery"].clone()
        ),
        (
            json!(sent),
            json!(2),
            Some(1000.0),
            json!(true),
            json!("email")
        )
    );
    assert_eq!(all["items"][1]["to"], json!("cara@example.com"));
    assert_eq!(all["items"][0]["delivery"], json!("print"));
    let found = w.get("/gift-card-orders?q=cara").await;
    assert_eq!(found["total"], json!(1));
    let paged = w
        .get("/gift-card-orders?status=sent&page=1&pageSize=1")
        .await;
    assert_eq!(paged["items"].as_array().unwrap().len(), 1);
    let (s, _) = w
        .call(
            &w.member,
            Method::GET,
            "/gift-card-orders?status=lost",
            None,
        )
        .await;
    assert_eq!(s, INVALID);

    // A printed card sold: the order stands two ways.
    w.done(
        &format!("/gift-cards/{first}/payment"),
        json!({ "method": "cash" }),
    )
    .await;
    let paper = printed["cards"][0]["number"].as_str().unwrap().to_owned();
    let v = w.get(&format!("/gift-card-orders/{paper}")).await;
    assert_eq!(
        (v["status"].clone(), v["canResend"].clone()),
        (json!("mixed"), json!(false))
    );
    assert_eq!(v["items"][0]["delivered"], json!("sold"));
    assert_eq!(v["items"][1]["delivered"], json!("printed"));
    let (s, v) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/gift-card-orders/{paper}/resend"),
            None,
        )
        .await;
    assert_eq!(s, CONFLICT, "{v}");

    // Sent again: new codes for every emailed card.
    let path = format!("/gift-card-orders/{sent}/resend");
    let (s, _) = w.post(&path, json!({})).await;
    assert_eq!(s, FORBIDDEN);
    let before = w.letters("gift-card", "bela@example.com").await.len();
    let v = w.managed(&path, json!({})).await;
    assert_eq!(
        (v["resent"].clone(), v["items"][1]["delivered"].clone()),
        (json!(2), json!("sent"))
    );
    assert_eq!(
        w.letters("gift-card", "bela@example.com").await.len(),
        before + 2
    );
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            "/gift-card-orders/GIFT-9/resend",
            None,
        )
        .await;
    assert_eq!(s, NOT_FOUND);
    let (s, _) = w
        .call(&w.member, Method::GET, "/gift-card-orders/GIFT-9", None)
        .await;
    assert_eq!(s, NOT_FOUND);

    // A cancelled card, and one waiting for its money.
    let cancel = json!({ "note": "Lost", "all": true });
    w.managed(&format!("/gift-cards/{first}/cancel"), cancel)
        .await;
    let v = w.get(&format!("/gift-card-orders/{paper}")).await;
    assert_eq!(v["items"][0]["delivered"], json!("cancelled"));

    let mut t = Tools(w.h.mcp().await);
    let list = t
        .read("list_gift_card_orders", json!({ "status": "scheduled" }))
        .await;
    assert_eq!(list["total"], json!(1));
    let one = t.read("get_gift_card_order", json!({ "id": sent })).await;
    assert_eq!(one["cards"], json!(2));
    let again = t
        .confirmed("resend_gift_card_order", json!({ "id": sent }))
        .await;
    assert_eq!(again["resent"], json!(2));
}

#[tokio::test]
async fn a_bought_card_waits_for_its_money() {
    let w = super::accounts::shop_with_accounts().await;
    w.settings(json!({ "giftCardsOn": true })).await;
    let card = json!({ "amount": 500, "toName": "Bela", "toEmail": "bela@example.com", "fromName": "Asha", "fromEmail": "asha@example.com" });
    w.sent(
        "/gift-cards",
        json!({ "key": super::store::key(7), "card": card }),
    )
    .await;
    let all = w.get("/gift-card-orders?status=waiting").await;
    assert_eq!(
        (all["total"].clone(), all["items"][0]["paid"].clone()),
        (json!(1), json!(false))
    );
    assert_eq!(all["items"][0]["fromEmail"], json!("asha@example.com"));
}

#[tokio::test]
async fn cards_on_paper_go_out_with_a_courier() {
    use super::parcels::{at_courier, prices, sending};
    let w = sending().await;
    w.settings(json!({ "teamEmail": "team@acme.com", "customerEmails": true }))
        .await;
    let emailed = w.managed("/gift-cards", give(json!({}))).await;
    let emailed = emailed["cards"][0]["purchase"].as_str().unwrap().to_owned();
    let printed = w
        .managed("/gift-cards/print", json!({ "amount": 250, "quantity": 2 }))
        .await;
    let cards = printed["cards"].as_array().unwrap().clone();
    let number = cards[0]["number"].as_str().unwrap().to_owned();
    let path = |what: &str| format!("/gift-card-orders/{number}/parcel/{what}");
    let address = json!({ "name": "Bela Rao", "phone": "+91 98765 43210", "line1": "1 Park Street", "city": "Pune", "region": "MH", "postalCode": "411045", "country": "India" });
    let send = json!({ "address": address, "email": "Bela@Example.com" });

    // Emailed cards have no parcel, and unpaid ones do not leave.
    let v = w.get(&format!("/gift-card-orders/{emailed}")).await;
    assert_eq!(v["parcel"], Value::Null);
    let other = format!("/gift-card-orders/{emailed}/parcel/rates");
    let why = w.refused(&other, send.clone(), CONFLICT, "").await;
    assert!(why.contains("no card on paper"), "{why}");
    let v = w.get(&format!("/gift-card-orders/{number}")).await;
    assert_eq!(
        (&v["parcel"]["on"], &v["parcel"]["can"]["rates"]),
        (&json!(true), &json!(false))
    );
    let why = w.refused(&path("rates"), send.clone(), CONFLICT, "").await;
    assert!(why.contains("payment"), "{why}");
    for c in &cards {
        let pay = format!("/gift-cards/{}/payment", c["id"].as_str().unwrap());
        w.done(&pay, json!({ "method": "cash" })).await;
    }
    w.refused(
        "/gift-card-orders/GIFT-9/parcel/rates",
        send.clone(),
        NOT_FOUND,
        "",
    )
    .await;
    w.refused(&path("fly"), json!({}), NOT_FOUND, "").await;
    let why = w.refused(&path("rates"), json!({}), CONFLICT, "").await;
    assert!(why.contains("postal code"), "{why}");
    let mut wrong = send.clone();
    wrong["email"] = json!("bela");
    w.refused(&path("rates"), wrong, INVALID, "email").await;
    w.refused(&path("track"), json!({}), CONFLICT, "").await;

    // Price, book, label.
    let v = w.done(&path("rates"), send).await;
    assert_eq!(v["parcel"]["waiting"], "rates");
    let (_, asked) = w.asked().await;
    assert_eq!(
        (
            &asked["kind"],
            &asked["order"],
            &asked["toPostcode"],
            asked["value"].as_f64()
        ),
        (
            &json!("rates"),
            &json!(number),
            &json!("411045"),
            Some(500.0)
        )
    );
    assert_eq!(asked["weightKg"], json!(0.1));
    w.answer(Ok(prices("INR"))).await;
    let v = w.done(&path("book"), json!({ "courier": "9" })).await;
    assert_eq!(v["parcel"]["status"], "asked");
    let (_, asked) = w.asked().await;
    assert_eq!(
        (
            &asked["to"]["name"],
            &asked["items"][0]["quantity"],
            asked["items"][0]["price"].as_f64()
        ),
        (&json!("Bela Rao"), &json!(2), Some(250.0))
    );
    w.refused(&path("book"), json!({}), CONFLICT, "").await;
    w.answer(Ok(at_courier("booked", "G1"))).await;
    let v = w.done(&path("label"), json!({})).await;
    assert_eq!(v["parcel"]["labelUrl"], "https://label.example/1.pdf");
    assert_eq!(v["parcel"]["can"]["cancel"], json!(true));
    w.answer(Ok(at_courier("booked", "G1"))).await;

    // On its way: one email, and the history of every card.
    w.news(&number, "picked-up", "G1").await;
    w.news(&number, "in-transit", "G1").await;
    let mail = w.letters("gift-card", "bela@example.com").await;
    let mail: Vec<_> = mail.iter().filter(|m| m.contains("G1")).collect();
    assert_eq!(mail.len(), 1, "{mail:?}");
    assert!(mail[0].contains("https://track.example/G1"), "{mail:?}");
    w.news(&number, "failed-delivery", "G1").await;
    let team = w.letter("team", "team@acme.com").await;
    assert!(team.contains("gift-cards/orders"), "{team}");
    w.news(&number, "delivered", "G1").await;
    let v = w.get(&format!("/gift-card-orders/{number}")).await;
    assert_eq!(v["parcel"]["status"], "delivered");
    for c in &v["items"].as_array().unwrap().clone() {
        let said = c["events"].to_string();
        assert!(said.contains("Asked a courier: Own delivery"), "{said}");
        assert!(said.contains("Delivered by the courier"), "{said}");
    }
    assert_eq!(w.get("/shipping").await["total"], json!(0));

    // Another one is called back and can go again; the tools do the same.
    let printed = w
        .managed("/gift-cards/print", json!({ "amount": 100, "quantity": 1 }))
        .await;
    let one = printed["cards"][0]["number"].as_str().unwrap().to_owned();
    let pay = format!(
        "/gift-cards/{}/payment",
        printed["cards"][0]["id"].as_str().unwrap()
    );
    w.done(&pay, json!({ "method": "cash" })).await;
    let mut t = Tools(w.h.mcp().await);
    let id = json!({ "id": one });
    let send = json!({ "id": one, "send": { "address": address } });
    t.write("ask_gift_parcel_prices", send).await;
    w.answer(Ok(prices("INR"))).await;
    t.confirmed("book_gift_parcel", id.clone()).await;
    w.answer(Ok(at_courier("booked", "G2"))).await;
    let v = t
        .write("follow_gift_parcel", json!({ "id": one, "label": true }))
        .await;
    assert_eq!(v["parcel"]["waiting"], "label");
    w.answer(Ok(at_courier("booked", "G2"))).await;
    t.write("follow_gift_parcel", id.clone()).await;
    w.answer(Ok(at_courier("booked", "G2"))).await;
    t.confirmed("cancel_gift_parcel", id).await;
    w.answer(Ok(at_courier("cancelled", "G2"))).await;
    let v = w.get(&format!("/gift-card-orders/{one}")).await;
    assert_eq!(
        (&v["parcel"]["status"], &v["parcel"]["can"]["rates"]),
        (&json!("cancelled"), &json!(true))
    );
    w.h.drop().await;
}
