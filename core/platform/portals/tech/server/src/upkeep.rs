//! Lists that fill themselves instead of being typed: the certificates hosts really show, the packages a project
//! declares with the newest version the registry has, and which configuration keys this server holds (names only).
//! All of it is the platform team's.

use crate::clock::{day_of, flag, format, now_ms, text};
use crate::dns::host_of;
use crate::envkeys;
use crate::manifest::{self, Declared};
use crate::packages::{is_registry_range, update_type};
use crate::probe::{Certificate, Net};
use crate::routes::{every, field_error, platform, refuse, set};
use crate::secrets::{self, SecretsFile};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Extension, Json, Router};
use futures::StreamExt;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const CERTIFICATES: &str = "ssl-certificates";
pub const PACKAGES: &str = "package-updates";
const KEYS: &str = "env-keys";
const ROBOT: &str = "upkeep@tech";
/// Hosts opened, and packages asked about, in one run.
const HOSTS: usize = 200;
const ASKED: usize = 300;
const AT_ONCE: usize = 8;
const NAMES: usize = 500;
/// How often a person may start a run that asks the internet.
const BY_HAND: Limit = Limit::per_minute(u32::MAX, 6);

type Answer = ApiResult<Json<Value>>;

// ---- Certificates ----

/// What a live certificate changes about the record kept of it.
fn news(values: &Map<String, Value>, c: &Certificate, now: i64) -> Map<String, Value> {
    let status = if c.valid_to < now {
        "expired"
    } else {
        "active"
    };
    let seen = [
        ("issuer", c.issuer.clone()),
        ("issuedOn", day_of(c.valid_from)),
        ("expiresOn", day_of(c.valid_to)),
        ("status", status.to_owned()),
    ];
    seen.into_iter()
        .filter(|(k, v)| !v.is_empty() && text(values, k).as_deref() != Some(v))
        .map(|(k, v)| (k.to_owned(), json!(v)))
        .collect()
}

/// A host to open: its domain's record, and the certificate written down for it.
struct Host {
    name: String,
    domain: Option<String>,
    kept: Option<RecordView>,
}

async fn keep(
    records: &Records,
    org: &str,
    host: &Host,
    c: &Certificate,
    by: &str,
) -> ApiResult<bool> {
    let now = now_ms();
    if let Some(r) = &host.kept {
        let changes = news(&r.values, c, now);
        let changed = !changes.is_empty();
        if changed {
            set(records, org, CERTIFICATES, r, changes, by).await?;
        }
        return Ok(changed);
    }
    let mut values = news(&Map::new(), c, now);
    values.insert("hostname".into(), json!(host.name));
    if let Some(d) = &host.domain {
        values.insert("domain".into(), json!(d));
    }
    records
        .create(org, CERTIFICATES, &values, None, &Actor::person(by))
        .await?;
    Ok(true)
}

/// The hosts with a certificate record and, when `find`, every domain and host of a DNS record without one.
async fn hosts(records: &Records, org: &str, find: bool) -> ApiResult<(Vec<Host>, usize)> {
    let kept = every(records, org, CERTIFICATES).await?;
    let all = kept.len();
    let mut known: HashSet<String> = HashSet::new();
    let mut list: Vec<Host> = Vec::new();
    for r in kept {
        let name = text(&r.values, "hostname")
            .unwrap_or_default()
            .to_lowercase();
        known.insert(name.clone());
        if !name.starts_with("*.") {
            let domain = text(&r.values, "domain");
            list.push(Host {
                name,
                domain,
                kept: Some(r),
            });
        }
    }
    let skipped = all - list.len();
    if find {
        let mut found: BTreeMap<String, String> = BTreeMap::new();
        let mut names: HashMap<String, String> = HashMap::new();
        for d in every(records, org, "domains").await? {
            let name = text(&d.values, "domain").unwrap_or_default().to_lowercase();
            found.insert(name.clone(), d.id.clone());
            names.insert(d.id, name);
        }
        for r in every(records, org, "dns-records").await? {
            let of = |k: &str| text(&r.values, k).unwrap_or_default();
            if let Some(domain) = names.get(&of("domain"))
                && ["a", "aaaa", "cname"].contains(&of("type").as_str())
            {
                found.insert(host_of(&of("name"), domain).to_lowercase(), of("domain"));
            }
        }
        found.retain(|h, _| !h.contains('*') && !h.contains('_') && !known.contains(h));
        list.extend(found.into_iter().map(|(name, d)| Host {
            name,
            domain: Some(d),
            kept: None,
        }));
    }
    list.truncate(HOSTS);
    Ok((list, skipped))
}

