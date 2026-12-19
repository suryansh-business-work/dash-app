//! Messages whose text lets whoever reads it in: a sign-in code, a gift card code, a link that signs a document or
//! opens a customer's page. Staff who read the outbox could use it, so such a text never enters the record of the
//! message. It waits in a collection of its own (`_secret_texts`) that no route, export or MCP tool reads, goes to
//! Integrations in one event when the message is sent, and is erased at that moment or when the message ends another
//! way. The record says `secret` and keeps a subject that gives nothing away.
//!
//! The sender marks such a message with `secret: true` in the values of the event that asks for it. What is not marked
//! is recognized here: by its category, by a personal link and by a code in the text; and the reactions in
//! `portal.json` mark the kinds of notice that always carry one.

use crate::rules::{self, flag, text};
use crate::{outbox, preferences, routes};
use mongodb::IndexModel;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::mail::plain_text;
use portal_engine::reactions::source_ref;
use portal_engine::records::{RecordView, Records};
use portal_engine::seal;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

/// The hidden texts, by the key the message keeps in `secretRef`.
pub const TEXTS: &str = "_secret_texts";
/// When old messages were gone through.
const SWEEPS: &str = "_secret_sweeps";
/// The status of a secret message that Integrations has: it would send a `queued` one from the record, which has no
/// text.
pub const SENDING: &str = "sending";
/// The fields that hold a message's text.
const TEXT: [&str; 3] = ["subject", "body", "variables"];
/// What is hidden of a secret message: its text, and its files, which open for whoever has their address.
const KEPT: [&str; 4] = ["subject", "body", "variables", "attachments"];
/// The statuses in which the text is still needed here.
const WAITS: [&str; 4] = ["draft", "scheduled", "held", "queued"];
pub const HIDDEN: &str = "Hidden: it carries a code";
pub const NO_RESEND: &str = "It carried a code or a private link, and its text was erased. It cannot be sent again: ask for a new one where it came from.";
const LOST: &str =
    "Its hidden text is no longer there, so it was not sent. Ask for a new one where it came from.";
/// A text nobody refers to belongs to a write that failed; it goes after this long.
const ORPHAN_MS: i64 = 10 * 60_000;
/// The message's own event hands the text over; the schedule does it when that event is this late.
const LATE_MS: i64 = 30_000;
/// Old messages are gone through every hour for three days after the first start, because an older version of the
/// portal may still run beside this one.
const OLD_EVERY_MS: i64 = 3_600_000;
const OLD_FOR_MS: i64 = 3 * rules::DAY_MS;

/// Why a text is secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// It is sent to prove who somebody is.
    SignIn,
    /// A code in the text.
    Code,
    /// An address that opens one person's page.
    Link,
}

const LINK: &str = r"https?://[^\s<>\x22']*/s/[A-Za-z0-9_-]{32,}";
const KEYED: &str = r"https?://[^\s<>\x22']*[?&;](?:token|code|otp|key|restore|stop|signature|sig|auth|access_token)=[A-Za-z0-9._~%+/=-]{20,}";

static LINKS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("{LINK}|{KEYED}")).expect("valid pattern"));
/// "Your code is 123456", "OTP: 4 821", "123456 is your sign-in code", "Your code: AB12-CD34-EF56".
static CODES: LazyLock<Regex> = LazyLock::new(|| {
    let words = r"(?:otp|passcode|one[- ]time\s+(?:code|password|pin)|(?:your|this|sign[- ]?in|log[- ]?in|verification|security|access|gift card)\s+(?:code|pin|password))";
    Regex::new(&format!(
        r"(?i:\b{words}\b)[^0-9]{{0,40}}\b[0-9](?:[ -]?[0-9]){{3,7}}\b|\b[0-9]{{4,8}}\b\s+(?i:is\s+(?:your|the)\s+(?:[a-z-]+\s+){{0,2}}(?:code|otp|pin|password))\b|(?i:\bcode)\b[^A-Za-z0-9]{{0,20}}\b[A-Z0-9]{{3,6}}(?:-[A-Z0-9]{{3,6}})+\b"
    ))
    .expect("valid pattern")
});
static NUMBERS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[0-9](?:[ -]?[0-9]){3,}").expect("valid pattern"));

