//! What customers do for themselves in the apps: devices, messages, phone, email and photo, friends and their data; and
//! the customers that come from the CRM.

use super::{BOSS, HAND, ORG, World, day, field, id, ok};
use crate::kit::Get;
use crate::points;
use axum::body::Body;
use axum::http::Method;
use dashapp_sdui::testing::{pressed, submit, words};
use mongodb::bson::{Document, doc};
use portal_engine::customer::HEADER;
use portal_engine::records::{Actor, RecordView};
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000IHDR00000000";

impl World {
    async fn screen(&self, route: &str, key: &str) -> Value {
        let path = format!("/me/screens/profile/{route}");
        ok(self.app(Method::GET, &path, json!({}), key).await)
    }

    /// Fills a screen's fields and presses its button, as the app does.
    async fn press(&self, screen: &Value, label: &str, typed: Value, key: &str) -> super::Said {
        let (method, url, body) = submit(screen, label, &typed);
        let path = url.trim_start_matches(&format!("/api/public/customers/{ORG}"));
        let method = method.parse().unwrap();
        self.app(method, path, body, key).await
    }

    async fn who(&self, name: &str) -> RecordView {
        let all = self.all("customers").await;
        let found = all.into_iter().find(|c| c.s("name") == name);
        found.unwrap_or_else(|| panic!("no {name}"))
    }

    async fn signed(&self, phone: &str, name: &str) -> String {
        let said = self.sign_in(phone, name).await;
        said["session"].as_str().unwrap().to_owned()
    }

    async fn raw(
        &self,
        method: Method,
        path: &str,
        body: Vec<u8>,
        kind: &str,
        key: &str,
    ) -> (u16, Vec<u8>) {
        let path = format!("/api/public/customers/{ORG}/me/{path}");
        let headers = [
            (HEADER, key),
            ("content-type", kind),
            ("x-portal-request", "1"),
        ];
        let said = self
            .h
            .with_headers(method, &path, Body::from(body), &headers)
            .await;
        (said.0.as_u16(), said.1)
    }

