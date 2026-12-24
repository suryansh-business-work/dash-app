//! A hall that visitors book for as long as they choose.

use super::app::NINA;
use super::*;
use futures::future::join_all;

impl World {
    /// A studio from 09:00 to 17:00: 1 to 3 hours in half hours, 40 an hour, 50 people.
    async fn hall(&self, more: Value) -> String {
        let room = self.person("Studio").await;
        let mut v = json!({ "hourly": true, "leastMinutes": 60, "mostMinutes": 180, "stepMinutes": 30, "seats": 50,
            "maxGuests": 50, "perPerson": false });
        v.as_object_mut().unwrap().extend(values(more));
        self.service("Hall", v, &[&room]).await
    }

    async fn free_for(&self, service: &str, day: &str, minutes: i64) -> Vec<Value> {
        let path = format!("/slots?service={service}&from={day}&days=1&minutes={minutes}");
        self.see(&path).await["slots"].as_array().unwrap().clone()
    }
}

fn times(slots: &[Value]) -> Vec<&str> {
    slots.iter().map(|s| s["time"].as_str().unwrap()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hall_is_booked_for_as_long_as_somebody_wants() {
    let w = World::new().await;
    let hall = w.hall(json!({ "payment": "before" })).await;
    let day = monday();
    let page = w.see("").await;
    let s = &page["services"][0];
    assert_eq!(
        (&s["lengths"], &s["duration"]),
        (&json!([60, 90, 120, 150, 180]), &json!(60))
    );
    let three = w.free_for(&hall, &day, 180).await;
    assert_eq!(
        (
            times(&three)[0],
            *times(&three).last().unwrap(),
            &three[0]["price"]
        ),
        ("09:00", "14:00", &json!(120.0)),
        "it has to end while it is open"
    );
    assert_eq!(times(&w.free_for(&hall, &day, 60).await).len(), 15);

    // Many want overlapping times of other lengths: the hall is given once, however many people fit in.
    let start = |t: &'static str| w.at(&day, t);
    let wishes = [("12:00", 60), ("11:30", 90), ("11:00", 120), ("12:00", 120)];
    let mut all = Vec::new();
    for (i, (at, minutes)) in wishes.into_iter().enumerate() {
        let proof = w.proof(&format!("h{i}@x.test")).await;
        all.push(json!({ "service": hall, "start": start(at).await, "minutes": minutes, "guests": 5, "name": "H", "accepted": true, "proof": proof }));
    }
    let said = join_all(
        all.into_iter()
            .map(|b| w.visit(Method::POST, "/book", b, "")),
    )
    .await;
    let won: Vec<usize> = (0..4).filter(|i| said[*i].0 == 200).collect();
    assert_eq!(won.len(), 1, "{said:?}");
    let b = &said[won[0]].1;
    let hours = wishes[won[0]].1;
    #[allow(clippy::cast_precision_loss)]
    let price = hours as f64 / 60.0 * 40.0;
    assert_eq!((&b["price"], &b["owed"]), (&json!(price), &json!(price)));

    // It keeps its length when it moves, and is free again where it was.
    let k = b["key"].as_str().unwrap();
    let to = json!({ "start": start("09:00").await });
    let moved = ok(w.visit(Method::POST, "/my/move", to, k).await);
    let end = crate::cx::ms_of(moved["endsAt"].as_str().unwrap()).unwrap();
    let from = crate::cx::ms_of(moved["startsAt"].as_str().unwrap()).unwrap();
    assert_eq!((end - from) / crate::cx::MINUTE, hours);
    let free = w.free_for(&hall, &day, 60).await;
    assert!(times(&free).contains(&"12:00") && !times(&free).contains(&"09:30"));

    let odd = json!({ "service": hall, "start": start("14:00").await, "minutes": 100 });
    let quote = w.visit(Method::POST, "/quote", odd.clone(), "").await;
    assert_eq!(field(&quote, "minutes"), "Choose one of the lengths.");
    assert!(field(&w.book("o@x.test", odd).await, "minutes").contains("lengths"));
    w.h.drop().await;
}

#[tokio::test]
async fn the_team_and_the_app_choose_a_length_too() {
    let w = World::new().await;
    let hall = w.hall(json!({ "step": 60 })).await;
    let cut = w.service("Haircut", json!({}), &[]).await;
    let day = monday();
    let lengths = |id: &str| format!("bookings/services/{id}/lengths");
    assert_eq!(w.get(&lengths(&cut)).await["lengths"], json!([]));
    assert_eq!(w.get(&lengths(&hall)).await["lengths"][1], 90);
    let path = format!("bookings/services/{hall}/slots?from={day}&days=1&guests=1&minutes=120");
    assert_eq!(w.get(&path).await["slots"].as_array().unwrap().len(), 7);
    let start = w.at(&day, "10:00").await;
    let body = json!({ "service": hall, "start": start, "minutes": 120, "name": "Ida", "email": "i@x.test", "guests": 2 });
    let made = w.post("bookings/book", body).await;
    assert_eq!(made["record"]["values"]["price"], json!(80.0));
    // A service with a fixed length does not listen to one.
    assert_eq!(w.free_for(&cut, &day, 120).await[0]["price"], json!(40.0));

    let nina = w.signed("Nina", NINA).await;
    assert!(w.screen(&nina, "home").await.contains("an hour"));
    let first = w.screen(&nina, &format!("service/{hall}")).await;
    assert!(first.contains(&format!("hours/{hall}/90")), "{first}");
    let ms = crate::cx::ms_of(&w.at(&day, "13:00").await).unwrap();
    let shown = w.screen(&nina, &format!("hours/{hall}/90/{day}")).await;
    let next = format!("book/{hall}/{ms}/90");
    assert!(shown.contains(&next), "{shown}");
    assert!(
        w.screen(&nina, &format!("hours/{hall}/90"))
            .await
            .contains("1 h 30 min")
    );
    let form = w.screen(&nina, &next).await;
    assert!(form.contains("1 h 30 min") && form.contains("60"), "{form}");
    for odd in ["100", "x"] {
        let path = format!("/screens/hours/{hall}/{odd}");
        assert_eq!(w.app(&nina, Method::GET, &path, Value::Null).await.0, 404);
    }
    let order = |minutes: &str| json!({ "service": hall, "start": iso(ms), "minutes": minutes, "email": "nina@x.test", "accepted": true });
    let wrong = w.app(&nina, Method::POST, "/book", order("soon")).await;
    assert_eq!(field(&wrong, "minutes"), "Enter a whole number.");
    let b = ok(w.app(&nina, Method::POST, "/book", order("90")).await);
    assert_eq!(b["price"], json!(60.0));
    let screen = format!("move/{}/{day}", b["id"].as_str().unwrap());
    assert!(w.screen(&nina, &screen).await.contains("Move it"));

    let bad = json!({ "values": { "name": "Court", "duration": 60, "hourly": true, "leastMinutes": 60 } });
    let bad = w.boss(Method::POST, "m/services", bad).await;
    assert!(field(&bad, "mostMinutes").contains("from 60 to 1440"));
    w.h.drop().await;
}
