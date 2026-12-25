//! Sign-in, speech, stock media, tax numbers and Google Drive, against a local mock of each provider.

use crate::health_tests::{ORG, OWNER, STRANGER, by, company};
use crate::inbound_tests::{harness, outside, sent};
use crate::lookups::{Fault, run};
use crate::mock_tests::{Reply, Seen, conn, mock, ok, tested};
use crate::routes_tests::add;
use crate::store::Conn;
use axum::http::{Method, StatusCode};
use base64::Engine;
use portal_engine::events::Envelope;
use portal_engine::testing::Harness;
use serde_json::{Value, json};

const P8: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgevZzL1gdAFr88hb2\
OF/2NxApJCzGCEDdfSp6VQO30hyhRANCAAQRWz+jn65BtOMvdyHKcvjBeBSDZH2r1RTwjmYSi9R/zpBnuQ4EiMnCqfMPWiZqB4QdbAd0E7oH50VpuZ1P087G";
const PAN: &str = "ABCDE1234F";
const GSTIN: &str = "27ABCDE1234F1Z5";

fn google() -> Conn {
    conn(
        "google-login",
        json!({ "client_id": "web-1" }),
        json!({ "client_secret": "shh" }),
    )
}

fn apple() -> Conn {
    conn(
        "apple-login",
        json!({ "client_id": "web-1", "team_id": "TEAM", "key_id": "KEY" }),
        json!({ "private_key": P8 }),
    )
}

fn keyed(provider: &str) -> Conn {
    conn(
        provider,
        json!({ "client_id": "cid" }),
        json!({ "api_key": "k-123", "api_token": "t-123", "client_secret": "s-123" }),
    )
}

async fn ask(
    c: &Conn,
    replies: Vec<(&'static str, Reply)>,
    kind: &str,
    query: &str,
) -> (Result<Value, Fault>, Vec<Seen>) {
    let (ctx, seen) = mock(replies).await;
    let found = run(&ctx, c, kind, query, 2).await;
    let seen = seen.lock().unwrap().clone();
    (found, seen)
}

fn token(claims: &Value) -> String {
    let b64 = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s);
    format!("{}.{}.sig", b64("{}"), b64(&claims.to_string()))
}

fn came() -> String {
    json!({ "code": "c-1", "redirectUri": "https://shop.example/back", "verifier": "v-1" })
        .to_string()
}

#[tokio::test]
async fn a_visitor_signs_in_with_google_or_apple() {
    let claims = json!({ "aud": "web-1", "sub": "77", "email": "asha@x.example", "email_verified": true, "name": "Asha", "nonce": "n" });
    let good =
        ok(json!({ "id_token": token(&claims), "access_token": "at-1", "refresh_token": "rt-1" }));
    let (who, seen) = ask(&google(), vec![("/token", good)], "sign-in-google", &came()).await;
    let who = who.unwrap();
    assert_eq!(
        who,
        json!({ "provider": "google", "id": "77", "email": "asha@x.example", "emailVerified": true, "name": "Asha", "nonce": "n" })
    );
    for part in [
        "code=c-1",
        "client_secret=shh",
        "code_verifier=v-1",
        "redirect_uri=https%3A%2F%2Fshop.example%2Fback",
    ] {
        assert!(seen[0].body.contains(part), "{part}: {}", seen[0].body);
    }

    let claims = json!({ "aud": "web-1", "sub": "001", "email": "a@privaterelay.appleid.com", "email_verified": "true" });
    let good = ok(json!({ "id_token": token(&claims) }));
    let (who, seen) = ask(
        &apple(),
        vec![("/auth/token", good)],
        "sign-in-apple",
        &came(),
    )
    .await;
    let who = who.unwrap();
    assert_eq!(
        (&who["provider"], &who["emailVerified"], &who["name"]),
        (&json!("apple"), &json!(true), &Value::Null)
    );
    // The secret is a token of its own, signed with the team's key.
    assert!(seen[0].body.contains("client_secret=ey"));

    // Made for another app, unreadable, or nothing to trade.
    let other = token(&json!({ "aud": "web-2", "sub": "77" }));
    for id_token in [other.as_str(), "x", ""] {
        let reply = ok(json!({ "id_token": id_token }));
        let (no, _) = ask(
            &google(),
            vec![("/token", reply)],
            "sign-in-google",
            &came(),
        )
        .await;
        assert!(no.unwrap_err().message.contains("did not say who"));
    }
    for query in ["", "hello", r#"{"code":"c"}"#] {
        let (no, seen) = ask(&google(), vec![], "sign-in-google", query).await;
        assert!(no.is_err() && seen.is_empty(), "{query}");
    }
    let (no, _) = ask(&google(), vec![], "sign-in-apple", &came()).await;
    assert!(no.unwrap_err().message.contains("does not answer this"));
}

