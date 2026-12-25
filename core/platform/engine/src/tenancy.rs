//! Organizations and memberships. The super-admin owns them; each portal keeps its own copy (`_orgs`, `_members`)
//! from `superadmin.*` events, so it can check access without calling anyone. Older versions never overwrite newer.

use crate::access::{MANAGER, ROLE_READERS};
use crate::auth::User;
use crate::error::{ApiError, ApiResult};
use base64::Engine;
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Binary, Bson, DateTime, Document, doc, spec::BinarySubtype};
use mongodb::error::{Error, ErrorKind, WriteFailure};
use serde::Serialize;
use serde_json::Value;

pub const ORGS: &str = "_orgs";
pub const MEMBERS: &str = "_members";
const LOGO_TYPES: &[&str] = &["image/png", "image/jpeg", "image/webp"];
const LOGO_MAX: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrgAccess {
    pub slug: String,
    pub name: String,
    /// `/api/orgs/<slug>/logo?v=<version>` or null.
    pub logo: Option<String>,
    pub role: String,
    pub portals: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Member {
    pub email: String,
    pub role: String,
    pub portals: Vec<String>,
}

pub(crate) fn is_duplicate(e: &Error) -> bool {
    matches!(&*e.kind, ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == 11000)
        || matches!(&*e.kind, ErrorKind::Command(c) if c.code == 11000)
}

/// Upsert guarded by version: only replaces a stored document with a lower version.
pub(crate) async fn upsert_versioned(
    db: &Database,
    coll: &str,
    id: &str,
    version: i64,
    set: Document,
) -> Result<(), Error> {
    let result = db
        .collection::<Document>(coll)
        .update_one(
            doc! { "_id": id, "version": { "$lt": version } },
            doc! { "$set": set },
        )
        .upsert(true)
        .await;
    match result {
        Err(e) if is_duplicate(&e) => Ok(()), // a newer (or the same) version is already stored
        other => other.map(|_| ()),
    }
}

fn str_field<'a>(data: &'a Value, key: &str) -> Result<&'a str, String> {
    data.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{key} is missing"))
}

fn slug_ok(s: &str) -> bool {
    (2..=40).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// What the DashApp plan of an organization allows (`plan` of `superadmin.org.upserted`). No plan: everything.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub name: String,
    /// The portals in it; None: every portal.
    pub portals: Option<Vec<String>>,
    /// From then on it opens nothing, until the super-admin says otherwise.
    pub ends_at: Option<DateTime>,
    /// AI spending for a calendar month, in US dollars; None: no cap.
    pub ai_monthly_usd: Option<f64>,
}

impl Plan {
    fn of(org: &Document) -> Option<Self> {
        let p = org.get_document("plan").ok()?;
        Some(Self {
            name: p.get_str("name").unwrap_or_default().to_owned(),
            portals: p.get_array("portals").ok().map(|a| {
                a.iter()
                    .filter_map(|b| b.as_str().map(str::to_owned))
                    .collect()
            }),
            ends_at: p.get_datetime("endsAt").ok().copied(),
            ai_monthly_usd: p.get_f64("aiMonthlyUsd").ok(),
        })
    }

    pub fn ended(&self, now: DateTime) -> bool {
        self.ends_at.is_some_and(|at| at <= now)
    }

    fn opens(&self, portal: &str, now: DateTime) -> bool {
        !self.ended(now)
            && self
                .portals
                .as_ref()
                .is_none_or(|p| p.iter().any(|p| p == portal))
    }
}

/// The plan as it is stored: null when the event has none (also one from before there were plans).
fn plan_doc(data: &Value) -> Result<Bson, String> {
    let Some(plan) = data.get("plan").filter(|p| !p.is_null()) else {
        return Ok(Bson::Null);
    };
    let portals = plan.get("portals").and_then(Value::as_array).map(|a| {
        a.iter()
            .filter_map(|p| p.as_str().map(Bson::from))
            .collect::<Vec<_>>()
    });
    let ends_at = match plan.get("endsAt").and_then(Value::as_str) {
        Some(at) => {
            Bson::DateTime(DateTime::parse_rfc3339_str(at).map_err(|_| "endsAt is not a time")?)
        }
        None => Bson::Null,
    };
    let cap = plan.get("aiMonthlyUsd").and_then(Value::as_f64);
    Ok(Bson::Document(doc! {
        "name": plan.get("name").and_then(Value::as_str).unwrap_or_default(),
        "portals": portals.map_or(Bson::Null, Bson::Array),
        "endsAt": ends_at,
        "aiMonthlyUsd": cap.map_or(Bson::Null, Bson::Double),
    }))
}

