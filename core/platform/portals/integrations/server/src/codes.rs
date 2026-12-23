//! One-time codes: a number or address proves to be somebody's because a code sent there comes back.
//!
//! Communications asks for one (`communications.otp-logs`, status queued). The code is made here, or by MSG91 where its
//! OTP connection carries it, goes to the person, and is typed on this portal's own page (`/s/<token>`, no sign-in). So
//! it is in no event, record, log or answer: what is kept is an HMAC of it under the portal's key, until the request
//! ends. Communications hears only how it stands: `integrations.otp-results.created`.

use crate::dispatch::{self, Plan};
use crate::http::Call;
use crate::messaging::CODE_WAYS;
use crate::oauth::value_str;
use crate::sends::{self, Job, Went};
use crate::store;
use crate::webhooks::{expires, expiry};
use crate::{Integrations, adapters::Options, adapters::Outbound, calls, carrier};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::catalog::catalog;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::links::{NewLink, PageCtx, PublicPage};
use portal_engine::mail::escape;
use portal_engine::ratelimit::Limit;
use portal_engine::records::Records;
use portal_engine::tenancy;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

pub const MODULE: &str = "otp-logs";
pub const RESULT: &str = "integrations.otp-results.created";
const CODES: &str = "_codes";
/// The kind of the page a code is typed on.
const PAGE: &str = "code";
const DAY: u64 = 86_400;

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    expires(db, CODES).await?;
    let codes = db.collection::<Document>(CODES);
    for keys in [
        doc! { "state": 1, "expiresAt": 1 },
        doc! { "org": 1, "to": 1 },
    ] {
        codes
            .create_index(IndexModel::builder().keys(keys).build())
            .await?;
    }
    Ok(())
}

fn coll(records: &Records) -> Collection<Document> {
    records.db.collection(CODES)
}

/// What the organization decided about its codes, within what is sensible.
#[derive(Debug, PartialEq)]
struct Rules {
    length: i64,
    minutes: i64,
    /// Seconds before the next one may be sent.
    wait: i64,
    /// Wrong codes until the request ends, over all that were sent for it.
    tries: i64,
    resends: i64,
}

fn rules(values: &Map<String, Value>) -> Rules {
    let given = values.get("rules").map(value_str).unwrap_or_default();
    let given: Value = serde_json::from_str(&given).unwrap_or_default();
    let n = |key: &str, usual: i64, least: i64, most: i64| {
        given[key].as_i64().unwrap_or(usual).clamp(least, most)
    };
    Rules {
        length: n("length", 6, 4, 8),
        minutes: n("minutes", 10, 2, 30),
        wait: n("wait", 30, 15, 600),
        tries: n("tries", 5, 3, 10),
        resends: n("resends", 3, 0, 5),
    }
}

/// Random digits. A version 4 UUID is 122 bits of the system's random source.
pub fn digits(length: i64) -> String {
    let width = usize::try_from(length).unwrap_or(6);
    let most = 10_u128.pow(u32::try_from(width).unwrap_or(6));
    let random = uuid::Uuid::new_v4().as_u128() & ((1 << 62) - 1);
    format!("{:0width$}", random % most)
}

/// "•••• 3210", "a•••@example.com": enough to know one's own.
fn masked(to: &str) -> String {
    match to.split_once('@') {
        Some((name, host)) => {
            let first: String = name.chars().take(1).collect();
            format!("{first}•••@{host}")
        }
        None => portal_engine::seal::mask(to),
    }
}

/// The address to go back to, when it is a page of one of this platform's portals.
pub fn way_back(address: &str) -> Result<Option<String>, String> {
    if address.is_empty() {
        return Ok(None);
    }
    let known = url::Url::parse(address).is_ok_and(|u| {
        u.username().is_empty()
            && u.password().is_none()
            && catalog().apps.iter().any(|a| {
                url::Url::parse(&portal_url(&a.id)).is_ok_and(|p| p.origin() == u.origin())
            })
    });
    if known {
        Ok(Some(address.to_owned()))
    } else {
        Err("The address to go back to is not a page of this platform.".into())
    }
}

