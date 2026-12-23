//! Email warm-up. A pool of mailboxes that send each other short, different, AI-written mails and answer some of them,
//! so that the mailboxes build a good name with mail providers before they carry real mail. Each part is a file:
//!
//! - [`plan`]: the arithmetic (quota, window, health, status); [`settings`]: the organization's plan and its tag.
//! - [`pool`]: the mailboxes; [`log`]: every mail tried and where it landed; [`dash`]: the dashboard.
//! - [`engine`]: the round that sends, finds, files, answers and judges; [`compose`]: the AI writer and its prompts.
//! - [`provider`]: what the providers must do (answered by Integrations); [`domain`]: SPF, DKIM, DMARC and block lists.
//! - [`routes`] and [`tools`]: the HTTP routes and the MCP tools, both for owners and admins only.

mod chance;
pub mod compose;
pub mod dash;
pub mod domain;
pub mod engine;
#[cfg(test)]
pub mod fakes;
pub mod log;
pub mod plan;
pub mod pool;
pub mod provider;
pub mod routes;
pub mod settings;
pub mod tools;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_engine;
#[cfg(test)]
mod tests_tools;
#[cfg(test)]
mod tests_via;

use domain::{Dns, Network};
use engine::Services;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, Records};
use provider::{Provider, Via};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// Another Gmail mailbox to connect for the pool.
#[derive(Debug, Default, serde::Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct NewGmail {
    /// The id of a Gmail mailbox (from list_warmup_accounts) whose developer app the new one signs in through.
    pub like: String,
    /// What to call it, at most 60 characters.
    pub name: String,
}

/// The providers and the name system a round talks to.
pub struct Stack {
    pub provider: Arc<dyn Provider>,
    pub dns: Arc<dyn Dns>,
}

impl Stack {
    pub fn services(&self) -> Services<'_> {
        Services {
            provider: self.provider.as_ref(),
            dns: self.dns.as_ref(),
        }
    }
}

/// The real stack: questions to Integrations and to the name system. Tests may put their own in its place.
pub fn stack(records: &Records) -> Stack {
    #[cfg(test)]
    if let Some(s) = fakes::installed(records) {
        return s;
    }
    Stack {
        provider: Arc::new(Via {
            records: records.clone(),
        }),
        dns: Arc::new(Network),
    }
}

/// The indexes of the collections of the warm-up.
pub async fn ensure(records: &Records) -> Result<(), String> {
    log::ensure_indexes(records).await?;
    domain::ensure_indexes(records).await
}

/// The prompts the AI library lists.
pub fn prompts() -> Vec<portal_engine::ai::PromptDef> {
    compose::prompts()
}

/// Every five minutes, for every organization.
pub fn schedule() -> portal_engine::schedule::Schedule {
    portal_engine::schedule::Schedule::every(
        "communications.warmup",
        Duration::from_secs(300),
        |records| async move {
            let stack = stack(&records);
            for org in portal_engine::schedule::orgs(&records).await? {
                let now = crate::routes::now_ms();
                engine::round(&records, &org, &stack.services(), now)
                    .await
                    .map_err(|e| e.message)?;
            }
            Ok(())
        },
    )
    .lease(Duration::from_secs(900))
}

/// The accounts that may join the pool, by kind. A Gmail one says what it may do for the warm-up: `off`, `ready` (the only
/// one that can join) or `reauthorize`; an email sender has none.
pub async fn accounts(records: &Records, org: &str, actor: &Actor) -> ApiResult<Value> {
    let found = stack(records).provider.accounts(org, actor).await?;
    let show = |list: &[provider::Account]| -> Vec<Value> {
        list.iter()
            .map(
                |a| json!({ "id": a.id, "name": a.name, "address": a.address, "warmup": a.warmup }),
            )
            .collect()
    };
    Ok(json!({ "gmail": show(&found.gmail), "senders": show(&found.senders), "note": found.note }))
}

