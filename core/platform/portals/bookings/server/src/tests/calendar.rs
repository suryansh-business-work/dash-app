//! Free times on the team's calendar, closing them, hours of one day, the calendar people subscribe to, and the colours
//! of an event's page.

use super::*;
use axum::body::Body;

impl World {
    async fn day_of(&self, service: &str, day: &str) -> Value {
        self.get(&format!(
            "bookings/calendar/day?service={service}&day={day}"
        ))
        .await
    }

    async fn close(&self, body: Value) -> Said {
        self.hand(Method::POST, "bookings/blocks", body).await
    }
}

#[tokio::test]
async fn free_times_show_on_the_calendar_and_can_be_closed() {
    let w = World::new().await;
    let (ana, ben) = (w.person("Ana").await, w.person("Ben").await);
    let cut = w.service("Haircut", json!({}), &[&ana, &ben]).await;
    let day = monday();
    let next = add_days(&day, 1);
    let calendar = |more: &str| {
        let path = format!("bookings/calendar?from={day}&until={next}{more}");
        let w = &w;
        async move { w.get(&path).await }
    };
    assert_eq!(calendar("").await["free"], json!([]));
    let of = format!("&service={cut}");
    let free = calendar(&of).await["free"].clone();
    assert_eq!(free.as_array().unwrap().len(), 2);
    assert_eq!(
        (&free[0]["day"], free[0]["times"].as_array().unwrap().len()),
        (&json!(day), 8)
    );
    assert_eq!(free[0]["times"][0], "09:00");
    let stranger = w.person("Cy").await;
    let none = calendar(&format!("{of}&resource={stranger}")).await;
    assert_eq!(none["free"][0]["times"], json!([]), "Cy does not do it");
    let place = w.add("places", json!({ "name": "Harbour" })).await;
    assert_eq!(
        calendar(&format!("{of}&place={place}")).await["free"],
        json!([])
    );

    // Closed for Ana only: Ben still takes people. Closed for both: visitors cannot, the team can.
    let part = |things: Value| json!({ "service": cut, "things": things, "from": format!("{day}T09:00"), "until": format!("{day}T10:00"), "note": "Dentist" });
    ok(w.close(part(json!([ana]))).await);
    assert_eq!(w.free(&cut, &day).await.len(), 8);
    let with = format!("/slots?service={cut}&from={day}&days=1&with={ana}");
    assert_eq!(w.see(&with).await["slots"].as_array().unwrap().len(), 7);
    ok(w.close(part(json!([]))).await);
    assert_eq!(w.free(&cut, &day).await[0], "10:00");
    let shown = w.day_of(&cut, &day).await;
    assert_eq!(
        shown["blocks"].as_array().unwrap().len(),
        2,
        "Ana was closed already"
    );
    assert_eq!(shown["slots"].as_array().unwrap().len(), 7);
    assert_eq!(shown["things"].as_array().unwrap().len(), 2);
    let start = w.at(&day, "09:00").await;
    let wish = json!({ "service": cut, "start": start });
    assert_eq!(w.book("a@x.test", wish).await.0, 409);
    let team = json!({ "service": cut, "start": start, "name": "Tom", "email": "t@x.test" });
    ok(w.hand(Method::POST, "bookings/book", team).await);
    let all = calendar(&format!("&resource={ana}")).await["blocks"].clone();
    assert_eq!(
        (
            all.as_array().unwrap().len(),
            &all[0]["name"],
            &all[0]["note"]
        ),
        (1, &json!("Ana"), &json!("Dentist"))
    );

    // Open again, once.
    let undo = format!(
        "bookings/blocks/{}/remove",
        shown["blocks"][1]["id"].as_str().unwrap()
    );
    ok(w.hand(Method::POST, &undo, json!({})).await);
    assert_eq!(w.hand(Method::POST, &undo, json!({})).await.0, 404);
    let left = w.day_of(&cut, &day).await["blocks"].clone();
    assert_eq!(left.as_array().unwrap().len(), 1);

    let mut odd = part(json!([stranger]));
    assert!(!field(&w.close(odd.clone()).await, "things").is_empty());
    odd["things"] = json!([]);
    for (key, v) in [("from", "soon"), ("until", "later")] {
        let mut bad = odd.clone();
        bad[key] = json!(v);
        assert!(!field(&w.close(bad).await, key).is_empty());
    }
    odd["until"] = odd["from"].clone();
    assert!(!field(&w.close(odd).await, "until").is_empty());
    let soon = format!("bookings/calendar/day?service={cut}&day=soon");
    let no = w.boss(Method::GET, &soon, Value::Null).await;
    assert!(!field(&no, "day").is_empty());
    let other = sso("x@other.test", false);
    assert_eq!(
        w.as_one(&other, Method::POST, &undo, json!({})).await.0,
        403
    );
    w.h.drop().await;
}

