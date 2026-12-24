//! The portal as its desk, its team, its owners, Bookings and AI apps use it, against a real MongoDB.

mod phone;

use crate::kit::{Get, Values, now_ms, stamp, vals};
use crate::{DEFINITION, Salon, diary, plans};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::records::RecordView;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

const ORG: &str = "glow";
const BOSS: &str = "owner@glow.test";
const HAND: &str = "desk@glow.test";
const ASHA: &str = "asha@glow.test";

type Said = (StatusCode, Value);

fn ok(said: Said) -> Value {
    assert!(said.0.is_success(), "{} {}", said.0, said.1);
    said.1
}

fn id(v: &Value) -> String {
    v["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no id in {v}"))
        .to_owned()
}

/// The problem with one field of a 422.
fn field(said: &Said, name: &str) -> String {
    assert_eq!(said.0, 422, "{}", said.1);
    said.1["fields"][name]
        .as_str()
        .unwrap_or_else(|| panic!("no {name} in {}", said.1))
        .to_owned()
}

/// `n` days from today (UTC, the zone of an organization that set none).
fn day(n: i64) -> String {
    add_days(&stamp(now_ms())[..10], n)
}

struct World {
    h: Harness,
    branch: String,
    /// Senior, hair and colour, 20 % dearer.
    asha: String,
    /// Junior, everything.
    bela: String,
    cut: String,
    colour: String,
    facial: String,
    senior: String,
    client: String,
}

async fn call(h: &Harness, who: &str, method: Method, path: &str, body: Value) -> Said {
    let body = (method != Method::GET).then_some(body);
    let cookie = sso(who, false);
    h.call(method, &format!("/api/o/{ORG}/{path}"), body, Some(&cookie))
        .await
}

async fn add(h: &Harness, module: &str, v: Value) -> String {
    let made = call(
        h,
        BOSS,
        Method::POST,
        &format!("m/{module}"),
        json!({ "values": v }),
    )
    .await;
    assert_eq!(made.0, 201, "{module}: {}", made.1);
    id(&made.1)
}

impl World {
    async fn new() -> Self {
        let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Salon))).await;
        h.send(org_event(ORG, 1, "Glow")).await;
        h.send(org_event("other", 1, "Other")).await;
        h.send(member_event(ORG, BOSS, "owner", &["salon"], 1))
            .await;
        for who in [HAND, ASHA] {
            h.send(member_event(ORG, who, "member", &["salon"], 1))
                .await;
        }
        let branch = add(
            &h,
            "branches",
            json!({ "name": "Main", "opens": "09:00", "closes": "18:00" }),
        )
        .await;
        let senior = add(
            &h,
            "levels",
            json!({ "name": "Senior", "rank": 2, "pricePercent": 20, "commissionPercent": 10 }),
        )
        .await;
        let junior = add(&h, "levels", json!({ "name": "Junior", "rank": 1 })).await;
        let asha = add(&h, "staff", json!({ "name": "Asha", "email": ASHA, "branch": branch, "level": senior, "skills": ["hair", "colour"], "starts": "10:00" })).await;
        let bela = add(
            &h,
            "staff",
            json!({ "name": "Bela", "branch": branch, "level": junior }),
        )
        .await;
        let cut = add(
            &h,
            "services",
            json!({ "name": "Haircut", "category": "hair", "minutes": 30, "price": 500 }),
        )
        .await;
        let colour = add(&h, "services", json!({ "name": "Root colour", "category": "colour", "minutes": 60, "after": 15, "price": 1000 })).await;
        let facial = add(
            &h,
            "services",
            json!({ "name": "Facial", "category": "skin", "minutes": 45, "price": 800 }),
        )
        .await;
        let client = add(
            &h,
            "clients",
            json!({ "name": "Ida Moe", "phone": "+91 98765 43210", "email": "ida@x.test" }),
        )
        .await;
        Self {
            h,
            branch,
            asha,
            bela,
            cut,
            colour,
            facial,
            senior,
            client,
        }
    }

    async fn post(&self, who: &str, path: &str, body: Value) -> Said {
        call(&self.h, who, Method::POST, &format!("salon/{path}"), body).await
    }

    async fn get(&self, who: &str, path: &str) -> Said {
        call(
            &self.h,
            who,
            Method::GET,
            &format!("salon/{path}"),
            Value::Null,
        )
        .await
    }

    async fn add(&self, module: &str, v: Value) -> String {
        add(&self.h, module, v).await
    }

    async fn all(&self, module: &str) -> Vec<RecordView> {
        self.h
            .records
            .all(ORG, module, &Values::new())
            .await
            .unwrap()
    }

    async fn rec(&self, module: &str, id: &str) -> RecordView {
        self.h.records.get(ORG, module, id).await.unwrap().unwrap()
    }

    async fn notices(&self, kind: &str) -> Vec<RecordView> {
        let mut all = self.all("notices").await;
        all.retain(|n| n.s("kind") == kind);
        all
    }

    fn booking(&self, at: &str, services: Value) -> Value {
        json!({ "client": self.client, "branch": self.branch, "startsAt": at, "services": services })
    }

    /// A walk-in for these services; the page of the appointment.
    async fn walk_in(&self, services: Value) -> Value {
        let v = json!({ "client": self.client, "branch": self.branch, "services": services, "walkIn": true });
        ok(self.post(HAND, "appointments", v).await)
    }
}

