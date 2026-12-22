//! What Tests asks of Integrations, which alone holds the organization's keys: to start a workflow of its CI (kind
//! `github.workflow-dispatch`, answered by the code connection) and to list the channels of its Slack workspace (kind
//! `slack.channels`). Each ask is `tests.connection-requests.created`; the answer comes back as
//! `integrations.connection-answers.created` and is kept by [`LINE`].

use crate::prefs::repo_ok;
use portal_engine::asks::Line;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde_json::{Value, json};

/// How Tests asks Integrations.
pub const LINE: Line = Line {
    portal: "tests",
    table: "tests_connection_requests",
    fallback: "GitHub could not be asked.",
};

/// A workflow to start: `repo` is `owner/name`, `workflow` the file name, `git_ref` the branch or tag.
pub struct Workflow<'a> {
    pub repo: &'a str,
    pub workflow: &'a str,
    pub git_ref: &'a str,
    pub inputs: Value,
}

/// Starts the workflow through the code connection of Integrations and waits for its answer. GitHub does not say which
/// run it started, so the caller puts its own id among the inputs.
pub async fn dispatch(records: &Records, org: &str, by: &str, w: &Workflow<'_>) -> ApiResult<()> {
    let Some((owner, repo)) = w.repo.split_once('/').filter(|_| repo_ok(w.repo)) else {
        return Err(ApiError::bad_request(
            "Write the repository like owner/name.",
        ));
    };
    let args = json!({ "owner": owner, "repo": repo, "workflow": w.workflow, "ref": w.git_ref, "inputs": w.inputs });
    LINE.ask(records, org, "github.workflow-dispatch", "", args, by)
        .await?;
    Ok(())
}

/// The channels of the Slack workspace: `{ team, channels: [{ id, name, private, member }] }`.
pub async fn channels(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    Ok(LINE.channels(records, org, by).await?)
}