#[tokio::test]
async fn hours_change_for_one_day() {
    let w = World::new().await;
    let ana = w.person("Ana").await;
    let cut = w.service("Haircut", json!({}), &[&ana]).await;
    let day = monday();
    let shown = w.day_of(&cut, &day).await;
    assert_eq!(shown["hours"].as_array().unwrap().len(), 1);
    let h = &shown["hours"][0];
    assert_eq!(
        (&h["owner"], &h["name"], &h["special"]),
        (&json!(ana), &json!("Ana"), &json!(false))
    );
    assert_eq!(h["spans"], json!([{ "from": "09:00", "until": "17:00" }]));
    let path = |owner: &str| format!("bookings/hours/{owner}/days/{day}");
    let put = |owner: &str, body: Value| {
        let path = path(owner);
        let w = &w;
        async move { w.hand(Method::PUT, &path, body).await }
    };
    let late = json!({ "spans": [{ "from": "18:00", "until": "20:00" }], "note": "Late" });
    ok(put(&ana, late).await);
    assert_eq!(w.free(&cut, &day).await, ["18:00", "19:00"]);
    assert_eq!(w.day_of(&cut, &day).await["hours"][0]["note"], "Late");
    ok(put(&ana, json!({ "spans": [] })).await);
    assert!(w.free(&cut, &day).await.is_empty());
    ok(put(&ana, json!({ "spans": null })).await);
    assert_eq!(w.free(&cut, &day).await.len(), 8);

    // A place without hours of its own: those of everyone decide. With them, both count.
    let place = w.add("places", json!({ "name": "Harbour" })).await;
    let hall = w.service("Hall", json!({ "place": place }), &[]).await;
    let of = w.day_of(&hall, &day).await;
    assert_eq!(
        (&of["hours"][0]["owner"], &of["things"][0]["name"]),
        (&json!("common"), &json!("Hall"))
    );
    assert!(!field(&put(&place, json!({ "spans": [] })).await, "spans").is_empty());
    let week =
        json!({ "hours": { "week": vec![json!([{ "from": "08:00", "until": "12:00" }]); 7] } });
    ok(
        w.boss(Method::PUT, &format!("bookings/hours/{place}"), week)
            .await,
    );
    assert_eq!(
        w.day_of(&hall, &day).await["hours"][0]["owner"],
        json!(place)
    );
    let both = w.service("Both", json!({ "place": place }), &[&ana]).await;
    assert_eq!(
        w.day_of(&both, &day).await["hours"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let only = format!("bookings/calendar/day?service={both}&day={day}&resource={ana}");
    assert_eq!(w.get(&only).await["things"].as_array().unwrap().len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn people_subscribe_to_the_coming_events() {
    let w = World::new().await;
    let long = "Clay, wheels; tea.\nBring é an apron and good mood for a long evening by the harbour with us.";
    let e = w
        .open_event(json!({ "title": "Pottery, late", "description": long, "link": "https://meet.test/secret", "linkName": "pottery-late" }))
        .await;
    w.open_event(json!({ "title": "Members only", "unlisted": true }))
        .await;
    w.open_event(json!({ "title": "Staff party", "public": false }))
        .await;
    w.event(json!({ "title": "Draft night" })).await;
    let path = format!("/api/public/bookings/{ORG}/events.ics");
    let read = || async {
        let res = w.h.raw(Method::GET, &path, Body::empty(), None, None).await;
        assert_eq!(res.status(), 200);
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    };
    let file = read().await;
    let whole = file.replace("\r\n ", "");
    assert!(file.lines().all(|l| l.len() <= 75), "{file}");
    assert_eq!(whole.matches("BEGIN:VEVENT").count(), 1, "{whole}");
    for says in [
        "X-WR-CALNAME:Aurora Studio",
        "SUMMARY:Pottery\\, late",
        "wheels\\; tea.\\nBring é",
        "/p/aurora/e/pottery-late",
        &format!("UID:{e}@bookings"),
    ] {
        assert!(whole.contains(says), "{says}: {whole}");
    }
    for never in ["meet.test", "Members", "Staff", "Draft"] {
        assert!(!whole.contains(never), "{never}");
    }
    // One that is on now stays; one that was called off goes.
    w.set(
        "events",
        &e,
        doc! { "values.startsAt": iso(now() - DAY / 24) },
    )
    .await;
    assert!(read().await.contains("Pottery"));
    w.post(&format!("bookings/events/{e}/cancel"), json!({}))
        .await;
    assert!(!read().await.contains("BEGIN:VEVENT"));
    w.settings(json!({ "page": false })).await;
    let gone = w.h.raw(Method::GET, &path, Body::empty(), None, None).await;
    assert_eq!(gone.status(), 404);
    w.h.drop().await;
}

#[tokio::test]
async fn an_event_has_colours_of_its_own() {
    let w = World::new().await;
    let e = w
        .open_event(json!({ "colour": "#0b63ce", "look": "dark" }))
        .await;
    let shown = w.see(&format!("/events/{e}")).await;
    assert_eq!(
        (&shown["colour"], &shown["look"]),
        (&json!("#0b63ce"), &json!("dark"))
    );
    let later = format!("{}T18:00", &iso(now() + 9 * DAY)[..10]);
    let path = format!("bookings/events/{e}/copy");
    let copy = w.post(&path, json!({ "start": later })).await;
    assert_eq!(
        (&copy["plan"]["colour"], &copy["plan"]["look"]),
        (&json!("#0b63ce"), &json!("dark"))
    );
    let plain = w.open_event(json!({})).await;
    let plain = w.see(&format!("/events/{plain}")).await;
    assert_eq!((&plain["colour"], &plain["look"]), (&json!(""), &json!("")));
    let start = format!("{}T18:00", &iso(now() + 3 * DAY)[..10]);
    let make = |colour: &str, look: &str| {
        let plan = json!({ "title": "A", "start": start, "minutes": 60, "seats": 5, "colour": colour, "look": look });
        w.boss(Method::POST, "bookings/events", plan)
    };
    // Yellow is hard to see on white, and navy on black.
    for (colour, look, fits) in [
        ("#ffee00", "light", false),
        ("#ffee00", "", false),
        ("#ffee00", "dark", true),
        ("#000080", "dark", false),
        ("#000080", "light", true),
        ("#000080", "auto", false),
        ("red", "light", false),
        ("#fff", "dark", false),
    ] {
        assert_eq!(make(colour, look).await.0 == 200, fits, "{colour} {look}");
    }
    assert!(!field(&make("", "pink").await, "look").is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn assistants_close_and_open_times() {
    let w = World::new().await;
    let cut = w.service("Haircut", json!({}), &[]).await;
    let day = monday();
    let mut boss = w.h.mcp_as(ORG, BOSS, true).await;
    let ask = json!({ "org": ORG, "service": cut, "day": day });
    let before = boss.call("service_day", ask.clone()).await.unwrap();
    assert_eq!(before["slots"].as_array().unwrap().len(), 8);
    let close = json!({ "org": ORG, "service": cut, "from": format!("{day}T09:00"), "until": format!("{day}T12:00"), "reason": "Asked to" });
    boss.call("close_time", close).await.unwrap();
    let shut = boss.call("service_day", ask.clone()).await.unwrap();
    assert_eq!(shut["slots"].as_array().unwrap().len(), 5);
    let id = shut["blocks"][0]["id"].clone();
    let open = json!({ "org": ORG, "id": id, "reason": "Asked to" });
    boss.call("open_closed_time", open).await.unwrap();
    let spans = json!([{ "from": "10:00", "until": "12:00" }]);
    let hours = json!({ "org": ORG, "owner": "common", "day": day, "hours": { "spans": spans }, "reason": "Asked to" });
    boss.call("set_hours_of_day", hours).await.unwrap();
    let after = boss.call("service_day", ask).await.unwrap();
    assert_eq!(after["slots"].as_array().unwrap().len(), 2);
    w.h.drop().await;
}
