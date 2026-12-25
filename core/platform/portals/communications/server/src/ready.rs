//! Ready-made WhatsApp scenarios: for everything that can start one there is a wording. One press writes it as a
//! template, sends it to WhatsApp for approval and makes the scenario, which switches itself on once the template is
//! approved. One picture of the organization stands above the ready-made ones and in every scenario that names none.

use crate::rules::{self, text};
use crate::scenarios::{self, Happening, Scenario};
use crate::{catalogue, routes, whatsapp};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::tenancy;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// One row per organization with its picture.
const LOOK: &str = "_whatsapp_look";
const FOOTER: usize = 60;

/// What is said when it happens. It neither starts nor ends with a value, which WhatsApp refuses.
fn wording(id: &str) -> &'static str {
    match id {
        "order-placed" => {
            "Hello {{name}}, thank you for your order {{number}} of {{total}}. We write to you again when it is on its way."
        }
        "order-paid" => {
            "Hello {{name}}, we received your payment of {{total}} for order {{number}}. Thank you!"
        }
        "order-shipped" => {
            "Hello {{name}}, your order {{number}} is on its way to you. Reply here if you have a question."
        }
        "order-out-for-delivery" => {
            "Hello {{name}}, your order {{number}} arrives today. Please keep your phone near you."
        }
        "order-refunded" => {
            "Hello {{name}}, we gave back {{refunded}} for your order {{number}}. It can take a few days until you see it in your account."
        }
        "order-not-delivered" => {
            "Hello {{name}}, we could not deliver your order {{number}} today. Reply here to tell us when somebody is at home."
        }
        "order-delivered" => {
            "Hello {{name}}, your order {{number}} has arrived. We hope you like it. Reply here if something is wrong."
        }
        "order-cancelled" => {
            "Hello {{name}}, your order {{number}} was cancelled. Reply here if you did not ask for this."
        }
        "booking-confirmed" => {
            "Hello {{name}}, your booking {{number}} is confirmed for {{when}}. We look forward to seeing you."
        }
        "booking-moved" => {
            "Hello {{name}}, your booking {{number}} has another time now: {{when}}. Reply here if it does not suit you."
        }
        "booking-cancelled" => {
            "Hello {{name}}, your booking {{number}} was cancelled. Reply here to choose another time."
        }
        "booking-completed" => {
            "Hello {{name}}, thank you for your visit. Reply here to tell us how it was."
        }
        "invoice-sent" => {
            "Hello {{name}}, invoice {{number}} of {{amount}} is ready. We sent it to you by email."
        }
        "invoice-overdue" => {
            "Hello {{name}}, invoice {{number}} is overdue and {{due}} is still to pay. Please ignore this if you have paid already."
        }
        "invoice-paid" => {
            "Hello {{name}}, we received your payment for invoice {{number}}. Thank you!"
        }
        "ticket-opened" => {
            "Hello {{name}}, we received your question and gave it the number {{number}}. We answer as soon as we can."
        }
        "ticket-answered" => {
            "Hello {{name}}, we answered your question {{number}}. Please look at your email."
        }
        "ticket-resolved" => {
            "Hello {{name}}, your question {{number}} is resolved. Reply here if something is still open."
        }
        "callback-asked" => {
            "Hello {{name}}, we received your request {{number}} for a call. Somebody of our team calls you back."
        }
        "applicant-interview" => {
            "Hello {{name}}, we would like to meet you for the role {{job}}. We send you the details by email."
        }
        "applicant-interview-moved" => {
            "Hello {{name}}, your interview has another day now: {{day}}. Reply here if it does not suit you."
        }
        "applicant-offer" => {
            "Hello {{name}}, good news about the role {{job}}: we would like you to join us. We send you the details by email."
        }
        "return-approved" => {
            "Hello {{name}}, your return {{number}} is approved. Please pack the goods the way you received them."
        }
        "return-received" => {
            "Hello {{name}}, your return {{number}} has arrived. We check it and tell you about your refund."
        }
        "return-rejected" => {
            "Hello {{name}}, we cannot accept your return {{number}}. Reply here if you have a question about it."
        }
        "shop-account" => {
            "Hello {{name}}, welcome! Your account is ready, and you can follow your orders in it."
        }
        "waitlist-offered" => {
            "Hello {{name}}, a place came free for you. We keep it until {{until}}, so please answer soon."
        }
        "payment-failed" => {
            "Hello {{name}}, your payment of {{amount}} did not go through. We look at it and tell you what we find."
        }
        "payment-claim-decided" => {
            "Hello {{name}}, we have looked at your failed payment of {{amount}}. Reply here if you have a question about it."
        }
        "refund-paid" => {
            "Hello {{name}}, we paid your refund of {{amount}}. It can take a few days until you see it in your account."
        }
        "payout-paid" | "transfer-paid" => {
            "Hello {{name}}, we paid {{amount}} to your account. It can take a day until you see it."
        }
        "withdrawal-paid" => {
            "Hello {{name}}, your withdrawal of {{amount}} was paid. It can take a day until you see it."
        }
        "withdrawal-decided" => {
            "Hello {{name}}, we decided on your request for {{asked}}. Reply here if you have a question about it."
        }
        _ => "",
    }
}

