//! Competitors end to end: the list, figures by hand and from the connected searches, the comparison, what AI says and
//! the suggestions that become tasks.

use super::{CANDIDATES, Competitor, find};
use crate::common::SNAPSHOTS;
use crate::store;
use crate::tests::{ORG, World, world, world_of};
use crate::util::{DAY_MS, day_key, instant, now_ms};
use axum::http::{Method, StatusCode as S};
use mongodb::bson::{Document, doc};
use serde_json::{Value, json};

const LIST: &str = "/competitors";

impl World {
    /// Adds a competitor; its id.
    async fn rival(&self, values: Value) -> String {
        let v = self.ok(&self.owner, Method::POST, LIST, Some(values)).await;
        v["id"].as_str().unwrap().to_owned()
    }

    async fn figures(&self, id: &str, values: Value) -> Value {
        let path = format!("{LIST}/{id}/figures");
        self.ok(&self.member, Method::POST, &path, Some(values))
            .await
    }
}

fn ago(days: i64) -> String {
    day_key(now_ms() - days * DAY_MS, 330)
}

#[tokio::test]
async fn the_list_is_checked_and_kept_by_managers() {
    let w = world().await;
    let blue = json!({ "name": " Blue Cafe ", "website": "blue.example.com", "place": "Pune", "accounts": [
        { "network": "instagram", "handle": "@blue" }, { "network": "x", "handle": " " },
    ] });
    w.refused(
        &w.member,
        Method::POST,
        LIST,
        Some(blue.clone()),
        S::FORBIDDEN,
    )
    .await;
    let e = w
        .refused(
            &w.owner,
            Method::POST,
            LIST,
            Some(json!({ "name": "", "status": "odd", "website": "http://localhost", "place": "x".repeat(121), "note": "x".repeat(2001),
                "accounts": [{ "network": "nope", "handle": "a" }] })),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    for k in ["name", "status", "website", "accounts", "place", "note"] {
        assert!(e["fields"][k].is_string(), "{k}: {e}");
    }
    let c = w.ok(&w.owner, Method::POST, LIST, Some(blue.clone())).await;
    assert_eq!(c["name"], "Blue Cafe");
    assert_eq!(c["website"], "https://blue.example.com");
    assert_eq!(c["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(c["status"], "active");
    let id = c["id"].as_str().unwrap();
    let path = format!("{LIST}/{id}");

    let e = w
        .refused(
            &w.owner,
            Method::POST,
            LIST,
            Some(json!({ "name": "blue cafe", "website": "https://www.blue.example.com/menu" })),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert_eq!(e["fields"]["name"], "Blue Cafe is on the list already");
    assert_eq!(e["fields"]["website"], "This is the website of Blue Cafe");
    w.rival(json!({ "name": "Us", "own": true })).await;
    let mine = json!({ "name": "Us too", "own": true });
    w.refused(
        &w.owner,
        Method::POST,
        LIST,
        Some(mine),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;

    let mut next = blue.clone();
    next["name"] = json!("Blue");
    next["status"] = json!("archived");
    next["rev"] = json!(7);
    w.refused(
        &w.owner,
        Method::PUT,
        &path,
        Some(next.clone()),
        S::CONFLICT,
    )
    .await;
    next["rev"] = json!(1);
    w.ok(&w.owner, Method::PUT, &path, Some(next)).await;
    let d = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!(d["competitor"]["name"], "Blue");
    assert_eq!(d["competitor"]["rev"], 2);
    let e = w
        .refused(
            &w.owner,
            Method::POST,
            &format!("{path}/refresh"),
            None,
            S::CONFLICT,
        )
        .await;
    assert!(e["error"].as_str().unwrap().contains("archived"));

    w.figures(id, json!({ "network": "google", "rating": 4.5 }))
        .await;
    w.refused(
        &w.member,
        Method::POST,
        &format!("{path}/remove"),
        None,
        S::FORBIDDEN,
    )
    .await;
    w.ok(&w.owner, Method::POST, &format!("{path}/remove"), None)
        .await;
    w.refused(&w.member, Method::GET, &path, None, S::NOT_FOUND)
        .await;
    let left =
        w.h.records
            .db
            .collection::<Document>(super::FIGURES)
            .count_documents(doc! {})
            .await
            .unwrap();
    assert_eq!(left, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn figures_make_scores_next_to_the_own_business() {
    let w = world().await;
    let own = w.rival(json!({ "name": "Us", "own": true })).await;
    let blue = w.rival(json!({ "name": "Blue" })).await;
    let green = w
        .rival(json!({ "name": "Green", "status": "archived" }))
        .await;
    w.rival(json!({ "name": "Quiet" })).await;

    let path = format!("{LIST}/{blue}/figures");
    let e = w
        .refused(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "network": "nope", "day": ago(-2), "rating": 6, "engagement": 101, "postsPerWeek": -1 })),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    for k in ["network", "day", "rating", "engagement", "postsPerWeek"] {
        assert!(e["fields"][k].is_string(), "{k}: {e}");
    }
    let none = json!({ "network": "x" });
    w.refused(
        &w.member,
        Method::POST,
        &path,
        Some(none),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    for v in [
        json!({ "network": "instagram", "day": ago(30), "followers": 1000 }),
        json!({ "network": "instagram", "followers": 1100, "engagement": 4, "postsPerWeek": 7 }),
        json!({ "network": "x", "followers": 100, "engagement": 1 }),
        json!({ "network": "google", "day": ago(20), "rating": 4.1, "reviews": 80 }),
        json!({ "network": "google", "rating": 4.4, "reviews": 100 }),
    ] {
        w.figures(&blue, v).await;
    }
    w.figures(
        &green,
        json!({ "network": "instagram", "followers": 900_000 }),
    )
    .await;

    // The own business takes its figures from the portal: accounts, daily counts and published posts.
    let account = w
        .seed(
            "channels",
            json!({ "name": "Us", "network": "instagram", "handle": "us", "followers": 500 }),
        )
        .await;
    for (days, n) in [(30, 400.0), (0, 500.0)] {
        w.h.records
            .db
            .collection::<Document>(SNAPSHOTS)
            .insert_one(doc! { "orgId": ORG, "account": &account, "network": "instagram", "day": ago(days), "followers": n })
            .await
            .unwrap();
    }
    w.seed(
        "posts",
        json!({ "title": "Hi", "network": "instagram", "text": "Hi", "status": "published",
        "publishedAt": instant(now_ms() - DAY_MS), "likes": 20, "comments": 5 }),
    )
    .await;

    let b = w.ok(&w.member, Method::GET, LIST, None).await;
    let names: Vec<&str> = b["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Blue", "Us", "Quiet", "Green"], "{b}");
    assert_eq!(b["own"], json!(own));
    let us = &b["items"][1];
    assert_eq!(us["facts"]["followers"], 500.0);
    assert_eq!(us["facts"]["engagement"], 5.0);
    assert_eq!(us["facts"]["growth"], 25.0);
    assert_eq!(us["facts"]["postsPerWeek"], 0.3);
    let it = &b["items"][0];
    assert_eq!(it["rank"], 1);
    assert_eq!(it["facts"]["followers"], 1200.0);
    assert_eq!(it["facts"]["growth"], 10.0);
    // 4% of 1,100 and 1% of 100 followers.
    assert_eq!(it["facts"]["engagement"], 3.75);
    // The archived one is far bigger, and does not count.
    assert_eq!(it["parts"]["reach"], 100.0);
    assert_eq!(it["parts"]["web"], Value::Null);
    assert_eq!(b["items"][2]["score"], Value::Null);
    assert_eq!(b["items"][2]["rank"], Value::Null);
    assert_eq!(b["items"][3]["rank"], Value::Null);
    let reach = &b["parts"][0];
    assert_eq!(
        (&reach["best"], &reach["bestName"]),
        (&json!(100.0), &json!("Blue"))
    );
    assert_eq!(reach["average"], 100.0);
    let moved = b["changes"].as_array().unwrap();
    assert!(
        moved.contains(&json!({ "id": blue, "name": "Blue", "kind": "followers", "value": 10.0 })),
        "{moved:?}"
    );
    assert!(
        moved.contains(
            &json!({ "id": blue, "name": "Blue", "kind": "rating", "from": 4.1, "to": 4.4 })
        ),
        "{moved:?}"
    );

    let d = w
        .ok(&w.member, Method::GET, &format!("{LIST}/{blue}"), None)
        .await;
    assert_eq!(d["figures"].as_array().unwrap().len(), 5);
    assert_eq!(d["own"]["growth"], 100.0);
    assert_eq!(d["average"]["activity"], 100.0);

    // The weights decide what counts.
    let settings = "/competitor-settings";
    let mut s = w.ok(&w.member, Method::GET, settings, None).await;
    assert_eq!(s["connected"], json!([]));
    s.as_object_mut().unwrap().remove("connected");
    w.refused(
        &w.member,
        Method::PUT,
        settings,
        Some(s.clone()),
        S::FORBIDDEN,
    )
    .await;
    for bad in [
        json!({ "weights": { "reach": 11 }, "refreshDays": 0, "what": "x".repeat(121) }),
        json!({ "weights": { "reach": 0, "engagement": 0, "activity": 0, "growth": 0, "reputation": 0, "web": 0 } }),
    ] {
        let e = w
            .refused(
                &w.owner,
                Method::PUT,
                settings,
                Some(bad),
                S::UNPROCESSABLE_ENTITY,
            )
            .await;
        assert!(e["fields"]["weights"].is_string(), "{e}");
    }
    s["weights"] = json!({ "reach": 0, "engagement": 10, "activity": 0, "growth": 0, "reputation": 0, "web": 0 });
    w.ok(&w.owner, Method::PUT, settings, Some(s)).await;
    let b = w.ok(&w.member, Method::GET, LIST, None).await;
    assert_eq!(b["items"][0]["name"], "Us");
    assert_eq!(b["items"][0]["score"], 86.5);

    // Without a search there is nothing to ask.
    let e = w
        .refused(
            &w.owner,
            Method::POST,
            &format!("{LIST}/{blue}/refresh"),
            None,
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(e["error"].as_str().unwrap().contains("Integrations"));
    let what = json!({ "what": "cafes" });
    w.refused(
        &w.owner,
        Method::POST,
        "/competitor-candidates",
        Some(what),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    w.h.drop().await;
}

#[tokio::test]
async fn searches_refresh_and_find_competitors() {
    let w = world_of(true).await;
    w.h.connect_lookups(ORG, &["places", "web"]);
    let id = w
        .rival(
            json!({ "name": "Blue Cafe", "website": "https://blue.example.com", "place": "Pune" }),
        )
        .await;
    let path = format!("{LIST}/{id}/refresh");
    let place = json!({ "items": [
        { "title": "Other", "rating": 1.0, "ratingCount": 1 },
        { "title": "Blue Cafe Pune", "website": "https://www.blue.example.com/", "rating": 4.6, "ratingCount": 210, "url": "https://maps.example.com/1" },
    ] });
    let site = json!({ "items": [
        { "title": "Menu", "link": "https://blue.example.com/menu", "snippet": "Coffee" },
        { "title": "Not theirs", "link": "https://other.example.com/blue" }, { "title": "No link" },
    ] });
    let (d, (q, _)) = tokio::join!(w.ok(&w.owner, Method::POST, &path, None), async {
        let q = w.h.lookup_reply(ORG, Ok(place.clone())).await;
        (q, w.h.lookup_reply(ORG, Ok(site)).await)
    });
    assert_eq!(q["query"], "Blue Cafe Pune");
    assert_eq!(q["person"], "owner@acme.com");
    assert_eq!(d["competitor"]["facts"]["rating"], 4.6);
    assert_eq!(d["competitor"]["facts"]["pages"], 1.0);
    assert_eq!(d["competitor"]["mapsUrl"], "https://maps.example.com/1");
    assert_eq!(d["competitor"]["problem"], "");
    assert_eq!(d["pages"][0]["title"], "Menu");
    assert_eq!(d["steps"][1]["detail"], "1 pages, 1 new");

    // The clock does the same once the days have passed; what goes wrong stays readable.
    let later = now_ms() + 8 * DAY_MS;
    find::run(&w.h.records, ORG, now_ms()).await.unwrap();
    let (r, ()) = tokio::join!(find::run(&w.h.records, ORG, later), async {
        w.h.lookup_reply(ORG, Ok(json!({ "items": [] }))).await;
        w.h.lookup_reply(ORG, Err((429, "The quota is used up.")))
            .await;
    });
    r.unwrap();
    let c = store::get::<Competitor>(&w.h.records, ORG, &id)
        .await
        .unwrap();
    assert_eq!(c.data.problem, "Web search: The quota is used up.");
    let run =
        w.h.records
            .db
            .collection::<Document>(crate::common::RUNS)
            .find_one(doc! { "workflow": "competitors" })
            .await
            .unwrap()
            .unwrap();
    assert_eq!(run.get_str("status"), Ok("failed"));

    // New ones: the known are left out, and a dismissed one does not come back.
    let found = "/competitor-candidates";
    let e = w
        .refused(
            &w.owner,
            Method::POST,
            found,
            Some(json!({})),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(e["fields"]["what"].is_string());
    let answer = json!({ "items": [
        { "title": "Blue Cafe Pune", "website": "https://blue.example.com" }, { "title": "" },
        { "title": "Green Cafe", "address": "1 Road, Pune", "category": "Cafe", "rating": 4.0, "ratingCount": 12, "website": "https://green.example.com" },
        { "title": "Red Cafe" },
    ] });
    let want = Some(json!({ "what": "cafes", "area": "Pune" }));
    let (v, _) = tokio::join!(
        w.ok(&w.owner, Method::POST, found, want.clone()),
        w.h.lookup_reply(ORG, Ok(answer.clone()))
    );
    assert_eq!((&v["found"], &v["added"]), (&json!(4), &json!(2)));
    let id_of = |v: &Value, name: &str| {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == name)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (green, red) = (id_of(&v, "Green Cafe"), id_of(&v, "Red Cafe"));
    let r = w
        .ok(
            &w.owner,
            Method::POST,
            &format!("{found}/{green}/add"),
            None,
        )
        .await;
    assert_eq!(r["competitor"]["place"], "1 Road, Pune");
    w.refused(
        &w.owner,
        Method::POST,
        &format!("{found}/{green}/add"),
        None,
        S::CONFLICT,
    )
    .await;
    let r = w
        .ok(
            &w.owner,
            Method::POST,
            &format!("{found}/{red}/dismiss"),
            None,
        )
        .await;
    assert_eq!(r["items"], json!([]));
    let (v, _) = tokio::join!(
        w.ok(&w.owner, Method::POST, found, want.clone()),
        w.h.lookup_reply(ORG, Ok(answer))
    );
    assert_eq!(v["added"], 0);
    let b = w.ok(&w.member, Method::GET, LIST, None).await;
    let facts = b["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Green Cafe");
    assert_eq!(facts.unwrap()["facts"]["reviews"], 12.0);

    // With only a web search the pages themselves are the businesses.
    w.h.connect_lookups(ORG, &["web"]);
    let pages = json!({ "items": [{ "title": "Pink Cafe", "link": "https://pink.example.com/" }] });
    let (v, _) = tokio::join!(
        w.ok(&w.owner, Method::POST, found, want),
        w.h.lookup_reply(ORG, Ok(pages))
    );
    assert_eq!(v["items"][0]["website"], "https://pink.example.com/");
    let kept = w.h.records.db.collection::<Document>(CANDIDATES);
    assert_eq!(
        kept.count_documents(doc! { "orgId": ORG }).await.unwrap(),
        3
    );
    w.h.drop().await;
}

#[tokio::test]
async fn ai_suggests_and_a_suggestion_becomes_a_task() {
    let w = world_of(true).await;
    let own = w.rival(json!({ "name": "Us", "own": true })).await;
    let id = w.rival(json!({ "name": "Blue" })).await;
    let path = format!("{LIST}/{id}/analyse");
    let own_path = format!("{LIST}/{own}/analyse");
    for p in [&own_path, &path] {
        w.refused(&w.owner, Method::POST, p, None, S::UNPROCESSABLE_ENTITY)
            .await;
    }
    w.figures(&id, json!({ "network": "instagram", "followers": 100 }))
        .await;
    let answer = json!({ "summary": " Strong on photos. ", "profile": { "tone": " Warm. " }, "strengths": ["a", " ", "b", "c", "d", "e"], "weaknesses": [], "opportunities": ["x"], "suggestions": [
        { "area": "Social", "title": "Post twice a week", "reason": "They post daily.", "steps": ["Plan", "Post"], "impact": "HIGH", "effort": "tiny" },
        { "area": "magic", "title": "post twice a WEEK", "reason": "", "steps": [], "impact": "low", "effort": "low" },
        { "area": "magic", "title": "Ask for reviews", "reason": "", "steps": [], "impact": "odd", "effort": "low" },
    ] })
    .to_string();
    let (d, _) = tokio::join!(
        w.ok(&w.owner, Method::POST, &path, None),
        w.h.ai_reply(ORG, Ok(&answer), 10)
    );
    assert_eq!(d["analyses"][0]["summary"], "Strong on photos.");
    assert_eq!(d["analyses"][0]["strengths"], json!(["a", "b", "c", "d"]));
    assert_eq!(d["analyses"][0]["profile"]["tone"], "Warm.");
    let all = d["suggestions"].as_array().unwrap();
    assert_eq!(all.len(), 2, "{all:?}");
    let s = all
        .iter()
        .find(|s| s["title"] == "Post twice a week")
        .unwrap();
    assert_eq!(
        (&s["area"], &s["impact"], &s["effort"]),
        (&json!("social"), &json!("high"), &json!("medium"))
    );
    let b = w.ok(&w.member, Method::GET, LIST, None).await;
    assert_eq!(b["openSuggestions"], 2);

    let one = format!("/competitor-suggestions/{}", s["id"].as_str().unwrap());
    for bad in [
        json!({}),
        json!({ "status": "odd", "assignee": "x", "dueDate": "soon" }),
    ] {
        w.refused(
            &w.member,
            Method::PUT,
            &one,
            Some(bad),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    }
    let give = json!({ "assignee": "sam@acme.com", "dueDate": "2026-12-31" });
    let r = w.ok(&w.member, Method::PUT, &one, Some(give.clone())).await;
    assert_eq!(r["status"], "planned");
    let task = w.values("tasks", r["task"].as_str().unwrap()).await;
    assert_eq!(task["note"], "They post daily.\n- Plan\n- Post");
    assert_eq!(task["priority"], "high");
    w.refused(&w.member, Method::PUT, &one, Some(give), S::CONFLICT)
        .await;
    let done = json!({ "status": "done" });
    w.ok(&w.member, Method::PUT, &one, Some(done)).await;
    let l = w
        .ok(&w.member, Method::GET, "/competitor-suggestions", None)
        .await;
    let s = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["status"] == "done")
        .unwrap();
    assert_eq!(s["taskStatus"], "open");
    assert_eq!(s["competitorName"], "Blue");
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_client_can_do_it_too() {
    let w = world_of(true).await;
    let mut mcp = w.h.mcp().await;
    let with = |more: Value, extra: Value| {
        let mut v = json!({ "org": ORG });
        for m in [more, extra] {
            for (k, x) in m.as_object().unwrap() {
                v[k] = x.clone();
            }
        }
        v
    };
    let why = json!({ "reason": "Asked by the owner" });
    let sure = json!({ "reason": "Asked by the owner", "confirm": true });
    let made = mcp
        .call(
            "save_competitor",
            with(json!({ "competitor": { "name": "Blue" } }), why.clone()),
        )
        .await
        .unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    let change =
        json!({ "competitor_id": id, "competitor": { "name": "Blue Cafe", "place": "Pune" } });
    mcp.call("save_competitor", with(change, why.clone()))
        .await
        .unwrap();
    let f = json!({ "competitor_id": id, "figures": { "network": "instagram", "followers": 10 } });
    mcp.call("record_competitor_figures", with(f, why.clone()))
        .await
        .unwrap();
    let b = mcp
        .call("list_competitors", with(json!({}), json!({})))
        .await
        .unwrap();
    assert_eq!(b["items"][0]["name"], "Blue Cafe");
    w.h.connect_lookups(ORG, &["places"]);
    let none = || {
        w.h.lookup_reply(ORG, Ok(json!({ "items": [{ "title": "Red" }] })))
    };
    let one = json!({ "competitor_id": id });
    let (r, _) = tokio::join!(
        mcp.call("refresh_competitor", with(one.clone(), why.clone())),
        none()
    );
    r.unwrap();
    let (r, _) = tokio::join!(
        mcp.call(
            "find_competitors",
            with(json!({ "what": "cafes" }), why.clone())
        ),
        none()
    );
    let found = r.unwrap()["items"][0]["id"].clone();
    let no = json!({ "candidate_id": found, "add": false });
    mcp.call("decide_found_competitor", with(no, why.clone()))
        .await
        .unwrap();
    let answer = json!({ "summary": "s", "strengths": [], "weaknesses": [], "opportunities": [], "suggestions": [
        { "area": "offer", "title": "Do it", "reason": "", "steps": [], "impact": "low", "effort": "low" },
    ] })
    .to_string();
    let (r, _) = tokio::join!(
        mcp.call("analyse_competitor", with(one.clone(), why.clone())),
        w.h.ai_reply(ORG, Ok(&answer), 5)
    );
    r.unwrap();
    // It has no website to open.
    let r = mcp.call("check_competitor_website", with(one.clone(), why.clone()));
    assert!(r.await.is_err());
    let l = mcp
        .call("list_competitor_suggestions", with(json!({}), json!({})))
        .await
        .unwrap();
    let change =
        json!({ "suggestion_id": l["items"][0]["id"], "change": { "status": "dismissed" } });
    mcp.call("update_competitor_suggestion", with(change, why))
        .await
        .unwrap();
    let mut s = mcp
        .call("get_competitor_settings", with(json!({}), json!({})))
        .await
        .unwrap();
    assert_eq!(s["connected"], json!(["places"]));
    s.as_object_mut().unwrap().remove("connected");
    s["auto"] = json!(false);
    mcp.call("update_competitor_settings", with(s, sure.clone()))
        .await
        .unwrap();
    find::run(&w.h.records, ORG, now_ms() + 90 * DAY_MS)
        .await
        .unwrap();
    mcp.call("remove_competitor", with(one.clone(), sure))
        .await
        .unwrap();
    assert!(
        mcp.call("get_competitor", with(one, json!({})))
            .await
            .is_err()
    );
    w.h.drop().await;
}
