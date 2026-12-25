//! How an organization's documents look and behave: its business details, numbering, tax rates, payment terms,
//! reminders, and the words of each kind of document (`_doc_settings`, one per organization). [`Paper`] is one
//! document ready to show: the web page, the customer's link and the PDF all draw the same one.

use crate::billing::{self, Line, TaxLine, TaxRate};
use crate::rules::{self, text};
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

const COLL: &str = "_doc_settings";

/// The kinds of document whose words can be changed, with their first heading.
pub const KINDS: &[(&str, &str, &str)] = &[
    ("invoice", "Invoice", ""),
    ("receipt", "Payment receipt", "RECEIPT"),
    ("payout-partner", "Partner payment", "PAYMENT STATEMENT"),
    ("payout-supplier", "Supplier payment", "PAYMENT STATEMENT"),
    ("payout-affiliate", "Affiliate payment", "PAYMENT STATEMENT"),
    (
        "payout-contractor",
        "Contractor payment",
        "PAYMENT STATEMENT",
    ),
    ("payout-other", "Other payment", "PAYMENT STATEMENT"),
];

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Default)]
#[serde(default)]
pub struct Template {
    pub heading: String,
    pub terms: String,
    pub footer: String,
    /// The email's own words, before the facts and the link.
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DocSettings {
    pub business_name: String,
    pub address: String,
    pub support_email: String,
    pub support_phone: String,
    pub invoice_prefix: String,
    /// The month numbers start again in (1 to 12); 0 never starts again.
    pub year_start_month: u32,
    pub number_digits: usize,
    pub payment_terms_days: i64,
    pub tax_inclusive: bool,
    pub round_total: bool,
    pub tax_rates: Vec<TaxRate>,
    pub pay_instructions: String,
    /// Each issued invoice gets a page at the payment gateway.
    pub pay_online: bool,
    pub reminders_on: bool,
    /// Days from the due date (below 0 is before it).
    pub reminder_days: Vec<i64>,
    pub notify_payees: bool,
    pub templates: BTreeMap<String, Template>,
}

impl Default for DocSettings {
    fn default() -> Self {
        Self {
            business_name: String::new(),
            address: String::new(),
            support_email: String::new(),
            support_phone: String::new(),
            invoice_prefix: "INV".into(),
            year_start_month: 4,
            number_digits: 4,
            payment_terms_days: 15,
            tax_inclusive: false,
            round_total: false,
            tax_rates: Vec::new(),
            pay_instructions: String::new(),
            pay_online: false,
            reminders_on: false,
            reminder_days: vec![-3, 1, 7, 15],
            notify_payees: true,
            templates: BTreeMap::new(),
        }
    }
}

/// The organization's tax registration, as the finance settings keep it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TaxId {
    pub name: String,
    pub registered: bool,
    pub number: String,
    pub pct: f64,
}

impl TaxId {
    pub fn of(finance: &Map<String, Value>) -> Self {
        Self {
            name: text(finance, "taxName").unwrap_or_else(|| "Tax".into()),
            registered: rules::flag(finance, "gstRegistered") == Some(true),
            number: text(finance, "gstin").unwrap_or_default(),
            pct: rules::number(finance, "gstPct"),
        }
    }

    /// "GST number", "VAT number".
    pub fn label(&self) -> String {
        format!("{} number", self.name)
    }
}

impl DocSettings {
    /// The rates to choose from: the organization's own, or the one from its tax registration.
    pub fn rates(&self, tax: &TaxId) -> Vec<TaxRate> {
        if !self.tax_rates.is_empty() || !tax.registered || tax.pct <= 0.0 {
            return self.tax_rates.clone();
        }
        vec![TaxRate {
            id: "standard".into(),
            name: tax.name.clone(),
            pct: tax.pct,
            parts: Vec::new(),
        }]
    }

