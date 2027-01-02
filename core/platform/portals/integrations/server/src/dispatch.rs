//! Other portals ask Integrations to send by saving a record with status "queued": a message of Communications, a
//! workflow or a WhatsApp agent, a Slack message or OTP request, a CRM call or a Marketing post. Integrations picks the organization's connection for that channel, sends, and writes a
//! delivery whose `source` is the request; the requesting portal's reaction copies the result back.

use crate::Integrations;
use crate::adapters::{Choice, Options, Outbound, PostExtra};
use crate::ai::{self, Answer, Ask};
use crate::ai_catalogue;
use crate::ai_defaults;
use crate::ai_limits;
use crate::lookups::{self, Fault};
use crate::oauth::value_str;
use crate::providers;
use crate::push;
use crate::store::{self, Status};
use crate::template_shape::given;
use crate::{sends, services, services_tools, truecaller};
use mongodb::bson::{Document, doc};
use portal_engine::catalog::catalog;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::reactions::source_ref;
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};

pub const MODULE: &str = "deliveries";

/// (portal, module) whose records request a send; the portal may still change or delete them.
pub const REQUESTS: [(&str, &str); 7] = [
    ("communications", "messages"),
    ("workflows", "messages"),
    ("agents", "messages"),
    ("communications", "slack-messages"),
    ("communications", "otp-logs"),
    ("crm", "calls"),
    ("marketing", "posts"),
];

/// Tech's requests: asked once and never changed.
const TECH: (&str, &str) = ("tech", "slack-messages");
const TECH_ASKS: &str = "tech.slack-messages.created";

/// Every portal's questions to a model (`portal_engine::ai`).
pub const AI_REQUESTS: &str = "*.ai-requests.created";
/// The answer to one, for the portal that asked.
pub const AI_ANSWER: &str = "integrations.ai-answers.created";
/// No portal waits longer than this for an answer, so an older question (the portal or the queue was down) is not
/// asked any more: it would cost money and nobody would read it.
const AI_STALE_MS: i64 = 120_000;

/// Every portal's questions to a search or checking service (`portal_engine::lookups`).
pub const LOOKUPS: &str = "*.lookup-requests.created";
pub const LOOKUP_ANSWER: &str = "integrations.lookup-answers.created";
/// Portals wait 70 seconds for a lookup.
const LOOKUP_STALE_MS: i64 = 65_000;

pub fn bindings() -> Vec<String> {
    REQUESTS
        .iter()
        .flat_map(|(p, m)| ["created", "updated", "deleted"].map(|a| format!("{p}.{m}.{a}")))
        .chain([
            TECH_ASKS.to_owned(),
            AI_REQUESTS.to_owned(),
            LOOKUPS.to_owned(),
            crate::shipping::REQUESTS.to_owned(),
            crate::payments::REQUESTS.to_owned(),
            crate::social::REMOVALS.to_owned(),
            crate::social_work::REQUESTS.to_owned(),
            crate::asks::REQUESTS.to_owned(),
            crate::requests_in::REQUESTS.to_owned(),
            crate::inbound::SNAPSHOT.to_owned(),
        ])
        .collect()
}

/// What to send and through which slot's connection.
#[derive(Debug, PartialEq)]
pub struct Plan {
    pub channel: &'static str,
    /// The slot whose default connection sends ("whatsapp", "otp", "linkedin").
    pub slot: &'static str,
    pub recipient: String,
    pub summary: String,
    pub outbound: Outbound,
}

impl PartialEq for Outbound {
    fn eq(&self, other: &Self) -> bool {
        format!("{self:?}") == format!("{other:?}")
    }
}

/// What a portal asks, while it still waits for an answer.
pub fn queued(ev: &Envelope) -> Option<Map<String, Value>> {
    let values = ev.data.get("values")?.as_object()?;
    (s(values, "status") == "queued").then(|| values.clone())
}

