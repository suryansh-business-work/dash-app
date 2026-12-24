//! Shoppers who sign in: a code from their email opens a session of this shop only. Nothing here knows the sign-in of
//! staff, and no staff session opens an account. Codes, tickets and sessions are kept as hashes. In the shop's own app
//! people sign in at the Customers portal instead; both ways open the same account.

use crate::customers::{self, Detail, Saved};
use crate::in_tx;
use crate::notices::{Letter, SHOPPER};
use crate::orders::Address;
use crate::own::write;
use crate::settings::Settings;
use crate::tx::{Save, Stored};
use crate::util::{Values, bad_field, clean, from_now, new_id, opt, s, secret, six_digits, yes};
use crate::{passwords, referrals, tx};
use axum::http::{HeaderMap, StatusCode};
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::auth::cookie;
use portal_engine::customer::{self, Customer};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::records::{Actor, Records};
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const CODES: &str = "_shop_codes";
pub const SESSIONS: &str = "_shop_sessions";
/// How long a code counts, and how often it may be tried.
const MINUTES: i64 = 10;
const TRIES: i64 = 5;
/// Codes one address gets in an hour.
const PER_HOUR: u64 = 5;
/// Days a browser stays signed in.
pub const DAYS: i64 = 30;
const MOST_ADDRESSES: usize = 20;
const STALE: &str = "This code no longer counts. Ask for a new one.";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Code {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    email: String,
    hash: String,
    tries: i64,
    created_at: DateTime,
    expires_at: DateTime,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    customer: String,
    email: String,
    created_at: DateTime,
    expires_at: DateTime,
}

pub fn cookie_name(org: &str) -> String {
    format!("shop_session_{org}")
}

fn shopper() -> Actor {
    Actor::person(SHOPPER)
}

/// 401 for who did not sign in.
pub fn sign_in_first() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "Sign in first.")
}

/// Emails a code. Answers the ticket that has to come back with it: a code alone opens nothing. It says the same
/// whether the shop knows the address or not.
pub async fn ask(
    records: &Records,
    org: &str,
    settings: &Settings,
    email: &str,
) -> ApiResult<String> {
    let email = email.trim().to_lowercase();
    if !is_email(&email) {
        return Err(bad_field("email", "Enter a full email address."));
    }
    let lately =
        doc! { "orgId": org, "email": &email, "createdAt": { "$gte": from_now(-3_600_000) } };
    let codes = records.db.collection::<Document>(CODES);
    if codes.count_documents(lately).await? >= PER_HOUR {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "You asked for many codes. Try again in an hour.",
        ));
    }
    let (ticket, code) = (secret(), six_digits());
    let kept = Code {
        id: token_hash(&ticket),
        org_id: org.to_owned(),
        email: email.clone(),
        hash: token_hash(&format!("{ticket}{code}")),
        tries: 0,
        created_at: DateTime::now(),
        expires_at: from_now(MINUTES * 60_000),
    };
    let kept = write(&kept)?;
    let letter = Letter {
        kind: "code",
        subject: "Your code to sign in".into(),
        lines: vec![
            format!("Your code is {code}. It counts for {MINUTES} minutes."),
            "Nobody from the shop will ever ask you for it. If you did not ask for a code, ignore this email.".into(),
        ],
        secret: true,
        ..Letter::default()
    };
    let by = shopper();
    let sent: ApiResult<()> = in_tx!(records, org, &by, |tx| {
        tx.insert(CODES, kept.clone()).await?;
        letter.send(tx, settings, &email).await
    });
    sent?;
    Ok(ticket)
}

/// What a shopper types in to sign in.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Answer {
    pub ticket: String,
    pub code: String,
    /// What a new customer is called.
    pub name: String,
    /// Who sent them: another customer's code.
    pub referral: String,
    /// A new password for the address the code proves; empty changes nothing.
    pub password: String,
}

/// The email address a code proves. Every try counts, and a code opens one session only.
async fn proven(records: &Records, org: &str, a: &Answer) -> ApiResult<String> {
    let stale = || bad_field("code", STALE);
    let codes = records.db.collection::<Document>(CODES);
    let id = token_hash(&a.ticket);
    let live = doc! { "_id": &id, "orgId": org, "expiresAt": { "$gt": DateTime::now() }, "tries": { "$lt": TRIES } };
    let found = codes
        .find_one_and_update(live, doc! { "$inc": { "tries": 1_i64 } })
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(stale)?;
    let digits: String = a.code.chars().filter(char::is_ascii_digit).collect();
    if found.get_str("hash") != Ok(&token_hash(&format!("{}{digits}", a.ticket))) {
        return Err(bad_field("code", "This is not the code from the email."));
    }
    // Two clicks at once: the first one signs in.
    let spent = doc! { "expiresAt": DateTime::now(), "tries": TRIES, "hash": "" };
    let open = doc! { "_id": &id, "hash": { "$ne": "" } };
    if codes
        .update_one(open, doc! { "$set": spent })
        .await?
        .matched_count
        == 0
    {
        return Err(stale());
    }
    Ok(found.get_str("email").unwrap_or_default().to_owned())
}

