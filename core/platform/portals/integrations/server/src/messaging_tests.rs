//! What each provider is sent, and what is made of its answers: WhatsApp, SMS, calls, team chat, mail servers and
//! social posts.

use crate::adapters::{self, Options, Outbound};
use crate::http::{Ctx, may_retry, traced};
use crate::mock_tests::{
    Reply, Seen, answer, basic, conn, message, mock, mock_live, ok, sent_through, text,
};
use crate::providers::{Category, registry};
use crate::store::Conn;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const TO: &str = "98765 43210";

/// One message through a provider with one answer.
async fn one(
    mut c: Conn,
    out: &Outbound,
    path: &'static str,
    reply: Reply,
) -> (Result<String, String>, Seen) {
    let (sent, seen) = sent_through(&mut c, out, vec![(path, reply)]).await;
    assert_eq!(seen.len(), 1, "{}: {seen:?}", c.provider.id);
    assert_eq!(seen[0].path, path);
    (sent.map(|s| s.reference), seen[0].clone())
}

fn with(template: Option<&str>, params: &[&str], options: Options) -> Outbound {
    let mut out = message(TO, template, params);
    if let Outbound::Message { options: o, .. } = &mut out {
        **o = options;
    }
    out
}

fn form(seen: &Seen) -> Value {
    Value::Object(
        url::form_urlencoded::parse(seen.body.as_bytes())
            .map(|(k, v)| (k.into_owned(), json!(v)))
            .collect(),
    )
}

/* -------------------------------- WhatsApp -------------------------------- */

#[tokio::test]
async fn wati_sends_templates_and_texts() {
    let wati = |channel: &str| {
        conn(
            "wati",
            json!({ "api_host": "https://eu.wati.example/9/", "channel": channel }),
            json!({ "api_token": "tok" }),
        )
    };
    let templates = "/9/api/ext/v3/messageTemplates/send";
    let taken = ok(json!({ "recipients": [{ "local_message_id": "m-1" }] }));
    let out = with(Some("order"), &["Asha", "#42"], Options::default());
    let (sent, seen) = one(wati("main"), &out, templates, taken.clone()).await;
    assert_eq!(sent.unwrap(), "m-1");
    assert_eq!(seen.auth, "Bearer tok");
    assert_eq!(
        seen.json(),
        json!({ "template_name": "order", "broadcast_name": "dashapp-order", "channel": "main",
            "recipients": [{ "phone_number": "919876543210",
                "custom_params": [{ "name": "1", "value": "Asha" }, { "name": "2", "value": "#42" }] }] })
    );
    // Places with names keep them.
    let named = Options {
        named: vec![("name".into(), "Asha".into())],
        ..Options::default()
    };
    let (_, seen) = one(
        wati(""),
        &with(Some("order"), &["Asha"], named),
        templates,
        taken,
    )
    .await;
    let body = seen.json();
    assert_eq!(body["recipients"][0]["custom_params"][0]["name"], "name");
    assert!(body.get("channel").is_none());

    let no = json!({ "recipients": [{ "errors": [{ "message": "Template paused" }] }] });
    let (sent, _) = one(wati(""), &out, templates, ok(no)).await;
    assert_eq!(sent.unwrap_err(), "WATI: Template paused");

    let texts = "/9/api/ext/v3/conversations/messages/text";
    let plain = message(TO, None, &[]);
    let taken = ok(json!({ "message": { "whatsappMessageId": "wamid.2" } }));
    let (sent, seen) = one(wati(""), &plain, texts, taken).await;
    assert_eq!(sent.unwrap(), "wamid.2");
    assert_eq!(
        seen.json(),
        json!({ "target": "919876543210", "text": "Hi there" })
    );
    let no = ok(json!({ "result": false, "info": "Session closed" }));
    let (sent, _) = one(wati(""), &plain, texts, no).await;
    assert_eq!(sent.unwrap_err(), "WATI: Session closed");
}

