//! Sellers: who may open what, the application, the review, product requests, places and postal codes, a seller's own
//! orders, removals, the seller's own courier and the commission offers.

use super::tools::Tools;
use super::*;

const SOFIA: &str = "sofia@acme.com";

fn application(name: &str) -> Value {
    json!({
        "name": name,
        "profile": { "legalName": "Zed Ceramics Ltd", "taxId": "TX-1", "website": "https://zed.example", "about": "We make plates and mugs by hand." },
        "address": { "name": "Zed", "phone": "+91 98765 43210", "line1": "5 Kiln Road", "line2": "", "city": "Pune", "region": "MH", "postalCode": "411001", "country": "India" },
        "papers": [{ "kind": "Tax certificate", "number": "A-123", "note": "" }],
        "step": 4,
    })
}

fn request(name: &str, sku: &str, price: i64) -> Value {
    json!({ "input": { "values": { "name": name }, "variants": [{ "sku": sku, "price": price, "stock": 10 }] } })
}

impl World {
    /// A member of the organization with the Ecomm portal: their cookie.
    async fn join(&self, email: &str) -> String {
        self.h
            .send(member_event(ORG, email, "member", &["ecomm"], 1))
            .await;
        sso(email, false)
    }

    async fn owner_does(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.call(&self.owner, method, path, body).await
    }

    async fn owner_ok(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.owner_does(method, path, body).await;
        assert_eq!(s, OK, "{path}: {v}");
        v
    }

    /// A seller that applied and was approved: their cookie and their id.
    pub(super) async fn seller(&self, email: &str, name: &str) -> (String, String) {
        let cookie = self.join(email).await;
        let added = self
            .owner_ok(
                Method::POST,
                "/vendors",
                Some(json!({ "name": name, "email": email })),
            )
            .await;
        let id = added["id"].as_str().unwrap().to_owned();
        let (s, v) = self
            .call(
                &cookie,
                Method::PUT,
                "/seller/application",
                Some(application(name)),
            )
            .await;
        assert_eq!(s, OK, "{v}");
        let sent = json!({ "accept": true, "version": 1 });
        let (s, v) = self
            .call(
                &cookie,
                Method::POST,
                "/seller/application/submit",
                Some(sent),
            )
            .await;
        assert_eq!((s, v["status"].clone()), (OK, json!("pending")), "{v}");
        let ok = json!({ "decision": "approve", "commission": 10 });
        let v = self
            .owner_ok(Method::POST, &format!("/vendors/{id}/review"), Some(ok))
            .await;
        assert_eq!(v["status"], json!("approved"));
        (cookie, id)
    }

    /// A product of a seller, approved and on sale: its id.
    pub(super) async fn listed(&self, cookie: &str, name: &str, sku: &str, price: i64) -> String {
        let (s, v) = self
            .call(
                cookie,
                Method::POST,
                "/seller/listings",
                Some(request(name, sku, price)),
            )
            .await;
        assert_eq!(s, OK, "{v}");
        let path = format!("/listings/{}/review", v["id"].as_str().unwrap());
        let v = self
            .owner_ok(
                Method::POST,
                &path,
                Some(json!({ "decision": "approve", "publish": true })),
            )
            .await;
        v["product"].as_str().unwrap().to_owned()
    }
}

pub(super) fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

#[tokio::test]
async fn only_a_member_becomes_a_seller_and_sees_only_the_seller_pages() {
    let w = shop().await;
    let new = json!({ "name": "Zed Ceramics", "email": SOFIA });
    let (s, v) = w
        .owner_does(Method::POST, "/vendors", Some(new.clone()))
        .await;
    assert_eq!(s, INVALID, "{v}");
    assert!(v["fields"]["email"].as_str().unwrap().contains("Invite"));
    let cookie = w.join(SOFIA).await;
    let (s, v) = w
        .owner_does(
            Method::POST,
            "/vendors",
            Some(json!({ "name": " ", "email": "no" })),
        )
        .await;
    assert_eq!(
        (
            s,
            v["fields"]["name"].is_string(),
            v["fields"]["email"].is_string()
        ),
        (INVALID, true, true)
    );
    let (s, v) = w
        .owner_does(
            Method::POST,
            "/vendors",
            Some(json!({ "name": "Zed", "email": "olga@acme.com" })),
        )
        .await;
    assert_eq!(s, INVALID, "{v}");
    assert!(
        v["fields"]["email"]
            .as_str()
            .unwrap()
            .contains("Owners and admins")
    );
    assert_eq!(w.post("/vendors", new.clone()).await.0, FORBIDDEN);
    let (s, v) = w
        .owner_does(
            Method::POST,
            "/vendors",
            Some(json!({ "name": "Zed", "email": SOFIA, "commission": 12.345 })),
        )
        .await;
    assert_eq!(s, INVALID, "{v}");
    let v = w
        .owner_ok(
            Method::POST,
            "/vendors",
            Some(json!({ "name": "Zed Ceramics", "email": SOFIA, "commission": 12.5 })),
        )
        .await;
    assert_eq!(
        (
            v["status"].clone(),
            v["commission"].clone(),
            v["users"].clone()
        ),
        (json!("draft"), json!(12.5), json!([SOFIA]))
    );
    let (s, v) = w.owner_does(Method::POST, "/vendors", Some(new)).await;
    assert_eq!(s, INVALID, "{v}");
    // The seller opens the seller pages and nothing else of the portal.
    let (s, mine) = w.call(&cookie, Method::GET, "/seller", None).await;
    assert_eq!((s, mine["name"].clone()), (OK, json!("Zed Ceramics")));
    assert!(mine["rules"]["agreement"].as_str().unwrap().len() > 20);
    assert!(mine.get("staffNote").is_none());
    for path in ["/orders", "/vendors", "/settings", "/dashboard"] {
        let (s, v) = w.call(&cookie, Method::GET, path, None).await;
        assert_eq!(s, FORBIDDEN, "{path}: {v}");
    }
    let engine = format!("/api/o/{ORG}/m/orders");
    let (s, _) = w.h.call(Method::GET, &engine, None, Some(&cookie)).await;
    assert_eq!(s, FORBIDDEN);
    // Staff and strangers do not open the seller pages.
    assert_eq!(
        w.call(&w.member, Method::GET, "/seller", None).await.0,
        FORBIDDEN
    );
    assert_eq!(
        w.call(&w.other, Method::GET, "/seller", None).await.0,
        FORBIDDEN
    );
    assert_eq!(
        w.call(&w.other, Method::GET, "/vendors", None).await.0,
        FORBIDDEN
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_application_needs_everything_and_the_terms() {
    let w = shop().await;
    let cookie = w.join(SOFIA).await;
    w.owner_ok(
        Method::POST,
        "/vendors",
        Some(json!({ "name": "Zed Ceramics", "email": SOFIA })),
    )
    .await;
    w.owner_ok(
        Method::PUT,
        "/vendors/rules",
        Some(json!({ "agreement": "We sell fair.", "papersNeeded": 1, "noticeDays": 3 })),
    )
    .await;
    let agree = |version: i64| Some(json!({ "accept": true, "version": version }));
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/application/submit",
            agree(2),
        )
        .await;
    assert_eq!(s, INVALID, "{v}");
    for field in ["profile.about", "address.line1", "papers"] {
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let (s, v) = w
        .call(
            &cookie,
            Method::PUT,
            "/seller/application",
            Some(application("Zed Ceramics")),
        )
        .await;
    assert_eq!((s, v["step"].clone()), (OK, json!(4)), "{v}");
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/application/submit",
            Some(json!({ "accept": false, "version": 2 })),
        )
        .await;
    assert_eq!((s, v["fields"]["accept"].is_string()), (INVALID, true));
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/application/submit",
            agree(1),
        )
        .await;
    assert_eq!(s, CONFLICT, "{v}");
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/application/submit",
            agree(2),
        )
        .await;
    assert_eq!(
        (s, v["status"].clone(), v["consent"]["version"].clone()),
        (OK, json!("pending"), json!(2)),
        "{v}"
    );
    // Nothing changes while the shop looks at it, and nothing can be listed yet.
    let (s, _) = w
        .call(
            &cookie,
            Method::PUT,
            "/seller/application",
            Some(application("Zed Ceramics")),
        )
        .await;
    assert_eq!(s, CONFLICT);
    assert_eq!(
        w.call(
            &cookie,
            Method::POST,
            "/seller/listings",
            Some(request("Mug", "M", 5))
        )
        .await
        .0,
        CONFLICT
    );
    assert_eq!(
        w.call(&cookie, Method::GET, "/seller/dashboard", None)
            .await
            .0,
        CONFLICT
    );
    let id = w.owner_ok(Method::GET, "/vendors", None).await["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/vendors/{id}/review");
    let (s, v) = w
        .owner_does(Method::POST, &path, Some(json!({ "decision": "changes" })))
        .await;
    assert_eq!((s, v["fields"]["note"].is_string()), (INVALID, true));
    let v = w
        .owner_ok(
            Method::POST,
            &path,
            Some(json!({ "decision": "changes", "note": "Add a clearer photo." })),
        )
        .await;
    assert_eq!(
        (v["status"].clone(), v["note"].clone()),
        (json!("changes"), json!("Add a clearer photo."))
    );
    let (s, v) = w
        .owner_does(Method::POST, &path, Some(json!({ "decision": "approve" })))
        .await;
    assert_eq!(s, CONFLICT, "{v}");
    // The seller changes it and sends it again.
    w.call(
        &cookie,
        Method::PUT,
        "/seller/application",
        Some(application("Zed Ceramics")),
    )
    .await;
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/application/submit",
            agree(2),
        )
        .await;
    assert_eq!(
        (s, v["status"].clone(), v["note"].clone()),
        (OK, json!("pending"), json!("")),
        "{v}"
    );
    let v = w
        .owner_ok(
            Method::POST,
            &path,
            Some(json!({ "decision": "reject", "note": "Not for us." })),
        )
        .await;
    assert_eq!(v["status"], json!("rejected"));
    assert_eq!(
        w.call(
            &cookie,
            Method::PUT,
            "/seller/application",
            Some(application("Zed"))
        )
        .await
        .0,
        CONFLICT
    );
    // The emails to the seller were queued.
    let mails = w.list("notices").await;
    let subjects: Vec<&str> = mails.iter().filter_map(|m| m["subject"].as_str()).collect();
    assert!(
        subjects.contains(&"Your application was not accepted"),
        "{subjects:?}"
    );
    assert!(w.events("ecomm.notices.created").await >= 3);
    w.h.drop().await;
}