#[tokio::test]
async fn a_visitor_signs_in_with_facebook() {
    let replies = vec![
        (
            "/v27.0/oauth/access_token",
            ok(json!({ "access_token": "at-1" })),
        ),
        ("/v27.0/me", ok(json!({ "id": "9", "name": "Asha" }))),
    ];
    let c = conn(
        "facebook-login",
        json!({ "client_id": "app" }),
        json!({ "client_secret": "shh" }),
    );
    let (who, seen) = ask(&c, replies, "sign-in-facebook", &came()).await;
    assert_eq!(
        who.unwrap(),
        json!({ "provider": "facebook", "id": "9", "email": null, "emailVerified": false, "name": "Asha", "nonce": null })
    );
    assert_eq!(seen[1].auth, "Bearer at-1");
}

#[tokio::test]
async fn sign_in_keys_are_tested_with_a_code_that_cannot_exist() {
    let refused = |word: &str| (400, json!({ "error": word }), vec![]);
    for (reply, fine) in [
        (refused("invalid_grant"), true),
        (refused("redirect_uri_mismatch"), true),
        (refused("invalid_client"), false),
        (refused("server_error"), false),
    ] {
        let c = google();
        let (said, _, _) = tested(
            "google-login",
            json!(c.config),
            json!(c.secrets),
            vec![("/token", reply.clone())],
        )
        .await;
        assert_eq!(said.is_ok(), fine, "{said:?}");
        let c = apple();
        let (said, _, _) = tested(
            "apple-login",
            json!(c.config),
            json!(c.secrets),
            vec![("/auth/token", reply)],
        )
        .await;
        assert_eq!(said.is_ok(), fine, "{said:?}");
    }
    let broken = json!({ "private_key": "nonsense" });
    let (said, seen, _) = tested("apple-login", json!({}), broken, vec![]).await;
    assert!(said.unwrap_err().contains(".p8") && seen.is_empty());
    let keys = json!({ "client_secret": "shh" });
    let path = "/v27.0/oauth/access_token";
    for (reply, fine) in [
        (ok(json!({ "access_token": "1|2" })), true),
        (
            (
                400,
                json!({ "error": { "message": "Error validating client secret." } }),
                vec![],
            ),
            false,
        ),
    ] {
        let (said, seen, _) = tested(
            "facebook-login",
            json!({ "client_id": "app" }),
            keys.clone(),
            vec![(path, reply)],
        )
        .await;
        assert_eq!(said.is_ok(), fine, "{said:?}");
        assert!(seen[0].body.contains("client_credentials"));
    }
}

#[tokio::test]
async fn recordings_become_text() {
    const LINK: &str = "https://files.example/call.mp3";
    let heard = ok(json!({ "metadata": { "duration": 61.5 },
        "results": { "channels": [{ "detected_language": "hi", "alternatives": [{ "transcript": "Namaste" }] }] } }));
    let (text, seen) = ask(
        &keyed("deepgram"),
        vec![("/v1/listen", heard.clone())],
        "transcript",
        LINK,
    )
    .await;
    assert_eq!(
        text.unwrap(),
        json!({ "text": "Namaste", "language": "hi", "seconds": 61.5 })
    );
    assert_eq!(
        (seen[0].auth.as_str(), seen[0].json()),
        ("Token k-123", json!({ "url": LINK }))
    );
    assert!(
        seen[0].query.contains("detect_language=true") && seen[0].query.contains("model=nova-3")
    );
    let mut english = keyed("deepgram");
    english.config.insert("language".into(), json!("en"));
    let (_, seen) = ask(&english, vec![("/v1/listen", heard)], "transcript", LINK).await;
    assert!(seen[0].query.contains("language=en") && !seen[0].query.contains("detect"));

    let heard = ok(
        json!({ "text": "Hello", "language_code": "en", "words": [{ "end": 0.4 }, { "end": 1.2 }] }),
    );
    let path = "/v1/speech-to-text";
    let (text, seen) = ask(
        &keyed("elevenlabs"),
        vec![(path, heard)],
        "transcript",
        LINK,
    )
    .await;
    assert_eq!(
        text.unwrap(),
        json!({ "text": "Hello", "language": "en", "seconds": 1.2 })
    );
    assert_eq!(seen[0].header("xi-api-key"), "k-123");
    assert!(
        seen[0]
            .body
            .contains(&format!("name=\"cloud_storage_url\"\r\n\r\n{LINK}\r\n"))
    );

    for link in [
        "http://files.example/a.mp3",
        "a.mp3",
        "https://me:pw@x.example/a",
    ] {
        let (no, seen) = ask(&keyed("deepgram"), vec![], "transcript", link).await;
        assert!(no.is_err() && seen.is_empty(), "{link}");
    }
}

