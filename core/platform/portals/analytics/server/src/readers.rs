//! Who may open the ready dashboards. Each has its usual readers: everybody in Analytics, or, where the numbers are
//! another portal's own, its owners and admins and the members who may open that portal. Owners and admins narrow or
//! widen that per dashboard. The rule holds for the page, its export, saved reports, figures on own dashboards,
//! insights, alerts and the assistant's tools alike. Two are not theirs to change: the time tracker is always for
//! owners and admins, and test runs for the platform team.

use crate::audit;
use crate::boards::{self, AREAS, WORK, area_of};
use crate::departments::department;
use crate::metrics::{OWN_FIGURE, Viewer};
use crate::routes::manager;
use crate::store::{self, s};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc, from_document};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::Draft;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::Records;
use portal_engine::tenancy;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

const READERS: &str = "_board_readers";
/// The most people named for one dashboard.
const MOST: usize = 200;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    /// The dashboard's usual readers.
    #[default]
    Usual,
    /// Owners and admins only.
    Managers,
    /// Owners, admins and the people named.
    People,
    /// Everybody who may open Analytics.
    Team,
}

/// Who opens one dashboard.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    pub who: Who,
    /// With people: the email addresses of members.
    pub emails: Vec<String>,
}

/// The dashboards an organization decides about.
fn decided(area: &str) -> bool {
    !matches!(area, "product" | "testing" | WORK) && AREAS.iter().any(|(a, _)| *a == area)
}

fn usual(viewer: &Viewer, area: &str) -> bool {
    match department(area) {
        Some(d) => d.portals.iter().all(|p| viewer.opens(p)),
        None => area != WORK,
    }
}

/// What an organization decided, by dashboard.
#[derive(Debug, Default)]
pub struct Rules(HashMap<String, Rule>);

impl Rules {
    pub fn open(&self, viewer: &Viewer, area: &str) -> bool {
        if viewer.all {
            return true;
        }
        let Some(rule) = self.0.get(area).filter(|_| decided(area)) else {
            return usual(viewer, area);
        };
        match rule.who {
            Who::Usual => usual(viewer, area),
            Who::Managers => false,
            Who::People => rule.emails.contains(&viewer.email),
            Who::Team => true,
        }
    }
}

pub async fn rules_of(db: &Database, org: &str) -> Result<Rules, mongodb::error::Error> {
    let rows: Vec<Document> = store::coll(db, READERS)
        .find(doc! { "orgId": org })
        .await?
        .try_collect()
        .await?;
    let rule = |d: &Document| {
        let mut plain = Document::new();
        plain.insert("who", d.get("who")?.clone());
        plain.insert("emails", d.get("emails")?.clone());
        from_document(plain).ok()
    };
    Ok(Rules(
        rows.iter()
            .filter_map(|d| Some((s(d, "area"), rule(d)?)))
            .collect(),
    ))
}

/// Refuses, in words, a dashboard this person may not open.
pub async fn allow(db: &Database, org: &str, viewer: &Viewer, area: &str) -> ApiResult<()> {
    if viewer.all || rules_of(db, org).await?.open(viewer, area) {
        return Ok(());
    }
    Err(ApiError::forbidden(if area == WORK {
        "Everybody’s working time is for the organization’s owners and admins.".to_owned()
    } else {
        let name = boards::area_label(area);
        format!(
            "The dashboard {name} is not open to you. An owner or admin can change that under Data access."
        )
    }))
}