    /// The words of a kind of document, with the shipped heading where none was written.
    pub fn template(&self, kind: &str, tax: &TaxId) -> Template {
        let mut t = self.templates.get(kind).cloned().unwrap_or_default();
        if t.heading.trim().is_empty() {
            t.heading = match KINDS.iter().find(|(k, _, _)| *k == kind) {
                Some((_, _, heading)) if !heading.is_empty() => (*heading).to_owned(),
                _ if tax.registered => "TAX INVOICE".into(),
                _ => "INVOICE".into(),
            };
        }
        t
    }

    /// The series a day's invoices are numbered in, and how its numbers begin: `INV/2627/` when numbers start again
    /// every year, `INV-` when they do not.
    pub fn series(&self, day: &str) -> (String, String) {
        let prefix = self.invoice_prefix.trim();
        let (year, month) = portal_engine::calendar::parse_month(day.get(..7).unwrap_or_default())
            .unwrap_or((2026, 1));
        match self.year_start_month {
            0 => (format!("invoice:{prefix}"), format!("{prefix}-")),
            1 => (
                format!("invoice:{prefix}:{year}"),
                format!("{prefix}/{year}/"),
            ),
            start => {
                let first = if month >= start { year } else { year - 1 };
                let label = format!("{:02}{:02}", first % 100, (first + 1) % 100);
                (
                    format!("invoice:{prefix}:{first}"),
                    format!("{prefix}/{label}/"),
                )
            }
        }
    }

    /// What is wrong with settings about to be saved.
    pub fn check(&self) -> FieldErrors {
        let mut e = FieldErrors::new();
        let mut say = |key: &str, why: &str| {
            e.entry(key.to_owned()).or_insert_with(|| why.to_owned());
        };
        for (key, value, max) in [
            ("businessName", &self.business_name, 200),
            ("address", &self.address, 600),
            ("supportEmail", &self.support_email, 200),
            ("supportPhone", &self.support_phone, 40),
            ("payInstructions", &self.pay_instructions, 2000),
        ] {
            if value.chars().count() > max {
                say(key, &format!("At most {max} characters."));
            }
        }
        if !self.support_email.trim().is_empty() && !is_email(&self.support_email) {
            say("supportEmail", "Enter an email address.");
        }
        let p = self.invoice_prefix.trim();
        if p.is_empty() || p.len() > 12 || !p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            say(
                "invoicePrefix",
                "Use 1 to 12 letters, digits or dashes (INV).",
            );
        }
        if self.year_start_month > 12 {
            say("yearStartMonth", "Choose a month.");
        }
        if !(3..=8).contains(&self.number_digits) {
            say("numberDigits", "Choose 3 to 8 digits.");
        }
        if !(0..=365).contains(&self.payment_terms_days) {
            say("paymentTermsDays", "Enter 0 to 365 days.");
        }
        if self.reminder_days.len() > 8
            || self.reminder_days.iter().any(|d| !(-60..=180).contains(d))
        {
            say(
                "reminderDays",
                "Up to 8 days, from 60 before to 180 after the due date.",
            );
        }
        if self.reminders_on && self.reminder_days.is_empty() {
            say("reminderDays", "Say on which days to remind.");
        }
        if self.tax_rates.len() > 30 {
            say("taxRates", "At most 30 tax rates.");
        }
        let mut seen = BTreeSet::new();
        for (i, r) in self.tax_rates.iter().enumerate() {
            let at = |f: &str| format!("taxRates.{i}.{f}");
            if r.name.trim().is_empty() || r.name.chars().count() > 60 {
                say(&at("name"), "Name the rate (up to 60 characters).");
            }
            if !(0.0..=100.0).contains(&r.pct) {
                say(&at("pct"), "Enter a percentage from 0 to 100.");
            }
            if !seen.insert(r.id.as_str()) {
                say(&at("name"), "This rate is in the list twice.");
            }
            let parts: f64 = r.parts.iter().map(|p| p.pct).sum();
            if r.parts.len() > 4
                || r.parts
                    .iter()
                    .any(|p| p.name.trim().is_empty() || p.pct <= 0.0)
            {
                say(
                    &at("parts"),
                    "Up to 4 parts, each with a name and a percentage.",
                );
            } else if !r.parts.is_empty() && (parts - r.pct).abs() > 0.0005 {
                say(&at("parts"), "The parts must add up to the rate.");
            }
        }
        for (kind, t) in &self.templates {
            if !KINDS.iter().any(|(k, _, _)| k == kind) {
                say("templates", "Not a kind of document.");
            }
            for (f, v, max) in [
                ("heading", &t.heading, 60),
                ("terms", &t.terms, 4000),
                ("footer", &t.footer, 300),
                ("note", &t.note, 2000),
            ] {
                if v.chars().count() > max {
                    say(
                        &format!("templates.{kind}.{f}"),
                        &format!("At most {max} characters."),
                    );
                }
            }
        }
        e
    }
}