#[tokio::test]
async fn stock_media_comes_back_in_one_shape() {
    let photos = ok(
        json!({ "photos": [{ "alt": "", "url": "https://www.pexels.com/photo/desk-1", "width": 10, "height": 20,
        "photographer": "Mira", "photographer_url": "https://www.pexels.com/@mira", "src": { "large2x": "L", "medium": "M" } }, {}, {}] }),
    );
    let (found, seen) = ask(
        &keyed("pexels"),
        vec![("/v1/search", photos)],
        "stock-photos",
        "desk",
    )
    .await;
    let items = found.unwrap()["items"].clone();
    assert_eq!(items.as_array().unwrap().len(), 2, "at most what was asked");
    assert_eq!(
        items[0],
        json!({ "title": "https://www.pexels.com/photo/desk-1", "link": "https://www.pexels.com/photo/desk-1", "url": "L", "thumb": "M",
            "width": 10, "height": 20, "seconds": null, "author": "Mira", "authorLink": "https://www.pexels.com/@mira", "source": "Pexels" })
    );
    assert_eq!(
        (seen[0].auth.as_str(), seen[0].query.as_str()),
        ("k-123", "query=desk&per_page=2")
    );

    let clips = ok(
        json!({ "videos": [{ "url": "u", "duration": 9, "image": "i", "user": { "name": "Mira", "url": "m" },
        "video_files": [{ "width": 640, "link": "small" }, { "width": 1920, "link": "hd" }, { "width": 3840, "link": "4k" }] }] }),
    );
    let (found, _) = ask(
        &keyed("pexels"),
        vec![("/videos/search", clips)],
        "stock-videos",
        "desk",
    )
    .await;
    let clip = &found.unwrap()["items"][0];
    assert_eq!(
        json!([clip["url"], clip["seconds"], clip["author"]]),
        json!(["hd", 9, "Mira"])
    );

    let photos = ok(
        json!({ "results": [{ "alt_description": null, "description": "A desk", "urls": { "regular": "R", "small": "S" },
        "links": { "html": "page" }, "user": { "name": "Ravi", "links": { "html": "ravi" } } }] }),
    );
    let path = "/search/photos";
    let (found, seen) = ask(
        &keyed("unsplash"),
        vec![(path, photos)],
        "stock-photos",
        "desk",
    )
    .await;
    let photo = &found.unwrap()["items"][0];
    assert_eq!(
        json!([
            photo["title"],
            photo["link"],
            photo["url"],
            photo["authorLink"]
        ]),
        json!(["A desk", "page", "R", "ravi"])
    );
    assert_eq!(seen[0].auth, "Client-ID k-123");
    let (no, _) = ask(&keyed("unsplash"), vec![], "stock-videos", "desk").await;
    assert!(no.is_err(), "it has no videos");

    let photos = ok(
        json!({ "hits": [{ "tags": "desk, wood", "pageURL": "p", "largeImageURL": "L", "webformatURL": "W", "imageWidth": 3, "imageHeight": 4, "user": "Lee", "user_id": 5 }] }),
    );
    let clips = ok(
        json!({ "hits": [{ "tags": "desk", "duration": 7, "videos": { "medium": { "url": "V", "thumbnail": "T", "width": 1, "height": 2 } } }] }),
    );
    let replies = vec![("/api/", photos), ("/api/videos/", clips)];
    let (found, seen) = ask(&keyed("pixabay"), replies.clone(), "stock-photos", "desk").await;
    let photo = &found.unwrap()["items"][0];
    assert_eq!(
        json!([photo["url"], photo["width"], photo["authorLink"]]),
        json!(["L", 3, "https://pixabay.com/users/Lee-5/"])
    );
    assert!(
        seen[0].query.contains("per_page=3"),
        "it wants three or more"
    );
    let (found, _) = ask(&keyed("pixabay"), replies, "stock-videos", "desk").await;
    let clip = &found.unwrap()["items"][0];
    assert_eq!(
        json!([clip["url"], clip["thumb"], clip["seconds"]]),
        json!(["V", "T", 7])
    );

    let songs = ok(
        json!({ "headers": { "status": "success" }, "results": [{ "name": "Rain", "artist_name": "Duo", "duration": 180, "audio": "A", "image": "I", "shareurl": "S", "license_ccurl": "CC" }] }),
    );
    let path = "/v3.0/tracks/";
    let (found, _) = ask(
        &keyed("jamendo"),
        vec![(path, songs)],
        "stock-music",
        "calm",
    )
    .await;
    let song = &found.unwrap()["items"][0];
    assert_eq!(
        json!([song["title"], song["author"], song["license"], song["url"]]),
        json!(["Rain", "Duo", "CC", "A"])
    );
    let no = ok(
        json!({ "headers": { "status": "failed", "code": 5, "error_message": "Your credential is not authorized." } }),
    );
    let (no, _) = ask(&keyed("jamendo"), vec![(path, no)], "stock-music", "calm").await;
    assert_eq!(no.unwrap_err().http, Some(401));
}

