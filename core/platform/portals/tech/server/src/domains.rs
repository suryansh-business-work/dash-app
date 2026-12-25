//! What the internet says about an organization's domains: the certificate each one shows, read from a real
//! connection, and its registration, read from the public registry (RDAP): when it runs out, whether it is locked and
//! who it is registered to. Asked once a day and by a
//! button; the answers live in `tech_domain_checks`, so what people typed is never overwritten.

use crate::clock::{DAY_MS, days_between, format, now_ms, parse, text, today};
use crate::monitors::whole;
use crate::probe::Net;
use crate::registry;
use crate::routes::every;
use futures::{StreamExt, TryStreamExt};
use mongodb::Collection;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const DOMAINS: &str = "domains";
const CHECKS: &str = "tech_domain_checks";
/// Domains one run asks about.
const MAX: usize = 100;
const AT_ONCE: usize = 5;
/// The public directory that points at the registry of every ending.
const REGISTRY: &str = "https://rdap.org/domain/";

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(CHECKS)
}

async fn ask(records: &Records, net: &Net, org: &str, d: &RecordView) -> ApiResult<()> {
    let name = text(&d.values, "domain").unwrap_or_default();
    let host = name.trim_start_matches("*.");
    let seen = net.check(&format!("https://{host}/")).await;
    let registry = net.json(&format!("{REGISTRY}{host}")).await;
    let (mut ends, mut seller, mut more) = (None, None, Bson::Null);
    if let Ok(said) = &registry {
        ends = registry::day(said, "expiration");
        seller = registry::registrar(said);
        let theirs = match registry::registrar_answer(said) {
            Some(address) => net.json(address).await.ok(),
            None => None,
        };
        let details = registry::details(said, theirs.as_ref());
        more = mongodb::bson::to_bson(&details).unwrap_or(Bson::Null);
    }
    let text = |t: Option<String>| t.map_or(Bson::Null, Bson::String);
    let (issuer, valid_to) = seen.certificate.map(|c| (c.issuer, c.valid_to)).unzip();
    table(records)
        .replace_one(
            doc! { "_id": &d.id },
            doc! { "_id": &d.id, "orgId": org, "at": now_ms(), "status": seen.status.map_or(Bson::Null, |s| Bson::Int32(i32::from(s))),
                "error": text(seen.error), "issuer": text(issuer), "validTo": valid_to.map_or(Bson::Null, Bson::Int64),
                "registryEnds": text(ends), "registrar": text(seller), "registryError": text(registry.err()), "registration": more },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// Asks about every domain of the organization; answers how many.
pub async fn check_all(records: &Records, net: &Net, org: &str) -> ApiResult<usize> {
    let mut all = every(records, org, DOMAINS).await?;
    all.truncate(MAX);
    let n = all.len();
    let asked: Vec<ApiResult<()>> = futures::stream::iter(all)
        .map(|d| async move { ask(records, net, org, &d).await })
        .buffer_unordered(AT_ONCE)
        .collect()
        .await;
    asked.into_iter().collect::<ApiResult<Vec<()>>>()?;
    Ok(n)
}

pub async fn sweep(records: &Records, net: &Net) -> Result<(), String> {
    for org in portal_engine::schedule::orgs(records).await? {
        check_all(records, net, &org).await.map_err(|e| e.message)?;
    }
    Ok(())
}

/// What the internet said last, by domain id.
pub async fn answers(records: &Records, org: &str) -> ApiResult<HashMap<String, Value>> {
    let rows: Vec<Document> = table(records)
        .find(doc! { "orgId": org })
        .await?
        .try_collect()
        .await?;
    let now = today();
    Ok(rows
        .iter()
        .map(|d| {
            let word = |k: &str| d.get_str(k).ok();
            let valid_to = Some(whole(d, "validTo")).filter(|t| *t > 0);
            let certificate = valid_to.map(|t| {
                json!({ "issuer": word("issuer"), "validTo": format(t), "daysLeft": (t - now_ms()).div_euclid(DAY_MS) })
            });
            let ends = word("registryEnds");
            let shown = json!({
                "checkedAt": format(whole(d, "at")), "status": Some(whole(d, "status")).filter(|s| *s > 0), "error": word("error"),
                "certificate": certificate, "registryEnds": ends, "registryDaysLeft": ends.and_then(|e| days_between(&now, e)),
                "registrar": word("registrar"), "registryError": word("registryError"),
                "registration": d.get_document("registration").ok(),
            });
            (d.get_str("_id").unwrap_or_default().to_owned(), shown)
        })
        .collect())
}

/// The date a domain really ends: the registry's, or else what people typed.
pub fn ends_on(typed: Option<String>, live: Option<&Value>) -> Option<String> {
    live.and_then(|l| l["registryEnds"].as_str())
        .map(str::to_owned)
        .or(typed)
}

/// Whether a check is fresh enough that asking again would only bother the registry.
pub async fn just_asked(records: &Records, org: &str) -> ApiResult<bool> {
    let newest = answers(records, org).await?;
    let newest = newest
        .values()
        .filter_map(|a| a["checkedAt"].as_str().and_then(parse))
        .max();
    Ok(newest.is_some_and(|t| now_ms() - t < crate::clock::MINUTE_MS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registrys_day_counts_before_the_typed_one() {
        let live = json!({ "registryEnds": "2027-03-04" });
        assert_eq!(
            ends_on(Some("2026-01-01".into()), Some(&live)).unwrap(),
            "2027-03-04"
        );
        assert_eq!(
            ends_on(Some("2026-01-01".into()), Some(&Value::Null)).unwrap(),
            "2026-01-01"
        );
    }
}
