//! What the shop arranges on its first page and its deals page.

use super::*;
use tools::Tools;

const PIXEL: &[u8] = include_bytes!("pixel.png");

async fn public(w: &World, path: &str) -> Value {
    let path = format!("/api/public/shop/{ORG}{path}");
    let (s, v) = w.h.call(Method::GET, &path, None, None).await;
    assert_eq!(s, OK, "{path}: {v}");
    v
}

async fn put(w: &World, who: &str, page: &str, body: Value) -> (StatusCode, Value) {
    let path = format!("/sections/{page}");
    w.call(who, Method::PUT, &path, Some(body)).await
}

async fn arranged(w: &World, version: i64, sections: Value) -> Value {
    let body = json!({ "version": version, "sections": sections });
    let (s, v) = put(w, &w.owner, "home", body).await;
    assert_eq!(s, OK, "{v}");
    v
}

#[tokio::test]
async fn the_owner_arranges_the_first_page() {
    let w = shop().await;
    w.settings(json!({ "pageOn": true })).await;
    let mug = w.product("Mug", "MUG", "100", 5).await;
    let shirt = json!({ "values": { "name": "Shirt", "status": "active", "featured": true }, "variants": [{ "sku": "SHIRT", "price": 80, "compareAtPrice": 100, "stock": 3 }] });
    let shirt = id_of(&w.done("/products", shirt).await);
    let tea = w
        .made("categories", json!({ "name": "Tea", "active": true }))
        .await;
    let cups = json!({ "name": "Cups", "active": true, "parent": tea });
    let cups = w.made("categories", cups).await;
    w.made("brands", json!({ "name": "Own", "active": true }))
        .await;
    let filed = json!({ "ids": [mug], "category": cups });
    w.done("/products/bulk", filed).await;
    w.made(
        "shipping-rates",
        json!({ "name": "Post", "amount": 50, "freeAbove": 500, "active": true }),
    )
    .await;

    // Without sections the shop shows its usual rows.
    let usual = public(&w, "/home").await;
    assert_eq!(usual["sections"], json!([]));
    assert!(usual["rows"].as_array().unwrap().len() > 1);
    let empty = w.get("/sections/home").await;
    assert_eq!(
        (&empty["version"], &empty["sections"]),
        (&json!(0), &json!([]))
    );

    let of = |kind: &str, more: Value| {
        let mut x = json!({ "kind": kind, "active": true, "most": 4 });
        x.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        x
    };
    let all = json!([
        of(
            "text",
            json!({ "title": "Hello", "text": "# Welcome", "button": "Look", "link": "/shop" })
        ),
        of(
            "products",
            json!({ "title": "Chosen", "source": "chosen", "products": [shirt, mug] })
        ),
        of(
            "products",
            json!({ "title": "Tea things", "source": "category", "category": tea })
        ),
        of("products", json!({ "source": "featured" })),
        of("products", json!({ "source": "new", "most": 1 })),
        of("products", json!({ "source": "bestsellers" })),
        of("sale", json!({ "until": "2099-01-01T00:00:00Z" })),
        of("categories", json!({ "look": "row" })),
        of("categories", json!({ "groups": [cups] })),
        of("brands", json!({})),
        of(
            "points",
            json!({ "items": [{ "icon": "truck", "title": "Fast" }] })
        ),
        of("delivery", json!({ "title": "Free delivery" })),
        of("text", json!({ "text": "Off", "active": false })),
        of(
            "text",
            json!({ "text": "Later", "from": "2099-01-01T00:00:00Z" })
        ),
        of(
            "text",
            json!({ "text": "Over", "until": "2020-01-01T00:00:00Z" })
        ),
    ]);
    let body = json!({ "version": 0, "sections": all });
    assert_eq!(put(&w, &w.member, "home", body.clone()).await.0, FORBIDDEN);
    assert_eq!(put(&w, &w.owner, "cart", body.clone()).await.0, NOT_FOUND);
    // Anyone on the staff sees what it would show, before it is saved.
    let shown = w.done("/sections/home/preview", body).await;
    assert_eq!(shown["sections"].as_array().unwrap().len(), 15);
    assert_eq!(shown["sections"][5]["empty"], true, "nothing was sold yet");

    let saved = arranged(&w, 0, all).await;
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["hidden"][12], "off");
    assert_eq!(
        (&saved["hidden"][13], &saved["hidden"][14]),
        (&json!("later"), &json!("over"))
    );
    assert_eq!(saved["names"][&shirt], "Shirt");
    let home = public(&w, "/home").await;
    let home = home["sections"].as_array().unwrap();
    let names = |i: usize, k: &str| -> Vec<&str> {
        let all = home[i][k].as_array().unwrap().iter();
        all.map(|p| p["name"].as_str().unwrap()).collect()
    };
    assert_eq!(
        home.len(),
        11,
        "without the empty one and those not shown now"
    );
    assert_eq!(names(1, "products"), ["Shirt", "Mug"]);
    assert_eq!(names(2, "products"), ["Mug"], "with the categories below");
    assert_eq!(home[2]["more"]["category"], "tea");
    assert_eq!(names(3, "products"), ["Shirt"]);
    assert_eq!(names(4, "products"), ["Shirt"], "only one");
    assert_eq!(home[5]["tabs"][0]["off"], 0);
    assert_eq!(
        home[5]["tabs"].as_array().unwrap().len(),
        3,
        "20% off is in three steps"
    );
    assert_eq!(names(6, "groups"), ["Tea"]);
    assert_eq!(names(7, "groups"), ["Cups"]);
    assert_eq!(names(8, "groups"), ["Own"]);
    assert_eq!(home[9]["items"][0]["icon"], "truck");
    assert_eq!(
        (&home[10]["amount"], &home[10]["everywhere"]),
        (&json!(500), &json!(true))
    );

    // Two people at once: the second looks again.
    let late = json!({ "version": 0, "sections": [] });
    assert_eq!(put(&w, &w.owner, "home", late).await.0, CONFLICT);
    let odd = json!({ "version": 1, "sections": [{ "kind": "text", "link": "evil" }] });
    let (s, v) = put(&w, &w.owner, "home", odd).await;
    assert_eq!(s, INVALID);
    assert!(
        v["fields"]["sections.0.link"].is_string() && v["fields"]["sections.0.text"].is_string()
    );

    let places = w.get("/places").await;
    let links: Vec<&str> = places
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["link"].as_str().unwrap())
        .collect();
    assert!(
        links.contains(&"/shop?category=tea") && links.contains(&"/shop?brand=own"),
        "{links:?}"
    );

    // Another organization has its own, empty page.
    let path = "/api/o/other/shop/sections/home";
    let (_, v) = w.h.call(Method::GET, path, None, Some(&w.other)).await;
    assert_eq!(v["sections"], json!([]));
    arranged(&w, 1, json!([])).await;
    assert_eq!(public(&w, "/home").await["sections"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn pictures_stay_as_long_as_a_section_shows_them() {
    let w = shop().await;
    w.settings(json!({ "pageOn": true })).await;
    let records = &w.h.records;
    let mut ids = Vec::new();
    for (org, mime, bytes) in [
        (ORG, "image/png", PIXEL),
        (ORG, "text/plain", b"hello"),
        ("other", "image/png", PIXEL),
    ] {
        let stored =
            portal_engine::files::store(&records.db, org, "olga@acme.com", "a", mime, bytes);
        ids.push(stored.await.unwrap().id);
    }
    let banner = |id: &str| json!([{ "kind": "banners", "active": true, "items": [{ "picture": id, "phonePicture": id }] }]);
    let image = |id: &str| format!("/api/public/shop/{ORG}/images/{id}");
    for wrong in &ids[1..] {
        let body = json!({ "version": 0, "sections": banner(wrong) });
        let (s, v) = put(&w, &w.owner, "home", body).await;
        assert_eq!(s, INVALID, "{v}");
        assert!(v["fields"]["sections.0.items.0.picture"].is_string());
    }
    let id = &ids[0];
    // Seen by staff while they arrange, by shoppers only once it is saved.
    let staff = format!("/api/o/{ORG}/shop/pictures/{id}");
    let seen = async |path: &str, who: Option<&str>| w.h.call(Method::GET, path, None, who).await.0;
    assert_eq!(seen(&staff, Some(&w.member)).await, OK);
    assert_eq!(seen(&image(id), None).await, NOT_FOUND);
    arranged(&w, 0, banner(id)).await;
    portal_engine::files::sweep(records, mongodb::bson::DateTime::now())
        .await
        .unwrap();
    assert_eq!(seen(&image(id), None).await, OK);
    assert_eq!(seen(&staff, Some(&w.member)).await, OK);
    let theirs = format!("/api/o/other/shop/pictures/{id}");
    assert_eq!(seen(&theirs, Some(&w.other)).await, NOT_FOUND);
    // The deals page shows it too, so it stays when the first page drops it.
    let body = json!({ "version": 0, "sections": banner(id) });
    assert_eq!(put(&w, &w.owner, "deals", body).await.0, OK);
    assert_eq!(public(&w, "/deals").await["sections"][0]["kind"], "banners");
    arranged(&w, 1, json!([])).await;
    assert_eq!(seen(&image(id), None).await, OK);
    let body = json!({ "version": 1, "sections": [] });
    put(&w, &w.owner, "deals", body).await;
    assert_eq!(seen(&image(id), None).await, NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn tools_arrange_a_page() {
    let w = shop().await;
    let mut t = Tools(w.h.mcp().await);
    let page = t.read("get_page_sections", json!({ "page": "home" })).await;
    assert_eq!(page["version"], 0);
    let hello = json!({ "kind": "text", "text": "Hello", "active": true });
    let body = json!({ "page": "home", "content": { "version": 0, "sections": [hello] } });
    let page = t.confirmed("save_page_sections", body).await;
    assert_eq!(page["sections"][0]["text"], "Hello");
    let links = t.read("list_shop_links", json!({})).await;
    assert_eq!(links[0]["link"], "/shop");
    w.h.drop().await;
}

#[tokio::test]
async fn the_owner_adds_links_of_the_shop() {
    let w = shop().await;
    w.settings(json!({ "pageOn": true })).await;
    let links = |version: i64| json!({ "version": version, "header": [{ "label": "Sale", "link": "/deals" }], "footer": [{ "title": "Help", "links": [{ "label": "Blog", "link": "https://blog.example" }] }] });
    assert_eq!(w.get("/menus").await["version"], 0);
    let save = async |who: &str, body: Value| w.call(who, Method::PUT, "/menus", Some(body)).await;
    assert_eq!(save(&w.member, links(0)).await.0, FORBIDDEN);
    let (s, v) = save(&w.owner, links(0)).await;
    assert_eq!(
        (s, &v["version"], &v["by"]),
        (OK, &json!(1), &json!("olga@acme.com"))
    );
    assert_eq!(save(&w.owner, links(0)).await.0, CONFLICT, "seen too early");
    let mut wrong = links(1);
    wrong["header"][0]["link"] = json!("somewhere");
    let (s, v) = save(&w.owner, wrong).await;
    assert_eq!(
        (s, v["fields"]["header.0.link"].is_string()),
        (INVALID, true)
    );
    let shown = public(&w, "").await;
    assert_eq!(shown["links"]["header"][0]["label"], "Sale");
    assert_eq!(
        shown["links"]["footer"][0]["links"][0]["link"],
        "https://blog.example"
    );
    // Another organization has its own.
    let path = "/api/o/other/shop/menus";
    let (s, v) = w.h.call(Method::GET, path, None, Some(&w.other)).await;
    assert_eq!((s, &v["header"]), (OK, &json!([])));
    let mut t = Tools(w.h.mcp().await);
    assert_eq!(t.read("get_shop_menus", json!({})).await["version"], 1);
    let v = t
        .confirmed("save_shop_menus", json!({ "version": 1 }))
        .await;
    assert_eq!((&v["version"], &v["footer"]), (&json!(2), &json!([])));
    w.h.drop().await;
}