#[tokio::test]
async fn a_tax_number_is_checked() {
    let pan = ok(json!({ "success": true, "data": { "full_name": "ASHA RAO" } }));
    let (found, seen) = ask(
        &keyed("surepass"),
        vec![("/api/v1/pan/pan", pan)],
        "kyc-pan",
        " abcde-1234 f ",
    )
    .await;
    assert_eq!(
        found.unwrap(),
        json!({ "valid": true, "name": "ASHA RAO", "tradeName": null, "state": null, "reason": null })
    );
    assert_eq!(
        (seen[0].auth.as_str(), seen[0].json()),
        ("Bearer t-123", json!({ "id_number": PAN }))
    );
    let gstin = ok(
        json!({ "valid": true, "legal_name_of_business": "RAO LLP", "trade_name_of_business": "Blue Cafe", "gst_in_status": "Active" }),
    );
    let (found, seen) = ask(
        &keyed("cashfree"),
        vec![("/verification/gstin", gstin)],
        "kyc-gstin",
        GSTIN,
    )
    .await;
    assert_eq!(
        found.unwrap(),
        json!({ "valid": true, "name": "RAO LLP", "tradeName": "Blue Cafe", "state": "Active", "reason": null })
    );
    assert_eq!(
        (
            seen[0].header("x-client-id"),
            seen[0].header("x-client-secret")
        ),
        ("cid", "s-123")
    );

    // Nobody's number is an answer; what it says never repeats the number.
    let path = "/api/v1/pan/pan";
    let none = (
        422,
        json!({ "success": false, "message": format!("{PAN} is not a valid PAN") }),
        vec![],
    );
    let (found, _) = ask(&keyed("surepass"), vec![(path, none)], "kyc-pan", PAN).await;
    let found = found.unwrap();
    assert_eq!(found["valid"], false);
    assert!(!found.to_string().contains(PAN), "{found}");
    let odd = ok(json!({ "valid": false, "registered_name": "X", "message": "PAN is invalid" }));
    let (found, _) = ask(
        &keyed("cashfree"),
        vec![("/verification/pan", odd)],
        "kyc-pan",
        PAN,
    )
    .await;
    let found = found.unwrap();
    assert_eq!(
        json!([found["valid"], found["name"], found["reason"]]),
        json!([false, null, "PAN is invalid"])
    );
    let shut = (
        401,
        json!({ "message": format!("No token for {PAN}") }),
        vec![],
    );
    let (no, _) = ask(&keyed("surepass"), vec![(path, shut)], "kyc-pan", PAN).await;
    let no = no.unwrap_err();
    assert!(no.http == Some(401) && !no.message.contains(PAN), "{no:?}");

    for (kind, number) in [
        ("kyc-pan", "ABCD1234F"),
        ("kyc-pan", GSTIN),
        ("kyc-pan", "12345ABCDE"),
        ("kyc-gstin", PAN),
        ("kyc-gstin", "XXABCDE1234F1Z5"),
        ("kyc-gstin", "ééééééé1"),
    ] {
        let (no, seen) = ask(&keyed("surepass"), vec![], kind, number).await;
        assert!(no.is_err() && seen.is_empty(), "{kind} {number}");
    }
}

/// An Aadhaar number nobody has, with a right check digit.
const AADHAAR: &str = "234567890124";

fn sandbox() -> Conn {
    let keys = json!({ "api_key": "k-123", "api_secret": "s-123" });
    conn("sandbox", json!({}), keys)
}

fn signed_in() -> (&'static str, Reply) {
    let token = json!({ "data": { "access_token": "jwt" } });
    ("/authenticate", ok(token))
}

#[tokio::test]
async fn a_pan_is_compared_with_the_name_and_the_birth_date() {
    let who = json!({ "number": PAN, "name": "Asha Rao", "dateOfBirth": "1990-12-31" }).to_string();
    let checks = |v: &Value| json!([v["valid"], v["nameMatches"], v["birthDateMatches"]]);
    // The register's own words, compared here.
    let full = json!({ "full_name": "RAO ASHA", "dob": "1990-12-30" });
    let known = ok(json!({ "success": true, "data": full }));
    let path = "/api/v1/pan/pan-comprehensive";
    let (found, _) = ask(&keyed("surepass"), vec![(path, known)], "kyc-pan", &who).await;
    assert_eq!(checks(&found.unwrap()), json!([true, true, false]));
    // The provider's yes and no.
    let lite = ok(json!({ "pan_status": "E", "name_match": "Y", "dob_match": "N" }));
    let path = "/verification/pan-lite";
    let (found, seen) = ask(&keyed("cashfree"), vec![(path, lite)], "kyc-pan", &who).await;
    assert_eq!(checks(&found.unwrap()), json!([true, true, false]));
    assert_eq!(seen[0].json()["dob"], "1990-12-31");
    let sure =
        json!({ "status": "valid", "name_as_per_pan_match": true, "date_of_birth_match": true });
    let replies = vec![
        signed_in(),
        ("/kyc/pan/verify", ok(json!({ "data": sure }))),
    ];
    let (found, seen) = ask(&sandbox(), replies, "kyc-pan", &who).await;
    assert_eq!(checks(&found.unwrap()), json!([true, true, true]));
    assert_eq!(seen[1].json()["date_of_birth"], "31/12/1990");
    assert_eq!(seen[1].header("authorization"), "jwt");

    // Only what was given is compared, and Sandbox needs both.
    let named = json!({ "number": PAN, "name": "Asha Rao" }).to_string();
    let part =
        ok(json!({ "valid": true, "registered_name": "ASHA R", "name_match_result": "NO_MATCH" }));
    let path = "/verification/pan";
    let (found, _) = ask(&keyed("cashfree"), vec![(path, part)], "kyc-pan", &named).await;
    assert_eq!(checks(&found.unwrap()), json!([true, false, null]));
    let (no, seen) = ask(&sandbox(), vec![], "kyc-pan", &named).await;
    assert!(no.is_err() && seen.is_empty());
    let odd = json!({ "number": PAN, "dateOfBirth": "31.12.1990" }).to_string();
    let (no, _) = ask(&keyed("surepass"), vec![], "kyc-pan", &odd).await;
    assert!(no.unwrap_err().message.contains("1990-12-31"));
}

