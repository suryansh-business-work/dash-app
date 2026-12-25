//! What other portals say about partners, kept in this portal's own copies:
//!
//! | Event | Kept |
//! | --- | --- |
//! | `admin.partner-forms.snapshot` | The application form, the words and the documents to give ([`super::FORMS`]) |
//! | `admin.partner-accounts.snapshot` | Who may sign in for which partner ([`super::ACCOUNTS`]) |
//! | `admin.partner-answers.created` | An answer or a decision about a case, which the person gets by email |
//! | `finance.payouts.*`, `finance.withdrawals.*` | Money on its way to a partner, by the payee's email |
//! | `finance.payee-wallets.snapshot` | What one address may take out, the smallest amount and the accounts |
//! | `finance.withdrawal-requests.updated` | What became of a withdrawal somebody asked for here |
//! | `website.gig-setup.snapshot` | Whether partners may post gigs, and the kinds of work |
//! | `website.gig-posts.snapshot` | What became of a gig somebody posted here, and who is interested ([`super::gigs`]) |
//! | `legal.policies.*`, `support.faqs.*` | What a partner may read: published policies, shown answers for everyone |
//! | `bookings.bookings.*`, `bookings.resources.*`, `bookings.events.*` | Bookings of a partner's people, without who booked ([`super::bookings`]) |
//! | `communications.otp-logs.*` | Whether a phone number was proven ([`super::phones`]) |
//! | `support.settings.*` | Whether the organization's help page has learning videos |

use super::cases::{self, get};
use super::letters::{self, Letter};
use super::withdraw::Account as PayAccount;
use super::{ACCOUNTS, FORMS, Form, GIG_SETUP, MONEY, READING, WALLETS, WITHDRAWALS, coll, gigs};
use super::{agreements, bookings, phones};
use chrono::DateTime;
use mongodb::bson::{Document, doc, to_bson};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::mcp_access::hash;
use portal_engine::records::Records;
use serde_json::{Value, json};

const FORM: &str = "admin.partner-forms.snapshot";
const ACCOUNT: &str = "admin.partner-accounts.snapshot";
const ANSWER: &str = "admin.partner-answers.created";
const WALLET: &str = "finance.payee-wallets.snapshot";
const WITHDRAWAL: &str = "finance.withdrawal-requests.updated";
const GIG_SETTINGS: &str = "website.gig-setup.snapshot";
const GIG: &str = "website.gig-posts.snapshot";
const MONEY_MODULES: [&str; 2] = ["payouts", "withdrawals"];

pub const BINDINGS: [&str; 16] = [
    FORM,
    ACCOUNT,
    ANSWER,
    "finance.payouts.*",
    "finance.withdrawals.*",
    WALLET,
    WITHDRAWAL,
    GIG_SETTINGS,
    GIG,
    "legal.policies.*",
    "support.faqs.*",
    "support.settings.*",
    "bookings.bookings.*",
    "bookings.resources.*",
    "bookings.events.*",
    "communications.otp-logs.*",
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
            "Sign in with {}. No account yet? Choose “Create an account” on the sign-in page: we send a code to this address to make sure it is you.",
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
        "made": word(v, "statusAt"), "gross": v["gross"].as_f64(), "commission": v["commission"].as_f64(),
        "tax": v["tax"].as_f64(), "net": v["net"].as_f64(),
    };
    keep(records, MONEY, &key, said_at(ev), row).await
}

async fn wallet(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let (org, v) = (org_of(ev), &ev.data["values"]);
    let email = word(v, "email").to_lowercase();
    if org.is_empty() || email.is_empty() {
        return Ok(());
    }
    // However long a number comes, only its end is kept.
    let accounts = v["accounts"].as_array().into_iter().flatten().map(|a| {
        let last: Vec<char> = word(a, "last4").chars().collect();
        PayAccount {
            id: word(a, "id").to_owned(),
            label: word(a, "label").to_owned(),
            last4: last[last.len().saturating_sub(4)..].iter().collect(),
            verified: a["verified"] == true,
        }
    });
    let accounts = to_bson(&accounts.collect::<Vec<_>>()).map_err(|e| ApiError::internal(&e))?;
    let number = |k: &str| v[k].as_f64().unwrap_or(0.0);
    let row = doc! {
        "orgId": org, "email": &email, "available": number("available"), "currency": word(v, "currency"),
        "minimum": number("minimum"), "accounts": accounts,
    };
    keep(
        records,
        WALLETS,
        &format!("{org}:{email}"),
        said_at(ev),
        row,
    )
    .await
}

