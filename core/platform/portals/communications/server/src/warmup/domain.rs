//! Health of the domains the pool sends from: SPF, DKIM, DMARC, mail servers and three block lists, with a score out of
//! 100 and, for everything that is missing, the line to fix it. A mailbox with a poor domain does not warm up however
//! well the plan runs, so the check is made for every domain of the pool once a day, and on request.

use super::pool::Mailbox;
use crate::rules::iso;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::BoxFuture;
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const DOMAINS: &str = "_warmup_domains";
/// A result older than this is checked again by the daily round.
pub const STALE_MS: i64 = 86_400_000;
/// The most domains one round checks, so a large pool does not hold the round up.
const PER_ROUND: usize = 5;
/// Names mail providers sign with; the check looks for a key under each.
const SELECTORS: [&str; 7] = [
    "google",
    "default",
    "selector1",
    "selector2",
    "k1",
    "s1",
    "mail",
];

/// The three lists asked: name, zone, and the answer that means "you may not ask" and not "listed".
const LISTS: [(&str, &str, &str); 3] = [
    ("Spamhaus DBL", "dbl.spamhaus.org", "127.255.255."),
    ("URIBL", "multi.uribl.com", "127.0.0.1"),
    ("SURBL", "multi.surbl.org", "127.0.0.1"),
];

/// What the check asks of the name system. Every answer is a list; no record is an empty list, a broken lookup an error.
pub trait Dns: Send + Sync {
    fn txt<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Vec<String>, String>>;
    /// The mail servers (names only).
    fn mx<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Vec<String>, String>>;
    /// IPv4 addresses.
    fn a<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Vec<String>, String>>;
}

/// The real name system.
pub struct Network;

impl Network {
    async fn ask(
        name: &str,
        kind: hickory_resolver::proto::rr::RecordType,
    ) -> Result<Vec<hickory_resolver::proto::rr::RData>, String> {
        let resolver = hickory_resolver::TokioResolver::builder_tokio()
            .and_then(|b| b.build())
            .map_err(|e| e.to_string())?;
        match resolver.lookup(format!("{name}."), kind).await {
            Ok(found) => Ok(found.answers().iter().map(|r| r.data.clone()).collect()),
            Err(e) if e.is_nx_domain() || e.is_no_records_found() => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        }
    }
}

impl Dns for Network {
    fn txt<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Vec<String>, String>> {
        Box::pin(async move {
            use hickory_resolver::proto::rr::{RData, RecordType};
            let found = Self::ask(name, RecordType::TXT).await?;
            Ok(found
                .iter()
                .filter_map(|d| match d {
                    RData::TXT(t) => Some(
                        t.txt_data
                            .iter()
                            .map(|part| String::from_utf8_lossy(part).into_owned())
                            .collect::<String>(),
                    ),
                    _ => None,
                })
                .collect())
        })
    }

    fn mx<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Vec<String>, String>> {
        Box::pin(async move {
            use hickory_resolver::proto::rr::{RData, RecordType};
            let found = Self::ask(name, RecordType::MX).await?;
            Ok(found
                .iter()
                .filter_map(|d| match d {
                    RData::MX(mx) => Some(mx.exchange.to_string().trim_end_matches('.').to_owned()),
                    _ => None,
                })
                .collect())
        })
    }

    fn a<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Vec<String>, String>> {
        Box::pin(async move {
            use hickory_resolver::proto::rr::{RData, RecordType};
            let found = Self::ask(name, RecordType::A).await?;
            Ok(found
                .iter()
                .filter_map(|d| match d {
                    RData::A(a) => Some(a.0.to_string()),
                    _ => None,
                })
                .collect())
        })
    }
}

/// Everything the check found, before it is scored.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Findings {
    pub spf: Option<String>,
    pub dkim_selector: Option<String>,
    pub dmarc: Option<String>,
    pub mx: Vec<String>,
    /// Name of each list, and whether the domain is listed; None when the list could not be asked.
    pub lists: Vec<(String, Option<bool>)>,
}

/// The policy a DMARC record asks for (`none`, `quarantine`, `reject`).
pub fn dmarc_policy(record: &str) -> String {
    record
        .split(';')
        .filter_map(|p| p.trim().strip_prefix("p="))
        .next()
        .map_or_else(String::new, |p| p.trim().to_lowercase())
}

