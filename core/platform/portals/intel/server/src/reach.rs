//! Who may find and be quoted what. One rule for the pages, the answers, the saved answers and MCP:
//!
//! - records of portals the person can open in this organization, minus the sources the organization switched off
//!   (and, for members, minus those outside the organization's choice for members);
//! - in a module with an owner, a member finds only the records that name them; owners and admins find all;
//! - a private note is for its writer alone, a note for admins for owners and admins;
//! - a file given with a question is for who gave it, and only where its question is;
//! - only passages written under today's definitions: after a definition changed, nothing older is shown until it
//!   has been written again, and nothing of a portal that did not say what it is made of.

use crate::index::docs;
use crate::known::{FILE_POLICY, INTEL, Known, NOTE_POLICY, OUTSIDE, OUTSIDE_POLICY, known};
use crate::settings::{Settings, load};
use axum::extract::{FromRequestParts, RawPathParams};
use axum::http::HeaderMap;
use axum::http::request::Parts;
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::auth::User;
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::tenancy::{self, OrgAccess};
use std::collections::HashSet;
use std::sync::Arc;

/// What one person may find in one organization, looked up for every request.
#[derive(Debug, Clone)]
pub struct Reach {
    pub org: String,
    pub org_name: String,
    /// Lowercase.
    pub email: String,
    /// An owner, an admin or the platform team.
    pub manager: bool,
    /// The sources they may use, `intel` (the library) included.
    pub portals: Vec<String>,
    pub settings: Settings,
    /// What the portals said they are made of when this request came.
    pub known: Arc<Known>,
}

impl Reach {
    fn new(known: Arc<Known>, user: &User, access: &OrgAccess, settings: Settings) -> Self {
        let manager = !limited(user, access);
        let allowed = |id: &str| {
            !settings.sources_off.iter().any(|p| p == id)
                && (manager
                    || settings.member_portals.is_empty()
                    || settings.member_portals.iter().any(|p| p == id))
        };
        let mut portals: Vec<String> = known
            .sources
            .iter()
            .filter(|s| access.portals.contains(&s.id) && allowed(&s.id))
            .map(|s| s.id.clone())
            .collect();
        if allowed(INTEL) {
            portals.push(INTEL.into());
        }
        // Each outside source says itself who finds what it read (owners and admins, or everyone).
        portals.push(OUTSIDE.into());
        Self {
            org: access.slug.clone(),
            org_name: access.name.clone(),
            email: user.email.to_lowercase(),
            manager,
            portals,
            settings,
            known,
        }
    }

    /// The same person asking only some of their sources. An empty list means all of them.
    pub fn only(&self, portals: &[String]) -> Self {
        let mut narrow = self.clone();
        if !portals.is_empty() {
            narrow.portals.retain(|p| portals.contains(p));
        }
        narrow
    }

    /// The filter every read of `_docs` and `_passages` starts with.
    pub fn filter(&self) -> Document {
        let mut policies: Vec<String> = self
            .known
            .sources
            .iter()
            .filter(|s| self.portals.contains(&s.id))
            .flat_map(|s| &s.kinds)
            .map(|k| k.policy.clone())
            .collect();
        if self.portals.iter().any(|p| p == INTEL) {
            policies.push(NOTE_POLICY.into());
        }
        if self.portals.iter().any(|p| p == OUTSIDE) {
            policies.push(OUTSIDE_POLICY.into());
        }
        let mut f = doc! {
            "org": &self.org,
            "portal": { "$in": &self.portals },
            "policy": { "$in": policies },
            "only": { "$in": [Bson::Null, Bson::String(self.email.clone())] },
        };
        if !self.manager {
            f.insert("adminsOnly", false);
            f.insert(
                "owner",
                doc! { "$in": [Bson::Null, Bson::String(self.email.clone())] },
            );
        }
        f
    }

    /// [`Reach::filter`] for `_docs`: without the markers of deleted records.
    pub fn docs_filter(&self) -> Document {
        let mut f = self.filter();
        f.insert("deleted", false);
        f
    }

    /// [`Reach::docs_filter`] and the files the person gave with a question. Only for records named by their id: no
    /// list and no search shows those files.
    pub fn seen_filter(&self) -> Document {
        let files = doc! {
            "org": &self.org, "portal": INTEL, "policy": FILE_POLICY, "only": &self.email, "deleted": false,
        };
        doc! { "$or": [self.docs_filter(), files] }
    }
}

