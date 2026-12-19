//! People who were signed out, removed or suspended while a portal is open (`revoked.rs`): every way in closes at
//! once, for them only.

use super::blocks::Stream;
use super::{Harness, member_event, org_event};
use crate::events::{self, Envelope};
use crate::testdata::SAMPLE;
use axum::body::Body;
use axum::http::{Method, StatusCode};
use jsonwebtoken::get_current_timestamp;
use mongodb::bson::{Document, doc};
use serde_json::{Value, json};

const ASHA: &str = "asha@acme.com";
const RAVI: &str = "ravi@acme.com";

/// A sign-in of `email` in session `sid`, made `ago` seconds ago.
fn sign_in(email: &str, sid: &str, ago: u64) -> String {
    let made = get_current_timestamp() - ago;
    crate::testing::token(json!({
        "sub": format!("id-{email}"), "email": email, "name": "Tester", "adm": false, "sid": sid,
        "iss": crate::auth::ISSUER, "aud": crate::auth::AUDIENCE, "iat": made, "exp": made + 43_200
    }))
}

fn ended(email: &str, session: Value, except: Value, ago: u64) -> Envelope {
    let data = json!({
        "user": format!("id-{email}"), "email": email, "session": session, "except": except,
        "before": get_current_timestamp() - ago,
    });
    Envelope::new(crate::revoked::EVENT, "superadmin", "", email, 0, data)
}

fn removed(email: &str) -> Envelope {
    let data = json!({ "org": "acme", "email": email });
    Envelope::new(
        "superadmin.member.removed",
        "superadmin",
        "acme",
        "",
        0,
        data,
    )
}

async fn harness() -> Harness {
    let h = Harness::new(SAMPLE, true, false).await;
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(member_event("acme", ASHA, "owner", &[], 1)).await;
    h.send(member_event("acme", RAVI, "admin", &[], 1)).await;
    h
}

async fn opens(h: &Harness, token: &str) -> StatusCode {
    let path = "/api/o/acme/m/deals";
    h.call(Method::GET, path, None, Some(token)).await.0
}

#[tokio::test]
async fn a_session_that_was_ended_is_out_and_others_go_on() {
    let h = harness().await;
    let laptop = sign_in(ASHA, "laptop", 60);
    let phone = sign_in(ASHA, "phone", 50);
    let ravi = sign_in(RAVI, "laptop-2", 60);
    let file = h
        .upload("/api/o/acme/files", "a.txt", b"hello", Some(&laptop))
        .await;
    assert_eq!(file.0, StatusCode::CREATED, "{}", file.1);
    let file = format!("/api/o/acme/files/{}", file.1["id"].as_str().unwrap());

    let gone = ended(ASHA, json!("laptop"), Value::Null, 0);
    h.send(gone.clone()).await;
    for (method, path, body) in [
        (Method::GET, "/api/session", None),
        (Method::GET, "/api/o/acme/m/deals", None),
        (
            Method::POST,
            "/api/o/acme/m/deals",
            Some(json!({ "values": { "name": "Late" } })),
        ),
        (Method::GET, "/api/o/acme/live", None),
        (Method::GET, &file, None),
    ] {
        let (s, answer) = h.call(method, path, body, Some(&laptop)).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{path}");
        assert!(answer["login"].as_str().unwrap().ends_with("/sso"));
    }
    // The mobile app sends the same token as a bearer token; MCP never took one.
    let bearer = format!("Bearer {laptop}");
    let path = "/api/session";
    let (s, _) = h
        .call_with(Method::GET, path, None, None, &[("authorization", &bearer)])
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = h
        .call_with(
            Method::POST,
            "/mcp",
            Some(json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })),
            None,
            &[("authorization", &bearer)],
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    assert_eq!(opens(&h, &phone).await, StatusCode::OK);
    assert_eq!(opens(&h, &ravi).await, StatusCode::OK);
    let (s, _) = h.call(Method::GET, &file, None, Some(&phone)).await;
    assert_eq!(s, StatusCode::OK);
    h.drop().await;
}

