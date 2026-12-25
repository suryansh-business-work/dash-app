//! The deep test: every module of every portal (`../portals/*/portal.json`, plus the `LINKED` fixture with `ref`
//! and `file` fields) through the HTTP API, and every reaction through `events::handle`. Values are built from the
//! field definitions, so a new portal, module or field is covered without writing a test for it.

use super::{Harness, member_event, org_event, sso};
use crate::def::{Action, CondOp, Field, FieldType, Module, PortalDef, Reaction};
use crate::events::{self, Envelope};
use crate::files;
use crate::reactions;
use crate::records::{Actor, Outcome};
use crate::values::normalize_value;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use mongodb::bson::DateTime;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use tower::ServiceExt;

const ORG: &str = "demo";
const ACTOR: &str = "asha@example.com";

/// A 1×1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];
const PDF: &[u8] = b"%PDF-1.4\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF\n";
const OLE: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0, 0, 0];

/// A small file of each supported kind, by name (the name decides only where the bytes cannot).
const SAMPLES: &[(&str, &[u8])] = &[
    ("dot.png", PNG),
    ("film.mp4", b"\0\0\0\x18ftypisom\0\0\0\0isom"),
    ("doc.pdf", PDF),
    ("rows.csv", b"name,amount\nAcme,10\n"),
    ("notes.txt", b"Plain notes.\n"),
    (
        "letter.docx",
        b"PK\x03\x04[Content_Types].xml word/document.xml",
    ),
    (
        "sheet.xlsx",
        b"PK\x03\x04[Content_Types].xml xl/workbook.xml",
    ),
    (
        "deck.pptx",
        b"PK\x03\x04[Content_Types].xml ppt/presentation.xml",
    ),
    ("old.doc", OLE),
    ("old.xls", OLE),
    ("old.ppt", OLE),
];

/// Sends one file as `multipart/form-data` (part `file`) to `POST /api/o/<org>/files<query>`.
async fn upload(
    h: &Harness,
    org: &str,
    query: &str,
    name: &str,
    bytes: &[u8],
    cookie: Option<&str>,
    guarded: bool,
) -> (StatusCode, Value) {
    let boundary = "dashappTestBoundary7MA4YWxk";
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let mut req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/o/{org}/files{query}"))
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        );
    if guarded {
        req = req.header("x-portal-request", "1");
    }
    if let Some(c) = cookie {
        req = req.header("cookie", format!("dashapp_sso={c}"));
    }
    let res = h
        .app
        .clone()
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn download(
    h: &Harness,
    path: &str,
    cookie: Option<&str>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut req = Request::builder().method(Method::GET).uri(path);
    if let Some(c) = cookie {
        req = req.header("cookie", format!("dashapp_sso={c}"));
    }
    let res = h
        .app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, headers, bytes)
}

fn query(pairs: &[(&str, &str)]) -> String {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

/// What the generated values point at: the first ("seed") record of each module, and an uploaded file per field.
#[derive(Default)]
struct Ctx {
    /// module → (id, title)
    seeds: HashMap<String, (String, String)>,
    /// (module, field) → `{ id, name, mime, size }` as the upload answered
    files: HashMap<(String, String), Value>,
    /// module → more (id, title): targets for links in a unique set made only of links, whose values cannot
    /// otherwise differ between records (set up just before the linking module is exercised).
    extra: HashMap<String, Vec<(String, String)>>,
}

impl Ctx {
    fn title_of(&self, module: &str, id: &str) -> &str {
        let seed = &self.seeds[module];
        if seed.0 == id {
            return &seed.1;
        }
        self.extra
            .get(module)
            .and_then(|v| v.iter().find(|(i, _)| i == id))
            .map_or("", |(_, t)| t.as_str())
    }
}

/// Is `f` in a unique set of `m` made only of links?
fn in_link_only_unique(m: &Module, f: &Field) -> bool {
    m.unique.iter().any(|set| {
        set.contains(&f.key)
            && set
                .iter()
                .all(|k| m.field(k).is_some_and(|x| x.kind == FieldType::Ref))
    })
}

/// A text value of field `f` for record number `n`: the first candidate the engine accepts, so fields with a
/// `pattern` get a value that matches it.
fn text_value(f: &Field, n: usize) -> String {
    let typed = match f.kind {
        FieldType::Email => vec![format!("person{n}@example.com")],
        FieldType::Phone => vec![format!("+91 98765 {:05}", 10_000 + n)],
        FieldType::Url => vec![format!("https://example.com/{n}")],
        _ => vec![],
    };
    let generic = [
        format!("{} {n}", f.label),
        format!("item-{n}"),
        format!("key_{n}"),
        format!("/page-{n}"),
        format!("https://example.com/item-{n}"),
        format!("1.{n}.0"),
        format!("27AAPFU0939F1Z{}", n % 10),
        format!("ITEM{n}"),
        format!("x{n}"),
        // A time of the day.
        format!("{:02}:{:02}", n / 60 % 24, n % 60),
        // A colour.
        format!("#{n:06x}"),
        // Capital letters only (code prefixes, currency codes).
        format!("AB{}", char::from(b'A' + u8::try_from(n % 26).unwrap_or(0))),
        // A language code.
        ["en", "hi", "ta", "bn", "mr"][n % 5].to_owned(),
        // The id of a phone app.
        format!("com.example.app{n}"),
        // Digits (bank accounts, UAN), an IFSC, a PAN and a month key.
        format!("{:012}", 100_000_000_000 + n),
        format!("HDFC0{:06}", n),
        format!("ABCDE{:04}F", 1000 + n % 9000),
        format!("{}-{:02}", 2000 + n / 12, 1 + n % 12),
        // The number of a known security hole.
        format!("CVE-2026-{:04}", 1000 + n),
        // The SHA-256 fingerprint of an Android signing certificate.
        format!("{}{:02X}", "AB:".repeat(31), n % 256),
        // The time stamp by which Slack names a message.
        format!("1766600000.{n:06}"),
    ];
    typed
        .into_iter()
        .chain(generic)
        .find(|c| normalize_value(f, json!(c)).is_ok_and(|v| !v.is_null()))
        .unwrap_or_else(|| {
            panic!(
                "no sample value fits {} (pattern {:?}): add a candidate to text_value",
                f.key, f.pattern
            )
        })
}

/// A valid value of `f` (in module `m`) for record number `n`; null where there is nothing to point at yet.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_wrap)]
fn sample(m: &Module, f: &Field, n: usize, ctx: &Ctx) -> Value {
    let pick = |opts: &[crate::def::FieldOption]| opts[n % opts.len()].value.clone();
    match f.kind {
        // A record marked secret is told to other portals without its words (see `events::without_secrets`), so the
        // samples are never secret: which reaction gets an odd number would otherwise change when one is added.
        FieldType::Boolean => json!(f.key != "secret" && n % 2 == 1),
        FieldType::Number => json!(n as i64 * 3 + 1),
        FieldType::Currency => json!(n as f64 * 100.0 + 0.5),
        FieldType::Date => json!(format!("2026-12-{:02}", 1 + n % 28)),
        FieldType::Datetime => json!(format!("2026-12-{:02}T09:30:00Z", 1 + n % 28)),
        FieldType::Select => json!(pick(&f.options)),
        FieldType::Multiselect => json!([pick(&f.options)]),
        FieldType::Tags => json!(["alpha", format!("t{n}")]),
        FieldType::Ref => {
            let target = f.module.as_deref().unwrap_or_default();
            if target == m.id && n == 0 {
                return Value::Null;
            }
            if n > 0
                && target != m.id
                && in_link_only_unique(m, f)
                && let Some(more) = ctx.extra.get(target).filter(|v| !v.is_empty())
            {
                return json!(more[(n - 1) % more.len()].0);
            }
            ctx.seeds.get(target).map_or(Value::Null, |s| json!(s.0))
        }
        FieldType::File => match ctx.files.get(&(m.id.clone(), f.key.clone())) {
            Some(v) if f.multiple => json!([v]),
            Some(v) => v.clone(),
            None => Value::Null,
        },
        _ => json!(text_value(f, n)),
    }
}

fn values(m: &Module, n: usize, ctx: &Ctx) -> Map<String, Value> {
    m.fields
        .iter()
        .map(|f| (f.key.clone(), sample(m, f, n, ctx)))
        .filter(|(_, v)| !v.is_null())
        .collect()
}

/// The value the engine stores for `sent` (files: the upload's answer, which is what was sent).
fn stored_form(f: &Field, sent: &Value) -> Value {
    if f.kind == FieldType::File {
        sent.clone()
    } else {
        normalize_value(f, sent.clone()).unwrap()
    }
}

fn ids(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_owned())
        .collect()
}

