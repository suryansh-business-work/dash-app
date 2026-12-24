//! The buyer's app: site visits, their booking and their letters, and nothing of anybody else.

use crate::kit::{Read, iso, now_ms, values};
use crate::tests::{ORG, Said, World, id, ok, today};
use axum::body::Body;
use axum::http::Method;
use portal_engine::customer::{HEADER, fingerprint, new_key, remember};
use serde_json::{Value, json};

const HOUR: i64 = 3_600_000;

impl World {
    /// Signs a phone in at the Customers portal; the key its app keeps.
    pub async fn phone(&self, name: &str, phone: &str) -> String {
        let key = new_key();
        let v = json!({ "customer": format!("c-{name}"), "name": name, "phone": phone, "app": "realstate", "status": "active",
            "until": iso(now_ms() + 24 * HOUR), "keyHash": fingerprint(&key) });
        remember(&self.h.records, ORG, &values(v)).await.unwrap();
        key
    }

    pub async fn app(&self, key: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        let path = format!("/api/public/realstate/{ORG}/me/{path}");
        self.h
            .call_with(method, &path, body, None, &[(HEADER, key)])
            .await
    }

    /// A screen of the app as text.
    pub async fn sees(&self, key: &str, route: &str) -> String {
        let path = format!("screens/{route}");
        ok(self.app(key, Method::GET, &path, Value::Null).await).to_string()
    }

    /// Status and start of a file the app opens.
    pub async fn opens(&self, key: &str, url: &str) -> (u16, bool) {
        let (status, bytes) = self
            .h
            .with_headers(Method::GET, url, Body::empty(), &[(HEADER, key)])
            .await;
        (status.as_u16(), bytes.starts_with(b"%PDF"))
    }
}

/// The addresses of the files a screen opens.
pub fn files(screen: &str) -> Vec<String> {
    let mut parts = screen.split('"');
    let all = parts.by_ref().filter(|p| p.ends_with(".pdf"));
    all.map(str::to_owned).collect()
}

#[tokio::test]
async fn photos_of_projects_on_show_are_seen_by_whoever_signed_in() {
    let w = World::new().await;
    let s = w.site().await;
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";
    let path = format!("/api/o/{ORG}/files");
    let mut photos = Vec::new();
    for name in ["front.png", "pool.png"] {
        let kept = ok(w.h.upload(&path, name, png, Some(&w.boss)).await);
        photos.push(id(&kept));
    }
    let key = w.phone("Meera", "+919811100022").await;
    let url = |id: &str| format!("/api/public/realstate/{ORG}/me/photos/{id}");
    assert_eq!(w.opens(&key, &url(&photos[0])).await.0, 404, "not used yet");
    let coll = &w.h.records.coll("projects");
    let project = &s.project;
    let set = |v: Value| async move {
        let set = mongodb::bson::doc! { "$set": mongodb::bson::to_bson(&v).unwrap() };
        let one = mongodb::bson::doc! { "_id": project };
        coll.update_one(one, set).await.unwrap();
    };
    set(json!({ "values.photos": [{ "id": photos[0] }, { "id": photos[1] }] })).await;
    let home = w.sees(&key, "home").await;
    assert!(home.contains(&url(&photos[0])) && !home.contains(&url(&photos[1])));
    let shown = w.sees(&key, &format!("project/{}", s.project)).await;
    assert!(photos.iter().all(|p| shown.contains(&url(p))), "{shown}");
    assert_eq!(w.opens(&key, &url(&photos[1])).await.0, 200);
    assert_eq!(w.opens("no", &url(&photos[1])).await.0, 401);
    set(json!({ "values.status": "pre-launch" })).await;
    assert_eq!(w.opens(&key, &url(&photos[1])).await.0, 404, "not on show");
}

#[tokio::test]
async fn a_buyer_asks_for_a_visit_and_calls_it_off() {
    let w = World::new().await;
    let s = w.site().await;
    let mut set = w.get("realstate/settings").await;
    set["teamEmail"] = json!("team@skyline.test");
    ok(w.boss(Method::PUT, "realstate/settings", set).await);
    assert_eq!(
        w.app("no", Method::GET, "screens/home", json!({})).await.0,
        401
    );
    // Somebody the sales team does not know yet.
    let key = w.phone("Meera", "+919811100022").await;
    let home = w.sees(&key, "home").await;
    assert!(home.contains("Hello Meera") && home.contains("Skyline Heights"));
    assert!(w.sees(&key, "visits").await.contains("No visits yet"));
    let shown = w.sees(&key, &format!("project/{}", s.project)).await;
    assert!(shown.contains(&format!("ask/{}", s.project)), "{shown}");
    let form = w.sees(&key, &format!("ask/{}", s.project)).await;
    assert!(form.contains("visit.project"), "{form}");

    let wish = |project: &str, at: &str| json!({ "project": project, "at": at, "pickup": "yes" });
    let soon = iso(now_ms() + 48 * HOUR);
    for (body, field) in [
        (wish("nope", &soon), "project"),
        (wish(&s.project, "tomorrow"), "at"),
        (wish(&s.project, &iso(now_ms() - HOUR)), "at"),
        (wish(&s.project, &iso(now_ms() + 90 * 24 * HOUR)), "at"),
    ] {
        let said = w.app(&key, Method::POST, "visits", body).await;
        assert_eq!(said.0, 422, "{}", said.1);
        assert!(said.1["fields"][field].is_string(), "{}", said.1);
    }
    let made = ok(w
        .app(&key, Method::POST, "visits", wish(&s.project, &soon))
        .await);
    let twice = w
        .app(&key, Method::POST, "visits", wish(&s.project, &soon))
        .await;
    assert_eq!(twice.0, 409, "{}", twice.1);
    let visit = made["id"].as_str().unwrap();
    let kept = w.values("visits", visit).await;
    assert!(kept.on("pickup") && kept.s("status") == "scheduled");
    let buyer = w.values("buyers", kept.s("buyer")).await;
    assert_eq!((buyer.s("name"), buyer.s("stage")), ("Meera", "new"));
    assert!(w.sees(&key, "visits").await.contains(visit));
    assert!(w.sees(&key, "home").await.contains("Your next visit"));

    // Nobody else sees it or calls it off.
    let other = w.phone("Ravi", "+919811100033").await;
    let off = format!("visits/{visit}/cancel");
    let screen = format!("screens/visit/{visit}");
    let no = w.app(&other, Method::POST, &off, json!({})).await;
    assert_eq!(no.0, 404, "{}", no.1);
    assert_eq!(w.app(&other, Method::GET, &screen, json!({})).await.0, 404);

    assert!(w.sees(&key, &format!("visit/{visit}")).await.contains(&off));
    ok(w.app(&key, Method::POST, &off, json!({})).await);
    assert_eq!(w.values("visits", visit).await.s("status"), "cancelled");
    let again = w.app(&key, Method::POST, &off, json!({})).await;
    assert_eq!(again.0, 409, "{}", again.1);
    let after = w.sees(&key, &format!("visit/{visit}")).await;
    assert!(after.contains("Cancelled") && !after.contains(&off));
    let told = w.h.told("realstate.notices.created").await;
    let team = told.iter().filter(|n| n["email"] == "team@skyline.test");
    assert_eq!(team.count(), 2, "asked and cancelled");
}

