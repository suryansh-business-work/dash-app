//! What people write themselves: the rules a saved case, plan or bug keeps, and the page of one case (its steps, how it
//! went in manual runs, its bugs, its automated test and the team's comments).

use crate::steps;
use crate::util::{Who, field, iso, live, must_be_staff, text};
use crate::{bugs, runs};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

pub const COMMENTS: &str = "case_comments";
const MAX_COMMENTS: u64 = 500;

/// Looks at every write of the generic pages, MCP tools and workflows before it is saved.
pub async fn before_write(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    if !matches!(draft.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    match draft.module.as_str() {
        "cases" => {
            let tidy = steps::tidy(draft.text("steps")).map_err(|e| field("steps", e))?;
            draft.values.insert("steps".into(), json!(tidy));
            suite_of_project(records, draft).await?;
            assignee(records, draft).await
        }
        "plans" => suite_of_project(records, draft).await,
        "bugs" => {
            let current = draft.current.as_ref().map(|c| c.values.clone());
            bugs::protect(&mut draft.values, current.as_ref());
            assignee(records, draft).await
        }
        _ => Ok(()),
    }
}

/// A new assignee must be able to open the portal; one who left since stays where they were.
async fn assignee(records: &Records, draft: &Draft) -> ApiResult<()> {
    if draft.text("assignee") == draft.was("assignee") {
        return Ok(());
    }
    must_be_staff(records, &draft.org, draft.text("assignee").trim()).await
}

async fn suite_of_project(records: &Records, draft: &Draft) -> ApiResult<()> {
    let suite = draft.text("suite");
    if suite.is_empty() {
        return Ok(());
    }
    match records.get(&draft.org, "suites", suite).await? {
        Some(s) if text(&s.values, "project") != draft.text("project") => {
            Err(field("suite", "This suite belongs to another project."))
        }
        // One that does not exist is refused by the engine's own check of links.
        _ => Ok(()),
    }
}

fn comments(records: &Records) -> Collection<Document> {
    records.db.collection(COMMENTS)
}

fn comment(d: &Document) -> Value {
    json!({
        "id": d.get_str("_id").unwrap_or_default(),
        "body": d.get_str("body").unwrap_or_default(),
        "by": d.get_str("by").unwrap_or_default(),
        "at": d.get_datetime("at").ok().map(|t| iso(*t)),
        "editedAt": d.get_datetime("editedAt").ok().map(|t| iso(*t)),
    })
}

/// The page of one case.
pub async fn case(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let mut case = live(records, org, "cases", id).await?;
    let def = records.def_for(org);
    if let Some(m) = def.module("cases") {
        records
            .with_refs(org, m, std::slice::from_mut(&mut case))
            .await?;
    }
    let find = |module: &'static str, limit: i64| {
        let filter = doc! { "orgId": org, "deletedAt": Bson::Null, "values.case": id };
        async move {
            let docs: Vec<Document> = records
                .coll(module)
                .find(filter)
                .sort(doc! { "createdAt": -1 })
                .limit(limit)
                .await?
                .try_collect()
                .await?;
            Ok::<_, ApiError>(docs.iter().map(RecordView::from_doc).collect::<Vec<_>>())
        }
    };
    let mut history = find("case-results", 20).await?;
    if let Some(m) = def.module("case-results") {
        records.with_refs(org, m, &mut history).await?;
    }
    let bugs: Vec<Value> = find("bugs", 50)
        .await?
        .iter()
        .map(|b| json!({ "id": b.id, "title": text(&b.values, "title"), "status": text(&b.values, "status"), "severity": text(&b.values, "severity") }))
        .collect();
    let said: Vec<Document> = comments(records)
        .find(doc! { "orgId": org, "caseId": id })
        .sort(doc! { "at": 1 })
        .await?
        .try_collect()
        .await?;
    let automated = match text(&case.values, "automatedBy") {
        "" => None,
        name => runs::by_name(records, org, text(&case.values, "project"), name).await?,
    };
    Ok(json!({
        "case": case.json(),
        "steps": steps::parse(text(&case.values, "steps")),
        "history": history.iter().map(|r| json!({
            "id": r.id, "run": r.refs.get("run"), "status": text(&r.values, "status"), "note": text(&r.values, "note"),
            "by": text(&r.values, "executedBy"), "at": text(&r.values, "executedAt"),
        })).collect::<Vec<_>>(),
        "bugs": bugs,
        "automated": automated,
        "comments": said.iter().map(comment).collect::<Vec<_>>(),
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewComment {
    pub body: String,
}

/// The words of a comment, checked.
fn said(body: &str) -> ApiResult<&str> {
    let body = body.trim();
    if body.is_empty() || body.chars().count() > 2000 {
        return Err(field("body", "Write a comment of at most 2000 characters."));
    }
    Ok(body)
}

pub async fn add_comment(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    body: &str,
) -> ApiResult<Value> {
    live(records, org, "cases", id).await?;
    let body = said(body)?;
    if comments(records)
        .count_documents(doc! { "orgId": org, "caseId": id })
        .await?
        >= MAX_COMMENTS
    {
        return Err(ApiError::bad_request(
            "This case has as many comments as it can hold.",
        ));
    }
    let row = doc! { "_id": uuid::Uuid::new_v4().simple().to_string(), "orgId": org, "caseId": id,
    "body": body, "by": &who.email, "at": DateTime::now() };
    comments(records).insert_one(&row).await?;
    Ok(comment(&row))
}

/// Changes what a comment says. Nobody puts words in somebody else's mouth, so only its writer may; the page says that
/// it was edited. `at` is the case and the comment.
pub async fn edit_comment(
    records: &Records,
    org: &str,
    who: &Who,
    at: (&str, &str),
    body: &str,
) -> ApiResult<Value> {
    live(records, org, "cases", at.0).await?;
    let body = said(body)?;
    let key = doc! { "_id": at.1, "orgId": org, "caseId": at.0 };
    let gone = || ApiError::not_found("This comment is gone.");
    let row = comments(records)
        .find_one(key.clone())
        .await?
        .ok_or_else(gone)?;
    if row.get_str("by") != Ok(who.email.as_str()) {
        return Err(ApiError::forbidden("Only its writer can change a comment."));
    }
    if row.get_str("body") == Ok(body) {
        return Ok(comment(&row));
    }
    let set = doc! { "$set": { "body": body, "editedAt": DateTime::now() } };
    let new = comments(records)
        .find_one_and_update(key, set)
        .return_document(ReturnDocument::After)
        .await?;
    new.as_ref().map(comment).ok_or_else(gone)
}

pub async fn remove_comment(
    records: &Records,
    org: &str,
    who: &Who,
    case: &str,
    id: &str,
) -> ApiResult<Value> {
    let key = doc! { "_id": id, "orgId": org, "caseId": case };
    let row = comments(records)
        .find_one(key.clone())
        .await?
        .ok_or_else(|| ApiError::not_found("This comment is gone."))?;
    if !who.manages && row.get_str("by") != Ok(who.email.as_str()) {
        return Err(ApiError::forbidden(
            "Only its writer, an owner or an admin can delete a comment.",
        ));
    }
    comments(records).delete_one(key).await?;
    Ok(json!({ "deleted": true }))
}
