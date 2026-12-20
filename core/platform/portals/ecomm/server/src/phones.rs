//! Who pays on delivery proves their phone number first, when the shop wants that: Communications sends a code, and
//! Integrations asks for it on a page of its own. The code never passes through here; what counts is the answer, and
//! only for the number and the browser it was asked for.

use crate::in_tx;
use crate::own::{self, read};
use crate::settings::Settings;
use crate::util::{bad_field, conflict, from_now, new_id, now_ms, s};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const COLL: &str = "_shop_phone_checks";
const ASK: &str = "otp-requests";
pub const EVENTS: [&str; 2] = [
    "communications.otp-logs.created",
    "communications.otp-logs.updated",
];
/// A proven number counts for an order this long.
const COUNTS: i64 = 30 * 60_000;
/// Until somebody may ask for another code, and the most in an hour for one number.
const PAUSE: i64 = 30_000;
const MOST: u64 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Check {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    phone: String,
    /// The hash of the browser's key for its order.
    key: String,
    /// `asked`, `sent`, `verified`, `failed` or `expired`.
    status: String,
    /// Where the code is typed in.
    page: String,
    asked_at: i64,
    expires_at: DateTime,
}

impl Check {
    fn json(&self) -> Value {
        json!({ "id": self.id, "status": self.status, "page": Some(&self.page).filter(|p| !p.is_empty()) })
    }
}

/// A phone number with its country code: `+442079460000`.
pub fn whole(phone: &str, settings: &Settings) -> ApiResult<String> {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    let number = if phone.trim().starts_with('+') {
        digits
    } else if let Some(rest) = digits.strip_prefix("00") {
        rest.to_owned()
    } else if settings.online.country.is_empty() {
        let why = "Enter the number with its country code, starting with +.";
        return Err(bad_field("phone", why));
    } else {
        let country = settings.online.country.trim_start_matches('+');
        format!("{country}{}", digits.trim_start_matches('0'))
    };
    if (8..=15).contains(&number.len()) {
        Ok(format!("+{number}"))
    } else {
        Err(bad_field("phone", "Enter a whole phone number."))
    }
}

/// Sends a code to the number, or answers the one that is on its way or was typed in already.
pub async fn ask(
    records: &Records,
    org: &str,
    settings: &Settings,
    phone: &str,
    key: &str,
    by: &Actor,
) -> ApiResult<Value> {
    if settings.online.code.is_empty() {
        return Err(conflict("The shop needs no code."));
    }
    let phone = whole(phone, settings)?;
    let all = records.db.collection::<Document>(COLL);
    let mine =
        doc! { "orgId": org, "phone": &phone, "key": key, "expiresAt": { "$gt": DateTime::now() } };
    let newest = all.find_one(mine).sort(doc! { "askedAt": -1 }).await?;
    if let Some(c) = newest.map(read::<Check>).transpose()? {
        let fresh = ["asked", "sent"].contains(&c.status.as_str());
        if c.status == "verified" || (fresh && c.asked_at > now_ms() - PAUSE) {
            return Ok(c.json());
        }
    }
    let lately = doc! { "$gt": now_ms() - 3_600_000 };
    let theirs = doc! { "orgId": org, "phone": &phone, "askedAt": lately };
    if all.count_documents(theirs).await? >= MOST {
        let why = "This number got many codes already. Wait an hour, or pay another way.";
        return Err(bad_field("phone", why));
    }
    let check = Check {
        id: new_id(),
        org_id: org.to_owned(),
        phone,
        key: key.to_owned(),
        status: "asked".into(),
        page: String::new(),
        asked_at: now_ms(),
        expires_at: from_now(COUNTS),
    };
    let made: ApiResult<()> = in_tx!(records, org, by, |tx| {
        let want = json!({ "identifier": check.phone, "channel": settings.online.code, "purpose": "order" });
        tx.ask(ASK, &check.id, &want).await?;
        tx.insert(COLL, own::write(&check)?).await
    });
    made?;
    Ok(check.json())
}

/// How the code `id` of this browser stands.
pub async fn state(records: &Records, org: &str, id: &str, key: &str) -> ApiResult<Value> {
    let one = doc! { "_id": id, "orgId": org, "key": key };
    let found = own::some(records, COLL, one, 1).await?.into_iter().next();
    let check: Check = read(found.ok_or_else(|| ApiError::not_found("Ask for a new code."))?)?;
    Ok(check.json())
}

/// Whether the number was proven for the order of this key.
pub async fn confirmed(records: &Records, org: &str, phone: &str, key: &str) -> ApiResult<()> {
    let good = doc! {
        "orgId": org, "phone": phone, "key": key, "status": "verified", "expiresAt": { "$gt": DateTime::now() },
    };
    if own::some(records, COLL, good, 1).await?.is_empty() {
        Err(bad_field("phoneCode", "Confirm your phone number first."))
    } else {
        Ok(())
    }
}

/// What became of a code. Only Communications counts.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let source = ev.data.get("source").and_then(Value::as_str);
    let mine = format!("{}.{ASK}:", records.def.id);
    let id = source.and_then(|s| s.strip_prefix(&mine));
    let values = ev.data.get("values").and_then(Value::as_object);
    let (Some(id), Some(v), "communications") = (id, values, ev.source.as_str()) else {
        return Ok(());
    };
    let status = s(v, "status");
    if !["sent", "verified", "failed", "expired"].contains(&status) {
        return Ok(());
    }
    let mut set = doc! { "status": status };
    let page = s(v, "page");
    if page.starts_with("https://") || page.starts_with("http://localhost") {
        set.insert("page", page);
    }
    if status == "verified" {
        set.insert("expiresAt", from_now(COUNTS));
    }
    // What is over stays as it is.
    let one = doc! { "_id": id, "orgId": &ev.org_id, "status": { "$in": ["asked", "sent"] } };
    let all = records.db.collection::<Document>(COLL);
    let done = all.update_one(one, doc! { "$set": set }).await;
    done.map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_whole_numbers() {
        let mut settings = Settings::default();
        for number in ["+44 20 7946 0000", "0044 2079460000"] {
            assert_eq!(whole(number, &settings).unwrap(), "+442079460000");
        }
        assert!(whole("020 7946 0000", &settings).is_err());
        settings.online.country = "+44".into();
        assert_eq!(whole("020 7946 0000", &settings).unwrap(), "+442079460000");
        assert!(whole("12", &settings).is_err());
    }
}
