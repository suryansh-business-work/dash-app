//! Finding a place for the pin of an address: Integrations is asked, and only the fields of an address come back.

use super::*;
use crate::signup::LINE;
use portal_engine::asks::serve;

#[tokio::test]
async fn a_place_is_found_through_integrations_and_cut_down_to_an_address() {
    let w = world_with(true).await;
    let brain = |asked: &Value| match (
        asked["kind"].as_str(),
        asked["args"]["placeId"].as_str(),
        asked["args"]["q"].as_str(),
    ) {
        (Some("places.search"), _, Some("nowhere")) => Ok(json!({ "other": true })),
        (Some("places.search"), _, _) => Ok(json!({ "items": [
            { "placeId": "p1", "name": "Hazratganj", "line": "Lucknow, India", "key": "do-not-show" },
            { "placeId": "", "name": "No id" },
        ] })),
        (Some("places.details"), Some("far"), _) => Ok(json!({ "lat": 200, "lng": 80.95 })),
        (Some("places.details"), _, _) => Ok(
            json!({ "lat": 26.85, "lng": 80.95, "line1": " Hazratganj ", "city": "Lucknow", "postalCode": "226001", "key": "x" }),
        ),
        _ => Err("The places service is down".to_owned()),
    };
    let work = async {
        let ask =
            |path: &'static str, body: Value| w.call(&w.member, Method::POST, path, Some(body));
        (
            ask("/places/search", json!({ "q": "Hazrat" })).await,
            ask("/places/search", json!({ "q": "ab" })).await,
            ask("/places/search", json!({ "q": "nowhere" })).await,
            ask("/places/details", json!({ "placeId": "p1" })).await,
            ask("/places/details", json!({ "placeId": "far" })).await,
            ask("/places/details", json!({ "placeId": "two words" })).await,
        )
    };
    let ((found, short, odd, details, far, bad), asked) =
        serve(&LINE, &w.h, ORG, work, brain).await;

    assert_eq!(found.0, StatusCode::OK, "{}", found.1);
    assert_eq!(
        found.1,
        json!({ "items": [{ "placeId": "p1", "name": "Hazratganj", "line": "Lucknow, India" }] })
    );
    assert_eq!(short.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(odd.0, StatusCode::BAD_GATEWAY);
    assert_eq!(details.0, StatusCode::OK, "{}", details.1);
    assert_eq!(details.1["line1"], "Hazratganj");
    assert_eq!(
        (
            &details.1["lat"],
            &details.1["lng"],
            &details.1["postalCode"]
        ),
        (&json!(26.85), &json!(80.95), &json!("226001"))
    );
    assert!(
        details.1.get("key").is_none(),
        "only the fields of an address"
    );
    assert_eq!(far.0, StatusCode::BAD_GATEWAY, "a pin that is no pin");
    assert_eq!(bad.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(asked.len(), 4, "a bad question never reaches Integrations");
    assert_eq!(asked[0]["args"], json!({ "q": "Hazrat" }));
    w.h.drop().await;
}
