//! The rest of the client app: free units and their prices, snags of one's own home, and the channel partner's screens.

use crate::kit::{Read, values};
use crate::tests::{ORG, Site, World, id, ok, today};
use crate::tests_me::files;
use axum::http::Method;
use dashapp_sdui::testing::{submit, words};
use mongodb::bson::{doc, to_bson};
use portal_engine::calendar::add_days;
use serde_json::{Value, json};

const BUYER: &str = "+919876543210";
const OTHER: &str = "+919811100033";
const BROKER: &str = "+919822200044";

impl World {
    async fn screen(&self, key: &str, route: &str) -> Value {
        let path = format!("screens/{route}");
        ok(self.app(key, Method::GET, &path, Value::Null).await)
    }

    async fn status(&self, key: &str, path: &str) -> u16 {
        let said = self.app(key, Method::GET, path, Value::Null).await;
        said.0.as_u16()
    }

    /// Types into a screen and presses its button, as the app does.
    async fn press(&self, key: &str, route: &str, label: &str, typed: Value) -> crate::tests::Said {
        let (method, url, body) = submit(&self.screen(key, route).await, label, &typed);
        assert_eq!(method, "POST");
        let me = format!("/api/public/realstate/{ORG}/me/");
        self.app(key, Method::POST, url.strip_prefix(&me).unwrap(), body)
            .await
    }

    /// Writes values straight into a record.
    async fn set(&self, module: &str, id: &str, v: Value) {
        let set = values(v);
        let set = set.iter().map(|(k, v)| (format!("values.{k}"), v.clone()));
        let set: serde_json::Map<String, Value> = set.collect();
        let change = doc! { "$set": to_bson(&set).unwrap() };
        let coll = self.h.records.coll(module);
        coll.update_one(doc! { "_id": id }, change).await.unwrap();
    }

    async fn partner(&self, name: &str, phone: &str) -> String {
        let v = json!({ "name": name, "phone": phone, "status": "approved" });
        self.add("partners", v).await
    }
}

/// Everything that belongs to a buyer or partner answers 404 to this person.
async fn closed(w: &World, key: &str, routes: &[String]) {
    for route in routes {
        assert_eq!(w.status(key, route).await, 404, "{route}");
    }
}