fn appointment(page: &Value) -> String {
    id(&page["appointment"])
}

#[tokio::test]
async fn an_appointment_chains_services_and_never_takes_an_hour_twice() {
    let w = World::new().await;
    let ask = json!({ "branch": w.branch, "day": day(1), "services": [{ "service": w.cut }, { "service": w.facial }] });
    let free = ok(w.post(HAND, "slots", ask).await);
    let first = &free["times"][0];
    let at_utc = |time: &str| json!(format!("{}T{time}:00.000Z", day(1)));
    assert_eq!(first["startsAt"], at_utc("09:00"));
    // Only Bela is there at nine; both of hers follow each other.
    assert_eq!(first["staff"], json!(["Bela", "Bela"]));
    assert_eq!(
        (&first["total"], &first["endsAt"]),
        (&json!(1300.0), &at_utc("10:15"))
    );

    let at = format!("{} 10:00", day(1));
    let both = json!([{ "service": w.colour, "staff": w.asha }, { "service": w.facial, "together": true }]);
    let made = ok(w.post(HAND, "appointments", w.booking(&at, both)).await);
    assert_eq!(made["appointment"]["values"]["number"], "S1001");
    assert_eq!(
        made["appointment"]["values"]["total"], 2000.0,
        "a senior costs 20 % more"
    );
    assert_eq!(made["lines"][0]["startsAt"], made["lines"][1]["startsAt"]);
    assert_eq!(made["lines"][1]["staffName"], "Bela");
    assert_eq!(w.notices("booked").await[0].s("phone"), "+91 98765 43210");

    // Asha cleans up until 11:15; Bela is free from 10:45.
    let ashas = json!([{ "service": w.cut, "staff": w.asha }]);
    let busy = w
        .post(
            HAND,
            "appointments",
            w.booking(&format!("{} 11:00", day(1)), ashas.clone()),
        )
        .await;
    assert_eq!(busy.0, 409, "{}", busy.1);
    ok(w.post(
        HAND,
        "appointments",
        w.booking(&format!("{} 11:15", day(1)), ashas.clone()),
    )
    .await);
    let early = w
        .post(
            HAND,
            "appointments",
            w.booking(&format!("{} 09:00", day(1)), ashas.clone()),
        )
        .await;
    assert_eq!(early.0, 409, "Asha starts at ten");
    let skin = json!([{ "service": w.facial, "staff": w.asha }]);
    assert!(
        field(
            &w.post(HAND, "appointments", w.booking(&at, skin)).await,
            "services"
        )
        .contains("Nobody")
    );

    // Two desks give the same hour away at once: one of them gets it.
    let late = w.booking(&format!("{} 15:00", day(1)), ashas);
    let (a, b) = tokio::join!(
        w.post(HAND, "appointments", late.clone()),
        w.post(BOSS, "appointments", late)
    );
    let mut said = [a.0.as_u16(), b.0.as_u16()];
    said.sort_unstable();
    assert_eq!(said, [200, 409]);

    let page = ok(w
        .get(HAND, &format!("diary?day={}&branch={}", day(1), w.branch))
        .await);
    assert_eq!(page["appointments"].as_array().unwrap().len(), 3);
    assert_eq!(page["staff"][0]["hours"][0], at_utc("10:00"));
}

