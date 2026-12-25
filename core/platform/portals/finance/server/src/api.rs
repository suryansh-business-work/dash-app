//! The routes of invoices, payments, refunds, document settings and the change history (under /api, behind the
//! engine's write guard), and the pages customers open from a link. Any member may read and prepare drafts; what
//! leaves the organization or moves money needs an owner or admin.

use crate::billing;
use crate::documents::{self, DocSettings, Paper, Template, invoice_paper};
use crate::gst;
use crate::history::{self, HistoryQuery};
use crate::invoices::{self, InvoiceInput, PaidInput, desk};
use crate::notices::{self, STATEMENT};
use crate::payments::{self, LogQuery, RECEIPT, RefundRequest, RefundStep};
use crate::pdf;
use crate::routes::{manager, member, one, writer};
use crate::rules::today;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::{PageCtx, PublicPage};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/finance/doc-settings",
            get(doc_settings).put(put_doc_settings),
        )
        .route("/o/{org}/finance/doc-settings/preview", post(preview_doc))
        .route("/o/{org}/finance/invoices", post(create))
        .route("/o/{org}/finance/invoices/preview", post(preview))
        .route("/o/{org}/finance/invoices/{id}", get(detail).put(edit))
        .route("/o/{org}/finance/invoices/{id}/pdf", get(invoice_pdf))
        .route("/o/{org}/finance/invoices/{id}/issue", post(issue))
        .route("/o/{org}/finance/invoices/{id}/send", post(send))
        .route("/o/{org}/finance/invoices/{id}/remind", post(remind))
        .route("/o/{org}/finance/invoices/{id}/cancel", post(cancel))
        .route("/o/{org}/finance/invoices/{id}/copy", post(copy))
        .route("/o/{org}/finance/invoices/{id}/links", post(link))
        .route(
            "/o/{org}/finance/invoices/{id}/links/{link}",
            delete(unlink),
        )
        .route(
            "/o/{org}/finance/invoices/{id}/payments",
            get(candidates).post(record_payment),
        )
        .route(
            "/o/{org}/finance/invoices/{id}/matches",
            post(match_payment),
        )
        .route(
            "/o/{org}/finance/invoices/{id}/matches/{payment}",
            delete(unmatch),
        )
        .route("/o/{org}/finance/payments/summary", get(summary))
        .route("/o/{org}/finance/payments/pdf", get(log_pdf))
        .route("/o/{org}/finance/payments/{id}", get(payment))
        .route(
            "/o/{org}/finance/payments/{id}/receipt",
            get(receipt_pdf).post(send_receipt),
        )
        .route("/o/{org}/finance/payments/{id}/refund", post(refund))
        .route("/o/{org}/finance/refunds/{id}/step", post(refund_step))
        .route("/o/{org}/finance/trace", get(trace))
        .route("/o/{org}/finance/history", get(change_history))
        .route(
            "/o/{org}/finance/statements/{module}/{id}",
            get(statement_pdf),
        )
}

type Org = Path<String>;
type OrgId = Path<(String, String)>;

fn record(r: &RecordView) -> Json<Value> {
    Json(json!({ "record": r }))
}

// ---- Document settings ----

async fn doc_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    settings_answer(&state.records, &org).await.map(Json)
}

/// The document settings with what the pages need around them: the tax rates to choose from, the kinds of document
/// with their first headings, and the name the documents carry.
pub async fn settings_answer(records: &Records, org: &str) -> ApiResult<Value> {
    let desk = desk(records, org).await?;
    let version = documents::load(records, org).await?.1;
    let kinds: Vec<Value> = documents::KINDS
        .iter()
        .map(|(id, label, _)| {
            let empty = DocSettings::default().template(id, &desk.tax);
            json!({ "id": id, "label": label, "heading": empty.heading })
        })
        .collect();
    Ok(json!({
        "settings": desk.docs, "version": version, "kinds": kinds, "rates": desk.docs.rates(&desk.tax),
        "business": desk.business(), "taxLabel": desk.tax.label(),
        "gstStates": gst::choices(&desk.tax),
        "nextNumber": format!("{}{:0w$}", desk.docs.series(&today()).1, 1, w = desk.docs.number_digits),
    }))
}