#[tokio::test]
async fn free_units_show_their_plans_and_what_they_cost() {
    let w = World::new().await;
    let s: Site = w.site().await;
    let key = w.phone("Asha", BUYER).await;
    let other = w.phone("Ravi", OTHER).await;
    let project = w.sees(&key, &format!("project/{}", s.project)).await;
    assert!(project.contains(&format!("units/{}", s.project)));
    let shelf = w.screen(&key, &format!("units/{}", s.project)).await;
    assert!(words(&shelf).contains("2 BHK"), "{shelf}");

    let list = format!("projects/{}/units", s.project);
    let ask = |more: &str| format!("{list}?page=1&pageSize=25{more}");
    let page = ok(w.app(&key, Method::GET, &ask(""), Value::Null).await);
    assert_eq!(page["total"], 8, "{page}");
    let of = |page: &Value, id: &str| {
        let items = page["items"].as_array().unwrap();
        items.iter().find(|i| i["id"] == id).cloned()
    };
    let mine = of(&page, &s.unit).unwrap();
    assert_eq!(mine["title"], "A-201");
    assert_eq!(mine["subtitle"], "2 BHK · 800 sq ft · Floor 2");
    assert_eq!(mine["meta"][0], "Base price ₹80,40,000");
    let two = ok(w
        .app(&key, Method::GET, &ask("&configuration=2bhk"), Value::Null)
        .await);
    assert_eq!(two["total"], 4, "{two}");

    // Its floor plans: a picture and a PDF, for whoever may take the unit.
    let to = format!("/api/o/{ORG}/files");
    let store =
        |name: &'static str, bytes: &'static [u8]| w.h.upload(&to, name, bytes, Some(&w.boss));
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";
    let plan = ok(store("plan.png", png).await);
    let sheet = ok(store("plan.pdf", b"%PDF-1.4\n%%EOF").await);
    let stray = ok(store("other.png", png).await);
    let both = json!({ "floorPlan": [plan, sheet], "notes": "Owner is flexible", "parking": 1 });
    w.set("units", &s.unit, both).await;
    let unit = format!("unit/{}", s.unit);
    let seen = w.sees(&key, &unit).await;
    for says in [
        "₹83,40,000", // the agreement value with the car park
        "Car parking",
        "Maintenance deposit (at possession, with GST)",
        "All in",
        "Car parks included",
        "CLP",
    ] {
        assert!(seen.contains(says), "{says}: {seen}");
    }
    assert!(!seen.contains("flexible") && !seen.contains("You may leave out"));
    let at = |f: &Value| {
        let (unit, file) = (&s.unit, f["id"].as_str().unwrap());
        format!("/api/public/realstate/{ORG}/me/units/{unit}/plans/{file}")
    };
    assert!(seen.contains(&at(&plan)) && seen.contains(&at(&sheet)));
    assert_eq!(w.opens(&key, &at(&plan)).await, (200, false));
    assert_eq!(w.opens(&key, &at(&sheet)).await, (200, true));
    assert_eq!(w.opens(&key, &at(&stray)).await.0, 404);

    // With a payment plan: its stages with GST, as a booking asks them.
    w.add("charges", json!({ "name": "Club", "project": s.project, "basis": "fixed", "amount": 100_000, "part": "agreement", "gstPercent": 0, "active": true, "optional": true })).await;
    w.add("plans", json!({ "name": "Down payment", "kind": "down-payment", "active": true, "discountPercent": 5, "stages": "Now | 90 | booking\nKeys | 10 | possession" })).await;
    let off = w.add("plans", json!({ "name": "Old plan", "kind": "down-payment", "active": false, "stages": "Now | 100 | booking" })).await;
    let paid = w.sees(&key, &format!("{unit}/{}", s.plan)).await;
    for says in [
        "How you pay: CLP",
        "when you book",
        "30 days after you book",
        "when this work is done",
        "You may leave out: Club.",
        "Down payment",
    ] {
        assert!(paid.contains(says), "{says}: {paid}");
    }
    assert!(!paid.contains("Old plan"));
    let down = w.h.records.coll("plans");
    let down = down.find_one(doc! { "values.name": "Down payment" }).await;
    let down = down.unwrap().unwrap().get_str("_id").unwrap().to_owned();
    let less = w.sees(&key, &format!("{unit}/{down}")).await;
    assert!(less.contains("Payment plan discount") && less.contains("at possession"));
    let none = [format!("screens/{unit}/{off}"), format!("screens/{unit}/x")];
    closed(&w, &key, &none).await;

    // Held for Asha: hers still, and nobody else's.
    let hold = json!({ "buyer": s.buyer, "hours": 24 });
    w.post(&format!("realstate/units/{}/hold", s.unit), hold)
        .await;
    assert!(w.sees(&key, &unit).await.contains("Held for you"));
    let page = ok(w.app(&key, Method::GET, &ask(""), Value::Null).await);
    let mine = of(&page, &s.unit).unwrap();
    assert_eq!(mine["badge"]["text"], "Held for you");
    let page = ok(w.app(&other, Method::GET, &ask(""), Value::Null).await);
    assert!(page["total"] == 7 && of(&page, &s.unit).is_none());
    closed(&w, &other, &[format!("screens/{unit}")]).await;
    assert_eq!(w.opens(&other, &at(&plan)).await.0, 404);

    // Booked: gone for everybody. Not on show: the whole project is gone.
    w.book(&s).await;
    closed(&w, &key, &[format!("screens/{unit}")]).await;
    w.set("projects", &s.project, json!({ "status": "planning" }))
        .await;
    closed(&w, &key, &[format!("screens/units/{}", s.project), list]).await;
}

