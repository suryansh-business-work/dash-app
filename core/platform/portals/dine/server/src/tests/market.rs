//! The food app with the restaurants of many businesses, and what DashApp earns there.

use super::*;

const STAFF: &str = "staff@dashapp.test";

impl World {
    /// As a DashApp platform admin, who works for no organization.
    async fn platform(&self, method: Method, path: &str, body: Option<Value>) -> Said {
        let path = format!("/api/o/{ORG}/dine/{path}");
        self.h
            .call(method, &path, body, Some(&sso(STAFF, true)))
            .await
    }

    /// Someone whose app has this name.
    async fn guest_of(&self, app: &str) -> String {
        let key = new_key();
        let v = json!({ "name": "Ida Moe", "customer": "c1", "phone": "+919876543210", "app": app, "status": "active", "until": stamp(now_ms() + 86_400_000), "keyHash": fingerprint(&key) });
        self.tell("customers.sign-ins.created", json!(null), v)
            .await;
        key
    }

    async fn takeaway(&self, key: &str) -> String {
        let n = json!({ "kind": "takeaway", "branch": self.place, "lines": self.pizzas() });
        let made = ok(self.public(Method::POST, "/orders", n, key).await);
        assert!(!made.to_string().contains("commission"), "{made}");
        id(&made)
    }

    /// Says yes, cooks, takes the money and hands it over.
    async fn finish(&self, order: &str) {
        ok(self
            .post(HAND, &format!("orders/{order}/accept"), json!({}))
            .await);
        for t in self.all("tickets").await {
            if t.s("order") == order {
                for _ in 0..2 {
                    ok(self
                        .post(HAND, &format!("tickets/{}/bump", t.id), json!({}))
                        .await);
                }
            }
        }
        let due = self.one("orders", order).await.f("due");
        let money = json!({ "amount": due, "method": "upi" });
        ok(self.post(HAND, &format!("orders/{order}/pay"), money).await);
        let over = json!({ "status": "completed" });
        ok(self
            .post(HAND, &format!("orders/{order}/status"), over)
            .await);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn guests_look_for_a_restaurant_near_them() {
    let w = World::new().await;
    let more = [
        (
            "Aroma",
            26.90,
            json!(["Indian", "Tandoor"]),
            "00:00",
            "00:00",
        ),
        (
            "Bistro",
            26.86,
            json!(["Italian", "Pizza"]),
            "00:00",
            "23:59",
        ),
        ("Dosa", 26.95, json!(["South Indian"]), "00:00", "23:59"),
    ];
    for (name, lat, cuisines, opens, closes) in more {
        w.make("branches", json!({
            "name": name, "city": "Lucknow", "opens": opens, "closes": closes, "takes": ["takeaway"], "listed": true,
            "lat": lat, "lng": 80.95, "cuisines": cuisines, "forTwo": 600,
        })).await;
    }
    let names = async |query: &str| -> Vec<String> {
        let path = format!("/api/public/dine-market{query}");
        let said = w.h.get(&path).await.1;
        let all = said["restaurants"].as_array().unwrap();
        all.iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect()
    };
    // The closed one last, the others by name or, from here, the nearest first; Casa says nothing of where it is.
    assert_eq!(names("").await, ["Bistro", "Casa", "Dosa", "Aroma"]);
    assert_eq!(
        names("?lat=26.94&lng=80.95").await,
        ["Dosa", "Bistro", "Casa", "Aroma"]
    );
    assert_eq!(names("?q=indian").await, ["Dosa", "Aroma"]);
    assert_eq!(names("?q=PIZZA&city=luck").await, ["Bistro"]);
    assert!(names("?city=Pune").await.is_empty());
    let one =
        w.h.get("/api/public/dine-market?q=bistro&lat=26.86&lng=80.96")
            .await
            .1["restaurants"][0]
            .clone();
    assert_eq!(
        (one["km"].as_f64(), one["forTwoText"].as_str()),
        (Some(1.0), Some("₹600"))
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dashapp_earns_on_marketplace_orders_only() {
    let w = World::new().await;
    // Nobody of the business sets the percent.
    let set = |percent: f64| Some(json!({ "percent": percent }));
    let own = w
        .call(BOSS, Method::PUT, "dine/market", set(1.0).unwrap())
        .await;
    assert_eq!(own.0, 403);
    assert_eq!(w.get("market").await["percent"], 0.0);
    let wrong = w.platform(Method::PUT, "market", set(101.0)).await;
    assert_eq!(field(&wrong, "percent"), "Use 0 to 100.");
    ok(w.platform(Method::PUT, "market", set(10.0)).await);
    assert_eq!(w.get("market").await["savedBy"], STAFF);

    let (here, own) = (
        w.guest_of(crate::market::APP).await,
        w.guest_of("Casa").await,
    );
    let first = w.takeaway(&here).await;
    // The order keeps the percent it was made with.
    ok(w.platform(Method::PUT, "market", set(50.0)).await);
    w.finish(&first).await;
    let o = w.one("orders", &first).await;
    assert_eq!(
        (o.yes("market"), o.f("commissionPercent"), o.f("commission")),
        (true, 10.0, 66.0)
    );
    let direct = w.takeaway(&own).await;
    w.finish(&direct).await;
    let gone = w.takeaway(&here).await;
    let why = json!({ "status": "cancelled", "reason": "Out of dough" });
    ok(w.post(HAND, &format!("orders/{gone}/status"), why).await);
    for other in [&direct, &gone] {
        let o = w.one("orders", other).await;
        assert!(o.values.f("commission") == 0.0, "{o:?}");
    }

    let seen = w
        .call(HAND, Method::GET, "dine/market/statement", json!({}))
        .await;
    assert_eq!(seen.0, 403, "only who runs the business");
    let mine = async |query: &str| {
        w.call(
            BOSS,
            Method::GET,
            &format!("dine/market/statement{query}"),
            json!({}),
        )
        .await
    };
    let now = ok(mine("").await);
    assert_eq!(
        (
            now["orders"].as_i64(),
            now["sales"].as_f64(),
            now["commission"].as_f64()
        ),
        (Some(1), Some(660.0), Some(66.0))
    );
    assert_eq!(now["month"], stamp(now_ms())[..7]);
    assert_eq!(now["rows"][0]["id"], first.as_str());
    assert_eq!(ok(mine("?month=2020-02").await)["orders"], 0);
    field(&mine("?month=2020-13").await, "month");

    // Money given back takes its part of the commission along.
    let back = json!({ "amount": 371.5, "method": "upi" });
    let total = o.f("total");
    ok(w.post(BOSS, &format!("orders/{first}/give-back"), back)
        .await);
    let left = ok(mine("").await)["commission"].as_f64().unwrap();
    assert!(
        (left - 66.0 * (1.0 - 371.5 / total)).abs() < 0.01,
        "{left} of {total}"
    );

    // DashApp sees every business, a business only itself.
    let refused = w
        .call(BOSS, Method::GET, "dine/market/totals", json!({}))
        .await;
    assert_eq!(refused.0, 403);
    let all = ok(w.platform(Method::GET, "market/totals", None).await);
    let all = all["organizations"].as_array().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(
        (all[0]["org"].as_str(), all[0]["commission"].as_f64()),
        (Some(ORG), Some(left))
    );
    w.h.drop().await;
}