/// Signs in with a code. Someone new becomes a customer. Answers the session's key and the customer.
pub async fn verify(
    records: &Records,
    org: &str,
    settings: &Settings,
    a: &Answer,
) -> ApiResult<(String, Stored)> {
    let name = clean(&a.name, 120, "name")?;
    let set = !a.password.is_empty();
    if set {
        passwords::check(&a.password)?;
    }
    let email = proven(records, org, a).await?;
    let password = if set {
        Some(passwords::made(&a.password).await?)
    } else {
        None
    };
    let by = shopper();
    let key = secret();
    let customer: ApiResult<Stored> = in_tx!(records, org, &by, |tx| {
        let c = match customers::known(tx, &email, "").await? {
            Some(c) if yes(c.values(), "account") => c,
            Some(c) => {
                let mut values = c.values().clone();
                values.insert("account".into(), json!(true));
                tx.save::<Detail>(customers::MODULE, &c, &values, None, Save::Change)
                    .await?
            }
            None => {
                let mut v = Values::new();
                let called = if name.is_empty() {
                    email.split('@').next().unwrap_or("Customer")
                } else {
                    &name
                };
                v.insert("name".into(), json!(called));
                v.insert("email".into(), json!(email));
                v.insert("account".into(), json!(true));
                tx.create::<Detail>(customers::MODULE, &v, None, true)
                    .await?
            }
        };
        let c = referrals::join(tx, settings, c, &a.referral).await?;
        if let Some(made) = &password {
            passwords::set(tx, &c, &email, made).await?;
            // Whoever was in with the old one is out.
            let all = doc! { "orgId": org, "customer": c.id() };
            tx.remove(SESSIONS, all).await?;
            changed(&c).send(tx, settings, &email).await?;
        }
        tx.insert(SESSIONS, session(org, &c, &key)?).await?;
        Ok(c)
    });
    Ok((key, customer?))
}

/// Tells the address that its account has a new password.
fn changed(c: &Stored) -> Letter {
    Letter {
        kind: "code",
        subject: "Your password was set".into(),
        name: s(c.values(), "name").to_owned(),
        lines: vec![
            "Your account has a new password, and every other device was signed out.".into(),
            "If this was not you, sign in with a code from an email and set another password."
                .into(),
        ],
        ..Letter::default()
    }
}

/// A new session of the customer, whose key only the browser gets.
fn session(org: &str, c: &Stored, key: &str) -> ApiResult<Document> {
    write(&Session {
        id: token_hash(key),
        org_id: org.to_owned(),
        customer: c.id().to_owned(),
        email: email_of(c).to_owned(),
        created_at: DateTime::now(),
        expires_at: from_now(DAYS * 86_400_000),
    })
}

/// Signs in with the password that was set with a code before.
pub async fn with_password(
    records: &Records,
    org: &str,
    email: &str,
    password: &str,
) -> ApiResult<(String, Stored)> {
    let c = passwords::owner(records, org, email, password).await?;
    let key = secret();
    let sessions = records.db.collection::<Document>(SESSIONS);
    sessions.insert_one(session(org, &c, &key)?).await?;
    Ok((key, c))
}

/// The session's key from the shop's own cookie.
fn key_of(headers: &HeaderMap, org: &str) -> Option<String> {
    cookie(headers, &cookie_name(org))
        .filter(|k| k.len() == 64)
        .map(str::to_owned)
}

/// Whether the request comes from the organization's app, whose customers sign in at the Customers portal.
pub fn from_app(headers: &HeaderMap) -> bool {
    headers.contains_key(customer::HEADER)
}

/// The phone that whoever uses the app proved is theirs.
pub async fn app_phone(st: &AppState, org: &str, headers: &HeaderMap) -> ApiResult<Option<String>> {
    if !from_app(headers) {
        return Ok(None);
    }
    let c = customer::signed_in(st, headers, org).await?;
    Ok(Some(c.phone).filter(|p| !p.is_empty()))
}

