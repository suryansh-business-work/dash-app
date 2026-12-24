//! A new person before they have an account: is this email or number free, a code by WhatsApp to prove the number, or
//! Truecaller, and the one token they end with. No test here knows a code: Communications and Integrations keep them.

use super::*;
use crate::signup::LINE;
use portal_engine::asks::serve;
use portal_engine::mcp_access::hash;

impl World {
    async fn open_signup(&self, truecaller: bool) {
        let values = json!({ "name": "App settings", "key": "default", "openSignup": true, "truecallerSignup": truecaller });
        self.seed("app-settings", "owner@acme.com", values).await;
    }

    async fn check(&self, kind: &str, value: &str) -> (StatusCode, Value) {
        let value = value
            .replace('+', "%2B")
            .replace('@', "%40")
            .replace(' ', "%20");
        let q = format!("acme/signup/available?kind={kind}&value={value}");
        self.public(Method::GET, &q, None).await
    }

    async fn new_person(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.public(Method::POST, &format!("acme/signup/{path}"), Some(body))
            .await
    }

    /// The member writes a number in their own details.
    async fn member_has(&self, field: &str, number: &str) {
        let own = json!({ "values": { "name": "Asha", field: number } });
        let path = "/members/member@acme.com/profile";
        let (s, v) = self.call(&self.member, Method::PUT, path, Some(own)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }

    /// What Communications says about a code that Admin asked for.
    pub async fn code_is(&self, request: &str, values: Value) {
        let data = json!({ "id": "log1", "title": "Code", "values": values, "changed": [],
            "source": format!("admin.otp-requests:{request}") });
        let ev = Envelope::new(
            "communications.otp-logs.updated",
            "communications",
            ORG,
            "communications@events",
            1,
            data,
        );
        self.h.send(ev).await;
    }
}

#[tokio::test]
async fn sign_up_is_closed_until_an_organization_opens_it() {
    let w = world().await;
    let (s, v) = w.public(Method::GET, "acme/signup", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["org"], &v["open"], &v["whatsapp"], &v["truecaller"]),
        (&json!("Acme"), &json!(false), &json!(false), &json!(false))
    );
    let q = "acme/signup/available?kind=email&value=new%40x.test";
    assert_eq!(
        w.public(Method::GET, q, None).await.0,
        StatusCode::NOT_FOUND
    );
    let (s, _) = w
        .new_person("code", json!({ "phone": "+919999911111" }))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w
        .new_person("truecaller", json!({ "platform": "web" }))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w.public(Method::GET, "nowhere/signup", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "an unknown organization");
    w.open_signup(false).await;
    let (_, v) = w.public(Method::GET, "acme/signup", None).await;
    assert_eq!(
        (&v["open"], &v["whatsapp"], &v["truecaller"]),
        (&json!(true), &json!(true), &json!(false))
    );
    let (s, _) = w
        .new_person("truecaller", json!({ "platform": "web" }))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "Truecaller has its own switch");
    w.h.drop().await;
}

#[tokio::test]
async fn the_check_says_free_or_not_and_nothing_about_who() {
    let w = world().await;
    w.open_signup(false).await;
    w.member_has("phone", "+91 98765 43210").await;
    for (kind, value, free) in [
        ("email", "new@x.test", true),
        ("email", "Member@Acme.com", false),
        ("phone", "+91 11111 22222", true),
        ("phone", "09876543210", false),
        ("phone", "+44 98765 43210", false),
    ] {
        let (s, v) = w.check(kind, value).await;
        assert_eq!(s, StatusCode::OK, "{kind} {value}: {v}");
        assert_eq!(v, json!({ "available": free }), "{kind} {value}");
    }
    for (kind, value, field) in [
        ("email", "nope", "value"),
        ("phone", "12", "value"),
        ("phone", "call me", "value"),
        ("fax", "x", "kind"),
    ] {
        let (s, v) = w.check(kind, value).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{kind} {value}");
        assert!(v["fields"][field].is_string(), "{v}");
    }
    // Only a few a minute from one address.
    let mut stopped = false;
    for _ in 0..12 {
        stopped |= w.check("email", "new@x.test").await.0 == StatusCode::TOO_MANY_REQUESTS;
    }
    assert!(stopped, "the check is limited");
    w.h.drop().await;
}