#[derive(Deserialize)]
struct SaveSettings {
    settings: DocSettings,
    version: i64,
}

async fn put_doc_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Json(body): Json<SaveSettings>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    let records = &state.records;
    let before = documents::load(records, &org).await?.0;
    documents::save(records, &org, body.settings, body.version, &by).await?;
    let after = documents::load(records, &org).await?.0;
    let changes = differences(&before, &after);
    if !changes.is_empty() {
        history::note(records, &org, &by, changes).await?;
    }
    settings_answer(records, &org).await.map(Json)
}

/// The settings that differ, for the change history. Lists and templates only say that they changed.
fn differences(before: &DocSettings, after: &DocSettings) -> Vec<Value> {
    let (a, b) = (json!(before), json!(after));
    let label = |key: &str| {
        let mut out = String::new();
        for c in key.chars() {
            if c.is_uppercase() {
                out.push(' ');
            }
            out.push(c.to_ascii_lowercase());
        }
        out[..1].to_uppercase() + &out[1..]
    };
    b.as_object()
        .into_iter()
        .flatten()
        .filter(|(k, v)| a.get(k.as_str()) != Some(*v))
        .map(|(k, v)| {
            if v.is_array() || v.is_object() {
                json!({ "label": label(k), "hidden": true })
            } else {
                json!({ "label": label(k), "from": a.get(k.as_str()), "to": v })
            }
        })
        .collect()
}

#[derive(Deserialize)]
struct PreviewDoc {
    kind: String,
    settings: DocSettings,
}

/// What a document looks like with settings that are not saved yet.
async fn preview_doc(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Json(p): Json<PreviewDoc>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let mut desk = desk(&state.records, &org).await?;
    desk.docs = p.settings;
    let day = today();
    let to = documents::Party {
        name: "Sample customer".into(),
        address: "12 Sample Street".into(),
        ..documents::Party::default()
    };
    let paper = if p.kind == "invoice" {
        let Template { terms, .. } = desk.docs.template("invoice", &desk.tax);
        let rates = desk.docs.rates(&desk.tax);
        let input = [
            billing::LineInput {
                description: "Consulting".into(),
                unit: "hour".into(),
                quantity: 2.0,
                unit_price: 500.0,
                tax: rates.first().map(|r| r.id.clone()).unwrap_or_default(),
                ..billing::LineInput::default()
            },
            billing::LineInput {
                description: "Report".into(),
                quantity: 1.0,
                unit_price: 250.5,
                discount_pct: 10.0,
                ..billing::LineInput::default()
            },
        ];
        let lines = billing::price(&input, &rates, &[]).map_err(ApiError::invalid)?;
        let t = billing::totals(&lines, desk.docs.tax_inclusive, desk.docs.round_total)
            .map_err(ApiError::invalid)?;
        let i = desk.issuer("invoice");
        let number = format!(
            "{}{:0w$}",
            desk.docs.series(&day).1,
            1,
            w = desk.docs.number_digits.min(12)
        );
        Paper {
            heading: i.heading,
            number,
            status: "sent".into(),
            due_date: portal_engine::calendar::add_days(&day, desk.docs.payment_terms_days),
            issue_date: day,
            currency: i.currency,
            from: i.party,
            to,
            lines,
            inclusive: desk.docs.tax_inclusive,
            subtotal: t.subtotal,
            discount: t.discount,
            taxes: t.taxes,
            round_off: t.round_off,
            total: t.total,
            balance: t.total,
            pay_instructions: i.pay_instructions,
            terms,
            footer: i.footer,
            ..Paper::default()
        }
    } else if documents::KINDS.iter().any(|(k, _, _)| *k == p.kind) {
        let sum = documents::Sum {
            number: "PAY-0001",
            day: &day,
            what: "Sample payment",
            amount: 1500.0,
        };
        documents::sum_paper(&desk, &p.kind, to, &sum)
    } else {
        return Err(ApiError::bad_request("Not a kind of document."));
    };
    Ok(Json(json!({ "paper": paper })))
}

// ---- Invoices ----

