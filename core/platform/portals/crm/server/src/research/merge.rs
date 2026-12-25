//! "Add missing details": what was found about a business that is a lead already goes into that lead, but only where
//! the lead has nothing yet. New phones and emails join its contacts. Nothing the lead has is changed.

use super::candidate::{self, Clean};
use super::service;
use crate::leads;
use crate::leads::model::{Contact, contacts_of, valid_phone};
use crate::rules::{email_key, phone_key, text};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::values::is_email;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// Which lead gets the details, and where they come from: a candidate of the review queue, or the details themselves.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Merge {
    /// The lead's id.
    pub lead: String,
    /// A candidate that is this lead already; its details are used.
    pub candidate: Option<String>,
    pub company: String,
    pub category: String,
    pub city: String,
    pub area: String,
    pub website: String,
    pub social_profile: String,
    /// A map link of the exact place.
    pub map_link: String,
    pub phones: Vec<String>,
    pub emails: Vec<String>,
}

impl Merge {
    fn take(&mut self, c: Clean) {
        self.company = c.company;
        self.category = c.category;
        self.city = c.city;
        self.area = c.area;
        self.website = c.website;
        self.social_profile = c.social_profile;
        self.phones = c.phones;
        self.emails = c.emails;
    }
}

/// Puts the phones (or emails) the contacts do not have into the first contact without one, else into a new one.
fn join(
    contacts: &mut Vec<Contact>,
    found: &[String],
    key: fn(&str) -> Option<String>,
    has: fn(&Contact) -> Vec<&String>,
    slot: fn(&mut Contact) -> &mut String,
) -> bool {
    let before = contacts.clone();
    for one in found.iter().map(|f| f.trim()) {
        let k = key(one);
        if k.is_none() || contacts.iter().flat_map(has).any(|v| key(v) == k) {
            continue;
        }
        let free = contacts.iter().position(|c| {
            let mut c = c.clone();
            slot(&mut c).trim().is_empty()
        });
        let at = free.unwrap_or_else(|| {
            contacts.push(Contact::default());
            contacts.len() - 1
        });
        *slot(&mut contacts[at]) = one.to_owned();
    }
    *contacts != before
}

/// Fills the lead's empty details: `{ lead, name, filled }`, where `filled` names what was added.
pub async fn merge(records: &Records, org: &str, mut m: Merge, by: &str) -> ApiResult<Value> {
    let candidate = m.candidate.take().filter(|c| !c.is_empty());
    if let Some(id) = &candidate {
        let c = service::found(records, org, id).await?;
        let l = leads::service::lead(records, org, &m.lead).await?;
        if candidate::duplicates(&c, std::iter::once((l.id.as_str(), &l.values))).is_empty() {
            return Err(ApiError::bad_request(
                "This lead shares no phone, email, website or social profile with what was found.",
            ));
        }
        m.take(c);
    }
    let lead = leads::service::lead(records, org, &m.lead).await?;
    let mut patch = Map::new();
    let mut filled: Vec<&str> = Vec::new();
    for (key, label, value) in [
        ("company", "company", &m.company),
        ("category", "category", &m.category),
        ("city", "city", &m.city),
        ("area", "area", &m.area),
        ("website", "website", &m.website),
        ("socialProfile", "social profile", &m.social_profile),
        ("mapLink", "map link", &m.map_link),
    ] {
        let value = value.trim();
        if !value.is_empty()
            && text(&lead.values, key)
                .unwrap_or_default()
                .trim()
                .is_empty()
        {
            patch.insert(key.into(), json!(value));
            filled.push(label);
        }
    }
    let mut contacts = contacts_of(&lead.values);
    m.phones.retain(|p| valid_phone(p));
    m.emails.retain(|e| is_email(e.trim()));
    let phones = join(
        &mut contacts,
        &m.phones,
        phone_key,
        |c| vec![&c.phone, &c.whatsapp],
        |c| &mut c.phone,
    );
    let emails = join(
        &mut contacts,
        &m.emails,
        email_key,
        |c| vec![&c.email],
        |c| &mut c.email,
    );
    for (added, label) in [(phones, "phone"), (emails, "email")] {
        if added {
            filled.push(label);
        }
    }
    if phones || emails {
        patch.insert("contacts".into(), json!(contacts));
    }
    if !patch.is_empty() {
        leads::service::update(records, org, &lead.id, &patch, Some(lead.version), by).await?;
    }
    if let Some(id) = &candidate {
        service::merged(records, org, id, &lead.id, &filled, by).await?;
    }
    Ok(json!({ "lead": lead.id, "name": text(&lead.values, "name"), "filled": filled }))
}
