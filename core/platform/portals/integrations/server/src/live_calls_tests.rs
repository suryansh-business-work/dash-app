//! A call from its first ring to its end: the steps each carrier reports, hanging up, which connections a portal may
//! call through, and calls people make from their browser.

use crate::call_costs;
use crate::health_tests::{MEMBER, OWNER, by, company};
use crate::inbound_tests::{harness, harness_with, outside};
use crate::mock_tests::{Reply, Seen, answer, conn, mock_live, ok};
use crate::ops_tests::{answered, please};
use crate::receipts::{State, read};
use crate::routes_tests::add;
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, doc};
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const HANGUP: &str = "/api/v1/Account/A1/Call/u1/";

fn step(provider: &str, post: Value) -> Option<(State, String, String, Option<i64>)> {
    let r = read(&conn(provider, json!({}), json!({})), &post).pop()?;
    Some((r.state, r.refs[0].clone(), r.call, r.seconds))
}

#[test]
fn twilio_tells_both_legs() {
    let leg = |parent: &str, status: &str| {
        step(
            "twilio-voice",
            json!({ "CallSid": if parent.is_empty() { "CA1" } else { "CA2" }, "ParentCallSid": parent, "CallStatus": status,
                "CallDuration": "9", "Direction": "outbound-api" }),
        )
        .map(|(state, id, call, _)| (state, id, call))
    };
    let at = |s: State| Some((s, "CA1".to_owned(), "CA1".to_owned()));
    assert_eq!(leg("", "ringing"), at(State::AgentRinging));
    assert_eq!(leg("", "in-progress"), at(State::CustomerRinging));
    assert_eq!(leg("CA1", "ringing"), at(State::CustomerRinging));
    assert_eq!(leg("CA1", "in-progress"), at(State::Talking));
    assert_eq!(leg("CA1", "initiated"), None);
    let end = |parent, s| leg(parent, s).map(|(state, id, _)| (state, id));
    assert_eq!(
        end("CA1", "completed"),
        Some((State::Completed, "CA1".into()))
    );
    assert_eq!(end("CA1", "busy"), Some((State::Failed, "CA1".into())));
}

#[test]
fn plivo_and_vobiz_tell_the_dial() {
    for provider in ["plivo-voice", "vobiz"] {
        let of = |v: Value| step(provider, v).map(|(state, id, _, secs)| (state, id, secs));
        let r1 = || "r1".to_owned();
        let own = json!({ "RequestUUID": "r1", "CallUUID": "u1", "CallStatus": "ringing", "Direction": "outbound" });
        assert_eq!(
            step(provider, own),
            Some((State::AgentRinging, r1(), "u1".into(), None))
        );
        let customer = |action: &str, secs: &str| {
            of(
                json!({ "leg": "customer", "ref": "r1", "DialAction": action, "DialBLegDuration": secs, "CallUUID": "u1" }),
            )
        };
        assert_eq!(customer("answer", ""), Some((State::Talking, r1(), None)));
        assert_eq!(
            customer("hangup", "42"),
            Some((State::Completed, r1(), Some(42)))
        );
        assert_eq!(customer("hangup", "0"), None, "the dial says why");
        assert_eq!(
            of(json!({ "leg": "customer", "ref": "r1", "Event": "DialConnected" })),
            Some((State::Talking, r1(), None))
        );
        let dial =
            |s: &str| of(json!({ "leg": "dial", "ref": "r1", "DialStatus": s })).map(|r| r.0);
        assert_eq!(dial("busy"), Some(State::Failed));
        assert_eq!(dial("no-answer"), Some(State::Failed));
        assert_eq!(dial("completed"), Some(State::Completed));
        // A call to the organization has no steps here.
        assert_eq!(
            of(json!({ "RequestUUID": "r2", "CallStatus": "ringing", "Direction": "inbound" })),
            None
        );
    }
}

async fn place(h: &Harness, id: &str, connection: &str) {
    let values = json!({ "status": "queued", "contact": "Asha", "phone": "+919876543210", "agentPhone": "+919000011111",
        "connection": connection });
    let data = json!({ "id": id, "title": "Asha", "changed": [], "values": values });
    h.send(Envelope::new(
        "crm.calls.created",
        "crm",
        "demo",
        "asha@example.com",
        0,
        data,
    ))
    .await;
}

