//! Digital gift cards: bought, paid, sent, redeemed, given and stopped.

use super::accounts::shop_with_accounts;
use super::store::key;
use super::*;
use crate::util::day_in;

/// The code in a gift card's email.
fn code_in(letter: &str) -> String {
    let at = letter.find("Your code: ").unwrap() + 11;
    letter[at..at + 19].to_owned()
}

#[tokio::test]
async fn gift_cards_are_bought_paid_and_redeemed() {
    let w = shop_with_accounts().await;
    let buy = |n: usize, more: Value| {
        let mut card = json!({
            "amount": 500, "toName": "Bela", "toEmail": "Bela@example.com", "message": "Happy <birthday>",
            "fromName": "Asha", "fromEmail": "asha@example.com",
        });
        for (k, v) in more.as_object().unwrap() {
            card[k] = v.clone();
        }
        json!({ "key": key(n), "card": card })
    };
    let (s, _) = w.form("/gift-cards", buy(1, json!({}))).await;
    assert_eq!(s, NOT_FOUND, "not sold yet");
    assert_eq!(w.seen("/gift-cards").await["on"], json!(false));
    w.settings(
        json!({ "giftCardsOn": true, "customerEmails": true, "teamEmail": "team@acme.com" }),
    )
    .await;
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";
    let path = format!("/api/o/{ORG}/files");
    let (_, f) = w.h.upload(&path, "cake.png", png, Some(&w.owner)).await;
    let file = f["id"].as_str().or(f["file"]["id"].as_str()).unwrap();
    let cake =
        json!({ "name": "Cake", "colour": "#C2410C", "image": file, "occasion": "birthday" });
    let design = w.made("gift-designs", cake).await;
    let off = w
        .made("gift-designs", json!({ "name": "Old", "active": false }))
        .await;
    let bad = json!({ "name": "Bad", "colour": "red;}" });
    let (s, v) = w.record(&w.owner, "gift-designs", bad).await;
    assert!(s == INVALID && v["fields"]["colour"].is_string(), "{v}");
    let offer = w.seen("/gift-cards").await;
    assert_eq!(offer["amounts"], json!([500, 1000, 2000]));
    assert_eq!(offer["designs"][0]["image"], json!(file));
    assert_eq!(offer["designs"].as_array().unwrap().len(), 1);
    assert_eq!(w.visit(&format!("/images/{file}")).await.0, OK);
    for (more, field) in [
        (json!({ "amount": 3 }), "amount"),
        (json!({ "quantity": 6 }), "quantity"),
        (json!({ "toEmail": "bela" }), "toEmail"),
        (json!({ "fromEmail": "" }), "fromEmail"),
        (json!({ "fromEmail": "x" }), "fromEmail"),
        (json!({ "fromName": " " }), "fromName"),
        (json!({ "design": off }), "design"),
        (json!({ "sendOn": "2020-01-01" }), "sendOn"),
        (json!({ "message": "x".repeat(501) }), "message"),
    ] {
        let (s, v) = w.form("/gift-cards", buy(1, more)).await;
        assert!(
            s == INVALID && v["fields"][field].is_string(),
            "{field}: {v}"
        );
    }
    let short = json!({ "key": "short" });
    assert_eq!(w.form("/gift-cards", short).await.0, BAD);
    let robot = json!({ "website": "x" });
    assert_eq!(w.sent("/gift-cards", robot).await["number"], "");
    let two = json!({ "quantity": 2, "design": design });
    let v = w.sent("/gift-cards", buy(1, two.clone())).await;
    assert_eq!(v["number"], "GIFT-1001");
    assert_eq!(
        (&v["total"], &v["payNote"]),
        (&json!(1000), &json!("Account 12-34"))
    );
    let again = w.sent("/gift-cards", buy(1, two)).await;
    assert_eq!(again["number"], "GIFT-1001", "the same click");
    let told = w.letter("gift-card", "asha@example.com").await;
    assert!(told.contains("GIFT-1001"));
    let told = w.letter("team", "team@acme.com").await;
    assert!(told.contains("/gift-cards"));
    let all = w.get("/gift-cards").await;
    assert_eq!(all["total"], 2);
    assert_eq!(all["figures"]["waiting"]["amount"], 1000);
    let early = w.letters("gift-card", "bela@example.com").await;
    assert!(early.is_empty(), "no code before the money");

    let id = all["items"][0]["id"].as_str().unwrap().to_owned();
    let path = format!("/gift-cards/{id}/payment");
    for method in ["store-credit", "magic"] {
        let body = json!({ "method": method });
        w.refused(&path, body, INVALID, "method").await;
    }
    let card = json!({ "method": "card", "reference": "TX-9" });
    let v = w.done(&path, card.clone()).await;
    assert_eq!(
        (&v["status"], &v["designName"]),
        (&json!("active"), &json!("Cake"))
    );
    assert_eq!(v["others"][0]["status"], "active", "the whole purchase");
    w.refused(&path, card, CONFLICT, "").await;
    let paid = &w.list("payments").await[0];
    assert_eq!(
        (&paid["orderNumber"], &paid["amount"]),
        (&json!("GIFT-1001"), &json!(1000.0))
    );
    let letters = w.letters("gift-card", "bela@example.com").await;
    assert_eq!(letters.len(), 2);
    assert!(letters[0].contains("Happy &lt;birthday&gt;"));
    assert!(letters[0].contains(&format!("/images/{file}")));
    let (first, second) = (code_in(&letters[0]), code_in(&letters[1]));
    assert_ne!(first, second);
    // Nobody at the shop can read a code.
    let plain = first.replace('-', "");
    for text in [
        w.get("/gift-cards").await.to_string(),
        w.get(&format!("/gift-cards/{id}")).await.to_string(),
        json!(w.list("notices").await).to_string(),
    ] {
        assert!(!text.contains(&first) && !text.contains(&plain), "{text}");
    }

    let redeem = |code: &str| Some(json!({ "code": code }));
    let path = "/account/redeem";
    let (s, _) = w.form(path, json!({ "code": first })).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (bela, _) = w
        .signed("bela@example.com", json!({ "name": "Bela" }))
        .await;
    let typed = first.to_lowercase().replace('-', " ");
    // Two clicks at once: one credit.
    let both = (0..2).map(|_| w.as_shopper(&bela, path, redeem(&typed)));
    let both = futures::future::join_all(both).await;
    assert_eq!(both.iter().filter(|(s, _)| *s == OK).count(), 1, "{both:?}");
    let me = w.shopper(&bela, "/account", None).await;
    assert_eq!(me["account"]["credit"], 500);
    let used = w.get("/gift-cards?status=used").await;
    assert_eq!(
        (&used["total"], &used["items"][0]["customerName"]),
        (&json!(1), &json!("Bela"))
    );
    // Wrong codes lock the door, also for the right one.
    for _ in 0..5 {
        let (s, _) = w
            .as_shopper(&bela, path, redeem("AAAA-BBBB-CCCC-DDDD"))
            .await;
        assert!(s == INVALID || s == StatusCode::TOO_MANY_REQUESTS);
    }
    let (s, _) = w.as_shopper(&bela, path, redeem(&second)).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    w.older("_shop_wrong_codes", "until", 0).await;
    w.shopper(&bela, path, redeem(&second)).await;
    let v = w.shopper(&bela, "/account/credit", None).await;
    assert_eq!(v["credit"], 1000);
    let (s, _) = w.call(&w.other, Method::GET, "/gift-cards", None).await;
    assert_ne!(s, OK);
    w.settings(json!({ "testOn": true })).await;
    let (s, _) = w.form("/gift-cards", buy(3, json!({}))).await;
    assert_eq!(s, NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_shop_gives_and_stops_gift_cards() {
    let w = shop_with_accounts().await;
    let give = |more: Value| {
        let mut b =
            json!({ "card": { "amount": 25, "toName": "Bela", "toEmail": "bela@example.com" } });
        for (k, v) in more.as_object().unwrap() {
            if k == "method" {
                b[k] = v.clone();
            } else {
                b["card"][k] = v.clone();
            }
        }
        b
    };
    w.refused("/gift-cards", give(json!({})), FORBIDDEN, "")
        .await;
    for (more, field) in [
        (json!({ "amount": 0 }), "amount"),
        (json!({ "amount": "9999999999", "quantity": 50 }), "amount"),
        (json!({ "quantity": 51 }), "quantity"),
        (json!({ "method": "store-credit" }), "method"),
    ] {
        let (s, v) = w.owned("/gift-cards", give(more)).await;
        assert!(
            s == INVALID && v["fields"][field].is_string(),
            "{field}: {v}"
        );
    }
    let v = w.managed("/gift-cards", give(json!({}))).await;
    let free = v["cards"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(v["cards"][0]["status"], "active");
    let old = code_in(&w.letter("gift-card", "bela@example.com").await);
    let send = format!("/gift-cards/{free}/send");
    w.refused(&send, json!({}), FORBIDDEN, "").await;
    let (s, _) = w.owned(&send, json!({ "email": "x" })).await;
    assert_eq!(s, INVALID);
    w.managed(&send, json!({ "email": "b2@example.com" })).await;
    let new = code_in(&w.letter("gift-card", "b2@example.com").await);
    let (bela, _) = w.signed("bela@example.com", json!({})).await;
    let redeem = |code: &str| Some(json!({ "code": code }));
    let path = "/account/redeem";
    let (s, _) = w.as_shopper(&bela, path, redeem(&old)).await;
    assert_eq!(s, INVALID, "the old code");
    let stop = format!("/gift-cards/{free}/cancel");
    let why = json!({ "note": "Wrong person" });
    w.refused(&stop, why.clone(), FORBIDDEN, "").await;
    let (_, v) = w.owned(&stop, json!({})).await;
    assert!(v["fields"]["note"].is_string());
    let money = json!({ "note": "x", "method": "cash" });
    assert_eq!(w.owned(&stop, money).await.0, INVALID, "nobody paid");
    let v = w.managed(&stop, why.clone()).await;
    assert_eq!(v["status"], "cancelled");
    assert_eq!(w.owned(&stop, why.clone()).await.0, CONFLICT);
    assert_eq!(w.owned(&send, json!({})).await.0, CONFLICT);
    let (s, _) = w.as_shopper(&bela, path, redeem(&new)).await;
    assert_eq!(s, INVALID);
    let (s, _) = w.owned("/gift-cards/none/cancel", why).await;
    assert_eq!(s, NOT_FOUND);

    // Sold in person for a day to come, then sent by the clock.
    let later = json!({ "toEmail": "cara@example.com", "sendOn": day_in(3), "method": "cash", "quantity": 2 });
    let v = w.managed("/gift-cards", give(later)).await;
    assert_eq!(
        (&v["cards"][1]["number"], &v["cards"][1]["status"]),
        (&json!("GIFT-1002-2"), &json!("scheduled"))
    );
    assert_eq!(w.list("payments").await[0]["amount"], 50.0);
    crate::giftcards::sweep(w.h.records.clone()).await.unwrap();
    let early = w.letters("gift-card", "cara@example.com").await;
    assert!(early.is_empty());
    let coll = w.h.records.db.collection::<Document>("_shop_gift_cards");
    let today = doc! { "$set": { "sendOn": day_in(0) } };
    coll.update_many(doc! { "status": "scheduled" }, today)
        .await
        .unwrap();
    for _ in 0..2 {
        crate::giftcards::sweep(w.h.records.clone()).await.unwrap();
    }
    let letters = w.letters("gift-card", "cara@example.com").await;
    assert_eq!(letters.len(), 2, "once each");
    let id = v["cards"][0]["id"].as_str().unwrap();
    let back = json!({ "note": "Changed her mind", "method": "cash" });
    w.managed(&format!("/gift-cards/{id}/cancel"), back).await;
    let money = w.list("payments").await;
    assert!(
        money
            .iter()
            .any(|p| p["kind"] == "refund" && p["amount"] == 25.0)
    );
    // Past its day.
    let late = doc! { "$set": { "until": day_in(-1) } };
    coll.update_many(doc! { "status": "active" }, late)
        .await
        .unwrap();
    let late = w.get("/gift-cards?status=expired").await;
    assert_eq!(late["total"], 1);
    assert_eq!(late["figures"]["expired"]["count"], 1);
    assert_eq!(late["figures"]["active"]["count"], 0);
    assert_eq!(w.get("/gift-cards?status=active").await["total"], 0);
    let mut said = String::new();
    for letter in &letters {
        let (s, v) = w.as_shopper(&bela, path, redeem(&code_in(letter))).await;
        assert_eq!(s, INVALID);
        said += v["fields"]["code"].as_str().unwrap();
    }
    assert!(said.contains("could be redeemed until"), "{said}");
    w.h.drop().await;
}

#[tokio::test]
async fn cards_on_paper_work_once_they_are_sold() {
    let w = shop_with_accounts().await;
    w.settings(json!({ "customerEmails": true })).await;
    let path = "/gift-cards/print";
    let three = json!({ "amount": 250, "quantity": 3, "note": "Christmas market" });
    w.refused(path, three.clone(), FORBIDDEN, "").await;
    for (body, field) in [
        (json!({ "amount": 0, "quantity": 3 }), "amount"),
        (json!({ "amount": 250, "quantity": 101 }), "quantity"),
        (
            json!({ "amount": 250, "quantity": 1, "note": "x".repeat(201) }),
            "note",
        ),
    ] {
        let (s, v) = w.call(&w.owner, Method::POST, path, Some(body)).await;
        assert!(s == INVALID && v["fields"][field].is_string(), "{v}");
    }
    let made = w.managed(path, three).await;
    let of = |i: usize, k: &str| made["cards"][i][k].as_str().unwrap().to_owned();
    assert_eq!(made["cards"].as_array().unwrap().len(), 3);
    assert_eq!(of(2, "number"), format!("{}-3", of(0, "number")));
    let list = w.get("/gift-cards?status=printed").await;
    assert_eq!(list["figures"]["printed"]["amount"], 750);
    let one = w.get(&format!("/gift-cards/{}", of(0, "id"))).await;
    assert!(!format!("{list}{one}").contains(&of(0, "code")));

    // On the shelf a code is worth nothing.
    let (bela, _) = w
        .signed("bela@example.com", json!({ "name": "Bela" }))
        .await;
    let redeem = |i: usize| Some(json!({ "code": of(i, "code") }));
    let (s, _) = w.as_shopper(&bela, "/account/redeem", redeem(0)).await;
    assert_eq!(s, INVALID);
    let sell = format!("/gift-cards/{}/payment", of(0, "id"));
    let v = w.done(&sell, json!({ "method": "cash" })).await;
    assert_eq!(
        (&v["status"], &v["others"][0]["status"]),
        (&json!("active"), &json!("printed"))
    );
    assert!(v["until"].is_string());
    w.refused(&sell, json!({ "method": "cash" }), CONFLICT, "")
        .await;
    assert_eq!(w.list("payments").await[0]["amount"], 250.0);
    w.shopper(&bela, "/account/redeem", redeem(0)).await;
    let me = w.shopper(&bela, "/account", None).await;
    assert_eq!(me["account"]["credit"], 250);

    // A lost one gets another code by email.
    let second = format!("/gift-cards/{}", of(1, "id"));
    w.done(&format!("{second}/payment"), json!({ "method": "cash" }))
        .await;
    let again = format!("{second}/send");
    let (s, v) = w
        .call(&w.owner, Method::POST, &again, Some(json!({})))
        .await;
    assert!(s == INVALID && v["fields"]["email"].is_string(), "{v}");
    w.managed(&again, json!({ "email": "bela@example.com" }))
        .await;
    let (s, _) = w.as_shopper(&bela, "/account/redeem", redeem(1)).await;
    assert_eq!(s, INVALID, "the code on paper stopped");

    // What is left of a batch goes together.
    let two = json!({ "amount": 100, "quantity": 2 });
    let batch = w.managed(path, two).await;
    let first = batch["cards"][0]["id"].as_str().unwrap();
    let stop = json!({ "note": "Misprint", "all": true });
    let v = w
        .managed(&format!("/gift-cards/{first}/cancel"), stop)
        .await;
    assert_eq!(v["others"][0]["status"], "cancelled");
    let left = w.get("/gift-cards?status=printed").await;
    assert_eq!(left["total"], 1, "the other batch stays");
    // Another organization has none of them.
    let theirs = format!("/api/o/other/shop/gift-cards/{first}");
    let (s, _) = w.h.call(Method::GET, &theirs, None, Some(&w.other)).await;
    assert_eq!(s, NOT_FOUND);
    w.h.drop().await;
}
