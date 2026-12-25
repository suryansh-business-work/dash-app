//! The lead page end to end against MongoDB (`TEST_MONGODB_URI`): the page in one answer, campaigns, manual logs,
//! the email compose window, calls and the communication log with its AI summary, and their MCP tools.

use super::support::Crew;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

pub(super) use super::support::{DEFINITION, ORG};

type World = Crew;

trait Lead {
    async fn lead(&self, extra: Value) -> String;
}

impl Lead for World {
    async fn lead(&self, extra: Value) -> String {
        self.create(
            json!({
                "name": "Blue Cafe",
                "category": "Cafe",
                "city": "Lucknow",
                "leadType": "creator",
                "contacts": [{ "name": "Asha", "role": "Owner", "phone": "+91 98765 43210", "whatsapp": "", "email": "asha@blue.in" }],
                "profile": { "followers": 1200, "services": [{ "service": "Catering", "customName": "", "description": "Lunch" }], "socialLinks": [{ "name": "YouTube", "url": "https://youtube.com/blue" }] },
            }),
            extra,
        )
        .await
    }
}

async fn world(events: bool) -> World {
    Crew::new(events, true).await
}

#[tokio::test]
async fn the_lead_page_answers_everything_in_one_read_and_lists_campaigns() {
    let w = world(false).await;
    let id = w
        .lead(json!({ "assignee": "sam@acme.com", "tags": ["food"] }))
        .await;
    let v = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    assert_eq!(v["lead"]["values"]["name"], "Blue Cafe");
    assert_eq!(v["contacts"][0]["email"], "asha@blue.in");
    assert_eq!(v["assignee"]["email"], "sam@acme.com");
    assert_eq!(v["counts"]["contacts"], 1);
    assert_eq!(v["counts"]["services"], 1);
    assert_eq!(v["counts"]["social"], 1);
    assert_eq!(v["counts"]["notes"], 0);
    assert!(
        v["stages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["allowed"] == true)
    );
    assert_eq!(v["variables"]["email"], "asha@blue.in");
    assert_eq!(v["labels"]["leadType"], "Creator");
    let (s, _) = w
        .call(&w.member, Method::GET, "/leads/nope/view", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/crm/leads/{id}/view"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // A broadcast with a message to this lead shows on its Campaigns tab.
    let records = w.h.records.clone();
    let mut bv = serde_json::Map::new();
    bv.insert("name".into(), json!("Diwali offer"));
    bv.insert("channel".into(), json!("email"));
    bv.insert("status".into(), json!("queued"));
    let bid = records
        .create(
            ORG,
            "broadcasts",
            &bv,
            None,
            &portal_engine::records::Actor::person("owner@acme.com"),
        )
        .await
        .unwrap()
        .id;
    let mut m = serde_json::Map::new();
    for (k, val) in [
        ("recipient", json!("asha@blue.in")),
        ("channel", json!("email")),
        ("subject", json!("Offer")),
        ("body", json!("<p>Hi</p>")),
        ("status", json!("read")),
        ("lead", json!(id)),
        ("broadcast", json!(bid)),
    ] {
        m.insert(k.into(), val);
    }
    records
        .create(
            ORG,
            "broadcast-messages",
            &m,
            None,
            &portal_engine::records::Actor::person("owner@acme.com"),
        )
        .await
        .unwrap();
    let c = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{id}/campaigns"),
            None,
        )
        .await;
    assert_eq!(c["summary"]["campaigns"], 1);
    assert_eq!(c["summary"]["opened"], 1);
    assert_eq!(c["items"][0]["name"], "Diwali offer");
    assert_eq!(c["items"][0]["events"][0]["event"], "opened");
    assert_eq!(c["summary"]["byChannel"][0]["count"], 1);
    assert_eq!(c["summary"]["unsubscribed"], 0);
    assert_eq!(c["summary"]["conversions"], 0);
    assert!(c["summary"]["clicked"].is_null());
    assert!(c["summary"]["lastAt"].is_string());
    assert_eq!(c["total"], 1);
    let channel = c["items"][0]["channel"].as_str().unwrap().to_owned();
    let none = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{id}/campaigns?channel=nochannel"),
            None,
        )
        .await;
    assert_eq!(none["total"], 0);
    assert_eq!(none["summary"]["campaigns"], 1);
    let one = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{id}/campaigns?channel={channel}&pageSize=1"),
            None,
        )
        .await;
    assert_eq!(
        (one["total"].as_u64(), one["pageSize"].as_u64()),
        (Some(1), Some(1))
    );
    w.h.drop().await;
}