fn s(d: &Document, key: &str) -> String {
    d.get_str(key).unwrap_or_default().to_owned()
}

fn n(d: &Document, key: &str) -> i64 {
    d.get_i64(key).unwrap_or(0)
}

fn later(seconds: i64) -> DateTime {
    expiry(Duration::from_secs(u64::try_from(seconds).unwrap_or(0)))
}

fn left_ms(d: &Document, key: &str) -> i64 {
    let at = d.get_datetime(key).map_or(0, |t| t.timestamp_millis());
    at - DateTime::now().timestamp_millis()
}

fn place(id: &str) -> String {
    format!("code|{id}")
}

/// Who carries it: the organization's OTP connection for a phone, when it has one, else its ordinary connection of the
/// channel with a code made here. `true` for the first.
async fn carrier(
    records: &Records,
    job: &Job,
    requester: &str,
    channel: &str,
) -> Result<(Document, bool), String> {
    if channel != "email" {
        let has = store::coll(&records.db)
            .find_one(doc! { "org": &job.org, "slot": "otp" })
            .await
            .map_err(|e| e.to_string())?
            .is_some();
        if has {
            let d = dispatch::pick(records, &job.org, &job.portal, requester, "otp").await?;
            return Ok((d, true));
        }
    }
    let slot = match channel {
        "email" | "sms" | "whatsapp" => channel,
        _ => return Err("Only the MSG91 OTP connection reads a code out on the phone.".into()),
    };
    let d = dispatch::pick(records, &job.org, &job.portal, requester, slot).await?;
    Ok((d, false))
}

/// The message with the code in it. It lives as long as this call.
fn message(org: &str, code: &str, row: &Document) -> Result<Outbound, String> {
    let (channel, to) = (s(row, "channel"), s(row, "to"));
    let template = Some(s(row, "template")).filter(|t| !t.is_empty());
    if channel == "whatsapp" && template.is_none() {
        return Err("WhatsApp takes a code only in an approved sign-in template: name it in the rules of codes in Communications.".into());
    }
    let minutes = n(row, "minutes");
    let body = if channel == "email" {
        format!(
            "<h2>{org}</h2><p>Your code is:</p><p style=\"font-size:28px;font-weight:700;letter-spacing:6px\">{code}</p>\
             <p>It works for {minutes} minutes. Nobody from {org} asks you for it, so keep it to yourself. If you did not ask \
             for it, you can leave this email alone.</p>",
            org = escape(org)
        )
    } else {
        format!("{code} is your code for {org}. It works for {minutes} minutes. Do not share it.")
    };
    Ok(Outbound::Message {
        to,
        subject: format!("Your code for {org}"),
        body,
        params: vec![code.to_owned()],
        template,
        options: Box::new(Options {
            language: s(row, "language"),
            category: "authentication".into(),
            ..Options::default()
        }),
    })
}

/// Makes a code, keeps its HMAC in place of the one before, and sends it.
async fn send_own(
    ext: &Integrations,
    records: &Records,
    doc: &Document,
    row: &Document,
    key: &str,
) -> Result<Went, String> {
    let (id, org) = (s(row, "_id"), s(row, "org"));
    let name = tenancy::org_name(&records.db, &org)
        .await
        .map_err(|e| e.to_string())?;
    let code = digits(n(row, "length"));
    let out = message(&name, &code, row)?;
    let hash = ext.vault.mac(&place(&id), code.as_bytes());
    coll(records)
        .update_one(
            doc! { "_id": &id },
            doc! { "$set": { "hash": store::binary(hash) } },
        )
        .await
        .map_err(|e| e.to_string())?;
    sends::send_with(ext, records, doc, &out, key).await
}