/// Opens each host and writes down the certificate it shows. A host nobody wrote down that shows none is no news.
async fn look(records: &Records, net: &Net, org: &str, find: bool, by: &str) -> ApiResult<Value> {
    let (list, skipped) = hosts(records, org, find).await?;
    let seen: Vec<(Host, crate::probe::Answer)> = futures::stream::iter(list)
        .map(|h| async move {
            let answer = net.check(&format!("https://{}/", h.name)).await;
            (h, answer)
        })
        .buffer_unordered(AT_ONCE)
        .collect()
        .await;
    let checked = seen.len();
    let (mut changed, mut failed) = (0, Vec::new());
    for (host, answer) in seen {
        match answer.certificate {
            Some(c) => changed += usize::from(keep(records, org, &host, &c, by).await?),
            None if host.kept.is_some() => {
                let why = answer.error.unwrap_or("It showed no certificate.".into());
                failed.push(json!({ "host": host.name, "why": why }));
            }
            None => {}
        }
    }
    Ok(json!({ "checked": checked, "changed": changed, "skipped": skipped, "failed": failed }))
}

#[derive(Deserialize)]
struct Look {
    #[serde(default)]
    find: bool,
}

async fn check_certificates(
    State(s): State<AppState>,
    Extension(net): Extension<Net>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Look>,
) -> Answer {
    let user = platform(&s, &h, &org).await?;
    s.limiter.check("tech-upkeep", None, &org, BY_HAND)?;
    look(&s.records, &net, &org, input.find, &user.email)
        .await
        .map(Json)
}

// ---- Packages ----

fn registry_of(r: &RecordView) -> &'static str {
    if text(&r.values, "registry").as_deref() == Some("crates") {
        "crates"
    } else {
        "npm"
    }
}

/// The newest published version of a package, as its registry says.
async fn newest(net: &Net, registry: &str, name: &str) -> Result<String, String> {
    let plain = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.~@/".contains(c));
    if !plain {
        return Err("Not a package name.".into());
    }
    let found = if registry == "crates" {
        let all = net
            .json(&format!("https://crates.io/api/v1/crates/{name}?include="))
            .await?;
        let stable = &all["crate"]["max_stable_version"];
        if stable.is_string() {
            stable.clone()
        } else {
            all["crate"]["max_version"].clone()
        }
    } else {
        let name = name.replace('/', "%2F");
        net.json(&format!("https://registry.npmjs.org/{name}/latest"))
            .await?["version"]
            .clone()
    };
    found
        .as_str()
        .map(|v| v.chars().take(80).collect())
        .ok_or_else(|| "The registry named no version.".into())
}