/// The score out of 100 and what to do about what is missing.
pub fn score(domain: &str, f: &Findings) -> (i64, Vec<String>) {
    let mut points = 0;
    let mut fixes = Vec::new();
    if f.spf.is_some() {
        points += 25;
    } else {
        fixes.push(format!(
            "SPF is missing. Add a TXT record on {domain} that starts with v=spf1 and names your mail provider, for example v=spf1 include:_spf.google.com ~all."
        ));
    }
    if f.dkim_selector.is_some() {
        points += 25;
    } else {
        fixes.push(format!(
            "DKIM is missing. Turn on DKIM signing with your mail provider and add the TXT record it gives you under selector._domainkey.{domain}."
        ));
    }
    match f.dmarc.as_deref().map(dmarc_policy).as_deref() {
        None => fixes.push(format!(
            "DMARC is missing. Add a TXT record on _dmarc.{domain} with v=DMARC1; p=none; rua=mailto:postmaster@{domain}."
        )),
        Some("none" | "") => {
            points += 15;
            fixes.push(
                "DMARC only watches (p=none). Once the reports look clean, move the policy to quarantine.".to_owned(),
            );
        }
        Some(_) => points += 25,
    }
    if f.mx.is_empty() {
        fixes.push(format!(
            "No mail server was found. Add MX records on {domain} so replies can arrive."
        ));
    } else {
        points += 10;
    }
    let listed: Vec<&str> = f
        .lists
        .iter()
        .filter(|(_, l)| *l == Some(true))
        .map(|(n, _)| n.as_str())
        .collect();
    if listed.is_empty() {
        points += 15;
    } else {
        for name in listed {
            fixes.push(format!(
                "{domain} is on the {name} block list. Ask the list to remove it and send less until it is gone."
            ));
        }
    }
    (points, fixes)
}

/// Whether the answers of a block list mean "listed". An answer from the part of the list that refuses questions is
/// not a listing.
pub fn is_listed(answers: &[String], refusal: &str) -> bool {
    answers
        .iter()
        .any(|a| a.starts_with("127.") && !a.starts_with(refusal) && a != refusal)
}

/// Asks the name system everything the check needs.
pub async fn gather(dns: &dyn Dns, domain: &str) -> Findings {
    let spf = dns
        .txt(domain)
        .await
        .unwrap_or_default()
        .into_iter()
        .find(|t| t.to_lowercase().starts_with("v=spf1"));
    let mut dkim_selector = None;
    for selector in SELECTORS {
        let found = dns
            .txt(&format!("{selector}._domainkey.{domain}"))
            .await
            .unwrap_or_default();
        if found.iter().any(|t| t.contains("p=")) {
            dkim_selector = Some(selector.to_owned());
            break;
        }
    }
    let dmarc = dns
        .txt(&format!("_dmarc.{domain}"))
        .await
        .unwrap_or_default()
        .into_iter()
        .find(|t| t.to_lowercase().starts_with("v=dmarc1"));
    let mx = dns.mx(domain).await.unwrap_or_default();
    let mut lists = Vec::new();
    for (name, zone, refusal) in LISTS {
        let listed = dns
            .a(&format!("{domain}.{zone}"))
            .await
            .ok()
            .map(|a| is_listed(&a, refusal));
        lists.push((name.to_owned(), listed));
    }
    Findings {
        spf,
        dkim_selector,
        dmarc,
        mx,
        lists,
    }
}

/// A domain nobody looked at yet.
pub fn unchecked(domain: &str) -> Value {
    json!({ "domain": domain, "score": null, "checkedAt": null, "fixes": [] })
}

pub fn result_json(domain: &str, f: &Findings, checked_ms: i64) -> Value {
    let (points, fixes) = score(domain, f);
    let policy = f.dmarc.as_deref().map(dmarc_policy).unwrap_or_default();
    let lists: Vec<Value> = f
        .lists
        .iter()
        .map(|(name, listed)| json!({ "name": name, "listed": listed.unwrap_or(false), "checked": listed.is_some() }))
        .collect();
    json!({
        "domain": domain, "score": points, "checkedAt": iso(checked_ms), "fixes": fixes,
        "spf": { "ok": f.spf.is_some(), "record": f.spf },
        "dkim": { "ok": f.dkim_selector.is_some(), "selector": f.dkim_selector },
        "dmarc": { "ok": f.dmarc.is_some(), "policy": policy, "record": f.dmarc },
        "mx": { "ok": !f.mx.is_empty(), "hosts": f.mx },
        "blocklists": lists,
    })
}

fn coll(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection::<Document>(DOMAINS)
}

fn key(org: &str, domain: &str) -> String {
    format!("{org}:{domain}")
}

