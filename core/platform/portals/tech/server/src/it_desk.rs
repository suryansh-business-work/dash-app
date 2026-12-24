//! The IT desk: what waits for a decision, who starts and who leaves, what ends soon and what everything costs; one
//! person's page; and the emails about all of it. People come from HR (`hr.employees.*`), kept in `tech_it_people` with
//! the little this page needs.

use crate::clock::{day_of, days_between, format, now_ms, number, parse, text, today};
use crate::it::{self, ACCESS, APPS, ASSETS, HOLDINGS, LICENCES, REQUESTS, open, word};
use crate::mails::Letter;
use crate::monitors::kept_for;
use crate::routes::{every, expiry_of};
use crate::{settings, store};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::{Collection, Database};
use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use portal_engine::values::is_email;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

const PEOPLE: &str = "tech_it_people";
/// What was said by email already.
const TOLD: &str = "tech_it_told";
pub const SYSTEM: &str = "it@tech";
/// Days before and after a first or last day in which somebody is on the desk.
const SOON: i64 = 45;
/// How long something that ended stays on the list, unless it is dealt with.
const LATE: i64 = 60;
/// Days the figures about repairs and requests look back.
const LOOK_BACK: i64 = 90;
const HOUR_MS: f64 = 3_600_000.0;

fn people(records: &Records) -> Collection<Document> {
    records.db.collection(PEOPLE)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    db.collection::<Document>(TOLD)
        .create_index(kept_for(doc! { "at": 1 }, 400))
        .await?;
    Ok(())
}

// ---- People ----

/// Keeps who works here, from when and until when.
async fn employee(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let id = ev.data["id"].as_str().unwrap_or_default();
    let key = doc! { "_id": format!("{}:{id}", ev.org_id) };
    if ev.kind.ends_with(".deleted") {
        people(records).delete_one(key).await?;
        return Ok(());
    }
    let v = &ev.data["values"];
    let word = |k: &str| v[k].as_str().unwrap_or_default().trim().to_owned();
    let email = word("email").to_lowercase();
    if !is_email(&email) {
        return Ok(());
    }
    let row = doc! {
        "orgId": &ev.org_id, "email": email, "name": word("name"), "jobTitle": word("jobTitle"), "department": word("department"),
        "status": word("status"), "joins": word("joinDate"), "leaves": word("exitDate"),
    };
    people(records)
        .update_one(key, doc! { "$set": row })
        .upsert(true)
        .await?;
    Ok(())
}

async fn staff(records: &Records, org: &str) -> ApiResult<Vec<Document>> {
    let all = people(records);
    let all = all.find(doc! { "orgId": org }).sort(doc! { "name": 1 });
    Ok(all.await?.try_collect().await?)
}

fn said(d: &Document, key: &str) -> String {
    d.get_str(key).unwrap_or_default().to_owned()
}

fn shown(d: &Document) -> Value {
    json!({ "email": said(d, "email"), "name": said(d, "name"), "jobTitle": said(d, "jobTitle"), "department": said(d, "department"),
        "status": said(d, "status"), "joins": said(d, "joins"), "leaves": said(d, "leaves") })
}

/// Everybody who can hold something, with a name where HR said one.
pub async fn known(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let mut all: BTreeMap<String, String> = BTreeMap::new();
    for h in every(records, org, HOLDINGS).await? {
        all.insert(word(&h, "person"), String::new());
    }
    for m in tenancy::members(&records.db, org).await? {
        all.insert(m.email, String::new());
    }
    for d in staff(records, org).await? {
        all.insert(said(&d, "email"), said(&d, "name"));
    }
    Ok(all
        .into_iter()
        .map(|(email, name)| json!({ "email": email, "name": name }))
        .collect())
}

