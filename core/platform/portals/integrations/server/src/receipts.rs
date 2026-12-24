//! What became of a message: providers post delivered, read and failed reports to the connection's address. Each is
//! matched to its delivery by the provider's message id; the delivery then changes as it did when it was sent, so
//! the portal that asked hears it through its usual reaction.
//!
//! Reports come repeated and out of order. A delivery only moves forward (sent, delivered, read), and a failure is
//! final. A report that is here before its delivery waits for it.

use crate::dispatch::MODULE;
use crate::oauth::value_str;
use crate::providers::Category;
use crate::store::{self, Conn};
use futures::TryStreamExt;
use mongodb::IndexModel;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde_json::{Map, Value, json};
use std::time::Duration;

/// Reports that no delivery has the id of yet.
const EARLY: &str = "_early_reports";
const EARLY_DAYS: u64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Sent,
    Delivered,
    Read,
    Failed,
    /// A call ended.
    Completed,
    /// Steps of a call that is not over: who rings, and that both talk.
    AgentRinging,
    CustomerRinging,
    Talking,
}

/// The steps in the order a call takes them.
const PHASES: [State; 3] = [State::AgentRinging, State::CustomerRinging, State::Talking];

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sent => "sent",
            Self::Delivered => "delivered",
            Self::Read => "read",
            Self::Failed => "failed",
            Self::Completed => "completed",
            Self::AgentRinging => "agent-ringing",
            Self::CustomerRinging => "customer-ringing",
            Self::Talking => "talking",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        [
            Self::Sent,
            Self::Delivered,
            Self::Read,
            Self::Failed,
            Self::Completed,
            Self::AgentRinging,
            Self::CustomerRinging,
            Self::Talking,
        ]
        .into_iter()
        .find(|x| x.as_str() == s)
    }
}

/// One report in one shape, whatever the provider's own is.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The provider's id of the message; some name it in two ways.
    pub refs: Vec<String>,
    pub state: State,
    /// Milliseconds since 1970.
    pub at: Option<i64>,
    pub reason: String,
    pub to: String,
    pub seconds: Option<i64>,
    /// WhatsApp: what the message was billed as.
    pub category: Option<&'static str>,
    /// The carrier's id of the agent's leg, which ends the call.
    pub call: String,
}

impl Report {
    fn new(refs: impl IntoIterator<Item = String>, state: State) -> Self {
        Self {
            refs: refs.into_iter().filter(|r| !r.is_empty()).collect(),
            state,
            at: None,
            reason: String::new(),
            to: String::new(),
            seconds: None,
            category: None,
            call: String::new(),
        }
    }

    fn billed(mut self, v: &Value) -> Self {
        self.category = crate::whatsapp::kind(&value_str(v));
        self
    }

    fn at(mut self, v: &Value) -> Self {
        self.at = millis(v);
        self
    }

    fn to(mut self, v: &Value) -> Self {
        self.to = match v {
            Value::Array(a) => a.first().map(value_str).unwrap_or_default(),
            v => value_str(v),
        };
        self
    }

    fn because(mut self, reason: String) -> Self {
        if self.state == State::Failed {
            self.reason = if reason.trim().is_empty() {
                "The provider gave no reason.".into()
            } else {
                reason.trim().to_owned()
            };
        }
        self
    }
}

/// The first of `keys` that holds something.
fn first(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .filter_map(|k| v.pointer(k))
        .map(value_str)
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// A time as seconds, milliseconds or RFC 3339 text.
pub fn millis(v: &Value) -> Option<i64> {
    let text = value_str(v);
    let text = text.trim();
    if let Ok(n) = text.parse::<f64>() {
        let ms = if n > 1e11 { n } else { n * 1000.0 };
        #[allow(clippy::cast_possible_truncation)]
        return (n > 0.0).then_some(ms as i64);
    }
    let text = text.replacen(' ', "T", 1);
    // Vonage, Plivo and Interakt leave the zone out: it is UTC.
    DateTime::parse_rfc3339_str(&text)
        .or_else(|_| DateTime::parse_rfc3339_str(format!("{text}Z")))
        .ok()
        .map(DateTime::timestamp_millis)
}

fn list(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        Value::Null => Vec::new(),
        one => vec![one.clone()],
    }
}

fn joined(parts: &[String]) -> String {
    let parts: Vec<&str> = parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect();
    parts.join(": ")
}

