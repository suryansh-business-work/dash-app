//! The partner's own side, `/partner`, for somebody signed in with their DashApp account. [`me`] stands before every
//! route: the partner must be active, name this person, and its organization must let partners in. Everybody else gets
//! the same 404, also owners and admins: they work in the Admin portal. Every read filters by organization and partner.

use super::cases::{self, Ask, MODULE, Reply, get, shown};
use super::hear::VIDEOS;
use super::uploads::{self, Piece};
use super::{ACCOUNTS, Form, READING, form_of, gigs, money, rows, text, withdraw as ask_money};
use super::{bookings, phones};
use crate::store::{Values, field_error, live};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get as reads, post};
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::catalog::catalog;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::mcp_access::plain_user;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How many requests of a kind may wait at once.
const WAITING: usize = 20;
/// Withdrawals one person may ask for in a minute.
const ASKS: Limit = Limit::per_minute(20, 20);
/// Codes one person may ask for in a minute.
const CODES: Limit = Limit::per_minute(3, 3);

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/partner", reads(home))
        .route("/partner/{org}/{partner}", reads(dashboard))
        .route("/partner/{org}/{partner}/cases", reads(list).post(ask))
        .route(
            "/partner/{org}/{partner}/cases/{id}",
            reads(read).post(reply),
        )
        .route(
            "/partner/{org}/{partner}/cases/{id}/withdraw",
            post(withdraw),
        )
        .route(
            "/partner/{org}/{partner}/cases/{id}/files/{file}",
            reads(download),
        )
        .route("/partner/{org}/{partner}/files", post(add_file))
        .route(
            "/partner/{org}/{partner}/phone",
            reads(phone).post(prove_phone),
        )
        .route("/partner/{org}/{partner}/reading", reads(reading))
        .route("/partner/{org}/{partner}/money", reads(wallet))
        .route("/partner/{org}/{partner}/withdrawals", post(ask_withdrawal))
        .route("/partner/{org}/{partner}/statement", reads(statement))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    org_id: String,
    partner: String,
    name: String,
    kinds: Vec<String>,
    emails: Vec<String>,
}

/// The partner somebody acts for.
#[derive(Debug, Clone)]
pub struct Partner {
    pub org: String,
    pub id: String,
    pub name: String,
    pub kinds: Vec<String>,
    /// Everyone who works for it.
    pub emails: Vec<String>,
    /// Who asks.
    pub email: String,
    form: Form,
}

pub(super) fn nothing() -> ApiError {
    ApiError::not_found("There is no page at this address.")
}

/// The signed-in person's partner `id` of `org`.
pub(super) async fn me(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    id: &str,
) -> ApiResult<Partner> {
    let email = state.user(headers)?.email;
    let records = &state.records;
    let mine = doc! { "orgId": org, "partner": id, "active": true, "emails": &email };
    let accounts = records.db.collection::<Account>(ACCOUNTS);
    let a = accounts.find_one(mine).await?.ok_or_else(nothing)?;
    let form = form_of(records, org).await?;
    if !form.area {
        return Err(nothing());
    }
    Ok(Partner {
        org: a.org_id,
        id: a.partner,
        name: a.name,
        kinds: a.kinds,
        emails: a.emails,
        email,
        form,
    })
}

/// Every partner the person works for, in any organization, and the organizations they are a member of.
async fn home(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let user = state.user(&headers)?;
    let records = &state.records;
    let mine = doc! { "active": true, "emails": &user.email };
    let all: Vec<Account> = rows(records, ACCOUNTS, mine, doc! { "name": 1 }).await?;
    let mut out = Vec::new();
    for a in all {
        if form_of(records, &a.org_id).await.is_ok_and(|f| f.area) {
            let name = tenancy::org_name(&records.db, &a.org_id).await?;
            out.push(
                json!({ "org": a.org_id, "orgName": name, "partner": a.partner, "name": a.name }),
            );
        }
    }
    // Whoever is a member somewhere too goes there from the same switch. A platform admin would see every organization.
    let plain = plain_user(&state.auth, &user.email, &user.name);
    let here = &records.def.id;
    let member = tenancy::orgs_for(&records.db, &plain, here, &catalog().ids()).await?;
    let member: Vec<Value> = member
        .iter()
        .map(|o| json!({ "slug": o.slug, "name": o.name }))
        .collect();
    Ok(Json(
        json!({ "email": user.email, "partners": out, "member": member }),
    ))
}

