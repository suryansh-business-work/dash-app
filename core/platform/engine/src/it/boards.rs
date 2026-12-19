//! Dashboards on a TV and behind a link (`boards.rs`), and who is here now (`presence.rs`).

use super::{Harness, member_event, org_event, sso};
use crate::boards::Board;
use crate::extension::Extension;
use crate::testdata::SAMPLE;
use axum::http::{Method, StatusCode};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use serde_json::{Value, json};
use std::sync::Arc;

const BOSS: &str = "boss@acme.com";
const RAVI: &str = "ravi@acme.com";

struct Boards;
impl Extension for Boards {
    fn boards(self: Arc<Self>) -> Vec<Board> {
        let kpi = |v: i64| json!([{ "id": "n", "label": "Now", "value": v, "format": "number", "hint": "" }]);
        vec![
            Board::new("deals", "Deals now", move |ctx| async move {
                let n = i64::try_from(ctx.org.len()).unwrap_or_default();
                Ok(json!({ "kpis": kpi(n), "charts": [], "names": ["Asha"] }))
            })
            .every(1),
        ]
    }
}

async fn harness() -> Harness {
    let h = Harness::with_ext(SAMPLE, true, true, Some(Arc::new(Boards))).await;
    for org in ["acme", "globex"] {
        h.send(org_event(org, 1, org)).await;
    }
    for (org, email, role) in [
        ("acme", BOSS, "admin"),
        ("acme", RAVI, "member"),
        ("globex", "boss@globex.com", "owner"),
    ] {
        h.send(member_event(org, email, role, &["crm"], 1)).await;
    }
    h
}

async fn open(h: &Harness, url: &str, ask: Value) -> (StatusCode, Value) {
    let token = url.rsplit('/').next().unwrap();
    h.post(&format!("/api/shared/{token}"), ask).await
}

#[tokio::test]
async fn a_link_shows_one_dashboard_and_nothing_else() {
    let h = harness().await;
    let (boss, ravi) = (sso(BOSS, false), sso(RAVI, false));
    let links = "/api/o/acme/boards/deals/links";
    let ask = json!({ "label": "Lobby TV", "days": 7 });
    let call = async |m: Method, path: &str, body: Option<Value>, who: &str| {
        h.call(m, path, body, Some(who)).await
    };

    // Only owners and admins share, and only what there is.
    let (no, _) = call(Method::POST, links, Some(ask.clone()), &ravi).await;
    assert_eq!(no, StatusCode::FORBIDDEN);
    let (no, v) = call(
        Method::POST,
        links,
        Some(json!({ "label": " ", "days": 0, "password": "short" })),
        &boss,
    )
    .await;
    assert_eq!(no, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["fields"].as_object().unwrap().len(), 3, "{v}");
    let (no, _) = call(
        Method::POST,
        "/api/o/acme/boards/people/links",
        Some(ask.clone()),
        &boss,
    )
    .await;
    assert_eq!(no, StatusCode::NOT_FOUND);

    let (made, v) = call(Method::POST, links, Some(ask), &boss).await;
    assert_eq!(made, StatusCode::CREATED, "{v}");
    let url = v["url"].as_str().unwrap().to_owned();
    assert!(url.contains("/shared/"), "{url}");

    let (ok, page) = open(&h, &url, json!({})).await;
    assert_eq!(ok, StatusCode::OK, "{page}");
    assert_eq!(
        (&page["name"], &page["every"]),
        (&json!("Deals now"), &json!(5))
    );
    assert_eq!(page["kpis"][0]["value"], 4, "acme's own figures");
    assert_eq!(page["org"]["name"], "acme");
    assert!(page.get("names").is_none() && page["pass"].is_null());
    let (_, _) = open(&h, &url, json!({ "again": true })).await;

    // The list says what it is for and how often it was opened, never the address; another organization sees none.
    let (_, list) = call(Method::GET, links, None, &boss).await;
    let row = &list["items"][0];
    assert_eq!(
        (&row["label"], &row["uses"]),
        (&json!("Lobby TV"), &json!(1))
    );
    assert!(row.get("url").is_none() && row["locked"] == json!(false));
    let other = sso("boss@globex.com", false);
    let (_, none) = call(
        Method::GET,
        "/api/o/globex/boards/deals/links",
        None,
        &other,
    )
    .await;
    assert_eq!(none["items"], json!([]));
    let stop = |org: &str| {
        format!(
            "/api/o/{org}/boards/deals/links/{}/revoke",
            row["id"].as_str().unwrap()
        )
    };
    let (no, _) = call(Method::POST, &stop("globex"), None, &other).await;
    assert_eq!(no, StatusCode::NOT_FOUND);
    let (no, _) = call(Method::POST, &stop("acme"), None, &ravi).await;
    assert_eq!(no, StatusCode::FORBIDDEN);

    let (ok, _) = call(Method::POST, &stop("acme"), None, &boss).await;
    assert_eq!(ok, StatusCode::OK);
    let (gone, v) = open(&h, &url, json!({})).await;
    assert_eq!((gone, &v["status"]), (StatusCode::GONE, &json!("revoked")));
    assert_eq!(h.told("crm.board-links.created").await.len(), 1);
    assert_eq!(h.told("crm.board-links.deleted").await.len(), 1);
    h.drop().await;
}

