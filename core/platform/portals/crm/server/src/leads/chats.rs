//! People Marketing passed on from a chat on social media (`marketing.chat-leads.created`): each chat belongs to one
//! lead, the one with the person's email or phone, else a new one. What Marketing knew (network, handle, need and how
//! keen its AI found them) is kept with the chat and shows on the lead's Social chats, whoever the lead came from.
//! The same chat again changes what is known, never the lead it belongs to.

use super::inbound::{Person, leads_with, matching, open_lead};
use super::social::{NETWORKS, keys_of, phone_tail, vs};
use super::{comms, service};
use crate::rules::email_key;
use crate::store;
use futures::TryStreamExt;
use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};

pub const EVENT: &str = "marketing.chat-leads.created";
const CHATS: &str = "crm_chat_leads";
/// Who a lead made here is by.
const CHAT: &str = "social-chat";

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    let keys = doc! { "org": 1, "lead": 1 };
    store::coll(db, CHATS)
        .create_index(IndexModel::builder().keys(keys).build())
        .await?;
    Ok(())
}

pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let (Some(chat), Some(v)) = (ev.data["id"].as_str(), ev.data["values"].as_object()) else {
        return Ok(());
    };
    if ev.kind != EVENT {
        return Ok(());
    }
    keep(records, ev, chat, v).await.map_err(|e| e.message)
}

