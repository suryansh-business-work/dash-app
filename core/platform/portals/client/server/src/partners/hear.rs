//! What other portals say about partners, kept in this portal's own copies:
//!
//! | Event | Kept |
//! | --- | --- |
//! | `admin.partner-forms.snapshot` | The application form, the words and the documents to give ([`super::FORMS`]) |
//! | `admin.partner-accounts.snapshot` | Who may sign in for which partner ([`super::ACCOUNTS`]) |
//! | `admin.partner-answers.created` | An answer or a decision about a case, which the person gets by email |
//! | `finance.payouts.*`, `finance.withdrawals.*` | Money on its way to a partner, by the payee's email |
//! | `legal.policies.*`, `support.faqs.*` | What a partner may read: published policies, shown answers for everyone |

use super::cases::{self, get};
use super::letters::{self, Letter};
use super::{ACCOUNTS, FORMS, Form, MONEY, READING, coll};
use chrono::DateTime;
use mongodb::bson::{Document, doc, to_bson};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde_json::{Value, json};

const FORM: &str = "admin.partner-forms.snapshot";
const ACCOUNT: &str = "admin.partner-accounts.snapshot";
const ANSWER: &str = "admin.partner-answers.created";
const MONEY_MODULES: [&str; 2] = ["payouts", "withdrawals"];

pub const BINDINGS: [&str; 7] = [
    FORM,
    ACCOUNT,
    ANSWER,
    "finance.payouts.*",
    "finance.withdrawals.*",
    "legal.policies.*",
    "support.faqs.*",
];

/// When it was said, in milliseconds: events can come out of order.
fn said_at(ev: &Envelope) -> i64 {
    DateTime::parse_from_rfc3339(&ev.occurred_at).map_or(0, |t| t.timestamp_millis())
}

/// Keeps `row` under `id` unless something newer is there.
async fn keep(
    records: &Records,
    name: &str,
    id: &str,
    at: i64,
    mut row: Document,
) -> ApiResult<()> {
    let rows = coll(records, name);
    row.insert("at", at);
    row.insert("_id", id);
    let older = doc! { "_id": id, "at": { "$lte": at } };
    if rows.replace_one(older, &row).await?.matched_count == 0
        && rows.find_one(doc! { "_id": id }).await?.is_none()
    {
        rows.insert_one(row).await?;
    }
    Ok(())
}

fn word<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default().trim()
}

/// The organization a snapshot is about: it stands in the data, as no person did anything.
fn org_of(ev: &Envelope) -> &str {
    ev.data["org"].as_str().unwrap_or(&ev.org_id)
}

async fn form(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let form: Form = serde_json::from_value(ev.data["values"].clone())
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let form = to_bson(&form).map_err(|e| ApiError::internal(&e))?;
    let org = org_of(ev);
    let row = doc! { "orgId": org, "form": form };
    keep(records, FORMS, org, said_at(ev), row).await
}

async fn account(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = &ev.data["values"];
    let id = word(v, "partner");
    if id.is_empty() {
        return Ok(());
    }
    let list = |k: &str| -> Vec<String> {
        let all = v[k].as_array().into_iter().flatten();
        all.filter_map(Value::as_str).map(str::to_owned).collect()
    };
    let emails: Vec<String> = list("emails").iter().map(|e| e.to_lowercase()).collect();
    let row = doc! {
        "orgId": org_of(ev), "partner": id, "name": word(v, "name"), "kinds": list("kinds"), "active": v["active"] == true,
        "emails": emails,
    };
    let key = format!("{}:{id}", org_of(ev));
    keep(records, ACCOUNTS, &key, said_at(ev), row).await
}

/// Tells the person what the team wrote or decided.
fn letter(case: &portal_engine::records::RecordView, said: &Value, form: &Form) -> Letter {
    let title = get(case, "title").to_owned();
    let inside = !get(case, "partner").is_empty();
    let (subject, first) = match word(said, "status") {
        "approved" => ("Approved", format!("“{title}” is approved.")),
        "declined" => ("Not approved", format!("“{title}” was not approved.")),
        "waiting" => (
            "We have a question",
            format!("We need an answer from you about “{title}”."),
        ),
        "closed" => ("Answered", format!("Your request “{title}” is done.")),
        _ => (
            "A message for you",
            format!("There is a message about “{title}”."),
        ),
    };
    let sign_in = if inside && get(case, "kind") == "application" && form.area {
        format!(
            "Sign in with {}. Without an account yet, make one with this address first.",
            get(case, "email")
        )
    } else {
        String::new()
    };
    let link = if inside {
        ("Open my page", "/partner".to_owned())
    } else {
        (
            "Open my application",
            format!("/apply/{}", word(said, "org")),
        )
    };
    Letter {
        kind: "answer",
        subject: subject.into(),
        lines: vec![first, word(said, "text").to_owned(), sign_in],
        link: (!inside || form.area).then_some(link),
    }
}