#[tokio::test]
async fn refuses_what_cannot_be_booked() {
    let w = World::new().await;
    let one = json!([{ "service": w.cut }]);
    let past = w.booking(&format!("{} 10:00", day(-1)), one.clone());
    assert!(field(&w.post(HAND, "appointments", past).await, "startsAt").contains("passed"));
    field(
        &w.post(HAND, "appointments", w.booking("soon", one.clone()))
            .await,
        "startsAt",
    );
    field(
        &w.post(
            HAND,
            "appointments",
            w.booking(&format!("{} 10:00", day(1)), json!([])),
        )
        .await,
        "services",
    );
    let mut nobody = w.booking(&format!("{} 10:00", day(1)), one.clone());
    nobody["client"] = json!("");
    field(&w.post(HAND, "appointments", nobody).await, "client");
    let mut nowhere = w.booking(&format!("{} 10:00", day(1)), one.clone());
    nowhere["branch"] = json!("x");
    assert_eq!(w.post(HAND, "appointments", nowhere).await.0, 404);
    field(
        &w.post(
            HAND,
            "slots",
            json!({ "branch": w.branch, "day": "x", "services": one }),
        )
        .await,
        "day",
    );
    field(
        &call(&w.h, HAND, Method::GET, "salon/diary?day=x", Value::Null).await,
        "day",
    );
    let gone = json!([{ "service": "none" }]);
    assert_eq!(
        w.post(
            HAND,
            "slots",
            json!({ "branch": w.branch, "day": day(1), "services": gone })
        )
        .await
        .0,
        404
    );

    // Setup that makes no sense.
    for (module, v, key) in [
        (
            "branches",
            json!({ "name": "B", "opens": "20:00", "closes": "10:00" }),
            "closes",
        ),
        (
            "levels",
            json!({ "name": "L", "commissionPercent": 101 }),
            "commissionPercent",
        ),
        (
            "packages",
            json!({ "name": "P", "price": 1, "sessions": 0, "days": 3 }),
            "sessions",
        ),
        (
            "memberships",
            json!({ "name": "M", "price": 1, "discountPercent": 101, "days": 3 }),
            "discountPercent",
        ),
        (
            "commission-rules",
            json!({ "name": "R", "kind": "percent", "value": 101 }),
            "value",
        ),
        (
            "rates",
            json!({ "label": "R", "service": w.cut, "level": w.senior, "price": -1 }),
            "price",
        ),
        (
            "services",
            json!({ "name": "S", "category": "hair", "minutes": 1, "price": 1 }),
            "minutes",
        ),
        (
            "time-off",
            json!({ "reason": "x", "staff": w.asha, "from": "2027-01-02T00:00:00Z", "until": "2027-01-01T00:00:00Z" }),
            "until",
        ),
    ] {
        let said = call(
            &w.h,
            BOSS,
            Method::POST,
            &format!("m/{module}"),
            json!({ "values": v }),
        )
        .await;
        field(&said, key);
    }
    let direct = call(
        &w.h,
        BOSS,
        Method::POST,
        "m/appointments",
        json!({ "values": {} }),
    )
    .await;
    assert!(
        direct.0.is_client_error(),
        "appointments change only through the diary"
    );
}

