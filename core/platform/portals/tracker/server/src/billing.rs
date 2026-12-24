//! Billing by project: hours with the rates an organization gives its people and projects, in its own currency, and how
//! much of a project's budget they use. A project's rate wins over the person's.

use crate::claims;
use crate::people::{self, Grant, Viewer};
use crate::store::{DAYS, HOUR, MINUTE, RATES, all, coll, flag, float, int, now, text};
use crate::{hours, settings};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use portal_engine::writes;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct RateInput {
    /// `person` and `project`: what a client pays. `pay`: what the person earns.
    pub kind: String,
    /// The address or the project's id.
    pub id: String,
    /// An hour's price; none takes it away.
    pub rate: Option<f64>,
    /// Is the project's time billed at all?
    pub billable: Option<bool>,
    pub budget_hours: Option<f64>,
    pub budget_amount: Option<f64>,
}

impl RateInput {
    fn problems(&self) -> FieldErrors {
        let mut out = FieldErrors::new();
        if !matches!(self.kind.as_str(), "person" | "project" | "pay") {
            out.insert("kind".into(), "Use person, project or pay.".into());
        }
        for (field, value, most) in [
            ("rate", self.rate, 1_000_000.0),
            ("budgetHours", self.budget_hours, 1_000_000.0),
            ("budgetAmount", self.budget_amount, 1_000_000_000_000.0),
        ] {
            if value.is_some_and(|v| !(0.0..=most).contains(&v)) {
                out.insert(field.into(), "Use a number from 0 up.".into());
            }
        }
        out
    }
}

/// What an hour costs, per person and per project.
#[derive(Default)]
struct Rates(HashMap<(String, String), Document>);

impl Rates {
    async fn load(records: &Records, org: &str) -> ApiResult<Self> {
        let rows = all(
            &records.db,
            RATES,
            doc! { "org": org },
            doc! { "_id": 1 },
            10_000,
        )
        .await?;
        Ok(Self(
            rows.into_iter()
                .map(|d| ((text(&d, "kind"), text(&d, "id")), d))
                .collect(),
        ))
    }

    fn of(&self, kind: &str, id: &str) -> Option<&Document> {
        self.0.get(&(kind.to_owned(), id.to_owned()))
    }

    fn number(&self, kind: &str, id: &str, k: &str) -> Option<f64> {
        self.of(kind, id).and_then(|d| float(d, k))
    }

    /// Time without a project is nobody's to pay.
    fn billable(&self, project: &str) -> bool {
        !project.is_empty()
            && self
                .of("project", project)
                .is_none_or(|d| d.get_bool("billable").unwrap_or(true))
    }

    fn hour(&self, project: &str, email: &str) -> Option<f64> {
        self.number("project", project, "rate")
            .or_else(|| self.number("person", email, "rate"))
    }
}

fn cents(amount: f64) -> f64 {
    (amount * 100.0).round() / 100.0
}