fn s(values: &Map<String, Value>, key: &str) -> String {
    values
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Email addresses in a list, or in a text with commas, semicolons or lines between them.
fn addresses(values: &Map<String, Value>, key: &str, what: &str) -> Result<Vec<String>, String> {
    let given: Vec<String> = match values.get(key) {
        Some(Value::Array(a)) => a.iter().map(value_str).collect(),
        Some(v) => value_str(v)
            .split([',', ';', '\n'])
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    };
    let mut out: Vec<String> = Vec::new();
    for a in given.iter().map(|a| a.trim()).filter(|a| !a.is_empty()) {
        // "Asha <asha@example.com>" is the address inside.
        let address = a
            .rsplit_once('<')
            .map_or(a, |(_, r)| r.trim_end_matches('>'))
            .trim();
        let good = address.len() <= 254
            && address
                .split_once('@')
                .is_some_and(|(l, d)| !l.is_empty() && d.contains('.') && !d.contains('@'))
            && !address
                .contains(|c: char| c.is_whitespace() || c.is_control() || "<>,\"".contains(c));
        if !good {
            return Err(format!("{what}: \"{a}\" is not an email address."));
        }
        if !out.iter().any(|o| o.eq_ignore_ascii_case(address)) {
            out.push(address.to_owned());
        }
    }
    if out.len() > 50 {
        return Err(format!("{what} takes at most 50 addresses."));
    }
    Ok(out)
}

/// The addresses of the files to attach: a list (of addresses, or of objects with a `url`), the same as JSON text,
/// or one per line.
fn links(v: Option<&Value>) -> Vec<String> {
    let read = |v: &Value| match v {
        Value::Object(o) => o.get("url").map(value_str).unwrap_or_default(),
        v => value_str(v),
    };
    let list = match v {
        Some(Value::Array(a)) => a.iter().map(read).collect(),
        Some(Value::String(t)) => match serde_json::from_str(t) {
            Ok(Value::Array(a)) => a.iter().map(read).collect(),
            _ => lines(t),
        },
        _ => Vec::new(),
    };
    list.into_iter()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Names of accounts without their `@`: a list, or a text with commas between them.
fn handles(v: Option<&Value>) -> Vec<String> {
    let all: Vec<String> = match v {
        Some(Value::Array(a)) => a.iter().map(value_str).collect(),
        Some(v) => value_str(v).split(',').map(str::to_owned).collect(),
        None => Vec::new(),
    };
    all.iter()
        .map(|h| h.trim().trim_start_matches('@').to_owned())
        .filter(|h| !h.is_empty())
        .collect()
}

/// Message ids as an email header takes them: only `<id@host>` parts, the newest ones when there are many.
fn message_ids(values: &Map<String, Value>, key: &str, most: usize) -> String {
    let raw = s(values, key);
    let good = |id: &&str| {
        id.len() <= 300
            && id.starts_with('<')
            && id.ends_with('>')
            && id.contains('@')
            && id.chars().all(|c| c.is_ascii_graphic())
    };
    let ids: Vec<&str> = raw.split_whitespace().filter(good).collect();
    ids[ids.len().saturating_sub(most)..].join(" ")
}

fn email_options(values: &Map<String, Value>) -> Result<Options, String> {
    let unsubscribe = s(values, "unsubscribeUrl");
    if !unsubscribe.is_empty()
        && !url::Url::parse(&unsubscribe).is_ok_and(|u| u.scheme() == "https")
    {
        return Err("The unsubscribe address must start with https://.".into());
    }
    let mut reply_to = addresses(values, "replyTo", "Reply to")?;
    if reply_to.len() > 1 {
        return Err("Reply to takes one address.".into());
    }
    Ok(Options {
        cc: addresses(values, "cc", "CC")?,
        bcc: addresses(values, "bcc", "BCC")?,
        reply_to: reply_to.pop().unwrap_or_default(),
        in_reply_to: message_ids(values, "inReplyTo", 1),
        references: message_ids(values, "references", 20),
        links: links(values.get("attachments")),
        unsubscribe,
        ..Options::default()
    })
}

/// A WhatsApp message with buttons, a list or a file, when the request has one.
fn rich(to: &str, body: &str, values: &Map<String, Value>) -> Result<Option<Outbound>, String> {
    let choice = |v: &Value| Choice {
        id: value_str(&v["id"]),
        title: value_str(&v["title"]).trim().to_owned(),
        description: value_str(&v["description"]).trim().to_owned(),
    };
    let choices = |v: Option<&Value>| -> Vec<Choice> {
        v.and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(choice)
                    .filter(|c| !c.title.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    };
    let buttons = choices(values.get("buttons"));
    let list = values.get("list").unwrap_or(&Value::Null);
    let rows = choices(list.get("rows"));
    let media_url = Some(s(values, "mediaUrl")).filter(|u| !u.is_empty());
    if buttons.is_empty() && rows.is_empty() && media_url.is_none() {
        return Ok(None);
    }
    if buttons.len() > 3 {
        return Err("WhatsApp shows at most 3 buttons: use a list.".into());
    }
    if rows.len() > 10 {
        return Err("A WhatsApp list has at most 10 rows.".into());
    }
    if body.is_empty() && media_url.is_none() {
        return Err("Write the text above the buttons.".into());
    }
    Ok(Some(Outbound::Rich {
        to: to.to_owned(),
        body: body.to_owned(),
        buttons,
        list_button: Some(value_str(&list["button"]))
            .filter(|b| !b.trim().is_empty())
            .unwrap_or_else(|| "Choose".into()),
        rows,
        media_url,
    }))
}

/// A message to a channel of the chat workspace.
fn slack_plan(channel: &str, title: &str, body: String, options: Options) -> Plan {
    Plan {
        channel: "slack",
        slot: "chat",
        summary: if title.is_empty() {
            crate::http::truncate(&body, 80)
        } else {
            title.to_owned()
        },
        recipient: channel.to_owned(),
        outbound: Outbound::Message {
            to: channel.to_owned(),
            subject: title.to_owned(),
            body,
            template: None,
            params: Vec::new(),
            options: Box::new(options),
        },
    }
}

/// Reads a request record. An error is shown on the delivery and copied back to the request.
pub fn plan(portal: &str, module: &str, values: &Map<String, Value>) -> Result<Plan, String> {
    match (portal, module) {
        ("workflows", "messages") if s(values, "channel") == "slack" => Ok(slack_plan(
            &s(values, "recipient"),
            &s(values, "subject"),
            s(values, "body"),
            Options::default(),
        )),
        ("communications" | "workflows" | "agents", "messages") => {
            let channel = match s(values, "channel").as_str() {
                "email" => "email",
                "sms" => "sms",
                "whatsapp" => "whatsapp",
                other => return Err(format!("Unknown channel \"{other}\".")),
            };
            let to = s(values, "recipient");
            let template = Some(s(values, "template")).filter(|t| !t.is_empty());
            let body = s(values, "body");
            if channel == "whatsapp"
                && template.is_none()
                && let Some(rich) = rich(&to, &body, values)?
            {
                return Ok(Plan {
                    channel,
                    slot: channel,
                    recipient: to,
                    summary: crate::http::truncate(&body, 80),
                    outbound: rich,
                });
            }
            let mut options = match channel {
                "email" => email_options(values)?,
                "whatsapp" => Options {
                    language: s(values, "templateLanguage"),
                    media_url: Some(s(values, "mediaUrl")).filter(|u| !u.is_empty()),
                    ..Options::default()
                },
                _ => Options::default(),
            };
            let mut params = Vec::new();
            if template.is_some() {
                // Values given one by one, else one per line of the text.
                let given = given(values.get("variables"));
                params = given.list;
                if channel == "whatsapp" {
                    options.named = given.named;
                }
                if params.is_empty() && options.named.is_empty() {
                    params = lines(&body);
                }
            }
            Ok(Plan {
                channel,
                slot: channel,
                // A message with a code in it (its sender says so) is never told by its text.
                summary: if values.get("secret") == Some(&json!(true)) {
                    "Private message".into()
                } else if s(values, "subject").is_empty() {
                    crate::http::truncate(&body, 80)
                } else {
                    s(values, "subject")
                },
                recipient: to.clone(),
                outbound: Outbound::Message {
                    to,
                    subject: s(values, "subject"),
                    body,
                    template,
                    params,
                    options: Box::new(options),
                },
            })
        }
        ("communications" | "tech", "slack-messages") => {
            let options = Options {
                link: s(values, "link"),
                thread: s(values, "thread"),
                sender: s(values, "senderName"),
                icon: s(values, "senderIcon"),
                layout: crate::slack::layout(&s(values, "layout"))?,
                ..Options::default()
            };
            Ok(slack_plan(
                &s(values, "channel"),
                &s(values, "title"),
                s(values, "text"),
                options,
            ))
        }
        ("communications", "otp-logs") => {
            let to = s(values, "identifier");
            if to.is_empty() {
                return Err("Add the phone number the code goes to.".into());
            }
            Ok(Plan {
                channel: "otp",
                slot: "otp",
                summary: format!("Sign-in code to {to}"),
                recipient: to.clone(),
                outbound: Outbound::Message {
                    to,
                    subject: String::new(),
                    body: String::new(),
                    template: None,
                    params: Vec::new(),
                    options: Box::default(),
                },
            })
        }
        ("crm", "calls") => {
            let (to, agent) = (s(values, "phone"), s(values, "agentPhone"));
            if agent.is_empty() {
                return Err("Add the agent's phone: it rings first, then the customer.".into());
            }
            Ok(Plan {
                channel: "call",
                slot: "voice",
                summary: format!("Call {}", s(values, "contact")),
                recipient: to.clone(),
                outbound: Outbound::Call { to, agent },
            })
        }
        ("marketing", "posts") => {
            let network = s(values, "network");
            let slot = match network.as_str() {
                "facebook" => "facebook",
                "instagram" => "instagram",
                "threads" => "threads",
                "linkedin" => "linkedin",
                "x" => "x",
                "youtube" => "youtube",
                other => return Err(format!("Unknown network \"{other}\".")),
            };
            let opt = |k: &str| Some(s(values, k)).filter(|v| !v.is_empty());
            Ok(Plan {
                channel: "post",
                slot,
                summary: if s(values, "title").is_empty() {
                    crate::http::truncate(&s(values, "text"), 80)
                } else {
                    s(values, "title")
                },
                recipient: network,
                outbound: Outbound::Post {
                    text: s(values, "text"),
                    title: s(values, "title"),
                    media_url: opt("mediaUrl"),
                    link: opt("link"),
                    extra: Box::new(PostExtra {
                        format: s(values, "format"),
                        media: links(values.get("mediaUrls")),
                        first_comment: s(values, "firstComment"),
                        alt_text: s(values, "altText"),
                        collaborators: handles(values.get("collaborators")),
                        settings: serde_json::from_value(Value::Object(values.clone()))
                            .unwrap_or_default(),
                    }),
                },
            })
        }
        _ => Err("Not a send request.".into()),
    }
}

/// The one connection that sends for a slot: one kept for the requesting portal alone, when the organization chose
/// portals for it, else the slot's default. It must be switched on and working; anything else is an error the
/// person can act on, and no other connection stands in.
pub async fn pick(
    records: &Records,
    org: &str,
    portal: &str,
    requester: &str,
    slot: &str,
) -> Result<Document, String> {
    let name = providers::slot_name(slot);
    let own = store::coll(&records.db)
        .find_one(doc! { "org": org, "slot": slot, "portals": portal, "active": { "$ne": false } })
        .sort(doc! { "isDefault": -1, "createdAt": 1, "_id": 1 })
        .await
        .map_err(|e| e.to_string())?;
    if let Some(d) = own {
        usable(&d, portal, requester, &name)?;
        return Ok(d);
    }
    let d = store::coll(&records.db)
        .find_one(doc! { "org": org, "slot": slot, "isDefault": true })
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("No default {name} connection: choose one in Integrations."))?;
    usable(&d, portal, requester, &format!("default {name}"))?;
    Ok(d)
}

/// The connection a request names (an answer goes out from the number it was written to), under the same conditions.
pub async fn pick_named(
    records: &Records,
    org: &str,
    portal: &str,
    requester: &str,
    slot: &str,
    id: &str,
) -> Result<Document, String> {
    let name = providers::slot_name(slot);
    let d = store::coll(&records.db)
        .find_one(doc! { "_id": id, "org": org, "slot": slot })
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| {
            format!("The {name} connection this message goes through is no longer in Integrations.")
        })?;
    usable(&d, portal, requester, &name)?;
    Ok(d)
}

/// Is a connection switched on, working and shared with the portal? `what` names it in the reason it is not.
pub fn usable(d: &Document, portal: &str, requester: &str, what: &str) -> Result<(), String> {
    let label = d.get_str("name").unwrap_or_default();
    if !d.get_bool("active").unwrap_or(true) {
        return Err(format!(
            "The {what} connection \"{label}\" is switched off in Integrations."
        ));
    }
    if d.get_str("status").unwrap_or_default() != Status::Connected.as_str() {
        let why = d.get_str("statusMessage").unwrap_or("it needs attention");
        return Err(format!(
            "The {what} connection \"{label}\" is not working: {why}"
        ));
    }
    let portals = d.get_array("portals").map(Vec::len).unwrap_or(0);
    let shared = d
        .get_array("portals")
        .is_ok_and(|a| a.iter().any(|p| p.as_str() == Some(portal)));
    if portals > 0 && !shared {
        return Err(format!(
            "The {what} connection \"{label}\" is not shared with {requester}."
        ));
    }
    Ok(())
}

pub fn now_iso() -> String {
    mongodb::bson::DateTime::now()
        .try_to_rfc3339_string()
        .unwrap_or_default()
}

/// What a delivery of a module is, before its request was read.
pub fn channel_of(module: &str) -> &'static str {
    match module {
        "calls" => "call",
        "posts" => "post",
        "slack-messages" => "slack",
        "otp-logs" => "otp",
        "customer-notifications" => "push",
        _ => "email",
    }
}

