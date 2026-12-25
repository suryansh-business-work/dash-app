//! What leaves the portal of a document, contract or policy: the page people read it on, the PDF with its signature
//! page, the file attached to it, and the link to a signed copy that can be emailed to anyone.

use crate::html;
use crate::mail::{Letter, org_name};
use crate::pdf::{self, Sheet, Signed};
use crate::routes::{
    editable, field_error, find, having, is_signed, refuse, save, viewer, wording,
};
use crate::rules::{self, Signatory, text};
use crate::signing::{self, REQUESTS, SIGN, Visit};
use crate::word;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::docx;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files::{self, BUCKET, FileMeta};
use portal_engine::http::AppState;
use portal_engine::links::{NewLink, PageCtx, PublicPage};
use portal_engine::mcp::schemars;
use portal_engine::pdf::{colour_jpeg, or_print};
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::time::Duration;

/// The kind of link that opens a signed copy.
pub const COPY: &str = "signed-copy";
const COPY_DAYS: u64 = 365;
const SIGNED_FILE: &str = "This is signed, so its file can no longer change";
pub const NOT_SIGNED: &str = "Only a signed record can be sent as a signed copy";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/legal/{module}/{id}/pdf", get(pdf_route))
        .route("/o/{org}/legal/{module}/{id}/word", get(word_route))
        .route("/o/{org}/legal/{module}/{id}/share", post(share_route))
        .route(
            "/o/{org}/legal/{module}/{id}/attachment",
            put(attachment_route),
        )
}

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/signing/{token}/pdf", get(public_pdf))
        .route("/signing/{token}/file", get(public_file))
}

pub fn page() -> PublicPage {
    PublicPage::new(COPY, show)
}

fn part(r: &RecordView, key: &str) -> String {
    text(&r.values, key).unwrap_or_default()
}

/// The file attached to a record: what is signed when the wording lives in a file.
pub fn attached(r: &RecordView) -> Option<&Value> {
    r.values.get("attachment").filter(|f| f.get("id").is_some())
}

/// The fingerprint of exactly what a person agrees to. A policy's is the one its acceptances keep.
pub fn fingerprint(module: &str, r: &RecordView) -> String {
    if module == "policies" {
        return rules::content_hash(wording(&r.values));
    }
    let file = attached(r).and_then(|f| f["id"].as_str()).unwrap_or("-");
    rules::content_hash(&format!(
        "{}\n{}\n{file}",
        part(r, "title"),
        wording(&r.values)
    ))
}

fn number(module: &str, r: &RecordView) -> String {
    part(
        r,
        match module {
            "documents" => "documentNo",
            "contracts" => "contractNo",
            _ => "policyNo",
        },
    )
}

fn facts(module: &str, r: &RecordView) -> Vec<(&'static str, String)> {
    let found = match module {
        "documents" => vec![("Type", part(r, "documentType"))],
        "contracts" => vec![
            ("With", part(r, "counterparty")),
            ("From", part(r, "startDate")),
            ("To", part(r, "endDate")),
        ],
        _ => vec![
            ("In force from", part(r, "effectiveDate")),
            ("Version", part(r, "revision")),
        ],
    };
    found.into_iter().filter(|f| !f.1.is_empty()).collect()
}

fn signatures(r: &RecordView) -> Vec<Value> {
    rules::signatories_of(&r.values)
        .iter()
        .map(|s| {
            json!({ "name": s.full_name, "designation": s.designation, "signedAt": s.signed_at })
        })
        .collect()
}

/// A record as the public page shows it: nothing internal (no owner, value, status or address).
pub fn paper(module: &str, r: &RecordView) -> Value {
    json!({
        "kind": module,
        "title": part(r, "title"),
        "number": number(module, r),
        "facts": facts(module, r),
        "content": wording(&r.values),
        "file": attached(r).map(|f| json!({ "name": f["name"], "size": f["size"] })),
        "fingerprint": fingerprint(module, r),
        "signatures": signatures(r),
        "signedAt": text(&r.values, "signedAt"),
    })
}