#[tokio::test]
async fn sandbox_reads_the_gst_register() {
    let row =
        json!({ "gstin": GSTIN, "lgnm": "RAO LLP", "tradeNam": "Blue Cafe", "sts": "Active" });
    let path = "/gst/compliance/public/gstin/search";
    let replies = vec![signed_in(), (path, ok(json!({ "data": { "data": row } })))];
    let (found, _) = ask(&sandbox(), replies, "kyc-gstin", GSTIN).await;
    assert_eq!(
        found.unwrap(),
        json!({ "valid": true, "name": "RAO LLP", "tradeName": "Blue Cafe", "state": "Active", "reason": null })
    );
    let wrong = (200, json!({ "message": "Unauthorized" }), vec![]);
    let (no, _) = ask(
        &sandbox(),
        vec![("/authenticate", wrong)],
        "kyc-gstin",
        GSTIN,
    )
    .await;
    assert_eq!(no.unwrap_err().http, Some(401));
}

#[tokio::test]
async fn an_aadhaar_is_proven_with_a_code() {
    let person = json!({ "reference": "r1", "code": "123456", "name": "Asha Rao", "dateOfBirth": "1990-12-31" });
    let place = json!({ "house": "12", "street": "MG Road", "vtc": "Pune", "state": "MH", "pincode": "411001" });
    let surepass = json!({ "success": true, "data": { "full_name": "Asha Rao", "dob": "1990-12-31", "gender": "F", "address": place } });
    let cashfree = json!({ "status": "VALID", "name": "Asha Rao", "dob": "31-12-1990", "gender": "F",
        "address": "12, MG Road, Pune, MH, 411001", "photo_link": "secret" });
    let sandboxed = json!({ "data": { "status": "VALID", "name": "Asha Rao", "date_of_birth": "31-12-1990", "gender": "F",
        "full_address": "12, MG Road, Pune, MH, 411001", "photo": "secret" } });
    for (c, before, sent, reference, checked, answer) in [
        (
            keyed("surepass"),
            vec![],
            "/api/v1/aadhaar-v2/generate-otp",
            json!({ "success": true, "data": { "client_id": "r1", "otp_sent": true } }),
            "/api/v1/aadhaar-v2/submit-otp",
            surepass,
        ),
        (
            keyed("cashfree"),
            vec![],
            "/verification/offline-aadhaar/otp",
            json!({ "status": "SUCCESS", "message": "OTP sent successfully", "ref_id": "r1" }),
            "/verification/offline-aadhaar/verify",
            cashfree,
        ),
        (
            sandbox(),
            vec![signed_in()],
            "/kyc/aadhaar/okyc/otp",
            json!({ "data": { "reference_id": "r1", "message": "OTP sent successfully" } }),
            "/kyc/aadhaar/okyc/otp/verify",
            sandboxed,
        ),
    ] {
        let name = c.provider.id.clone();
        let mut replies = before.clone();
        replies.push((sent, ok(reference)));
        let spaced = "2345 6789 0124";
        let (got, _) = ask(&c, replies, "kyc-aadhaar-otp", spaced).await;
        assert_eq!(got.unwrap(), json!({ "reference": "r1" }), "{name}");
        let mut replies = before.clone();
        replies.push((checked, ok(answer)));
        let (got, _) = ask(&c, replies, "kyc-aadhaar", &person.to_string()).await;
        assert_eq!(
            got.unwrap(),
            json!({ "valid": true, "name": "Asha Rao", "birthDate": "1990-12-31", "gender": "female",
                "address": "12, MG Road, Pune, MH, 411001", "reason": null, "nameMatches": true, "birthDateMatches": true }),
            "{name}"
        );
        // A wrong code is an answer.
        let wrong = (422, json!({ "message": "Invalid OTP" }), vec![]);
        let mut replies = before;
        replies.push((checked, wrong));
        let (got, _) = ask(&c, replies, "kyc-aadhaar", &person.to_string()).await;
        assert_eq!(got.unwrap()["valid"], false, "{name}");
    }

    let gone =
        json!({ "data": { "reference_id": 7, "message": format!("Invalid Aadhaar {AADHAAR}") } });
    let replies = vec![signed_in(), ("/kyc/aadhaar/okyc/otp", ok(gone))];
    let (no, _) = ask(&sandbox(), replies, "kyc-aadhaar-otp", AADHAAR).await;
    assert!(!no.unwrap_err().message.contains(AADHAAR));
    let later =
        json!({ "data": { "message": "Request under process, please try after 30 seconds" } });
    let replies = vec![signed_in(), ("/kyc/aadhaar/okyc/otp/verify", ok(later))];
    let (found, _) = ask(&sandbox(), replies, "kyc-aadhaar", &person.to_string()).await;
    assert!(
        found.unwrap()["reason"]
            .as_str()
            .unwrap()
            .contains("30 seconds")
    );
    for (kind, bad) in [
        ("kyc-aadhaar-otp", "234567890123"),
        ("kyc-aadhaar", r#"{"reference":"r1","code":"12"}"#),
        ("kyc-aadhaar", "123456"),
    ] {
        let (no, seen) = ask(&keyed("surepass"), vec![], kind, bad).await;
        assert!(no.is_err() && seen.is_empty(), "{bad}");
    }
}

#[tokio::test]
async fn truecaller_says_who_agreed_on_the_phone() {
    crate::voice::init("https://integrations.dashapp.cloud/", b"k");
    let profile = json!({ "userId": "tc-1", "phoneNumbers": [919_876_543_210_u64], "name": { "first": "Asha", "last": "Rao" },
        "onlineIdentities": { "email": "asha@example.com" } });
    let (ctx, seen) = mock(vec![("/v1/default", ok(profile))]).await;
    let h = harness(ctx).await;
    let keys = json!({ "client_id": "app-key", "app_name": "Blue Cafe" });
    let id = add(&h, "truecaller-login", "Truecaller", keys).await;
    let buttons = asked(&h, "t0", "sign-in-options", "all").await;
    assert_eq!(
        buttons["data"]["items"],
        json!([{ "provider": "truecaller", "clientId": "app-key", "name": "Blue Cafe" }])
    );
    let url = crate::voice::truecaller_url(&id).unwrap();
    let path = url
        .strip_prefix("https://integrations.dashapp.cloud")
        .unwrap();
    let request = "0123456789abcdef";
    let who = json!({ "requestId": request }).to_string();
    let tell = async |path: &str, body: Value| {
        outside(&h, Method::POST, path, &body.to_string(), None)
            .await
            .0
    };
    let status = |v: &Value| v["data"]["status"].clone();
    assert_eq!(
        status(&asked(&h, "t1", "sign-in-truecaller", &who).await),
        "waiting"
    );
    let begun = json!({ "requestId": request, "status": "flow_invoked" });
    assert_eq!(tell(path, begun.clone()).await, StatusCode::OK);
    assert_eq!(
        status(&asked(&h, "t2", "sign-in-truecaller", &who).await),
        "started"
    );
    // A token for a profile that lies elsewhere is not read.
    let done = |at: &str| json!({ "requestId": request, "accessToken": "at-1", "endpoint": at });
    assert_eq!(
        tell(path, done("https://evil.example/v1/default")).await,
        StatusCode::OK
    );
    assert_eq!(
        status(&asked(&h, "t3", "sign-in-truecaller", &who).await),
        "started"
    );
    let good = done("https://profile4.truecaller.com/v1/default");
    assert_eq!(tell(path, good).await, StatusCode::OK);
    // Posts overtake each other.
    assert_eq!(tell(path, begun).await, StatusCode::OK);
    let found = asked(&h, "t4", "sign-in-truecaller", &who).await;
    assert_eq!(
        found["data"],
        json!({ "status": "done", "provider": "truecaller", "id": "tc-1", "phone": "+919876543210", "name": "Asha Rao",
            "email": "asha@example.com", "emailVerified": false })
    );
    let auth = seen.lock().unwrap().last().unwrap().auth.clone();
    assert_eq!(auth, "Bearer at-1");
    assert_eq!(
        status(&asked(&h, "t5", "sign-in-truecaller", &who).await),
        "waiting",
        "once only"
    );

    let other = "fedcba9876543210";
    let no = json!({ "requestId": other, "status": "user_rejected" });
    assert_eq!(tell(path, no).await, StatusCode::OK);
    let who = json!({ "requestId": other }).to_string();
    assert_eq!(
        status(&asked(&h, "t6", "sign-in-truecaller", &who).await),
        "rejected"
    );
    let forged = format!("/api/truecaller/{id}/nope");
    let any = json!({ "requestId": other, "status": "flow_invoked" });
    assert_eq!(tell(&forged, any).await, StatusCode::NOT_FOUND);
    let short = asked(&h, "t7", "sign-in-truecaller", r#"{"requestId":"1"}"#).await;
    assert_eq!(short["status"], "failed");
    h.drop().await;
}

#[tokio::test]
async fn each_key_is_tested_without_paying() {
    let refused = || (401, json!({ "message": "Bad key" }), vec![]);
    let missing = || (422, json!({ "message": "Invalid PAN" }), vec![]);
    let hits = |k: &str| ok(json!({ k: [] }));
    let projects = ok(json!({ "projects": [{ "name": "Acme" }] }));
    let songs = ok(json!({ "headers": { "status": "success" }, "results": [] }));
    for (provider, path, good) in [
        ("deepgram", "/v1/projects", projects),
        ("elevenlabs", "/v1/models", ok(json!([{}]))),
        ("pexels", "/v1/search", hits("photos")),
        ("unsplash", "/search/photos", hits("results")),
        ("pixabay", "/api/", hits("hits")),
        ("jamendo", "/v3.0/tracks/", songs),
        ("surepass", "/api/v1/pan/pan", missing()),
        ("cashfree", "/verification/pan", missing()),
        ("sandbox", "/authenticate", signed_in().1),
    ] {
        let c = keyed(provider);
        let (config, secrets) = (json!(c.config), json!(c.secrets));
        let (said, _, _) = tested(
            provider,
            config.clone(),
            secrets.clone(),
            vec![(path, good)],
        )
        .await;
        assert!(said.unwrap().contains("work"), "{provider}");
        let (said, _, _) = tested(provider, config, secrets, vec![(path, refused())]).await;
        let why = said.unwrap_err();
        assert!(why.contains("Bad key") && !why.contains("123"), "{why}");
    }
    let closed = (403, json!({ "message": "IP not whitelisted" }), vec![]);
    let c = keyed("cashfree");
    let (said, _, _) = tested(
        "cashfree",
        json!(c.config),
        json!(c.secrets),
        vec![("/verification/pan", closed)],
    )
    .await;
    assert!(said.unwrap_err().contains("server's address"));
}

#[tokio::test]
async fn files_go_into_a_folder_of_the_drive() {
    const FILES: &str = "/drive/v3/files";
    const UPLOAD: &str = "/upload/drive/v3/files";
    let done = ok(json!({ "id": "f9", "webViewLink": "https://drive.google.com/file/d/f9/view" }));
    let drive = || conn("google-drive", json!({}), json!({ "access_token": "tok" }));
    let (ctx, seen) = mock(vec![
        (FILES, ok(json!({ "files": [{ "id": "d1" }] }))),
        (UPLOAD, done.clone()),
    ])
    .await;
    let put = |ctx: crate::http::Ctx| async move {
        let mut c = drive();
        let file = b"Hello".to_vec();
        crate::storage::upload(&ctx, &mut c, "Asha's/note.txt", "text/plain", file).await
    };
    let up = put(ctx).await.unwrap();
    assert_eq!(
        (up.url.as_str(), up.path.as_str()),
        ("https://drive.google.com/file/d/f9/view", "f9")
    );
    let seen = seen.lock().unwrap().clone();
    let asked: Vec<String> = seen[..2]
        .iter()
        .map(|s| {
            url::form_urlencoded::parse(s.query.as_bytes())
                .find(|(k, _)| k == "q")
                .unwrap()
                .1
                .into_owned()
        })
        .collect();
    assert!(asked[0].contains("name = 'DashApp'") && asked[0].contains("'root' in parents"));
    assert!(asked[1].contains(r"name = 'Asha\'s'") && asked[1].contains("'d1' in parents"));
    assert!(
        seen[2].body.contains(r#""parents":["d1"]"#) && seen[2].body.contains("\r\n\r\nHello\r\n")
    );
    // No folder yet: it is made, and its id is used.
    let (ctx, seen) = mock(vec![
        (FILES, ok(json!({ "files": [], "id": "new" }))),
        (UPLOAD, done),
    ])
    .await;
    put(ctx).await.unwrap();
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen[1].json()["name"], "DashApp");
    assert!(seen[4].body.contains(r#""parents":["new"]"#));
    let full = (
        403,
        json!({ "error": { "message": "The user's Drive storage quota has been exceeded." } }),
        vec![],
    );
    let (ctx, _) = mock(vec![(FILES, full)]).await;
    assert!(put(ctx).await.unwrap_err().contains("quota"));

    let about = ok(json!({ "user": { "emailAddress": "asha@x.example" } }));
    let keys = json!({ "access_token": "tok" });
    let (said, _, _) = tested(
        "google-drive",
        json!({}),
        keys,
        vec![("/drive/v3/about", about)],
    )
    .await;
    assert_eq!(said.unwrap(), "Connected as asha@x.example.");
}

/* ------------------------------- through events ----------------------------- */

async fn asked(h: &Harness, id: &str, kind: &str, query: &str) -> Value {
    let values = json!({ "status": "queued", "channel": "lookup", "kind": kind, "query": query, "person": "asha@x.example" });
    h.send(Envelope::new(
        "hr.lookup-requests.created",
        "hr",
        "demo",
        "asha@x.example",
        0,
        json!({ "id": id, "title": kind, "values": values, "changed": [] }),
    ))
    .await;
    for _ in 0..200 {
        let all = sent(h, "integrations.lookup-answers.created").await;
        let source = format!("hr.lookup-requests:{id}");
        if let Some(e) = all.iter().find(|e| e["data"]["source"] == json!(source)) {
            return e["data"]["values"].clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("{id} was never answered")
}

#[tokio::test]
async fn a_portal_asks_through_lookups() {
    let pan = ok(json!({ "success": true, "data": { "full_name": "ASHA RAO" } }));
    let (ctx, _) = mock(vec![
        ("/api/v1/pan/pan", pan),
        ("/search/photos", ok(json!({ "results": [] }))),
    ])
    .await;
    let h = harness(ctx).await;
    add(&h, "surepass", "KYC", json!({ "api_token": "t-123" })).await;
    add(&h, "unsplash", "Photos", json!({ "api_key": "k-123" })).await;
    let keys = json!({ "client_id": "web-1", "client_secret": "shh" });
    add(&h, "google-login", "Google", keys).await;
    let known = asked(&h, "l1", "status", "").await;
    assert_eq!(
        known["data"]["kinds"],
        json!([
            "sign-in-google",
            "stock-photos",
            "kyc-pan",
            "kyc-gstin",
            "kyc-aadhaar-otp",
            "kyc-aadhaar"
        ])
    );
    let buttons = asked(&h, "l2", "sign-in-options", "all").await;
    assert_eq!(
        buttons["data"],
        json!({ "items": [{ "provider": "google", "clientId": "web-1" }] })
    );
    let found = asked(&h, "l3", "kyc-pan", PAN).await;
    assert_eq!(found["data"]["name"], "ASHA RAO");
    // The log knows that it was asked, not what.
    let mut log = None;
    for _ in 0..200 {
        let source = "hr.lookup-requests:l3";
        let d = h.records.find_by_source("demo", "deliveries", source).await;
        log = d.unwrap();
        if log.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let log = json!(log.unwrap().values);
    assert_eq!(log["summary"], "PAN check");
    let log = log.to_string();
    assert!(!log.contains(PAN) && !log.contains("ASHA"), "{log}");
    h.drop().await;
}

#[tokio::test]
async fn agents_of_the_owner_use_the_services() {
    let pan = ok(json!({ "success": true, "data": { "full_name": "ASHA RAO" } }));
    let heard =
        ok(json!({ "results": { "channels": [{ "alternatives": [{ "transcript": "Hi" }] }] } }));
    let photos = ok(json!({ "photos": [{ "alt": "Desk" }] }));
    let (ctx, _) = mock(vec![
        ("/api/v1/pan/pan", pan),
        ("/v1/listen", heard),
        ("/v1/search", photos),
        ("/media/a.txt", (201, json!({}), vec![])),
    ])
    .await;
    let h = company(ctx).await;
    let path = format!("/api/o/{ORG}/connections");
    let mut ids = Vec::new();
    for (provider, values) in [
        ("surepass", json!({ "api_token": "t-123" })),
        ("deepgram", json!({ "api_key": "k-123" })),
        ("pexels", json!({ "api_key": "k-123" })),
        (
            "bunny-storage",
            json!({ "storage_zone": "media", "password": "p" }),
        ),
    ] {
        let body = json!({ "provider": provider, "name": provider, "values": values });
        let (s, c) = by(&h, OWNER, Method::POST, &path, Some(body)).await;
        assert_eq!(s, StatusCode::CREATED, "{c}");
        ids.push(c["id"].as_str().unwrap().to_owned());
    }
    let mut mcp = h.mcp_as(ORG, OWNER, true).await;
    let found = mcp
        .call(
            "search_stock_media",
            json!({ "org": ORG, "media": "photos", "query": "desk" }),
        )
        .await;
    assert_eq!(found.unwrap()["items"][0]["title"], "Desk");
    let music = json!({ "org": ORG, "media": "music", "query": "calm" });
    let no = mcp.call("search_stock_media", music).await;
    assert!(format!("{:?}", no.unwrap_err()).contains("Stock music"));
    let why = "The owner asked.";
    let link = json!({ "org": ORG, "link": "https://files.example/a.mp3", "reason": why });
    let text = mcp.call("transcribe_recording", link).await;
    assert_eq!(text.unwrap()["text"], "Hi");
    let check = |number: &str| json!({ "org": ORG, "kind": "pan", "number": number, "reason": why, "confirm": true });
    let known = mcp.call("check_tax_number", check(PAN)).await;
    assert_eq!(known.unwrap()["name"], "ASHA RAO");
    assert!(
        mcp.call("check_tax_number", check("nothing"))
            .await
            .is_err()
    );
    let file = json!({ "org": ORG, "connection": ids[3], "file": "gone", "reason": why });
    assert!(mcp.call("upload_file_to_storage", file).await.is_err());

    // What costs money is in the log, without the question or the answer.
    let log = format!("/api/o/{ORG}/m/deliveries");
    let (_, rows) = by(&h, OWNER, Method::GET, &log, None).await;
    assert_eq!(rows["items"].as_array().unwrap().len(), 3, "{rows}");
    let rows = rows.to_string();
    assert!(!rows.contains(PAN) && !rows.contains("ASHA") && !rows.contains("a.mp3"));
    let (s, _) = by(&h, STRANGER, Method::GET, &log, None).await;
    assert!(s.is_client_error());
    h.drop().await;
}
