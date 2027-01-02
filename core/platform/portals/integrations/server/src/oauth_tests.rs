//! Signing in with a provider: the consent address, the exchange of the code, what Meta needs after it, refreshes,
//! and the whole way through the portal's own routes.

use crate::http::Ctx;
use crate::inbound_tests::harness;
use crate::mock_tests::{Reply, Seen, basic, conn, mock, ok};
use crate::oauth::{access_token, authorize_url, complete, spec};
use crate::store::{self, Conn};
use axum::http::StatusCode;
use mongodb::bson::{DateTime, doc};
use portal_engine::testing::Harness;
use serde_json::{Value, json};

const BACK: &str = "https://integrations.example/api/oauth/callback";

fn app(provider: &str) -> Conn {
    conn(
        provider,
        json!({ "client_id": "cid", "page_id": "2" }),
        json!({ "client_secret": "cs" }),
    )
}

fn now() -> i64 {
    DateTime::now().timestamp_millis() / 1000
}

/// Gives the code back and returns what was asked on the way.
async fn exchange(
    c: &mut Conn,
    verifier: Option<&str>,
    replies: Vec<(&'static str, Reply)>,
) -> (Result<(), String>, Vec<Seen>) {
    let (ctx, seen) = mock(replies).await;
    let done = complete(&ctx, c, "code-1#_", BACK, verifier.map(str::to_owned)).await;
    let seen = seen.lock().unwrap().clone();
    (done, seen)
}

#[test]
fn the_consent_page_is_asked_for_exactly_what_is_needed() {
    let mut c = app("microsoft365");
    c.config.insert("tenant".into(), json!("acme.example"));
    let url = authorize_url(&c, BACK, "st", Some("verifier")).unwrap();
    let url = url::Url::parse(&url).unwrap();
    assert_eq!(url.path(), "/acme.example/oauth2/v2.0/authorize");
    let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(
        (q["client_id"].as_str(), q["state"].as_str()),
        ("cid", "st")
    );
    assert_eq!(q["redirect_uri"], BACK);
    assert_eq!(q["code_challenge_method"], "S256");
    assert_ne!(q["code_challenge"], "verifier", "only its hash leaves");
    assert!(!url.as_str().contains("cs&"), "never the secret");
    let plain = authorize_url(&app("gmail"), BACK, "st", None).unwrap();
    assert!(!plain.contains("code_challenge"));
    assert!(spec(&conn("slack", json!({}), json!({}))).is_err());
}

#[tokio::test]
async fn each_provider_trades_the_code_its_way() {
    // The app's name and secret as a password; the hash's other half with it.
    let token = json!({ "access_token": "a1", "refresh_token": "r1", "expires_in": 7200 });
    let me = ok(json!({ "data": { "id": "5", "username": "acme" } }));
    let mut c = app("x");
    let (done, seen) = exchange(
        &mut c,
        Some("verifier"),
        vec![("/2/oauth2/token", ok(token.clone())), ("/2/users/me", me)],
    )
    .await;
    done.unwrap();
    assert_eq!(seen[0].auth, basic("cid", "cs"));
    assert!(!seen[0].body.contains("cs"), "{}", seen[0].body);
    for part in [
        "code=code-1&",
        "code_verifier=verifier",
        "grant_type=authorization_code",
    ] {
        assert!(seen[0].body.contains(part), "{}", seen[0].body);
    }
    assert_eq!(
        (c.account("id"), c.account("name")),
        ("5".into(), "@acme".into())
    );
    assert_eq!(
        (c.secret("access_token"), c.secret("refresh_token")),
        ("a1".into(), "r1".into())
    );
    let until = c.secrets["expires_at"].as_i64().unwrap();
    assert!((until - now() - 7200).abs() < 30);

    let mut c = app("gmail");
    let me = ok(json!({ "sub": "1", "email": "a@example.com" }));
    let replies = vec![("/token", ok(token)), ("/v1/userinfo", me)];
    let (done, seen) = exchange(&mut c, None, replies).await;
    done.unwrap();
    assert!(seen[0].body.contains("client_id=cid&client_secret=cs"));
    assert_eq!(c.account("name"), "a@example.com");

    for (reply, says) in [
        (
            (400, json!({ "error": "invalid_grant" }), vec![]),
            "400 invalid_grant",
        ),
        (
            ok(json!({ "ok": true })),
            "the provider returned no access token",
        ),
    ] {
        let (done, _) = exchange(&mut app("gmail"), None, vec![("/token", reply)]).await;
        assert_eq!(done.unwrap_err(), says);
    }
}

#[tokio::test]
async fn facebook_ends_with_the_token_of_a_page_that_may_be_posted_to() {
    const TOKEN: &str = "/v27.0/oauth/access_token";
    const PAGES: &str = "/v27.0/me/accounts";
    let page = |id: &str, tasks: Value| json!({ "id": id, "name": format!("Page {id}"), "access_token": format!("pt-{id}"), "tasks": tasks });
    let token = ok(json!({ "access_token": "long", "expires_in": 5_000_000 }));
    let shared = |pages: Value| {
        vec![
            (TOKEN, token.clone()),
            (PAGES, ok(json!({ "data": pages }))),
        ]
    };
    let mut c = app("facebook");
    let both = json!([
        page("1", json!(["CREATE_CONTENT"])),
        page("2", json!(["CREATE_CONTENT"]))
    ]);
    let (done, seen) = exchange(&mut c, None, shared(both)).await;
    done.unwrap();
    assert!(seen[0].query.contains("code=code-1") && seen[0].query.contains("client_secret=cs"));
    assert!(
        seen[1].query.contains("grant_type=fb_exchange_token"),
        "{}",
        seen[1].query
    );
    assert_eq!(
        (c.secret("page_token"), c.account("name")),
        ("pt-2".into(), "Page 2".into())
    );
    assert!(
        c.secrets.get("expires_at").is_none(),
        "a Page token does not end"
    );
    // The page asked for may only be read, and any page will do when none was named.
    let only_read = json!([page("2", json!(["ANALYZE"]))]);
    let (done, _) = exchange(&mut app("facebook"), None, shared(only_read)).await;
    assert!(done.unwrap_err().contains("No Facebook Page"));
    let mut any = app("facebook");
    any.config.remove("page_id");
    let old_answer = json!([{ "id": "8", "name": "Old", "access_token": "pt" }]);
    let (done, _) = exchange(&mut any, None, shared(old_answer)).await;
    assert!(done.is_ok() && any.account("id") == "8");
}

#[tokio::test]
async fn instagram_and_threads_get_a_token_that_lasts() {
    for (id, short, long, me, answer) in [
        (
            "instagram",
            "/oauth/access_token",
            "/access_token",
            "/v27.0/me",
            json!({ "user_id": 17, "username": "cafe" }),
        ),
        (
            "threads",
            "/oauth/access_token",
            "/access_token",
            "/v1.0/me",
            json!({ "id": "17", "username": "cafe" }),
        ),
    ] {
        let mut c = app(id);
        let (done, seen) = exchange(
            &mut c,
            None,
            vec![
                (
                    short,
                    ok(json!({ "data": [{ "access_token": "short", "user_id": 99 }] })),
                ),
                (
                    long,
                    ok(json!({ "access_token": "long", "expires_in": 5_184_000 })),
                ),
                (me, ok(answer)),
            ],
        )
        .await;
        done.unwrap();
        assert!(
            seen[1].query.contains("access_token=short"),
            "{}",
            seen[1].query
        );
        assert_eq!(seen[2].auth, "Bearer long");
        assert_eq!(
            (c.account("id"), c.account("name")),
            ("17".into(), "cafe".into())
        );
    }
}

#[tokio::test]
async fn a_lasting_token_is_renewed_in_its_last_week() {
    let aged = |id: &str, left: i64, age: i64| {
        conn(
            id,
            json!({ "client_id": "cid" }),
            json!({ "access_token": "old", "expires_at": now() + left, "token_at": now() - age }),
        )
    };
    const DAY: i64 = 86_400;
    for (id, grant) in [
        ("instagram", "ig_refresh_token"),
        ("threads", "th_refresh_token"),
    ] {
        let renewed = ok(json!({ "access_token": "new", "expires_in": 60 * DAY }));
        let (ctx, seen) = mock(vec![("/refresh_access_token", renewed)]).await;
        let got = access_token(&ctx, &mut aged(id, 3 * DAY, 50 * DAY)).await;
        assert_eq!(got.unwrap(), ("new".into(), true));
        assert!(seen.lock().unwrap()[0].query.contains(grant));
        // Far from its end, or fresh from today: used as it is.
        for (left, age) in [(30 * DAY, 30 * DAY), (3 * DAY, 60)] {
            let got = access_token(&ctx, &mut aged(id, left, age)).await;
            assert_eq!(got.unwrap(), ("old".into(), false));
        }
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
    let never = conn("gmail", json!({}), json!({ "access_token": "t" }));
    let got = access_token(&Ctx::local(), &mut never.clone()).await;
    assert_eq!(got.unwrap(), ("t".into(), false), "a token without an end");
    let none = access_token(&Ctx::local(), &mut app("gmail")).await;
    assert!(none.unwrap_err().contains("not authorized yet"));
}

/* -------------------------------- the routes ------------------------------- */

/// A Gmail connection waiting for its sign-in; its id.
pub async fn waiting(h: &Harness, provider: &str) -> String {
    let (s, c) = h
        .post(
            "/api/o/demo/connections",
            json!({ "provider": provider, "name": "Mail", "values": { "client_id": "cid", "client_secret": "cs" } }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    assert_eq!(c["status"], "needs-authorization");
    c["id"].as_str().unwrap().to_owned()
}

/// Presses Authorize; the state the provider gives back.
pub async fn start(h: &Harness, id: &str) -> String {
    let (s, v) = h
        .post(
            &format!("/api/o/demo/connections/{id}/authorize"),
            json!({}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let url = url::Url::parse(v["url"].as_str().unwrap()).unwrap();
    url.query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned()
}

/// Comes back from the provider; where the browser is sent.
pub async fn come_back(h: &Harness, query: &str) -> (StatusCode, String) {
    let path = format!("/api/oauth/callback?{query}");
    let none = axum::body::Body::empty();
    let res = h
        .raw(axum::http::Method::GET, &path, none, None, None)
        .await;
    let to = res
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    (res.status(), to)
}

#[tokio::test]
async fn signing_in_connects_the_mailbox() {
    let (ctx, seen) = mock(vec![
        (
            "/2/oauth2/token",
            ok(json!({ "access_token": "a1", "expires_in": 7200 })),
        ),
        (
            "/2/users/me",
            ok(json!({ "data": { "id": "5", "username": "acme" } })),
        ),
    ])
    .await;
    let h = harness(ctx).await;
    let id = waiting(&h, "x").await;
    let state = start(&h, &id).await;
    let kept = store::coll(&h.records.db)
        .find_one(doc! { "_id": &id })
        .await
        .unwrap()
        .unwrap();
    let pending = kept.get_document("oauth").unwrap();
    assert_ne!(
        pending.get_str("state").unwrap(),
        state,
        "only its hash is kept"
    );
    let (s, to) = come_back(&h, &format!("state={state}&code=c1")).await;
    assert!(s.is_redirection());
    assert!(
        to.ends_with(&format!("/o/demo/connections?connected={id}")),
        "{to}"
    );
    assert!(seen.lock().unwrap()[0].body.contains("code_verifier="));
    let (_, list) = h.get("/api/o/demo/connections").await;
    let c = &list["connections"][0];
    assert_eq!(
        (&c["status"], &c["account"]["name"]),
        (&json!("connected"), &json!("@acme"))
    );
    assert!(!list.to_string().contains("\"a1\""), "no token is shown");
    // The link works once.
    let (s, _) = come_back(&h, &format!("state={state}&code=c1")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Another app's credentials end the sign-in.
    let change =
        json!({ "name": "Mail", "version": c["version"], "values": { "client_id": "other" } });
    let (s, c) = h
        .put(&format!("/api/o/demo/connections/{id}"), change)
        .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["status"], "needs-authorization");
    h.drop().await;
}

#[tokio::test]
async fn a_sign_in_that_fails_says_why() {
    let no = (400, json!({ "error": "invalid_grant" }), vec![]);
    let (ctx, _) = mock(vec![("/token", no)]).await;
    let h = harness(ctx).await;
    let id = waiting(&h, "gmail").await;
    let ways = [
        (
            "error=access_denied&error_description=You+said+no",
            "The+provider+said%3A+You+said+no",
        ),
        ("error=access_denied", "The+provider+said%3A+access_denied"),
        ("x=1", "sent+no+code"),
        ("code=c1", "400+invalid_grant"),
    ];
    for (query, says) in ways {
        let state = start(&h, &id).await;
        let (s, to) = come_back(&h, &format!("state={state}&{query}")).await;
        assert!(s.is_redirection() && to.contains(says), "{query}: {to}");
    }
    let (_, list) = h.get("/api/o/demo/connections").await;
    let c = &list["connections"][0];
    assert_eq!(
        (&c["status"], &c["statusMessage"]),
        (&json!("error"), &json!("400 invalid_grant"))
    );
    // Too late: started a quarter of an hour ago.
    let state = start(&h, &id).await;
    let old = DateTime::from_millis(DateTime::now().timestamp_millis() - 16 * 60_000);
    store::coll(&h.records.db)
        .update_one(doc! { "_id": &id }, doc! { "$set": { "oauth.at": old } })
        .await
        .unwrap();
    let (_, to) = come_back(&h, &format!("state={state}&code=c1")).await;
    assert!(to.contains("authorization+expired"), "{to}");
    assert_eq!(come_back(&h, "code=c1").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(
        come_back(&h, "state=made-up&code=c1").await.0,
        StatusCode::BAD_REQUEST
    );
    // A key provider has nothing to sign in to.
    let (_, slack) = h
        .post(
            "/api/o/demo/connections",
            json!({ "provider": "slack", "name": "Chat", "values": { "bot_token": "x" } }),
        )
        .await;
    let slack = slack["id"].as_str().unwrap();
    let (s, v) = h
        .post(
            &format!("/api/o/demo/connections/{slack}/authorize"),
            json!({}),
        )
        .await;
    assert_eq!(
        (s, &v["error"]),
        (StatusCode::BAD_REQUEST, &json!("Slack does not use OAuth"))
    );
    h.drop().await;
}

fn unified_app(username: &str) -> Conn {
    conn(
        "instagram",
        json!({ "client_id": "meta-app", "config_id": "cfg-1", "username": username }),
        json!({ "client_secret": "cs" }),
    )
}

#[test]
fn unified_login_asks_facebook_with_its_configuration() {
    let url = authorize_url(&unified_app(""), BACK, "st", None).unwrap();
    let url = url::Url::parse(&url).unwrap();
    assert_eq!(
        (url.host_str(), url.path()),
        (Some("www.facebook.com"), "/v27.0/dialog/oauth")
    );
    let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(
        (q["client_id"].as_str(), q["config_id"].as_str()),
        ("meta-app", "cfg-1")
    );
    assert_eq!(
        (q["response_type"].as_str(), q["state"].as_str()),
        ("code", "st")
    );
    assert!(!q.contains_key("scope"), "the configuration holds them");
}

#[tokio::test]
async fn unified_login_connects_the_account_shared_with_the_app() {
    const TOKEN: &str = "/v27.0/oauth/access_token";
    const ACCOUNTS: &str = "/v27.0/me/assigned_instagram_accounts";
    let both = json!({ "data": [{ "id": "11", "username": "other" }, { "id": "22", "username": "mine" }] });
    let replies = || {
        vec![
            (TOKEN, ok(json!({ "access_token": "system-token" }))),
            (ACCOUNTS, ok(both.clone())),
        ]
    };
    for (wanted, id, name) in [("", "11", "other"), (" @Mine ", "22", "mine")] {
        let mut c = unified_app(wanted);
        let (done, seen) = exchange(&mut c, None, replies()).await;
        done.unwrap();
        assert_eq!(
            (c.account("id"), c.account("name")),
            (id.into(), name.into())
        );
        assert!(
            seen[0].query.contains("client_id=meta-app"),
            "{}",
            seen[0].query
        );
        assert_eq!(seen[1].auth, "Bearer system-token");
        assert_eq!(seen.len(), 2, "no long-lived exchange");
        // Its token is not one of Instagram's to refresh, however near its end.
        c.secrets.insert("expires_at".into(), json!(now() + 86_400));
        let (ctx, seen) = mock(vec![]).await;
        let (token, _) = access_token(&ctx, &mut c).await.unwrap();
        assert_eq!(token, "system-token");
        assert!(seen.lock().unwrap().is_empty());
    }
    let (done, _) = exchange(&mut unified_app("nobody"), None, replies()).await;
    assert!(
        done.unwrap_err()
            .starts_with("Meta shared no such Instagram account")
    );
}
