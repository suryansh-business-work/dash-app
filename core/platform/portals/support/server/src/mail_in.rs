//! An email that arrived in a support mailbox, however it came (a mail provider's post, the inbox connected in
//! Integrations, an agent who logs it): a new one opens a ticket or a problem report and is answered with the mailbox's
//! reply, an answer is added to its ticket.
//!
//! A sender adds only to a ticket of their own. A thread id, a quoted number and the headers of an email are all
//! written by whoever sends it, so they say which ticket is meant, never that the sender may write there.

use crate::mail_rules;
use crate::routes::{
    Author, add_reply, check, create, customer_may_reply, file_problem, hours, live, number_of,
    obj, open_ticket_from, queue, save, settings, system_note, tell_assignee, view,
};
use crate::rules::{self, ReplyContext, TicketInput, flag, iso, now_ms, number, text};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use portal_engine::values::{FieldErrors, is_email};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::time::Duration;

/// An address that got this many automatic replies within an hour gets no more: two machines never write to each
/// other without end.
const REPLIES_AN_HOUR: u64 = 5;
pub const LONGEST: usize = 10_000;

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct InboundInput {
    pub mailbox: String,
    pub from_email: String,
    pub from_name: String,
    pub subject: String,
    pub body: String,
    pub thread_id: String,
    /// The ticket the email's headers answer, when they name one.
    #[serde(skip)]
    pub answers: Option<String>,
    /// Others who were in the ticket's emails, besides its customer.
    #[serde(skip)]
    pub people: Vec<String>,
    /// What the ticket comes from (`integrations.inbound-emails:<id>`), so that it is opened once.
    #[serde(skip)]
    pub source: Option<String>,
}

impl InboundInput {
    fn from(&self) -> &str {
        self.from_email.trim()
    }

    /// The sender's name, or their address.
    fn named(&self) -> &str {
        let name = self.from_name.trim();
        if name.is_empty() { self.from() } else { name }
    }

    /// Whether the sender may write in `ticket`: it is theirs, or they were in its emails.
    fn may_answer(&self, ticket: &RecordView) -> bool {
        let same = |a: &str| a.eq_ignore_ascii_case(self.from());
        text(&ticket.values, "email").is_some_and(|e| same(&e))
            || (self.answers.as_deref() == Some(ticket.id.as_str())
                && self.people.iter().any(|p| same(p)))
    }
}

fn one(key: &str, value: &str) -> Map<String, Value> {
    Map::from_iter([(key.to_owned(), json!(value))])
}

/// The tickets an email could be an answer to: by its headers, its thread, and the number in its subject.
async fn meant(
    records: &Records,
    org: &str,
    input: &InboundInput,
) -> ApiResult<(Vec<RecordView>, bool)> {
    let mut found = Vec::new();
    let mut answered = false;
    let mut ids: Vec<String> = input.answers.iter().cloned().collect();
    let thread = input.thread_id.trim();
    if !thread.is_empty() {
        for o in records.all(org, "outbox", &one("threadId", thread)).await? {
            answered |= text(&o.values, "problem").is_some();
            ids.extend(text(&o.values, "ticket"));
        }
    }
    for id in ids {
        found.extend(live(records, org, "tickets", &id).await.ok());
    }
    if let Some(no) = mail_rules::quoted_number(&input.subject) {
        found.extend(records.all(org, "tickets", &one("ticketNo", &no)).await?);
    }
    Ok((found, answered))
}

/// Adds the email to its ticket. A ticket that closed too long ago stays closed: the email opens a new one.
async fn answer(
    records: &Records,
    org: &str,
    input: &InboundInput,
    email: &str,
) -> ApiResult<Result<Value, Option<String>>> {
    let (found, reported) = meant(records, org, input).await?;
    let s = settings(records, org).await?;
    for ticket in &found {
        if !input.may_answer(ticket) || customer_may_reply(ticket, &s).is_err() {
            continue;
        }
        let author = Author {
            name: input.named(),
            email: Some(input.from()),
        };
        let saved = add_reply(
            records,
            org,
            ticket,
            "customer",
            author,
            &input.body.as_str().into(),
            &[],
            email,
        )
        .await?;
        return Ok(Ok(json!({ "ticket": view(&saved), "threaded": true })));
    }
    if reported && found.is_empty() {
        return Ok(Ok(
            json!({ "skipped": "This thread was answered already.", "threaded": true }),
        ));
    }
    Ok(Err(found.first().map(number_of)))
}