/// The reports in a provider's post, oldest first.
pub fn read(conn: &Conn, v: &Value) -> Vec<Report> {
    let mut found = match conn.provider.id.as_str() {
        "meta-whatsapp" | "wapi" => meta(v),
        "wati" => wati(v).into_iter().collect(),
        "gupshup" => gupshup(v),
        "interakt" => interakt(v).into_iter().collect(),
        "aisensy" => aisensy(v).into_iter().collect(),
        "twilio-sms" => twilio(v).into_iter().collect(),
        "twilio-voice" => twilio_call(v).into_iter().collect(),
        "plivo-voice" | "vobiz" => dialled(v).into_iter().collect(),
        "exotel" => call(v, "CallSid", "Status", "ConversationDuration")
            .into_iter()
            .collect(),
        "msg91" | "msg91-otp" => msg91(v),
        "vonage" => vonage(v).into_iter().collect(),
        "plivo-sms" => plivo(v).into_iter().collect(),
        "sendgrid" => list(v).iter().filter_map(sendgrid).collect(),
        "resend" => resend(v).into_iter().collect(),
        "postmark" => postmark(v).into_iter().collect(),
        "mailgun" => mailgun(v).into_iter().collect(),
        "brevo" => list(v).iter().filter_map(brevo).collect(),
        "postal" => postal(v).into_iter().collect(),
        _ => Vec::new(),
    };
    found.retain(|r| !r.refs.is_empty());
    found.sort_by_key(|r| r.at);
    found
}

/// Can this provider say what became of a message?
pub fn supported(provider: &str) -> bool {
    matches!(
        provider,
        "meta-whatsapp"
            | "wapi"
            | "wati"
            | "gupshup"
            | "interakt"
            | "aisensy"
            | "twilio-sms"
            | "twilio-voice"
            | "plivo-voice"
            | "vobiz"
            | "exotel"
            | "msg91"
            | "msg91-otp"
            | "vonage"
            | "plivo-sms"
            | "sendgrid"
            | "resend"
            | "postmark"
            | "mailgun"
            | "brevo"
            | "postal"
    )
}

/// Providers told with each message where to report it, so nothing has to be set up there.
pub fn told_per_message(provider: &str) -> bool {
    matches!(
        provider,
        "twilio-sms" | "twilio-voice" | "plivo-sms" | "plivo-voice" | "vobiz" | "vonage" | "exotel"
    )
}

fn meta(v: &Value) -> Vec<Report> {
    let mut out = Vec::new();
    for change in list(&v["entry"]).iter().flat_map(|e| list(&e["changes"])) {
        for s in list(&change["value"]["statuses"]) {
            let Some(state) = State::parse(&value_str(&s["status"])) else {
                continue;
            };
            let e = &s["errors"][0];
            out.push(
                // Gupshup passes Meta's reports on with its own id beside Meta's.
                Report::new([value_str(&s["id"]), value_str(&s["gs_id"])], state)
                    .at(&s["timestamp"])
                    .to(&s["recipient_id"])
                    .billed(&s["pricing"]["category"])
                    .because(joined(&[
                        first(e, &["/title", "/message", "/code"]),
                        first(e, &["/error_data/details"]),
                    ])),
            );
        }
    }
    out
}

fn wati(v: &Value) -> Option<Report> {
    let kind = value_str(&v["eventType"]);
    let state = if kind.contains("DELIVERED") {
        State::Delivered
    } else if kind.contains("READ") {
        State::Read
    } else if kind.contains("Failed") {
        State::Failed
    } else if kind.starts_with("templateMessageSent") || kind.starts_with("sessionMessageSent") {
        State::Sent
    } else {
        return None;
    };
    Some(
        Report::new(
            [
                value_str(&v["localMessageId"]),
                value_str(&v["whatsappMessageId"]),
                value_str(&v["id"]),
            ],
            state,
        )
        .at(&v["timestamp"])
        .to(&v["waId"])
        .because(first(v, &["/failedDetail", "/failedCode"])),
    )
}

fn gupshup(v: &Value) -> Vec<Report> {
    if v["entry"].is_array() {
        return meta(v);
    }
    if v["type"] != "message-event" {
        return Vec::new();
    }
    let p = &v["payload"];
    let Some(state) = State::parse(&value_str(&p["type"])) else {
        return Vec::new(); // "enqueued"
    };
    vec![
        Report::new([value_str(&p["gsId"]), value_str(&p["id"])], state)
            .at(if p["payload"]["ts"].is_null() {
                &v["timestamp"]
            } else {
                &p["payload"]["ts"]
            })
            .to(&p["destination"])
            .because(first(&p["payload"], &["/reason", "/code"])),
    ]
}