#[tokio::test]
async fn product_requests_are_looked_at_before_anything_is_sold() {
    let w = shop().await;
    let (cookie, vendor) = w.seller(SOFIA, "Zed Ceramics").await;
    let (s, v) = w.call(&cookie, Method::POST, "/seller/listings", Some(json!({ "input": { "values": { "name": "Mug", "featured": true }, "variants": [{ "sku": "M", "price": 5 }] } }))).await;
    assert_eq!(
        (s, v["fields"]["values.featured"].is_string()),
        (INVALID, true),
        "{v}"
    );
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/listings",
            Some(json!({ "input": { "values": { "name": "Mug" } } })),
        )
        .await;
    assert_eq!(
        (s, v["fields"]["variants"].is_string()),
        (INVALID, true),
        "{v}"
    );
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/listings",
            Some(request("Mug", "ZM", 5)),
        )
        .await;
    assert_eq!(
        (s, v["status"].clone(), v["kind"].clone()),
        (OK, json!("pending"), json!("new")),
        "{v}"
    );
    let first = v["id"].as_str().unwrap().to_owned();
    assert!(w.list("products").await.is_empty());
    // Staff see it and ask for changes; the seller sends it again.
    let queue = w
        .owner_ok(Method::GET, "/listings?status=pending", None)
        .await;
    assert_eq!(
        (
            queue["total"].clone(),
            queue["items"][0]["vendorName"].clone()
        ),
        (json!(1), json!("Zed Ceramics"))
    );
    let path = format!("/listings/{first}/review");
    let v = w
        .owner_ok(
            Method::POST,
            &path,
            Some(json!({ "decision": "changes", "note": "Add a longer name." })),
        )
        .await;
    assert_eq!(v["status"], json!("changes"));
    let again = request("Hand made mug", "ZM", 6);
    let (s, v) = w
        .call(
            &cookie,
            Method::PUT,
            &format!("/seller/listings/{first}"),
            Some(again),
        )
        .await;
    assert_eq!(
        (s, v["status"].clone(), v["title"].clone()),
        (OK, json!("pending"), json!("Hand made mug")),
        "{v}"
    );
    let (s, v) = w.post(&path, json!({ "decision": "approve" })).await;
    assert_eq!(s, FORBIDDEN, "{v}");
    let v = w
        .owner_ok(
            Method::POST,
            &path,
            Some(json!({ "decision": "approve", "publish": true, "commission": 7.5 })),
        )
        .await;
    let product = v["product"].as_str().unwrap().to_owned();
    assert_eq!(v["status"], json!("approved"));
    let on = w.values("products", &product).await;
    assert_eq!(
        (on["status"].clone(), on["name"].clone()),
        (json!("active"), json!("Hand made mug"))
    );
    let (s, _) = w
        .owner_does(Method::POST, &path, Some(json!({ "decision": "approve" })))
        .await;
    assert_eq!(s, CONFLICT);
    // The seller sees their product and asks for a change; another seller cannot.
    let mine = w
        .call(&cookie, Method::GET, "/seller/products", None)
        .await
        .1;
    assert_eq!(
        (mine["total"].clone(), mine["items"][0]["name"].clone()),
        (json!(1), json!("Hand made mug"))
    );
    let (s, p) = w
        .call(
            &cookie,
            Method::GET,
            &format!("/seller/products/{product}"),
            None,
        )
        .await;
    assert_eq!(
        (s, p["variants"][0]["sku"].clone()),
        (OK, json!("ZM")),
        "{p}"
    );
    let variant = p["variants"][0]["id"].clone();
    let change = json!({ "product": product, "input": { "values": { "name": "Hand made mug (large)" }, "variants": [{ "id": variant, "sku": "ZM", "price": 8, "stock": 10 }] } });
    let (s, c) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/listings",
            Some(change.clone()),
        )
        .await;
    assert_eq!((s, c["kind"].clone()), (OK, json!("change")), "{c}");
    assert_eq!(
        w.call(
            &cookie,
            Method::POST,
            "/seller/listings",
            Some(change.clone())
        )
        .await
        .0,
        CONFLICT
    );
    let (other, _) = w.seller("tom@acme.com", "Tom Tools").await;
    assert_eq!(
        w.call(&other, Method::POST, "/seller/listings", Some(change))
            .await
            .0,
        NOT_FOUND
    );
    assert_eq!(
        w.call(
            &other,
            Method::GET,
            &format!("/seller/products/{product}"),
            None
        )
        .await
        .0,
        NOT_FOUND
    );
    assert_eq!(
        w.call(
            &other,
            Method::GET,
            &format!("/seller/listings/{}", c["id"].as_str().unwrap()),
            None
        )
        .await
        .0,
        NOT_FOUND
    );
    let seen = w
        .owner_ok(
            Method::GET,
            &format!("/listings/{}", c["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(
        seen["current"]["record"]["values"]["name"],
        json!("Hand made mug")
    );
    let path = format!("/listings/{}/review", c["id"].as_str().unwrap());
    w.owner_ok(Method::POST, &path, Some(json!({ "decision": "approve" })))
        .await;
    let now = w.values("products", &product).await;
    assert_eq!(
        (now["name"].clone(), num(&now["price"])),
        (json!("Hand made mug (large)"), 8.0)
    );
    // A request can be taken back while it waits.
    let (_, r) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/listings",
            Some(request("Plate", "ZP", 9)),
        )
        .await;
    let id = r["id"].as_str().unwrap();
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            &format!("/seller/listings/{id}/withdraw"),
            None,
        )
        .await;
    assert_eq!((s, v["status"].clone()), (OK, json!("withdrawn")));
    assert_eq!(
        w.call(
            &cookie,
            Method::POST,
            &format!("/seller/listings/{id}/withdraw"),
            None
        )
        .await
        .0,
        CONFLICT
    );
    let all = w
        .call(&cookie, Method::GET, "/seller/listings", None)
        .await
        .1;
    assert!(
        all["counts"]["withdrawn"] == json!(1) && all["total"] == json!(3),
        "{all}"
    );
    let _ = vendor;
    w.h.drop().await;
}

#[tokio::test]
async fn a_suspended_seller_is_off_the_shop_page_until_reinstated() {
    let w = shop().await;
    let (cookie, vendor) = w.seller(SOFIA, "Zed Ceramics").await;
    let mug = w.listed(&cookie, "Mug", "ZM", 5).await;
    let path = format!("/vendors/{vendor}/review");
    let (s, v) = w
        .owner_does(
            Method::POST,
            &path,
            Some(json!({ "decision": "suspend", "note": "Complaints." })),
        )
        .await;
    assert_eq!((s, v["status"].clone()), (OK, json!("suspended")), "{v}");
    assert_eq!(w.values("products", &mug).await["status"], json!("draft"));
    let (s, _) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/listings",
            Some(request("Plate", "ZP", 9)),
        )
        .await;
    assert_eq!(s, CONFLICT);
    w.owner_ok(
        Method::POST,
        &path,
        Some(json!({ "decision": "reinstate", "note": "Fixed." })),
    )
    .await;
    assert_eq!(w.values("products", &mug).await["status"], json!("active"));
    // The shop can hide a seller without suspending them.
    let v = w
        .owner_ok(
            Method::PUT,
            &format!("/vendors/{vendor}"),
            Some(json!({ "visible": false, "commission": 20, "staffNote": "Slow." })),
        )
        .await;
    assert_eq!(
        (
            v["visible"].clone(),
            v["commission"].clone(),
            v["staffNote"].clone()
        ),
        (json!(false), json!(20.0), json!("Slow."))
    );
    assert_eq!(w.values("products", &mug).await["status"], json!("draft"));
    w.owner_ok(
        Method::PUT,
        &format!("/vendors/{vendor}"),
        Some(json!({ "visible": true })),
    )
    .await;
    assert_eq!(w.values("products", &mug).await["status"], json!("active"));
    let (s, v) = w
        .owner_does(
            Method::PUT,
            &format!("/vendors/{vendor}"),
            Some(json!({ "commission": 101 })),
        )
        .await;
    assert_eq!((s, v["fields"]["commission"].is_string()), (INVALID, true));
    let (s, _) = w.owner_does(Method::GET, "/vendors/nobody", None).await;
    assert_eq!(s, NOT_FOUND);
    let list = w
        .owner_ok(Method::GET, "/vendors?status=approved&q=zed", None)
        .await;
    assert_eq!(
        (
            list["total"].clone(),
            list["items"][0]["products"].clone(),
            list["counts"]["approved"].clone()
        ),
        (json!(1), json!(1), json!(1))
    );
    assert_eq!(
        w.owner_does(Method::GET, "/vendors?status=odd", None)
            .await
            .0,
        INVALID
    );
    w.h.drop().await;
}