/// What Finance says about a withdrawal: only for the person and the organization that asked.
async fn withdrawal(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let (v, at) = (&ev.data["values"], said_at(ev));
    let mine = doc! {
        "_id": word(v, "requestId"), "orgId": &ev.org_id, "email": word(v, "email").to_lowercase(),
    };
    let all = coll(records, WITHDRAWALS);
    all.update_one(mine.clone(), doc! { "$min": { "heard": at } })
        .await?;
    let mut newer = mine;
    newer.insert("at", doc! { "$lte": at });
    let set = doc! {
        "status": word(v, "status"), "reason": word(v, "reason"), "answered": v["amount"].as_f64().unwrap_or(0.0), "at": at,
    };
    all.update_one(newer, doc! { "$set": set }).await?;
    Ok(())
}

async fn reading(records: &Records, ev: &Envelope, policy: bool) -> ApiResult<()> {
    let (Some(id), v) = (ev.data["id"].as_str(), &ev.data["values"]) else {
        return Ok(());
    };
    let shown = if policy {
        // One for staff or for HR is not for partners.
        word(v, "status") == "published" && matches!(word(v, "audience"), "" | "public")
    } else {
        v["active"] == true && word(v, "audience").is_empty()
    };
    // The wording as it is: Legal's fingerprint is of exactly this.
    let wording = if policy {
        v["content"].as_str().unwrap_or_default()
    } else {
        word(v, "answer")
    };
    let row = doc! {
        "orgId": &ev.org_id, "kind": if policy { "policy" } else { "faq" },
        "shown": shown && !ev.kind.ends_with(".deleted"),
        "title": word(v, if policy { "title" } else { "question" }), "text": wording,
        "topic": if policy { "" } else { word(v, "topic") }, "since": word(v, "effectiveDate"), "order": v["sortOrder"].as_f64().unwrap_or(0.0),
        "agreement": policy && word(v, "policyType").eq_ignore_ascii_case(agreements::TYPE),
        "version": word(v, "revision"), "hash": hash(wording),
    };
    let key = format!("{}:{}:{id}", ev.org_id, ev.source);
    keep(records, READING, &key, said_at(ev), row).await
}

/// The kind of the one row that says whether the help page has learning videos.
pub const VIDEOS: &str = "videos";

async fn help_page(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let offered = ev.data["values"]["helpExtras"].as_array();
    let shown = offered.is_some_and(|all| all.iter().any(|e| e == "learnings"));
    let row = doc! { "orgId": &ev.org_id, "kind": VIDEOS, "shown": shown };
    let key = format!("{}:{VIDEOS}", ev.org_id);
    keep(records, READING, &key, said_at(ev), row).await
}

/// Keeps what an event says; false when it is not about partners.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<bool> {
    let parts: Vec<&str> = ev.kind.split('.').collect();
    match (ev.kind.as_str(), parts.as_slice()) {
        (FORM, _) => form(records, ev).await?,
        (ACCOUNT, _) => account(records, ev).await?,
        (ANSWER, _) => answer(records, ev).await?,
        (WALLET, _) => wallet(records, ev).await?,
        (WITHDRAWAL, _) => withdrawal(records, ev).await?,
        (GIG_SETTINGS, _) => {
            let org = org_of(ev);
            let row = gigs::setup_row(org, &ev.data["values"])?;
            keep(records, GIG_SETUP, org, said_at(ev), row).await?;
        }
        (GIG, _) => gigs::heard(records, org_of(ev), &ev.data["values"], said_at(ev)).await?,
        (_, ["finance", module, _]) if MONEY_MODULES.contains(module) => {
            money(records, ev, module).await?;
        }
        (_, ["legal", "policies", _]) => reading(records, ev, true).await?,
        (_, ["support", "faqs", _]) => reading(records, ev, false).await?,
        (_, ["support", "settings", _]) => help_page(records, ev).await?,
        (_, ["bookings", module, _]) if bookings::MODULES.contains(module) => {
            if let Some((name, id, row)) = bookings::row(ev, module) {
                keep(records, name, &id, said_at(ev), row).await?;
            }
        }
        (_, ["communications", "otp-logs", _]) => phones::heard(records, ev).await?,
        _ => return Ok(false),
    }
    Ok(true)
}
