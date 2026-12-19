//! Answers the team saved to write them once, and the placeholders of every text that goes to a person.

use crate::common::{business, conflict, fields};
use crate::store::{self, Kept, Row};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const SAVED: &str = "_social_replies";
const MOST: usize = 100;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Saved {
    /// What the team finds it by.
    pub title: String,
    /// {name}, {first_name}, {handle} and {business} are filled in when it is sent.
    pub text: String,
    /// The public https address of a picture that goes with it.
    pub picture: String,
}

impl Kept for Saved {
    const COLL: &'static str = SAVED;
    const GONE: &'static str = "This saved reply no longer exists.";
}

/// Puts what we know of a person into a text: `who` has their "name" and "handle". What is empty goes with the space
/// before it; a placeholder nobody knows is an error, so that no person ever reads one.
pub async fn fill(
    records: &Records,
    org: &str,
    text: &str,
    who: &[(&str, &str)],
) -> ApiResult<Result<String, String>> {
    let our = if text.contains("{business}") {
        business(records, org).await?
    } else {
        String::new()
    };
    Ok(put(text, &our, who))
}

fn put(text: &str, our: &str, who: &[(&str, &str)]) -> Result<String, String> {
    let is = |k: &str| who.iter().find(|w| w.0 == k).map_or("", |w| w.1.trim());
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        let Some((name, next)) = after.split_once('}') else {
            return Err("A { has no } after it".into());
        };
        let value = match name.trim() {
            "name" => is("name"),
            "first_name" => is("name").split_whitespace().next().unwrap_or_default(),
            "handle" => is("handle").trim_start_matches('@'),
            "business" => our,
            other => return Err(format!("Nothing fills in {{{other}}}: write it out")),
        };
        out.push_str(if value.is_empty() {
            before.trim_end_matches(' ')
        } else {
            before
        });
        out.push_str(value);
        rest = next;
    }
    out.push_str(rest);
    Ok(out.trim().to_owned())
}

/// Meta fetches a picture itself: its address has to be public and https.
pub fn picture_problem(url: &str) -> Option<&'static str> {
    let fine = url.is_empty()
        || url.starts_with("https://") && url.len() > 12 && url.len() <= 2000 && !url.contains(' ');
    (!fine).then_some("Use a public address that starts with https://")
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let mut rows = store::find::<Saved>(records, org, doc! {}).await?;
    rows.sort_by_key(|r| r.data.title.to_lowercase());
    Ok(json!({ "replies": rows.iter().map(Row::json).collect::<Vec<_>>() }))
}

pub async fn store(
    records: &Records,
    org: &str,
    id: Option<&str>,
    rev: Option<i64>,
    mut r: Saved,
    by: &str,
) -> ApiResult<Value> {
    r.title = r.title.trim().to_owned();
    r.text = r.text.trim().to_owned();
    r.picture = r.picture.trim().to_owned();
    let mut problems: Vec<(&str, String)> = Vec::new();
    if !(1..=80).contains(&r.title.chars().count()) {
        problems.push(("title", "Give it a name of 1 to 80 characters".into()));
    }
    if r.text.chars().count() > 1000 || r.text.is_empty() && r.picture.is_empty() {
        problems.push(("text", "Write an answer of 1 to 1,000 characters".into()));
    }
    if let Err(why) = put(&r.text, "x", &[]) {
        problems.push(("text", why));
    }
    if let Some(why) = picture_problem(&r.picture) {
        problems.push(("picture", why.into()));
    }
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let Some(id) = id else {
        if store::count::<Saved>(records, org, doc! {}).await? >= MOST as i64 {
            return Err(conflict(
                "There are 100 saved replies already. Remove one first.",
            ));
        }
        return Ok(store::add(records, org, r, by).await?.json());
    };
    let mut row = store::get::<Saved>(records, org, id).await?;
    store::fresh(&row, rev)?;
    row.data = r;
    Ok(store::put(records, &row).await?.json())
}

pub async fn remove(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    store::get::<Saved>(records, org, id).await?;
    store::remove(records, org, SAVED, doc! { "_id": id }).await?;
    Ok(json!({ "removed": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_what_is_known() {
        let asha = [("name", "Asha Rao"), ("handle", "@asha")];
        let t = "Hi {first_name} ({name}, {handle}), {business} here";
        assert_eq!(
            put(t, "Acme", &asha).unwrap(),
            "Hi Asha (Asha Rao, asha), Acme here"
        );
        assert_eq!(put("Hi {name}!", "", &[]).unwrap(), "Hi!");
        assert!(
            put("It costs {price}", "", &asha)
                .unwrap_err()
                .contains("{price}")
        );
        assert!(put("Hi {name", "", &asha).is_err());
        assert!(picture_problem("http://x.test/a.png").is_some());
        assert!(picture_problem("https://x.test/a.png").is_none() && picture_problem("").is_none());
    }
}