/// Asks the registries about the packages asked longest ago, and grades every package again.
async fn refresh(records: &Records, net: &Net, org: &str, by: &str) -> ApiResult<Value> {
    let mut all = every(records, org, PACKAGES).await?;
    all.sort_by_cached_key(|r| text(&r.values, "checkedAt"));
    let of = |r: &RecordView| {
        let name = text(&r.values, "package").unwrap_or_default();
        (registry_of(r).to_owned(), name)
    };
    let mut questions: Vec<(String, String)> = Vec::new();
    let mut asked: HashSet<(String, String)> = HashSet::new();
    for r in &all {
        let range = text(&r.values, "range").unwrap_or_default();
        if is_registry_range(&range) && asked.len() < ASKED && asked.insert(of(r)) {
            questions.push(of(r));
        }
    }
    let answers: HashMap<(String, String), Result<String, String>> =
        futures::stream::iter(questions)
            .map(|q| async move {
                let version = newest(net, &q.0, &q.1).await;
                (q, version)
            })
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;
    let now = format(now_ms());
    let mut changed = 0;
    for r in &all {
        let answer = answers.get(&of(r));
        let latest = match answer {
            Some(Ok(v)) => Some(v.clone()),
            _ => text(&r.values, "latest"),
        };
        let range = text(&r.values, "range").unwrap_or_default();
        let grade = update_type(&range, latest.as_deref()).value();
        let mut changes = Map::new();
        if latest != text(&r.values, "latest") {
            changes.insert("latest".into(), json!(latest));
        }
        if text(&r.values, "updateType").as_deref() != Some(grade) {
            changes.insert("updateType".into(), json!(grade));
        }
        changed += usize::from(!changes.is_empty());
        if answer.is_some_and(Result::is_ok) {
            changes.insert("checkedAt".into(), json!(now));
        }
        if !changes.is_empty() {
            set(records, org, PACKAGES, r, changes, by).await?;
        }
    }
    let unanswered = answers.values().filter(|a| a.is_err()).count();
    Ok(json!({ "checked": all.len(), "changed": changed, "unanswered": unanswered }))
}

/// Packages that projects declare with different ranges.
pub fn drift(all: &[RecordView]) -> Vec<Value> {
    let mut by: BTreeMap<(String, &str), BTreeMap<String, Vec<String>>> = BTreeMap::new();
    for r in all {
        let of = |k: &str| text(&r.values, k).unwrap_or_default();
        if is_registry_range(&of("range")) {
            by.entry((of("package"), registry_of(r)))
                .or_default()
                .entry(of("range"))
                .or_default()
                .push(of("project"));
        }
    }
    by.into_iter()
        .filter(|(_, ranges)| ranges.len() > 1)
        .map(|((package, registry), ranges)| {
            let ranges: Vec<Value> = ranges
                .into_iter()
                .map(|(range, projects)| json!({ "range": range, "projects": projects }))
                .collect();
            json!({ "package": package, "registry": registry, "ranges": ranges })
        })
        .collect()
}

async fn refresh_packages(
    State(s): State<AppState>,
    Extension(net): Extension<Net>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let user = platform(&s, &h, &org).await?;
    s.limiter.check("tech-upkeep", None, &org, BY_HAND)?;
    refresh(&s.records, &net, &org, &user.email).await.map(Json)
}

#[derive(Deserialize)]
struct Import {
    project: String,
    /// What is in the project's `package.json` or `Cargo.toml`.
    text: String,
}

/// Makes the packages of one project exactly what its manifest declares.
async fn import_packages(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Import>,
) -> Answer {
    let user = platform(&s, &h, &org).await?;
    let project = input.project.trim();
    if project.is_empty() || project.chars().count() > 80 {
        return Err(field_error(
            "project",
            "Name the project, in at most 80 characters.",
        ));
    }
    let (registry, declared) =
        manifest::read(&input.text).map_err(|e| field_error("text", e.to_owned()))?;
    let mut mine = Map::new();
    mine.insert("project".into(), json!(project));
    let mut kept: HashMap<String, RecordView> = s
        .records
        .all(&org, PACKAGES, &mine)
        .await?
        .into_iter()
        .map(|r| (text(&r.values, "package").unwrap_or_default(), r))
        .collect();
    let by = Actor::person(&user.email);
    let (mut added, mut updated) = (0, 0);
    for Declared { name, range, kind } in &declared {
        let wanted = [
            ("range", json!(range)),
            ("kind", json!(kind)),
            ("registry", json!(registry)),
        ];
        if let Some(r) = kept.remove(name) {
            let changes: Map<String, Value> = wanted
                .into_iter()
                .filter(|(k, v)| r.values.get(*k) != Some(v))
                .map(|(k, v)| (k.to_owned(), v))
                .collect();
            if !changes.is_empty() {
                set(&s.records, &org, PACKAGES, &r, changes, &user.email).await?;
                updated += 1;
            }
        } else {
            let mut values: Map<String, Value> =
                wanted.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
            let grade = update_type(range, None).value();
            values.insert("package".into(), json!(name));
            values.insert("project".into(), json!(project));
            values.insert("status".into(), json!("open"));
            values.insert("updateType".into(), json!(grade));
            s.records.create(&org, PACKAGES, &values, None, &by).await?;
            added += 1;
        }
    }
    let removed = kept.len();
    for r in kept.values() {
        s.records
            .set_deleted(&org, PACKAGES, &r.id, true, None, &by)
            .await?;
    }
    Ok(Json(
        json!({ "found": declared.len(), "added": added, "updated": updated, "removed": removed }),
    ))
}