#[tokio::test]
async fn gupshup_and_interakt_send_what_is_on_top_of_a_template() {
    let gupshup = || {
        conn(
            "gupshup",
            json!({ "app_name": "Acme", "app_id": "a1", "source_number": "911111111111" }),
            json!({ "api_key": "gk" }),
        )
    };
    let path = "/wa/api/v1/template/msg";
    let on_top = |url: &str| Options {
        media_url: Some(url.into()),
        language: "hi".into(),
        ..Options::default()
    };
    for (url, shown) in [
        (
            "https://x.example/menu.pdf?v=2",
            json!({ "type": "document", "document": { "link": "https://x.example/menu.pdf?v=2", "filename": "menu.pdf" } }),
        ),
        (
            "https://x.example/a.PNG",
            json!({ "type": "image", "image": { "link": "https://x.example/a.PNG" } }),
        ),
        (
            "https://x.example/a.mp3",
            json!({ "type": "document", "document": { "link": "https://x.example/a.mp3", "filename": "a.mp3" } }),
        ),
    ] {
        let out = with(Some("t-1"), &["Asha"], on_top(url));
        let taken = ok(json!({ "messageId": "g-1" }));
        let (sent, seen) = one(gupshup(), &out, path, taken).await;
        assert_eq!(sent.unwrap(), "g-1");
        assert_eq!(seen.header("apikey"), "gk");
        let f = form(&seen);
        let part = |k: &str| serde_json::from_str::<Value>(f[k].as_str().unwrap()).unwrap();
        assert_eq!(part("message"), shown);
        assert_eq!(part("template"), json!({ "id": "t-1", "params": ["Asha"] }));
        assert_eq!(
            (&f["source"], &f["destination"], &f["src.name"]),
            (
                &json!("911111111111"),
                &json!("919876543210"),
                &json!("Acme")
            )
        );
    }
    let plain = message(TO, None, &[]);
    let taken = ok(json!({ "messageId": "g-2" }));
    let (_, seen) = one(gupshup(), &plain, "/wa/api/v1/msg", taken).await;
    assert!(
        form(&seen)["message"]
            .as_str()
            .unwrap()
            .contains("Hi there")
    );

    let interakt = || conn("interakt", json!({}), json!({ "api_key": "ik" }));
    let path = "/v1/public/message/";
    let out = with(Some("t-1"), &["Asha"], on_top("https://x.example/menu.pdf"));
    let taken = ok(json!({ "result": true, "id": "i-1" }));
    let (sent, seen) = one(interakt(), &out, path, taken).await;
    assert_eq!(sent.unwrap(), "i-1");
    assert_eq!(seen.auth, "Basic ik");
    assert_eq!(
        seen.json(),
        json!({ "countryCode": "+91", "phoneNumber": "9876543210", "type": "Template",
            "template": { "name": "t-1", "languageCode": "hi", "bodyValues": ["Asha"],
                "headerValues": ["https://x.example/menu.pdf"], "fileName": "menu.pdf" } })
    );
    let no = ok(json!({ "result": false, "message": "Template not approved" }));
    let (sent, _) = one(interakt(), &out, path, no).await;
    assert_eq!(sent.unwrap_err(), "Interakt: Template not approved");
    // It sends templates only, and to Indian numbers only: nothing is asked for anything else.
    for out in [
        message(TO, None, &[]),
        message("+44 7700 900000", Some("t"), &[]),
    ] {
        let (sent, seen) = sent_through(&mut interakt(), &out, vec![]).await;
        assert!(sent.is_err() && seen.is_empty());
    }
}

#[tokio::test]
async fn aisensy_sends_the_campaign_with_its_file() {
    let c = || {
        conn(
            "aisensy",
            json!({ "campaign_name": "welcome" }),
            json!({ "api_key": "ak" }),
        )
    };
    let path = "/campaign/t1/api/v2";
    let file = Options {
        media_url: Some("https://x.example/a.jpg".into()),
        ..Options::default()
    };
    let taken = ok(json!({ "success": "true", "submitted_message_id": "s-1" }));
    let (sent, seen) = one(c(), &with(Some("offer"), &["Asha"], file), path, taken).await;
    assert_eq!(sent.unwrap(), "s-1");
    assert_eq!(
        seen.json(),
        json!({ "apiKey": "ak", "campaignName": "offer", "destination": "+919876543210", "userName": "Customer",
            "templateParams": ["Asha"], "media": { "url": "https://x.example/a.jpg", "filename": "a.jpg" } })
    );
}

/* ----------------------------------- SMS ---------------------------------- */

#[tokio::test]
async fn each_sms_provider_gets_its_own_request() {
    let plain = message(TO, None, &[]);
    let path = "/api/v5/flow";
    let msg91 = || {
        conn(
            "msg91",
            json!({ "template_id": "t-9" }),
            json!({ "authkey": "mk" }),
        )
    };
    let out = message(TO, None, &["Asha", "otp=1234"]);
    let taken = ok(json!({ "type": "success", "message": "r-1" }));
    let (sent, seen) = one(msg91(), &out, path, taken).await;
    assert_eq!(sent.unwrap(), "r-1");
    assert_eq!(seen.header("authkey"), "mk");
    assert_eq!(
        seen.json(),
        json!({ "template_id": "t-9", "short_url": "0",
            "recipients": [{ "mobiles": "919876543210", "VAR1": "Asha", "otp": "1234" }] })
    );
    let no = ok(json!({ "type": "error", "message": "Flow is missing" }));
    let (sent, _) = one(msg91(), &out, path, no).await;
    assert_eq!(sent.unwrap_err(), "MSG91: Flow is missing");

    let path = "/dev/bulkV2";
    let fast = || {
        conn(
            "fast2sms",
            json!({ "sender_id": "ACME", "message_id": "101" }),
            json!({ "api_key": "fk" }),
        )
    };
    let taken = ok(json!({ "return": true, "request_id": "f-1" }));
    let (sent, seen) = one(fast(), &message(TO, None, &["Asha", "42"]), path, taken).await;
    assert_eq!(sent.unwrap(), "f-1");
    assert_eq!(
        (seen.auth.as_str(), seen.json()),
        (
            "fk",
            json!({ "route": "dlt", "sender_id": "ACME", "message": "101", "variables_values": "Asha|42", "numbers": "9876543210" })
        )
    );
    let no = ok(json!({ "return": false, "message": ["Low balance."] }));
    let (sent, _) = one(fast(), &plain, path, no).await;
    assert_eq!(sent.unwrap_err(), "Fast2SMS: Low balance.");

    let path = "/v1/Account/MA1/Message/";
    let mut plivo = conn(
        "plivo-sms",
        json!({ "auth_id": "MA1", "src": "ACME" }),
        json!({ "auth_token": "t" }),
    );
    plivo.report_to = "https://integrations.example/r/1".into();
    let taken = ok(json!({ "message_uuid": ["p-1"] }));
    let (sent, seen) = one(plivo, &plain, path, taken).await;
    assert_eq!(sent.unwrap(), "p-1");
    assert_eq!(seen.auth, basic("MA1", "t"));
    assert_eq!(
        seen.json(),
        json!({ "src": "ACME", "dst": "+919876543210", "text": "Hi there",
            "url": "https://integrations.example/r/1", "method": "POST" })
    );
}