async fn delivery(h: &Harness, id: &str) -> Value {
    let d = h
        .records
        .coll("deliveries")
        .find_one(doc! { "source": format!("crm.calls:{id}") })
        .await
        .unwrap();
    d.map_or(Value::Null, |d| json!(d.get_document("values").unwrap()))
}

async fn ask(h: &Harness, id: &str, kind: &str, args: Value) -> Value {
    h.send(please("crm", id, "demo", kind, &args, "")).await;
    answered(h, "crm", "demo", id).await
}

type Mocked = (Harness, Arc<Mutex<Vec<Seen>>>, crate::mock_tests::Replies);

async fn vobiz(extra: Vec<(&'static str, Reply)>) -> (Mocked, String) {
    crate::voice::init("https://integrations.dashapp.cloud/", b"k");
    let mut replies = vec![
        (
            "/api/v1/Account/A1/Call/",
            ok(json!({ "request_uuid": "r1" })),
        ),
        (HANGUP, (204, Value::Null, vec![])),
    ];
    replies.extend(extra);
    let (ctx, seen, replies) = mock_live(replies).await;
    let h = harness(ctx).await;
    let values = json!({ "auth_id": "A1", "auth_token": "tk-secret", "from": "+919800000000" });
    let id = add(&h, "vobiz", "Voice", values).await;
    ((h, seen, replies), id)
}

fn fields(v: &Value) -> String {
    let mut out = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in v.as_object().unwrap() {
        out.append_pair(k, v.as_str().unwrap());
    }
    out.finish()
}

fn path(url: &str) -> &str {
    &url[url.find("/api/").unwrap()..]
}

fn attr(xml: &str, name: &str) -> String {
    let rest = xml.split_once(&format!(" {name}=\"")).unwrap().1;
    rest.split('"').next().unwrap().replace("&amp;", "&")
}

#[tokio::test]
async fn a_call_is_followed_from_ring_to_end_and_hung_up() {
    let ((h, seen, _), id) = vobiz(vec![]).await;
    place(&h, "c1", &id).await;
    let d = delivery(&h, "c1").await;
    assert_eq!(
        (&d["status"], &d["phase"]),
        (&json!("initiated"), &Value::Null),
        "{d}"
    );
    let asked = {
        let seen = seen.lock().unwrap();
        seen.iter()
            .find(|s| s.path.ends_with("/Call/"))
            .unwrap()
            .json()
    };
    let post = async |url: &str, body: Value| {
        let (s, _) = outside(&h, Method::POST, path(url), &fields(&body), None).await;
        assert_eq!(s, StatusCode::OK);
        delivery(&h, "c1").await
    };
    let ring = json!({ "RequestUUID": "r1", "CallUUID": "u1", "CallStatus": "ringing", "Direction": "outbound" });
    let d = post(asked["ring_url"].as_str().unwrap(), ring.clone()).await;
    assert_eq!(
        (&d["phase"], &d["callId"]),
        (&json!("agent-ringing"), &json!("u1")),
        "{d}"
    );

    // The agent picks up: the carrier fetches what to do.
    let answer = format!(
        "{}&RequestUUID=r1&CallUUID=u1",
        path(asked["answer_url"].as_str().unwrap())
    );
    let (s, xml) = outside(&h, Method::GET, &answer, "", None).await;
    assert_eq!(s, StatusCode::OK, "{xml}");
    assert_eq!(delivery(&h, "c1").await["phase"], "customer-ringing");
    let d = post(
        &attr(&xml, "callbackUrl"),
        json!({ "DialAction": "answer", "CallUUID": "u1" }),
    )
    .await;
    assert_eq!(d["phase"], "talking");
    let d = post(asked["ring_url"].as_str().unwrap(), ring).await;
    assert_eq!(d["phase"], "talking", "a late ring changes nothing");

    let v = ask(&h, "e1", "call.end", json!({ "record": "c1" })).await;
    assert_eq!(v["data"], json!({ "ended": true }), "{v}");
    let hung = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.method == "DELETE" && s.path == HANGUP)
        .count();
    assert_eq!(hung, 1);
    let v = ask(&h, "e2", "call.end", json!({ "record": "nope" })).await;
    assert!(
        v["error"].as_str().unwrap().contains("not placed yet"),
        "{v}"
    );

    // The end without a length first, then the length.
    let d = post(&attr(&xml, "action"), json!({ "DialStatus": "completed" })).await;
    assert_eq!(
        (&d["status"], &d["durationMs"]),
        (&json!("completed"), &Value::Null),
        "{d}"
    );
    let talk = json!({ "DialAction": "hangup", "DialBLegDuration": "42" });
    let d = post(&attr(&xml, "callbackUrl"), talk).await;
    assert_eq!(d["durationMs"].as_f64(), Some(42_000.0), "{d}");
    let whole = json!({ "RequestUUID": "r1", "CallStatus": "completed", "Duration": "61" });
    let d = post(asked["hangup_url"].as_str().unwrap(), whole).await;
    assert_eq!(
        d["durationMs"].as_f64(),
        Some(42_000.0),
        "the talk, not the whole line"
    );
    assert_eq!(d["fromNumber"], "+919800000000");

    h.drop().await;
}

