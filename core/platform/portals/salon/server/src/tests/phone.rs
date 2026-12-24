//! The two phone apps: what customers and the team see, and that every button does what it says.

use super::*;
use crate::kit::patch;
use portal_engine::calendar::day_label;
use portal_engine::customer::{HEADER, fingerprint, new_key};
use portal_engine::records::Actor;

const IDA: &str = "+919876543210";
const NOOR: &str = "+919000000001";
const TONES: [&str; 6] = ["neutral", "accent", "info", "success", "warning", "error"];

/// Everything in a screen, the outermost first.
fn walk<'a>(v: &'a Value, seen: &mut impl FnMut(&'a Value)) {
    seen(v);
    match v {
        Value::Array(all) => all.iter().for_each(|x| walk(x, seen)),
        Value::Object(o) => o.values().for_each(|x| walk(x, seen)),
        _ => {}
    }
}

/// What each button or link with this label does, a question answered with yes.
fn presses(screen: &Value, label: &str) -> Vec<Value> {
    let mut all = vec![];
    walk(&screen["root"], &mut |n| {
        if n["onClick"].is_array() && (n["label"] == label || n["text"] == label) {
            let first = &n["onClick"][0];
            let sure = first["type"] == "confirm";
            all.push(if sure { &first["then"][0] } else { first }.clone());
        }
    });
    all
}

fn press(screen: &Value, label: &str) -> Value {
    let mut all = presses(screen, label);
    assert!(!all.is_empty(), "no {label} in {screen}");
    all.remove(0)
}

fn route(screen: &Value, label: &str) -> String {
    press(screen, label)["route"].as_str().unwrap().to_owned()
}

/// A screen that arrived; it names tones, never colours.
fn screen(said: Said) -> Value {
    let v = ok(said);
    walk(&v, &mut |n| {
        let tone = n["tone"].as_str();
        assert!(tone.is_none_or(|t| TONES.contains(&t)), "{n}");
        assert!(n["color"].is_null() && n["colour"].is_null(), "{n}");
    });
    v
}

fn says(screen: &Value, texts: &[&str]) {
    let all = screen["root"].to_string();
    for t in texts {
        assert!(all.contains(t), "no {t} in {all}");
    }
}

fn silent(screen: &Value, texts: &[&str]) {
    let all = screen["root"].to_string();
    for t in texts {
        assert!(!all.contains(t), "{t} in {all}");
    }
}

/// Does what a button asks, its signals filled in as the app does.
async fn act(w: &World, by: &str, action: &Value, signals: &[(&str, &str)]) -> Said {
    let mut body = action["body"].to_string();
    for (name, v) in signals {
        body = body.replace(&format!("$signal:{name}"), v);
    }
    assert!(!body.contains("$signal:"), "{body}");
    let url = action["url"].as_str().unwrap();
    let body = serde_json::from_str(&body).unwrap();
    if by.contains('@') {
        let cookie = sso(by, false);
        w.h.call(Method::POST, url, Some(body), Some(&cookie)).await
    } else {
        let key = [(HEADER, by)];
        w.h.call_with(Method::POST, url, Some(body), None, &key)
            .await
    }
}

impl World {
    /// Someone signed in to the salon's app, as the Customers portal says.
    async fn guest(&self, name: &str, phone: &str) -> String {
        let key = new_key();
        let v = json!({ "name": name, "customer": "c1", "phone": phone, "app": "salon", "status": "active",
            "until": stamp(now_ms() + 86_400_000), "keyHash": fingerprint(&key) });
        let data = json!({ "id": "x1", "title": "x", "values": v, "changed": [], "source": null });
        let kind = "customers.sign-ins.created";
        self.h
            .send(Envelope::new(kind, "customers", ORG, "system", 0, data))
            .await;
        key
    }

    async fn me(&self, key: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        let path = format!("/api/public/salon/{ORG}/me/{path}");
        self.h
            .call_with(method, &path, body, None, &[(HEADER, key)])
            .await
    }

    /// What a customer gets for a page of the app.
    async fn ask(&self, key: &str, route: &str) -> Said {
        self.me(key, Method::GET, &format!("screens/{route}"), Value::Null)
            .await
    }

    async fn see(&self, key: &str, route: &str) -> Value {
        screen(self.ask(key, route).await)
    }

