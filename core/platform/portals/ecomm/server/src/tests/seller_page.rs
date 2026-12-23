//! A seller's own page on the shop: who they are, their rating and products, "sold by" on a product, and what search
//! engines read of it.

use super::store::open_shop;
use super::*;
use axum::body::Body;

const SOFIA: &str = "sofia@acme.com";

#[tokio::test]
async fn an_approved_seller_has_a_page_with_their_products() {
    let w = open_shop().await;
    let (_, id) = w.seller(SOFIA, "Zed Ceramics").await;
    let cookie = sso(SOFIA, false);
    let product = w.listed(&cookie, "Blue Mug", "ZM", 100).await;
    w.product("House Plate", "HP", "50", 3).await;
    let change = format!("/vendors/{id}");
    for (body, field) in [
        (
            json!({ "logo": "http://zed.example/logo.png" }),
            "profile.logo",
        ),
        (json!({ "logo": "https://zed .example" }), "profile.logo"),
    ] {
        let (s, v) = w.call(&w.owner, Method::PUT, &change, Some(body)).await;
        assert_eq!(s, INVALID, "{v}");
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let about = "Plates and mugs made by hand in a small kiln. ".repeat(5);
    let body = json!({ "logo": "https://zed.example/logo.png", "about": about });
    let (s, v) = w.call(&w.owner, Method::PUT, &change, Some(body)).await;
    assert_eq!(s, OK, "{v}");
    w.h.records
        .coll("products")
        .update_one(
            mongodb::bson::doc! { "_id": &product },
            mongodb::bson::doc! { "$set": { "values.rating": 4.5, "values.reviewCount": 2 } },
        )
        .await
        .unwrap();

    let page = w.seen("/sellers/zed-ceramics").await;
    assert_eq!(
        (
            page["name"].clone(),
            page["logo"].clone(),
            page["rating"].clone(),
            page["reviewCount"].clone()
        ),
        (
            json!("Zed Ceramics"),
            json!("https://zed.example/logo.png"),
            json!(4.5),
            json!(2)
        )
    );
    let names: Vec<&Value> = page["products"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["name"])
        .collect();
    assert_eq!(names, [&json!("Blue Mug")]);
    assert!(page["website"].is_string() && page["since"].is_string());

    let item = w.seen("/products/blue-mug").await;
    assert_eq!(
        item["seller"],
        json!({ "name": "Zed Ceramics", "slug": "zed-ceramics" })
    );
    assert_eq!(w.seen("/products/house-plate").await["seller"], Value::Null);

    let h = &w.h;
    let get = move |path: &str| {
        let path = format!("/p/{ORG}{path}");
        async move {
            let res = h.raw(Method::GET, &path, Body::empty(), None, None).await;
            let status = res.status();
            let bytes = axum::body::to_bytes(res.into_body(), 1_000_000)
                .await
                .unwrap();
            (status, String::from_utf8(bytes.to_vec()).unwrap())
        }
    };
    let (s, html) = get("/sellers/zed-ceramics").await;
    assert_eq!(s, OK);
    assert!(
        html.contains("<title>Zed Ceramics | Acme</title>"),
        "{html}"
    );
    assert!(html.contains("https://zed.example/logo.png"), "{html}");
    assert!(html.contains("..."), "{html}");
    let (_, map) = get("/sitemap.xml").await;
    assert!(map.contains("/p/acme/sellers/zed-ceramics</loc>"), "{map}");

    // A seller the shop hides has no page.
    let (s, v) = w
        .call(
            &w.owner,
            Method::PUT,
            &change,
            Some(json!({ "visible": false })),
        )
        .await;
    assert_eq!(s, OK, "{v}");
    let (s, _) = w.visit("/sellers/zed-ceramics").await;
    assert_eq!(s, NOT_FOUND);
    let (s, _) = w.visit("/sellers/nobody").await;
    assert_eq!(s, NOT_FOUND);
}

#[tokio::test]
async fn a_seller_without_reviews_or_a_logo_shows_none() {
    let w = open_shop().await;
    w.seller(SOFIA, "Tom Tools").await;
    let page = w.seen("/sellers/tom-tools").await;
    assert_eq!(
        (
            page["rating"].clone(),
            page["logo"].clone(),
            page["products"].clone()
        ),
        (Value::Null, Value::Null, json!([]))
    );
}