pub fn is_email(s: &str) -> bool {
    let s = s.trim();
    s.len() <= 200
        && !s.contains(char::is_whitespace)
        && s.split_once('@')
            .is_some_and(|(a, b)| !a.is_empty() && b.contains('.') && !b.ends_with('.'))
}

/// The organization's document settings and their version (0: never saved).
pub async fn load(records: &Records, org: &str) -> ApiResult<(DocSettings, i64)> {
    let coll: Collection<Document> = records.db.collection(COLL);
    let Some(d) = coll.find_one(doc! { "_id": org }).await? else {
        return Ok((DocSettings::default(), 0));
    };
    let s = d
        .get_str("body")
        .ok()
        .and_then(|b| serde_json::from_str(b).ok())
        .unwrap_or_default();
    Ok((s, d.get_i64("version").unwrap_or(0)))
}

/// Saves them over `version`; a version that is no longer the stored one answers 409.
pub async fn save(
    records: &Records,
    org: &str,
    mut s: DocSettings,
    version: i64,
    by: &str,
) -> ApiResult<i64> {
    for r in &mut s.tax_rates {
        if r.id.trim().is_empty() {
            r.id = portal_engine::seal::token(6);
        }
    }
    s.reminder_days.sort_unstable();
    s.reminder_days.dedup();
    let e = s.check();
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    let coll: Collection<Document> = records.db.collection(COLL);
    let body = serde_json::to_string(&s).map_err(|e| ApiError::internal(&e))?;
    let next = version + 1;
    let res = coll
        .update_one(
            doc! { "_id": org, "version": version },
            doc! { "$set": { "body": body, "version": next, "updatedBy": by } },
        )
        .upsert(version == 0)
        .await;
    match res {
        Ok(r) if r.matched_count == 1 || r.upserted_id.is_some() => Ok(next),
        Err(e) if !crate::locks::is_duplicate(&e) => Err(e.into()),
        _ => {
            let (now, version) = load(records, org).await?;
            Err(ApiError::conflict(
                json!({ "settings": now, "version": version }),
            ))
        }
    }
}

// ---- One document ----

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Party {
    pub name: String,
    pub address: String,
    pub email: String,
    pub phone: String,
    pub tax_label: String,
    pub tax_number: String,
}

/// A document ready to show.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Paper {
    pub heading: String,
    pub number: String,
    pub status: String,
    pub issue_date: String,
    pub due_date: String,
    pub reference: String,
    /// The state the supply is made in, for a GST invoice.
    pub place_of_supply: String,
    pub currency: String,
    pub from: Party,
    pub to: Party,
    pub lines: Vec<Line>,
    pub inclusive: bool,
    pub subtotal: f64,
    pub discount: f64,
    pub taxes: Vec<TaxLine>,
    pub round_off: f64,
    pub total: f64,
    pub paid: f64,
    pub balance: f64,
    pub pay_instructions: String,
    pub payment_url: String,
    pub notes: String,
    pub terms: String,
    pub footer: String,
}

/// What an issued invoice keeps of the business as it was that day.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Issuer {
    pub heading: String,
    pub party: Party,
    pub currency: String,
    pub pay_instructions: String,
    pub footer: String,
}

/// Everything a document is made with.
pub struct Desk {
    pub docs: DocSettings,
    pub tax: TaxId,
    pub currency: String,
    pub org_name: String,
}

