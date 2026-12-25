//! How the shop page is found and kept: what search engines read, the deals, free delivery in the cart, and the bag
//! of who signed in.

use super::accounts::shop_with_accounts;
use super::store::open_shop;
use super::*;
use axum::body::Body;

impl World {
    /// An address of the shop page as a search engine asks for it: its status and text.
    async fn page(&self, path: &str) -> (StatusCode, String) {
        let path = format!("/p/{ORG}{path}");
        let res = self
            .h
            .raw(Method::GET, &path, Body::empty(), None, None)
            .await;
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1_000_000).await;
        (status, String::from_utf8(bytes.unwrap().to_vec()).unwrap())
    }

    async fn reads(&self, path: &str, wanted: &[&str], not: &[&str]) {
        let (s, text) = self.page(path).await;
        assert_eq!(s, OK, "{path}");
        for w in wanted {
            assert!(text.contains(w), "{path} misses {w}: {text}");
        }
        for n in not {
            assert!(!text.contains(n), "{path} has {n}: {text}");
        }
    }

    /// A product that costs `price` and cost 100 before.
    async fn cheaper(&self, name: &str, price: &str) {
        let body = json!({ "values": { "name": name, "status": "active" }, "variants": [{ "sku": name, "price": price, "compareAtPrice": "100", "stock": 5 }] });
        self.done("/products", body).await;
    }
}

#[tokio::test]
async fn the_shop_says_of_itself_what_its_owner_chose() {
    const PIXEL: &[u8] = include_bytes!("pixel.png");
    let w = open_shop().await;
    w.settings(json!({ "shopName": "Acme", "tagline": "Made by hand" }))
        .await;
    let files = format!("/api/o/{ORG}/files");
    let mut pictures = Vec::new();
    for name in ["one.png", "two.png"] {
        let (_, f) = w.h.upload(&files, name, PIXEL, Some(&w.owner)).await;
        pictures.push(f["id"].as_str().unwrap().to_owned());
    }
    let image = |id: &str| format!("/api/public/shop/{ORG}/images/{id}\"");
    let own = json!({ "seoTitle": "Mugs & more", "seoDescription": "From Pune", "sharePicture": pictures[0] });
    w.settings(own).await;
    let first = image(&pictures[0]);
    w.reads(
        "",
        &[
            "<title>Mugs &amp; more</title>",
            "content=\"From Pune\"",
            "summary_large_image",
            &first,
        ],
        &["Made by hand"],
    )
    .await;
    // Other pages keep their title, and show the picture when they have none.
    w.reads("/deals", &["<title>Deals | Acme</title>", &first], &[])
        .await;
    w.settings(json!({ "sharePicture": pictures[1] })).await;
    w.reads("", &[&image(&pictures[1])], &[&first]).await;
    let kept = async |id: &str| crate::pictures::kind(&w.h.records, ORG, id).await.unwrap();
    assert_eq!(kept(&pictures[0]).await, None, "the old one goes");
    w.settings(json!({ "seoTitle": "", "sharePicture": "" }))
        .await;
    w.reads(
        "",
        &["<title>Acme</title>", "/logo\""],
        &["summary_large_image"],
    )
    .await;
    assert_eq!(kept(&pictures[1]).await, None);
    let gone = json!({ "sharePicture": "0123456789abcdef" });
    let (s, v) = w.call(&w.owner, Method::PUT, "/settings", Some(gone)).await;
    assert_eq!(
        (s, v["fields"]["sharePicture"].is_string()),
        (INVALID, true)
    );
}