/// Is the link this portal's own? Everybody's emails carry one to their mail preferences.
fn is_own(link: &str) -> bool {
    link.starts_with(&format!("{}s/", own_base()))
}

/// The portal's address, with a slash at its end.
pub fn own_base() -> String {
    let click = preferences::one_click_base();
    click
        .strip_suffix("api/unsubscribe/")
        .unwrap_or(&click)
        .to_owned()
}

/// What makes a text secret when its sender did not say so. Messages people can switch off go to many and carry the
/// same text for all, so their links and codes are offers.
pub fn recognize(values: &Map<String, Value>) -> Option<Why> {
    let category = text(values, "category");
    if category == "authentication" {
        return Some(Why::SignIn);
    }
    if category == "marketing" {
        return None;
    }
    let all = TEXT.map(|k| text(values, k)).join("\n");
    if LINKS.find_iter(&all).any(|l| !is_own(l.as_str())) {
        return Some(Why::Link);
    }
    let words = format!(
        "{}\n{}",
        text(values, "subject"),
        plain_text(&text(values, "body"))
    );
    CODES.is_match(&words).then_some(Why::Code)
}

/// The mark of the sender: `true`, or any value that is not a no.
fn marked(values: &Map<String, Value>) -> bool {
    match values.get("secret") {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::String(s)) => !matches!(s.trim(), "" | "false" | "no" | "0"),
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(_) => true,
    }
}

/// The subject everyone may read. Only the subject above a personal link is kept, without its numbers: there the
/// secret is the address below.
fn public_subject(why: Option<Why>, subject: &str) -> String {
    match why {
        Some(Why::SignIn) => "Sign-in code".into(),
        Some(Why::Link) if !subject.is_empty() && !LINKS.is_match(subject) => {
            NUMBERS.replace_all(subject, "…").into_owned()
        }
        Some(Why::Link) => "Personal link".into(),
        _ => "Private code or link".into(),
    }
}

fn set(values: &mut Map<String, Value>, key: &str, v: impl Into<Value>) {
    values.insert(key.to_owned(), v.into());
}

fn fail(values: &mut Map<String, Value>) {
    set(values, "status", "failed");
    set(values, "error", LOST);
}

async fn load(records: &Records, org: &str, reference: &str) -> ApiResult<Option<Document>> {
    if reference.is_empty() {
        return Ok(None);
    }
    Ok(records
        .db
        .collection::<Document>(TEXTS)
        .find_one(doc! { "_id": reference, "orgId": org })
        .await?)
}

async fn keep(records: &Records, org: &str, values: &Map<String, Value>) -> ApiResult<String> {
    let reference = seal::token(24);
    let mut row = doc! { "_id": &reference, "orgId": org, "at": DateTime::now() };
    for key in KEPT {
        row.insert(key, text(values, key));
    }
    records
        .db
        .collection::<Document>(TEXTS)
        .insert_one(row)
        .await?;
    Ok(reference)
}

async fn erase(records: &Records, reference: &str) -> ApiResult<()> {
    records
        .db
        .collection::<Document>(TEXTS)
        .delete_one(doc! { "_id": reference })
        .await?;
    Ok(())
}

/// What [`open`] found out about the message, for [`close`].
pub struct Opened {
    secret: bool,
    /// The text as it was hidden before this write.
    had: Option<Document>,
}