#[tokio::test]
async fn a_link_can_need_a_password_and_ends_by_itself() {
    let h = harness().await;
    let boss = sso(BOSS, false);
    let ask = json!({ "label": "Investors", "days": 1, "password": "open sesame" });
    let path = "/api/o/acme/boards/overview/links";
    let (_, made) = h.call(Method::POST, path, Some(ask), Some(&boss)).await;
    let url = made["url"].as_str().unwrap().to_owned();
    assert_eq!(made["locked"], true);
    assert!(!made.to_string().contains("sesame"));

    let (locked, v) = open(&h, &url, json!({})).await;
    assert_eq!((locked, &v["locked"]), (StatusCode::LOCKED, &json!(true)));
    assert!(v.get("kpis").is_none());
    let (ok, page) = open(&h, &url, json!({ "password": "open sesame" })).await;
    assert_eq!(ok, StatusCode::OK, "{page}");
    assert_eq!(page["kpis"][0]["id"], "won");
    let (ok, _) = open(&h, &url, json!({ "pass": page["pass"], "again": true })).await;
    assert_eq!(ok, StatusCode::OK);
    let (no, _) = open(&h, &url, json!({ "pass": "guess", "again": true })).await;
    assert_eq!(no, StatusCode::LOCKED);

    // Sixty passwords a minute are looked at, the right one above among them.
    let mut last = StatusCode::LOCKED;
    for _ in 0..61 {
        if last != StatusCode::TOO_MANY_REQUESTS {
            last = open(&h, &url, json!({ "password": "wrong one" })).await.0;
        }
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    // From then on the right one does not get in either, and who is in already stays in.
    let (late, _) = open(&h, &url, json!({ "password": "open sesame" })).await;
    assert_eq!(late, StatusCode::TOO_MANY_REQUESTS);
    let (ok, _) = open(&h, &url, json!({ "pass": page["pass"], "again": true })).await;
    assert_eq!(ok, StatusCode::OK);

    let rows = h.records.db.collection::<Document>(crate::links::LINKS);
    let past = doc! { "$set": { "expiresAt": DateTime::from_millis(1) } };
    rows.update_many(doc! {}, past).await.unwrap();
    let (gone, v) = open(&h, &url, json!({ "pass": page["pass"] })).await;
    assert_eq!((gone, &v["status"]), (StatusCode::GONE, &json!("expired")));
    let (none, _) = open(&h, "x/not-a-token-of-ours-at-all", json!({})).await;
    assert_eq!(none, StatusCode::NOT_FOUND);
    h.drop().await;
}

#[tokio::test]
async fn people_of_the_organization_open_its_dashboards() {
    let h = harness().await;
    let (boss, ravi) = (sso(BOSS, false), sso(RAVI, false));
    let get = async |path: &str, who: &str| h.call(Method::GET, path, None, Some(who)).await;
    let (ok, v) = get(
        "/api/o/acme/boards/overview?tz=Asia/Kolkata&today=2026-12-19",
        &ravi,
    )
    .await;
    assert_eq!(
        (ok, &v["name"]),
        (StatusCode::OK, &json!("Overview")),
        "{v}"
    );
    assert_eq!(v["kpis"][0]["id"], "won");
    assert_eq!(
        get("/api/o/acme/boards/deals", &boss).await.0,
        StatusCode::OK
    );
    assert_eq!(
        get("/api/o/acme/boards/deals", &ravi).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        get("/api/o/globex/boards/overview", &ravi).await.0,
        StatusCode::FORBIDDEN
    );
    let (bad, _) = get("/api/o/acme/boards/overview?tz=$now", &boss).await;
    assert_eq!(bad, StatusCode::BAD_REQUEST);

    let mut ai = h.mcp().await;
    let org = json!({ "org": "acme" });
    let all = ai.call("list_live_dashboards", org).await.unwrap();
    assert_eq!(all["items"].as_array().unwrap().len(), 2);
    let one = json!({ "org": "acme", "dashboard": "deals" });
    let now = ai.call("get_live_dashboard", one.clone()).await.unwrap();
    assert_eq!(now["kpis"][0]["value"], 4);
    let mut share = json!({ "org": "acme", "dashboard": "deals", "label": "Lobby", "days": 3, "reason": "For the lobby" });
    assert!(
        ai.call("share_dashboard", share.clone()).await.is_err(),
        "asks first"
    );
    share["confirm"] = json!(true);
    let made = ai.call("share_dashboard", share).await.unwrap();
    assert!(made["url"].as_str().unwrap().contains("/shared/"));
    let links = ai.call("list_dashboard_links", one).await.unwrap();
    let stop = json!({ "org": "acme", "link": links["items"][0]["id"], "reason": "Not needed", "confirm": true });
    let over = ai.call("revoke_dashboard_link", stop).await.unwrap();
    assert_eq!(over["status"], "revoked");
    h.drop().await;
}

#[tokio::test]
async fn a_portal_tells_who_is_here() {
    let h = harness().await;
    let ravi = sso("Ravi@Acme.com", false);
    for _ in 0..3 {
        let path = "/api/o/acme/summary";
        assert_eq!(
            h.call(Method::GET, path, None, Some(&ravi)).await.0,
            StatusCode::OK
        );
        let closed = "/api/o/globex/summary";
        h.call(Method::GET, closed, None, Some(&ravi)).await;
    }
    crate::presence::tell(&h.records).await.unwrap();
    crate::presence::tell(&h.records).await.unwrap();
    let outbox = h.records.db.collection::<Document>(crate::events::OUTBOX);
    let sent = doc! { "routingKey": "crm.presence.snapshot" };
    let rows: Vec<Document> = outbox
        .find(sent)
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "once, and not where they are refused");
    let ev: Value = serde_json::from_str(rows[0].get_str("body").unwrap()).unwrap();
    assert_eq!(ev["data"], json!({ "people": [RAVI] }));
    h.drop().await;
}
