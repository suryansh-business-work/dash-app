//! What a CI sends, at `/api/ci/…`, with a token of one project (`tokens`):
//!
//! - `POST /ci/results`: JUnit XML or the portal's JSON (`report`);
//! - `POST /ci/coverage`: lcov, Istanbul's summary or plain percentages (`coverage`);
//! - `POST /ci/quality`: what a code scanner such as SonarQube found (`code`);
//! - `POST /ci/inventory`: how many tests and mocks each part of the code has (`inventory`);
//! - `GET /ci/check`: says whether the token works.
//!
//! What the report is about is in the query: `run` (the CI's own id of the run), `branch`, `commit`, `link`, `kind`,
//! `environment`, `author`, `name`, and for a run sent in pieces `part` (one shard) or `chunk` and `chunks` (one
//! report cut into pieces, for the size limit of one request).
//!
//! A run is recognised by project, kind and `run` (without it the commit, without both the report itself), so sending
//! the same one again answers the same run: a part replaces what was there under its name, and a part that did not
//! change changes nothing. A lock per run keeps parts that arrive together from overwriting each other's figures.

use crate::coverage::{self, Coverage};
use crate::report::{self, FAILED, PASSED, Report, TestCase, clean_line};
use crate::tokens::{self, Caller};
use crate::util::{Values, busy, change, field, float, int, is_duplicate, number, text};
use crate::{bugs, code, inventory, load, runs, settings};
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{Binary, Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;

/// Before the token is read: what one address may try.
const PER_ADDRESS: Limit = Limit::per_minute(240, u32::MAX);
/// What the tokens of one organization may send.
const PER_ORG: Limit = Limit::per_minute(u32::MAX, 600);
/// What one request may hold (the engine refuses more than 256 KB on a public route), with some room to spare.
pub const CHUNK_BYTES: u32 = 250_000;
const MAX_CHUNKS: u32 = 40;
const MAX_PARTS: usize = 50;
/// Tests kept for one run, all its parts together.
const MAX_RUN_TESTS: u64 = 50_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/ci/check", get(check))
        .route("/ci/results", post(results))
        .route("/ci/coverage", post(coverage_of))
        .route("/ci/quality", post(quality))
        .route("/ci/inventory", post(inventory_of))
}

/// What the query says about a report.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct About {
    pub run: String,
    pub branch: String,
    pub commit: String,
    pub link: String,
    pub kind: String,
    pub environment: String,
    pub author: String,
    pub name: String,
    pub part: String,
    pub chunk: u32,
    pub chunks: u32,
}

const PARAMS: [&str; 11] = [
    "run",
    "branch",
    "commit",
    "link",
    "kind",
    "environment",
    "author",
    "name",
    "part",
    "chunk",
    "chunks",
];

/// Reads the query; every mistake is said by name, since nobody sees a form here.
pub fn about(q: &HashMap<String, String>) -> ApiResult<About> {
    if let Some(odd) = q.keys().find(|k| !PARAMS.contains(&k.as_str())) {
        return Err(field(
            "query",
            format!(
                "\"{}\" is not known. Use {}.",
                clean_line(odd, 40),
                PARAMS.join(", ")
            ),
        ));
    }
    let line = |key: &str, max: usize| -> ApiResult<String> {
        let v = q.get(key).map_or("", |v| v.trim());
        if v.chars().count() > max || v.chars().any(char::is_control) {
            return Err(field(
                key,
                format!("{key} is one line of at most {max} characters."),
            ));
        }
        Ok(v.to_owned())
    };
    let number = |key: &str| -> ApiResult<u32> {
        match q.get(key) {
            None => Ok(0),
            Some(v) => v
                .trim()
                .parse()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| field(key, format!("{key} is a number from 1."))),
        }
    };
    let simple = |s: &str, more: &str| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || more.contains(c))
    };
    let out = About {
        run: line("run", 200)?,
        branch: line("branch", 200)?,
        commit: line("commit", 64)?,
        link: line("link", 2000)?,
        kind: line("kind", 100)?,
        environment: line("environment", 100)?,
        author: line("author", 200)?,
        name: line("name", 200)?,
        part: Some(line("part", 60)?)
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| "main".into()),
        chunk: number("chunk")?,
        chunks: number("chunks")?,
    };
    if !simple(&out.commit, "._-") {
        return Err(field(
            "commit",
            "commit is the hash of a commit, such as a1b2c3d.",
        ));
    }
    if !simple(&out.part, "._-") {
        return Err(field(
            "part",
            "part uses letters, digits, dots, dashes and underscores.",
        ));
    }
    if !out.link.is_empty()
        && !(out.link.starts_with("https://") || out.link.starts_with("http://"))
    {
        return Err(field("link", "link starts with https://."));
    }
    if (out.chunk == 0) != (out.chunks == 0) || out.chunk > out.chunks {
        return Err(field(
            "chunk",
            "Send chunk and chunks together, such as chunk=1 and chunks=3.",
        ));
    }
    if out.chunks > MAX_CHUNKS {
        return Err(field(
            "chunks",
            format!("Send at most {MAX_CHUNKS} chunks. Split the tests with part instead."),
        ));
    }
    if out.chunks > 0 && out.run.is_empty() && out.commit.is_empty() {
        return Err(field(
            "run",
            "Say which run the chunks belong to, with run or commit.",
        ));
    }
    Ok(out)
}

