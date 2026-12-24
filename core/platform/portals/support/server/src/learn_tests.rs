//! The Learning console end to end against MongoDB: who may watch what, the library with its filters, how far each person
//! got, playlists, chapters, the event other portals listen to, the streams, the help page and the MCP tools.

use crate::playlists::AUDIENCE_EVENT;
use crate::probe::tests::mp4;
use crate::tests::{ORG, World, world_with};
use axum::body::Body;
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::{Envelope, OUTBOX};
use serde_json::{Value, json};

const VTT: &str = "WEBVTT\n\n00:01.000 --> 00:02.000\nOpen the app\n";
const LINK: &str = "https://cdn.example.com/a.mp4";
const ME: &str = "visitor-key-aaaaaaaaaa";

async fn topic(w: &World) -> String {
    match w.all("learning-topics").await.first() {
        Some(t) => t["id"].as_str().unwrap().to_owned(),
        None => {
            w.seed(
                "learning-topics",
                json!({ "label": "Basics", "key": "basics", "active": true }),
            )
            .await
        }
    }
}

/// A published learning of 100 seconds; `extra` changes what it says.
async fn clip(w: &World, title: &str, extra: Value) -> String {
    let mut v = json!({
        "title": title, "description": "How to do it", "topic": topic(w).await, "language": "en",
        "videoUrl": LINK, "durationSec": 100, "status": "published",
    });
    v.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    w.seed("learnings", v).await
}

fn sorted(list: &[&String]) -> Vec<String> {
    let mut out: Vec<String> = list.iter().map(|s| (*s).clone()).collect();
    out.sort();
    out
}

/// The ids of a list of items, sorted.
fn ids(items: &Value) -> Vec<String> {
    let mut out: Vec<String> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect();
    out.sort();
    out
}

