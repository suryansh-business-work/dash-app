//! Top strips, page banners, their counts, and the choice box of a site, end to end against MongoDB.

use crate::tests::{MEMBER, ORG, World, world};
use crate::tests_sites::{call, tool};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::McpClient;
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const MISSING: StatusCode = StatusCode::NOT_FOUND;

fn strip(extra: Value) -> Value {
    let mut v = json!({ "title": "Launch strip", "placement": "strip", "text": "First 3 months free", "active": true });
    v.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    v
}

fn page_banner(extra: Value) -> Value {
    let mut v = json!({ "title": "Sale banner", "placement": "page", "heading": "Big sale", "active": true });
    v.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    v
}

async fn made(w: &World, values: Value) -> Value {
    let (st, b) = w.make("offers", values).await;
    assert_eq!(st, CREATED, "{b}");
    b
}

async fn count(w: &World, id: &str, body: Value) -> (StatusCode, Value) {
    w.public(Method::POST, &format!("/banners/{id}/count"), Some(body))
        .await
}

async fn seen(w: &World, id: &str, event: &str) {
    let (st, b) = count(w, id, json!({ "event": event, "analytics": true })).await;
    assert_eq!((st, &b["counted"]), (OK, &json!(true)), "{b}");
}

async fn assistant(w: &World) -> McpClient {
    let access = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    w.h.send(Envelope::new(
        "mcp.access.snapshot",
        "mcp",
        "platform",
        "system",
        0,
        access,
    ))
    .await;
    w.h.mcp_as(ORG, MEMBER, true).await
}

#[tokio::test]
async fn a_banner_follows_its_rules_and_gets_a_tracking_id() {
    let w = world().await;
    w.site().await;
    let (st, b) = w.make("offers", strip(json!({ "text": "", "priority": 12000, "alsoOn": ["nowhere"], "buttonUrl": "not a link",
        "termsUrl": "/terms", "title": "x".repeat(81) }))).await;
    assert_eq!(st, REFUSED, "{b}");
    for field in [
        "text",
        "priority",
        "alsoOn",
        "buttonUrl",
        "termsLabel",
        "title",
    ] {
        assert!(b["fields"][field].is_string(), "{field}: {b}");
    }
    let (_, b) = w
        .make(
            "offers",
            strip(json!({ "termsLabel": "T&C apply", "text": "y".repeat(161), "priority": 1.5 })),
        )
        .await;
    assert_eq!(b["fields"]["termsUrl"], "Say where the terms are.");
    assert!(b["fields"]["text"].as_str().unwrap().contains("160"), "{b}");
    assert!(b["fields"]["priority"].is_string());
    let (_, b) = w
        .make(
            "offers",
            strip(json!({ "startsAt": "2026-06-02T00:00:00Z", "endsAt": "2026-06-01T00:00:00Z" })),
        )
        .await;
    assert_eq!(b["fields"]["endsAt"], "Choose an end after the start.");

    let (st, b) = w
        .make(
            "offers",
            page_banner(
                json!({ "heading": "", "pages": ["pricing", "/bl*og"], "buttonUrl": "/join" }),
            ),
        )
        .await;
    assert_eq!(st, REFUSED, "{b}");
    for field in ["heading", "pages", "buttonLabel"] {
        assert!(b["fields"][field].is_string(), "{field}: {b}");
    }
    let pic = page_banner(
        json!({ "style": "image", "imageUrl": "http://cdn.acme.com/a.png", "imageMobileUrl": "//evil.example/a.png" }),
    );
    let (_, b) = w.make("offers", pic).await;
    for field in ["imageUrl", "imageMobileUrl", "imageAlt"] {
        assert!(b["fields"][field].is_string(), "{field}: {b}");
    }
    let (_, b) = w
        .make(
            "offers",
            page_banner(json!({ "style": "image", "imageAlt": "x" })),
        )
        .await;
    assert_eq!(b["fields"]["imageUrl"], "Add the picture for wide screens.");

    // A banner that is right gets its own id: TS for a strip, PB for a page banner.
    let one = made(
        &w,
        strip(json!({ "alsoOn": ["MAIN", "main"], "pages": [] })),
    )
    .await;
    let two = made(
        &w,
        page_banner(json!({ "pages": ["/Blog/*", "/blog/*", "/"] })),
    )
    .await;
    let (a, b) = (
        one["values"]["trackingId"].as_str().unwrap(),
        two["values"]["trackingId"].as_str().unwrap(),
    );
    assert!(
        a.starts_with("TS-") && b.starts_with("PB-") && a.len() == 9 && a != b,
        "{a} {b}"
    );
    assert_eq!(one["values"]["alsoOn"], json!(["main"]));
    assert_eq!(two["values"]["pages"], json!(["/blog/*", "/"]));

    // The id and the kind never change, whatever is sent.
    let id = one["id"].as_str().unwrap();
    let (st, b) = w
        .change(
            "offers",
            id,
            json!({ "trackingId": "TS-HACKED", "text": "Now 4 months" }),
        )
        .await;
    assert_eq!(st, OK, "{b}");
    assert_eq!(b["values"]["trackingId"], a);
    let (st, b) = w.change("offers", id, json!({ "placement": "page" })).await;
    assert_eq!(st, REFUSED);
    assert_eq!(
        b["fields"]["placement"],
        "The kind of a banner cannot change. Make a new one."
    );

    // An offer for an Offers block is left as it was: no tracking id, and it cannot turn into a banner.
    let offer = made(&w, json!({ "title": "Spring offer", "active": true })).await;
    assert!(offer["values"]["trackingId"].is_null());
    let (st, _) = w
        .change(
            "offers",
            offer["id"].as_str().unwrap(),
            json!({ "placement": "strip" }),
        )
        .await;
    assert_eq!(st, REFUSED);
    let (st, b) = w
        .make("offers", json!({ "title": "Bad", "buttonUrl": "nope" }))
        .await;
    assert_eq!((st, b["fields"]["buttonUrl"].is_string()), (REFUSED, true));
    w.h.drop().await;
}