#[tokio::test]
async fn a_portal_sees_the_connections_an_email_may_go_through() {
    let ((h, _, _), _) = vobiz(vec![]).await;
    let row = |id: &str, provider: &str, status: &str, portals: Vec<&str>| {
        doc! { "_id": id, "org": "demo", "slot": "email", "provider": provider, "name": id, "status": status,
        "portals": portals, "createdBy": "sam@acme.com", "account": { "name": "sam@acme.com" }, "isDefault": id == "ses" }
    };
    let rows = [
        row("ses", "sendgrid", "connected", vec![]),
        row("box", "gmail", "connected", vec!["crm", "communications"]),
        row("alone", "gmail", "connected", vec!["crm"]),
        row("broken", "resend", "error", vec![]),
    ];
    crate::store::coll(&h.records.db)
        .insert_many(rows)
        .await
        .unwrap();
    let v = ask(&h, "l1", "webmail.senders", json!({})).await;
    let want = json!([
        { "id": "box", "name": "box", "account": "sam@acme.com", "by": "sam@acme.com", "isDefault": false },
        { "id": "ses", "name": "ses", "account": "sam@acme.com", "by": null, "isDefault": true },
    ]);
    assert_eq!(v["data"]["senders"], want, "{v}");
    h.drop().await;
}

#[tokio::test]
async fn a_portal_sees_the_connections_it_may_call_through() {
    let ((h, _, _), id) = vobiz(vec![]).await;
    let exotel = json!({ "api_key": "a", "api_token": "exo-secret", "account_sid": "S", "caller_id": "+918000000111", "subdomain": "api.in" });
    let other = add(&h, "exotel", "Exotel line", exotel).await;
    let v = ask(&h, "l1", "call.connections", json!({})).await;
    let list = v["data"]["connections"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{v}");
    let first = &list[0];
    assert_eq!(
        (
            &first["id"],
            &first["from"],
            &first["isDefault"],
            &first["hangup"],
            &first["browser"]
        ),
        (
            &json!(id),
            &json!("+919800000000"),
            &json!(true),
            &json!(true),
            &json!(false)
        )
    );
    assert_eq!(
        (&list[1]["from"], &list[1]["hangup"]),
        (&json!("+918000000111"), &json!(false))
    );
    assert!(!v.to_string().contains("exo-secret"), "{v}");

    // A call goes out through the one that was named, and Exotel cannot hang it up.
    let row = doc! { "orgId": "demo", "source": "crm.calls:x1", "deletedAt": mongodb::bson::Bson::Null, "version": 1_i64,
    "values": { "connectionId": &other, "reference": "e1", "status": "initiated" } };
    h.records.coll("deliveries").insert_one(row).await.unwrap();
    let v = ask(&h, "l2", "call.end", json!({ "record": "x1" })).await;
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("hang up on your phone"),
        "{v}"
    );
    h.drop().await;
}