/// A person one of Marketing's campaigns went to, as its event tells it.
fn recipient(id: &str, what: &str, values: Value) -> Envelope {
    let kind = format!("marketing.campaign-recipients.{what}");
    let data = json!({ "id": id, "title": id, "values": values });
    Envelope::new(&kind, "marketing", ORG, "system", 0, data)
}

#[tokio::test]
async fn marketing_campaigns_are_on_the_lead_they_went_to() {
    let w = world(false).await;
    let id = w.lead(json!({ "value": 5000 })).await;
    let path = format!("/leads/{id}/campaigns");
    let base = json!({ "campaign": "c1", "campaignName": "Spring menu", "channel": "email", "lead": id, "email": "asha@blue.in" });
    let with = |extra: Value| {
        let mut v = base.clone();
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    for ev in [
        recipient("r1", "created", with(json!({ "status": "queued" }))),
        recipient(
            "r1",
            "updated",
            with(
                json!({ "status": "delivered", "sentAt": "2026-12-01T10:00:00Z", "deliveredAt": "2026-12-01T10:01:00Z",
                "openedAt": "2026-12-01T11:00:00Z", "clickedAt": "2026-12-01T11:05:00Z", "unsubscribedAt": "2026-12-02T09:00:00Z", "opens": 3, "clicks": 2 }),
            ),
        ),
        // Marketing knows no lead for these: the phone number and the address say whose they are.
        recipient(
            "r2",
            "created",
            json!({ "campaign": "c2", "campaignName": "Diwali", "channel": "whatsapp", "phone": "098765 43210", "status": "failed", "reason": "Not on WhatsApp", "queuedAt": "2026-12-05T10:00:00Z" }),
        ),
        recipient(
            "r3",
            "created",
            json!({ "campaign": "c3", "channel": "email", "email": "Asha@Blue.in", "status": "delivered", "sentAt": "2026-12-04T10:00:00Z", "deliveredAt": "2026-12-04T10:02:00Z" }),
        ),
        recipient(
            "r4",
            "created",
            json!({ "campaign": "c4", "channel": "email", "email": "asha@blue.in", "status": "sent", "sentAt": "2026-12-03T10:00:00Z", "openedAt": "2026-12-03T12:00:00Z" }),
        ),
        recipient(
            "r5",
            "created",
            json!({ "campaign": "c5", "channel": "email", "email": "asha@blue.in", "status": "sent", "sentAt": "2026-12-01T09:00:00Z" }),
        ),
        // Another lead's, another person's, and one Marketing deleted.
        recipient(
            "r6",
            "created",
            json!({ "campaign": "c1", "channel": "email", "lead": "someone", "email": "asha@blue.in", "status": "sent" }),
        ),
        recipient(
            "r7",
            "created",
            json!({ "campaign": "c1", "channel": "email", "email": "b@else.in", "status": "sent" }),
        ),
        recipient(
            "r8",
            "created",
            json!({ "campaign": "c8", "channel": "email", "lead": id, "status": "sent" }),
        ),
        recipient("r8", "deleted", json!({})),
        Envelope::new(
            "marketing.campaign-recipients.created",
            "marketing",
            ORG,
            "system",
            0,
            json!({}),
        ),
    ] {
        w.h.send(ev).await;
    }
    let c = w.ok(&w.member, Method::GET, &path, None).await;
    let names: Vec<&str> = c["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "Diwali",
            "Marketing campaign",
            "Marketing campaign",
            "Spring menu",
            "Marketing campaign"
        ]
    );
    let spring = &c["items"][3];
    assert_eq!(spring["source"], "marketing");
    assert_eq!(spring["outcome"], "opted-out");
    assert_eq!(spring["counts"], json!({ "clicked": 1 }));
    assert_eq!(spring["events"][0]["clicks"], 2.0);
    assert_eq!(spring["lastAt"], "2026-12-02T09:00:00Z");
    let failed = &c["items"][0]["events"][0];
    assert_eq!(
        (&failed["event"], &failed["error"], &failed["recipient"]),
        (
            &json!("failed"),
            &json!("Not on WhatsApp"),
            &json!("098765 43210")
        )
    );
    let sum = &c["summary"];
    for (k, n) in [
        ("campaigns", 5),
        ("sent", 4),
        ("delivered", 3),
        ("opened", 2),
        ("clicked", 1),
        ("failed", 1),
        ("unsubscribed", 1),
        ("conversions", 0),
    ] {
        assert_eq!(sum[k], n, "{k}: {sum}");
    }
    assert_eq!(sum["lastAt"], "2026-12-05T10:00:00Z");

    // The lead is won after them: each campaign it got before counts.
    let status = format!("/leads/{id}/status");
    let stages = w.ok(&w.member, Method::GET, &status, None).await;
    let won = stages["stages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["outcome"] == "won")
        .unwrap()["key"]
        .clone();
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &status,
            Some(json!({ "stage": won })),
        )
        .await;
    assert!(s.is_success(), "{e}");
    let c = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!(c["summary"]["conversions"], 5);
    assert_eq!(c["summary"]["revenue"], 5000.0);
    w.h.drop().await;
}