#[tokio::test]
async fn days_off_and_time_off_leave_no_times() {
    let w = World::new().await;
    let names = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
    let tomorrow = names[portal_engine::calendar::weekday(&day(1)).unwrap() as usize];
    w.add(
        "staff",
        json!({ "name": "Cara", "branch": w.branch, "daysOff": [tomorrow] }),
    )
    .await;
    for (who, from, until) in [(&w.asha, "00:00", "23:00"), (&w.bela, "09:00", "16:30")] {
        let v = json!({ "reason": "Leave", "staff": who, "from": format!("{}T{from}:00Z", day(1)), "until": format!("{}T{until}:00Z", day(1)) });
        w.add("time-off", v).await;
    }
    let ask = json!({ "branch": w.branch, "day": day(1), "services": [{ "service": w.colour }] });
    let free = ok(w.post(HAND, "slots", ask).await);
    let starts: Vec<&str> = free["times"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["startsAt"].as_str().unwrap()[11..16])
        .collect();
    assert_eq!(
        starts,
        ["16:30", "16:45", "17:00"],
        "cleaning up may run past closing"
    );
}

#[tokio::test]
async fn moves_changes_people_and_cancels() {
    let w = World::new().await;
    let at = format!("{} 10:00", day(2));
    let made = ok(w
        .post(
            HAND,
            "appointments",
            w.booking(&at, json!([{ "service": w.cut, "staff": w.bela }])),
        )
        .await);
    let (a, line) = (appointment(&made), id(&made["lines"][0]));
    let to = json!({ "startsAt": format!("{} 10:15", day(2)), "staff": { line: w.asha } });
    let moved = ok(w.post(HAND, &format!("appointments/{a}/move"), to).await);
    assert_eq!(moved["lines"][0]["staffName"], "Asha");
    assert_eq!(moved["appointment"]["values"]["total"], 600.0);
    assert_eq!(w.notices("moved").await.len(), 1);
    let same = json!({ "startsAt": format!("{} 10:15", day(2)) });
    ok(w.post(HAND, &format!("appointments/{a}/move"), same).await);
    assert_eq!(w.notices("moved").await.len(), 1, "nothing moved");
    field(
        &w.post(
            HAND,
            &format!("appointments/{a}/move"),
            json!({ "startsAt": "" }),
        )
        .await,
        "startsAt",
    );
    let past = json!({ "startsAt": format!("{} 10:15", day(-2)) });
    field(
        &w.post(HAND, &format!("appointments/{a}/move"), past).await,
        "startsAt",
    );

    let to = |s: &str| json!({ "status": s, "reason": "Ill" });
    let path = format!("appointments/{a}/status");
    ok(w.post(HAND, &path, to("confirmed")).await);
    field(&w.post(HAND, &path, to("booked")).await, "status");
    assert_eq!(
        w.post(HAND, &path, to("no-show")).await.0,
        409,
        "it has not started"
    );
    let checkout = w
        .post(HAND, &format!("appointments/{a}/checkout"), json!({}))
        .await;
    assert_eq!(checkout.0, 409, "it is on a later day: {}", checkout.1);
    let gone = ok(w.post(HAND, &path, to("cancelled")).await);
    assert_eq!(gone["lines"][0]["status"], "cancelled");
    assert_eq!(gone["appointment"]["values"]["due"], 0.0);
    assert_eq!(w.notices("cancelled").await.len(), 1);
    assert_eq!(w.post(HAND, &path, to("arrived")).await.0, 409);
    // The hour is free again.
    ok(w.post(
        HAND,
        "appointments",
        w.booking(&at, json!([{ "service": w.cut, "staff": w.asha }])),
    )
    .await);
}

