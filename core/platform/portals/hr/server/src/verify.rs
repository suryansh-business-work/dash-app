//! Is an employee's email address really theirs? HR sends a six-digit code to the address; the person reads it back
//! and HR enters it. The code is kept hashed, works for fifteen minutes and for five tries, and never appears in an
//! answer. An address counts as checked only while it is the one that was checked (`_email_checks`).

use crate::mails::{self, Draft, paragraphs};
use crate::routes::desk_user;
use crate::rules::input::Check;
use crate::rules::now;
use crate::store::{self, Entry, conflict, opt, s};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use mongodb::bson::{DateTime, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal::token;
use portal_engine::tenancy::org_name;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const STORE: &str = "_email_checks";
const CODE_MINUTES: i64 = 15;
const TRIES: i64 = 5;
const CODES_AN_HOUR: usize = 5;

/// The two addresses someone has: the field of the employee record, and what people call it.
const WHICH: [(&str, &str, &str); 2] = [
    ("work", "email", "work email"),
    ("personal", "personalEmail", "personal email"),
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct EmailCheck {
    /// `<employee id>.<which>`
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    employee: String,
    /// The address the code went to.
    address: String,
    hash: String,
    /// Milliseconds.
    until: i64,
    tries: i64,
    /// When codes were sent in the last hour, in milliseconds.
    codes: Vec<i64>,
    verified: String,
    verified_at: String,
}

fn checks(records: &Records) -> Collection<EmailCheck> {
    records.db.collection(STORE)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "employee": 1 })
        .build();
    checks(records).create_index(index).await.map(|_| ())
}

fn ms() -> i64 {
    DateTime::now().timestamp_millis()
}

/// Which address is meant, and what the record has there now.
fn address<'a>(emp: &'a RecordView, which: &str) -> ApiResult<(&'static str, &'a str)> {
    let found = WHICH.iter().find(|(id, ..)| *id == which);
    let (_, field, label) = found.ok_or_else(|| ApiError::not_found("No such email address."))?;
    let at = opt(&emp.values, field)
        .ok_or_else(|| conflict(format!("There is no {label} on this record")))?;
    Ok((label, at))
}

async fn of(records: &Records, org: &str, emp: &RecordView, which: &str) -> ApiResult<EmailCheck> {
    let id = format!("{}.{which}", emp.id);
    let found = checks(records)
        .find_one(doc! { "_id": &id, "orgId": org })
        .await?;
    Ok(found.unwrap_or_else(|| EmailCheck {
        id,
        org_id: org.to_owned(),
        employee: emp.id.clone(),
        ..EmailCheck::default()
    }))
}

/// Both addresses with whether they are checked, for the profile.
pub async fn state(records: &Records, org: &str, emp: &RecordView) -> ApiResult<Value> {
    let mut out = Map::new();
    for (which, field, _) in WHICH {
        let at = s(&emp.values, field);
        let c = of(records, org, emp, which).await?;
        let checked = !at.is_empty() && c.verified.eq_ignore_ascii_case(at);
        let waiting = !checked && c.until > ms() && c.tries < TRIES && c.address == at;
        out.insert(
            which.into(),
            json!({ "address": at, "verified": checked, "verifiedAt": checked.then_some(c.verified_at), "waiting": waiting }),
        );
    }
    Ok(Value::Object(out))
}

/// Six digits from a random token.
fn new_code() -> String {
    let n = u64::from_str_radix(&token_hash(&token(24))[..12], 16).unwrap_or(0);
    format!("{:06}", n % 1_000_000)
}

/// Sends a new code; the one before stops working.
pub async fn send_code(
    records: &Records,
    org: &str,
    actor: &Actor,
    emp: &RecordView,
    which: &str,
) -> ApiResult<Value> {
    let (label, to) = address(emp, which)?;
    let mut c = of(records, org, emp, which).await?;
    let hour_ago = ms() - 3_600_000;
    c.codes.retain(|at| *at > hour_ago);
    if c.codes.len() >= CODES_AN_HOUR {
        return Err(ApiError::new(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "Five codes were sent in the last hour. Try again later.",
        ));
    }
    let code = new_code();
    c.codes.push(ms());
    c.address = to.to_owned();
    c.hash = token_hash(&format!("{}:{code}", c.id));
    c.until = ms() + CODE_MINUTES * 60_000;
    c.tries = 0;
    let find = doc! { "_id": &c.id, "orgId": org };
    checks(records).replace_one(find, &c).upsert(true).await?;
    let name = s(&emp.values, "name");
    let organization = org_name(&records.db, org).await?;
    let text = format!(
        "Hello {name},\n\n{organization} wants to be sure that this {label} is yours. Your code is {code}. Tell it to your HR team; it works for {CODE_MINUTES} minutes.\n\nIf you do not know {organization}, you can ignore this email."
    );
    let draft = Draft {
        kind: "code",
        category: "authentication",
        subject: "Your code to confirm this email address",
        body: paragraphs(&text),
        keep: "",
        about: which,
        file: None,
    };
    mails::queue(records, org, actor, (emp, to), draft).await?;
    state(records, org, emp).await
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct CodeInput {
    pub code: String,
}

/// Checks the code that the person read back.
pub async fn check_code(
    records: &Records,
    org: &str,
    actor: &Actor,
    (emp, which): (&RecordView, &str),
    code: &str,
) -> ApiResult<Value> {
    let (label, at) = address(emp, which)?;
    let wrong = |message: &str| {
        let mut c = Check::default();
        c.fail("code", message);
        c.done()
    };
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        wrong("The code has six digits")?;
    }
    // Every try is counted before the code is compared, so that many at once do not get more than five.
    let id = format!("{}.{which}", emp.id);
    let open = doc! { "_id": &id, "orgId": org, "address": at, "until": { "$gt": ms() }, "tries": { "$lt": TRIES } };
    let tried = checks(records)
        .find_one_and_update(open, doc! { "$inc": { "tries": 1 } })
        .await?;
    let Some(c) = tried else {
        wrong("This code no longer works. Send a new one")?;
        return state(records, org, emp).await;
    };
    if c.hash != token_hash(&format!("{id}:{code}")) {
        wrong("This is not the code we sent")?;
    }
    let done = doc! { "$set": { "verified": at, "verifiedAt": now(), "until": 0_i64, "hash": "" } };
    checks(records)
        .update_one(doc! { "_id": &id, "orgId": org, "hash": &c.hash }, done)
        .await?;
    let entry = Entry {
        kind: "email-verified",
        summary: &format!("The {label} was confirmed"),
        effective: None,
        reason: None,
        note: None,
    };
    entry.write(records, org, &emp.id, &[], actor).await?;
    state(records, org, emp).await
}

pub async fn send(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id, which)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let emp = store::employee(&st.records, &org, &id).await?;
    send_code(&st.records, &org, &actor, &emp, &which)
        .await
        .map(Json)
}

pub async fn confirm(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id, which)): Path<(String, String, String)>,
    Json(input): Json<CodeInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let emp = store::employee(&st.records, &org, &id).await?;
    check_code(&st.records, &org, &actor, (&emp, &which), &input.code)
        .await
        .map(Json)
}