    async fn team(&self, who: &str, route: &str) -> Value {
        screen(self.get(who, &format!("screens/{route}")).await)
    }

    async fn book_in_app(&self, key: &str, at: &str) -> Said {
        let v = json!({ "branch": self.branch, "service": self.cut, "startsAt": at });
        self.me(key, Method::POST, "appointments", v).await
    }

    async fn set(&self, module: &str, id: &str, v: Value) {
        let who = Actor::person(BOSS);
        patch(&self.h.records, ORG, module, id, &vals(v), &who)
            .await
            .unwrap();
    }

    async fn sell(&self, kind: &str, v: Value) {
        let plan = self.add(kind, v).await;
        let sold = json!({ "client": self.client, "plan": plan, "method": "upi" });
        ok(self.post(HAND, kind, sold).await);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_books_moves_and_cancels_in_the_app() {
    let w = World::new().await;
    let noor = &w.guest("Noor Khan", NOOR).await;
    let home = w.see(noor, "home").await;
    says(&home, &["Hello Noor", "No appointment yet"]);
    silent(&home, &["Your packages"]);
    says(&w.see(noor, "visits").await, &["No visits yet"]);

    // One branch: straight to its services, under the names of their categories.
    assert_eq!(route(&home, "Book an appointment"), "book");
    let services = w.see(noor, "book").await;
    says(
        &services,
        &["Hair colour", "Skin and facial", "30 min · from ₹500"],
    );
    let cut = format!("book/{}/{}", w.branch, w.cut);
    let to_cut = |a: &Value| a["route"] == cut.as_str();
    assert!(presses(&services, "Choose a time").iter().any(to_cut));

    // Then the day, the person and the time.
    let today = w.see(noor, &cut).await;
    let tomorrow = w.see(noor, &route(&today, &day_label(&day(1)))).await;
    press(&tomorrow, "09:00");
    let with_asha = w.see(noor, &route(&tomorrow, "Asha · ₹600")).await;
    assert!(presses(&with_asha, "09:00").is_empty(), "she starts at ten");
    let book = press(&with_asha, "10:00");
    let notes = [("book.notes", "Short, please")];
    let a = id(&ok(act(&w, noor, &book, &notes).await));
    let made = w.rec("appointments", &a).await;
    assert_eq!(
        (made.s("bookedBy"), made.s("status"), made.s("notes")),
        ("online", "booked", "Short, please")
    );
    assert_eq!((made.s("clientName"), made.s("phone")), ("Noor Khan", NOOR));
    assert_eq!(w.all("visits").await[0].s("staff"), w.asha);
    assert_eq!(w.notices("booked").await.len(), 1);
    let twice = act(&w, noor, &book, &notes).await;
    assert_eq!(twice.0, 409, "the hour is taken: {}", twice.1);

    let home = w.see(noor, "home").await;
    says(&home, &["Coming up", "Haircut", "Booked", ", 10:00"]);
    let here = route(&home, "Open");
    assert_eq!(here, format!("visit/{a}"));
    let visit = w.see(noor, &here).await;
    let facts = ["\"Main\"", "Haircut · Asha", "To pay at the salon", "₹600"];
    says(&visit, &facts);

    // Its own time does not stand in the way of moving it a little.
    let other = w.see(noor, &route(&visit, "Another time")).await;
    let other = w.see(noor, &route(&other, &day_label(&day(1)))).await;
    ok(act(&w, noor, &press(&other, "10:15"), &[]).await);
    let moved = w.rec("appointments", &a).await;
    assert_eq!(moved.s("startsAt"), format!("{}T10:15:00Z", day(1)));
    assert_eq!(w.notices("moved").await.len(), 1);

    let cancel = press(&w.see(noor, &here).await, "Cancel it");
    ok(act(&w, noor, &cancel, &[]).await);
    let gone = w.rec("appointments", &a).await;
    assert_eq!(
        (gone.s("status"), gone.s("cancelReason")),
        ("cancelled", "Cancelled in the app")
    );
    assert_eq!(act(&w, noor, &cancel, &[]).await.0, 409, "once is enough");
    assert_eq!(w.ask(noor, &format!("{here}/move")).await.0, 409);
    let visit = w.see(noor, &here).await;
    silent(&visit, &["Another time", "Cancel it", "Book again"]);
    says(&w.see(noor, "home").await, &["No appointment yet"]);
    says(&w.see(noor, "visits").await, &["Cancelled"]);

    // The next one is the same client's.
    ok(w.book_in_app(noor, &format!("{} 10:00", day(1))).await);
    assert_eq!(w.all("clients").await.len(), 2, "Ida and Noor");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_chooses_among_the_open_branches() {
    let w = World::new().await;
    let noor = &w.guest("Noor", NOOR).await;
    let lake =
        json!({ "name": "Lake", "address": "1 Lake Road", "opens": "09:00", "closes": "18:00" });
    let lake = w.add("branches", lake).await;
    let where_to = w.see(noor, "book").await;
    says(&where_to, &["Where?", "Main", "Lake", "1 Lake Road"]);
    let to = format!("book/{lake}");
    let here = |a: &Value| a["route"] == to.as_str();
    assert!(presses(&where_to, "Choose").iter().any(here));
    says(&w.see(noor, &to).await, &["Nothing to book here yet"]);

    // Only a senior works there, so nothing costs less than with her.
    let v = json!({ "name": "Cara", "branch": lake, "level": w.senior, "skills": ["hair"] });
    w.add("staff", v).await;
    let services = w.see(noor, &to).await;
    says(&services, &["Haircut", "from ₹600"]);
    silent(&services, &["Facial"]);

    let cut = format!("book/{}/{}", w.branch, w.cut);
    for wrong in [
        "nothing".to_owned(),
        "visit".to_owned(),
        "visit/none".to_owned(),
        "book/none".to_owned(),
        format!("book/none/{}", w.cut),
        format!("book/{}/none", w.branch),
        format!("{cut}/someday"),
        format!("{cut}/{}/anyone/more", day(1)),
    ] {
        assert_eq!(w.ask(noor, &wrong).await.0, 404, "{wrong}");
    }
    let yesterday = w.see(noor, &format!("{cut}/{}", day(-1))).await;
    says(&yesterday, &["No free time on this day"]);

    // Closed branches are not offered.
    w.set("branches", &lake, json!({ "active": false })).await;
    assert_eq!(w.ask(noor, &to).await.0, 404);
    says(&w.see(noor, "book").await, &["Haircut"]);
    w.set("branches", &w.branch, json!({ "active": false }))
        .await;
    says(&w.see(noor, "book").await, &["Not open yet"]);
    assert_eq!(w.ask(noor, &cut).await.0, 404);
    let closed = w.book_in_app(noor, &format!("{} 10:00", day(1))).await;
    assert_eq!(closed.0, 404);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn customers_change_only_their_own_coming_appointments() {
    let w = World::new().await;
    let at = |time: &str| format!("{} {time}", day(2));
    for key in ["", "short", new_key().as_str()] {
        assert_eq!(w.ask(key, "home").await.0, 401);
        assert_eq!(w.book_in_app(key, &at("10:00")).await.0, 401);
        for what in ["move", "cancel"] {
            let to = json!({ "startsAt": at("10:00") });
            let path = format!("appointments/x/{what}");
            assert_eq!(w.me(key, Method::POST, &path, to).await.0, 401);
        }
    }

    let noor = &w.guest("Noor", NOOR).await;
    let mut mine = vec![];
    for hour in 10..15 {
        let said = w.book_in_app(noor, &at(&format!("{hour}:00"))).await;
        mine.push(id(&ok(said)));
    }
    let sixth = w.book_in_app(noor, &at("15:00")).await;
    assert_eq!(sixth.0, 409, "{}", sixth.1);
    let a = &mine[0];
    let (shift, cancel) = (
        format!("appointments/{a}/move"),
        format!("appointments/{a}/cancel"),
    );
    let to = json!({ "startsAt": at("16:00") });

    // Someone else, with and without a record here, finds nothing of hers.
    for (name, phone) in [("Ida Moe", IDA), ("Omar", "+919000000002")] {
        let other = &w.guest(name, phone).await;
        for page in [format!("visit/{a}"), format!("visit/{a}/move")] {
            assert_eq!(w.ask(other, &page).await.0, 404);
        }
        let moved = w.me(other, Method::POST, &shift, to.clone()).await;
        assert_eq!(moved.0, 404);
        assert_eq!(w.me(other, Method::POST, &cancel, json!({})).await.0, 404);
        silent(&w.see(other, "visits").await, &["Haircut"]);
    }
    assert_eq!(w.rec("appointments", a).await.s("status"), "booked");

    // Past, arrived or done: only the salon changes it.
    let refuse = async |why: &str| {
        silent(&w.see(noor, &format!("visit/{a}")).await, &["Another time"]);
        let moved = w.me(noor, Method::POST, &shift, to.clone()).await;
        assert_eq!(moved.0, 409, "{why}");
        let gone = w.me(noor, Method::POST, &cancel, json!({})).await;
        assert_eq!(gone.0, 409, "{why}");
    };
    let label = day_label(&day(-1));
    let past = json!({ "startsAt": format!("{}T10:00:00Z", day(-1)), "endsAt": format!("{}T10:30:00Z", day(-1)) });
    w.set("appointments", a, past).await;
    refuse("past").await;
    silent(&w.see(noor, "home").await, &[&label]);
    says(&w.see(noor, "visits").await, &[&label]);
    w.set("appointments", a, json!({ "status": "arrived" }))
        .await;
    refuse("arrived").await;
    says(&w.see(noor, "home").await, &["Arrived"]);
    let path = format!("appointments/{a}/checkout");
    ok(w.post(HAND, &path, json!({})).await);
    refuse("done").await;
    let done = w.see(noor, &format!("visit/{a}")).await;
    assert_eq!(route(&done, "Book again"), "book");
    // Four are left ahead of her, so there is room again.
    ok(w.book_in_app(noor, &at("15:00")).await);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_sees_plans_and_moves_services_done_together() {
    let w = World::new().await;
    let pack = json!({ "name": "3 facials", "price": 1200, "sessions": 3, "category": "skin", "days": 30 });
    w.sell("packages", pack).await;
    let club = json!({ "name": "Club", "price": 999, "discountPercent": 10, "days": 30 });
    w.sell("memberships", club).await;
    let ida = &w.guest("Ida Moe", IDA).await;
    let until = day_label(&day(29));
    let home = w.see(ida, "home").await;
    let plans = [
        "Your packages and memberships",
        "\"3 facials\"",
        "3 of 3 sessions left",
        "\"Club\"",
        &format!("10 % off until {until}"),
    ];
    says(&home, &plans);

    // Two people work on her at once, until closing time: that stays so when it moves.
    let both = json!([{ "service": w.colour, "staff": w.asha }, { "service": w.facial, "staff": w.bela, "together": true }]);
    let at = format!("{} 10:00", day(1));
    let a = appointment(&ok(w
        .post(HAND, "appointments", w.booking(&at, both))
        .await));
    let page = format!("visit/{a}/move/{}", day(1));
    ok(act(&w, ida, &press(&w.see(ida, &page).await, "17:00"), &[]).await);
    let lines = diary::lines(&w.h.records, ORG, &a).await.unwrap();
    let five = format!("{}T17:00:00Z", day(1));
    assert!(lines.iter().all(|l| l.s("startsAt") == five));
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_team_app_runs_the_day() {
    let w = World::new().await;
    says(&w.team(ASHA, "home").await, &["Nothing planned"]);
    let hers = appointment(
        &w.walk_in(json!([{ "service": w.cut, "staff": w.asha }]))
            .await,
    );
    let his = appointment(
        &w.walk_in(json!([{ "service": w.facial, "staff": w.bela }]))
            .await,
    );

    // Asha sees her own work, the desk everybody's.
    let home = w.team(ASHA, "home").await;
    assert_eq!(home["title"], "Today");
    says(&home, &["Haircut", "Ida Moe", "Arrived"]);
    silent(&home, &["Facial"]);
    says(&w.team(HAND, "home").await, &["Haircut", "Facial"]);
    assert_eq!(route(&home, "Before"), format!("day/{}", day(-1)));
    assert_eq!(route(&home, "Open"), format!("visit/{hers}"));

    ok(act(&w, ASHA, &press(&home, "Start"), &[]).await);
    let visit = w.team(ASHA, &format!("visit/{hers}")).await;
    says(&visit, &["In service", "Haircut · Asha", "Paid with"]);
    assert_eq!(
        press(&visit, "Call +91 98765 43210")["url"],
        format!("tel:{IDA}")
    );
    assert_eq!(route(&visit, "Client"), format!("client/{}", w.client));
    let cash = [("visit.method", "cash")];
    ok(act(&w, ASHA, &press(&visit, "Got ₹600"), &cash).await);
    let paid = w.rec("appointments", &hers).await;
    assert_eq!((paid.s("status"), paid.s("payment")), ("done", "paid"));
    assert_eq!(w.all("payments").await[0].s("method"), "cash");
    let over = w.team(ASHA, &format!("visit/{hers}")).await;
    silent(&over, &["Got", "Did not come", "\"Cancel\""]);

    let visit = w.team(HAND, &format!("visit/{his}")).await;
    ok(act(&w, HAND, &press(&visit, "Did not come"), &[]).await);
    assert_eq!(w.rec("appointments", &his).await.s("status"), "no-show");

    // What was left open is paid later.
    let later = appointment(
        &w.walk_in(json!([{ "service": w.cut, "staff": w.bela }]))
            .await,
    );
    ok(
        w.post(HAND, &format!("appointments/{later}/checkout"), json!({}))
            .await,
    );
    let visit = w.team(HAND, &format!("visit/{later}")).await;
    says(&visit, &["Still to pay"]);
    let upi = [("visit.method", "upi")];
    ok(act(&w, HAND, &press(&visit, "Got ₹500"), &upi).await);
    assert_eq!(w.rec("appointments", &later).await.f("due"), 0.0);

    // A package pays for everything: there is nothing to take.
    let pack = json!({ "name": "Cuts", "price": 900, "sessions": 2, "service": w.cut, "days": 30 });
    w.sell("packages", pack).await;
    let free = appointment(
        &w.walk_in(json!([{ "service": w.cut, "staff": w.bela }]))
            .await,
    );
    let visit = w.team(HAND, &format!("visit/{free}")).await;
    silent(&visit, &["Paid with"]);
    ok(act(&w, HAND, &press(&visit, "Finish the visit"), &[]).await);
    assert_eq!(w.rec("appointments", &free).await.s("payment"), "package");

    // Tomorrow's is confirmed or cancelled; the bill and a missed visit wait for the day.
    let mut v = w.booking(
        &format!("{} 10:00", day(1)),
        json!([{ "service": w.cut, "staff": w.asha }]),
    );
    v["notes"] = json!("Brings her son");
    let next = appointment(&ok(w.post(HAND, "appointments", v).await));
    let tomorrow = w.team(ASHA, &format!("day/{}", day(1))).await;
    assert_eq!(tomorrow["title"], "Diary");
    says(&tomorrow, &["10:00 Ida Moe", &day_label(&day(1))]);
    ok(act(&w, ASHA, &press(&tomorrow, "Confirm"), &[]).await);
    let page = format!("visit/{next}");
    let visit = w.team(ASHA, &page).await;
    says(&visit, &["Confirmed", "Brings her son"]);
    silent(&visit, &["Finish", "Did not come"]);
    ok(act(&w, ASHA, &press(&visit, "The client is here"), &[]).await);
    let visit = w.team(ASHA, &page).await;
    ok(act(&w, ASHA, &press(&visit, "Cancel"), &[]).await);
    assert_eq!(w.rec("appointments", &next).await.s("status"), "cancelled");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_team_app_finds_clients() {
    let w = World::new().await;
    let care = json!({ "name": "Zoya", "phone": "+91 90000 00009", "allergies": "Ammonia", "preferences": "Quiet" });
    let zoya = w.add("clients", care).await;
    let amy = json!({ "name": "Amy", "phone": "+91 90000 00008" });
    w.add("clients", amy).await;
    let club = json!({ "name": "Club", "price": 0, "discountPercent": 10, "days": 30 });
    w.sell("memberships", club).await;
    let pack =
        json!({ "name": "Facials", "price": 900, "sessions": 2, "category": "skin", "days": 30 });
    w.sell("packages", pack).await;
    let a = appointment(&w.walk_in(json!([{ "service": w.cut }])).await);
    ok(
        w.post(HAND, &format!("appointments/{a}/checkout"), json!({}))
            .await,
    );

    let list = &w.team(ASHA, "clients").await["root"];
    assert_eq!(list["source"]["params"]["q"], "$signal:clients.q");
    let url = list["source"]["url"].as_str().unwrap();
    assert_eq!(url, format!("/api/o/{ORG}/salon/app/clients"));
    let find = async |q: &str| {
        let page = ok(w.get(ASHA, &format!("app/clients?{q}")).await);
        let items = page["items"].as_array().unwrap();
        let names: Vec<&str> = items.iter().map(|c| c["title"].as_str().unwrap()).collect();
        (names.join(", "), page)
    };
    let (names, page) = find("").await;
    assert_eq!(names, "Ida Moe, Amy, Zoya", "who came last comes first");
    assert_eq!(page["items"][0]["trailing"], "1 visit");
    for (q, found) in [
        ("q=zOY", "Zoya"),
        ("q=98765%2043210", "Ida Moe"),
        ("q=90000", "Amy, Zoya"),
        ("q=nobody", ""),
        ("page=2&pageSize=2", "Zoya"),
        ("page=18446744073709551615&pageSize=50", ""),
    ] {
        assert_eq!(find(q).await.0, found, "{q}");
    }

    let to = page["items"][2]["onClick"][0]["route"].as_str().unwrap();
    assert_eq!(to, format!("client/{zoya}"));
    let client = w.team(ASHA, to).await;
    says(&client, &["Zoya", "Allergies: Ammonia", "Quiet"]);
    silent(&client, &["Packages and memberships", "Appointments"]);
    let ida = w.team(ASHA, &format!("client/{}", w.client)).await;
    says(&ida, &["2 left", "10 % off", "Haircut"]);
    silent(&ida, &["Allergies", "Likes", "₹"]);

    for wrong in ["nothing", "visit/none", "client/none", "home/more"] {
        let said = w.get(ASHA, &format!("screens/{wrong}")).await;
        assert_eq!(said.0, 404, "{wrong}");
    }
    for path in ["screens/home", "app/clients"] {
        let path = format!("/api/o/{ORG}/salon/{path}");
        let key = w.guest("Ida Moe", IDA).await;
        let customer = [(HEADER, key.as_str())];
        let said =
            w.h.call_with(Method::GET, &path, None, None, &customer)
                .await;
        assert_eq!(said.0, 401, "a customer is not on the team");
        let stranger = sso("someone@else.test", false);
        let said = w.h.call(Method::GET, &path, None, Some(&stranger)).await;
        assert!(matches!(said.0.as_u16(), 403 | 404), "{}", said.0);
    }
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn everyone_sees_only_what_they_earned() {
    let w = World::new().await;
    let nobody = w.team(HAND, "earnings").await;
    says(&nobody, &["You are not on the team list"]);
    let none = w.team(ASHA, "earnings").await;
    says(&none, &["₹0"]);
    silent(&none, &["Last services", "Paid out"]);

    // Asha earns 10 % of 600 and half of the tip; Bela's facial is Bela's business.
    let both =
        json!([{ "service": w.cut, "staff": w.asha }, { "service": w.facial, "staff": w.bela }]);
    let a = appointment(&w.walk_in(both).await);
    let path = format!("appointments/{a}/checkout");
    ok(w.post(HAND, &path, json!({ "tip": 50 })).await);
    let mine = w.team(ASHA, "earnings").await;
    let line = format!("{} · Haircut", day_label(&day(0)));
    says(&mine, &["Last services", &line, "₹85"]);
    silent(&mine, &["Facial", "₹25", "Paid out"]);

    // A sheet shows once it is approved.
    let period = json!({ "from": day(0), "until": day(0) });
    let run = ok(w.post(BOSS, "commissions/run", period).await);
    silent(&w.team(ASHA, "earnings").await, &["Paid out"]);
    let sheets = run["items"].as_array().unwrap();
    let hers = sheets.iter().find(|s| s["values"]["name"] == "Asha");
    let sheet = id(hers.unwrap());
    let path = format!("commissions/{sheet}/approve");
    ok(w.post(BOSS, &path, json!({})).await);
    says(&w.team(ASHA, "earnings").await, &["Paid out", "on its way"]);
    w.set("commissions", &sheet, json!({ "status": "paid" }))
        .await;
    says(&w.team(ASHA, "earnings").await, &["· paid"]);
    w.h.drop().await;
}