/// What an email opened: its number and which field of the outgoing message names it.
struct Opened {
    no: String,
    field: &'static str,
    id: String,
}

async fn report(
    records: &Records,
    org: &str,
    input: &InboundInput,
    (subject, said): (&str, &str),
    email: &str,
) -> ApiResult<Opened> {
    let s = settings(records, org).await?;
    let active = s.problem.categories.iter().find(|c| c.active);
    let category = active.map(|c| c.label.clone()).unwrap_or_default();
    let v = obj(json!({
        "reporter": input.named(), "email": input.from(), "platform": "email", "sourceScreen": subject,
    }));
    let made = file_problem(records, org, v, &category, said, &[], email).await?;
    Ok(Opened {
        no: text(&made.values, "reportNo").unwrap_or_default(),
        field: "problem",
        id: made.id,
    })
}

async fn ticket(
    records: &Records,
    org: &str,
    input: &InboundInput,
    mailbox: &RecordView,
    (subject, said): (&str, &str),
    email: &str,
) -> ApiResult<Opened> {
    let words = mail_rules::of(mailbox);
    let sorted = mail_rules::first_match(&words, subject, said);
    let mut t = TicketInput {
        subject: subject.to_owned(),
        customer: input.from_name.trim().chars().take(120).collect(),
        email: input.from().to_owned(),
        channel: Some("email".into()),
        description: said.chars().take(LONGEST).collect(),
        ..TicketInput::default()
    };
    if let Some((rule, _)) = sorted {
        let some = |s: &String| (!s.is_empty()).then(|| s.clone());
        t.category = some(&rule.category);
        t.priority = some(&rule.priority);
        // A colleague who left the team gets nothing; the ticket waits for anyone.
        if !rule.assignee.is_empty() && records.staff().is_staff(org, &rule.assignee).await? {
            t.assignee.clone_from(&rule.assignee);
        }
    }
    let made = open_ticket_from(records, org, &t, input.source.clone(), email).await?;
    if let Some((_, word)) = sorted {
        let line = format!("Sorted by a mail rule: the email says \"{word}\".");
        system_note(records, org, &made.id, line, email).await?;
    }
    if !t.assignee.is_empty() {
        // The rule gave it to them, not whoever brought the email in: they hear it in any case.
        tell_assignee(records, org, &made, &t.assignee, crate::SYSTEM).await?;
    }
    Ok(Opened {
        no: number_of(&made),
        field: "ticket",
        id: made.id,
    })
}

/// Whether `to` got so many automatic replies in the last hour that another one would feed a loop.
async fn answered_enough(records: &Records, org: &str, to: &str) -> ApiResult<bool> {
    let hour = DateTime::from_millis(now_ms() - 3_600_000);
    let sent = records
        .db
        .collection::<Document>("outbox")
        .count_documents(doc! {
            "orgId": org, "values.kind": "auto-reply", "values.to": to, "values.status": { "$ne": "skipped" },
            "createdAt": { "$gte": hour },
        })
        .max_time(Duration::from_secs(5))
        .await?;
    Ok(sent >= REPLIES_AN_HOUR)
}