#[tokio::test]
async fn a_buyer_sees_what_is_paid_and_opens_only_their_own_letters() {
    let w = World::new().await;
    let s = w.site().await;
    let b = w.book(&s).await;
    let booking = id(&b);
    w.post(
        &format!("realstate/bookings/{booking}/allot"),
        json!({ "number": "AL-1" }),
    )
    .await;
    // The home has its total, what was paid and the letters; a cheque that bounced has none.
    let cheque = w
        .post("realstate/receipts", json!({ "booking": booking, "amount": 777_000, "receivedOn": today(), "mode": "cheque", "reference": "9", "bank": "HDFC", "note": "Buyer is difficult" }))
        .await;
    let bounced = cheque["id"].as_str().unwrap();
    w.post(&format!("realstate/receipts/{bounced}/bounce"), json!({}))
        .await;
    let dues = w.get(&format!("realstate/bookings/{booking}")).await["dues"].clone();
    let next = dues
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["values"]["status"] == "upcoming")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.post(&format!("realstate/dues/{next}/demand"), json!({}))
        .await;

    // Typed without the country code by the team, with it at the sign-in: the same person.
    let key = w.phone("Asha", "+919876543210").await;
    let home = w.sees(&key, "home").await;
    assert!(home.contains("Skyline Heights, A-201") && home.contains("₹5,00,000"));
    assert!(
        home.contains("Next: ") || home.contains(" was due on "),
        "{home}"
    );
    let shown = w.sees(&key, &format!("booking/{booking}")).await;
    assert!(shown.contains("On booking") && shown.contains("Allotted"));
    // The demand letter that was sent opens from the booking and from the home screen.
    let letter = format!("dues/{next}/demand.pdf");
    assert!(shown.contains(&letter), "{shown}");
    // What is left is the whole rest of the price, and what is asked for now stands beside it.
    assert!(shown.contains("Left") && shown.contains("Due now"));
    let v = w.values("bookings", &booking).await;
    let left = crate::kit::money(v.paise("total") - v.paise("collected"), "INR");
    assert!(shown.contains(&left), "{left}: {shown}");
    let papers = w.sees(&key, "documents").await;
    assert!(!papers.contains(bounced) && !papers.contains("difficult"));
    let all = files(&papers);
    assert!(
        all.len() >= 4,
        "allotment, demand, receipt and cost sheet: {papers}"
    );
    assert!(papers.contains("quote.pdf"), "{papers}");
    let other = w.phone("Ravi", "+919811100033").await;
    for url in &all {
        assert_eq!(w.opens(&key, url).await, (200, true), "{url}");
        assert_eq!(w.opens(&other, url).await.0, 404, "{url}");
        assert_eq!(w.opens("", url).await.0, 401, "{url}");
    }
    let gone = format!("/api/public/realstate/{ORG}/me/receipts/{bounced}/receipt.pdf");
    assert_eq!(w.opens(&key, &gone).await.0, 409);

    assert!(!w.sees(&other, "home").await.contains("A-201"));
    assert!(
        w.sees(&other, "documents")
            .await
            .contains("No documents yet")
    );
    let theirs = format!("screens/booking/{booking}");
    assert_eq!(w.app(&other, Method::GET, &theirs, json!({})).await.0, 404);
    for route in ["nope", "profile", "home/x", "project/nope", "ask/nope"] {
        let path = format!("screens/{route}");
        let said = w.app(&key, Method::GET, &path, json!({})).await;
        assert_eq!(said.0, 404, "{route}");
    }

    // Cancelled: no more dues, only what comes back.
    let why = json!({ "reason": "Changed mind", "forfeitPercent": 1 });
    w.post(&format!("realstate/bookings/{booking}/cancel"), why)
        .await;
    let home = w.sees(&key, "home").await;
    assert!(home.contains("still to come back to you") && !home.contains("Next: "));
    assert!(!home.contains("Changed mind"));
}
