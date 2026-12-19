//! Approval requests other portals send, so everything that waits for a yes is in one inbox. A portal publishes
//! `<portal>.approval-requests.asked` with `data: { ref, title, requestedBy, type?, summary?, details?, subjectName?,
//! subjectEmail?, dueDate?, link?, access? }`, and `<portal>.approval-requests.closed` (`data: { ref }`) when it is no longer
//! needed. `access` is a change of access that Admin makes once it is approved ([`crate::access_requests`]). The answer goes back as `admin.approvals.updated`, whose `source` is `<portal>:<ref>` again.

use crate::access_requests;
use crate::people;
use crate::routes::{save, str_of};
use portal_engine::catalog::catalog;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Records};
use portal_engine::values::{is_email, parse_date};
use serde_json::{Map, Value, json};

const MODULE: &str = "approvals";
const ASKED: &str = "approval-requests.asked";
const CLOSED: &str = "approval-requests.closed";

pub fn bindings() -> [String; 2] {
    [ASKED, CLOSED].map(|what| format!("*.{what}"))
}

/// A page of the asking portal: a path of its own host and nothing else.
fn page(link: &str) -> Option<&str> {
    let ok = link.starts_with('/')
        && !link.starts_with("//")
        && link.chars().count() <= 500
        && !link.chars().any(|c| c == '\\' || c.is_control());
    ok.then_some(link)
}

pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(what) = ev
        .kind
        .strip_prefix(ev.source.as_str())
        .and_then(|k| k.strip_prefix('.'))
    else {
        return Ok(());
    };
    let text = |k: &str| ev.data.get(k).and_then(Value::as_str).unwrap_or("").trim();
    let known = ev.source != "admin" && catalog().app(&ev.source).is_some();
    if !known || ev.org_id.is_empty() || text("ref").is_empty() {
        return Ok(());
    }
    let source = format!("{}:{}", ev.source, text("ref"));
    let there = records.find_by_source(&ev.org_id, MODULE, &source).await?;
    match (what, there) {
        (ASKED, None) => ask(records, ev, source).await,
        (CLOSED, Some(r)) if str_of(&r.values, "status") == "pending" => {
            let set = Map::from_iter([("status".to_owned(), json!("withdrawn"))]);
            let by = people::address(&ev.actor);
            save(records, &ev.org_id, MODULE, &r, set, r.version, &by)
                .await
                .map(|_| ())
        }
        (CLOSED, Some(r)) => {
            access_requests::closed(records, &ev.org_id, &r, &people::address(&ev.actor)).await
        }
        _ => Ok(()),
    }
}

/// Writes the request down. Whoever sent it decides nothing here: it waits, undecided, in the name of who asked.
async fn ask(records: &Records, ev: &Envelope, source: String) -> ApiResult<()> {
    let text = |k: &str| ev.data.get(k).and_then(Value::as_str).unwrap_or("").trim();
    let asker = text("requestedBy").to_lowercase();
    if text("title").is_empty() || !is_email(&asker) {
        return Ok(()); // nobody could be told what was decided, or about what
    }
    let mut values = Map::from_iter([
        ("status".to_owned(), json!("pending")),
        ("sourcePortal".to_owned(), json!(ev.source)),
        ("requestedBy".to_owned(), json!(asker)),
    ]);
    for (key, max) in [
        ("title", 200),
        ("summary", 2000),
        ("details", 4000),
        ("subjectName", 120),
    ] {
        let short: String = text(key).chars().take(max).collect();
        if !short.is_empty() {
            values.insert(key.into(), json!(short));
        }
    }
    let subject = text("subjectEmail").to_lowercase();
    if is_email(&subject) {
        values.insert("subjectEmail".into(), json!(subject));
    }
    if parse_date(text("dueDate")).is_some() {
        values.insert("dueDate".into(), json!(text("dueDate")));
    }
    values.extend(access_requests::wanted(&ev.data).unwrap_or_default());
    if let Some(link) = page(text("link")) {
        values.insert("link".into(), json!(link));
    }
    // An organization may have dropped this type from its own list.
    let def = records.def_for(&ev.org_id);
    let field = def.module(MODULE).and_then(|m| m.field("type"));
    if field.is_some_and(|f| f.has_option(text("type"))) {
        values.insert("type".into(), json!(text("type")));
    }
    records
        .create(
            &ev.org_id,
            MODULE,
            &values,
            Some(source),
            &Actor::person(&asker),
        )
        .await
        .map(|_| ())
}

#[cfg(test)]
mod unit {
    use super::page;

    #[test]
    fn a_link_stays_in_the_portal_that_asked() {
        assert_eq!(
            page("/o/acme/expenses/1?x=2"),
            Some("/o/acme/expenses/1?x=2")
        );
        for bad in [
            "",
            "https://evil.example",
            "//evil.example",
            "/\\evil.example",
            "javascript:alert(1)",
            "/a\nb",
        ] {
            assert_eq!(page(bad), None, "{bad}");
        }
    }
}