/// Hours with two decimals, as an invoice writes them.
pub fn in_hours(ms: i64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    cents(ms as f64 / HOUR as f64)
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub email: String,
    pub name: String,
    pub ms: i64,
    pub rate: Option<f64>,
    pub amount: f64,
    /// What an hour earns the person; only with the list of rates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pay: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// Empty for time without a project.
    pub id: String,
    pub name: String,
    pub client: String,
    pub people: Vec<Share>,
    pub ms: i64,
    pub billable: bool,
    /// Some of the time has no rate yet.
    pub unpriced: bool,
    pub rate: Option<f64>,
    pub amount: f64,
    pub budget_hours: Option<f64>,
    pub budget_amount: Option<f64>,
    /// Since the project began.
    pub used_ms: i64,
    pub used_amount: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bill {
    pub currency: String,
    pub projects: Vec<Project>,
    pub ms: i64,
    pub billable_ms: i64,
    pub amount: f64,
    pub rates: Vec<Share>,
}

/// Time per project and person between two days: recorded and approved away from the computer.
async fn worked(
    records: &Records,
    org: &str,
    from: &str,
    to: &str,
) -> ApiResult<BTreeMap<(String, String), i64>> {
    let pipeline = [
        doc! { "$match": { "org": org, "day": { "$gte": from, "$lte": to } } },
        doc! { "$unwind": "$projects" },
        doc! { "$group": { "_id": { "email": "$email", "project": "$projects.id" }, "ms": { "$sum": "$projects.activeMs" } } },
    ];
    let rows: Vec<Document> = coll(&records.db, DAYS)
        .aggregate(pipeline)
        .await?
        .try_collect()
        .await?;
    let mut out = BTreeMap::new();
    for d in &rows {
        let id = d.get_document("_id").cloned().unwrap_or_default();
        *out.entry((text(&id, "project"), text(&id, "email")))
            .or_insert(0) += int(d, "ms");
    }
    for (email, project, minutes) in claims::approved(records, org, from, to).await? {
        *out.entry((project, email)).or_insert(0) += minutes * MINUTE;
    }
    Ok(out)
}

/// Everything that was ever worked on each project, and its budget in hours.
pub async fn used(records: &Records, org: &str) -> ApiResult<HashMap<String, (i64, Option<f64>)>> {
    let rates = Rates::load(records, org).await?;
    let mut out: HashMap<String, (i64, Option<f64>)> = HashMap::new();
    for ((project, _), ms) in
        worked(records, org, &claims::beginning(), &claims::latest_day()).await?
    {
        let budget = rates.number("project", &project, "budgetHours");
        out.entry(project).or_insert((0, budget)).0 += ms;
    }
    for ((kind, id), d) in &rates.0 {
        if kind == "project" {
            out.entry(id.clone())
                .or_insert((0, float(d, "budgetHours")));
        }
    }
    Ok(out)
}

/// Names and clients of the organization's projects, also of those in the trash.
pub async fn names(records: &Records, org: &str) -> ApiResult<HashMap<String, (String, String)>> {
    let rows: Vec<Document> = records
        .coll("projects")
        .find(doc! { "orgId": org })
        .limit(10_000)
        .await?
        .try_collect()
        .await?;
    let row = |d: &Document| {
        let v = d.get_document("values").cloned().unwrap_or_default();
        (text(d, "_id"), (text(&v, "name"), text(&v, "client")))
    };
    Ok(rows.iter().map(row).collect())
}

/// What a range costs, per project and person. Rates are for owners and admins only.
pub async fn bill(records: &Records, v: &Viewer, from: &str, to: &str) -> ApiResult<Bill> {
    v.must_own()?;
    let org = v.org.as_str();
    let rates = Rates::load(records, org).await?;
    let called: HashMap<String, String> = people::list(records, org, doc! {})
        .await?
        .iter()
        .map(|g| (g.email.clone(), g.called()))
        .collect();
    let names = names(records, org).await?;
    let amount = |project: &str, email: &str, ms: i64| {
        let rate = rates
            .hour(project, email)
            .filter(|_| rates.billable(project));
        #[allow(clippy::cast_precision_loss)]
        cents(rate.unwrap_or(0.0) * ms as f64 / HOUR as f64)
    };
    let mut projects: BTreeMap<String, Project> = BTreeMap::new();
    for ((id, email), ms) in worked(records, org, from, to)
        .await?
        .into_iter()
        .filter(|(_, ms)| *ms > 0)
    {
        let p = projects.entry(id.clone()).or_insert_with(|| Project {
            id: id.clone(),
            ..Project::default()
        });
        let share = Share {
            name: called.get(&email).cloned().unwrap_or_else(|| email.clone()),
            rate: rates.hour(&id, &email).filter(|_| rates.billable(&id)),
            amount: amount(&id, &email, ms),
            email,
            ms,
            pay: None,
        };
        p.ms += ms;
        p.amount = cents(p.amount + share.amount);
        p.unpriced |= share.rate.is_none();
        p.people.push(share);
    }
    // A project with a budget is shown even when nobody worked on it.
    let planned = rates.0.iter().filter(|((kind, _), d)| {
        kind == "project"
            && (float(d, "budgetHours").is_some() || float(d, "budgetAmount").is_some())
    });
    for ((_, id), _) in planned {
        projects.entry(id.clone()).or_insert_with(|| Project {
            id: id.clone(),
            ..Project::default()
        });
    }
    for ((id, email), ms) in
        worked(records, org, &claims::beginning(), &claims::latest_day()).await?
    {
        if let Some(p) = projects.get_mut(&id) {
            p.used_ms += ms;
            p.used_amount = cents(p.used_amount + amount(&id, &email, ms));
        }
    }
    for p in projects.values_mut() {
        let (name, client) = names.get(&p.id).cloned().unwrap_or_default();
        p.name = name;
        p.client = client;
        p.billable = rates.billable(&p.id);
        p.unpriced &= p.billable;
        p.rate = rates.number("project", &p.id, "rate");
        p.budget_hours = rates.number("project", &p.id, "budgetHours");
        p.budget_amount = rates.number("project", &p.id, "budgetAmount");
        p.people.sort_by_key(|s| std::cmp::Reverse(s.ms));
    }
    let mut projects: Vec<Project> = projects.into_values().collect();
    projects.sort_by_key(|p| {
        (
            p.id.is_empty(),
            std::cmp::Reverse(p.ms),
            p.name.to_lowercase(),
        )
    });
    let person = |(email, name): (&String, &String)| Share {
        email: email.clone(),
        name: name.clone(),
        rate: rates.number("person", email, "rate"),
        pay: rates.number("pay", email, "rate"),
        ..Share::default()
    };
    let mut people: Vec<Share> = called.iter().map(person).collect();
    people.sort_by_key(|s| s.name.to_lowercase());
    Ok(Bill {
        currency: currency(records, org).await?,
        ms: projects.iter().map(|p| p.ms).sum(),
        billable_ms: projects.iter().filter(|p| p.billable).map(|p| p.ms).sum(),
        amount: cents(projects.iter().map(|p| p.amount).sum()),
        projects,
        rates: people,
    })
}

async fn currency(records: &Records, org: &str) -> ApiResult<String> {
    let (s, _) = settings::read(records, org).await?;
    Ok(if s.billing.currency.is_empty() {
        records.currency(org)
    } else {
        s.billing.currency
    })
}

/// What somebody earned with the hours between two days. No rate: the organization does not use this for them.
#[derive(Debug, Clone, Serialize)]
pub struct Earned {
    pub currency: String,
    pub rate: Option<f64>,
    pub ms: i64,
    pub amount: f64,
}

pub async fn earned(
    records: &Records,
    org: &str,
    g: &Grant,
    from: &str,
    to: &str,
) -> ApiResult<Earned> {
    let rate = Rates::load(records, org)
        .await?
        .number("pay", &g.email, "rate");
    let ms = if rate.is_some() {
        let days = hours::range(from, to)?;
        let sheet = hours::Sheet::load(records, org, std::slice::from_ref(g), days).await?;
        hours::total(&sheet.lines(g)).worked_ms
    } else {
        0
    };
    #[allow(clippy::cast_precision_loss)]
    let amount = cents(rate.unwrap_or(0.0) * ms as f64 / HOUR as f64);
    Ok(Earned {
        currency: currency(records, org).await?,
        rate,
        ms,
        amount,
    })
}

/// The same for a viewer: pay is between the person and the organization's owners and admins.
pub async fn earnings(
    records: &Records,
    v: &Viewer,
    g: &Grant,
    from: &str,
    to: &str,
) -> ApiResult<Option<Earned>> {
    if !v.all && v.email != g.email {
        return Ok(None);
    }
    let found = earned(records, &v.org, g, from, to).await?;
    Ok(Some(found).filter(|e| e.rate.is_some()))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvoiceInput {
    pub project: String,
    pub from: String,
    pub to: String,
}

/// Asks Finance for a draft invoice over a project's time: the record's event carries what Finance needs. One project
/// and period is asked for once; deleting the record makes room for another, and so does Finance when it cancels or
/// deletes the invoice (`invoices`).
pub async fn invoice(records: &Records, v: &Viewer, input: &InvoiceInput) -> ApiResult<Value> {
    hours::range(&input.from, &input.to)?;
    let bill = bill(records, v, &input.from, &input.to).await?;
    let p = bill
        .projects
        .iter()
        .find(|p| !p.id.is_empty() && p.id == input.project)
        .ok_or_else(|| ApiError::not_found("Nobody worked on this project in these days."))?;
    let say = |why: &str| ApiError::bad_request(why);
    if p.client.trim().is_empty() {
        return Err(say("Write the client on the project first."));
    }
    if p.unpriced {
        return Err(say("Some of these hours have no rate yet. Set it first."));
    }
    if p.amount <= 0.0 {
        return Err(say("There is nothing to bill in these days."));
    }
    let same = doc! {
        "orgId": &v.org, "deletedAt": Bson::Null, "values.project": &p.id, "values.from": &input.from, "values.to": &input.to,
        // What Finance cancelled or threw away bills nothing: the time may be asked for again.
        "values.status": { "$nin": ["cancelled", "deleted"] },
    };
    if records
        .coll("invoice-requests")
        .find_one(same)
        .await?
        .is_some()
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "Finance was asked for this invoice already. See “Invoice drafts”.",
        ));
    }
    let values = json!({
        "client": p.client, "projectName": p.name, "project": p.id, "from": input.from, "to": input.to, "hours": in_hours(p.ms),
        "amount": p.amount, "currency": bill.currency, "askedBy": v.email, "status": "asked",
        "reference": format!("{}, {} to {} ({})", p.name, input.from, input.to, bill.currency),
    });
    let Value::Object(values) = values else {
        return Err(ApiError::internal(&"no values"));
    };
    let made = writes::create(records, &v.org, "invoice-requests", values, &v.email).await?;
    Ok(json!({ "id": made.id }))
}