/// The customer of the shop who somebody signed in to the app is. The first time they are looked for by the phone they
/// proved is theirs. A number that a shopper only typed in themselves proves nothing, so a customer with an email of
/// their own is taken only when the shop's team wrote them down.
async fn of_app(records: &Records, org: &str, c: &Customer) -> ApiResult<Stored> {
    let theirs = doc! { "orgId": org, "deletedAt": Bson::Null, "detail.app": &c.id };
    let coll = records.coll(customers::MODULE);
    if let Some(known) = coll.find_one(theirs.clone()).await? {
        return Ok(Stored::new(known));
    }
    let by = shopper();
    in_tx!(records, org, &by, |tx| {
        if let Some(known) = tx.find_one(customers::MODULE, theirs.clone()).await? {
            return Ok(Stored::new(known));
        }
        let sure = doc! {
            "values.phone": &c.phone, "values.account": { "$ne": true }, "detail.app": Bson::Null,
            "$or": [{ "values.email": { "$in": [Bson::Null, ""] } }, { "createdBy": { "$ne": SHOPPER } }],
        };
        let known = match c.phone.as_str() {
            "" => None,
            _ => tx.all(customers::MODULE, sure).await?.pop(),
        };
        if let Some(known) = known {
            let mut d: Detail = known.detail()?;
            d.app = Some(c.id.clone());
            let values = known.values().clone();
            return tx
                .save(customers::MODULE, &known, &values, Some(&d), Save::Change)
                .await;
        }
        let mut v = Values::new();
        let name = if c.name.is_empty() {
            "Customer"
        } else {
            &c.name
        };
        v.insert("name".into(), json!(name));
        v.insert("phone".into(), json!(c.phone));
        let d = Detail {
            app: Some(c.id.clone()),
            ..Detail::default()
        };
        tx.create(customers::MODULE, &v, Some(&d), true).await
    })
}

/// Who is signed in, or None. An account whose email was changed by the shop has to be opened with the new one.
pub async fn signed_in(
    st: &AppState,
    org: &str,
    settings: &Settings,
    headers: &HeaderMap,
) -> ApiResult<Option<Stored>> {
    let records = &st.records;
    if from_app(headers) {
        let c = customer::signed_in(st, headers, org).await?;
        return of_app(records, org, &c).await.map(Some);
    }
    let Some(key) = key_of(headers, org).filter(|_| settings.accounts.on) else {
        return Ok(None);
    };
    let live =
        doc! { "_id": token_hash(&key), "orgId": org, "expiresAt": { "$gt": DateTime::now() } };
    let sessions = records.db.collection::<Document>(SESSIONS);
    let Some(found) = sessions.find_one(live).await? else {
        return Ok(None);
    };
    let of = |k: &str| found.get_str(k).unwrap_or_default();
    let theirs = doc! { "_id": of("customer"), "orgId": org, "deletedAt": Bson::Null, "values.email": of("email") };
    let c = records.coll(customers::MODULE).find_one(theirs).await?;
    Ok(c.map(Stored::new))
}