#[tokio::test]
async fn a_code_by_whatsapp_proves_a_number_and_gives_one_token() {
    let w = world_with(true).await;
    w.open_signup(false).await;
    w.member_has("whatsapp", "+91 98765 43210").await;

    for (body, field) in [(json!({}), "phone"), (json!({ "phone": "12" }), "phone")] {
        let (s, v) = w.new_person("code", body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let (s, v) = w
        .new_person("code", json!({ "phone": "98765 43210" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "taken: {v}");
    assert!(v["fields"]["phone"].as_str().unwrap().contains("Sign in"));
    let (s, _) = w
        .new_person(
            "code",
            json!({ "phone": "+919999911111", "website": "robot" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "a robot is told nothing");
    assert!(w.h.told("admin.otp-requests.created").await.is_empty());

    let (s, v) = w
        .new_person("code", json!({ "phone": "+91 99999-11111" }))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (request, secret) = (
        v["request"].as_str().unwrap().to_owned(),
        v["secret"].as_str().unwrap().to_owned(),
    );
    let asked = w.h.told("admin.otp-requests.created").await;
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (&asked[0]["identifier"], &asked[0]["channel"]),
        (&json!("+919999911111"), &json!("whatsapp"))
    );
    assert!(
        !asked[0].to_string().contains(&secret),
        "the secret stays with the person"
    );
    let (s, _) = w
        .new_person("code", json!({ "phone": "+919999911111" }))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "one code a minute");

    let held = json!({ "request": request, "secret": secret });
    let (_, v) = w.new_person("status", held.clone()).await;
    assert_eq!(v["status"], "asked");
    let wrong = json!({ "request": request, "secret": "guess" });
    assert_eq!(
        w.new_person("status", wrong.clone()).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(w.new_person("claim", wrong).await.0, StatusCode::NOT_FOUND);
    let (s, _) = w.new_person("claim", held.clone()).await;
    assert_eq!(s, StatusCode::CONFLICT, "not proven yet");

    w.code_is(
        &request,
        json!({ "status": "sent", "page": "https://integrations.test/s/abc" }),
    )
    .await;
    let (_, v) = w.new_person("status", held.clone()).await;
    assert_eq!(
        (&v["status"], &v["page"]),
        (&json!("sent"), &json!("https://integrations.test/s/abc"))
    );
    w.code_is(&request, json!({ "status": "verified" })).await;
    // A late report does not take the proof back.
    w.code_is(&request, json!({ "status": "sent" })).await;
    let (_, v) = w.new_person("status", held.clone()).await;
    assert_eq!(v["status"], "verified");
    assert!(v.get("page").is_none());

    let (s, v) = w.new_person("claim", held.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["phone"], &v["via"], &v["minutes"]),
        (&json!("+919999911111"), &json!("whatsapp"), &json!(15))
    );
    let token = v["token"].as_str().unwrap();
    let (s, _) = w.new_person("claim", held).await;
    assert_eq!(s, StatusCode::CONFLICT, "the token comes once");
    let told = w.h.told("admin.contact-proofs.created").await;
    assert_eq!(told.len(), 1);
    assert_eq!(told[0]["tokenHash"], json!(hash(token)));
    assert!(
        !told[0].to_string().contains(token),
        "only its hash is told"
    );
    assert_eq!(told[0]["phone"], "+919999911111");

    // Reports about codes that are not ours, or say nothing new, change nothing.
    w.code_is("nobody", json!({ "status": "verified" })).await;
    w.code_is(&request, json!({ "status": "queued" })).await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_code_that_failed_says_so() {
    let w = world_with(true).await;
    w.open_signup(false).await;
    let (_, v) = w
        .new_person("code", json!({ "phone": "+919999911111" }))
        .await;
    let held = json!({ "request": v["request"], "secret": v["secret"] });
    let request = v["request"].as_str().unwrap();
    w.code_is(
        request,
        json!({ "status": "failed", "error": "WhatsApp is not set up" }),
    )
    .await;
    let (_, v) = w.new_person("status", held.clone()).await;
    assert_eq!(
        (&v["status"], &v["error"]),
        (&json!("failed"), &json!("WhatsApp is not set up"))
    );
    w.code_is(request, json!({ "status": "expired" })).await;
    let (_, v) = w.new_person("status", held).await;
    assert_eq!(v["error"], "The code did not work. Ask for a new one.");
    w.h.drop().await;

    // A server that sends nothing says so.
    let w = world().await;
    w.open_signup(false).await;
    let (s, _) = w
        .new_person("code", json!({ "phone": "+919999911111" }))
        .await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    w.h.drop().await;
}

#[tokio::test]
async fn truecaller_proves_a_number_through_integrations() {
    let w = world_with(true).await;
    w.open_signup(true).await;
    w.member_has("phone", "+91 98765 43210").await;
    for (body, field) in [
        (json!({ "platform": "fax" }), "platform"),
        (
            json!({ "platform": "android", "authorizationCode": "c" }),
            "codeVerifier",
        ),
        (
            json!({ "platform": "ios", "payload": "p", "signature": "s" }),
            "signatureAlgorithm",
        ),
        (
            json!({ "platform": "web", "requestNonce": "n".repeat(8193) }),
            "requestNonce",
        ),
    ] {
        let (s, v) = w.new_person("truecaller", body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{field}");
        assert!(v["fields"][field].is_string(), "{v}");
    }

    let ios = json!({ "platform": "ios", "payload": "signed", "signature": "sig", "signatureAlgorithm": "SHA256withRSA" });
    let brain = |asked: &Value| match asked["args"]["platform"].as_str() {
        Some("android") => {
            Ok(json!({ "phone": "+91 88888 22222", "name": "Asha Rao", "email": "Asha@X.test" }))
        }
        Some("ios") => Ok(json!({ "phone": "+91 98765 43210" })),
        _ => Err("Truecaller does not know this request".to_owned()),
    };
    let work = async {
        let android =
            json!({ "platform": "android", "authorizationCode": "code", "codeVerifier": "ver" });
        let first = w.new_person("truecaller", android).await;
        let taken = w.new_person("truecaller", ios.clone()).await;
        let again = w.new_person("truecaller", ios.clone()).await;
        let web = w
            .new_person(
                "truecaller",
                json!({ "platform": "web", "requestNonce": "nonce-1" }),
            )
            .await;
        (first, taken, again, web)
    };
    let ((first, taken, again, web), asked) = serve(&LINE, &w.h, ORG, work, brain).await;

    assert_eq!(first.0, StatusCode::OK, "{}", first.1);
    assert_eq!(
        (
            &first.1["phone"],
            &first.1["via"],
            &first.1["name"],
            &first.1["email"]
        ),
        (
            &json!("+918888822222"),
            &json!("truecaller"),
            &json!("Asha Rao"),
            &json!("asha@x.test")
        )
    );
    let token = first.1["token"].as_str().unwrap();
    let told = w.h.told("admin.contact-proofs.created").await;
    assert_eq!(
        (told.len(), &told[0]["tokenHash"]),
        (1, &json!(hash(token)))
    );
    assert_eq!(
        taken.0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a number that has an account"
    );
    assert_eq!(
        again.0,
        StatusCode::CONFLICT,
        "a signed profile is used once"
    );
    assert_eq!(web.0, StatusCode::BAD_GATEWAY);
    assert_eq!(web.1["error"], "Truecaller does not know this request");
    // Integrations got what the app handed over, and nothing it did not.
    assert_eq!(asked[0]["kind"], "truecaller.verify");
    assert_eq!(
        asked[0]["args"],
        json!({ "platform": "android", "authorizationCode": "code", "codeVerifier": "ver" })
    );
    assert_eq!(asked.len(), 3, "the replay never reached Integrations");
    w.h.drop().await;

    // Truecaller sent a number that is no number.
    let w = world_with(true).await;
    w.open_signup(true).await;
    let work = w.new_person(
        "truecaller",
        json!({ "platform": "web", "requestNonce": "nonce-2" }),
    );
    let (out, _) = serve(&LINE, &w.h, ORG, work, |_| Ok(json!({ "phone": "soon" }))).await;
    assert_eq!(out.0, StatusCode::BAD_GATEWAY, "{}", out.1);
    w.h.drop().await;
}
