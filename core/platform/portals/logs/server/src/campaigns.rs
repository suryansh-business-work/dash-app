//! Campaign logs: one row for each campaign of the Marketing and CRM portals, and one for each person it was sent to.
//! Both portals tell what happens to their campaigns by events; the rows are written here only, from those events, so
//! nobody can make one up. The numbers of a campaign (sent, delivered, failed, opened ...) follow the rows of its
//! people: each change of a person moves one count from the old state to the new one.

use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Outcome, Records};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

pub const CAMPAIGNS: &str = "campaign-logs";
pub const RECIPIENTS: &str = "campaign-recipient-logs";

/// States of a person that are counted on the campaign, one number each.
const COUNTED: [&str; 6] = ["queued", "sent", "delivered", "read", "failed", "skipped"];
const TRIES: usize = 5;

type Values = Map<String, Value>;

/// What an event is about: the portal that sent it, the module and what happened to the record.
fn what(ev: &Envelope) -> Option<(&str, &str, &str)> {
    let mut parts = ev.kind.splitn(3, '.');
    let (portal, module, verb) = (parts.next()?, parts.next()?, parts.next()?);
    (ev.source == portal && (verb == "created" || verb == "updated"))
        .then_some((portal, module, verb))
}

/// A campaign or a person of a campaign changed in Marketing or CRM.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some((portal, module, _)) = what(ev) else {
        return Ok(());
    };
    let (Some(id), Some(values)) = (ev.data["id"].as_str(), ev.data["values"].as_object()) else {
        return Ok(());
    };
    match (portal, module) {
        ("marketing", "campaigns") => {
            campaign(records, &ev.org_id, "marketing", id, &marketing(values)).await
        }
        ("crm", "broadcasts") => campaign(records, &ev.org_id, "crm", id, &broadcast(values)).await,
        ("marketing", "campaign-recipients") => {
            marketing_person(records, &ev.org_id, id, ev, values).await
        }
        ("crm", "broadcast-messages") => crm_person(records, &ev.org_id, id, ev, values).await,
        _ => Ok(()),
    }
}

/// `marketing.campaigns:<id>` and `crm.broadcasts:<id>`: the key of a campaign, also its source.
fn key_of(origin: &str, id: &str) -> String {
    let module = if origin == "crm" {
        "broadcasts"
    } else {
        "campaigns"
    };
    format!("{origin}.{module}:{id}")
}

fn text(v: &Values, key: &str) -> Option<Value> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| json!(s.chars().take(300).collect::<String>()))
}

fn number(v: &Values, key: &str) -> Option<Value> {
    v.get(key).filter(|n| n.is_number()).cloned()
}

fn put(out: &mut Values, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        out.insert(key.to_owned(), value);
    }
}

fn marketing(v: &Values) -> Values {
    let mut out = Values::new();
    for (to, from) in [
        ("name", "name"),
        ("channel", "channel"),
        ("status", "status"),
        ("subject", "subject"),
        ("template", "template"),
        ("scheduledAt", "scheduledAt"),
        ("startedAt", "launchedAt"),
        ("finishedAt", "sentAt"),
        ("error", "error"),
    ] {
        put(&mut out, to, text(v, from));
    }
    put(&mut out, "recipients", number(v, "recipients"));
    out
}

fn broadcast(v: &Values) -> Values {
    let mut out = Values::new();
    for (to, from) in [
        ("name", "name"),
        ("channel", "channel"),
        ("status", "status"),
        ("subject", "subject"),
        ("scheduledAt", "queuedAt"),
        ("startedAt", "startedAt"),
        ("finishedAt", "finishedAt"),
        ("error", "pausedReason"),
    ] {
        put(&mut out, to, text(v, from));
    }
    for (to, from) in [
        ("recipients", "total"),
        ("replied", "replied"),
        ("optedOut", "optedOut"),
    ] {
        put(&mut out, to, number(v, from));
    }
    out
}

/// Values that fit the choices of the module: a channel or a state this portal does not know becomes "other" or is left out.
fn fit(records: &Records, module: &str, values: &mut Values) {
    let Ok(module) = records.module(module) else {
        return;
    };
    for f in module.fields.iter().filter(|f| f.kind.is_choice()) {
        if let Some(Value::String(s)) = values.get(&f.key)
            && !f.has_option(s)
        {
            if f.has_option("other") {
                values.insert(f.key.clone(), json!("other"));
            } else {
                values.remove(&f.key);
            }
        }
    }
}