/// Vonage answers 200 to everything: sent, too fast (which may be tried again) and refused (which may not).
#[tokio::test]
async fn vonage_says_in_the_body_how_it_went() {
    let path = "/sms/json";
    let vonage = || {
        let mut c = conn(
            "vonage",
            json!({ "api_key": "vk", "from": "ACME" }),
            json!({ "api_secret": "vs" }),
        );
        c.report_to = "https://integrations.example/r/1".into();
        c
    };
    let said = |status: &str| {
        ok(
            json!({ "messages": [{ "status": status, "message-id": "v-1", "error-text": "Throttled" }] }),
        )
    };
    let plain = message(TO, None, &[]);
    let (sent, seen) = one(vonage(), &plain, path, said("0")).await;
    assert_eq!(sent.unwrap(), "v-1");
    assert_eq!(seen.auth, basic("vk", "vs"));
    assert_eq!(
        form(&seen),
        json!({ "from": "ACME", "to": "919876543210", "text": "Hi there", "callback": "https://integrations.example/r/1" })
    );
    for (status, again) in [("1", Some(0)), ("6", None)] {
        let ((sent, _), calls) = traced(one(vonage(), &plain, path, said(status))).await;
        assert_eq!(sent.unwrap_err(), "Vonage: Throttled");
        assert_eq!(may_retry(&calls), again, "status {status}");
    }
}

/* ---------------------------------- calls --------------------------------- */

#[tokio::test]
async fn a_call_rings_the_agent_first() {
    let call = Outbound::Call {
        to: TO.into(),
        agent: "90000 11111".into(),
    };
    let mut twilio = conn(
        "twilio-voice",
        json!({ "account_sid": "AC1", "from": "+14155550100" }),
        json!({ "auth_token": "t" }),
    );
    twilio.report_to = "https://integrations.example/r/1".into();
    let path = "/2010-04-01/Accounts/AC1/Calls.json";
    let (sent, seen) = one(twilio, &call, path, ok(json!({ "sid": "CA1" }))).await;
    assert_eq!(sent.unwrap(), "CA1");
    assert_eq!(
        form(&seen),
        json!({ "To": "+919000011111", "From": "+14155550100", "StatusCallback": "https://integrations.example/r/1",
            "StatusCallbackEvent": "completed",
            "Twiml": "<Response><Dial callerId=\"+14155550100\"><Number statusCallback=\"https://integrations.example/r/1\" statusCallbackEvent=\"ringing answered completed\">+919876543210</Number></Dial></Response>" })
    );
    for event in ["ringing", "answered"] {
        assert!(seen.body.contains(&format!("StatusCallbackEvent={event}")));
    }

    let mut exotel = conn(
        "exotel",
        json!({ "account_sid": "AC1", "api_key": "ek", "caller_id": "0801" }),
        json!({ "api_token": "et" }),
    );
    exotel.report_to = "https://integrations.example/r/1".into();
    let path = "/v1/Accounts/AC1/Calls/connect.json";
    let taken = ok(json!({ "Call": { "Sid": "EX1" } }));
    let (sent, seen) = one(exotel, &call, path, taken).await;
    assert_eq!(sent.unwrap(), "EX1");
    let f = form(&seen);
    assert_eq!(
        (&f["From"], &f["To"], &f["CallerId"]),
        (
            &json!("+919000011111"),
            &json!("+919876543210"),
            &json!("0801")
        )
    );
    assert_eq!(f["StatusCallbackEvents[0]"], "terminal");
}

