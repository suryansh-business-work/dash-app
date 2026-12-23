//! Who works on a social account. Every account has an owner and a team. Until its owner limits it to them, every member
//! works on it; once limited, only its owner and its team do (and owners and admins of the organization, who are never
//! held back). It covers the posts and messages of the account, and changes to the account itself.

use crate::util::{list, text};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::records::Records;
use portal_engine::tenancy;
use serde_json::{Map, Value};

/// Fields of an account that say who works on it.
const WHO: [&str; 3] = ["owner", "team", "limited"];

fn on(a: &Map<String, Value>, email: &str) -> bool {
    let me = email.to_lowercase();
    let owner = text(a, "owner").unwrap_or_default().to_lowercase();
    owner == me || list(a, "team").iter().any(|t| t.to_lowercase() == me)
}

fn limited(a: &Map<String, Value>) -> bool {
    a.get("limited").and_then(Value::as_bool) == Some(true)
}

/// May this person work on an account with these values?
pub fn works_on(account: &Map<String, Value>, email: &str) -> bool {
    !limited(account) || on(account, email)
}

fn refused(what: &str) -> ApiError {
    ApiError::forbidden(format!(
        "This account is limited to its team. Ask its owner or an admin to {what}."
    ))
}

/// Does the account (a record of `channels`) let this person work on it? `manager`: owners and admins always may.
pub async fn allow(
    records: &Records,
    org: &str,
    email: &str,
    manager: bool,
    channel: &str,
) -> ApiResult<()> {
    if manager || channel.is_empty() {
        return Ok(());
    }
    let account = records.get(org, "channels", channel).await?;
    match account {
        Some(a) if !works_on(&a.values, email) => Err(refused("add you to it")),
        _ => Ok(()),
    }
}

/// Writes of posts, messages and accounts outside this portal's own routes (the record form, an AI app, a workflow).
pub async fn check_write(records: &Records, draft: &Draft) -> ApiResult<()> {
    let by_person = matches!(draft.via, Via::Api | Via::Workflow);
    if !by_person || !matches!(draft.module.as_str(), "posts" | "inbox" | "channels") {
        return Ok(());
    }
    let members = tenancy::members(&records.db, &draft.org).await?;
    let plain = members
        .iter()
        .any(|m| m.email.eq_ignore_ascii_case(&draft.actor) && m.role == "member");
    if !plain {
        return Ok(());
    }
    if draft.module == "channels" {
        return account_write(draft);
    }
    let mut accounts = vec![
        draft.text("account").to_owned(),
        draft.was("account").to_owned(),
    ];
    accounts.sort();
    accounts.dedup();
    for id in accounts.iter().filter(|id| !id.is_empty()) {
        allow(records, &draft.org, &draft.actor, false, id).await?;
    }
    Ok(())
}

/// A member changes an account only while it lets them, and only its owner changes who works on it.
fn account_write(draft: &Draft) -> ApiResult<()> {
    let Some(was) = draft.current.as_ref().map(|c| &c.values) else {
        return Ok(());
    };
    if !works_on(was, &draft.actor) {
        return Err(refused("change it"));
    }
    let mine = text(was, "owner")
        .unwrap_or_default()
        .eq_ignore_ascii_case(&draft.actor);
    let same = |k: &str| draft.values.get(k).is_none_or(|v| Some(v) == was.get(k));
    if draft.kind == WriteKind::Update && !mine && !WHO.iter().all(|k| same(k)) {
        return Err(refused("change who works on it"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn account(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn an_unlimited_account_is_open_and_a_limited_one_is_for_its_people() {
        let open = account(json!({ "owner": "ann@acme.com" }));
        assert!(works_on(&open, "sam@acme.com"));
        let shut =
            account(json!({ "owner": "Ann@acme.com", "team": ["bo@acme.com"], "limited": true }));
        assert!(works_on(&shut, "ann@ACME.com"));
        assert!(works_on(&shut, "Bo@acme.com"));
        assert!(!works_on(&shut, "sam@acme.com"));
        assert!(!works_on(
            &account(json!({ "limited": true })),
            "sam@acme.com"
        ));
    }
}