/// A stored file's bytes.
async fn bytes_of(
    records: &Records,
    org: &str,
    id: &str,
) -> ApiResult<Option<(FileMeta, Vec<u8>)>> {
    let Some(meta) = files::lookup(&records.db, org, &[id.to_owned()])
        .await?
        .remove(id)
    else {
        return Ok(None);
    };
    let mut parts = records
        .db
        .collection::<Document>(&format!("{BUCKET}.chunks"))
        .find(doc! { "files_id": id })
        .sort(doc! { "n": 1 })
        .await?;
    let mut bytes = Vec::new();
    while parts.advance().await? {
        let part = parts.deserialize_current()?;
        if let Ok(data) = part.get_binary_generic("data") {
            bytes.extend(data);
        }
    }
    Ok(Some((meta, bytes)))
}

// ---- The PDF ----

/// "2026-12-19T10:04:05.123Z" as a person reads it.
fn moment(at: &str) -> String {
    format!(
        "{} {} UTC",
        at.get(..10).unwrap_or(at),
        at.get(11..16).unwrap_or_default()
    )
}

async fn signed_rows(
    records: &Records,
    org: &str,
    module: &str,
    r: &RecordView,
) -> ApiResult<Vec<Signed>> {
    let list: Vec<Signatory> = rules::signatories_of(&r.values)
        .into_iter()
        .filter(|s| s.signed_at.is_some())
        .collect();
    let field = if module == "documents" {
        "document"
    } else {
        "contract"
    };
    let requests = having(records, org, REQUESTS, field, &r.id).await?;
    let mut out = Vec::new();
    for s in list {
        let request = requests.iter().find(|q| {
            part(q, "status") == "signed" && rules::same_email(&part(q, "signerEmail"), &s.email)
        });
        let image = match &s.signature {
            Some(id) => bytes_of(records, org, id).await?,
            None => None,
        };
        let image = image.and_then(|(_, b)| colour_jpeg(&b).map(|(w, h)| (b, w, h)));
        let how = match s.method.as_deref() {
            Some("draw") => "drawn",
            Some("type") => "typed",
            _ => "uploaded",
        };
        let mut lines = vec![
            s.full_name.clone(),
            s.designation.clone(),
            s.email.clone(),
            format!(
                "Signed {} (signature {how}, initials {})",
                moment(s.signed_at.as_deref().unwrap_or_default()),
                s.initials
            ),
        ];
        if let Some(q) = request {
            lines.push(format!(
                "Asked by email {}, opened {}",
                moment(&part(q, "sentAt")),
                moment(&part(q, "openedAt"))
            ));
            if let Some(ip) = text(&q.values, "ip") {
                lines.push(format!("From address {ip}"));
            }
        }
        lines.retain(|l| !l.is_empty());
        out.push(Signed { image, lines });
    }
    Ok(out)
}

/// A record as a paper: a draft says so on every page, a signed one ends with who signed.
async fn sheet_of(records: &Records, org: &str, module: &str, r: &RecordView) -> ApiResult<Sheet> {
    let policy = module == "policies";
    Ok(Sheet {
        organization: org_name(records, org).await?,
        title: part(r, "title"),
        number: number(module, r),
        facts: facts(module, r)
            .into_iter()
            .map(|(label, value)| format!("{label}: {value}"))
            .collect(),
        banner: match (policy, is_signed(r), part(r, "status").as_str()) {
            (true, _, "published") | (false, true, _) => String::new(),
            (true, ..) => "Draft, not published".into(),
            _ => "Draft, not signed".into(),
        },
        body: html::blocks(wording(&r.values)),
        signatures: if policy {
            Vec::new()
        } else {
            signed_rows(records, org, module, r).await?
        },
        proof: format!("SHA-256 of what was signed: {}", fingerprint(module, r)),
    })
}

