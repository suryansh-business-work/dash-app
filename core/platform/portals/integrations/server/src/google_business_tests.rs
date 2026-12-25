//! Google Business Profile against a local mock of Google's APIs.

use crate::google_business::{KINDS, work};
use crate::mock_tests::{Reply, Seen, conn, mock, ok};
use crate::requests_in::allowed;
use serde_json::{Value, json};

const ACCOUNTS: &str = "/v1/accounts";
const PLACES: &str = "/v1/accounts/1/locations";
const REVIEWS: &str = "/v4/accounts/1/locations/2/reviews";

async fn run(
    replies: Vec<(&'static str, Reply)>,
    kind: &str,
    args: Value,
) -> (Result<Value, String>, Vec<Seen>) {
    let mut c = conn(
        "google-business",
        json!({}),
        json!({ "access_token": "tok" }),
    );
    let (ctx, seen) = mock(replies).await;
    let said = work(&ctx, &mut c, &format!("googlebusiness.{kind}"), &args).await;
    let seen = seen.lock().unwrap().clone();
    (said, seen)
}

fn one_account() -> (&'static str, Reply) {
    let all = json!({ "accounts": [{ "name": "accounts/1", "accountName": "Acme" }] });
    (ACCOUNTS, ok(all))
}

#[test]
fn only_customers_asks() {
    for kind in KINDS {
        assert!(allowed("customers", kind) && !allowed("marketing", kind));
        assert_eq!(crate::ops::slot_for(kind), Some("business-profile"));
    }
    assert!(crate::ops::changes("googlebusiness.reply"));
    assert!(!crate::ops::changes("googlebusiness.reviews"));
}

#[tokio::test]
async fn places_are_listed() {
    let places = ok(json!({ "locations": [{
        "name": "locations/2", "title": "Casa", "storefrontAddress": { "addressLines": ["1 Hill Road"], "locality": "Pune" },
        "metadata": { "placeId": "ChIJ1", "newReviewUri": "https://search.google.com/local/writereview?placeid=ChIJ1" },
    }] }));
    let (said, seen) = run(
        vec![one_account(), (PLACES, places)],
        "locations",
        json!({}),
    )
    .await;
    let said = said.unwrap();
    let one = &said["locations"][0];
    assert_eq!(one["location"], "accounts/1/locations/2");
    assert_eq!(one["address"], "1 Hill Road, Pune");
    assert_eq!(one["placeId"], "ChIJ1");
    assert_eq!(seen[1].auth, "Bearer tok");
    assert!(seen[1].query.contains("readMask="));
}

#[tokio::test]
async fn reviews_come_in_one_shape_and_are_answered() {
    let page = ok(
        json!({ "averageRating": 4.5, "totalReviewCount": 2, "nextPageToken": "p2", "reviews": [
        { "name": "accounts/1/locations/2/reviews/r1", "reviewer": { "displayName": "Ida" }, "starRating": "FIVE",
          "comment": "Lovely", "createTime": "2026-12-01T10:00:00Z", "updateTime": "2026-12-01T10:00:00Z",
          "reviewReply": { "comment": "Thanks", "updateTime": "2026-12-02T10:00:00Z" } },
        { "name": "accounts/1/locations/2/reviews/r2", "reviewer": { "isAnonymous": true }, "starRating": "ONE" },
    ] }),
    );
    let args = json!({ "location": "accounts/1/locations/2", "pageToken": "p1" });
    let (said, seen) = run(vec![(REVIEWS, page)], "reviews", args).await;
    let said = said.unwrap();
    assert_eq!(said["nextPageToken"], "p2");
    let stars = |n: usize| said["reviews"][n]["stars"].as_u64();
    assert_eq!((stars(0), stars(1)), (Some(5), Some(1)));
    assert_eq!(said["reviews"][0]["reply"]["text"], "Thanks");
    assert!(said["reviews"][1]["reply"].is_null());
    assert!(seen[0].query.contains("pageToken=p1"));

    let done = ok(json!({ "comment": "Sorry", "updateTime": "2026-12-03T10:00:00Z" }));
    let path = "/v4/accounts/1/locations/2/reviews/r2/reply";
    let args = json!({ "review": "accounts/1/locations/2/reviews/r2", "text": "Sorry" });
    let (said, seen) = run(vec![(path, done)], "reply", args).await;
    assert_eq!(said.unwrap()["text"], "Sorry");
    assert_eq!(seen[0].method, "PUT");
    assert_eq!(seen[0].json(), json!({ "comment": "Sorry" }));
}

#[tokio::test]
async fn wrong_names_never_reach_google() {
    let name = "accounts/1/locations/2/reviews/r2";
    for (kind, args) in [
        ("reviews", json!({ "location": "accounts/1/../2" })),
        ("reviews", json!({ "location": "accounts/1" })),
        ("reply", json!({ "review": "x", "text": "Hi" })),
        ("reply", json!({ "review": name, "text": "" })),
        ("reply", json!({ "review": name, "text": "x".repeat(4097) })),
    ] {
        let (said, seen) = run(vec![], kind, args).await;
        assert!(said.is_err() && seen.is_empty(), "{kind}");
    }
    let refused = (
        403,
        json!({ "error": { "message": "Quota exceeded" } }),
        vec![],
    );
    let (said, _) = run(vec![(ACCOUNTS, refused)], "locations", json!({})).await;
    assert!(said.unwrap_err().contains("Quota exceeded"));
}

#[tokio::test]
async fn a_connection_says_whose_it_is() {
    let keys = || json!({ "access_token": "tok" });
    let (ctx, _) = mock(vec![one_account()]).await;
    let mut c = conn("google-business", json!({}), keys());
    let said = crate::adapters::test(&ctx, &mut c).await;
    assert_eq!(said.unwrap(), "Connected as Acme.");
    let (ctx, _) = mock(vec![(ACCOUNTS, ok(json!({})))]).await;
    let said = crate::adapters::test(&ctx, &mut c).await;
    assert!(said.unwrap_err().contains("manages no Business Profile"));
}