#[tokio::test]
async fn places_become_warehouses_and_their_postal_codes_count_at_the_checkout() {
    let w = shop().await;
    let (cookie, vendor) = w.seller(SOFIA, "Zed Ceramics").await;
    let place = json!({ "name": "Kiln yard", "email": "yard@zed.example", "pincodes": ["411 001", "411002", "411001"],
        "address": { "name": "Zed", "phone": "+91 98765 43210", "line1": "5 Kiln Road", "city": "Pune", "region": "MH", "postalCode": "411001", "country": "India" } });
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/places",
            Some(json!({ "name": "x" })),
        )
        .await;
    assert_eq!(s, INVALID, "{v}");
    let (s, v) = w
        .call(&cookie, Method::POST, "/seller/places", Some(place.clone()))
        .await;
    assert_eq!(
        (
            s,
            v["items"][0]["pincodes"].clone(),
            v["items"][0]["status"].clone()
        ),
        (OK, json!(["411001", "411002"]), json!("pending")),
        "{v}"
    );
    let id = v["items"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        w.call(&cookie, Method::POST, "/seller/places", Some(place.clone()))
            .await
            .0,
        INVALID
    );
    assert!(
        w.owner_ok(Method::GET, "/warehouses", None).await["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let queue = w
        .owner_ok(Method::GET, "/seller-places?status=pending", None)
        .await;
    assert_eq!(
        (
            queue["items"][0]["vendorName"].clone(),
            queue["items"][0]["codes"].clone()
        ),
        (json!("Zed Ceramics"), json!(2))
    );
    let path = format!("/seller-places/{id}/review");
    let (s, _) = w
        .owner_does(Method::POST, &path, Some(json!({ "decision": "reject" })))
        .await;
    assert_eq!(s, INVALID);
    w.owner_ok(Method::POST, &path, Some(json!({ "decision": "approve" })))
        .await;
    let houses = w.owner_ok(Method::GET, "/warehouses", None).await;
    assert_eq!(
        houses["items"][0]["name"],
        json!("Zed Ceramics - Kiln yard")
    );
    let (s, _) = w
        .owner_does(Method::POST, &path, Some(json!({ "decision": "approve" })))
        .await;
    assert_eq!(s, CONFLICT);
    // A product asked for now lies there by itself.
    let mug = w.listed(&cookie, "Mug", "ZM", 5).await;
    assert_eq!(
        w.get(&format!("/products/{mug}")).await["warehouseName"],
        json!("Zed Ceramics - Kiln yard")
    );
    let to = |code: &str| {
        json!({ "name": "Asha", "email": "a@example.com", "phone": "+91 98765 43210", "payOnDelivery": true,
        "delivery": { "line1": "1 Park Street", "city": "Pune", "region": "MH", "postalCode": code, "country": "India" }, "lines": [{ "variant": "ZM", "quantity": 1 }] })
    };
    let (s, v) = w.post("/orders", to("560001")).await;
    assert_eq!(s, INVALID, "{v}");
    assert_eq!(
        v["fields"]["delivery.postalCode"],
        json!("Zed Ceramics does not deliver to this address.")
    );
    assert_eq!(w.post("/orders/quote", to("560001")).await.0, INVALID);
    assert_eq!(w.post("/orders", to("411 002")).await.0, OK);
    // A change waits for the shop, and the old codes hold until then.
    let mut more = place.clone();
    more["pincodes"] = json!(["560001"]);
    let (s, v) = w
        .call(
            &cookie,
            Method::PUT,
            &format!("/seller/places/{id}"),
            Some(more),
        )
        .await;
    assert_eq!(
        (
            s,
            v["items"][0]["status"].clone(),
            v["items"][0]["approvedBefore"].clone()
        ),
        (OK, json!("pending"), json!(true)),
        "{v}"
    );
    assert_eq!(w.post("/orders", to("560001")).await.0, INVALID);
    w.owner_ok(Method::POST, &path, Some(json!({ "decision": "approve" })))
        .await;
    assert_eq!(w.post("/orders", to("560001")).await.0, OK);
    assert_eq!(
        w.get("/warehouses").await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // A place with products cannot go; another seller cannot touch it.
    let (other, _) = w.seller("tom@acme.com", "Tom Tools").await;
    assert_eq!(
        w.call(
            &other,
            Method::DELETE,
            &format!("/seller/places/{id}"),
            None
        )
        .await
        .0,
        NOT_FOUND
    );
    assert_eq!(
        w.call(
            &other,
            Method::PUT,
            &format!("/seller/places/{id}"),
            Some(place)
        )
        .await
        .0,
        NOT_FOUND
    );
    assert_eq!(
        w.call(
            &cookie,
            Method::DELETE,
            &format!("/seller/places/{id}"),
            None
        )
        .await
        .0,
        CONFLICT
    );
    let _ = vendor;
    w.h.drop().await;
}

#[tokio::test]
async fn a_seller_sees_and_ships_only_their_own_orders() {
    let w = shop().await;
    let (cookie, vendor) = w.seller(SOFIA, "Zed Ceramics").await;
    let (tom, _) = w.seller("tom@acme.com", "Tom Tools").await;
    let mug = w.listed(&cookie, "Mug", "ZM", 100).await;
    w.listed(&tom, "Hammer", "TH", 50).await;
    w.product("House lamp", "LAMP", "30", 5).await;
    // Zed's product has a commission of its own.
    let listed = w.owner_ok(Method::GET, "/listings", None).await;
    assert_eq!(listed["total"], json!(2));
    let paid = w.order(&[("ZM", 2), ("TH", 1), ("LAMP", 1)], true).await;
    let unpaid = w.order(&[("ZM", 1)], false).await;
    let theirs = w.call(&cookie, Method::GET, "/seller/orders", None).await.1;
    assert_eq!(theirs["total"], json!(2), "{theirs}");
    let row = theirs["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == json!(id_of(&paid)))
        .unwrap()
        .clone();
    assert_eq!(row["lines"].as_array().unwrap().len(), 1);
    assert_eq!(
        (
            row["lines"][0]["sku"].clone(),
            num(&row["total"]),
            num(&row["commission"]),
            num(&row["payout"])
        ),
        (json!("ZM"), 200.0, 20.0, 180.0)
    );
    assert_eq!(
        (row["canShip"].clone(), row["customer"].clone()),
        (json!(true), json!("Asha Rao")),
        "{row}"
    );
    assert!(row.get("email").is_none() && row["delivery"].get("email").is_none());
    let tom_orders = w.call(&tom, Method::GET, "/seller/orders", None).await.1;
    assert_eq!(tom_orders["total"], json!(1));
    // Nothing of another seller's order can be seen or shipped.
    let path = format!("/seller/orders/{}", id_of(&paid));
    let (s, v) = w.call(&tom, Method::GET, &path, None).await;
    assert_eq!((s, v["lines"][0]["sku"].clone()), (OK, json!("TH")));
    assert_eq!(
        w.call(
            &tom,
            Method::GET,
            &format!("/seller/orders/{}", id_of(&unpaid)),
            None
        )
        .await
        .0,
        NOT_FOUND
    );
    assert_eq!(
        w.call(
            &tom,
            Method::POST,
            &format!("/seller/orders/{}/ship", id_of(&unpaid)),
            Some(json!({ "status": "packed" }))
        )
        .await
        .0,
        NOT_FOUND
    );
    // An order nobody paid cannot be shipped.
    let ship = format!("/seller/orders/{}/ship", id_of(&unpaid));
    assert_eq!(
        w.call(
            &cookie,
            Method::POST,
            &ship,
            Some(json!({ "status": "packed" }))
        )
        .await
        .0,
        CONFLICT
    );
    // Packed, then shipped with the parcel's number.
    let ship = format!("{path}/ship");
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            &ship,
            Some(json!({ "status": "odd" })),
        )
        .await;
    assert_eq!((s, v["fields"]["status"].is_string()), (INVALID, true));
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            &ship,
            Some(json!({ "status": "packed" })),
        )
        .await;
    assert_eq!(
        (s, v["fulfil"]["status"].clone()),
        (OK, json!("packed")),
        "{v}"
    );
    assert_eq!(
        w.call(
            &cookie,
            Method::POST,
            &ship,
            Some(json!({ "status": "packed" }))
        )
        .await
        .0,
        CONFLICT
    );
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            &ship,
            Some(json!({ "status": "shipped" })),
        )
        .await;
    assert_eq!(
        (
            s,
            v["fields"]["courier"].is_string(),
            v["fields"]["tracking"].is_string()
        ),
        (INVALID, true, true)
    );
    let go = json!({ "status": "shipped", "courier": "Blue Dart", "tracking": "AWB123" });
    let (s, v) = w.call(&cookie, Method::POST, &ship, Some(go.clone())).await;
    assert_eq!(
        (s, v["fulfil"]["tracking"].clone(), v["canShip"].clone()),
        (OK, json!("AWB123"), json!(false)),
        "{v}"
    );
    assert_eq!(
        w.call(&cookie, Method::POST, &ship, Some(go)).await.0,
        CONFLICT
    );
    assert_eq!(
        w.call(&cookie, Method::GET, "/seller/orders?status=ship", None)
            .await
            .1["total"],
        json!(0)
    );
    assert_eq!(
        w.call(&cookie, Method::GET, "/seller/orders?status=shipped", None)
            .await
            .1["total"],
        json!(1)
    );
    assert_eq!(
        w.call(&tom, Method::GET, "/seller/orders?status=ship", None)
            .await
            .1["total"],
        json!(1)
    );
    assert_eq!(
        w.call(&cookie, Method::GET, "/seller/orders?status=odd", None)
            .await
            .0,
        INVALID
    );
    let order = w.get(&format!("/orders/{}", id_of(&paid))).await;
    let notes: Vec<&str> = order["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["note"].as_str())
        .collect();
    assert!(
        notes
            .iter()
            .any(|t| t.contains("Zed Ceramics shipped their part (Blue Dart AWB123)")),
        "{notes:?}"
    );
    // Staff see the seller's orders with the email, and what the seller sold.
    let staff = w.get(&format!("/vendors/{vendor}/orders")).await;
    assert!(staff["items"][0]["email"].as_str().is_some());
    let seen = w.get(&format!("/vendors/{vendor}")).await;
    assert_eq!(
        (
            seen["figures"]["orders"].clone(),
            seen["figures"]["units"].clone()
        ),
        (json!(2), json!(3))
    );
    let dash = w
        .call(&cookie, Method::GET, "/seller/dashboard", None)
        .await
        .1;
    assert_eq!(
        (
            num(&dash["all"]["sales"]),
            num(&dash["all"]["commission"]),
            dash["products"].clone()
        ),
        (300.0, 30.0, json!(1))
    );
    assert_eq!(
        (
            dash["month"]["orders"].clone(),
            dash["top"][0]["name"].clone(),
            dash["toShip"].clone()
        ),
        (json!(2), json!("Mug"), json!(0))
    );
    // A cancelled order is no sale.
    let cancel = format!("/orders/{}/cancel", id_of(&unpaid));
    w.done(&cancel, json!({})).await;
    let after = w.get(&format!("/vendors/{vendor}")).await;
    assert_eq!(after["figures"]["units"], json!(2));
    let _ = mug;
    w.h.drop().await;
}

#[tokio::test]
async fn a_seller_hears_about_their_orders() {
    let w = shop().await;
    let (cookie, _) = w.seller(SOFIA, "Zed Ceramics").await;
    let (tom, _) = w.seller("tom@acme.com", "Tom Tools").await;
    w.listed(&cookie, "Mug", "ZM", 100).await;
    w.listed(&tom, "Hammer", "TH", 50).await;
    w.settings(json!({ "shippingOn": true, "parcelWeight": 400, "pickupName": "Main", "pickupPostcode": "411001" }))
        .await;
    let before = w.letters("seller", SOFIA).await.len();
    let toms = w.letters("seller", "tom@acme.com").await.len();
    let new = async || w.letters("seller", SOFIA).await.split_off(before);
    // An order nobody paid is nothing to send yet.
    let o = w.order(&[("ZM", 2), ("TH", 1)], false).await;
    assert!(new().await.is_empty());
    let id = id_of(&o);
    w.done(
        &format!("/orders/{id}/payments"),
        json!({ "method": "card" }),
    )
    .await;
    let told = new().await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("2 x Mug") && !told[0].contains("Hammer"));
    assert!(!told[0].contains("Asha"), "nothing about the buyer");
    w.done(&format!("/orders/{id}/cancel"), json!({})).await;
    let told = new().await;
    assert!(
        told.len() == 2 && told[1].contains("do not send"),
        "{told:?}"
    );

    let (id, number) = w.to_send_of("ZM").await;
    w.booked(&id, "AWB1").await;
    for status in ["failed-delivery", "returning", "returned"] {
        w.news(&number, status, "AWB1").await;
    }
    let told = new().await;
    assert_eq!(told.len(), 6, "{told:?}");
    assert!(told[5].contains("Came back to the shop"), "{told:?}");
    assert_eq!(w.letters("seller", "tom@acme.com").await.len(), toms + 2);
    w.h.drop().await;
}

