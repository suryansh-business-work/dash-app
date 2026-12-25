//! What people send the organization by themselves: emails to its connected inboxes (Integrations'
//! `integrations.inbound-emails.created`) and the forms of Marketing's website campaigns
//! (`marketing.website-leads.*`). An email of somebody the CRM knows goes to the communication log of their lead; a
//! form of somebody new becomes a lead. An email of a stranger only does when an owner or admin says so for the inbox
//! it came to (off until then). The same event twice changes nothing.

use super::comms::{self, NewLog, Received};
use super::{model, service, social};
use crate::rules::text;
use crate::store;
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const MAIL_EVENT: &str = "integrations.inbound-emails.created";
pub const FORM_EVENTS: &str = "marketing.website-leads.*";
/// The inboxes mails have come from so far, for the settings page.
pub const INBOXES: &str = "crm_inboxes";
/// The settings document of incoming mail.
const KIND: &str = "incoming-mail";
/// Who a lead or log made here is by.
const MAIL: &str = "incoming-mail";
const FORM: &str = "website-form";
/// One mail goes to at most this many leads.
const MAX_LEADS: usize = 10;
const MAX_INBOXES: usize = 20;
const NOTES: usize = 5000;

/// Keeps what the event says. Other events are ignored.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let values = ev.data["values"].as_object();
    let Some(v) = values else {
        return Ok(());
    };
    let done = match ev.kind.as_str() {
        MAIL_EVENT => mail(records, ev, v).await,
        "marketing.website-leads.created" | "marketing.website-leads.updated" => {
            form(records, &ev.org_id, v).await
        }
        _ => return Ok(()),
    };
    done.map_err(|e| e.message)
}