/// The wording with numbered values, as WhatsApp wants it, and the name behind each number.
fn numbered(words: &str) -> (String, Vec<String>) {
    let (mut out, mut names) = (String::new(), Vec::<String>::new());
    let mut rest = words;
    while let Some((before, more)) = rest.split_once("{{") {
        let (name, after) = more.split_once("}}").unwrap_or((more, ""));
        names.push(name.to_owned());
        out += &format!("{before}{{{{{}}}}}", names.len());
        rest = after;
    }
    (out + rest, names)
}

/// What it reads like with sample values.
pub fn shown(h: &Happening, currency: &str) -> String {
    rules::apply_vars(wording(h.id), &h.samples(currency).into_iter().collect())
}

fn name_of(h: &Happening) -> String {
    format!("ready_{}", h.id.replace('-', "_"))
}

pub async fn picture(records: &Records, org: &str) -> ApiResult<String> {
    let row = records
        .db
        .collection::<Document>(LOOK)
        .find_one(doc! { "_id": org })
        .await?;
    Ok(row
        .and_then(|d| d.get_str("picture").ok().map(str::to_owned))
        .unwrap_or_default())
}

pub async fn set_picture(
    records: &Records,
    org: &str,
    url: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    let url = url.trim();
    let whole = url.starts_with("https://") && !url.contains(char::is_whitespace);
    if !url.is_empty() && (!whole || url.len() > 1000) {
        let why = "Enter the https address of a picture".to_owned();
        return Err(routes::invalid(&[("picture", why)]));
    }
    let row = doc! { "$set": { "picture": url, "by": &actor.email, "at": DateTime::now() } };
    records
        .db
        .collection::<Document>(LOOK)
        .update_one(doc! { "_id": org }, row)
        .upsert(true)
        .await?;
    scenarios::list(records, org).await
}