/// The kind as this organization lists it, by value or label; its first one when none is said.
fn kind_of(records: &Records, org: &str, said: &str) -> ApiResult<(String, String)> {
    let offered = records.offered(org, "test-runs", "kind");
    let found = if said.is_empty() {
        offered.first().cloned()
    } else {
        offered
            .iter()
            .find(|(v, l)| v.eq_ignore_ascii_case(said) || l.eq_ignore_ascii_case(said))
            .cloned()
    };
    found.ok_or_else(|| {
        let names: Vec<&str> = offered.iter().map(|(v, _)| v.as_str()).collect();
        field(
            "kind",
            format!(
                "\"{}\" is not a kind of test here. Use {}.",
                clean_line(said, 60),
                names.join(", ")
            ),
        )
    })
}

fn hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    hex::encode(h.finalize())[..40].to_owned()
}

pub async fn enter(s: &AppState, headers: &HeaderMap) -> ApiResult<Caller> {
    s.limiter
        .check("ci", client_ip(headers).as_deref(), "", PER_ADDRESS)?;
    let caller = tokens::authorize(&s.records, headers).await?;
    s.limiter.check("ci-org", None, &caller.org, PER_ORG)?;
    Ok(caller)
}

async fn check(State(s): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let caller = enter(&s, &headers).await?;
    Ok(Json(tokens::checked(&caller)))
}

async fn results(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    take(&s, &headers, &q, body, "results").await
}

async fn coverage_of(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    take(&s, &headers, &q, body, "coverage").await
}

/// A count of tests and mocks; the newest of a branch takes the place of the one before.
async fn inventory_of(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let caller = enter(&s, &headers).await?;
    let about = about(&q)?;
    let places =
        inventory::read(&body).map_err(|e| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, e))?;
    let project = &caller.project.id;
    let of = (caller.org.as_str(), project.as_str());
    let created = inventory::store(&s.records, of, &about, &places).await?;
    let code = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let url = format!(
        "{}/o/{}/inventory?project={project}",
        s.cfg.public_origin, caller.org
    );
    Ok((code, Json(json!({ "url": url, "places": places.len() }))))
}

/// A code report: no run of tests, so it has an answer of its own.
async fn quality(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let caller = enter(&s, &headers).await?;
    let about = about(&q)?;
    if about.chunks > 0 {
        return Err(field("chunk", "A code report is sent in one piece."));
    }
    let found =
        code::read(&body).map_err(|e| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, e))?;
    let content = hex::encode(Sha256::digest(&body));
    let named = [&about.run, &about.commit, &content]
        .into_iter()
        .find(|n| !n.is_empty());
    let project = &caller.project.id;
    let key = hash(&[&caller.org, project, "quality", named.unwrap_or(&content)]);
    let of = (caller.org.as_str(), project.as_str());
    let created = code::store(&s.records, of, &key, &about, &found).await?;
    let code = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        code,
        Json(json!({
            "url": format!("{}/o/{}/code?project={project}", s.cfg.public_origin, caller.org),
            "tool": found.tool, "gate": found.gate, "issues": found.issues.len(),
        })),
    ))
}

