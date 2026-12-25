//! Website campaigns end to end: writing them, what a visitor's browser gets and reports, the leads, the test of
//! versions, the switch for everything, and what people did after a click on a short link.

use super::{LEADS, PEOPLE, STATS, Span, VERSIONS, WebCampaign};
use crate::common::CLICKS;
use crate::journeys::JOURNEYS;
use crate::store;
use crate::tests::{BROWSER, ORG, World, world};
use crate::util::{DAY_MS, HOUR_MS, instant, now_ms, parse_instant};
use axum::http::{Method, StatusCode as S};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use serde_json::{Value, json};

const LIST: &str = "/web-campaigns";

fn popup(more: Value) -> Value {
    let mut v = json!({ "name": "Summer sale", "kind": "popup", "variants": [{ "weight": 50, "title": "Sale", "text": "Half price", "buttonLabel": "Shop", "buttonLink": "/sale" }] });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

impl World {
    async fn web(&self, more: Value) -> Value {
        let body = json!({ "campaign": popup(more) });
        self.ok(&self.owner, Method::POST, LIST, Some(body)).await
    }

    /// A campaign that is on the website; its id.
    async fn web_on(&self, more: Value) -> String {
        let id = self.web(more).await["id"].as_str().unwrap().to_owned();
        let v = self.web_do(&id, "start").await;
        assert_eq!(v["state"], "live", "{v}");
        id
    }

    async fn web_do(&self, id: &str, action: &str) -> Value {
        self.ok(
            &self.owner,
            Method::POST,
            &format!("{LIST}/{id}/{action}"),
            None,
        )
        .await
    }

    async fn shown(&self) -> Value {
        let path = format!("/api/p/{ORG}/web-campaigns");
        let from = [("origin", "https://shop.example.com")];
        let (s, _, b) = self.public(&path, &from).await;
        assert_eq!(s, S::OK, "{b}");
        serde_json::from_str(&b).unwrap()
    }

    /// What the other portals heard of website leads, in order.
    async fn told(&self) -> Vec<Value> {
        let outbox = self.h.records.coll("_outbox");
        let f = doc! { "routingKey": { "$regex": "^marketing[.]website-leads[.]" } };
        let found = outbox.find(f).sort(doc! { "createdAt": 1 }).await.unwrap();
        let all: Vec<Document> = found.try_collect().await.unwrap();
        let read = |d: &Document| {
            let body: Value = serde_json::from_str(d.get_str("body").unwrap()).unwrap();
            let kind = d.get_str("routingKey").unwrap().rsplit('.').next().unwrap();
            json!({ "kind": kind, "data": body["data"] })
        };
        all.iter().map(read).collect()
    }

    async fn docs(&self, coll: &str, f: Document) -> u64 {
        let coll = self.h.records.db.collection::<Document>(coll);
        coll.count_documents(f).await.unwrap()
    }
}

#[test]
fn dates_decide_the_state() {
    let at = |s: &str| parse_instant(s).unwrap();
    let mut c = WebCampaign {
        status: "on".into(),
        starts_at: "2024-12-20T00:00:00Z".into(),
        ends_at: "2025-01-02T00:00:00Z".into(),
        ..WebCampaign::default()
    };
    assert_eq!(c.state(at("2024-12-01T00:00:00Z")), "scheduled");
    assert_eq!(c.state(at("2025-01-01T00:00:00Z")), "live");
    assert_eq!(c.state(at("2025-02-01T00:00:00Z")), "ended");
    c.yearly = true;
    assert_eq!(c.state(at("2026-01-01T00:00:00Z")), "live");
    assert_eq!(c.state(at("2026-06-01T00:00:00Z")), "scheduled");
    assert_eq!(
        c.days(at("2026-06-01T00:00:00Z")).0,
        Some(at("2026-12-20T00:00:00Z"))
    );
    assert_eq!(c.state(at("2024-06-01T00:00:00Z")), "scheduled");
}

#[test]
fn every_kind_keeps_what_it_can_show() {
    let of = |more: Value| {
        serde_json::from_value::<WebCampaign>(popup(more))
            .unwrap()
            .tidy()
    };
    let wrong = |c: &WebCampaign| c.problems().iter().map(|(k, _)| *k).collect::<Vec<_>>();
    let says = json!([{ "weight": 1, "title": "Sale", "video": "https://x.example/a.mp4" }]);
    let ends = "2027-01-02T00:00:00Z";
    let page = of(
        json!({ "kind": "page", "variants": says, "countdown": true, "endsAt": ends, "effect": "lights", "place": "x" }),
    );
    assert_eq!(wrong(&page), Vec::<&str>::new());
    assert_eq!((page.effect.as_str(), page.place.as_str()), ("", ""));
    assert_eq!(page.variants[0].video, "https://x.example/a.mp4");
    // A bar has no room for a video, and a countdown needs an end.
    let bar = of(json!({ "kind": "bottom", "variants": says, "countdown": true }));
    assert_eq!(wrong(&bar), ["countdown"]);
    assert_eq!(bar.variants[0].video, "");
    let first = of(json!({ "kind": "banner" }));
    let second = of(json!({ "kind": "banner", "place": "top-of-shop" }));
    assert_eq!(first.place, "dash-banner");
    assert_ne!(first.slot(), second.slot());
    assert!(!first.over() && page.over());
    assert_eq!(
        wrong(&of(json!({ "kind": "banner", "place": "#a b" }))),
        ["place"]
    );
    let look = of(
        json!({ "kind": "look", "accent": "#c2185b", "effect": "snow", "logo": "http://x.example/a.png" }),
    );
    assert_eq!(wrong(&look), ["effect", "logo"]);
    let video = json!([{ "weight": 1, "title": "Sale", "video": "/a.mp4" }]);
    assert_eq!(wrong(&of(json!({ "variants": video }))), ["variants"]);
}

#[test]
fn a_festival_that_moves_shows_on_each_of_its_dates() {
    let at = |s: &str| parse_instant(s).unwrap();
    let span = |a: &str, b: &str| Span {
        starts_at: a.into(),
        ends_at: b.into(),
    };
    let mut c = WebCampaign {
        name: "Diwali".into(),
        status: "on".into(),
        starts_at: "2026-11-01T00:00:00Z".into(),
        ends_at: "2026-11-09T00:00:00Z".into(),
        dates: vec![
            span("2028-10-10T00:00:00Z", "2028-10-18T00:00:00Z"),
            span("2027-10-22T00:00:00Z", "2027-10-30T00:00:00Z"),
        ],
        ..WebCampaign::default()
    };
    for (now, state, year) in [
        ("2026-10-01T00:00:00Z", "scheduled", "2026"),
        ("2026-11-05T00:00:00Z", "live", "2026"),
        ("2027-01-01T00:00:00Z", "scheduled", "2027"),
        ("2027-10-25T00:00:00Z", "live", "2027"),
        ("2028-10-12T00:00:00Z", "live", "2028"),
        ("2029-01-01T00:00:00Z", "ended", "2028"),
    ] {
        assert_eq!(c.state(at(now)), state, "{now}");
        assert!(
            instant(c.days(at(now)).0.unwrap()).starts_with(year),
            "{now}"
        );
    }
    let wrong = |c: &WebCampaign| c.problems().iter().any(|(k, _)| *k == "dates");
    assert!(!wrong(&c));
    c.yearly = true;
    assert!(wrong(&c));
    c.yearly = false;
    c.dates
        .push(span("2030-01-02T00:00:00Z", "2030-01-01T00:00:00Z"));
    assert!(wrong(&c));
    c.dates.truncate(1);
    c.ends_at = String::new();
    c.max_views = 101;
    assert!(wrong(&c) && c.problems().iter().any(|(k, _)| *k == "maxViews"));
}

#[tokio::test]
async fn visitors_get_the_time_that_is_left_and_one_banner_a_place() {
    let w = world().await;
    let end = instant((now_ms() / 1000 + 3600) * 1000);
    w.web_on(json!({ "name": "Shop", "kind": "banner", "endsAt": end, "countdown": true }))
        .await;
    w.web_on(json!({ "name": "Home", "kind": "banner", "place": "home-top" }))
        .await;
    let v = w.shown().await;
    let all = v["items"].as_array().unwrap();
    let at = |place: &str| all.iter().find(|i| i["place"] == place).unwrap();
    assert_eq!(at("dash-banner")["until"], json!(end));
    assert_eq!(at("home-top")["until"], Value::Null);
    let visit = json!({ "page": "/", "device": "desktop" });
    let v = w
        .ok(&w.member, Method::POST, "/web-visit", Some(visit))
        .await;
    assert_eq!(v["shows"].as_array().unwrap().len(), 2, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn campaigns_are_checked_kept_and_put_on() {
    let w = world().await;
    let bad = json!({ "campaign": {
        "name": "", "kind": "nope", "startsAt": "soon", "endsAt": "", "yearly": true, "pages": ["shop"], "exceptPages": ["/a b"], "device": "tv",
        "trigger": "scroll", "triggerValue": 101, "againHours": -1, "priority": 101, "variants": [],
    } });
    let e = w
        .refused(
            &w.owner,
            Method::POST,
            LIST,
            Some(bad),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    for k in [
        "name",
        "kind",
        "startsAt",
        "yearly",
        "pages",
        "exceptPages",
        "device",
        "triggerValue",
        "againHours",
        "priority",
        "variants",
    ] {
        assert!(e["fields"][k].is_string(), "{k}: {e}");
    }
    let one = |v: Value| json!([v]);
    for (field, more) in [
        (
            "variants",
            json!({ "variants": one(json!({ "weight": 0, "title": "A" })) }),
        ),
        (
            "variants",
            json!({ "variants": one(json!({ "weight": 1 })) }),
        ),
        (
            "variants",
            json!({ "variants": one(json!({ "weight": 1, "title": "x".repeat(121) })) }),
        ),
        (
            "variants",
            json!({ "variants": one(json!({ "weight": 1, "title": "A", "buttonLabel": "Go" })) }),
        ),
        (
            "variants",
            json!({ "variants": one(json!({ "weight": 1, "title": "A", "buttonLabel": "Go", "buttonLink": "javascript:alert(1)" })) }),
        ),
        (
            "variants",
            json!({ "variants": one(json!({ "weight": 1, "title": "A", "image": "http://x.example/a.png" })) }),
        ),
        (
            "variants",
            json!({ "variants": one(json!({ "weight": 1, "title": "A", "color": "red" })) }),
        ),
        ("trigger", json!({ "trigger": "magic" })),
        ("form", json!({ "form": { "on": true } })),
        ("accent", json!({ "kind": "look" })),
        (
            "endsAt",
            json!({ "startsAt": instant(now_ms()), "endsAt": instant(now_ms() - DAY_MS) }),
        ),
    ] {
        let body = json!({ "campaign": popup(more.clone()) });
        let e = w
            .refused(
                &w.owner,
                Method::POST,
                LIST,
                Some(body),
                S::UNPROCESSABLE_ENTITY,
            )
            .await;
        assert!(e["fields"][field].is_string(), "{field} {more}: {e}");
    }

    let more = json!({ "status": "on", "pages": [" /shop/* ", "/shop/*", ""], "variants": [
        { "id": "b", "weight": 1, "title": "One" }, { "weight": 1, "title": "Two" },
    ] });
    let c = w.web(more).await;
    assert_eq!(
        (&c["state"], &c["pages"]),
        (&json!("draft"), &json!(["/shop/*"]))
    );
    assert_eq!(
        (&c["variants"][0]["id"], &c["variants"][1]["id"]),
        (&json!("b"), &json!("a"))
    );
    let id = c["id"].as_str().unwrap();
    let path = format!("{LIST}/{id}");
    for (action, why) in [("pause", S::CONFLICT), ("odd", S::UNPROCESSABLE_ENTITY)] {
        w.refused(
            &w.owner,
            Method::POST,
            &format!("{path}/{action}"),
            None,
            why,
        )
        .await;
    }
    assert_eq!(w.web_do(id, "start").await["state"], "live");
    w.refused(
        &w.owner,
        Method::POST,
        &format!("{path}/start"),
        None,
        S::CONFLICT,
    )
    .await;
    w.refused(
        &w.owner,
        Method::POST,
        &format!("{path}/remove"),
        None,
        S::CONFLICT,
    )
    .await;

    // A change keeps what it was; a stale one is refused; what it was comes back.
    let rev = w.ok(&w.member, Method::GET, &path, None).await["campaign"]["rev"].clone();
    let next = json!({ "campaign": popup(json!({ "name": "Winter sale" })), "rev": rev });
    let c = w.ok(&w.owner, Method::PUT, &path, Some(next.clone())).await;
    assert_eq!(
        (&c["name"], &c["state"]),
        (&json!("Winter sale"), &json!("live"))
    );
    w.refused(&w.owner, Method::PUT, &path, Some(next), S::CONFLICT)
        .await;
    let d = w.ok(&w.owner, Method::GET, &path, None).await;
    let version = d["versions"][0]["id"].as_str().unwrap();
    assert_eq!(d["versions"][0]["name"], "Summer sale");
    let other = w.web(json!({ "name": "Other" })).await;
    let other = other["id"].as_str().unwrap();
    w.refused(
        &w.owner,
        Method::POST,
        &format!("{LIST}/{other}/versions/{version}"),
        None,
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    let c = w.web_do(id, &format!("versions/{version}")).await;
    assert_eq!(
        (&c["name"], &c["state"]),
        (&json!("Summer sale"), &json!("live"))
    );
    for n in 0..12 {
        let body = json!({ "campaign": popup(json!({ "name": format!("N{n}") })) });
        w.ok(&w.owner, Method::PUT, &path, Some(body)).await;
    }
    assert_eq!(w.docs(VERSIONS, doc! { "data.campaign": id }).await, 10);

    // Two at one place are named, until one of them moves away.
    let both = w
        .web_on(json!({ "name": "Second", "pages": ["/shop/cart"] }))
        .await;
    let v = w
        .ok(&w.owner, Method::GET, &format!("{LIST}/{both}"), None)
        .await;
    assert_eq!(v["campaign"]["meets"][0]["id"], id);

    let copy = w.web_do(id, "copy").await;
    assert_eq!(
        (&copy["name"], &copy["state"]),
        (&json!("N11 (copy)"), &json!("draft"))
    );
    assert_eq!(w.web_do(id, "pause").await["state"], "paused");
    assert_eq!(w.web_do(id, "stop").await["state"], "ended");
    w.refused(
        &w.owner,
        Method::POST,
        &format!("{path}/stop"),
        None,
        S::CONFLICT,
    )
    .await;
    w.refused(
        &w.member,
        Method::POST,
        &format!("{path}/remove"),
        None,
        S::FORBIDDEN,
    )
    .await;
    w.web_do(id, "remove").await;
    w.refused(&w.owner, Method::GET, &path, None, S::NOT_FOUND)
        .await;
    assert_eq!(w.docs(VERSIONS, doc! { "data.campaign": id }).await, 0);

    let past =
        json!({ "startsAt": instant(now_ms() - 3 * DAY_MS), "endsAt": instant(now_ms() - DAY_MS) });
    let old = w.web(past).await;
    let path = format!("{LIST}/{}/start", old["id"].as_str().unwrap());
    w.refused(&w.owner, Method::POST, &path, None, S::UNPROCESSABLE_ENTITY)
        .await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_visitor_sees_what_is_live_and_it_is_counted() {
    let w = world().await;
    let (s, h, js) = w.public(&format!("/api/p/{ORG}/site.js"), &[]).await;
    assert_eq!(s, S::OK);
    assert!(
        h["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/javascript")
    );
    assert_eq!(h["access-control-allow-origin"], "*");
    assert!(js.contains("dashMarketing"));

    let two = json!([{ "weight": 1, "title": "One" }, { "weight": 1, "title": "Two" }]);
    let id = w.web_on(json!({ "variants": two, "priority": 10 })).await;
    let bar = w
        .web_on(json!({ "kind": "bar", "name": "Bar", "priority": 90 }))
        .await;
    w.web(json!({ "name": "Only a draft" })).await;
    let later = json!({ "startsAt": instant(now_ms() + DAY_MS) });
    let later = w.web(later).await;
    let v = w.web_do(later["id"].as_str().unwrap(), "start").await;
    assert_eq!(v["state"], "scheduled");
    let v = w.shown().await;
    assert_eq!(v["maxPerVisit"], 1);
    assert_eq!(v["items"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["items"][0]["id"], json!(bar));
    assert!(v["items"][0]["name"].is_null());
    w.shown().await;

    let ev =
        |variant: &str, kind: &str| json!({ "campaign": id, "variant": variant, "kind": kind });
    let path = format!("{ORG}/web-events");
    let say = |visitor: &str, events: Value| json!({ "visitor": visitor, "page": "/shop?x=1", "events": events });
    let (s, v) = w
        .app(&path, say("v1", json!([ev("a", "view"), ev("a", "click"), ev("z", "view"), ev("a", "odd"), { "kind": "error" }])))
        .await;
    assert_eq!((s, &v["kept"]), (S::OK, &json!(3)));
    w.app(&path, say("v1", json!([ev("a", "view"), ev("a", "close")])))
        .await;
    w.app(&path, say("", json!([ev("b", "view")]))).await;
    assert_eq!(w.docs(PEOPLE, doc! { "campaign": &id }).await, 1);
    let d = w
        .ok(&w.member, Method::GET, &format!("{LIST}/{id}?days=7"), None)
        .await;
    let t = &d["total"];
    assert_eq!(
        (&t["views"], &t["people"], &t["clicks"], &t["closes"]),
        (&json!(3), &json!(1), &json!(1), &json!(1))
    );
    assert_eq!(
        (&d["pages"][0]["page"], &d["pages"][0]["views"]),
        (&json!("/shop"), &json!(3))
    );
    assert_eq!(d["days"].as_array().unwrap().len(), 7);
    assert_eq!(d["viewsByDay"][6], 3);
    assert_eq!((&d["leader"], &d["sure"]), (&json!("a"), &json!(false)));
    let l = w.ok(&w.member, Method::GET, LIST, None).await;
    let mine = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(id));
    assert_eq!(mine.unwrap()["figures"]["views"], 3);

    // One version wins: everybody gets it, until the test goes on.
    let win = format!("{LIST}/{id}/winner");
    w.refused(
        &w.owner,
        Method::POST,
        &format!("{win}/d"),
        None,
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    w.ok(&w.owner, Method::POST, &format!("{win}/b"), None)
        .await;
    let v = w.shown().await;
    assert_eq!(v["items"][1]["variants"].as_array().unwrap().len(), 1);
    assert_eq!(v["items"][1]["variants"][0]["id"], "b");
    assert_eq!(w.web_do(&id, "test").await["winner"], "");

    // The switch for everything.
    let safety = "/web-safety";
    let v = w.ok(&w.member, Method::GET, safety, None).await;
    assert_eq!(
        (&v["live"], &v["errors"], &v["seenOn"]),
        (&json!(2), &json!(1), &json!("shop.example.com"))
    );
    let e = json!({ "off": true, "reason": "", "maxPerVisit": 9 });
    let e = w.refused(
        &w.owner,
        Method::PUT,
        safety,
        Some(e),
        S::UNPROCESSABLE_ENTITY,
    );
    let e = e.await;
    assert!(e["fields"]["reason"].is_string() && e["fields"]["maxPerVisit"].is_string());
    let off = json!({ "off": true, "reason": "It covers the menu", "maxPerVisit": 2 });
    w.refused(
        &w.member,
        Method::PUT,
        safety,
        Some(off.clone()),
        S::FORBIDDEN,
    )
    .await;
    let v = w.ok(&w.owner, Method::PUT, safety, Some(off)).await;
    assert_eq!((&v["off"], &v["maxPerVisit"]), (&json!(true), &json!(2)));
    assert_eq!(w.shown().await["items"], json!([]));
    let (_, v) = w.app(&path, say("v2", json!([ev("a", "view")]))).await;
    assert_eq!(v["kept"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_form_becomes_a_lead_and_a_contact() {
    let w = crate::tests::world_of(true).await;
    let form = json!({ "on": true, "askName": true, "askPhone": true, "askMessage": true, "consent": "Send me offers", "thanks": "See you soon" });
    let id = w.web_on(json!({ "form": form })).await;
    let path = format!("{ORG}/web-leads");
    let sent = |more: Value| {
        let mut v = json!({ "campaign": id, "variant": "a", "name": "Asha", "email": " Asha@Example.com", "phone": "+91 98765 43210", "message": " Do you cater? ", "consent": true, "page": "/shop#top" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let (s, e) = w
        .app(
            &path,
            sent(json!({ "name": "", "email": "x", "phone": "1", "message": "x".repeat(2001), "consent": false })),
        )
        .await;
    assert_eq!(s, S::UNPROCESSABLE_ENTITY);
    for k in ["name", "email", "phone", "message", "consent"] {
        assert!(e["fields"][k].is_string(), "{k}: {e}");
    }
    assert_eq!(
        w.app(&path, sent(json!({ "campaign": "x" }))).await.0,
        S::NOT_FOUND
    );
    // A machine that fills the hidden field hears thanks, and nothing is kept.
    let (s, v) = w.app(&path, sent(json!({ "website": "spam" }))).await;
    assert_eq!((s, &v["thanks"]), (S::OK, &json!("See you soon")));
    assert_eq!(w.docs(LEADS, doc! {}).await, 0);

    assert_eq!(w.app(&path, sent(json!({}))).await.0, S::OK);
    let people = w.rows("contacts").await;
    assert_eq!(people.len(), 1);
    assert_eq!(
        (&people[0]["email"], &people[0]["origin"]),
        (&json!("asha@example.com"), &json!("website"))
    );
    let leads = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/web-leads?campaign={id}"),
            None,
        )
        .await;
    let lead = &leads["items"][0];
    assert_eq!(
        (&lead["page"], &lead["consent"], &lead["times"]),
        (&json!("/shop"), &json!("Send me offers"), &json!(1))
    );
    let one = format!("/web-leads/{}", lead["id"].as_str().unwrap());
    let v = w
        .ok(&w.member, Method::POST, &format!("{one}/done"), None)
        .await;
    assert_eq!(v["handled"], true);

    // Again: one lead, back on the list, still one contact.
    w.app(&path, sent(json!({ "name": "Asha R", "variant": "zz" })))
        .await;
    let v = w.ok(&w.member, Method::GET, "/web-leads", None).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    let lead = &v["items"][0];
    assert_eq!(
        (&lead["times"], &lead["handled"], &lead["name"]),
        (&json!(2), &json!(false), &json!("Asha R"))
    );
    assert_eq!(w.rows("contacts").await.len(), 1);
    let d = w
        .ok(&w.owner, Method::GET, &format!("{LIST}/{id}"), None)
        .await;
    assert_eq!(d["total"]["leads"], 1);
    let fresh = super::new_leads(&w.h.records, ORG, now_ms() - HOUR_MS).await;
    assert_eq!(fresh.unwrap().len(), 1);

    let gone = format!("{one}/remove");
    w.refused(&w.member, Method::POST, &gone, None, S::FORBIDDEN)
        .await;
    w.ok(&w.owner, Method::POST, &gone, None).await;
    w.refused(&w.owner, Method::POST, &gone, None, S::NOT_FOUND)
        .await;
    // The other portals heard each of it once, without what the person agreed to.
    let told = w.told().await;
    let kinds: Vec<&str> = told.iter().map(|t| t["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["created", "updated", "deleted"]);
    let first = &told[0]["data"];
    assert_eq!(first["values"]["message"], "Do you cater?");
    assert_eq!(first["values"]["email"], "asha@example.com");
    assert_eq!(first["values"]["campaignName"], "Summer sale");
    assert!(first["values"]["consent"].is_null());
    assert_eq!(told[2]["data"]["id"], first["id"]);
    assert_eq!(told[2]["data"]["values"], json!({}));
    // Stopping closes the form; deleting takes the figures along.
    w.web_do(&id, "stop").await;
    assert_eq!(w.app(&path, sent(json!({}))).await.0, S::NOT_FOUND);
    w.web_do(&id, "remove").await;
    assert_eq!(w.docs(STATS, doc! { "campaign": &id }).await, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn what_followed_a_click() {
    let w = world().await;
    let link = json!({ "label": "Bio", "destination": "https://shop.example.com/", "code": "bio", "kind": "short", "channel": "direct", "medium": "social", "active": true, "utmSource": "x", "utmMedium": "y", "clicks": 0 });
    let link = w.seed("links", link).await;
    let path = format!("/api/r/{ORG}/bio");
    let agent = ("user-agent", BROWSER);
    let click = async |more: &[(&str, &str)]| -> String {
        let mut all = vec![agent];
        all.extend_from_slice(more);
        let (s, h, b) = w.public(&path, &all).await;
        assert!(s.is_redirection(), "{s} {b}");
        let to = h["location"].to_str().unwrap();
        to.split("dlc=").nth(1).unwrap_or_default().to_owned()
    };
    let one = click(&[]).await;
    assert_eq!(one.len(), 32);
    click(&[]).await;
    let private = click(&[("sec-gpc", "1")]).await;
    let to = format!("{ORG}/journeys");
    let say = async |click: &str, kind: &str, value: Value| {
        w.app(
            &to,
            json!({ "click": click, "kind": kind, "page": "/done?a=1", "value": value }),
        )
        .await
    };
    assert_eq!(say(&one, "odd", Value::Null).await.0, S::BAD_REQUEST);
    assert_eq!(say(&one, "order", json!(-1)).await.0, S::BAD_REQUEST);
    for unknown in ["nope", &private] {
        assert_eq!(say(unknown, "visit", Value::Null).await.1["kept"], false);
    }
    for (kind, value) in [
        ("visit", Value::Null),
        ("visit", Value::Null),
        ("order", json!(1200.5)),
        ("order", json!(99.5)),
    ] {
        assert_eq!(say(&one, kind, value).await.1["kept"], true);
    }
    let of = format!("/links/{link}/journeys");
    let v = w.ok(&w.member, Method::GET, &of, None).await;
    assert_eq!((&v["clicks"], &v["value"]), (&json!(3), &json!(1300.0)));
    assert_eq!(
        v["funnel"][0],
        json!({ "kind": "visit", "clicks": 1, "share": 33.3 })
    );
    assert_eq!(
        (&v["funnel"][1]["clicks"], &v["funnel"][3]["clicks"]),
        (&json!(0), &json!(1))
    );
    let rows = v["rows"].as_array().unwrap();
    let mine = rows.iter().find(|r| r["id"] == json!(one)).unwrap();
    assert_eq!(mine["steps"].as_array().unwrap().len(), 4);
    assert_eq!(mine["steps"][0]["page"], "/done");
    assert!(rows.iter().any(|r| r["private"] == true));
    let v = w
        .ok(&w.member, Method::GET, &format!("{of}?days=1"), None)
        .await;
    assert_eq!(v["clicks"], 3);

    // A click has room for 50 things; one of long ago for nothing; erasing the clicks erases what followed.
    for _ in 0..46 {
        say(&one, "visit", Value::Null).await;
    }
    assert_eq!(say(&one, "visit", Value::Null).await.1["kept"], false);
    let clicks = w.h.records.db.collection::<Document>(CLICKS);
    let long_ago = doc! { "$set": { "at": now_ms() - 31 * DAY_MS } };
    clicks
        .update_one(doc! { "_id": &one }, long_ago)
        .await
        .unwrap();
    assert_eq!(say(&one, "visit", Value::Null).await.1["kept"], false);
    w.ok(
        &w.owner,
        Method::POST,
        &format!("/links/{link}/erase"),
        None,
    )
    .await;
    assert_eq!(w.docs(JOURNEYS, doc! { "orgId": ORG }).await, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn over_mcp() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let why = "asked by the owner";
    let c = mcp
        .call(
            "save_web_campaign",
            json!({ "org": ORG, "reason": why, "campaign": popup(json!({})) }),
        )
        .await
        .unwrap();
    let id = c["id"].as_str().unwrap().to_owned();
    let edit = json!({ "org": ORG, "reason": why, "web_campaign_id": id, "campaign": popup(json!({ "name": "Big sale" })) });
    assert_eq!(
        mcp.call("save_web_campaign", edit).await.unwrap()["name"],
        "Big sale"
    );
    let act = |action: &str| json!({ "org": ORG, "reason": why, "confirm": true, "web_campaign_id": id, "action": action });
    let blind = json!({ "org": ORG, "reason": why, "web_campaign_id": id, "action": "start" });
    assert!(mcp.call("change_web_campaign", blind).await.is_err());
    assert_eq!(
        mcp.call("change_web_campaign", act("start")).await.unwrap()["state"],
        "live"
    );
    let pick = json!({ "org": ORG, "reason": why, "confirm": true, "web_campaign_id": id, "version": "a" });
    assert_eq!(
        mcp.call("pick_web_campaign_version", pick).await.unwrap()["winner"],
        "a"
    );
    let org = json!({ "org": ORG });
    let l = mcp.call("list_web_campaigns", org.clone()).await.unwrap();
    assert_eq!(l["items"].as_array().unwrap().len(), 1);
    let d = mcp
        .call(
            "get_web_campaign",
            json!({ "org": ORG, "web_campaign_id": id }),
        )
        .await;
    assert_eq!(d.unwrap()["campaign"]["name"], "Big sale");
    let lead = super::results::Lead {
        campaign: id.clone(),
        email: "a@example.com".into(),
        ..Default::default()
    };
    let lead = store::add(&w.h.records, ORG, lead, "t").await.unwrap();
    let l = mcp.call("list_web_leads", org.clone()).await.unwrap();
    assert_eq!(l["items"][0]["email"], "a@example.com");
    let done = json!({ "org": ORG, "reason": why, "lead_id": lead.id, "handled": true });
    assert_eq!(
        mcp.call("handle_web_lead", done).await.unwrap()["handled"],
        true
    );
    let set = |off: bool| json!({ "org": ORG, "reason": why, "confirm": true, "off": off, "max_per_visit": 1 });
    let v = mcp.call("update_website_safety", set(true)).await.unwrap();
    assert_eq!(v["reason"], why);
    let v = mcp.call("update_website_safety", set(false)).await.unwrap();
    assert_eq!(v["reason"], "");
    assert_eq!(
        mcp.call("get_website_safety", org).await.unwrap()["off"],
        false
    );
    assert_eq!(
        mcp.call("change_web_campaign", act("copy")).await.unwrap()["state"],
        "draft"
    );
    mcp.call("change_web_campaign", act("stop")).await.unwrap();
    mcp.call("change_web_campaign", act("remove"))
        .await
        .unwrap();
    w.h.drop().await;
}

#[tokio::test]
async fn a_visit_is_tried_before_anybody_sees_it() {
    let w = world().await;
    let day = |n: i64| instant(now_ms() + n * DAY_MS);
    let top = w
        .web_on(json!({ "name": "Top", "priority": 90, "trigger": "exit", "endsAt": day(1) }))
        .await;
    w.web_on(json!({ "name": "Low", "priority": 10 })).await;
    w.web_on(json!({ "name": "Card", "kind": "card", "trigger": "delay", "triggerValue": 5 }))
        .await;
    let bar = json!({ "name": "Bar", "kind": "bar", "pages": ["/shop/*", "/"], "exceptPages": ["/shop/pay"], "device": "mobile", "trigger": "scroll", "triggerValue": 30 });
    let bar = w.web_on(bar).await;
    let late = json!({ "name": "Late", "kind": "bar", "startsAt": day(5), "endsAt": day(9) });
    w.ok(
        &w.owner,
        Method::POST,
        LIST,
        Some(json!({ "campaign": popup(late) })),
    )
    .await;
    let visit = |more: Value| {
        let w = &w;
        async move {
            w.ok(&w.member, Method::POST, "/web-visit", Some(more))
                .await
        }
    };
    let names = |v: &Value| -> Vec<String> {
        let all = v["shows"].as_array().unwrap().iter();
        all.map(|s| s["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let why = |v: &Value, name: &str| -> String {
        let mut all = v["away"].as_array().unwrap().iter();
        let one = all.find(|a| a["name"] == name).unwrap();
        one["why"].as_str().unwrap().to_owned()
    };
    // One pop-up or card a visit: the card comes first, as nobody leaves before five seconds.
    let v = visit(json!({})).await;
    assert_eq!(names(&v), ["Card"]);
    assert!(why(&v, "Low").starts_with("Top takes this place"));
    assert!(why(&v, "Top").starts_with("One visit gets 1"));
    assert_eq!(why(&v, "Bar"), "It is for phones only");
    assert_eq!(why(&v, "Late"), "It is a draft");
    let v = visit(json!({ "page": "/shop/", "device": "mobile", "closed": [top] })).await;
    assert_eq!(names(&v), ["Low", "Bar"]);
    assert_eq!(v["shows"][1]["when"], "After 30% of the page was scrolled");
    assert!(why(&v, "Top").contains("comes back after 168 hours"));
    let v = visit(json!({ "page": "/shop/pay", "device": "mobile" })).await;
    assert_eq!(why(&v, "Bar"), "It never shows on this page");
    let v = visit(json!({ "page": "/other", "device": "mobile", "at": day(6) })).await;
    assert_eq!(why(&v, "Bar"), "It shows on other pages");
    assert_eq!(why(&v, "Top"), "Its last day is over");
    for bad in [
        json!({ "page": "x" }),
        json!({ "device": "tv" }),
        json!({ "at": "soon" }),
    ] {
        w.refused(
            &w.member,
            Method::POST,
            "/web-visit",
            Some(bad),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    }

    // Starting a draft, with what it would meet.
    let all = w.ok(&w.member, Method::GET, LIST, None).await;
    let late = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Late")
        .unwrap();
    assert_eq!(late["meets"][0]["name"], "Bar");
    let tried = json!({ "device": "mobile", "at": day(6), "started": late["id"], "closed": [bar] });
    assert!(names(&visit(tried).await).contains(&"Late".to_owned()));

    // What to look at.
    let twin = json!({ "name": "Twin", "kind": "bar", "pages": ["/"], "againHours": 0, "startsAt": day(-1), "variants": [{ "weight": 1, "title": "x", "buttonLabel": "Go", "buttonLink": "http://x.example.com" }] });
    let twin = w.web(twin).await["id"].as_str().unwrap().to_owned();
    let text = |v: &Value| v["items"].to_string();
    let v = w.ok(&w.member, Method::GET, "/web-issues", None).await;
    for part in [
        "still a draft",
        "without https",
        "within three days",
        "Top shows in its place",
        "has not been seen",
    ] {
        assert!(text(&v).contains(part), "{part}: {v}");
    }
    w.web_do(&twin, "start").await;
    let coll = w.h.records.db.collection::<Document>(super::CAMPAIGNS);
    let old = doc! { "$set": { "at": now_ms() - 9 * DAY_MS } };
    coll.update_one(doc! { "_id": &twin }, old).await.unwrap();
    let v = w.ok(&w.member, Method::GET, "/web-issues", None).await;
    assert!(text(&v).contains("the same priority"), "{v}");
    let off = json!({ "off": true, "reason": "maintenance", "maxPerVisit": 1 });
    w.ok(&w.owner, Method::PUT, "/web-safety", Some(off)).await;
    let mut mcp = w.h.mcp().await;
    let v = mcp.call(
        "simulate_website_visit",
        json!({ "org": ORG, "closed": [twin] }),
    );
    let v = v.await.unwrap();
    assert!(names(&v).is_empty() && why(&v, "Card").starts_with("Everything is switched off"));
    let v = visit(json!({ "closed": [twin], "device": "mobile" })).await;
    assert!(why(&v, "Twin").ends_with("never comes back"));
    let v = mcp
        .call("list_website_issues", json!({ "org": ORG }))
        .await
        .unwrap();
    assert!(
        v["items"][0]["text"]
            .as_str()
            .unwrap()
            .contains("switched off")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn members_write_drafts_and_ask_before_they_show() {
    let w = world().await;
    let body = json!({ "campaign": popup(json!({})) });
    let c = w
        .ok(&w.member, Method::POST, LIST, Some(body.clone()))
        .await;
    let id = c["id"].as_str().unwrap();
    let path = format!("{LIST}/{id}");
    for action in ["start", "pause", "stop", "remove", "test"] {
        let path = format!("{path}/{action}");
        w.refused(&w.member, Method::POST, &path, None, S::FORBIDDEN)
            .await;
    }
    w.ok(&w.member, Method::PUT, &path, Some(body.clone()))
        .await;
    let ask = format!("{path}/ask");
    let note = json!({ "note": "For Monday", "reviewer": "boss" });
    let e = w
        .refused(
            &w.member,
            Method::POST,
            &ask,
            Some(note),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(e["fields"]["reviewer"].is_string(), "{e}");
    let note = json!({ "note": "For Monday", "reviewer": "owner@acme.com" });
    let asked = w
        .ok(&w.member, Method::POST, &ask, Some(note.clone()))
        .await;
    assert_eq!(asked["campaign"]["state"], "waiting");
    let a = &asked["approval"]["values"];
    assert_eq!(
        (&a["kind"], &a["work"]),
        (&json!("web-campaign"), &json!(id))
    );
    let says = a["details"].as_str().unwrap();
    assert!(
        says.contains("For Monday") && says.contains("Sale"),
        "{says}"
    );
    assert_eq!(w.shown().await["items"], json!([]));

    // Nothing changes while it waits.
    for (method, path, body) in [
        (Method::POST, ask.clone(), Some(json!({}))),
        (Method::PUT, path.clone(), Some(body.clone())),
        (Method::POST, format!("{path}/remove"), None),
        (Method::POST, format!("{path}/pause"), None),
    ] {
        w.refused(&w.owner, method, &path, body, S::CONFLICT).await;
    }

    // Changes wanted, then a yes: it is on the website.
    let decide = async |approval: &Value, decision: &str| {
        let path = format!("/approvals/{}/decide", approval["id"].as_str().unwrap());
        let body = json!({ "decision": decision, "note": "Say until when" });
        w.ok(&w.owner, Method::POST, &path, Some(body)).await
    };
    let d = decide(&asked["approval"], "changes-requested").await;
    assert_eq!(d["work"]["state"], "draft");
    let asked = w.ok(&w.member, Method::POST, &ask, Some(json!({}))).await;
    let d = decide(&asked["approval"], "approved").await;
    assert_eq!(
        (&d["work"]["state"], &d["approval"]["values"]["status"]),
        (&json!("live"), &json!("approved"))
    );
    assert_eq!(w.shown().await["items"].as_array().unwrap().len(), 1);

    // What is on the website is for owners; members work on a copy.
    for (method, path) in [
        (Method::PUT, path.clone()),
        (Method::POST, format!("{path}/versions/v")),
    ] {
        w.refused(&w.member, method, &path, Some(body.clone()), S::FORBIDDEN)
            .await;
    }
    let path = format!("{path}/copy");
    let copy = w.ok(&w.member, Method::POST, &path, None).await;
    assert_eq!(copy["state"], "draft");

    // Starting one that waits approves it, and who asked may take a request back.
    let id = copy["id"].as_str().unwrap().to_owned();
    let ask = format!("{LIST}/{id}/ask");
    let asked = w.ok(&w.member, Method::POST, &ask, Some(json!({}))).await;
    let back = format!(
        "/approvals/{}/withdraw",
        asked["approval"]["id"].as_str().unwrap()
    );
    let r = w.ok(&w.member, Method::POST, &back, None).await;
    assert_eq!(r["work"]["state"], "draft");
    let asked = w.ok(&w.member, Method::POST, &ask, Some(json!({}))).await;
    assert_eq!(w.web_do(&id, "start").await["state"], "live");
    let a = asked["approval"]["id"].as_str().unwrap();
    let v = w.values("approvals", a).await;
    assert_eq!(
        (&v["status"], &v["note"]),
        (&json!("approved"), &json!("Started"))
    );

    // One whose days are over cannot be asked for.
    let past =
        json!({ "startsAt": instant(now_ms() - 3 * DAY_MS), "endsAt": instant(now_ms() - DAY_MS) });
    let old = w.web(past).await["id"].as_str().unwrap().to_owned();
    let path = format!("{LIST}/{old}/ask");
    w.refused(
        &w.member,
        Method::POST,
        &path,
        Some(json!({})),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;

    // AI clients ask and take back too.
    let fresh = w.web(json!({})).await["id"].clone();
    let mut mcp = w.h.mcp().await;
    let why = "asked by the owner";
    let args = json!({ "org": ORG, "reason": why, "web_campaign_id": fresh, "note": "Look" });
    let r = mcp.call("submit_web_campaign_for_approval", args).await;
    let approval = r.unwrap()["approval"]["id"].clone();
    let args = json!({ "org": ORG, "reason": why, "approval_id": approval });
    let r = mcp.call("withdraw_approval", args).await.unwrap();
    assert_eq!(r["work"]["state"], "draft");

    // Another organization reaches none of it.
    w.foreign(Method::POST, &ask, json!({})).await;
    w.h.drop().await;
}