#[tokio::test]
async fn manual_logs_keep_their_author_history_and_deleted_placeholder() {
    let w = world(false).await;
    let id = w.lead(json!({})).await;
    let path = format!("/leads/{id}/notes");
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "summary": "", "bodyHtml": "<p>  </p>" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["bodyHtml"],
        "Write something in the log before saving."
    );
    let note = w
        .ok(
            &w.member,
            Method::POST,
            &path,
            Some(
                json!({ "summary": "Visit", "bodyHtml": "<p>Met <script>x</script>the owner</p>" }),
            ),
        )
        .await;
    let nid = note["id"].as_str().unwrap().to_owned();
    assert!(!note["bodyHtml"].as_str().unwrap().contains("script"));
    assert_eq!(note["canChange"], true);
    // A tagged teammate gets one email; tagging them again on an edit does not send another.
    let tagged = r#"<p>Ask <span data-type="mention" data-id="ravi@acme.com">@Ravi</span> and <span data-type="mention" data-id="stranger@else.com">@X</span></p>"#;
    let m = w
        .ok(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "summary": "", "bodyHtml": tagged })),
        )
        .await;
    let mid = m["id"].as_str().unwrap().to_owned();
    w.ok(
        &w.member,
        Method::PUT,
        &format!("{path}/{mid}"),
        Some(json!({ "summary": "Again", "bodyHtml": tagged })),
    )
    .await;
    let mut q = serde_json::Map::new();
    q.insert("recipient".into(), json!("ravi@acme.com"));
    let mails =
        w.h.records
            .all(ORG, "broadcast-messages", &q)
            .await
            .unwrap();
    assert_eq!(mails.len(), 1);
    assert!(
        mails[0].values["subject"]
            .as_str()
            .unwrap()
            .contains("mentioned you on Blue Cafe")
    );
    q.insert("recipient".into(), json!("stranger@else.com"));
    assert!(
        w.h.records
            .all(ORG, "broadcast-messages", &q)
            .await
            .unwrap()
            .is_empty()
    );
    w.ok(&w.member, Method::DELETE, &format!("{path}/{mid}"), None)
        .await;
    // Someone else cannot change it; an owner can.
    let (s, _) = w
        .call(
            &w.other,
            Method::PUT,
            &format!("{path}/{nid}"),
            Some(json!({ "summary": "x", "bodyHtml": "<p>x</p>" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let changed = w
        .ok(
            &w.owner,
            Method::PUT,
            &format!("{path}/{nid}"),
            Some(json!({ "summary": "Visit 2", "bodyHtml": "<p>Met them</p>" })),
        )
        .await;
    assert_eq!(changed["summary"], "Visit 2");
    let list = w.ok(&w.other, Method::GET, &path, None).await;
    let of = |list: &Value| {
        list["logs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == nid.as_str())
            .cloned()
            .unwrap()
    };
    assert_eq!(of(&list)["canChange"], false);
    w.ok(&w.member, Method::DELETE, &format!("{path}/{nid}"), None)
        .await;
    let list = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!(of(&list)["deleted"], true);
    assert_eq!(of(&list)["bodyHtml"], "");
    let kinds: Vec<&str> = list["history"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|h| h["target"] == nid.as_str())
        .map(|h| h["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, vec!["NOTE_DELETED", "NOTE_UPDATED", "NOTE_CREATED"]);
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("{path}/{nid}"),
            Some(json!({ "summary": "", "bodyHtml": "<p>again</p>" })),
        )
        .await;
    assert_eq!(s.as_u16() / 100, 4);
    let v = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    assert_eq!(v["counts"]["notes"], 0, "a deleted log is not counted");
    w.h.drop().await;
}

#[tokio::test]
async fn an_email_to_a_lead_is_queued_logged_and_never_sent_with_raw_placeholders() {
    let w = world(false).await;
    let id = w.lead(json!({})).await;
    let opts = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{id}/compose"),
            None,
        )
        .await;
    assert_eq!(opts["subject"], "Regarding Blue Cafe");
    assert_eq!(opts["to"][0], "asha@blue.in");
    assert_eq!(opts["providers"][0]["isDefault"], true);

    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/email"),
            Some(json!({ "to": "nope", "mode": "text", "subject": "Hi", "body": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["to"], "Enter a valid email");
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/email"),
            Some(json!({ "to": "asha@blue.in", "mode": "text", "subject": "", "body": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let sent = w.ok(&w.member, Method::POST, &format!("/leads/{id}/email"), Some(json!({ "to": "asha@blue.in", "mode": "text", "subject": "Hello", "body": "a < b\nsee you" }))).await;
    assert_eq!(sent["log"]["type"], "EMAIL");
    assert_eq!(sent["log"]["status"], "QUEUED");
    assert_eq!(sent["log"]["contactName"], "Asha");
    let mut q = serde_json::Map::new();
    q.insert("lead".into(), json!(id));
    let out =
        w.h.records
            .all(ORG, "broadcast-messages", &q)
            .await
            .unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].values["body"], "a &lt; b<br/>see you");
    assert_eq!(out[0].values["status"], "queued");

    // The outbox reports it delivered; the log follows.
    let mut done = out[0].values.clone();
    done.insert("status".into(), json!("delivered"));
    w.h.records
        .update(
            ORG,
            "broadcast-messages",
            &out[0].id,
            &done,
            out[0].version,
            &portal_engine::records::Actor::person("system"),
        )
        .await
        .unwrap();
    let list = w
        .ok(&w.member, Method::GET, &format!("/comms?lead={id}"), None)
        .await;
    assert_eq!(list["counts"]["EMAIL"], 1);
    assert_eq!(list["items"][0]["status"], "DELIVERED");
    let searched = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/comms?lead={id}&search=nothing-like-this"),
            None,
        )
        .await;
    assert_eq!(searched["total"], 0);

    // From the mailbox of who sends it.
    let email = |via: &str| json!({ "to": "asha@blue.in", "mode": "text", "subject": "Mine", "body": "x", "provider": via });
    let path = format!("/leads/{id}/email");
    let sent = w
        .ok(&w.member, Method::POST, &path, Some(email("mine")))
        .await;
    assert_eq!(sent["log"]["providerName"], "Own mailbox");
    let out =
        w.h.records
            .all(ORG, "broadcast-messages", &q)
            .await
            .unwrap();
    let own = out.iter().find(|m| m.values["subject"] == "Mine").unwrap();
    assert_eq!(own.values["sendAs"], own.created_by.as_str());
    let (s, _) = w
        .call(&w.member, Method::POST, &path, Some(email("c9")))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // A lead that asked not to be contacted is refused.
    let quiet = w.lead(json!({ "name": "Quiet Cafe", "doNotContact": true, "contacts": [{ "name": "", "role": "", "phone": "+91 91234 56789", "whatsapp": "", "email": "q@quiet.in" }] })).await;
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{quiet}/email"),
            Some(json!({ "to": "q@quiet.in", "mode": "text", "subject": "Hi", "body": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_call_is_placed_through_integrations_ended_and_summarised() {
    let w = world(true).await;
    let id = w.lead(json!({})).await;
    let setup = w.ok(&w.member, Method::GET, "/calls/setup", None).await;
    assert_eq!(setup["providers"][0]["supportsHold"], false);
    assert!(setup["agentNumber"].is_null());
    let through = w
        .ok(&w.member, Method::GET, "/calls/connections", None)
        .await;
    assert_eq!(through["connections"], json!([]));
    assert!(through["reason"].is_string());
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/calls",
            Some(json!({ "lead": id, "to": "+91 98765 43210", "agentPhone": "" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let started = w.ok(&w.member, Method::POST, "/calls", Some(json!({ "lead": id, "to": "+91 98765 43210", "agentPhone": "+91 90000 00000", "contactName": "Asha", "connection": "c9" }))).await;
    let log = started["log"]["id"].as_str().unwrap().to_owned();
    assert_eq!(started["call"]["values"]["status"], "queued");
    assert_eq!(started["call"]["values"]["connection"], "c9");
    assert_eq!(started["log"]["live"], true);
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/calls",
            Some(json!({ "lead": id, "to": "+91 98765 43210", "agentPhone": "+91 90000 00000" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let active = w.ok(&w.member, Method::GET, "/calls/active", None).await;
    assert_eq!(active["call"]["id"], log);
    let setup = w.ok(&w.member, Method::GET, "/calls/setup", None).await;
    assert_eq!(setup["agentNumber"], "+91 90000 00000");
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/calls/{log}/control"),
            Some(json!({ "action": "MUTE" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e["error"].as_str().unwrap().contains("Mute and hold"));
    let ended = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/calls/{log}/control"),
            Some(json!({ "action": "END" })),
        )
        .await;
    assert_eq!(ended["status"], "COMPLETED");
    assert_eq!(ended["live"], false);
    // Nobody answers for the carrier here: the person hears that the phones still have to hang up.
    assert!(ended["warning"].is_string(), "{ended}");
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/calls/{log}/control"),
            Some(json!({ "action": "END" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let st = w
        .ok(&w.member, Method::GET, &format!("/calls/{log}"), None)
        .await;
    assert_eq!(st["status"], "COMPLETED");

    // The carrier says later how long they talked. The time its answer to our request took is not that.
    assert!(st["talkSeconds"].is_null(), "{st}");
    let call = started["log"]["record"].as_str().unwrap();
    let delivery = |values: Value| {
        let data = json!({ "id": "d1", "source": format!("crm.calls:{call}"), "values": values });
        Envelope::new(
            "integrations.deliveries.updated",
            "integrations",
            ORG,
            "system",
            0,
            data,
        )
    };
    for (values, talked) in [
        (
            json!({ "status": "completed", "durationMs": 241 }),
            json!(null),
        ),
        (
            json!({ "status": "failed", "durationMs": 9000 }),
            json!(null),
        ),
        (
            json!({ "status": "completed", "durationMs": 95000 }),
            json!(95),
        ),
    ] {
        w.h.send(delivery(values)).await;
        let log = w
            .ok(&w.member, Method::GET, &format!("/calls/{log}"), None)
            .await;
        assert_eq!(log["talkSeconds"], talked);
        assert!(log["phase"].is_null());
    }
    let priced = json!({ "status": "completed", "durationMs": 95000, "cost": 1.25, "currency": "INR", "fromNumber": "+919800000000" });
    w.h.send(delivery(priced)).await;
    let v = w
        .ok(&w.member, Method::GET, &format!("/calls/{log}"), None)
        .await;
    assert_eq!(
        (&v["costAmount"], &v["costCurrency"], &v["fromNumber"]),
        (&json!(1.25), &json!("INR"), &json!("+919800000000"))
    );
    for (said, phase, answered) in [
        ("agent-ringing", "AGENT_RINGING", false),
        ("customer-ringing", "CUSTOMER_RINGING", false),
        ("talking", "TALKING", true),
        ("else", "TALKING", true),
    ] {
        w.h.send(delivery(json!({ "status": "initiated", "phase": said })))
            .await;
        let log = w
            .ok(&w.member, Method::GET, &format!("/calls/{log}"), None)
            .await;
        assert_eq!(
            (&log["phase"], log["answeredAt"].is_string()),
            (&json!(phase), answered)
        );
    }

    // No recording: the transcript waits. A pasted transcript can be summarised.
    let t = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/comms/{log}/transcript"),
            Some(json!({})),
        )
        .await;
    assert_eq!(t["transcriptStatus"], "PENDING");
    let t = w.ok(&w.member, Method::PUT, &format!("/comms/{log}/transcript"), Some(json!({ "segments": [{ "seq": 1, "speaker": "AGENT", "text": "Hello" }, { "seq": 2, "speaker": "LEAD", "text": "Call me tomorrow" }] }))).await;
    assert_eq!(t["transcriptStatus"], "READY");
    assert!(
        t["transcript"]
            .as_str()
            .unwrap()
            .contains("Lead: Call me tomorrow")
    );

    let due = (chrono_like_now_plus_days(2)).to_string();
    let summary_path = format!("/comms/{log}/summary");
    let ask = w.call(
        &w.member,
        Method::POST,
        &summary_path,
        Some(json!({ "force": false })),
    );
    let answer = format!(
        r#"{{ "summary": "Asked for a call tomorrow.", "key_points": ["Busy today"], "sentiment": "POSITIVE", "outcome": "Call back", "follow_ups": ["Call tomorrow"], "follow_up_reminder": {{ "title": "Call Asha", "due_at": "{due}", "notes": "" }} }}"#
    );
    let reply = w.h.ai_reply(ORG, Ok(&answer), 40);
    let ((s, out), _) = tokio::join!(ask, reply);
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!(out["summary"]["status"], "READY");
    assert_eq!(out["summary"]["sentiment"], "POSITIVE");
    assert!(out["summary"]["reminderId"].is_string());
    // A second run without force keeps the READY summary and makes no second reminder.
    let again = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/comms/{log}/summary"),
            Some(json!({})),
        )
        .await;
    assert_eq!(again["summary"]["text"], "Asked for a call tomorrow.");
    let mut q = serde_json::Map::new();
    q.insert("lead".into(), json!(id));
    assert_eq!(
        w.h.records.all(ORG, "reminders", &q).await.unwrap().len(),
        1
    );
    let v = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    assert_eq!(v["counts"]["communications"], 1);
    w.h.drop().await;
}

/// An ISO time `days` from now (UTC), without a date library.
fn chrono_like_now_plus_days(days: i64) -> String {
    let ms = mongodb::bson::DateTime::now().timestamp_millis() + days * 86_400_000;
    mongodb::bson::DateTime::from_millis(ms)
        .try_to_rfc3339_string()
        .unwrap()
}

#[tokio::test]
async fn the_lead_page_mcp_tools_read_and_ask_before_reaching_people() {
    let w = world(false).await;
    let id = w.lead(json!({})).await;
    let mut mcp = w.h.mcp().await;
    let names: Vec<String> = mcp
        .tools()
        .await
        .into_iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for n in [
        "crm_get_lead_detail",
        "crm_lead_campaigns",
        "crm_list_lead_notes",
        "crm_add_lead_note",
        "crm_update_lead_note",
        "crm_delete_lead_note",
        "crm_list_communications",
        "crm_get_communication",
        "crm_request_transcript",
        "crm_save_call_transcript",
        "crm_summarize_communication",
        "crm_lead_email_options",
        "crm_render_template",
        "crm_send_lead_email",
        "crm_call_setup",
        "crm_start_call",
        "crm_control_call",
        "crm_call_status",
        "crm_active_call",
    ] {
        assert!(names.contains(&n.to_owned()), "{n} missing");
    }
    let full = mcp
        .call("crm_get_lead", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(full["detail"]["counts"]["contacts"], 1);
    let d = mcp
        .call("crm_get_lead_detail", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(d["lead"]["values"]["name"], "Blue Cafe");
    let n = mcp.call("crm_add_lead_note", json!({ "org": ORG, "reason": "Visit notes", "lead": id, "summary": "Visit", "bodyHtml": "<p>Met</p>" })).await.unwrap();
    let nid = n["id"].as_str().unwrap().to_owned();
    mcp.call("crm_update_lead_note", json!({ "org": ORG, "reason": "Fix", "lead": id, "id": nid, "summary": "Visit", "bodyHtml": "<p>Met them</p>" })).await.unwrap();
    assert!(
        mcp.call(
            "crm_delete_lead_note",
            json!({ "org": ORG, "reason": "Wrong lead", "lead": id, "id": nid })
        )
        .await
        .is_err()
    );
    mcp.call(
        "crm_delete_lead_note",
        json!({ "org": ORG, "reason": "Wrong lead", "confirm": true, "lead": id, "id": nid }),
    )
    .await
    .unwrap();
    let notes = mcp
        .call("crm_list_lead_notes", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(notes["logs"][0]["deleted"], true);

    let args = json!({ "org": ORG, "reason": "Follow up", "lead": id, "to": "asha@blue.in", "mode": "text", "subject": "Hi", "body": "Hello" });
    assert!(mcp.call("crm_send_lead_email", args.clone()).await.is_err());
    let mut confirmed = args;
    confirmed["confirm"] = json!(true);
    let sent = mcp.call("crm_send_lead_email", confirmed).await.unwrap();
    let log = sent["log"]["id"].as_str().unwrap().to_owned();
    let list = mcp
        .call(
            "crm_list_communications",
            json!({ "org": ORG, "lead": id, "type": "EMAIL" }),
        )
        .await
        .unwrap();
    assert_eq!(list["total"], 1);
    let one = mcp
        .call("crm_get_communication", json!({ "org": ORG, "id": log }))
        .await
        .unwrap();
    assert_eq!(one["subject"], "Hi");
    assert!(
        mcp.call(
            "crm_request_transcript",
            json!({ "org": ORG, "reason": "Need it", "id": log })
        )
        .await
        .is_err()
    );

    let setup = mcp
        .call("crm_call_setup", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(setup["configured"], true);
    let call_args = json!({ "org": ORG, "reason": "Asked to call", "lead": id, "to": "+91 98765 43210", "agentPhone": "+91 90000 00000" });
    assert!(mcp.call("crm_start_call", call_args.clone()).await.is_err());
    let mut confirmed = call_args;
    confirmed["confirm"] = json!(true);
    let started = mcp.call("crm_start_call", confirmed).await.unwrap();
    let call_log = started["log"]["id"].as_str().unwrap().to_owned();
    let active = mcp
        .call("crm_active_call", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(active["call"]["id"], call_log);
    let ended = mcp
        .call(
            "crm_control_call",
            json!({ "org": ORG, "reason": "Done", "id": call_log, "action": "END" }),
        )
        .await
        .unwrap();
    assert_eq!(ended["status"], "COMPLETED");
    let st = mcp
        .call("crm_call_status", json!({ "org": ORG, "id": call_log }))
        .await
        .unwrap();
    assert_eq!(st["ended"], true);
    let campaigns = mcp
        .call("crm_lead_campaigns", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(campaigns["summary"]["campaigns"], 0);
    let opts = mcp
        .call("crm_lead_email_options", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(opts["subject"], "Regarding Blue Cafe");
    w.h.drop().await;
}