pub async fn handle(ext: &Integrations, records: &Records, ev: &Envelope) -> Result<(), String> {
    let mut parts = ev.kind.split('.');
    let (Some(portal), Some(module), Some(action)) = (parts.next(), parts.next(), parts.next())
    else {
        return Ok(());
    };
    let push = (portal, module, action) == ("marketing", push::MODULE, "created");
    if !push && !REQUESTS.contains(&(portal, module)) && (portal, module) != TECH {
        return Ok(());
    }
    let source = source_ref(ev).ok_or("the event has no record id")?;
    let org = ev.org_id.as_str();
    let values = ev
        .data
        .get("values")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if push && !push::has_device(records, org, &values).await? {
        return Ok(());
    }
    let queued = push || s(&values, "status") == "queued";
    let changed = ev
        .data
        .get("changed")
        .and_then(Value::as_array)
        .is_some_and(|c| c.iter().any(|k| k == "status"));
    match action {
        "created" if queued => {}
        "updated" if queued && changed => {}
        "deleted" => return sends::cancel(records, org, &source).await,
        "updated" if changed => return sends::cancel(records, org, &source).await,
        _ => return Ok(()),
    }
    let existing = records
        .find_by_source(org, MODULE, &source)
        .await
        .map_err(|e| e.message)?;
    if existing.as_ref().is_some_and(|d| {
        !matches!(
            d.values.get("status").and_then(Value::as_str),
            Some("failed" | "cancelled")
        )
    }) {
        return Ok(()); // already sent, or waiting for its next try
    }
    // A video is minutes on its way before its delivery is written: asked for again meanwhile, it is not sent twice.
    if sends::on_its_way(records, org, &source).await? {
        return Ok(());
    }
    let job = sends::Job {
        id: ev.id.clone(),
        org: org.to_owned(),
        portal: portal.to_owned(),
        module: module.to_owned(),
        source,
        hops: ev.hops,
        values,
        attempt: 1,
    };
    // A network reads a video for minutes: nothing else waits for it.
    if push || (module == "posts" && crate::social::slow(&job.values)) {
        return sends::aside(ext, records, job).await;
    }
    sends::first(ext, records, job).await
}

