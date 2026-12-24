//! The Nearby tab of a lead end to end against MongoDB (`TEST_MONGODB_URI`): leads around a lead by straight-line
//! distance, the radius and type filters, the shortlist and the MCP tools.

use super::tests::{ORG, cafe, world};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

fn pinned(name: &str, phone: &str, lat: f64, lng: f64) -> Value {
    let mut v = cafe(name, phone);
    v["mapLink"] = json!(format!("https://www.google.com/maps/@{lat},{lng},17z"));
    v
}

fn id(v: &Value) -> String {
    v["id"].as_str().expect("id").to_owned()
}

fn names(v: &Value) -> Vec<String> {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn nearby_lists_leads_around_a_lead_and_keeps_a_shortlist() {
    let w = world().await;
    let centre = id(&w
        .created(pinned("Centre Cafe", "+91 98765 40001", 26.85, 80.949))
        .await);
    let near = id(&w
        .created(pinned("Near Bakery", "+91 98765 40002", 26.86, 80.95))
        .await);
    // Only a city: its distance is approximate.
    let city = id(&w.created(cafe("City Studio", "+91 98765 40003")).await);
    let mut far = pinned("Far Gym", "+91 98765 40004", 19.07, 72.87);
    far["leadType"] = json!("partner");
    w.created(far).await;
    let mut nowhere = cafe("Nowhere Shop", "+91 98765 40005");
    nowhere["city"] = json!("Atlantis");
    let nowhere = id(&w.created(nowhere).await);

    let path = format!("/leads/{centre}/nearby");
    let (s, v) = w.call(&w.member, Method::GET, &path, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(names(&v), ["City Studio", "Near Bakery"], "{v}");
    assert_eq!(v["centre"]["name"], "Centre Cafe");
    assert_eq!(v["radiusKm"], 5.0);
    assert_eq!(v["unlocated"], 1);
    assert_eq!(v["measure"], "straight");
    let first = &v["items"][1];
    assert_eq!(first["approximate"], false);
    assert_eq!(first["phone"], "+91 98765 40002");
    assert!(first["distanceKm"].as_f64().unwrap() < 2.0);
    assert_eq!(v["items"][0]["approximate"], true);

    // The whole country: the far lead comes too, and only partners when asked.
    let (_, v) = w
        .call(
            &w.member,
            Method::GET,
            &format!("{path}?radiusKm=50&leadType=partner"),
            None,
        )
        .await;
    assert_eq!(v["total"], 0, "{v}");
    let (s, v) = w
        .call(&w.member, Method::GET, &format!("{path}?radiusKm=60"), None)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");

    // The shortlist.
    let keep = format!("{path}/{near}");
    let (s, v) = w
        .call(
            &w.member,
            Method::PUT,
            &keep,
            Some(json!({ "shortlisted": true })),
        )
        .await;
    assert_eq!((s, v["count"].clone()), (StatusCode::OK, json!(1)), "{v}");
    let (_, v) = w
        .call(
            &w.member,
            Method::GET,
            &format!("{path}?shortlisted=true"),
            None,
        )
        .await;
    assert_eq!(names(&v), ["Near Bakery"]);
    assert_eq!(v["items"][0]["shortlisted"], true);
    assert_eq!(v["shortlisted"], 1);
    let (_, v) = w
        .call(
            &w.member,
            Method::PUT,
            &keep,
            Some(json!({ "shortlisted": false })),
        )
        .await;
    assert_eq!(v["count"], 0);
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("{path}/{centre}"),
            Some(json!({ "shortlisted": true })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("{path}/gone"),
            Some(json!({ "shortlisted": true })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // A lead with no place has no list; a lead that does not exist is not found.
    let (_, v) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/leads/{nowhere}/nearby"),
            None,
        )
        .await;
    assert!(v["centre"].is_null() && v["why"].is_string(), "{v}");
    let roads = format!("/leads/{nowhere}/nearby/roads");
    let (s, v) = w
        .call(&w.member, Method::POST, &roads, Some(json!({})))
        .await;
    assert_eq!((s, &v["items"]), (StatusCode::OK, &json!([])));
    let (s, _) = w
        .call(&w.member, Method::GET, "/leads/gone/nearby", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // The MCP tools.
    let mut mcp = w.h.mcp().await;
    let v = mcp
        .call(
            "crm_lead_nearby",
            json!({ "org": ORG, "id": centre, "radiusKm": 10 }),
        )
        .await
        .unwrap();
    assert_eq!(v["total"], 2, "{v}");
    let v = mcp
        .call(
            "crm_shortlist_nearby_lead",
            json!({ "org": ORG, "reason": "Good match", "id": centre, "other": city, "shortlisted": true }),
        )
        .await
        .unwrap();
    assert_eq!(v["shortlisted"], true);
    w.h.drop().await;
}