#[tokio::test]
async fn strips_and_banners_are_drawn_on_the_pages_they_are_for() {
    let w = world().await;
    let s = w.site().await;
    let second = w
        .seed("sites", json!({ "name": "Partners", "key": "partners" }))
        .await;
    w.publish(
        "pages",
        &s.home,
        "<section>One</section><section>Two</section><section>Three</section>",
    )
    .await;
    w.publish("pages", &s.about, "<h1>About</h1>").await;
    let hello = w
        .seed(
            "pages",
            json!({ "title": "Blog post", "site": s.id, "path": "/blog/hello", "kind": "page" }),
        )
        .await;
    w.publish("pages", &hello, "<h1>Hello</h1>").await;

    let low = made(&w, strip(json!({ "title": "Low", "text": "Low line", "priority": 1, "icon": "gift", "theme": "ocean", "animation": "marquee",
        "marqueeSpeed": "fast", "marqueeDirection": "right", "buttonUrl": "/join?x=1", "buttonLabel": "Join <now>", "termsUrl": "/terms", "termsLabel": "T&C apply" }))).await;
    let high = made(&w, strip(json!({ "title": "High", "text": "High & mighty", "priority": 50, "dismissible": false, "buttonUrl": "https://acme.com/go#top" }))).await;
    made(
        &w,
        strip(json!({ "title": "Off", "text": "Hidden line", "active": false })),
    )
    .await;
    made(
        &w,
        strip(json!({ "title": "Over", "text": "Ended line", "endsAt": "2020-01-01T00:00:00Z" })),
    )
    .await;
    made(&w, strip(json!({ "title": "Other site", "text": "Partner line", "alsoOn": ["partners"], "site": second }))).await;
    made(&w, page_banner(json!({ "title": "Top about", "heading": "About <sale>", "text": "Line one\nLine two", "pages": ["/about"], "buttonUrl": "/shop", "buttonLabel": "Shop" }))).await;
    made(&w, page_banner(json!({ "title": "Middle home", "heading": "Middle one", "pages": ["/"], "position": "middle", "theme": "gold" }))).await;
    made(&w, page_banner(json!({ "title": "Bottom blog", "heading": "Blog bottom", "pages": ["/blog/*"], "position": "bottom" }))).await;
    made(&w, page_banner(json!({ "title": "Picture", "style": "image", "imageUrl": "https://cdn.acme.com/d.png", "imageMobileUrl": "https://cdn.acme.com/m.png",
        "imageAlt": "Sale \"now\"", "buttonUrl": "/sale", "pages": ["/about"] }))).await;
    made(
        &w,
        json!({ "title": "A card", "active": true, "text": "Card offer" }),
    )
    .await;

    let (_, home) = w.at("/").await;
    let html = home["html"].as_str().unwrap();
    // Strips of every page come first, the higher priority on top, and only those that run here.
    let (hi, lo) = (
        html.find("High &amp; mighty").unwrap(),
        html.find("Low line").unwrap(),
    );
    assert!(hi < lo && lo < html.find("<main>").unwrap(), "{html}");
    for gone in [
        "Hidden line",
        "Ended line",
        "Partner line",
        "Big sale",
        "Blog bottom",
        "About &lt;sale&gt;",
    ] {
        assert!(!html.contains(gone), "{gone}");
    }
    for part in [
        "cms-theme-ocean cms-anim-marquee cms-speed-fast cms-dir-right",
        "<span class=\"cms-strip-icon\" aria-hidden=\"true\">",
        &format!(
            "data-cms-banner=\"{}\"",
            low["values"]["trackingId"].as_str().unwrap()
        ),
        "href=\"/join?x=1&amp;banner=TS-",
        ">Join &lt;now&gt;</a>",
        "<span class=\"cms-strip-terms\"><a data-cms-terms href=\"/terms\">T&amp;C apply</a></span>",
        "<a data-cms-link href=\"https://acme.com/go?banner=TS-",
        "#top\">High &amp; mighty</a>",
        "data-cms-api=\"",
        "/api/public/o/acme\"",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    // The strip that is low has a cross, the high one that may not be closed has none, and the banner in the middle has one.
    assert_eq!(html.matches("data-cms-close").count(), 2);
    assert!(!html[hi..lo].contains("data-cms-close"));
    // The middle banner sits between sections of the home page.
    let middle = html.find("Middle one").unwrap();
    assert!(
        html.find("One</section>").unwrap() < middle
            && middle < html.find("Three</section>").unwrap()
    );
    assert!(
        home["css"].as_str().unwrap().contains(".cms-strip{")
            && home["js"].as_str().unwrap().contains("cms-consent")
    );
    assert!(
        !html.contains("Card offer"),
        "an offer for a block is not a banner"
    );
    assert_eq!(high["values"]["dismissible"], false);

    let (_, about) = w.at("/about").await;
    let html = about["html"].as_str().unwrap();
    assert!(
        html.contains("<h2>About &lt;sale&gt;</h2><p>Line one<br>Line two</p>"),
        "{html}"
    );
    assert!(html.contains("cms-banner-plain cms-theme-brand") && html.contains(">Shop</a>"));
    assert!(html.contains("<source media=\"(max-width:640px)\" srcset=\"https://cdn.acme.com/m.png\"><img src=\"https://cdn.acme.com/d.png\" alt=\"Sale &quot;now&quot;\""));
    assert!(html.contains("<a data-cms-link href=\"/sale?banner=PB-"));
    assert!(html.find("About &lt;sale&gt;").unwrap() < html.find("<h1>About</h1>").unwrap());
    assert!(!html.contains("Middle one") && !html.contains("Blog bottom"));

    let (_, post) = w.at("/blog/hello").await;
    let html = post["html"].as_str().unwrap();
    assert!(
        html.find("<h1>Hello</h1>").unwrap() < html.find("Blog bottom").unwrap(),
        "{html}"
    );
    // The blog's own address is not under /blog/*, and a page without banners still has the strips.
    assert_eq!(w.at("/nowhere").await.0, MISSING);

    // The same site, served as a whole document, carries them too; another site shows its own.
    let (st, b) = w
        .public(Method::GET, "/sites/partners/page?path=/", None)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{b}");
    let partners = w
        .seed(
            "pages",
            json!({ "title": "Home", "site": second, "path": "/", "kind": "page" }),
        )
        .await;
    w.publish("pages", &partners, "<h1>Partners</h1>").await;
    let (_, b) = w
        .public(Method::GET, "/sites/partners/page?path=/", None)
        .await;
    let html = b["html"].as_str().unwrap();
    // A banner for no site in particular shows on every site; one for another site stays off it.
    assert!(
        html.contains("Partner line") && html.contains("High &amp; mighty"),
        "{html}"
    );
    assert!(
        !html.contains("Hidden line") && !html.contains("Big sale"),
        "{html}"
    );

    // An Offers block shows offers only.
    let (_, offers) = w.public(Method::GET, "/offers", None).await;
    assert_eq!(offers["items"].as_array().unwrap().len(), 1);
    assert_eq!(offers["items"][0]["title"], "A card");
    w.h.drop().await;
}

#[tokio::test]
async fn only_visitors_who_allowed_analytics_are_counted() {
    let w = world().await;
    let s = w.site().await;
    let one = made(&w, strip(json!({ "buttonUrl": "/join" }))).await;
    let id = one["values"]["trackingId"].as_str().unwrap().to_owned();
    let off = made(&w, strip(json!({ "title": "Off", "active": false }))).await;
    let off = off["values"]["trackingId"].as_str().unwrap().to_owned();

    // Without the visitor's say-so nothing is kept, and the answer says so.
    let (st, b) = count(&w, &id, json!({ "event": "impression" })).await;
    assert_eq!((st, &b["counted"]), (OK, &json!(false)));
    let (st, b) = count(
        &w,
        &id,
        json!({ "event": "impression", "analytics": false }),
    )
    .await;
    assert_eq!((st, &b["counted"]), (OK, &json!(false)));
    let (st, b) = count(&w, &id, json!({ "event": "bogus", "analytics": true })).await;
    assert_eq!(st, REFUSED, "{b}");
    assert_eq!(
        count(
            &w,
            "TS-NOPE00",
            json!({ "event": "click", "analytics": true })
        )
        .await
        .0,
        MISSING
    );
    assert_eq!(
        count(&w, &off, json!({ "event": "click", "analytics": true }))
            .await
            .0,
        MISSING
    );
    assert_eq!(
        w.public(
            Method::POST,
            "/banners/x/count",
            Some(json!({ "event": "click" }))
        )
        .await
        .0,
        OK
    );
    let nobody =
        w.h.call(
            Method::POST,
            "/api/public/o/nobody/banners/x/count",
            Some(json!({ "event": "click" })),
            None,
        )
        .await;
    assert_eq!(nobody.0, MISSING);

    for _ in 0..4 {
        seen(&w, &id, "impression").await;
    }
    for event in ["click", "click", "link", "terms", "close"] {
        seen(&w, &id, event).await;
    }
    let (st, b) = w.get("/banners").await;
    assert_eq!(st, OK, "{b}");
    assert_eq!(b["days"], 30);
    let row = b["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["banner"]["id"] == one["id"])
        .unwrap();
    assert_eq!(
        row["figures"],
        json!({ "impressions": 4, "clicks": 2, "linkClicks": 1, "termsClicks": 1, "closes": 1, "ctr": 50.0 })
    );
    assert_eq!(row["sites"], json!([]));
    let (_, b) = w.get("/banners?days=400").await;
    assert_eq!(b["days"], 400);
    for bad in ["6", "401", "0"] {
        let (st, b) = w.get(&format!("/banners?days={bad}")).await;
        assert_eq!(
            (st, b["fields"]["days"].is_string()),
            (REFUSED, true),
            "{bad}"
        );
    }
    // Older days fall out of a short look back but stay in a long one.
    let days = w.h.records.db.collection::<Document>("_banner_days");
    let before = crate::rules::now_millis() - 100 * 24 * 3_600_000;
    let old: String = crate::rules::rfc3339(before).chars().take(10).collect();
    let old = old.as_str();
    days.insert_one(doc! { "_id": format!("{ORG}:{id}:{old}"), "org": ORG, "banner": &id, "day": old, "i": 100_i64, "c": 5_i64 }).await.unwrap();
    let (_, short) = w.get("/banners?days=7").await;
    assert_eq!(short["rows"][0]["figures"]["impressions"], 4);
    let (_, long) = w.get("/banners?days=400").await;
    let row = long["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["banner"]["id"] == one["id"])
        .unwrap();
    assert_eq!(row["figures"]["impressions"], 104);
    // Counts hold no visitor: only the banner, the day and the counters.
    let kept = days
        .find_one(doc! { "banner": &id, "day": { "$ne": old } })
        .await
        .unwrap()
        .unwrap();
    let mut keys: Vec<&str> = kept.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "_id", "banner", "c", "day", "expireAt", "i", "l", "org", "t", "x"
        ]
    );
    let _ = s;
    w.h.drop().await;
}

#[tokio::test]
async fn banners_are_switched_ordered_and_deleted_through_the_routes_and_tools() {
    let w = world().await;
    let s = w.site().await;
    w.publish("pages", &s.home, "<h1>Hi</h1>").await;
    let one = made(&w, strip(json!({ "priority": 5, "active": false }))).await;
    let page = made(
        &w,
        page_banner(json!({ "priority": 9, "site": s.id, "alsoOn": [] })),
    )
    .await;
    let offer = made(&w, json!({ "title": "Spring offer" })).await;
    let (a, b) = (one["id"].as_str().unwrap(), page["id"].as_str().unwrap());

    let (st, body) = w.get("/banners").await;
    assert_eq!(st, OK);
    let kinds: Vec<&str> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["strip", "page"],
        "strips first, offers are not banners"
    );
    assert_eq!(body["rows"][1]["sites"], json!(["Main"]));

    let (st, r) = w
        .post(&format!("/banners/{a}/enabled"), json!({ "enabled": true }))
        .await;
    assert_eq!((st, &r["values"]["active"]), (OK, &json!(true)), "{r}");
    let (st, r) = w
        .post(&format!("/banners/{a}/priority"), json!({ "priority": 6 }))
        .await;
    assert_eq!((st, &r["values"]["priority"]), (OK, &json!(6)), "{r}");
    for bad in [-1, 10_000] {
        let (st, r) = w
            .post(
                &format!("/banners/{a}/priority"),
                json!({ "priority": bad }),
            )
            .await;
        assert_eq!((st, r["fields"]["priority"].is_string()), (REFUSED, true));
    }
    // The id of an offer, or of nothing, is not a banner.
    let o = offer["id"].as_str().unwrap();
    assert_eq!(
        w.post(
            &format!("/banners/{o}/enabled"),
            json!({ "enabled": false })
        )
        .await
        .0,
        MISSING
    );
    assert_eq!(
        w.post("/banners/none/priority", json!({ "priority": 1 }))
            .await
            .0,
        MISSING
    );
    // Turning a banner on keeps every rule of the form: one that cannot be shown stays as it was.
    let bad = made(
        &w,
        page_banner(json!({ "title": "Later", "active": false })),
    )
    .await;
    w.h.records
        .coll("offers")
        .update_one(
            doc! { "_id": bad["id"].as_str().unwrap() },
            doc! { "$set": { "values.heading": "" } },
        )
        .await
        .unwrap();
    let (st, r) = w
        .post(
            &format!("/banners/{}/enabled", bad["id"].as_str().unwrap()),
            json!({ "enabled": true }),
        )
        .await;
    assert_eq!(
        (st, r["fields"]["heading"].is_string()),
        (REFUSED, true),
        "{r}"
    );

    let mut ravi = assistant(&w).await;
    let sure = json!({ "reason": "Asked to", "confirm": true });
    let with = |extra: Value| {
        let mut v = sure.clone();
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };
    let listed = tool(&mut ravi, "list_banners", json!({ "days": 7 })).await;
    assert_eq!(listed["days"], 7);
    assert!(listed["rows"].as_array().unwrap().len() >= 2);
    assert!(
        call(&mut ravi, "list_banners", json!({ "days": 2 }))
            .await
            .is_err()
    );

    let created = tool(
        &mut ravi,
        "create_banner",
        with(json!({ "values": strip(json!({ "title": "From a tool", "active": false })) })),
    )
    .await;
    let id = created["id"].as_str().unwrap().to_owned();
    assert!(
        created["values"]["trackingId"]
            .as_str()
            .unwrap()
            .starts_with("TS-")
    );
    assert!(
        call(
            &mut ravi,
            "create_banner",
            with(json!({ "values": { "title": "No kind" } }))
        )
        .await
        .is_err()
    );
    assert!(
        call(
            &mut ravi,
            "create_banner",
            with(json!({ "banner": id, "values": {} }))
        )
        .await
        .is_err()
    );
    assert!(
        call(
            &mut ravi,
            "create_banner",
            json!({ "values": strip(json!({})), "reason": "Asked to" })
        )
        .await
        .is_err(),
        "it needs a yes"
    );
    let changed = tool(
        &mut ravi,
        "update_banner",
        with(json!({ "banner": id, "values": { "text": "Changed line" } })),
    )
    .await;
    assert_eq!(changed["values"]["text"], "Changed line");
    assert_eq!(
        changed["values"]["trackingId"],
        created["values"]["trackingId"]
    );
    assert!(
        call(&mut ravi, "update_banner", with(json!({ "values": {} })))
            .await
            .is_err()
    );
    assert!(
        call(
            &mut ravi,
            "update_banner",
            with(json!({ "banner": id, "values": { "text": "" } }))
        )
        .await
        .is_err()
    );
    let on = tool(
        &mut ravi,
        "set_banner_enabled",
        with(json!({ "banner": id, "enabled": true })),
    )
    .await;
    assert_eq!(on["values"]["active"], true);
    let moved = tool(
        &mut ravi,
        "set_banner_priority",
        json!({ "banner": id, "priority": 77, "reason": "Asked to" }),
    )
    .await;
    assert_eq!(moved["values"]["priority"], 77);
    assert!(
        call(
            &mut ravi,
            "set_banner_priority",
            json!({ "banner": id, "priority": 99_999, "reason": "Asked to" })
        )
        .await
        .is_err()
    );
    let (_, home) = w.at("/").await;
    assert!(home["html"].as_str().unwrap().contains("Changed line"));

    assert!(
        call(
            &mut ravi,
            "delete_banner",
            json!({ "banner": id, "reason": "Old" })
        )
        .await
        .is_err(),
        "it needs a yes"
    );
    tool(&mut ravi, "delete_banner", with(json!({ "banner": id }))).await;
    assert!(
        call(&mut ravi, "delete_banner", with(json!({ "banner": id })))
            .await
            .is_err()
    );
    assert!(
        call(&mut ravi, "delete_banner", with(json!({ "banner": o })))
            .await
            .is_err(),
        "an offer is not a banner"
    );
    let (_, home) = w.at("/").await;
    assert!(!home["html"].as_str().unwrap().contains("Changed line"));
    let _ = b;
    w.h.drop().await;
}