/// Sends an answer back to the portal that asked: `source` is its question.
pub async fn reply(
    records: &Records,
    ev: &Envelope,
    kind: &str,
    source: &str,
    title: &str,
    values: Value,
) -> Result<(), String> {
    let back = Envelope::new(
        kind,
        "integrations",
        &ev.org_id,
        "integrations@events",
        ev.hops + 1,
        json!({ "id": uuid::Uuid::new_v4().simple().to_string(), "title": title, "values": values, "changed": [], "source": source }),
    );
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(back.outbox_doc())
        .await
        .map_err(|e| e.to_string())?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// Is the event a portal's question to a model?
pub fn is_ai_request(ev: &Envelope) -> bool {
    ev.kind == format!("{}.ai-requests.created", ev.source)
}

/// The question in the request's values.
/// `values.ask` is there when a person picked the model or sent pictures along; it then holds the text too.
pub fn question(values: &Map<String, Value>) -> Result<Ask, String> {
    let own = values.get("ask").and_then(Value::as_object);
    let pictures = own.and_then(|a| a.get("images")).cloned();
    let ask = Ask {
        system: s(values, "system"),
        prompt: s(own.unwrap_or(values), "prompt"),
        model: s(values, "model"),
        max_tokens: values
            .get("maxTokens")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok()),
        pictures: pictures.map_or_else(
            || Ok(Vec::new()),
            |v| serde_json::from_value(v).map_err(|_| "The pictures could not be read."),
        )?,
    };
    if ask.prompt.is_empty() {
        return Err("The question is empty.".into());
    }
    Ok(ask)
}

