//! Lead research end to end against MongoDB (`TEST_MONGODB_URI`): saving candidates (refused, already queued,
//! duplicates), the review queue's search, filters and sort, the drawer's details, evidence, approving (with the
//! evidence carried onto the lead) and rejecting, discoveries against a local search mock, and the MCP tools.

use crate::Crm;
use crate::quality::providers::Providers;
use axum::Router;
use axum::http::{Method, StatusCode};
use axum::routing::{get, post};
use mongodb::bson::doc;
use portal_engine::records::Actor;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../../portal.json");
const ORG: &str = "acme";

struct World {
    h: Harness,
    owner: String,
    member: String,
}

impl World {
    async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/o/{ORG}/crm{path}"), body, Some(who))
            .await
    }

    async fn lead(&self, values: Value) -> String {
        let mut v = json!({ "leadType": "business", "pipelineStage": "new", "stage": "new", "priority": "medium" });
        v.as_object_mut()
            .unwrap()
            .extend(values.as_object().unwrap().clone());
        let values: Map<String, Value> = v.as_object().unwrap().clone();
        self.h
            .records
            .create(
                ORG,
                "leads",
                &values,
                None,
                &Actor::person("owner@acme.com"),
            )
            .await
            .unwrap()
            .id
    }
}

/// DNS, a Serper-like places search and a web search.
async fn mocks() -> String {
    async fn dns() -> axum::Json<Value> {
        axum::Json(json!({ "Status": 0, "Answer": [{ "type": 15, "data": "10 mx.example." }] }))
    }
    async fn places() -> axum::Json<Value> {
        axum::Json(json!({ "places": [
            { "title": "Blue Cafe Pune", "address": "FC Road", "phoneNumber": "+91 90000 11111", "rating": 4.4, "ratingCount": 120, "cid": "7", "latitude": 18.52, "longitude": 73.84 },
            { "title": "Green Cafe", "address": "MG Road", "phoneNumber": "+91 90000 22222", "cid": "8", "latitude": 18.70, "longitude": 73.84 },
            { "title": "No Contact Cafe", "address": "Somewhere" },
        ] }))
    }
    async fn search() -> axum::Json<Value> {
        axum::Json(json!({ "organic": [
            { "title": "Red Cafe (@redcafe) • Instagram photos and videos", "link": "https://www.instagram.com/redcafe/", "snippet": "Cafe in Pune. hello@redcafe.in" },
        ] }))
    }
    let app = Router::new()
        .route("/dns", get(dns))
        .route("/places", post(places))
        .route("/search", post(search));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn world_with(key: Option<&str>) -> World {
    let base = mocks().await;
    let ext = Crm::new(format!("{base}/dns")).with_providers(Providers {
        serper_url: format!("{base}/places"),
        serper_key: key.map(str::to_owned),
        search_url: format!("{base}/search"),
        ..Providers::default()
    });
    let h = Harness::with_ext(DEFINITION, true, false, Some(Arc::new(ext))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "owner@acme.com", "owner", &["crm"], 1))
        .await;
    h.send(member_event(ORG, "sam@acme.com", "member", &["crm"], 2))
        .await;
    World {
        h,
        owner: sso("owner@acme.com", false),
        member: sso("sam@acme.com", false),
    }
}

fn cand(name: &str, email: &str) -> Value {
    json!({ "name": name, "leadType": "business", "city": "Pune", "area": "Baner", "category": "Cafe",
        "emails": [email], "website": format!("https://{}.example", name.to_lowercase().replace(' ', "")),
        "sources": [{ "kind": "web", "url": "https://dir.example/x", "title": "Directory", "text": "Listed here" }] })
}