fn map(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

async fn own(records: &Records, org: &str, name: &str) -> ApiResult<Option<RecordView>> {
    let same = map(json!({ "name": name, "channel": "whatsapp", "language": "en" }));
    Ok(records
        .all(org, "templates", &same)
        .await?
        .into_iter()
        .next())
}

/// Writes the template of a happening, sends it for approval through a connection and makes its scenario.
pub async fn set_up(
    records: &Records,
    org: &str,
    event: &str,
    connection: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    let connection = connection.trim();
    if connection.is_empty() {
        let why = "Choose a WhatsApp connection".to_owned();
        return Err(routes::invalid(&[("connection", why)]));
    }
    let Some(h) = scenarios::find(event) else {
        let why = "Choose what starts it".to_owned();
        return Err(routes::invalid(&[("event", why)]));
    };
    let name = name_of(h);
    let (body, names) = numbered(wording(h.id));
    let waits = format!("{name}|{connection}");
    let mine = records
        .all(org, scenarios::MODULE, &map(json!({ "event": h.id })))
        .await?;
    if mine.iter().any(|r| text(&r.values, "waitsFor").is_empty()) {
        return Err(routes::refuse("There is a scenario for this already."));
    }
    let known = h.samples(&records.currency(org));
    let template = match own(records, org, &name).await? {
        Some(t) => t,
        None => {
            let samples: Vec<Value> = names
                .iter()
                .enumerate()
                .map(|(n, k)| json!({ "key": (n + 1).to_string(), "sample": known.get(k) }))
                .collect();
            let company = tenancy::org_name(&records.db, org).await?;
            let picture = picture(records, org).await?;
            let values = json!({
                "name": name, "channel": "whatsapp", "category": "utility", "language": "en", "status": "draft", "active": true,
                "description": format!("Ready-made: {}", h.label), "body": body, "variables": json!(samples).to_string(),
                "header": if picture.is_empty() { "none" } else { "image" }, "mediaUrl": picture,
                "footerNote": company.replace("{{", "").chars().take(FOOTER).collect::<String>(),
            });
            records
                .create(org, "templates", &map(values), None, actor)
                .await?
        }
    };
    let on_its_way = matches!(
        text(&template.values, "status").as_str(),
        "approved" | "pending-approval"
    );
    if !on_its_way || text(&template.values, "submittedTo") != connection {
        whatsapp::submit(records, org, &template.id, connection, actor).await?;
    }
    if let Some(r) = mine.first() {
        let mut values = r.values.clone();
        values.insert("waitsFor".into(), json!(waits));
        records
            .update(org, scenarios::MODULE, &r.id, &values, r.version, actor)
            .await?;
    } else {
        let vars: BTreeMap<String, String> = names
            .iter()
            .enumerate()
            .map(|(n, k)| ((n + 1).to_string(), format!("{{{{{k}}}}}")))
            .collect();
        let values = json!({
            "name": h.label, "event": h.id, "enabled": false, "audience": "person", "templateName": name,
            "vars": json!(vars).to_string(), "waitsFor": waits,
        });
        records
            .create(org, scenarios::MODULE, &map(values), None, actor)
            .await?;
    }
    arrived(records, org, actor).await?;
    scenarios::list(records, org).await
}

/// How the template a scenario waits for stands; nothing when it waits for none.
pub async fn waiting(records: &Records, org: &str, r: &RecordView) -> ApiResult<Value> {
    let waits = text(&r.values, "waitsFor");
    let Some((name, _)) = waits.split_once('|') else {
        return Ok(Value::Null);
    };
    let template = own(records, org, name).await?;
    let t = |k: &str| {
        template
            .as_ref()
            .map(|t| text(&t.values, k))
            .unwrap_or_default()
    };
    Ok(json!({ "status": t("status"), "note": t("approvalNote") }))
}

/// Gives the scenarios that wait for a template the ones that are approved by now, and switches them on.
async fn arrived(records: &Records, org: &str, actor: &Actor) -> ApiResult<()> {
    for r in records.all(org, scenarios::MODULE, &Map::new()).await? {
        let waits = text(&r.values, "waitsFor");
        let Some((name, connection)) = waits.split_once('|') else {
            continue;
        };
        let theirs = json!({ "name": name, "connection": connection, "status": "approved" });
        let theirs = records.all(org, catalogue::MODULE, &map(theirs)).await?;
        let Some(t) = theirs.first() else {
            continue;
        };
        let mut s = Scenario {
            template: t.id.clone(),
            enabled: true,
            ..Scenario::of(&r)
        };
        let which = Some((r.id.as_str(), None));
        let saved = scenarios::save(records, org, which, &s, actor).await;
        // Changed in the meantime so that it does not fit any more: a person looks at it before it is sent.
        if matches!(&saved, Err(e) if e.status == axum::http::StatusCode::UNPROCESSABLE_ENTITY) {
            s.enabled = false;
            scenarios::save(records, org, which, &s, actor).await?;
        } else {
            saved?;
        }
    }
    Ok(())
}

/// News about a template of the provider: a scenario may have waited for it.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if ev.source != "integrations" || ev.data["values"]["status"] != "approved" {
        return Ok(());
    }
    let actor = Actor {
        email: "scenarios@communications".into(),
        hops: ev.hops + 1,
    };
    arrived(records, &ev.org_id, &actor).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_that_happens_has_a_wording_whatsapp_takes() {
        for h in scenarios::HAPPENINGS.iter() {
            let words = wording(h.id);
            assert!(!words.is_empty(), "{} has no wording", h.id);
            let (body, names) = numbered(words);
            assert!(!body.starts_with("{{") && !body.ends_with("}}"), "{body}");
            let known = h.samples("INR");
            for n in &names {
                assert!(known.contains_key(n), "{}: {n}", h.id);
            }
            assert!(!shown(h, "INR").contains("{{"));
        }
        assert_eq!(numbered("Hi {{a}}, {{b}}.").0, "Hi {{1}}, {{2}}.");
    }
}