async fn answer(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let org = &ev.org_id;
    let mut said = ev.data["values"].clone();
    let mut now = None;
    // Somebody may be writing at the same moment: read it again then.
    for _ in 0..5 {
        let Some(case) = records.get(org, cases::MODULE, word(&said, "case")).await? else {
            return Ok(());
        };
        now = cases::answered(records, org, &case, &said, ev.hops).await?;
        if now.is_some() {
            break;
        }
    }
    let now = now.ok_or_else(|| ApiError::bad_request("This request kept changing."))?;
    let form = super::form_of(records, org).await.unwrap_or_default();
    said["org"] = json!(org);
    // Taking a case up for review is nothing to write about.
    if word(&said, "text").is_empty() && word(&said, "status") == "in-review" {
        return Ok(());
    }
    letters::send(records, org, get(&now, "email"), letter(&now, &said, &form)).await
}

async fn money(records: &Records, ev: &Envelope, module: &str) -> ApiResult<()> {
    let (Some(id), v) = (ev.data["id"].as_str(), &ev.data["values"]) else {
        return Ok(());
    };
    let key = format!("{}:{module}:{id}", ev.org_id);
    let email = word(v, "payeeEmail").to_lowercase();
    let gone = ev.kind.ends_with(".deleted");
    let number = |k: &str| v[k].as_f64().unwrap_or(0.0);
    // Account numbers, notes and the team's reasons stay in Finance.
    let row = doc! {
        "orgId": &ev.org_id, "kind": module, "email": if gone { "" } else { &email }, "about": word(v, "description"),
        "from": word(v, "periodStart"), "to": word(v, "periodEnd"), "asked": number("amountRequested"),
        "approved": number("approvedAmount"), "status": word(v, "status"), "dueOn": word(v, "dueOn"),
        "paidAt": word(v, "paidAt"),
        "reference": if module == "payouts" { word(v, "payoutReference") } else { word(v, "utr") },
        "made": word(v, "statusAt"),
    };
    keep(records, MONEY, &key, said_at(ev), row).await
}

async fn reading(records: &Records, ev: &Envelope, policy: bool) -> ApiResult<()> {
    let (Some(id), v) = (ev.data["id"].as_str(), &ev.data["values"]) else {
        return Ok(());
    };
    let shown = if policy {
        word(v, "status") == "published"
    } else {
        v["active"] == true && word(v, "audience").is_empty()
    };
    let row = doc! {
        "orgId": &ev.org_id, "kind": if policy { "policy" } else { "faq" },
        "shown": shown && !ev.kind.ends_with(".deleted"),
        "title": word(v, if policy { "title" } else { "question" }), "text": word(v, if policy { "content" } else { "answer" }),
        "topic": if policy { "" } else { word(v, "topic") }, "since": word(v, "effectiveDate"), "order": v["sortOrder"].as_f64().unwrap_or(0.0),
    };
    let key = format!("{}:{}:{id}", ev.org_id, ev.source);
    keep(records, READING, &key, said_at(ev), row).await
}

/// Keeps what an event says; false when it is not about partners.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<bool> {
    let parts: Vec<&str> = ev.kind.split('.').collect();
    match (ev.kind.as_str(), parts.as_slice()) {
        (FORM, _) => form(records, ev).await?,
        (ACCOUNT, _) => account(records, ev).await?,
        (ANSWER, _) => answer(records, ev).await?,
        (_, ["finance", module, _]) if MONEY_MODULES.contains(module) => {
            money(records, ev, module).await?;
        }
        (_, ["legal", "policies", _]) => reading(records, ev, true).await?,
        (_, ["support", "faqs", _]) => reading(records, ev, false).await?,
        _ => return Ok(false),
    }
    Ok(true)
}