/// The organization's plan, if it has one.
pub async fn plan(db: &Database, slug: &str) -> Result<Option<Plan>, Error> {
    let org = db
        .collection::<Document>(ORGS)
        .find_one(doc! { "_id": slug })
        .projection(doc! { "plan": 1 })
        .await?;
    Ok(org.as_ref().and_then(Plan::of))
}

/// An organization that `user` belongs to and whose plan keeps this portal closed for them.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Stopped {
    pub slug: String,
    pub name: String,
    pub plan: String,
    /// The plan is over, or it goes on without this portal.
    pub ended: bool,
    /// Owners and admins can change the plan.
    pub role: String,
}

impl Stopped {
    pub fn message(&self) -> String {
        let why = if self.ended {
            format!("The {} plan of this organization has ended.", self.plan)
        } else {
            format!(
                "This app is not in the {} plan of this organization.",
                self.plan
            )
        };
        format!("{why} An owner or admin can change the plan under My organizations, Plan.")
    }
}

/// The organizations only their plan closes for `user` in `portal`. Someone who is not in one, or was not given this
/// portal, learns nothing here.
pub async fn stopped_by_plan(
    db: &Database,
    user: &User,
    portal: &str,
    all: &[String],
) -> Result<Vec<Stopped>, Error> {
    if user.admin {
        return Ok(Vec::new());
    }
    let now = DateTime::now();
    let orgs = active_orgs(db).await?;
    let given = memberships(db, user, &orgs, all).await?;
    Ok(given
        .into_iter()
        .filter(|(_, _, portals)| portals.iter().any(|p| p == portal))
        .filter_map(|(org, role, _)| {
            let plan = Plan::of(org).filter(|p| !p.opens(portal, now))?;
            let text = |key: &str| org.get_str(key).unwrap_or_default().to_owned();
            Some(Stopped {
                slug: text("_id"),
                name: text("name"),
                ended: plan.ended(now),
                plan: plan.name,
                role,
            })
        })
        .collect())
}

/// `superadmin.org.upserted`
pub async fn apply_org(db: &Database, data: &Value) -> Result<(), String> {
    let slug = str_field(data, "slug")?;
    if !slug_ok(slug) {
        return Err("bad slug".into());
    }
    let version = data
        .get("version")
        .and_then(Value::as_i64)
        .ok_or("version is missing")?;
    let mut set = doc! {
        "name": str_field(data, "name")?,
        "status": data.get("status").and_then(Value::as_str).unwrap_or("active"),
        "version": version,
        "logo": Bson::Null,
        "plan": plan_doc(data)?,
    };
    if let Some(logo) = data.get("logo").filter(|l| !l.is_null()) {
        let mime = str_field(logo, "mime")?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(str_field(logo, "data")?)
            .map_err(|_| "logo is not base64")?;
        if LOGO_TYPES.contains(&mime) && bytes.len() <= LOGO_MAX {
            set.insert(
                "logo",
                doc! { "mime": mime, "data": Binary { subtype: BinarySubtype::Generic, bytes } },
            );
        }
    }
    upsert_versioned(db, ORGS, slug, version, set)
        .await
        .map_err(|e| e.to_string())
}

/// `superadmin.org.deleted`: the organization and its memberships disappear here; its records stay until purged.
pub async fn delete_org(db: &Database, slug: &str) -> Result<(), Error> {
    db.collection::<Document>(ORGS)
        .delete_one(doc! { "_id": slug })
        .await?;
    db.collection::<Document>(MEMBERS)
        .delete_many(doc! { "org": slug })
        .await?;
    Ok(())
}

/// `superadmin.member.upserted`
pub async fn apply_member(db: &Database, data: &Value) -> Result<(), String> {
    apply_member_told(db, data, DateTime::now()).await
}

/// [`apply_member`], said at `told`.
pub(crate) async fn apply_member_told(
    db: &Database,
    data: &Value,
    told: DateTime,
) -> Result<(), String> {
    let org = str_field(data, "org")?;
    let email = str_field(data, "email")?.to_lowercase();
    let role = str_field(data, "role")?;
    if !["owner", "admin", "member"].contains(&role) {
        return Err("bad role".into());
    }
    let version = data
        .get("version")
        .and_then(Value::as_i64)
        .ok_or("version is missing")?;
    let portals: Vec<String> = data
        .get("portals")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let set = doc! {
        "org": org, "email": &email, "role": role, "portals": portals, "version": version, "toldAt": told,
    };
    upsert_versioned(db, MEMBERS, &format!("{org}|{email}"), version, set)
        .await
        .map_err(|e| e.to_string())
}

