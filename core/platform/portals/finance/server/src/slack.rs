//! The channels of the organization's Slack workspace, so an alert rule is pointed at one by choosing it. Finance holds
//! no key: it asks Integrations (`finance.connection-requests.created`, kind `slack.channels`) and hears the answer as
//! `integrations.connection-answers.created`, whose `source` is `finance.connection-requests:<id>`.

use portal_engine::asks::Line;
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde_json::Value;

/// How Finance asks Integrations.
pub const LINE: Line = Line {
    portal: "finance",
    table: "finance_connection_requests",
    fallback: "Slack could not be asked.",
};

/// Asks Integrations for the workspace's channels and waits for the answer: `{ team, channels: [{ id, name, private, member }] }`.
/// A refusal says what Integrations or Slack said (no Slack connection, a bad token).
pub async fn channels(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    Ok(LINE.channels(records, org, by).await?)
}

/// What a rule's destination must look like for its channel; `None` when it is fine. A Slack destination is the id of
/// a channel chosen from the workspace (older rules may hold a name like `#finance`).
pub fn destination_problem(channel: &str, to: &str) -> Option<&'static str> {
    let to = to.trim();
    match channel {
        "email" if !to.contains('@') || to.contains(char::is_whitespace) => {
            Some("Enter an email address.")
        }
        "slack" if to.is_empty() || to.contains(char::is_whitespace) => {
            Some("Choose a Slack channel.")
        }
        "whatsapp"
            if to.trim_start_matches('+').len() < 8
                || !to
                    .trim_start_matches('+')
                    .chars()
                    .all(|c| c.is_ascii_digit()) =>
        {
            Some("Enter a WhatsApp number with its country code.")
        }
        _ => None,
    }
}