#[tokio::test]
async fn a_unit_without_a_rate_says_whom_to_ask() {
    let w = World::new().await;
    let s = w.site().await;
    let key = w.phone("Asha", BUYER).await;
    let bare = json!({ "price": 0, "floor": 0, "carpetArea": 0 });
    w.set("units", &s.unit, bare).await;
    let seen = w.sees(&key, &format!("unit/{}/{}", s.unit, s.plan)).await;
    assert!(seen.contains("Ask us for the price") && seen.contains("Ground"));
    assert!(!seen.contains("How you pay") && !seen.contains("All in"));
    let list = format!("projects/{}/units?page=1&pageSize=50", s.project);
    let page = ok(w.app(&key, Method::GET, &list, Value::Null).await);
    let items = page["items"].as_array().unwrap();
    let bare = items.iter().find(|i| i["title"] == "A-201").unwrap();
    assert!(bare.get("meta").is_none(), "{bare}");
    // A unit nobody wrote a floor for.
    w.set("units", &s.unit, json!({ "floor": null })).await;
    let page = ok(w.app(&key, Method::GET, &list, Value::Null).await);
    let items = page["items"].as_array().unwrap();
    let bare = items.iter().find(|i| i["title"] == "A-201").unwrap();
    assert_eq!(bare["subtitle"], "2 BHK");
}

#[tokio::test]
async fn cost_sheets_reach_the_buyer_once_they_were_sent() {
    let w = World::new().await;
    let s = w.site().await;
    let ask = json!({ "unit": s.unit, "buyer": s.buyer, "plan": s.plan });
    let q = id(&w.post("realstate/quotes", ask).await);
    let key = w.phone("Asha", BUYER).await;
    let url = format!("/api/public/realstate/{ORG}/me/quotes/{q}/quote.pdf");
    assert!(files(&w.sees(&key, "documents").await).is_empty());
    assert_eq!(w.opens(&key, &url).await.0, 404, "still a draft");
    w.post(&format!("realstate/quotes/{q}/send"), json!({}))
        .await;
    assert_eq!(files(&w.sees(&key, "documents").await), [url.as_str()]);
    assert_eq!(w.opens(&key, &url).await, (200, true));
    let other = w.phone("Ravi", OTHER).await;
    assert_eq!(w.opens(&other, &url).await.0, 404);
}