/// The addresses' domains of a pool, each once.
pub fn domains_of(boxes: &[Mailbox]) -> Vec<String> {
    boxes
        .iter()
        .map(|m| m.domain().to_owned())
        .filter(|d| !d.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Checks a domain now and keeps the answer.
pub async fn check(
    records: &Records,
    org: &str,
    dns: &dyn Dns,
    domain: &str,
    now_ms: i64,
) -> ApiResult<Value> {
    let findings = gather(dns, domain).await;
    let result = result_json(domain, &findings, now_ms);
    let row = doc! { "orgId": org, "domain": domain, "score": result["score"].as_i64().unwrap_or(0),
    "checkedAt": DateTime::from_millis(now_ms), "result": result.to_string() };
    coll(records)
        .update_one(doc! { "_id": key(org, domain) }, doc! { "$set": row })
        .upsert(true)
        .await?;
    Ok(result)
}

/// The kept answers for the domains of the pool; a domain not checked yet shows as such.
pub async fn list(records: &Records, org: &str, boxes: &[Mailbox]) -> ApiResult<Vec<Value>> {
    let mut out = Vec::new();
    for domain in domains_of(boxes) {
        let kept = coll(records)
            .find_one(doc! { "_id": key(org, &domain), "orgId": org })
            .await?;
        let result = kept
            .and_then(|d| {
                d.get_str("result")
                    .ok()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
            })
            .unwrap_or_else(|| unchecked(&domain));
        out.push(result);
    }
    Ok(out)
}

/// A domain that is in the pool may be checked; nothing else is looked up for a person.
pub async fn check_pool_domain(
    records: &Records,
    org: &str,
    dns: &dyn Dns,
    boxes: &[Mailbox],
    domain: &str,
    now_ms: i64,
) -> ApiResult<Value> {
    let domain = domain.trim().to_lowercase();
    if !domains_of(boxes).contains(&domain) {
        return Err(crate::routes::invalid(&[(
            "domain",
            "Choose a domain of a mailbox in the pool.".to_owned(),
        )]));
    }
    check(records, org, dns, &domain, now_ms).await
}

/// The daily round: every domain of the pool that was never checked or not for a day.
pub async fn refresh_stale(
    records: &Records,
    org: &str,
    dns: &dyn Dns,
    boxes: &[Mailbox],
    now_ms: i64,
) -> ApiResult<usize> {
    let mut done = 0;
    for domain in domains_of(boxes) {
        if done >= PER_ROUND {
            break;
        }
        let kept = coll(records)
            .find_one(doc! { "_id": key(org, &domain), "orgId": org })
            .await?;
        let at = kept
            .and_then(|d| {
                d.get_datetime("checkedAt")
                    .ok()
                    .map(|t| t.timestamp_millis())
            })
            .unwrap_or(i64::MIN / 2);
        if now_ms - at >= STALE_MS {
            check(records, org, dns, &domain, now_ms).await?;
            done += 1;
        }
    }
    Ok(done)
}

/// Forgets the kept answer of a domain no mailbox of the pool uses any more.
pub async fn forget_unused(records: &Records, org: &str, boxes: &[Mailbox]) -> ApiResult<()> {
    let keep: Vec<String> = domains_of(boxes);
    coll(records)
        .delete_many(doc! { "orgId": org, "domain": { "$nin": keep } })
        .await
        .map_err(ApiError::from)?;
    Ok(())
}

pub async fn ensure_indexes(records: &Records) -> Result<(), String> {
    let index = mongodb::IndexModel::builder()
        .keys(doc! { "orgId": 1 })
        .build();
    coll(records)
        .create_index(index)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_good() -> Findings {
        Findings {
            spf: Some("v=spf1 include:_spf.google.com ~all".into()),
            dkim_selector: Some("google".into()),
            dmarc: Some("v=DMARC1; p=reject".into()),
            mx: vec!["aspmx.l.google.com".into()],
            lists: vec![("Spamhaus DBL".into(), Some(false)), ("URIBL".into(), None)],
        }
    }

    #[test]
    fn a_complete_domain_scores_a_hundred_with_nothing_to_fix() {
        let (points, fixes) = score("acme.test", &all_good());
        assert_eq!(points, 100);
        assert!(fixes.is_empty());
    }

    #[test]
    fn each_missing_part_costs_its_points_and_says_how_to_fix_it() {
        let (points, fixes) = score("acme.test", &Findings::default());
        assert_eq!(points, 15);
        assert_eq!(fixes.len(), 4);
        assert!(fixes[0].contains("v=spf1") && fixes[1].contains("_domainkey.acme.test"));
        assert!(fixes[2].contains("_dmarc.acme.test") && fixes[3].contains("MX records"));
    }

    #[test]
    fn a_watching_dmarc_policy_scores_less_and_a_listing_takes_the_list_points() {
        let mut f = all_good();
        f.dmarc = Some("v=DMARC1; p=none".into());
        f.lists = vec![("SURBL".into(), Some(true))];
        let (points, fixes) = score("acme.test", &f);
        assert_eq!(points, 25 + 25 + 15 + 10);
        assert_eq!(fixes.len(), 2);
        assert!(fixes[0].contains("quarantine") && fixes[1].contains("SURBL"));
    }

    #[test]
    fn the_dmarc_policy_is_read_from_its_record() {
        assert_eq!(
            dmarc_policy("v=DMARC1; p=Quarantine; rua=mailto:a@b.c"),
            "quarantine"
        );
        assert_eq!(dmarc_policy("v=DMARC1"), "");
    }

    #[test]
    fn a_refusal_of_a_list_is_not_a_listing() {
        assert!(is_listed(&["127.0.1.2".into()], "127.255.255."));
        assert!(!is_listed(&["127.255.255.254".into()], "127.255.255."));
        assert!(!is_listed(&["127.0.0.1".into()], "127.0.0.1"));
        assert!(!is_listed(&[], "127.0.0.1"));
        assert!(!is_listed(&["10.0.0.1".into()], "127.0.0.1"));
    }
}