/// Makes the row of `source` or changes it; gives its id, what it had and what it has now.
pub async fn upsert(
    records: &Records,
    org: &str,
    module: &str,
    source: &str,
    mut values: Values,
) -> ApiResult<(String, Values, Values)> {
    fit(records, module, &mut values);
    let by = Actor::person("dashapp");
    for _ in 0..TRIES {
        let Some(found) = records.find_by_source(org, module, source).await? else {
            let made = records
                .create(org, module, &values, Some(source.to_owned()), &by)
                .await?;
            return Ok((made.id, Values::new(), made.values));
        };
        let mut next = found.values.clone();
        next.extend(values.clone());
        match records
            .update(org, module, &found.id, &next, found.version, &by)
            .await?
        {
            Outcome::Done(done) => return Ok((done.id, found.values, done.values)),
            Outcome::NotFound | Outcome::Conflict(_) => {}
        }
    }
    Err(portal_engine::error::ApiError::internal(
        &"The campaign log changed while it was written.",
    ))
}

async fn campaign(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    values: &Values,
) -> ApiResult<()> {
    let key = key_of(origin, id);
    let mut all = values.clone();
    all.insert("origin".into(), json!(origin));
    all.insert("key".into(), json!(key));
    all.entry("name").or_insert_with(|| json!("Campaign"));
    upsert(records, org, CAMPAIGNS, &key, all).await.map(|_| ())
}

/// The states of a person that count: the state itself, and what the person did.
fn flags(v: &Values) -> BTreeSet<&'static str> {
    let mut out = BTreeSet::new();
    let status = v.get("status").and_then(Value::as_str).unwrap_or_default();
    out.extend(COUNTED.iter().copied().filter(|s| *s == status));
    for (flag, field) in [
        ("opened", "openedAt"),
        ("clicked", "clickedAt"),
        ("unsubscribed", "unsubscribedAt"),
    ] {
        if v.get(field)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
        {
            out.insert(flag);
        }
    }
    out
}

async fn marketing_person(
    records: &Records,
    org: &str,
    id: &str,
    ev: &Envelope,
    v: &Values,
) -> ApiResult<()> {
    let Some(campaign_id) = v
        .get("campaign")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
    else {
        return Ok(());
    };
    let mut out = Values::new();
    let email = v.get("channel").and_then(Value::as_str) != Some("whatsapp");
    let (first, second) = if email {
        ("email", "phone")
    } else {
        ("phone", "email")
    };
    let address = text(v, first).or_else(|| text(v, second));
    let shown = ev.data["title"].as_str().filter(|t| !t.is_empty());
    put(
        &mut out,
        "summary",
        shown.map(|t| json!(t)).or_else(|| address.clone()),
    );
    put(&mut out, "campaignName", text(v, "campaignName"));
    put(&mut out, "channel", text(v, "channel"));
    put(&mut out, "recipient", address);
    put(&mut out, "status", text(v, "status"));
    put(&mut out, "reason", text(v, "reason"));
    for field in [
        "queuedAt",
        "sentAt",
        "deliveredAt",
        "openedAt",
        "clickedAt",
        "unsubscribedAt",
    ] {
        put(&mut out, field, text(v, field));
    }
    put(&mut out, "attempt", number(v, "attempt"));
    let key = key_of("marketing", campaign_id);
    person(
        records,
        org,
        ("marketing", "campaign-recipients", id),
        &key,
        out,
    )
    .await
}

async fn crm_person(
    records: &Records,
    org: &str,
    id: &str,
    ev: &Envelope,
    v: &Values,
) -> ApiResult<()> {
    // A message written to one lead by hand belongs to no campaign.
    let Some(broadcast) = v
        .get("broadcast")
        .and_then(Value::as_str)
        .filter(|b| !b.is_empty())
    else {
        return Ok(());
    };
    let mut out = Values::new();
    let address = text(v, "recipient");
    let shown = ev.data["title"].as_str().filter(|t| !t.is_empty());
    put(
        &mut out,
        "summary",
        shown.map(|t| json!(t)).or_else(|| address.clone()),
    );
    put(&mut out, "channel", text(v, "channel"));
    put(&mut out, "recipient", address);
    put(&mut out, "status", text(v, "status"));
    put(&mut out, "reason", text(v, "error"));
    put(&mut out, "sentAt", text(v, "sentAt"));
    let key = key_of("crm", broadcast);
    person(records, org, ("crm", "broadcast-messages", id), &key, out).await
}