/// Modules in an order where every required link points at a module that comes earlier.
fn creation_order(def: &PortalDef) -> Vec<&Module> {
    let mut order: Vec<&Module> = Vec::new();
    while order.len() < def.modules.len() {
        let next = def
            .modules
            .iter()
            .find(|m| {
                !order.iter().any(|o| o.id == m.id)
                    && m.fields
                        .iter()
                        .filter(|f| f.kind == FieldType::Ref && f.required)
                        .all(|f| {
                            order
                                .iter()
                                .any(|o| Some(o.id.as_str()) == f.module.as_deref())
                        })
            })
            .unwrap_or_else(|| panic!("{}: required links go round in a circle", def.id));
        order.push(next);
    }
    order
}

async fn post(
    h: &Harness,
    m: &Module,
    path: &str,
    values: &Map<String, Value>,
) -> (StatusCode, Value) {
    write(
        h,
        m,
        Method::POST,
        path,
        Some(json!({ "values": values })),
        None,
    )
    .await
}

/// A write the way the module takes it: through the generic API, or, for a module whose writes go through its
/// portal's extension (`"writes": "extension"`), through `Records` as the extension does, after checking that the
/// generic API refuses it with 403.
async fn write(
    h: &Harness,
    m: &Module,
    method: Method,
    path: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> (StatusCode, Value) {
    if m.generic_writes() {
        return h.call(method, path, body, cookie).await;
    }
    let (s, err) = h.call(method.clone(), path, body.clone(), cookie).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "{}/{}: generic {method} {path} must be refused: {err}",
        h.records.def.id,
        m.id
    );
    assert!(
        err["error"]
            .as_str()
            .is_some_and(|e| e.contains("own actions")),
        "{err}"
    );
    direct(h, m, &method, path, body).await
}