/// How much Tech keeps of a person for the desk; with `erase`, what is over goes. What somebody still holds stays on
/// the list until it is back.
pub async fn drop_person(records: &Records, org: &str, email: &str, erase: bool) -> ApiResult<u64> {
    let who = email.trim().to_lowercase();
    let row = doc! { "orgId": org, "email": &who };
    let mine = doc! { "orgId": org, "values.person": &who };
    let mut n = people(records).count_documents(row.clone()).await?;
    for module in [HOLDINGS, ACCESS] {
        n += records.coll(module).count_documents(mine.clone()).await?;
    }
    if erase {
        people(records).delete_many(row).await?;
        records.coll(ACCESS).delete_many(mine.clone()).await?;
        let mut over = mine;
        over.insert("values.endedAt", doc! { "$ne": Bson::Null });
        records.coll(HOLDINGS).delete_many(over).await?;
    }
    Ok(n)
}

/// The applications every new person gets that `who` neither has nor waits for.
pub async fn missing(records: &Records, org: &str, who: &str) -> ApiResult<Vec<RecordView>> {
    let mut apps = every(records, org, APPS).await?;
    apps.retain(|a| a.values.get("forEveryone") == Some(&json!(true)));
    let mut has = BTreeSet::new();
    for h in it::handovers(records, org, "person", who).await? {
        if open(&h) {
            has.insert(word(&h, "item"));
        }
    }
    for r in every(records, org, ACCESS).await? {
        let waits = matches!(word(&r, "status").as_str(), "requested" | "approved");
        if waits && word(&r, "person") == who && word(&r, "kind") != "remove" {
            has.insert(word(&r, "application"));
        }
    }
    apps.retain(|a| !has.contains(&a.id));
    Ok(apps)
}

pub async fn person(records: &Records, org: &str, who: &str) -> ApiResult<Value> {
    let row = people(records)
        .find_one(doc! { "orgId": org, "email": who })
        .await?;
    let holdings = it::handovers(records, org, "person", who).await?;
    let mut requests = Vec::new();
    for module in REQUESTS {
        for r in every(records, org, module).await? {
            let about = if module == ACCESS {
                "person"
            } else {
                "requestedBy"
            };
            if word(&r, about) == who {
                requests.push(line(module, &r));
            }
        }
    }
    requests.sort_by_key(|r| std::cmp::Reverse(r["at"].as_str().unwrap_or_default().to_owned()));
    let mut issues = every(records, org, "issues").await?;
    issues.retain(|i| word(i, "reportedBy").eq_ignore_ascii_case(who));
    let issues: Vec<Value> = issues
        .iter()
        .rev()
        .take(20)
        .map(|i| json!({ "id": i.id, "title": word(i, "title"), "status": word(i, "status") }))
        .collect();
    let missing: Vec<String> = missing(records, org, who)
        .await?
        .iter()
        .map(|a| word(a, "name"))
        .collect();
    Ok(
        json!({ "email": who, "about": row.as_ref().map(shown), "holdings": holdings, "requests": requests, "issues": issues, "missing": missing }),
    )
}

// ---- The desk ----

fn line(module: &str, r: &RecordView) -> Value {
    json!({ "module": module, "id": r.id, "title": word(r, "title"), "status": word(r, "status"), "kind": word(r, "kind"),
        "by": word(r, "requestedBy"), "at": r.created_at, "version": r.version })
}

/// What a licence costs in a month; nothing for one that was paid once.
fn monthly(cost: f64, cycle: &str) -> f64 {
    match cycle {
        "monthly" => cost,
        "quarterly" => cost / 3.0,
        "yearly" => cost / 12.0,
        _ => 0.0,
    }
}