pub fn age_ms(ev: &Envelope) -> i64 {
    mongodb::bson::DateTime::parse_rfc3339_str(&ev.occurred_at).map_or(0, |at| {
        mongodb::bson::DateTime::now().timestamp_millis() - at.timestamp_millis()
    })
}

/// The model a person picked for one question: the connection's own, or one its list says can be used.
async fn chosen(records: &Records, conn: &store::Conn, model: &str) -> Result<(), String> {
    if conn.cfg("model") == model {
        return Ok(());
    }
    let found = ai_catalogue::one(records, &conn.org, &conn.id, model)
        .await
        .map_err(|e| e.message)?;
    found
        .filter(|v| !["ended", "gone"].contains(&s(v, "status").as_str()))
        .map(|_| ())
        .ok_or_else(|| "This model is not one your organization's AI connection offers.".into())
}

/// Answers one question on the connection and the model the organization chose for its kind (`ai_defaults.rs`), or on
/// the default AI connection, unless the AI portal switched its feature off or
/// an allowance is used up. The answer goes back in its own event and is
/// not stored here; the delivery keeps who asked, which model answered and the tokens it took.
pub async fn answer(ext: &Integrations, records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(values) = queued(ev) else {
        return Ok(());
    };
    let source = source_ref(ev).ok_or("the event has no record id")?;
    let org = ev.org_id.as_str();
    if records
        .find_by_source(org, MODULE, &source)
        .await
        .map_err(|e| e.message)?
        .is_some()
    {
        return Ok(());
    }
    let requester = catalog()
        .apps
        .iter()
        .find(|a| a.id == ev.source)
        .map_or(ev.source.clone(), |a| a.name.clone());
    let started = std::time::Instant::now();
    let mut via = (String::new(), String::new());
    let feature = s(&values, "feature");
    let person = s(&values, "person");
    let mut stopped = None;
    let outcome: Result<Answer, String> = async {
        if age_ms(ev) > AI_STALE_MS {
            return Err("the question waited too long and was not asked. Try again.".into());
        }
        let mut ask = question(&values)?;
        let call = ai_limits::Call {
            org,
            portal: &ev.source,
            portal_name: &requester,
            feature: if feature.is_empty() {
                "other"
            } else {
                &feature
            },
            person: &person,
        };
        if let Some(no) = ai_limits::check(&records.db, &call).await? {
            stopped = Some(no.by);
            return Err(no.message);
        }
        let wanted = values.get("ask").and_then(Value::as_object);
        let wanted = wanted.map(|a| s(a, "model")).unwrap_or_default();
        let doc = if !wanted.is_empty() {
            ask.model.clone_from(&wanted);
            pick(records, org, &ev.source, &requester, "ai").await?
        } else if ask.model.is_empty() {
            let task = s(&values, "task");
            let (doc, model) =
                ai_defaults::pick(records, org, &ev.source, &requester, &task, &feature).await?;
            ask.model = model;
            doc
        } else {
            pick(records, org, &ev.source, &requester, "ai").await?
        };
        let conn = store::open(&ext.vault, &doc)?;
        if !wanted.is_empty() {
            chosen(records, &conn, &wanted).await?;
        }
        via = (conn.provider.name.clone(), conn.name.clone());
        ai::ask(&ext.ctx, &conn, &ask).await
    }
    .await;
    let took = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut delivery = Map::new();
    let mut put = |k: &str, v: Value| delivery.insert(k.to_owned(), v);
    put(
        "summary",
        json!(if feature.is_empty() {
            "Question"
        } else {
            &feature
        }),
    );
    put("channel", json!("ai"));
    put("feature", json!(feature));
    put("person", json!(person));
    put("requestedBy", json!(requester));
    put("provider", json!(via.0));
    put("connection", json!(via.1));
    put("durationMs", json!(took));
    put("sentAt", json!(now_iso()));
    if let Some(by) = stopped {
        put("stoppedBy", json!(by));
    }
    let back = match &outcome {
        Ok(a) => {
            put("status", json!("completed"));
            put("recipient", json!(a.model));
            put("model", json!(a.model));
            put("reference", json!(a.reference));
            put("tokensIn", json!(a.tokens_in));
            put("tokensOut", json!(a.tokens_out));
            json!({ "channel": "ai", "status": "completed", "answer": a.text, "model": a.model,
                "tokensIn": a.tokens_in, "tokensOut": a.tokens_out })
        }
        Err(e) => {
            tracing::warn!(org, source = %source, error = %e, "an AI request failed");
            let why = crate::http::truncate(e, 400);
            put("status", json!("failed"));
            put("error", json!(why));
            json!({ "channel": "ai", "status": "failed", "error": why, "stoppedBy": stopped })
        }
    };
    // The answer first: the person is waiting for it, the log entry is not.
    reply(records, ev, AI_ANSWER, &source, &feature, back).await?;
    let actor = Actor {
        email: "integrations@events".into(),
        hops: ev.hops + 1,
    };
    records
        .create(org, MODULE, &delivery, Some(source), &actor)
        .await
        .map_err(|e| format!("{}: {:?}", e.message, e.extra))?;
    Ok(())
}