/// Plivo and Vobiz fetch what to do from a signed address of this portal.
#[tokio::test]
async fn carriers_that_fetch_instructions_get_a_signed_address() {
    crate::voice::init("https://integrations.dashapp.cloud/", b"k");
    let call = Outbound::Call {
        to: TO.into(),
        agent: "90000 11111".into(),
    };
    for (id, path) in [
        ("vobiz", "/api/v1/Account/A1/Call/"),
        ("plivo-voice", "/v1/Account/A1/Call/"),
    ] {
        let mut c = conn(
            id,
            json!({ "auth_id": "A1", "from": "+911234567890" }),
            json!({ "auth_token": "t" }),
        );
        c.report_to = "https://integrations.example/r/1".into();
        let (sent, seen) = one(c, &call, path, ok(json!({ "request_uuid": "q-1" }))).await;
        assert_eq!(sent.unwrap(), "q-1");
        let m = seen.json();
        assert_eq!(
            (&m["from"], &m["to"], &m["hangup_url"], &m["ring_url"]),
            (
                &json!("911234567890"),
                &json!("919000011111"),
                &json!("https://integrations.example/r/1"),
                &json!("https://integrations.example/r/1")
            )
        );
        let address = m["answer_url"].as_str().unwrap();
        assert!(
            address.contains("/api/voice/answer?from=%2B911234567890&to=%2B919876543210&exp="),
            "{address}"
        );
        if id == "vobiz" {
            assert_eq!(
                (seen.header("x-auth-id"), seen.header("x-auth-token")),
                ("A1", "t")
            );
        } else {
            assert_eq!(seen.auth, basic("A1", "t"));
        }
    }
    let bad = Outbound::Call {
        to: "call me".into(),
        agent: "90000 11111".into(),
    };
    let (sent, seen) = sent_through(&mut conn("exotel", json!({}), json!({})), &bad, vec![]).await;
    assert_eq!(sent.unwrap_err(), "\"call me\" is not a phone number.");
    assert!(seen.is_empty());
}

/* -------------------------------- refusals -------------------------------- */

/// A connection asked for something it cannot do says so, and asks its provider nothing.
#[tokio::test]
async fn nothing_goes_out_through_the_wrong_connection() {
    let all = [
        message(TO, None, &[]),
        Outbound::Call {
            to: TO.into(),
            agent: TO.into(),
        },
        Outbound::Post {
            text: "Hi".into(),
            title: String::new(),
            media_url: None,
            link: None,
            extra: Box::default(),
        },
        Outbound::Prompt {
            prompt: "Hi".into(),
        },
    ];
    for p in &registry().providers {
        for out in &all {
            let fits = match out {
                Outbound::Message { .. } => matches!(
                    p.category,
                    Category::Whatsapp
                        | Category::Sms
                        | Category::Email
                        | Category::Push
                        | Category::Chat
                ),
                Outbound::Call { .. } => p.category == Category::Voice,
                Outbound::Post { .. } => p.category == Category::Social,
                Outbound::Prompt { .. } => p.category == Category::Ai,
                Outbound::Rich { .. } => unreachable!(),
            };
            if fits {
                continue;
            }
            let mut c = conn(&p.id, json!({}), json!({}));
            let (sent, seen) = sent_through(&mut c, out, vec![]).await;
            assert!(sent.is_err() && seen.is_empty(), "{}: {out:?}", p.id);
        }
    }
}

/// A refusal, a busy provider and a web page: what people read, and whether the send is tried again.
#[tokio::test]
async fn every_failure_is_told_apart() {
    let path = "/v1/Account/MA1/Message/";
    let plivo = || {
        conn(
            "plivo-sms",
            json!({ "auth_id": "MA1" }),
            json!({ "auth_token": "t" }),
        )
    };
    let plain = message(TO, None, &[]);
    for (reply, says, again) in [
        (
            (400, json!({ "error": "src is not valid" }), vec![]),
            "400 src is not valid",
            None,
        ),
        (
            (
                429,
                json!({ "error": "Slow down" }),
                vec![("retry-after", "30")],
            ),
            "429 Slow down",
            Some(30),
        ),
        ((500, json!({}), vec![]), "500 {}", None),
        (
            text(502, "Bad gateway", "text/plain"),
            "502 Bad gateway",
            None,
        ),
        (
            text(200, "  <html>Welcome</html>", "text/html"),
            "the answer is a web page, not the provider's API: check the address",
            None,
        ),
    ] {
        let ((sent, _), calls) = traced(one(plivo(), &plain, path, reply)).await;
        assert_eq!(sent.unwrap_err(), says);
        assert_eq!(may_retry(&calls), again, "{says}");
    }
}

/* -------------------------------- team chat ------------------------------- */

#[tokio::test]
async fn discord_posts_to_the_webhook_and_its_thread() {
    let path = "/api/webhooks/1/abc";
    let hook = |url: &str| conn("discord", json!({}), json!({ "webhook_url": url }));
    let mut long = message("", None, &[]);
    if let Outbound::Message { body, .. } = &mut long {
        *body = "x".repeat(3000);
    }
    let taken = ok(json!({ "id": "d-1" }));
    let url = "https://discord.com/api/webhooks/1/abc";
    let (sent, seen) = one(hook(url), &long, path, taken.clone()).await;
    assert_eq!(sent.unwrap(), "d-1");
    assert_eq!(seen.query, "wait=true");
    let m = seen.json();
    assert_eq!(m["content"].as_str().unwrap().len(), 2000);
    assert_eq!(
        m["allowed_mentions"]["parse"],
        json!([]),
        "nobody is pinged"
    );
    let (_, seen) = one(hook(&format!("{url}?thread_id=55")), &long, path, taken).await;
    assert_eq!(seen.query, "thread_id=55&wait=true");
    let no = (404, json!({ "message": "Unknown Webhook" }), vec![]);
    let (sent, _) = one(hook(url), &long, path, no).await;
    assert_eq!(sent.unwrap_err(), "Discord: 404 Unknown Webhook");
}