/// The mailbox's reply to a first email: from the template, or in AI's words when the mailbox wants that and AI answers.
async fn reply(
    records: &Records,
    org: &str,
    input: &InboundInput,
    mailbox: &RecordView,
    (subject, opened): (&str, &Opened),
    email: &str,
) -> ApiResult<RecordView> {
    let v = &mailbox.values;
    let address = text(v, "mailbox").unwrap_or_default();
    let min = number(v, "slaMinHours").map_or(24, hours);
    let max = number(v, "slaMaxHours").map_or(48, hours);
    let sender = input.from_name.trim().to_owned();
    let ctx = ReplyContext {
        ticket_no: opened.no.clone(),
        sender_name: sender.clone(),
        sender_email: input.from().to_owned(),
        subject: subject.to_owned(),
    };
    let template = rules::render_template(
        &text(v, "replyTemplate").unwrap_or_default(),
        &rules::template_variables(&address, min, max, &ctx),
    );
    let enough = answered_enough(records, org, input.from()).await?;
    let worded = if !enough && flag(v, "aiEnabled") == Some(true) {
        crate::ask::word_reply(records, org, &template, &ctx, &input.body, email)
            .await
            .ok()
    } else {
        None
    };
    let mut out = json!({
        "subject": format!("Re: {subject}"), "kind": "auto-reply", "channel": "email", "to": input.from(),
        "byAi": worded.is_some(), "body": worded.unwrap_or(template), "mailbox": mailbox.id,
        "fromEmail": input.from(), "ticketNo": opened.no,
    });
    out[opened.field] = json!(opened.id);
    if !sender.is_empty() {
        out["fromName"] = json!(sender);
    }
    if !input.thread_id.trim().is_empty() {
        out["threadId"] = json!(input.thread_id.trim());
    }
    if enough {
        out["status"] = json!("skipped");
        out["error"] = json!("This address got enough automatic replies within the hour.");
    }
    queue(records, org, out, email).await
}

/// The mailbox with that address.
pub async fn mailbox_of(
    records: &Records,
    org: &str,
    address: &str,
) -> ApiResult<Option<RecordView>> {
    let all = records.all(org, "mailboxes", &Map::new()).await?;
    Ok(all.into_iter().find(|m| {
        text(&m.values, "mailbox").is_some_and(|x| x.eq_ignore_ascii_case(address.trim()))
    }))
}

/// An email that arrived in a support mailbox: the first one of a thread opens a ticket (or a problem report) and
/// is answered with the mailbox's reply; a later one is added to that ticket.
pub async fn receive_mail(
    records: &Records,
    org: &str,
    input: &InboundInput,
    email: &str,
) -> ApiResult<Value> {
    let mut e = FieldErrors::new();
    if !is_email(input.from()) {
        e.insert("fromEmail".into(), "Enter the sender's email".into());
    }
    if input.body.trim().is_empty() {
        e.insert("body".into(), "The email has no text".into());
    }
    check(e)?;
    let mailbox = mailbox_of(records, org, &input.mailbox)
        .await?
        .ok_or_else(|| ApiError::not_found("No support mailbox has that address"))?;
    if flag(&mailbox.values, "active") == Some(false) {
        return Ok(json!({ "skipped": "This mailbox is paused." }));
    }
    let refers = match answer(records, org, input, email).await? {
        Ok(done) => return Ok(done),
        Err(refers) => refers,
    };
    // A forwarded email may quote a personal link of ours.
    let said = rules::without_links(input.body.trim());
    let subject: String = match input.subject.trim() {
        "" => "Email to support".to_owned(),
        s => s.chars().take(200).collect(),
    };
    let about = (subject.as_str(), said.as_str());
    let opened = if text(&mailbox.values, "ticketType").as_deref() == Some("problem") {
        report(records, org, input, about, email).await?
    } else {
        let made = ticket(records, org, input, &mailbox, about, email).await?;
        if let Some(no) = refers {
            note_reference(records, org, &made.id, &no, email).await?;
        }
        made
    };
    let queued = reply(records, org, input, &mailbox, (&subject, &opened), email).await?;
    let arrived = obj(json!({ "lastReceivedAt": iso(now_ms()), "lastError": null }));
    save(records, org, "mailboxes", &mailbox, arrived, email).await?;
    Ok(json!({ "reply": view(&queued), "reference": opened.no, opened.field: opened.id }))
}

/// Tells the team (never the sender) which ticket the email named, and why it is not in there.
async fn note_reference(
    records: &Records,
    org: &str,
    ticket: &str,
    no: &str,
    email: &str,
) -> ApiResult<()> {
    let body = format!(
        "This email names {no}. It was not added there: that ticket is somebody else's, or it closed too long ago."
    );
    let note = json!({ "ticket": ticket, "author": "System", "role": "note", "body": body });
    create(records, org, "ticket-replies", obj(note), email).await?;
    Ok(())
}
