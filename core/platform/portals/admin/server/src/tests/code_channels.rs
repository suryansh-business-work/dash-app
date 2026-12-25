//! Where a member's sign-in codes go: only they choose, a number must be proven first, and one way always stays on.

use super::*;
use mongodb::bson::doc;

const ME: &str = "/members/member@acme.com";

impl World {
    async fn ways(&self, who: &str) -> (StatusCode, Value) {
        let path = format!("{ME}/code-channels");
        self.call(who, Method::GET, &path, None).await
    }

    async fn way(&self, channel: &str, enabled: bool) -> (StatusCode, Value) {
        let path = format!("{ME}/code-channels");
        let body = json!({ "channel": channel, "enabled": enabled });
        self.call(&self.member, Method::PUT, &path, Some(body))
            .await
    }

    async fn prove(&self, channel: &str) -> (StatusCode, Value) {
        let path = format!("{ME}/code-channels/verify");
        let body = json!({ "channel": channel });
        self.call(&self.member, Method::POST, &path, Some(body))
            .await
    }

    async fn numbers(&self, values: Value) {
        let path = format!("{ME}/profile");
        let (s, v) = self
            .call(
                &self.member,
                Method::PUT,
                &path,
                Some(json!({ "values": values })),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }

    /// Communications says how the last proof of this channel stands.
    async fn code_says(&self, channel: &str, values: Value) {
        let asked = self.h.records.coll("_contact_proofs");
        let row = asked
            .find_one(doc! { "who": "member@acme.com", "channel": channel })
            .sort(doc! { "at": -1 })
            .await
            .unwrap()
            .unwrap();
        self.code_is(row.get_str("_id").unwrap(), values).await;
    }
}

fn of<'a>(v: &'a Value, channel: &str) -> &'a Value {
    v["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["channel"] == channel)
        .unwrap_or_else(|| panic!("no {channel}: {v}"))
}