#[tokio::test]
async fn telegram_writes_to_the_chat_asked_for_or_the_usual_one() {
    let path = "/bot1:a/sendMessage";
    let bot = |chat: &str| {
        conn(
            "telegram",
            json!({ "default_chat_id": chat }),
            json!({ "bot_token": "1:a" }),
        )
    };
    let taken = ok(json!({ "ok": true, "result": { "message_id": 9 } }));
    for (to, chat) in [
        ("@acme", "@acme"),
        ("-1005", "-1005"),
        ("77", "77"),
        ("#support", "-42"),
        ("", "-42"),
    ] {
        let (sent, seen) = one(bot("-42"), &message(to, None, &[]), path, taken.clone()).await;
        assert_eq!(sent.unwrap(), format!("{chat}/9"));
        assert_eq!(
            seen.json(),
            json!({ "chat_id": chat, "text": "Hello\nHi there" })
        );
    }
    let (sent, seen) = sent_through(&mut bot(""), &message("", None, &[]), vec![]).await;
    assert!(sent.unwrap_err().contains("default chat") && seen.is_empty());
    let mut empty = message("77", None, &[]);
    if let Outbound::Message { subject, body, .. } = &mut empty {
        subject.clear();
        *body = "  ".into();
    }
    for id in ["telegram", "discord", "slack"] {
        let (sent, seen) = sent_through(&mut conn(id, json!({}), json!({})), &empty, vec![]).await;
        assert!(sent.is_err() && seen.is_empty(), "{id}: an empty message");
    }
}

#[tokio::test]
async fn slack_refusals_say_what_to_do() {
    let path = "/api/chat.postMessage";
    let out = message("C1", None, &[]);
    for (error, says) in [
        ("channel_not_found", "no channel by that name"),
        ("token_revoked", "refused the bot token"),
        ("missing_scope", "lacks the chat:write scope"),
        ("", "did not accept"),
        ("is_archived", "that channel is archived"),
        ("fatal_error", "Slack: fatal_error"),
    ] {
        let no = ok(json!({ "ok": false, "error": error, "needed": "chat:write" }));
        let c = conn("slack", json!({}), json!({ "bot_token": "x" }));
        let (sent, _) = one(c, &out, path, no).await;
        assert!(sent.as_ref().unwrap_err().contains(says), "{sent:?}");
    }
    // The link is a nicety: without it the message still went out.
    let mut c = conn("slack", json!({}), json!({ "bot_token": "x" }));
    let posted = ok(json!({ "ok": true, "channel": "C1", "ts": "1.2" }));
    let (sent, _) = sent_through(&mut c, &out, vec![(path, posted)]).await;
    let sent = sent.unwrap();
    assert_eq!((sent.reference.as_str(), sent.link), ("C1/1.2", None));
}

/* ---------------------------------- email --------------------------------- */

#[tokio::test]
async fn mailflare_sends_a_plain_email() {
    let path = "/api/v1/send";
    let c = || {
        conn(
            "mailflare",
            json!({ "base_url": "https://mail.example.com/", "mailbox_id": "mb", "from_email": "hi@example.com" }),
            json!({ "api_key": "k" }),
        )
    };
    let out = message("asha@example.com", None, &[]);
    for answer in [json!({ "id": "e-1" }), json!({ "messageId": "e-1" })] {
        let (sent, seen) = one(c(), &out, path, ok(answer)).await;
        assert_eq!(sent.unwrap(), "e-1");
        assert_eq!(seen.auth, "Bearer k");
        assert_eq!(
            seen.json(),
            json!({ "mailboxId": "mb", "from": "hi@example.com", "to": ["asha@example.com"], "subject": "Hello", "text": "Hi there" })
        );
    }
    let copied = Options {
        cc: vec!["b@example.com".into()],
        ..Options::default()
    };
    let mut out = out;
    if let Outbound::Message { options, .. } = &mut out {
        **options = copied;
    }
    let (sent, seen) = sent_through(&mut c(), &out, vec![]).await;
    assert!(
        sent.is_err() && seen.is_empty(),
        "a copy is not dropped in silence"
    );
}

/// A mail server that says `last` to the message itself. Returns its port and what it was told.
async fn mail_server(last: &'static str) -> (u16, tokio::task::JoinHandle<String>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let told = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let (read, mut write) = socket.into_split();
        let mut lines = BufReader::new(read).lines();
        write.write_all(b"220 ready\r\n").await.unwrap();
        let (mut all, mut data) = (String::new(), false);
        while let Ok(Some(line)) = lines.next_line().await {
            all.push_str(&line);
            all.push('\n');
            let say = match line.as_str() {
                "." => {
                    data = false;
                    last
                }
                _ if data => continue,
                "DATA" => {
                    data = true;
                    "354 go on"
                }
                l if l.starts_with("EHLO") => "250 8BITMIME",
                "QUIT" => "221 bye",
                _ => "250 ok",
            };
            write
                .write_all(format!("{say}\r\n").as_bytes())
                .await
                .unwrap();
            if line == "QUIT" {
                break;
            }
        }
        all
    });
    (port, told)
}

fn letter() -> lettre::Message {
    lettre::Message::builder()
        .from("hi@example.com".parse().unwrap())
        .to("asha@example.com".parse().unwrap())
        .subject("Hello")
        .body("Hi there".to_owned())
        .unwrap()
}

