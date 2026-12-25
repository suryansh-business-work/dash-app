//! WhatsApp scenarios: when something happens in another portal (an order ships, an invoice falls due), the person it
//! is about, or numbers of the team, get a template WhatsApp approved. The organization chooses which, with what in
//! its variables, and switches each on or off. One message per scenario, happening and number, however often the event
//! comes; the mail preferences and the sending rules hold as for every message.

use crate::compose::{self, Columns, Compose, Written};
use crate::rules::{self, text};
use crate::{catalogue, outbox, phones, ready, routes};
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::error::{ErrorKind, WriteFailure};
use mongodb::options::IndexOptions;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, MAX_HOPS};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

pub const MODULE: &str = "whatsapp-scenarios";
/// What was written already; a second event of the same happening finds it.
const DONE: &str = "_scenario_messages";
const KEEP: Duration = Duration::from_secs(90 * 24 * 3600);
const MOST: usize = 100;
const NUMBERS: usize = 10;

/// The events of the other portals that can start a scenario.
pub const EVENTS: [&str; 22] = [
    "ecomm.orders.created",
    "ecomm.orders.updated",
    "bookings.bookings.created",
    "bookings.bookings.updated",
    "finance.invoices.created",
    "finance.invoices.updated",
    "support.tickets.created",
    "support.tickets.updated",
    "support.callbacks.created",
    "hr.candidates.updated",
    "ecomm.returns.updated",
    "ecomm.customers.created",
    "ecomm.customers.updated",
    "bookings.waitlist.updated",
    "finance.failed-payments.created",
    "finance.failed-payments.updated",
    "finance.refunds.created",
    "finance.refunds.updated",
    "finance.payouts.updated",
    "finance.withdrawals.updated",
    "finance.transfers.created",
    "finance.transfers.updated",
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum How {
    Text,
    Money,
    Moment,
}

/// Something an event says, under the name a template's variable can use.
#[derive(Debug)]
struct Var {
    key: &'static str,
    label: &'static str,
    sample: &'static str,
    field: &'static str,
    how: How,
}

const fn var(
    key: &'static str,
    label: &'static str,
    field: &'static str,
    sample: &'static str,
) -> Var {
    Var {
        key,
        label,
        sample,
        field,
        how: How::Text,
    }
}

const fn money(key: &'static str, label: &'static str, field: &'static str) -> Var {
    Var {
        how: How::Money,
        ..var(key, label, field, "1250")
    }
}

const fn moment(key: &'static str, label: &'static str, field: &'static str) -> Var {
    Var {
        how: How::Moment,
        ..var(key, label, field, "2026-12-31T08:30:00Z")
    }
}

#[derive(Debug, Clone, Copy)]
enum When {
    Created,
    /// The field holds this value now, and did not before.
    Becomes(&'static str, &'static str),
    /// The field holds one of these now, and did not before. Each of them is a happening of its own.
    BecomesOne(&'static str, &'static [&'static str]),
    /// The field holds something new.
    Changes(&'static str),
    /// The field changed while another holds this value.
    Moves(&'static str, &'static str, &'static str),
}

/// Where the number of the person comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Reach {
    /// The event says it in this field.
    Phone(&'static str),
    /// The event only has an email address, in this field: the number is the one Customers has for it.
    Email(&'static str),
}

/// Something that happens in another portal.
#[derive(Debug)]
pub struct Happening {
    pub id: &'static str,
    /// `<portal>.<module>`
    of: &'static str,
    group: &'static str,
    pub label: &'static str,
    when: When,
    reach: Reach,
    vars: &'static [Var],
}

const ORDER: &[Var] = &[
    var("name", "Customer", "customerName", "Asha"),
    var("number", "Order number", "number", "1042"),
    money("total", "Total", "total"),
    money("due", "Still to pay", "due"),
    money("refunded", "Given back", "refunded"),
    var("courier", "Courier", "courier", "Fast Post"),
    var("tracking", "Tracking number", "trackingNumber", "AB123"),
    var(
        "link",
        "Tracking address",
        "trackingUrl",
        "https://track.example/AB123",
    ),
    var("city", "City", "city", "Pune"),
];
const BOOKING: &[Var] = &[
    var("name", "Guest", "name", "Asha"),
    var("number", "Booking number", "number", "B-204"),
    var("what", "What is booked", "what", "Haircut"),
    moment("when", "When", "startsAt"),
    var("guests", "Guests", "guests", "2"),
    money("price", "Price", "price"),
];
const INVOICE: &[Var] = &[
    var("name", "Customer", "customer", "Asha"),
    var("number", "Invoice number", "number", "INV-31"),
    money("amount", "Amount", "amount"),
    money("due", "Still to pay", "balanceDue"),
    var("date", "Due date", "dueDate", "2026-12-31"),
    var(
        "link",
        "Payment address",
        "paymentUrl",
        "https://pay.example/31",
    ),
];
const TICKET: &[Var] = &[
    var("name", "Customer", "customer", "Asha"),
    var("number", "Ticket number", "ticketNo", "T-88"),
    var("subject", "Subject", "subject", "The zip is broken"),
];
const CALLBACK: &[Var] = &[
    var("name", "Customer", "name", "Asha"),
    var("number", "Request number", "requestNo", "C-12"),
    moment("when", "Wished time", "preferredTime"),
];
const CANDIDATE: &[Var] = &[
    var("name", "Candidate", "name", "Asha"),
    var("job", "Role", "role", "Designer"),
    var("day", "Interview day", "interviewDate", "2026-12-31"),
];

const RETURN: &[Var] = &[
    var("name", "Customer", "customerName", "Asha"),
    var("number", "Return number", "number", "R-17"),
    var("order", "Order number", "orderNumber", "1042"),
    money("amount", "Refund", "refundAmount"),
];
const ACCOUNT: &[Var] = &[
    var("name", "Customer", "name", "Asha"),
    var("city", "City", "city", "Pune"),
];
const PLACE: &[Var] = &[
    var("name", "Guest", "name", "Asha"),
    var("guests", "Guests", "guests", "2"),
    moment("until", "Kept until", "offeredUntil"),
];
const FAILED: &[Var] = &[
    var("name", "Customer", "customer", "Asha"),
    money("amount", "Amount", "amount"),
    var("ticket", "Ticket number", "ticketNo", "T-88"),
    var("reference", "Refund reference", "refundReference", "RF-31"),
];
const REFUND: &[Var] = &[
    var("name", "Customer", "customer", "Asha"),
    var("number", "Refund number", "reference", "RF-31"),
    money("amount", "Amount", "amount"),
    var("payment", "Payment number", "paymentReference", "PAY-7"),
];
const PAYOUT: &[Var] = &[
    var("name", "Paid to", "payee", "Asha"),
    money("asked", "Amount asked for", "amountRequested"),
    money("amount", "Amount approved", "approvedAmount"),
    var("reference", "Bank reference", "payoutReference", "UTR123"),
];
const WITHDRAWAL: &[Var] = &[
    var("name", "Paid to", "payee", "Asha"),
    money("asked", "Amount asked for", "amountRequested"),
    money("amount", "Amount approved", "approvedAmount"),
    var("reason", "Reason", "decisionReason", "All papers are there"),
    var("reference", "Bank reference", "utr", "UTR123"),
];
const TRANSFER: &[Var] = &[
    var("name", "Paid to", "recipient", "Asha"),
    money("amount", "Amount", "amount"),
    var("reason", "What for", "reason", "Travel costs"),
    var("reference", "Bank reference", "utr", "UTR123"),
];

const ORDERS: &str = "ecomm.orders";
const BOOKINGS: &str = "bookings.bookings";
const INVOICES: &str = "finance.invoices";
const TICKETS: &str = "support.tickets";
const CANDIDATES: &str = "hr.candidates";

const fn on(
    id: &'static str,
    (of, group): (&'static str, &'static str),
    label: &'static str,
    when: When,
    (reach, vars): (Reach, &'static [Var]),
) -> Happening {
    Happening {
        id,
        of,
        group,
        label,
        when,
        reach,
        vars,
    }
}

const SHOP: (&str, &str) = (ORDERS, "Orders");
const VISIT: (&str, &str) = (BOOKINGS, "Bookings");
const BILL: (&str, &str) = (INVOICES, "Invoices");
const HELP: (&str, &str) = (TICKETS, "Support");
const HIRING: (&str, &str) = (CANDIDATES, "Applicants");
const BUYER: (Reach, &[Var]) = (Reach::Phone("phone"), ORDER);
const GUEST: (Reach, &[Var]) = (Reach::Phone("phone"), BOOKING);
const PAYER: (Reach, &[Var]) = (Reach::Phone("customerPhone"), INVOICE);
const ASKER: (Reach, &[Var]) = (Reach::Phone("phone"), TICKET);
const APPLICANT: (Reach, &[Var]) = (Reach::Phone("phone"), CANDIDATE);

const SEND_BACK: (&str, &str) = ("ecomm.returns", "Returns");
const CLAIM: (&str, &str) = ("finance.failed-payments", "Payments");
const MONEY_OUT: (&str, &str) = ("finance.withdrawals", "Payouts");
const RETURNER: (Reach, &[Var]) = (Reach::Email("email"), RETURN);
const CLAIMER: (Reach, &[Var]) = (Reach::Email("customerEmail"), FAILED);
const PAYEE: (Reach, &[Var]) = (Reach::Email("payeeEmail"), WITHDRAWAL);

pub static HAPPENINGS: [Happening; 34] = [
    on(
        "order-placed",
        SHOP,
        "An order came in",
        When::Created,
        BUYER,
    ),
    on(
        "order-paid",
        SHOP,
        "An order is paid",
        When::Becomes("paymentStatus", "paid"),
        BUYER,
    ),
    on(
        "order-shipped",
        SHOP,
        "An order is on its way",
        When::Becomes("status", "shipped"),
        BUYER,
    ),
    on(
        "order-out-for-delivery",
        SHOP,
        "An order is out for delivery",
        When::Changes("outForDeliveryAt"),
        BUYER,
    ),
    on(
        "order-refunded",
        SHOP,
        "Money of an order was given back",
        When::BecomesOne("paymentStatus", &["partly-refunded", "refunded"]),
        BUYER,
    ),
    on(
        "order-not-delivered",
        SHOP,
        "An order could not be delivered",
        When::Changes("deliveryFailedAt"),
        BUYER,
    ),
    on(
        "order-delivered",
        SHOP,
        "An order arrived",
        When::Becomes("status", "delivered"),
        BUYER,
    ),
    on(
        "order-cancelled",
        SHOP,
        "An order was cancelled",
        When::Becomes("status", "cancelled"),
        BUYER,
    ),
    on(
        "booking-confirmed",
        VISIT,
        "A booking is confirmed",
        When::Becomes("status", "confirmed"),
        GUEST,
    ),
    on(
        "booking-moved",
        VISIT,
        "A booking has another time",
        When::Moves("startsAt", "status", "confirmed"),
        GUEST,
    ),
    on(
        "booking-cancelled",
        VISIT,
        "A booking was cancelled",
        When::Becomes("status", "cancelled"),
        GUEST,
    ),
    on(
        "booking-completed",
        VISIT,
        "A visit is over",
        When::Becomes("status", "completed"),
        GUEST,
    ),
    on(
        "invoice-sent",
        BILL,
        "An invoice was sent",
        When::Becomes("status", "sent"),
        PAYER,
    ),
    on(
        "invoice-overdue",
        BILL,
        "An invoice is overdue",
        When::Becomes("status", "overdue"),
        PAYER,
    ),
    on(
        "invoice-paid",
        BILL,
        "An invoice is paid",
        When::Becomes("status", "paid"),
        PAYER,
    ),
    on(
        "ticket-opened",
        HELP,
        "A ticket was opened",
        When::Created,
        ASKER,
    ),
    on(
        "ticket-resolved",
        HELP,
        "A ticket is resolved",
        When::Becomes("status", "resolved"),
        ASKER,
    ),
    on(
        "callback-asked",
        ("support.callbacks", "Support"),
        "Somebody asked to be called back",
        When::Created,
        (Reach::Phone("phone"), CALLBACK),
    ),
    on(
        "applicant-interview",
        HIRING,
        "A candidate is invited to an interview",
        When::Becomes("stage", "interview"),
        APPLICANT,
    ),
    on(
        "applicant-interview-moved",
        HIRING,
        "An interview has another day",
        When::Moves("interviewDate", "stage", "interview"),
        APPLICANT,
    ),
    on(
        "applicant-offer",
        HIRING,
        "A candidate gets an offer",
        When::Becomes("stage", "offer"),
        APPLICANT,
    ),
    on(
        "return-approved",
        SEND_BACK,
        "A return is approved",
        When::Becomes("status", "approved"),
        RETURNER,
    ),
    on(
        "return-received",
        SEND_BACK,
        "A return arrived",
        When::Becomes("status", "received"),
        RETURNER,
    ),
    on(
        "return-rejected",
        SEND_BACK,
        "A return is refused",
        When::Becomes("status", "rejected"),
        RETURNER,
    ),
    on(
        "shop-account",
        ("ecomm.customers", "Customers"),
        "A customer made an account in the shop",
        When::Becomes("account", "true"),
        (Reach::Phone("phone"), ACCOUNT),
    ),
    on(
        "waitlist-offered",
        ("bookings.waitlist", "Bookings"),
        "A place came free for somebody on the waiting list",
        When::Changes("offeredUntil"),
        (Reach::Phone("phone"), PLACE),
    ),
    on(
        "ticket-answered",
        HELP,
        "A ticket got its first answer",
        When::Changes("firstResponseAt"),
        ASKER,
    ),
    on(
        "payment-failed",
        CLAIM,
        "A payment failed",
        When::Created,
        CLAIMER,
    ),
    on(
        "payment-claim-decided",
        CLAIM,
        "A failed payment was looked at",
        When::BecomesOne("status", &["approved", "rejected"]),
        CLAIMER,
    ),
    on(
        "refund-paid",
        ("finance.refunds", "Payments"),
        "A refund was paid",
        When::Becomes("status", "refunded"),
        (Reach::Email("customerEmail"), REFUND),
    ),
    on(
        "payout-paid",
        ("finance.payouts", "Payouts"),
        "A payout was paid",
        When::Becomes("status", "paid"),
        (Reach::Email("payeeEmail"), PAYOUT),
    ),
    on(
        "withdrawal-decided",
        MONEY_OUT,
        "A withdrawal was approved or refused",
        When::BecomesOne("status", &["approved", "partially-approved", "rejected"]),
        PAYEE,
    ),
    on(
        "withdrawal-paid",
        MONEY_OUT,
        "A withdrawal was paid",
        When::Becomes("status", "paid"),
        PAYEE,
    ),
    on(
        "transfer-paid",
        ("finance.transfers", "Payouts"),
        "A transfer was paid",
        When::Becomes("status", "paid"),
        (Reach::Email("recipientEmail"), TRANSFER),
    ),
];

pub fn find(id: &str) -> Option<&'static Happening> {
    HAPPENINGS.iter().find(|h| h.id == id)
}

impl Happening {
    /// Is this what the event says? Then the step that makes it one happening of its record.
    fn step(&self, ev: &Envelope, values: &Map<String, Value>) -> Option<String> {
        let action = ev.kind.strip_prefix(self.of)?.strip_prefix('.')?;
        if !ev.kind.starts_with(&format!("{}.", ev.source)) {
            return None;
        }
        let is = |k: &str, v: &str| match values.get(k) {
            Some(Value::Bool(b)) => b.to_string() == v,
            _ => text(values, k) == v,
        };
        let changed = |k: &str| {
            let all = ev.data["changed"].as_array();
            all.is_some_and(|all| all.iter().any(|c| c == k))
        };
        match (self.when, action) {
            (When::Created, "created") => Some(self.id.to_owned()),
            (When::Becomes(k, v), "created") if is(k, v) => Some(self.id.to_owned()),
            (When::Becomes(k, v), "updated") if is(k, v) && changed(k) => Some(self.id.to_owned()),
            (When::BecomesOne(k, all), "created" | "updated")
                if all.contains(&text(values, k).as_str())
                    && (action == "created" || changed(k)) =>
            {
                Some(format!("{}:{}", self.id, text(values, k)))
            }
            (When::Changes(k), "updated") if changed(k) && !is(k, "") => {
                Some(format!("{}:{}", self.id, text(values, k)))
            }
            // The first time belongs to what confirms it.
            (When::Moves(k, state, v), "updated")
                if changed(k) && !changed(state) && is(state, v) && !is(k, "") =>
            {
                Some(format!("{}:{}", self.id, text(values, k)))
            }
            _ => None,
        }
    }

    /// Its values by name, each with a sample.
    pub fn samples(&self, currency: &str) -> Columns {
        let one = |v: &Var| (v.key.to_owned(), shown(v.how, v.sample, currency));
        self.vars.iter().map(one).collect()
    }

    fn read(&self, values: &Map<String, Value>, currency: &str) -> Columns {
        self.vars
            .iter()
            .filter_map(|v| {
                let said = match values.get(v.field)? {
                    Value::Number(n) => n.to_string(),
                    _ => text(values, v.field),
                };
                (!said.trim().is_empty())
                    .then(|| (v.key.to_owned(), shown(v.how, said.trim(), currency)))
            })
            .collect()
    }

    fn json(&self, currency: &str) -> Value {
        let vars: Vec<Value> = self
            .vars
            .iter()
            .map(|v| json!({ "key": v.key, "label": v.label, "sample": shown(v.how, v.sample, currency) }))
            .collect();
        json!({
            "id": self.id, "group": self.group, "label": self.label, "vars": vars,
            "ready": ready::shown(self, currency), "byEmail": matches!(self.reach, Reach::Email(_)),
        })
    }
}

/// A value the way a person reads it.
fn shown(how: How, raw: &str, currency: &str) -> String {
    match (how, raw.split_once('T'), raw.parse::<f64>()) {
        (How::Money, _, Ok(n)) => format!("{n:.2} {currency}").replace(".00 ", " "),
        (How::Moment, Some((day, time)), _) => {
            format!("{day} {} UTC", time.chars().take(5).collect::<String>())
        }
        _ => raw.to_owned(),
    }
}

#[derive(
    Debug, Default, Clone, Serialize, Deserialize, portal_engine::mcp::schemars::JsonSchema,
)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct Scenario {
    pub name: String,
    /// What starts it: an id of `happenings` in list_whatsapp_scenarios.
    pub event: String,
    pub enabled: bool,
    /// The id of an approved template of the provider (list_provider_templates).
    pub template: String,
    /// What goes into the template's variables, by their name: text, and {{name}} for what the event says.
    pub vars: BTreeMap<String, String>,
    /// The https address of the file of the template's header, when it shows one.
    pub media_url: String,
    /// person: whom it is about (default). team: the numbers below.
    pub audience: String,
    /// Up to 10 numbers with their country code, separated by commas or lines.
    pub numbers: String,
}

impl Scenario {
    pub fn of(r: &RecordView) -> Self {
        let t = |k: &str| text(&r.values, k);
        Self {
            name: t("name"),
            event: t("event"),
            enabled: rules::flag(&r.values, "enabled"),
            template: t("template"),
            vars: serde_json::from_str(&t("vars")).unwrap_or_default(),
            media_url: t("mediaUrl"),
            audience: t("audience"),
            numbers: t("numbers"),
        }
    }

    fn message(&self) -> Compose {
        Compose {
            channel: "whatsapp".into(),
            approved: self.template.clone(),
            vars: self.vars.clone(),
            media_url: self.media_url.clone(),
            ..Compose::default()
        }
    }

    fn team(&self) -> bool {
        self.audience == "team"
    }
}

pub async fn ensure(records: &Records) -> Result<(), String> {
    let forget = IndexOptions::builder().expire_after(KEEP).build();
    let index = IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(forget)
        .build();
    let coll = records.db.collection::<Document>(DONE);
    coll.create_index(index).await.map_err(|e| e.to_string())?;
    Ok(())
}

/// Does the template show a picture above its text?
async fn pictured(records: &Records, org: &str, template: &str) -> ApiResult<bool> {
    let t = records.get(org, catalogue::MODULE, template).await?;
    Ok(t.is_some_and(|t| text(&t.values, "header") == "image"))
}

/// The message of a scenario with what is known, and what keeps it from being sent.
async fn write(
    records: &Records,
    org: &str,
    s: &Scenario,
    known: &Columns,
) -> ApiResult<(Written, FieldErrors)> {
    let mut message = s.message();
    if message.media_url.trim().is_empty() && pictured(records, org, &s.template).await? {
        message.media_url = ready::picture(records, org).await?;
    }
    let mut w = compose::write(records, org, &message, Some(known)).await?;
    let mut errors = FieldErrors::new();
    for (k, why) in std::mem::take(&mut w.errors) {
        let field = if k == "approved" {
            "template".to_owned()
        } else {
            k
        };
        errors.insert(field, why);
    }
    if !w.open.is_empty() {
        let why = format!("Nothing is known for {}", w.open.join(", "));
        errors.insert("vars".into(), why);
    }
    if text(&w.values, "category") == "authentication" {
        let why = "A template for codes is sent by the sign-in codes only".to_owned();
        errors.insert("template".into(), why);
    }
    Ok((w, errors))
}

/// What is wrong with a scenario, and its message with sample values.
async fn check(
    records: &Records,
    org: &str,
    s: &Scenario,
) -> ApiResult<(Option<Written>, FieldErrors)> {
    let mut errors = FieldErrors::new();
    let Some(h) = find(&s.event) else {
        errors.insert("event".into(), "Choose what starts it".into());
        return Ok((None, errors));
    };
    if s.team() {
        let all = outbox::people(&s.numbers);
        let wrong = all
            .iter()
            .any(|n| compose::person_key("whatsapp", n).is_none());
        if all.is_empty() || all.len() > NUMBERS || wrong {
            let why = "Enter 1 to 10 numbers with their country code";
            errors.insert("numbers".into(), why.into());
        }
    } else if !matches!(s.audience.as_str(), "" | "person") {
        errors.insert("audience".into(), "Choose who gets it".into());
    }
    if s.template.trim().is_empty() {
        errors.insert("template".into(), "Choose an approved template".into());
        return Ok((None, errors));
    }
    let known = h.samples(&records.currency(org));
    let (w, wrong) = match write(records, org, s, &known).await {
        Ok(done) => done,
        Err(e) if e.status == axum::http::StatusCode::NOT_FOUND => {
            errors.insert("template".into(), e.message);
            return Ok((None, errors));
        }
        Err(e) => return Err(e),
    };
    errors.extend(wrong);
    Ok((Some(w), errors))
}

/// What it would look like with sample values. Nothing is saved or sent.
pub async fn preview(records: &Records, org: &str, s: &Scenario) -> ApiResult<Value> {
    let (w, errors) = check(records, org, s).await?;
    let (shown, warnings) = w.map_or((Value::Null, Vec::new()), |w| (w.preview, w.warnings));
    Ok(json!({ "preview": shown, "errors": errors, "warnings": warnings }))
}

/// How many messages a scenario wrote, and when the last one was.
async fn tally(records: &Records, org: &str, id: &str) -> ApiResult<(u64, Option<String>)> {
    let mine = doc! { "orgId": org, "source": { "$gte": format!("scenario:{id}:"), "$lt": format!("scenario:{id};") } };
    let coll = records.coll("messages");
    let count = coll.count_documents(mine.clone()).await?;
    let last = coll.find_one(mine).sort(doc! { "createdAt": -1 }).await?;
    Ok((count, last.map(|d| RecordView::from_doc(&d).created_at)))
}

/// Every scenario with how it did, and what can start one.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let mut items = Vec::new();
    for r in records.all(org, MODULE, &Map::new()).await? {
        let (sent, last) = tally(records, org, &r.id).await?;
        let mut v = json!(Scenario::of(&r));
        for (k, x) in [
            ("id", json!(r.id)),
            ("version", json!(r.version)),
            ("templateName", json!(text(&r.values, "templateName"))),
            ("waiting", ready::waiting(records, org, &r).await?),
            ("sent", json!(sent)),
            ("lastAt", json!(last)),
            ("updatedAt", json!(r.updated_at)),
            ("updatedBy", json!(r.updated_by)),
        ] {
            v[k] = x;
        }
        items.push(v);
    }
    items.sort_by_key(|v| v["name"].as_str().unwrap_or_default().to_lowercase());
    let currency = records.currency(org);
    let happenings: Vec<Value> = HAPPENINGS.iter().map(|h| h.json(&currency)).collect();
    let picture = ready::picture(records, org).await?;
    Ok(json!({ "items": items, "happenings": happenings, "picture": picture }))
}

/// Saves a scenario: a new one, or (`id`, with the version that was read) a changed one. One that is switched on has
/// to be complete.
pub async fn save(
    records: &Records,
    org: &str,
    id: Option<(&str, Option<i64>)>,
    s: &Scenario,
    actor: &Actor,
) -> ApiResult<Value> {
    let (w, mut errors) = check(records, org, s).await?;
    let name = s.name.trim();
    if !s.enabled {
        // It may wait for a template, but not for a name or a start.
        errors.retain(|k, _| k == "event" || k == "audience");
    }
    if name.is_empty() || name.chars().count() > 120 {
        errors.insert(
            "name".into(),
            "Give it a name of at most 120 characters".into(),
        );
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let values = json!({
        "name": name, "event": s.event, "enabled": s.enabled, "template": s.template.trim(),
        "templateName": w.map(|w| text(&w.values, "template")).unwrap_or_default(),
        "vars": json!(s.vars).to_string(), "mediaUrl": s.media_url.trim(),
        "audience": if s.team() { "team" } else { "person" }, "numbers": s.numbers.trim(),
    });
    let mut values = values.as_object().cloned().unwrap_or_default();
    let Some((id, version)) = id else {
        if records.all(org, MODULE, &Map::new()).await?.len() >= MOST {
            return Err(routes::refuse("An organization has at most 100 scenarios."));
        }
        records.create(org, MODULE, &values, None, actor).await?;
        return list(records, org).await;
    };
    let now = get(records, org, id).await?;
    let version = version.unwrap_or(now.version);
    // While no other template is chosen it still waits for its own.
    if s.template.trim().is_empty() {
        for k in ["waitsFor", "templateName"] {
            values.insert(k.into(), json!(text(&now.values, k)));
        }
    }
    match records
        .update(org, MODULE, id, &values, version, actor)
        .await?
    {
        Outcome::Done(_) => list(records, org).await,
        Outcome::NotFound => Err(ApiError::not_found("No such scenario.")),
        Outcome::Conflict(now) => Err(ApiError::conflict(now.json())),
    }
}

async fn get(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, MODULE, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("No such scenario."))
}

pub async fn delete(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<Value> {
    get(records, org, id).await?;
    records
        .set_deleted(org, MODULE, id, true, None, actor)
        .await?;
    list(records, org).await
}

fn known_already(e: &mongodb::error::Error) -> bool {
    matches!(&*e.kind, ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == 11000)
}

/// Takes one message on, once. False when it was written before.
async fn taken(records: &Records, key: &str) -> ApiResult<bool> {
    let row = doc! { "_id": key, "at": DateTime::now() };
    match records
        .db
        .collection::<Document>(DONE)
        .insert_one(row)
        .await
    {
        Ok(_) => Ok(true),
        Err(e) if known_already(&e) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Something happened in another portal: every scenario that waits for it writes its messages.
pub async fn handle(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(values) = ev.data["values"].as_object() else {
        return Ok(());
    };
    let id = ev.data["id"].as_str().unwrap_or_default();
    // A trial order of a shop is nobody's order.
    if id.is_empty() || ev.hops >= MAX_HOPS || rules::flag(values, "test") {
        return Ok(());
    }
    let org = &ev.org_id;
    let currency = records.currency(org);
    for h in &HAPPENINGS {
        let Some(step) = h.step(ev, values) else {
            continue;
        };
        let waiting = json!({ "event": h.id, "enabled": true });
        let waiting = waiting.as_object().cloned().unwrap_or_default();
        for r in records.all(org, MODULE, &waiting).await? {
            let s = Scenario::of(&r);
            let to = if s.team() {
                outbox::people(&s.numbers)
            } else {
                vec![match h.reach {
                    Reach::Phone(k) => text(values, k),
                    Reach::Email(k) => phones::of(records, org, &text(values, k)).await?,
                }]
            };
            for one in to {
                let Some(digits) = compose::person_key("whatsapp", &one) else {
                    continue;
                };
                let source = format!("scenario:{}:{}:{id}:{step}:{digits}", r.id, h.of);
                if !taken(records, &format!("{org}|{source}")).await? {
                    continue;
                }
                let known = h.read(values, &currency);
                tell(records, ev, &r, &s, (&one, &source), &known).await?;
            }
        }
    }
    Ok(())
}

/// Writes one message into the outbox; one that cannot be sent stays in the log with the reason.
async fn tell(
    records: &Records,
    ev: &Envelope,
    r: &RecordView,
    s: &Scenario,
    (to, source): (&str, &str),
    known: &Columns,
) -> ApiResult<()> {
    let org = &ev.org_id;
    let (mut values, why) = match write(records, org, s, known).await {
        Ok((w, errors)) => {
            let why: Vec<String> = errors.into_values().collect();
            (w.values, why.join(". "))
        }
        Err(e) => {
            let bare = json!({ "channel": "whatsapp", "category": "transactional", "body": s.name,
                "template": text(&r.values, "templateName") });
            (bare.as_object().cloned().unwrap_or_default(), e.message)
        }
    };
    let status = if why.is_empty() { "queued" } else { "failed" };
    for (k, v) in [
        ("recipient", json!(to)),
        ("status", json!(status)),
        ("error", json!(why)),
        ("origin", json!("automation")),
    ] {
        values.insert(k.into(), v);
    }
    outbox::prepare(records, org, None, &mut values).await?;
    let actor = Actor {
        email: "scenarios@communications".into(),
        hops: ev.hops + 1,
    };
    let saved = records
        .create(org, "messages", &values, Some(source.to_owned()), &actor)
        .await;
    if let Err(e) = saved {
        // Nothing was written, so the event may come again.
        records
            .db
            .collection::<Document>(DONE)
            .delete_one(doc! { "_id": format!("{org}|{source}") })
            .await?;
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, changed: Value, values: Value) -> Envelope {
        let source = kind.split('.').next().unwrap().to_owned();
        let data = json!({ "id": "r1", "title": "x", "changed": changed, "values": values });
        Envelope::new(kind, &source, "acme", "asha@acme.com", 0, data)
    }

    fn steps(ev: &Envelope) -> Vec<String> {
        let values = ev.data["values"].as_object().unwrap();
        HAPPENINGS
            .iter()
            .filter_map(|h| h.step(ev, values))
            .collect()
    }

    #[test]
    fn knows_what_happened() {
        let shipped = json!({ "status": "shipped" });
        let none: [&str; 0] = [];
        let at = |k: &str, c: Value, v: &Value| steps(&ev(k, c, v.clone()));
        assert_eq!(
            at("ecomm.orders.updated", json!(["status"]), &shipped),
            ["order-shipped"]
        );
        assert_eq!(at("ecomm.orders.updated", json!(["note"]), &shipped), none);
        let mut missed = shipped.clone();
        missed["deliveryFailedAt"] = json!("2026-12-24T10:00:00Z");
        assert_eq!(
            at("ecomm.orders.updated", json!(["deliveryFailedAt"]), &missed),
            ["order-not-delivered:2026-12-24T10:00:00Z"]
        );
        assert_eq!(at("ecomm.orders.updated", json!(["note"]), &missed), none);
        assert_eq!(
            at(
                "ecomm.orders.created",
                json!([]),
                &json!({ "paymentStatus": "paid" })
            ),
            ["order-placed", "order-paid"]
        );
        let booked = json!({ "status": "confirmed", "startsAt": "2026-12-31T08:30:00Z" });
        assert_eq!(
            at(
                "bookings.bookings.updated",
                json!(["status", "startsAt"]),
                &booked
            ),
            ["booking-confirmed"]
        );
        assert_eq!(
            at("bookings.bookings.updated", json!(["startsAt"]), &booked),
            ["booking-moved:2026-12-31T08:30:00Z"]
        );
        assert_eq!(
            at("ecomm.orders.deleted", json!(["status"]), &shipped),
            none
        );
        // Only the portal itself says what happens there.
        let mut forged = ev("ecomm.orders.updated", json!(["status"]), shipped);
        forged.source = "marketing".into();
        assert_eq!(steps(&forged), none);
    }

    #[test]
    fn knows_each_step_of_money_and_accounts() {
        let at = |k: &str, c: Value, v: Value| steps(&ev(k, c, v));
        assert_eq!(
            at(
                "finance.withdrawals.updated",
                json!(["status"]),
                json!({ "status": "partially-approved" })
            ),
            ["withdrawal-decided:partially-approved"]
        );
        // Part of the money first and the rest later are two happenings of one order.
        for step in ["partly-refunded", "refunded"] {
            let v = json!({ "paymentStatus": step });
            assert_eq!(
                at("ecomm.orders.updated", json!(["paymentStatus"]), v.clone()),
                [format!("order-refunded:{step}")]
            );
            assert!(at("ecomm.orders.updated", json!(["note"]), v).is_empty());
        }
        assert_eq!(
            at(
                "ecomm.customers.updated",
                json!(["account"]),
                json!({ "account": true })
            ),
            ["shop-account"]
        );
        assert!(
            at(
                "ecomm.customers.created",
                json!([]),
                json!({ "account": false })
            )
            .is_empty()
        );
    }

    #[test]
    fn a_happening_is_built_as_it_is_read() {
        let all: &'static [Var] = Box::leak(Box::new([
            var("name", "Customer", "customerName", "Asha"),
            money("due", "Still to pay", "due"),
            moment("when", "When", "startsAt"),
        ]));
        let h = on(
            "late",
            (ORDERS, "Orders"),
            "An order is late",
            When::Becomes("status", "late"),
            (Reach::Phone("phone"), all),
        );
        assert_eq!(
            (h.id, h.of, h.reach),
            ("late", "ecomm.orders", Reach::Phone("phone"))
        );
        let late = json!({ "status": "late", "customerName": "Ravi", "due": 12.5, "startsAt": "2026-12-31T08:30:00Z" });
        let ev = ev("ecomm.orders.updated", json!(["status"]), late.clone());
        let values = late.as_object().unwrap();
        assert_eq!(h.step(&ev, values).as_deref(), Some("late"));
        let said: Vec<String> = h.read(values, "EUR").into_values().collect();
        assert_eq!(said, ["12.50 EUR", "Ravi", "2026-12-31 08:30 UTC"]);
        assert_eq!(h.samples("EUR")["due"], "1250 EUR");
    }

    #[test]
    fn every_start_is_heard_and_complete() {
        for h in &HAPPENINGS {
            assert!(EVENTS.iter().any(|e| e.starts_with(h.of)), "{}", h.id);
            assert_eq!(h.samples("INR").len(), h.vars.len());
            // The field of the module holds the same choices.
            let choice = format!("{{ \"value\": \"{}\", \"label\": \"{}\" }}", h.id, h.label);
            assert!(
                include_str!("../../portal.json").contains(&choice),
                "{choice}"
            );
            assert_eq!(
                HAPPENINGS.iter().filter(|x| x.id == h.id).count(),
                1,
                "{}",
                h.id
            );
        }
    }

    #[test]
    fn writes_values_for_people() {
        assert_eq!(shown(How::Money, "1250", "INR"), "1250 INR");
        assert_eq!(shown(How::Money, "12.5", "USD"), "12.50 USD");
        assert_eq!(
            shown(How::Moment, "2026-12-31T08:30:00Z", ""),
            "2026-12-31 08:30 UTC"
        );
        assert_eq!(shown(How::Moment, "soon", ""), "soon");
        let h = find("order-placed").unwrap();
        let v = json!({ "customerName": "Asha", "total": 10, "city": "", "number": "7" });
        let read = h.read(v.as_object().unwrap(), "EUR");
        assert_eq!(read.len(), 3);
        assert_eq!(read["total"], "10 EUR");
    }
}
