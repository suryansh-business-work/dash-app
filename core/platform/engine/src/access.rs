//! What a member may do in this portal (README "Read-only members and pages"). Without a word about them a member may
//! open every page and change what the portal lets members change. An owner or admin of the organization can let
//! someone only read, or only open some pages. Owners, admins and platform admins are never limited.
//!
//! A role from the Admin portal can do the same: whoever the roles let only see this portal only reads here. Admin tells
//! it ([`BY_ROLE`]), and every portal keeps who it is about. In a portal whose `portal.json` says `"roleManagers": true`,
//! a member whose roles give Manage there is a [`MANAGER`] of it: like an owner or admin in this one portal, and a plain
//! member everywhere else. Only owners and admins decide who may do what, also there.
//!
//! The server decides, whatever the page shows: [`guard`] stands before every `/api/o/:org/…` route and
//! [`Limits::opens`] before the tools of AI apps. A page of the portal's own can be given out only when `portal.json`
//! names the routes it needs (`"paths"`): someone limited to some pages gets nothing that no page of theirs names.

use crate::auth::User;
use crate::def::{PortalDef, Section, SectionKind};
use crate::error::{ApiError, ApiResult};
use crate::events::Envelope;
use crate::http::{AppState, limited};
use crate::mcp::McpTool;
use crate::records::Records;
use crate::staff::Staff;
use crate::tenancy::MEMBERS;
use axum::extract::rejection::RawPathParamsRejection;
use axum::extract::{MatchedPath, Path, Query, RawPathParams, Request, State};
use axum::http::{HeaderMap, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{self, DateTime, Document, doc};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const ACCESS: &str = "_access";
/// Who only reads here because of a role, one document per organization.
pub(crate) const ROLE_READERS: &str = "_role_readers";
/// The role, in this one portal, of a member who runs it by a role from Admin.
pub const MANAGER: &str = "manager";
/// What Admin sends when a role or who holds it changed, and to every portal that starts: `readers`, the emails per
/// portal of the members whose roles let them only see it, and `managers`, the same for those who manage it.
pub const BY_ROLE: &str = "admin.role-readers.snapshot";
/// Routes about the person alone: open to everyone, for writing too.
const OWN: [&str; 4] = ["views", "layouts", "language", "screen-errors"];
/// Routes every page needs. Each shows only what its viewer may see.
const EVERY_PAGE: [&str; 7] = [
    "i18n", "live", "staff", "jobs", "files", "search", "waiting",
];

/// How far a member may go.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Limits {
    /// They change nothing.
    pub read_only: bool,
    /// The ids of the pages they may open; null: every page.
    pub pages: Option<Vec<String>>,
}

/// The pages a member can be limited to.
fn offered(def: &PortalDef) -> impl Iterator<Item = &Section> {
    def.sections.iter().filter(|s| match s.kind {
        SectionKind::Custom => !s.admin && s.paths.is_some(),
        SectionKind::Members | SectionKind::Lists => false,
        _ => !s.admin,
    })
}

/// Does `path` of a page (`error-groups`, `POST logs/{module}/search`) name `route`?
fn names(path: &str, route: &str) -> bool {
    let path = path.strip_prefix("POST ").unwrap_or(path);
    route
        .strip_prefix(path)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Limits {
    fn open<'a>(&'a self, def: &'a PortalDef) -> impl Iterator<Item = &'a Section> {
        let mine = |s: &&Section| self.pages.as_ref().is_none_or(|p| p.contains(&s.id));
        offered(def).filter(mine)
    }

    /// May they see the records of `module`?
    pub fn opens(&self, def: &PortalDef, module: &str) -> bool {
        let shows = |s: &Section| s.module.as_deref() == Some(module);
        self.pages.is_none() || self.open(def).any(shows)
    }

    /// May they open the overview?
    pub fn overview(&self, def: &PortalDef) -> bool {
        self.pages.is_none() || self.open(def).any(|s| s.kind == SectionKind::Overview)
    }

    /// Why a call to `route` (`m/{module}/{id}`, without the organization) is not theirs to make, if it is not.
    fn refusal(
        &self,
        def: &PortalDef,
        method: &Method,
        route: &str,
        module: Option<&str>,
    ) -> Option<&'static str> {
        let first = route.split('/').next().unwrap_or_default();
        if OWN.contains(&first) {
            return None;
        }
        let asks = |s: &Section| {
            let mut paths = s.paths.iter().flatten();
            *method == Method::POST && paths.any(|p| p.strip_prefix("POST ") == Some(route))
        };
        let reads = matches!(*method, Method::GET | Method::HEAD) || def.sections.iter().any(asks);
        if self.read_only && !reads {
            return Some("You can only read in this portal. Ask an owner or admin to change that.");
        }
        let open = EVERY_PAGE.contains(&first)
            || match module {
                Some(module) => self.opens(def, module),
                None => self.open(def).any(|s| match s.kind {
                    SectionKind::Overview => matches!(first, "summary" | "boards"),
                    SectionKind::Events => first == "events",
                    SectionKind::Activity => first == "activity",
                    _ => s.paths.iter().flatten().any(|p| names(p, route)),
                }),
            };
        (self.pages.is_some() && !open)
            .then_some("You cannot open this page. Ask an owner or admin for it.")
    }
}