/// Writes the row of a person and moves the counts of the campaign: one less where the person was, one more where it is.
async fn person(
    records: &Records,
    org: &str,
    of: (&str, &str, &str),
    key: &str,
    mut out: Values,
) -> ApiResult<()> {
    let (origin, module, id) = of;
    let known = records.find_by_source(org, CAMPAIGNS, key).await?;
    let name = known.as_ref().and_then(|c| c.values.get("name").cloned());
    let name = out.get("campaignName").cloned().or(name);
    put(&mut out, "campaignName", name.clone());
    out.insert("origin".into(), json!(origin));
    out.insert("campaign".into(), json!(key));
    out.entry("summary").or_insert_with(|| json!("Someone"));
    let (_, before, after) = upsert(
        records,
        org,
        RECIPIENTS,
        &format!("{origin}.{module}:{id}"),
        out,
    )
    .await?;
    let (was, is) = (flags(&before), flags(&after));
    if was == is {
        return Ok(());
    }
    // The person can be told of before the campaign is: the campaign row starts here and fills in when it is told of.
    let mut stub = Values::new();
    stub.insert("origin".into(), json!(origin));
    stub.insert("key".into(), json!(key));
    stub.insert("name".into(), name.unwrap_or_else(|| json!("Campaign")));
    stub.insert(
        "channel".into(),
        after.get("channel").cloned().unwrap_or(Value::Null),
    );
    if known.is_none() {
        stub.retain(|_, v| !v.is_null());
        upsert(records, org, CAMPAIGNS, key, stub).await?;
    }
    let moves: Vec<(&str, i64)> = is
        .difference(&was)
        .map(|f| (*f, 1))
        .chain(was.difference(&is).map(|f| (*f, -1)))
        .collect();
    count(records, org, key, &moves).await
}

/// Adds to the counts of a campaign row; tries again when something else changed the row at the same time.
async fn count(records: &Records, org: &str, key: &str, moves: &[(&str, i64)]) -> ApiResult<()> {
    let by = Actor::person("dashapp");
    for _ in 0..TRIES {
        let Some(found) = records.find_by_source(org, CAMPAIGNS, key).await? else {
            return Ok(());
        };
        let mut next = found.values.clone();
        for (flag, by) in moves {
            let now = next.get(*flag).and_then(Value::as_i64).unwrap_or(0);
            next.insert((*flag).to_owned(), json!((now + by).max(0)));
        }
        if let Outcome::Done(_) | Outcome::NotFound = records
            .update(org, CAMPAIGNS, &found.id, &next, found.version, &by)
            .await?
        {
            return Ok(());
        }
    }
    Err(portal_engine::error::ApiError::internal(
        &"The counts of the campaign changed while they were written.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(v: &Value) -> Values {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn the_counts_of_a_person_are_its_state_and_what_it_did() {
        let f = flags(&values(
            &json!({ "status": "delivered", "openedAt": "2026-12-01T10:00:00Z", "clickedAt": "" }),
        ));
        assert_eq!(f.into_iter().collect::<Vec<_>>(), ["delivered", "opened"]);
        assert!(flags(&values(&json!({ "status": "pending" }))).is_empty());
    }

    #[test]
    fn a_campaign_keeps_what_the_portal_sent() {
        let m = marketing(&values(
            &json!({ "name": "Spring", "channel": "email", "status": "active", "recipients": 40, "launchedAt": "2026-12-01T09:00:00Z", "subject": " " }),
        ));
        assert_eq!(m["name"], "Spring");
        assert_eq!(m["startedAt"], "2026-12-01T09:00:00Z");
        assert!(!m.contains_key("subject"));
        let b = broadcast(&values(
            &json!({ "name": "Offer", "total": 9, "replied": 2, "pausedReason": "No credit" }),
        ));
        assert_eq!(
            (
                b["recipients"].clone(),
                b["replied"].clone(),
                b["error"].clone()
            ),
            (json!(9), json!(2), json!("No credit"))
        );
    }
}