fn interakt(v: &Value) -> Option<Report> {
    let state = match value_str(&v["type"]).as_str() {
        "message_api_sent" => State::Sent,
        "message_api_delivered" => State::Delivered,
        "message_api_read" => State::Read,
        "message_api_failed" => State::Failed,
        _ => return None,
    };
    let m = &v["data"]["message"];
    let time = match state {
        State::Read => &m["seen_at_utc"],
        State::Delivered => &m["delivered_at_utc"],
        _ => &m["received_at_utc"],
    };
    Some(
        Report::new([value_str(&m["id"])], state)
            .at(if time.is_null() {
                &v["timestamp"]
            } else {
                time
            })
            .to(&v["data"]["customer"]["channel_phone_number"])
            .because(first(
                m,
                &["/channel_failure_reason", "/channel_error_code"],
            )),
    )
}

fn aisensy(v: &Value) -> Option<Report> {
    let data = &v["data"];
    let m = if data["message"].is_object() {
        &data["message"]
    } else if data.is_object() {
        data
    } else {
        v
    };
    let state = match first(m, &["/status", "/message_status"])
        .to_lowercase()
        .as_str()
    {
        "sent" => State::Sent,
        "delivered" => State::Delivered,
        "read" => State::Read,
        "failed" | "undelivered" => State::Failed,
        _ => return None,
    };
    let time = match state {
        State::Read => &m["read_at"],
        State::Delivered => &m["delivered_at"],
        _ => &m["sent_at"],
    };
    Some(
        Report::new(
            [
                value_str(&m["submitted_message_id"]),
                value_str(&m["messageId"]),
                value_str(&m["id"]),
            ],
            state,
        )
        .at(if time.is_null() {
            &v["created_at"]
        } else {
            time
        })
        .to(&m["phone_number"])
        .because(first(
            m,
            &[
                "/failureResponse/reason",
                "/failureResponse/message",
                "/failure_reason",
                "/failureResponse",
            ],
        )),
    )
}

fn twilio(v: &Value) -> Option<Report> {
    let state = match first(v, &["/MessageStatus", "/SmsStatus"]).as_str() {
        "sent" => State::Sent,
        "delivered" => State::Delivered,
        "read" => State::Read,
        "undelivered" | "failed" => State::Failed,
        _ => return None,
    };
    let code = value_str(&v["ErrorCode"]);
    let code = if code.is_empty() {
        code
    } else {
        format!("Twilio error {code}")
    };
    Some(
        Report::new([first(v, &["/MessageSid", "/SmsSid"])], state)
            .to(&v["To"])
            .because(joined(&[code, value_str(&v["ErrorMessage"])])),
    )
}

/// A leg that rings or was answered, as a step of the whole call. A call somebody made to the organization has none.
fn step(v: &Value, id: &str, status: &str, customer: bool) -> Option<Report> {
    if !customer
        && value_str(&v["Direction"])
            .to_lowercase()
            .starts_with("inbound")
    {
        return None;
    }
    let state = match (value_str(&v[status]).to_lowercase().as_str(), customer) {
        ("ringing", false) => State::AgentRinging,
        ("in-progress", false) | ("ringing", true) => State::CustomerRinging,
        ("in-progress", true) => State::Talking,
        _ => return None,
    };
    let id = value_str(&v[id]);
    let mut r = Report::new([id.clone()], state).to(&v["To"]);
    r.call = id;
    Some(r)
}

/// Twilio posts for both legs; the customer's names the agent's as its parent.
fn twilio_call(v: &Value) -> Option<Report> {
    let customer = !value_str(&v["ParentCallSid"]).is_empty();
    let id = if customer { "ParentCallSid" } else { "CallSid" };
    step(v, id, "CallStatus", customer).or_else(|| call(v, id, "CallStatus", "CallDuration"))
}