/// Before the rules of [`outbox::prepare`] look at a message: says whether it is secret (once it is, it stays so) and
/// puts the hidden text of one that waits back in, so that the rules see what is sent.
pub async fn open(
    records: &Records,
    org: &str,
    was: Option<&Map<String, Value>>,
    values: &mut Map<String, Value>,
) -> ApiResult<Opened> {
    let was_secret = was.is_some_and(|w| flag(w, "secret"));
    let before = was.map(|w| text(w, "status")).unwrap_or_default();
    // Where the text is kept is decided here, whatever the caller sends.
    let reference = was.map(|w| text(w, "secretRef")).unwrap_or_default();
    set(values, "secretRef", reference.clone());
    if text(values, "status") == SENDING && !(was_secret && before == SENDING) {
        set(values, "status", "queued");
    }
    let secret = was_secret || marked(values) || recognize(values).is_some();
    set(values, "secret", secret);
    let mut had = None;
    if was_secret {
        let status = text(values, "status");
        if !WAITS.contains(&before.as_str()) {
            if WAITS.contains(&status.as_str()) {
                return Err(routes::refuse(NO_RESEND));
            }
            // It left: whatever text is given now is not kept.
            let subject = was.map(|w| text(w, "subject")).unwrap_or_default();
            set(values, "subject", subject);
        } else {
            had = load(records, org, &reference).await?;
            let typed = !text(values, "body").is_empty() || !text(values, "variables").is_empty();
            match &had {
                Some(d) => {
                    for key in KEPT {
                        let given = text(values, key);
                        let shown = was.map(|w| text(w, key)).unwrap_or_default();
                        if given.is_empty() || given == shown {
                            set(values, key, d.get_str(key).unwrap_or_default());
                        }
                    }
                }
                None if !typed && WAITS.contains(&status.as_str()) => fail(values),
                None => {}
            }
        }
    }
    Ok(Opened { secret, had })
}

/// After the rules: the text of a secret message leaves the record. While it still waits, or is about to go out, it
/// is kept apart.
pub async fn close(
    records: &Records,
    org: &str,
    was: Option<&Map<String, Value>>,
    values: &mut Map<String, Value>,
    opened: &Opened,
) -> ApiResult<()> {
    if !opened.secret {
        return Ok(());
    }
    let left =
        was.is_some_and(|w| flag(w, "secret") && !WAITS.contains(&text(w, "status").as_str()));
    if !left {
        if WAITS.contains(&text(values, "status").as_str()) {
            let same = opened.had.as_ref().is_some_and(|d| {
                KEPT.iter()
                    .all(|k| d.get_str(k).unwrap_or_default() == text(values, k))
            });
            if !same {
                let reference = keep(records, org, values).await?;
                set(values, "secretRef", reference);
            }
            if text(values, "status") == "queued" {
                set(values, "status", SENDING);
            }
        }
        let subject = public_subject(recognize(values), &text(values, "subject"));
        set(values, "subject", subject);
    }
    set(values, "body", Value::Null);
    set(values, "variables", Value::Null);
    set(values, "attachments", Value::Null);
    Ok(())
}

/// Gives the text of a message that is being sent to Integrations, in one event, and erases it here. The event's id
/// is the text's key, so it is sent once however often this runs.
async fn hand_over(
    records: &Records,
    org: &str,
    id: &str,
    actor: &str,
    hops: u32,
) -> ApiResult<()> {
    let Some(m) = records
        .get(org, "messages", id)
        .await?
        .filter(|m| m.deleted_at.is_none() && text(&m.values, "status") == SENDING)
    else {
        return Ok(());
    };
    let reference = text(&m.values, "secretRef");
    let Some(hidden) = load(records, org, &reference).await? else {
        return Ok(());
    };
    let mut values = m.values.clone();
    for key in KEPT {
        set(
            &mut values,
            key,
            hidden.get_str(key).unwrap_or_default().to_owned(),
        );
    }
    if text(&values, "subject").is_empty() {
        // Integrations calls a message by the start of its text when it has no subject.
        set(&mut values, "subject", text(&m.values, "subject"));
    }
    set(&mut values, "status", "queued");
    values.remove("secretRef");
    let data = json!({
        "id": m.id, "title": text(&m.values, "recipient"), "values": values, "changed": ["status"], "source": m.source,
    });
    let mut ev = Envelope::new(
        "communications.messages.updated",
        "communications",
        org,
        actor,
        hops,
        data,
    );
    ev.id = format!("secret-{reference}");
    let saved = records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await;
    if let Err(e) = saved
        && !e.to_string().contains("E11000")
    {
        return Err(e.into());
    }
    records.outbox_ready.notify_one();
    erase(records, &reference).await
}