fn round(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

/// Costs a month by currency, and by vendor the dearest first.
fn costs(licences: &[RecordView], cloud: &[RecordView]) -> Value {
    let mut all: BTreeMap<String, f64> = BTreeMap::new();
    let mut by: BTreeMap<(String, String), f64> = BTreeMap::new();
    let mut add = |currency: String, vendor: String, cost: f64| {
        if cost > 0.0 {
            *all.entry(currency.clone()).or_default() += cost;
            *by.entry((vendor, currency)).or_default() += cost;
        }
    };
    for l in licences.iter().filter(|l| word(l, "status") == "active") {
        let cost = number(&l.values, "cost").unwrap_or_default();
        let vendor = text(&l.values, "vendor").unwrap_or_else(|| word(l, "name"));
        add(
            word(l, "currency"),
            vendor,
            monthly(cost, &word(l, "cycle")),
        );
    }
    for c in cloud.iter().filter(|c| word(c, "status") != "removed") {
        let cost = number(&c.values, "monthlyCost").unwrap_or_default();
        add(word(c, "currency"), word(c, "provider"), cost);
    }
    let mut vendors: Vec<_> = by.into_iter().collect();
    vendors.sort_by(|a, b| b.1.total_cmp(&a.1));
    json!({
        "months": all.iter().map(|(c, n)| json!({ "currency": c, "cost": round(*n) })).collect::<Vec<_>>(),
        "vendors": vendors.iter().map(|((v, c), n)| json!({ "vendor": v, "currency": c, "cost": round(*n) })).collect::<Vec<_>>(),
    })
}

/// Hours between two moments of a record.
fn hours(from: &str, to: &str) -> Option<f64> {
    let gap = parse(to)? - parse(from)?;
    (gap >= 0).then_some(gap as f64 / HOUR_MS)
}

fn mean(all: &[f64]) -> Option<f64> {
    (!all.is_empty()).then(|| round(all.iter().sum::<f64>() / all.len() as f64))
}

/// Devices by state, how long repairs of incidents take by severity, and how long people wait for what they ask.
async fn figures(records: &Records, org: &str, assets: &[RecordView]) -> ApiResult<Value> {
    let since = format(now_ms() - LOOK_BACK * crate::clock::DAY_MS);
    let mut devices: BTreeMap<String, u64> = BTreeMap::new();
    for a in assets {
        *devices.entry(word(a, "status")).or_default() += 1;
    }
    let mut repairs: BTreeMap<String, (u64, Vec<f64>)> = BTreeMap::new();
    for i in every(records, org, "incidents").await? {
        let began = text(&i.values, "startedAt").unwrap_or_else(|| i.created_at.clone());
        if began >= since {
            let row = repairs.entry(word(&i, "severity")).or_default();
            row.0 += 1;
            row.1.extend(hours(&began, &word(&i, "resolvedAt")));
        }
    }
    let mut waits = Vec::new();
    for r in every(records, org, ACCESS).await? {
        if r.created_at >= since {
            waits.extend(hours(&r.created_at, &word(&r, "doneAt")));
        }
    }
    let repairs: Vec<Value> = repairs
        .into_iter()
        .map(|(severity, (n, took))| json!({ "severity": severity, "count": n, "hours": mean(&took) }))
        .collect();
    Ok(
        json!({ "days": LOOK_BACK, "devices": devices, "repairs": repairs, "accessHours": mean(&waits) }),
    )
}

/// Something with a last day.
struct End {
    kind: &'static str,
    module: &'static str,
    id: String,
    name: String,
    on: String,
    left: i64,
    owner: String,
    note: Option<String>,
}

impl End {
    fn shown(&self) -> Value {
        json!({ "kind": self.kind, "module": self.module, "id": self.id, "name": self.name, "on": self.on, "daysLeft": self.left,
            "owner": self.owner, "note": self.note })
    }

    fn sentence(&self) -> String {
        let what = match self.kind {
            "warranty" => "warranty",
            "licence" => "licence",
            "cloud" => "cloud resource",
            "domain" => "domain",
            "certificate" => "certificate",
            "access" => "access",
            _ => "weakness to fix",
        };
        let when = match self.left {
            ..0 => format!("{} days over", -self.left),
            0 => "today".to_owned(),
            1 => "tomorrow".to_owned(),
            n => format!("in {n} days"),
        };
        let note = self
            .note
            .as_deref()
            .map_or(String::new(), |n| format!(" {n}"));
        format!("{} ({what}): {}, {when}.{note}", self.name, self.on)
    }
}

/// What ends in the next `warn` days or ended a short while ago, the first one first.
async fn ending(records: &Records, org: &str, platform: bool, warn: i64) -> ApiResult<Vec<End>> {
    let now = today();
    let mut all: Vec<End> = Vec::new();
    let mut add = |kind, module, r: &RecordView, name: String, key: &str, note: Option<String>| {
        let on = word(r, key);
        if let Some(left) = days_between(&now, &on) {
            all.push(End {
                kind,
                module,
                id: r.id.clone(),
                name,
                on,
                left,
                owner: word(r, "owner"),
                note,
            });
        }
    };
    for a in every(records, org, ASSETS).await? {
        if !matches!(word(&a, "status").as_str(), "retired" | "lost") {
            let name = format!("{} ({})", word(&a, "name"), word(&a, "tag"));
            add("warranty", ASSETS, &a, name, "warrantyEnds", None);
        }
    }
    for l in every(records, org, LICENCES).await? {
        if word(&l, "status") == "active" {
            let used = number(&l.values, "used").unwrap_or_default();
            let free = number(&l.values, "seats")
                .map(|n| n - used)
                .filter(|n| *n > 0.0);
            let note = free.map(|n| format!("{n} seats are unused."));
            add("licence", LICENCES, &l, word(&l, "name"), "renewsOn", note);
        }
    }
    for c in every(records, org, "it-cloud").await? {
        if word(&c, "status") != "removed" {
            add("cloud", "it-cloud", &c, word(&c, "name"), "expiresOn", None);
        }
    }
    for h in every(records, org, HOLDINGS).await? {
        if open(&h) {
            let name = format!("{}, {}", word(&h, "title"), word(&h, "person"));
            add("access", HOLDINGS, &h, name, "endsOn", None);
        }
    }
    for v in every(records, org, "it-vulnerabilities").await? {
        if matches!(word(&v, "status").as_str(), "open" | "fixing") {
            add(
                "weakness",
                "it-vulnerabilities",
                &v,
                word(&v, "title"),
                "dueDate",
                None,
            );
        }
    }
    let known = expiry_of(records, org, platform).await?;
    for (list, kind, module) in [
        ("domains", "domain", "domains"),
        ("certificates", "certificate", "ssl-certificates"),
    ] {
        for d in known[list].as_array().into_iter().flatten() {
            if let Some(left) = d["daysLeft"].as_i64() {
                let word = |k: &str| d[k].as_str().unwrap_or_default().to_owned();
                all.push(End {
                    kind,
                    module,
                    id: word("id"),
                    name: word("name"),
                    on: word("expiresOn"),
                    left,
                    owner: String::new(),
                    note: None,
                });
            }
        }
    }
    all.retain(|e| e.left <= warn && e.left >= -LATE);
    all.sort_by_key(|e| e.left);
    Ok(all)
}

pub async fn desk(records: &Records, org: &str, platform: bool) -> ApiResult<Value> {
    let rules = rules(records, org).await?;
    let mut waiting = Vec::new();
    for module in REQUESTS {
        for r in every(records, org, module).await? {
            if matches!(
                word(&r, "status").as_str(),
                "requested" | "approved" | "ordered"
            ) {
                let mut line = line(module, &r);
                line["urgent"] = json!(word(&r, "kind") == "emergency");
                waiting.push(line);
            }
        }
    }
    waiting.sort_by_key(|w| {
        (
            w["urgent"] == false,
            w["at"].as_str().unwrap_or_default().to_owned(),
        )
    });
    let mut held: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for h in every(records, org, HOLDINGS).await? {
        if open(&h) {
            let of = held.entry(word(&h, "person")).or_default();
            of.push(json!({ "id": h.id, "title": word(&h, "title"), "kind": word(&h, "kind") }));
        }
    }
    let (now, mut joiners, mut leavers) = (today(), Vec::new(), Vec::new());
    for d in staff(records, org).await? {
        let (email, status) = (said(&d, "email"), said(&d, "status"));
        let has = held.get(&email).cloned().unwrap_or_default();
        let near = |key: &str| days_between(&now, &said(&d, key)).is_some_and(|n| n.abs() <= SOON);
        let goes =
            matches!(status.as_str(), "exited" | "on-notice") || !said(&d, "leaves").is_empty();
        let mut row = shown(&d);
        if goes {
            // Whoever left long ago shows only while something is still with them.
            if !has.is_empty() || near("leaves") || status == "on-notice" {
                row["holds"] = json!(has);
                leavers.push(row);
            }
        } else if status == "onboarding" || near("joins") {
            let missing = missing(records, org, &email).await?;
            row["missing"] = missing.iter().map(|a| word(a, "name")).collect();
            row["holds"] = json!(has);
            joiners.push(row);
        }
    }
    let assets = every(records, org, ASSETS).await?;
    let licences = every(records, org, LICENCES).await?;
    let cloud = every(records, org, "it-cloud").await?;
    let ending = ending(records, org, platform, rules.warn).await?;
    Ok(json!({
        "waiting": waiting, "joiners": joiners, "leavers": leavers, "warnDays": rules.warn,
        "ending": ending.iter().map(End::shown).collect::<Vec<_>>(),
        "costs": costs(&licences, &cloud), "figures": figures(records, org, &assets).await?,
    }))
}

// ---- Emails ----

struct Rules {
    warn: i64,
    tell: Vec<String>,
}

async fn rules(records: &Records, org: &str) -> ApiResult<Rules> {
    let kept = settings::merged(store::settings(&records.db, org).await?.as_ref());
    let it = kept.get("it").and_then(Value::as_object);
    let empty = Map::new();
    let it = it.unwrap_or(&empty);
    let mut tell = crate::clock::list(it, "tell");
    if tell.is_empty() {
        let all = tenancy::members(&records.db, org).await?;
        tell = all
            .into_iter()
            .filter(|m| matches!(m.role.as_str(), "owner" | "admin"))
            .map(|m| m.email)
            .collect();
    }
    let warn = it.get("warnDays").and_then(Value::as_i64).unwrap_or(30);
    Ok(Rules { warn, tell })
}

/// True the first time something is said.
async fn first(records: &Records, key: String) -> ApiResult<bool> {
    let told = records.db.collection::<Document>(TOLD);
    let set = doc! { "$setOnInsert": { "at": DateTime::now() } };
    let done = told
        .update_one(doc! { "_id": key }, set)
        .upsert(true)
        .await?;
    Ok(done.upserted_id.is_some())
}

fn page(org: &str, section: &str) -> String {
    format!("{}/o/{org}/{section}", portal_url("tech"))
}

/// Somebody asked for something: the people who decide hear of it.
async fn asked(records: &Records, ev: &Envelope, module: &str) -> ApiResult<()> {
    let (org, v) = (&ev.org_id, &ev.data["values"]);
    let id = ev.data["id"].as_str().unwrap_or_default();
    if v["status"] != "requested" || !first(records, format!("asked:{org}:{id}")).await? {
        return Ok(());
    }
    let by = v["requestedBy"].as_str().unwrap_or_default();
    let title = v["title"].as_str().unwrap_or_default();
    let to: Vec<(String, Option<String>)> = rules(records, org)
        .await?
        .tell
        .into_iter()
        .filter(|e| e != by)
        .map(|e| (e, None))
        .collect();
    let letter = Letter {
        kind: "it",
        about: format!("{module}:{id}"),
        subject: format!("IT request: {title}"),
        lines: vec![format!("{by} asks: {title}.")],
        text: v["reason"].as_str().unwrap_or_default().to_owned(),
        button: Some(("Decide", page(org, "it-desk"))),
    };
    letter.send(records, org, &to, SYSTEM).await
}

/// Whoever asked hears what became of it.
pub async fn tell_asker(
    records: &Records,
    org: &str,
    module: &str,
    r: &RecordView,
    by: &str,
) -> ApiResult<()> {
    let to = word(r, "requestedBy");
    if !is_email(&to) {
        return Ok(());
    }
    let (status, title) = (word(r, "status"), word(r, "title"));
    let now = match status.as_str() {
        "approved" => "was approved",
        "rejected" => "was not approved",
        "withdrawn" => "was taken back",
        "ordered" => "is ordered",
        "received" => "has arrived",
        "failed" => "did not work",
        "rolled-back" => "was undone",
        _ => "is done",
    };
    let why = text(&r.values, "doneNote").or_else(|| text(&r.values, "decisionNote"));
    let letter = Letter {
        kind: "it",
        about: format!("{module}:{}", r.id),
        subject: format!("{title}: {now}"),
        lines: vec![format!("Your request \"{title}\" {now}.")],
        text: why.unwrap_or_default(),
        button: Some(("Open", page(org, module))),
    };
    letter.send(records, org, &[(to, None)], by).await
}

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if ev.kind.starts_with("hr.employees.") {
        return employee(records, ev).await;
    }
    for module in REQUESTS {
        if ev.kind == format!("tech.{module}.created") {
            return asked(records, ev, module).await;
        }
    }
    Ok(())
}