/// Plivo, and Vobiz after its manner: the agent's leg under `RequestUUID`; the customer's as what the dial of the
/// answer link came to, with that id in the address (`voice.rs`).
fn dialled(v: &Value) -> Option<Report> {
    let state = match value_str(&v["leg"]).as_str() {
        // The agent picked up and the carrier fetched the answer link.
        "agent" => State::CustomerRinging,
        "customer" => match value_str(&v["DialAction"]).to_lowercase().as_str() {
            "answer" | "connected" => State::Talking,
            "hangup"
                if value_str(&v["DialBLegDuration"])
                    .parse::<i64>()
                    .unwrap_or(0)
                    > 0 =>
            {
                State::Completed
            }
            _ => match value_str(&v["Event"]).as_str() {
                "DialAnswer" | "DialConnected" => State::Talking,
                _ => return None,
            },
        },
        "dial" => return call(v, "ref", "DialStatus", "DialBLegDuration"),
        _ => {
            return step(v, "RequestUUID", "CallStatus", false)
                .map(|mut r| {
                    let own = value_str(&v["CallUUID"]);
                    if !own.is_empty() {
                        r.call = own;
                    }
                    r
                })
                .or_else(|| call(v, "RequestUUID", "CallStatus", "Duration"));
        }
    };
    let mut r = Report::new([value_str(&v["ref"])], state).to(&v["To"]);
    r.call = value_str(&v["CallUUID"]);
    r.seconds = value_str(&v["DialBLegDuration"]).parse().ok();
    Some(r)
}

/// The end of a call.
fn call(v: &Value, id: &str, status: &str, seconds: &str) -> Option<Report> {
    let said = value_str(&v[status]).to_lowercase();
    let state = match said.as_str() {
        "completed" => State::Completed,
        "busy" | "no-answer" | "failed" | "canceled" | "timeout" | "cancel" => State::Failed,
        _ => return None,
    };
    let why = match said.as_str() {
        "busy" => "The line was busy.".to_owned(),
        "no-answer" | "timeout" => "Nobody answered.".to_owned(),
        "canceled" | "cancel" => "The call was cancelled.".to_owned(),
        _ => first(
            v,
            &["/HangupCauseName", "/ErrorMessage", "/SipResponseCode"],
        ),
    };
    let mut r = Report::new([value_str(&v[id]), value_str(&v["CallUUID"])], state)
        .to(&v["To"])
        .because(why);
    r.seconds = value_str(&v[seconds]).parse().ok();
    Some(r)
}

/// Older webhooks send a list as text in the form field `data`, each with a report per number; newer ones one flat
/// object.
fn msg91(v: &Value) -> Vec<Report> {
    let inner = v["data"]
        .as_str()
        .and_then(|s| serde_json::from_str::<Value>(s).ok());
    let rows = match (&inner, &v["data"]) {
        (Some(x), _) => list(x),
        (None, x) if x.is_array() || x.is_object() => list(x),
        _ => list(v),
    };
    let mut out = Vec::new();
    for row in rows {
        let id = first(&row, &["/requestId", "/request_id", "/reqId"]);
        let reports = if row["report"].is_null() {
            vec![row.clone()]
        } else {
            list(&row["report"])
        };
        for r in reports {
            let desc = first(&r, &["/desc", "/description", "/statusDescription"]);
            let state = match (
                value_str(&r["status"]).to_lowercase().as_str(),
                desc.to_lowercase().as_str(),
            ) {
                ("1" | "delivered", _) | (_, "delivered") => State::Delivered,
                // Taken or on its way.
                ("" | "0" | "5" | "8" | "pending" | "submitted" | "sent", _) => continue,
                _ => State::Failed,
            };
            out.push(
                Report::new([id.clone()], state)
                    .at(r
                        .get("deliveryTime")
                        .or_else(|| r.get("date"))
                        .unwrap_or(&Value::Null))
                    .to(r
                        .get("number")
                        .or_else(|| r.get("telNum"))
                        .unwrap_or(&Value::Null))
                    .because(joined(&[
                        desc,
                        first(&r, &["/failedReason", "/failureReason"]),
                    ])),
            );
        }
    }
    out
}

fn vonage(v: &Value) -> Option<Report> {
    let status = value_str(&v["status"]);
    let state = match status.as_str() {
        "accepted" => State::Sent,
        "delivered" => State::Delivered,
        "expired" | "failed" | "rejected" => State::Failed,
        _ => return None,
    };
    Some(
        Report::new([first(v, &["/messageId", "/message-id"])], state)
            .at(&v["message-timestamp"])
            .to(&v["msisdn"])
            .because(format!(
                "Vonage: {status} (error {})",
                value_str(&v["err-code"])
            )),
    )
}