async fn keep(
    records: &Records,
    ev: &Envelope,
    chat: &str,
    v: &Map<String, Value>,
) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let coll = store::coll(&records.db, CHATS);
    let key = doc! { "_id": format!("{org}:{chat}") };
    let before = coll.find_one(key.clone()).await?;
    let lead = match before.and_then(|d| d.get_str("lead").ok().map(str::to_owned)) {
        // Also when somebody deleted the lead since: the chat does not bring it back.
        Some(lead) => lead,
        None => match lead_of(records, org, v).await? {
            Some(l) => l.id,
            None => return Ok(()),
        },
    };
    let score = v.get("score").and_then(Value::as_f64);
    let set = doc! {
        "org": org, "lead": lead, "network": vs(v, "network").to_lowercase(), "handle": handle(v), "name": vs(v, "name"),
        "need": vs(v, "need"), "score": score.map(|s| s.clamp(0.0, 100.0).round() as i64), "interest": vs(v, "lead"),
        "by": &ev.actor, "at": &ev.occurred_at,
    };
    coll.update_one(key, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

fn handle(v: &Map<String, Value>) -> String {
    vs(v, "handle").trim_start_matches('@').to_owned()
}

/// The person's lead: one with their email, else with their phone, else a new one. None without both.
async fn lead_of(
    records: &Records,
    org: &str,
    v: &Map<String, Value>,
) -> ApiResult<Option<RecordView>> {
    let email = email_key(&vs(v, "email"));
    let tail = phone_tail(&vs(v, "phone"));
    let mut found = Vec::new();
    if let Some(e) = &email {
        found = leads_with(records, org, e).await?;
    }
    if let Some(t) = tail.as_deref().filter(|_| found.is_empty()) {
        found = leads_with_phone(records, org, t).await?;
    }
    if found.is_empty() && (email.is_some() || tail.is_some()) {
        let who = person(records, org, v, email.unwrap_or_default()).await?;
        found.push(open_lead(records, org, &who, CHAT).await?);
    }
    Ok(found.into_iter().next())
}

/// The leads with a number that ends in these digits, however it is written, the newest first.
pub(super) async fn leads_with_phone(
    records: &Records,
    org: &str,
    tail: &str,
) -> ApiResult<Vec<RecordView>> {
    let digits: Vec<String> = tail.chars().map(String::from).collect();
    let written = doc! { "$regex": digits.join("[^0-9]*") };
    let fields = ["phone", "whatsapp", "contacts"];
    let any: Vec<Document> = fields
        .iter()
        .map(|f| doc! { format!("values.{f}"): written.clone() })
        .collect();
    let mut leads = matching(records, org, service::MODULE, doc! { "$or": any }).await?;
    leads.retain(|l| keys_of(&l.id, &l.values).phones.iter().any(|p| p == tail));
    Ok(leads)
}

async fn person(
    records: &Records,
    org: &str,
    v: &Map<String, Value>,
    email: String,
) -> ApiResult<Person> {
    let (network, handle) = (vs(v, "network").to_lowercase(), handle(v));
    // Brackets and dots do not fit the lead's phone field.
    let written = vs(v, "phone");
    let phone = written
        .chars()
        .filter(|c| c.is_ascii_digit() || "+- ".contains(*c))
        .collect();
    let mut more = Map::new();
    for (k, most) in [("company", 120), ("city", 80)] {
        more.insert(
            k.into(),
            json!(vs(v, k).chars().take(most).collect::<String>()),
        );
    }
    let priority = match vs(v, "lead").as_str() {
        "hot" => "high",
        "cold" => "low",
        _ => "medium",
    };
    more.insert("priority".into(), json!(priority));
    let assignee = vs(v, "assignee").to_lowercase();
    if !assignee.is_empty() && records.staff().is_staff(org, &assignee).await? {
        more.insert("assignee".into(), json!(assignee));
    }
    let platform = if network == "x" {
        "x-twitter"
    } else {
        &network
    };
    let platforms = service::labelled(records, org, "platform");
    if platforms.iter().any(|(p, _)| p == platform) {
        more.insert("platform".into(), json!(platform));
    }
    let at = if handle.is_empty() {
        String::new()
    } else {
        format!(" (@{handle})")
    };
    let place = if NETWORKS.contains(&network.as_str()) {
        format!("a chat on {}", label(&network))
    } else {
        "a chat".to_owned()
    };
    Ok(Person {
        name: vs(v, "name"),
        email,
        phone,
        sources: vec![network, "social".into(), "other".into()],
        notes: format!("From {place}{at}.\n{}", vs(v, "need"))
            .trim()
            .to_owned(),
        more,
        handle,
    })
}

fn label(network: &str) -> String {
    match network {
        "youtube" => "YouTube".into(),
        "linkedin" => "LinkedIn".into(),
        other => {
            let mut c = other.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        }
    }
}

async fn rows(records: &Records, org: &str, lead: &str) -> ApiResult<Vec<Document>> {
    Ok(store::coll(&records.db, CHATS)
        .find(doc! { "org": org, "lead": lead })
        .sort(doc! { "at": -1 })
        .await?
        .try_collect()
        .await?)
}

/// The handles of a lead's chats: they find its messages also when the lead itself has no handle.
pub async fn handles(records: &Records, org: &str, lead: &str) -> ApiResult<Vec<String>> {
    let rows = rows(records, org, lead).await?;
    let all = rows.iter().map(|d| comms::s(d, "handle").to_lowercase());
    Ok(all.filter(|h| !h.is_empty()).collect())
}

/// What Marketing said when it passed the lead's chats on, the newest first.
pub async fn of_lead(records: &Records, org: &str, lead: &str) -> ApiResult<Vec<Value>> {
    let rows = rows(records, org, lead).await?;
    let text = |d: &Document, k: &str| comms::s(d, k);
    Ok(rows
        .iter()
        .map(|d| json!({ "network": text(d, "network"), "handle": text(d, "handle"), "name": text(d, "name"), "need": text(d, "need"),
            "score": d.get_i64("score").ok(), "interest": text(d, "interest"), "by": text(d, "by"), "at": text(d, "at") }))
        .collect())
}

/// A deleted lead's chats keep only which lead they belonged to.
pub async fn forget(records: &Records, org: &str, lead: &str) -> ApiResult<()> {
    let gone = doc! { "handle": "", "name": "", "need": "" };
    store::coll(&records.db, CHATS)
        .update_many(doc! { "org": org, "lead": lead }, doc! { "$set": gone })
        .await?;
    Ok(())
}