/// What an hour earns somebody, for the Employee portal: that person sees there what their hours earned.
pub const PAY: &str = "tracker.pay-rates.updated";

async fn tell_pay(records: &Records, org: &str, email: &str, rate: Option<f64>) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let values =
        json!({ "employee": email, "rate": rate, "currency": currency(records, org).await? });
    let data = json!({ "id": email, "title": "", "values": values });
    let ev = Envelope::new(PAY, "tracker", org, "system@tracker", 0, data);
    coll(&records.db, OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// Every rate again, for an Employee portal that starts.
pub async fn tell_all_pay(records: &Records) -> ApiResult<()> {
    let filter = doc! { "kind": "pay" };
    for d in all(&records.db, RATES, filter, doc! { "_id": 1 }, 100_000).await? {
        tell_pay(
            records,
            &text(&d, "org"),
            &text(&d, "id"),
            float(&d, "rate"),
        )
        .await?;
    }
    Ok(())
}

/// Saves what an hour of a person or project costs, and a project's budget.
pub async fn save_rate(records: &Records, v: &Viewer, input: &RateInput) -> ApiResult<Value> {
    v.must_own()?;
    let problems = input.problems();
    if !problems.is_empty() {
        return Err(ApiError::invalid(problems));
    }
    let known = if input.kind == "project" {
        names(records, &v.org).await?.contains_key(&input.id)
    } else {
        people::find(records, &v.org, &input.id).await?.is_some()
    };
    if !known {
        return Err(ApiError::not_found(
            "There is no such person or project (any more).",
        ));
    }
    let number = |n: Option<f64>| n.map_or(Bson::Null, Bson::Double);
    let set = doc! {
        "org": &v.org, "kind": &input.kind, "id": &input.id, "rate": number(input.rate), "billable": input.billable.unwrap_or(true),
        "budgetHours": number(input.budget_hours), "budgetAmount": number(input.budget_amount), "by": &v.email, "at": now(),
    };
    let id = format!("{}|{}|{}", v.org, input.kind, input.id);
    coll(&records.db, RATES)
        .update_one(doc! { "_id": id }, doc! { "$set": &set })
        .upsert(true)
        .await?;
    if input.kind == "pay" {
        tell_pay(records, &v.org, &input.id, input.rate).await?;
    }
    Ok(
        json!({ "kind": input.kind, "id": input.id, "rate": input.rate, "billable": flag(&set, "billable") }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rates(rows: &[(&str, &str, Document)]) -> Rates {
        Rates(
            rows.iter()
                .map(|(kind, id, d)| (((*kind).to_owned(), (*id).to_owned()), d.clone()))
                .collect(),
        )
    }

    #[test]
    fn a_projects_rate_wins_over_the_persons() {
        let r = rates(&[
            ("person", "a@x.test", doc! { "rate": 40.0 }),
            ("project", "p", doc! { "rate": 100.0 }),
            ("project", "free", doc! { "billable": false, "rate": 90.0 }),
        ]);
        assert_eq!(r.hour("p", "a@x.test"), Some(100.0));
        assert_eq!(r.hour("q", "a@x.test"), Some(40.0));
        assert_eq!(r.hour("q", "b@x.test"), None);
        assert!(r.billable("q") && !r.billable("free") && !r.billable(""));
    }

    #[test]
    fn amounts_have_two_decimals() {
        assert!((in_hours(5 * 60_000) - 0.08).abs() < 1e-9);
        assert!((cents(1.006 * 3.0) - 3.02).abs() < 1e-9);
        let odd = RateInput {
            kind: "thing".into(),
            rate: Some(-1.0),
            budget_hours: Some(f64::NAN),
            ..RateInput::default()
        };
        assert_eq!(odd.problems().len(), 3);
    }
}
