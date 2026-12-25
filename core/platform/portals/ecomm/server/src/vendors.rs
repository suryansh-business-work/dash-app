//! Sellers: other businesses that sell in this shop (a marketplace). Staff add a seller with the email of a member of the
//! organization; that person gets the seller pages (and only those: the engine limits them to the page `seller`), fills in
//! the application, agrees to the shop's terms and waits for the review. An approved seller lists products (`listings`),
//! gives places to fetch parcels from (`places`), sees and ships only their own orders (`orders`) and can ask to leave
//! (`removal`). The shop's commission on what a seller sells is a percent of the sold lines, from the seller, the product
//! or an offer (`offers`).

pub mod bank;
pub mod listings;
pub mod news;
pub mod offers;
pub mod orders;
pub mod payouts;
pub mod places;
pub mod removal;
pub mod routes;
pub mod sending;

use crate::in_tx;
use crate::notices::Letter;
use crate::orders::Address;
use crate::own::{self, Find, read, whole, write};
use crate::products;
use crate::settings::Settings;
use crate::tx::Tx;
use crate::util::{bad_field, clean, conflict, iso, new_id, now_ms, plural};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use portal_engine::values::{FieldErrors, is_email};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const COLL: &str = "_shop_vendors";
pub const RULES: &str = "_shop_vendor_rules";
/// Which seller owns which product.
pub const OWNS: &str = "_shop_vendor_products";
/// The one page of a seller, a section of `portal.json`: a member who is a seller may open nothing else.
pub const PAGE: &str = "seller";
const ACCESS: &str = "_access";
const MISSING: &str = "There is no such seller.";
const MOST: i64 = 500;

pub const DRAFT: &str = "draft";
pub const PENDING: &str = "pending";
pub const CHANGES: &str = "changes";
pub const APPROVED: &str = "approved";
pub const REJECTED: &str = "rejected";
pub const SUSPENDED: &str = "suspended";
pub const REMOVED: &str = "removed";
pub const STATUSES: [&str; 7] = [
    DRAFT, PENDING, CHANGES, APPROVED, REJECTED, SUSPENDED, REMOVED,
];
const TERMS: &str = "I confirm that what I entered is true, that I may sell what I list, that I will ship paid orders in time and that I accept the shop's commission and its rules for returns and refunds.";