async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Json(input): Json<InvoiceInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = writer(&state, &headers, &org).await?;
    let r = invoices::create(&state.records, &org, &by, &input).await?;
    Ok((StatusCode::CREATED, record(&r)))
}

/// What the lines of an invoice being typed come to.
async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Json(mut input): Json<InvoiceInput>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    if input.customer.trim().is_empty() {
        input.customer = "—".into();
    }
    let desk = desk(&state.records, &org).await?;
    let values = invoices::draft_values(&input, &desk, &[]).map_err(ApiError::invalid)?;
    Ok(Json(json!({
        "lines": billing::lines_of(values.get("items")), "taxes": billing::taxes_of(values.get("taxBreakdown")),
        "subtotal": values["subtotal"], "discount": values["discount"], "tax": values["tax"],
        "roundOff": values["roundOff"], "total": values["amount"],
    })))
}

#[derive(Deserialize)]
struct Edit {
    version: i64,
    invoice: InvoiceInput,
}

async fn edit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
    Json(e): Json<Edit>,
) -> ApiResult<Json<Value>> {
    let by = writer(&state, &headers, &org).await?;
    let r = invoices::edit(&state.records, &org, &by, &id, e.version, &e.invoice).await?;
    Ok(record(&r))
}

async fn detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    invoices::detail(&state.records, &org, &id).await.map(Json)
}

async fn invoice_pdf(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Response> {
    member(&state, &headers, &org).await?;
    let paper = invoices::paper_of(&state.records, &org, &id).await?;
    let name = if paper.number.is_empty() {
        "draft-invoice"
    } else {
        &paper.number
    };
    Ok(pdf::download(name, pdf::paper(&paper)?))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Issue {
    issue_date: String,
    /// Email it to the customer at once.
    send: bool,
    message: String,
}

async fn issue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
    Json(i): Json<Issue>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    let records = &state.records;
    if i.send
        && crate::rules::text(
            &one(records, &org, "invoices", &id).await?.values,
            "customerEmail",
        )
        .is_none()
    {
        return Err(crate::routes::one_error(
            "send",
            "Add the customer's email address to send it.",
        ));
    }
    let mut r = invoices::issue(records, &org, &by, &id, &i.issue_date).await?;
    if i.send {
        r = invoices::send(records, &org, &by, &id, "", &i.message).await?;
    }
    Ok(record(&r))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Send {
    to: String,
    message: String,
}

async fn send(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
    Json(s): Json<Send>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    let r = invoices::send(&state.records, &org, &by, &id, &s.to, &s.message).await?;
    Ok(record(&r))
}

async fn remind(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    Ok(record(
        &invoices::remind(&state.records, &org, &by, &id).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Reason {
    reason: String,
}

async fn cancel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
    Json(c): Json<Reason>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    Ok(record(
        &invoices::cancel(&state.records, &org, &by, &id, &c.reason).await?,
    ))
}

async fn copy(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = writer(&state, &headers, &org).await?;
    let r = invoices::duplicate(&state.records, &org, &by, &id).await?;
    Ok((StatusCode::CREATED, record(&r)))
}

async fn link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = manager(&state, &headers, &org).await?;
    let r = one(&state.records, &org, "invoices", &id).await?;
    let l = invoices::new_link(&state.records, &org, &by, &r).await?;
    Ok((StatusCode::CREATED, Json(json!({ "link": l }))))
}

async fn unlink(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, link)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    let links = state.records.links();
    let of = links.list(&org, Some(invoices::PAGE), Some(&id)).await?;
    if !of.iter().any(|l| l.id == link) {
        return Err(ApiError::not_found("This link does not exist."));
    }
    Ok(Json(json!({ "link": links.revoke(&org, &link).await? })))
}

async fn candidates(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let list = invoices::candidates(&state.records, &org, &id).await?;
    Ok(Json(json!({ "payments": list })))
}

async fn record_payment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
    Json(p): Json<PaidInput>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    let (invoice, payment) = invoices::record_payment(&state.records, &org, &by, &id, &p).await?;
    Ok(Json(json!({ "record": invoice, "payment": payment })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct MatchBody {
    payment: String,
    amount: f64,
}

async fn match_payment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
    Json(m): Json<MatchBody>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    let r = invoices::match_payment(&state.records, &org, &by, &id, &m.payment, m.amount).await?;
    Ok(record(&r))
}

async fn unmatch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, payment)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    Ok(record(
        &invoices::unmatch(&state.records, &org, &by, &id, &payment).await?,
    ))
}

// ---- Payments and refunds ----

async fn summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Query(q): Query<LogQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    payments::summary(&state.records, &org, &q).await.map(Json)
}

