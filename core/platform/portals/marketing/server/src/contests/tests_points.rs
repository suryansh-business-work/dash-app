//! Points and leaderboards: what counts, that it counts once, and who is where in a month or year.

use super::board::window;
use super::points::{Give, LEDGER, Line, give};
use crate::tests::{ORG, World, world, world_of};
use crate::util::{DAY_MS, day_key, instant, now_ms, parse_instant};
use axum::http::{Method, StatusCode as S};
use portal_engine::events::Envelope;
use portal_engine::testing::said;
use serde_json::{Value, json};

const PLAN: &str = "/points/plan";

fn plan(rules: &Value) -> Value {
    json!({ "boards": [{ "id": "fans", "name": "Fans", "public": true, "top": 3 }, { "id": "team", "name": "Team", "top": 10 }],
        "rules": rules, "rewards": [{ "board": "fans", "period": "month", "from": 1, "to": 2, "title": "Free tea", "on": true }] })
}

fn rule(source: &str, more: Value) -> Value {
    let mut r =
        json!({ "name": source, "source": source, "board": "fans", "points": 10, "on": true });
    for (k, v) in more.as_object().unwrap() {
        r[k] = v.clone();
    }
    r
}

impl World {
    async fn points(&self, rules: Value) {
        self.ok(&self.owner, Method::PUT, PLAN, Some(plan(&rules)))
            .await;
    }

    /// An event of another portal about one record.
    async fn hears(&self, kind: &str, id: &str, values: Value, changed: &[&str]) {
        let data =
            json!({ "id": id, "title": format!("#{id}"), "values": values, "changed": changed });
        let source = kind.split('.').next().unwrap();
        self.h
            .send(Envelope::new(kind, source, ORG, "x@acme.com", 0, data))
            .await;
    }

    async fn has(&self, email: &str) -> Option<i64> {
        let path = format!("/points/person?email={email}");
        let (s, v) = self.call(&self.owner, Method::GET, &path, None).await;
        (s == S::OK).then(|| v["boards"][0]["balance"].as_i64().unwrap())
    }

    async fn history(&self, query: &str) -> Value {
        self.ok(
            &self.member,
            Method::GET,
            &format!("/points/history?{query}"),
            None,
        )
        .await
    }

