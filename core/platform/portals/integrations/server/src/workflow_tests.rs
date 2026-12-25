//! Starting a workflow of the code host for the Tests portal: who may ask, what is sent to GitHub, and what is refused.

use crate::inbound_tests::harness_with;
use crate::mock_tests::{Seen, conn, mock};
use serde_json::{Value, json};

#[test]
fn only_tests_and_mobile_apps_may_start_a_workflow() {
    use crate::requests_in::allowed;
    assert!(allowed("tests", "github.workflow-dispatch"));
    assert!(allowed("mobile", "github.workflow-dispatch") && !allowed("mobile", "slack.channels"));
    assert!(allowed("tests", "slack.channels"));
    assert!(!allowed("tests", "slack.history") && !allowed("tests", "github.repos"));
    for portal in [
        "intel",
        "tech",
        "finance",
        "support",
        "communications",
        "crm",
    ] {
        assert!(!allowed(portal, "github.workflow-dispatch"), "{portal}");
    }
    assert!(crate::ops::changes("github.workflow-dispatch"));
}

#[tokio::test]
async fn a_workflow_is_started_with_the_connections_token() {
    let (ctx, seen) = mock(vec![(
        "/repos/acme/web/actions/workflows/e2e.yml/dispatches",
        (204, Value::Null, vec![]),
    )])
    .await;
    let (_, ext) = harness_with(ctx).await;
    let mut gh = conn(
        "github",
        json!({ "owner": "acme" }),
        json!({ "token": "gh-t" }),
    );
    let go = async |c: &mut crate::store::Conn, args: Value| {
        crate::sources::work(&ext, c, "github.workflow-dispatch", &args).await
    };
    let said = go(
        &mut gh,
        json!({ "repo": "web", "workflow": "e2e.yml", "ref": "feature/x-1", "inputs": { "dispatch_id": "abc", "count": 3, "on": true } }),
    )
    .await
    .unwrap();
    assert_eq!(said["repository"], "acme/web");
    assert_eq!(said["ref"], "feature/x-1");
    let sent: Vec<Seen> = seen.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (sent[0].method.as_str(), sent[0].auth.as_str()),
        ("POST", "Bearer gh-t")
    );
    assert_eq!(
        sent[0].json(),
        json!({ "ref": "feature/x-1", "inputs": { "dispatch_id": "abc", "count": "3", "on": "true" } })
    );
    // An owner of the arguments wins over the connection's.
    let said = go(
        &mut gh,
        json!({ "owner": "other", "repo": "web", "workflow": "e2e.yml", "ref": "main" }),
    )
    .await;
    assert!(said.unwrap_err().contains("404"));
    for (args, why) in [
        (
            json!({ "repo": "web", "workflow": "a b.yml", "ref": "main" }),
            "file name",
        ),
        (
            json!({ "repo": "web", "workflow": "e2e.yml", "ref": "a..b" }),
            "branch or tag",
        ),
        (
            json!({ "repo": "web", "workflow": "e2e.yml", "ref": "" }),
            "branch or tag",
        ),
        (
            json!({ "repo": "web", "workflow": "e2e.yml", "ref": "main", "inputs": { "a b": "x" } }),
            "not valid",
        ),
        (
            json!({ "repo": "web", "workflow": "e2e.yml", "ref": "main", "inputs": { "a": "x".repeat(1001) } }),
            "not valid",
        ),
        (
            json!({ "repo": "", "workflow": "e2e.yml", "ref": "main" }),
            "repository",
        ),
    ] {
        let e = go(&mut gh, args).await.unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    let many: serde_json::Map<String, Value> =
        (0..26).map(|i| (format!("k{i}"), json!("v"))).collect();
    let e = go(
        &mut gh,
        json!({ "repo": "web", "workflow": "e2e.yml", "ref": "main", "inputs": many }),
    )
    .await
    .unwrap_err();
    assert!(e.contains("at most 25"), "{e}");
    // Another provider's connection cannot start it.
    let mut chat = conn("slack", json!({}), json!({ "bot_token": "x" }));
    let e = go(
        &mut chat,
        json!({ "repo": "web", "workflow": "e2e.yml", "ref": "main" }),
    )
    .await
    .unwrap_err();
    assert!(e.contains("needs a github connection"), "{e}");
    // GitHub's own refusal is passed on.
    let (ctx, _) = mock(vec![(
        "/repos/acme/web/actions/workflows/e2e.yml/dispatches",
        (
            422,
            json!({ "message": "Workflow does not have 'workflow_dispatch' trigger" }),
            vec![],
        ),
    )])
    .await;
    let (_, ext) = harness_with(ctx).await;
    let e = crate::sources::work(
        &ext,
        &mut gh,
        "github.workflow-dispatch",
        &json!({ "repo": "web", "workflow": "e2e.yml", "ref": "main" }),
    )
    .await
    .unwrap_err();
    assert!(
        e.starts_with("GitHub: 422") && e.contains("workflow_dispatch"),
        "{e}"
    );
}