/// What the extension does for a generic write: `Records` called directly, answered like the API would.
async fn direct(
    h: &Harness,
    m: &Module,
    method: &Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let actor = Actor::person(ACTOR);
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let rest = path
        .strip_prefix(&format!("/api/o/{ORG}/m/{}", m.id))
        .unwrap_or_else(|| panic!("{path} is no record path of {}", m.id));
    let restore = rest.ends_with("/restore");
    let id = rest.trim_end_matches("/restore").trim_start_matches('/');
    let values = body
        .as_ref()
        .and_then(|b| b["values"].as_object().cloned())
        .unwrap_or_default();
    let version = body
        .as_ref()
        .and_then(|b| b["version"].as_i64())
        .or_else(|| query.strip_prefix("version=").and_then(|v| v.parse().ok()));
    let records = &h.records;
    let answer = |o: Outcome, ok: StatusCode| match o {
        Outcome::Done(v) => (ok, v.json()),
        Outcome::NotFound => (StatusCode::NOT_FOUND, json!({ "error": "not found" })),
        Outcome::Conflict(c) => (StatusCode::CONFLICT, json!({ "current": c.json() })),
    };
    let failed = |e: crate::error::ApiError| {
        let mut body = json!({ "error": e.message });
        if let Some((k, v)) = e.extra {
            body[k] = v;
        }
        (e.status, body)
    };
    match (method.clone(), id.is_empty()) {
        (Method::POST, true) => match records.create(ORG, &m.id, &values, None, &actor).await {
            Ok(v) => (StatusCode::CREATED, v.json()),
            Err(e) => failed(e),
        },
        (Method::POST, false) if restore => {
            match records
                .set_deleted(ORG, &m.id, id, false, None, &actor)
                .await
            {
                Ok(o) => answer(o, StatusCode::OK),
                Err(e) => failed(e),
            }
        }
        (Method::PUT, false) => {
            match records
                .update(ORG, &m.id, id, &values, version.unwrap(), &actor)
                .await
            {
                Ok(o) => answer(o, StatusCode::OK),
                Err(e) => failed(e),
            }
        }
        (Method::DELETE, false) => {
            match records
                .set_deleted(ORG, &m.id, id, true, version, &actor)
                .await
            {
                Ok(o) => answer(o, StatusCode::NO_CONTENT),
                Err(e) => failed(e),
            }
        }
        _ => panic!("no direct write for {method} {path}"),
    }
}