#[tokio::test]
async fn a_buyer_reports_a_snag_and_follows_it() {
    let w = World::new().await;
    let s = w.site().await;
    let mut set = w.get("realstate/settings").await;
    set["teamEmail"] = json!("team@skyline.test");
    ok(w.boss(Method::PUT, "realstate/settings", set).await);
    let b = id(&w.book(&s).await);
    let key = w.phone("Asha", BUYER).await;
    let booking = w.sees(&key, &format!("booking/{b}")).await;
    assert!(booking.contains(&format!("snags/{b}")), "{booking}");
    let snags = format!("snags/{b}");
    assert!(w.sees(&key, &snags).await.contains("No problems so far"));

    let report = format!("report/{b}");
    let empty = w.press(&key, &report, "Send", json!({})).await;
    assert_eq!(empty.0, 422, "{}", empty.1);
    assert!(empty.1["fields"]["title"].is_string(), "{}", empty.1);
    let leak =
        json!({ "snag.title": "Tap leaks", "snag.area": "kitchen", "snag.notes": "Since Monday" });
    let made = ok(w.press(&key, &report, "Send", leak.clone()).await);
    let snag = id(&made);
    assert_eq!(made["route"], format!("snag/{snag}"));
    let kept = w.values("snags", &snag).await;
    assert_eq!(
        [kept.s("unit"), kept.s("booking"), kept.s("project")],
        [&s.unit, &b, &s.project]
    );
    assert_eq!(
        [kept.s("reportedBy"), kept.s("status"), kept.s("area")],
        ["buyer", "open", "kitchen"]
    );
    let twice = w.press(&key, &report, "Send", leak).await;
    assert_eq!(twice.0, 409, "{}", twice.1);
    let told = w.h.told("realstate.notices.created").await;
    let team = told.iter().filter(|n| n["email"] == "team@skyline.test");
    let about: Vec<&Value> = team.map(|n| &n["subject"]).collect();
    assert!(about.contains(&&json!("New snag in Skyline Heights, A-201")));

    // Found by the team at the inspection, and one of whoever had the unit before.
    let found = json!({ "title": "Door scratched", "unit": s.unit, "status": "open", "severity": "major", "notes": "Blame the painter" });
    let found = w.add("snags", found).await;
    let old = w.add("snags", json!({ "title": "Old owner's crack", "unit": s.unit, "status": "open", "severity": "minor" })).await;
    w.set("snags", &old, json!({ "booking": "before" })).await;
    let all = w.sees(&key, &snags).await;
    assert!(all.contains("Tap leaks") && all.contains("Door scratched"));
    assert!(!all.contains("Old owner") && !all.contains("painter"));
    assert!(
        !w.sees(&key, &format!("snag/{found}"))
            .await
            .contains("painter")
    );

    // It moves on, and the buyer sees how far.
    let one = format!("snag/{snag}");
    assert!(w.sees(&key, &one).await.contains("Progress"));
    w.set(
        "snags",
        &snag,
        json!({ "status": "fixing", "dueOn": "2027-01-05" }),
    )
    .await;
    let now = w.sees(&key, &one).await;
    assert!(now.contains("Being fixed") && now.contains("5 January 2027"));
    w.set("snags", &snag, json!({ "status": "fixed" })).await;
    let done = w.screen(&key, &one).await;
    let steps = &done["root"]["children"][2]["children"][0]["items"];
    let ticked = steps
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["done"] == true);
    assert_eq!(ticked.count(), 3, "{done}");
    w.set("snags", &snag, json!({ "status": "rejected" })).await;
    let no = w.sees(&key, &one).await;
    assert!(no.contains("Not a defect") && !no.contains("Progress"));
    assert!(w.sees(&key, &snags).await.contains("Not a defect"));

    // Nobody else sees or adds anything; nor does a buyer without a booking.
    let theirs = [
        format!("screens/{snags}"),
        format!("screens/{one}"),
        format!("screens/{report}"),
    ];
    let other = w.phone("Ravi", OTHER).await;
    closed(&w, &other, &theirs).await;
    let post = format!("bookings/{b}/snags");
    let wrong = json!({ "title": "Mine" });
    let no = w.app(&other, Method::POST, &post, wrong.clone()).await;
    assert_eq!(no.0, 404, "{}", no.1);
    w.add(
        "buyers",
        json!({ "name": "Ravi", "phone": OTHER, "stage": "new" }),
    )
    .await;
    closed(&w, &other, &theirs).await;
    closed(
        &w,
        &key,
        &[format!("screens/snag/{old}"), "screens/snag/x".into()],
    )
    .await;

    // Too many at once wait for a call.
    let unit = json!({ "title": "Dust", "unit": s.unit, "booking": b, "status": "open" });
    let rows = (0..100).map(|i| doc! { "_id": format!("s{i}"), "orgId": ORG, "values": to_bson(&unit).unwrap(), "version": 1_i64, "deletedAt": null });
    w.h.records.coll("snags").insert_many(rows).await.unwrap();
    let many = w.app(&key, Method::POST, &post, wrong.clone()).await;
    assert_eq!(many.0, 409, "{}", many.1);

    // A cancelled booking closes them.
    let why = json!({ "reason": "Moved", "forfeitPercent": 1 });
    w.post(&format!("realstate/bookings/{b}/cancel"), why).await;
    closed(&w, &key, &theirs).await;
    let late = w.app(&key, Method::POST, &post, wrong).await;
    assert_eq!(late.0, 404, "{}", late.1);
    assert!(!w.sees(&key, &format!("booking/{b}")).await.contains(&snags));
}