/// Is the event a portal's question to a search or checking service?
pub fn is_lookup(ev: &Envelope) -> bool {
    ev.kind == format!("{}.lookup-requests.created", ev.source)
}

/// Answers one lookup on the organization's connection for it. The delivery keeps who asked and how it ended, never
/// what was looked up or found. "What is connected?" (`status`) is answered at once and not logged.
pub async fn look_up(ext: &Integrations, records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(values) = queued(ev) else {
        return Ok(());
    };
    let source = source_ref(ev).ok_or("the event has no record id")?;
    let org = ev.org_id.as_str();
    let kind = s(&values, "kind");
    let requester = catalog()
        .apps
        .iter()
        .find(|a| a.id == ev.source)
        .map_or(ev.source.clone(), |a| a.name.clone());
    if kind == portal_engine::lookups::STATUS {
        let mut kinds = Vec::new();
        for k in [
            portal_engine::lookups::PLACES,
            portal_engine::lookups::WEB,
            portal_engine::lookups::EMAIL,
        ]
        .into_iter()
        .chain(services::KINDS.map(|(k, _, _)| k))
        {
            let Some((slot, _)) = lookups::slot(k) else {
                continue;
            };
            let found = pick(records, org, &ev.source, &requester, slot).await;
            if found.is_ok_and(|d| services::answers(d.get_str("provider").unwrap_or_default(), k))
            {
                kinds.push(k);
            }
        }
        let back =
            json!({ "channel": "lookup", "status": "completed", "data": { "kinds": kinds } });
        return reply(records, ev, LOOKUP_ANSWER, &source, &kind, back).await;
    }
    if kind == services::SIGN_IN_OPTIONS {
        let data = services_tools::sign_in_options(ext, records, org, &ev.source, &requester).await;
        let back = json!({ "channel": "lookup", "status": "completed", "data": data });
        return reply(records, ev, LOOKUP_ANSWER, &source, &kind, back).await;
    }
    let _turn = ext.asking.clone().acquire_owned().await;
    if records
        .find_by_source(org, MODULE, &source)
        .await
        .map_err(|e| e.message)?
        .is_some()
    {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let mut via = (String::new(), String::new());
    let outcome: Result<Value, Fault> = async {
        if age_ms(ev) > LOOKUP_STALE_MS {
            return Err("the question waited too long and was not asked. Try again."
                .to_owned()
                .into());
        }
        let (slot, _) =
            lookups::slot(&kind).ok_or_else(|| format!("Unknown lookup \"{kind}\"."))?;
        let doc = pick(records, org, &ev.source, &requester, slot).await?;
        let conn = store::open(&ext.vault, &doc)?;
        via = (conn.provider.name.clone(), conn.name.clone());
        if kind == truecaller::KIND {
            let (db, query) = (&records.db, s(&values, "query"));
            return truecaller::answer(&ext.ctx, &ext.vault, db, &conn, &query).await;
        }
        let limit = values.get("limit").and_then(Value::as_u64).unwrap_or(10);
        if kind == portal_engine::lookups::PLACES
            && let Some(near) = values.get("near").filter(|n| n.is_object())
        {
            let query = s(&values, "query");
            let limit = usize::try_from(limit).unwrap_or(10);
            return lookups::around(&ext.ctx, &conn, &query, limit, near).await;
        }
        lookups::run(
            &ext.ctx,
            &conn,
            &kind,
            &s(&values, "query"),
            usize::try_from(limit).unwrap_or(10),
        )
        .await
    }
    .await;
    let took = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let name = lookups::slot(&kind).map_or("Lookup", |(_, n)| n);
    let mut delivery = Map::new();
    for (k, v) in [
        ("summary", json!(name)),
        ("channel", json!("lookup")),
        ("person", json!(s(&values, "person"))),
        ("requestedBy", json!(requester)),
        ("provider", json!(via.0)),
        ("connection", json!(via.1)),
        ("durationMs", json!(took)),
        ("sentAt", json!(now_iso())),
    ] {
        delivery.insert(k.into(), v);
    }
    let back = match outcome {
        Ok(data) => {
            delivery.insert("status".into(), json!("completed"));
            json!({ "channel": "lookup", "status": "completed", "data": data })
        }
        Err(f) => {
            tracing::warn!(org, source = %source, error = %f.message, "a lookup failed");
            let why = crate::http::truncate(&f.message, 400);
            delivery.insert("status".into(), json!("failed"));
            delivery.insert("error".into(), json!(why));
            json!({ "channel": "lookup", "status": "failed", "error": why, "http": f.http })
        }
    };
    // A page asks every few seconds while somebody looks at their phone: only how it ended is worth a line.
    let waits = kind == truecaller::KIND
        && back["data"]["status"].is_string()
        && back["data"]["status"] != "done";
    reply(records, ev, LOOKUP_ANSWER, &source, name, back).await?;
    if waits {
        return Ok(());
    }
    let actor = Actor {
        email: "integrations@events".into(),
        hops: ev.hops + 1,
    };
    records
        .create(org, MODULE, &delivery, Some(source), &actor)
        .await
        .map_err(|e| format!("{}: {:?}", e.message, e.extra))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: Value) -> Map<String, Value> {
        x.as_object().unwrap().clone()
    }

    #[test]
    fn plans_requests() {
        let p = plan("communications", "messages", &v(json!({ "channel": "whatsapp", "recipient": "+919876543210", "template": "order_update", "body": "Asha\n\n#1234\n", "status": "queued" }))).unwrap();
        assert_eq!(p.slot, "whatsapp");
        assert_eq!(
            p.outbound,
            Outbound::Message {
                to: "+919876543210".into(),
                subject: String::new(),
                body: "Asha\n\n#1234".into(),
                template: Some("order_update".into()),
                params: vec!["Asha".into(), "#1234".into()],
                options: Box::default(),
            }
        );
        let code = json!({ "channel": "email", "recipient": "a@b.co", "subject": "Code 4812", "body": "4812", "secret": true, "status": "queued" });
        let p = plan("communications", "messages", &v(code)).unwrap();
        assert_eq!(p.summary, "Private message");
        assert!(
            plan(
                "communications",
                "messages",
                &v(json!({ "channel": "fax" }))
            )
            .is_err()
        );
        assert!(
            plan("crm", "calls", &v(json!({ "phone": "98765 43210" })))
                .unwrap_err()
                .contains("agent")
        );
        let post = plan(
            "marketing",
            "posts",
            &v(json!({ "network": "linkedin", "text": "Hello", "link": "" })),
        )
        .unwrap();
        assert_eq!(post.slot, "linkedin");
        assert_eq!(
            post.outbound,
            Outbound::Post {
                text: "Hello".into(),
                title: String::new(),
                media_url: None,
                link: None,
                extra: Box::default(),
            }
        );
        let slack = plan(
            "communications",
            "slack-messages",
            &v(json!({ "title": "New ticket", "channel": "#support", "text": "Ticket 42 is waiting", "link": "https://example.com/t/42" })),
        )
        .unwrap();
        assert_eq!((slack.channel, slack.slot), ("slack", "chat"));
        assert_eq!(
            slack.outbound,
            Outbound::Message {
                to: "#support".into(),
                subject: "New ticket".into(),
                body: "Ticket 42 is waiting".into(),
                template: None,
                params: vec![],
                options: Box::new(Options {
                    link: "https://example.com/t/42".into(),
                    ..Options::default()
                }),
            }
        );
        let layout = json!([{ "type": "divider" }]);
        let reply = json!({ "channel": "C1", "text": "Yes", "thread": "17.1", "senderName": "Deploys", "senderIcon": ":rocket:",
            "layout": layout.to_string() });
        let Outbound::Message { options, .. } =
            plan("communications", "slack-messages", &v(reply.clone()))
                .unwrap()
                .outbound
        else {
            panic!("a message");
        };
        assert_eq!(
            (&*options.thread, &*options.sender, &*options.icon),
            ("17.1", "Deploys", ":rocket:")
        );
        assert_eq!(options.layout, Some(layout));
        let mut wrong = v(reply);
        wrong.insert("layout".into(), json!("[]"));
        assert!(plan("communications", "slack-messages", &wrong).is_err());
        let flow = plan(
            "workflows",
            "messages",
            &v(json!({ "channel": "slack", "recipient": "#ops", "subject": "Deal won", "body": "Say thanks" })),
        )
        .unwrap();
        assert_eq!(
            (
                flow.channel,
                flow.slot,
                flow.recipient.as_str(),
                flow.summary.as_str()
            ),
            ("slack", "chat", "#ops", "Deal won")
        );
        let mail = plan(
            "communications",
            "messages",
            &v(json!({ "channel": "email", "recipient": "a@example.com", "subject": "Hi", "body": "Text",
                "cc": "Asha <b@example.com>; c@example.com, B@example.com", "bcc": ["d@example.com"],
                "inReplyTo": "<m2@x.example>", "references": "<m1@x.example>\r\nBcc: x <m2@x.example>",
                "replyTo": "help@example.com", "unsubscribeUrl": "https://example.com/u/1",
                "attachments": "[{\"url\":\"https://x.example/api/a\"},\"https://x.example/api/b\"]" })),
        )
        .unwrap();
        let Outbound::Message { options, .. } = mail.outbound else {
            panic!("a message")
        };
        assert_eq!(options.cc, ["b@example.com", "c@example.com"]);
        assert_eq!(options.bcc, ["d@example.com"]);
        assert_eq!(options.reply_to, "help@example.com");
        assert_eq!(options.in_reply_to, "<m2@x.example>");
        assert_eq!(options.references, "<m1@x.example> <m2@x.example>");
        assert_eq!(options.unsubscribe, "https://example.com/u/1");
        assert_eq!(
            options.links,
            ["https://x.example/api/a", "https://x.example/api/b"]
        );
        for bad in [
            json!({ "channel": "email", "cc": "nobody" }),
            json!({ "channel": "email", "cc": "a@example.com\rBcc: x@example.com" }),
            json!({ "channel": "email", "replyTo": "a@example.com,b@example.com" }),
            json!({ "channel": "email", "unsubscribeUrl": "http://example.com" }),
            json!({ "channel": "email", "bcc": (0..51).map(|n| format!("a{n}@example.com")).collect::<Vec<_>>() }),
        ] {
            assert!(
                plan("workflows", "messages", &v(bad.clone())).is_err(),
                "{bad}"
            );
        }
        let template = plan(
            "communications",
            "messages",
            &v(json!({ "channel": "whatsapp", "recipient": "+91", "template": "offer", "templateLanguage": "hi",
                "mediaUrl": "https://example.com/a.png", "variables": { "name": "Asha" } })),
        )
        .unwrap();
        let Outbound::Message {
            params, options, ..
        } = template.outbound
        else {
            panic!("a message")
        };
        assert!(params.is_empty());
        assert_eq!(options.language, "hi");
        assert_eq!(options.named, [("name".to_owned(), "Asha".to_owned())]);
        assert_eq!(
            options.media_url.as_deref(),
            Some("https://example.com/a.png")
        );
        let otp = plan(
            "communications",
            "otp-logs",
            &v(json!({ "identifier": "+91 98765 43210", "channel": "sms" })),
        )
        .unwrap();
        assert_eq!((otp.channel, otp.slot), ("otp", "otp"));
        assert_eq!(otp.recipient, "+91 98765 43210");
        assert!(plan("communications", "otp-logs", &v(json!({}))).is_err());
        assert_eq!(bindings().len(), 31);
    }
}