fn key(org: &str, email: &str) -> String {
    format!("{org}|{}", email.to_lowercase())
}

/// The limits of `user` in `org`; `None` for everyone without any.
pub async fn of(
    records: &Records,
    user: &User,
    org: &str,
) -> Result<Option<Limits>, mongodb::error::Error> {
    if user.admin {
        return Ok(None);
    }
    let id = key(org, &user.email);
    let rows = records.db.collection::<Document>(ACCESS);
    let readers = records.db.collection::<Document>(ROLE_READERS);
    let mine = doc! { "_id": org, "emails": user.email.to_lowercase() };
    let row = rows.find_one(doc! { "_id": &id });
    let (row, by_role) = tokio::try_join!(row, readers.count_documents(mine))?;
    let mut limits = row.as_ref().map(read).unwrap_or_default();
    limits.read_only |= by_role > 0;
    if limits == Limits::default() {
        return Ok(None);
    }
    // Somebody who became an admin since is an admin.
    let members = records.db.collection::<Document>(MEMBERS);
    let member = members.find_one(doc! { "_id": id, "role": "member" });
    Ok(member.await?.is_some().then_some(limits))
}

/// The modules `user` may see in `org`, when they may open only some pages.
pub(crate) async fn modules(
    records: &Records,
    user: &User,
    org: &str,
) -> Result<Option<Vec<String>>, mongodb::error::Error> {
    let Some(limits) = of(records, user, org).await? else {
        return Ok(None);
    };
    let def = &records.def;
    let all = def.modules.iter().map(|m| m.id.clone());
    let open = all.filter(|m| limits.opens(def, m)).collect();
    Ok(limits.pages.is_some().then_some(open))
}