#[tokio::test]
async fn signed_out_everywhere_survives_a_restart_and_a_new_sign_in_works() {
    let h = harness().await;
    let old = sign_in(ASHA, "laptop", 60);
    let here = sign_in(ASHA, "here", 60);
    let others = ended(ASHA, Value::Null, json!("here"), 30);
    let all = ended(ASHA, Value::Null, Value::Null, 40);
    // Delivered as the queue would, twice, the newer one first.
    for ev in [&others, &all, &others, &all] {
        let body = serde_json::to_vec(ev).unwrap();
        events::handle_bytes(&h.records, &ev.kind, &body)
            .await
            .unwrap();
    }
    assert_eq!(opens(&h, &old).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        opens(&h, &here).await,
        StatusCode::UNAUTHORIZED,
        "made before everywhere was signed out"
    );
    let fresh = sign_in(ASHA, "here", 35);
    assert_eq!(opens(&h, &fresh).await, StatusCode::OK, "the session kept");
    assert_eq!(
        opens(&h, &sign_in(ASHA, "laptop", 35)).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        opens(&h, &sign_in(ASHA, "new", 0)).await,
        StatusCode::OK,
        "a new sign-in"
    );

    // What a portal knows after a restart (and another replica) comes from the database.
    let again = crate::revoked::Revoked::default();
    again.load(&h.records.db, None).await.unwrap();
    let who = |session, made| crate::revoked::SignIn {
        user: "id-asha@acme.com",
        email: ASHA,
        session: Some(session),
        made: made as i64,
    };
    let now = get_current_timestamp();
    assert!(again.ended(who("laptop", now - 60)));
    assert!(!again.ended(who("here", now - 35)));
    let rows = h.records.db.collection::<Document>(crate::revoked::REVOKED);
    assert_eq!(
        rows.count_documents(doc! { "kind": { "$ne": "member" } })
            .await
            .unwrap(),
        2,
        "repeats add nothing"
    );
    h.drop().await;
}

#[tokio::test]
async fn open_streams_end_with_the_sign_in_or_the_membership() {
    let h = harness().await;
    let open = async |token: String| {
        let path = "/api/o/acme/live";
        let res = h
            .raw(Method::GET, path, Body::empty(), None, Some(&token))
            .await;
        let mut stream = Stream::of(res);
        assert_eq!(stream.next().await.unwrap().0, "ready");
        stream
    };
    let mut laptop = open(sign_in(ASHA, "laptop", 60)).await;
    let mut phone = open(sign_in(ASHA, "phone", 60)).await;
    let mut ravi = open(sign_in(RAVI, "laptop", 60)).await;
    h.send(ended(ASHA, json!("laptop"), Value::Null, 0)).await;
    assert!(laptop.over().await, "signed out");
    h.send(removed(RAVI)).await;
    assert!(ravi.over().await, "removed");
    let everyone = crate::live::Audience::everyone();
    let live = h.records.live();
    live.publish("acme", "hello", json!({}), everyone).await;
    assert!(phone.next().await.is_some(), "another session goes on");
    let mut off = org_event("acme", 2, "Acme");
    off.data["status"] = json!("suspended");
    h.send(off).await;
    assert!(phone.over().await, "the organization is suspended");
    h.drop().await;
}

#[tokio::test]
async fn late_events_neither_bring_a_removed_member_back_nor_drop_an_invited_one() {
    let h = harness().await;
    let ravi = sign_in(RAVI, "laptop", 60);
    let at = |ev: &mut Envelope, minutes_ago: i64| {
        let ms = mongodb::bson::DateTime::now().timestamp_millis() - minutes_ago * 60_000;
        ev.occurred_at = mongodb::bson::DateTime::from_millis(ms)
            .try_to_rfc3339_string()
            .unwrap();
    };
    let mut early = member_event("acme", RAVI, "owner", &[], 2);
    at(&mut early, 5);
    let gone = removed(RAVI);
    h.send(gone.clone()).await;
    h.send(early).await;
    assert_eq!(opens(&h, &ravi).await, StatusCode::FORBIDDEN);
    // Invited again: the numbering starts over, and the old removal comes once more.
    let mut again = member_event("acme", RAVI, "admin", &[], 1);
    at(&mut again, -1);
    h.send(again).await;
    assert_eq!(opens(&h, &ravi).await, StatusCode::OK);
    h.send(gone).await;
    assert_eq!(opens(&h, &ravi).await, StatusCode::OK);
    h.drop().await;
}
