//! The channels of the organization's Slack workspace, so an alert rule is pointed at one by choosing it. Support holds
//! no key: it asks Integrations (`support.connection-requests.created`, kind `slack.channels`) and hears the answer as
//! `integrations.connection-answers.created`, whose `source` is `support.connection-requests:<id>`.

use portal_engine::asks::Line;
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde_json::Value;

/// How Support asks Integrations.
pub const LINE: Line = Line {
    portal: "support",
    table: "support_connection_requests",
    fallback: "Slack could not be asked.",
};

/// Asks Integrations for the workspace's channels and waits for the answer: `{ team, channels: [{ id, name, private, member }] }`.
/// A refusal says what Integrations or Slack said (no Slack connection, a bad token).
pub async fn channels(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    Ok(LINE.channels(records, org, by).await?)
}
