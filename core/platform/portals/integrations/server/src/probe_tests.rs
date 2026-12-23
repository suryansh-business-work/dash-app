//! The Test button of every provider: which harmless call proves the credentials, how it is signed, and what people
//! read for a good answer, a refusal and an answer that makes no sense. Then uploads, and what a browser is told
//! about a map.

use crate::mock_tests::{Reply, Seen, basic, conn, mock, ok, tested, text};
use crate::store::Conn;
use crate::{adapters, providers, storage};
use serde_json::{Value, json};

/// The only call made, and what was said.
async fn probe(
    provider: &str,
    config: Value,
    secrets: Value,
    path: &'static str,
    reply: Reply,
) -> (Result<String, String>, Seen) {
    let (said, seen, _) = tested(provider, config, secrets, vec![(path, reply)]).await;
    assert_eq!(seen.len(), 1, "{provider}: one call is enough: {seen:?}");
    assert_eq!(seen[0].path, path, "{provider}");
    (said, seen[0].clone())
}

/// A provider whose key one call proves.
struct Proof {
    id: &'static str,
    config: Value,
    secrets: Value,
    path: &'static str,
    /// The header that carries the key.
    key: (&'static str, String),
    good: Value,
    says: &'static str,
}

fn proofs() -> Vec<Proof> {
    let bearer = |t: &str| ("authorization", format!("Bearer {t}"));
    let referer = ("referer", "https://integrations.dashapp.cloud/".to_owned());
    let none = ("authorization", String::new());
    // SHA-256 of nothing: the body of a list request.
    let nothing = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    vec![
        Proof {
            id: "meta-whatsapp",
            config: json!({ "phone_number_id": "111" }),
            secrets: json!({ "access_token": "tok" }),
            path: "/v27.0/111",
            key: bearer("tok"),
            good: json!({ "verified_name": "Acme", "display_phone_number": "+91 98", "quality_rating": "GREEN" }),
            says: "Acme (+91 98), quality GREEN.",
        },
        Proof {
            id: "wati",
            config: json!({ "api_host": "https://eu.wati.example/123/" }),
            secrets: json!({ "api_token": "tok" }),
            path: "/123/api/ext/v3/messageTemplates",
            key: bearer("tok"),
            good: json!({ "total": 12 }),
            says: "Connected; 12 templates.",
        },
        Proof {
            id: "gupshup",
            config: json!({ "app_id": "app-1" }),
            secrets: json!({ "api_key": "gk" }),
            path: "/wa/app/app-1/template",
            key: ("apikey", "gk".into()),
            good: json!({ "templates": [{}, {}] }),
            says: "Connected; 2 templates.",
        },
        Proof {
            id: "twilio-voice",
            config: json!({ "account_sid": "AC1" }),
            secrets: json!({ "auth_token": "t" }),
            path: "/2010-04-01/Accounts/AC1.json",
            key: ("authorization", basic("AC1", "t")),
            good: json!({ "friendly_name": "Acme", "status": "active" }),
            says: "Account Acme is active.",
        },
        Proof {
            id: "msg91",
            config: json!({}),
            secrets: json!({ "authkey": "mk" }),
            path: "/api/v5/flows",
            key: ("authkey", "mk".into()),
            good: json!({ "data": [] }),
            says: "The auth key works.",
        },
        Proof {
            id: "msg91-otp",
            config: json!({ "widget_id": "w" }),
            secrets: json!({ "authkey": "mk" }),
            path: "/api/v5/report/analytics/p/widget",
            key: ("authkey", "mk".into()),
            good: json!({ "data": [] }),
            says: "The auth key can read the OTP widget's reports.",
        },
        Proof {
            id: "fast2sms",
            config: json!({}),
            secrets: json!({ "api_key": "fk" }),
            path: "/dev/wallet",
            key: ("authorization", "fk".into()),
            good: json!({ "return": true, "wallet": "120.50" }),
            says: "Wallet balance ₹120.50.",
        },
        Proof {
            id: "vonage",
            config: json!({ "api_key": "vk" }),
            secrets: json!({ "api_secret": "vs" }),
            path: "/account/get-balance",
            key: ("authorization", basic("vk", "vs")),
            good: json!({ "value": 3.5 }),
            says: "Balance €3.5.",
        },
        Proof {
            id: "plivo-sms",
            config: json!({ "auth_id": "MA1" }),
            secrets: json!({ "auth_token": "t" }),
            path: "/v1/Account/MA1/",
            key: ("authorization", basic("MA1", "t")),
            good: json!({ "cash_credits": "9.10" }),
            says: "Credits $9.10.",
        },
        Proof {
            id: "vobiz",
            config: json!({ "auth_id": "VA1" }),
            secrets: json!({ "auth_token": "vt" }),
            path: "/api/v1/auth/me",
            key: ("x-auth-token", "vt".into()),
            good: json!({ "name": "Acme", "is_active": true }),
            says: "Account Acme is active: true.",
        },
        Proof {
            id: "exotel",
            config: json!({ "account_sid": "AC1", "region": "mumbai", "api_key": "ek" }),
            secrets: json!({ "api_token": "et" }),
            path: "/v1/Accounts/AC1/Balance.json",
            key: ("authorization", basic("ek", "et")),
            good: json!({ "Balance": 1 }),
            says: "The API key works.",
        },
        Proof {
            id: "sendgrid",
            config: json!({ "region": "eu" }),
            secrets: json!({ "api_key": "SG.1" }),
            path: "/v3/scopes",
            key: bearer("SG.1"),
            good: json!({ "scopes": ["alerts.read", "mail.send"] }),
            says: "The API key can send mail.",
        },
        Proof {
            id: "mailgun",
            config: json!({ "domain": "mg.example.com", "region": "eu" }),
            secrets: json!({ "api_key": "key-1" }),
            path: "/v3/domains/mg.example.com",
            key: ("authorization", basic("api", "key-1")),
            good: json!({ "domain": { "state": "active" } }),
            says: "Sending from mg.example.com (active).",
        },
        Proof {
            id: "brevo",
            config: json!({}),
            secrets: json!({ "api_key": "bk" }),
            path: "/v3/account",
            key: ("api-key", "bk".into()),
            good: json!({ "email": "hi@example.com", "companyName": "Acme" }),
            says: "Connected to the Brevo account of Acme.",
        },
        Proof {
            id: "postmark",
            config: json!({}),
            secrets: json!({ "server_token": "pt" }),
            path: "/server",
            key: ("x-postmark-server-token", "pt".into()),
            good: json!({ "Name": "Receipts" }),
            says: "Sending through the server Receipts.",
        },
        Proof {
            id: "github",
            config: json!({}),
            secrets: json!({ "token": "ghp" }),
            path: "/user",
            key: bearer("ghp"),
            good: json!({ "id": 7, "login": "octo" }),
            says: "Signed in as octo.",
        },
        Proof {
            id: "gitlab",
            config: json!({ "base_url": "https://git.example.com/" }),
            secrets: json!({ "token": "glpat" }),
            path: "/api/v4/user",
            key: ("private-token", "glpat".into()),
            good: json!({ "id": 7, "username": "asha" }),
            says: "Signed in to https://git.example.com/ as asha.",
        },
        Proof {
            id: "bitbucket",
            config: json!({ "workspace": "acme", "email": "asha@example.com" }),
            secrets: json!({ "token": "bt" }),
            path: "/2.0/workspaces/acme",
            key: ("authorization", basic("asha@example.com", "bt")),
            good: json!({ "uuid": "{1}", "name": "Acme" }),
            says: "Connected to the workspace Acme.",
        },
        Proof {
            id: "bitbucket",
            config: json!({ "workspace": "acme" }),
            secrets: json!({ "token": "bt" }),
            path: "/2.0/workspaces/acme",
            key: bearer("bt"),
            good: json!({ "uuid": "{1}", "name": "Acme" }),
            says: "Connected to the workspace Acme.",
        },
        Proof {
            id: "bunny-storage",
            config: json!({ "storage_zone": "media", "region": "sg" }),
            secrets: json!({ "password": "bp" }),
            path: "/media/",
            key: ("accesskey", "bp".into()),
            good: json!([{ "ObjectName": "a" }]),
            says: "Reached the storage zone media (1 items at the top).",
        },
        Proof {
            id: "imagekit",
            config: json!({}),
            secrets: json!({ "private_key": "pk" }),
            path: "/v1/files",
            key: ("authorization", basic("pk", "")),
            good: json!([]),
            says: "The private key can read and upload media.",
        },
        Proof {
            id: "cloudinary",
            config: json!({ "cloud_name": "acme", "api_key": "1" }),
            secrets: json!({ "api_secret": "s" }),
            path: "/v1_1/acme/ping",
            key: ("authorization", basic("1", "s")),
            good: json!({ "status": "ok" }),
            says: "Connected to the cloud acme.",
        },
        Proof {
            id: "s3",
            config: json!({ "endpoint": "https://acct.r2.example.com/", "region": "auto", "bucket": "files", "access_key_id": "AK" }),
            secrets: json!({ "secret_access_key": "sk" }),
            path: "/files/",
            key: ("x-amz-content-sha256", nothing.into()),
            good: Value::Null,
            says: "Can list the bucket files.",
        },
        Proof {
            id: "google-maps",
            config: json!({}),
            secrets: json!({ "server_api_key": "gk" }),
            path: "/maps/api/geocode/json",
            key: none.clone(),
            good: json!({ "status": "OK" }),
            says: "The Geocoding API answered.",
        },
        Proof {
            id: "leaflet",
            config: json!({ "geocoder_url": "https://search.example.com/" }),
            secrets: json!({}),
            path: "/search",
            key: none.clone(),
            good: json!([{ "lat": "28.6" }]),
            says: "Address search answered.",
        },
        Proof {
            id: "maptiler",
            config: json!({ "api_key": "mk" }),
            secrets: json!({}),
            path: "/geocoding/New%20Delhi.json",
            key: referer.clone(),
            good: json!({ "features": [{ "place_name": "New Delhi, India" }] }),
            says: "The key works: address search found New Delhi, India.",
        },
        Proof {
            id: "here",
            config: json!({ "api_key": "hk" }),
            secrets: json!({}),
            path: "/v1/geocode",
            key: referer,
            good: json!({ "items": [] }),
            says: "The key works.",
        },
        Proof {
            id: "tomtom",
            config: json!({ "api_key": "tk" }),
            secrets: json!({}),
            path: "/maps/orbis/places/geocode",
            key: ("tomtom-api-key", "tk".into()),
            good: json!({ "results": [{ "address": { "freeformAddress": "New Delhi" } }] }),
            says: "The key works: address search found New Delhi.",
        },
        Proof {
            id: "hostinger",
            config: json!({}),
            secrets: json!({ "api_token": "ht" }),
            path: "/api/domains/v1/portfolio",
            key: bearer("ht"),
            good: json!([{ "domain": "a.com", "status": "active" }, { "domain": "old.com", "status": "expired" }]),
            says: "The token works: 1 active domain (a.com).",
        },
        Proof {
            id: "godaddy",
            config: json!({ "environment": "ote" }),
            secrets: json!({ "api_key": "gk", "api_secret": "gs" }),
            path: "/v1/domains",
            key: ("authorization", "sso-key gk:gs".into()),
            good: json!([{ "domain": "a.com" }, { "domain": "b.com" }]),
            says: "The credentials work: 2 active domains (a.com, b.com).",
        },
        Proof {
            id: "godaddy",
            config: json!({}),
            secrets: json!({ "api_key": "pat" }),
            path: "/v1/domains",
            key: bearer("pat"),
            good: json!([]),
            says: "The credentials work: 0 active domains (no domains yet).",
        },
        Proof {
            id: "digitalocean",
            config: json!({}),
            secrets: json!({ "token": "dt" }),
            path: "/v2/domains",
            key: bearer("dt"),
            good: json!({ "domains": [{ "name": "a.com" }], "meta": { "total": 5 } }),
            says: "The token works: 5 domains (a.com).",
        },
        Proof {
            id: "google-analytics",
            config: json!({ "measurement_id": "G-ABC1", "region": "eu" }),
            secrets: json!({ "api_secret": "as" }),
            path: "/debug/mp/collect",
            key: none.clone(),
            good: json!({ "validationMessages": [] }),
            says: "The measurement ID and the event format are accepted. Google never confirms an API secret: check \
                   Realtime in Google Analytics once events arrive.",
        },
        Proof {
            id: "mixpanel",
            config: json!({ "project_id": "9", "service_account_username": "sa" }),
            secrets: json!({ "service_account_secret": "ss" }),
            path: "/api/app/me",
            key: ("authorization", basic("sa", "ss")),
            good: json!({ "results": { "user_name": "Asha", "projects": { "9": { "name": "Shop" } } } }),
            says: "Signed in as Asha; working in Shop.",
        },
        Proof {
            id: "posthog",
            config: json!({ "region": "custom", "base_url": "https://ph.example.com/" }),
            secrets: json!({ "personal_api_key": "phx" }),
            path: "/api/users/@me/",
            key: bearer("phx"),
            good: json!({ "email": "asha@example.com", "team": { "name": "Shop" } }),
            says: "Signed in as asha@example.com; current project Shop.",
        },
        Proof {
            id: "amplitude",
            config: json!({ "region": "eu" }),
            secrets: json!({ "api_key": "ak" }),
            path: "/2/httpapi",
            key: none.clone(),
            good: json!({ "code": 200 }),
            says: "The API key works. Amplitude recorded one event named dashapp_connection_test.",
        },
        Proof {
            id: "clarity",
            config: json!({}),
            secrets: json!({ "api_token": "ct" }),
            path: "/export-data/api/v1/project-live-insights",
            key: bearer("ct"),
            good: json!([{ "metricName": "Traffic", "information": [{ "totalSessionCount": "40" }] }]),
            says: "The token works: 40 sessions in the last 24 hours. Clarity allows 10 API calls a day per project, \
                   and each test uses one.",
        },
        Proof {
            id: "plausible",
            config: json!({ "site_id": "example.com" }),
            secrets: json!({ "api_key": "pk" }),
            path: "/api/v2/query",
            key: bearer("pk"),
            good: json!({ "results": [] }),
            says: "Reading example.com: 0 visitors today.",
        },
        Proof {
            id: "telegram",
            config: json!({}),
            secrets: json!({ "bot_token": "12:ab" }),
            path: "/bot12:ab/getMe",
            key: none.clone(),
            good: json!({ "ok": true, "result": { "id": 5, "username": "acme_bot" } }),
            says: "Posting as @acme_bot.",
        },
        Proof {
            id: "discord",
            config: json!({}),
            secrets: json!({ "webhook_url": "https://discord.com/api/webhooks/1/abc" }),
            path: "/api/webhooks/1/abc",
            key: none,
            good: json!({ "name": "Alerts", "channel_id": "55" }),
            says: "Posting as Alerts to channel 55.",
        },
        Proof {
            id: "anthropic",
            config: json!({ "model": "claude-opus-5-5" }),
            secrets: json!({ "api_key": "ak" }),
            path: "/v1/models/claude-opus-5-5",
            key: ("x-api-key", "ak".into()),
            good: json!({ "display_name": "Claude Opus 5.5" }),
            says: "The key works; prompts go to Claude Opus 5.5.",
        },
        Proof {
            id: "gemini",
            config: json!({ "model": "gemini-4-hydrogen" }),
            secrets: json!({ "api_key": "gk" }),
            path: "/v1beta/models/gemini-4-hydrogen",
            key: ("x-goog-api-key", "gk".into()),
            good: json!({ "displayName": "Gemini 4" }),
            says: "The key works; prompts go to Gemini 4.",
        },
        Proof {
            id: "openrouter",
            config: json!({ "model": "openrouter/auto" }),
            secrets: json!({ "api_key": "ok" }),
            path: "/api/v1/key",
            key: bearer("ok"),
            good: json!({ "data": { "limit_remaining": 12.5 } }),
            says: "The key works (12.5 credits left on it); prompts go to openrouter/auto.",
        },
        Proof {
            id: "xai",
            config: json!({ "model": "grok-4.3" }),
            secrets: json!({ "api_key": "xk" }),
            path: "/v1/api-key",
            key: bearer("xk"),
            good: json!({ "team_blocked": false }),
            says: "The key works; prompts go to grok-4.3.",
        },
        Proof {
            id: "perplexity",
            config: json!({ "model": "perplexity/sonar" }),
            secrets: json!({ "api_key": "pk" }),
            path: "/v1/agent",
            key: bearer("pk"),
            good: json!({ "id": "1" }),
            says: "The key works; prompts go to perplexity/sonar.",
        },
        Proof {
            id: "openai",
            config: json!({ "model": "gpt-6.2-sol", "organization": "org-1" }),
            secrets: json!({ "api_key": "sk" }),
            path: "/v1/models",
            key: ("openai-organization", "org-1".into()),
            good: json!({ "data": [{ "id": "gpt-6.2-sol" }] }),
            says: "The key works; prompts go to gpt-6.2-sol.",
        },
    ]
}

/// Each passes with a good answer, passes a refusal on in the provider's words, and does not take a web page (what
/// a wrong address often serves) for a yes.
#[tokio::test]
async fn a_key_is_proved_by_one_harmless_call() {
    for p in proofs() {
        let ask = |reply: Reply| probe(p.id, p.config.clone(), p.secrets.clone(), p.path, reply);
        let (said, asked) = ask(ok(p.good.clone())).await;
        assert_eq!(said.as_deref(), Ok(p.says), "{}", p.id);
        assert_eq!(asked.header(p.key.0), p.key.1, "{}", p.id);
        let (said, _) = ask((401, json!({ "message": "Invalid key" }), vec![])).await;
        let why = said.expect_err(p.id);
        assert!(
            why.contains("401") && why.contains("Invalid key"),
            "{}: {why}",
            p.id
        );
        // S3 lists in XML, so any 200 of its is a list.
        if p.id != "s3" {
            let (said, _) = ask(text(200, "<!doctype html><p>Sign in</p>", "text/html")).await;
            let why = said.expect_err(p.id);
            assert!(why.contains("web page"), "{}: {why}", p.id);
        }
    }
}

/// None of the list falls through to "No test".
#[tokio::test]
async fn every_provider_can_be_tested() {
    for p in &providers::registry().providers {
        let (said, _, _) = tested(&p.id, json!({}), json!({}), vec![]).await;
        if let Err(e) = said {
            assert!(
                !e.contains("No test for") && !e.contains(" is not a "),
                "{}: {e}",
                p.id
            );
        }
    }
}

#[tokio::test]
async fn what_a_test_learns_is_kept_as_the_account() {
    let number = json!({ "verified_name": "Acme", "display_phone_number": "+91 98" });
    let (_, _, c) = tested(
        "meta-whatsapp",
        json!({ "phone_number_id": "111" }),
        json!({ "access_token": "t" }),
        vec![("/v27.0/111", ok(number))],
    )
    .await;
    assert_eq!(c.account("verified_name"), "Acme");
    let bot = json!({ "ok": true, "result": { "id": 5, "username": "b" } });
    let (_, _, c) = tested(
        "telegram",
        json!({}),
        json!({ "bot_token": "1:a" }),
        vec![("/bot1:a/getMe", ok(bot))],
    )
    .await;
    assert_eq!(c.account("name"), "@b");
    let (said, _, c) = tested(
        "mixpanel",
        json!({ "service_account_username": "sa" }),
        json!({}),
        vec![("/api/app/me", ok(json!({ "results": {} })))],
    )
    .await;
    assert_eq!(said.unwrap(), "The service account works (sa).");
    assert_eq!(c.account("name"), "sa", "no project to name");
    let (said, _, c) = tested(
        "posthog",
        json!({ "region": "eu" }),
        json!({ "personal_api_key": "k" }),
        vec![("/api/users/@me/", ok(json!({ "email": "a@example.com" })))],
    )
    .await;
    assert_eq!(said.unwrap(), "Signed in as a@example.com.");
    assert_eq!(c.account("name"), "a@example.com");
}

/// Refusals that come inside an answer of 200, and keys that work without being able to do the job.
#[tokio::test]
async fn a_good_answer_can_still_be_a_no() {
    let key = json!({ "api_key": "k", "api_secret": "s", "server_api_key": "k" });
    let rows: Vec<(&str, Value, &'static str, Value, &str)> = vec![
        (
            "fast2sms",
            json!({}),
            "/dev/wallet",
            json!({ "return": false, "message": ["Invalid", "key."] }),
            "Fast2SMS: Invalid key.",
        ),
        (
            "fast2sms",
            json!({}),
            "/dev/wallet",
            json!({ "return": false }),
            "Fast2SMS did not accept it and gave no reason.",
        ),
        (
            "sendgrid",
            json!({}),
            "/v3/scopes",
            json!({ "scopes": ["alerts.read"] }),
            "The API key works but lacks the Mail Send permission.",
        ),
        (
            "google-maps",
            json!({}),
            "/maps/api/geocode/json",
            json!({ "status": "REQUEST_DENIED", "error_message": "Not activated" }),
            "REQUEST_DENIED: Not activated",
        ),
        (
            "google-maps",
            json!({}),
            "/maps/api/geocode/json",
            json!({}),
            "Unexpected answer from Google.",
        ),
        (
            "leaflet",
            json!({}),
            "/search",
            json!([]),
            "The geocoder returned nothing.",
        ),
        (
            "cloudinary",
            json!({ "cloud_name": "a" }),
            "/v1_1/a/ping",
            json!({ "status": "down" }),
            "Cloudinary answered {\"status\":\"down\"}.",
        ),
        (
            "google-analytics",
            json!({ "measurement_id": "G-ABC1" }),
            "/debug/mp/collect",
            json!({ "validationMessages": [{ "description": "Bad event" }] }),
            "Google Analytics: Bad event",
        ),
        (
            "mixpanel",
            json!({ "project_id": "9" }),
            "/api/app/me",
            json!({ "results": { "projects": { "8": {} } } }),
            "Mixpanel: the service account cannot see project 9. Add it to the project, or check the data residency.",
        ),
        (
            "openai",
            json!({ "model": "gpt-x" }),
            "/v1/models",
            json!({ "data": [{ "id": "gpt-a" }, { "id": "gpt-b" }] }),
            "The key works, but it cannot use the model gpt-x. Some it can: gpt-a, gpt-b.",
        ),
    ];
    for (id, config, path, answer, says) in rows {
        let (said, _) = probe(id, config, key.clone(), path, ok(answer)).await;
        assert_eq!(said.expect_err(id), says, "{id}");
    }
    let off = ok(json!({ "api_key_disabled": true }));
    let (said, _) = probe("xai", json!({}), key, "/v1/api-key", off).await;
    assert!(said.unwrap_err().ends_with("blocked or disabled."));
    let no = ok(json!({ "ok": false, "description": "Unauthorized" }));
    let bot = json!({ "bot_token": "1:a" });
    let (said, _) = probe("telegram", json!({}), bot, "/bot1:a/getMe", no).await;
    assert_eq!(said.unwrap_err(), "Telegram: Unauthorized");
}

#[tokio::test]
async fn refusals_come_with_advice_where_there_is_some() {
    let no = |status: u16| (status, json!({ "message": "no" }), vec![]);
    let send = "/api/v1/send";
    let search = "/search/geocode/v6/forward";
    let insights = "/export-data/api/v1/project-live-insights";
    for (id, path, status, says) in [
        ("mailflare", send, 401, "\"send\" scope"),
        ("mailflare", send, 500, "Mailflare answered 500."),
        ("resend", "/domains", 403, "refused the API key (403)"),
        ("mapbox", search, 401, "invalid token"),
        ("mapbox", search, 403, "URL restrictions"),
        ("mapbox", search, 500, "Mapbox answered 500."),
        ("here", "/v1/geocode", 403, "allowed domains"),
        ("here", "/v1/geocode", 500, "HERE: 500 no"),
        ("godaddy", "/v1/domains", 403, "at least one domain"),
        ("digitalocean", "/v2/domains", 403, "domain read scope"),
        ("clarity", insights, 429, "are used up"),
        ("bunny-storage", "/m/", 401, "wrong region"),
    ] {
        let config = json!({ "storage_zone": "m" });
        let (said, _) = probe(id, config, json!({}), path, no(status)).await;
        let why = said.expect_err(id);
        assert!(why.contains(says), "{id} {status}: {why}");
    }
    for (id, path, status) in [
        ("mailflare", send, 422),
        ("mapbox", search, 200),
        ("resend", "/domains", 200),
    ] {
        let (said, _) = probe(id, json!({}), json!({}), path, no(status)).await;
        assert!(said.is_ok(), "{id}: {said:?}");
    }
}

#[tokio::test]
async fn some_keys_are_checked_without_a_call() {
    let account = |v: Value| json!({ "service_account_json": v.to_string() });
    let damaged = json!({ "type": "service_account", "client_email": "a@b", "private_key": "x" });
    let rows: Vec<(&str, Value, Value, Result<&str, &str>)> = vec![
        ("aisensy", json!({}), json!({}), Ok("has no test call")),
        ("google-maps", json!({}), json!({}), Ok("map preview")),
        (
            "google-analytics",
            json!({ "measurement_id": "UA-1" }),
            json!({}),
            Err("G-XXXXXXXXXX"),
        ),
        (
            "google-play",
            json!({}),
            json!({ "service_account_json": "{" }),
            Err("whole service account"),
        ),
        (
            "google-play",
            json!({}),
            account(json!({ "type": "user" })),
            Err("not a service account key"),
        ),
        (
            "google-play",
            json!({}),
            account(damaged),
            Err("private key is damaged"),
        ),
        (
            "app-store-connect",
            json!({}),
            json!({ "private_key": "zz" }),
            Err(".p8"),
        ),
        (
            "smtp",
            json!({ "host": "mail.example.com", "port": "x" }),
            json!({}),
            Err("Port must be a number"),
        ),
    ];
    for (id, config, secrets, says) in rows {
        let (said, seen, _) = tested(id, config, secrets, vec![]).await;
        assert!(seen.is_empty(), "{id}: {seen:?}");
        let fits = match says {
            Ok(part) => said.as_ref().is_ok_and(|s| s.contains(part)),
            Err(part) => said.as_ref().is_err_and(|s| s.contains(part)),
        };
        assert!(fits, "{id}: {said:?}");
    }
}

/// The public example key of jwt.io; it opens nothing.
pub const P8: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgevZzL1gdAFr88hb2\
OF/2NxApJCzGCEDdfSp6VQO30hyhRANCAAQRWz+jn65BtOMvdyHKcvjBeBSDZH2r\
1RTwjmYSi9R/zpBnuQ4EiMnCqfMPWiZqB4QdbAd0E7oH50VpuZ1P087G";

/// The middle part of a signed token.
fn claims(auth: &str) -> Value {
    use base64::Engine;
    let part = auth.split('.').nth(1).unwrap();
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(part)
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn apple_gets_a_short_lived_token_of_the_team_or_the_person() {
    let path = "/v1/apps";
    let key = json!({ "private_key": P8 });
    let team = json!({ "issuer_id": "iss-1", "key_id": "K1" });
    let three = json!({ "data": [{ "attributes": { "name": "Cafe" } }], "meta": { "paging": { "total": 3 } } });
    let (said, seen) = probe("app-store-connect", team, key.clone(), path, ok(three)).await;
    assert_eq!(said.unwrap(), "The key works: 3 apps, Cafe among them.");
    let c = claims(&seen.auth);
    assert_eq!(
        (&c["iss"], &c["aud"]),
        (&json!("iss-1"), &json!("appstoreconnect-v1"))
    );
    assert_eq!(c["exp"].as_u64().unwrap() - c["iat"].as_u64().unwrap(), 600);
    let person = json!({ "key_id": "K1" });
    let none = ok(json!({ "data": [] }));
    let (said, seen) = probe("app-store-connect", person, key, path, none).await;
    assert_eq!(said.unwrap(), "The key works; the team has no apps yet.");
    let c = claims(&seen.auth);
    assert_eq!(c["sub"], "user");
    assert!(c.get("iss").is_none());
}

#[tokio::test]
async fn expo_names_the_account_and_notices_a_wrong_one() {
    let me = json!({ "data": { "meActor": { "__typename": "User", "id": "u1", "displayName": "Asha",
        "accounts": [{ "name": "acme" }] } } });
    let key = json!({ "access_token": "et" });
    for (account, answer, says) in [
        ("acme", me.clone(), Ok("Signed in as Asha (user).")),
        (
            "other",
            me,
            Err("The token works but cannot reach the account other (it reaches acme)."),
        ),
        (
            "",
            json!({ "data": { "meActor": null } }),
            Err("Expo did not accept the access token."),
        ),
    ] {
        let config = json!({ "account": account });
        let (said, seen) = probe("expo", config, key.clone(), "/graphql", ok(answer)).await;
        assert_eq!(said.as_deref().map_err(String::as_str), says);
        assert_eq!(seen.auth, "Bearer et");
    }
}

#[tokio::test]
async fn github_checks_the_owner_it_works_in() {
    let user = ("/user", ok(json!({ "id": 7, "login": "octo" })));
    let owner = ok(json!({ "login": "acme", "public_repos": 4 }));
    let config = json!({ "owner": "acme" });
    let key = json!({ "token": "t" });
    let replies = vec![user.clone(), ("/users/acme", owner)];
    let (said, _, c) = tested("github", config.clone(), key.clone(), replies).await;
    assert_eq!(
        said.unwrap(),
        "Signed in as octo; working in acme (4 public repositories)."
    );
    assert_eq!(
        (c.account("id"), c.account("name")),
        ("7".into(), "octo".into())
    );
    let (said, _, _) = tested("github", config, key, vec![user]).await;
    assert!(said.unwrap_err().starts_with("GitHub: acme: 404"));
}

#[tokio::test]
async fn cloudflare_needs_an_active_token_that_sees_zones() {
    let verify = "/client/v4/user/tokens/verify";
    let list = "/client/v4/zones";
    let good = ok(json!({ "success": true, "result": { "id": "t1", "status": "active" } }));
    let zones = ok(
        json!({ "result": [{ "name": "a.com", "account": { "name": "Acme" } }], "result_info": { "total_count": 9 } }),
    );
    let key = json!({ "api_token": "ct" });
    let ask = |config: Value, replies| tested("cloudflare", config, key.clone(), replies);
    let both = vec![(verify, good.clone()), (list, zones.clone())];
    let (said, seen, c) = ask(json!({}), both).await;
    assert_eq!(said.unwrap(), "The token is active: 9 zones (a.com).");
    assert!(seen.iter().all(|s| s.auth == "Bearer ct"));
    assert_eq!(
        (c.account("id"), c.account("name")),
        ("t1".into(), "Acme".into())
    );
    // A token of an account is checked at that account, and lists only its zones.
    let at_account = "/client/v4/accounts/acc/tokens/verify";
    let both = vec![(at_account, good.clone()), (list, zones)];
    let (said, seen, _) = ask(json!({ "account_id": "acc" }), both).await;
    assert!(said.is_ok());
    assert!(
        seen[1].query.contains("account.id=acc"),
        "{}",
        seen[1].query
    );
    for (status, says) in [("expired", "is expired"), ("", "is not valid")] {
        let no = ok(json!({ "success": true, "result": { "status": status } }));
        let (said, _, _) = ask(json!({}), vec![(verify, no)]).await;
        assert!(said.unwrap_err().contains(says));
    }
    let (said, _, _) = ask(json!({}), vec![(verify, good)]).await;
    assert!(said.unwrap_err().contains("Zone: Read and DNS: Edit"));
}

/// Postal has no ping: a key that works fails on the message, not on the key.
#[tokio::test]
async fn postal_proves_its_key_by_the_way_it_fails() {
    let error = |code: &str| {
        ok(json!({ "status": "error", "data": { "code": code, "message": "Said so" } }))
    };
    let ask = |reply: Reply| {
        let config = json!({ "base_url": "https://postal.example.com/" });
        let key = json!({ "api_key": "pk" });
        probe("postal", config, key, "/api/v1/messages/message", reply)
    };
    let (said, seen) = ask(error("MessageNotFound")).await;
    assert_eq!(said.unwrap(), "The server API key works.");
    assert_eq!(seen.header("x-server-api-key"), "pk");
    let (said, _) = ask(error("InvalidServerAPIKey")).await;
    assert_eq!(
        said.unwrap_err(),
        "Postal refused the server API key: Said so"
    );
    let (said, _) = ask(ok(json!({ "status": "success", "data": {} }))).await;
    assert!(said.is_ok());
}

/* -------------------------------- uploads -------------------------------- */

async fn put(
    mut c: Conn,
    path: &'static str,
    reply: Reply,
) -> (Result<storage::Uploaded, String>, Seen) {
    let (ctx, seen) = mock(vec![(path, reply)]).await;
    let file = "/menus/Summer menu.pdf";
    let done = storage::upload(&ctx, &mut c, file, "application/pdf", b"PDF".to_vec()).await;
    let seen = seen.lock().unwrap()[0].clone();
    assert_eq!(seen.path, path);
    (done, seen)
}

fn forbidden() -> Reply {
    (403, json!({ "message": "Nope" }), vec![])
}

#[tokio::test]
async fn bunny_gets_the_file_with_its_checksum() {
    let bunny = || {
        let config = json!({ "storage_zone": "media", "public_url": "https://cdn.example.com/" });
        conn("bunny-storage", config, json!({ "password": "p" }))
    };
    let path = "/media/menus/Summer%20menu.pdf";
    let (done, seen) = put(bunny(), path, (201, json!({}), vec![])).await;
    assert_eq!(
        done.unwrap().url,
        "https://cdn.example.com/menus/Summer%20menu.pdf"
    );
    assert_eq!((seen.method.as_str(), seen.body.as_str()), ("PUT", "PDF"));
    let sum = seen.header("checksum");
    assert!(sum.len() == 64 && sum == sum.to_uppercase(), "{sum}");
    let (done, _) = put(bunny(), path, forbidden()).await;
    assert_eq!(done.unwrap_err(), "Bunny: 403 {\"message\":\"Nope\"}");
}

#[tokio::test]
async fn image_hosts_get_a_form_with_the_folder() {
    let imagekit = || conn("imagekit", json!({}), json!({ "private_key": "pk" }));
    let path = "/api/v1/files/upload";
    let kept = json!({ "url": "https://ik.example/a.pdf", "filePath": "/menus/a.pdf" });
    let (done, seen) = put(imagekit(), path, ok(kept)).await;
    let done = done.unwrap();
    assert_eq!(
        (done.url.as_str(), done.path.as_str()),
        ("https://ik.example/a.pdf", "/menus/a.pdf")
    );
    assert!(
        seen.header("content-type")
            .starts_with("multipart/form-data; boundary=")
    );
    for part in [
        "name=\"folder\"\r\n\r\n/menus\r\n",
        "filename=\"Summer menu.pdf\"\r\nContent-Type: application/pdf\r\n\r\nPDF",
    ] {
        assert!(seen.body.contains(part), "{}", seen.body);
    }
    let (done, _) = put(imagekit(), path, forbidden()).await;
    assert_eq!(done.unwrap_err(), "ImageKit: 403 Nope");

    let cloud = || {
        let config = json!({ "cloud_name": "acme", "api_key": "1" });
        conn("cloudinary", config, json!({ "api_secret": "s" }))
    };
    let path = "/v1_1/acme/auto/upload";
    let kept = json!({ "secure_url": "https://res.example/x.pdf", "public_id": "menus/x" });
    let (done, seen) = put(cloud(), path, ok(kept)).await;
    assert_eq!(done.unwrap().path, "menus/x");
    assert_eq!(seen.auth, basic("1", "s"));
    assert!(seen.body.contains("name=\"folder\"\r\n\r\nmenus\r\n"));
    let (done, _) = put(cloud(), path, forbidden()).await;
    assert_eq!(done.unwrap_err(), "Cloudinary: 403 Nope");
}

#[tokio::test]
async fn a_bucket_gets_a_signed_request() {
    let s3 = |public: &str| {
        let config = json!({ "region": "ap-south-1", "bucket": "files", "access_key_id": "AK", "public_url": public });
        conn("s3", config, json!({ "secret_access_key": "sk" }))
    };
    let path = "/files/menus/Summer%20menu.pdf";
    let (done, seen) = put(s3(""), path, ok(Value::Null)).await;
    assert_eq!(
        done.unwrap().url,
        "https://s3.ap-south-1.amazonaws.com/files/menus/Summer%20menu.pdf"
    );
    for part in [
        "AWS4-HMAC-SHA256 Credential=AK/",
        "/ap-south-1/s3/aws4_request, SignedHeaders=content-type;host;x-amz-content-sha256;x-amz-date, Signature=",
    ] {
        assert!(seen.auth.contains(part), "{}", seen.auth);
    }
    for (said, reads) in [
        (
            "<Error><Code>AccessDenied</Code><Message>Access Denied</Message></Error>",
            "S3: 403 AccessDenied: Access Denied",
        ),
        ("<Error><Code>Slow</Code></Error>", "S3: 403 Slow"),
        ("gone", "S3: 403 gone"),
    ] {
        let (done, _) = put(s3(""), path, text(403, said, "application/xml")).await;
        assert_eq!(done.unwrap_err(), reads);
    }
    let (done, _) = put(s3("https://cdn.example.com"), path, ok(Value::Null)).await;
    assert!(
        done.unwrap()
            .url
            .starts_with("https://cdn.example.com/menus/")
    );
    let mut wrong = s3("");
    wrong.config.insert("endpoint".into(), json!("not a url"));
    let (ctx, seen) = mock(vec![]).await;
    let why = storage::test(&ctx, &mut wrong).await.unwrap_err();
    assert_eq!(why, "The endpoint is not a URL.");
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn only_storage_takes_files() {
    let (ctx, seen) = mock(vec![]).await;
    let mut c = conn("slack", json!({}), json!({}));
    let done = storage::upload(&ctx, &mut c, "a.txt", "text/plain", vec![1]).await;
    assert!(done.is_err());
    assert!(storage::test(&ctx, &mut c).await.is_err());
    assert!(seen.lock().unwrap().is_empty());
}

/* ---------------------------------- maps ---------------------------------- */

/// What the browser is told to draw a map with, and that nothing secret is in it.
#[test]
fn maps_tell_the_browser_only_what_it_needs() {
    let shown = |id: &str, config: Value, secrets: Value| {
        adapters::browser_config(&conn(id, config, secrets))
    };
    let google = shown(
        "google-maps",
        json!({ "browser_api_key": "bk", "map_id": "m1" }),
        json!({ "server_api_key": "secret" }),
    );
    assert_eq!(
        google,
        Some(json!({ "kind": "google", "key": "bk", "mapId": "m1" }))
    );
    let leaflet = shown("leaflet", json!({}), json!({})).unwrap();
    assert_eq!(
        leaflet["tileUrl"],
        "https://tile.openstreetmap.org/{z}/{x}/{y}.png"
    );
    let mapbox = shown("mapbox", json!({ "public_token": "pk" }), json!({})).unwrap();
    assert_eq!(
        (&mapbox["token"], &mapbox["style"]),
        (&json!("pk"), &json!("mapbox/streets-v12"))
    );
    let here = shown("here", json!({ "api_key": "hk" }), json!({})).unwrap();
    let tiles = here["tileUrl"].as_str().unwrap();
    assert!(tiles.contains("style=explore.day&apiKey=hk"), "{tiles}");
    assert!(shown("slack", json!({}), json!({})).is_none());
}