#[tokio::test]
async fn a_mail_servers_answer_decides_whether_to_try_again() {
    for (last, sent_as, again) in [
        ("250 queued as 77", Ok("queued as 77"), None),
        ("451 try later", Err("451"), Some(0)),
        ("550 no such person", Err("550"), None),
    ] {
        let (port, told) = mail_server(last).await;
        let server = adapters::Smtp::builder_dangerous("127.0.0.1")
            .port(port)
            .build();
        let (sent, calls) = traced(adapters::send_smtp(
            &server,
            "mail.example.com".into(),
            letter(),
        ))
        .await;
        drop(server);
        match sent_as {
            Ok(id) => assert_eq!(sent.unwrap().reference, id),
            Err(code) => {
                let why = sent.unwrap_err();
                assert!(why.contains(&last[4..]), "{why}");
                assert_eq!(calls[0].status.unwrap().to_string(), code);
                assert_eq!(may_retry(&calls), again, "{last}");
            }
        }
        assert_eq!(
            (calls[0].method.as_str(), calls[0].host.as_str()),
            ("SMTP", "mail.example.com")
        );
        let told = told.await.unwrap();
        assert!(
            told.contains("RCPT TO:<asha@example.com>") && told.contains("Hi there"),
            "{told}"
        );
    }
}

#[tokio::test]
async fn a_mail_server_must_offer_encryption_and_be_on_the_internet() {
    let smtp = |host: &str, port: u16, security: &str| {
        conn(
            "smtp",
            json!({ "host": host, "port": port.to_string(), "security": security, "username": "u", "from_email": "hi@example.com" }),
            json!({ "password": "hunter2" }),
        )
    };
    let out = message("asha@example.com", None, &[]);
    // Without STARTTLS nothing is sent, least of all the password.
    let (port, told) = mail_server("250 ok").await;
    let mut c = smtp("127.0.0.1", port, "starttls");
    let sent = adapters::send(&Ctx::local(), &mut c, &out).await;
    assert!(sent.is_err());
    let told = told.await.unwrap();
    assert!(!told.contains("AUTH") && !told.contains("MAIL"), "{told}");
    // Not even reached when its name leads inside the platform.
    for host in ["127.0.0.1", "localhost"] {
        let (port, told) = mail_server("250 ok").await;
        let (said, calls) = traced(adapters::test(&Ctx::new(), &mut smtp(host, port, "tls"))).await;
        assert_eq!(
            said.unwrap_err(),
            format!("{host} is not on the open internet")
        );
        assert_eq!(may_retry(&calls), None, "asking again changes nothing");
        assert!(!told.is_finished());
        told.abort();
    }
    let (sent, calls) = traced(adapters::send(
        &Ctx::local(),
        &mut smtp("mail.invalid", 587, "tls"),
        &out,
    ))
    .await;
    assert_eq!(sent.unwrap_err(), "there is no server called mail.invalid");
    assert_eq!(may_retry(&calls), Some(0), "names fail for a while too");
}

#[tokio::test]
async fn an_email_address_that_is_none_is_named() {
    for (to, o, says) in [
        ("nobody", Options::default(), "To address"),
        (
            "a@example.com",
            Options {
                cc: vec!["x".into()],
                ..Options::default()
            },
            "CC address",
        ),
        (
            "a@example.com",
            Options {
                bcc: vec!["x".into()],
                ..Options::default()
            },
            "BCC address",
        ),
        (
            "a@example.com",
            Options {
                reply_to: "x".into(),
                ..Options::default()
            },
            "Reply-to address",
        ),
    ] {
        let mut out = message(to, None, &[]);
        if let Outbound::Message { options, .. } = &mut out {
            **options = o;
        }
        let config = json!({ "host": "mail.example.com", "from_email": "hi@example.com", "from_name": "Acme" });
        let (sent, _) = sent_through(&mut conn("smtp", config, json!({})), &out, vec![]).await;
        let why = sent.unwrap_err();
        assert!(why.starts_with(says), "{why}");
    }
    let config = json!({ "host": "mail.example.com", "from_email": "broken" });
    let out = message("a@example.com", None, &[]);
    let (sent, _) = sent_through(&mut conn("smtp", config, json!({})), &out, vec![]).await;
    assert!(sent.unwrap_err().starts_with("From address"));
}

/* ---------------------------------- social -------------------------------- */

fn post(media: Option<&str>, link: Option<&str>) -> Outbound {
    Outbound::Post {
        text: "We are open".into(),
        title: String::new(),
        media_url: media.map(str::to_owned),
        link: link.map(str::to_owned),
        extra: Box::default(),
    }
}

/// A connected account with a token that does not expire.
fn account(id: &str) -> Conn {
    let mut c = conn(
        id,
        json!({ "client_id": "c" }),
        json!({ "access_token": "tok", "page_token": "ptok" }),
    );
    c.account.insert("id".into(), json!("9"));
    c
}