/// The portal's own events about its messages: one that is being sent is handed over, one that ended loses its text.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let values = ev.data["values"].as_object().unwrap_or(&empty);
    let reference = text(values, "secretRef");
    if !flag(values, "secret") || reference.is_empty() {
        return Ok(());
    }
    let status = text(values, "status");
    if status == SENDING {
        let id = ev.data["id"].as_str().unwrap_or_default();
        hand_over(records, &ev.org_id, id, &ev.actor, ev.hops).await
    } else if WAITS.contains(&status.as_str()) && !ev.kind.ends_with(".deleted") {
        Ok(())
    } else {
        erase(records, &reference).await
    }
}

/// What the events did not do: texts of messages that ended, were deleted or never saved go, and a message whose
/// event was lost is handed over.
pub async fn sweep(records: &Records) -> ApiResult<()> {
    let mut rows = records
        .db
        .collection::<Document>(TEXTS)
        .find(doc! {})
        .projection(doc! { "orgId": 1, "at": 1 })
        .sort(doc! { "at": 1 })
        .await?;
    let now = routes::now_ms();
    while rows.advance().await? {
        let row = rows.deserialize_current()?;
        let reference = row.get_str("_id").unwrap_or_default();
        let org = row.get_str("orgId").unwrap_or_default();
        let age = now - row.get_datetime("at").map_or(0, |d| d.timestamp_millis());
        let found = records
            .coll("messages")
            .find_one(doc! { "orgId": org, "values.secretRef": reference })
            .await?
            .map(|d| RecordView::from_doc(&d));
        let Some(m) = found else {
            if age > ORPHAN_MS {
                erase(records, reference).await?;
            }
            continue;
        };
        let status = text(&m.values, "status");
        if status == SENDING && m.deleted_at.is_none() {
            let since = rules::millis(&m.updated_at).unwrap_or(0);
            if records.events && now - since > LATE_MS {
                hand_over(records, org, &m.id, "schedule@communications", 0).await?;
            }
        } else if m.deleted_at.is_some() || !WAITS.contains(&status.as_str()) {
            erase(records, reference).await?;
        }
    }
    Ok(())
}

// ---- Messages from before ----

/// Was the message made for a notice of the shop that carries a code, in words [`recognize`] does not know?
fn from_shop(source: Option<&str>, values: &Map<String, Value>) -> bool {
    let subject = text(values, "subject");
    source.is_some_and(|s| s.starts_with("ecomm.notices:"))
        && ["Your code to sign in", "A gift card from"]
            .iter()
            .any(|s| subject.starts_with(s))
}

/// Takes the codes and personal links out of messages written before they were kept apart, those in the trash too.
/// Answers how many were changed.
pub async fn hide_old(records: &Records) -> ApiResult<usize> {
    let coll = records.coll("messages");
    let some = |key: &str| doc! { key: { "$nin": [Bson::Null, Bson::String(String::new())] } };
    let filter = doc! {
        "values.secret": { "$ne": true }, "values.category": { "$ne": "marketing" },
        "$or": [some("values.body"), some("values.variables")],
    };
    let mut rows = coll.find(filter).await?;
    let mut changed = 0;
    while rows.advance().await? {
        let d = rows.deserialize_current()?;
        let m = RecordView::from_doc(&d);
        if recognize(&m.values).is_some() || from_shop(m.source.as_deref(), &m.values) {
            let org = d.get_str("orgId").unwrap_or_default();
            changed += usize::from(hide(records, org, &m).await?);
        }
    }
    Ok(changed)
}