/// The day's emails: what ends soon, said once when it comes near, once a week before and once on the day; and access
/// that ended by itself, for whoever takes it away over there.
async fn remind(records: &Records, org: &str) -> ApiResult<()> {
    let rules = rules(records, org).await?;
    let mut letters: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut say = |owner: &str, line: &str| {
        let mut to: BTreeSet<String> = rules.tell.iter().cloned().collect();
        if is_email(owner) {
            to.insert(owner.to_lowercase());
        }
        for email in to {
            letters.entry(email).or_default().push(line.to_owned());
        }
    };
    for h in it::end_what_is_over(records, org).await? {
        let app = records.get(org, APPS, &word(&h, "item")).await?;
        let owner = app.map(|a| word(&a, "owner")).unwrap_or_default();
        let line = format!(
            "{} of {} is over. Take it away in the application too.",
            word(&h, "title"),
            word(&h, "person")
        );
        say(&owner, &line);
    }
    for e in ending(records, org, false, rules.warn).await? {
        let near = [0, 7, rules.warn]
            .into_iter()
            .filter(|n| e.left <= *n)
            .min();
        let key = format!("ends:{org}:{}:{}:{}", e.id, e.on, near.unwrap_or_default());
        if first(records, key).await? {
            say(&e.owner, &e.sentence());
        }
    }
    let day = day_of(now_ms());
    for (email, lines) in letters {
        let letter = Letter {
            kind: "it",
            about: format!("it-day:{day}"),
            subject: "IT: what ends soon".to_owned(),
            lines,
            button: Some(("Open the IT desk", page(org, "it-desk"))),
            ..Letter::default()
        };
        letter.send(records, org, &[(email, None)], SYSTEM).await?;
    }
    Ok(())
}