fn plivo(v: &Value) -> Option<Report> {
    let state = match value_str(&v["Status"]).as_str() {
        "sent" => State::Sent,
        "delivered" => State::Delivered,
        "read" => State::Read,
        "undelivered" | "failed" | "rejected" => State::Failed,
        _ => return None,
    };
    Some(
        Report::new(
            [
                value_str(&v["MessageUUID"]),
                value_str(&v["ParentMessageUUID"]),
            ],
            state,
        )
        .at(&v["DeliveryReportTime"])
        .to(&v["To"])
        .because(format!("Plivo error {}", value_str(&v["ErrorCode"]))),
    )
}

fn sendgrid(v: &Value) -> Option<Report> {
    let state = match value_str(&v["event"]).as_str() {
        "delivered" => State::Delivered,
        // A mail app that loads every picture itself has read nothing.
        "open" if v["sg_machine_open"] != json!(true) => State::Read,
        "bounce" | "dropped" => State::Failed,
        _ => return None,
    };
    // "<id>.<server>.<…>": the send answered with the first part.
    let id = value_str(&v["sg_message_id"]);
    Some(
        Report::new([id.split('.').next().unwrap_or_default().to_owned()], state)
            .at(&v["timestamp"])
            .to(&v["email"])
            .because(first(v, &["/reason", "/response"])),
    )
}

fn resend(v: &Value) -> Option<Report> {
    let state = match value_str(&v["type"]).as_str() {
        "email.sent" => State::Sent,
        "email.delivered" => State::Delivered,
        "email.opened" => State::Read,
        "email.bounced" | "email.failed" => State::Failed,
        _ => return None,
    };
    let d = &v["data"];
    Some(
        Report::new([value_str(&d["email_id"])], state)
            .at(&v["created_at"])
            .to(&d["to"])
            .because(first(
                d,
                &["/bounce/message", "/failed/reason", "/bounce/type"],
            )),
    )
}

fn postmark(v: &Value) -> Option<Report> {
    let (state, time, to) = match value_str(&v["RecordType"]).as_str() {
        "Delivery" => (State::Delivered, "DeliveredAt", "Recipient"),
        "Open" => (State::Read, "ReceivedAt", "Recipient"),
        // Postmark goes on trying after these.
        "Bounce"
            if !matches!(
                value_str(&v["Type"]).as_str(),
                "Transient" | "AutoResponder" | "AddressChange" | "Subscribe" | "Unsubscribe"
            ) =>
        {
            (State::Failed, "BouncedAt", "Email")
        }
        _ => return None,
    };
    Some(
        Report::new([value_str(&v["MessageID"])], state)
            .at(&v[time])
            .to(&v[to])
            .because(first(v, &["/Description", "/Details", "/Type"])),
    )
}

/// An email's own id, as it is in the header and as some APIs answer with it.
fn message_id(id: String) -> [String; 2] {
    let bare = id.trim().trim_matches(['<', '>']).to_owned();
    if bare.is_empty() {
        return [String::new(), String::new()];
    }
    [format!("<{bare}>"), bare]
}

fn mailgun(v: &Value) -> Option<Report> {
    let e = &v["event-data"];
    let state = match value_str(&e["event"]).as_str() {
        "delivered" => State::Delivered,
        "opened" => State::Read,
        "failed" if e["severity"] != "temporary" => State::Failed,
        "rejected" => State::Failed,
        _ => return None,
    };
    Some(
        Report::new(
            message_id(value_str(&e["message"]["headers"]["message-id"])),
            state,
        )
        .at(&e["timestamp"])
        .to(&e["recipient"])
        .because(first(
            e,
            &[
                "/delivery-status/message",
                "/delivery-status/description",
                "/reject/reason",
                "/reason",
            ],
        )),
    )
}

fn brevo(v: &Value) -> Option<Report> {
    let state = match value_str(&v["event"]).as_str() {
        "request" => State::Sent,
        "delivered" => State::Delivered,
        "opened" | "unique_opened" => State::Read,
        "hard_bounce" | "soft_bounce" | "blocked" | "invalid_email" | "error" => State::Failed,
        _ => return None,
    };
    Some(
        Report::new(message_id(value_str(&v["message-id"])), state)
            .at(if v["ts_event"].is_null() {
                &v["ts"]
            } else {
                &v["ts_event"]
            })
            .to(&v["email"])
            .because(value_str(&v["reason"])),
    )
}