/// The dashboards a record names and did not name before.
fn added(draft: &Draft) -> Vec<String> {
    let list = |v: Option<&Value>| match v {
        Some(Value::String(tile)) if tile != OWN_FIGURE => vec![area_of(tile).to_owned()],
        Some(Value::Array(pages)) => pages
            .iter()
            .filter_map(|p| p.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };
    let key = match draft.module.as_str() {
        "alerts" => "tile",
        "reports" | "mail-subscribers" => "pages",
        _ => return Vec::new(),
    };
    let before = list(draft.current.as_ref().and_then(|c| c.values.get(key)));
    let mut now = list(draft.values.get(key));
    now.retain(|a| !before.contains(a));
    now
}

/// Nobody has the numbers of a dashboard mailed that they may not open.
pub async fn check_write(records: &Records, draft: &Draft) -> ApiResult<()> {
    let areas = added(draft);
    if areas.is_empty() {
        return Ok(());
    }
    let viewer = Viewer::of_actor(records, &draft.org, &draft.actor).await?;
    let rules = rules_of(&records.db, &draft.org).await?;
    let Some(closed) = areas.iter().find(|a| !rules.open(&viewer, a)) else {
        return Ok(());
    };
    let key = if draft.module == "alerts" {
        "tile"
    } else {
        "pages"
    };
    let words = format!(
        "The dashboard {} is not open to you.",
        boards::area_label(closed)
    );
    Err(wrong(key, &words))
}

fn wrong(field: &str, words: &str) -> ApiError {
    let mut e = FieldErrors::new();
    e.insert(field.into(), words.into());
    ApiError::invalid(e)
}

/// "Finance" for a department's portal, as the platform names it.
fn portal_name(records: &Records, id: &str) -> String {
    let book = records.definitions();
    let known = book.portals.iter().find(|p| p.id == id);
    known.map_or_else(|| id.to_owned(), |p| p.name.clone())
}

/// Every dashboard that can be decided about with its rule, and the members there are to choose from.
pub async fn list_of(records: &Records, org: &str) -> ApiResult<Value> {
    let rules = rules_of(&records.db, org).await?;
    let boards: Vec<Value> = AREAS
        .iter()
        .filter(|(a, _)| decided(a))
        .map(|(area, label)| {
            let rule = rules.0.get(*area).cloned().unwrap_or_default();
            let portals = department(area).map_or(&[][..], |d| d.portals);
            let portals: Vec<String> = portals.iter().map(|p| portal_name(records, p)).collect();
            json!({ "area": area, "label": label, "who": rule.who, "emails": rule.emails, "portals": portals })
        })
        .collect();
    let members: Vec<String> = tenancy::members(&records.db, org)
        .await?
        .into_iter()
        .filter(|m| m.role == "member")
        .map(|m| m.email.to_lowercase())
        .collect();
    Ok(json!({ "boards": boards, "members": members }))
}

pub async fn save(
    records: &Records,
    org: &str,
    by: &str,
    area: &str,
    mut rule: Rule,
) -> ApiResult<Value> {
    if !decided(area) {
        return Err(ApiError::not_found("No such dashboard."));
    }
    let mut emails: Vec<String> = Vec::new();
    for e in rule.emails.iter().map(|e| e.trim().to_lowercase()) {
        if !e.is_empty() && !emails.contains(&e) {
            emails.push(e);
        }
    }
    rule.emails = if rule.who == Who::People {
        emails
    } else {
        Vec::new()
    };
    if rule.who == Who::People {
        if rule.emails.is_empty() || rule.emails.len() > MOST {
            return Err(wrong("emails", "Choose 1 to 200 people."));
        }
        let members = tenancy::members(&records.db, org).await?;
        let known = |e: &String| members.iter().any(|m| m.email.eq_ignore_ascii_case(e));
        if !rule.emails.iter().all(known) {
            return Err(wrong("emails", "Choose members of this organization."));
        }
    }
    let who = json!(rule.who);
    store::coll(&records.db, READERS)
        .update_one(
            doc! { "_id": format!("{org}|{area}") },
            doc! { "$set": {
                "orgId": org, "area": area, "who": who.as_str(), "emails": &rule.emails, "by": by, "at": DateTime::now(),
            } },
        )
        .upsert(true)
        .await?;
    let about = (area, boards::area_label(area));
    audit::publish(
        records,
        org,
        by,
        "dashboard-readers.updated",
        about,
        json!(rule),
    )
    .await;
    Ok(json!({ "area": area, "who": rule.who, "emails": rule.emails }))
}

/// The alerts on dashboards this person may not open: they see that one tripped, not its number.
pub async fn hidden_alerts(
    records: &Records,
    org: &str,
    viewer: &Viewer,
) -> Result<Vec<Bson>, mongodb::error::Error> {
    let rules = rules_of(&records.db, org).await?;
    let alerts = records.coll("alerts");
    let tiles = alerts
        .distinct("values.tile", doc! { "orgId": org })
        .await?;
    let closed: Vec<&str> = tiles
        .iter()
        .filter_map(Bson::as_str)
        .filter(|t| *t == OWN_FIGURE || !rules.open(viewer, area_of(t)))
        .collect();
    let f = doc! { "orgId": org, "values.tile": { "$in": closed } };
    alerts.distinct("_id", f).await
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/readers", get(list))
        .route("/o/{org}/analytics/readers/{area}", put(change))
}

const WHAT: &str = "choose who opens a dashboard";

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org, WHAT).await?;
    Ok(Json(list_of(&state.records, &org).await?))
}

async fn change(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, area)): Path<(String, String)>,
    Json(rule): Json<Rule>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org, WHAT).await?;
    Ok(Json(
        save(&state.records, &org, &user.email, &area, rule).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(portals: &[&str]) -> Viewer {
        Viewer::of_member(&tenancy::Member {
            email: "Mia@acme.test".into(),
            role: "member".into(),
            portals: portals.iter().map(|p| (*p).to_owned()).collect(),
        })
    }

    fn rules(area: &str, who: Who, emails: &[&str]) -> Rules {
        let emails = emails.iter().map(|e| (*e).to_owned()).collect();
        Rules(HashMap::from([(area.to_owned(), Rule { who, emails })]))
    }

    #[test]
    fn a_departments_dashboard_is_usually_for_who_opens_its_portal() {
        let none = Rules::default();
        let (plain, finance) = (member(&["analytics"]), member(&["analytics", "finance"]));
        for (viewer, area, open) in [
            (&plain, "revenue", true),
            (&plain, "installs", true),
            (&plain, "payments", false),
            (&finance, "payments", true),
            (&finance, "people", false),
            (&finance, WORK, false),
            (&Viewer::everything("ana@acme.test"), WORK, true),
        ] {
            assert_eq!(none.open(viewer, area), open, "{area}");
        }
    }

    #[test]
    fn the_rule_narrows_and_widens() {
        let v = member(&["analytics"]);
        assert!(!rules("revenue", Who::Managers, &[]).open(&v, "revenue"));
        assert!(rules("people", Who::Team, &[]).open(&v, "people"));
        assert!(rules("costs", Who::People, &["mia@acme.test"]).open(&v, "costs"));
        assert!(!rules("costs", Who::People, &["raj@acme.test"]).open(&v, "costs"));
        assert!(!rules("people", Who::Usual, &[]).open(&v, "people"));
        // Not the organization's to decide.
        assert!(!rules(WORK, Who::Team, &[]).open(&v, WORK));
    }
}
