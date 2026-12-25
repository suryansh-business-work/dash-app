//! Reading calendars against a local mock of the Google Calendar API.

use crate::calendar::{self, ACCOUNTS, EVENTS, event};
use crate::inbound_tests::harness;
use crate::mock_tests::{Reply, Seen, conn, mock, ok};
use crate::ops_tests::{answered, please};
use crate::requests_in::allowed;
use crate::routes_tests::add;
use crate::store;
use mongodb::bson::doc;
use serde_json::{Value, json};

const PRIMARY: &str = "/calendar/v3/calendars/primary/events";
const ME: &str = "/v1/userinfo";

async fn run(
    config: Value,
    replies: Vec<(&'static str, Reply)>,
    args: Value,
) -> (Result<Value, String>, Vec<Seen>) {
    let (ctx, seen) = mock(replies).await;
    let mut c = conn("google-calendar", config, json!({ "access_token": "tok" }));
    let said = calendar::work(&ctx, &mut c, EVENTS, &args).await;
    let seen = seen.lock().unwrap().clone();
    (said, seen)
}

fn day() -> Value {
    json!({ "from": "2026-12-24T00:00:00Z", "to": "2026-12-25T00:00:00Z" })
}

fn sync() -> Value {
    json!({ "id": "e1_20261224T093000Z", "status": "confirmed", "summary": "Weekly sync",
        "hangoutLink": "https://meet.google.com/abc-defg-hij", "organizer": { "email": "ravi@acme.com" },
        "start": { "dateTime": "2026-12-24T15:00:00+05:30" }, "end": { "dateTime": "2026-12-24T15:30:00+05:30" },
        "attendees": [{ "email": "ravi@acme.com" }, { "email": "asha@acme.com", "self": true, "responseStatus": "accepted" }] })
}

fn with(change: Value) -> Value {
    let mut e = sync();
    e.as_object_mut()
        .unwrap()
        .extend(change.as_object().unwrap().clone());
    e
}

#[test]
fn only_the_note_taker_reads_calendars_and_reading_changes_nothing() {
    for kind in [ACCOUNTS, EVENTS] {
        assert!(allowed("ai", kind), "{kind}");
        assert!(
            !allowed("crm", kind) && !allowed("marketing", kind),
            "{kind}"
        );
        assert_eq!(crate::ops::slot_for(kind), Some("calendar"));
        assert!(!crate::ops::changes(kind));
    }
}

#[test]
fn leaves_out_what_nobody_would_sit_in() {
    let e = event(&sync()).unwrap();
    assert_eq!(
        e,
        json!({ "id": "e1_20261224T093000Z", "title": "Weekly sync", "start": "2026-12-24T15:00:00+05:30",
            "end": "2026-12-24T15:30:00+05:30", "link": "https://meet.google.com/abc-defg-hij",
            "organizer": "ravi@acme.com", "people": 2, "guests": ["ravi@acme.com"] })
    );
    let room = json!({ "attendees": [{ "email": "Room@acme.com", "resource": true }, { "email": "Asha@blue.in" }, {}] });
    assert_eq!(
        event(&with(room)).unwrap()["guests"],
        json!(["asha@blue.in"])
    );
    for gone in [
        json!({ "status": "cancelled" }),
        json!({ "start": { "date": "2026-12-24" } }),
        json!({ "attendees": [{ "email": "asha@acme.com", "self": true, "responseStatus": "declined" }] }),
    ] {
        assert_eq!(event(&with(gone.clone())), None, "{gone}");
    }
    let other = json!({ "summary": "", "hangoutLink": null, "attendees": null, "conferenceData": { "entryPoints": [
        { "entryPointType": "phone", "uri": "tel:+91" }, { "entryPointType": "video", "uri": "https://zoom.us/j/1" }] } });
    let e = event(&with(other)).unwrap();
    assert_eq!(
        (&e["title"], &e["link"], &e["people"]),
        (
            &json!("(No title)"),
            &json!("https://zoom.us/j/1"),
            &json!(0)
        )
    );
}

#[tokio::test]
async fn reads_a_day_page_by_page() {
    let (said, seen) = run(
        json!({}),
        vec![(
            PRIMARY,
            ok(json!({ "items": [sync()], "nextPageToken": "n" })),
        )],
        day(),
    )
    .await;
    assert_eq!(said.unwrap()["events"].as_array().unwrap().len(), 4);
    assert_eq!((seen.len(), seen[0].auth.as_str()), (4, "Bearer tok"));
    for part in [
        "singleEvents=true",
        "orderBy=startTime",
        "timeMin=2026-12-24T00%3A00%3A00Z",
    ] {
        assert!(seen[0].query.contains(part), "{}", seen[0].query);
    }
    assert!(!seen[0].query.contains("pageToken") && seen[1].query.contains("pageToken=n"));

    let team = "/calendar/v3/calendars/team@group.calendar.google.com/events";
    let named = json!({ "calendar_id": "team@group.calendar.google.com" });
    let (said, _) = run(named, vec![(team, ok(json!({ "items": [] })))], day()).await;
    assert_eq!(said.unwrap(), json!({ "events": [] }));

    let (said, seen) = run(json!({}), vec![], json!({ "from": "2026-12-24T00:00:00Z" })).await;
    assert!(said.unwrap_err().contains("from when until when") && seen.is_empty());
}

#[tokio::test]
async fn the_test_says_whose_calendar_it_is() {
    let replies = vec![
        (ME, ok(json!({ "sub": "1", "email": "asha@acme.com" }))),
        (PRIMARY, ok(json!({ "summary": "Asha", "items": [] }))),
    ];
    let (ctx, _) = mock(replies).await;
    let mut c = conn(
        "google-calendar",
        json!({}),
        json!({ "access_token": "tok" }),
    );
    let said = calendar::test(&ctx, &mut c).await.unwrap();
    assert_eq!(
        said,
        "Connected as asha@acme.com. The calendar \"Asha\" can be read."
    );
    assert!(
        calendar::work(&ctx, &mut c, "calendar.delete", &json!({}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_ai_portal_hears_which_calendars_are_connected() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let keys = json!({ "client_id": "cid", "client_secret": "calendar-secret" });
    let id = add(&h, "google-calendar", "Asha's calendar", keys.clone()).await;
    add(&h, "google-calendar", "Ravi's calendar", keys).await;
    let connected =
        doc! { "$set": { "status": "connected", "account": { "name": "asha@acme.com" } } };
    store::coll(&h.records.db)
        .update_one(doc! { "_id": &id }, connected)
        .await
        .unwrap();
    h.send(please("ai", "q1", "demo", ACCOUNTS, &json!({}), ""))
        .await;
    let v = answered(&h, "ai", "demo", "q1").await;
    let list = v["data"]["accounts"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{v}");
    assert_eq!(
        (&list[0]["id"], &list[0]["account"], &list[0]["problem"]),
        (&json!(id), &json!("asha@acme.com"), &Value::Null)
    );
    assert!(
        list[1]["problem"].as_str().unwrap().contains("not working"),
        "{v}"
    );
    assert!(!v.to_string().contains("calendar-secret"), "{v}");
    h.drop().await;
}