/* ---------------------------------- the rules ------------------------------ */

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rules {
    /// What a seller agrees to before the review.
    pub agreement: String,
    /// Changes whenever the agreement does: a seller agrees again.
    pub version: i64,
    /// How many papers (a tax certificate, a licence) the application needs.
    pub papers_needed: i64,
    /// Days between the shop agreeing to a removal and the removal.
    pub notice_days: i64,
    /// Sellers book the shop's couriers for what is fetched at their places, and put right or cancel orders that are
    /// all theirs. The shop pays the courier.
    pub couriers: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            agreement: TERMS.into(),
            version: 1,
            papers_needed: 0,
            notice_days: 7,
            couriers: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct RulesInput {
    pub agreement: String,
    pub papers_needed: i64,
    pub notice_days: i64,
    /// Sellers may book the shop's couriers, and put right or cancel orders that are all theirs.
    pub couriers: bool,
}

impl Default for RulesInput {
    fn default() -> Self {
        let r = Rules::default();
        Self {
            agreement: r.agreement,
            papers_needed: r.papers_needed,
            notice_days: r.notice_days,
            couriers: r.couriers,
        }
    }
}

impl Rules {
    pub async fn of(records: &Records, org: &str) -> ApiResult<Self> {
        let found = records
            .db
            .collection::<Document>(RULES)
            .find_one(doc! { "_id": org })
            .await?;
        found.map_or_else(|| Ok(Self::default()), read)
    }

    pub fn json(&self) -> Value {
        json!({ "agreement": self.agreement, "version": self.version, "papersNeeded": self.papers_needed, "noticeDays": self.notice_days, "couriers": self.couriers })
    }
}

/// Changes what sellers agree to and how many papers they send; a new agreement has a new version.
pub async fn save_rules(
    records: &Records,
    org: &str,
    input: &RulesInput,
    actor: &Actor,
) -> ApiResult<Value> {
    let agreement = clean(&input.agreement, 4000, "agreement")?;
    if agreement.is_empty() {
        return Err(bad_field("agreement", "Write what a seller agrees to."));
    }
    if !(0..=10).contains(&input.papers_needed) {
        return Err(bad_field("papersNeeded", "Use 0 to 10."));
    }
    if !(0..=90).contains(&input.notice_days) {
        return Err(bad_field("noticeDays", "Use 0 to 90 days."));
    }
    let old = Rules::of(records, org).await?;
    let next = Rules {
        version: old.version + i64::from(old.agreement != agreement),
        agreement,
        papers_needed: input.papers_needed,
        notice_days: input.notice_days,
        couriers: input.couriers,
    };
    let mut set = write(&next)?;
    set.insert("updatedBy", &actor.email);
    set.insert("updatedAt", DateTime::now());
    records
        .db
        .collection::<Document>(RULES)
        .update_one(doc! { "_id": org }, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(next.json())
}

/* ---------------------------------- the seller ----------------------------- */

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Profile {
    /// The name on the seller's papers.
    pub legal_name: String,
    /// The tax or company number.
    pub tax_id: String,
    pub website: String,
    /// What the seller sells, in a few lines.
    pub about: String,
    /// The https address of the seller's logo, shown on their page in the shop.
    pub logo: String,
}

/// A paper the seller sends: what it is and its number. The shop looks at the papers themselves outside this portal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Paper {
    /// A tax certificate, a licence, a bank letter.
    pub kind: String,
    pub number: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Consent {
    version: i64,
    at: i64,
    by: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Event {
    pub at: i64,
    pub by: String,
    pub kind: String,
    pub text: String,
}

/// How a seller ships and gets paid when it is not the shop's way. Only settings: keys and tokens are kept in
/// Integrations, never here.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Link {
    /// `shop` (the shop's courier or gateway) or `own`.
    pub mode: String,
    /// Who it is: a courier's or a gateway's name.
    pub name: String,
    /// For a courier: the address of its tracking page, with `{awb}` where the number goes.
    pub tracking_url: String,
    /// What staff should know (the name of the connection in Integrations, an account number's last digits).
    pub note: String,
    /// `none`, `review`, `approved`, `rejected` or `disconnected`.
    pub status: String,
    /// What staff answered.
    pub answer: String,
    pub at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Connect {
    pub courier: Link,
    pub gateway: Link,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Vendor {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub name: String,
    /// The name in small letters: no two sellers are called the same.
    pub key: String,
    pub status: String,
    /// The members who may open the seller pages for this seller.
    pub users: Vec<String>,
    /// The shop's commission in hundredths of a percent.
    pub commission: i64,
    /// Shown on the shop page; off hides every product of the seller.
    pub visible: bool,
    pub profile: Profile,
    pub address: Address,
    pub papers: Vec<Paper>,
    consent: Option<Consent>,
    /// The step of the application the seller reached: 1 to 4.
    pub step: i64,
    pub submitted_at: i64,
    /// What staff told the seller with the last decision.
    pub note: String,
    /// What staff keep to themselves.
    pub staff_note: String,
    pub reviewed_by: String,
    pub reviewed_at: i64,
    pub history: Vec<Event>,
    pub connect: Connect,
    pub created_at: i64,
}

fn at(ms: i64) -> Value {
    if ms > 0 {
        json!(iso(DateTime::from_millis(ms)))
    } else {
        Value::Null
    }
}

pub fn percent(bp: i64) -> Value {
    json!(bp as f64 / 100.0)
}

/// A percent with at most two decimals as hundredths.
pub fn basis(percent: f64, field: &str) -> ApiResult<i64> {
    let bp = (percent * 100.0).round();
    if !(0.0..=10_000.0).contains(&bp) || (percent * 100.0 - bp).abs() > 1e-6 {
        return Err(bad_field(
            field,
            "Use a percent from 0 to 100 with at most two decimals.",
        ));
    }
    Ok(bp as i64)
}

impl Link {
    fn json(&self) -> Value {
        let status = if self.status.is_empty() {
            "none"
        } else {
            &self.status
        };
        json!({ "mode": if self.mode.is_empty() { "shop" } else { &self.mode }, "name": self.name, "trackingUrl": self.tracking_url,
            "note": self.note, "status": status, "answer": self.answer, "at": at(self.at) })
    }
}

impl Vendor {
    pub fn live(&self) -> bool {
        self.status == APPROVED
    }

    pub fn json(&self, staff: bool) -> Value {
        let mut out = json!({
            "id": self.id, "name": self.name, "status": self.status, "users": self.users, "commission": percent(self.commission),
            "visible": self.visible, "profile": self.profile, "address": self.address, "papers": self.papers,
            "step": self.step.max(1), "submittedAt": at(self.submitted_at), "note": self.note,
            "consent": self.consent.as_ref().map(|c| json!({ "version": c.version, "at": at(c.at), "by": c.by })),
            "reviewedAt": at(self.reviewed_at), "createdAt": at(self.created_at),
            "history": self.history.iter().rev().take(50).map(|e| json!({ "at": at(e.at), "by": e.by, "kind": e.kind, "text": e.text })).collect::<Vec<_>>(),
            "connect": { "courier": self.connect.courier.json(), "gateway": self.connect.gateway.json() },
        });
        if staff {
            out["staffNote"] = json!(self.staff_note);
            out["reviewedBy"] = json!(self.reviewed_by);
        }
        out
    }

    pub fn note(&mut self, by: &str, kind: &str, text: impl Into<String>) {
        self.history.push(Event {
            at: now_ms(),
            by: by.to_owned(),
            kind: kind.to_owned(),
            text: text.into(),
        });
        let extra = self.history.len().saturating_sub(100);
        self.history.drain(..extra);
    }

    pub async fn save(&self, tx: &mut Tx<'_>) -> ApiResult<()> {
        let mut set = write(self)?;
        set.remove("_id");
        let filter = doc! { "_id": &self.id, "orgId": &self.org_id };
        tx.update(COLL, filter, doc! { "$set": set }).await?;
        Ok(())
    }

    /// Tells every login of the seller by email.
    async fn tell(&self, tx: &mut Tx<'_>, subject: &str, lines: Vec<String>) -> ApiResult<()> {
        let settings = Settings::of(tx.records, tx.org).await?;
        for to in &self.users {
            let letter = Letter {
                kind: "seller",
                subject: subject.to_owned(),
                name: self.name.clone(),
                lines: lines.clone(),
                button: Some((
                    "Open the seller pages",
                    format!("{}/o/{}/{PAGE}", portal_url("ecomm"), tx.org),
                )),
                ..Letter::default()
            };
            letter.send(tx, &settings, to).await?;
        }
        Ok(())
    }
}

/// Every seller of the organization is found by `id`.
pub async fn load(tx: &mut Tx<'_>, id: &str) -> ApiResult<Vendor> {
    let found = tx
        .find_one(COLL, doc! { "_id": id, "orgId": tx.org })
        .await?;
    read(found.ok_or_else(|| ApiError::not_found(MISSING))?)
}

pub async fn get(records: &Records, org: &str, id: &str) -> ApiResult<Vendor> {
    let found = own::some(records, COLL, doc! { "_id": id, "orgId": org }, 1).await?;
    found
        .into_iter()
        .next()
        .map(read)
        .transpose()?
        .ok_or_else(|| ApiError::not_found(MISSING))
}

/// The seller this login belongs to, if any.
pub async fn of_login(records: &Records, org: &str, email: &str) -> ApiResult<Option<Vendor>> {
    let one = doc! { "orgId": org, "users": email.trim().to_lowercase() };
    own::some(records, COLL, one, 1)
        .await?
        .into_iter()
        .next()
        .map(read)
        .transpose()
}

/* --------------------------------- staff add one --------------------------- */

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewSeller {
    pub name: String,
    /// A plain member of the organization with the Ecomm portal: they open the seller pages.
    pub email: String,
    /// The shop's commission in percent, with at most two decimals; the usual one when left out.
    pub commission: Option<f64>,
}

/// What a member of the organization may open: only the seller page.
async fn limit_to_seller(records: &Records, org: &str, email: &str, by: &str) -> ApiResult<()> {
    let found = records
        .staff()
        .search(org, None, &[email.to_owned()], 1)
        .await?;
    let Some(person) = found.first() else {
        return Err(bad_field(
            "email",
            "This person is not a member of the organization with the Ecomm portal. Invite them first.",
        ));
    };
    if person.role != "member" {
        return Err(bad_field(
            "email",
            "Owners and admins see everything. Choose a plain member.",
        ));
    }
    let rows = records.db.collection::<Document>(ACCESS);
    let key = format!("{org}|{email}");
    let set = doc! { "orgId": org, "email": email, "readOnly": false, "pages": [PAGE], "by": by, "at": DateTime::now() };
    rows.update_one(doc! { "_id": key }, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

/// Lets the member open everything again.
async fn free(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    let key = format!("{org}|{email}");
    let rows = records.db.collection::<Document>(ACCESS);
    rows.delete_one(doc! { "_id": key, "pages": [PAGE] })
        .await?;
    Ok(())
}

pub async fn add(
    records: &Records,
    org: &str,
    input: &NewSeller,
    actor: &Actor,
) -> ApiResult<Value> {
    let name = clean(&input.name, 80, "name")?;
    let email = input.email.trim().to_lowercase();
    let mut errors = FieldErrors::new();
    if name.is_empty() {
        errors.insert("name".into(), "Name the seller.".into());
    }
    if !is_email(&email) {
        errors.insert("email".into(), "Enter a full email address.".into());
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let commission = input
        .commission
        .map(|c| basis(c, "commission"))
        .transpose()?;
    let key = name.to_lowercase();
    if of_login(records, org, &email).await?.is_some() {
        return Err(bad_field("email", "This person is a seller already."));
    }
    let taken = doc! { "orgId": org, "key": &key };
    if !own::some(records, COLL, taken, 1).await?.is_empty() {
        return Err(bad_field("name", "Another seller has this name."));
    }
    limit_to_seller(records, org, &email, &actor.email).await?;
    let mut v = Vendor {
        id: new_id(),
        org_id: org.to_owned(),
        name,
        key,
        status: DRAFT.into(),
        users: vec![email.clone()],
        commission: commission.unwrap_or(1000),
        created_at: now_ms(),
        step: 1,
        ..Vendor::default()
    };
    v.profile.legal_name = v.name.clone();
    v.note(&actor.email, "added", "Added by the shop.");
    in_tx!(records, org, actor, |tx| {
        tx.insert(COLL, write(&v)?).await?;
        v.tell(
            tx,
            "Fill in your seller application",
            vec!["The shop made a place for you. Fill in your details, send your papers and agree to the terms. The shop then looks at your application.".into()],
        )
        .await
    })?;
    view(records, org, &v.id).await
}

/* -------------------------------- the application --------------------------- */

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Application {
    /// How the seller is called on the shop page.
    pub name: String,
    pub profile: Profile,
    /// Where the seller does business; the name is the person to ask.
    pub address: Address,
    pub papers: Vec<Paper>,
    /// The step of the form the seller is on (1 to 4); only to come back to it.
    pub step: i64,
}

fn problems(a: &Application, rules: &Rules) -> FieldErrors {
    let mut errors = FieldErrors::new();
    let mut need = |key: &str, empty: bool, why: &str| {
        if empty {
            errors.insert(key.into(), why.into());
        }
    };
    need("name", a.name.is_empty(), "Name your business.");
    need(
        "profile.legalName",
        a.profile.legal_name.is_empty(),
        "Enter the name on your papers.",
    );
    need(
        "profile.about",
        a.profile.about.chars().count() < 20,
        "Say in a few words what you sell (at least 20 characters).",
    );
    let ad = &a.address;
    need("address.name", ad.name.is_empty(), "Name a person to ask.");
    need(
        "address.phone",
        ad.phone.chars().filter(char::is_ascii_digit).count() < 10,
        "Use a phone number with at least 10 digits.",
    );
    for (key, empty) in [
        ("line1", ad.line1.is_empty()),
        ("city", ad.city.is_empty()),
        ("region", ad.region.is_empty()),
        ("country", ad.country.is_empty()),
    ] {
        need(&format!("address.{key}"), empty, "Fill this in.");
    }
    need(
        "address.postalCode",
        !(3..=10).contains(&ad.postal_code.chars().count()),
        "Use 3 to 10 characters.",
    );
    let counted = a.papers.iter().filter(|p| !p.kind.is_empty()).count();
    need(
        "papers",
        i64::try_from(counted).unwrap_or(0) < rules.papers_needed,
        &format!(
            "Send at least {}.",
            plural(rules.papers_needed, "paper", "papers")
        ),
    );
    for (i, p) in a.papers.iter().enumerate() {
        need(
            &format!("papers.{i}.kind"),
            p.kind.is_empty(),
            "Say what this paper is.",
        );
        need(
            &format!("papers.{i}.number"),
            p.number.is_empty(),
            "Enter its number.",
        );
    }
    errors
}

impl Application {
    fn cleaned(&self) -> ApiResult<Self> {
        let p = &self.profile;
        let name = clean(&self.name, 80, "name")?;
        if self.papers.len() > 10 {
            return Err(bad_field("papers", "Use at most 10 papers."));
        }
        let mut papers = Vec::new();
        for (i, x) in self.papers.iter().enumerate() {
            papers.push(Paper {
                kind: clean(&x.kind, 60, &format!("papers.{i}.kind"))?,
                number: clean(&x.number, 60, &format!("papers.{i}.number"))?,
                note: clean(&x.note, 200, &format!("papers.{i}.note"))?,
            });
        }
        Ok(Self {
            name,
            profile: Profile {
                legal_name: clean(&p.legal_name, 120, "profile.legalName")?,
                tax_id: clean(&p.tax_id, 40, "profile.taxId")?,
                website: clean(&p.website, 200, "profile.website")?,
                about: clean(&p.about, 1000, "profile.about")?,
                logo: logo(&p.logo)?,
            },
            address: self.address.cleaned("address")?,
            papers,
            step: self.step.clamp(1, 4),
        })
    }
}

/// A logo is the address of a picture on the web, or nothing.
fn logo(url: &str) -> ApiResult<String> {
    let url = clean(url, 500, "profile.logo")?;
    if url.is_empty() || (url.starts_with("https://") && !url.contains(char::is_whitespace)) {
        Ok(url)
    } else {
        Err(bad_field(
            "profile.logo",
            "Use an address that starts with https://.",
        ))
    }
}

fn open_for_edit(v: &Vendor) -> ApiResult<()> {
    if [DRAFT, CHANGES].contains(&v.status.as_str()) {
        Ok(())
    } else {
        Err(conflict(
            "The application cannot be changed now. Wait for the shop's answer.",
        ))
    }
}

/// The seller keeps what they typed so far; nothing is sent to the shop yet.
pub async fn keep(
    records: &Records,
    org: &str,
    id: &str,
    input: &Application,
    actor: &Actor,
) -> ApiResult<Value> {
    let a = input.cleaned()?;
    in_tx!(records, org, actor, |tx| {
        let mut v = load(tx, id).await?;
        open_for_edit(&v)?;
        let key = a.name.to_lowercase();
        if !a.name.is_empty() && key != v.key {
            let other = doc! { "orgId": org, "key": &key, "_id": { "$ne": id } };
            if tx.find_one(COLL, other).await?.is_some() {
                return Err(bad_field("name", "Another seller has this name."));
            }
            v.key = key;
        }
        if !a.name.is_empty() {
            v.name.clone_from(&a.name);
        }
        (v.profile, v.address, v.papers) = (a.profile.clone(), a.address.clone(), a.papers.clone());
        v.step = v.step.max(a.step);
        v.save(tx).await
    })?;
    view(records, org, id).await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Submit {
    /// Yes: the seller agrees to the shop's terms.
    pub accept: bool,
    /// The version of the terms the seller read.
    pub version: i64,
}

/// The seller sends the application: everything has to be filled in and the terms agreed to.
pub async fn submit(
    records: &Records,
    org: &str,
    id: &str,
    input: &Submit,
    actor: &Actor,
) -> ApiResult<Value> {
    let rules = Rules::of(records, org).await?;
    if !input.accept {
        return Err(bad_field(
            "accept",
            "Agree to the terms to send the application.",
        ));
    }
    if input.version != rules.version {
        return Err(conflict(
            "The terms changed. Read them again and agree once more.",
        ));
    }
    in_tx!(records, org, actor, |tx| {
        let mut v = load(tx, id).await?;
        open_for_edit(&v)?;
        let a = Application {
            name: v.name.clone(),
            profile: v.profile.clone(),
            address: v.address.clone(),
            papers: v.papers.clone(),
            step: v.step,
        };
        let errors = problems(&a, &rules);
        if !errors.is_empty() {
            return Err(ApiError::invalid(errors));
        }
        v.consent = Some(Consent {
            version: rules.version,
            at: now_ms(),
            by: actor.email.clone(),
        });
        v.status = PENDING.into();
        v.step = 4;
        v.submitted_at = now_ms();
        v.note.clear();
        v.note(&actor.email, "submitted", "Sent the application.");
        v.save(tx).await?;
        let settings = Settings::of(tx.records, org).await?;
        let line = format!("{} sent an application to sell in the shop.", v.name);
        crate::notices::desk(
            tx,
            &settings,
            format!("Seller application: {}", v.name),
            vec![line],
            "sellers",
        )
        .await
    })?;
    view(records, org, id).await
}

/* ------------------------------------ the review --------------------------- */

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    /// Lets the seller sell: from pending.
    Approve,
    /// Gives the application back to be completed: from pending.
    Changes,
    /// Says no: from pending or changes.
    Reject,
    /// Stops the seller and hides their products: from approved.
    Suspend,
    /// Lets a suspended seller sell again.
    Reinstate,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Review {
    pub decision: Decision,
    /// What the seller reads; needed for everything except approving.
    #[serde(default)]
    pub note: String,
    /// The shop's commission in percent, set with the approval.
    #[serde(default)]
    pub commission: Option<f64>,
}

pub async fn review(
    records: &Records,
    org: &str,
    id: &str,
    input: &Review,
    actor: &Actor,
) -> ApiResult<Value> {
    let note = clean(&input.note, 1000, "note")?;
    if input.decision != Decision::Approve && note.is_empty() {
        return Err(bad_field("note", "Tell the seller why."));
    }
    let commission = input
        .commission
        .map(|c| basis(c, "commission"))
        .transpose()?;
    let (from, to, subject, line): (&[&str], &str, &str, &str) = match input.decision {
        Decision::Approve => (
            &[PENDING],
            APPROVED,
            "You can sell now",
            "The shop approved your application. You can list products now.",
        ),
        Decision::Changes => (
            &[PENDING],
            CHANGES,
            "Your application needs changes",
            "The shop asks you to change your application. Read what it says, change it and send it again.",
        ),
        Decision::Reject => (
            &[PENDING, CHANGES],
            REJECTED,
            "Your application was not accepted",
            "The shop did not accept your application.",
        ),
        Decision::Suspend => (
            &[APPROVED],
            SUSPENDED,
            "Your selling is stopped",
            "The shop stopped your selling for now. Your products are hidden.",
        ),
        Decision::Reinstate => (
            &[SUSPENDED],
            APPROVED,
            "You can sell again",
            "The shop lets you sell again.",
        ),
    };
    let was = in_tx!(records, org, actor, |tx| {
        let mut v = load(tx, id).await?;
        if !from.contains(&v.status.as_str()) {
            return Err(conflict(format!(
                "A seller that is {} cannot be changed this way.",
                v.status
            )));
        }
        if input.decision == Decision::Approve && v.consent.is_none() {
            return Err(conflict("The seller has not agreed to the terms."));
        }
        let was = v.status.clone();
        v.status = to.to_owned();
        v.visible = matches!(input.decision, Decision::Approve | Decision::Reinstate);
        v.note.clone_from(&note);
        (v.reviewed_by, v.reviewed_at) = (actor.email.clone(), now_ms());
        if let Some(c) = commission {
            v.commission = c;
        }
        v.note(&actor.email, "review", format!("{subject}. {note}").trim());
        v.save(tx).await?;
        let lines = vec![line.to_owned(), note.clone()];
        v.tell(tx, subject, lines).await?;
        Ok(was)
    })?;
    match to {
        SUSPENDED => hold(records, org, id, actor).await?,
        APPROVED if was == SUSPENDED => release(records, org, id, actor).await?,
        _ => {}
    }
    view(records, org, id).await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Change {
    pub name: Option<String>,
    /// The shop's commission in percent.
    pub commission: Option<f64>,
    /// On the shop page or not.
    pub visible: Option<bool>,
    pub staff_note: Option<String>,
    /// The https address of the seller's logo; empty takes it away.
    pub logo: Option<String>,
    /// The words on the seller's page.
    pub about: Option<String>,
}

/// Staff change the commission, the name, whether the shop shows the seller, the logo and words of their page, or their own note.
pub async fn change(
    records: &Records,
    org: &str,
    id: &str,
    input: &Change,
    actor: &Actor,
) -> ApiResult<Value> {
    let commission = input
        .commission
        .map(|c| basis(c, "commission"))
        .transpose()?;
    let name = input
        .name
        .as_deref()
        .map(|n| clean(n, 80, "name"))
        .transpose()?;
    let note = input
        .staff_note
        .as_deref()
        .map(|n| clean(n, 2000, "staffNote"))
        .transpose()?;
    let picture = input.logo.as_deref().map(logo).transpose()?;
    let about = input
        .about
        .as_deref()
        .map(|a| clean(a, 1000, "about"))
        .transpose()?;
    let shown = in_tx!(records, org, actor, |tx| {
        let mut v = load(tx, id).await?;
        if let Some(n) = name.as_deref().filter(|n| !n.is_empty()) {
            let other = doc! { "orgId": org, "key": n.to_lowercase(), "_id": { "$ne": id } };
            if tx.find_one(COLL, other).await?.is_some() {
                return Err(bad_field("name", "Another seller has this name."));
            }
            (v.name, v.key) = (n.to_owned(), n.to_lowercase());
        }
        if let Some(c) = commission {
            if c != v.commission {
                v.note(
                    &actor.email,
                    "commission",
                    format!("Commission is {} percent now.", c as f64 / 100.0),
                );
            }
            v.commission = c;
        }
        if let Some(n) = &note {
            v.staff_note.clone_from(n);
        }
        if let Some(l) = &picture {
            v.profile.logo.clone_from(l);
        }
        if let Some(a) = &about {
            v.profile.about.clone_from(a);
        }
        let before = v.visible;
        if let Some(show) = input.visible {
            if show && !v.live() {
                return Err(conflict("Only an approved seller can be shown."));
            }
            v.visible = show;
        }
        v.save(tx).await?;
        Ok((before, v.visible))
    })?;
    match shown {
        (true, false) => hold(records, org, id, actor).await?,
        (false, true) => release(records, org, id, actor).await?,
        _ => {}
    }
    view(records, org, id).await
}

/// Adds or removes a login of the seller.
pub async fn login(
    records: &Records,
    org: &str,
    id: &str,
    email: &str,
    add: bool,
    actor: &Actor,
) -> ApiResult<Value> {
    let email = email.trim().to_lowercase();
    if !is_email(&email) {
        return Err(bad_field("email", "Enter a full email address."));
    }
    if add {
        if let Some(other) = of_login(records, org, &email).await?
            && other.id != id
        {
            return Err(bad_field("email", "This person belongs to another seller."));
        }
        limit_to_seller(records, org, &email, &actor.email).await?;
    }
    in_tx!(records, org, actor, |tx| {
        let mut v = load(tx, id).await?;
        v.users.retain(|u| *u != email);
        if add {
            v.users.push(email.clone());
        } else if v.users.is_empty() && v.status != REMOVED {
            return Err(conflict("A seller needs at least one login."));
        }
        v.note(
            &actor.email,
            "login",
            format!("{} {email}.", if add { "Added" } else { "Removed" }),
        );
        v.save(tx).await
    })?;
    if !add {
        free(records, org, &email).await?;
    }
    view(records, org, id).await
}

/* ---------------------- how a seller ships and is paid --------------------- */

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct LinkInput {
    /// `shop` (the shop's courier or gateway) or `own`.
    pub mode: String,
    /// Who it is: the courier's or the gateway's name.
    pub name: String,
    /// For a courier: the address of its tracking page, with {awb} where the parcel's number goes.
    pub tracking_url: String,
    /// What staff should know: the name of the connection in Integrations. Never a key or a token.
    pub note: String,
}

fn link_of<'a>(c: &'a mut Connect, which: &str) -> ApiResult<&'a mut Link> {
    match which {
        "courier" => Ok(&mut c.courier),
        "gateway" => Ok(&mut c.gateway),
        _ => Err(bad_field("which", "Use courier or gateway.")),
    }
}

/// The seller says how they ship or are paid. Their own way waits for the shop to look at it.
pub async fn set_link(
    records: &Records,
    org: &str,
    id: &str,
    which: &str,
    input: &LinkInput,
    actor: &Actor,
) -> ApiResult<Value> {
    let (name, url, note) = (
        clean(&input.name, 80, "name")?,
        clean(&input.tracking_url, 300, "trackingUrl")?,
        clean(&input.note, 300, "note")?,
    );
    if !["shop", "own"].contains(&input.mode.as_str()) {
        return Err(bad_field("mode", "Use shop or own."));
    }
    if input.mode == "own" {
        if name.is_empty() {
            return Err(bad_field("name", "Name it."));
        }
        if which == "courier"
            && !url.is_empty()
            && !(url.starts_with("https://") && url.contains("{awb}"))
        {
            return Err(bad_field(
                "trackingUrl",
                "Use an https address with {awb} where the parcel's number goes.",
            ));
        }
    }
    in_tx!(records, org, actor, |tx| {
        let mut v = load(tx, id).await?;
        if !v.live() {
            return Err(conflict("Only an approved seller can change this."));
        }
        let l = link_of(&mut v.connect, which)?;
        let own = input.mode == "own";
        *l = Link {
            mode: input.mode.clone(),
            name: if own { name.clone() } else { String::new() },
            tracking_url: if own { url.clone() } else { String::new() },
            note: if own { note.clone() } else { String::new() },
            status: if own { "review".into() } else { "none".into() },
            answer: String::new(),
            at: now_ms(),
        };
        v.note(
            &actor.email,
            "connect",
            format!("Set {which}: {}.", input.mode),
        );
        v.save(tx).await
    })?;
    view(records, org, id).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LinkDecision {
    Approve,
    Reject,
    /// Takes an approved way away; the seller goes back to the shop's.
    Disconnect,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkAnswer {
    pub decision: LinkDecision,
    #[serde(default)]
    pub note: String,
}

pub async fn answer_link(
    records: &Records,
    org: &str,
    id: &str,
    which: &str,
    input: &LinkAnswer,
    actor: &Actor,
) -> ApiResult<Value> {
    let note = clean(&input.note, 500, "note")?;
    if input.decision != LinkDecision::Approve && note.is_empty() {
        return Err(bad_field("note", "Tell the seller why."));
    }
    in_tx!(records, org, actor, |tx| {
        let mut v = load(tx, id).await?;
        let l = link_of(&mut v.connect, which)?;
        let (from, to) = match input.decision {
            LinkDecision::Approve => ("review", "approved"),
            LinkDecision::Reject => ("review", "rejected"),
            LinkDecision::Disconnect => ("approved", "disconnected"),
        };
        if l.status != from {
            return Err(conflict(format!(
                "A {which} that is {} cannot be changed this way.",
                if l.status.is_empty() {
                    "not set"
                } else {
                    &l.status
                }
            )));
        }
        l.status = to.into();
        l.answer.clone_from(&note);
        l.at = now_ms();
        if to == "disconnected" {
            l.mode = "shop".into();
        }
        v.note(&actor.email, "connect", format!("The {which} was {to}."));
        v.save(tx).await
    })?;
    view(records, org, id).await
}

/// Ends a seller after a removal: no more logins, off the shop page.
pub async fn close(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<()> {
    let users = in_tx!(records, org, actor, |tx| {
        let mut v = load(tx, id).await?;
        let users = std::mem::take(&mut v.users);
        (v.status, v.visible) = (REMOVED.into(), false);
        v.note(&actor.email, "removed", "Left the shop.");
        v.save(tx).await?;
        Ok(users)
    })?;
    for u in users {
        free(records, org, &u).await?;
    }
    Ok(())
}

/* ------------------------------ products of a seller ----------------------- */

/// The ids of the seller's products.
pub async fn product_ids(records: &Records, org: &str, vendor: &str) -> ApiResult<Vec<String>> {
    let found = own::some(records, OWNS, doc! { "orgId": org, "vendor": vendor }, 5000).await?;
    Ok(found
        .iter()
        .filter_map(|d| d.get_str("product").ok().map(str::to_owned))
        .collect())
}

/// Takes the seller's products off the shop page, remembering which were on it.
async fn hold(records: &Records, org: &str, vendor: &str, actor: &Actor) -> ApiResult<()> {
    let ids = product_ids(records, org, vendor).await?;
    let on = doc! { "orgId": org, "_id": { "$in": &ids }, "values.status": "active" };
    let on = own::some(records, products::MODULE, on, 5000).await?;
    let on: Vec<String> = on
        .iter()
        .filter_map(|d| d.get_str("_id").ok().map(str::to_owned))
        .collect();
    for chunk in on.chunks(100) {
        products::set_status(records, org, chunk, "draft", actor).await?;
    }
    let coll = records.db.collection::<Document>(OWNS);
    coll.update_many(
        doc! { "orgId": org, "vendor": vendor },
        doc! { "$set": { "held": false } },
    )
    .await?;
    coll.update_many(
        doc! { "orgId": org, "vendor": vendor, "product": { "$in": &on } },
        doc! { "$set": { "held": true } },
    )
    .await?;
    Ok(())
}

/// Puts back what [`hold`] took off the page.
async fn release(records: &Records, org: &str, vendor: &str, actor: &Actor) -> ApiResult<()> {
    let held = doc! { "orgId": org, "vendor": vendor, "held": true };
    let held = own::some(records, OWNS, held, 5000).await?;
    let ids: Vec<String> = held
        .iter()
        .filter_map(|d| d.get_str("product").ok().map(str::to_owned))
        .collect();
    for chunk in ids.chunks(100) {
        products::set_status(records, org, chunk, "active", actor).await?;
    }
    let coll = records.db.collection::<Document>(OWNS);
    coll.update_many(
        doc! { "orgId": org, "vendor": vendor },
        doc! { "$set": { "held": false } },
    )
    .await?;
    Ok(())
}

/* ---------------------------------- what staff see ------------------------- */

/// A seller with what they sold and what they have listed.
pub async fn view(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let v = get(records, org, id).await?;
    let mut out = v.json(true);
    let all = orders::figures(records, org, Some(id), None).await?;
    out["figures"] = all
        .get(id)
        .map_or_else(|| orders::Figures::default().json(), orders::Figures::json);
    out["products"] = json!(product_ids(records, org, id).await?.len());
    out["rules"] = Rules::of(records, org).await?.json();
    Ok(out)
}

/// The sellers of one status (all when empty), newest first, with their figures.
pub async fn list(records: &Records, org: &str, find: &Find) -> ApiResult<Value> {
    let status = find.status(&STATUSES)?;
    let mut filter = doc! { "orgId": org };
    if let Some(s) = status {
        filter.insert("status", s);
    }
    find.words(&mut filter, &["name", "users", "profile.legalName"]);
    let (items, total): (Vec<Vendor>, u64) = find
        .of(records, COLL, filter, doc! { "createdAt": -1 })
        .await?;
    let figures = orders::figures(records, org, None, None).await?;
    let counts = counts(records, org).await?;
    let items: Vec<Value> = items
        .iter()
        .map(|v| {
            let mut j = v.json(true);
            let f = figures.get(&v.id);
            j["figures"] =
                f.map_or_else(|| orders::Figures::default().json(), orders::Figures::json);
            j["products"] = json!(counts.owned.get(&v.id).copied().unwrap_or(0));
            j
        })
        .collect();
    Ok(json!({ "items": items, "total": total, "counts": counts.by_status }))
}

struct Counts {
    by_status: Value,
    owned: std::collections::HashMap<String, i64>,
}

async fn counts(records: &Records, org: &str) -> ApiResult<Counts> {
    let by = own::rows(
        records,
        COLL,
        vec![
            doc! { "$match": { "orgId": org } },
            doc! { "$group": { "_id": "$status", "n": { "$sum": 1_i64 } } },
        ],
    )
    .await?;
    let mut by_status = serde_json::Map::new();
    for s in STATUSES {
        by_status.insert(s.into(), json!(0));
    }
    for r in &by {
        if let Ok(s) = r.get_str("_id") {
            by_status.insert(s.into(), json!(whole(r, "n")));
        }
    }
    let per = own::rows(
        records,
        OWNS,
        vec![
            doc! { "$match": { "orgId": org } },
            doc! { "$group": { "_id": "$vendor", "n": { "$sum": 1_i64 } } },
        ],
    )
    .await?;
    let owned = per
        .iter()
        .filter_map(|r| Some((r.get_str("_id").ok()?.to_owned(), whole(r, "n"))))
        .collect();
    Ok(Counts {
        by_status: Value::Object(by_status),
        owned,
    })
}

/// Which seller owns each of these products: `(product, vendor)`.
pub async fn owners(
    records: &Records,
    org: &str,
    ids: &[String],
) -> ApiResult<Vec<(String, String)>> {
    let found = own::some(
        records,
        OWNS,
        doc! { "orgId": org, "product": { "$in": ids } },
        5000,
    )
    .await?;
    Ok(found
        .iter()
        .filter_map(|d| {
            Some((
                d.get_str("product").ok()?.to_owned(),
                d.get_str("vendor").ok()?.to_owned(),
            ))
        })
        .collect())
}

pub const LIMIT: i64 = MOST;