#[tokio::test]
async fn offers_lower_the_commission_for_the_days_they_hold() {
    let w = shop().await;
    let (cookie, vendor) = w.seller(SOFIA, "Zed Ceramics").await;
    let (tom, tom_id) = w.seller("tom@acme.com", "Tom Tools").await;
    w.listed(&cookie, "Mug", "ZM", 100).await;
    w.listed(&tom, "Hammer", "TH", 100).await;
    let bad =
        json!({ "name": "Launch", "commission": 5, "all": false, "vendors": [], "active": true });
    let (s, v) = w.owner_does(Method::POST, "/offers", Some(bad)).await;
    assert_eq!((s, v["fields"]["vendors"].is_string()), (INVALID, true));
    let (s, v) = w.owner_does(Method::POST, "/offers", Some(json!({ "name": "Launch", "commission": 5, "all": false, "vendors": ["nobody"], "active": true }))).await;
    assert_eq!((s, v["fields"]["vendors"].is_string()), (INVALID, true));
    let (s, v) = w.owner_does(Method::POST, "/offers", Some(json!({ "name": "Launch", "commission": 5, "from": "2026-13-01", "all": true, "active": true }))).await;
    assert_eq!((s, v["fields"]["from"].is_string()), (INVALID, true));
    let (s, v) = w.owner_does(Method::POST, "/offers", Some(json!({ "name": "Launch", "commission": 5, "from": "2026-03-02", "until": "2026-03-01", "all": true, "active": true }))).await;
    assert_eq!((s, v["fields"]["until"].is_string()), (INVALID, true));
    assert_eq!(
        w.post(
            "/offers",
            json!({ "name": "Launch", "commission": 5, "all": true, "active": true })
        )
        .await
        .0,
        FORBIDDEN
    );
    let offer = json!({ "name": "Launch", "commission": 5, "all": false, "vendors": [vendor], "active": true });
    let made = w
        .owner_ok(Method::POST, "/offers", Some(offer.clone()))
        .await;
    let id = made["items"][0]["id"].as_str().unwrap().to_owned();
    w.order(&[("ZM", 1), ("TH", 1)], true).await;
    let zed = w.get(&format!("/vendors/{vendor}")).await;
    let tom_now = w.get(&format!("/vendors/{tom_id}")).await;
    assert_eq!(
        (
            num(&zed["figures"]["commission"]),
            num(&tom_now["figures"]["commission"])
        ),
        (5.0, 10.0)
    );
    // An offer that is over, or turned off, counts for nothing; a higher one never raises the commission.
    let mut over = offer.clone();
    over["until"] = json!("2020-01-01");
    w.owner_ok(Method::PUT, &format!("/offers/{id}"), Some(over))
        .await;
    assert_eq!(
        num(&w.get(&format!("/vendors/{vendor}")).await["figures"]["commission"]),
        10.0
    );
    let mut high = json!({ "name": "Dear", "commission": 40, "all": true, "active": true });
    w.owner_ok(Method::POST, "/offers", Some(high.clone()))
        .await;
    assert_eq!(
        num(&w.get(&format!("/vendors/{vendor}")).await["figures"]["commission"]),
        10.0
    );
    high["commission"] = json!(2);
    high["active"] = json!(false);
    let list = w.owner_ok(Method::POST, "/offers", Some(high)).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 3);
    assert_eq!(
        num(&w.get(&format!("/vendors/{vendor}")).await["figures"]["commission"]),
        10.0
    );
    assert_eq!(
        w.owner_does(Method::PUT, "/offers/nobody", Some(offer))
            .await
            .0,
        NOT_FOUND
    );
    assert_eq!(
        w.owner_does(Method::DELETE, "/offers/nobody", None).await.0,
        NOT_FOUND
    );
    let left = w
        .owner_ok(Method::DELETE, &format!("/offers/{id}"), None)
        .await;
    assert_eq!(left["items"].as_array().unwrap().len(), 2);
    assert_eq!(w.get("/offers").await["items"].as_array().unwrap().len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn a_removal_waits_for_its_notice_and_for_open_orders() {
    let w = shop().await;
    let (cookie, vendor) = w.seller(SOFIA, "Zed Ceramics").await;
    let mug = w.listed(&cookie, "Mug", "ZM", 100).await;
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/removals",
            Some(json!({ "product": mug, "reason": " " })),
        )
        .await;
    assert_eq!((s, v["fields"]["reason"].is_string()), (INVALID, true));
    assert_eq!(
        w.call(
            &cookie,
            Method::POST,
            "/seller/removals",
            Some(json!({ "product": "nobody", "reason": "Gone" }))
        )
        .await
        .0,
        NOT_FOUND
    );
    let order = w.order(&[("ZM", 1)], true).await;
    let (s, r) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/removals",
            Some(json!({ "product": mug, "reason": "Not made any more" })),
        )
        .await;
    assert_eq!(
        (
            s,
            r["status"].clone(),
            r["openOrders"].clone(),
            r["title"].clone()
        ),
        (OK, json!("requested"), json!(1), json!("Mug")),
        "{r}"
    );
    assert_eq!(
        w.call(
            &cookie,
            Method::POST,
            "/seller/removals",
            Some(json!({ "product": mug, "reason": "Again" }))
        )
        .await
        .0,
        CONFLICT
    );
    let id = r["id"].as_str().unwrap().to_owned();
    let path = format!("/removals/{id}/review");
    assert_eq!(
        w.post(&path, json!({ "decision": "approve" })).await.0,
        FORBIDDEN
    );
    assert_eq!(
        w.owner_does(Method::POST, &path, Some(json!({ "decision": "reject" })))
            .await
            .0,
        INVALID
    );
    assert_eq!(
        w.owner_does(
            Method::POST,
            &path,
            Some(json!({ "decision": "approve", "days": 400 }))
        )
        .await
        .0,
        INVALID
    );
    let v = w
        .owner_ok(
            Method::POST,
            &path,
            Some(json!({ "decision": "approve", "days": 0 })),
        )
        .await;
    assert_eq!(
        (v["status"].clone(), v["noticeDays"].clone()),
        (json!("notice"), json!(0))
    );
    assert_eq!(
        w.owner_does(Method::POST, &path, Some(json!({ "decision": "approve" })))
            .await
            .0,
        CONFLICT
    );
    // The day is here, but an open order holds it back.
    crate::vendors::removal::sweep(w.h.records.clone())
        .await
        .unwrap();
    let held = w.get("/removals?status=notice").await;
    assert_eq!(
        (
            held["items"][0]["blocked"].clone(),
            held["counts"]["notice"].clone()
        ),
        (json!(1), json!(1))
    );
    assert_eq!(w.values("products", &mug).await["name"], json!("Mug"));
    let step = format!("/orders/{}/status", id_of(&order));
    w.done(&step, json!({ "status": "delivered" })).await;
    crate::vendors::removal::sweep(w.h.records.clone())
        .await
        .unwrap();
    let done = w.get("/removals?status=done").await;
    assert_eq!(done["total"], json!(1));
    let gone = w.h.records.get(ORG, "products", &mug).await.unwrap();
    assert!(gone.is_none_or(|p| p.deleted_at.is_some()));
    assert_eq!(
        w.call(&cookie, Method::GET, "/seller/products", None)
            .await
            .1["total"],
        json!(0)
    );
    // Asking again for the whole seller, then taking it back; and a no.
    let (_, r) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/removals",
            Some(json!({ "reason": "We stop" })),
        )
        .await;
    let id = r["id"].as_str().unwrap().to_owned();
    assert_eq!(r["kind"], json!("seller"));
    let c = w
        .call(
            &cookie,
            Method::POST,
            &format!("/seller/removals/{id}/cancel"),
            None,
        )
        .await;
    assert_eq!((c.0, c.1["status"].clone()), (OK, json!("cancelled")));
    assert_eq!(
        w.call(
            &cookie,
            Method::POST,
            &format!("/seller/removals/{id}/cancel"),
            None
        )
        .await
        .0,
        CONFLICT
    );
    let v = w
        .owner_ok(
            Method::POST,
            "/removals",
            Some(json!({ "vendor": vendor, "reason": "Shop decision" })),
        )
        .await;
    let id = v["id"].as_str().unwrap().to_owned();
    let v = w
        .owner_ok(
            Method::POST,
            &format!("/removals/{id}/review"),
            Some(json!({ "decision": "reject", "note": "Stay." })),
        )
        .await;
    assert_eq!(
        (v["status"].clone(), v["note"].clone()),
        (json!("rejected"), json!("Stay."))
    );
    let v = w
        .owner_ok(
            Method::POST,
            "/removals",
            Some(json!({ "vendor": vendor, "reason": "Shop decision" })),
        )
        .await;
    let id = v["id"].as_str().unwrap().to_owned();
    w.owner_ok(
        Method::POST,
        &format!("/removals/{id}/review"),
        Some(json!({ "decision": "approve", "days": 0 })),
    )
    .await;
    crate::vendors::removal::sweep(w.h.records.clone())
        .await
        .unwrap();
    let gone = w.get(&format!("/vendors/{vendor}")).await;
    assert_eq!(
        (
            gone["status"].clone(),
            gone["users"].clone(),
            gone["visible"].clone()
        ),
        (json!("removed"), json!([]), json!(false))
    );
    // The seller can no longer open anything; their login is free for another use.
    assert_eq!(
        w.call(&cookie, Method::GET, "/seller", None).await.0,
        FORBIDDEN
    );
    assert_eq!(w.call(&cookie, Method::GET, "/vendors", None).await.0, OK);
    w.h.drop().await;
}