#[tokio::test]
async fn a_partner_registers_a_buyer_once() {
    let w = World::new().await;
    let s = w.site().await;
    let mut set = w.get("realstate/settings").await;
    set["teamEmail"] = json!("team@skyline.test");
    ok(w.boss(Method::PUT, "realstate/settings", set).await);
    // Typed without the country code by the team, with it at the sign-in.
    let prime = w.partner("Prime Realty", "98222 00044").await;
    let rival = w.partner("Rival Homes", OTHER).await;
    let key = w.phone("Dev", BROKER).await;
    assert!(w.sees(&key, "home").await.contains("Channel partner"));
    let desk = w.sees(&key, "partner").await;
    assert!(desk.contains("Prime Realty") && desk.contains("No sales yet"));

    let typed = |name: &str, phone: &str, email: &str| json!({ "lead.name": name, "lead.phone": phone, "lead.email": email, "lead.configuration": "2bhk", "lead.notes": "Wants a park view" });
    let add =
        async |key: &str, typed: Value| w.press(key, "partner/register", "Register", typed).await;
    for (typed, field) in [
        (typed("", "9111111111", ""), "name"),
        (typed("Karan", "91111", ""), "phone"),
        (typed("Karan", "9111111111", "karan"), "email"),
        (
            json!({ "lead.name": "Karan", "lead.phone": "9111111111", "lead.configuration": "castle" }),
            "configuration",
        ),
    ] {
        let said = add(&key, typed).await;
        assert_eq!(said.0, 422, "{field}: {}", said.1);
        assert!(said.1["fields"][field].is_string(), "{field}: {}", said.1);
    }
    let made = ok(add(&key, typed("Karan", "+91 91111 11111", "Karan@Mail.test")).await);
    let lead = id(&made);
    assert_eq!(made["route"], format!("partner/lead/{lead}"));
    let kept = w.values("buyers", &lead).await;
    assert_eq!(
        [kept.s("partner"), kept.s("partnerSince"), kept.s("origin")],
        [&prime, &today(), "channel-partner"]
    );
    assert_eq!(
        [kept.s("phone"), kept.s("email"), kept.s("stage")],
        ["+919111111111", "karan@mail.test", "new"]
    );
    assert!(kept.s("notes").contains("park view"));
    assert_eq!(kept.list("configurations"), ["2bhk"]);
    let told = w.h.told("realstate.notices.created").await;
    let says = json!("Prime Realty registered a buyer");
    assert!(told.iter().any(|n| n["subject"] == says));

    // The same buyer again, by phone however it is typed or by email: refused, and nothing said about them.
    let again = add(&key, typed("Karan", "91111-11111", "")).await;
    assert_eq!(again.0, 409, "{}", again.1);
    assert!(again.1.to_string().contains("You already registered"));
    let second = w.phone("Rita", OTHER).await;
    for typed in [
        typed("K", "09111111111", ""),
        typed("K", "9222222222", "KARAN@mail.test"),
        typed("A", "9876543210", ""),
    ] {
        let no = add(&second, typed).await;
        assert_eq!(no.0, 409, "{}", no.1);
        let said = no.1.to_string();
        assert!(said.contains("already know this buyer"), "{said}");
        assert!(!said.contains("Karan") && !said.contains("Asha"), "{said}");
    }
    assert_eq!(w.values("buyers", &lead).await.s("partner"), prime);
    assert!(w.values("buyers", &s.buyer).await.s("partner").is_empty());
    // Without an email or a configuration, two at once: one of them gets the buyer.
    let bare = json!({ "name": "Lata", "phone": "9333333333" });
    let (a, b) = tokio::join!(
        w.app(&key, Method::POST, "partner/leads", bare.clone()),
        w.app(&second, Method::POST, "partner/leads", bare)
    );
    let mut both = [a.0.as_u16(), b.0.as_u16()];
    both.sort_unstable();
    assert_eq!(both, [200, 409]);

    // Each sees only their own, and nobody who is not an approved partner sees any of it.
    let mine = "partner/leads?page=1&pageSize=25";
    let list = ok(w.app(&second, Method::GET, mine, Value::Null).await);
    assert!(!list.to_string().contains("Karan"), "{list}");
    let one = format!("screens/partner/lead/{lead}");
    closed(&w, &second, std::slice::from_ref(&one)).await;
    let buyer = w.phone("Asha", BUYER).await;
    assert!(!w.sees(&buyer, "home").await.contains("Channel partner"));
    let doors = [
        one,
        "screens/partner".into(),
        "screens/partner/register".into(),
        mine.into(),
    ];
    closed(&w, &buyer, &doors).await;
    let bare = json!({ "name": "Lata", "phone": "9444444444" });
    let no = w
        .app(&buyer, Method::POST, "partner/leads", bare.clone())
        .await;
    assert_eq!(no.0, 404, "{}", no.1);
    w.set("partners", &rival, json!({ "status": "suspended" }))
        .await;
    closed(&w, &second, &doors).await;
    let no = w.app(&second, Method::POST, "partner/leads", bare).await;
    assert_eq!(no.0, 404, "{}", no.1);
}