#[tokio::test]
async fn a_bill_uses_packages_memberships_discounts_and_tips() {
    let w = World::new().await;
    let pack = w.add("packages", json!({ "name": "2 facials", "price": 1200, "sessions": 1, "category": "skin", "days": 30 })).await;
    let club = w
        .add(
            "memberships",
            json!({ "name": "Club", "price": 999, "discountPercent": 10, "days": 365 }),
        )
        .await;
    let sell = |plan: &str| json!({ "client": w.client, "plan": plan, "method": "upi" });
    let sold = ok(w.post(HAND, "packages", sell(&pack)).await);
    ok(w.post(HAND, "memberships", sell(&club)).await);
    field(
        &w.post(
            HAND,
            "packages",
            json!({ "client": w.client, "plan": pack, "method": "gold" }),
        )
        .await,
        "method",
    );
    assert_eq!(w.all("payments").await.len(), 2);

    let made = w
        .walk_in(json!([{ "service": w.cut, "staff": w.asha }, { "service": w.facial }]))
        .await;
    assert_eq!(made["appointment"]["values"]["status"], "arrived");
    let a = appointment(&made);
    let bill =
        json!({ "discount": 40, "tip": 101, "payments": [{ "amount": 500, "method": "cash" }] });
    // 600 with Asha, 10 % off as a member, 40 off; the package pays for the facial; and the tip.
    let quote = ok(w
        .post(HAND, &format!("appointments/{a}/quote"), bill.clone())
        .await);
    assert_eq!(
        (&quote["total"], &quote["subtotal"], &quote["discount"]),
        (&json!(601.0), &json!(1400.0), &json!(900.0))
    );
    assert_eq!(quote["lines"][1]["covered"], "package");
    let path = format!("appointments/{a}/checkout");
    assert_eq!(
        w.post(HAND, &path, bill.clone()).await.0,
        403,
        "only owners give discounts"
    );
    field(
        &w.post(BOSS, &path, json!({ "discount": 5000 })).await,
        "discount",
    );
    field(&w.post(BOSS, &path, json!({ "tip": -1 })).await, "tip");
    field(
        &w.post(
            BOSS,
            &path,
            json!({ "payments": [{ "amount": 9000, "method": "cash" }] }),
        )
        .await,
        "amount",
    );
    field(
        &w.post(
            BOSS,
            &path,
            json!({ "payments": [{ "amount": 0, "method": "cash" }] }),
        )
        .await,
        "amount",
    );
    let done = ok(w.post(BOSS, &path, bill).await);
    let v = &done["appointment"]["values"];
    assert_eq!(
        (&v["status"], &v["payment"], &v["due"]),
        (&json!("done"), &json!("partly"), &json!(101.0))
    );
    let pack_now = w.rec("client-packages", &id(&sold)).await;
    assert_eq!((pack_now.f("left"), pack_now.s("status")), (0.0, "used-up"));
    let lines = diary::lines(&w.h.records, ORG, &a).await.unwrap();
    // The senior earns 10 % of the 500 paid; tips are shared evenly.
    assert_eq!(
        (
            lines[0].f("commission"),
            lines[0].f("tip"),
            lines[1].f("tip")
        ),
        (50.0, 50.5, 50.5)
    );

    let pay = format!("appointments/{a}/pay");
    field(
        &w.post(HAND, &pay, json!({ "amount": 102, "method": "cash" }))
            .await,
        "amount",
    );
    let paid = ok(w
        .post(HAND, &pay, json!({ "amount": 101, "method": "card" }))
        .await);
    assert_eq!(paid["appointment"]["values"]["payment"], "paid");
    assert_eq!(paid["payments"].as_array().unwrap().len(), 2);
    assert_eq!(
        w.post(BOSS, &path, json!({})).await.0,
        409,
        "a bill is finished once"
    );

    let page = ok(w.get(BOSS, &format!("clients/{}", w.client)).await);
    let c = &page["client"]["values"];
    assert_eq!(
        (&c["visits"], &c["spent"], &c["lastVisit"]),
        (&json!(1), &json!(601.0), &json!(day(0)))
    );
    assert_eq!(
        (
            page["packages"].as_array().unwrap().len(),
            page["memberships"].as_array().unwrap().len()
        ),
        (1, 1)
    );
    assert!(
        ok(w.get(HAND, &format!("clients/{}", w.client)).await)["client"]["values"]["spent"]
            .is_null()
    );

    // The next facial is paid by the client, unless a package covers all of it.
    let next = appointment(
        &w.walk_in(json!([{ "service": w.facial, "staff": w.bela }]))
            .await,
    );
    assert_eq!(
        w.post(
            HAND,
            &format!("appointments/{next}/pay"),
            json!({ "amount": 1, "method": "cash" })
        )
        .await
        .0,
        409
    );
    ok(w.post(HAND, "packages", sell(&pack)).await);
    let covered = ok(w
        .post(HAND, &format!("appointments/{next}/checkout"), json!({}))
        .await);
    assert_eq!(covered["appointment"]["values"]["payment"], "package");
}

