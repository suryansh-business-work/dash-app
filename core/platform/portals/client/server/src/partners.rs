//! What people outside the organization do here: apply to become a partner ("partner" is whatever an organization calls
//! its suppliers, sellers, hosts, affiliates or agencies), prove their address with a code, answer questions, and once
//! approved sign in with their DashApp account and see their own side: requests, documents, policies and money.
//!
//! - [`apply`] is open to anyone; what somebody sent is shown only to the holder of a key that their own code gave.
//! - [`area`] needs a sign-in, and an approved partner that names the person. They are no member of the organization, so
//!   no other route of this portal answers them. Every read names the organization and the partner.
//! - The Admin portal owns the settings, the review and the partners; [`hear`] keeps what it says. All that is asked is
//!   a `partner-cases` record, which Admin hears of.

pub mod agreements;
pub mod apply;
pub mod area;
pub mod banners;
pub mod bookings;
pub mod cases;
pub mod codes;
pub mod drafts;
pub mod gigs;
pub mod hear;
pub mod letters;
pub mod money;
pub mod phones;
pub mod uploads;
pub mod withdraw;

use crate::store::field_error;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::{ClientSession, Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// One of a list: a kind of partner, an answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// A question of the application form.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Question {
    pub key: String,
    pub label: String,
    /// text, longtext, number, date, url or select.
    #[serde(rename = "type")]
    pub kind: String,
    pub required: bool,
    pub options: Vec<String>,
    pub help: String,
}

/// A document every partner has to give.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paper {
    pub key: String,
    pub label: String,
    pub required: bool,
}

/// What the organization set in Admin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Form {
    /// Takes applications.
    pub open: bool,
    /// Approved partners may sign in here.
    pub area: bool,
    /// What the organization calls one, and many.
    pub word: String,
    pub words: String,
    pub title: String,
    pub intro: String,
    pub consent: String,
    pub kinds: Vec<Choice>,
    pub questions: Vec<Question>,
    /// What to attach; empty: no files are asked for.
    pub files_hint: String,
    pub papers: Vec<Paper>,
    /// How long somebody waits after a no.
    pub reapply_days: i64,
}

pub const FORMS: &str = "_partner_forms";
pub const ACCOUNTS: &str = "_partner_accounts";
pub const READING: &str = "_partner_reading";
pub const MONEY: &str = "_partner_money";
/// What each payee may take out, as Finance told it.
pub const WALLETS: &str = "_partner_wallets";
/// What partners asked to be paid.
pub const WITHDRAWALS: &str = "_partner_withdrawals";
/// Whether partners may post gigs, and the kinds of work, as Website told it.
pub const GIG_SETUP: &str = "_partner_gig_setup";
/// Gigs partners post.
pub const GIGS: &str = "_partner_gigs";
/// The wordings applicants signed, each once.
pub const SIGNED: &str = "_partner_signed_texts";
/// Phone numbers people prove with a code.
pub const PHONES: &str = "_partner_phones";
/// The parts of partners' banners.
pub const BANNERS: &str = "_partner_banners";
/// Applications nobody sent yet.
pub const DRAFTS: &str = "_partner_drafts";

pub(crate) const MINUTE: i64 = 60_000;
pub(crate) const DAY: i64 = 24 * 60 * MINUTE;

pub(crate) fn now() -> i64 {
    DateTime::now().timestamp_millis()
}

pub(crate) fn coll(records: &Records, name: &str) -> Collection<Document> {
    records.db.collection(name)
}

/// Ends a change with the event that tells of it: both are kept or neither, so nothing waits here for an answer to a
/// request nobody heard.
pub(crate) async fn commit(
    records: &Records,
    mut tx: ClientSession,
    ev: &Envelope,
) -> ApiResult<()> {
    let outbox = coll(records, OUTBOX);
    outbox.insert_one(ev.outbox_doc()).session(&mut tx).await?;
    tx.commit_transaction().await?;
    records.outbox_ready.notify_one();
    Ok(())
}

pub(crate) fn is_duplicate(e: &mongodb::error::Error) -> bool {
    e.to_string().contains("E11000")
}

/// The rows of `name` that match, read as `T`.
pub(crate) async fn rows<T: DeserializeOwned + Send + Sync>(
    records: &Records,
    name: &str,
    filter: Document,
    sort: Document,
) -> ApiResult<Vec<T>> {
    let kept = records.db.collection::<T>(name);
    Ok(kept
        .find(filter)
        .sort(sort)
        .limit(500)
        .await?
        .try_collect()
        .await?)
}

#[derive(Deserialize)]
struct Kept {
    form: Form,
}

/// The settings of `org`; 404 while it has none, which is also the answer for an organization that does not exist.
pub async fn form_of(records: &Records, org: &str) -> ApiResult<Form> {
    let forms = records.db.collection::<Kept>(FORMS);
    let kept = forms.find_one(doc! { "_id": org }).await?;
    kept.map(|k| k.form)
        .ok_or_else(|| ApiError::not_found("There is no page at this address."))
}

/// A text of at most `max` characters, trimmed; `need` says what is wrong when it is empty.
pub(crate) fn text(key: &str, raw: &str, max: usize, need: Option<&str>) -> ApiResult<String> {
    let t = raw.trim();
    if let Some(need) = need.filter(|_| t.is_empty()) {
        return Err(field_error(key, need));
    }
    if t.chars().count() > max {
        return Err(field_error(key, format!("Use at most {max} characters.")));
    }
    Ok(t.to_owned())
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let on = |keys: Document| IndexModel::builder().keys(keys).build();
    let gone = |field: &str| {
        let after = std::time::Duration::ZERO;
        let options = mongodb::options::IndexOptions::builder().expire_after(after);
        IndexModel::builder()
            .keys(doc! { field: 1 })
            .options(options.build())
            .build()
    };
    for (name, indexes) in [
        (ACCOUNTS, vec![on(doc! { "emails": 1 })]),
        (MONEY, vec![on(doc! { "orgId": 1, "email": 1, "at": -1 })]),
        (READING, vec![on(doc! { "orgId": 1 })]),
        (
            WITHDRAWALS,
            vec![on(doc! { "orgId": 1, "email": 1, "made": -1 })],
        ),
        (
            GIGS,
            vec![
                on(doc! { "orgId": 1, "email": 1, "made": -1 }),
                gone("until"),
            ],
        ),
        (DRAFTS, vec![gone("until")]),
        (
            PHONES,
            vec![
                on(doc! { "orgId": 1, "email": 1, "at": -1 }),
                on(doc! { "orgId": 1, "phone": 1 }),
                gone("until"),
            ],
        ),
        (
            bookings::HOLDERS,
            vec![
                on(doc! { "orgId": 1, "kind": 1, "email": 1 }),
                on(doc! { "orgId": 1, "kind": 1, "leader": 1 }),
            ],
        ),
        (
            bookings::BOOKINGS,
            vec![
                on(doc! { "orgId": 1, "resource": 1, "startsAt": 1 }),
                on(doc! { "orgId": 1, "event": 1, "startsAt": 1 }),
                gone("until"),
            ],
        ),
        (
            codes::CODES,
            vec![on(doc! { "orgId": 1, "email": 1 }), gone("until")],
        ),
        (uploads::PARTS, vec![gone("until")]),
    ] {
        coll(records, name).create_indexes(indexes).await?;
    }
    Ok(())
}
