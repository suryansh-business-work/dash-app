//! The rental desk: pieces are never promised twice, late ones stay out, and marking back frees them.

use crate::rules::today;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::testing::sso;
use serde_json::{Value, json};

const PUT: Method = Method::PUT;
const ITEMS: &str = "/rental-items";

fn day(n: i64) -> String {
    add_days(&today(), n)
}

impl World {
    async fn thing(&self, stock: i64) -> Value {
        let body = json!({ "name": "Tent", "stock": stock, "rentPerDay": 100, "deposit": 500, "owner": "Asha", "ownerEmail": "asha@x.com" });
        let (s, v) = self.ask(&self.priya, PUT, ITEMS, body).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["record"].clone()
    }

    async fn rent(&self, thing: &str, n: i64, from: i64, to: i64) -> (StatusCode, Value) {
        let v = json!({ "thing": thing, "quantity": n, "renter": "Kiran", "startDate": day(from), "endDate": day(to) });
        let body = json!({ "values": v });
        self.ask(&self.priya, Method::POST, "/new/rentals", body)
            .await
    }

    async fn tent(&self) -> Value {
        self.read("/rental-desk").await["things"][0].clone()
    }
}

#[tokio::test]
async fn stock_is_never_promised_twice() {
    let w = world().await;
    let id = w.thing(3).await["id"].as_str().unwrap().to_owned();
    // Eight people at the same moment, three tents.
    let all = futures::future::join_all((0..8).map(|_| w.rent(&id, 1, 0, 2))).await;
    let ok = all.iter().filter(|a| a.0 == StatusCode::CREATED).count();
    assert_eq!(ok, 3, "{all:?}");
    let no = all.iter().find(|a| a.0 != StatusCode::CREATED).unwrap();
    assert_eq!(no.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(no.1["fields"]["quantity"], "None is free on these days.");
    let made = &all.iter().find(|a| a.0 == StatusCode::CREATED).unwrap().1["values"];
    assert_eq!(
        (&made["item"], &made["owner"], &made["rentAmount"]),
        (&json!("Tent"), &json!("Asha"), &json!(300.0))
    );
    assert_eq!(made["depositAmount"], 500.0);
    let t = w.tent().await;
    assert_eq!((&t["out"], &t["free"]), (&json!(3), &json!(0)));

    // Other days are free, up to the stock.
    assert_eq!(w.rent(&id, 2, 3, 4).await.0, StatusCode::CREATED);
    let (_, e) = w.rent(&id, 2, 4, 6).await;
    assert_eq!(e["fields"]["quantity"], "Only 1 free on these days.");
    assert_eq!(w.tent().await["ahead"], 2);

    // An assistant is held to the same stock.
    let ask = json!({ "thing": id, "quantity": 1, "startDate": day(1), "endDate": day(1) });
    let ask = serde_json::from_value(ask).unwrap();
    let e = crate::rentals::add(&w.h.records, ORG, "priya@acme.com", &ask).await;
    assert!(e.is_err());
    w.h.drop().await;
}

#[tokio::test]
async fn the_desk_shows_what_is_out_and_late_and_takes_it_back() {
    let w = world().await;
    let id = w.thing(2).await["id"].as_str().unwrap().to_owned();
    let (s, late) = w.rent(&id, 1, -4, -2).await;
    assert_eq!(s, StatusCode::CREATED, "{late}");
    // A late one is still out, so only one is free on any day to come.
    let (_, e) = w.rent(&id, 2, 5, 6).await;
    assert_eq!(e["fields"]["quantity"], "Only 1 free on these days.");
    assert_eq!(w.rent(&id, 1, 0, 1).await.0, StatusCode::CREATED);
    // Something that is not on the desk is out as well.
    let other = json!({ "item": "Projector", "rentAmount": 1, "startDate": day(0) });
    w.post("/new/rentals", json!({ "values": other })).await;
    let desk = w.read("/rental-desk").await;
    assert_eq!(desk["out"].as_array().unwrap().len(), 2, "{desk}");
    assert_eq!(desk["overdue"][0]["record"]["id"], late["id"]);
    assert_eq!(desk["overdue"][0]["daysLate"], 2);
    assert_eq!(desk["things"][0]["free"], 0);

    let back = format!("/rentals/{}/close", late["id"].as_str().unwrap());
    w.post(&back, json!({ "outcome": "returned" })).await;
    let desk = w.read("/rental-desk").await;
    assert_eq!(desk["overdue"], json!([]));
    assert_eq!(desk["things"][0]["free"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn things_are_kept_by_managers_and_never_fall_below_what_is_out() {
    let w = world().await;
    let t = w.thing(3).await;
    let id = t["id"].as_str().unwrap().to_owned();
    assert_eq!(w.rent(&id, 2, 1, 3).await.0, StatusCode::CREATED);
    let change = |stock: i64, more: Value| {
        let mut b = json!({ "id": id, "version": t["version"], "name": "Tent", "stock": stock });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        w.ask(&w.priya, PUT, ITEMS, b)
    };
    let (_, e) = change(1, json!({})).await;
    let why = "2 are out or booked already, so there cannot be fewer.";
    assert_eq!(e["fields"]["stock"], why);
    let (s, v) = change(2, json!({ "paused": true })).await;
    assert_eq!(
        (s, &v["record"]["values"]["stock"]),
        (StatusCode::OK, &json!(2))
    );
    // That version is old now, and a paused thing is not rented.
    assert_eq!(change(5, json!({})).await.0, StatusCode::CONFLICT);
    let (_, e) = w.rent(&id, 1, 8, 9).await;
    assert_eq!(e["fields"]["thing"], "This is not for rent at the moment.");
    assert!(w.rent("nope", 1, 8, 9).await.1["fields"]["thing"].is_string());

    let bad = json!({ "name": " ", "stock": -1, "rentPerDay": -1, "deposit": -1 });
    let (_, e) = w.ask(&w.priya, PUT, ITEMS, bad).await;
    assert_eq!(e["fields"].as_object().unwrap().len(), 4, "{e}");
    let (_, e) = w.ask(&w.priya, PUT, ITEMS, json!({ "name": "TENT" })).await;
    assert!(e["fields"]["name"].is_string());
    let (s, _) = w.ask(&w.dev, PUT, ITEMS, json!({ "name": "Bike" })).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let eve = sso("eve@other.com", false);
    let (s, _) = w.ask(&eve, Method::GET, "/rental-desk", Value::Null).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}
