//! The two apps as people use them: a screen is read, a button of it is tapped, and what it asks for is sent.

use super::*;

/// A screen in somebody's hands, with what they typed and picked.
struct Page {
    screen: Value,
    route: String,
    state: serde_json::Map<String, Value>,
}

/// Everything in a screen that has this key and value.
fn all<'a>(v: &'a Value, key: &str, is: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| all(x, key, is, out)),
        Value::Object(o) => {
            if o.get(key).is_some_and(|x| x == is) {
                out.push(v);
            }
            o.values().for_each(|x| all(x, key, is, out));
        }
        _ => {}
    }
}

fn fill(v: &Value, state: &serde_json::Map<String, Value>) -> Value {
    match v {
        Value::String(s) => match s.strip_prefix("$signal:") {
            Some(name) => state
                .get(name)
                .unwrap_or_else(|| panic!("no signal {name}"))
                .clone(),
            None => v.clone(),
        },
        Value::Array(a) => a.iter().map(|x| fill(x, state)).collect(),
        Value::Object(o) => o.iter().map(|(k, x)| (k.clone(), fill(x, state))).collect(),
        _ => v.clone(),
    }
}

/// The action behind the question, when it asks first.
fn meant(actions: &Value) -> &Value {
    let first = &actions[0];
    if first["type"] == "confirm" {
        &first["then"][0]
    } else {
        first
    }
}

impl Page {
    fn says(&self, text: &str) -> bool {
        self.screen.to_string().contains(text)
    }

    fn set(&mut self, signal: &str, v: &str) {
        assert!(self.state.contains_key(signal), "no signal {signal}");
        self.state.insert(signal.into(), json!(v));
    }

    /// The first thing to tap with this label.
    fn button(&self, label: &str) -> &Value {
        let mut found = vec![];
        for key in ["label", "actionLabel"] {
            all(&self.screen, key, label, &mut found);
        }
        let found = found.into_iter().find(|b| b.get("onClick").is_some());
        meant(&found.unwrap_or_else(|| panic!("no {label} in {}", self.screen))["onClick"])
    }

    fn goes(&self, label: &str) -> String {
        self.button(label)["route"].as_str().unwrap().to_owned()
    }
}

impl World {
    /// Someone's request: a guest with their key, or one of the team.
    async fn ask(&self, who: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        if who.contains('@') {
            self.h
                .call(method, path, body, Some(&sso(who, false)))
                .await
        } else {
            self.h
                .call_with(method, path, body, None, &[(HEADER, who)])
                .await
        }
    }

    async fn look(&self, who: &str, route: &str) -> Said {
        let base = if who.contains('@') {
            format!("/api/o/{ORG}/dine/screens")
        } else {
            format!("/api/public/dine/{ORG}/me/screens")
        };
        self.ask(who, Method::GET, &format!("{base}/{route}"), json!({}))
            .await
    }

    async fn page(&self, who: &str, route: &str) -> Page {
        let screen = ok(self.look(who, route).await);
        let state = screen["state"].as_object().cloned().unwrap_or_default();
        Page {
            screen,
            route: route.to_owned(),
            state,
        }
    }

    async fn act(&self, who: &str, action: &Value, p: &Page) -> Said {
        assert_eq!(action["type"], "request", "{action}");
        let body = fill(&action["body"], &p.state);
        let method: Method = action["method"].as_str().unwrap().parse().unwrap();
        self.ask(who, method, action["url"].as_str().unwrap(), body)
            .await
    }

    /// Taps a button that must work; the page as it is drawn again.
    async fn tap(&self, who: &str, p: &Page, label: &str) -> Page {
        ok(self.act(who, p.button(label), p).await);
        self.page(who, &p.route).await
    }