/// The first code of a request. A try after the provider was busy makes a new one.
pub async fn first(
    ext: &Integrations,
    records: &Records,
    job: &Job,
    plan: Plan,
    requester: &str,
) -> Result<(Plan, Went), String> {
    let v = &job.values;
    let text = |k: &str| {
        v.get(k)
            .map(value_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let id = format!("{}|{}", job.org, job.source);
    let channel = text("channel");
    let back = way_back(&text("returnUrl"))?;
    let r = rules(v);
    let (doc, provider) = carrier(records, job, requester, &channel).await?;
    let fresh = doc! {
        "org": &job.org, "source": &job.source, "hops": i64::from(job.hops), "to": &plan.recipient, "channel": channel,
        "purpose": text("purpose"), "template": text("template"), "language": text("templateLanguage"), "back": back,
        "length": r.length, "minutes": r.minutes, "wait": r.wait, "maxTries": r.tries, "maxSends": r.resends + 1,
        "state": "new", "tries": 0_i64, "sends": 0_i64, "expireAt": later(86_400), "at": DateTime::now(),
    };
    let row = coll(records)
        .find_one_and_update(doc! { "_id": &id }, doc! { "$setOnInsert": fresh })
        .upsert(true)
        .return_document(ReturnDocument::After)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("the code is gone")?;
    if s(&row, "state") != "new" {
        return Err("This code was sent already. Ask for a new one.".into());
    }
    let mut went = if provider {
        sends::send_with(ext, records, &doc, &plan.outbound, &job.id).await?
    } else {
        send_own(ext, records, &doc, &row, &job.id).await?
    };
    if let Ok(sent) = &mut went.result {
        replace_older(records, &row).await?;
        coll(records)
            .update_one(
                doc! { "_id": &id, "state": "new" },
                doc! { "$set": {
                    "state": "open", "sends": 1_i64, "provider": provider, "connection": &went.conn.id,
                    "reference": &sent.reference, "expiresAt": later(r.minutes * 60), "nextSendAt": later(r.wait),
                } },
            )
            .await
            .map_err(|e| e.to_string())?;
        let page = NewLink::new(PAGE, &id, "integrations").expires_in(Duration::from_secs(DAY));
        let link = records
            .links()
            .create(&job.org, page)
            .await
            .map_err(|e| e.message)?;
        sent.link = link.url;
    }
    Ok((plan, went))
}

/// One person has one code for one purpose: the newest. Those before it stop working.
async fn replace_older(records: &Records, row: &Document) -> Result<(), String> {
    let older: Vec<Document> = coll(records)
        .find(
            doc! { "org": s(row, "org"), "to": s(row, "to"), "purpose": s(row, "purpose"),
            "state": "open", "_id": { "$ne": s(row, "_id") } },
        )
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    for d in older {
        end(records, &d, "expired", "A newer code was asked for.").await?;
    }
    Ok(())
}

/// Ends a request once, and forgets its code. Answers whether this call ended it.
async fn end(records: &Records, row: &Document, state: &str, why: &str) -> Result<bool, String> {
    let ended = coll(records)
        .find_one_and_update(
            doc! { "_id": s(row, "_id"), "state": "open" },
            doc! { "$set": { "state": state, "endedAt": DateTime::now() }, "$unset": { "hash": "" } },
        )
        .return_document(ReturnDocument::After)
        .await
        .map_err(|e| e.to_string())?;
    match ended {
        Some(d) => tell(records, &d, state, "", why).await.map(|()| true),
        None => Ok(false),
    }
}

/// Says how a request stands: never the code, nor what was typed.
async fn tell(
    records: &Records,
    row: &Document,
    status: &str,
    by: &str,
    why: &str,
) -> Result<(), String> {
    let hops = u32::try_from(n(row, "hops")).unwrap_or(0);
    let ev = Envelope::new(
        RESULT,
        "integrations",
        &s(row, "org"),
        "integrations@events",
        hops + 1,
        json!({
            "id": uuid::Uuid::new_v4().simple().to_string(), "title": "Code", "source": s(row, "source"), "changed": [],
            "values": { "status": status, "tries": n(row, "tries"), "resends": (n(row, "sends") - 1).max(0), "by": by,
                "why": why, "at": dispatch::now_iso() },
        }),
    );
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await
        .map_err(|e| e.to_string())?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// Codes nobody typed in time.
pub async fn sweep(records: &Records) -> Result<(), String> {
    let late: Vec<Document> = coll(records)
        .find(doc! { "state": "open", "expiresAt": { "$lte": DateTime::now() } })
        .limit(500)
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    for d in late {
        end(records, &d, "expired", "Nobody typed it in time.").await?;
    }
    Ok(())
}

/* ---------------------------------- the page --------------------------------- */

pub fn page(ext: Arc<Integrations>) -> PublicPage {
    PublicPage::new(PAGE, |ctx: PageCtx| async move {
        let row = load(&ctx).await?;
        Ok(show(&row))
    })
    .on_submit(move |ctx, body| {
        let ext = ext.clone();
        async move { submit(&ext, &ctx, body).await }
    })
    .limit(Limit::per_minute(20, 600))
}

/// The request of a page, ended when its time is over.
async fn load(ctx: &PageCtx) -> ApiResult<Document> {
    let which = doc! { "_id": &ctx.link.subject, "org": &ctx.org };
    let gone = || ApiError::not_found("This page is no longer there. Ask for a new code.");
    let row = coll(&ctx.records)
        .find_one(which.clone())
        .await?
        .ok_or_else(gone)?;
    if s(&row, "state") == "open" && left_ms(&row, "expiresAt") <= 0 {
        end(&ctx.records, &row, "expired", "Nobody typed it in time.")
            .await
            .map_err(|e| ApiError::internal(&e))?;
        return coll(&ctx.records).find_one(which).await?.ok_or_else(gone);
    }
    Ok(row)
}

fn show(row: &Document) -> Value {
    let provider = row.get_bool("provider").unwrap_or(false);
    let seconds = |key: &str| (left_ms(row, key).max(0) + 999) / 1000;
    let open = s(row, "state") == "open";
    json!({
        "state": s(row, "state"),
        "to": masked(&s(row, "to")),
        "channel": s(row, "channel"),
        "purpose": s(row, "purpose"),
        // MSG91 decides how long its own codes are.
        "length": if provider { Value::Null } else { json!(n(row, "length")) },
        "seconds": if open { seconds("expiresAt") } else { 0 },
        "wait": if open { seconds("nextSendAt") } else { 0 },
        "triesLeft": (n(row, "maxTries") - n(row, "tries")).max(0),
        "sendsLeft": (n(row, "maxSends") - n(row, "sends")).max(0),
        "ways": if provider { json!(CODE_WAYS) } else { json!([]) },
        "back": row.get_str("back").ok(),
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Typed {
    code: String,
    /// Asks for another code instead.
    again: bool,
    /// By what, where the provider lets one choose.
    by: String,
}

fn wrong(message: impl Into<String>) -> ApiError {
    let fields: FieldErrors = [("code".to_owned(), message.into())].into_iter().collect();
    ApiError::invalid(fields)
}

async fn submit(ext: &Integrations, ctx: &PageCtx, body: Value) -> ApiResult<Value> {
    let typed: Typed =
        serde_json::from_value(body).map_err(|_| ApiError::bad_request("Type the code."))?;
    let row = load(ctx).await?;
    if s(&row, "state") != "open" {
        return Ok(show(&row));
    }
    if typed.again {
        again(ext, ctx, &row, &typed.by).await?;
    } else {
        check(ext, ctx, &row, &typed.code).await?;
    }
    Ok(show(&load(ctx).await?))
}

/// Is it the code? `Err` when MSG91 could not be asked.
async fn right(
    ext: &Integrations,
    records: &Records,
    row: &Document,
    code: &str,
) -> ApiResult<bool> {
    if !row.get_bool("provider").unwrap_or(false) {
        // Compared in constant time.
        return Ok(store::sealed_bytes(row, "hash").is_some_and(|h| {
            ext.vault
                .mac_is(&place(&s(row, "_id")), code.as_bytes(), &h)
        }));
    }
    let conn = connection(ext, records, row).await?;
    let reference = s(row, "reference");
    let step = carrier::code_step(&ext.ctx, &conn, "check", &reference, code, "");
    let (said, asked) = calls::watched(records, &conn, "check a code", step).await;
    match said {
        Ok(_) => Ok(true),
        Err(_) if answered(&asked) => Ok(false),
        Err(_) => Err(ApiError::new(
            axum::http::StatusCode::BAD_GATEWAY,
            "The code could not be checked just now. Try again in a moment.",
        )),
    }
}

/// Did the provider say something, rather than being away or broken?
fn answered(asked: &[Call]) -> bool {
    asked
        .last()
        .and_then(|c| c.status)
        .is_some_and(|s| s < 500 && s != 429)
}

async fn connection(
    ext: &Integrations,
    records: &Records,
    row: &Document,
) -> ApiResult<store::Conn> {
    let gone = || ApiError::not_found("This code can no longer be checked. Ask for a new one.");
    let d = store::coll(&records.db)
        .find_one(doc! { "_id": s(row, "connection"), "org": s(row, "org") })
        .await?
        .ok_or_else(gone)?;
    store::open(&ext.vault, &d).map_err(|_| gone())
}

async fn check(ext: &Integrations, ctx: &PageCtx, row: &Document, code: &str) -> ApiResult<()> {
    let code: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    let provider = row.get_bool("provider").unwrap_or(false);
    let length = usize::try_from(n(row, "length")).unwrap_or(6);
    let fits = code.bytes().all(|b| b.is_ascii_digit())
        && (code.len() == length || provider && (4..=9).contains(&code.len()));
    // Not a code at all: that is a slip, not a guess.
    if !fits {
        return Err(wrong(if provider {
            "Type the digits of the code.".to_owned()
        } else {
            format!("The code has {length} digits.")
        }));
    }
    // The try is counted before anything is compared, so that nobody guesses many at once.
    let records = &ctx.records;
    let most = n(row, "maxTries");
    let id = s(row, "_id");
    let taken = coll(records)
        .find_one_and_update(
            doc! { "_id": &id, "state": "open", "tries": { "$lt": most }, "expiresAt": { "$gt": DateTime::now() } },
            doc! { "$inc": { "tries": 1_i64 } },
        )
        .return_document(ReturnDocument::After)
        .await?;
    let Some(now) = taken else {
        return Ok(());
    };
    let internal = |e: String| ApiError::internal(&e);
    match right(ext, records, &now, &code).await {
        Ok(true) => {
            end(records, &now, "verified", "").await.map_err(internal)?;
            Ok(())
        }
        Ok(false) if n(&now, "tries") >= most => {
            end(records, &now, "failed", "Too many wrong codes.")
                .await
                .map_err(internal)?;
            Ok(())
        }
        Ok(false) => {
            tell(records, &now, "sent", "", "")
                .await
                .map_err(internal)?;
            let left = most - n(&now, "tries");
            Err(wrong(format!(
                "That is not the code. {left} {} left.",
                if left == 1 { "try" } else { "tries" }
            )))
        }
        Err(e) => {
            coll(records)
                .update_one(doc! { "_id": &id }, doc! { "$inc": { "tries": -1_i64 } })
                .await?;
            Err(e)
        }
    }
}

/// Sends another code in place of the one before, after the wait and only so often.
async fn again(ext: &Integrations, ctx: &PageCtx, row: &Document, by: &str) -> ApiResult<()> {
    let records = &ctx.records;
    let provider = row.get_bool("provider").unwrap_or(false);
    let by = by.trim();
    if !by.is_empty() && !(provider && CODE_WAYS.contains(&by)) {
        return Err(ApiError::bad_request("The code cannot be sent that way."));
    }
    let taken = coll(records)
        .find_one_and_update(
            doc! { "_id": s(row, "_id"), "state": "open", "sends": { "$lt": n(row, "maxSends") },
            "nextSendAt": { "$lte": DateTime::now() } },
            doc! { "$inc": { "sends": 1_i64 }, "$set": { "nextSendAt": later(n(row, "wait")) } },
        )
        .return_document(ReturnDocument::After)
        .await?;
    let Some(now) = taken else {
        return Err(ApiError::new(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            if n(row, "sends") >= n(row, "maxSends") {
                "The code was sent as often as it can be. Ask for a new one where you came from."
            } else {
                "Wait a little before you ask for another code."
            },
        ));
    };
    let conn = connection(ext, records, &now).await?;
    let sent = if provider {
        let reference = s(&now, "reference");
        let step = carrier::code_step(&ext.ctx, &conn, "resend", &reference, "", by);
        calls::logged(records, &conn, "send a code again", step)
            .await
            .map(|_| None)
    } else {
        let d = store::coll(&records.db)
            .find_one(doc! { "_id": &conn.id, "org": &conn.org })
            .await?
            .unwrap_or_default();
        let key = format!("{}|{}", s(&now, "_id"), n(&now, "sends"));
        send_own(ext, records, &d, &now, &key)
            .await
            .and_then(|w| w.result)
            .map(|sent| Some(sent.reference))
    };
    let reference = match sent {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(org = %conn.org, error = %e, "a code was not sent again");
            return Err(ApiError::new(
                axum::http::StatusCode::BAD_GATEWAY,
                "The code could not be sent. Try again in a moment.",
            ));
        }
    };
    let mut set = doc! { "expiresAt": later(n(&now, "minutes") * 60) };
    if let Some(r) = reference {
        set.insert("reference", Bson::String(r));
    }
    coll(records)
        .update_one(doc! { "_id": s(&now, "_id") }, doc! { "$set": set })
        .await?;
    let way = if by.is_empty() {
        s(&now, "channel")
    } else {
        by.to_owned()
    };
    tell(records, &now, "sent", &way, "")
        .await
        .map_err(|e| ApiError::internal(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_digits_of_the_length_asked_for() {
        for length in [4, 6, 8] {
            let all: std::collections::HashSet<String> = (0..50).map(|_| digits(length)).collect();
            let width = usize::try_from(length).unwrap();
            assert!(
                all.iter()
                    .all(|c| c.len() == width && c.bytes().all(|b| b.is_ascii_digit()))
            );
            assert!(all.len() > 40);
        }
    }

    #[test]
    fn the_rules_stay_within_what_is_sensible() {
        let of = |v: Value| rules(v.as_object().unwrap());
        let usual = Rules {
            length: 6,
            minutes: 10,
            wait: 30,
            tries: 5,
            resends: 3,
        };
        assert_eq!(of(json!({})), usual);
        assert_eq!(of(json!({ "rules": "not json" })), usual);
        let wild = r#"{"length":1,"minutes":9999,"wait":0,"tries":1000,"resends":99}"#;
        assert_eq!(
            of(json!({ "rules": wild })),
            Rules {
                length: 4,
                minutes: 30,
                wait: 15,
                tries: 10,
                resends: 5,
            }
        );
    }

    #[test]
    fn people_go_back_only_to_this_platform() {
        assert_eq!(way_back(""), Ok(None));
        let good = format!("{}/book/1", portal_url("bookings"));
        assert_eq!(way_back(&good), Ok(Some(good.clone())));
        let host = portal_url("bookings").replace("://", "://me@");
        for bad in ["https://evil.example/", "javascript:alert(1)", &host] {
            assert!(way_back(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_address_is_shown_in_part() {
        assert_eq!(masked("asha@example.com"), "a•••@example.com");
        assert_eq!(masked("+919876543210"), "•••• 3210");
    }
}