#[tokio::test]
async fn a_seller_can_use_their_own_courier_once_the_shop_agrees() {
    let w = shop().await;
    let (cookie, vendor) = w.seller(SOFIA, "Zed Ceramics").await;
    w.listed(&cookie, "Mug", "ZM", 100).await;
    let order = w.order(&[("ZM", 1)], true).await;
    let own = json!({ "mode": "own", "name": "Local Express", "trackingUrl": "https://track.example/?n={awb}", "note": "Connection: local-express" });
    let (s, v) = w
        .call(
            &cookie,
            Method::PUT,
            "/seller/connect/courier",
            Some(json!({ "mode": "own", "name": "X", "trackingUrl": "http://x/{awb}" })),
        )
        .await;
    assert_eq!((s, v["fields"]["trackingUrl"].is_string()), (INVALID, true));
    assert_eq!(
        w.call(
            &cookie,
            Method::PUT,
            "/seller/connect/courier",
            Some(json!({ "mode": "own" }))
        )
        .await
        .0,
        INVALID
    );
    assert_eq!(
        w.call(
            &cookie,
            Method::PUT,
            "/seller/connect/drone",
            Some(own.clone())
        )
        .await
        .0,
        INVALID
    );
    let (s, v) = w
        .call(&cookie, Method::PUT, "/seller/connect/courier", Some(own))
        .await;
    assert_eq!(
        (s, v["connect"]["courier"]["status"].clone()),
        (OK, json!("review")),
        "{v}"
    );
    let ship = format!("/seller/orders/{}/ship", id_of(&order));
    // Not approved yet: the courier has to be named.
    let (s, _) = w
        .call(
            &cookie,
            Method::POST,
            &ship,
            Some(json!({ "status": "shipped", "tracking": "N1" })),
        )
        .await;
    assert_eq!(s, INVALID);
    let ask = format!("/vendors/{vendor}/connect/courier");
    assert_eq!(
        w.owner_does(Method::PUT, &ask, Some(json!({ "decision": "reject" })))
            .await
            .0,
        INVALID
    );
    let v = w
        .owner_ok(
            Method::PUT,
            &ask,
            Some(json!({ "decision": "reject", "note": "Unknown." })),
        )
        .await;
    assert_eq!(
        (
            v["connect"]["courier"]["status"].clone(),
            v["connect"]["courier"]["answer"].clone()
        ),
        (json!("rejected"), json!("Unknown."))
    );
    assert_eq!(
        w.owner_does(Method::PUT, &ask, Some(json!({ "decision": "approve" })))
            .await
            .0,
        CONFLICT
    );
    let own = json!({ "mode": "own", "name": "Local Express", "trackingUrl": "https://track.example/?n={awb}" });
    w.call(&cookie, Method::PUT, "/seller/connect/courier", Some(own))
        .await;
    w.owner_ok(Method::PUT, &ask, Some(json!({ "decision": "approve" })))
        .await;
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            &ship,
            Some(json!({ "status": "shipped", "tracking": "N1" })),
        )
        .await;
    assert_eq!(
        (
            s,
            v["fulfil"]["courier"].clone(),
            v["fulfil"]["url"].clone()
        ),
        (
            OK,
            json!("Local Express"),
            json!("https://track.example/?n=N1")
        ),
        "{v}"
    );
    let v = w
        .owner_ok(
            Method::PUT,
            &ask,
            Some(json!({ "decision": "disconnect", "note": "Changed." })),
        )
        .await;
    assert_eq!(
        (
            v["connect"]["courier"]["status"].clone(),
            v["connect"]["courier"]["mode"].clone()
        ),
        (json!("disconnected"), json!("shop"))
    );
    // The seller can ask again, or say that the shop's way is theirs.
    let (s, v) = w
        .call(
            &cookie,
            Method::PUT,
            "/seller/connect/gateway",
            Some(json!({ "mode": "shop" })),
        )
        .await;
    assert_eq!(
        (s, v["connect"]["gateway"]["status"].clone()),
        (OK, json!("none"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn store_managers_do_what_admins_do_in_the_shop_and_only_admins_choose_them() {
    let w = shop().await;
    let cookie = w.join(SOFIA).await;
    let by = |who: &str, method: Method, path: &str, body: Option<Value>| {
        let (who, path) = (who.to_owned(), path.to_owned());
        let w = &w;
        async move { w.call(&who, method, &path, body).await }
    };
    let delete = || json!({ "name": "Mug" });
    let _ = delete;
    // A plain member does not give money or change the shop.
    assert_eq!(
        by(
            &cookie,
            Method::PUT,
            "/settings",
            Some(json!({ "tagline": "Hi" }))
        )
        .await
        .0,
        FORBIDDEN
    );
    assert_eq!(by(&cookie, Method::GET, "/team", None).await.0, FORBIDDEN);
    let (s, v) = by(&w.owner, Method::GET, "/team", None).await;
    let mina = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["email"] == json!("mina@acme.com"))
        .cloned();
    assert_eq!(
        (s, mina.unwrap()["storeManager"].clone()),
        (OK, json!(false)),
        "{v}"
    );
    let on = Some(json!({ "manager": true }));
    assert_eq!(
        by(&w.member, Method::PUT, "/team/sofia@acme.com", on.clone())
            .await
            .0,
        FORBIDDEN
    );
    assert_eq!(
        by(&w.owner, Method::PUT, "/team/olga@acme.com", on.clone())
            .await
            .0,
        INVALID
    );
    assert_eq!(
        by(&w.owner, Method::PUT, "/team/nobody@acme.com", on.clone())
            .await
            .0,
        NOT_FOUND
    );
    assert_eq!(
        by(
            &w.owner,
            Method::PUT,
            "/team/sofia@acme.com",
            Some(json!({ "manager": "yes" }))
        )
        .await
        .0,
        BAD
    );
    let (s, v) = by(&w.owner, Method::PUT, "/team/sofia@acme.com", on).await;
    assert_eq!(s, OK, "{v}");
    let sofia = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["email"] == json!(SOFIA))
        .cloned()
        .unwrap();
    assert_eq!(sofia["storeManager"], json!(true));
    // A store manager changes the shop, adds a seller and chooses nobody.
    let (s, v) = by(
        &cookie,
        Method::PUT,
        "/settings",
        Some(json!({ "tagline": "Hi" })),
    )
    .await;
    assert_eq!((s, v["tagline"].clone()), (OK, json!("Hi")), "{v}");
    let added = json!({ "name": "Zed", "email": "tom@acme.com" });
    w.join("tom@acme.com").await;
    assert_eq!(
        by(&cookie, Method::POST, "/vendors", Some(added)).await.0,
        OK
    );
    assert_eq!(by(&cookie, Method::GET, "/team", None).await.0, FORBIDDEN);
    assert_eq!(
        by(
            &cookie,
            Method::PUT,
            "/team/mina@acme.com",
            Some(json!({ "manager": true }))
        )
        .await
        .0,
        FORBIDDEN
    );
    // A seller cannot be one, and taking the role away works.
    let (s, v) = by(
        &w.owner,
        Method::PUT,
        "/team/tom@acme.com",
        Some(json!({ "manager": true })),
    )
    .await;
    assert_eq!((s, v["fields"]["email"].is_string()), (INVALID, true));
    let (s, v) = by(&w.owner, Method::GET, "/team?q=tom", None).await;
    assert_eq!(
        (s, v["items"][0]["seller"].clone()),
        (OK, json!("Zed")),
        "{v}"
    );
    by(
        &w.owner,
        Method::PUT,
        "/team/sofia@acme.com",
        Some(json!({ "manager": false })),
    )
    .await;
    assert_eq!(
        by(
            &cookie,
            Method::PUT,
            "/settings",
            Some(json!({ "tagline": "Hi" }))
        )
        .await
        .0,
        FORBIDDEN
    );
    w.h.drop().await;
}

#[tokio::test]
async fn tools_run_the_sellers() {
    let w = shop().await;
    let mut t = Tools(w.h.mcp().await);
    w.join(SOFIA).await;
    let e = t
        .tried(
            "add_seller",
            json!({ "name": "Zed Ceramics", "email": SOFIA }),
            json!({}),
        )
        .await
        .unwrap_err();
    assert!(e.contains("reason"), "{e}");
    let added = t
        .write(
            "add_seller",
            json!({ "name": "Zed Ceramics", "email": SOFIA, "commission": 8 }),
        )
        .await;
    let id = added["id"].as_str().unwrap().to_owned();
    assert_eq!(added["commission"], json!(8.0));
    let cookie = sso(SOFIA, false);
    w.call(
        &cookie,
        Method::PUT,
        "/seller/application",
        Some(application("Zed Ceramics")),
    )
    .await;
    w.call(
        &cookie,
        Method::POST,
        "/seller/application/submit",
        Some(json!({ "accept": true, "version": 1 })),
    )
    .await;
    let pending = t.read("list_sellers", json!({ "status": "pending" })).await;
    assert_eq!(
        (
            pending["total"].clone(),
            pending["counts"]["pending"].clone()
        ),
        (json!(1), json!(1))
    );
    let seller = t.read("get_seller", json!({ "id": id })).await;
    assert_eq!(seller["consent"]["version"], json!(1));
    let rules = t.read("get_seller_rules", json!({})).await;
    assert_eq!(rules["noticeDays"], json!(7));
    let e = t
        .tried(
            "review_seller",
            json!({ "id": id, "decision": "approve" }),
            json!({ "reason": "A test" }),
        )
        .await
        .unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    let v = t
        .confirmed("review_seller", json!({ "id": id, "decision": "approve" }))
        .await;
    assert_eq!(v["status"], json!("approved"));
    let v = t
        .confirmed("change_seller", json!({ "id": id, "commission": 9.5 }))
        .await;
    assert_eq!(v["commission"], json!(9.5));
    let v = t
        .confirmed(
            "set_seller_rules",
            json!({ "agreement": "Be fair.", "papersNeeded": 0, "noticeDays": 2 }),
        )
        .await;
    assert_eq!(v["version"], json!(2));
    let (s, ask) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/listings",
            Some(request("Mug", "ZM", 5)),
        )
        .await;
    assert_eq!(s, OK, "{ask}");
    let asked = t
        .read("list_product_requests", json!({ "status": "pending" }))
        .await;
    assert_eq!(asked["total"], json!(1));
    let rid = ask["id"].as_str().unwrap();
    let one = t.read("get_product_request", json!({ "id": rid })).await;
    assert_eq!(one["title"], json!("Mug"));
    let v = t
        .confirmed(
            "review_product_request",
            json!({ "id": rid, "decision": "approve", "publish": true }),
        )
        .await;
    assert_eq!(v["status"], json!("approved"));
    let place = json!({ "name": "Yard", "address": { "name": "Zed", "phone": "98765 43210", "line1": "5 Kiln Road", "city": "Pune", "region": "MH", "postalCode": "411001", "country": "India" } });
    let (s, _) = w
        .call(&cookie, Method::POST, "/seller/places", Some(place))
        .await;
    assert_eq!(s, OK);
    let places = t
        .read("list_seller_places", json!({ "status": "pending" }))
        .await;
    let pid = places["items"][0]["id"].as_str().unwrap().to_owned();
    let v = t
        .confirmed(
            "review_seller_place",
            json!({ "id": pid, "decision": "approve" }),
        )
        .await;
    assert_eq!(v["counts"]["approved"], json!(1));
    w.order(&[("ZM", 1)], true).await;
    let orders = t.read("list_seller_orders", json!({ "id": id })).await;
    assert_eq!(orders["total"], json!(1));
    let made = t
        .confirmed(
            "save_commission_offer",
            json!({ "offer": { "name": "Launch", "commission": 3, "all": true, "active": true } }),
        )
        .await;
    assert_eq!(
        t.read("list_commission_offers", json!({})).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let oid = made["items"][0]["id"].as_str().unwrap();
    t.confirmed("delete_commission_offer", json!({ "id": oid }))
        .await;
    let r = t
        .confirmed(
            "start_seller_removal",
            json!({ "vendor": id, "why": "Shop decision" }),
        )
        .await;
    let rid = r["id"].as_str().unwrap().to_owned();
    assert_eq!(
        t.read("list_seller_removals", json!({ "status": "requested" }))
            .await["total"],
        json!(1)
    );
    assert_eq!(
        t.read("get_seller_removal", json!({ "id": rid })).await["openOrders"],
        json!(1)
    );
    let v = t
        .confirmed(
            "review_seller_removal",
            json!({ "id": rid, "decision": "approve", "days": 5 }),
        )
        .await;
    assert_eq!(v["status"], json!("notice"));
    let v = t
        .confirmed("cancel_seller_removal", json!({ "id": rid }))
        .await;
    assert_eq!(v["status"], json!("cancelled"));
    w.call(
        &cookie,
        Method::PUT,
        "/seller/connect/gateway",
        Some(json!({ "mode": "own", "name": "Pay Co" })),
    )
    .await;
    let v = t
        .confirmed(
            "answer_seller_connection",
            json!({ "id": id, "which": "gateway", "answer": { "decision": "approve" } }),
        )
        .await;
    assert_eq!(v["connect"]["gateway"]["status"], json!("approved"));
    let team = t.read("list_store_managers", json!({})).await;
    assert!(team["items"].as_array().unwrap().len() >= 3);
    let v = t
        .confirmed(
            "set_store_manager",
            json!({ "email": "mina@acme.com", "manager": true }),
        )
        .await;
    assert!(
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["storeManager"] == json!(true))
    );
    w.h.drop().await;
}