pub async fn sweep(records: &Records) -> Result<(), String> {
    for org in portal_engine::schedule::orgs(records).await? {
        remind(records, &org).await.map_err(|e| e.message)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_licence_costs_its_part_of_a_month() {
        assert_eq!(monthly(1200.0, "yearly"), 100.0);
        assert_eq!(monthly(90.0, "quarterly"), 30.0);
        assert_eq!(monthly(5.0, "monthly"), 5.0);
        assert_eq!(monthly(900.0, "once"), 0.0);
        assert_eq!(mean(&[]), None);
        assert_eq!(mean(&[1.0, 2.0]), Some(1.5));
        assert_eq!(hours("2026-01-01T00:00:00Z", ""), None);
    }

    #[test]
    fn a_reminder_says_when() {
        let mut e = End {
            kind: "licence",
            module: LICENCES,
            id: "l1".into(),
            name: "Figma".into(),
            on: "2026-02-01".into(),
            left: 5,
            owner: String::new(),
            note: Some("3 seats are unused.".into()),
        };
        assert_eq!(
            e.sentence(),
            "Figma (licence): 2026-02-01, in 5 days. 3 seats are unused."
        );
        for (left, kind, words) in [
            (0, "warranty", "(warranty): 2026-02-01, today."),
            (1, "cloud", "(cloud resource): 2026-02-01, tomorrow."),
            (-2, "domain", "(domain): 2026-02-01, 2 days over."),
            (3, "certificate", "(certificate)"),
            (3, "access", "(access)"),
            (3, "weakness", "(weakness to fix)"),
        ] {
            (e.left, e.kind) = (left, kind);
            assert!(e.sentence().contains(words), "{}", e.sentence());
        }
    }
}
