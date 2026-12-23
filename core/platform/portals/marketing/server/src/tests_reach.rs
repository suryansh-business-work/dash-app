//! What reaches people outside a message, end to end: app pop-ups and what came of them, the links and buttons of a
//! WhatsApp message, and the card of a link's page.

use crate::link_page::{self, Step};
use crate::media::tests::serve;
use crate::tests::{BROWSER, ORG, World, world};
use crate::util::{instant, now_ms};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};
use tower::ServiceExt;

const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

impl World {
    /// What an app does from the browser of a visitor.
    async fn app_says(&self, path: &str, body: Value) -> StatusCode {
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("/api/p/{ORG}/{path}"))
            .header("content-type", "application/json")
            .header("user-agent", BROWSER)
            .body(Body::from(body.to_string()))
            .unwrap();
        self.h.app.clone().oneshot(req).await.unwrap().status()
    }

    async fn app_asks(&self, query: &str) -> (StatusCode, Value) {
        let path = format!("/api/p/{ORG}/popups?{query}");
        let (s, _, body) = self.public(&path, &[]).await;
        (s, serde_json::from_str(&body).unwrap_or_default())
    }
}

#[tokio::test]
async fn a_popup_shows_on_its_device_to_its_audience() {
    let w = world().await;
    let (list, _) = w.audience().await;
    let start = instant(now_ms() - 60_000);
    let seed = |title: &str, more: Value| {
        let mut v = json!({ "title": title, "kind": "popup", "startAt": start, "status": "live" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let tablet = seed("For tablets", json!({ "device": "tablet" }));
    let tablet = w.seed("notifications", tablet).await;
    let some = seed("For some", json!({ "audience": list, "kind": "in-app" }));
    let some = w.seed("notifications", some).await;

    for (query, shows) in [
        ("platform=ios&device=tablet", json!(tablet)),
        ("platform=ios&device=phone", Value::Null),
        // Without a device the browser's name tells; a native app that names none is a phone.
        ("platform=web", Value::Null),
        ("platform=android", Value::Null),
    ] {
        let (s, v) = w.app_asks(query).await;
        assert_eq!((s, &v["popup"]["id"]), (StatusCode::OK, &shows), "{query}");
        assert_eq!(v["messages"], json!([]), "nobody is signed in");
    }
    for query in ["device=watch", "platform=tv"] {
        assert_eq!(w.app_asks(query).await.0, StatusCode::BAD_REQUEST);
    }
    let key = w
        .ok(&w.owner, Method::GET, "/engagement/app-key", None)
        .await;
    let sign = |email: &str| {
        let key = key["key"].as_str().unwrap();
        crate::engagement::person_signature(key, email)
    };
    for (email, sees) in [("asha@example.com", 1), ("zed@example.com", 0)] {
        let query = format!("email={email}&signature={}", sign(email));
        let (_, v) = w.app_asks(&query).await;
        assert_eq!(v["messages"].as_array().unwrap().len(), sees, "{email}");
    }
    let (s, _) = w.app_asks("email=asha@example.com&signature=no").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // An audience that was deleted has nobody in it.
    let path = format!("/m/audiences/{list}?version=1");
    w.call(&w.owner, Method::DELETE, &path, None).await;
    let query = format!(
        "email=asha@example.com&signature={}",
        sign("asha@example.com")
    );
    assert_eq!(w.app_asks(&query).await.1["messages"], json!([]), "{some}");
    w.h.drop().await;
}

#[tokio::test]
async fn views_presses_and_closes_of_a_popup_are_reported() {
    let w = world().await;
    let start = instant(now_ms() - 60_000);
    let id = w
        .seed(
            "notifications",
            json!({ "title": "Sale", "kind": "popup", "startAt": start, "status": "live" }),
        )
        .await;
    let push = w
        .seed(
            "notifications",
            json!({ "title": "Push", "kind": "push", "body": "Hello all", "status": "draft" }),
        )
        .await;
    let report = format!("/popups/{id}/report");
    let r = w.ok(&w.member, Method::GET, &report, None).await;
    assert_eq!((&r["total"], &r["days"]), (&Value::Null, &json!([])));

    let events = format!("popups/{id}/events");
    for (visitor, kind, platform, device) in [
        ("a", "view", "ios", "tablet"),
        ("a", "view", "ios", "tablet"),
        ("a", "click", "ios", "tablet"),
        ("b", "view", "web", ""),
        ("b", "close", "web", ""),
        ("c", "view", "android", "phone"),
    ] {
        let body =
            json!({ "visitor": visitor, "kind": kind, "platform": platform, "device": device });
        assert_eq!(w.app_says(&events, body).await, StatusCode::OK);
    }
    let r = w.ok(&w.member, Method::GET, &report, None).await;
    let t = &r["total"];
    assert_eq!((&t["people"], &t["shown"]), (&json!(3), &json!(4)));
    assert_eq!((&t["clicked"], &t["closed"]), (&json!(1), &json!(1)));
    assert_eq!(t["clickRate"], json!(33.3));
    assert_eq!(r["days"][0]["people"], 3);
    let keys = |of: &str| -> Vec<String> {
        let rows = r[of].as_array().unwrap().iter();
        rows.map(|x| format!("{}:{}", x["key"].as_str().unwrap(), x["people"]))
            .collect()
    };
    assert_eq!(keys("platforms"), ["android:1", "ios:1", "web:1"]);
    assert_eq!(
        keys("devices"),
        ["phone:2", "tablet:1"],
        "b's browser is a phone"
    );
    // Who closed it does not get it again; who pressed it still does.
    assert_eq!(w.app_asks("visitor=b").await.1["popup"], Value::Null);
    assert_eq!(w.app_asks("visitor=a").await.1["popup"]["id"], id);

    let no = |visitor: &str, kind: &str| json!({ "visitor": visitor, "kind": kind });
    assert_eq!(
        w.app_says(&events, no("a b", "view")).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        w.app_says(&events, no("a", "wave")).await,
        StatusCode::BAD_REQUEST
    );
    let of_push = format!("popups/{push}/events");
    assert_eq!(
        w.app_says(&of_push, no("a", "view")).await,
        StatusCode::NOT_FOUND
    );
    let of_push = format!("/popups/{push}/report");
    w.refused(&w.member, Method::GET, &of_push, None, BAD).await;
    w.foreign(Method::GET, &report, json!({})).await;
    let mut mcp = w.h.mcp().await;
    let r = mcp
        .call("get_popup_report", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(r["total"]["people"], 3);
    w.h.drop().await;
}

#[tokio::test]
async fn links_and_buttons_of_a_whatsapp_message_belong_to_one_person() {
    let w = world().await;
    let (list, people) = w.audience().await;
    w.no_quiet(json!({})).await;
    let path = "/whatsapp/templates";
    let base = w.ok(&w.member, Method::GET, path, None).await["buttonBase"].clone();
    let origin = base.as_str().unwrap().split("/api/").next().unwrap();
    let short = json!({ "label": "Menu", "destination": "https://shop.example.com/menu", "channel": "whatsapp", "medium": "messaging" });
    let (s, short) = w
        .call(&w.member, Method::POST, "/links/new", Some(short))
        .await;
    assert!(s.is_success(), "{short}");
    let menu = short["shortUrl"].as_str().unwrap();
    let buttons = json!([
        { "type": "QUICK_REPLY", "text": "Stop" }, { "type": "URL", "text": "Shop", "url": base }, { "type": "URL", "text": "Menu", "url": menu },
        { "type": "URL", "text": "Site", "url": "https://shop.example.com/" },
    ]);
    let template = json!({ "name": "spring", "status": "approved", "body": "Hi {{1}}, {{2}}", "variables": 2, "buttons": buttons.to_string() });
    let data =
        json!({ "id": "t1", "title": "x", "values": template, "changed": [], "source": null });
    let up = "integrations.templates.updated";
    w.h.send(Envelope::new(
        up,
        "integrations",
        ORG,
        "x@example.com",
        0,
        data,
    ))
    .await;
    let t = w.ok(&w.member, Method::GET, path, None).await["items"][0]["links"].clone();
    assert_eq!((&t[0]["index"], &t[0]["ours"]), (&json!(1), &json!(true)));

    let c = w.seed("campaigns", json!({
        "name": "Spring", "channel": "whatsapp", "audience": list, "template": "spring", "params": "{{first_name}}\nsee https://shop.example.com/new.",
    })).await;
    let launch = format!("/campaigns/{c}/do/launch");
    let v = w.refused(&w.owner, Method::POST, &launch, None, BAD).await;
    assert!(
        v["fields"]["buttonLinks"]
            .as_str()
            .unwrap()
            .contains("“Shop”"),
        "{v}"
    );
    let r =
        w.h.records
            .get(ORG, "campaigns", &c)
            .await
            .unwrap()
            .unwrap();
    let page = crate::campaign_engine::set(vec![(
        "buttonLinks",
        json!("https://shop.example.com/sale"),
    )]);
    crate::common::save(&w.h.records, ORG, "campaigns", &r, page, "sam@acme.com")
        .await
        .unwrap();

    // A test's button works and counts nothing; its text keeps the address as it is.
    let test = format!("/campaigns/{c}/test");
    let to = json!({ "to": ["+91 90000 00000"] });
    w.ok(&w.member, Method::POST, &test, Some(to)).await;
    let tasks =
        w.h.records
            .all(ORG, "tasks", &serde_json::Map::new())
            .await
            .unwrap();
    assert!(
        tasks[0].values["body"]
            .as_str()
            .unwrap()
            .contains("shop.example.com/new.")
    );
    let button = |v: &Value| {
        let all: Value = serde_json::from_str(v.as_str().unwrap()).unwrap();
        assert_eq!(all[0]["index"], 1);
        format!("/api/p/{ORG}/c/{}", all[0]["value"].as_str().unwrap())
    };
    let goes = |h: axum::http::HeaderMap| h["location"].to_str().unwrap().to_owned();
    let (s, h, _) = w
        .public(
            &button(&tasks[0].values["buttonValues"]),
            &[("user-agent", BROWSER)],
        )
        .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    assert!(goes(h).starts_with("https://shop.example.com/sale"));

    w.ok(&w.owner, Method::POST, &launch, None).await;
    crate::campaign_engine::run(&w.h.records, ORG, origin, now_ms())
        .await
        .unwrap();
    let (id, asha) = w.got(&c, &people[0]).await;
    let task = w.values("tasks", asha["task"].as_str().unwrap()).await;
    let body = task["body"].as_str().unwrap();
    assert!(body.starts_with("Asha\nsee ") && body.ends_with('.'));
    let own = body.split("see ").nth(1).unwrap().trim_end_matches('.');
    for link in [
        own[origin.len()..].to_owned(),
        button(&task["buttonValues"]),
    ] {
        let (s, h, _) = w.public(&link, &[("user-agent", BROWSER)]).await;
        assert_eq!(s, StatusCode::SEE_OTHER, "{link}");
        assert!(goes(h).contains("utm_source=whatsapp"));
    }
    w.public(
        &menu[menu.find("/api/").unwrap()..],
        &[("user-agent", BROWSER)],
    )
    .await;
    let d = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/campaigns/{c}/detail"),
            None,
        )
        .await;
    assert_eq!(
        d["links"],
        json!([
            { "url": "https://shop.example.com/new", "clicks": 1, "people": 1 }, { "url": "https://shop.example.com/sale", "clicks": 1, "people": 1 },
        ])
    );
    assert_eq!(
        d["buttons"],
        json!([{ "text": "Menu", "url": menu, "clicks": 1 }, { "text": "Site", "url": "https://shop.example.com/", "clicks": null }])
    );
    let story = format!("/campaign-people/{id}/events");
    let story = w.ok(&w.member, Method::GET, &story, None).await;
    let clicks = story["items"].as_array().unwrap().iter();
    let seen: Vec<&Value> = clicks
        .filter(|i| i["kind"] == "click")
        .map(|i| &i["detail"])
        .collect();
    assert_eq!(seen.len(), 2, "{story}");
    let copy = format!("/campaigns/{c}/duplicate");
    let (_, copy) = w
        .call(&w.member, Method::POST, &copy, Some(json!({})))
        .await;
    let kept = &copy["campaign"]["values"]["buttonLinks"];
    assert_eq!(kept, "https://shop.example.com/sale");
    w.h.drop().await;
}

#[tokio::test]
async fn the_card_of_a_page_is_read_safely() {
    const HTML: &str = "200 OK\r\ncontent-type: text/html; charset=utf-8";
    let page =
        b"<title>Summer menu</title><meta property=og:image content=https://x.example/a.png>";
    let (u, at) = serve("menu", HTML, page.to_vec()).await;
    let Step::Html(html) = link_page::step(&u, &[at]).await.unwrap() else {
        panic!("a page");
    };
    let card = link_page::read(&html, &u);
    assert_eq!(
        (card.title.as_str(), card.site.as_str()),
        ("Summer menu", "files.test")
    );
    let (u, at) = serve("old", "302 Found\r\nlocation: /new", Vec::new()).await;
    let Step::On(next) = link_page::step(&u, &[at]).await.unwrap() else {
        panic!("leads on");
    };
    assert!(next.as_str().ends_with("/new"));
    for (head, says) in [
        ("302 Found\r\nlocation: http://[", "nowhere"),
        ("404 Not Found", "404"),
        ("200 OK\r\ncontent-type: image/png", "no web page"),
    ] {
        let (u, at) = serve("x", head, Vec::new()).await;
        let e = link_page::step(&u, &[at]).await.unwrap_err();
        assert!(format!("{:?}", e.extra).contains(says), "{head}");
    }

    let w = world().await;
    let ask = |url: &str| Some(json!({ "url": url }));
    for inside in ["https://127.0.0.1/", "http://shop.example/", "nothing"] {
        let v = w
            .refused(&w.member, Method::POST, "/links/page", ask(inside), BAD)
            .await;
        assert!(v["fields"]["url"].is_string(), "{v}");
    }
    let eve = w.eve().await;
    let (s, _) = w
        .call(
            &eve,
            Method::POST,
            "/links/page",
            ask("https://shop.example/"),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn nothing_is_counted_for_a_popup_that_is_not_showing() {
    let w = world().await;
    let (now, ago) = (now_ms(), 60_000);
    let seed = |title: &str, more: Value| {
        let mut v = json!({ "title": title, "kind": "popup", "startAt": instant(now - ago), "status": "live" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let live = w
        .seed("notifications", seed("Live", json!({ "platform": "ios" })))
        .await;
    let off = w
        .seed("notifications", seed("Off", json!({ "enabled": false })))
        .await;
    let soon = json!({ "startAt": instant(now + 3_600_000) });
    let soon = w.seed("notifications", seed("Soon", soon)).await;
    let over = json!({ "endAt": instant(now - 1000) });
    let over = w.seed("notifications", seed("Over", over)).await;
    let view = |platform: &str| json!({ "visitor": "a", "kind": "view", "platform": platform, "device": "phone" });
    for id in [&off, &soon, &over] {
        let path = format!("popups/{id}/events");
        assert_eq!(w.app_says(&path, view("ios")).await, StatusCode::NOT_FOUND);
    }
    // It is on show for iOS only.
    let path = format!("popups/{live}/events");
    assert_eq!(
        w.app_says(&path, view("android")).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(w.app_says(&path, view("ios")).await, StatusCode::OK);
    let r = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/popups/{live}/report"),
            None,
        )
        .await;
    assert_eq!(r["total"]["people"], 1);
    for id in [&off, &soon, &over] {
        let r = w
            .ok(
                &w.member,
                Method::GET,
                &format!("/popups/{id}/report"),
                None,
            )
            .await;
        assert_eq!(r["total"], Value::Null);
    }
    w.h.drop().await;
}

#[tokio::test]
async fn pictures_are_rate_limited_and_unknown_organizations_get_no_key() {
    let w = world().await;
    let pic = format!("/api/p/{ORG}/popups/nothing/image");
    let from = |ip: &'static str| [("x-real-ip", ip)];
    for _ in 0..120 {
        let (s, _, _) = w.public(&pic, &from("203.0.113.9")).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
    let (s, _, _) = w.public(&pic, &from("203.0.113.9")).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    let (s, _, _) = w.public(&pic, &from("203.0.113.10")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // A made-up organization is refused, and no key is made for it.
    let signed = "/api/p/ghost-org/popups?email=asha@example.com&signature=00";
    let (s, _, _) = w.public(signed, &[]).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let keys =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(crate::common::SETTINGS);
    let made = keys
        .count_documents(mongodb::bson::doc! { "_id": "app-key:ghost-org" })
        .await
        .unwrap();
    assert_eq!(made, 0);
    w.h.drop().await;
}
