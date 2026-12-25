//! Who a customer is. A phone number (its last ten digits) belongs to one customer of an organization; someone known only
//! by email is found by it until they give a phone. What is counted about a customer comes from their timeline.

use crate::kit::{Get, Values, conflict, find, invalid, locked, must, patch, rupees, vals};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use serde_json::{Value, json};

/// What the portal counts by itself; nobody edits it.
pub const COUNTED: [&str; 10] = [
    "portals",
    "visits",
    "spent",
    "points",
    "rating",
    "firstSeen",
    "lastSeen",
    "phoneKey",
    "emailKey",
    "referralCode",
];

/// The digits a phone is told by, or none when it is too short to be one.
pub fn phone_key(phone: &str) -> Option<String> {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    (digits.len() >= 7).then(|| digits[digits.len().saturating_sub(10)..].to_owned())
}

/// What is known about someone when they turn up.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub name: String,
    pub phone: String,
    pub email: String,
}

pub async fn by_key(records: &Records, org: &str, key: &str) -> ApiResult<Option<RecordView>> {
    Ok(find(records, org, "customers", json!({ "phoneKey": key }))
        .await?
        .into_iter()
        .next())
}

/// The customer someone is, made when there is none; none when neither a phone nor an email is known.
pub async fn know(
    records: &Records,
    org: &str,
    who: &Seen,
    by: &Actor,
) -> ApiResult<Option<RecordView>> {
    let key = phone_key(&who.phone);
    let email = Some(who.email.trim().to_lowercase()).filter(|e| is_email(e));
    if key.is_none() && email.is_none() {
        return Ok(None);
    }
    locked(records, org, "people", async {
        let mut known = match &key {
            Some(k) => by_key(records, org, k).await?,
            None => None,
        };
        if let (None, Some(e)) = (&known, &email) {
            // A family may share an email, so someone with another phone is someone else.
            let same = find(records, org, "customers", json!({ "email": e })).await?;
            known = same
                .into_iter()
                .find(|c| key.is_none() || c.s("phoneKey").is_empty());
        }
        let mut news = Values::new();
        let mut learn = |field: &str, value: &str| {
            let has = known.as_ref().is_some_and(|c| !c.s(field).is_empty());
            if !has && !value.is_empty() {
                news.insert(field.to_owned(), json!(value));
            }
        };
        learn("name", who.name.trim());
        if let Some(k) = &key {
            learn("phone", who.phone.trim());
            learn("phoneKey", k);
        }
        learn("email", email.as_deref().unwrap_or_default());
        match known {
            Some(c) if news.is_empty() => Ok(Some(c)),
            Some(c) => patch(records, org, "customers", &c.id, &news, by)
                .await
                .map(Some),
            None => {
                let mut v = fresh();
                v.insert(
                    "name".into(),
                    json!(if key.is_some() {
                        who.phone.trim()
                    } else {
                        who.email.trim()
                    }),
                );
                v.extend(news);
                records
                    .create(org, "customers", &v, None, by)
                    .await
                    .map(Some)
            }
        }
    })
    .await
}

/// The counts of someone who did nothing yet.
pub fn fresh() -> Values {
    vals(json!({ "marketing": true, "whatsapp": true, "visits": 0, "spent": 0, "points": 0 }))
}

/// A write on the generic screens and MCP: the counts stay what they are, and a phone stays with its customer.
pub async fn guard(
    records: &Records,
    org: &str,
    now: Option<&RecordView>,
    v: &mut Values,
) -> ApiResult<()> {
    for key in COUNTED {
        match now.and_then(|c| c.values.get(key)) {
            Some(x) => v.insert(key.to_owned(), x.clone()),
            None => v.remove(key),
        };
    }
    if now.is_none() {
        for key in ["visits", "spent", "points"] {
            v.insert(key.to_owned(), json!(0));
        }
    }
    let key = phone_key(v.s("phone"));
    if key.is_none() && !v.s("phone").is_empty() {
        return Err(invalid("phone", "Enter a full phone number."));
    }
    if key.is_none() && v.s("email").is_empty() && v.s("kind") != "company" {
        return Err(invalid("phone", "Give a phone number or an email."));
    }
    if let Some(k) = &key
        && let Some(other) = by_key(records, org, k).await?
        && now.is_none_or(|c| c.id != other.id)
    {
        return Err(invalid(
            "phone",
            format!("This number belongs to {}.", other.s("name")),
        ));
    }
    // Only the person who has an email confirms it, together with the phone it stands beside.
    let same = |c: &RecordView| {
        c.s("emailKey") == v.s("email").trim().to_lowercase()
            && key.as_deref() == Some(c.s("phoneKey"))
    };
    if !now.is_some_and(same) {
        v.remove("emailKey");
    }
    v.insert("phoneKey".into(), json!(key));
    Ok(())
}