#[tokio::test]
async fn a_site_asks_its_visitors_and_keeps_each_choice_without_a_name() {
    let w = world().await;
    let s = w.site().await;
    w.publish("pages", &s.home, "<h1>Hi</h1>").await;
    // A site that has not turned it on shows nothing.
    let (_, home) = w.at("/").await;
    assert!(!home["html"].as_str().unwrap().contains("data-cms-consent"));
    let choice = |id: &str, which: &str, a: bool, m: bool| json!({ "site": "main", "id": id, "choice": which, "analytics": a, "marketing": m });
    let (st, _) = w
        .public(
            Method::POST,
            "/consent",
            Some(choice("a1b2c3d4e5f6", "accept-all", true, true)),
        )
        .await;
    assert_eq!(st, MISSING, "a site that does not ask keeps nothing");

    let url = format!("/consent/sites/{}", s.id);
    let put = |body: Value| w.call(&w.member, Method::PUT, &url, Some(body));
    let (st, b) = put(json!({ "enabled": true, "policyUrl": "privacy page", "cookieDomain": "not a domain", "message": "m".repeat(401) })).await;
    assert_eq!(st, REFUSED, "{b}");
    for field in ["consentPolicyUrl", "consentCookieDomain"] {
        assert!(b["fields"][field].is_string(), "{field}: {b}");
    }
    let (st, b) = put(json!({ "enabled": true, "message": "m".repeat(401) })).await;
    assert_eq!((st, b["fields"]["message"].is_string()), (REFUSED, true));
    let (st, b) = w
        .call(
            &w.member,
            Method::PUT,
            "/consent/sites/none",
            Some(json!({ "enabled": true })),
        )
        .await;
    assert_eq!(st, MISSING, "{b}");
    let (st, b) = put(json!({ "enabled": true, "policyUrl": "/privacy", "cookieDomain": "https://ACME.com/", "message": "We use \"cookies\"" })).await;
    assert_eq!(st, OK, "{b}");
    assert_eq!(b["values"]["consentCookieDomain"], "acme.com");

    let (_, home) = w.at("/").await;
    let html = home["html"].as_str().unwrap();
    for part in [
        "data-cms-consent=\"main\"",
        "data-cms-policy=\"/privacy\"",
        "data-cms-domain=\"acme.com\"",
        "data-cms-message=\"We use &quot;cookies&quot;\"",
        "<button type=\"button\" data-consent-open>Privacy choices</button>",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    assert!(
        home["js"].as_str().unwrap().contains("Accept all")
            && home["css"].as_str().unwrap().contains(".cms-consent")
    );
    assert!(
        html.find("<h1>Hi</h1>").unwrap() < html.find("cms-privacy").unwrap(),
        "the link is at the foot"
    );

    // The choices: accept all, reject all and each box on its own.
    for (id, which, a, m) in [
        ("a1b2c3d4e5f6", "accept-all", true, true),
        ("b1b2c3d4e5f6", "reject-all", false, false),
        ("c1b2c3d4e5f6", "custom", true, false),
        ("a1b2c3d4e5f6", "reject-all", false, false),
    ] {
        let (st, b) = w
            .public(Method::POST, "/consent", Some(choice(id, which, a, m)))
            .await;
        assert_eq!((st, &b["ok"]), (OK, &json!(true)), "{b}");
    }
    for (body, field) in [
        (choice("short", "accept-all", true, true), "id"),
        (choice("UPPERCASE123456", "accept-all", true, true), "id"),
        (choice("a1b2c3d4e5f6", "accept-all", true, false), "choice"),
        (choice("a1b2c3d4e5f6", "reject-all", true, false), "choice"),
        (choice("a1b2c3d4e5f6", "maybe", false, false), "choice"),
    ] {
        let (st, b) = w.public(Method::POST, "/consent", Some(body)).await;
        assert_eq!(
            (st, b["fields"][field].is_string()),
            (REFUSED, true),
            "{field}: {b}"
        );
    }
    let mut elsewhere = choice("a1b2c3d4e5f6", "accept-all", true, true);
    elsewhere["site"] = json!("nowhere");
    assert_eq!(
        w.public(Method::POST, "/consent", Some(elsewhere)).await.0,
        MISSING
    );

    // Only what is needed is kept: the visitor's random id, the site, the choice, what it allowed and when.
    let kept: Vec<Document> = futures::TryStreamExt::try_collect(
        w.h.records
            .db
            .collection::<Document>("_consents")
            .find(doc! { "org": ORG })
            .await
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(kept.len(), 4);
    for d in &kept {
        let mut keys: Vec<&str> = d.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "_id",
                "analytics",
                "at",
                "choice",
                "expireAt",
                "marketing",
                "org",
                "site",
                "visitor"
            ]
        );
    }

    let (st, b) = w.get("/consent").await;
    assert_eq!(st, OK, "{b}");
    assert_eq!(
        b["totals"],
        json!({ "answers": 4, "acceptAll": 1, "rejectAll": 2, "custom": 1, "analytics": 2, "marketing": 1 })
    );
    assert_eq!(b["sites"][0]["key"], "main");
    assert_eq!(b["sites"][0]["enabled"], true);
    assert_eq!(b["sites"][0]["totals"]["answers"], 4);
    assert_eq!(b["recent"].as_array().unwrap().len(), 4);
    assert_eq!(b["recent"][0]["visitor"].as_str().unwrap().len(), 8);
    assert_eq!(w.get("/consent?days=3").await.0, REFUSED);
    // The site that never asked has none.
    let (_, other) = w.get("/consent?days=400").await;
    assert_eq!(other["totals"]["answers"], 4);

    let mut ravi = assistant(&w).await;
    let seen = tool(&mut ravi, "consent_summary", json!({ "days": 7 })).await;
    assert_eq!(seen["totals"]["answers"], 4);
    let off = json!({ "site": s.id, "enabled": false, "reason": "Asked to", "confirm": true });
    let site = tool(&mut ravi, "set_site_consent", off).await;
    assert_eq!(site["values"]["consentBanner"], false);
    let bad = json!({ "site": s.id, "enabled": true, "cookieDomain": "no", "reason": "Asked to", "confirm": true });
    assert!(call(&mut ravi, "set_site_consent", bad).await.is_err());
    let (_, home) = w.at("/").await;
    assert!(!home["html"].as_str().unwrap().contains("data-cms-consent"));
    // The same rules hold for the site's own form.
    let (st, b) = w
        .change(
            "sites",
            &s.id,
            json!({ "consentPolicyUrl": "two words", "consentCookieDomain": "x" }),
        )
        .await;
    assert_eq!(st, REFUSED);
    assert!(
        b["fields"]["consentPolicyUrl"].is_string()
            && b["fields"]["consentCookieDomain"].is_string()
    );
    w.h.drop().await;
}