/// What one upload holds.
enum Sent {
    Results(Report),
    Coverage(Coverage),
}

async fn take(
    s: &AppState,
    headers: &HeaderMap,
    q: &HashMap<String, String>,
    body: Bytes,
    what: &'static str,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let caller = enter(s, headers).await?;
    let about = about(q)?;
    let (kind, kind_label) = kind_of(&s.records, &caller.org, &about.kind)?;
    if body.is_empty() {
        return Err(ApiError::bad_request(
            "The body is empty. Send the report in it.",
        ));
    }
    let content = hex::encode(Sha256::digest(&body));
    let named = if about.run.is_empty() {
        &about.commit
    } else {
        &about.run
    };
    if named.is_empty() && what == "coverage" {
        return Err(field(
            "run",
            "Say which run this coverage belongs to, with the run or commit its results were sent with.",
        ));
    }
    let named = if named.is_empty() { &content } else { named };
    let key = hash(&[&caller.org, &caller.project.id, &kind, named]);
    let body = if about.chunks > 1 {
        match gather(&s.records, &caller.org, &key, what, &about, body).await? {
            Ok(whole) => whole,
            Err(received) => {
                return Ok((
                    StatusCode::ACCEPTED,
                    Json(json!({ "received": received, "of": about.chunks })),
                ));
            }
        }
    } else {
        body.to_vec()
    };
    let bad = |e: String| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, e);
    let sent = if what == "results" {
        Sent::Results(
            report::read(&body)
                .and_then(|r| r.finish(&kind))
                .map_err(bad)?,
        )
    } else {
        Sent::Coverage(coverage::read(&body).map_err(bad)?)
    };
    let run = Run {
        key,
        kind,
        kind_label,
        content: hex::encode(Sha256::digest(&body)),
    };
    let lock = Lock::take(&s.records, &run.key).await?;
    let saved = store(&s.records, &caller, &about, &run, sent).await;
    lock.release(&s.records).await;
    let saved = saved?;
    let v = &saved.record.values;
    Ok((
        if saved.created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(json!({
            "id": saved.record.id,
            "url": format!("{}/o/{}/runs?run={}", s.cfg.public_origin, caller.org, saved.record.id),
            "title": text(v, "title"),
            "status": text(v, "status"),
            "total": int(v, "total"), "passed": int(v, "passed"), "failed": int(v, "failed"), "skipped": int(v, "skipped"),
            "passRate": float(v, "passRate"), "lineCoverage": float(v, "lineCoverage"),
            "repeated": saved.repeated,
            "bugsRaised": saved.bugs,
        })),
    ))
}

/// Keeps one chunk; the whole body once every chunk is there, else how many are.
async fn gather(
    records: &Records,
    org: &str,
    key: &str,
    what: &str,
    about: &About,
    body: Bytes,
) -> ApiResult<Result<Vec<u8>, usize>> {
    let coll: Collection<Document> = records.db.collection(runs::CHUNKS);
    let group = hash(&[key, what, &about.part, &about.chunks.to_string()]);
    coll.replace_one(
        doc! { "_id": format!("{group}:{}", about.chunk) },
        doc! { "_id": format!("{group}:{}", about.chunk), "orgId": org, "group": &group, "n": i64::from(about.chunk), "at": DateTime::now(),
            "data": Binary { subtype: BinarySubtype::Generic, bytes: body.to_vec() } },
    )
    .upsert(true)
    .await?;
    let ids: Vec<String> = (1..=about.chunks).map(|n| format!("{group}:{n}")).collect();
    let here = coll
        .count_documents(doc! { "_id": { "$in": &ids } })
        .await?;
    if here < u64::from(about.chunks) {
        return Ok(Err(usize::try_from(here).unwrap_or(0)));
    }
    let mut rows: Vec<Document> = coll
        .find(doc! { "_id": { "$in": &ids } })
        .await?
        .try_collect()
        .await?;
    if rows.len() < ids.len() {
        // Another request took them all first.
        return Ok(Err(rows.len()));
    }
    rows.sort_by_key(|d| number(d.get("n")));
    let whole = rows
        .iter()
        .filter_map(|d| d.get_binary_generic("data").ok())
        .flatten()
        .copied()
        .collect();
    coll.delete_many(doc! { "_id": { "$in": &ids } }).await?;
    Ok(Ok(whole))
}