#[tokio::test]
async fn facebook_linkedin_and_x_publish_in_one_call() {
    let link = "https://example.com/a";
    let out = post(None, Some(link));
    let path = "/v27.0/9/feed";
    let (sent, seen) = sent_through(
        &mut account("facebook"),
        &out,
        vec![(path, ok(json!({ "id": "9_1" })))],
    )
    .await;
    let sent = sent.unwrap();
    assert_eq!(
        (sent.reference.as_str(), sent.status, sent.link.as_deref()),
        ("9_1", "published", Some("https://www.facebook.com/9_1"))
    );
    assert_eq!(
        form(&seen[0]),
        json!({ "message": "We are open", "access_token": "ptok", "link": link })
    );

    let urn = (201, json!({}), vec![("x-restli-id", "urn:li:share:5")]);
    let (sent, seen) =
        sent_through(&mut account("linkedin"), &out, vec![("/rest/posts", urn)]).await;
    let sent = sent.unwrap();
    assert_eq!(
        sent.link.as_deref(),
        Some("https://www.linkedin.com/feed/update/urn:li:share:5/")
    );
    assert_eq!(seen[0].header("linkedin-version"), "202611");
    let m = seen[0].json();
    assert_eq!(
        (&m["author"], &m["commentary"]),
        (
            &json!("urn:li:person:9"),
            &json!("We are open\n\nhttps://example.com/a")
        )
    );
    let quiet = vec![("/rest/posts", ok(json!({})))];
    let (sent, _) = sent_through(&mut account("linkedin"), &out, quiet).await;
    assert_eq!(sent.unwrap().link, None);

    let taken = ok(json!({ "data": { "id": "77" } }));
    let (sent, seen) = sent_through(&mut account("x"), &out, vec![("/2/tweets", taken)]).await;
    assert_eq!(
        sent.unwrap().link.as_deref(),
        Some("https://x.com/i/web/status/77")
    );
    assert_eq!(seen[0].auth, "Bearer tok");
    let no = (403, json!({ "detail": "Duplicate" }), vec![]);
    let (sent, _) = sent_through(&mut account("x"), &out, vec![("/2/tweets", no)]).await;
    assert_eq!(sent.unwrap_err(), "403 Duplicate");
}

#[tokio::test]
async fn instagram_and_threads_wait_until_the_picture_is_ready() {
    let photo = Some("https://x.example/a.jpg");
    let (ctx, seen, replies) = mock_live(vec![
        ("/v27.0/9/media", ok(json!({ "id": "box" }))),
        ("/v27.0/box", ok(json!({ "status_code": "IN_PROGRESS" }))),
        ("/v27.0/9/media_publish", ok(json!({ "id": "ig-1" }))),
    ])
    .await;
    let later = replies.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(250)).await;
        answer(
            &later,
            "/v27.0/box",
            ok(json!({ "status_code": "FINISHED" })),
        );
    });
    let sent = adapters::send(&ctx, &mut account("instagram"), &post(photo, None)).await;
    assert_eq!(sent.unwrap().reference, "ig-1");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        form(&seen[0]),
        json!({ "image_url": "https://x.example/a.jpg", "caption": "We are open", "access_token": "tok" })
    );
    assert_eq!(form(seen.last().unwrap())["creation_id"], "box");
    assert_eq!(seen.iter().filter(|s| s.path == "/v27.0/box").count(), 2);

    let broken = vec![
        ("/v1.0/9/threads", ok(json!({ "id": "box" }))),
        (
            "/v1.0/box",
            ok(json!({ "status": "ERROR", "error_message": "Too large" })),
        ),
    ];
    let (sent, seen) = sent_through(&mut account("threads"), &post(photo, None), broken).await;
    assert_eq!(
        sent.unwrap_err(),
        "The media could not be processed: Too large"
    );
    assert_eq!(seen.len(), 2, "nothing is published");
    assert_eq!(form(&seen[0])["media_type"], "IMAGE");

    let good = vec![
        ("/v1.0/9/threads", ok(json!({ "id": "box" }))),
        ("/v1.0/box", ok(json!({ "status": "FINISHED" }))),
        ("/v1.0/9/threads_publish", ok(json!({ "id": "th-1" }))),
    ];
    let (sent, seen) = sent_through(&mut account("threads"), &post(None, None), good).await;
    assert_eq!(sent.unwrap().reference, "th-1");
    assert_eq!(form(&seen[0])["media_type"], "TEXT");
}

#[tokio::test]
async fn a_post_that_cannot_work_is_not_sent() {
    let long = Outbound::Post {
        text: "x".repeat(501),
        title: String::new(),
        media_url: None,
        link: None,
        extra: Box::default(),
    };
    for (id, out, says) in [
        ("instagram", post(None, None), "image URL"),
        ("youtube", post(None, None), "video URL"),
        ("threads", long, "500 characters"),
    ] {
        let (sent, seen) = sent_through(&mut account(id), &out, vec![]).await;
        assert!(sent.unwrap_err().contains(says) && seen.is_empty(), "{id}");
    }
}

