//! Who uses a portal now. Every request of somebody for an organization says they are here; twice a minute the portal
//! tells Admin (`<portal>.presence.snapshot`), whose live board counts them. Only the address, for the counting: no page,
//! no device, and nothing that is kept in this portal.

use crate::events::Envelope;
use crate::records::Records;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// `<portal>.presence.snapshot`: `{ people: [email] }`.
pub const SUFFIX: &str = ".presence.snapshot";
/// How often a portal tells.
const EVERY: Duration = Duration::from_secs(30);

/// The people of each organization who were here since the last time.
#[derive(Debug, Default)]
pub struct Presence(Mutex<BTreeMap<String, BTreeSet<String>>>);

impl Presence {
    pub(crate) fn here(&self, org: &str, email: &str) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let people = all.entry(org.to_owned()).or_default();
        if !people.contains(email) {
            people.insert(email.to_lowercase());
        }
    }

    fn take(&self) -> BTreeMap<String, BTreeSet<String>> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Tells who was here since the last time.
pub(crate) async fn tell(records: &Records) -> Result<(), mongodb::error::Error> {
    let seen = records.presence.take();
    if !records.events {
        return Ok(());
    }
    let me = &records.def.id;
    for (org, people) in seen {
        let data = json!({ "people": people });
        let ev = Envelope::new(&format!("{me}{SUFFIX}"), me, &org, "", 0, data);
        crate::i18n::queue(records, &ev).await?;
    }
    Ok(())
}

pub(crate) async fn run(records: Records) {
    let mut every = tokio::time::interval(EVERY);
    loop {
        every.tick().await;
        if let Err(e) = tell(&records).await {
            tracing::warn!(error = %e, "telling who is here failed");
        }
    }
}