/// Create, get, list (search, filters), board, update (current and stale version), required, pattern, link and
/// unique errors, delete, list deleted, restore: for one module.
async fn exercise_module(h: &Harness, m: &Module, ctx: &Ctx) {
    let at = format!("{}/{}", h.records.def.id, m.id);
    let base = format!("/api/o/{ORG}/m/{}", m.id);
    let field_of = |k: &str| m.field(k).unwrap();

    let a_values = values(m, 1, ctx);
    let (s, a) = post(h, m, &base, &a_values).await;
    assert_eq!(s, StatusCode::CREATED, "{at}: create: {a}");
    let (s, b) = post(h, m, &base, &values(m, 2, ctx)).await;
    assert_eq!(s, StatusCode::CREATED, "{at}: create a second: {b}");
    let a_id = a["id"].as_str().unwrap().to_owned();
    let path = format!("{base}/{a_id}");

    // Get: the stored values, and the linked records' titles.
    let (s, got) = h.get(&path).await;
    assert_eq!(s, StatusCode::OK, "{at}: get: {got}");
    assert_eq!(got["version"], 1, "{at}");
    for (k, sent) in &a_values {
        assert_eq!(got["values"][k], stored_form(field_of(k), sent), "{at}.{k}");
    }
    for f in m.fields.iter().filter(|f| f.kind == FieldType::Ref) {
        if let Some(id) = a_values.get(&f.key) {
            let title = ctx.title_of(f.module.as_deref().unwrap(), id.as_str().unwrap());
            assert_eq!(got["refs"][&f.key]["id"], *id, "{at}.{}", f.key);
            assert_eq!(got["refs"][&f.key]["title"], title, "{at}.{}", f.key);
            assert_eq!(got["refs"][&f.key]["deleted"], false, "{at}.{}", f.key);
        }
    }
    for f in m.fields.iter().filter(|f| f.kind == FieldType::File) {
        if let Some(sent) = a_values.get(&f.key) {
            let file = if f.multiple { &sent[0] } else { sent };
            let (s, headers, _) = download(
                h,
                &format!("/api/o/{ORG}/files/{}", file["id"].as_str().unwrap()),
                None,
            )
            .await;
            assert_eq!(s, StatusCode::OK, "{at}.{}: download", f.key);
            assert_eq!(
                headers[header::CONTENT_TYPE],
                file["mime"].as_str().unwrap()
            );
            assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        }
    }

    // List, search and filters.
    let (s, list) = h.get(&format!("{base}?pageSize=100")).await;
    assert_eq!(s, StatusCode::OK, "{at}: list: {list}");
    assert_eq!(list["total"], 3, "{at}: seed, a and b");
    let listed = list["items"].as_array().unwrap();
    for item in listed {
        for f in m.fields.iter().filter(|f| f.kind == FieldType::Ref) {
            if !item["values"][&f.key].is_null() {
                assert!(
                    item["refs"][&f.key]["title"].is_string(),
                    "{at}.{}: list refs",
                    f.key
                );
            }
        }
    }
    if let Some(f) = m
        .fields
        .iter()
        .find(|f| f.search && a_values.contains_key(&f.key))
    {
        let q = got["values"][&f.key].as_str().unwrap();
        let (s, found) = h
            .get(&format!(
                "{base}?{}",
                query(&[("q", q), ("pageSize", "100")])
            ))
            .await;
        assert_eq!(s, StatusCode::OK, "{at}: search: {found}");
        assert!(ids(&found).contains(&a_id), "{at}: q={q} misses a: {found}");
    }
    for f in m
        .fields
        .iter()
        .filter(|f| f.filter || m.board_field.as_deref() == Some(&f.key))
    {
        let v = &got["values"][&f.key];
        let value = match v {
            Value::Bool(b) => b.to_string(),
            Value::String(s) => s.clone(),
            Value::Array(items) => items[0].as_str().unwrap().to_owned(),
            _ => continue,
        };
        let key = format!("f.{}", f.key);
        let (s, found) = h
            .get(&format!(
                "{base}?{}",
                query(&[(&key, &value), ("pageSize", "100")])
            ))
            .await;
        assert_eq!(s, StatusCode::OK, "{at}: {key}={value}: {found}");
        assert!(ids(&found).contains(&a_id), "{at}: {key}={value} misses a");
    }

    // Board.
    if let Some(board) = &m.board_field {
        let (s, cols) = h.get(&format!("{base}/board")).await;
        assert_eq!(s, StatusCode::OK, "{at}: board: {cols}");
        let col = cols["columns"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["value"] == got["values"][board])
            .unwrap_or_else(|| panic!("{at}: no board column for a"));
        assert!(
            col["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["id"] == a_id.as_str()),
            "{at}: a is not on its board column"
        );
    }

    // Update with the current version, then with a stale one.
    let new_values = values(m, 4, ctx);
    let (s, up) = write(
        h,
        m,
        Method::PUT,
        &path,
        Some(json!({ "values": new_values, "version": 1 })),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{at}: update: {up}");
    assert_eq!(up["version"], 2, "{at}");
    let (s, stale) = write(
        h,
        m,
        Method::PUT,
        &path,
        Some(json!({ "values": a_values, "version": 1 })),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{at}: stale update: {stale}");
    assert_eq!(stale["current"]["version"], 2, "{at}");

    // Required fields, patterns, links.
    let required: Vec<&Field> = m.fields.iter().filter(|f| f.required).collect();
    let mut empty = values(m, 5, ctx);
    for f in &required {
        empty.insert(f.key.clone(), Value::Null);
    }
    let (s, err) = post(h, m, &base, &empty).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{at}: required: {err}");
    for f in &required {
        assert!(
            err["fields"][&f.key].is_string(),
            "{at}.{}: required: {err}",
            f.key
        );
    }
    for f in m.fields.iter().filter(|f| f.pattern.is_some()) {
        // A pattern may only cap the length, so one candidate is longer than any field allows.
        let long = "x".repeat(1_100);
        let bad = ["Not valid!", "#", "zz zz", "@@", long.as_str()]
            .into_iter()
            .find(|c| normalize_value(f, json!(c)).is_err())
            .unwrap_or_else(|| panic!("{at}.{}: no candidate breaks the pattern", f.key));
        let mut v = values(m, 5, ctx);
        v.insert(f.key.clone(), json!(bad));
        let (s, err) = post(h, m, &base, &v).await;
        assert_eq!(
            s,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{at}.{}: pattern: {err}",
            f.key
        );
        assert!(err["fields"][&f.key].is_string(), "{at}.{}: {err}", f.key);
    }
    for f in m.fields.iter().filter(|f| f.kind == FieldType::Ref) {
        let mut v = values(m, 6, ctx);
        v.insert(f.key.clone(), json!("no-such-record"));
        let (s, err) = post(h, m, &base, &v).await;
        assert_eq!(
            s,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{at}.{}: link: {err}",
            f.key
        );
        assert!(err["fields"][&f.key].is_string(), "{at}.{}: {err}", f.key);
    }
    for f in m.fields.iter().filter(|f| f.kind == FieldType::File) {
        let mut v = values(m, 6, ctx);
        v.insert(f.key.clone(), json!("no-such-file"));
        let (s, err) = post(h, m, &base, &v).await;
        assert_eq!(
            s,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{at}.{}: file: {err}",
            f.key
        );
    }

    // Unique: a record sharing a's (updated) values of a unique set is refused, field by field.
    for set in &m.unique {
        let mut dup = values(m, 3, ctx);
        for k in set {
            match new_values.get(k) {
                Some(v) => dup.insert(k.clone(), v.clone()),
                None => dup.remove(k),
            };
        }
        let (s, err) = post(h, m, &base, &dup).await;
        assert_eq!(
            s,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{at}: unique {set:?}: {err}"
        );
        for k in set {
            assert!(
                err["fields"][k]
                    .as_str()
                    .is_some_and(|m| m.contains("already uses")),
                "{at}: unique {k}: {err}"
            );
        }
    }

    // Delete (soft), list deleted, restore.
    let (s, _) = write(
        h,
        m,
        Method::DELETE,
        &format!("{path}?version=2"),
        None,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{at}: delete");
    assert!(
        !ids(&h.get(&format!("{base}?pageSize=100")).await.1).contains(&a_id),
        "{at}"
    );
    let (s, deleted) = h.get(&format!("{base}?deleted=1&pageSize=100")).await;
    assert_eq!(s, StatusCode::OK, "{at}: deleted list");
    assert_eq!(ids(&deleted), vec![a_id.clone()], "{at}: deleted list");
    let (s, back) = write(h, m, Method::POST, &format!("{path}/restore"), None, None).await;
    assert_eq!(s, StatusCode::OK, "{at}: restore: {back}");
    assert_eq!(back["deletedAt"], Value::Null, "{at}");
    assert_eq!(back["version"], 4, "{at}");
}

/// Source values that meet the reaction's `when`.
fn source_values(src: &Module, r: &Reaction, n: usize) -> Map<String, Value> {
    let mut v = values(src, n, &Ctx::default());
    for c in r
        .when
        .iter()
        .filter(|c| matches!(c.op, CondOp::Eq | CondOp::In))
    {
        let want = if c.op == CondOp::In {
            c.value[0].clone()
        } else {
            c.value.clone()
        };
        v.insert(c.field.clone(), want);
    }
    for c in r.when.iter().filter(|c| c.op == CondOp::Ne) {
        if v.get(&c.field) == Some(&c.value) {
            let f = src.field(&c.field).unwrap();
            let other = match f.kind {
                FieldType::Boolean => json!(c.value != json!(true)),
                FieldType::Select => json!(
                    f.options
                        .iter()
                        .find(|o| {
                            // Another condition may rule out another value of the same field.
                            r.when.iter().all(|x| {
                                x.op != CondOp::Ne
                                    || x.field != c.field
                                    || json!(o.value) != x.value
                            })
                        })
                        .unwrap()
                        .value
                ),
                _ => json!(format!("not {}", c.value)),
            };
            v.insert(c.field.clone(), other);
        }
    }
    v
}

/// What an event carries that is no record of a module, because its text is kept nowhere (`SENT` in
/// scripts/check-portals.mjs names the same ones).
fn sent(id: &str) -> Option<Module> {
    if id != "ai.meeting-deliveries" {
        return None;
    }
    let text = |key: &str| json!({ "key": key, "label": key, "type": "text" });
    let choice = |key: &str, values: &[&str]| {
        let options: Vec<Value> = values
            .iter()
            .map(|v| json!({ "value": v, "label": v }))
            .collect();
        json!({ "key": key, "label": key, "type": "select", "options": options })
    };
    let module = json!({
        "id": "meeting-deliveries", "name": "Meeting deliveries", "singular": "Meeting delivery", "description": "Sent notes",
        "titleField": "subject", "defaultSort": { "field": "createdAt", "dir": "desc" },
        "fields": [
            text("recipient"), text("subject"), text("body"), text("template"),
            choice("templateLanguage", &["en", "hi"]),
            choice("channel", &["email", "whatsapp"]), choice("status", &["queued"]),
        ],
    });
    Some(serde_json::from_value(module).unwrap())
}

/// Feeds the reaction's source event to the portal and checks the record it creates or updates.
async fn exercise_reaction(
    h: &Harness,
    defs: &HashMap<String, PortalDef>,
    r: &Reaction,
    n: usize,
    ctx: &Ctx,
) {
    let def = h.records.def.clone();
    let at = format!(
        "{} reaction on {} ({:?} {})",
        def.id, r.on, r.action, r.module
    );
    let mut parts = r.on.split('.');
    let (pid, mid) = (parts.next().unwrap(), parts.next().unwrap());
    let sent = sent(&format!("{pid}.{mid}"));
    let src = defs[pid].module(mid).or(sent.as_ref()).unwrap();
    let target = def.module(&r.module).unwrap();
    let vals = source_values(src, r, n);
    let source_id = format!("src{n}");
    let title = vals.get(&src.title_field).cloned().unwrap_or(Value::Null);
    let mut data = json!({ "id": source_id, "title": title, "values": vals, "changed": vals.keys().collect::<Vec<_>>(), "source": null });
    let mut existing = None;
    if r.action == Action::Update {
        // The record this portal sent out earlier (HR approving the leave Employee sent).
        let made = h
            .records
            .create(
                ORG,
                &target.id,
                &values(target, n + 100, ctx),
                None,
                &Actor::person(ACTOR),
            )
            .await
            .unwrap_or_else(|e| panic!("{at}: target: {} {:?}", e.message, e.extra));
        data["source"] = json!(format!("{}.{}:{}", def.id, target.id, made.id));
        existing = Some(made.id);
    }
    assert!(
        reactions::matches(&r.when, &data),
        "{at}: the event should match"
    );
    let ev = Envelope::new(&r.on, pid, ORG, ACTOR, 0, data);
    events::handle(&h.records, &ev).await.unwrap();
    let source_ref = format!("{pid}.{mid}:{source_id}");
    let record = match &existing {
        Some(id) => h.records.get(ORG, &target.id, id).await.unwrap().unwrap(),
        None => h
            .records
            .find_by_source(ORG, &target.id, &source_ref)
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("{at}: no record was created")),
    };
    if existing.is_some() {
        // More than one reaction of a portal may listen to the same event.
        assert!(record.version >= 2, "{at}: the target was not updated");
        assert_eq!(record.updated_by, ACTOR, "{at}");
    }
    for (k, v) in reactions::resolve(&r.set, &ev) {
        if v.is_null() {
            continue;
        }
        let expected = normalize_value(target.field(&k).unwrap(), v).unwrap();
        assert_eq!(record.values[&k], expected, "{at}: {k}");
    }
    if existing.is_none() {
        // Delivered again: the same record is updated, no second one appears.
        events::handle(&h.records, &ev).await.unwrap();
        let (_, list) = h
            .get(&format!("/api/o/{ORG}/m/{}?pageSize=100", target.id))
            .await;
        let same = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["source"] == source_ref.as_str())
            .count();
        assert_eq!(same, 1, "{at}: a repeat made a second record");
    }
}

/// Every definition the deep test runs: the portals in the repo and the `LINKED` fixture.
fn definitions() -> Vec<(String, String)> {
    let dir = format!("{}/../portals", env!("CARGO_MANIFEST_DIR"));
    let mut out: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{dir}: {e}"))
        .filter_map(Result::ok)
        .map(|e| e.path().join("portal.json"))
        .filter(|p| p.is_file())
        .map(|p| {
            (
                p.display().to_string(),
                std::fs::read_to_string(&p).unwrap(),
            )
        })
        .collect();
    out.sort();
    assert!(
        out.len() >= 16,
        "found only {} portal definitions in {dir}",
        out.len()
    );
    out.push(("testdata::LINKED".into(), crate::testdata::LINKED.into()));
    out
}

#[tokio::test]
async fn every_module_and_reaction_of_every_portal_works() {
    let all = definitions();
    // Reaction sources come from the real portals only: the fixture reuses the id "hr" and must not shadow it.
    let defs: HashMap<String, PortalDef> = all
        .iter()
        .filter(|(file, _)| !file.starts_with("testdata::"))
        .map(|(_, json)| PortalDef::parse(json).unwrap())
        .map(|d| (d.id.clone(), d))
        .collect();
    for (file, json) in &all {
        let h = Harness::new(json, false, false).await;
        let def = h.records.def.clone();
        let mut ctx = Ctx::default();

        // A file for every file field, of a type it takes.
        for m in &def.modules {
            for f in m.fields.iter().filter(|f| f.kind == FieldType::File) {
                let (name, bytes) = SAMPLES
                    .iter()
                    .find(|(name, bytes)| files::sniff(bytes, name).is_some_and(|t| f.accepts(t)))
                    .unwrap_or_else(|| panic!("{file}: no sample file for {}.{}", m.id, f.key));
                let q = format!("?{}", query(&[("module", &m.id), ("field", &f.key)]));
                let (s, up) = upload(&h, ORG, &q, name, bytes, None, true).await;
                assert_eq!(
                    s,
                    StatusCode::CREATED,
                    "{file}: upload for {}.{}: {up}",
                    m.id,
                    f.key
                );
                assert_eq!(up["size"], bytes.len(), "{file}");
                ctx.files.insert((m.id.clone(), f.key.clone()), up);
            }
        }
        // A first record in every module, linked records first.
        for m in creation_order(&def) {
            let (s, seed) = post(
                &h,
                m,
                &format!("/api/o/{ORG}/m/{}", m.id),
                &values(m, 0, &ctx),
            )
            .await;
            assert_eq!(s, StatusCode::CREATED, "{file}: seed {}: {seed}", m.id);
            let title = seed["values"][&m.title_field].as_str().unwrap().to_owned();
            ctx.seeds.insert(
                m.id.clone(),
                (seed["id"].as_str().unwrap().to_owned(), title),
            );
        }
        for m in &def.modules {
            // Links in a unique set made only of links need targets of their own per record; they are removed
            // again afterwards so the target module's own counts are untouched.
            let targets: Vec<String> = m
                .fields
                .iter()
                .filter(|f| f.kind == FieldType::Ref && in_link_only_unique(m, f))
                .filter_map(|f| f.module.clone())
                .filter(|t| *t != m.id)
                .collect();
            for t in &targets {
                let tm = def.module(t).unwrap();
                let mut more = Vec::new();
                for i in 0..8 {
                    let (s, r) = post(
                        &h,
                        tm,
                        &format!("/api/o/{ORG}/m/{t}"),
                        &values(tm, 20 + i, &ctx),
                    )
                    .await;
                    assert_eq!(
                        s,
                        StatusCode::CREATED,
                        "{file}: extra {t} for {}: {r}",
                        m.id
                    );
                    let title = r["values"][&tm.title_field]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    more.push((r["id"].as_str().unwrap().to_owned(), title));
                }
                ctx.extra.insert(t.clone(), more);
            }
            exercise_module(&h, m, &ctx).await;
            for t in &targets {
                let ids: Vec<String> = ctx
                    .extra
                    .remove(t)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(i, _)| i)
                    .collect();
                h.records
                    .coll(t)
                    .delete_many(mongodb::bson::doc! { "_id": { "$in": ids } })
                    .await
                    .unwrap();
            }
        }

        // Every KPI and chart answers.
        let (s, summary) = h
            .get(&format!(
                "/api/o/{ORG}/summary?tz=Asia/Kolkata&today=2026-12-12"
            ))
            .await;
        assert_eq!(s, StatusCode::OK, "{file}: summary: {summary}");
        assert_eq!(
            summary["kpis"].as_array().unwrap().len(),
            def.kpis.len(),
            "{file}"
        );
        assert_eq!(
            summary["charts"].as_array().unwrap().len(),
            def.widgets.len(),
            "{file}"
        );
        for k in summary["kpis"].as_array().unwrap() {
            assert!(
                k["value"].is_number() || k["value"].is_null(),
                "{file}: {k}"
            );
        }

        for (i, r) in def.reactions.iter().enumerate() {
            exercise_reaction(&h, &defs, r, 100 + i, &ctx).await;
        }
        h.drop().await;
    }
}

/// A request as the person signed in with `cookie`.
async fn as_user(
    h: &Harness,
    cookie: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    h.call(method, path, body, Some(cookie)).await
}

/// Creates a record in acme as the person signed in with `cookie`.
async fn add(h: &Harness, cookie: &str, module: &str, values: Value) -> (StatusCode, Value) {
    let path = format!("/api/o/acme/m/{module}");
    as_user(
        h,
        cookie,
        Method::POST,
        &path,
        Some(json!({ "values": values })),
    )
    .await
}

fn file_path(org: &str, file: &Value) -> String {
    format!("/api/o/{org}/files/{}", file["id"].as_str().unwrap())
}

/// `ref` and `file` in depth on the `LINKED` fixture: titles, filters, charts, link and file checks, access to
/// files across organizations, and removing unused files.
#[tokio::test]
async fn links_and_files_work_end_to_end() {
    let h = Harness::new(crate::testdata::LINKED, true, false).await;
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(org_event("globex", 1, "Globex")).await;
    h.send(member_event("acme", "asha@acme.com", "member", &["hr"], 1))
        .await;
    h.send(member_event(
        "globex",
        "bo@globex.com",
        "member",
        &["hr"],
        1,
    ))
    .await;
    let asha = sso("asha@acme.com", false);
    let bo = sso("bo@globex.com", false);
    let up = |org: &'static str,
              q: &'static str,
              name: &'static str,
              bytes: Vec<u8>,
              who: Option<String>| {
        let h = &h;
        async move { upload(h, org, q, name, &bytes, who.as_deref(), true).await }
    };
    let me = Some(asha.clone());

    // Uploads: checked by content, by field and by the write guard.
    let logo_q = "?module=teams&field=logo";
    let (s, logo) = up("acme", logo_q, "logo.png", PNG.to_vec(), me.clone()).await;
    assert_eq!(s, StatusCode::CREATED, "{logo}");
    assert_eq!(
        (logo["mime"].as_str(), logo["name"].as_str()),
        (Some("image/png"), Some("logo.png"))
    );
    let (s, err) = up("acme", logo_q, "doc.pdf", PDF.to_vec(), me.clone()).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a PDF is no logo: {err}"
    );
    assert!(err["fields"]["file"].is_string());
    let (s, _) = up(
        "acme",
        "",
        "setup.pdf",
        b"MZ\x90\0not a pdf".to_vec(),
        me.clone(),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the type comes from the bytes"
    );
    let (s, _) = up("acme", "", "empty.txt", vec![], me.clone()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = upload(&h, "acme", "", "dot.png", PNG, Some(&asha), false).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "uploads need x-portal-request");
    let (s, _) = up("acme", "", "dot.png", PNG.to_vec(), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = up("globex", "", "dot.png", PNG.to_vec(), me.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "asha is not in globex");
    let (s, _) = up(
        "acme",
        "?module=teams&field=name",
        "dot.png",
        PNG.to_vec(),
        me.clone(),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "name is no file field");
    let big = [PNG, &vec![0_u8; 1024 * 1024]].concat();
    let (s, _) = up("acme", logo_q, "big.png", big.clone(), me.clone()).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the logo field takes 1 MB"
    );
    let (_, pdf) = up("acme", "", "Résumé final.pdf", PDF.to_vec(), me.clone()).await;
    let (_, unused) = up("acme", "", "unused.png", PNG.to_vec(), me.clone()).await;
    let (_, big_png) = up("acme", "", "big.png", big, me.clone()).await;
    let (_, bo_file) = up("globex", "", "dot.png", PNG.to_vec(), Some(bo.clone())).await;

    // Downloads: only in the organization the file belongs to.
    let logo_path = file_path("acme", &logo);
    let (s, headers, bytes) = download(&h, &logo_path, Some(&asha)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(bytes, PNG);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let disposition = |h: &HeaderMap| h[header::CONTENT_DISPOSITION].to_str().unwrap().to_owned();
    assert!(disposition(&headers).starts_with("inline;"));
    let (_, headers, _) = download(&h, &file_path("acme", &pdf), Some(&asha)).await;
    assert_eq!(headers[header::CONTENT_TYPE], "application/pdf");
    assert!(disposition(&headers).contains("filename*=UTF-8''R%C3%A9sum%C3%A9%20final.pdf"));
    assert_eq!(
        download(&h, &logo_path, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        download(&h, &logo_path, Some(&bo)).await.0,
        StatusCode::FORBIDDEN
    );
    let elsewhere = file_path("globex", &logo);
    assert_eq!(
        download(&h, &elsewhere, Some(&bo)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        download(&h, "/api/o/acme/files/..%2F..", Some(&asha))
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // Teams and people, linked.
    let (s, sales) = add(&h, &asha, "teams", json!({ "name": "Sales", "logo": logo })).await;
    assert_eq!(s, StatusCode::CREATED, "{sales}");
    assert_eq!(sales["values"]["logo"], logo);
    let (_, ops) = add(&h, &asha, "teams", json!({ "name": "Ops" })).await;
    let (s, _) = add(&h, &asha, "teams", json!({ "name": "Docs", "logo": pdf })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "a PDF is no logo");
    let (s, _) = add(
        &h,
        &asha,
        "teams",
        json!({ "name": "Big", "logo": big_png }),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "too large for the logo"
    );
    let sales_id = sales["id"].as_str().unwrap();
    let ops_id = ops["id"].as_str().unwrap();
    let forged = json!({ "id": pdf["id"], "name": "evil.exe", "mime": "image/png", "size": 1 });
    let (s, ann) = add(
        &h,
        &asha,
        "employees",
        json!({ "name": "Ann", "email": "ann@acme.com", "team": sales_id, "documents": [forged, logo["id"]] }),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{ann}");
    assert_eq!(
        ann["values"]["documents"],
        json!([pdf, logo]),
        "the stored name, type and size win"
    );
    assert_eq!(
        ann["refs"]["team"],
        json!({ "id": sales_id, "title": "Sales", "deleted": false })
    );
    let ann_id = ann["id"].as_str().unwrap();
    let (s, ben) = add(
        &h,
        &asha,
        "employees",
        json!({ "name": "Ben", "email": "ben@acme.com", "team": sales_id, "manager": ann_id }),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{ben}");
    let (_, cy) = add(
        &h,
        &asha,
        "employees",
        json!({ "name": "Cy", "email": "cy@acme.com", "team": ops_id }),
    )
    .await;

    // Titles in lists and on the board, one lookup per linked module; filters by link.
    let get = |path: String| {
        let (h, asha) = (&h, asha.clone());
        async move { as_user(h, &asha, Method::GET, &path, None).await }
    };
    let (_, list) = get("/api/o/acme/m/employees?sort=name&dir=asc".into()).await;
    assert_eq!(list["items"][1]["refs"]["manager"]["title"], "Ann");
    assert_eq!(list["items"][1]["refs"]["team"]["title"], "Sales");
    assert!(
        list["items"][0]["refs"].get("manager").is_none(),
        "no value, no link"
    );
    let (_, board) = get("/api/o/acme/m/employees/board".into()).await;
    for card in board["columns"][0]["items"].as_array().unwrap() {
        assert!(card["refs"]["team"]["title"].is_string(), "{card}");
    }
    let total = |q: String| {
        let get = &get;
        async move { get(format!("/api/o/acme/m/employees?{q}")).await }
    };
    assert_eq!(total(format!("f.team={sales_id}")).await.1["total"], 2);
    assert_eq!(total(format!("f.manager={ann_id}")).await.1["total"], 1);
    assert_eq!(
        total("f.team=a%20b".into()).await.0,
        StatusCode::BAD_REQUEST
    );

    // Link checks: an unknown team, another organization's, a deleted one.
    let dee = |team: &str, extra: Value| {
        let mut v = json!({ "name": "Dee", "email": "dee@acme.com", "team": team });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };
    let (s, err) = add(&h, &asha, "employees", dee("nope", json!({}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["fields"]["team"], "Choose an existing team.");
    let theirs = h
        .records
        .create(
            "globex",
            "teams",
            json!({ "name": "Theirs" }).as_object().unwrap(),
            None,
            &Actor::person("bo@globex.com"),
        )
        .await
        .unwrap();
    let (s, _) = add(&h, &asha, "employees", dee(&theirs.id, json!({}))).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a team of another organization"
    );
    let (s, err) = add(
        &h,
        &asha,
        "employees",
        dee(ops_id, json!({ "documents": [unused["id"], "missing"] })),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a file that was never uploaded"
    );
    assert!(err["fields"]["documents"].is_string());
    let (s, _) = add(
        &h,
        &asha,
        "employees",
        dee(ops_id, json!({ "documents": [bo_file["id"]] })),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a file of another organization"
    );
    let eleven: Vec<String> = (0..11).map(|i| format!("f{i}")).collect();
    let (s, _) = add(
        &h,
        &asha,
        "employees",
        dee(ops_id, json!({ "documents": eleven })),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "at most 10 files");

    let (s, _) = as_user(
        &h,
        &asha,
        Method::DELETE,
        &format!("/api/o/acme/m/teams/{ops_id}"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = add(&h, &asha, "employees", dee(ops_id, json!({}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "a deleted team");
    // Cy keeps the link to the deleted team and can still be changed.
    let mut v = cy["values"].clone();
    v["name"] = json!("Cy Young");
    let cy_path = format!("/api/o/acme/m/employees/{}", cy["id"].as_str().unwrap());
    let (s, cy2) = as_user(
        &h,
        &asha,
        Method::PUT,
        &cy_path,
        Some(json!({ "values": v, "version": 1 })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{cy2}");
    assert_eq!(
        cy2["refs"]["team"],
        json!({ "id": ops_id, "title": "Ops", "deleted": true })
    );

    // The chart groups people by their team's title.
    let (_, summary) = get("/api/o/acme/summary?today=2026-12-12".into()).await;
    let chart = &summary["charts"][0];
    assert_eq!(chart["labels"], json!(["Sales", "Ops"]), "{chart}");
    assert_eq!(chart["series"][0]["data"], json!([2.0, 1.0]));

    // Removing unused files keeps every file a record holds, deleted records included.
    let (s, _) = as_user(
        &h,
        &asha,
        Method::DELETE,
        &format!("/api/o/acme/m/employees/{ann_id}"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let later = DateTime::from_millis(DateTime::now().timestamp_millis() + 60_000);
    // A file held for something other than a record stays until it is let go.
    let hold = async |ids: &[String]| files::hold(&h.records.db, "acme", "request:1", ids).await;
    hold(&[unused["id"].as_str().unwrap().to_owned()])
        .await
        .unwrap();
    assert_eq!(files::sweep(&h.records, later).await.unwrap(), 2);
    hold(&[]).await.unwrap();
    let removed = 2 + files::sweep(&h.records, later).await.unwrap();
    assert_eq!(removed, 3, "unused.png, big.png and globex's dot.png");
    for kept in [&logo, &pdf] {
        let (s, _, _) = download(&h, &file_path("acme", kept), Some(&asha)).await;
        assert_eq!(s, StatusCode::OK, "{kept}");
    }
    let (s, _, _) = download(&h, &file_path("acme", &unused), Some(&asha)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(files::sweep(&h.records, later).await.unwrap(), 0);
    let day_ago =
        DateTime::from_millis(DateTime::now().timestamp_millis() - files::ORPHAN_AFTER_MS);
    let (_, fresh) = up("acme", "", "fresh.png", PNG.to_vec(), me.clone()).await;
    assert_eq!(
        files::sweep(&h.records, day_ago).await.unwrap(),
        0,
        "new uploads wait a day"
    );
    let (s, _, _) = download(&h, &file_path("acme", &fresh), Some(&asha)).await;
    assert_eq!(s, StatusCode::OK);
    h.drop().await;
}

/// A file on a record of an owned module is as private as the record: its owner, the organization's owners and
/// admins, and platform admins download it; other members do not. Files on shared records stay open to members.
#[tokio::test]
async fn files_of_owned_records_reach_only_their_owner_and_admins() {
    let def = crate::testdata::OWNED.replace(
        r#"{ "key": "amount", "label": "Amount", "type": "currency", "currency": "INR" }"#,
        r#"{ "key": "amount", "label": "Amount", "type": "currency", "currency": "INR" },
          { "key": "receipt", "label": "Receipt", "type": "file" }"#,
    );
    let h = Harness::new(&def, true, false).await;
    h.send(org_event("acme", 1, "Acme")).await;
    for (email, role) in [
        ("asha@acme.com", "member"),
        ("ravi@acme.com", "member"),
        ("boss@acme.com", "admin"),
    ] {
        h.send(member_event("acme", email, role, &["employee"], 1))
            .await;
    }
    let (asha, ravi, boss, root) = (
        sso("asha@acme.com", false),
        sso("ravi@acme.com", false),
        sso("boss@acme.com", false),
        sso("root@dashapp.cloud", true),
    );
    let (s, receipt) = upload(&h, "acme", "", "doc.pdf", PDF, Some(&asha), true).await;
    assert_eq!(s, StatusCode::CREATED, "{receipt}");
    let path = file_path("acme", &receipt);
    // Not attached yet: any member of the organization may read it, as before.
    assert_eq!(download(&h, &path, Some(&ravi)).await.0, StatusCode::OK);
    let (s, claim) = add(
        &h,
        &asha,
        "claims",
        json!({ "title": "Taxi", "employee": "asha@acme.com", "receipt": receipt["id"] }),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{claim}");
    for (who, want) in [
        (&asha, StatusCode::OK),
        (&ravi, StatusCode::NOT_FOUND),
        (&boss, StatusCode::OK),
        (&root, StatusCode::OK),
    ] {
        assert_eq!(download(&h, &path, Some(who)).await.0, want);
    }
    // Deleting the claim keeps the file private.
    let (s, _) = as_user(
        &h,
        &asha,
        Method::DELETE,
        &format!("/api/o/acme/m/claims/{}", claim["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(
        download(&h, &path, Some(&ravi)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(download(&h, &path, Some(&asha)).await.0, StatusCode::OK);
    h.drop().await;
}
