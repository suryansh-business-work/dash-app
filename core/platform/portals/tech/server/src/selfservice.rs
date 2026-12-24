//! The page where a customer asks for their account to be deleted, or takes that back, without anybody's help. They
//! prove their email address with a code first. The page never says whether an address is known: it answers every
//! address the same way, and what it knows it says only to whoever typed the right code.

use crate::accounts;
use crate::clock::text;
use crate::codes::{self, MINUTES};
use crate::deletions::{RequestInput, check_request};
use crate::mails::Letter;
use crate::pages::Online;
use crate::routes::field_error;
use crate::{settings, store};
use axum::http::StatusCode;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::{PageCtx, PublicPage};
use portal_engine::ratelimit::Limit;
use portal_engine::records::Records;
use portal_engine::seal::token;
use serde_json::{Value, json};

pub const PAGE: Online = Online {
    kind: "account-deletion",
    field: "deletionLink",
};
const PURPOSE: &str = "deletion";
/// Who the history names for what a customer did on the page.
pub const VISITOR: &str = "deletion-page@visitor";
/// Codes one organization's page sends in a day, so a script cannot write to everybody.
const CODES_A_DAY: u64 = 300;

pub fn page() -> PublicPage {
    PublicPage::new(PAGE.kind, |ctx: PageCtx| async move {
        seen(&ctx.records, &ctx.org).await
    })
    .on_submit(|ctx, body| async move {
        match body["step"].as_str() {
            Some("ask") => ask(&ctx.records, &ctx.org, &body).await,
            Some("confirm") => confirm(&ctx.records, &ctx.org, &body).await,
            _ => Err(ApiError::bad_request("Say what to do: ask or confirm.")),
        }
    })
    .limit(Limit::per_minute(10, 200))
}

async fn seen(records: &Records, org: &str) -> ApiResult<Value> {
    let kept = settings::merged(store::settings(&records.db, org).await?.as_ref());
    let words = &kept["deletions"];
    Ok(
        json!({ "title": words["pageTitle"], "intro": words["pageIntro"], "days": words["retentionDays"] }),
    )
}

async fn ask(records: &Records, org: &str, body: &Value) -> ApiResult<Value> {
    let said = |key: &str| body[key].as_str().unwrap_or_default().trim().to_owned();
    // The same answer for everyone: for robots, for an address with too many codes and for one that gets its code.
    let answer = |id: String| Ok(json!({ "sent": true, "ask": id, "minutes": MINUTES }));
    if !said("website").is_empty() {
        return answer(token(32));
    }
    let (name, reason) = (said("name"), said("reason"));
    if name.chars().count() > 200 {
        return Err(field_error("name", "Use at most 200 characters."));
    }
    let input = RequestInput {
        email: said("email"),
        name: Some(name.clone()),
        reason: Some(reason.clone()),
        channel: Some("website".into()),
        requested_at: None,
        phone: None,
    };
    let values = check_request(&input, &crate::clock::today(), 1).map_err(ApiError::invalid)?;
    let email = text(&values, "email").unwrap_or_default();
    if codes::today(records, org, PURPOSE).await? >= CODES_A_DAY {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "This page has sent many codes today. Try again tomorrow, or write to us.",
        ));
    }
    let keep = body["keep"] == true;
    let about = json!({ "keep": keep, "name": name, "reason": reason });
    let Some(asked) = codes::issue(records, org, PURPOSE, &email, &about).await? else {
        return answer(token(32));
    };
    let letter = Letter {
        kind: "code",
        about: PURPOSE.into(),
        subject: "Your code".into(),
        lines: vec![
            if keep {
                "Somebody asked to keep the account of this address.".into()
            } else {
                "Somebody asked to delete the account of this address.".into()
            },
            format!("Type this code on the page: {}", asked.code),
            format!(
                "It works once, for {MINUTES} minutes. If it was not you, do nothing: without the code nothing happens."
            ),
        ],
        ..Letter::default()
    };
    letter.send(records, org, &[(email, None)], VISITOR).await?;
    answer(asked.id)
}

async fn confirm(records: &Records, org: &str, body: &Value) -> ApiResult<Value> {
    let said = |key: &str| body[key].as_str().unwrap_or_default().to_owned();
    let proven = codes::redeem(records, org, PURPOSE, &said("ask"), &said("code")).await?;
    let Some((email, about)) = proven else {
        return Err(field_error(
            "code",
            "This code is wrong or no longer works. Check it, or ask for a new one.",
        ));
    };
    let waits = accounts::waiting_for(records, org, &email).await?;
    let day = |r: &portal_engine::records::RecordView| text(&r.values, "scheduledDeleteAt");
    if about["keep"] == true {
        let Some(r) = waits else {
            return Ok(json!({ "state": "nothing" }));
        };
        let note = Some("Taken back on the page");
        accounts::cancel(records, org, &r.id, note, VISITOR).await?;
        return Ok(json!({ "state": "kept" }));
    }
    if let Some(r) = waits {
        return Ok(json!({ "state": "waiting", "day": day(&r) }));
    }
    let word = |key: &str| about[key].as_str().map(str::to_owned);
    let input = RequestInput {
        email,
        name: word("name"),
        reason: word("reason"),
        channel: Some("website".into()),
        requested_at: None,
        phone: None,
    };
    let made = accounts::ask(records, org, &input, VISITOR).await?;
    Ok(json!({ "state": "asked", "day": made["request"]["values"]["scheduledDeleteAt"] }))
}
