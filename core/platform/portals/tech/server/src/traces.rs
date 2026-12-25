//! What Tech itself knows about one person, by their email address (or the phone they asked with in an app): counted for the people who decide about an account
//! deletion, and taken out when it is done. Sign-ins go away; a report or an issue stays, without who sent it.

use crate::clock::{same_email, split_list, text};
use crate::routes::every;
use crate::{it_desk, mails, signins, store, subscribers};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use portal_engine::writes::save;
use serde_json::{Map, json};

/// The modules that keep who sent a record, with what people call those records.
const SENT: [(&str, &str); 2] = [("status-reports", "status reports"), ("issues", "issues")];
const FLAGS: &str = "feature-flags";
const LISTS: [&str; 2] = ["includeEmails", "excludeEmails"];

/// A pattern that finds exactly this text, whatever is in it.
pub fn literal(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Records of a person in a field, trash included, whatever the case of the letters.
fn theirs(org: &str, field: &str, email: &str) -> Document {
    let whole = format!("^{}$", literal(email.trim()));
    doc! { "orgId": org, format!("values.{field}"): { "$regex": whole, "$options": "i" } }
}

/// How many flags name the person; with `by`, they are taken off those lists.
async fn flags(records: &Records, org: &str, email: &str, by: Option<&str>) -> ApiResult<u64> {
    let mut n = 0;
    for flag in every(records, org, FLAGS).await? {
        let mut kept = Map::new();
        for key in LISTS {
            let named = split_list(&text(&flag.values, key).unwrap_or_default());
            let others: Vec<&String> = named.iter().filter(|e| !same_email(e, email)).collect();
            if others.len() < named.len() {
                let left: Vec<&str> = others.iter().map(|e| e.as_str()).collect();
                kept.insert(key.into(), json!(left.join("\n")));
            }
        }
        if kept.is_empty() {
            continue;
        }
        n += 1;
        if let Some(by) = by {
            save(records, org, FLAGS, &flag, kept, by).await?;
        }
    }
    Ok(n)
}

/// What there is of a person: a word for it and how many.
pub async fn count(records: &Records, org: &str, email: &str) -> ApiResult<Vec<(String, u64)>> {
    // An empty text would fit every record without an address.
    if email.trim().is_empty() {
        return Ok(vec![]);
    }
    let log = records.coll(signins::SIGN_INS);
    let mut found = vec![(
        "sign-ins".to_owned(),
        log.count_documents(theirs(org, "email", email)).await?,
    )];
    for (module, word) in SENT {
        let mine = theirs(org, "reportedBy", email);
        let n = records.coll(module).count_documents(mine).await?;
        found.push((word.to_owned(), n));
    }
    let n = flags(records, org, email, None).await?;
    found.push(("feature flags".to_owned(), n));
    let n = subscribers::drop_person(records, org, email, false).await?;
    found.push(("status emails asked for".to_owned(), n));
    let n = mails::drop_person(records, org, email, false).await?;
    found.push(("notes of emails sent".to_owned(), n));
    let n = it_desk::drop_person(records, org, email, false).await?;
    found.push(("notes of the IT desk".to_owned(), n));
    Ok(found)
}

/// Takes the person out; answers what there was.
pub async fn erase(
    records: &Records,
    org: &str,
    email: &str,
    by: &str,
) -> ApiResult<Vec<(String, u64)>> {
    let found = count(records, org, email).await?;
    if found.is_empty() {
        return Ok(found);
    }
    signins::drop_where(records, org, theirs(org, "email", email)).await?;
    let blank = doc! { "$set": { "values.reportedBy": Bson::Null, "updatedAt": DateTime::now(), "updatedBy": by }, "$inc": { "version": 1_i64 } };
    for (module, _) in SENT {
        let mine = theirs(org, "reportedBy", email);
        records
            .coll(module)
            .update_many(mine, blank.clone())
            .await?;
    }
    flags(records, org, email, Some(by)).await?;
    subscribers::drop_person(records, org, email, true).await?;
    mails::drop_person(records, org, email, true).await?;
    it_desk::drop_person(records, org, email, true).await?;
    store::revoke(&records.db, org, email).await?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::literal;

    #[test]
    fn a_pattern_finds_only_its_own_text() {
        assert_eq!(literal("a.b+c@x.com"), "a\\.b\\+c\\@x\\.com");
        assert_eq!(literal("Göteborg 1"), "Göteborg 1");
    }
}