/// Staff give a seller more logins and take them back; a seller always keeps one, and a login of another seller is not
/// given away. A login that is taken back opens the shop's pages as before.
#[tokio::test]
async fn staff_add_and_take_away_the_logins_of_a_seller() {
    let w = shop().await;
    let (_, id) = w.seller(SOFIA, "Zed Ceramics").await;
    w.seller("tom@acme.com", "Tom Tools").await;
    let ivy = w.join("ivy@acme.com").await;
    let logins = format!("/vendors/{id}/logins");
    let add = |email: &str, add: bool| Some(json!({ "email": email, "add": add }));
    assert_eq!(
        w.call(&w.member, Method::POST, &logins, add("ivy@acme.com", true))
            .await
            .0,
        FORBIDDEN
    );
    let (s, v) = w.owner_does(Method::POST, &logins, add("ivy", true)).await;
    assert_eq!((s, v["fields"]["email"].is_string()), (INVALID, true));
    let (s, v) = w
        .owner_does(
            Method::POST,
            &logins,
            Some(json!({ "email": "ivy@acme.com" })),
        )
        .await;
    assert_eq!(s, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("not right"), "{v}");
    let (s, v) = w
        .owner_does(Method::POST, &logins, add("tom@acme.com", true))
        .await;
    assert_eq!(
        (s, &v["fields"]["email"]),
        (INVALID, &json!("This person belongs to another seller."))
    );

    let v = w
        .owner_ok(Method::POST, &logins, add(" Ivy@Acme.com ", true))
        .await;
    assert_eq!(v["users"], json!([SOFIA, "ivy@acme.com"]));
    assert_eq!(v["history"][0]["text"], json!("Added ivy@acme.com."));
    let (s, mine) = w.call(&ivy, Method::GET, "/seller", None).await;
    assert_eq!((s, &mine["id"]), (OK, &json!(id)), "{mine}");
    assert_eq!(
        w.call(&ivy, Method::GET, "/vendors", None).await.0,
        FORBIDDEN
    );

    let v = w
        .owner_ok(Method::POST, &logins, add("ivy@acme.com", false))
        .await;
    assert_eq!(v["users"], json!([SOFIA]));
    assert_eq!(v["history"][0]["text"], json!("Removed ivy@acme.com."));
    assert_eq!(
        w.call(&ivy, Method::GET, "/seller", None).await.0,
        FORBIDDEN
    );
    assert_eq!(w.call(&ivy, Method::GET, "/vendors", None).await.0, OK);
    let (s, v) = w.owner_does(Method::POST, &logins, add(SOFIA, false)).await;
    assert_eq!(
        (s, &v["error"]),
        (CONFLICT, &json!("A seller needs at least one login."))
    );
    w.h.drop().await;
}