fn postal(v: &Value) -> Option<Report> {
    let p = &v["payload"];
    let (state, m) = match value_str(&v["event"]).as_str() {
        // Sent on to the receiving mail server, which took it.
        "MessageSent" => (State::Delivered, &p["message"]),
        "MessageLoaded" => (State::Read, &p["message"]),
        "MessageDeliveryFailed" | "MessageHeld" => (State::Failed, &p["message"]),
        "MessageBounced" => (State::Failed, &p["original_message"]),
        _ => return None,
    };
    Some(
        Report::new(message_id(value_str(&m["message_id"])), state)
            .at(&v["timestamp"])
            .to(&m["to"])
            .because(joined(&[value_str(&p["details"]), value_str(&p["output"])])),
    )
}

/// What happened to the reports of one post.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    /// Their delivery is known.
    pub matched: usize,
    /// No delivery has that id: sent elsewhere, or not written yet.
    pub unknown: usize,
}

pub async fn init(db: &mongodb::Database) -> mongodb::error::Result<()> {
    let early = db.collection::<Document>(EARLY);
    early
        .create_index(
            IndexModel::builder()
                .keys(doc! { "expireAt": 1 })
                .options(IndexOptions::builder().expire_after(Duration::ZERO).build())
                .build(),
        )
        .await?;
    early
        .create_index(
            IndexModel::builder()
                .keys(doc! { "connection": 1, "refs": 1 })
                .build(),
        )
        .await?;
    db.collection::<Document>(MODULE)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "values.reference": 1 })
                .build(),
        )
        .await?;
    Ok(())
}

/// Writes each report on its delivery.
pub async fn apply(records: &Records, conn: &Conn, reports: &[Report]) -> ApiResult<Tally> {
    let mut tally = Tally::default();
    for r in reports {
        if write(records, conn, r).await? {
            tally.matched += 1;
            continue;
        }
        tally.unknown += 1;
        keep(records, conn, r).await?;
        // The delivery may have been written in this very moment.
        if write(records, conn, r).await? {
            settled(records, conn, &r.refs).await?;
            tally.unknown -= 1;
            tally.matched += 1;
        }
    }
    Ok(tally)
}

