//! The website's emails: to applicants, to HR, to people who wrote or signed up, and to the team about a new message.
//! Each one is a `notices` record the Communications portal sends (and reports back on). Once it is sent the record's
//! text is cleared by the portal's own reaction: it can hold a personal unsubscribe link.

use crate::rules::{self, CareerSettings};
use crate::settings::{self, FormSettings};
use mongodb::bson::{DateTime, doc};
use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::mail::{Mail, MailOutbox, escape};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal::token;
use portal_engine::tenancy::ORGS;
use serde_json::json;

const NOTICES: &str = "notices";
const DAY_MS: i64 = 24 * 3_600_000;

pub fn outbox() -> MailOutbox {
    MailOutbox::new(NOTICES, "email", "subject", "message").set("status", "queued")
}

/// The organization's name as people know it.
pub async fn org_name(records: &Records, org: &str) -> ApiResult<String> {
    let found = records
        .db
        .collection::<mongodb::bson::Document>(ORGS)
        .find_one(doc! { "_id": org })
        .await?;
    Ok(found
        .and_then(|o| o.get_str("name").ok().map(str::to_owned))
        .unwrap_or_else(|| org.to_owned()))
}

/// One email, in plain text; sending lays it out as HTML.
#[derive(Debug, Clone, Default)]
pub struct Letter {
    /// A value of the notice's `kind`.
    pub kind: &'static str,
    /// A value of the notice's `category`: `transactional`, `marketing` or `internal`.
    pub category: &'static str,
    pub subject: String,
    /// Who it greets; blank greets nobody by name.
    pub name: String,
    /// Paragraphs; a line break inside one stays.
    pub lines: Vec<String>,
    /// Something a person wrote, shown as a quote.
    pub quote: String,
    /// Label and address of the one thing to do.
    pub button: Option<(&'static str, String)>,
    /// Facts under the text: "Email", "asha@example.com". Blank ones are left out.
    pub facts: Vec<(&'static str, String)>,
    /// The link that ends these emails, under everything else.
    pub unsubscribe: Option<String>,
}

/// A quote in an email is an extract, never the whole text.
const QUOTE_MAX: usize = 1000;

fn paragraph(text: &str) -> String {
    format!(
        "<p style=\"margin:0 0 12px\">{}</p>",
        escape(text).replace('\n', "<br>")
    )
}

impl Letter {
    fn html(&self, org_name: &str) -> String {
        let mut out = format!(
            "<div style=\"font-family:Arial,sans-serif;font-size:15px;line-height:1.5;color:#1f2933;max-width:560px\">\
             <p style=\"margin:0 0 16px;font-weight:bold\">{}</p>",
            escape(org_name)
        );
        out += &paragraph(format!("Hello {}", settings::greeting(&self.name)).trim_end());
        for line in &self.lines {
            out += &paragraph(line);
        }
        if !self.quote.trim().is_empty() {
            let quote: String = self.quote.trim().chars().take(QUOTE_MAX).collect();
            out += &format!(
                "<blockquote style=\"margin:0 0 12px;padding:8px 12px;border-left:3px solid #cbd2d9\">{}</blockquote>",
                escape(&quote).replace('\n', "<br>")
            );
        }
        for (label, value) in self.facts.iter().filter(|f| !f.1.trim().is_empty()) {
            out += &format!(
                "<p style=\"margin:0 0 4px\"><b>{label}:</b> {}</p>",
                escape(value)
            );
        }
        if let Some((label, url)) = &self.button {
            out += &format!(
                "<p style=\"margin:20px 0\"><a href=\"{}\" style=\"display:inline-block;padding:12px 20px;background:#1f2933;color:#ffffff;text-decoration:none;border-radius:6px\">{label}</a></p>",
                escape(url)
            );
        }
        if let Some(url) = &self.unsubscribe {
            out += &format!(
                "<p style=\"margin:24px 0 0;font-size:12px;color:#52606d\">You get this email because you signed up for our newsletter. \
                 <a href=\"{}\">Unsubscribe</a></p>",
                escape(url)
            );
        }
        out + "</div>"
    }

    /// Asks Communications to send the letter without keeping it here: it holds a private link or someone's contact, so
    /// only the portal that sends it gets the text.
    pub async fn send_secret(&self, records: &Records, org: &str, to: &str) -> ApiResult<()> {
        if !records.events {
            return Ok(());
        }
        let body = self.html(&org_name(records, org).await?);
        let data = json!({ "id": token(12), "title": "An email", "values": {
            "status": "queued", "secret": true, "kind": self.kind, "category": self.category, "email": to,
            "subject": settings::one_line(&self.subject), "message": body,
        } });
        let ev = Envelope::new(
            "website.notices.created",
            "website",
            org,
            "system@website",
            0,
            data,
        );
        let outbox = records.db.collection(OUTBOX);
        outbox.insert_one(ev.outbox_doc()).await?;
        records.outbox_ready.notify_one();
        Ok(())
    }

    /// Queues the letter for `to`.
    pub async fn send(&self, records: &Records, org: &str, to: &str, by: &str) -> ApiResult<()> {
        let body = self.html(&org_name(records, org).await?);
        let subject: String = settings::one_line(&self.subject)
            .chars()
            .take(200)
            .collect();
        let mail = Mail::new(to, &subject, &body)
            .value("kind", self.kind)
            .value("category", self.category)
            .value("name", self.name.trim());
        records.mail().send(org, mail, &Actor::person(by)).await?;
        Ok(())
    }

    /// Queues it only when `to` got fewer than `most` of this kind in the last 24 hours: anyone can type any address
    /// into a public form, and nobody's inbox may be filled that way.
    pub async fn send_sparingly(
        &self,
        records: &Records,
        org: &str,
        to: &str,
        most: u64,
    ) -> ApiResult<()> {
        let since = DateTime::from_millis(rules::now_millis() - DAY_MS);
        let sent = records
            .coll(NOTICES)
            .count_documents(doc! {
                "orgId": org, "values.email": to, "values.kind": self.kind, "createdAt": { "$gte": since },
            })
            .await?;
        if sent >= most {
            return Ok(());
        }
        self.send(records, org, to, to).await
    }
}

fn portal_link(org: &str, section: &str, param: &str, id: &str) -> String {
    format!("{}/o/{org}/{section}?{param}={id}", portal_url("website"))
}

/// Someone applied: they hear that it arrived, and HR hears who it was, as the careers settings say.
pub async fn applied(
    records: &Records,
    org: &str,
    settings: &CareerSettings,
    job: &RecordView,
    application: &RecordView,
) -> ApiResult<()> {
    let of = |key: &str| rules::text(&application.values, key).unwrap_or_default();
    let (role, name, email) = (of("role"), of("name"), of("email"));
    if settings.confirm_applicants {
        Letter {
            kind: "applicant",
            category: "transactional",
            subject: format!("We have your application for {role}"),
            name: name.clone(),
            lines: vec![
                format!("Thank you for applying for {role}. Your application has arrived."),
                "We read every application and write to you when there is news.".into(),
            ],
            ..Letter::default()
        }
        .send_sparingly(records, org, &email, 5)
        .await?;
    }
    let hr = rules::text(&job.values, "hrEmail").unwrap_or_else(|| settings.hr_email.clone());
    if settings.notify_hr && !hr.is_empty() {
        Letter {
            kind: "hr-alert",
            category: "internal",
            subject: format!("New application for {role}: {name}"),
            name: settings.hr_name.clone(),
            lines: vec![format!("{name} applied for {role} on the website.")],
            quote: of("coverNote"),
            button: Some((
                "Open the application",
                portal_link(org, "applications", "application", &application.id),
            )),
            facts: vec![
                ("Email", email),
                ("Phone", of("phone")),
                ("Resume", of("resumeUrl")),
                ("Portfolio", of("portfolioUrl")),
            ],
            ..Letter::default()
        }
        .send(records, org, &hr, VISITOR)
        .await?;
    }
    Ok(())
}

/// Who an email about a visitor is made by.
const VISITOR: &str = "visitor@website";

/// An applicant hears where their application stands; `message` is HR's own words, blank sends the standard text.
pub async fn application_news(
    records: &Records,
    org: &str,
    application: &RecordView,
    status: &str,
    message: &str,
    by: &str,
) -> ApiResult<()> {
    let of = |key: &str| rules::text(&application.values, key).unwrap_or_default();
    let role = of("role");
    let text = if message.trim().is_empty() {
        settings::status_text(status, &role)
    } else {
        message.trim().to_owned()
    };
    Letter {
        kind: "application-status",
        category: "transactional",
        subject: format!("About your application for {role}"),
        name: of("name"),
        lines: vec![text],
        ..Letter::default()
    }
    .send(records, org, &of("email"), by)
    .await
}

/// A visitor wrote: they get the answer of the form settings, the team hears about the message.
pub async fn wrote(
    records: &Records,
    org: &str,
    settings: &FormSettings,
    submission: &RecordView,
) -> ApiResult<()> {
    let of = |key: &str| rules::text(&submission.values, key).unwrap_or_default();
    let (name, email) = (of("name"), of("email"));
    if settings.auto_reply {
        Letter {
            kind: "auto-reply",
            category: "transactional",
            subject: settings.reply_subject.clone(),
            name: name.clone(),
            lines: settings::paragraphs(&settings.reply_text, &name),
            ..Letter::default()
        }
        .send_sparingly(records, org, &email, 3)
        .await?;
    }
    for to in &settings.alert_emails {
        Letter {
            kind: "form-alert",
            category: "internal",
            subject: format!("New message from {name}"),
            lines: vec![format!("{name} wrote to you through the website.")],
            quote: of("message"),
            button: Some((
                "Open the message",
                portal_link(org, "submissions", "submission", &submission.id),
            )),
            facts: vec![
                ("Subject", of("subject")),
                ("Email", email.clone()),
                ("Phone", of("phone")),
                ("Company", of("company")),
            ],
            ..Letter::default()
        }
        .send(records, org, to, VISITOR)
        .await?;
    }
    Ok(())
}

/// A new subscriber is welcomed, with the link that ends their newsletter: `unsubscribe`.
pub async fn welcome(
    records: &Records,
    org: &str,
    settings: &FormSettings,
    email: &str,
    name: &str,
    unsubscribe: String,
) -> ApiResult<()> {
    Letter {
        kind: "welcome",
        category: "marketing",
        subject: settings.welcome_subject.clone(),
        name: name.to_owned(),
        lines: settings::paragraphs(&settings.welcome_text, name),
        unsubscribe: Some(unsubscribe),
        ..Letter::default()
    }
    .send_sparingly(records, org, email, 1)
    .await
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn lays_out_a_letter_and_escapes_everything_people_wrote() {
        let html = Letter {
            name: " Asha \n Rao ".into(),
            lines: vec!["Ravi & Co\nsays hi.".into()],
            quote: "Soon,\nplease <script>".into(),
            button: Some(("Open", "https://x.io/s/abc?a=1&b=2".into())),
            facts: vec![("Email", "a@x.co".into()), ("Phone", " ".into())],
            unsubscribe: Some("https://x.io/u/1?a=1&b".into()),
            ..Letter::default()
        }
        .html("Acme \"Web\"");
        for part in [
            "Acme &quot;Web&quot;",
            ">Hello Asha Rao<",
            "Ravi &amp; Co<br>says hi.",
            "Soon,<br>please &lt;script&gt;",
            "href=\"https://x.io/s/abc?a=1&amp;b=2\"",
            "<b>Email:</b> a@x.co",
            "href=\"https://x.io/u/1?a=1&amp;b\">Unsubscribe",
        ] {
            assert!(html.contains(part), "{part} in {html}");
        }
        assert!(!html.contains("Phone"));
        let plain = Letter::default().html("Acme");
        assert!(plain.contains(">Hello<") && !plain.contains("Unsubscribe"));
    }
}