/// Ends this session, or every session of the customer.
pub async fn sign_out(
    records: &Records,
    org: &str,
    headers: &HeaderMap,
    who: Option<&Stored>,
    everywhere: bool,
) -> ApiResult<()> {
    let sessions = records.db.collection::<Document>(SESSIONS);
    if let (Some(c), true) = (who, everywhere) {
        let all = doc! { "orgId": org, "customer": c.id() };
        sessions.delete_many(all).await?;
    } else if let Some(key) = key_of(headers, org) {
        let one = doc! { "_id": token_hash(&key), "orgId": org };
        sessions.delete_one(one).await?;
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Profile {
    pub name: String,
    pub phone: String,
    /// Agrees to offers.
    pub marketing: bool,
}

/// Changes what a shopper may change of themselves.
pub async fn profile(records: &Records, org: &str, id: &str, p: &Profile) -> ApiResult<Stored> {
    let by = shopper();
    in_tx!(records, org, &by, |tx| {
        let c = tx.live(customers::MODULE, id, customers::MISSING).await?;
        let mut values = c.values().clone();
        values.insert("name".into(), json!(clean(&p.name, 120, "name")?));
        values.insert("phone".into(), json!(p.phone.trim()));
        values.insert("marketing".into(), json!(p.marketing));
        if s(&values, "name").is_empty() {
            return Err(bad_field("name", "Fill this in."));
        }
        let values = tx::checked(records, org, customers::MODULE, &values)?;
        tx.save::<Detail>(customers::MODULE, &c, &values, None, Save::Change)
            .await
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct AddressForm {
    /// The address to change; empty for a new one.
    pub id: String,
    pub label: String,
    pub address: Address,
    pub main: bool,
}

/// Puts an address into the book. The same address is never kept twice.
fn put(d: &mut Detail, f: &AddressForm, strict: bool) -> ApiResult<()> {
    let address = f.address.cleaned("address")?;
    for (k, t) in [
        ("address.line1", &address.line1),
        ("address.city", &address.city),
        ("address.country", &address.country),
    ] {
        if t.is_empty() {
            return Err(bad_field(k, "Fill this in."));
        }
    }
    let label = clean(&f.label, 40, "label")?;
    let same = |a: &Saved| {
        if f.id.is_empty() {
            a.address == address
        } else {
            a.id == f.id
        }
    };
    let at = match d.addresses.iter().position(same) {
        Some(at) => at,
        None if !f.id.is_empty() => {
            return Err(ApiError::not_found("This address is no longer there."));
        }
        None if d.addresses.len() >= MOST_ADDRESSES => {
            let why = format!("Keep at most {MOST_ADDRESSES} addresses. Delete one first.");
            return if strict {
                Err(bad_field("address", why))
            } else {
                Ok(())
            };
        }
        None => {
            d.addresses.push(Saved {
                id: new_id(),
                ..Saved::default()
            });
            d.addresses.len() - 1
        }
    };
    let one = &mut d.addresses[at];
    one.address = address;
    if strict {
        one.label = label;
    }
    if f.main {
        for (i, a) in d.addresses.iter_mut().enumerate() {
            a.main = i == at;
        }
    }
    tidy(d);
    Ok(())
}

/// There is one main address as long as there is any.
fn tidy(d: &mut Detail) {
    if !d.addresses.iter().any(|a| a.main)
        && let Some(first) = d.addresses.first_mut()
    {
        first.main = true;
    }
}

/// What to do with the address book.
pub enum Book<'a> {
    Save(&'a AddressForm),
    /// Keeps the address of an order, when there is room.
    Keep(&'a Address),
    Delete(&'a str),
}

/// Changes a customer's address book; the main address is also the one staff see first.
pub async fn book(records: &Records, org: &str, id: &str, what: Book<'_>) -> ApiResult<Stored> {
    let by = shopper();
    in_tx!(records, org, &by, |tx| {
        let c = tx.live(customers::MODULE, id, customers::MISSING).await?;
        let mut d: Detail = c.detail()?;
        match &what {
            Book::Save(f) => put(&mut d, f, true)?,
            Book::Keep(a) => {
                let f = AddressForm {
                    address: (*a).clone(),
                    ..AddressForm::default()
                };
                put(&mut d, &f, false)?;
            }
            Book::Delete(gone) => {
                d.addresses.retain(|a| a.id != *gone);
                tidy(&mut d);
            }
        }
        let mut values = c.values().clone();
        if let Some(main) = d.addresses.iter().find(|a| a.main) {
            values.extend(main.address.values());
        }
        tx.save(customers::MODULE, &c, &values, Some(&d), Save::Change)
            .await
    })
}

/// The account's email address.
pub fn email_of(c: &Stored) -> &str {
    opt(c.values(), "email").unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(line1: &str, main: bool) -> AddressForm {
        AddressForm {
            address: Address {
                line1: line1.into(),
                city: "Pune".into(),
                country: "India".into(),
                ..Address::default()
            },
            main,
            ..AddressForm::default()
        }
    }

    #[test]
    fn keeps_an_address_book() {
        let mut d = Detail::default();
        put(&mut d, &form("1 A", false), true).unwrap();
        put(&mut d, &form("2 B", false), true).unwrap();
        assert_eq!(d.addresses.iter().filter(|a| a.main).count(), 1);
        assert!(d.addresses[0].main);
        put(&mut d, &form("2 B", true), true).unwrap();
        assert!(d.addresses.len() == 2 && d.addresses[1].main && !d.addresses[0].main);
        let mut change = form("3 C", false);
        change.id = "gone".into();
        assert_eq!(put(&mut d, &change, true).unwrap_err().status, 404);
        change.id.clone_from(&d.addresses[0].id);
        put(&mut d, &change, true).unwrap();
        assert_eq!(d.addresses[0].address.line1, "3 C");
        assert_eq!(put(&mut d, &form("", false), true).unwrap_err().status, 422);
        for i in 0..18 {
            put(&mut d, &form(&format!("{i} Z"), false), true).unwrap();
        }
        assert_eq!(
            put(&mut d, &form("new", false), true).unwrap_err().status,
            422
        );
        put(&mut d, &form("new", false), false).unwrap();
        assert_eq!(d.addresses.len(), 20);
    }
}