#[tokio::test]
async fn youtube_gets_the_video_in_an_upload_session() {
    const OPEN: &str = "/upload/youtube/v3/videos";
    let (ctx, seen, replies) = mock_live(vec![
        ("/clip.mp4", text(200, "MOVIE", "video/mp4")),
        ("/session", ok(json!({ "id": "yt-1" }))),
    ])
    .await;
    let base = ctx.base.clone().unwrap();
    let session: &'static str = Box::leak(format!("{base}/session").into_boxed_str());
    let out = post(
        Some(&format!("{base}/clip.mp4")),
        Some("https://example.com"),
    );
    answer(
        &replies,
        OPEN,
        (200, json!({}), vec![("location", session)]),
    );
    let sent = adapters::send(&ctx, &mut account("youtube"), &out)
        .await
        .unwrap();
    assert_eq!(sent.link.as_deref(), Some("https://youtu.be/yt-1"));
    let seen_of = seen.clone();
    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        (
            seen[1].header("x-upload-content-length"),
            seen[1].header("x-upload-content-type")
        ),
        ("5", "video/mp4")
    );
    let m = seen[1].json();
    assert_eq!(
        (&m["snippet"]["title"], &m["status"]["privacyStatus"]),
        (&json!("We are open"), &json!("private"))
    );
    assert_eq!(
        (seen[2].method.as_str(), seen[2].body.as_str()),
        ("PUT", "MOVIE")
    );
    // The connection may say who sees it, and what YouTube makes of it is told.
    let mut open = account("youtube");
    for (set, asked) in [
        ("public", "public"),
        ("unlisted", "unlisted"),
        ("odd", "private"),
    ] {
        open.config.insert("visibility".into(), json!(set));
        let made = json!({ "id": "yt-2", "status": { "privacyStatus": "private" } });
        answer(&replies, "/session", ok(made));
        let sent = adapters::send(&ctx, &mut open, &out).await.unwrap();
        let told = sent.detail.unwrap_or_default();
        assert_eq!(
            told.contains("made this video private"),
            asked != "private",
            "{set}: {told}"
        );
        let last = seen_of.lock().unwrap();
        let start = last.iter().rfind(|s| s.path == OPEN).unwrap().json();
        assert_eq!(start["status"]["privacyStatus"], asked);
    }
    // No session, or no video: said, and nothing more is asked.
    answer(&replies, OPEN, ok(json!({})));
    let why = adapters::send(&ctx, &mut account("youtube"), &out)
        .await
        .unwrap_err();
    assert_eq!(why, "YouTube did not open an upload session.");
    let gone = post(Some(&format!("{base}/gone.mp4")), None);
    let why = adapters::send(&ctx, &mut account("youtube"), &gone)
        .await
        .unwrap_err();
    assert!(
        why.starts_with("Could not download the video (404"),
        "{why}"
    );
    // A video address that leads inside is not read.
    let inside = adapters::send(&Ctx::new(), &mut account("youtube"), &out).await;
    assert_eq!(inside.unwrap_err(), "127.0.0.1 is not on the open internet");
}

#[tokio::test]
async fn an_account_names_itself() {
    let rows: [(&str, &'static str, Value, &str); 5] = [
        (
            "gmail",
            "/v1/userinfo",
            json!({ "sub": "1", "email": "a@example.com" }),
            "Connected as a@example.com.",
        ),
        (
            "microsoft365",
            "/v1.0/me",
            json!({ "mail": null, "userPrincipalName": "b@example.com" }),
            "Connected as b@example.com.",
        ),
        (
            "linkedin",
            "/v2/userinfo",
            json!({ "sub": "1", "name": "Asha" }),
            "Connected as Asha.",
        ),
        (
            "x",
            "/2/users/me",
            json!({ "data": { "id": "1", "username": "acme" } }),
            "Connected as @acme.",
        ),
        (
            "youtube",
            "/youtube/v3/channels",
            json!({ "items": [{ "id": "UC1", "snippet": { "title": "Acme" } }] }),
            "Connected as Acme.",
        ),
    ];
    for (id, path, me, says) in rows {
        let (ctx, seen) = mock(vec![(path, ok(me))]).await;
        let mut c = account(id);
        assert_eq!(adapters::test(&ctx, &mut c).await.as_deref(), Ok(says));
        assert_eq!(seen.lock().unwrap()[0].auth, "Bearer tok");
        assert!(!c.account("id").is_empty());
    }
    let (ctx, _) = mock(vec![("/youtube/v3/channels", ok(json!({ "items": [] })))]).await;
    let said = adapters::test(&ctx, &mut account("youtube")).await;
    assert_eq!(
        said.unwrap_err(),
        "This Google account has no YouTube channel."
    );
    for (id, path, me, says) in [
        (
            "facebook",
            "/v27.0/9",
            json!({ "name": "Cafe" }),
            "Posting to the Page Cafe.",
        ),
        (
            "instagram",
            "/v27.0/me",
            json!({ "username": "cafe" }),
            "Connected as @cafe.",
        ),
        (
            "threads",
            "/v1.0/me",
            json!({ "username": "cafe" }),
            "Connected as @cafe.",
        ),
    ] {
        let (ctx, seen) = mock(vec![(path, ok(me))]).await;
        let said = adapters::test(&ctx, &mut account(id)).await;
        assert_eq!(said.as_deref(), Ok(says));
        let token = if id == "facebook" {
            "Bearer ptok"
        } else {
            "Bearer tok"
        };
        assert_eq!(seen.lock().unwrap()[0].auth, token);
    }
}
