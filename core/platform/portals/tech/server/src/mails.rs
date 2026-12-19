//! Emails of this portal to people outside it: codes, what happens to a service, notes of a release. Tech sends nothing
//! itself: it asks Communications (`tech.mails.created`), which writes by the organization's own mail settings and says
//! how it went (`communications.messages.*`). Who was written to and what became of it stays here for 90 days; the
//! text does not, because it may hold a code or a personal link.

use crate::clock::format;
use crate::monitors::{kept_for, whole};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::mail::{button, escape};
use portal_engine::records::Records;
use portal_engine::seal::token;
use portal_engine::tenancy;
use serde_json::{Value, json};

pub const MAILS: &str = "tech_mails";
/// What Communications says about its messages.
pub const HEARD: [&str; 2] = [
    "communications.messages.created",
    "communications.messages.updated",
];
const DAYS: u64 = 90;
const SHOWN: i64 = 200;

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(MAILS)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let about = doc! { "orgId": 1, "about": 1, "at": -1 };
    let about = IndexModel::builder().keys(about).build();
    db.collection::<Document>(MAILS)
        .create_indexes([kept_for(doc! { "at": 1 }, DAYS), about])
        .await?;
    Ok(())
}

/// One letter, the same for everyone who gets it.
#[derive(Debug, Default)]
pub struct Letter {
    pub kind: &'static str,
    /// What it is about, such as `incident:<id>`: the page of that thing shows how its letters went.
    pub about: String,
    pub subject: String,
    pub lines: Vec<String>,
    /// Text as it was written, with its line breaks.
    pub text: String,
    /// Label and address of the one thing to do.
    pub button: Option<(&'static str, String)>,
}

impl Letter {
    fn html(&self, org_name: &str, leave: Option<&str>) -> String {
        let line = |text: &str| format!("<p style=\"margin:0 0 12px\">{text}</p>");
        let mut out = format!(
            "<div style=\"font-family:Arial,sans-serif;font-size:15px;line-height:1.5;color:#1f2933;max-width:560px\">\
             <p style=\"margin:0 0 16px;font-weight:bold\">{}</p>",
            escape(org_name)
        );
        for said in &self.lines {
            out += &line(&escape(said));
        }
        if !self.text.trim().is_empty() {
            out += &line(&escape(self.text.trim()).replace('\n', "<br>"));
        }
        if let Some((label, url)) = &self.button {
            out += &button(label, url);
        }
        if let Some(url) = leave {
            out += &format!(
                "<p style=\"margin:24px 0 0;font-size:13px\"><a href=\"{}\">Stop these emails</a></p>",
                escape(url)
            );
        }
        out + "</div>"
    }

    /// Asks Communications to write to each address; with its own address to stop these emails, when there is one.
    pub async fn send(
        &self,
        records: &Records,
        org: &str,
        to: &[(String, Option<String>)],
        by: &str,
    ) -> ApiResult<()> {
        if to.is_empty() {
            return Ok(());
        }
        let name = tenancy::org_name(&records.db, org).await?;
        let subject: String = self.subject.chars().take(200).collect();
        let category = if matches!(self.kind, "code" | "unlock") {
            "authentication"
        } else {
            "transactional"
        };
        let (mut rows, mut events) = (Vec::new(), Vec::new());
        for (email, leave) in to {
            let id = token(12);
            let values = json!({
                "status": "queued", "channel": "email", "kind": self.kind, "category": category, "email": email,
                "subject": subject, "body": self.html(&name, leave.as_deref()), "attachments": null, "secret": true,
            });
            let data = json!({ "id": &id, "title": subject, "values": values, "changed": [], "source": null });
            events.push(Envelope::new("tech.mails.created", "tech", org, by, 0, data).outbox_doc());
            rows.push(doc! {
                "_id": id, "orgId": org, "kind": self.kind, "about": &self.about, "to": email, "subject": &subject,
                "status": "queued", "error": Bson::Null, "by": by, "at": DateTime::now(),
            });
        }
        table(records).insert_many(rows).await?;
        let outbox = records.db.collection::<Document>(OUTBOX);
        outbox.insert_many(events).await?;
        records.outbox_ready.notify_one();
        Ok(())
    }
}

/// What became of a letter, as Communications says it.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(id) = source.strip_prefix("tech.mails:") else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let status = match v["status"].as_str().unwrap_or_default() {
        "sent" | "delivered" | "read" => "sent",
        "failed" | "skipped" => "failed",
        _ => return Ok(()),
    };
    let error = v["error"].as_str().filter(|e| !e.is_empty());
    let set = doc! { "$set": { "status": status, "error": error } };
    let which = doc! { "_id": id, "orgId": &ev.org_id };
    table(records).update_one(which, set).await?;
    Ok(())
}

/// How many letters an address got; with `erase` the notes of them go.
pub async fn drop_person(records: &Records, org: &str, email: &str, erase: bool) -> ApiResult<u64> {
    let which = doc! { "orgId": org, "to": email.trim().to_lowercase() };
    let n = table(records).count_documents(which.clone()).await?;
    if erase {
        table(records).delete_many(which).await?;
    }
    Ok(n)
}

/// The letters about a thing, newest first.
pub async fn about(records: &Records, org: &str, thing: &str) -> ApiResult<Vec<Value>> {
    let rows: Vec<Document> = table(records)
        .find(doc! { "orgId": org, "about": thing })
        .sort(doc! { "at": -1 })
        .limit(SHOWN)
        .await?
        .try_collect()
        .await?;
    let word = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_owned();
    Ok(rows
        .iter()
        .map(|d| {
            json!({ "id": word(d, "_id"), "to": word(d, "to"), "subject": word(d, "subject"), "status": word(d, "status"),
                "error": d.get_str("error").ok(), "by": word(d, "by"), "at": format(whole(d, "at")) })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::Letter;

    #[test]
    fn a_letter_escapes_what_people_wrote() {
        let letter = Letter {
            lines: vec!["<b>Hi</b>".into()],
            text: "One\nTwo & three".into(),
            button: Some(("Open", "https://x.test/a".into())),
            ..Letter::default()
        };
        let html = letter.html("A & B", Some("https://x.test/s/1"));
        for part in [
            "A &amp; B",
            "&lt;b&gt;Hi",
            "One<br>Two &amp; three",
            "https://x.test/a",
            "Stop these emails",
        ] {
            assert!(html.contains(part), "{part} in {html}");
        }
        assert!(!letter.html("A", None).contains("Stop these emails"));
    }
}