/// The partner's requests, newest first.
async fn cases_of(records: &Records, me: &Partner) -> ApiResult<Vec<RecordView>> {
    let of = Values::from_iter([("partner".to_owned(), json!(me.id))]);
    let mut all = records.all(&me.org, MODULE, &of).await?;
    all.reverse();
    Ok(all)
}

/// One of the partner's requests.
async fn case_of(records: &Records, me: &Partner, id: &str) -> ApiResult<RecordView> {
    let case = live(records, &me.org, MODULE, id).await;
    case.ok()
        .filter(|c| get(c, "partner") == me.id)
        .ok_or_else(|| ApiError::not_found("This request does not exist."))
}

fn kind_is(kind: &'static str) -> impl Fn(&&RecordView) -> bool {
    move |r| get(r, "kind") == kind
}

async fn dashboard(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    let records = &state.records;
    let all = cases_of(records, &me).await?;
    let oldest: Vec<RecordView> = all
        .iter()
        .rev()
        .filter(kind_is("document"))
        .cloned()
        .collect();
    let money = money::wallet(records, &me).await?;
    let count = |states: &[&str]| {
        all.iter()
            .filter(|r| states.contains(&get(r, "status")))
            .count()
    };
    let brand = records.brand(&org).await?;
    Ok(Json(json!({
        "org": tenancy::org_name(&records.db, &org).await?, "logo": brand.as_ref().and_then(|b| b.picture("logo")),
        "name": me.name, "email": me.email, "word": me.form.word, "kinds": me.kinds, "services": me.form.kinds,
        "papers": cases::papers(&me.form.papers, &oldest), "maxMb": uploads::MAX_MB, "maxFiles": uploads::MAX_FILES,
        "open": count(&["open", "in-review"]), "waiting": count(&["waiting"]),
        "money": { "currency": money["currency"], "paid": money["paid"], "coming": money["coming"], "waiting": money["waiting"] },
        "trend": money["trend"], "gigs": gigs::setup(records, &org).await?.is_some(), "videos": videos(records, &org).await?,
        "bookings": bookings::figures(records, &me).await?, "phone": phones::shown(records, &org, &me.email).await?,
        "recent": all.iter().take(5).map(shown).collect::<Vec<_>>(),
    })))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Which {
    kind: String,
}

async fn list(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<Which>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    let all = cases_of(&state.records, &me).await?;
    let wanted =
        |r: &&RecordView| q.kind.is_empty() || q.kind.split(',').any(|k| k == get(r, "kind"));
    let items: Vec<Value> = all.iter().filter(wanted).map(shown).collect();
    Ok(Json(json!({ "items": items })))
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct New {
    /// support, service or document.
    kind: String,
    title: String,
    text: String,
    /// The document's key, or the kind of partner they want to be too.
    about: String,
    files: Vec<String>,
}

async fn ask(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(b): Json<New>,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    let records = &state.records;
    let files = uploads::own(records, &org, &me.email, &b.files).await?;
    let words = |need| text("text", &b.text, 4000, need);
    let (kind, title, message) = match b.kind.as_str() {
        "support" => {
            let title = text("title", &b.title, 160, Some("Say what it is about."))?;
            ("support", title, words(Some("Write a message."))?)
        }
        "service" => {
            let wanted = me.form.kinds.iter().find(|k| k.value == b.about);
            let wanted = wanted.ok_or_else(|| field_error("about", "Choose one from the list."))?;
            if me.kinds.contains(&wanted.value) {
                return Err(field_error("about", "You have this already."));
            }
            ("service", wanted.label.clone(), words(None)?)
        }
        "document" => {
            let paper = me.form.papers.iter().find(|p| p.key == b.about);
            let paper = paper.ok_or_else(|| field_error("about", "Choose a document."))?;
            if files.is_empty() {
                return Err(field_error("files", "Add the document."));
            }
            ("document", paper.label.clone(), words(None)?)
        }
        _ => return Err(field_error("kind", "Choose support, service or document.")),
    };
    let all = cases_of(records, &me).await?;
    let waits = |r: &&RecordView| ["open", "in-review", "waiting"].contains(&get(r, "status"));
    let same: Vec<&RecordView> = all.iter().filter(kind_is(kind)).filter(waits).collect();
    let about = b.about;
    if kind != "support" && same.iter().any(|r| get(r, "about") == about) {
        return Err(field_error("about", "This waits for an answer already."));
    }
    if same.len() >= WAITING {
        return Err(field_error(
            "title",
            "Many requests wait already. Wait for an answer first.",
        ));
    }
    let mut more = Values::from_iter([("company".to_owned(), json!(me.name))]);
    if let Some((number, at)) = phones::proven(records, &org, &me.email).await? {
        more.insert("phone".into(), json!(number));
        more.insert("phoneConfirmedAt".into(), json!(at));
    }
    let case = Ask {
        kind,
        title,
        email: me.email,
        partner: me.id,
        about,
        more,
        files,
        message,
    };
    Ok(Json(shown(&cases::open(records, &org, case).await?)))
}

type At = Path<(String, String, String)>;

async fn read(
    State(state): State<AppState>,
    Path((org, id, case)): At,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    Ok(Json(shown(&case_of(&state.records, &me, &case).await?)))
}

async fn reply(
    State(state): State<AppState>,
    Path((org, id, case)): At,
    headers: HeaderMap,
    Json(b): Json<Reply>,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    let case = case_of(&state.records, &me, &case).await?;
    let saved = cases::reply(&state.records, &org, &case, &me.email, &b).await?;
    Ok(Json(shown(&saved)))
}

async fn withdraw(
    State(state): State<AppState>,
    Path((org, id, case)): At,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    let case = case_of(&state.records, &me, &case).await?;
    let saved = cases::withdraw(&state.records, &org, &case, &me.email).await?;
    Ok(Json(shown(&saved)))
}

/// A file of one of the partner's requests.
async fn download(
    State(state): State<AppState>,
    Path((org, id, case, file)): Path<(String, String, String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let me = me(&state, &headers, &org, &id).await?;
    let case = case_of(&state.records, &me, &case).await?;
    let held = case.values.get("files").and_then(Value::as_array);
    let held = held.is_some_and(|all| all.iter().any(|f| f["id"] == file.as_str()));
    let missing = || ApiError::not_found("This file does not exist.");
    if !held {
        return Err(missing());
    }
    let found = files::bytes(&state.records.db, &org, &file).await?;
    let (meta, bytes) = found.ok_or_else(missing)?;
    Ok(files::made(&meta.name, &meta.mime, bytes))
}

async fn add_file(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    Query(piece): Query<Piece>,
    headers: HeaderMap,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    let done = uploads::take(&state.records, &org, &me.email, &piece, bytes).await?;
    Ok(Json(done))
}

/// How the person's own phone number stands.
async fn phone(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    let own = phones::shown(&state.records, &me.org, &me.email).await?;
    Ok(Json(own))
}

async fn prove_phone(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(b): Json<phones::Input>,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    let who = format!("{}|{}", me.org, me.email);
    state.limiter.check("partner-phone", None, &who, CODES)?;
    let ip = client_ip(&headers);
    let done = phones::ask(&state.records, &me.org, &me.email, &b.phone, ip.as_deref());
    Ok(Json(done.await?))
}

#[derive(Serialize, Deserialize)]
struct Text {
    kind: String,
    title: String,
    text: String,
    topic: String,
    since: String,
    order: f64,
}

/// The learning videos on the organization's help page, when it shows them.
async fn videos(records: &Records, org: &str) -> ApiResult<Option<String>> {
    let on = doc! { "orgId": org, "kind": VIDEOS, "shown": true };
    let on = super::coll(records, READING).find_one(on).await?.is_some();
    Ok(on.then(|| format!("{}/help/{org}?tab=learnings", portal_url("support"))))
}

/// The organization's published policies, and the answers it shows everyone.
async fn reading(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    let shown = doc! { "orgId": &me.org, "shown": true, "kind": { "$ne": VIDEOS } };
    let all: Vec<Text> = rows(
        &state.records,
        READING,
        shown,
        doc! { "order": 1, "title": 1 },
    )
    .await?;
    let (policies, faqs): (Vec<Text>, Vec<Text>) =
        all.into_iter().partition(|t| t.kind == "policy");
    Ok(Json(json!({ "policies": policies, "faqs": faqs })))
}

async fn wallet(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    let mut out = money::wallet(&state.records, &me).await?;
    let own = ask_money::shown(&state.records, &me).await?;
    for key in ["wallet", "requests"] {
        out[key] = own[key].clone();
    }
    Ok(Json(out))
}

async fn ask_withdrawal(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(b): Json<ask_money::Input>,
) -> ApiResult<Json<Value>> {
    let me = me(&state, &headers, &org, &id).await?;
    let who = format!("{}|{}", me.org, me.email);
    state
        .limiter
        .check("partner-withdrawal", None, &who, ASKS)?;
    Ok(Json(ask_money::ask(&state.records, &me, &b).await?))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Period {
    from: String,
    to: String,
}

async fn statement(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<Period>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let me = me(&state, &headers, &org, &id).await?;
    money::statement(&state.records, &me, &q.from, &q.to).await
}