/// The pool, each Gmail mailbox with what its connection may do for the warm-up. When Integrations cannot tell, the
/// pool is still shown, without it.
pub async fn mailboxes(records: &Records, org: &str, actor: &Actor) -> ApiResult<Value> {
    let mut pool = pool::list(records, org, crate::routes::now_ms()).await?;
    let states = stack(records)
        .provider
        .states(org, actor)
        .await
        .unwrap_or_default();
    for m in pool["items"].as_array_mut().into_iter().flatten() {
        let state = states.get(m["connection"].as_str().unwrap_or_default());
        if m["kind"] == "gmail" && state.is_some() {
            m["warmup"] = json!(state);
        }
    }
    Ok(pool)
}

/// The provider's sign-in page for a Gmail mailbox of the organization (one that joined the pool, or may), asking for the
/// permission the warm-up needs at once. The answer is `{ id, url }`.
pub async fn authorize(
    records: &Records,
    org: &str,
    connection: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    let provider = stack(records).provider;
    let found = provider.accounts(org, actor).await?;
    if !found.gmail.iter().any(|a| a.id == connection.trim()) {
        return Err(portal_engine::error::ApiError::not_found(
            "That Gmail mailbox is not connected.",
        ));
    }
    provider.sign_in(org, connection.trim(), actor).await
}

/// Another Gmail mailbox for the pool: the sign-in page, signed in through the app of the Gmail mailbox `like`.
pub async fn connect_new(
    records: &Records,
    org: &str,
    new: &NewGmail,
    actor: &Actor,
) -> ApiResult<Value> {
    let name = crate::mailboxes::name_of(&new.name)?;
    let provider = stack(records).provider;
    let found = provider.accounts(org, actor).await?;
    if !found.gmail.iter().any(|a| a.id == new.like.trim()) {
        let why = "Choose one of the Gmail mailboxes offered.".to_owned();
        return Err(crate::routes::invalid(&[("like", why)]));
    }
    provider
        .sign_in_new(org, new.like.trim(), name, actor)
        .await
}

/// Switches a mailbox on or off.
pub async fn switch(
    records: &Records,
    org: &str,
    id: &str,
    on: bool,
    actor: &Actor,
) -> ApiResult<Value> {
    pool::set_enabled(records, org, id, on, actor).await
}

/// Run now for one mailbox.
pub async fn run(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let stack = stack(records);
    engine::run_now(records, org, &stack.services(), id, crate::routes::now_ms()).await
}

/// The kept domain checks of the pool.
pub async fn domains(records: &Records, org: &str) -> ApiResult<Value> {
    let boxes = pool::all(records, org).await?;
    Ok(json!({ "items": domain::list(records, org, &boxes).await? }))
}

/// Checks a domain of the pool now.
pub async fn recheck(records: &Records, org: &str, name: &str) -> ApiResult<Value> {
    let boxes = pool::all(records, org).await?;
    let stack = stack(records);
    domain::check_pool_domain(
        records,
        org,
        stack.dns.as_ref(),
        &boxes,
        name,
        crate::routes::now_ms(),
    )
    .await
}

/// The dashboard.
pub async fn dashboard(records: &Records, org: &str, days: i64) -> ApiResult<Value> {
    dash::dashboard(records, org, days, crate::routes::now_ms()).await
}

/// A mailbox joins the pool.
pub async fn add(records: &Records, org: &str, new: &pool::New, actor: &Actor) -> ApiResult<Value> {
    let stack = stack(records);
    pool::add(records, org, stack.provider.as_ref(), new, actor).await
}

/// A mailbox leaves the pool; the kept domain answers of domains nobody uses go too.
pub async fn remove(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<Value> {
    let out = pool::remove(records, org, id, actor).await?;
    let boxes = pool::all(records, org).await?;
    domain::forget_unused(records, org, &boxes).await?;
    Ok(out)
}