#[tokio::test]
async fn plans_end_and_are_cancelled_by_owners() {
    let w = World::new().await;
    let pack = w
        .add(
            "packages",
            json!({ "name": "5 cuts", "price": 2000, "sessions": 5, "service": w.cut, "days": 30 }),
        )
        .await;
    let club = w
        .add(
            "memberships",
            json!({ "name": "Club", "price": 0, "discountPercent": 10, "days": 30 }),
        )
        .await;
    let sell = |plan: &str| json!({ "client": w.client, "plan": plan, "method": "cash" });
    let p = id(&ok(w.post(HAND, "packages", sell(&pack)).await));
    let m = id(&ok(w.post(HAND, "memberships", sell(&club)).await));
    assert_eq!(
        w.all("payments").await.len(),
        1,
        "nothing is paid for a free membership"
    );
    assert_eq!(
        w.post(HAND, &format!("packages/{p}/cancel"), json!({}))
            .await
            .0,
        403
    );
    ok(w.post(BOSS, &format!("packages/{p}/cancel"), json!({}))
        .await);
    assert_eq!(
        w.post(BOSS, &format!("packages/{p}/cancel"), json!({}))
            .await
            .0,
        409
    );
    let past = doc! { "$set": { "values.until": day(-1) } };
    w.h.records
        .db
        .collection::<Document>("client-memberships")
        .update_one(doc! { "_id": &m }, past)
        .await
        .unwrap();
    plans::expire(&w.h.records, ORG).await.unwrap();
    assert_eq!(w.rec("client-memberships", &m).await.s("status"), "ended");
    assert_eq!(
        w.post(BOSS, &format!("memberships/{m}/cancel"), json!({}))
            .await
            .0,
        409
    );
    let off = json!({ "values": { "name": "Old", "price": 1, "discountPercent": 1, "days": 1, "active": false } });
    let old = id(&call(&w.h, BOSS, Method::POST, "m/memberships", off).await.1);
    field(&w.post(HAND, "memberships", sell(&old)).await, "plan");
}