#[tokio::test]
async fn a_partner_follows_their_buyers_and_brokerage() {
    let w = World::new().await;
    let s = w.site().await;
    let prime = w.partner("Prime Realty", BROKER).await;
    let key = w.phone("Dev", BROKER).await;
    let v = json!({ "partner": prime, "partnerSince": today(), "notes": "Haggles hard" });
    w.set("buyers", &s.buyer, v).await;
    let lost =
        json!({ "name": "Lost Lal", "phone": "9555555555", "stage": "lost", "partner": prime });
    w.add("buyers", lost).await;
    let old = json!({ "name": "Old Om", "phone": "9666666666", "stage": "negotiation", "partner": prime });
    let old = w.add("buyers", old).await;
    let long_ago = add_days(&today(), -400);
    w.set("buyers", &old, json!({ "partnerSince": long_ago }))
        .await;

    let leads = async |more: &str| {
        let path = format!("partner/leads?page=1&pageSize=25{more}");
        ok(w.app(&key, Method::GET, &path, Value::Null).await)
    };
    let stands = |page: &Value, name: &str| {
        let items = page["items"].as_array().unwrap();
        let found = items.iter().find(|i| i["title"] == name).unwrap();
        found["badge"]["text"].as_str().unwrap().to_owned()
    };
    let page = leads("").await;
    assert_eq!(page["total"], 3, "{page}");
    assert_eq!(stands(&page, "Asha Rao"), "New");
    assert_eq!(stands(&page, "Lost Lal"), "Lost");
    assert_eq!(stands(&page, "Old Om"), "Registration ended");
    assert_eq!(leads("&q=asha").await["total"], 1);
    assert_eq!(leads("&q=(").await["total"], 0);
    // Once the days are over, only the name and the days are left.
    let ended = w.sees(&key, &format!("partner/lead/{old}")).await;
    assert!(ended.contains("Registration ended") && !ended.contains("9666666666"));
    assert!(!ended.contains("Negotiation"));
    let lead = format!("partner/lead/{}", s.buyer);
    let seen = w.sees(&key, &lead).await;
    assert!(seen.contains("9876543210") && seen.contains("Yours until"));
    assert!(!seen.contains("Haggles"), "{seen}");
    // No day was written down: theirs until somebody changes it.
    w.set("buyers", &old, json!({ "partnerSince": null })).await;
    assert_eq!(stands(&leads("").await, "Old Om"), "Negotiation");

    // A sale: 2% of ₹83,40,000, earned first, due once a tenth is paid, then paid.
    let b = id(&w.book(&s).await);
    let desk = w.sees(&key, "partner").await;
    assert!(desk.contains("₹1,66,800 · Earned, not due yet"), "{desk}");
    assert!(desk.contains("Skyline Heights, A-201"));
    // The sale stays theirs when the days run out.
    w.set("buyers", &s.buyer, json!({ "partnerSince": long_ago }))
        .await;
    assert_eq!(stands(&leads("").await, "Asha Rao"), "Booked");
    for (status, says) in [
        ("due", "₹1,66,800 · Due to you"),
        ("paid", "₹1,66,800 · Paid to you"),
        ("cancelled", "₹1,66,800 · Cancelled"),
    ] {
        w.set("bookings", &b, json!({ "brokerageStatus": status }))
            .await;
        let desk = w.sees(&key, "partner").await;
        assert!(desk.contains(says), "{says}: {desk}");
    }
    w.set("bookings", &b, json!({ "status": "cancelled" }))
        .await;
    assert_eq!(stands(&leads("").await, "Asha Rao"), "Registration ended");

    // Another partner sees no sale and no buyer of these.
    w.partner("Rival Homes", OTHER).await;
    let second = w.phone("Rita", OTHER).await;
    let desk = w.sees(&second, "partner").await;
    assert!(desk.contains("No sales yet") && !desk.contains("A-201"));
    closed(&w, &second, &[format!("screens/{lead}")]).await;
    // The booking and the letters stay with the buyer.
    closed(&w, &key, &[format!("screens/booking/{b}")]).await;
}