/// The PDF of a record.
pub async fn pdf_of(
    records: &Records,
    org: &str,
    module: &str,
    r: &RecordView,
) -> ApiResult<(String, Vec<u8>)> {
    let sheet = sheet_of(records, org, module, r).await?;
    let bytes = or_print(pdf::render(&sheet), "text")?;
    Ok((format!("{}.pdf", sheet.number), bytes))
}

fn printable(module: &str) -> ApiResult<()> {
    if ["documents", "contracts", "policies"].contains(&module) {
        Ok(())
    } else {
        Err(ApiError::not_found(
            "This kind of record cannot be downloaded",
        ))
    }
}

async fn pdf_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    viewer(&state, &headers, &org).await?;
    printable(&module)?;
    let record = find(&state.records, &org, &module, &id).await?;
    let (name, bytes) = pdf_of(&state.records, &org, &module, &record).await?;
    Ok(files::made(&name, "application/pdf", bytes))
}

/// The same paper as a Word file, to go on working on it. It takes every script, but no pictures of signatures.
async fn word_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    viewer(&state, &headers, &org).await?;
    printable(&module)?;
    let record = find(&state.records, &org, &module, &id).await?;
    let sheet = sheet_of(&state.records, &org, &module, &record).await?;
    let name = format!("{}.docx", sheet.number);
    Ok(files::made(&name, docx::MIME, word::render(&sheet)))
}

// ---- Links to a signed copy ----

/// The record a public link opens, whichever kind it is.
async fn opened(records: &Records, v: &Visit) -> ApiResult<(String, RecordView)> {
    if v.kind == SIGN {
        let (_, module, target) = signing::asked(records, &v.org, &v.subject).await?;
        return Ok((module.to_owned(), target));
    }
    let module = v.data["module"].as_str().unwrap_or_default().to_owned();
    let gone = |_| ApiError::new(StatusCode::GONE, signing::LINK_OVER);
    printable(&module).map_err(gone)?;
    let record = find(records, &v.org, &module, &v.subject)
        .await
        .map_err(gone)?;
    Ok((module, record))
}

async fn show(ctx: PageCtx) -> ApiResult<Value> {
    let v = Visit {
        org: ctx.org,
        kind: COPY.into(),
        subject: ctx.link.subject,
        data: ctx.data,
    };
    let (module, record) = opened(&ctx.records, &v).await?;
    Ok(json!({ "paper": paper(&module, &record) }))
}