/// The signed-in person's reach in the organization.
pub async fn viewer(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Reach> {
    let (user, access) = s.org(headers, org).await?;
    let settings = load(&s.records.db, org).await?;
    Ok(Reach::new(known(&s.records), &user, &access, settings))
}

/// The signed-in person's reach in the `{org}` of the address, for a route that needs nothing else from it.
impl FromRequestParts<AppState> for Reach {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, s: &AppState) -> ApiResult<Self> {
        let path = RawPathParams::from_request_parts(parts, s)
            .await
            .map_err(|_| ApiError::bad_request("The address is not valid."))?;
        let org = path.iter().find(|(k, _)| *k == "org").map(|(_, v)| v);
        viewer(s, &parts.headers, org.unwrap_or_default()).await
    }
}

/// The reach of a member an MCP call works for. Being in the platform team does not count here: only what the person
/// may do as a member of this organization.
pub async fn member(s: &AppState, org: &str, person: &str) -> ApiResult<Reach> {
    let user = User {
        email: person.trim().to_lowercase(),
        name: person.trim().to_owned(),
        admin: false,
    };
    let access = tenancy::access(&s.records.db, &user, INTEL, org, &catalog().ids())
        .await?
        .ok_or_else(|| {
            ApiError::forbidden(format!(
                "{} is not a member of this organization who can open Intel.",
                user.email
            ))
        })?;
    let settings = load(&s.records.db, org).await?;
    Ok(Reach::new(known(&s.records), &user, &access, settings))
}

pub fn managers_only(reach: &Reach) -> ApiResult<()> {
    if reach.manager {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "Only owners and admins of the organization can do this.",
        ))
    }
}

/// Which of these records the person may see now, and which no longer exist.
pub async fn check(
    db: &Database,
    reach: &Reach,
    ids: &[String],
) -> ApiResult<(HashSet<String>, HashSet<String>)> {
    if ids.is_empty() {
        return Ok((HashSet::new(), HashSet::new()));
    }
    let find = async |mut filter: Document| -> ApiResult<HashSet<String>> {
        filter.insert("_id", doc! { "$in": ids });
        let rows: Vec<Document> = docs(db)
            .find(filter)
            .projection(doc! { "_id": 1 })
            .await?
            .try_collect()
            .await?;
        Ok(rows
            .iter()
            .filter_map(|d| d.get_str("_id").ok().map(str::to_owned))
            .collect())
    };
    let seen = find(reach.seen_filter()).await?;
    let alive = find(doc! { "org": &reach.org, "deleted": false }).await?;
    let gone = ids
        .iter()
        .filter(|i| !alive.contains(*i))
        .cloned()
        .collect();
    Ok((seen, gone))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Arc<Known> {
        Arc::new(Known::read(&crate::known::tests::everything()))
    }

    fn access(role: &str, portals: &[&str]) -> OrgAccess {
        OrgAccess {
            slug: "acme".into(),
            name: "Acme".into(),
            logo: None,
            role: role.into(),
            portals: portals.iter().map(|p| (*p).to_owned()).collect(),
        }
    }

    fn user(admin: bool) -> User {
        User {
            email: "Sam@acme.com".into(),
            name: "Sam".into(),
            admin,
        }
    }

    #[test]
    fn a_member_is_held_to_their_portals_and_own_records() {
        let r = Reach::new(
            all(),
            &user(false),
            &access("member", &["intel", "crm", "logs"]),
            Settings::default(),
        );
        assert_eq!(r.portals, ["crm", "intel", "outside"]); // Logs is never a source
        let f = r.filter();
        assert_eq!(f.get_bool("adminsOnly"), Ok(false));
        assert!(f.to_string().contains("sam@acme.com"));
        assert!(f.contains_key("owner"));
        assert_eq!(r.only(&["hr".into()]).portals, Vec::<String>::new());
        assert_eq!(r.only(&["crm".into(), "hr".into()]).portals, ["crm"]);
        assert_eq!(r.only(&[]).portals.len(), 3);
        // Nobody said yet what the portals are made of: only the library is there.
        let r = Reach::new(
            Arc::default(),
            &user(false),
            &access("owner", &["intel", "crm", "hr"]),
            Settings::default(),
        );
        assert_eq!(r.portals, ["intel", "outside"]);
        assert!(r.filter().to_string().contains(NOTE_POLICY));
    }

    #[test]
    fn the_organization_narrows_the_sources() {
        let settings = Settings {
            member_portals: vec!["crm".into()],
            sources_off: vec!["hr".into()],
            ..Settings::default()
        };
        let these = ["intel", "crm", "hr", "support"];
        let new = |user: &User, role: &str| {
            Reach::new(all(), user, &access(role, &these), settings.clone())
        };
        let m = new(&user(false), "member");
        assert_eq!(m.portals, ["crm", "outside"]);
        let o = new(&user(false), "owner");
        assert_eq!(o.portals, ["crm", "support", "intel", "outside"]);
        assert!(!o.filter().contains_key("owner"));
        assert!(o.filter().contains_key("only")); // a private note stays its writer's
        let p = new(&user(true), "owner");
        assert!(p.manager);
    }
}