    /// A line of some day, as if it had been earned then.
    async fn line(&self, person: &str, points: i64, counts: i64) {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let text = |t: &str| t.to_owned();
        let line = Line {
            id: format!("{ORG}:fans:orders:{id}"),
            org: text(ORG),
            board: text("fans"),
            person: text(person),
            name: text("Some Body"),
            source: text("orders"),
            record: id,
            rule: text("Purchase"),
            label: text(""),
            points,
            at: counts,
            counts,
            by: text("test"),
            note: text(""),
            undoes: text(""),
        };
        self.h
            .records
            .db
            .collection::<Line>(LEDGER)
            .insert_one(line)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn an_order_counts_once_and_is_taken_back() {
    let w = world_of(true).await;
    w.points(json!([
        rule("orders", json!({ "points": 2, "per": 100, "most": 50 })),
        rule("orders", json!({ "board": "team", "points": 1 }))
    ]))
    .await;
    let order = |status: &str, total: i64| json!({ "status": "open", "paymentStatus": status, "customerName": "Asha Rao", "email": "Asha@Example.com", "total": total });
    w.hears(
        "ecomm.orders.created",
        "1",
        order("unpaid", 950),
        &["status"],
    )
    .await;
    assert_eq!(w.has("asha@example.com").await, None);
    let pay = ["paymentStatus"];
    for _ in 0..3 {
        w.hears("ecomm.orders.updated", "1", order("paid", 950), &pay)
            .await;
    }
    assert_eq!(
        w.has("asha@example.com").await,
        Some(18),
        "2 for each full 100"
    );
    w.hears("ecomm.orders.updated", "1", order("paid", 2000), &["notes"])
        .await;
    w.hears("ecomm.orders.created", "2", order("paid", 90_000), &pay)
        .await;
    assert_eq!(
        w.has("asha@example.com").await,
        Some(68),
        "no more than 50 for one"
    );
    let mut test = order("paid", 500);
    test["test"] = json!(true);
    w.hears("ecomm.orders.created", "3", test, &pay).await;
    w.hears(
        "ecomm.orders.created",
        "4",
        json!({ "paymentStatus": "paid", "total": 900 }),
        &pay,
    )
    .await;

    // Refunded twice, then paid again: one line takes it back, and the same order earns nothing twice.
    for _ in 0..2 {
        w.hears("ecomm.orders.updated", "1", order("refunded", 950), &pay)
            .await;
    }
    w.hears("ecomm.orders.updated", "1", order("paid", 950), &pay)
        .await;
    assert_eq!(w.has("asha@example.com").await, Some(50));
    w.hears("ecomm.orders.deleted", "2", json!({}), &[]).await;
    assert_eq!(w.has("asha@example.com").await, Some(0));
    let h = w.history("board=fans").await;
    assert_eq!(h["total"], 4);
    let sum: i64 = h["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["points"].as_i64().unwrap())
        .sum();
    assert_eq!(sum, 0, "the history explains what somebody has");
    let told = w.h.told("marketing.points.created").await;
    assert_eq!(
        (told.len(), &told[0]["points"]),
        (8, &json!(18)),
        "both boards"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn every_action_can_count_and_a_day_has_its_limit() {
    let w = world().await;
    w.points(json!([
        rule("reviews", json!({ "points": 5, "perDay": 2 })),
        rule("bookings", json!({ "points": 7 })),
        rule("payments", json!({ "points": 11 })),
        rule("leads", json!({ "points": 13 })),
        rule("orders", json!({ "points": 99, "on": false })),
    ]))
    .await;
    for n in 0..4 {
        let v = json!({ "status": "published", "reviewer": "Ben", "email": "ben@example.com" });
        w.hears("ecomm.reviews.created", &format!("r{n}"), v, &[])
            .await;
    }
    assert_eq!(w.has("ben@example.com").await, Some(10));
    let hidden = json!({ "status": "hidden", "reviewer": "Ben", "email": "ben@example.com" });
    w.hears("ecomm.reviews.updated", "r0", hidden, &["status"])
        .await;
    assert_eq!(w.has("ben@example.com").await, Some(5));
    for (kind, v) in [
        (
            "bookings.bookings.updated",
            json!({ "status": "completed", "name": "Cara", "email": "cara@example.com" }),
        ),
        (
            "finance.payments.created",
            json!({ "status": "success", "customer": "Cara", "customerEmail": "cara@example.com", "total": 5 }),
        ),
        (
            "crm.leads.updated",
            json!({ "stage": "converted", "name": "Cara", "email": "cara@example.com" }),
        ),
        (
            "ecomm.orders.created",
            json!({ "paymentStatus": "paid", "email": "cara@example.com", "total": 5 }),
        ),
    ] {
        w.hears(kind, "x", v, &["status", "stage"]).await;
    }
    assert_eq!(w.has("cara@example.com").await, Some(31));
    // Somebody with a phone number only.
    let guest = json!({ "status": "completed", "name": "Dan", "phone": "+919876543210" });
    w.hears("bookings.bookings.updated", "y", guest, &["status"])
        .await;
    assert_eq!(w.history("q=98765").await["items"][0]["name"], "Dan");
    w.hears("crm.deals.created", "z", json!({}), &[]).await;
    w.h.drop().await;
}

#[tokio::test]
async fn points_by_hand_stay_above_the_lowest() {
    let w = world_of(true).await;
    let path = "/points/give";
    let body = |points: i64, once: &str| {
        Some(
            json!({ "board": "customers", "email": "Asha@example.com", "name": "Asha", "points": points, "note": "Helped at the fair", "once": once }),
        )
    };
    w.refused(&w.member, Method::POST, path, body(5, ""), S::FORBIDDEN)
        .await;
    let bad = json!({ "board": "x", "email": "x", "name": "x".repeat(121), "points": 0, "note": "", "once": "x".repeat(65) });
    let e = w
        .refused(
            &w.owner,
            Method::POST,
            path,
            Some(bad),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    for k in ["board", "email", "name", "points", "note", "once"] {
        assert!(e["fields"][k].is_string(), "{k}: {e}");
    }
    assert_eq!(
        w.ok(&w.owner, Method::POST, path, body(30, "a1")).await["balance"],
        30
    );
    w.refused(&w.owner, Method::POST, path, body(30, "a1"), S::CONFLICT)
        .await;
    let e = w
        .refused(
            &w.owner,
            Method::POST,
            path,
            body(-31, ""),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(
        e["fields"]["points"]
            .as_str()
            .unwrap()
            .contains("30 at most"),
        "{e}"
    );

    // Ten people take 10 of 30 at the same moment: three get it.
    let take = || {
        let g = Give {
            board: "customers".into(),
            email: "asha@example.com".into(),
            points: -10,
            note: "Spent".into(),
            ..Give::default()
        };
        give(&w.h.records, ORG, g, "owner@acme.com")
    };
    let all = futures::future::join_all((0..10).map(|_| take())).await;
    assert_eq!(all.iter().filter(|r| r.is_ok()).count(), 3);
    assert_eq!(w.has("asha@example.com").await, Some(0));

    let h = w
        .history("board=customers&source=manual&q=ASHA@&size=3&page=2&sort=points")
        .await;
    assert_eq!(
        (
            &h["total"],
            h["items"].as_array().unwrap().len(),
            &h["items"][0]["points"]
        ),
        (&json!(4), 1, &json!(30))
    );
    assert_eq!(
        w.history("q=.*").await["total"],
        0,
        "signs are looked for as they are"
    );
    assert_eq!(w.history("sort=-points").await["items"][0]["points"], 30);
    assert_eq!(w.history("sort=at").await["items"][0]["points"], 30);
    w.refused(
        &w.owner,
        Method::GET,
        &format!("/points/history?q={}", "x".repeat(201)),
        None,
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    for (method, path, body) in [
        (
            Method::GET,
            "/points/person?email=asha@example.com",
            json!({}),
        ),
        (Method::GET, "/points/boards/fans", json!({})),
    ] {
        w.foreign(method, path, body).await;
    }
    let eve = w.eve().await;
    let (s, v) =
        w.h.call(Method::GET, "/api/o/other/points/history", None, Some(&eve))
            .await;
    assert_eq!((s, &v["total"]), (S::OK, &json!(0)));
    w.h.drop().await;
}

#[tokio::test]
async fn the_rules_are_checked_and_for_owners() {
    let w = world().await;
    let first = w.ok(&w.member, Method::GET, PLAN, None).await;
    assert!(
        first["rules"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["on"] == false),
        "nothing counts by itself"
    );
    w.refused(
        &w.member,
        Method::PUT,
        PLAN,
        Some(first.clone()),
        S::FORBIDDEN,
    )
    .await;
    let bad = json!({ "boards": [{ "id": "a b", "name": "", "top": 1 }], "rules": [rule("orders", json!({ "points": -1 }))],
        "rewards": [{ "board": "x", "period": "week" }], "lowest": 5 });
    let e = w
        .refused(
            &w.owner,
            Method::PUT,
            PLAN,
            Some(bad),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    for k in ["boards", "rules", "rewards", "lowest"] {
        assert!(e["fields"][k].is_string(), "{k}: {e}");
    }
    let twice = plan(&json!([
        rule("orders", json!({})),
        rule("orders", json!({}))
    ]));
    let e = w
        .refused(
            &w.owner,
            Method::PUT,
            PLAN,
            Some(twice),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(
        e["fields"]["rules"]
            .as_str()
            .unwrap()
            .contains("once on a board")
    );
    w.points(json!([])).await;
    w.line("asha@example.com", 5, now_ms()).await;
    let e = w
        .refused(
            &w.owner,
            Method::PUT,
            PLAN,
            Some(first),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(e["fields"]["boards"].as_str().unwrap().contains("Fans"));
    w.h.drop().await;
}

#[tokio::test]
async fn months_and_years_follow_the_clock_of_the_organization() {
    let w = world().await;
    let r = &w.h.records;
    let offset = crate::api_planner::clock(r, ORG).await.unwrap();
    let now = parse_instant("2026-12-19T12:00:00Z").unwrap();
    let day = |key: &str| crate::util::day_start(key, offset).unwrap();
    for (asked, key, days) in [
        ("", "2026-12", Some(("2026-12-01", "2027-01-01"))),
        ("month", "2026-12", Some(("2026-12-01", "2027-01-01"))),
        ("year", "2026", Some(("2026-01-01", "2027-01-01"))),
        ("2024-02", "2024-02", Some(("2024-02-01", "2024-03-01"))),
        ("2024", "2024", Some(("2024-01-01", "2025-01-01"))),
        ("all", "all", None),
    ] {
        let got = window(r, ORG, asked, now).await.unwrap();
        assert_eq!(
            (got.key.as_str(), got.days),
            (key, days.map(|(a, b)| (day(a), day(b)))),
            "{asked}"
        );
    }
    for odd in ["2026-13", "week", "20", "2026-12-01"] {
        assert!(window(r, ORG, odd, now).await.is_err(), "{odd}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_board_ranks_a_month_and_its_winners_are_published() {
    let w = world_of(true).await;
    w.points(json!([rule("orders", json!({}))])).await;
    let offset = crate::api_planner::clock(&w.h.records, ORG).await.unwrap();
    let this =
        crate::util::day_start(&format!("{}-01", &day_key(now_ms(), offset)[..7]), offset).unwrap();
    let last = day_key(this - DAY_MS, offset)[..7].to_owned();
    let t = this - 5 * DAY_MS;
    // Equal points: who had them first is in front; what is taken back later does not change that.
    for (who, points, at) in [
        ("asha@example.com", 30, t + 5),
        ("ben@example.com", 30, t),
        ("cara@example.com", 40, t + 1),
        ("cara@example.com", -40, t + 2),
        ("dan@example.com", 25, t),
        ("dan@example.com", 5, t + 5),
        ("eli@example.com", 5, t),
        ("cara@example.com", 7, this),
    ] {
        w.line(who, points, at).await;
    }
    let board = |period: &str| format!("/points/boards/fans?period={period}");
    let b = w.ok(&w.member, Method::GET, &board(&last), None).await;
    let who: Vec<&str> = b["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["who"].as_str().unwrap())
        .collect();
    assert_eq!(
        who,
        [
            "ben@example.com",
            "asha@example.com",
            "dan@example.com",
            "eli@example.com"
        ]
    );
    assert_eq!(
        (&b["people"], &b["over"], &b["rows"][1]["reward"]),
        (&json!(4), &json!(true), &json!("Free tea"))
    );
    assert_eq!(
        (&b["from"].is_string(), &b["until"]),
        (&true, &json!(instant(this)))
    );
    let now = w.ok(&w.member, Method::GET, &board("month"), None).await;
    assert_eq!(
        (&now["rows"][0]["who"], &now["over"]),
        (&json!("cara@example.com"), &json!(false))
    );
    assert_eq!(
        w.ok(&w.member, Method::GET, &board("all"), None).await["people"],
        5
    );
    w.refused(
        &w.member,
        Method::GET,
        "/points/boards/nope",
        None,
        S::NOT_FOUND,
    )
    .await;

    // The public page: the best three, by initials, and no addresses.
    let (s, page) =
        w.h.get(&format!("/api/p/{ORG}/boards/fans?period={last}"))
            .await;
    assert_eq!(
        (s, page["rows"].as_array().unwrap().len(), &page["people"]),
        (S::OK, 3, &json!(4))
    );
    assert!(!said(&page).contains("example.com") && page["earns"][0]["points"] == 10);
    for hidden in ["team", "nope"] {
        let (s, _) = w.h.get(&format!("/api/p/{ORG}/boards/{hidden}")).await;
        assert_eq!(s, S::NOT_FOUND, "{hidden}");
    }
    let key = w
        .ok(&w.owner, Method::GET, "/engagement/app-key", None)
        .await["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let me = async |email: &str, signature: &str| {
        let body = json!({ "email": email, "signature": signature, "period": last });
        w.visit("/boards/fans/me", body).await
    };
    let sign = |email: &str| crate::engagement::person_signature(&key, email);
    let (_, mine) = me("dan@example.com", &sign("dan@example.com")).await;
    assert_eq!((&mine["points"], &mine["rank"]), (&json!(30), &json!(3)));
    assert_eq!(
        me("new@example.com", &sign("new@example.com")).await.1["rank"],
        Value::Null
    );
    assert_eq!(
        me("dan@example.com", &sign("ben@example.com")).await.0,
        S::FORBIDDEN
    );

    // Winners of a month that is over, and only then.
    let publish = "/contest-results/publish";
    for (key, status) in [
        ("month", S::CONFLICT),
        ("all", S::CONFLICT),
        (&day_key(now_ms(), offset)[..7], S::CONFLICT),
    ] {
        let body = json!({ "about": format!("board:fans:{key}") });
        w.refused(&w.owner, Method::POST, publish, Some(body), status)
            .await;
    }
    let body = json!({ "about": format!("board:fans:{last}") });
    let won = w.ok(&w.owner, Method::POST, publish, Some(body)).await;
    assert_eq!(
        (won["rows"].as_array().unwrap().len(), &won["title"]),
        (2, &json!(format!("Fans, {last}")))
    );
    let (_, page) =
        w.h.get(&format!("/api/p/{ORG}/boards/fans?period={last}"))
            .await;
    assert_eq!(page["published"]["rows"][0]["rank"], 1);
    let (_, list) = w.h.get(&format!("/api/p/{ORG}/contests")).await;
    assert_eq!(
        list["boards"],
        json!([{ "id": "fans", "name": "Fans", "about": "" }])
    );
    w.h.drop().await;
}

#[tokio::test]
async fn points_over_mcp() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let mut set = plan(&json!([]));
    set["org"] = json!(ORG);
    set["reason"] = json!("asked by the owner");
    assert!(
        mcp.call("update_points_settings", set.clone())
            .await
            .is_err(),
        "it wants a yes"
    );
    set["confirm"] = json!(true);
    mcp.call("update_points_settings", set).await.unwrap();
    let read = json!({ "org": ORG });
    assert_eq!(
        mcp.call("get_points_settings", read.clone()).await.unwrap()["boards"][0]["id"],
        "fans"
    );
    let g = json!({ "org": ORG, "reason": "asked by the owner", "confirm": true, "board": "fans", "email": "a@example.com", "points": 9, "note": "Helped" });
    assert_eq!(mcp.call("give_points", g).await.unwrap()["balance"], 9);
    assert_eq!(
        mcp.call("list_points_history", read).await.unwrap()["total"],
        1
    );
    let who = json!({ "org": ORG, "email": "a@example.com" });
    assert_eq!(
        mcp.call("get_points_of_person", who).await.unwrap()["boards"][0]["balance"],
        9
    );
    let b = json!({ "org": ORG, "board": "fans", "period": "year" });
    assert_eq!(
        mcp.call("get_leaderboard", b).await.unwrap()["rows"][0]["score"],
        9.0
    );
    w.h.drop().await;
}