async fn public_pdf(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> ApiResult<Response> {
    let v = signing::visit(&state, &headers, &token).await?;
    let (module, record) = opened(&state.records, &v).await?;
    let (name, bytes) = pdf_of(&state.records, &v.org, &module, &record).await?;
    Ok(files::made(&name, "application/pdf", bytes))
}

async fn public_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> ApiResult<Response> {
    let v = signing::visit(&state, &headers, &token).await?;
    let (_, record) = opened(&state.records, &v).await?;
    let id = attached(&record)
        .and_then(|f| f["id"].as_str())
        .unwrap_or_default();
    let (meta, bytes) = bytes_of(&state.records, &v.org, id)
        .await?
        .ok_or_else(|| ApiError::not_found("No file is attached"))?;
    Ok(files::made(&meta.name, &meta.mime, bytes))
}

/// The largest PDF that goes along with an email: the mail service takes 7 MB in all.
const ATTACHED_MAX: usize = 5 * 1024 * 1024;

/// Where the mail service reads the PDF behind a link to a signed copy (`…/s/<token>`).
fn pdf_address(link: &str) -> Option<String> {
    let (portal, token) = link.rsplit_once("/s/")?;
    Some(format!("{portal}/api/signing/{token}/pdf"))
}

/// Emails each person the PDF of the signed copy and a link of their own to it. A PDF that cannot be made (a script it
/// does not print yet) or is too large is only linked.
pub async fn send(
    records: &Records,
    org: &str,
    by: &str,
    module: &str,
    record: &RecordView,
    people: &[(String, String)],
    message: &str,
) -> ApiResult<()> {
    let title = part(record, "title");
    let fits = match pdf_of(records, org, module, record).await {
        Ok((_, bytes)) => bytes.len() <= ATTACHED_MAX,
        Err(e) if e.status == StatusCode::UNPROCESSABLE_ENTITY => false,
        Err(e) => return Err(e),
    };
    for (email, name) in people {
        let link = records
            .links()
            .create(
                org,
                NewLink::new(COPY, &record.id, by)
                    .data(json!({ "module": module, "to": email }))
                    .expires_in(Duration::from_secs(COPY_DAYS * 86_400)),
            )
            .await?;
        let attachment = link.url.as_deref().filter(|_| fits).and_then(pdf_address);
        let there = if attachment.is_some() {
            "The PDF with the signatures is attached. You can also read it with the link below, which works for a year."
        } else {
            "Read it or download the PDF with the signatures below; the link works for a year."
        };
        Letter {
            kind: "copy",
            subject: format!("Signed copy: {title}"),
            name: name.clone(),
            lines: vec![format!("“{title}” has been signed by everyone. {there}")],
            quote: message.to_owned(),
            button: link.url.map(|url| ("Open the signed copy", url)),
            facts: vec![("Reference", number(module, record))],
            attachment,
        }
        .send(records, org, email, &[], by)
        .await?;
    }
    Ok(())
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct ShareInput {
    /// Up to 10 email addresses.
    to: Vec<String>,
    /// A few words for the email.
    message: String,
}

/// Emails a signed record to anyone: the other side, an accountant, an auditor.
pub async fn share(
    records: &Records,
    org: &str,
    by: &str,
    module: &str,
    id: &str,
    input: &ShareInput,
) -> ApiResult<Value> {
    if !["documents", "contracts"].contains(&module) {
        return Err(ApiError::not_found(NOT_SIGNED));
    }
    let record = find(records, org, module, id).await?;
    if !is_signed(&record) {
        return Err(refuse(NOT_SIGNED));
    }
    let mut people: Vec<(String, String)> = Vec::new();
    for raw in &input.to {
        let email = raw.trim().to_lowercase();
        if !rules::is_grievance_email(&email) {
            return Err(field_error("to", "Enter valid email addresses"));
        }
        if !people.iter().any(|p| p.0 == email) {
            people.push((email, String::new()));
        }
    }
    if people.is_empty() || people.len() > 10 {
        return Err(field_error("to", "Enter 1 to 10 email addresses"));
    }
    if input.message.chars().count() > rules::NOTE_MAX {
        return Err(field_error(
            "message",
            "Keep the message under 1000 characters",
        ));
    }
    send(records, org, by, module, &record, &people, &input.message).await?;
    Ok(json!({ "sent": people.len() }))
}

async fn share_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
    Json(input): Json<ShareInput>,
) -> ApiResult<Json<Value>> {
    let by = viewer(&state, &headers, &org).await?;
    Ok(Json(
        share(&state.records, &org, &by, &module, &id, &input).await?,
    ))
}

// ---- The attached file ----

#[derive(Deserialize)]
struct AttachmentInput {
    /// An uploaded file (`{ id }`), or null to take it off.
    attachment: Option<Value>,
    version: Option<i64>,
}

/// Attaches the file people sign, or takes it off, while nobody has signed or was asked to.
async fn attachment_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
    Json(input): Json<AttachmentInput>,
) -> ApiResult<Json<Value>> {
    let by = viewer(&state, &headers, &org).await?;
    if !["documents", "contracts"].contains(&module.as_str()) {
        return Err(ApiError::not_found("This kind of record takes no file"));
    }
    let records = &state.records;
    let current = find(records, &org, &module, &id).await?;
    editable(&current, SIGNED_FILE)?;
    let file = input.attachment.unwrap_or(Value::Null);
    let set = Map::from_iter([("attachment".to_owned(), file)]);
    let saved = save(records, &org, &module, &current, set, input.version, &by).await?;
    Ok(Json(saved.json()))
}
