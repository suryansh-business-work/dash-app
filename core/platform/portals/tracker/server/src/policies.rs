//! Copies of the published policies of the Legal portal. An organization may choose one as the text people accept
//! before they track time (`settings.consentPolicy`); a yes to it is told as `tracker.policy-acceptances.created`, with
//! the same words the Employee portal uses for its own, so that Legal can keep it with the others.

use crate::invoices::{moment, said};
use crate::store::{POLICIES, all, coll, text};
use crate::{consent, settings};
use mongodb::bson::{DateTime, Document, doc, oid::ObjectId};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::mail::plain_text;
use portal_engine::records::Records;
use serde_json::{Value, json};

pub const BINDING: &str = "legal.policies.*";
pub const ACCEPTED: &str = "tracker.policy-acceptances.created";
/// Where rich text begins a new line.
const ENDS: [&str; 11] = [
    "</p>", "</li>", "</h1>", "</h2>", "</h3>", "</h4>", "</div>", "</tr>", "<br>", "<br/>",
    "<br />",
];

/// One wording of a policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub id: String,
    pub title: String,
    pub revision: String,
    pub content: String,
    /// Names the wording, as Legal does.
    pub hash: String,
}

/// Rich text without its formatting, for the app, which shows plain text. Other text stays as it is.
pub fn words(content: &str) -> String {
    if !content.trim_start().starts_with('<') {
        return content.trim().to_owned();
    }
    let html = ENDS
        .iter()
        .fold(content.to_owned(), |html, end| html.replace(end, "\n"));
    let lines: Vec<String> = html
        .lines()
        .map(plain_text)
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n\n")
}

impl Policy {
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "title": self.title, "revision": self.revision, "content": self.content })
    }

    pub fn words(&self) -> String {
        words(&self.content)
    }

    /// Somebody said yes to it.
    pub fn accepted(&self, org: &str, email: &str, name: &str, at: i64) -> Envelope {
        let at = DateTime::from_millis(at)
            .try_to_rfc3339_string()
            .unwrap_or_default();
        let values = json!({
            "employee": email, "policy": self.id, "revision": self.revision, "contentHash": self.hash, "signedName": name,
            "acceptedAt": at,
        });
        let data = json!({ "id": ObjectId::new().to_hex(), "title": self.title, "source": null, "changed": [], "values": values });
        Envelope::new(ACCEPTED, "tracker", org, email, 0, data)
    }
}

/// Keeps what Legal says about a policy, unless something newer is there.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let (org, id) = (ev.org_id.as_str(), said(&ev.data["id"]));
    if ev.source != "legal" || id.is_empty() {
        return Ok(());
    }
    let v = &ev.data["values"];
    // One for HR only is not for the people whose time is recorded.
    let published =
        !ev.kind.ends_with(".deleted") && v["status"] == "published" && v["audience"] != "hr";
    let (key, at) = (format!("{org}|{id}"), moment(&ev.occurred_at));
    let mut row = doc! { "_id": &key, "org": org, "id": &id, "title": said(&ev.data["title"]), "published": published, "at": at };
    if published {
        row.extend(doc! { "revision": said(&v["revision"]), "content": said(&v["content"]), "hash": said(&v["contentHash"]) });
    }
    let rows = coll(&records.db, POLICIES);
    let newer = doc! { "_id": &key, "at": { "$gt": at } };
    if rows.find_one(newer).await?.is_some() {
        return Ok(());
    }
    rows.replace_one(doc! { "_id": &key }, row)
        .upsert(true)
        .await?;
    if settings::read(records, org).await?.0.consent_policy == id {
        // Another wording is another text, from this moment.
        consent::current(records, org).await?;
    }
    Ok(())
}

/// The policy with this id, while it is published.
pub async fn one(records: &Records, org: &str, id: &str) -> ApiResult<Option<Policy>> {
    if id.is_empty() {
        return Ok(None);
    }
    let found = doc! { "_id": format!("{org}|{id}"), "org": org, "published": true };
    let found = coll(&records.db, POLICIES).find_one(found).await?;
    Ok(found.map(|d| Policy {
        id: text(&d, "id"),
        title: text(&d, "title"),
        revision: text(&d, "revision"),
        content: text(&d, "content"),
        hash: text(&d, "hash"),
    }))
}

/// What the settings can choose from.
pub async fn choices(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let published = doc! { "org": org, "published": true };
    let by_title = doc! { "title": 1, "_id": 1 };
    let rows = all(&records.db, POLICIES, published, by_title, 500).await?;
    let row = |d: &Document| json!({ "id": text(d, "id"), "name": text(d, "title") });
    Ok(rows.iter().map(row).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_gets_the_words_of_a_policy() {
        let mut p = Policy {
            id: "p".into(),
            title: "Monitoring".into(),
            revision: "2".into(),
            content: "<h2>Why</h2><p>We bill <b>hours</b> &amp; days.</p><ul><li>One</li><li>Two</li></ul>".into(),
            hash: "h".into(),
        };
        assert_eq!(p.words(), "Why\n\nWe bill hours & days.\n\nOne\n\nTwo");
        p.content = " Plain words.\nSecond line. ".into();
        assert_eq!(p.words(), "Plain words.\nSecond line.");
    }
}