impl Desk {
    /// `finance` are the organization's finance settings with their defaults.
    pub async fn open(
        records: &Records,
        org: &str,
        finance: &Map<String, Value>,
    ) -> ApiResult<Self> {
        let name = records
            .db
            .collection::<Document>(portal_engine::tenancy::ORGS)
            .find_one(doc! { "_id": org })
            .await?
            .and_then(|d| d.get_str("name").ok().map(str::to_owned))
            .unwrap_or_else(|| org.to_owned());
        Ok(Self {
            docs: load(records, org).await?.0,
            tax: TaxId::of(finance),
            currency: records.currency(org),
            org_name: name,
        })
    }

    pub fn business(&self) -> String {
        let name = self.docs.business_name.trim();
        if name.is_empty() {
            self.org_name.clone()
        } else {
            name.to_owned()
        }
    }

    pub fn issuer(&self, kind: &str) -> Issuer {
        let t = self.docs.template(kind, &self.tax);
        Issuer {
            heading: t.heading,
            party: Party {
                name: self.business(),
                address: self.docs.address.trim().to_owned(),
                email: self.docs.support_email.trim().to_owned(),
                phone: self.docs.support_phone.trim().to_owned(),
                tax_label: self.tax.label(),
                tax_number: if self.tax.registered {
                    self.tax.number.clone()
                } else {
                    String::new()
                },
            },
            currency: self.currency.clone(),
            pay_instructions: self.docs.pay_instructions.trim().to_owned(),
            footer: t.footer,
        }
    }
}

/// An invoice as a document: an issued one with the business details it was issued with, a draft with today's.
pub fn invoice_paper(r: &RecordView, desk: &Desk) -> Paper {
    let v = &r.values;
    let t = |k: &str| text(v, k).unwrap_or_default();
    let n = |k: &str| rules::number(v, k);
    let issuer: Issuer = v
        .get("issuer")
        .and_then(Value::as_str)
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_else(|| desk.issuer("invoice"));
    let terms = text(v, "terms").unwrap_or_else(|| desk.docs.template("invoice", &desk.tax).terms);
    Paper {
        heading: issuer.heading,
        number: t("number"),
        status: t("status"),
        issue_date: t("issueDate"),
        due_date: t("dueDate"),
        reference: t("reference"),
        place_of_supply: crate::gst::state_label(&t("placeOfSupply")),
        currency: issuer.currency,
        to: Party {
            name: t("customer"),
            address: t("billingAddress"),
            email: t("customerEmail"),
            phone: t("customerPhone"),
            tax_label: issuer.party.tax_label.clone(),
            tax_number: t("customerTaxId"),
        },
        from: issuer.party,
        lines: billing::lines_of(v.get("items")),
        inclusive: rules::flag(v, "taxInclusive") == Some(true),
        subtotal: n("subtotal"),
        discount: n("discount"),
        taxes: billing::taxes_of(v.get("taxBreakdown")),
        round_off: n("roundOff"),
        total: n("amount"),
        paid: n("amountPaid"),
        balance: n("balanceDue"),
        pay_instructions: issuer.pay_instructions,
        payment_url: t("paymentUrl"),
        notes: t("notes"),
        terms,
        footer: issuer.footer,
    }
}

/// A sum that moved, for [`sum_paper`].
pub struct Sum<'a> {
    pub number: &'a str,
    pub day: &'a str,
    pub what: &'a str,
    pub amount: f64,
}