async fn keep(records: &Records, conn: &Conn, r: &Report) -> ApiResult<()> {
    let key = format!("{}|{}|{}", conn.id, r.refs.join("|"), r.state.as_str());
    let until = DateTime::from_system_time(
        std::time::SystemTime::now() + Duration::from_secs(EARLY_DAYS * 86_400),
    );
    records
        .db
        .collection::<Document>(EARLY)
        .update_one(
            doc! { "_id": key },
            doc! { "$setOnInsert": {
                "org": &conn.org, "connection": &conn.id, "refs": &r.refs, "state": r.state.as_str(),
                "at": r.at.unwrap_or_else(|| DateTime::now().timestamp_millis()), "reason": &r.reason,
                "seconds": r.seconds, "category": r.category, "call": &r.call, "expireAt": until,
            } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

async fn settled(records: &Records, conn: &Conn, refs: &[String]) -> ApiResult<()> {
    records
        .db
        .collection::<Document>(EARLY)
        .delete_many(doc! { "connection": &conn.id, "refs": { "$in": refs } })
        .await?;
    Ok(())
}

/// Reports that came before the delivery `reference` was written.
pub async fn settle(records: &Records, conn: &Conn, reference: &str) -> ApiResult<()> {
    if reference.is_empty() {
        return Ok(());
    }
    let rows: Vec<Document> = records
        .db
        .collection::<Document>(EARLY)
        .find(doc! { "org": &conn.org, "connection": &conn.id, "refs": reference })
        .sort(doc! { "at": 1 })
        .await?
        .try_collect()
        .await?;
    if rows.is_empty() {
        return Ok(());
    }
    for d in &rows {
        let Some(state) = State::parse(d.get_str("state").unwrap_or_default()) else {
            continue;
        };
        let mut r = Report::new([reference.to_owned()], state);
        r.at = d.get_i64("at").ok();
        r.reason = d.get_str("reason").unwrap_or_default().to_owned();
        r.seconds = d.get_i64("seconds").ok();
        r.call = d.get_str("call").unwrap_or_default().to_owned();
        r.category = d.get_str("category").ok().and_then(crate::whatsapp::kind);
        write(records, conn, &r).await?;
    }
    settled(records, conn, &[reference.to_owned()]).await
}

/// Writes a report on its delivery; false when there is none.
async fn write(records: &Records, conn: &Conn, r: &Report) -> ApiResult<bool> {
    let rows: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "orgId": &conn.org, "deletedAt": Bson::Null, "values.reference": { "$in": &r.refs },
            "$or": [{ "values.connectionId": &conn.id }, { "values.connectionId": Bson::Null, "values.connection": &conn.name }] })
        .limit(5)
        .await?
        .try_collect()
        .await?;
    for d in &rows {
        let mut row = RecordView::from_doc(d);
        // Two reports of one message may arrive at the same moment.
        for _ in 0..5 {
            let Some(values) = after(&row.values, r, conn.provider.category) else {
                break;
            };
            let actor = Actor {
                email: "integrations@events".into(),
                hops: 0,
            };
            match records
                .update(&conn.org, MODULE, &row.id, &values, row.version, &actor)
                .await?
            {
                Outcome::Conflict(now) => row = now,
                _ => break,
            }
        }
    }
    Ok(!rows.is_empty())
}

/// The delivery after a report, or nothing when the report tells nothing new.
pub fn after(
    values: &Map<String, Value>,
    r: &Report,
    category: Category,
) -> Option<Map<String, Value>> {
    let now = values
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let empty = |k: &str| values.get(k).is_none_or(Value::is_null);
    let at = r.at.map_or_else(DateTime::now, DateTime::from_millis);
    let at = json!(at.try_to_rfc3339_string().unwrap_or_default());
    let mut out = values.clone();
    // The provider knows best what it bills.
    let billed = r
        .category
        .filter(|c| values.get("category").and_then(Value::as_str) != Some(c));
    if let Some(c) = billed {
        out.insert("category".into(), json!(c));
    }
    if let Some(step) = PHASES.iter().position(|p| *p == r.state) {
        let at = values.get("phase").and_then(Value::as_str);
        let at = PHASES.iter().position(|p| Some(p.as_str()) == at);
        if now != "initiated" || at.is_some_and(|at| at >= step) {
            return None;
        }
        out.insert("phase".into(), json!(r.state.as_str()));
        if !r.call.is_empty() {
            out.insert("callId".into(), json!(r.call));
        }
        return Some(out);
    }
    // The end came without the length of the talk, and here it is.
    if now == "completed" && r.state == State::Completed {
        let s = r.seconds.filter(|_| empty("durationMs"))?;
        out.insert("durationMs".into(), json!(s * 1000));
        return Some(out);
    }
    let forward = match (now, r.state) {
        ("sent", State::Delivered | State::Read | State::Failed)
        | ("delivered", State::Read)
        | ("initiated", State::Completed | State::Failed) => true,
        // A mail server may take an email and return it later; a phone does not.
        ("delivered", State::Failed) if category == Category::Email => true,
        // The delivered report of a message that was read already: only its time is news.
        ("read", State::Delivered) if empty("deliveredAt") => false,
        _ => return billed.map(|_| out),
    };
    match r.state {
        State::Delivered => {
            out.insert("deliveredAt".into(), at);
        }
        State::Read => {
            out.insert("readAt".into(), at);
        }
        State::Failed => {
            out.insert("error".into(), json!(crate::http::truncate(&r.reason, 400)));
        }
        _ => {}
    }
    if let Some(s) = r.seconds {
        out.insert("durationMs".into(), json!(s * 1000));
    }
    if forward {
        out.insert("status".into(), json!(r.state.as_str()));
    }
    Some(out)
}

/// The connection that a delivery went through, for [`settle`].
pub async fn settle_for(records: &Records, conn: &Conn, reference: &str) {
    if let Err(e) = settle(records, conn, reference).await {
        tracing::warn!(org = %conn.org, error = %e.message, "reading early reports failed");
    }
}

/// When a connection last heard from its provider.
pub async fn heard(records: &Records, id: &str) -> ApiResult<()> {
    store::coll(&records.db)
        .update_one(
            doc! { "_id": id },
            doc! { "$set": { "inbound.lastAt": store::now() } },
        )
        .await?;
    Ok(())
}