/// What a seller picks from on the product form, the rules staff read, and the places staff send back, refuse and
/// approve; a place nothing lies in goes, with its warehouse.
#[tokio::test]
async fn staff_send_places_back_and_a_seller_picks_only_their_own() {
    let w = shop().await;
    let (cookie, _) = w.seller(SOFIA, "Zed Ceramics").await;
    w.made("categories", json!({ "name": "Cups" })).await;
    w.made("brands", json!({ "name": "Zed" })).await;
    let rules = w.owner_ok(Method::GET, "/vendors/rules", None).await;
    assert_eq!(
        (&rules["noticeDays"], &rules["version"]),
        (&json!(7), &json!(1))
    );
    let seller = async |method: Method, path: &str, body: Option<Value>| {
        w.call(&cookie, method, path, body).await
    };
    let (s, v) = seller(Method::GET, "/seller/lookups", None).await;
    assert_eq!(
        (
            s,
            &v["categories"][0]["name"],
            &v["brands"][0]["name"],
            &v["places"]
        ),
        (OK, &json!("Cups"), &json!("Zed"), &json!([])),
        "{v}"
    );

    let place = |name: &str| json!({ "name": name, "address": { "name": "Zed", "phone": "+91 98765 43210", "line1": "5 Kiln Road", "city": "Pune", "region": "MH", "postalCode": "411001", "country": "India" } });
    for (change, field) in [
        (json!({ "name": " " }), "name"),
        (json!({ "email": "yard" }), "email"),
        (json!({ "pincodes": ["4"] }), "pincodes"),
    ] {
        let mut bad = place("Yard");
        bad.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let (s, v) = seller(Method::POST, "/seller/places", Some(bad)).await;
        assert_eq!((s, v["fields"][field].is_string()), (INVALID, true), "{v}");
    }
    for name in ["Yard", "Shed"] {
        assert_eq!(
            seller(Method::POST, "/seller/places", Some(place(name)))
                .await
                .0,
            OK
        );
    }
    let (s, mine) = seller(Method::GET, "/seller/places", None).await;
    assert_eq!(s, OK, "{mine}");
    let names: Vec<&str> = mine["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Yard", "Shed"]);
    let (yard, shed) = (
        mine["items"][0]["id"].as_str().unwrap().to_owned(),
        mine["items"][1]["id"].as_str().unwrap().to_owned(),
    );
    let review = |id: &str| format!("/seller-places/{id}/review");
    let say =
        |decision: &str| Some(json!({ "decision": decision, "note": "Add the gate number." }));
    assert_eq!(
        w.owner_does(Method::POST, &review("nobody"), say("approve"))
            .await
            .0,
        NOT_FOUND
    );
    let back = w
        .owner_ok(Method::POST, &review(&yard), say("changes"))
        .await;
    assert_eq!(back["counts"]["changes"], json!(1), "{back}");
    w.owner_ok(Method::POST, &review(&shed), say("reject"))
        .await;
    let (_, mine) = seller(Method::GET, "/seller/places", None).await;
    assert_eq!(
        (
            &mine["items"][0]["status"],
            &mine["items"][0]["note"],
            &mine["items"][1]["status"]
        ),
        (
            &json!("changes"),
            &json!("Add the gate number."),
            &json!("rejected")
        )
    );
    assert_eq!(
        w.owner_does(Method::POST, &review(&shed), say("approve"))
            .await
            .0,
        CONFLICT
    );
    let path = format!("/seller/places/{yard}");
    assert_eq!(seller(Method::PUT, &path, Some(place("Yard"))).await.0, OK);
    w.owner_ok(Method::POST, &review(&yard), say("approve"))
        .await;
    let houses = w.owner_ok(Method::GET, "/warehouses", None).await;
    let house = houses["items"][0]["id"].clone();
    let (_, v) = seller(Method::GET, "/seller/lookups", None).await;
    assert_eq!(v["places"], json!([{ "id": house, "name": "Yard" }]));

    // A product asks for a place of the seller's own, and only an approved one.
    let mut ask = request("Mug", "ZM", 5);
    ask["input"]["warehouse"] = json!("elsewhere");
    let (s, v) = seller(Method::POST, "/seller/listings", Some(ask)).await;
    assert_eq!(
        (s, &v["fields"]["warehouse"]),
        (INVALID, &json!("Choose one of your approved places."))
    );

    // Nothing lies in the yard: it goes, and so does its warehouse.
    let (s, v) = seller(Method::DELETE, &path, None).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    assert!(
        w.owner_ok(Method::GET, "/warehouses", None).await["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(seller(Method::DELETE, &path, None).await.0, NOT_FOUND);
    w.h.drop().await;
}

/// A product request is sent as an object with a name and a price; staff say why they send it back or refuse it.
#[tokio::test]
async fn product_requests_are_checked_and_refused_with_a_reason() {
    let w = shop().await;
    let (cookie, _) = w.seller(SOFIA, "Zed Ceramics").await;
    let ask = async |input: Value| {
        w.call(
            &cookie,
            Method::POST,
            "/seller/listings",
            Some(json!({ "input": input })),
        )
        .await
    };
    let (s, v) = ask(json!("a mug")).await;
    assert_eq!(
        (s, &v["error"]),
        (BAD, &json!("Send the product as an object."))
    );
    let (s, v) =
        ask(json!({ "values": { "name": " " }, "variants": [{ "sku": "ZM", "price": 5 }] })).await;
    assert_eq!(
        (s, &v["fields"]["values.name"]),
        (INVALID, &json!("Name the product."))
    );
    let (s, v) = ask(json!({ "values": { "name": "Mug" }, "variants": "many" })).await;
    assert_eq!(s, BAD, "{v}");
    let (s, v) = ask(request("Mug", "ZM", 5)["input"].clone()).await;
    assert_eq!(s, OK, "{v}");
    let path = format!("/listings/{}/review", v["id"].as_str().unwrap());
    assert_eq!(
        w.owner_does(
            Method::POST,
            "/listings/nobody/review",
            Some(json!({ "decision": "approve" }))
        )
        .await
        .0,
        NOT_FOUND
    );
    let (s, v) = w
        .owner_does(Method::POST, &path, Some(json!({ "decision": "changes" })))
        .await;
    assert_eq!(
        (s, &v["fields"]["note"]),
        (INVALID, &json!("Tell the seller why."))
    );
    let (s, v) = w
        .owner_does(
            Method::POST,
            &path,
            Some(json!({ "decision": "approve", "commission": 1.234 })),
        )
        .await;
    assert_eq!((s, v["fields"]["commission"].is_string()), (INVALID, true));
    let v = w
        .owner_ok(
            Method::POST,
            &path,
            Some(json!({ "decision": "reject", "note": "We do not sell mugs." })),
        )
        .await;
    assert_eq!(
        (&v["status"], &v["note"], &v["product"]),
        (
            &json!("rejected"),
            &json!("We do not sell mugs."),
            &json!("")
        )
    );
    assert_eq!(
        w.owner_does(Method::POST, &path, Some(json!({ "decision": "approve" })))
            .await
            .0,
        CONFLICT
    );
    w.h.drop().await;
}

/// A seller sees their own removal requests; staff, and only those who decide about sellers, call one off.
#[tokio::test]
async fn a_seller_follows_a_removal_that_staff_call_off() {
    let w = shop().await;
    let (cookie, _) = w.seller(SOFIA, "Zed Ceramics").await;
    w.seller("tom@acme.com", "Tom Tools").await;
    let tom = sso("tom@acme.com", false);
    // A seller the shop has not approved yet asks for nothing.
    let ivy = w.join("ivy@acme.com").await;
    let added = json!({ "name": "Ivy Prints", "email": "ivy@acme.com" });
    w.owner_ok(Method::POST, "/vendors", Some(added)).await;
    let place = json!({ "name": "Yard", "address": { "name": "Ivy", "phone": "+91 98765 43210", "line1": "1 Road", "city": "Pune", "region": "MH", "postalCode": "411001", "country": "India" } });
    for (path, body) in [
        ("/seller/places", place),
        ("/seller/removals", json!({ "reason": "Changed my mind." })),
    ] {
        let (s, v) = w.call(&ivy, Method::POST, path, Some(body)).await;
        assert_eq!(s, CONFLICT, "{path}: {v}");
    }
    let (s, r) = w
        .call(
            &cookie,
            Method::POST,
            "/seller/removals",
            Some(json!({ "reason": "We close the shop." })),
        )
        .await;
    assert_eq!(s, OK, "{r}");
    let (s, mine) = w.call(&cookie, Method::GET, "/seller/removals", None).await;
    assert_eq!(
        (s, &mine["total"], &mine["items"][0]["reason"]),
        (OK, &json!(1), &json!("We close the shop.")),
        "{mine}"
    );
    let (_, his) = w.call(&tom, Method::GET, "/seller/removals", None).await;
    assert_eq!(his["total"], json!(0));
    let (s, v) = w
        .owner_does(Method::POST, "/removals/nobody/cancel", None)
        .await;
    assert_eq!(
        (s, &v["error"]),
        (
            CONFLICT,
            &json!("Only a removal that has not happened can be cancelled.")
        )
    );
    let cancel = format!("/removals/{}/cancel", r["id"].as_str().unwrap());
    assert_eq!(
        w.call(&w.member, Method::POST, &cancel, None).await.0,
        FORBIDDEN
    );
    let v = w.owner_ok(Method::POST, &cancel, None).await;
    assert_eq!(v["status"], json!("cancelled"));
    assert_eq!(
        w.call(
            &cookie,
            Method::GET,
            "/seller/removals?status=cancelled",
            None
        )
        .await
        .1["total"],
        json!(1)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_seller_sends_with_the_shops_courier_when_it_lets_them() {
    use super::parcels::{at_courier, prices};
    let w = shop().await;
    w.settings(json!({ "shippingOn": true, "parcelWeight": 400, "pickupName": "Main", "pickupPostcode": "411001", "teamEmail": "team@acme.com" }))
        .await;
    let (sofia, _) = w.seller(SOFIA, "Zed Ceramics").await;
    let (tom, _) = w.seller("tom@acme.com", "Tom Tools").await;
    let mug = w.listed(&sofia, "Mug", "ZM", 100).await;
    w.listed(&tom, "Hammer", "TH", 50).await;
    let place = json!({ "name": "Workshop", "email": "ship@zed.example", "pincodes": [],
        "address": { "name": "Zed", "phone": "+91 98765 43210", "line1": "5 Kiln Road", "city": "Pune", "region": "MH", "postalCode": "560001", "country": "India" } });
    let does = async |who: &str, path: &str, body: Value| {
        w.call(who, Method::POST, &format!("/seller/{path}"), Some(body))
            .await
    };
    let seen = async |who: &str, id: &str| {
        w.call(who, Method::GET, &format!("/seller/orders/{id}"), None)
            .await
            .1
    };
    let (s, v) = does(&sofia, "places", place).await;
    assert_eq!(s, OK, "{v}");
    let id = v["items"][0]["id"].as_str().unwrap();
    let ok = json!({ "decision": "approve" });
    let path = format!("/seller-places/{id}/review");
    let (s, v) = w.owner_does(Method::POST, &path, Some(ok.clone())).await;
    assert_eq!(s, CONFLICT, "the shop has no warehouse of its own: {v}");
    w.warehouse("Main", "411001").await;
    w.owner_ok(Method::POST, &path, Some(ok)).await;
    let houses = w.get("/warehouses").await;
    let all = houses["items"].as_array().unwrap();
    let house = all
        .iter()
        .find(|h| h["name"].as_str().unwrap().contains("Workshop"))
        .unwrap();
    let body = json!({ "warehouse": house["id"] });
    w.owner_ok(Method::PUT, &format!("/products/{mug}"), Some(body))
        .await;

    // Off until the shop lets them.
    let (id, number) = w.to_send_of("ZM").await;
    let step = |what: &str| format!("orders/{id}/{what}");
    let v = seen(&sofia, &id).await;
    assert_eq!(
        (&v["parcels"], &v["can"]["cancel"]),
        (&json!([]), &json!(false))
    );
    let (s, _) = does(&sofia, &step("parcel/rates"), json!({})).await;
    assert_eq!(s, FORBIDDEN);
    let rules =
        json!({ "agreement": "Be fair.", "papersNeeded": 0, "noticeDays": 2, "couriers": true });
    let v = w.owner_ok(Method::PUT, "/vendors/rules", Some(rules)).await;
    assert_eq!(v["couriers"], true);

    // Prices, a courier, the label.
    let (s, v) = does(&sofia, &step("parcel/rates"), json!({ "weight": 900 })).await;
    assert_eq!(
        (s, &v["parcels"][0]["waiting"]),
        (OK, &json!("rates")),
        "{v}"
    );
    assert_eq!(w.asked().await.1["fromPostcode"], "560001");
    w.answer(Ok(prices("INR"))).await;
    let (s, v) = does(&sofia, &step("parcel/book"), json!({ "courier": "9" })).await;
    assert_eq!(s, OK, "{v}");
    w.answer(Ok(at_courier("booked", "AWB1"))).await;
    let v = seen(&sofia, &id).await;
    assert_eq!(
        (&v["fulfil"]["status"], &v["fulfil"]["tracking"]),
        (&json!("packed"), &json!("AWB1"))
    );
    assert_eq!(v["parcels"][0]["labelUrl"], "https://label.example/1.pdf");
    let home = json!({ "address": { "name": "Asha Rao", "phone": "+91 98765 43210", "line1": "9 New Street", "city": "Pune", "region": "MH", "postalCode": "411046", "country": "India" } });
    let (s, _) = does(&sofia, &step("address"), home.clone()).await;
    assert_eq!(s, CONFLICT, "the courier has the old address");
    for (what, kind) in [("label", "label"), ("track", "track"), ("cancel", "cancel")] {
        let (s, v) = does(&sofia, &step(&format!("parcel/{what}")), json!({})).await;
        assert_eq!((s, &w.asked().await.1["kind"]), (OK, &json!(kind)), "{v}");
        let now = if what == "cancel" {
            "cancelled"
        } else {
            "booked"
        };
        w.answer(Ok(at_courier(now, "AWB1"))).await;
    }
    let v = seen(&sofia, &id).await;
    assert_eq!((&v["fulfil"], &v["canShip"]), (&Value::Null, &json!(true)));
    let (s, v) = does(&sofia, &step("address"), home).await;
    assert_eq!((s, &v["delivery"]["line1"]), (OK, &json!("9 New Street")));

    // Booked again, and on its way.
    does(&sofia, &step("parcel/rates"), json!({})).await;
    w.answer(Ok(prices("INR"))).await;
    does(&sofia, &step("parcel/book"), json!({})).await;
    w.answer(Ok(at_courier("booked", "AWB2"))).await;
    w.news(&number, "picked-up", "AWB2").await;
    assert_eq!(seen(&sofia, &id).await["fulfil"]["status"], "shipped");
    w.news(&number, "failed-delivery", "AWB2").await;
    for what in ["retry", "return"] {
        let tell = json!({ "note": "Ring twice" });
        let (s, v) = does(&sofia, &step(&format!("parcel/{what}")), tell).await;
        assert_eq!((s, &w.asked().await.1["kind"]), (OK, &json!(what)), "{v}");
        w.answer(Ok(at_courier("failed-delivery", "AWB2"))).await;
    }
    let (s, _) = does(&sofia, &step("cancel"), json!({ "note": "Broken" })).await;
    assert_eq!(s, CONFLICT, "it was sent");
    let (s, _) = does(&sofia, &step("parcel/paint"), json!({})).await;
    assert_eq!(s, NOT_FOUND);

    // An order with products of others: only the own parcel.
    let o = w.order(&[("ZM", 1), ("TH", 1)], true).await;
    let id = id_of(&o);
    let v = seen(&sofia, &id).await;
    assert_eq!(v["parcels"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["can"], json!({ "address": false, "cancel": false }));
    assert_eq!(seen(&tom, &id).await["parcels"], json!([]), "no place");
    let theirs = |what: &str| format!("orders/{id}/{what}");
    let (s, _) = does(&tom, &theirs("parcel/rates"), json!({})).await;
    assert_eq!(s, NOT_FOUND);
    for (what, body) in [
        ("cancel", json!({ "note": "No" })),
        ("address", json!({ "address": {} })),
    ] {
        assert_eq!(does(&sofia, &theirs(what), body).await.0, CONFLICT);
    }

    // One the seller cannot send.
    let id = id_of(&w.order(&[("TH", 1)], true).await);
    let mine = |what: &str| format!("orders/{id}/{what}");
    assert_eq!(
        does(&sofia, &mine("cancel"), json!({ "note": "x" }))
            .await
            .0,
        NOT_FOUND
    );
    assert_eq!(
        does(&tom, &mine("cancel"), json!({ "note": " " })).await.0,
        INVALID
    );
    let (s, v) = does(&tom, &mine("cancel"), json!({ "note": "Sold out" })).await;
    assert_eq!((s, &v["status"]), (OK, &json!("cancelled")), "{v}");
    let team = w.letters("team", "team@acme.com").await;
    let last = team.iter().find(|t| t.contains("Sold out"));
    assert!(
        last.is_some_and(|t| t.contains("give the money back")),
        "{team:?}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_seller_changes_stock_and_pauses_a_product_without_asking() {
    let w = shop().await;
    let (cookie, vendor) = w.seller(SOFIA, "Zed Ceramics").await;
    let mug = w.listed(&cookie, "Mug", "ZM", 5).await;
    let own = |what: &str| format!("/seller/products/{mug}{what}");
    let (s, v) = w.call(&cookie, Method::GET, &own(""), None).await;
    assert_eq!((s, v["paused"].clone()), (OK, json!(false)), "{v}");
    let size = v["variants"][0]["id"].clone();
    let before = v["variants"][0]["stock"].as_i64().unwrap();

    let more = json!({ "lines": [{ "variant": size, "change": 7 }], "note": "A new batch" });
    let (s, v) = w
        .call(&cookie, Method::POST, &own("/stock"), Some(more))
        .await;
    assert_eq!(
        (s, v["lines"][0]["stock"].clone()),
        (OK, json!(before + 7)),
        "{v}"
    );
    let count = json!({ "lines": [{ "variant": size, "count": 3 }] });
    let (s, _) = w
        .call(&cookie, Method::POST, &own("/stock"), Some(count))
        .await;
    assert_eq!(
        (s, w.values("products", &mug).await["stock"].clone()),
        (OK, json!(3))
    );

    // The shop's own products, and those of other sellers, stay out of reach.
    let (other, _) = w.seller("zoe@acme.test", "Zoe Prints").await;
    let print = w.listed(&other, "Print", "ZP", 9).await;
    let (_, p) = w
        .call(
            &other,
            Method::GET,
            &format!("/seller/products/{print}"),
            None,
        )
        .await;
    let not_mine = json!({ "lines": [{ "variant": p["variants"][0]["id"], "count": 0 }] });
    let (s, v) = w
        .call(
            &cookie,
            Method::POST,
            &own("/stock"),
            Some(not_mine.clone()),
        )
        .await;
    assert_eq!(
        (s, v["fields"]["lines.0"].is_string()),
        (INVALID, true),
        "{v}"
    );
    let theirs = format!("/seller/products/{print}/stock");
    let (s, _) = w.call(&cookie, Method::POST, &theirs, Some(not_mine)).await;
    assert_eq!(s, NOT_FOUND);

    let turn = async |on: bool| {
        w.call(
            &cookie,
            Method::PUT,
            &own("/on-sale"),
            Some(json!({ "on": on })),
        )
        .await
    };
    for _ in 0..2 {
        let (s, v) = turn(false).await;
        assert_eq!((s, v["paused"].clone()), (OK, json!(true)), "{v}");
    }
    assert_eq!(w.values("products", &mug).await["status"], json!("draft"));
    let (_, v) = w.call(&cookie, Method::GET, "/seller/products", None).await;
    assert_eq!(v["items"][0]["paused"], json!(true));
    // Hidden by the shop meanwhile: nothing comes back until the shop shows the seller again.
    let seen = format!("/vendors/{vendor}");
    w.owner_ok(Method::PUT, &seen, Some(json!({ "visible": false })))
        .await;
    assert_eq!(turn(true).await.0, CONFLICT);
    w.owner_ok(Method::PUT, &seen, Some(json!({ "visible": true })))
        .await;
    assert_eq!(w.values("products", &mug).await["status"], json!("draft"));
    for _ in 0..2 {
        let (s, v) = turn(true).await;
        assert_eq!((s, v["status"].clone()), (OK, json!("active")), "{v}");
    }

    // What the shop takes off, also after a pause, only the shop puts back.
    turn(false).await;
    for status in ["archived", "draft"] {
        let body = json!({ "ids": [mug], "status": status });
        w.owner_ok(Method::POST, "/products/status", Some(body))
            .await;
    }
    assert_eq!(turn(true).await.0, CONFLICT);
    assert_eq!(turn(false).await.0, CONFLICT);
}

#[tokio::test]
async fn a_seller_asks_with_photos_sizes_and_the_parcel() {
    const PIXEL: &[u8] = include_bytes!("pixel.png");
    let w = shop().await;
    let (cookie, _) = w.seller(SOFIA, "Zed Ceramics").await;
    let files = format!("/api/o/{ORG}/files");
    let (s, photo) = w.h.upload(&files, "mug.png", PIXEL, Some(&cookie)).await;
    assert_eq!(s, axum::http::StatusCode::CREATED, "{photo}");
    let photo = photo["id"].as_str().unwrap().to_owned();
    let size = |name: &str, sku: &str, image: Value| json!({ "sku": sku, "options": [name], "price": "12.50", "stock": 4, "weight": 350, "length": 12, "width": 10, "height": 9, "image": image });
    let ask = |images: Value, variants: Value| {
        json!({ "input": { "values": { "name": "Mug", "images": images },
            "options": [{ "name": "Size", "values": ["S", "L"] }], "variants": variants } })
    };
    let post = async |body: Value| {
        w.call(&cookie, Method::POST, "/seller/listings", Some(body))
            .await
    };
    // What is wrong is said to the seller, not to the staff who approve it.
    let sizes = json!([size("S", "MS", json!(photo)), size("L", "ML", Value::Null)]);
    for (images, variants, key) in [
        (json!(["0123456789abcdef"]), sizes.clone(), "values.images"),
        (json!(vec![&photo; 13]), sizes.clone(), "values.images"),
        (
            json!([photo]),
            json!([size("XL", "MX", Value::Null)]),
            "variants.0.options",
        ),
    ] {
        let (s, v) = post(ask(images, variants)).await;
        assert_eq!((s, v["fields"][key].is_string()), (INVALID, true), "{v}");
    }
    let (s, v) = post(ask(json!([photo]), sizes.clone())).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["input"]["values"]["images"][0]["name"], json!("mug.png"));
    let id = v["id"].as_str().unwrap().to_owned();
    let tomorrow = mongodb::bson::DateTime::from_millis(
        mongodb::bson::DateTime::now().timestamp_millis() + 86_400_000,
    );
    let sweep = async || {
        portal_engine::files::sweep(&w.h.records, tomorrow)
            .await
            .unwrap()
    };
    assert_eq!(sweep().await, 0, "the photo waits with the request");

    let review = format!("/listings/{id}/review");
    let more = json!({ "decision": "changes", "note": "Say what it is made of." });
    w.owner_ok(Method::POST, &review, Some(more)).await;
    let again = format!("/seller/listings/{id}");
    let (s, v) = w
        .call(
            &cookie,
            Method::PUT,
            &again,
            Some(ask(v["input"]["values"]["images"].clone(), sizes)),
        )
        .await;
    assert_eq!(s, OK, "{v}");
    let yes = json!({ "decision": "approve", "publish": true });
    let v = w.owner_ok(Method::POST, &review, Some(yes)).await;
    let product = format!("/seller/products/{}", v["product"].as_str().unwrap());
    let (_, p) = w.call(&cookie, Method::GET, &product, None).await;
    assert_eq!(p["record"]["values"]["images"][0]["id"], json!(photo));
    let first = &p["variants"][0];
    assert_eq!(
        (
            first["options"][0].clone(),
            first["image"].clone(),
            first["weight"].clone(),
            first["stock"].clone()
        ),
        (json!("S"), json!(photo), json!(350), json!(4))
    );
    assert_eq!(sweep().await, 0, "the product has it now");

    // The photo of a request that is taken back goes.
    let (_, other) = w.h.upload(&files, "jug.png", PIXEL, Some(&cookie)).await;
    let jug = json!({ "input": { "values": { "name": "Jug", "images": [other["id"]] }, "variants": [{ "sku": "J", "price": 5 }] } });
    let (s, v) = post(jug).await;
    assert_eq!(s, OK, "{v}");
    let back = format!("/seller/listings/{}/withdraw", v["id"].as_str().unwrap());
    w.call(&cookie, Method::POST, &back, Some(json!({}))).await;
    assert_eq!(sweep().await, 1);
}