#[tokio::test]
async fn commission_follows_the_rule_that_says_most_and_is_paid_once() {
    let w = World::new().await;
    w.add("rates", json!({ "label": "Senior cut", "service": w.cut, "level": w.senior, "price": 700, "minutes": 45 })).await;
    w.add(
        "commission-rules",
        json!({ "name": "Hair", "category": "hair", "kind": "percent", "value": 20 }),
    )
    .await;
    w.add("commission-rules", json!({ "name": "Asha's cuts", "staff": w.asha, "service": w.cut, "kind": "amount", "value": 150 })).await;
    w.add("commission-rules", json!({ "name": "Old", "staff": w.asha, "service": w.cut, "category": "hair", "kind": "amount", "value": 999, "active": false })).await;
    let made = w.walk_in(json!([{ "service": w.cut, "staff": w.asha }, { "service": w.colour, "staff": w.asha }, { "service": w.cut, "staff": w.bela }])).await;
    assert_eq!(made["lines"][0]["price"], 700.0);
    ok(w.post(
        HAND,
        &format!("appointments/{}/checkout", appointment(&made)),
        json!({ "tip": 90 }),
    )
    .await);
    let period = json!({ "from": day(-6), "until": day(0) });
    assert_eq!(w.post(HAND, "commissions/run", period.clone()).await.0, 403);
    field(
        &w.post(
            BOSS,
            "commissions/run",
            json!({ "from": day(1), "until": day(0) }),
        )
        .await,
        "from",
    );
    ok(w.post(BOSS, "commissions/run", period.clone()).await);
    let run = ok(w.post(BOSS, "commissions/run", period.clone()).await);
    assert_eq!(
        w.all("commissions").await.len(),
        2,
        "running again replaces the drafts"
    );
    let of = |name: &str| {
        run["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["values"]["name"] == name)
            .unwrap()
            .clone()
    };
    let asha = of("Asha");
    // 150 for the cut, 10 % of the colour's 1200 by her level, and two thirds of the tips.
    assert_eq!(
        (
            &asha["values"]["amount"],
            &asha["values"]["tips"],
            &asha["values"]["net"]
        ),
        (&json!(270.0), &json!(60.0), &json!(330.0))
    );
    assert_eq!(of("Bela")["values"]["amount"], 100.0);

    let approve = |s: &Value| format!("commissions/{}/approve", id(s));
    assert_eq!(w.post(HAND, &approve(&asha), json!({})).await.0, 403);
    assert_eq!(
        w.post(BOSS, &approve(&of("Bela")), json!({})).await.0,
        409,
        "Bela has no email to be paid at"
    );
    ok(w.post(BOSS, &approve(&asha), json!({})).await);
    assert_eq!(w.post(BOSS, &approve(&asha), json!({})).await.0, 409);
    let told = w.h.told("salon.commissions.updated").await;
    assert_eq!(told.last().unwrap()["status"], "approved");
    let again = ok(w
        .post(
            BOSS,
            "commissions/run",
            json!({ "from": day(0), "until": day(0) }),
        )
        .await);
    assert_eq!(
        again["skipped"],
        json!(["Asha"]),
        "her day is on an approved sheet"
    );
}

#[tokio::test]
async fn reminds_once_and_only_when_asked() {
    let w = World::new().await;
    ok(w.post(
        HAND,
        "appointments",
        w.booking(&format!("{} 10:00", day(3)), json!([{ "service": w.cut }])),
    )
    .await);
    assert_eq!(
        diary::remind(&w.h.records, ORG).await.unwrap(),
        0,
        "it is too early"
    );
    let mut rules = ok(w.get(HAND, "settings").await);
    rules["reminderHours"] = json!(96);
    let put = async |who: &str, v: Value| call(&w.h, who, Method::PUT, "salon/settings", v).await;
    assert_eq!(put(HAND, rules.clone()).await.0, 403);
    ok(put(BOSS, rules.clone()).await);
    // Booked four days ahead of a reminder of four days: they just heard about it.
    assert_eq!(diary::remind(&w.h.records, ORG).await.unwrap(), 0);
    let a = w.all("appointments").await.remove(0);
    let long_ago = mongodb::bson::DateTime::from_millis(now_ms() - 30 * 86_400_000);
    let older = doc! { "$set": { "createdAt": long_ago, "values.reminded": false } };
    w.h.records
        .db
        .collection::<Document>("appointments")
        .update_one(doc! { "_id": &a.id }, older)
        .await
        .unwrap();
    assert_eq!(diary::remind(&w.h.records, ORG).await.unwrap(), 1);
    assert_eq!(diary::remind(&w.h.records, ORG).await.unwrap(), 0);
    crate::round(w.h.records.clone()).await.unwrap();
    assert_eq!(w.notices("reminder").await.len(), 1);

    rules["notifyClients"] = json!(false);
    ok(put(BOSS, rules.clone()).await);
    assert_eq!(diary::remind(&w.h.records, ORG).await.unwrap(), 0);
    ok(w.post(
        HAND,
        "appointments",
        w.booking(&format!("{} 12:00", day(3)), json!([{ "service": w.cut }])),
    )
    .await);
    assert_eq!(
        w.notices("booked").await.len(),
        1,
        "clients hear nothing now"
    );
    for (key, v) in [("slotMinutes", 4), ("reminderHours", 169)] {
        let mut bad = rules.clone();
        bad[key] = json!(v);
        field(&put(BOSS, bad).await, key);
    }
}

#[tokio::test]
async fn online_bookings_become_appointments_and_follow() {
    let w = World::new().await;
    let tell = async |kind: &str, id: &str, v: Value| {
        let data = json!({ "id": id, "title": "x", "values": v, "changed": [], "source": null });
        w.h.send(Envelope::new(kind, "bookings", ORG, "system", 0, data))
            .await;
    };
    tell(
        "bookings.resources.created",
        "r1",
        json!({ "name": "Asha", "email": ASHA }),
    )
    .await;
    let booking = |status: &str, hour: u32, what: &str| {
        json!({ "kind": "service", "what": what, "resource": "r1", "status": status, "name": "Ida", "phone": "9876543210",
            "startsAt": format!("{}T{hour}:00:00Z", day(1)), "endsAt": format!("{}T{hour}:30:00Z", day(1)) })
    };
    tell(
        "bookings.bookings.created",
        "b1",
        booking("pending", 11, "haircut"),
    )
    .await;
    tell(
        "bookings.bookings.created",
        "b2",
        booking("confirmed", 11, "Yoga"),
    )
    .await;
    assert!(w.all("appointments").await.is_empty());
    tell(
        "bookings.bookings.updated",
        "b1",
        booking("confirmed", 11, "haircut"),
    )
    .await;
    tell(
        "bookings.bookings.updated",
        "b1",
        booking("confirmed", 11, "haircut"),
    )
    .await;
    let a = w.all("appointments").await;
    assert_eq!(a.len(), 1);
    assert_eq!(
        (a[0].s("bookedBy"), a[0].s("client")),
        ("online", w.client.as_str()),
        "the same phone is the same client"
    );
    let line = w.all("visits").await.remove(0);
    assert_eq!(
        (line.s("staff"), line.s("person"), line.yes("online")),
        (w.asha.as_str(), ASHA, true)
    );
    let taken = json!([{ "service": w.cut, "staff": w.asha }]);
    assert_eq!(
        w.post(
            HAND,
            "appointments",
            w.booking(&format!("{} 11:15", day(1)), taken)
        )
        .await
        .0,
        409
    );
    tell(
        "bookings.bookings.updated",
        "b1",
        booking("confirmed", 14, "haircut"),
    )
    .await;
    assert_eq!(
        w.rec("visits", &line.id).await.s("busyUntil"),
        format!("{}T14:30:00Z", day(1))
    );
    tell(
        "bookings.bookings.updated",
        "b1",
        booking("cancelled", 14, "haircut"),
    )
    .await;
    assert_eq!(
        w.rec("appointments", &a[0].id).await.s("status"),
        "cancelled"
    );
    let mut nobody = booking("confirmed", 15, "haircut");
    nobody["phone"] = json!("");
    tell("bookings.bookings.created", "b3", nobody).await;
    assert_eq!(w.all("appointments").await.len(), 1);
}

#[tokio::test]
async fn organizations_do_not_see_each_other_and_tools_follow_the_rules() {
    let w = World::new().await;
    let a = appointment(
        &w.walk_in(json!([{ "service": w.cut, "staff": w.bela }]))
            .await,
    );
    let boss = sso(BOSS, false);
    let elsewhere =
        w.h.call(
            Method::GET,
            &format!("/api/o/other/salon/appointments/{a}"),
            None,
            Some(&boss),
        )
        .await;
    assert!(matches!(elsewhere.0.as_u16(), 403 | 404), "{}", elsewhere.0);
    let nobody =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/salon/diary"),
            None,
            None,
        )
        .await;
    assert_eq!(nobody.0, 401);

    let tools = crate::tools::tools();
    assert_eq!(tools.iter().filter(|t| t.confirm).count(), 1);
    assert!(tools.iter().all(|t| t.name.starts_with("salon_")));
    let off = serde_json::from_value(json!({ "discount": 1 })).unwrap();
    assert!(
        crate::desk::may_discount(&off, false).is_err()
            && crate::desk::may_discount(&off, true).is_ok()
    );
    let empty = vals(json!([]));
    assert!(empty.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_package_for_everything_pays_for_every_service() {
    let w = World::new().await;
    let pack = w
        .add(
            "packages",
            json!({ "name": "Any two", "price": 900, "sessions": 2, "days": 30 }),
        )
        .await;
    let sold = json!({ "client": w.client, "plan": pack, "method": "upi" });
    ok(w.post(HAND, "packages", sold).await);
    let made = w
        .walk_in(json!([{ "service": w.cut, "staff": w.asha }, { "service": w.facial }]))
        .await;
    let path = format!("appointments/{}/quote", appointment(&made));
    let quote = ok(w.post(HAND, &path, json!({})).await);
    assert_eq!(quote["total"], json!(0.0));
    assert_eq!(quote["lines"][0]["covered"], "package");
    assert_eq!(quote["lines"][1]["covered"], "package");
    w.h.drop().await;
}