// ---- Configuration keys, by name ----

fn is_key(name: &str) -> bool {
    name.len() <= 100
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

fn known_environment(name: &str) -> ApiResult<()> {
    if ["development", "staging", "production"].contains(&name) {
        Ok(())
    } else {
        Err(field_error("environment", "Pick an environment."))
    }
}

async fn keys_of(
    records: &Records,
    org: &str,
    environment: &str,
) -> ApiResult<HashMap<(String, String), RecordView>> {
    let mut only = Map::new();
    only.insert("environment".into(), json!(environment));
    let of = |r: &RecordView, k: &str| text(&r.values, k).unwrap_or_default();
    Ok(records
        .all(org, KEYS, &only)
        .await?
        .into_iter()
        .map(|r| ((of(&r, "service"), of(&r, "name")), r))
        .collect())
}

#[derive(Deserialize)]
struct NamesInput {
    service: String,
    environment: String,
    names: Vec<String>,
    #[serde(default)]
    present: bool,
}

/// Adds the keys a service reads, from the names in its example file. The page sends names, never values.
async fn import_names(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<NamesInput>,
) -> Answer {
    let user = platform(&s, &h, &org).await?;
    known_environment(&input.environment)?;
    let service = input.service.trim();
    if service.is_empty() || service.chars().count() > 80 {
        return Err(field_error(
            "service",
            "Name the service, in at most 80 characters.",
        ));
    }
    let names: BTreeSet<&str> = input.names.iter().map(|n| n.trim()).collect();
    if names.is_empty() || names.len() > NAMES || !names.iter().all(|n| is_key(n)) {
        return Err(field_error(
            "names",
            "Give 1 to 500 names such as DATABASE_URL.",
        ));
    }
    // Keys of outside services are kept in Integrations, not here.
    let (outside, names): (Vec<&str>, Vec<&str>) =
        names.into_iter().partition(|n| envkeys::managed(n));
    let kept = keys_of(&s.records, &org, &input.environment).await?;
    let by = Actor::person(&user.email);
    let mut added = 0;
    for name in &names {
        if kept.contains_key(&(service.to_owned(), (*name).to_owned())) {
            continue;
        }
        let values = json!({ "name": name, "environment": input.environment, "service": service, "required": true, "present": input.present });
        let values = values.as_object().cloned().unwrap_or_default();
        s.records.create(&org, KEYS, &values, None, &by).await?;
        added += 1;
    }
    Ok(Json(
        json!({ "added": added, "already": names.len() - added, "managed": outside.len() }),
    ))
}

#[derive(Deserialize)]
struct OnServer {
    environment: String,
}

/// Compares the list with the keys file of this server: which names have a value here, and which do not.
async fn compare_names(
    State(s): State<AppState>,
    Extension(file): Extension<SecretsFile>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<OnServer>,
) -> Answer {
    let user = platform(&s, &h, &org).await?;
    known_environment(&input.environment)?;
    let Some(held) = secrets::names(&file)? else {
        return Err(refuse("This server has no keys file to compare with."));
    };
    let held: BTreeSet<(String, String)> = held
        .into_iter()
        .filter(|(_, name, _)| is_key(name) && !envkeys::managed(name))
        .filter(|(_, _, set)| *set)
        .map(|(service, name, _)| (service, name))
        .collect();
    let services: HashSet<&String> = held.iter().map(|(service, _)| service).collect();
    let mut kept = keys_of(&s.records, &org, &input.environment).await?;
    let by = Actor::person(&user.email);
    let (mut added, mut set_now, mut gone) = (0, 0, 0);
    for key in &held {
        let Some(r) = kept.remove(key) else {
            let values = json!({ "name": key.1, "environment": input.environment, "service": key.0, "required": true, "present": true, "secret": true });
            let values = values.as_object().cloned().unwrap_or_default();
            s.records.create(&org, KEYS, &values, None, &by).await?;
            added += 1;
            continue;
        };
        if !flag(&r.values, "present") {
            mark(&s.records, &org, &r, true, &user.email).await?;
            set_now += 1;
        }
    }
    for ((service, _), r) in &kept {
        if services.contains(service) && flag(&r.values, "present") {
            mark(&s.records, &org, r, false, &user.email).await?;
            gone += 1;
        }
    }
    Ok(Json(
        json!({ "added": added, "nowSet": set_now, "nowMissing": gone }),
    ))
}

async fn mark(
    records: &Records,
    org: &str,
    r: &RecordView,
    present: bool,
    by: &str,
) -> ApiResult<()> {
    let mut changes = Map::new();
    changes.insert("present".into(), json!(present));
    set(records, org, KEYS, r, changes, by).await?;
    Ok(())
}

/// Once a day: the certificates of the hosts that are listed, and the newest versions.
pub async fn sweep(records: &Records, net: &Net) -> Result<(), String> {
    for org in portal_engine::schedule::orgs(records).await? {
        let said = |e: portal_engine::error::ApiError| e.message;
        look(records, net, &org, false, ROBOT).await.map_err(said)?;
        refresh(records, net, &org, ROBOT).await.map_err(said)?;
    }
    Ok(())
}

pub fn router(net: Net, file: SecretsFile) -> Router<AppState> {
    let t = "/o/{org}/tech";
    Router::new()
        .route(&format!("{t}/certificates/check"), post(check_certificates))
        .route(&format!("{t}/packages/refresh"), post(refresh_packages))
        .route(&format!("{t}/packages/import"), post(import_packages))
        .route(&format!("{t}/environments/names"), post(import_names))
        .route(&format!("{t}/environments/server"), post(compare_names))
        .layer(Extension(net))
        .layer(Extension(file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tech;
    use crate::probe::tests::{internet, say};
    use crate::tests::{ORG, World, world_of};
    use axum::http::{Method, StatusCode};

    async fn list(w: &World, module: &str) -> Vec<RecordView> {
        every(&w.h.records, ORG, module).await.unwrap()
    }

    #[tokio::test]
    async fn a_live_certificate_is_written_down_once() {
        let (net, world) = internet().await;
        say(&world, "/app.example.com/", 200, "hello");
        let w = world_of(Tech {
            net: net.clone(),
            ..Tech::default()
        })
        .await;
        let d = w
            .seed(
                "domains",
                json!({ "domain": "example.com", "registrar": "Reg", "status": "active" }),
            )
            .await;
        for (name, kind) in [("app", "a"), ("*", "cname"), ("_dmarc", "txt")] {
            w.seed(
                "dns-records",
                json!({ "domain": d, "type": kind, "name": name, "value": "203.0.113.7" }),
            )
            .await;
        }
        for host in ["www.example.com", "*.example.com"] {
            w.seed(
                "ssl-certificates",
                json!({ "hostname": host, "status": "active", "expiresOn": "2026-01-01" }),
            )
            .await;
        }
        let (found, skipped) = hosts(&w.h.records, ORG, true).await.unwrap();
        let names: Vec<&str> = found.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, ["www.example.com", "app.example.com", "example.com"]);
        assert_eq!(skipped, 1);

        let c = Certificate {
            issuer: "Example Trust".into(),
            valid_from: now_ms() - 86_400_000,
            valid_to: now_ms() + 80 * 86_400_000,
        };
        for h in &found[..2] {
            assert!(keep(&w.h.records, ORG, h, &c, ROBOT).await.unwrap());
        }
        let (again, _) = hosts(&w.h.records, ORG, false).await.unwrap();
        assert_eq!(again.len(), 2, "the new one is listed now");
        for h in &again {
            assert!(!keep(&w.h.records, ORG, h, &c, ROBOT).await.unwrap());
            let kept = h.kept.as_ref().unwrap();
            assert_eq!(text(&kept.values, "issuer").unwrap(), "Example Trust");
        }
        // The pretend internet shows no certificate: said for the listed hosts, not for the guessed ones.
        let (s, r) = w
            .call(
                &w.root,
                Method::POST,
                "/certificates/check",
                Some(json!({ "find": true })),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!((&r["checked"], &r["changed"]), (&json!(3), &json!(0)));
        assert_eq!(r["failed"].as_array().unwrap().len(), 2);
        w.h.drop().await;
    }

    #[test]
    fn a_certificate_that_ran_out_says_so() {
        let c = Certificate {
            issuer: String::new(),
            valid_from: 0,
            valid_to: 86_400_000,
        };
        let n = news(&Map::new(), &c, now_ms());
        assert_eq!(n["status"], "expired");
        assert_eq!(n["expiresOn"], "1970-01-02");
        assert!(!n.contains_key("issuer"));
    }

    #[tokio::test]
    async fn a_manifest_fills_the_packages_and_the_registry_their_versions() {
        let (net, world) = internet().await;
        say(
            &world,
            "/registry.npmjs.org/@acme%2Fkit/latest",
            200,
            r#"{"version":"3.0.0"}"#,
        );
        say(
            &world,
            "/registry.npmjs.org/zod/latest",
            200,
            r#"{"version":"4.2.0"}"#,
        );
        say(
            &world,
            "/crates.io/api/v1/crates/serde",
            200,
            r#"{"crate":{"max_stable_version":"1.0.9"}}"#,
        );
        say(
            &world,
            "/crates.io/api/v1/crates/early",
            200,
            r#"{"crate":{"max_version":"0.1.0-beta.1"}}"#,
        );
        let w = world_of(Tech {
            net,
            ..Tech::default()
        })
        .await;
        let import = |project: &str, text: &str| json!({ "project": project, "text": text });
        let post =
            |path: &'static str, body: Option<Value>| w.call(&w.root, Method::POST, path, body);
        let (s, r) = post("/packages/import", Some(import("web", r#"{"dependencies":{"zod":"^4.0.0","@acme/kit":"^2.0.0"},"devDependencies":{"gone":"1.0.0","here":"workspace:*"}}"#))).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!((&r["found"], &r["added"]), (&json!(4), &json!(4)));
        let (_, r) = post(
            "/packages/import",
            Some(import(
                "api",
                "[dependencies]\nserde = \"1.0\"\nearly = \"0.1\"\n",
            )),
        )
        .await;
        assert_eq!(r["added"], 2, "{r}");
        post(
            "/packages/import",
            Some(import("site", r#"{"dependencies":{"zod":"^3.0.0"}}"#)),
        )
        .await;
        let (_, r) = post("/packages/refresh", None).await;
        assert_eq!(
            (&r["checked"], &r["unanswered"]),
            (&json!(7), &json!(1)),
            "{r}"
        );
        let all = list(&w, PACKAGES).await;
        let grade = |name: &str, project: &str| {
            let r = all.iter().find(|r| {
                text(&r.values, "package").as_deref() == Some(name)
                    && text(&r.values, "project").as_deref() == Some(project)
            });
            text(&r.unwrap().values, "updateType").unwrap()
        };
        assert_eq!(grade("@acme/kit", "web"), "major");
        assert_eq!(grade("zod", "web"), "up-to-date");
        assert_eq!(grade("zod", "site"), "major");
        assert_eq!(grade("serde", "api"), "up-to-date");
        assert_eq!(grade("here", "web"), "internal");
        let (_, rep) = w.call(&w.root, Method::GET, "/packages", None).await;
        assert_eq!(rep["drift"][0]["package"], "zod", "{}", rep["drift"]);
        assert_eq!(rep["drift"].as_array().unwrap().len(), 1);

        // The list follows the file: changed, unchanged and removed.
        let (_, r) = post(
            "/packages/import",
            Some(import(
                "web",
                r#"{"dependencies":{"zod":"^4.1.0","@acme/kit":"^2.0.0"}}"#,
            )),
        )
        .await;
        assert_eq!(
            (&r["added"], &r["updated"], &r["removed"]),
            (&json!(0), &json!(1), &json!(2))
        );
        for (project, text) in [("", "{}"), ("web", "{}"), ("web", "hello")] {
            let (s, _) = post("/packages/import", Some(import(project, text))).await;
            assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{project} {text}");
        }
        w.h.drop().await;
    }

    #[tokio::test]
    async fn odd_names_are_not_asked_about() {
        let nobody = Net {
            base: Some("http://127.0.0.1:1".into()),
        };
        assert!(
            newest(&nobody, "npm", "a b?c")
                .await
                .unwrap_err()
                .contains("Not a")
        );
        let (net, world) = internet().await;
        say(&world, "/registry.npmjs.org/odd/latest", 200, "{}");
        assert!(
            newest(&net, "npm", "odd")
                .await
                .unwrap_err()
                .contains("no version")
        );
    }

    #[tokio::test]
    async fn key_names_come_from_a_file_and_from_the_server() {
        let file = std::env::temp_dir().join(format!("tech-names-{}.list", std::process::id()));
        std::fs::write(&file, "platform/hr.env:HR_KEY=hush-hush\nplatform/hr.env:EMPTY=\nplatform/hr.env:SLACK_BOT_TOKEN=xoxb-1\nsso/private.pem:lower=1\nrabbitmq.env:RABBIT=x\n").unwrap();
        let w = world_of(Tech {
            secrets: SecretsFile(Some(file.clone())),
            ..Tech::default()
        })
        .await;
        let names = |body: Value| w.call(&w.root, Method::POST, "/environments/names", Some(body));
        let body = json!({ "service": "HR portal", "environment": "production", "names": ["HR_KEY", "OLD_KEY", "HR_KEY", "SMTP_PASSWORD"], "present": false });
        let (s, r) = names(body.clone()).await;
        assert_eq!((s, &r["added"]), (StatusCode::OK, &json!(2)), "{r}");
        assert_eq!(
            r["managed"], 1,
            "a key of an outside service is left to Integrations"
        );
        assert_eq!(names(body).await.1["already"], 2);
        w.seed(KEYS, json!({ "name": "WAS_SET", "environment": "production", "service": "HR portal", "present": true })).await;
        w.seed(KEYS, json!({ "name": "ELSEWHERE", "environment": "production", "service": "Other", "present": true })).await;
        for bad in [
            json!({ "service": "", "environment": "production", "names": ["A"] }),
            json!({ "service": "x", "environment": "moon", "names": ["A"] }),
            json!({ "service": "x", "environment": "staging", "names": [] }),
            json!({ "service": "x", "environment": "staging", "names": ["SECRET=value"] }),
        ] {
            assert_eq!(names(bad).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        }
        let server = || {
            w.call(
                &w.root,
                Method::POST,
                "/environments/server",
                Some(json!({ "environment": "production" })),
            )
        };
        let (s, r) = server().await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r, json!({ "added": 1, "nowSet": 1, "nowMissing": 1 }));
        assert_eq!(
            server().await.1,
            json!({ "added": 0, "nowSet": 0, "nowMissing": 0 })
        );
        let stored = serde_json::to_string(&list(&w, KEYS).await).unwrap();
        assert!(!stored.contains("hush-hush"), "names only");
        assert!(
            !stored.contains("SLACK_BOT_TOKEN") && !stored.contains("SMTP_PASSWORD"),
            "{stored}"
        );
        std::fs::remove_file(file).unwrap();
        w.h.drop().await;
    }
}
