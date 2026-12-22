//! Working time the HR portal decides: hours a day and work days of each person (`hr.work-arrangements.updated`). The
//! Tracker follows it for the expected hours of the person's days, now and when they are given access later. The last
//! word of HR is kept for everybody, the newest one wins, and a manager's own change in the Tracker stays until HR
//! says something new about that person.

use crate::invoices::{moment, said};
use crate::settings::week_days;
use crate::store::{ACCESS, ARRANGEMENTS, coll, key};
use mongodb::bson::{Bson, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;

pub const BINDING: &str = "hr.work-arrangements.updated";

/// What HR said about one person: minutes a day (none: the organization's), and work days (none: the organization's week).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrangement {
    pub target_minutes: Option<i64>,
    pub days: Option<Vec<String>>,
}

impl Arrangement {
    fn of(values: &serde_json::Value) -> Self {
        let minutes = values["targetMinutes"]
            .as_f64()
            .map(|m| m.round() as i64)
            .filter(|m| (0..=1440).contains(m));
        let days: Vec<String> = values["days"]
            .as_array()
            .map(|d| d.iter().map(said).collect())
            .unwrap_or_default();
        Self {
            target_minutes: minutes,
            days: (!days.is_empty() && week_days(&days)).then_some(days),
        }
    }

    pub fn set(&self) -> mongodb::bson::Document {
        doc! {
            "targetMinutes": self.target_minutes.map_or(Bson::Null, Bson::Int64),
            "days": self.days.clone().map_or(Bson::Null, Bson::from),
        }
    }
}

/// Keeps what HR said, unless something newer is there, and puts it on the person's access when they have one.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let email = said(&ev.data["values"]["employee"]).trim().to_lowercase();
    if ev.source != "hr" || email.is_empty() {
        return Ok(());
    }
    let (id, at) = (key(org, &email, ""), moment(&ev.occurred_at));
    let rows = coll(&records.db, ARRANGEMENTS);
    if rows
        .find_one(doc! { "_id": &id, "at": { "$gt": at } })
        .await?
        .is_some()
    {
        return Ok(());
    }
    let said_now = Arrangement::of(&ev.data["values"]);
    let mut row = said_now.set();
    row.extend(doc! { "org": org, "email": &email, "at": at });
    rows.replace_one(doc! { "_id": &id }, row)
        .upsert(true)
        .await?;
    coll(&records.db, ACCESS)
        .update_one(doc! { "_id": &id }, doc! { "$set": said_now.set() })
        .await?;
    Ok(())
}

/// What HR said about this person, if it said anything.
pub async fn of(records: &Records, org: &str, email: &str) -> ApiResult<Option<Arrangement>> {
    let row = coll(&records.db, ARRANGEMENTS)
        .find_one(doc! { "_id": key(org, email, "") })
        .await?;
    Ok(row.map(|r| Arrangement {
        target_minutes: r.get_i64("targetMinutes").ok(),
        days: r.get_array("days").ok().map(|d| {
            d.iter()
                .filter_map(|b| b.as_str().map(str::to_owned))
                .collect()
        }),
    }))
}
