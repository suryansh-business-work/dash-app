//! The portal's emails. Each one is a `notices` record the Communications portal sends (and reports back on), laid
//! out the same way: who it is from, what it is about, what to do next.

use crate::settings::Settings;
use portal_engine::error::ApiResult;
use portal_engine::mail::{Mail, MailOutbox, button, escape};
use portal_engine::records::{Actor, Records};
use portal_engine::tenancy;
use serde_json::Value;

pub fn outbox() -> MailOutbox {
    MailOutbox::new("notices", "email", "policyTitle", "summary").set("status", "queued")
}

/// The organization's name as people know it.
pub async fn org_name(records: &Records, org: &str) -> ApiResult<String> {
    Ok(tenancy::org_name(&records.db, org).await?)
}

/// One email, in plain text; sending lays it out as HTML.
#[derive(Debug, Clone, Default)]
pub struct Letter {
    /// A value of the notice's `kind`.
    pub kind: &'static str,
    pub subject: String,
    pub name: String,
    pub lines: Vec<String>,
    /// Something a person wrote, shown as a quote.
    pub quote: String,
    /// Label and address of the one thing to do.
    pub button: Option<(&'static str, String)>,
    /// Facts under the text: "Reference", "GRV-000001". Blank ones are left out.
    pub facts: Vec<(&'static str, String)>,
    /// The address of a file to attach, on this portal. It opens for whoever has it.
    pub attachment: Option<String>,
}

/// The kinds of notice that carry a link only their reader may open.
const PERSONAL: [&str; 2] = ["signature", "copy"];

/// A quote in an email is an extract, never the whole text.
const QUOTE_MAX: usize = 1000;

fn paragraph(text: &str) -> String {
    format!("<p style=\"margin:0 0 12px\">{}</p>", escape(text))
}

impl Letter {
    fn html(&self, org_name: &str) -> String {
        let mut out = format!(
            "<div style=\"font-family:Arial,sans-serif;font-size:15px;line-height:1.5;color:#1f2933;max-width:560px\">\
             <p style=\"margin:0 0 16px;font-weight:bold\">{}</p>",
            escape(org_name)
        );
        out += &paragraph(format!("Hello {}", self.name.trim()).trim_end());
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
            out += &button(label, url);
        }
        out + "</div>"
    }

    /// Queues the letter for `to`; `about` are more values of the notice (the policy it is about).
    pub async fn send(
        &self,
        records: &Records,
        org: &str,
        to: &str,
        about: &[(&str, Value)],
        by: &str,
    ) -> ApiResult<()> {
        let body = self.html(&org_name(records, org).await?);
        let mut mail = Mail::new(to, &self.subject, &body)
            .value("kind", self.kind)
            .value("name", self.name.trim())
            .value("secret", PERSONAL.contains(&self.kind));
        if let Some(file) = &self.attachment {
            mail = mail.value("attachments", file.as_str());
        }
        for (field, value) in about {
            mail = mail.value(field, value.clone());
        }
        records.mail().send(org, mail, &Actor::person(by)).await?;
        Ok(())
    }

    /// Queues the letter for everyone the organization's settings alert.
    pub async fn alert(
        &self,
        records: &Records,
        org: &str,
        settings: &Settings,
        by: &str,
    ) -> ApiResult<()> {
        for to in &settings.alert_emails {
            self.send(records, org, to, &[], by).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lays_out_a_letter_and_escapes_everything_people_wrote() {
        let html = Letter {
            kind: "signature",
            subject: "Please sign".into(),
            name: " Asha <b> ".into(),
            lines: vec!["Ravi & Co asks you to sign “Lease”.".into()],
            quote: "Soon,\nplease <script>".into(),
            button: Some(("Read and sign", "https://x.io/s/abc?a=1&b=2".into())),
            facts: vec![("Reference", "CTR-1".into()), ("Phone", " ".into())],
            attachment: None,
        }
        .html("Acme \"Legal\"");
        for part in [
            "Acme &quot;Legal&quot;",
            ">Hello Asha &lt;b&gt;<",
            "Ravi &amp; Co",
            "Soon,<br>please &lt;script&gt;",
            "href=\"https://x.io/s/abc?a=1&amp;b=2\"",
            "<b>Reference:</b> CTR-1",
        ] {
            assert!(html.contains(part), "{part} in {html}");
        }
        assert!(!html.contains("Phone"));
        assert!(Letter::default().html("Acme").contains(">Hello<"));
    }
}