/// Keeps who only reads here by a role. What was told before never undoes what was told after it.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    // `events::check_sender` made sure that only Admin sends it.
    if ev.kind != BY_ROLE || ev.org_id.is_empty() {
        return Ok(());
    }
    let told = |what: &str| -> Vec<String> {
        let told = ev.data["values"][what][&records.def.id].as_array();
        let emails = told.into_iter().flatten().filter_map(Value::as_str);
        emails.map(str::to_lowercase).collect()
    };
    let emails = told("readers");
    let mut managers = told("managers");
    if !records.def.role_managers {
        managers.clear();
    }
    let at = &ev.occurred_at;
    let kept = records
        .db
        .collection::<Document>(ROLE_READERS)
        .update_one(
            doc! { "_id": &ev.org_id, "at": { "$lte": at } },
            doc! { "$set": { "at": at, "emails": emails, "managers": managers } },
        )
        .upsert(true)
        .await;
    match kept {
        Err(e) if !crate::tenancy::is_duplicate(&e) => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn read(row: &Document) -> Limits {
    let pages = row.get_array("pages").ok();
    Limits {
        read_only: row.get_bool("readOnly").unwrap_or(false),
        pages: pages.map(|p| {
            let ids = p.iter().filter_map(|b| b.as_str().map(str::to_owned));
            ids.collect()
        }),
    }
}

/// Stands before every route of the API: what a limited member may not do ends here.
pub(crate) async fn guard(
    State(s): State<AppState>,
    matched: Option<MatchedPath>,
    params: Result<RawPathParams, RawPathParamsRejection>,
    req: Request,
    next: Next,
) -> Response {
    // The route as it was matched and its parameters decoded, so no way of writing an address gets around it.
    let param = |name: &str| {
        let mut all = params.iter().flatten();
        all.find(|(k, _)| *k == name).map(|(_, v)| v.to_owned())
    };
    let route = matched.as_ref().map(MatchedPath::as_str);
    let route = route.and_then(|p| p.split_once("/o/{org}/")).map(|p| p.1);
    if let (Some(route), Some(org), Ok(user)) = (route, param("org"), s.user(req.headers())) {
        let module = param("module");
        match of(&s.records, &user, &org).await {
            Err(e) => return ApiError::from(e).into_response(),
            Ok(None) => {}
            Ok(Some(limits)) => {
                let def = &s.records.def;
                if let Some(why) = limits.refusal(def, req.method(), route, module.as_deref()) {
                    return ApiError::forbidden(why).into_response();
                }
            }
        }
    }
    next.run(req).await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Colleague {
    #[serde(flatten)]
    staff: Staff,
    limits: Option<Limits>,
    /// A role from Admin lets them only read here, whatever `limits` says.
    by_role: bool,
}

/// The colleagues who may open this portal, each with their limits, and the pages there are.
async fn people(records: &Records, org: &str, q: Option<&str>) -> ApiResult<Value> {
    let staff = records.staff().search(org, q, &[], 50).await?;
    let ids: Vec<String> = staff.iter().map(|s| key(org, &s.email)).collect();
    let rows = records.db.collection::<Document>(ACCESS);
    let rows: Vec<Document> = rows
        .find(doc! { "_id": { "$in": ids } })
        .await?
        .try_collect()
        .await?;
    let limits: HashMap<&str, Limits> = rows
        .iter()
        .filter_map(|r| Some((r.get_str("email").ok()?, read(r))))
        .collect();
    let readers = records.db.collection::<Document>(ROLE_READERS);
    let readers = readers.find_one(doc! { "_id": org }).await?;
    let readers = readers.as_ref().and_then(|r| r.get_array("emails").ok());
    let by_role =
        |email: &str| readers.is_some_and(|r| r.iter().any(|e| e.as_str() == Some(email)));
    let all: Vec<Colleague> = staff
        .into_iter()
        .map(|staff| Colleague {
            limits: limits.get(staff.email.as_str()).cloned(),
            by_role: by_role(&staff.email),
            staff,
        })
        .map(|c| match c.staff.role.as_str() {
            "member" => c,
            _ => Colleague {
                limits: None,
                by_role: false,
                ..c
            },
        })
        .collect();
    let pages: Vec<Value> = offered(&records.def)
        .map(|s| json!({ "id": s.id, "label": s.label, "group": s.group }))
        .collect();
    Ok(json!({ "people": all, "pages": pages }))
}

/// Says how far the member `email` may go; no limits at all lets them do everything again.
async fn limit(
    records: &Records,
    org: &str,
    email: &str,
    mut limits: Limits,
    by: &str,
) -> ApiResult<Limits> {
    let email = email.trim().to_lowercase();
    let who = std::slice::from_ref(&email);
    let found = records.staff().search(org, None, who, 1).await?;
    let person = found
        .first()
        .ok_or_else(|| ApiError::not_found("This person cannot open this portal."))?;
    if person.role != "member" {
        return Err(ApiError::bad_request(
            "Owners and admins may do everything. Make them a member first.",
        ));
    }
    if let Some(pages) = &mut limits.pages {
        pages.sort_unstable();
        pages.dedup();
        let known = |p: &String| offered(&records.def).any(|s| s.id == *p);
        if pages.is_empty() || !pages.iter().all(known) {
            return Err(ApiError::bad_request(
                "Choose one or more of this portal's pages.",
            ));
        }
    }
    let rows = records.db.collection::<Document>(ACCESS);
    let id = doc! { "_id": key(org, &email) };
    if limits == Limits::default() {
        rows.delete_one(id).await?;
    } else {
        let set = doc! {
            "orgId": org, "email": &email, "readOnly": limits.read_only,
            "pages": bson::to_bson(&limits.pages).map_err(|e| ApiError::internal(&e))?,
            "by": by, "at": DateTime::now(),
        };
        rows.update_one(id, doc! { "$set": set })
            .upsert(true)
            .await?;
    }
    if records.events {
        let me = &records.def.id;
        let values = json!({ "email": email, "readOnly": limits.read_only, "pages": limits.pages });
        let changed = json!(["readOnly", "pages"]);
        let data = json!({ "title": email, "values": values, "changed": changed });
        let kind = format!("{me}.member-access.updated");
        crate::i18n::queue(records, &Envelope::new(&kind, me, org, by, 0, data)).await?;
    }
    Ok(limits)
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/access", get(list))
        .route("/o/{org}/access/{email}", axum::routing::put(save))
}

async fn manager(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<User> {
    let (user, access) = s.org(headers, org).await?;
    if limited(&user, &access) || access.role == MANAGER {
        return Err(ApiError::forbidden(
            "Only owners and admins decide who may do what.",
        ));
    }
    Ok(user)
}

async fn list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    manager(&s, &headers, &org).await?;
    let q = q.get("q").map(String::as_str);
    people(&s.records, &org, q).await.map(Json)
}

async fn save(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Json(limits): Json<Limits>,
) -> ApiResult<Json<Limits>> {
    let user = manager(&s, &headers, &org).await?;
    let saved = limit(&s.records, &org, &email, limits, &user.email).await?;
    Ok(Json(saved))
}

#[derive(Debug, Deserialize, JsonSchema)]
struct WhoArgs {
    /// Part of a name or email.
    q: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct LimitArgs {
    email: String,
    /// They only read.
    read_only: bool,
    /// The ids of the pages they may open (see `list_member_access`); null: every page.
    pages: Option<Vec<String>>,
}

pub(crate) fn mcp_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_member_access",
            "Who may open this portal, which members may only read or only open some pages, and the pages there are.",
            |call, a: WhoArgs| async move {
                people(&call.state.records, &call.org, a.q.as_deref()).await
            },
        ),
        McpTool::write(
            "set_member_access",
            "Let a member of this portal only read, or only open some pages; readOnly false and pages null lifts every \
             limit. Read list_member_access first and ask the user.",
            |call, a: LimitArgs| async move {
                let limits = Limits {
                    read_only: a.read_only,
                    pages: a.pages,
                };
                let by = &call.actor.email;
                limit(&call.state.records, &call.org, &a.email, limits, by).await
            },
        )
        .confirmed(),
    ]
}