#[tokio::test]
async fn a_browser_call_goes_through_only_for_a_member_who_may_call() {
    crate::voice::init("https://integrations.dashapp.cloud/", b"k");
    let app = "/api/v1/Account/A1/Application/";
    let (ctx, seen, _) = mock_live(vec![
        (app, ok(json!({ "app_id": "ap7" }))),
        ("/api/v1/Account/A1/Application/ap7/", ok(json!({}))),
    ])
    .await;
    let h = company(ctx).await;
    let voice = json!({ "provider": "vobiz", "name": "Voice",
        "values": { "auth_id": "A1", "auth_token": "tk-secret", "from": "+919800000000" } });
    let (_, c) = by(
        &h,
        OWNER,
        Method::POST,
        "/api/o/acme/connections",
        Some(voice),
    )
    .await;
    let id = c["connection"]["id"]
        .as_str()
        .or(c["id"].as_str())
        .unwrap()
        .to_owned();
    let work = format!("/api/o/acme/connections/{id}/run");
    let setup = |args: Value| Some(json!({ "kind": "vobiz.browser-setup", "args": args }));
    let (s, v) = by(&h, OWNER, Method::POST, &work, setup(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    for _ in 0..2 {
        let yes = setup(json!({ "confirm": true }));
        let (s, v) = by(&h, OWNER, Method::POST, &work, yes).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    let made = |path: &str| {
        let seen = seen.lock().unwrap();
        let mut all = seen.iter().filter(|s| s.method == "POST" && s.path == path);
        (all.next().map(Seen::json), all.count())
    };
    let url = crate::voice::browser_url(&id).unwrap();
    let (first, more) = made(app);
    assert_eq!(first.unwrap()["answer_url"], json!(url));
    assert_eq!(more, 0, "the second time it is put right, not made again");
    assert!(made("/api/v1/Account/A1/Application/ap7/").0.is_some());

    let may = json!({ "enabled": true, "callerId": "+919811111111" });
    let agent = format!("/api/o/acme/calling/agents/{MEMBER}");
    let (s, v) = by(&h, OWNER, Method::PUT, &agent, Some(may)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let who = |email: &str| {
        format!(
            "sip:{}@registrar.vobiz.ai",
            crate::vobiz::identity("acme", email, "A1")
        )
    };
    let call = async |address: &str, from: String, to: &str| {
        let body = fields(&json!({ "From": from, "To": to, "RouteType": "sip" }));
        outside(&h, Method::POST, address, &body, None).await
    };
    let address = path(&url);
    let (s, xml) = call(address, who(MEMBER), "919876543210").await;
    assert_eq!(s, StatusCode::OK);
    assert!(
        xml.contains("callerId=\"919811111111\"") && xml.contains("<Number>919876543210</Number>"),
        "{xml}"
    );
    for (from, to) in [
        (who(OWNER), "919876543210"),
        ("sip:x@y".into(), "919876543210"),
        (who(MEMBER), "12"),
    ] {
        let (s, xml) = call(address, from, to).await;
        assert_eq!(
            (s, xml.contains("<Hangup/>")),
            (StatusCode::OK, true),
            "{xml}"
        );
    }
    let wrong = format!("/api/voice/browser/{id}/nope");
    assert_eq!(
        call(&wrong, who(MEMBER), "919876543210").await.0,
        StatusCode::NOT_FOUND
    );
    let (s, xml) = outside(&h, Method::GET, "/api/voice/done", "", None).await;
    assert_eq!((s, xml.contains("<Hangup/>")), (StatusCode::OK, true));
    h.drop().await;
}

#[tokio::test]
async fn a_finished_call_gets_its_price_from_the_carrier() {
    const LINE: &str = "/api/v1/Account/A1/cdr/u1";
    const LINES: &str = "/api/v1/Account/A1/cdr";
    let (ctx, seen, replies) = mock_live(vec![]).await;
    let (h, ext) = harness_with(ctx).await;
    let values = json!({ "auth_id": "A1", "auth_token": "tk-secret", "from": "+919800000000" });
    let id = add(&h, "vobiz", "Voice", values).await;
    let ago = |minutes: i64| {
        let at = DateTime::from_millis(DateTime::now().timestamp_millis() - minutes * 60_000);
        at.try_to_rfc3339_string().unwrap()
    };
    let call = json!({ "summary": "Asha", "channel": "call", "recipient": "+919876543210", "status": "completed",
        "connectionId": id, "reference": "r1", "callId": "u1", "sentAt": ago(3) });
    let actor = Actor::person("asha@example.com");
    let values = call.as_object().unwrap();
    let made = h.records.create("demo", "deliveries", values, None, &actor);
    let made = made.await.unwrap().id;
    let row = async || {
        let d = h.records.get("demo", "deliveries", &made).await;
        d.unwrap().unwrap().values
    };
    let asked = || {
        let seen = seen.lock().unwrap();
        seen.iter().filter(|s| s.path == LINE).count()
    };
    let line = |cost: Value| ok(json!({ "data": { "uuid": "u1", "total_cost": cost } }));
    let others = json!({ "data": [
        { "uuid": "u0", "start_time": "2026-01-01T00:00:00Z", "total_cost": "9" },
        { "uuid": "u2", "start_time": ago(3), "total_cost": "0.6" }] });
    answer(&replies, LINES, ok(others));
    answer(&replies, LINE, line(Value::Null));
    call_costs::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(asked(), 1);
    assert_eq!(row().await["cost"], Value::Null);
    answer(&replies, LINE, line(json!("0.4")));
    call_costs::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(asked(), 1, "not again so soon");
    let set = doc! { "$set": { "values.sentAt": ago(9), "values.channel": "sms" } };
    let coll = h.records.coll("deliveries");
    coll.update_one(doc! { "_id": &made }, set).await.unwrap();
    call_costs::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(asked(), 1, "only calls");
    let set = doc! { "$set": { "values.sentAt": ago(11), "values.channel": "call" } };
    coll.update_one(doc! { "_id": &made }, set).await.unwrap();
    call_costs::sweep(&ext, &h.records).await.unwrap();
    let d = row().await;
    assert_eq!(
        (d["cost"].as_f64(), &d["currency"]),
        (Some(1.0), &json!("INR"))
    );
    call_costs::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(asked(), 2, "a priced call is not asked about");
    h.drop().await;
}

#[tokio::test]
async fn the_recording_of_a_call_can_be_heard_through_a_link_of_ours() {
    const LIST: &str = "/api/v1/Account/A1/Recording/";
    const SOUND: &str = "/api/v1/Account/A1/Recording/x1.mp3";
    crate::voice::init("https://integrations.dashapp.cloud/", b"k");
    let (ctx, seen, replies) = mock_live(vec![]).await;
    let (h, ext) = harness_with(ctx).await;
    let values = json!({ "auth_id": "A1", "auth_token": "tk-secret", "from": "+919800000000", "record_calls": "yes" });
    let id = add(&h, "vobiz", "Voice", values).await;
    let at = DateTime::from_millis(DateTime::now().timestamp_millis() - 3 * 60_000);
    let call = json!({ "summary": "Asha", "channel": "call", "recipient": "+919876543210", "status": "completed", "cost": 1,
        "connectionId": id, "reference": "r1", "callId": "u1", "sentAt": at.try_to_rfc3339_string().unwrap() });
    let actor = Actor::person("asha@example.com");
    let values = call.as_object().unwrap();
    let made = h.records.create("demo", "deliveries", values, None, &actor);
    let made = made.await.unwrap().id;
    let conns = crate::store::coll(&h.records.db);
    let list = json!({ "objects": [
        { "call_uuid": "u0", "recording_url": "https://media.vobiz.ai/other.mp3" },
        { "call_uuid": "u1", "recording_url": format!("https://media.vobiz.ai{SOUND}") }] });
    answer(&replies, LIST, ok(list));
    call_costs::sweep(&ext, &h.records).await.unwrap();
    let row = h.records.get("demo", "deliveries", &made).await;
    let row = row.unwrap().unwrap().values;
    let url = row["recordingUrl"].as_str().unwrap().to_owned();
    assert_eq!(url, crate::voice::recording_url(&made).unwrap());

    answer(&replies, SOUND, ok(json!("sound")));
    let (s, sound) = outside(&h, Method::GET, path(&url), "", None).await;
    assert_eq!((s, sound.contains("sound")), (StatusCode::OK, true));
    let keys: Vec<String> = {
        let seen = seen.lock().unwrap();
        let sound = seen.iter().filter(|s| s.path == SOUND);
        sound.map(|s| s.header("x-auth-token").to_owned()).collect()
    };
    assert_eq!(keys, ["tk-secret"]);

    let forged = format!("/api/voice/recording/{made}/nope");
    let (s, _) = outside(&h, Method::GET, &forged, "", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let off = doc! { "$set": { "active": false } };
    conns.update_one(doc! { "_id": &id }, off).await.unwrap();
    let (s, _) = outside(&h, Method::GET, path(&url), "", None).await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "without the connection the link is dead"
    );
    h.drop().await;
}