// ---- Emails ----

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Mail {
    mailbox: String,
    from: String,
    name: String,
    subject: String,
    text: String,
    message_id: String,
    in_reply_to: String,
    references: String,
    to: Vec<String>,
    cc: Vec<String>,
    automated: bool,
    attachments: Vec<Attachment>,
    at: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Attachment {
    name: String,
}

/// Somebody a mail, form or chat is from.
#[derive(Default)]
pub(super) struct Person {
    pub name: String,
    /// Empty when only the phone is known.
    pub email: String,
    pub phone: String,
    /// `leadSource` options; the first one the organization has counts.
    pub sources: Vec<String>,
    pub notes: String,
    /// More values of the lead, by field.
    pub more: Map<String, Value>,
    /// Their name on the social network.
    pub handle: String,
}

async fn mail(records: &Records, ev: &Envelope, v: &Map<String, Value>) -> ApiResult<()> {
    let m: Mail = serde_json::from_value(Value::Object(v.clone())).unwrap_or_default();
    let org = ev.org_id.as_str();
    let mailbox = m.mailbox.trim().to_lowercase();
    if !mailbox.is_empty() {
        heard(records, org, &mailbox).await?;
    }
    let Some(from) = crate::rules::email_key(&m.from) else {
        return Ok(());
    };
    // An automatic reply or bounce says nothing about the person, and a colleague is no lead.
    if m.automated || from == mailbox || records.staff().is_staff(org, &from).await? {
        return Ok(());
    }
    let known = people(records, org, &from).await?;
    let mut leads = known.leads;
    if leads.is_empty() && known.contact.is_none() {
        if !settings(records, org).await?.0.contains(&mailbox) {
            return Ok(());
        }
        let who = Person {
            name: m.name.trim().to_owned(),
            email: from.clone(),
            sources: vec!["other".into()],
            notes: format!("Wrote to {mailbox}: {}", m.subject.trim()),
            ..Person::default()
        };
        leads.push(open_lead(records, org, &who, MAIL).await?);
    }
    let contact = known.contact.as_ref();
    // Everybody else in the conversation gets an answer to it too.
    let mut others: Vec<String> = Vec::new();
    for one in m.to.iter().chain(&m.cc) {
        let one = one.trim().to_lowercase();
        if is_email(&one) && one != mailbox && one != from && !others.contains(&one) {
            others.push(one);
        }
    }
    let before = if m.references.trim().is_empty() {
        &m.in_reply_to
    } else {
        &m.references
    };
    let log = NewLog {
        kind: "EMAIL".into(),
        contact_name: if m.name.trim().is_empty() {
            contact
                .and_then(|c| text(&c.values, "name"))
                .unwrap_or_default()
        } else {
            m.name.trim().to_owned()
        },
        contact_value: from.clone(),
        subject: m.subject.trim().to_owned(),
        body: m.text.trim().to_owned(),
        status: "RECEIVED".into(),
        provider: mailbox.clone(),
        cc: others.join(", "),
        by: MAIL.into(),
        ..NewLog::default()
    };
    let id = ev.data["id"].as_str().unwrap_or_default();
    let message = [m.message_id.trim(), id]
        .into_iter()
        .find(|k| !k.is_empty())
        .unwrap_or_default();
    let received = Received {
        key: format!("{org}|{from}|{message}"),
        at: m.at.clone(),
        contact: contact.map(|c| c.id.clone()).unwrap_or_default(),
        attachments: m.attachments.into_iter().map(|a| a.name).collect(),
        message_id: m.message_id.trim().to_owned(),
        references: before.trim().to_owned(),
    };
    // A contact whose company has no lead keeps the mail in the CRM's log all the same.
    let mut to: Vec<String> = leads.into_iter().map(|l| l.id).collect();
    if to.is_empty() {
        to.push(String::new());
    }
    for lead in to {
        let one = NewLog {
            lead,
            ..log.clone()
        };
        comms::receive(records, org, one, &received).await?;
    }
    if let Some(c) = contact {
        touched(records, org, c, &m.at).await?;
    }
    Ok(())
}

/// Moves a contact's "Last contacted" forward to the day of the mail.
async fn touched(records: &Records, org: &str, c: &RecordView, at: &str) -> ApiResult<()> {
    let day = at.get(..10).filter(|d| portal_engine::values::is_date(d));
    let before = text(&c.values, "lastContacted").unwrap_or_default();
    let Some(day) = day.filter(|d| *d > before.as_str()) else {
        return Ok(());
    };
    let mut values = c.values.clone();
    values.insert("lastContacted".into(), json!(day));
    let by = Actor::person(MAIL);
    // Somebody saved the contact this very moment: their version stays.
    records
        .update(org, "contacts", &c.id, &values, c.version, &by)
        .await?;
    Ok(())
}

struct Known {
    leads: Vec<RecordView>,
    /// A contact of the CRM with the address.
    contact: Option<RecordView>,
}

pub(crate) async fn matching(
    records: &Records,
    org: &str,
    module: &str,
    by: Document,
) -> ApiResult<Vec<RecordView>> {
    let mut q = doc! { "orgId": org, "deletedAt": Bson::Null };
    q.extend(by);
    let found: Vec<Document> = records
        .coll(module)
        .find(q)
        .sort(doc! { "createdAt": -1, "_id": 1 })
        .limit(200)
        .await?
        .try_collect()
        .await?;
    Ok(found.iter().map(RecordView::from_doc).collect())
}

pub(crate) fn exactly(value: &str) -> Document {
    doc! { "$regex": format!("^\\s*{}\\s*$", regex::escape(value.trim())), "$options": "i" }
}

/// The leads that have the address on one of their contact rows.
pub async fn leads_with(records: &Records, org: &str, email: &str) -> ApiResult<Vec<RecordView>> {
    let inside = doc! { "$regex": regex::escape(email), "$options": "i" };
    let by = doc! { "$or": [{ "values.email": inside.clone() }, { "values.contacts": inside }] };
    let mut leads = matching(records, org, service::MODULE, by).await?;
    leads.retain(|l| {
        let keys = social::keys_of(&l.id, &l.values);
        keys.emails.iter().any(|e| e == email)
    });
    leads.truncate(MAX_LEADS);
    Ok(leads)
}

/// Who the CRM knows with this address: its leads, else the contact with it and the leads of that contact's company.
async fn people(records: &Records, org: &str, email: &str) -> ApiResult<Known> {
    let leads = leads_with(records, org, email).await?;
    let by = doc! { "values.email": exactly(email) };
    let contact = matching(records, org, "contacts", by)
        .await?
        .into_iter()
        .next();
    let company = contact.as_ref().and_then(|c| text(&c.values, "company"));
    let Some(company) = company.filter(|_| leads.is_empty()) else {
        return Ok(Known { leads, contact });
    };
    let by = doc! { "$or": [{ "values.company": exactly(&company) }, { "values.name": exactly(&company) }] };
    let mut leads = matching(records, org, service::MODULE, by).await?;
    leads.truncate(MAX_LEADS);
    Ok(Known { leads, contact })
}

// ---- Website forms ----

/// A form sent on the organization's website: a new lead, unless one with the address is there. What was written
/// shows under the lead's form responses either way (`social::on_event`).
async fn form(records: &Records, org: &str, v: &Map<String, Value>) -> ApiResult<()> {
    let of = |k: &str| social::vs(v, k);
    let Some(email) = crate::rules::email_key(&of("email")) else {
        return Ok(());
    };
    if !leads_with(records, org, &email).await?.is_empty() {
        return Ok(());
    }
    let campaign = format!("From the website campaign “{}”.", of("campaignName"));
    let who = Person {
        name: of("name"),
        email,
        phone: of("phone"),
        sources: vec!["website".into()],
        notes: format!("{campaign}\n{}", of("message")).trim().to_owned(),
        ..Person::default()
    };
    open_lead(records, org, &who, FORM).await?;
    Ok(())
}

/// A lead for somebody the CRM does not know. When the lead form would refuse it (a detail the organization requires,
/// a phone number another lead has), the person is kept as they are for somebody to complete.
pub(super) async fn open_lead(
    records: &Records,
    org: &str,
    who: &Person,
    by: &str,
) -> ApiResult<RecordView> {
    let phone = who.phone.trim();
    let known = [&who.name, &who.email, &who.handle, &who.phone];
    let name = known.into_iter().find(|n| n.chars().count() >= 2);
    let name: String = name.map_or_else(String::new, |n| n.chars().take(120).collect());
    let phone = if model::valid_phone(phone) { phone } else { "" };
    let sources = service::labelled(records, org, "leadSource");
    let has = |s: &&String| sources.iter().any(|(known, _)| known == *s);
    let mut raw = who.more.clone();
    raw.insert("name".into(), json!(name));
    raw.insert(
        "notes".into(),
        json!(who.notes.chars().take(NOTES).collect::<String>()),
    );
    if let Some(s) = who.sources.iter().find(has) {
        raw.insert("leadSource".into(), json!(s));
    }
    let mut whole = raw.clone();
    let row = json!([{ "name": who.name, "email": who.email, "phone": phone }]);
    whole.insert("contacts".into(), row);
    if !who.handle.is_empty() {
        whole.insert("profile".into(), json!({ "handle": who.handle }));
    }
    match service::create(records, org, &whole, by).await {
        Err(e) if e.status == StatusCode::UNPROCESSABLE_ENTITY => {}
        done => return done,
    }
    if !who.email.is_empty() {
        raw.insert("email".into(), json!(who.email));
    }
    raw.insert("stage".into(), json!("new"));
    if !phone.is_empty() {
        raw.insert("phone".into(), json!(phone));
    }
    records
        .create(org, service::MODULE, &raw, None, &Actor::person(by))
        .await
}

// ---- Settings ----

async fn heard(records: &Records, org: &str, mailbox: &str) -> ApiResult<()> {
    let set = doc! { "org": org, "mailbox": mailbox, "lastAt": DateTime::now() };
    store::coll(&records.db, INBOXES)
        .update_one(
            doc! { "_id": format!("{org}:{mailbox}") },
            doc! { "$set": set },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// The inboxes whose unknown senders become leads, and the revision.
async fn settings(records: &Records, org: &str) -> ApiResult<(Vec<String>, i64)> {
    let (data, revision) = store::setting(&records.db, org, KIND).await?;
    let list = data.and_then(|d| serde_json::from_value(d["leadInboxes"].clone()).ok());
    Ok((list.unwrap_or_default(), revision))
}

/// The settings page: the inboxes that make leads, and the ones mails have come from.
pub async fn view(records: &Records, org: &str) -> ApiResult<Value> {
    let (chosen, revision) = settings(records, org).await?;
    let found: Vec<Document> = store::coll(&records.db, INBOXES)
        .find(doc! { "org": org })
        .sort(doc! { "_id": 1 })
        .limit(100)
        .await?
        .try_collect()
        .await?;
    let inboxes: Vec<&str> = found
        .iter()
        .filter_map(|d| d.get_str("mailbox").ok())
        .collect();
    Ok(json!({ "leadInboxes": chosen, "inboxes": inboxes, "revision": revision }))
}

/// Chooses the inboxes whose unknown senders become leads; none switches it off.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Choice {
    /// Addresses of inboxes connected in Integrations. Empty: an unknown sender is never made a lead.
    pub lead_inboxes: Vec<String>,
    /// The revision the settings were read with.
    pub revision: i64,
}

pub async fn save(records: &Records, org: &str, c: &Choice, by: &str) -> ApiResult<Value> {
    let mut list: Vec<String> = Vec::new();
    for raw in c.lead_inboxes.iter().filter(|x| !x.trim().is_empty()) {
        let Some(address) = crate::rules::email_key(raw) else {
            let mut wrong = model::Errors::new();
            wrong.insert(
                "leadInboxes".into(),
                format!("{} is no email address", raw.trim()),
            );
            return Err(service::invalid(wrong));
        };
        if !list.contains(&address) {
            list.push(address);
        }
    }
    if list.len() > MAX_INBOXES {
        return Err(ApiError::bad_request(format!(
            "Choose at most {MAX_INBOXES} inboxes."
        )));
    }
    let data = json!({ "leadInboxes": list });
    store::save_setting(&records.db, org, KIND, &data, c.revision, by).await?;
    view(records, org).await
}