/// Counts a customer's timeline and feedback again.
pub async fn count(records: &Records, org: &str, id: &str, by: &Actor) -> ApiResult<RecordView> {
    let one = async |coll: &str, group: Document| -> ApiResult<Document> {
        let mine = doc! { "orgId": org, "deletedAt": null, "values.customer": id };
        let mut rows = records
            .db
            .collection::<Document>(coll)
            .aggregate([doc! { "$match": mine }, doc! { "$group": group }])
            .await?;
        Ok(if rows.advance().await? {
            rows.deserialize_current()?
        } else {
            Document::new()
        })
    };
    let when = |what: &str| doc! { "$cond": ["$values.counted", what, 0] };
    let sums = one(
        "activity",
        doc! {
            "_id": null, "spent": { "$sum": when("$values.amount") },
            "ones": { "$sum": { "$cond": ["$values.counted", 1, 0] } },
            "first": { "$min": "$values.at" }, "last": { "$max": "$values.at" }, "portals": { "$addToSet": "$values.portal" },
        },
    )
    .await?;
    let rated = one(
        "feedback",
        doc! { "_id": null, "rating": { "$avg": "$values.rating" } },
    )
    .await?;
    let number = |d: &Document, key: &str| match d.get(key) {
        Some(mongodb::bson::Bson::Double(x)) => *x,
        Some(mongodb::bson::Bson::Int32(x)) => f64::from(*x),
        #[allow(clippy::cast_precision_loss)]
        Some(mongodb::bson::Bson::Int64(x)) => *x as f64,
        _ => 0.0,
    };
    let mut portals: Vec<String> = sums
        .get_array("portals")
        .map(|a| {
            a.iter()
                .filter_map(|p| p.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    portals.sort();
    let rating = number(&rated, "rating");
    let v = vals(json!({
        "visits": number(&sums, "ones"), "spent": rupees(number(&sums, "spent")), "portals": portals,
        "firstSeen": sums.get_str("first").ok(), "lastSeen": sums.get_str("last").ok(),
        "rating": (rating > 0.0).then(|| (rating * 10.0).round() / 10.0),
    }));
    patch(records, org, "customers", id, &v, by).await
}

/// Everything about a customer on one page; the timeline newest first.
pub async fn page(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let c = must(records, org, "customers", id).await?;
    let mine = async |module: &str, by: &str| -> ApiResult<Vec<Value>> {
        let mut rows = find(records, org, module, json!({ "customer": id })).await?;
        rows.sort_by(|a, b| (b.s(by), &b.created_at).cmp(&(a.s(by), &a.created_at)));
        rows.truncate(200);
        Ok(rows.iter().map(RecordView::json).collect())
    };
    Ok(json!({
        "customer": c.json(), "activity": mine("activity", "at").await?, "points": mine("points", "").await?,
        "vouchers": mine("vouchers", "").await?, "feedback": mine("feedback", "").await?, "signIns": mine("sign-ins", "").await?,
    }))
}

/// Joins two records of the same person: everything of `from` goes to `into`, which learns what it did not know.
pub async fn merge(
    records: &Records,
    org: &str,
    into: &str,
    from: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    if into == from {
        return Err(conflict("This is the same customer."));
    }
    let after = locked(records, org, "people", async {
        let keep = must(records, org, "customers", into).await?;
        let gone = must(records, org, "customers", from).await?;
        // First the record that ends, so that its phone is free.
        records
            .set_deleted(org, "customers", from, true, None, who)
            .await?;
        for module in [
            "activity",
            "points",
            "vouchers",
            "feedback",
            "complaints",
            "sign-ins",
            "notices",
            "referrals",
            "account-deletions",
        ] {
            for r in find(records, org, module, json!({ "customer": from })).await? {
                let after = patch(
                    records,
                    org,
                    module,
                    &r.id,
                    &vals(json!({ "customer": into })),
                    who,
                )
                .await?;
                if module == "sign-ins" {
                    portal_engine::customer::remember(records, org, &after.values).await?;
                }
            }
        }
        let mut v = Values::new();
        for (key, value) in &gone.values {
            let empty = matches!(keep.values.get(key), None | Some(Value::Null))
                || keep.values.get(key) == Some(&json!(""));
            if empty && !COUNTED.contains(&key.as_str()) {
                v.insert(key.clone(), value.clone());
            }
        }
        if keep.s("phoneKey").is_empty() {
            v.insert("phoneKey".into(), json!(gone.s("phoneKey")));
        }
        let mut tags = keep.list("tags");
        tags.extend(
            gone.list("tags")
                .into_iter()
                .filter(|t| !keep.list("tags").contains(t)),
        );
        v.insert("tags".into(), json!(tags));
        v.extend(crate::wishes::joined(&keep, &gone));
        v.insert("points".into(), json!(keep.f("points") + gone.f("points")));
        crate::referrals::joined(records, org, into, from, who).await?;
        patch(records, org, "customers", into, &v, who).await
    })
    .await?;
    count(records, org, &after.id, who).await
}

#[cfg(test)]
mod tests {
    use super::phone_key;

    #[test]
    fn a_phone_is_its_last_ten_digits() {
        assert_eq!(phone_key("+91 98765-43210"), phone_key("098765 43210"));
        assert_eq!(phone_key("5551234").as_deref(), Some("5551234"));
        assert_eq!(phone_key("12 34"), None);
    }
}