/// Takes the text out of a message that was written with it. No event tells of it: it would say nothing new.
async fn hide(records: &Records, org: &str, m: &RecordView) -> ApiResult<bool> {
    let status = text(&m.values, "status");
    let subject = public_subject(recognize(&m.values), &text(&m.values, "subject"));
    let mut to = doc! {
        "values.secret": true, "values.body": Bson::Null, "values.variables": Bson::Null,
        "values.attachments": Bson::Null, "values.subject": subject,
    };
    if status == "queued" {
        // Integrations has it already.
        to.insert("values.status", SENDING);
    } else if WAITS.contains(&status.as_str()) && m.deleted_at.is_none() {
        to.insert("values.secretRef", keep(records, org, &m.values).await?);
    }
    let done = records
        .coll("messages")
        .update_one(
            doc! { "_id": &m.id, "orgId": org, "version": m.version },
            doc! { "$set": to, "$inc": { "version": 1_i64 } },
        )
        .await?;
    Ok(done.modified_count > 0)
}

/// Another portal's event with the mark `secret: true`, after its reaction wrote the message: a reaction copies only
/// the fields the sender's definition names, so the mark is read from the event itself.
pub async fn mark(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(values) = ev.data["values"].as_object().filter(|v| marked(v)) else {
        return Ok(());
    };
    if ev.source == "communications" || text(values, "status") != "queued" {
        return Ok(());
    }
    let Some(source) = source_ref(ev) else {
        return Ok(());
    };
    // Integrations may answer in between; then it is looked at once more.
    for _ in 0..3 {
        match records
            .find_by_source(&ev.org_id, "messages", &source)
            .await?
        {
            Some(m) if !flag(&m.values, "secret") => {
                if hide(records, &ev.org_id, &m).await? {
                    return Ok(());
                }
            }
            _ => return Ok(()),
        }
    }
    Ok(())
}