async fn log_pdf(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Query(q): Query<LogQuery>,
) -> ApiResult<Response> {
    member(&state, &headers, &org).await?;
    let bytes = payments::log_pdf(&state.records, &org, &q).await?;
    Ok(pdf::download(&format!("payments-{}", today()), bytes))
}

async fn payment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    payments::detail(&state.records, &org, &id).await.map(Json)
}

async fn receipt_pdf(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Response> {
    member(&state, &headers, &org).await?;
    let desk = desk(&state.records, &org).await?;
    let paper = payments::receipt(&state.records, &org, &desk, &id).await?;
    Ok(pdf::download(
        &format!("receipt-{}", paper.number),
        pdf::paper(&paper)?,
    ))
}

async fn send_receipt(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    let r = one(&state.records, &org, "payments", &id).await?;
    let sent = payments::send_receipt(&state.records, &org, &by, &r).await?;
    if !sent {
        return Err(crate::routes::refuse(
            "This payment has no customer email, or a receipt went out a moment ago.",
        ));
    }
    Ok(Json(json!({ "sent": true })))
}

async fn refund(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
    Json(r): Json<RefundRequest>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    let (payment, refund) = payments::refund(&state.records, &org, &by, &id, &r).await?;
    Ok(Json(json!({ "payment": payment, "refund": refund })))
}

async fn refund_step(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgId,
    Json(s): Json<RefundStep>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    Ok(record(
        &payments::refund_step(&state.records, &org, &by, &id, &s).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Words {
    q: String,
}

async fn trace(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Query(w): Query<Words>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    payments::trace(&state.records, &org, &w.q).await.map(Json)
}

async fn change_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Query(q): Query<HistoryQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    history::list(&state.records, &org, &q).await.map(Json)
}

async fn statement_pdf(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    member(&state, &headers, &org).await?;
    let desk = desk(&state.records, &org).await?;
    let subject = format!("{module}:{id}");
    let paper = notices::statement(&state.records, &org, &desk, &subject).await?;
    Ok(pdf::download(
        &format!("statement-{}", paper.number),
        pdf::paper(&paper)?,
    ))
}

// ---- Pages without sign-in ----

/// The document, its PDF (none when it has letters a PDF cannot show) and the organization's logo.
async fn shown(ctx: &PageCtx, paper: Paper) -> ApiResult<Value> {
    let logo = tenancy::logo(&ctx.records.db, &ctx.org)
        .await?
        .map(|(mime, bytes)| format!("data:{mime};base64,{}", STANDARD.encode(bytes)));
    let file = pdf::paper(&paper).ok().map(|b| STANDARD.encode(b));
    Ok(json!({ "paper": paper, "pdf": file, "logo": logo }))
}

pub fn pages() -> Vec<PublicPage> {
    vec![
        PublicPage::new(invoices::PAGE, |ctx: PageCtx| async move {
            let r = one(&ctx.records, &ctx.org, "invoices", &ctx.link.subject).await?;
            let desk = desk(&ctx.records, &ctx.org).await?;
            shown(&ctx, invoice_paper(&r, &desk)).await
        }),
        PublicPage::new(RECEIPT, |ctx: PageCtx| async move {
            let desk = desk(&ctx.records, &ctx.org).await?;
            let paper = payments::receipt(&ctx.records, &ctx.org, &desk, &ctx.link.subject).await?;
            shown(&ctx, paper).await
        }),
        PublicPage::new(STATEMENT, |ctx: PageCtx| async move {
            let desk = desk(&ctx.records, &ctx.org).await?;
            let paper =
                notices::statement(&ctx.records, &ctx.org, &desk, &ctx.link.subject).await?;
            shown(&ctx, paper).await
        }),
    ]
}