/// A one-line document about a sum that moved: a receipt to a customer, a statement to a payee.
pub fn sum_paper(desk: &Desk, kind: &str, to: Party, s: &Sum<'_>) -> Paper {
    let i = desk.issuer(kind);
    let t = desk.docs.template(kind, &desk.tax);
    Paper {
        heading: i.heading,
        number: s.number.to_owned(),
        status: "paid".into(),
        issue_date: s.day.to_owned(),
        currency: i.currency,
        from: i.party,
        to,
        lines: vec![Line {
            description: s.what.to_owned(),
            quantity: 1.0,
            unit_price: s.amount,
            amount: s.amount,
            ..Line::default()
        }],
        subtotal: s.amount,
        total: s.amount,
        paid: s.amount,
        terms: t.terms,
        footer: i.footer,
        ..Paper::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::billing::TaxPart;

    #[test]
    fn numbers_start_again_with_the_business_year() {
        let mut s = DocSettings::default();
        assert_eq!(s.series("2026-12-19").1, "INV/2627/");
        assert_eq!(s.series("2027-03-31").0, s.series("2026-04-01").0);
        assert_ne!(s.series("2027-04-01").0, s.series("2027-03-31").0);
        assert_eq!(s.series("2099-12-01").1, "INV/9900/");
        s.year_start_month = 1;
        assert_eq!(s.series("2026-12-19").1, "INV/2026/");
        s.year_start_month = 0;
        assert_eq!(
            s.series("bad"),
            ("invoice:INV".to_owned(), "INV-".to_owned())
        );
    }

    #[test]
    fn says_what_is_wrong_with_settings() {
        assert!(DocSettings::default().check().is_empty());
        let rate = |id: &str, name: &str, pct: f64, parts: Vec<(&str, f64)>| TaxRate {
            id: id.into(),
            name: name.into(),
            pct,
            parts: parts
                .into_iter()
                .map(|(n, p)| TaxPart {
                    name: n.into(),
                    pct: p,
                })
                .collect(),
        };
        let long = Template {
            heading: "x".repeat(61),
            ..Template::default()
        };
        let bad = DocSettings {
            address: "x".repeat(601),
            support_email: "nope".into(),
            invoice_prefix: "a b".into(),
            year_start_month: 13,
            number_digits: 2,
            payment_terms_days: 400,
            reminders_on: true,
            reminder_days: vec![],
            tax_rates: vec![
                rate("a", "", 120.0, vec![]),
                rate("a", "Two", 18.0, vec![("C", 9.0), ("S", 8.0)]),
                rate("b", "Three", 5.0, vec![("", 5.0)]),
            ],
            templates: BTreeMap::from([
                ("poster".to_owned(), Template::default()),
                ("receipt".to_owned(), long),
            ]),
            ..DocSettings::default()
        };
        let e = bad.check();
        for key in [
            "address",
            "supportEmail",
            "invoicePrefix",
            "yearStartMonth",
            "numberDigits",
            "paymentTermsDays",
            "reminderDays",
            "taxRates.0.name",
            "taxRates.0.pct",
            "taxRates.1.name",
            "taxRates.1.parts",
            "taxRates.2.parts",
            "templates",
            "templates.receipt.heading",
        ] {
            assert!(e.contains_key(key), "{key}: {e:?}");
        }
        let far = DocSettings {
            reminder_days: vec![500],
            tax_rates: vec![TaxRate::default(); 31],
            ..DocSettings::default()
        };
        assert!(far.check().contains_key("reminderDays") && far.check().contains_key("taxRates"));
    }

    #[test]
    fn rates_and_headings_follow_the_registration() {
        let none = TaxId::default();
        let vat = TaxId {
            name: "VAT".into(),
            registered: true,
            number: "GB1".into(),
            pct: 20.0,
        };
        let s = DocSettings::default();
        assert!(s.rates(&none).is_empty());
        assert_eq!(
            (s.rates(&vat)[0].name.as_str(), s.rates(&vat)[0].pct),
            ("VAT", 20.0)
        );
        assert_eq!(s.template("invoice", &none).heading, "INVOICE");
        assert_eq!(s.template("invoice", &vat).heading, "TAX INVOICE");
        assert_eq!(s.template("receipt", &vat).heading, "RECEIPT");
        assert_eq!(vat.label(), "VAT number");
        let own = DocSettings {
            tax_rates: vec![TaxRate::default()],
            ..DocSettings::default()
        };
        assert_eq!(own.rates(&vat), vec![TaxRate::default()]);
        assert!(is_email("a@b.co") && !is_email("a@b"));
        assert!(!is_email("a b@c.co") && !is_email("@b.co"));
    }
}