/// A lock on one run across every replica; one that died with it frees itself after a minute.
struct Lock {
    id: String,
    owner: String,
}

impl Lock {
    async fn take(records: &Records, key: &str) -> ApiResult<Self> {
        let coll: Collection<Document> = records.db.collection(runs::LOCKS);
        let owner = uuid::Uuid::new_v4().simple().to_string();
        for _ in 0..200 {
            let now = DateTime::now().timestamp_millis();
            // Matches a lock whose minute is over; with nobody holding it, the upsert makes it. A lock still held
            // matches nothing, and making a second one fails on its id.
            let got = coll
                .update_one(
                    doc! { "_id": key, "until": { "$lt": DateTime::from_millis(now) } },
                    doc! { "$set": { "owner": &owner, "until": DateTime::from_millis(now + 60_000) } },
                )
                .upsert(true)
                .await;
            match got {
                Ok(_) => {
                    return Ok(Self {
                        id: key.to_owned(),
                        owner,
                    });
                }
                Err(e) if is_duplicate(&e) => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(busy(
            "Another part of this run is still being saved. Send it again in a minute.",
        ))
    }

    async fn release(self, records: &Records) {
        let gone = records
            .db
            .collection::<Document>(runs::LOCKS)
            .delete_one(doc! { "_id": &self.id, "owner": &self.owner })
            .await;
        if let Err(e) = gone {
            tracing::warn!(error = %e, "a run lock was not released; it frees itself");
        }
    }
}

struct Run {
    key: String,
    kind: String,
    kind_label: String,
    content: String,
}

struct Saved {
    record: RecordView,
    created: bool,
    repeated: bool,
    bugs: usize,
}

/// A start time as a record keeps it: JUnit writers often leave the zone out, which means UTC.
fn started(at: Option<&str>) -> Option<String> {
    let at = at?.trim();
    [at.to_owned(), format!("{at}Z")]
        .iter()
        .find_map(|s| DateTime::parse_rfc3339_str(s).ok())
        .map(crate::util::iso)
}

/// One part of the results as `run_extra` remembers it.
fn part_row(about: &About, run: &Run, report: &Report) -> Document {
    let own: i64 = report.tests.iter().map(|t| t.duration_ms).sum();
    let mut metrics = Document::new();
    for (k, v) in &report.metrics {
        metrics.insert(k.clone(), *v);
    }
    let kept = |v: Value| mongodb::bson::to_bson(&v).unwrap_or(Bson::Null);
    doc! {
        "name": &about.part, "hash": &run.content, "timeline": kept(json!(report.timeline)), "endpoints": kept(json!(report.endpoints)),
        "durationMs": report.duration_ms.filter(|d| *d > 0).unwrap_or(own),
        "startedAt": started(report.started_at.as_deref()),
        "status": report.status, "metrics": metrics,
    }
}

fn docs(row: &Document, key: &str) -> Vec<Document> {
    row.get_array(key)
        .map(|a| a.iter().filter_map(Bson::as_document).cloned().collect())
        .unwrap_or_default()
}

async fn store(
    records: &Records,
    caller: &Caller,
    about: &About,
    run: &Run,
    sent: Sent,
) -> ApiResult<Saved> {
    let org = &caller.org;
    let source = format!("ci:{}", run.key);
    let current = records.find_by_source(org, "test-runs", &source).await?;
    let mut extra = runs::extra(records)
        .find_one(doc! { "_id": &run.key, "orgId": org })
        .await?
        .filter(|_| current.is_some())
        .unwrap_or_else(|| doc! { "_id": &run.key, "orgId": org });
    let mut parts = docs(&extra, "parts");
    let mut values = current.as_ref().map_or_else(Map::new, |r| r.values.clone());
    match sent {
        Sent::Results(report) => {
            let old = parts
                .iter()
                .position(|p| p.get_str("name") == Ok(about.part.as_str()));
            if let (Some(r), Some(i)) = (&current, old)
                && parts[i].get_str("hash") == Ok(run.content.as_str())
            {
                return Ok(repeated(r.clone()));
            }
            if old.is_none() && parts.len() >= MAX_PARTS {
                return Err(field(
                    "part",
                    format!("A run has at most {MAX_PARTS} parts."),
                ));
            }
            replace_tests(records, caller, about, run, current.as_ref(), &report.tests).await?;
            let row = part_row(about, run, &report);
            match old {
                Some(i) => parts[i] = row,
                None => parts.push(row),
            }
        }
        Sent::Coverage(c) => {
            if let Some(r) = &current
                && extra.get_str("coverageHash") == Ok(run.content.as_str())
            {
                return Ok(repeated(r.clone()));
            }
            for (k, v) in [
                ("lineCoverage", c.lines),
                ("branchCoverage", c.branches),
                ("functionCoverage", c.functions),
            ] {
                values.insert(k.into(), json!(v));
            }
            let files: Vec<Document> = c
                .files
                .iter()
                .map(|f| doc! { "file": &f.file, "lines": f.lines, "uncovered": i64::try_from(f.uncovered).unwrap_or(i64::MAX) })
                .collect();
            extra.insert("files", files);
            extra.insert("coverageHash", &run.content);
        }
    }
    let mut metrics = Document::new();
    for p in &parts {
        for (k, v) in p.get_document("metrics").ok().into_iter().flatten() {
            let name = if metrics.contains_key(k) {
                format!("{} {k}", p.get_str("name").unwrap_or_default())
            } else {
                k.clone()
            };
            metrics.insert(name, v.clone());
        }
    }
    figures(
        &mut values,
        runs::count(records, org, &run.key).await?,
        &parts,
    );
    describe(&mut values, caller, about, run);
    let (timelines, endpoints) = load::merge(&parts);
    extra.insert("metrics", metrics);
    extra.insert("timelines", timelines);
    extra.insert("endpoints", endpoints);
    extra.insert("parts", parts);
    runs::extra(records)
        .replace_one(doc! { "_id": &run.key, "orgId": org }, &extra)
        .upsert(true)
        .await?;
    let actor = tokens::writer(caller);
    let (record, created) = match current {
        Some(r) => (
            change(records, org, "test-runs", &r.id, &actor, |v| {
                v.clone_from(&values);
            })
            .await?,
            false,
        ),
        None => (
            records
                .create(org, "test-runs", &values, Some(source), &actor)
                .await?,
            true,
        ),
    };
    let main = text(&caller.project.values, "defaultBranch");
    let mut raised = 0;
    if int(&record.values, "failed") > 0
        && !main.is_empty()
        && text(&record.values, "branch") == main
    {
        let auto = settings::get(records, org).await?.settings.auto_bugs;
        raised = bugs::after_run(records, org, &record, auto, &actor).await?;
    }
    Ok(Saved {
        record,
        created,
        repeated: false,
        bugs: raised,
    })
}

fn repeated(record: RecordView) -> Saved {
    Saved {
        record,
        created: false,
        repeated: true,
        bugs: 0,
    }
}

/// The figures of the whole run from its stored tests and its parts.
fn figures(values: &mut Values, counted: Values, parts: &[Document]) {
    let failed = int(&counted, FAILED);
    let total = int(&counted, "total");
    let said = |s: &str| parts.iter().any(|p| p.get_str("status") == Ok(s));
    let status = if failed > 0 || said(FAILED) {
        FAILED
    } else if total > 0 || said(PASSED) {
        PASSED
    } else {
        "no-results"
    };
    values.extend(counted);
    values.insert("status".into(), json!(status));
    let duration: i64 = parts.iter().map(|p| number(p.get("durationMs"))).sum();
    values.insert("durationMs".into(), json!(duration));
    let first = parts
        .iter()
        .filter_map(|p| p.get_str("startedAt").ok())
        .min();
    values.insert("startedAt".into(), json!(first));
}

/// What the run is called and where it ran. A later part that says less keeps what is known.
fn describe(values: &mut Values, caller: &Caller, about: &About, run: &Run) {
    for (key, v) in [
        ("branch", &about.branch),
        ("commit", &about.commit),
        ("link", &about.link),
        ("environment", &about.environment),
        ("author", &about.author),
        ("runKey", &about.run),
    ] {
        if !v.is_empty() {
            values.insert(key.to_owned(), json!(v));
        }
    }
    values.insert("project".into(), json!(caller.project.id));
    values.insert("kind".into(), json!(run.kind));
    if !about.name.is_empty() {
        values.insert("title".into(), json!(about.name));
    } else if text(values, "title").is_empty() {
        let mut title = format!("{} tests", run.kind_label);
        if !about.branch.is_empty() {
            title = format!("{title} on {}", about.branch);
        }
        if !about.commit.is_empty() {
            let short: String = about.commit.chars().take(7).collect();
            title = format!("{title} ({short})");
        }
        values.insert("title".into(), json!(title));
    }
}

/// Puts the tests of one part in place of what was there under its name.
async fn replace_tests(
    records: &Records,
    caller: &Caller,
    about: &About,
    run: &Run,
    current: Option<&RecordView>,
    tests: &[TestCase],
) -> ApiResult<()> {
    let org = &caller.org;
    let coll = runs::tests(records);
    let others = coll
        .count_documents(doc! { "orgId": org, "run": &run.key, "part": { "$ne": &about.part } })
        .await?;
    if others + tests.len() as u64 > MAX_RUN_TESTS {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("A run has at most {MAX_RUN_TESTS} tests."),
        ));
    }
    let at = current
        .and_then(|r| DateTime::parse_rfc3339_str(&r.created_at).ok())
        .unwrap_or_else(DateTime::now);
    coll.delete_many(doc! { "orgId": org, "run": &run.key, "part": &about.part })
        .await?;
    for batch in tests.chunks(1000) {
        let rows: Vec<Document> = batch
            .iter()
            .map(|t| {
                doc! {
                    "_id": uuid::Uuid::new_v4().simple().to_string(), "orgId": org, "projectId": &caller.project.id,
                    "run": &run.key, "part": &about.part, "kind": &run.kind, "commit": &about.commit, "at": at,
                    "key": &t.key, "name": &t.name, "suite": &t.suite, "file": &t.file, "status": t.status,
                    "durationMs": t.duration_ms, "message": &t.message, "details": &t.details, "flaky": t.flaky,
                    "steps": t.steps.iter().map(|s| doc! { "name": &s.name, "status": &s.status }).collect::<Vec<_>>(),
                    "links": t.links.iter().map(|l| doc! { "label": &l.label, "url": &l.url }).collect::<Vec<_>>(),
                }
            })
            .collect();
        coll.insert_many(rows).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(list: &[(&str, &str)]) -> HashMap<String, String> {
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn the_query_is_checked_by_name() {
        let a = about(&q(&[
            ("run", " 42 "),
            ("commit", "a1b2"),
            ("link", "https://ci.example/42"),
        ]))
        .unwrap();
        assert_eq!(
            (a.run.as_str(), a.part.as_str(), a.chunks),
            ("42", "main", 0)
        );
        let long = "x".repeat(201);
        for (list, part) in [
            (vec![("brnch", "x")], "\"brnch\" is not known"),
            (vec![("branch", long.as_str())], "at most 200"),
            (vec![("name", "a\nb")], "one line"),
            (vec![("commit", "a b")], "hash of a commit"),
            (vec![("part", "a/b")], "letters, digits"),
            (vec![("link", "javascript:alert(1)")], "https://"),
            (vec![("chunk", "x")], "number from 1"),
            (vec![("chunk", "1")], "together"),
            (vec![("chunk", "3"), ("chunks", "2")], "together"),
            (
                vec![("chunk", "1"), ("chunks", "41"), ("run", "1")],
                "at most 40",
            ),
            (vec![("chunk", "1"), ("chunks", "2")], "with run or commit"),
        ] {
            let e = about(&q(&list)).unwrap_err();
            assert!(e.message.contains(part), "{list:?}: {}", e.message);
        }
    }

    #[test]
    fn a_start_time_without_a_zone_is_utc() {
        assert_eq!(
            started(Some("2026-01-31T10:00:00")).as_deref(),
            Some("2026-01-31T10:00:00Z")
        );
        assert_eq!(
            started(Some("2026-01-31T10:00:00+05:30")).as_deref(),
            Some("2026-01-31T04:30:00Z")
        );
        assert_eq!(started(Some("yesterday")), None);
        assert_eq!(started(None), None);
    }
}