#[tokio::test]
async fn a_company_gets_its_google_rating() {
    let w = world_with(Some("k")).await;
    let company = async |name: &str| {
        let body = json!({ "values": { "name": name } });
        let path = format!("/api/o/{ORG}/m/companies");
        let (s, v) =
            w.h.call(Method::POST, &path, Some(body), Some(&w.member))
                .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v["id"].as_str().unwrap().to_owned()
    };
    let (blue, nobody) = (
        company("Blue Cafe Pune").await,
        company("Zebra Steel").await,
    );
    let path = |id: &str| format!("/companies/{id}/google-rating");
    let (s, v) = w.call(&w.member, Method::POST, &path(&blue), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let kept = w.h.records.get(ORG, "companies", &blue).await.unwrap();
    let v = kept.unwrap().values;
    assert_eq!(
        (&v["rating"], &v["reviews"]),
        (&json!(4.4), &json!(120)),
        "{v:?}"
    );
    assert!(v["mapsUrl"].as_str().unwrap().contains("cid=7"), "{v:?}");
    for (id, words) in [
        (&*nobody, "no business with this name"),
        ("nope", "Not found"),
    ] {
        let (s, e) = w.call(&w.member, Method::POST, &path(id), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        assert!(e["error"].as_str().unwrap().contains(words), "{e}");
    }
    let mut mcp = w.h.mcp().await;
    let v = mcp
        .call(
            "crm_google_rating",
            json!({ "org": ORG, "reason": "Asked to", "company": blue }),
        )
        .await
        .unwrap();
    assert_eq!(v["reviews"], 120);
    w.h.drop().await;

    let w = world_with(None).await;
    let made = json!({ "values": { "name": "Blue" } });
    let at = format!("/api/o/{ORG}/m/companies");
    let (_, v) =
        w.h.call(Method::POST, &at, Some(made), Some(&w.member))
            .await;
    let id = v["id"].as_str().unwrap();
    let (s, _) = w.call(&w.member, Method::POST, &path(id), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

#[tokio::test]
async fn businesses_are_found_inside_what_was_drawn() {
    let w = world_with(None).await;
    let circle = json!({ "query": "cafe", "lat": 18.52, "lng": 73.85, "radiusKm": 3 });
    let ask = async |w: &World, b: &Value| {
        w.call(&w.member, Method::POST, "/research/places", Some(b.clone()))
            .await
    };
    let (s, e) = ask(&w, &circle).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e["error"].as_str().unwrap().contains("Integrations"), "{e}");
    w.h.drop().await;

    let w = world_with(Some("k")).await;
    let (s, e) = ask(&w, &json!({ "query": "x" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["query"].is_string(), "{e}");
    let (_, e) = ask(&w, &json!({ "query": "cafe" })).await;
    assert!(e["fields"]["area"].is_string(), "{e}");

    let (s, v) = ask(&w, &circle).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let only = &v["items"][0];
    assert_eq!(v["items"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(
        (
            &only["title"],
            &only["lat"],
            &only["known"],
            &v["outside"],
            &v["more"]
        ),
        (
            &json!("Blue Cafe Pune"),
            &json!(18.52),
            &Value::Null,
            &json!(2),
            &json!(false)
        )
    );
    // Known by its phone: first as a company, then as a lead.
    let company: Map<String, Value> = serde_json::from_value(
        json!({ "name": "Blue Co", "status": "prospect", "phone": "+919000011111" }),
    )
    .unwrap();
    let by = Actor::person("owner@acme.com");
    w.h.records
        .create(ORG, "companies", &company, None, &by)
        .await
        .unwrap();
    let drawn = json!({ "query": "cafe", "area": [[18.5, 73.8], [18.5, 73.9], [18.8, 73.9], [18.8, 73.8]] });
    let (_, v) = ask(&w, &drawn).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["items"][0]["known"]["module"], "companies");
    w.lead(json!({ "name": "Blue", "phone": "+91 90000 11111" }))
        .await;
    let mut mcp = w.h.mcp().await;
    let v = mcp
        .call("find_places_on_map", {
            let mut a = drawn;
            a["org"] = json!(ORG);
            a
        })
        .await
        .unwrap();
    assert_eq!(v["items"][0]["known"]["name"], "Blue");
    w.h.drop().await;
}

#[tokio::test]
async fn queue_drawer_approve_and_reject() {
    let w = world_with(None).await;
    w.lead(json!({ "name": "Old Blue", "phone": "+91 98765 43210" }))
        .await;

    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/candidates",
            Some(json!({ "candidates": [
            cand("Blue Cafe", "hello@bluecafe.in"),
            { "name": "Old Blue Again", "phones": ["98765 43210"] },
            { "name": "B" },
        ] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        r["counts"],
        json!({ "saved": 2, "duplicates": 1, "alreadyQueued": 0, "refused": 1 })
    );
    assert!(
        r["refused"][0]["problems"][0]
            .as_str()
            .unwrap()
            .starts_with("Candidate 3 (B): ")
    );
    let blue = r["saved"][0]["id"].as_str().unwrap().to_owned();
    let dup = r["duplicates"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        r["duplicates"][0]["duplicates"][0],
        "Already in the CRM: Old Blue (phone)."
    );

    // Sharing a key with a queued candidate: reported, not saved.
    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/candidates",
            Some(json!({ "candidates": [cand("Blue Cafe 2", "hello@bluecafe.in")] })),
        )
        .await;
    assert_eq!(r["counts"]["alreadyQueued"], 1);
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/candidates",
            Some(json!({ "candidates": [] })),
        )
        .await;
    assert_eq!(
        (s, r["error"].as_str().unwrap()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Send at least one candidate."
        )
    );
    let many: Vec<Value> = (0..51)
        .map(|i| cand(&format!("C{i}"), &format!("c{i}@x.com")))
        .collect();
    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/candidates",
            Some(json!({ "candidates": many })),
        )
        .await;
    assert_eq!(r["error"], "Send at most 50 candidates at a time.");

    // The queue: filters, search and sort.
    let filters =
        urlencode(&json!([{ "field": "status", "op": "eq", "value": "new" }]).to_string());
    let (s, t) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/research/candidates?sort=name&dir=asc&filters={filters}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(t["total"], 1);
    let row = &t["rows"][0];
    assert_eq!(row["name"], "Blue Cafe");
    assert_eq!(row["origin"], "manual");
    assert_eq!(row["emails"], json!(["hello@bluecafe.in"]));
    assert!(row["score"].is_number());
    let (_, t) = w
        .call(
            &w.member,
            Method::GET,
            "/research/candidates?q=baner&sort=createdAt&dir=desc",
            None,
        )
        .await;
    assert_eq!(t["total"], 1);

    // The drawer.
    let (s, d) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/research/candidates/{blue}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert!(d["outcome"].as_str().unwrap().starts_with("Scored "));
    assert_eq!(d["facts"]["city"], "Pune");
    assert_eq!(d["sources"][0]["url"], "https://dir.example/x");
    assert!(!d["missing"].as_array().unwrap().is_empty());
    let key = d["result"]["criteria"][0]["items"][0]["key"]
        .as_str()
        .unwrap()
        .to_owned();

    // Evidence: the lead evidence rules, then a rescore.
    let (s, e) = w
        .call(&w.member, Method::POST, &format!("/research/candidates/{blue}/evidence"), Some(json!({ "decisions": [{ "key": key, "status": "verified", "evidence": "Seen on their site", "source": "https://bluecafe.example/about" }] })))
        .await;
    assert_eq!(s, StatusCode::OK, "{e}");
    assert_eq!(e["evidence"][&key]["status"], "verified");
    assert_eq!(e["evidence"][&key]["via"], "manual");
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/research/candidates/{blue}/evidence"),
            Some(
                json!({ "decisions": [{ "key": "nope", "status": "verified", "evidence": "x" }] }),
            ),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // Approving: refused when not qualified, then added anyway with the evidence carried over.
    let qualified = e["candidate"]["qualification"] == "qualified";
    if !qualified {
        let (_, a) = w
            .call(
                &w.member,
                Method::POST,
                "/research/approve",
                Some(json!({ "ids": [blue] })),
            )
            .await;
        assert_eq!(a["outcomes"][0]["outcome"], "not-qualified", "{a}");
        assert!(
            a["outcomes"][0]["message"]
                .as_str()
                .unwrap()
                .starts_with("Scored ")
        );
    }
    let (s, a) = w
        .call(
            &w.member,
            Method::POST,
            "/research/approve",
            Some(
                json!({ "ids": [blue, dup], "allowUnqualified": true, "note": "Checked by phone" }),
            ),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(
        (a["added"].as_u64(), a["total"].as_u64()),
        (Some(1), Some(2))
    );
    assert_eq!(a["outcomes"][0]["outcome"], "added");
    assert_eq!(a["outcomes"][1]["outcome"], "skipped");
    assert_eq!(a["outcomes"][1]["message"], "Already DUPLICATE.");
    let lead = a["outcomes"][0]["lead"].as_str().unwrap().to_owned();
    let ev =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>("crm_evidence")
            .find_one(doc! { "_id": format!("{ORG}:{lead}") })
            .await
            .unwrap()
            .unwrap();
    assert_eq!(ev.get_str("origin").unwrap(), "research");
    assert_eq!(ev.get_str("candidate").unwrap(), blue);
    assert_eq!(
        ev.get_document("items")
            .unwrap()
            .get_document(&key)
            .unwrap()
            .get_str("status")
            .unwrap(),
        "verified"
    );
    let carried =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>("crm_quality_events")
            .find_one(doc! { "org": ORG, "lead": &lead, "note": "Carried over from lead research" })
            .await
            .unwrap();
    assert!(carried.is_some(), "the carried evidence is noted");
    let (_, d) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/research/candidates/{blue}"),
            None,
        )
        .await;
    assert_eq!(d["candidate"]["status"], "added");
    assert_eq!(d["decision"]["by"], "sam@acme.com");
    assert_eq!(d["decision"]["note"], "Checked by phone");
    assert_eq!(d["decision"]["lead"], lead);
    let (_, a) = w
        .call(
            &w.member,
            Method::POST,
            "/research/approve",
            Some(json!({ "ids": [blue] })),
        )
        .await;
    assert_eq!(a["outcomes"][0]["message"], "Already ADDED.");

    // A duplicate found at approval time.
    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/candidates",
            Some(json!({ "candidates": [cand("Late Cafe", "late@cafe.in")] })),
        )
        .await;
    let late = r["saved"][0]["id"].as_str().unwrap().to_owned();
    w.lead(json!({ "name": "Late Cafe Lead", "email": "late@cafe.in" }))
        .await;
    let (_, a) = w
        .call(
            &w.member,
            Method::POST,
            "/research/approve",
            Some(json!({ "ids": [late], "allowUnqualified": true })),
        )
        .await;
    assert_eq!(a["outcomes"][0]["outcome"], "duplicate", "{a}");
    assert_eq!(
        a["outcomes"][0]["message"],
        "Already in the CRM: Late Cafe Lead (email)."
    );
    merges(&w, &late, a["outcomes"][0]["lead"].as_str().unwrap()).await;

    // Rejecting.
    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/candidates",
            Some(json!({ "candidates": [cand("Grey Cafe", "grey@cafe.in")] })),
        )
        .await;
    let grey = r["saved"][0]["id"].as_str().unwrap().to_owned();
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/reject",
            Some(json!({ "ids": [grey], "note": "x".repeat(301) })),
        )
        .await;
    assert_eq!(
        (s, r["error"].as_str().unwrap()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Keep the note under 300 characters."
        )
    );
    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/reject",
            Some(json!({ "ids": [grey, late], "note": "Closed down" })),
        )
        .await;
    assert_eq!(r["rejected"], 1);
    assert_eq!(r["outcomes"][1]["message"], "Already DUPLICATE.");
    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/reject",
            Some(json!({ "ids": [] })),
        )
        .await;
    assert_eq!(r["error"], "Pick at least one candidate.");

    // The duplicate check covers leads and the queue.
    let (_, c) = w
        .call(
            &w.member,
            Method::POST,
            "/research/check-duplicates",
            Some(json!({ "phones": ["+91 98765 43210"] })),
        )
        .await;
    assert_eq!(c["isDuplicate"], true);
    assert_eq!(c["duplicates"][0]["name"], "Old Blue");
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[tokio::test]
async fn discoveries_run_cancel_and_retry() {
    let w = world_with(Some("k")).await;
    let (s, l) = w
        .call(&w.member, Method::GET, "/research/discoveries", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{l}");
    assert_eq!(l["configured"], true);
    assert_eq!(l["defaults"]["business"], json!(["maps", "social"]));

    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/discoveries",
            Some(json!({ "city": "" })),
        )
        .await;
    assert_eq!(
        (s, r["error"].as_str().unwrap()),
        (StatusCode::UNPROCESSABLE_ENTITY, "Pick the city to search.")
    );
    assert_eq!(r["fields"]["city"], "Pick the city to search");

    let body = json!({ "leadType": "business", "city": "Pune", "category": "Cafe", "keywords": "brunch", "targetCount": 50, "aiEvidence": false });
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/discoveries",
            Some(body.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let job = r["job"]["id"].as_str().unwrap().to_owned();
    assert_eq!(r["job"]["label"], "Discover 50 business leads in Pune");
    assert_eq!(r["plan"]["queries"], json!(["Cafe Pune", "brunch Pune"]));
    assert!(
        r["plan"]["planNote"]
            .as_str()
            .unwrap()
            .starts_with("AI search plan unavailable")
    );
    assert_eq!(r["plan"]["searches"].as_array().unwrap().len(), 4);

    let (_, r2) = w
        .call(
            &w.member,
            Method::POST,
            "/research/discoveries",
            Some(body.clone()),
        )
        .await;
    let second = r2["job"]["id"].as_str().unwrap().to_owned();
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/discoveries",
            Some(body.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(
        r["error"],
        "You already have 2 discoveries running. Wait for one to finish or cancel it."
    );

    // Only the person who started it cancels; a running one is not retried.
    let (s, r) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/research/discoveries/{second}/cancel"),
            None,
        )
        .await;
    assert_eq!(
        (s, r["error"].as_str().unwrap()),
        (
            StatusCode::FORBIDDEN,
            "Only the person who started this discovery can cancel it."
        )
    );
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/research/discoveries/{second}/retry"),
            None,
        )
        .await;
    assert_eq!(
        (s, r["error"].as_str().unwrap()),
        (StatusCode::CONFLICT, "That discovery is still running.")
    );
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/research/discoveries/{second}/cancel"),
            None,
        )
        .await;
    assert_eq!(
        (s, r["status"].as_str().unwrap()),
        (StatusCode::OK, "cancelled")
    );

    for _ in 0..10 {
        w.h.run_jobs().await;
    }
    let (s, d) = w
        .call(
            &w.owner,
            Method::GET,
            &format!("/research/discoveries/{job}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(d["job"]["status"], "completed", "{d}");
    let stats = &d["job"]["stats"];
    assert_eq!(stats["searchesTotal"], 4);
    assert_eq!(stats["searchesRun"], 4);
    assert_eq!(stats["found"], 8);
    assert!(
        stats["refused"].as_i64().unwrap() >= 2,
        "the result with no contact is refused: {stats}"
    );
    assert!(
        stats["alreadyQueued"].as_i64().unwrap() >= 1,
        "the same results found twice: {stats}"
    );
    let cands = d["candidates"].as_array().unwrap();
    assert_eq!(cands.len(), 3, "{d}");
    assert!(
        cands
            .iter()
            .all(|c| c["origin"] == "discovery" && c["job"] == job)
    );
    assert!(
        cands.iter().any(|c| c["name"] == "Red Cafe"
            && c["socialProfile"] == "https://www.instagram.com/redcafe/")
    );

    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/research/discoveries/{second}/retry"),
            None,
        )
        .await;
    assert_eq!(r["retryOf"], second);
    let (_, l) = w
        .call(&w.member, Method::GET, "/research/discoveries", None)
        .await;
    assert_eq!(l["total"], 3);

    // Default sources per lead type: owners change them.
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/research/settings",
            Some(json!({ "sources": { "creator": ["maps"] } })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, r) = w
        .call(
            &w.owner,
            Method::PUT,
            "/research/settings",
            Some(json!({ "sources": { "creator": ["maps"] } })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["sources"]["creator"], json!(["maps"]));
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            "/research/settings",
            Some(json!({ "sources": { "creator": ["tv"] }, "revision": 1 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn discovery_needs_the_search_key() {
    let w = world_with(None).await;
    let (_, l) = w
        .call(&w.member, Method::GET, "/research/discoveries", None)
        .await;
    assert_eq!(l["configured"], false);
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/discoveries",
            Some(json!({ "city": "Pune" })),
        )
        .await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(r["code"], "NOT_CONFIGURED");
}

#[tokio::test]
async fn mcp_tools() {
    let w = world_with(Some("k")).await;
    let mut mcp = w.h.mcp().await;
    let names: Vec<String> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for n in [
        "list_lead_candidates",
        "get_lead_candidate",
        "check_lead_duplicates",
        "save_lead_candidates",
        "verify_lead_candidate_evidence",
        "add_qualified_leads",
        "reject_lead_candidates",
        "discover_external_leads",
        "list_lead_search_jobs",
        "get_lead_search_job_status",
        "cancel_lead_search_job",
        "retry_lead_search_job",
    ] {
        assert!(names.iter().any(|x| x == n), "missing {n}");
    }
    let r = mcp
        .call("save_lead_candidates", json!({ "org": ORG, "reason": "Found on the web", "candidates": [
            { "name": "Agent Cafe", "emails": ["a@agentcafe.in"] },
            { "name": "Sourced Cafe", "emails": ["s@sourcedcafe.in"], "sources": [{ "kind": "web", "url": "https://dir.example/s", "title": "Dir", "text": "Sourced Cafe, Pune" }] },
        ] }))
        .await
        .unwrap();
    assert!(
        r["refused"][0]["problems"][0]
            .as_str()
            .unwrap()
            .contains("at least one public source link")
    );
    let id = r["saved"][0]["id"].as_str().unwrap().to_owned();
    let l = mcp
        .call(
            "list_lead_candidates",
            json!({ "org": ORG, "origin": "mcp" }),
        )
        .await
        .unwrap();
    assert_eq!(l["total"], 1);
    let d = mcp
        .call(
            "get_lead_candidate",
            json!({ "org": ORG, "candidate_id": id }),
        )
        .await
        .unwrap();
    let key = d["result"]["criteria"][0]["items"][0]["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let err = mcp
        .call(
            "verify_lead_candidate_evidence",
            json!({ "org": ORG, "reason": "Checked", "candidate_id": id,
            "decisions": [{ "key": key, "status": "verified", "evidence": "On their page" }] }),
        )
        .await
        .unwrap_err();
    assert!(err.contains("needs the public source link"), "{err}");
    let v = mcp
        .call("verify_lead_candidate_evidence", json!({ "org": ORG, "reason": "Checked", "candidate_id": id,
            "decisions": [{ "key": key, "status": "verified", "evidence": "On their page", "source_url": "https://dir.example/s" }] }))
        .await
        .unwrap();
    assert_eq!(v["evidence"][&key]["via"], "mcp");
    let dups = mcp
        .call(
            "check_lead_duplicates",
            json!({ "org": ORG, "emails": ["s@sourcedcafe.in"] }),
        )
        .await
        .unwrap();
    assert_eq!(dups["queued"][0]["id"], id);
    let refused = mcp
        .call("add_qualified_leads", json!({ "org": ORG, "reason": "Approved", "candidate_ids": [id], "allow_unqualified": true }))
        .await
        .unwrap_err();
    assert!(refused.to_lowercase().contains("confirm"), "{refused}");
    let a = mcp
        .call("add_qualified_leads", json!({ "org": ORG, "reason": "Approved", "confirm": true, "candidate_ids": [id], "allow_unqualified": true }))
        .await
        .unwrap();
    assert_eq!(a["outcomes"][0]["outcome"], "added");
    let rj = mcp
        .call(
            "reject_lead_candidates",
            json!({ "org": ORG, "reason": "Not a fit", "confirm": true, "candidate_ids": [id] }),
        )
        .await
        .unwrap();
    assert_eq!(rj["outcomes"][0]["message"], "Already ADDED.");

    let j = mcp
        .call("discover_external_leads", json!({ "org": ORG, "reason": "Find cafes", "city": "Pune", "category": "Cafe", "ai_evidence": false }))
        .await
        .unwrap();
    let job = j["job"]["id"].as_str().unwrap().to_owned();
    let list = mcp
        .call("list_lead_search_jobs", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(list["jobs"][0]["id"], job);
    let c = mcp
        .call(
            "cancel_lead_search_job",
            json!({ "org": ORG, "reason": "Stop", "confirm": true, "job_id": job }),
        )
        .await
        .unwrap();
    assert_eq!(c["status"], "cancelled");
    let st = mcp
        .call(
            "get_lead_search_job_status",
            json!({ "org": ORG, "job_id": job }),
        )
        .await
        .unwrap();
    assert_eq!(st["job"]["status"], "cancelled");
    let again = mcp
        .call(
            "retry_lead_search_job",
            json!({ "org": ORG, "reason": "Again", "job_id": job }),
        )
        .await
        .unwrap();
    assert_eq!(again["retryOf"], job);
}

/// With a search provider connected in Integrations, discovery needs no key on the server.
#[tokio::test]
async fn discovery_searches_through_the_organizations_provider() {
    let ext = Crm::new("http://127.0.0.1:1/dns").with_providers(Providers::default());
    let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(ext))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "sam@acme.com", "member", &["crm"], 1))
        .await;
    let w = World {
        h,
        owner: String::new(),
        member: sso("sam@acme.com", false),
    };
    w.h.connect_lookups(ORG, &["places", "web"]);
    let (_, l) = w
        .call(&w.member, Method::GET, "/research/discoveries", None)
        .await;
    assert_eq!(l["configured"], true);
    let start = || {
        w.call(
            &w.member,
            Method::POST,
            "/research/discoveries",
            Some(json!({ "city": "Pune", "category": "Cafe", "sources": ["maps"], "aiEvidence": false })),
        )
    };
    let ((s, r), _) = tokio::join!(
        start(),
        w.h.ai_reply(ORG, Ok("{ \"queries\": [\"Cafe Pune\"] }"), 5)
    );
    assert_eq!(s, StatusCode::OK, "{r}");
    let job = r["job"]["id"].as_str().unwrap().to_owned();
    // The search itself, then whatever the checks of what it found ask.
    let mut asked = Vec::new();
    let mut run = Box::pin(async {
        for _ in 0..3 {
            w.h.run_jobs().await;
        }
    });
    loop {
        tokio::select! {
            biased;
            () = &mut run => break,
            sent = w.h.lookup_reply(ORG, Ok(json!({ "items": [
                { "title": "Blue Cafe Pune", "address": "FC Road", "phoneNumber": "+91 90000 11111", "ratingCount": 120, "url": "https://maps.example/7" },
            ] }))) => asked.push(sent),
        }
    }
    drop(run);
    assert_eq!(
        (&asked[0]["kind"], &asked[0]["query"], &asked[0]["limit"]),
        (&json!("places"), &json!("Cafe Pune"), &json!(8))
    );
    let (_, d) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/research/discoveries/{job}"),
            None,
        )
        .await;
    assert_eq!(d["job"]["status"], "completed", "{d}");
    assert_eq!(d["job"]["stats"]["found"], 1, "{d}");
    w.h.drop().await;
}

#[tokio::test]
async fn research_repeats_on_its_own() {
    let w = world_with(Some("k")).await;
    let base = mocks().await;
    let crm = Crm::new(format!("{base}/dns")).with_providers(Providers {
        serper_url: format!("{base}/places"),
        serper_key: Some("k".into()),
        search_url: format!("{base}/search"),
        ..Providers::default()
    });
    let req = json!({ "leadType": "business", "city": "Pune", "category": "Cafe", "targetCount": 5, "aiEvidence": false });
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/repeats",
            Some(json!({ "request": req, "everyDays": 3 })),
        )
        .await;
    assert_eq!(
        (s, r["fields"]["everyDays"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("Repeat every 7, 14, 30 or 90 days")
        )
    );
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/repeats",
            Some(json!({ "request": { "city": "" }, "everyDays": 7 })),
        )
        .await;
    assert_eq!(
        (s, r["fields"]["city"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("Pick the city to search")
        )
    );
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/repeats",
            Some(json!({ "request": req, "everyDays": 7 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["label"], "Discover 5 business leads in Pune");
    assert!(r["nextRunAt"].is_string() && r["lastRunAt"].is_null());
    let id = r["id"].as_str().unwrap().to_owned();
    let (s, r) = w
        .call(
            &w.owner,
            Method::POST,
            "/research/repeats",
            Some(json!({ "request": { "city": "Mumbai" }, "everyDays": 90 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let owners = r["id"].as_str().unwrap().to_owned();

    // A member changes only their own; an owner any.
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/research/repeats/{owners}"),
            Some(json!({ "paused": true })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, r) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/research/repeats/{id}"),
            Some(json!({ "paused": true })),
        )
        .await;
    assert_eq!(
        (s, &r["paused"], &r["nextRunAt"]),
        (StatusCode::OK, &json!(true), &Value::Null)
    );
    let (_, r) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/research/repeats/{id}"),
            Some(json!({ "paused": false, "everyDays": 14 })),
        )
        .await;
    assert_eq!(
        (r["everyDays"].as_i64(), r["paused"].as_bool()),
        (Some(14), Some(false))
    );
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/research/repeats/{id}"),
            Some(json!({ "everyDays": 5 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, r) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/research/repeats/{id}"),
            Some(json!({})),
        )
        .await;
    assert_eq!((s, r["id"].as_str()), (StatusCode::OK, Some(id.as_str())));
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/research/repeats/nope",
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Nothing is due yet; fifteen days on, both of the member's and the owner's run is due only for the member's.
    assert_eq!(
        super::repeat::sweep(&crm, &w.h.records, crate::store::now_ms())
            .await
            .unwrap(),
        0
    );
    let later = crate::store::now_ms() + 15 * 86_400_000;
    assert_eq!(
        super::repeat::sweep(&crm, &w.h.records, later)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        super::repeat::sweep(&crm, &w.h.records, later)
            .await
            .unwrap(),
        0,
        "never twice"
    );
    let (_, l) = w
        .call(&w.member, Method::GET, "/research/repeats", None)
        .await;
    assert_eq!(l["everyDays"], json!([7, 14, 30, 90]));
    let mine = l["repeats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == id)
        .unwrap()
        .clone();
    assert_eq!(mine["lastError"], "", "{mine}");
    let job = mine["lastJob"].as_str().unwrap();
    let (s, d) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/research/discoveries/{job}"),
            None,
        )
        .await;
    assert_eq!(
        (s, d["job"]["startedBy"].as_str()),
        (StatusCode::OK, Some("sam@acme.com")),
        "{d}"
    );

    // One set up by somebody who is no longer a member says why it did not start.
    w.h.records
        .db
        .collection::<mongodb::bson::Document>(super::repeat::REPEATS)
        .update_one(
            doc! { "_id": mongodb::bson::oid::ObjectId::parse_str(&owners).unwrap() },
            doc! { "$set": { "createdBy": "gone@acme.com" } },
        )
        .await
        .unwrap();
    let much_later = later + 100 * 86_400_000;
    assert_eq!(
        super::repeat::sweep(&crm, &w.h.records, much_later)
            .await
            .unwrap(),
        2
    );
    let (_, l) = w
        .call(&w.owner, Method::GET, "/research/repeats", None)
        .await;
    let gone = l["repeats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == owners)
        .unwrap()
        .clone();
    assert!(
        gone["lastError"]
            .as_str()
            .unwrap()
            .starts_with("The person who set this up can no longer open the CRM"),
        "{gone}"
    );

    // Deleting: the member only their own.
    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/research/repeats/{owners}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, r) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/research/repeats/{id}"),
            None,
        )
        .await;
    assert_eq!((s, &r["deleted"]), (StatusCode::OK, &json!(true)));

    // The tools: the operator lists, changes and deletes; it cannot set one up, since a repeat runs as a member.
    let mut mcp = w.h.mcp().await;
    let l = mcp
        .call("list_research_repeats", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(l["repeats"].as_array().unwrap().len(), 1);
    let err = mcp
        .call(
            "schedule_research_repeat",
            json!({ "org": ORG, "reason": "Weekly leads", "city": "Pune", "every_days": 7 }),
        )
        .await
        .unwrap_err();
    assert!(err.contains("Only a member of the organization"), "{err}");
    let c = mcp
        .call(
            "change_research_repeat",
            json!({ "org": ORG, "reason": "Less often", "repeat_id": owners, "every_days": 30 }),
        )
        .await
        .unwrap();
    assert_eq!(c["everyDays"], 30);
    let d = mcp
        .call(
            "delete_research_repeat",
            json!({ "org": ORG, "reason": "Not needed", "repeat_id": owners, "confirm": true }),
        )
        .await
        .unwrap();
    assert_eq!(d["deleted"], true);
}

#[tokio::test]
async fn at_most_twenty_repeats() {
    let w = world_with(Some("k")).await;
    for i in 0..20 {
        let (s, r) = w
            .call(
                &w.member,
                Method::POST,
                "/research/repeats",
                Some(json!({ "request": { "city": format!("City {i}") }, "everyDays": 30 })),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{r}");
    }
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/repeats",
            Some(json!({ "request": { "city": "One more" }, "everyDays": 30 })),
        )
        .await;
    assert_eq!(
        (s, r["error"].as_str().unwrap()),
        (
            StatusCode::CONFLICT,
            "An organization keeps at most 20 repeating researches. Delete one first."
        )
    );
}

/// What was found about a lead that is in the CRM fills what it lacks, and nothing else.
async fn merges(w: &World, candidate: &str, lead: &str) {
    let post = |body: Value| w.call(&w.member, Method::POST, "/research/merge", Some(body));
    let (s, v) = post(json!({ "lead": lead, "candidate": candidate })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["name"], "Late Cafe Lead");
    let (_, d) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/research/candidates/{candidate}"),
            None,
        )
        .await;
    assert_eq!(d["decision"]["lead"], lead, "{d}");
    let found = json!({ "lead": lead, "website": "https://late.example", "mapLink": "https://www.google.com/maps?q=26.8,80.9",
        "phones": ["+91 90000 22222", "bad", "+91 90000 33333"], "emails": ["LATE@cafe.in", "two@cafe.in", "three@cafe.in"] });
    let (s, v) = post(found.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let filled = v["filled"].as_array().unwrap();
    for part in ["map link", "phone", "email"] {
        assert!(filled.contains(&json!(part)), "{part}: {v}");
    }
    let saved = w.h.records.get(ORG, "leads", lead).await.unwrap().unwrap();
    let contacts = crate::leads::model::contacts_of(&saved.values);
    let pairs: Vec<_> = contacts
        .iter()
        .map(|c| (c.phone.as_str(), c.email.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("+91 90000 22222", "late@cafe.in"),
            ("+91 90000 33333", "two@cafe.in"),
            ("", "three@cafe.in")
        ]
    );
    let (_, v) = post(found).await;
    assert_eq!(v["filled"], json!([]));
    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            "/research/candidates",
            Some(json!({ "candidates": [cand("Else", "else@cafe.in")] })),
        )
        .await;
    let other = r["saved"][0]["id"].as_str().unwrap();
    let (s, _) = post(json!({ "lead": lead, "candidate": other })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