async fn library(w: &World, who: &str, query: &str) -> Value {
    let (s, v) = w
        .call(who, Method::GET, &format!("/learn{query}"), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

async fn playlist(w: &World, title: &str) -> String {
    let (s, v) = w.post("/playlists", json!({ "title": title })).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["playlist"]["id"].as_str().unwrap().to_owned()
}

async fn step(
    w: &World,
    who: &str,
    method: Method,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    w.call(who, method, path, Some(body)).await
}

async fn watched(w: &World, who: &str, id: &str, body: Value) -> (StatusCode, Value) {
    step(w, who, Method::PUT, &format!("/learn/{id}/progress"), body).await
}

async fn events(w: &World) -> Vec<Value> {
    let mut cursor =
        w.h.records
            .db
            .collection::<Document>(OUTBOX)
            .find(doc! { "routingKey": AUDIENCE_EVENT })
            .sort(doc! { "createdAt": 1 })
            .await
            .unwrap();
    let mut told = Vec::new();
    while cursor.advance().await.unwrap() {
        let d = cursor.deserialize_current().unwrap();
        let body: Value = serde_json::from_str(d.get_str("body").unwrap()).unwrap();
        told.push(body["data"]["values"].clone());
    }
    told
}

async fn status_of(w: &World, who: &str, path: &str) -> StatusCode {
    w.h.raw(
        Method::GET,
        &format!("/api/o/{ORG}/support{path}"),
        Body::empty(),
        None,
        Some(who),
    )
    .await
    .status()
}

#[tokio::test]
async fn each_person_sees_what_the_audience_allows() {
    let w = world_with(false).await;
    let open = clip(&w, "Open to all", json!({})).await;
    let staff = clip(&w, "For staff", json!({ "audience": "staff" })).await;
    let money = clip(
        &w,
        "Month end",
        json!({ "audience": "staff", "area": "finance" }),
    )
    .await;
    let desk = clip(
        &w,
        "The desk",
        json!({ "audience": "staff", "area": "support" }),
    )
    .await;
    let house = clip(
        &w,
        "House rules",
        json!({ "audience": "staff", "area": "general" }),
    )
    .await;
    let shop = clip(&w, "For customers", json!({ "audience": "customers" })).await;
    let named = clip(
        &w,
        "For Agent",
        json!({ "audience": "chosen", "audienceEmails": ["agent@acme.com"] }),
    )
    .await;
    let admins = clip(
        &w,
        "For admins",
        json!({ "audience": "chosen", "audienceRoles": ["admin"] }),
    )
    .await;
    let members = clip(
        &w,
        "For members",
        json!({ "audience": "chosen", "audienceRoles": ["member"] }),
    )
    .await;
    let draft = clip(&w, "Draft", json!({ "status": "draft" })).await;

    // A member of Support sees the staff videos of their portals and the ones chosen for them.
    let mine = library(&w, &w.agent, "").await;
    assert_eq!(
        ids(&mine["items"]),
        sorted(&[&open, &staff, &desk, &house, &named, &members])
    );
    assert_eq!(mine["stats"]["total"], 6);
    // A manager sees every portal's staff videos, but a chosen list is strict.
    let all = library(&w, &w.owner, "").await;
    assert_eq!(
        ids(&all["items"]),
        sorted(&[&open, &staff, &money, &desk, &house])
    );

    for (who, hidden) in [
        (&w.agent, vec![&money, &shop, &admins, &draft]),
        (&w.owner, vec![&shop, &named, &admins, &members, &draft]),
    ] {
        for id in hidden {
            let (s, v) = w
                .call(who, Method::GET, &format!("/learn/{id}"), None)
                .await;
            assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
            assert_eq!(v["error"], "This video is not here any more.");
        }
    }
    let (s, _) = w.get("/learn/nothing").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, seen) = w
        .call(&w.owner, Method::GET, &format!("/learn/{money}"), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{seen}");
    assert_eq!(seen["item"]["audience"], "staff");
    assert!(seen["item"]["areaLabel"].is_string());
    assert_eq!(seen["videoUrl"], LINK);

    // Hidden videos cannot be played or marked either.
    let (s, _) = watched(&w, &w.agent, &money, json!({ "positionSec": 5 })).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w
        .call(
            &w.agent,
            Method::DELETE,
            &format!("/learn/{money}/progress"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.closed_to_others(Method::GET, "/learn", None).await;
    w.h.drop().await;
}

#[tokio::test]
async fn the_library_narrows_by_every_filter_and_pages() {
    let w = world_with(false).await;
    let list = playlist(&w, "Start here").await;
    let a = clip(&w, "Sign in", json!({})).await;
    let b = clip(&w, "Tickets", json!({})).await;
    let c = clip(&w, "Replies", json!({})).await;
    let d = clip(
        &w,
        "Billing basics",
        json!({ "area": "support", "language": "hi", "description": "Cards and UPI" }),
    )
    .await;
    clip(&w, "Alone", json!({})).await;
    let (s, v) = step(
        &w,
        &w.agent,
        Method::POST,
        &format!("/playlists/{list}/order"),
        json!({ "ids": [a, b, c] }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");

    let all = library(&w, &w.agent, "").await;
    assert_eq!(
        (&all["total"], &all["page"], &all["pageSize"]),
        (&json!(5), &json!(1), &json!(12))
    );
    assert_eq!(
        all["facets"]["playlists"],
        json!([{ "value": list, "label": "Start here", "count": 3, "done": 0 }])
    );
    assert_eq!(all["facets"]["topics"][0]["count"], 5);
    assert_eq!(all["facets"]["areas"][0]["value"], "support");
    let langs: Vec<&Value> = all["facets"]["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["value"])
        .collect();
    assert!(
        langs.contains(&&json!("en")) && langs.contains(&&json!("hi")),
        "{langs:?}"
    );

    let inside = library(&w, &w.agent, &format!("?playlist={list}")).await;
    let order: Vec<&Value> = inside["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["id"])
        .collect();
    assert_eq!(order, [&json!(a), &json!(b), &json!(c)]);
    let places: Vec<&Value> = inside["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["position"])
        .collect();
    assert_eq!(places, [&json!(1), &json!(2), &json!(3)]);
    assert_eq!(inside["items"][0]["playlistTitle"], "Start here");

    let by = |q: &str| {
        let q = q.to_owned();
        let w = &w;
        async move { ids(&library(w, &w.agent, &q).await["items"]) }
    };
    assert_eq!(by("?q=BILLING").await, sorted(&[&d]));
    assert_eq!(by("?q=upi").await, sorted(&[&d]));
    assert_eq!(by("?area=support").await, sorted(&[&d]));
    assert_eq!(by("?language=hi").await, sorted(&[&d]));
    assert_eq!(by(&format!("?topic={}", topic(&w).await)).await.len(), 5);
    assert_eq!(by("?topic=nothing").await.len(), 0);
    assert_eq!(by("?q=zzz").await.len(), 0);
    let paged = library(&w, &w.agent, "?pageSize=2&page=3").await;
    assert_eq!(
        (
            paged["items"].as_array().unwrap().len(),
            &paged["total"],
            &paged["page"],
            &paged["pageSize"]
        ),
        (1, &json!(5), &json!(3), &json!(2))
    );
    assert_eq!(library(&w, &w.agent, "?pageSize=500").await["pageSize"], 50);
    assert_eq!(library(&w, &w.agent, "?page=0").await["page"], 1);

    // A playlist the editors switched off, and one that is empty, are not offered.
    let (s, _) = step(
        &w,
        &w.agent,
        Method::PUT,
        &format!("/playlists/{list}"),
        json!({ "title": "Start here", "active": false }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let hidden = library(&w, &w.agent, "").await;
    assert_eq!(hidden["facets"]["playlists"], json!([]));
    assert_eq!(
        hidden["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| !i["playlist"].is_null())
            .count(),
        0
    );
    w.h.drop().await;
}

#[tokio::test]
async fn progress_resumes_finishes_and_leads_to_the_next_video() {
    let w = world_with(false).await;
    let list = playlist(&w, "Start here").await;
    let a = clip(&w, "Sign in", json!({})).await;
    let b = clip(&w, "Tickets", json!({})).await;
    let c = clip(&w, "Replies", json!({})).await;
    let other = clip(&w, "Alone", json!({})).await;
    step(
        &w,
        &w.agent,
        Method::POST,
        &format!("/playlists/{list}/order"),
        json!({ "ids": [a, b, c] }),
    )
    .await;

    // Nothing is started yet: what to watch next is the library itself.
    let fresh = library(&w, &w.agent, "").await;
    assert_eq!(fresh["continue"], json!([]));
    assert_eq!(fresh["next"].as_array().unwrap().len(), 4);
    assert_eq!(
        fresh["stats"],
        json!({ "total": 4, "done": 0, "started": 0 })
    );

    // The first save counts a play and a view; a finish marks the view completed.
    let (s, v) = watched(&w, &w.agent, &a, json!({ "positionSec": 95 })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (
            &v["progress"]["done"],
            &v["progress"]["percent"],
            &v["progress"]["resumeSec"]
        ),
        (&json!(true), &json!(100), &json!(0))
    );
    let counted = |id: &str, metric: &str| {
        let id = id.to_owned();
        let metric = metric.to_owned();
        let w = &w;
        async move {
            let all = w.all("learnings").await;
            all.into_iter().find(|l| l["id"] == id).unwrap()["values"][&metric].clone()
        }
    };
    assert_eq!(
        (counted(&a, "plays").await, counted(&a, "views").await),
        (json!(1), json!(1))
    );
    let (s, _) = watched(&w, &w.agent, &a, json!({ "positionSec": 10 })).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (counted(&a, "plays").await, counted(&a, "views").await),
        (json!(1), json!(1)),
        "once a day"
    );

    let after = library(&w, &w.agent, "").await;
    assert_eq!(
        after["next"][0]["id"],
        json!(b),
        "the video after the last finished one"
    );
    assert_eq!(after["continue"], json!([]));

    let (_, v) = watched(&w, &w.agent, &b, json!({ "positionSec": 40.4 })).await;
    assert_eq!(
        (
            &v["progress"]["positionSec"],
            &v["progress"]["percent"],
            &v["progress"]["done"]
        ),
        (&json!(40), &json!(40), &json!(false))
    );
    let mid = library(&w, &w.agent, "").await;
    assert_eq!(mid["continue"][0]["id"], json!(b));
    assert_eq!(mid["continue"][0]["progress"]["resumeSec"], 40);
    assert_eq!(
        mid["next"][0]["id"],
        json!(c),
        "a started video is not offered again"
    );
    assert_eq!(mid["stats"], json!({ "total": 4, "done": 1, "started": 1 }));
    assert_eq!(mid["facets"]["playlists"][0]["done"], 1);
    for (show, want) in [("todo", 3), ("started", 1), ("done", 1), ("all", 4)] {
        assert_eq!(
            library(&w, &w.agent, &format!("?show={show}")).await["total"],
            want,
            "{show}"
        );
    }

    // The watch page: the playlist with what is done, the video before and after, where the person stopped.
    let (s, seen) = w.get(&format!("/learn/{b}")).await;
    assert_eq!(s, StatusCode::OK, "{seen}");
    let line = &seen["playlist"];
    assert_eq!(
        (&line["id"], &line["previous"], &line["next"]),
        (&json!(list), &json!(a), &json!(c))
    );
    let flags: Vec<(bool, bool)> = line["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["done"] == true, i["current"] == true))
        .collect();
    assert_eq!(flags, [(true, false), (false, true), (false, false)]);
    assert_eq!(seen["progress"]["positionSec"], 40);
    assert_eq!(seen["chapters"], json!([]));
    assert_eq!(seen["audioVersions"], json!([]));
    assert_eq!(seen["subtitles"], json!([]));
    assert!(
        seen["next"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["id"] != json!(b))
    );
    let (_, lone) = w.get(&format!("/learn/{other}")).await;
    assert_eq!(lone["playlist"], Value::Null);
    assert_eq!(lone["progress"], Value::Null);

    // What a person says is kept: finished stays finished until they say otherwise.
    let (_, v) = watched(&w, &w.agent, &c, json!({ "done": true })).await;
    assert_eq!(
        (&v["progress"]["done"], &v["progress"]["positionSec"]),
        (&json!(true), &json!(0))
    );
    let (_, v) = watched(&w, &w.agent, &c, json!({ "positionSec": 20 })).await;
    assert_eq!(v["progress"]["done"], true);
    let (_, v) = watched(&w, &w.agent, &c, json!({ "done": false })).await;
    assert_eq!(
        (&v["progress"]["done"], &v["progress"]["positionSec"]),
        (&json!(false), &json!(20))
    );
    for bad in [json!({}), json!({ "positionSec": -1 })] {
        let (s, v) = watched(&w, &w.agent, &c, bad).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert_eq!(v["fields"]["positionSec"], "Use the second you are at");
    }

    // Everyone's progress is their own, and starting again forgets it.
    let (_, theirs) = w
        .call(&w.owner, Method::GET, &format!("/learn/{b}"), None)
        .await;
    assert_eq!(theirs["progress"], Value::Null);
    let (s, _) = w
        .call(
            &w.agent,
            Method::DELETE,
            &format!("/learn/{b}/progress"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, again) = w.get(&format!("/learn/{b}")).await;
    assert_eq!(again["progress"], Value::Null);

    // A learning that is deleted takes what was watched along.
    let (s, _) = w
        .call(&w.agent, Method::DELETE, &format!("/learnings/{a}"), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let kept = crate::progress::of_person(&w.h.records, ORG, "agent@acme.com")
        .await
        .unwrap();
    assert!(!kept.contains_key(&a) && kept.contains_key(&c));
    w.h.drop().await;
}

#[tokio::test]
async fn playlists_are_made_changed_ordered_and_deleted() {
    let w = world_with(false).await;
    let (s, v) = w.get("/playlists").await;
    assert_eq!(
        (s, &v["items"], &v["unplaced"]),
        (StatusCode::OK, &json!([]), &json!([]))
    );

    for (bad, field) in [
        (json!({}), "title"),
        (json!({ "title": "x".repeat(81) }), "title"),
        (
            json!({ "title": "A", "description": "x".repeat(301) }),
            "description",
        ),
        (json!({ "title": "A", "area": "nowhere" }), "area"),
        (json!({ "title": "A", "sortOrder": 1.5 }), "sortOrder"),
        (json!({ "title": "A", "sortOrder": 10000 }), "sortOrder"),
    ] {
        let (s, v) = w.post("/playlists", bad).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{field} {v}");
    }
    let first = playlist(&w, "Start here").await;
    let (s, v) = w
        .post("/playlists", json!({ "title": " start HERE " }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert_eq!(
        v["fields"]["title"],
        "A playlist with this name is there already"
    );
    let (s, made) = w
        .post(
            "/playlists",
            json!({ "title": "Money", "description": "Bills", "area": "finance", "sortOrder": 5, "active": false }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let money = made["playlist"]["id"].as_str().unwrap().to_owned();
    let (_, now) = w.get("/playlists").await;
    let titles: Vec<&Value> = now["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["title"])
        .collect();
    assert_eq!(titles, [&json!("Start here"), &json!("Money")]);
    assert_eq!(
        (
            &now["items"][1]["area"],
            &now["items"][1]["active"],
            &now["items"][0]["active"],
            &now["items"][1]["sortOrder"]
        ),
        (&json!("finance"), &json!(false), &json!(true), &json!(5.0))
    );

    // A change keeps what it leaves out and refuses a stale version.
    let version = now["items"][0]["version"].clone();
    let (s, v) = step(
        &w,
        &w.agent,
        Method::PUT,
        &format!("/playlists/{first}"),
        json!({ "title": "Begin", "description": "First steps", "version": version }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["playlist"]["values"]["title"], "Begin");
    let (s, _) = step(
        &w,
        &w.agent,
        Method::PUT,
        &format!("/playlists/{first}"),
        json!({ "title": "Begin", "version": version }),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, v) = step(
        &w,
        &w.agent,
        Method::PUT,
        &format!("/playlists/{first}"),
        json!({ "title": "Money" }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (s, v) = step(
        &w,
        &w.agent,
        Method::PUT,
        &format!("/playlists/{money}"),
        json!({ "title": "Money", "area": "" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["playlist"]["values"]["area"], Value::Null);
    assert_eq!(v["playlist"]["values"]["description"], "Bills");
    let (s, _) = step(
        &w,
        &w.agent,
        Method::PUT,
        "/playlists/nothing",
        json!({ "title": "Z" }),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Ordering puts the learnings in the playlist; the ones not named leave it.
    let a = clip(&w, "One", json!({})).await;
    let b = clip(&w, "Two", json!({})).await;
    let order = |ids: Value| {
        let w = &w;
        let path = format!("/playlists/{first}/order");
        async move { step(w, &w.agent, Method::POST, &path, json!({ "ids": ids })).await }
    };
    let (s, v) = order(json!([b, a])).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let line: Vec<&Value> = v["items"][0]["videos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["id"])
        .collect();
    assert_eq!(line, [&json!(b), &json!(a)]);
    assert_eq!(v["unplaced"], json!([]));
    assert_eq!(v["items"][0]["videos"][0]["durationSec"], 100);
    let (s, v) = order(json!([a])).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["unplaced"][0]["id"], json!(b));
    for (bad, why) in [
        (json!([a, a]), "A learning is named twice"),
        (json!(["nothing"]), "A learning is not there any more"),
        (
            json!(vec!["x"; 201]),
            "A playlist holds at most 200 learnings",
        ),
    ] {
        let (s, v) = order(bad).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert_eq!(v["fields"]["ids"], why);
    }
    let (s, _) = step(
        &w,
        &w.agent,
        Method::POST,
        "/playlists/nothing/order",
        json!({ "ids": [] }),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Only an empty playlist is deleted.
    let (s, v) = w
        .call(
            &w.agent,
            Method::DELETE,
            &format!("/playlists/{first}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(
        v.to_string().contains("1 learning is in this playlist"),
        "{v}"
    );
    let (_, _) = order(json!([a, b])).await;
    let (_, v) = w
        .call(
            &w.agent,
            Method::DELETE,
            &format!("/playlists/{first}"),
            None,
        )
        .await;
    assert!(
        v.to_string().contains("2 learnings are in this playlist"),
        "{v}"
    );
    order(json!([])).await;
    for id in [&first, &money] {
        let (s, _) = w
            .call(&w.agent, Method::DELETE, &format!("/playlists/{id}"), None)
            .await;
        assert_eq!(s, StatusCode::NO_CONTENT);
    }
    let (s, _) = w
        .call(
            &w.agent,
            Method::DELETE,
            &format!("/playlists/{money}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.closed_to_others(Method::GET, "/playlists", None).await;
    w.h.drop().await;
}

#[tokio::test]
async fn audience_area_playlist_and_chapters_are_saved_checked_and_announced() {
    let w = world_with(true).await;
    let list = playlist(&w, "Start here").await;
    let t = topic(&w).await;
    let form = |extra: Value| {
        let mut v = json!({ "title": "Start", "topic": t, "language": "en", "videoUrl": LINK, "durationSec": 60 });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };
    let failing = |extra: Value| {
        let w = &w;
        let body = form(extra);
        async move {
            let (s, v) = w.post("/learnings", body).await;
            assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
            v["fields"].clone()
        }
    };
    let long: Vec<Value> = (0..41)
        .map(|i| json!({ "startSec": i, "title": "x" }))
        .collect();
    assert_eq!(
        failing(json!({ "audience": "bogus" })).await["audience"],
        "Choose who may watch"
    );
    assert_eq!(
        failing(json!({ "audience": "chosen" })).await["audience"],
        "Choose at least one person or role"
    );
    assert_eq!(
        failing(json!({ "audience": "chosen", "audienceEmails": ["nobody"] })).await["audienceEmails"],
        "Use email addresses"
    );
    assert_eq!(failing(json!({ "audience": "chosen", "audienceEmails": (0..101).map(|i| format!("p{i}@acme.com")).collect::<Vec<_>>() })).await["audienceEmails"], "Choose at most 100 people");
    assert_eq!(
        failing(json!({ "audience": "chosen", "audienceRoles": ["boss"] })).await["audienceRoles"],
        "Choose owner, admin or member"
    );
    assert_eq!(
        failing(json!({ "area": "nowhere" })).await["area"],
        "Pick an area from the list"
    );
    assert_eq!(
        failing(json!({ "playlist": "nothing" })).await["playlist"],
        "Pick a playlist from the list"
    );
    let wrong = failing(json!({ "chapters": [{ "startSec": 1.5, "title": "" }, { "startSec": 99, "title": "Late" }, { "startSec": 99, "title": "Same" }, { "startSec": 5, "title": "x".repeat(81) }] })).await;
    assert_eq!(
        wrong["chapters.0.startSec"],
        "Use a whole number of seconds"
    );
    assert_eq!(wrong["chapters.0.title"], "Name the chapter");
    assert_eq!(
        wrong["chapters.1.startSec"],
        "The chapter starts after the video ends"
    );
    assert_eq!(wrong["chapters.3.title"], "Use at most 80 characters");
    assert_eq!(failing(json!({ "chapters": [{ "startSec": 4, "title": "A" }, { "startSec": 4, "title": "B" }] })).await["chapters.1.startSec"], "Another chapter starts at this time");
    assert_eq!(
        failing(json!({ "chapters": long })).await["chapters"],
        "Add at most 40 chapters"
    );
    assert!(
        events(&w).await.is_empty(),
        "nothing is announced for what was refused"
    );

    let (s, made) = w
        .post(
            "/learnings",
            form(json!({
                "audience": "chosen", "audienceEmails": ["Zed@Acme.com", "zed@acme.com", " "], "area": "finance",
                "playlist": list, "chapters": [{ "startSec": 30, "title": " Next " }, { "startSec": 5, "title": "Intro" }],
            })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let id = made["learning"]["id"].as_str().unwrap().to_owned();
    let v = &made["learning"]["values"];
    assert_eq!(
        (
            &v["audience"],
            &v["audienceEmails"],
            &v["audienceRoles"],
            &v["area"],
            &v["playlist"]
        ),
        (
            &json!("chosen"),
            &json!(["zed@acme.com"]),
            &Value::Null,
            &json!("finance"),
            &json!(list)
        )
    );
    let chapters: Value = serde_json::from_str(v["chapters"].as_str().unwrap()).unwrap();
    assert_eq!(
        chapters,
        json!([{ "startSec": 5.0, "title": "Intro" }, { "startSec": 30.0, "title": "Next" }])
    );
    let told = events(&w).await;
    assert_eq!(told.len(), 1);
    let e = &told[0];
    assert_eq!(
        (
            &e["audience"],
            &e["audienceEmails"],
            &e["audienceRoles"],
            &e["area"],
            &e["playlistTitle"],
            &e["status"]
        ),
        (
            &json!("chosen"),
            &json!(["zed@acme.com"]),
            &json!([]),
            &json!("finance"),
            &json!("Start here"),
            &json!("draft")
        )
    );
    assert_eq!(
        (
            &e["videoUrl"],
            &e["durationSec"],
            e["chapters"].as_array().unwrap().len()
        ),
        (&json!(LINK), &json!(60), 2)
    );

    // Changing the audience keeps the area and the playlist, and drops the chosen people.
    let at = format!("/learnings/{id}/audience");
    let (s, v) = step(
        &w,
        &w.agent,
        Method::PUT,
        &at,
        json!({ "audience": "staff" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let l = &v["learning"]["values"];
    assert_eq!(
        (
            &l["audience"],
            &l["audienceEmails"],
            &l["area"],
            &l["playlist"]
        ),
        (
            &json!("staff"),
            &Value::Null,
            &json!("finance"),
            &json!(list)
        )
    );
    assert_eq!(
        events(&w).await.last().unwrap()["audienceEmails"],
        Value::Null
    );
    let (s, v) = step(
        &w,
        &w.agent,
        Method::PUT,
        &at,
        json!({ "playlist": "", "area": "" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["learning"]["values"]["playlist"], Value::Null);
    let last = events(&w).await.last().unwrap().clone();
    assert_eq!(
        (&last["playlist"], &last["playlistTitle"], &last["area"]),
        (&Value::Null, &Value::Null, &Value::Null)
    );
    let (s, v) = step(
        &w,
        &w.agent,
        Method::PUT,
        &at,
        json!({ "audience": "chosen" }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (s, v) = step(
        &w,
        &w.agent,
        Method::PUT,
        &at,
        json!({ "audience": "chosen", "audienceRoles": ["admin", "member"] }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["learning"]["values"]["audienceRoles"],
        json!(["admin", "member"])
    );
    let (s, _) = step(
        &w,
        &w.agent,
        Method::PUT,
        "/learnings/nothing/audience",
        json!({ "audience": "staff" }),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Chapters are set whole.
    let at = format!("/learnings/{id}/chapters");
    let (s, v) = step(
        &w,
        &w.agent,
        Method::PUT,
        &at,
        json!({ "chapters": [{ "startSec": 10, "title": "A" }] }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        events(&w).await.last().unwrap()["chapters"],
        json!([{ "startSec": 10.0, "title": "A" }])
    );
    let (s, v) = step(
        &w,
        &w.agent,
        Method::PUT,
        &at,
        json!({ "chapters": [{ "startSec": 70, "title": "A" }] }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["fields"]["chapters.0.startSec"].is_string());
    let (s, v) = step(&w, &w.agent, Method::PUT, &at, json!({ "chapters": [] })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["learning"]["values"]["chapters"], Value::Null);
    let (s, _) = step(
        &w,
        &w.agent,
        Method::PUT,
        "/learnings/nothing/chapters",
        json!({ "chapters": [] }),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // An edit that says nothing about them keeps them; publishing and deleting are announced.
    let version = v["learning"]["version"].clone();
    let (s, v) = step(&w, &w.agent, Method::PUT, &format!("/learnings/{id}"), json!({ "title": "Start 2", "topic": t, "videoUrl": LINK, "durationSec": 60, "version": version })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["learning"]["values"]["audience"], "chosen");
    let (s, _) = step(
        &w,
        &w.agent,
        Method::POST,
        &format!("/learnings/{id}/status"),
        json!({ "status": "published" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(events(&w).await.last().unwrap()["status"], "published");
    let (s, _) = w
        .call(&w.agent, Method::DELETE, &format!("/learnings/{id}"), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(events(&w).await.last().unwrap()["status"], "removed");

    // Ordering a playlist announces each learning that moved.
    let a = clip(&w, "One", json!({})).await;
    let before = events(&w).await.len();
    let (s, _) = step(
        &w,
        &w.agent,
        Method::POST,
        &format!("/playlists/{list}/order"),
        json!({ "ids": [a] }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let told = events(&w).await;
    assert_eq!(told.len(), before + 1);
    assert_eq!(told.last().unwrap()["playlistTitle"], "Start here");
    w.h.drop().await;
}

#[tokio::test]
async fn video_and_subtitles_stream_only_to_people_who_may_watch() {
    let w = world_with(false).await;
    let file = mp4(720, 1280, false);
    let (s, done) = w.send_video("Start.MP4", &file).await;
    assert_eq!(s, StatusCode::OK, "{done}");
    let key = done["video"]["id"].clone();
    let (s, made) = w
        .post(
            "/learnings",
            json!({ "title": "Start", "topic": topic(&w).await, "language": "en", "videoFile": key, "audience": "staff", "area": "finance" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let id = made["learning"]["id"].as_str().unwrap().to_owned();
    let (s, _) = step(
        &w,
        &w.agent,
        Method::POST,
        &format!("/learnings/{id}/status"),
        json!({ "status": "published" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = step(
        &w,
        &w.agent,
        Method::PUT,
        &format!("/learnings/{id}/subtitles/en"),
        json!({ "file": VTT }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");

    let video = format!("/learn/{id}/video");
    let track = format!("/learn/{id}/subtitles/en");
    // The agent may not watch Finance videos; the owner may.
    for path in [&video, &track, &format!("/learn/{id}/video/hi")] {
        assert_eq!(
            status_of(&w, &w.agent, path).await,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(status_of(&w, &w.owner, &video).await, StatusCode::OK);
    assert_eq!(status_of(&w, &w.owner, &track).await, StatusCode::OK);
    assert_eq!(
        status_of(&w, &w.owner, &format!("/learn/{id}/video/hi")).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        status_of(&w, &w.owner, "/learn/nothing/subtitles/en").await,
        StatusCode::NOT_FOUND
    );

    let (s, _) = step(
        &w,
        &w.agent,
        Method::PUT,
        &format!("/learnings/{id}/audience"),
        json!({ "audience": "everyone" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(status_of(&w, &w.agent, &video).await, StatusCode::OK);
    assert_eq!(status_of(&w, &w.agent, &track).await, StatusCode::OK);
    let (_, seen) = w.get(&format!("/learn/{id}")).await;
    assert_eq!(
        seen["videoUrl"],
        format!("/api/o/{ORG}/support/learn/{id}/video")
    );
    assert_eq!(seen["subtitles"][0]["language"], "en");
    assert!(
        seen["subtitles"][0]["url"]
            .as_str()
            .unwrap()
            .starts_with(&format!("/api/o/{ORG}/support/learn/{id}/subtitles/en?v="))
    );
    assert_eq!(seen["item"]["vertical"], true);

    // A learning with a link and no file has no video to stream.
    let link = clip(&w, "Linked", json!({})).await;
    assert_eq!(
        status_of(&w, &w.agent, &format!("/learn/{link}/video")).await,
        StatusCode::NOT_FOUND
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_help_page_shows_only_what_customers_may_watch() {
    let w = world_with(false).await;
    w.settings(json!({ "publicHelp": true, "helpExtras": ["learnings"] }))
        .await;
    let open = clip(&w, "Open", json!({})).await;
    let shop = clip(
        &w,
        "For customers",
        json!({ "audience": "customers", "chapters": "[{\"startSec\":5.0,\"title\":\"Intro\"}]" }),
    )
    .await;
    let staff = clip(&w, "For staff", json!({ "audience": "staff" })).await;
    let named = clip(
        &w,
        "Chosen",
        json!({ "audience": "chosen", "audienceEmails": ["agent@acme.com"] }),
    )
    .await;

    let (s, v) = w.public(Method::GET, "/learnings", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(ids(&v["items"]), sorted(&[&open, &shop]));
    let item = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == json!(shop))
        .unwrap();
    assert_eq!(
        item["chapters"],
        json!([{ "startSec": 5.0, "title": "Intro" }])
    );
    assert_eq!(item["progress"], Value::Null);

    for id in [&staff, &named] {
        for what in ["play", "like", "progress"] {
            let (s, v) = w
                .public(
                    Method::POST,
                    &format!("/learnings/{id}/{what}"),
                    Some(json!({ "visitor": ME, "positionSec": 3 })),
                )
                .await;
            assert_eq!(s, StatusCode::NOT_FOUND, "{what} {v}");
        }
    }
    // What a visitor watched is kept, and given back when they come again.
    let at = format!("/learnings/{shop}/progress");
    let (s, v) = w
        .public(
            Method::POST,
            &at,
            Some(json!({ "visitor": ME, "positionSec": 20 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (
            &v["progress"]["positionSec"],
            &v["progress"]["resumeSec"],
            &v["progress"]["percent"]
        ),
        (&json!(20), &json!(20), &json!(20))
    );
    let (_, again) = w
        .public(Method::GET, &format!("/learnings?visitor={ME}"), None)
        .await;
    let item = again["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == json!(shop))
        .unwrap();
    assert_eq!(item["progress"]["resumeSec"], 20);
    let (_, done) = w
        .public(
            Method::POST,
            &at,
            Some(json!({ "visitor": ME, "positionSec": 95 })),
        )
        .await;
    assert_eq!(done["progress"]["done"], true);
    let (s, v) = w
        .public(
            Method::POST,
            &at,
            Some(json!({ "visitor": ME, "positionSec": -1 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert_eq!(v["fields"]["positionSec"], "Use the second you are at");
    // Staff and visitors do not share a record.
    assert!(
        library(&w, &w.agent, "").await["continue"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_member_limited_to_the_learning_page_reaches_only_that() {
    let w = world_with(false).await;
    let id = clip(&w, "Open", json!({})).await;
    let (s, v) =
        w.h.call(
            Method::PUT,
            "/api/o/acme/access/agent@acme.com",
            Some(json!({ "pages": ["learn"] })),
            Some(&w.owner),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(library(&w, &w.agent, "").await["total"], 1);
    let (s, _) = w.get(&format!("/learn/{id}")).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = watched(&w, &w.agent, &id, json!({ "positionSec": 10 })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, _) = w.get("/dashboard").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.get("/playlists").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn mcp_runs_the_learning_console() {
    let w = world_with(false).await;
    let a = clip(&w, "One", json!({ "audience": "staff", "area": "support" })).await;
    let b = clip(&w, "Two", json!({})).await;
    let with = |mut v: Value| {
        v["org"] = json!(ORG);
        v
    };
    let why = |v: Value| {
        let mut v = with(v);
        v["reason"] = json!("Asked by the team");
        v
    };

    let mut owner = w.h.mcp_as(ORG, "owner@acme.com", true).await;
    let names: Vec<Value> = owner
        .tools()
        .await
        .iter()
        .map(|t| t["name"].clone())
        .collect();
    for tool in crate::learn_mcp::tools() {
        assert!(names.contains(&json!(tool.name)), "{}", tool.name);
    }
    let made = owner
        .call(
            "support_save_playlist",
            why(json!({ "title": "Start here", "description": "First steps" })),
        )
        .await
        .unwrap();
    let list = made["playlist"]["id"].as_str().unwrap().to_owned();
    let renamed = owner
        .call(
            "support_save_playlist",
            why(json!({ "playlist": list, "title": "Begin" })),
        )
        .await
        .unwrap();
    assert_eq!(renamed["playlist"]["values"]["title"], "Begin");
    assert!(
        owner
            .call("support_save_playlist", why(json!({ "title": "" })))
            .await
            .is_err()
    );
    let line = owner
        .call(
            "support_order_playlist",
            why(json!({ "playlist": list, "learnings": [a, b] })),
        )
        .await
        .unwrap();
    assert_eq!(line["items"][0]["videos"].as_array().unwrap().len(), 2);
    let seen = owner
        .call("support_playlists", with(json!({})))
        .await
        .unwrap();
    assert_eq!(seen["items"][0]["title"], "Begin");
    let set = owner
        .call(
            "support_set_learning_audience",
            why(json!({ "learning": b, "audience": "chosen", "audienceRoles": ["member"] })),
        )
        .await
        .unwrap();
    assert_eq!(set["learning"]["values"]["audience"], "chosen");
    assert!(
        owner
            .call(
                "support_set_learning_audience",
                why(json!({ "learning": b, "audience": "chosen", "audienceRoles": [] }))
            )
            .await
            .is_err()
    );
    let chapters = owner
        .call(
            "support_set_learning_chapters",
            why(json!({ "learning": a, "chapters": [{ "startSec": 5, "title": "Intro" }] })),
        )
        .await
        .unwrap();
    assert!(chapters["learning"]["values"]["chapters"].is_string());
    assert!(
        owner
            .call(
                "support_set_learning_chapters",
                why(json!({ "learning": a, "chapters": [{ "startSec": 500, "title": "Late" }] }))
            )
            .await
            .is_err()
    );

    // A playlist with learnings in it is deleted only when emptied and confirmed.
    let gone = why(json!({ "playlist": list }));
    assert!(
        owner
            .call("support_delete_playlist", gone.clone())
            .await
            .is_err()
    );
    let mut sure = gone.clone();
    sure["confirm"] = json!(true);
    assert!(
        owner
            .call("support_delete_playlist", sure.clone())
            .await
            .is_err()
    );
    owner
        .call(
            "support_order_playlist",
            why(json!({ "playlist": list, "learnings": [] })),
        )
        .await
        .unwrap();
    assert_eq!(
        owner.call("support_delete_playlist", sure).await.unwrap()["deleted"],
        true
    );

    // A member reads and keeps their own progress, and may not arrange anything, once the organization lets members use AI apps.
    let access = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    w.h.send(Envelope::new(
        "mcp.access.snapshot",
        "mcp",
        "",
        "",
        0,
        access,
    ))
    .await;
    let mut agent = w.h.mcp_as(ORG, "agent@acme.com", true).await;
    let lib = agent
        .call("support_learning_library", with(json!({})))
        .await
        .unwrap();
    assert_eq!(ids(&lib["items"]), sorted(&[&a, &b]));
    let narrow = agent
        .call(
            "support_learning_library",
            with(json!({ "q": "two", "pageSize": 5 })),
        )
        .await
        .unwrap();
    assert_eq!(ids(&narrow["items"]), sorted(&[&b]));
    let one = agent
        .call("support_watch_learning", with(json!({ "learning": a })))
        .await
        .unwrap();
    assert_eq!(one["chapters"][0]["title"], "Intro");
    let saved = agent
        .call(
            "support_save_learning_progress",
            why(json!({ "learning": a, "positionSec": 30 })),
        )
        .await
        .unwrap();
    assert_eq!(saved["progress"]["positionSec"], 30);
    assert!(
        agent
            .call(
                "support_save_learning_progress",
                why(json!({ "learning": a }))
            )
            .await
            .is_err()
    );
    let again = agent
        .call("support_restart_learning", why(json!({ "learning": a })))
        .await
        .unwrap();
    assert_eq!(again["progress"], Value::Null);
    assert!(
        agent
            .call("support_playlists", with(json!({})))
            .await
            .is_err()
    );
    assert!(
        agent
            .call(
                "support_set_learning_chapters",
                why(json!({ "learning": a, "chapters": [] }))
            )
            .await
            .is_err()
    );

    // The operator sees what a manager sees but has no progress of their own.
    let mut operator = w.h.mcp().await;
    let all = operator
        .call("support_learning_library", with(json!({})))
        .await
        .unwrap();
    assert_eq!(
        all["stats"]["total"], 1,
        "the one chosen for members is not for an owner"
    );
    assert!(
        operator
            .call(
                "support_save_learning_progress",
                why(json!({ "learning": a, "positionSec": 3 }))
            )
            .await
            .is_err()
    );
    assert!(
        operator
            .call("support_restart_learning", why(json!({ "learning": a })))
            .await
            .is_err()
    );
    w.h.drop().await;
}

async fn for_owner(w: &World, path: &str) -> Value {
    let (s, v) = w.call(&w.owner, Method::GET, path, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

#[tokio::test]
async fn managers_see_how_the_team_is_doing() {
    let w = world_with(false).await;
    let a = clip(&w, "Sign in", json!({ "area": "support" })).await;
    let b = clip(&w, "Refunds", json!({ "durationSec": 1000 })).await;
    clip(
        &w,
        "Only owners",
        json!({ "audience": "chosen", "audienceRoles": ["owner"] }),
    )
    .await;
    clip(&w, "Not ready", json!({ "status": "draft" })).await;

    // The first was watched, the second finished by a jump to its end.
    watched(&w, &w.agent, &a, json!({ "positionSec": 30 })).await;
    let rows = w.h.records.db.collection::<Document>("_learning_progress");
    let back = doc! { "$inc": { "at": -60_000_i64 } };
    rows.update_many(doc! { "orgId": ORG }, back).await.unwrap();
    watched(&w, &w.agent, &a, json!({ "positionSec": 95 })).await;
    watched(&w, &w.agent, &b, json!({ "positionSec": 990 })).await;

    let team = for_owner(&w, "/team-training").await;
    assert_eq!(team["videos"], 3, "{team}");
    let line = |v: &Value, email: &str| {
        let people = v["people"].as_array().unwrap();
        people.iter().find(|p| p["email"] == email).unwrap().clone()
    };
    let agent = line(&team, "agent@acme.com");
    assert_eq!(
        (&agent["videos"], &agent["done"], &agent["percent"]),
        (&json!(2), &json!(2), &json!(100)),
        "a video for owners is not meant for a member"
    );
    assert_eq!(
        (&agent["minutes"], &agent["activeDays"], &agent["streak"]),
        (&json!(2), &json!(1), &json!(1))
    );
    let owner = line(&team, "owner@acme.com");
    assert_eq!(
        (&owner["videos"], &owner["done"], &owner["lastAt"]),
        (&json!(3), &json!(0), &Value::Null)
    );

    let one = for_owner(&w, "/team-training/agent@acme.com").await;
    let video = |id: &str| {
        let all = one["videos"].as_array().unwrap();
        all.iter().find(|v| v["id"] == id).unwrap().clone()
    };
    assert_eq!(video(&a)["skipped"], false, "{one}");
    assert!(video(&a)["played"].as_i64().unwrap() >= 90);
    assert_eq!(video(&b)["skipped"], true);
    assert_eq!(one["daily"].as_array().unwrap().len(), 30);
    assert_eq!(one["daily"][29]["minutes"], 2);

    // One area, other days, and a person who is not here.
    let area = for_owner(
        &w,
        "/team-training?area=support&from=2026-01-01&to=2026-01-02",
    )
    .await;
    assert_eq!(area["videos"], 1);
    assert_eq!(line(&area, "agent@acme.com")["minutes"], 0);
    let owner = &w.owner;
    let wrong = "/team-training?from=2026-01-02&to=2026-01-01";
    assert_eq!(status_of(&w, owner, wrong).await, StatusCode::BAD_REQUEST);
    let nobody = "/team-training/nobody@else.com";
    assert_eq!(status_of(&w, owner, nobody).await, StatusCode::NOT_FOUND);
    for path in ["/team-training", "/team-training/owner@acme.com"] {
        assert_eq!(status_of(&w, &w.agent, path).await, StatusCode::FORBIDDEN);
        w.closed_to_others(Method::GET, path, None).await;
    }

    let mut mcp = w.h.mcp().await;
    let all = mcp
        .call("support_team_training", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(line(&all, "agent@acme.com")["done"], 2);
    let ask = json!({ "org": ORG, "email": "agent@acme.com" });
    let one = mcp.call("support_team_training", ask).await.unwrap();
    assert_eq!(one["person"]["done"], 2);

    // A deleted video takes its time along.
    let gone = format!("/learnings/{b}");
    let (s, _) = w.call(owner, Method::DELETE, &gone, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let left = for_owner(&w, "/team-training").await;
    assert_eq!(line(&left, "agent@acme.com")["minutes"], 1);
}