#[tokio::test]
async fn search_engines_read_every_page() {
    let w = open_shop().await;
    w.settings(json!({ "shopName": "Acme & Sons", "tagline": "Made by hand" }))
        .await;
    let cups = w
        .made(
            "categories",
            json!({ "name": "Cups", "slug": "cups", "active": true, "description": "All cups" }),
        )
        .await;
    let body = json!({
        "values": { "name": "Mug <b>", "slug": "mug", "status": "active", "category": cups, "shortDescription": "Holds \"tea\"" },
        "options": [{ "name": "Size", "values": ["S", "L"] }],
        "variants": [{ "sku": "S", "options": ["S"], "price": "80", "stock": 2 }, { "sku": "L", "options": ["L"], "price": "120", "stock": 0 }],
        "content": { "questions": [{ "name": "Is it safe?", "value": "Yes </script>" }] },
    });
    w.done("/products", body).await;
    w.product("Plain", "PLAIN", "5", 0).await;

    w.reads(
        "",
        &[
            "<title>Acme &amp; Sons</title>",
            "content=\"Made by hand\"",
            "\"OnlineStore\"",
            "SearchAction",
            "/p/acme\"",
        ],
        &["noindex"],
    )
    .await;
    w.reads(
        "/item/mug",
        &[
            "<title>Mug &lt;b&gt; | Acme &amp; Sons</title>",
            "content=\"Holds &quot;tea&quot;\"",
            "property=\"og:type\" content=\"product\"",
            "\"lowPrice\":80",
            "\"highPrice\":120",
            "schema.org/InStock",
            "\"BreadcrumbList\"",
            "/p/acme/shop?category=cups",
            "\"FAQPage\"",
            "Yes \\u003c/script>",
        ],
        &["Yes </script>", "noindex", "aggregateRating"],
    )
    .await;
    w.reads(
        "/item/plain",
        &["\"price\":5", "schema.org/OutOfStock"],
        &["lowPrice", "FAQPage"],
    )
    .await;
    w.reads(
        "/shop?category=cups&sort=price",
        &[
            "<title>Cups | ",
            "content=\"All cups\"",
            "<link rel=\"canonical\" href=\"http",
            "/p/acme/shop?category=cups\" />",
        ],
        &["noindex", "sort=price"],
    )
    .await;
    w.reads("/shop?q=mug", &["noindex"], &["canonical"]).await;
    w.reads("/cart", &["noindex"], &["canonical"]).await;
    w.reads("/deals", &["<title>Deals | "], &["noindex"]).await;
    for path in ["/item/gone", "/shop?category=gone", "/pages/gone"] {
        let (s, text) = w.page(path).await;
        assert_eq!(s, NOT_FOUND, "{path}");
        assert!(text.contains("id=\"root\""), "the page still opens");
    }
    // The same facts for other websites that show the product.
    let v = w.seen("/products/mug").await;
    assert_eq!(v["structured"][0]["offers"]["offerCount"], 2);
    assert_eq!(
        v["path"],
        json!([{ "slug": "cups", "name": "Cups" }]),
        "{v}"
    );

    // The shop can be kept as an app of its own.
    let link = "<link rel=\"manifest\" href=\"/p/acme/app.webmanifest\" />";
    w.reads("", &[link], &[]).await;
    let (s, app) = w.page("/app.webmanifest").await;
    let app: Value = serde_json::from_str(&app).unwrap();
    assert_eq!((s, &app["start_url"]), (OK, &json!("/p/acme")));
    assert!(app["name"].is_string() && app["icons"][0]["src"].is_string());

    let (s, map) = w.page("/sitemap.xml").await;
    assert_eq!(s, OK);
    for wanted in [
        "/p/acme/item/mug</loc><lastmod>",
        "/p/acme/shop?category=cups</loc>",
        "/p/acme/deals</loc>",
    ] {
        assert!(map.contains(wanted), "{wanted}: {map}");
    }
    let robots =
        w.h.raw(Method::GET, "/robots.txt", Body::empty(), None, None)
            .await;
    assert_eq!(robots.status(), OK);

    // A shop that is tried out is not to be found, and a closed one has nothing to say.
    w.settings(json!({ "testOn": true })).await;
    w.reads("/item/mug", &["noindex"], &["canonical"]).await;
    assert!(!w.page("/sitemap.xml").await.1.contains("<loc>"));
    w.settings(json!({ "pageOn": false })).await;
    let (s, text) = w.page("/item/mug").await;
    assert_eq!((s, text.contains("Mug")), (NOT_FOUND, false));
    assert_eq!(w.page("/sitemap.xml").await.0, NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn deals_have_the_tabs_the_shop_chose() {
    let w = open_shop().await;
    assert_eq!(w.seen("").await["dealsOn"], json!(false));
    assert_eq!(w.seen("/deals").await["tabs"], json!([]));
    for (name, price) in [("A", "95"), ("B", "85"), ("C", "80")] {
        w.cheaper(name, price).await;
    }
    w.product("D", "D", "100", 5).await;
    assert_eq!(w.seen("").await["dealsOn"], json!(true));
    let tab = |off: i64, count: i64| json!({ "off": off, "count": count });
    // 30% is left out: nothing is that cheap.
    assert_eq!(
        w.seen("/deals").await["tabs"],
        json!([tab(0, 3), tab(10, 2), tab(20, 1)])
    );
    assert_eq!(w.seen("/products?sale=20").await["total"], 1);
    let v = w.settings(json!({ "dealSteps": [15, 5] })).await;
    assert_eq!(v["dealSteps"], json!([5, 15]));
    assert_eq!(
        w.seen("/deals").await["tabs"],
        json!([tab(0, 3), tab(5, 3), tab(15, 2)])
    );
    w.settings(json!({ "dealSteps": [] })).await;
    assert_eq!(w.seen("/deals").await["tabs"], json!([tab(0, 3)]));
    w.h.drop().await;
}

#[tokio::test]
async fn the_cart_says_what_is_missing_for_free_delivery() {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 50).await;
    let cart = |n: i64, country: &str| json!({ "lines": [{ "variant": "MUG", "quantity": n }], "delivery": { "country": country, "postalCode": "411001" } });
    let free = async |n: i64, country: &str| {
        w.sent("/cart", cart(n, country)).await["freeDelivery"].clone()
    };
    assert_eq!(free(1, "").await, Value::Null);
    let rate = |name: &str, more: Value| {
        let mut v = json!({ "name": name, "amount": 40, "active": true });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    w.made(
        "shipping-rates",
        rate("Near", json!({ "countries": ["India"], "freeAbove": 250 })),
    )
    .await;
    // Not everywhere, as long as nobody said where.
    assert_eq!(
        free(1, "").await,
        json!({ "from": 250, "left": 150, "everywhere": false })
    );
    w.made("shipping-rates", rate("All", json!({ "freeAbove": 400 })))
        .await;
    // Never reached, or free anyway.
    w.made(
        "shipping-rates",
        rate("Small", json!({ "freeAbove": 90, "maxSubtotal": 50 })),
    )
    .await;
    w.made(
        "shipping-rates",
        rate("Pick up", json!({ "amount": 0, "freeAbove": 1 })),
    )
    .await;
    assert_eq!(
        free(1, "").await,
        json!({ "from": 400, "left": 300, "everywhere": true })
    );
    assert_eq!(
        free(3, "India").await,
        json!({ "from": 250, "left": 0, "everywhere": true })
    );
    assert_eq!(free(1, "Japan").await["from"], 400);
    w.h.drop().await;
}

#[tokio::test]
async fn what_was_gathered_before_signing_in_joins_the_account() {
    let w = shop_with_accounts().await;
    let cup = w.product("Cup", "CUP", "50", 5).await;
    let mug = w.seen("/products/mug").await["variants"][0]["id"].clone();
    let jar = w.seen("/products/cup").await["variants"][0]["id"].clone();
    let (s, _) = w.form("/account/bag", json!({ "saved": [] })).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (one, _) = w.signed("asha@example.com", json!({})).await;
    let empty = json!({ "saved": [], "cart": [] });
    assert_eq!(w.shopper(&one, "/account/bag", None).await, empty);

    let line = |v: &Value, n: i64| json!({ "variant": v, "quantity": n });
    let first = json!({ "saved": ["mug", "gone"], "cart": [line(&mug, 2), { "variant": "no id!", "quantity": 1 }], "join": true });
    let v = w.shopper(&one, "/account/bag", Some(first.clone())).await;
    assert_eq!(v, json!({ "saved": ["mug"], "cart": [line(&mug, 2)] }));
    // Once more changes nothing.
    assert_eq!(w.shopper(&one, "/account/bag", Some(first)).await, v);

    // Another device, with other things in it.
    let (two, _) = w.signed("asha@example.com", json!({})).await;
    let there = json!({ "saved": ["cup"], "cart": [line(&jar, 1), line(&mug, 1)], "join": true });
    let both = json!({ "saved": ["cup", "mug"], "cart": [line(&jar, 1), line(&mug, 2)] });
    assert_eq!(w.shopper(&two, "/account/bag", Some(there)).await, both);
    assert_eq!(w.shopper(&one, "/account/bag", None).await, both);

    // What left the shop for a while stays saved; nobody else learns of it.
    w.managed(
        "/products/status",
        json!({ "ids": [cup], "status": "draft" }),
    )
    .await;
    let keep = json!({ "saved": ["cup"], "cart": [] });
    let v = w.shopper(&one, "/account/bag", Some(keep.clone())).await;
    assert_eq!(v, keep);
    let (ravi, _) = w.signed("ravi@example.com", json!({})).await;
    assert_eq!(w.shopper(&ravi, "/account/bag", Some(keep)).await, empty);
    let many: Vec<String> = (0..61).map(|n| format!("p{n}")).collect();
    let (s, _) = w
        .as_shopper(&one, "/account/bag", Some(json!({ "saved": many })))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Two devices at the same moment: both joins count.
    let join =
        |slug: &str, v: &Value| json!({ "saved": [slug], "cart": [line(v, 1)], "join": true });
    let (a, b) = (join("mug", &mug), join("cup", &jar));
    tokio::join!(
        w.shopper(&one, "/account/bag", Some(a)),
        w.shopper(&two, "/account/bag", Some(b))
    );
    let v = w.shopper(&one, "/account/bag", None).await;
    assert_eq!(v["cart"].as_array().unwrap().len(), 2, "{v}");

    // Another organization finds nothing under the same customer, and who is deleted takes it along.
    let asha = w.customer("asha@example.com").await;
    let theirs = crate::bags::of(&w.h.records, "other", &asha).await.unwrap();
    assert_eq!(theirs, empty);
    let path = format!("/customers/{asha}");
    let (s, v) = w.call(&w.owner, Method::DELETE, &path, None).await;
    assert!(s.is_success(), "{v}");
    let gone = crate::bags::of(&w.h.records, ORG, &asha).await.unwrap();
    assert_eq!(gone, empty);
    w.h.drop().await;
}