#[tokio::test]
async fn a_new_member_gets_codes_by_email_and_nothing_else_until_a_number_is_proven() {
    let w = world_with(true).await;
    let (s, v) = w.ways(&w.member).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let email = of(&v, "email");
    assert_eq!(
        (&email["on"], &email["canToggle"], &email["address"]),
        (&json!(true), &json!(false), &json!("member@acme.com"))
    );
    assert!(email["note"].as_str().unwrap().contains("only way"));
    let whatsapp = of(&v, "whatsapp");
    assert_eq!(
        (
            &whatsapp["on"],
            &whatsapp["canToggle"],
            &whatsapp["canVerify"]
        ),
        (&json!(false), &json!(false), &json!(false))
    );
    assert!(
        whatsapp["note"]
            .as_str()
            .unwrap()
            .starts_with("Add your WhatsApp or phone number")
    );
    assert!(
        of(&v, "sms")["note"]
            .as_str()
            .unwrap()
            .starts_with("Add your phone number")
    );
    assert_eq!(v["check"], Value::Null);

    // Nobody else reads or changes it, not even an owner.
    for who in [&w.owner, &w.admin] {
        assert_eq!(w.ways(who).await.0, StatusCode::FORBIDDEN);
    }
    let path = format!("{ME}/code-channels");
    let body = json!({ "channel": "sms", "enabled": true });
    let (s, _) = w.call(&w.owner, Method::PUT, &path, Some(body)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    for (channel, field) in [("fax", "channel"), ("email", "channel")] {
        let (s, v) = w.prove(channel).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{channel}");
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let (s, v) = w.prove("sms").await;
    assert_eq!(
        (
            s,
            v["fields"]["channel"]
                .as_str()
                .unwrap()
                .starts_with("Add your phone")
        ),
        (StatusCode::UNPROCESSABLE_ENTITY, true)
    );
    let (s, v) = w.way("whatsapp", true).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["fields"]["channel"].as_str().unwrap().contains("Confirm"));
    assert_eq!(w.way("fax", true).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, v) = w.way("email", false).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the last way stays: {v}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_proven_number_carries_codes_and_a_changed_number_does_not() {
    let w = world_with(true).await;
    w.numbers(json!({ "phone": "+91 98765 43210", "whatsapp": "+91 98765 00000" }))
        .await;
    let (_, v) = w.ways(&w.member).await;
    let whatsapp = of(&v, "whatsapp");
    assert_eq!(
        (
            &whatsapp["address"],
            &whatsapp["canVerify"],
            &whatsapp["canToggle"]
        ),
        (&json!("•••• 0000"), &json!(true), &json!(false))
    );
    assert_eq!(
        of(&v, "sms")["note"],
        "Confirm that this number is yours to use it."
    );

    let (s, v) = w.prove("whatsapp").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["check"]["status"], "asked");
    let asked = w.h.told("admin.otp-requests.created").await;
    assert_eq!(
        (&asked[0]["identifier"], &asked[0]["channel"]),
        (&json!("+919876500000"), &json!("whatsapp"))
    );
    assert_eq!(
        w.prove("whatsapp").await.0,
        StatusCode::CONFLICT,
        "one code a minute"
    );
    w.code_says(
        "whatsapp",
        json!({ "status": "sent", "page": "https://integrations.test/s/x" }),
    )
    .await;
    let (_, v) = w.ways(&w.member).await;
    assert_eq!(
        (&v["check"]["status"], &v["check"]["page"]),
        (&json!("sent"), &json!("https://integrations.test/s/x"))
    );
    assert_eq!(
        of(&v, "whatsapp")["on"],
        false,
        "not before the code is typed"
    );

    w.code_says("whatsapp", json!({ "status": "verified" }))
        .await;
    let (_, v) = w.ways(&w.member).await;
    let whatsapp = of(&v, "whatsapp");
    assert_eq!(
        (
            &whatsapp["on"],
            &whatsapp["usable"],
            &whatsapp["canToggle"],
            &whatsapp["canVerify"]
        ),
        (&json!(true), &json!(true), &json!(true), &json!(false))
    );
    assert_eq!(of(&v, "email")["canToggle"], true, "two ways are on");
    let said = w.h.told("admin.code-channels.snapshot").await;
    assert_eq!(
        said.last().unwrap(),
        &json!({ "email": "member@acme.com", "channels": ["email", "whatsapp"] })
    );

    // Email off is fine now; the last way is not.
    let (s, v) = w.way("email", false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (
            of(&v, "email")["on"].clone(),
            of(&v, "whatsapp")["canToggle"].clone()
        ),
        (json!(false), json!(false))
    );
    assert!(
        of(&v, "whatsapp")["note"]
            .as_str()
            .unwrap()
            .contains("only way")
    );
    let (s, v) = w.way("whatsapp", false).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert_eq!(
        w.h.told("admin.code-channels.snapshot")
            .await
            .last()
            .unwrap()["channels"],
        json!(["whatsapp"])
    );

    // The number changes: it is not the one that was proven, and the email takes over.
    w.numbers(json!({ "whatsapp": "+91 98765 11111" })).await;
    let (_, v) = w.ways(&w.member).await;
    assert_eq!(
        (
            &of(&v, "whatsapp")["on"],
            &of(&v, "whatsapp")["usable"],
            &of(&v, "email")["on"]
        ),
        (&json!(false), &json!(false), &json!(true))
    );
    assert_eq!(
        w.h.told("admin.code-channels.snapshot")
            .await
            .last()
            .unwrap()["channels"],
        json!(["email"])
    );
    // The same number again is the proven one.
    w.numbers(json!({ "whatsapp": "098765 00000" })).await;
    let (_, v) = w.ways(&w.member).await;
    assert_eq!(of(&v, "whatsapp")["on"], true);

    // SMS goes to the phone number and is proven the same way.
    let (s, _) = w.prove("sms").await;
    assert_eq!(s, StatusCode::OK);
    w.code_says("sms", json!({ "status": "failed", "error": "No carrier" }))
        .await;
    let (_, v) = w.ways(&w.member).await;
    assert_eq!(
        (&v["check"]["status"], &v["check"]["error"]),
        (&json!("failed"), &json!("No carrier"))
    );
    assert_eq!(of(&v, "sms")["on"], false);
    w.h.drop().await;
}

#[tokio::test]
async fn a_number_nobody_can_send_to_is_refused_and_a_server_without_events_says_so() {
    let w = world().await;
    w.numbers(json!({ "phone": "1234567" })).await;
    let (s, v) = w.prove("sms").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(
        v["fields"]["channel"]
            .as_str()
            .unwrap()
            .contains("country code")
    );
    w.numbers(json!({ "phone": "+91 98765 43210" })).await;
    let (s, _) = w.prove("sms").await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    w.h.drop().await;
}

#[tokio::test]
async fn the_tools_work_for_the_caller_only() {
    let w = world_with(true).await;
    w.numbers(json!({ "phone": "+91 98765 43210" })).await;
    w.opens_mcp().await;
    let mut mcp = w.h.mcp_as(ORG, "member@acme.com", true).await;
    let v = mcp.call("get_code_channels", json!({})).await.unwrap();
    assert_eq!(of(&v, "email")["on"], true);
    let v = mcp
        .call(
            "verify_code_channel",
            json!({ "channel": "sms", "reason": "Use SMS" }),
        )
        .await
        .unwrap();
    assert_eq!(v["check"]["status"], "asked");
    w.code_says("sms", json!({ "status": "verified" })).await;
    let v = mcp
        .call(
            "set_code_channel",
            json!({ "channel": "email", "enabled": false, "reason": "SMS is enough" }),
        )
        .await
        .unwrap();
    assert_eq!(
        (&of(&v, "email")["on"], &of(&v, "sms")["on"]),
        (&json!(false), &json!(true))
    );
    let failed = mcp
        .call(
            "set_code_channel",
            json!({ "channel": "sms", "enabled": false, "reason": "x" }),
        )
        .await;
    assert!(failed.is_err(), "the last way stays");
    w.h.drop().await;
}