/// Goes through the old messages when it is time to.
pub async fn hide_old_when_due(records: &Records) -> ApiResult<()> {
    let marks = records.db.collection::<Document>(SWEEPS);
    let id = doc! { "_id": "old-messages" };
    let now = routes::now_ms();
    let at = |d: &Document, key: &str| d.get_i64(key).unwrap_or(0);
    let first = match marks.find_one(id.clone()).await? {
        Some(d) if now - at(&d, "first") > OLD_FOR_MS || now - at(&d, "last") < OLD_EVERY_MS => {
            return Ok(());
        }
        Some(d) => at(&d, "first"),
        None => now,
    };
    let changed = hide_old(records).await?;
    marks
        .update_one(
            id,
            doc! { "$set": { "first": first, "last": now }, "$inc": { "changed": i64::try_from(changed).unwrap_or(0) } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// Finds the message of a hidden text, and hides what is old before anybody is served.
pub async fn ensure(records: &Records) -> Result<(), String> {
    let only_set = doc! { "values.secretRef": { "$type": "string" } };
    let index = IndexModel::builder()
        .keys(doc! { "values.secretRef": 1 })
        .options(
            IndexOptions::builder()
                .partial_filter_expression(only_set)
                .build(),
        )
        .build();
    records
        .coll("messages")
        .create_index(index)
        .await
        .map_err(|e| e.to_string())?;
    hide_old_when_due(records).await.map_err(|e| e.message)
}

/// Does the status say that a message is on its way?
pub fn on_its_way(status: &str) -> bool {
    status == "queued" || status == SENDING
}

/// The status as people who count messages see it: one that is being sent is queued.
pub fn told(status: &str) -> &str {
    if status == SENDING { "queued" } else { status }
}

/// The note a page shows where the text would be, for a message that is secret.
pub fn note(values: &Map<String, Value>) -> Option<&'static str> {
    flag(values, "secret").then_some(HIDDEN)
}

/// Why a secret message cannot be sent again by hand; None for any other, and for one that still waits.
pub fn resend_block(values: &Map<String, Value>) -> Option<&'static str> {
    let waits = outbox::STOPPABLE.contains(&text(values, "status").as_str());
    (flag(values, "secret") && !waits).then_some(NO_RESEND)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn why(category: &str, subject: &str, body: &str) -> Option<Why> {
        let v = json!({ "category": category, "subject": subject, "body": body });
        recognize(v.as_object().unwrap())
    }

    #[test]
    fn recognizes_codes_and_personal_links() {
        let token = "a".repeat(43);
        for (category, body, is) in [
            ("authentication", "Hello", Some(Why::SignIn)),
            (
                "transactional",
                "<p>Your code is <b>482 913</b>.</p>",
                Some(Why::Code),
            ),
            (
                "support",
                "482913 is your sign-in code. Never share it.",
                Some(Why::Code),
            ),
            (
                "support",
                "Use this one-time password: 4821",
                Some(Why::Code),
            ),
            (
                "transactional",
                "Your code: AB12-CD34-EF56-GH78",
                Some(Why::Code),
            ),
            (
                "transactional",
                "Order 100245 is on its way to PIN 560001.",
                None,
            ),
            ("transactional", "Read our code of conduct from 2024", None),
            ("marketing", "Use your code 2026 for 20% off", None),
            ("transactional", "", None),
        ] {
            assert_eq!(why(category, "Hello", body), is, "{body}");
        }
        assert_eq!(
            why("support", "123456 is your OTP", "Hello"),
            Some(Why::Code)
        );
        let link = |url: &str| why("legal", "Sign", &format!("<a href=\"{url}\">Open</a>"));
        for url in [
            format!("https://legal.dashapp.cloud/s/{token}"),
            format!("https://shop.example.com/p/acme/cart?restore={token}"),
            format!("https://x.example.com/in?lang=en&amp;token={token}"),
        ] {
            assert_eq!(link(&url), Some(Why::Link), "{url}");
        }
        for url in [
            "https://legal.dashapp.cloud/s/…".to_owned(),
            "https://x.example.com/s/about-us?token=short".to_owned(),
            format!("{}s/{token}", own_base()),
        ] {
            assert_eq!(link(&url), None, "{url}");
        }
        assert_eq!(
            why(
                "marketing",
                "Hi",
                &format!("https://crm.dashapp.cloud/s/{token}")
            ),
            None
        );
    }

    #[test]
    fn a_public_subject_gives_nothing_away() {
        let link = format!("Open https://x.example.com/s/{}", "a".repeat(40));
        for (why, subject, shown) in [
            (Some(Why::SignIn), "123456 is your code", "Sign-in code"),
            (Some(Why::Code), "123456 is it", "Private code or link"),
            (None, "A gift card", "Private code or link"),
            (
                Some(Why::Link),
                "Sign the contract 2026-0012",
                "Sign the contract …",
            ),
            (Some(Why::Link), "", "Personal link"),
            (Some(Why::Link), &link, "Personal link"),
        ] {
            assert_eq!(public_subject(why, subject), shown);
        }
    }

    #[test]
    fn reads_the_senders_mark() {
        for (v, is) in [
            (json!({}), false),
            (json!({ "secret": null }), false),
            (json!({ "secret": false }), false),
            (json!({ "secret": "no" }), false),
            (json!({ "secret": 0 }), false),
            (json!({ "secret": true }), true),
            (json!({ "secret": "yes" }), true),
            (json!({ "secret": 1 }), true),
            (json!({ "secret": [] }), true),
        ] {
            assert_eq!(marked(v.as_object().unwrap()), is, "{v}");
        }
    }
}