/// `superadmin.member.removed`
pub async fn remove_member(db: &Database, org: &str, email: &str) -> Result<(), Error> {
    remove_member_told(db, org, email, DateTime::now()).await
}

/// [`remove_member`], said at `told`: somebody invited again after that stays.
pub(crate) async fn remove_member_told(
    db: &Database,
    org: &str,
    email: &str,
    told: DateTime,
) -> Result<(), Error> {
    db.collection::<Document>(MEMBERS)
        .delete_one(doc! {
            "_id": format!("{org}|{}", email.to_lowercase()), "toldAt": { "$not": { "$gt": told } },
        })
        .await
        .map(|_| ())
}

fn org_view(org: &Document, role: &str, portals: Vec<String>) -> OrgAccess {
    let slug = org.get_str("_id").unwrap_or_default().to_owned();
    let logo = org.get_document("logo").ok().map(|_| {
        format!(
            "/api/orgs/{slug}/logo?v={}",
            org.get_i64("version").unwrap_or(0)
        )
    });
    OrgAccess {
        name: org.get_str("name").unwrap_or(&slug).to_owned(),
        slug,
        logo,
        role: role.to_owned(),
        portals,
    }
}

/// Portals a member may open: owners and admins every portal, members those they were given.
fn portals_for(role: &str, given: &[String], all: &[String]) -> Vec<String> {
    if role == "owner" || role == "admin" {
        all.to_vec()
    } else {
        all.iter().filter(|p| given.contains(p)).cloned().collect()
    }
}

/// The organizations where a role from Admin makes `email` run this portal (see [`crate::access`]).
async fn managed(db: &Database, email: &str) -> Result<Vec<String>, Error> {
    db.collection::<Document>(ROLE_READERS)
        .find(doc! { "managers": email.to_lowercase() })
        .projection(doc! { "_id": 1 })
        .await?
        .map_ok(|d| d.get_str("_id").unwrap_or_default().to_owned())
        .try_collect()
        .await
}

/// Does `email` run this portal in `slug`: an owner, an admin, or a member who manages it by a role?
pub async fn runs(db: &Database, slug: &str, email: &str) -> Result<bool, Error> {
    let me = doc! { "org": slug, "email": email.to_lowercase() };
    let me = db.collection::<Document>(MEMBERS).find_one(me).await?;
    let Some(me) = me else { return Ok(false) };
    Ok(me.get_str("role").unwrap_or("member") != "member"
        || managed(db, email).await?.iter().any(|o| o == slug))
}

async fn every_org(db: &Database) -> Result<Vec<Document>, Error> {
    db.collection::<Document>(ORGS)
        .find(doc! {})
        .projection(doc! { "name": 1, "status": 1, "version": 1, "logo.mime": 1, "plan": 1 })
        .await?
        .try_collect()
        .await
}

async fn active_orgs(db: &Database) -> Result<Vec<Document>, Error> {
    let mut orgs = every_org(db).await?;
    orgs.retain(|o| o.get_str("status").unwrap_or("active") == "active");
    Ok(orgs)
}