    /// Orders what is chosen; the page of the order.
    async fn send(&self, who: &str, p: &Page, label: &str) -> Page {
        let made = ok(self.act(who, p.button(label), p).await);
        self.page(who, made["route"].as_str().unwrap()).await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_orders_in_the_app() {
    let w = World::new().await;
    let (ida, eve) = (&w.guest("c1").await, &w.guest("c2").await);
    for (who, route, status) in [
        ("nobody", "home", 401),
        (ida, "nothing", 404),
        (ida, "menu/x", 404),
        (ida, "order/x", 404),
    ] {
        assert_eq!(w.look(who, route).await.0, status, "{route}");
    }
    assert!(w.page(ida, "cart").await.says("Nothing chosen yet"));
    assert!(w.page(ida, "orders").await.says("No orders yet"));

    // One restaurant: its menu is the first page. A cola is added with a tap, a pizza has a size to choose.
    let home = w.page(ida, "home").await;
    assert!(home.says("Casa") && home.says("About 30 min") && home.says("Delivery ₹40"));
    let home = w.tap(ida, &home, "Add").await;
    assert!(home.says("Your order: 1 dish"));
    let mut pizza = w.page(ida, &home.goes("Choose")).await;
    assert_eq!(pizza.state["dish.choice0"], w.small.as_str());
    assert!(pizza.says("Large (+₹100)") && pizza.says("Olives (+₹30)"));
    pizza.set("dish.choice0", &w.large);
    pizza.set("dish.choice1", &w.olives);
    pizza.set("dish.quantity", "2");
    pizza.set("dish.note", "crisp");
    for _ in 0..2 {
        w.tap(ida, &pizza, "Add to the order").await;
    }

    // The same again is one line; the cart counts and changes it.
    let cart = w.page(ida, "cart").await;
    assert!(cart.says("Large, Olives · crisp") && cart.says("₹1,320"));
    let cart = w.tap(ida, &cart, "Take out").await;
    assert!(!cart.says("Cola"));
    let cart = w.tap(ida, &cart, "−").await;
    let cart = w.tap(ida, &cart, "+").await;
    let cart = w.tap(ida, &cart, "−").await;
    let mut cart = w.tap(ida, &cart, "−").await;
    assert!(cart.says("₹743"), "two pizzas, tax, packing and delivery");
    let empty = w.act(ida, cart.button("Order now"), &cart).await;
    assert_eq!(field(&empty, "address"), "Write where it goes.");
    cart.set("order.address", "1 Hill Road");
    let order = w.send(ida, &cart, "Order now").await;
    let id = order.route.strip_prefix("order/").unwrap().to_owned();
    let o = w.one("orders", &id).await;
    assert_eq!(
        (o.s("kind"), o.f("total"), o.yes("cashOnDelivery")),
        ("delivery", 743.0, true)
    );
    assert!(order.says("Have ₹743 ready for the rider."));
    assert!(w.page(ida, "cart").await.says("Nothing chosen yet"));
    assert_eq!(w.look(eve, &order.route).await.0, 404);
    let twice = w.act(ida, cart.button("Order now"), &cart).await;
    assert_eq!(twice.0, 409, "an empty cart orders nothing");

    // Taken back, then ordered again, to pick up.
    let order = w.tap(ida, &order, "Take the order back").await;
    assert!(order.says("The guest took it back"));
    ok(w.act(ida, order.button("Order this again"), &order).await);
    w.rules(json!({ "payOnline": true, "autoAccept": true }))
        .await;
    let cart = w.page(ida, "cart").await;
    assert_eq!(
        cart.state["order.address"], "1 Hill Road",
        "where the last one went"
    );
    let cart = w.tap(ida, &cart, "Takeaway").await;
    assert!(cart.says("₹703") && !cart.says("Where it goes") && cart.says("Now, online"));
    let order = w.send(ida, &cart, "Order now").await;
    assert!(order.says("Being made") && order.says("The payment page is being made."));
    let asked = w.h.told("dine.payment-requests.created").await;
    let source = json!(format!(
        "dine.payment-requests:{}",
        asked[0]["requestId"].as_str().unwrap()
    ));
    w.tell(
        "integrations.checkouts.updated",
        source,
        json!({ "status": "open", "url": "https://pay.test/1" }),
    )
    .await;
    let order = w.page(ida, &order.route).await;
    assert_eq!(order.button("Pay ₹703")["url"], "https://pay.test/1");
    let home = w.page(ida, "home").await;
    assert_eq!(
        home.goes("Open"),
        order.route,
        "what is being made is on the first page"
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_follows_rates_and_books() {
    let w = World::new().await;
    let ida = &w.guest("c1").await;
    w.rules(json!({ "autoAccept": true })).await;
    let new = json!({ "kind": "delivery", "branch": w.place, "address": "1 Hill Road", "cashOnDelivery": true, "lines": w.pizzas() });
    let o = id(&ok(w.public(Method::POST, "/orders", new, ida).await));
    let ticket = w.all("tickets").await[0].id.clone();
    for _ in 0..2 {
        ok(w.post(HAND, &format!("tickets/{ticket}/bump"), json!({}))
            .await);
    }
    let job = |status: &str, collected: f64| json!({ "portal": "dine", "record": o, "status": status, "riderName": "Ravi", "riderPhone": "+91 90000 00000", "trackUrl": "https://track.test/1", "collected": collected });
    w.tell("fleet.jobs.updated", json!(null), job("picked-up", 0.0))
        .await;
    let route = format!("order/{o}");
    let page = w.page(ida, &route).await;
    assert_eq!(page.button("Call the rider")["url"], "tel:+919000000000");
    assert_eq!(
        page.button("See where it is")["url"],
        "https://track.test/1"
    );
    w.tell("fleet.jobs.updated", json!(null), job("delivered", 743.0))
        .await;
    let mut page = w.page(ida, &route).await;
    page.set("rate.rating", "4");
    let page = w.tap(ida, &page, "Send").await;
    assert!(page.says("You gave it 4 of 5."));

    // A table for tomorrow: the free times, one tapped, and given back.
    let mut book = w.page(ida, "book").await;
    assert!(
        !book.says("book.branch\",\"label"),
        "there is one restaurant only"
    );
    book.set("book.day", &tomorrow());
    book.set("book.note", "window");
    let url = format!(
        "/api/public/dine/{ORG}/me/times?branch={}&day={}&guests=2&page=1&pageSize=48",
        w.place,
        tomorrow()
    );
    let free = ok(w.ask(ida, Method::GET, &url, json!({})).await);
    let row = free["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "20:00")
        .unwrap();
    ok(w.act(ida, meant(&row["onClick"]), &book).await);
    let kept = &w.all("reservations").await[0];
    assert_eq!(
        (kept.s("note"), kept.s("customer"), kept.f("guests")),
        ("window", "c1", 2.0)
    );
    let mine = w.page(ida, "orders").await;
    assert!(mine.says("Your tables") && mine.says("2 guests") && mine.says("Earlier"));
    let mine = w.tap(ida, &mine, "Cancel").await;
    assert!(!mine.says("Your tables"));

    // A second restaurant: the first page lists them, and dishes of both do not mix.
    let far = w.make("branches", json!({ "name": "Far", "opens": "00:00", "closes": "23:59", "takes": ["takeaway"], "cuisines": ["Thai"] })).await;
    let shut = w
        .make(
            "branches",
            json!({ "name": "Shut", "opens": "00:00", "closes": "00:00", "takes": ["dine-in"] }),
        )
        .await;
    let home = w.page(ida, "home").await;
    assert!(home.says("Restaurants") && home.says("Thai") && home.says("Closed"));
    assert!(
        w.page(ida, &format!("menu/{shut}"))
            .await
            .says("Closed now. It opens at 00:00.")
    );
    let casa = w.page(ida, &format!("menu/{}", w.place)).await;
    w.tap(ida, &casa, "Add").await;
    let other = w.page(ida, &format!("menu/{far}")).await;
    assert!(other.says("Start a new order?"));
    let mix = json!({ "branch": far, "kind": "takeaway", "dish": w.cola, "quantity": 1 });
    let mix = w
        .ask(
            ida,
            Method::POST,
            &format!("/api/public/dine/{ORG}/me/cart/lines"),
            mix,
        )
        .await;
    assert_eq!(mix.0, 409);
    w.tap(ida, &other, "Add").await;
    let cart = w.page(ida, "cart").await;
    assert!(cart.says("Far") && cart.says("At the restaurant"));

    // A dish that is out stays in the cart with the reason, and cannot be ordered.
    ok(w.post(
        HAND,
        &format!("menu/{}", w.cola),
        json!({ "available": false }),
    )
    .await);
    let cart = w.page(ida, "cart").await;
    assert!(cart.says("Cola is not served now.") && !cart.says("Order now"));
    let dish = w.page(ida, &format!("dish/{far}/{}", w.cola)).await;
    assert!(dish.says("This dish is not served now."));
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_team_serves_a_table_with_the_phone() {
    let w = World::new().await;
    assert_eq!(w.look("nobody@acme.test", "home").await.0, 403);
    for route in ["nothing", "order/x", "table/x", "take/x"] {
        assert_eq!(w.look(HAND, route).await.0, 404, "{route}");
    }
    assert!(w.page(HAND, "home").await.says("All quiet"));
    assert!(w.page(HAND, "kitchen").await.says("Nothing to make"));
    assert!(w.page(HAND, "cart").await.says("Nothing chosen yet"));
    assert!(!w.page(HAND, "tables").await.says("Other tables"));

    // Dishes for a table, sent to the kitchen, and more of them on the same order.
    let table = w.page(HAND, &format!("table/{}", w.two)).await;
    let take = w.page(HAND, &table.goes("Take an order")).await;
    let pizza = w.page(HAND, &take.goes("Choose")).await;
    w.tap(HAND, &pizza, "Add to the order").await;
    let take = w.page(HAND, &take.route).await;
    assert_eq!(take.goes("Chosen: 1 dish"), "cart");
    let elsewhere = w.page(HAND, &format!("take/{}", w.four)).await;
    assert!(elsewhere.says("Start a new order?") && !elsewhere.says("Chosen:"));
    let mut cart = w.page(HAND, "cart").await;
    assert!(cart.says("Order for T1"));
    cart.set("order.guestName", "Bo");
    let order = w.send(HAND, &cart, "Send to the kitchen").await;
    assert!(order.says("Being made") && order.says("Bo") && order.says("₹210"));
    let take = w.page(HAND, &order.goes("Add dishes")).await;
    w.tap(HAND, &take, "Add").await;
    let cart = w.page(HAND, "cart").await;
    assert!(cart.says("These dishes are added to D1001."));
    let order = w.send(HAND, &cart, "Send to the kitchen").await;
    // The cola goes off again; one dish is left, and that one stays.
    let mut off = vec![];
    all(&order.screen, "label", "Take off", &mut off);
    assert_eq!(off.len(), 2);
    ok(w.act(HAND, meant(&off[1]["onClick"]), &order).await);
    let order = w.page(HAND, &order.route).await;
    assert!(order.says("1 × Pizza") && !order.says("Cola") && !order.says("Take off"));
    assert_eq!(w.all("orders").await.len(), 1);
    assert!(!order.says("Discount"), "only owners and admins give one");

    // The kitchen, the guests' call, another table, and the money in two parts.
    let kitchen = w.page(HAND, "kitchen").await;
    let kitchen = w.tap(HAND, &kitchen, "Start").await;
    let kitchen = w.tap(HAND, &kitchen, "Ready").await;
    let kitchen = w.tap(HAND, &kitchen, "Back to the stove").await;
    w.tap(HAND, &kitchen, "Ready").await;
    let code = w.code(&w.two).await;
    ok(w.public(
        Method::POST,
        &format!("/table/{code}/call"),
        json!({ "what": "bill" }),
        "",
    )
    .await);
    let home = w.page(HAND, "home").await;
    assert!(home.says("T1 asks for the bill"));
    assert!(w.page(HAND, "tables").await.says("asks for the bill"));
    assert!(
        w.page(HAND, &table.route)
            .await
            .says("T1 asks for the bill")
    );
    assert!(!w.tap(HAND, &home, "Done").await.says("asks for the bill"));
    let order = w.tap(HAND, &order, "Served").await;
    let mut order = w.page(HAND, &order.route).await;
    order.set("move.table", &w.four);
    let mut order = w.tap(HAND, &order, "Move the guests").await;
    assert!(order.says("T2"));
    order.set("part.amount", "lots");
    let wrong = w.act(HAND, order.button("Receive this part"), &order).await;
    assert!(field(&wrong, "amount").starts_with("Use 0.01"));
    order.set("part.amount", "9.50");
    let order = w.tap(HAND, &order, "Receive this part").await;
    let order = w.tap(HAND, &order, "UPI").await;
    assert!(order.says("Completed") && !order.says("Cancel this order"));
    let table = w.page(HAND, &format!("table/{}", w.four)).await;
    assert!(table.says("To clean"));
    assert!(w.tap(HAND, &table, "Free").await.says("Busy"));
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_team_answers_guests_with_the_phone() {
    let w = World::new().await;
    let ida = &w.guest("c1").await;
    let new =
        json!({ "kind": "takeaway", "branch": w.place, "note": "ring twice", "lines": w.pizzas() });
    ok(w.public(Method::POST, "/orders", new.clone(), ida).await);
    ok(w.public(Method::POST, "/orders", new, ida).await);
    let home = w.page(BOSS, "home").await;
    assert!(home.says("New orders") && home.says("ring twice") && home.says("Ida Moe"));
    let home = w.tap(BOSS, &home, "Accept").await;
    let mut no = w.page(BOSS, &home.goes("Open")).await;
    assert!(no.says("Say no to this order"));
    ok(w.act(BOSS, no.button("Cash"), &no).await);
    no.set("stop.reason", "No oven");
    let no = w.tap(BOSS, &no, "Say no to this order").await;
    assert!(no.says("No oven") && no.says("Give ₹703 back"));
    assert!(!w.tap(BOSS, &no, "In cash").await.says("Give ₹703 back"));

    let made = w
        .all("orders")
        .await
        .into_iter()
        .find(|o| o.s("status") == "preparing")
        .unwrap();
    let mut order = w.page(BOSS, &format!("order/{}", made.id)).await;
    order.set("cut.amount", "60");
    let order = w.tap(BOSS, &order, "Give the discount").await;
    assert!(order.says("₹640"), "{}", order.screen);
    let kitchen = w.page(HAND, "kitchen").await;
    assert!(kitchen.says("Takeaway") && kitchen.says("ring twice"));
    let kitchen = w.tap(HAND, &kitchen, "Start").await;
    let kitchen = w.tap(HAND, &kitchen, "Ready").await;
    let order = w.tap(HAND, &order, "Card").await;
    assert!(w.tap(HAND, &order, "Picked up").await.says("Completed"));
    assert!(
        w.tap(HAND, &kitchen, "Handed over")
            .await
            .says("Nothing to make")
    );

    // An order at the counter, a dish that is out, and a booking by phone.
    let counter = w.page(HAND, "take/counter").await;
    w.tap(HAND, &counter, "Add").await;
    let cart = w.page(HAND, "cart").await;
    assert!(cart.says("Order for Takeaway"));
    assert!(
        w.send(HAND, &cart, "Send to the kitchen")
            .await
            .says("Ready")
    );
    let mut menu = w.page(HAND, "menu").await;
    menu = w.tap(HAND, &menu, "It is out").await;
    assert!(menu.says("\"Out\""));
    assert!(!w.tap(HAND, &menu, "It is back").await.says("\"Out\""));
    let mut book = w.page(HAND, "book").await;
    book.set("book.name", "Raj");
    let url = format!(
        "/api/o/{ORG}/dine/times?branch={}&day={}&guests=4",
        w.place,
        tomorrow()
    );
    let free = ok(w.ask(HAND, Method::GET, &url, json!({})).await);
    let first = meant(&free["items"][0]["onClick"]).clone();
    assert_eq!(
        field(&w.act(HAND, &first, &book).await, "phone"),
        "Enter a full phone number."
    );
    book.set("book.phone", "98765 43210");
    ok(w.act(HAND, &first, &book).await);
    let bookings = w.page(HAND, "bookings").await;
    assert!(bookings.says("Raj · 4 guests · T2") && !bookings.says("Did not come"));
    assert!(
        w.tap(HAND, &bookings, "They are here")
            .await
            .says("No bookings")
    );

    // Two restaurants: each of the team says where they work.
    let far = w
        .make("branches", json!({ "name": "Far", "takes": ["dine-in"] }))
        .await;
    let home = w.page(HAND, "home").await;
    assert!(home.says("Casa"));
    let places = w.page(HAND, &home.goes("Change")).await;
    ok(w.act(HAND, places.button("Far"), &places).await);
    assert!(w.page(HAND, "tables").await.says("No tables yet"));
    assert!(w.page(BOSS, "home").await.says("Casa"));
    let gone = w
        .ask(
            HAND,
            Method::POST,
            &format!("/api/o/{ORG}/dine/cart/lines/x"),
            json!({ "quantity": 1 }),
        )
        .await;
    assert_eq!(gone.0, 404);
    assert_eq!(w.one("branches", &far).await.s("name"), "Far");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dishes_and_restaurants_show_their_photos() {
    let w = World::new().await;
    let ida = &w.guest("c1").await;
    let db = &w.h.records.db;
    let mut photos = vec![];
    for name in ["soup.png", "house.png"] {
        let png = b"\x89PNG\r\n\x1a\n";
        let made = portal_engine::files::store(db, ORG, BOSS, name, "image/png", png).await;
        photos.push(made.unwrap());
    }
    let dish =
        json!({ "name": "Soup", "category": "mains", "price": 90, "photo": photos[0].json() });
    let soup = w.make("dishes", dish).await;
    let pictures = |p: &Page| -> Vec<(String, String)> {
        let mut found = vec![];
        all(&p.screen, "type", "image", &mut found);
        let of = |v: &Value, key: &str| v[key].as_str().unwrap().to_owned();
        found.iter().map(|n| (of(n, "url"), of(n, "alt"))).collect()
    };
    let shown = |n: usize, name: &str| {
        let url = format!("/api/public/dine/{ORG}/photo/{}", photos[n].id);
        (url, name.to_owned())
    };

    // Only the dish that has a photo shows one, and anybody who gets the screen can open it.
    let home = w.page(ida, "home").await;
    assert_eq!(pictures(&home), [shown(0, "Soup")]);
    let photo = w.ask(ida, Method::GET, &shown(0, "").0, json!({})).await;
    assert_eq!(photo.0, 200);
    let page = w.page(ida, &format!("dish/{}/{soup}", w.place)).await;
    assert_eq!(pictures(&page), [shown(0, "Soup")]);

    // The team picks from a short list; the page of the dish has the photo.
    let take = w.page(HAND, "take/counter").await;
    assert!(take.says("Soup") && pictures(&take).is_empty());
    let page = w.page(HAND, &format!("take/counter/{soup}")).await;
    assert_eq!(pictures(&page), [shown(0, "Soup")]);

    // A restaurant shows its photo in the list and above its menu.
    let house = json!({ "name": "Villa", "opens": "00:00", "closes": "23:59", "takes": ["takeaway"], "photo": photos[1].json() });
    let villa = w.make("branches", house).await;
    let home = w.page(ida, "home").await;
    assert_eq!(pictures(&home), [shown(1, "Villa")]);
    let menu = w.page(ida, &format!("menu/{villa}")).await;
    assert_eq!(pictures(&menu), [shown(1, "Villa"), shown(0, "Soup")]);
    w.h.drop().await;
}