    async fn upload(&self, bytes: &[u8], key: &str) -> (u16, Vec<u8>) {
        let mut body =
            b"--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"me.png\"\r\n\r\n"
                .to_vec();
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n--b--\r\n");
        self.raw(
            Method::POST,
            "new-photo",
            body,
            "multipart/form-data; boundary=b",
            key,
        )
        .await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn points_that_end_soon_are_told_once() {
    let w = World::new().await;
    w.rules(json!({ "loyaltyOn": true, "spendPerPoint": 100, "expireDays": 30, "remindDays": 5 }))
        .await;
    w.sale("s1", "9876543210", 1000.0, "completed").await;
    w.sale("s2", "9876543210", 500.0, "completed").await;
    w.h.run_schedules().await;
    assert!(w.all("notices").await.is_empty(), "there are 30 days left");
    let points = w.h.records.db.collection::<Document>("points");
    let near = doc! { "$set": { "values.expiresOn": day(3) } };
    points.update_many(doc! {}, near).await.unwrap();

    let rules = crate::settings::load(&w.h.records, ORG).await.unwrap();
    let by = Actor::person("x@y");
    let ida = w.all("customers").await.remove(0);
    let own = async |v: Value| {
        let v = crate::kit::vals(v);
        crate::kit::patch(&w.h.records, ORG, "customers", &ida.id, &v, &by)
            .await
            .unwrap();
    };
    own(json!({ "muted": ["points-whatsapp"] })).await;
    points::remind(&w.h.records, ORG, &rules, &by)
        .await
        .unwrap();
    assert!(
        w.all("notices").await.is_empty(),
        "she does not want to know"
    );
    own(json!({ "muted": [] })).await;
    for _ in 0..2 {
        points::remind(&w.h.records, ORG, &rules, &by)
            .await
            .unwrap();
    }
    let told = w.all("notices").await;
    assert_eq!(told.len(), 1);
    assert_eq!(
        (told[0].s("kind"), told[0].s("channel")),
        ("points", "whatsapp")
    );
    assert!(told[0].s("body").contains("15 of your points end soon"));
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_ends_their_other_sign_ins() {
    let w = World::new().await;
    let first = w.signed("9876543210", "Ida Moe").await;
    let second = w.signed("9876543210", "").await;
    let third = w.signed("9876543210", "").await;
    let ben = w.signed("9000000001", "Ben").await;
    let shown = w.screen("devices", &third).await;
    assert!(words(&shown).contains("This device") && words(&shown).contains("Pixel"));
    let theirs = w.all("sign-ins").await.remove(0).id;
    let end = format!("/me/devices/{theirs}/end");
    assert_eq!(w.app(Method::POST, &end, json!({}), &ben).await.0, 404);
    ok(w.app(Method::POST, &end, json!({}), &third).await);
    assert_eq!(w.app(Method::GET, "/me", json!({}), &first).await.0, 401);
    let said = ok(w
        .press(&shown, "Sign out the others", json!({}), &third)
        .await);
    assert_eq!(said["ended"], 1);
    assert_eq!(w.app(Method::GET, "/me", json!({}), &second).await.0, 401);
    ok(w.app(Method::GET, "/me", json!({}), &ben).await);
    let left = words(&w.screen("devices", &third).await);
    assert!(!left.contains("Sign out the others"), "{left}");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_chooses_what_we_write_and_where() {
    let w = World::new().await;
    let key = w.signed("9876543210", "Ida Moe").await;
    let all = w.screen("messages", &key).await;
    // The first switch is WhatsApp's; with it off, and no email known, nothing but codes can be sent.
    ok(w.press(&all, "Turn off", json!({}), &key).await);
    let ida = w.who("Ida Moe").await;
    assert_eq!(ida.values["whatsapp"], false);
    let give = format!("people/{}/points", ida.id);
    let some = json!({ "points": 5, "reason": "Sorry" });
    ok(w.post(BOSS, &give, some.clone()).await);
    assert!(w.all("notices").await.iter().all(|n| n.s("kind") == "code"));
    ok(w.app(Method::PUT, "/me", json!({ "sms": true }), &key)
        .await);
    ok(w.post(BOSS, &give, some.clone()).await);
    assert_eq!(w.all("notices").await.last().unwrap().s("channel"), "sms");
    ok(
        w.app(Method::PUT, "/me", json!({ "muted": ["points-sms"] }), &key)
            .await,
    );
    ok(w.post(BOSS, &give, some).await);
    assert_eq!(w.all("notices").await.len(), 2);
    field(
        &w.app(Method::PUT, "/me", json!({ "muted": ["code-sms"] }), &key)
            .await,
        "muted",
    );
    let why = json!({ "me.optOut": "Too many" });
    ok(
        w.press(&w.screen("messages", &key).await, "Send", why, &key)
            .await,
    );
    assert_eq!(w.who("Ida Moe").await.s("optOut"), "Too many");
    // The code comes all the same.
    w.signed("9876543210", "").await;
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_moves_to_another_number() {
    let w = World::new().await;
    let key = w.signed("9876543210", "Ida Moe").await;
    w.signed("9000000001", "Ben").await;
    let page = w.screen("phone", &key).await;
    let ask = async |to: &str| {
        let typed = json!({ "change.contact": to });
        w.press(&page, "Send me a code", typed, &key).await
    };
    let confirm = async |to: &str, code: &str| {
        let typed = json!({ "change.contact": to, "change.code": code });
        w.press(&page, "Confirm", typed, &key).await
    };
    field(&ask("+91 98765 43210").await, "contact");
    field(&ask("12").await, "contact");
    ok(ask("9000000001").await);
    let code = w.code().await;
    assert!(field(&confirm("9000000001", &code).await, "contact").contains("Another customer"));
    ok(ask("9000000002").await);
    let code = w.code().await;
    // It is no code to sign in, and works for its number only.
    let into = json!({ "phone": "9000000002", "code": code, "name": "Eve" });
    field(&w.app(Method::POST, "/verify", into, "").await, "code");
    field(&confirm("9000000003", &code).await, "code");
    ok(confirm("9000000002", &code).await);
    field(&confirm("9000000002", &code).await, "code");
    let ida = w.who("Ida Moe").await;
    assert_eq!(
        (ida.s("phone"), ida.s("phoneKey")),
        ("9000000002", "9000000002")
    );
    assert_eq!(w.all("sign-ins").await[0].s("phone"), "9000000002");
    ok(w.app(Method::GET, "/me", json!({}), &key).await);
    assert_eq!(
        w.sign_in("9000000002", "").await["customer"]["id"],
        json!(ida.id)
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_confirmed_email_signs_the_same_customer_in() {
    let w = World::new().await;
    let key = w.signed("9876543210", "Ida Moe").await;
    ok(
        w.app(Method::PUT, "/me", json!({ "email": "ida@x.test" }), &key)
            .await,
    );
    let enter = async || {
        let mail = json!({ "email": "Ida@X.test" });
        ok(w.app(Method::POST, "/code", mail, "").await);
        let last = w.all("notices").await.pop().unwrap();
        assert_eq!(
            (last.s("channel"), last.s("email")),
            ("email", "ida@x.test")
        );
        let body = json!({ "email": "ida@x.test", "code": w.code().await, "app": "Acme" });
        w.app(Method::POST, "/verify", body, "").await
    };
    field(
        &w.app(Method::POST, "/code", json!({ "email": "98765" }), "")
            .await,
        "email",
    );
    assert!(field(&enter().await, "email").contains("Nobody confirmed"));
    let page = w.screen("email", &key).await;
    ok(w.press(&page, "Send me a code", json!({}), &key).await);
    let code = json!({ "change.code": w.code().await });
    ok(w.press(&page, "Confirm", code, &key).await);
    assert!(words(&w.screen("email", &key).await).contains("is confirmed"));
    let ida = w.who("Ida Moe").await;
    let said = ok(enter().await);
    assert_eq!(said["customer"]["id"], json!(ida.id));
    assert_eq!(
        w.all("sign-ins").await.pop().unwrap().s("phone"),
        "9876543210"
    );

    // The same email in different capitals stays confirmed; when the team changes the phone, it does not.
    let save = async |phone: &str| {
        let now = w.who("Ida Moe").await;
        let v = json!({ "name": "Ida Moe", "phone": phone, "email": "ida@x.test", "emailKey": "eve@x.test" });
        let body = json!({ "values": v, "version": now.version });
        ok(
            w.call(HAND, Method::PUT, &format!("m/customers/{}", now.id), body)
                .await,
        );
        w.who("Ida Moe").await.s("emailKey").to_owned()
    };
    assert_eq!(save("+91 9876543210").await, "ida@x.test");
    assert_eq!(save("9000000001").await, "");
    assert!(field(&enter().await, "email").contains("Nobody confirmed"));
    // Nor can a session of the old number confirm it for the new one.
    ok(w.press(&page, "Send me a code", json!({}), &key).await);
    let code = json!({ "change.code": w.code().await });
    let said = w.press(&page, "Confirm", code, &key).await;
    assert!(field(&said, "contact").contains("Sign in again"));
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_has_a_photo() {
    let w = World::new().await;
    let key = w.signed("9876543210", "Ida Moe").await;
    let ben = w.signed("9000000001", "Ben").await;
    assert_eq!(w.upload(b"hello", &key).await.0, 422);
    let mut large = PNG.to_vec();
    large.resize(5 * 1024 * 1024 + 1, 0);
    assert_eq!(w.upload(&large, &key).await.0, 422);
    assert_eq!(w.upload(PNG, "").await.0, 401);
    assert_eq!(w.upload(PNG, &key).await.0, 200);
    let look = async |key: &str| w.raw(Method::GET, "photo", vec![], "", key).await;
    assert_eq!(look(&key).await, (200, PNG.to_vec()));
    assert_eq!(look(&ben).await.0, 404);
    let page = w.screen("photo", &key).await;
    assert!(words(&page).contains("/me/photo?v="));
    let me = ok(w
        .app(Method::GET, "/me/screens/profile", json!({}), &key)
        .await);
    assert!(words(&me).contains("/me/photo?v="));
    ok(w.press(&page, "Remove the photo", json!({}), &key).await);
    assert_eq!(look(&key).await.0, 404);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_friend_brings_points_to_both_once() {
    let w = World::new().await;
    let ida = w.signed("9000000001", "Ida Moe").await;
    assert!(words(&w.screen("friends", &ida).await).contains("Not now"));
    let mut rules = ok(w.get(BOSS, "settings").await);
    rules["referralsOn"] = json!(true);
    let save = async |v: Value| w.call(BOSS, Method::PUT, "customers/settings", v).await;
    field(&save(rules.clone()).await, "referralsOn");
    rules["loyaltyOn"] = json!(true);
    rules["friendPoints"] = json!(0);
    rules["referralPoints"] = json!(0);
    field(&save(rules.clone()).await, "referralPoints");
    rules["friendPoints"] = json!(20);
    rules["referralPoints"] = json!(30);
    rules["remindDays"] = json!(91);
    field(&save(rules.clone()).await, "remindDays");
    rules["remindDays"] = json!(0);
    rules["earnIn"] = json!([]);
    ok(save(rules).await);

    let page = w.screen("friends", &ida).await;
    let code = w.who("Ida Moe").await.s("referralCode").to_owned();
    assert!(words(&page).contains(&code));
    let share = &pressed(&page, "Send it on WhatsApp")[0]["url"];
    assert!(
        share
            .as_str()
            .unwrap()
            .starts_with("https://wa.me/?text=Try%20Acme")
    );
    let give = async |code: &str, key: &str| {
        w.app(Method::POST, "/me/friends", json!({ "code": code }), key)
            .await
    };
    assert!(field(&give(&code, &ida).await, "code").contains("your own"));
    field(&give("NOPE", &ida).await, "code");
    field(&give("", &ida).await, "code");

    // Ben gives the code as he signs up, Cleo on the page afterwards, Dev too late.
    ok(
        w.app(Method::POST, "/code", json!({ "phone": "9000000002" }), "")
            .await,
    );
    let body = json!({ "phone": "9000000002", "code": w.code().await, "name": "Ben Roy", "referral": code.to_lowercase() });
    let ben = ok(w.app(Method::POST, "/verify", body, "").await);
    let ben = ben["session"].as_str().unwrap();
    assert_eq!(give(&code, ben).await.0, 409);
    ok(
        w.app(Method::GET, "/me/screens/profile/friends", json!({}), ben)
            .await,
    );
    let back = w.who("Ben Roy").await.s("referralCode").to_owned();
    assert!(field(&give(&back, &ida).await, "code").contains("yourself"));
    let cleo = w.signed("9000000003", "Cleo").await;
    let typed = json!({ "friend.code": code });
    ok(
        w.press(&w.screen("friends", &cleo).await, "Use it", typed, &cleo)
            .await,
    );
    w.sale("s0", "9000000004", 100.0, "completed").await;
    let dev = w.signed("9000000004", "").await;
    assert_eq!(give(&code, &dev).await.0, 409);

    let points = async || {
        let all = w.all("customers").await;
        let of = |n: &str| all.iter().find(|c| c.s("name") == n).unwrap().f("points");
        (of("Ida Moe"), of("Ben Roy"))
    };
    // The shop thanks for its own orders; a booked visit is not done yet.
    w.tell(
        "ecomm.orders.created",
        "o1",
        json!({ "number": "E1", "phone": "9000000002", "total": 50, "status": "paid" }),
    )
    .await;
    let visit = async |id: &str, status: &str| {
        let v = json!({ "what": "Cut", "phone": "9000000002", "clientName": "Ben Roy", "total": 300, "status": status });
        w.tell("salon.appointments.updated", id, v).await;
    };
    visit("a1", "booked").await;
    assert_eq!(points().await, (0.0, 0.0));
    visit("a1", "done").await;
    visit("a1", "done").await;
    visit("a2", "done").await;
    assert_eq!(points().await, (30.0, 20.0));
    let told = w.all("notices").await;
    assert!(
        told.iter()
            .any(|n| n.s("body").contains("30 points: a friend you sent came"))
    );
    let page = words(&w.screen("friends", &ida).await);
    assert!(page.contains("Ben") && page.contains("+30") && page.contains("Cleo"));
    assert!(!page.contains("Roy"), "a friend is shown by first name");
    // Called off after all: the points go back until another visit is done.
    visit("a1", "cancelled").await;
    assert_eq!(points().await, (0.0, 0.0));
    visit("a3", "done").await;
    assert_eq!(points().await, (30.0, 20.0));

    // Records that are joined keep one friend, and nobody is their own.
    let ids = [w.who("Ida Moe").await.id, w.who("Cleo").await.id];
    let path = format!("people/{}/merge", ids[0]);
    ok(w.post(BOSS, &path, json!({ "from": ids[1] })).await);
    let rows = w.all("referrals").await;
    let states: Vec<&str> = rows.iter().map(|r| r.s("status")).collect();
    assert_eq!(states, ["rewarded", "refused"]);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_sees_and_takes_their_data() {
    let w = World::new().await;
    let key = w.signed("9876543210", "इda Moe").await;
    w.sale("s1", "9876543210", 500.0, "completed").await;
    let who = w.who("इda Moe").await;
    let note = json!({ "text": "Complains a lot" });
    ok(w.post(HAND, &format!("people/{}/notes", who.id), note)
        .await);
    let give = json!({ "points": 5, "reason": "Sorry" });
    ok(w.post(BOSS, &format!("people/{}/points", who.id), give)
        .await);
    let page = w.screen("privacy", &key).await;
    let url = pressed(&page, "Copy for another service (JSON)")[0]["url"].clone();
    assert!(url.as_str().unwrap().ends_with("/me/copy/my-data.json"));
    let (status, bytes) = w
        .raw(Method::GET, "copy/my-data.json", vec![], "", &key)
        .await;
    assert_eq!(status, 200);
    let copy: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        (&copy["business"], &copy["you"]["name"]),
        (&json!("Acme"), &json!("इda Moe"))
    );
    assert_eq!(copy["orders and visits"].as_array().unwrap().len(), 2);
    assert_eq!(copy["devices"][0]["device"], "Pixel");
    assert_eq!(copy["messages"][0]["subject"], "You got points");
    let text = String::from_utf8(bytes).unwrap();
    assert!(!text.contains("Complains") && !text.contains("keyHash"));
    let (status, pdf) = w
        .raw(Method::GET, "copy/my-data.pdf", vec![], "", &key)
        .await;
    assert_eq!(status, 200);
    assert!(pdf.starts_with(b"%PDF"));
    assert_eq!(
        w.raw(Method::GET, "copy/other.txt", vec![], "", &key)
            .await
            .0,
        404
    );
    assert_eq!(
        w.raw(Method::GET, "copy/my-data.pdf", vec![], "", "")
            .await
            .0,
        401
    );

    // Who does not want to be grouped is in no segment.
    let s = id(&ok(w.save("segments", json!({ "name": "All" })).await));
    let people = async || ok(w.get(HAND, &format!("segments/{s}")).await)["total"].clone();
    assert_eq!(people().await, 1);
    ok(
        w.app(Method::PUT, "/me", json!({ "tracking": false }), &key)
            .await,
    );
    assert_eq!(people().await, 0);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_won_deal_makes_its_company_a_customer() {
    let w = World::new().await;
    let contact = |name: &str, phone: &str| json!({ "name": name, "company": "Moe Traders", "phone": phone, "email": "Buy@Moe.test" });
    w.tell(
        "crm.contacts.created",
        "c1",
        contact("Ida Moe", "+91 98765 43210"),
    )
    .await;
    w.tell(
        "crm.contacts.created",
        "c2",
        contact("Old One", "9000000009"),
    )
    .await;
    w.tell(
        "crm.contacts.deleted",
        "c2",
        contact("Old One", "9000000009"),
    )
    .await;
    w.tell(
        "crm.contacts.created",
        "c3",
        json!({ "name": "Nobody", "phone": "9000000008" }),
    )
    .await;
    let deal = async |id: &str, company: &str, stage: &str| {
        let v = json!({ "name": "Uniforms", "company": company, "contact": "", "value": 90000, "stage": stage });
        w.tell("crm.deals.updated", id, v).await;
    };
    deal("d1", "Moe Traders", "proposal").await;
    assert!(w.all("customers").await.is_empty());
    deal("d1", "Moe Traders", "won").await;
    deal("d1", "Moe Traders", "won").await;
    let moe = w.who("Moe Traders").await;
    assert_eq!(
        (
            moe.s("kind"),
            moe.s("contactPerson"),
            moe.s("phoneKey"),
            moe.s("email")
        ),
        ("company", "Ida Moe", "9876543210", "buy@moe.test")
    );
    assert_eq!(
        (moe.f("spent"), moe.list("portals")),
        (0.0, vec!["crm".to_owned()])
    );
    deal("d2", " moe traders ", "won").await;
    deal("d1", "Moe Traders", "lost").await;
    let done = w.all("activity").await;
    let states: Vec<_> = done.iter().map(|a| (a.s("kind"), a.s("status"))).collect();
    assert_eq!(states, [("deal", "lost"), ("deal", "won")]);
    assert_eq!(w.all("customers").await.len(), 1);

    // Nobody knows how to reach this one, and the number of the next is somebody's already.
    deal("d3", "Quiet Ltd", "won").await;
    let quiet = w.who("Quiet Ltd").await;
    let v = json!({ "values": { "name": "Quiet Ltd", "kind": "company", "city": "Pune" }, "version": quiet.version });
    ok(
        w.call(HAND, Method::PUT, &format!("m/customers/{}", quiet.id), v)
            .await,
    );
    let twin = json!({ "name": "Ida Moe", "company": "Second Co", "phone": "9876543210" });
    w.tell("crm.contacts.updated", "c4", twin).await;
    let v = json!({ "name": "Caps", "company": "Second Co", "contact": "ida moe", "value": 5, "stage": "won" });
    w.tell("crm.deals.created", "d4", v).await;
    let second = w.who("Second Co").await;
    assert_eq!(
        (second.s("contactPerson"), second.s("phone")),
        ("Ida Moe", "")
    );
    // Reached later: the next deal completes the record.
    let known = json!({ "name": "Q", "company": "Quiet Ltd", "phone": "9000000005", "email": "q@quiet.test" });
    w.tell("crm.contacts.created", "c5", known).await;
    deal("d5", "Quiet Ltd", "won").await;
    assert_eq!(w.who("Quiet Ltd").await.s("phone"), "9000000005");
    // A deal of a customer who was removed changes nothing.
    let gone = format!("m/customers/{}", w.who("Second Co").await.id);
    ok(w.call(BOSS, Method::DELETE, &gone, json!({})).await);
    let v = json!({ "name": "Caps", "company": "Second Co", "value": 5, "stage": "lost" });
    w.tell("crm.deals.updated", "d4", v).await;
    w.h.drop().await;
}