/// The ones of `orgs` this person is in: the organization, their role, and the portals they were given.
async fn memberships<'a>(
    db: &Database,
    user: &User,
    orgs: &'a [Document],
    all: &[String],
) -> Result<Vec<(&'a Document, String, Vec<String>)>, Error> {
    let members: Vec<Document> = db
        .collection::<Document>(MEMBERS)
        .find(doc! { "email": &user.email })
        .await?
        .try_collect()
        .await?;
    Ok(members
        .iter()
        .filter_map(|m| {
            let org = orgs
                .iter()
                .find(|o| o.get_str("_id").ok() == m.get_str("org").ok())?;
            let role = m.get_str("role").unwrap_or("member");
            let given: Vec<String> = m
                .get_array("portals")
                .map(|a| {
                    a.iter()
                        .filter_map(|b| b.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            Some((org, role.to_owned(), portals_for(role, &given, all)))
        })
        .collect())
}

/// Organizations where `user` may open `portal`, sorted by name. The plan of an organization holds for its members, not
/// for the platform team.
pub async fn orgs_for(
    db: &Database,
    user: &User,
    portal: &str,
    all: &[String],
) -> Result<Vec<OrgAccess>, Error> {
    let now = DateTime::now();
    let mut out = Vec::new();
    if user.admin {
        for org in &every_org(db).await? {
            out.push(org_view(org, "owner", all.to_vec()));
        }
    } else {
        let orgs = active_orgs(db).await?;
        let managed = managed(db, &user.email).await?;
        for (org, role, mut portals) in memberships(db, user, &orgs, all).await? {
            if let Some(plan) = Plan::of(org) {
                portals.retain(|p| plan.opens(p, now));
            }
            if portals.iter().any(|p| p == portal) {
                let slug = org.get_str("_id").unwrap_or_default();
                let manages = role == "member" && managed.iter().any(|o| o == slug);
                let role = if manages { MANAGER } else { role.as_str() };
                out.push(org_view(org, role, portals));
            }
        }
    }
    out.sort_by_key(|o| o.name.to_lowercase());
    Ok(out)
}

/// The organization, if `user` may open `portal` in it.
pub async fn access(
    db: &Database,
    user: &User,
    portal: &str,
    slug: &str,
    all: &[String],
) -> Result<Option<OrgAccess>, Error> {
    Ok(orgs_for(db, user, portal, all)
        .await?
        .into_iter()
        .find(|o| o.slug == slug))
}

/// The organization's name, its slug while it has none.
pub async fn org_name(db: &Database, slug: &str) -> Result<String, Error> {
    let org = db
        .collection::<Document>(ORGS)
        .find_one(doc! { "_id": slug })
        .await?;
    Ok(org
        .and_then(|o| o.get_str("name").ok().map(str::to_owned))
        .unwrap_or_else(|| slug.to_owned()))
}

pub async fn logo(db: &Database, slug: &str) -> Result<Option<(String, Vec<u8>)>, Error> {
    let org = db
        .collection::<Document>(ORGS)
        .find_one(doc! { "_id": slug })
        .await?;
    Ok(org.and_then(|o| {
        let logo = o.get_document("logo").ok()?;
        Some((
            logo.get_str("mime").ok()?.to_owned(),
            logo.get_binary_generic("data").ok()?.clone(),
        ))
    }))
}

pub async fn members(db: &Database, slug: &str) -> Result<Vec<Member>, Error> {
    let rows: Vec<Document> = db
        .collection::<Document>(MEMBERS)
        .find(doc! { "org": slug })
        .sort(doc! { "email": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .map(|m| Member {
            email: m.get_str("email").unwrap_or_default().to_owned(),
            role: m.get_str("role").unwrap_or("member").to_owned(),
            portals: m
                .get_array("portals")
                .map(|a| {
                    a.iter()
                        .filter_map(|b| b.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect())
}

/// May `email` decide on something of their own (a claim, a payout, their bank account)? Only when no other owner
/// or admin of the organization could decide instead: a one-person business has nobody else to ask.
pub async fn may_decide_own(db: &Database, slug: &str, email: &str) -> Result<bool, Error> {
    let others = db
        .collection::<Document>(MEMBERS)
        .count_documents(doc! {
            "org": slug, "role": { "$in": ["owner", "admin"] }, "email": { "$ne": email.to_lowercase() },
        })
        .await?;
    Ok(others == 0)
}

/// Refuses a decision by `email` about something of their own (`owner`), unless nobody else could decide it.
/// `what` finishes "You cannot …": `approve your own expense claim`.
pub async fn not_your_own(
    db: &Database,
    slug: &str,
    email: &str,
    owner: &str,
    what: &str,
) -> ApiResult<()> {
    let own = !owner.trim().is_empty() && owner.trim().eq_ignore_ascii_case(email.trim());
    if !own || may_decide_own(db, slug, email).await? {
        return Ok(());
    }
    Err(ApiError::forbidden(format!(
        "You cannot {what}. Another owner or admin of the organization has to do it."
    )))
}

/// Development: an organization to work in when none came from the super-admin.
pub async fn ensure_demo(db: &Database) -> Result<(), Error> {
    let orgs = db.collection::<Document>(ORGS);
    if orgs.count_documents(doc! {}).await? == 0 {
        orgs.insert_one(doc! { "_id": "demo", "name": "Demo organization", "status": "active", "version": 0_i64, "logo": Bson::Null })
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn members_get_only_their_portals() {
        let all: Vec<String> = ["crm", "hr", "tech"].map(String::from).to_vec();
        assert_eq!(portals_for("admin", &[], &all), all);
        assert_eq!(
            portals_for("member", &["hr".into(), "ghost".into()], &all),
            vec!["hr".to_owned()]
        );
        assert!(slug_ok("acme-2") && !slug_ok("A") && !slug_ok("a b"));
    }
}
