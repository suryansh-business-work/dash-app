//! Who may track time, who manages whom, and what each of them may see: owners and admins see everybody, a manager the
//! people who name them, everybody else only themselves.

use crate::settings::{Settings, week_days};
use crate::store::{
    ACCESS, DEVICES, SESSIONS, all, coll, flag, int, key, now, opt_int, text, texts,
};
use crate::{arrangements, breaks, mail, zone};
use axum::http::HeaderMap;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::auth::User;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::mcp::ToolCall;
use portal_engine::records::Records;
use portal_engine::tenancy;
use portal_engine::values::{FieldErrors, is_email};
use serde::Deserialize;
use serde_json::{Value, json};

/// The most people one organization can give access to.
const MOST: i64 = 5000;

/// One person's tracking access.
#[derive(Debug, Clone, Default)]
pub struct Grant {
    pub email: String,
    pub name: String,
    pub active: bool,
    pub manager: String,
    /// Expected minutes a day; the organization's when empty.
    pub target: Option<i64>,
    pub days: Option<Vec<String>>,
    /// The zone they chose themselves; empty follows the computer.
    pub own_zone: String,
    /// The zone their days are counted in, as last worked out.
    pub zone: String,
    pub doc: Document,
}

impl Grant {
    pub fn from_doc(d: Document) -> Self {
        Self {
            email: text(&d, "email"),
            name: text(&d, "name"),
            active: flag(&d, "active"),
            manager: text(&d, "manager"),
            target: opt_int(&d, "targetMinutes"),
            days: d.get_array("days").is_ok().then(|| texts(&d, "days")),
            own_zone: text(&d, "ownZone"),
            zone: match text(&d, "zone") {
                z if z.is_empty() => "UTC".into(),
                z => z,
            },
            doc: d,
        }
    }

    /// The name people know them by.
    pub fn called(&self) -> String {
        if self.name.trim().is_empty() {
            self.email.clone()
        } else {
            self.name.clone()
        }
    }

    pub fn target_minutes(&self, s: &Settings) -> i64 {
        self.target.unwrap_or(s.work.target_minutes)
    }

    pub fn works_on<'a>(&'a self, s: &'a Settings) -> &'a [String] {
        self.days.as_deref().unwrap_or(&s.work.days)
    }

    pub fn presence(&self) -> Value {
        let p = self
            .doc
            .get_document("presence")
            .cloned()
            .unwrap_or_default();
        let state = match text(&p, "state") {
            s if s.is_empty() => "working".to_owned(),
            s => s,
        };
        json!({ "state": state, "note": text(&p, "note"), "since": opt_int(&p, "since") })
    }

    pub fn json(&self) -> Value {
        json!({
            "email": self.email, "name": self.called(), "active": self.active, "manager": self.manager,
            "targetMinutes": self.target, "days": self.days, "timeZone": self.zone, "ownTimeZone": self.own_zone,
            "note": text(&self.doc, "note"), "invitedAt": opt_int(&self.doc, "invitedAt"), "invitedBy": text(&self.doc, "invitedBy"),
            "endedAt": opt_int(&self.doc, "endedAt"),
        })
    }
}

pub async fn find(records: &Records, org: &str, email: &str) -> ApiResult<Option<Grant>> {
    let d = coll(&records.db, ACCESS)
        .find_one(doc! { "_id": key(org, email, "") })
        .await?;
    Ok(d.map(Grant::from_doc))
}

/// The people of an organization, by name.
pub async fn list(records: &Records, org: &str, only: Document) -> ApiResult<Vec<Grant>> {
    let mut filter = only;
    filter.insert("org", org);
    let rows = all(&records.db, ACCESS, filter, doc! { "email": 1 }, MOST).await?;
    let mut out: Vec<Grant> = rows.into_iter().map(Grant::from_doc).collect();
    out.sort_by_key(|g| g.called().to_lowercase());
    Ok(out)
}

/// Somebody at a page or an AI app, and whose time they may see.
#[derive(Debug, Clone)]
pub struct Viewer {
    pub org: String,
    pub email: String,
    pub name: String,
    /// An owner or admin: everybody's.
    pub all: bool,
    /// The people who name them as manager.
    pub reports: Vec<String>,
}

impl Viewer {
    async fn new(records: &Records, org: &str, user: &User, all: bool) -> ApiResult<Self> {
        let reports = if all {
            Vec::new()
        } else {
            list(records, org, doc! { "manager": &user.email }).await?
        };
        Ok(Self {
            org: org.to_owned(),
            email: user.email.to_lowercase(),
            name: if user.name.trim().is_empty() {
                user.email.clone()
            } else {
                user.name.clone()
            },
            all,
            reports: reports.into_iter().map(|g| g.email).collect(),
        })
    }

    pub async fn of(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Self> {
        let (user, access) = s.org(headers, org).await?;
        Self::new(&s.records, org, &user, !limited(&user, &access)).await
    }

    /// The person behind an MCP tool; the operator is nobody in particular and sees everybody.
    pub async fn of_tool(c: &ToolCall) -> ApiResult<Self> {
        match &c.person {
            Some(p) => Self::new(&c.state.records, &c.org, &p.user, p.manages()).await,
            None => Ok(Self {
                org: c.org.clone(),
                email: c.actor.email.clone(),
                name: c.actor.email.clone(),
                all: true,
                reports: Vec::new(),
            }),
        }
    }

    /// Do they manage this person's time?
    pub fn manages(&self, email: &str) -> bool {
        self.all || self.reports.iter().any(|r| r == email)
    }

    pub fn sees(&self, email: &str) -> bool {
        self.email == email || self.manages(email)
    }

    pub fn leads(&self) -> bool {
        self.all || !self.reports.is_empty()
    }

    /// Only the people they manage.
    pub fn team(&self) -> Document {
        if self.all {
            doc! {}
        } else {
            doc! { "email": { "$in": &self.reports } }
        }
    }

    pub fn must_lead(&self) -> ApiResult<()> {
        if self.leads() {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "This page is for the people who manage somebody's time.",
            ))
        }
    }

    pub fn must_own(&self) -> ApiResult<()> {
        if self.all {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "Only the organization's owners and admins can do this.",
            ))
        }
    }

    /// The person they ask for (themselves when empty), or the same answer as for somebody who does not exist.
    pub async fn person(&self, records: &Records, email: &str) -> ApiResult<Grant> {
        let email = if email.trim().is_empty() {
            self.email.clone()
        } else {
            email.trim().to_lowercase()
        };
        let missing = || {
            if email == self.email {
                ApiError::not_found(
                    "You do not track time in this organization yet. Ask an owner or admin for access.",
                )
            } else {
                ApiError::not_found("Nobody you manage tracks time under this address.")
            }
        };
        if !self.sees(&email) {
            return Err(missing());
        }
        find(records, &self.org, &email).await?.ok_or_else(missing)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct PersonInput {
    pub email: String,
    pub manager: String,
    pub target_minutes: Option<i64>,
    pub days: Option<Vec<String>>,
    pub note: String,
}

impl PersonInput {
    async fn check(&self, records: &Records, org: &str) -> ApiResult<()> {
        let mut wrong = FieldErrors::new();
        let staff = records.staff();
        if !is_email(&self.email) || !staff.is_staff(org, &self.email).await? {
            wrong.insert(
                "email".into(),
                "Choose somebody of your organization who may open this portal.".into(),
            );
        }
        if !self.manager.is_empty() {
            if self.manager == self.email {
                wrong.insert("manager".into(), "Choose somebody else.".into());
            } else if !is_email(&self.manager) || !staff.is_staff(org, &self.manager).await? {
                wrong.insert(
                    "manager".into(),
                    "Choose somebody of your organization who may open this portal.".into(),
                );
            }
        }
        if self
            .target_minutes
            .is_some_and(|m| !(0..=1440).contains(&m))
        {
            wrong.insert("targetMinutes".into(), "Use 0 to 1440 minutes.".into());
        }
        if self.days.as_ref().is_some_and(|d| !week_days(d)) {
            wrong.insert("days".into(), "Choose days of the week.".into());
        }
        if self.note.chars().count() > 500 {
            wrong.insert("note".into(), "Use at most 500 characters.".into());
        }
        if wrong.is_empty() {
            Ok(())
        } else {
            Err(ApiError::invalid(wrong))
        }
    }

    fn tidy(mut self) -> Self {
        self.email = self.email.trim().to_lowercase();
        self.manager = self.manager.trim().to_lowercase();
        self.note = self.note.trim().to_owned();
        self
    }

    fn set(&self) -> Document {
        doc! {
            "manager": &self.manager, "note": &self.note,
            "targetMinutes": self.target_minutes.map_or(Bson::Null, Bson::Int64),
            "days": self.days.clone().map_or(Bson::Null, Bson::from),
        }
    }
}

/// Gives somebody tracking access (again) and invites them by email.
pub async fn give(s: &AppState, v: &Viewer, input: PersonInput) -> ApiResult<Grant> {
    v.must_own()?;
    let input = input.tidy();
    let records = &s.records;
    input.check(records, &v.org).await?;
    if find(records, &v.org, &input.email)
        .await?
        .is_some_and(|g| g.active)
    {
        let mut wrong = FieldErrors::new();
        wrong.insert("email".into(), "This person tracks time already.".into());
        return Err(ApiError::invalid(wrong));
    }
    let name = records.staff().name_of(&input.email).await?;
    let org_zone = zone::of_org(&records.db, &v.org).await?;
    let zone = zone::first_known(&records.db, &[&org_zone]).await?;
    let mut set = input.set();
    // Nothing chosen here: what HR decided about their working time.
    if input.target_minutes.is_none()
        && input.days.is_none()
        && let Some(said) = arrangements::of(records, &v.org, &input.email).await?
    {
        set.extend(said.set());
    }
    set.extend(doc! {
        "org": &v.org, "email": &input.email, "name": name, "active": true, "zone": zone,
        "invitedAt": now(), "invitedBy": &v.email, "endedAt": Bson::Null,
    });
    let id = key(&v.org, &input.email, "");
    coll(&records.db, ACCESS)
        .update_one(doc! { "_id": id }, doc! { "$set": set })
        .upsert(true)
        .await?;
    let grant = find(records, &v.org, &input.email)
        .await?
        .unwrap_or_default();
    mail::invite(s, v, &grant).await?;
    Ok(grant)
}

pub async fn change(records: &Records, v: &Viewer, input: PersonInput) -> ApiResult<Grant> {
    v.must_own()?;
    let input = input.tidy();
    v.person(records, &input.email).await?;
    input.check(records, &v.org).await?;
    let id = key(&v.org, &input.email, "");
    coll(&records.db, ACCESS)
        .update_one(doc! { "_id": id }, doc! { "$set": input.set() })
        .await?;
    v.person(records, &input.email).await
}

/// Ends somebody's access: their devices stop at their next call. What was recorded stays.
pub async fn end(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    let set = doc! { "$set": { "active": false, "endedAt": now() } };
    coll(&records.db, ACCESS)
        .update_one(doc! { "_id": key(org, email, ""), "active": true }, set)
        .await?;
    breaks::end(records, doc! { "org": org, "email": email }).await?;
    end_sessions(
        records,
        doc! { "org": org, "email": email },
        "access",
        now(),
    )
    .await
}

/// Ends the open sessions that match at `at`, or at their start if that is later.
pub async fn end_sessions(
    records: &Records,
    matching: Document,
    why: &str,
    at: i64,
) -> ApiResult<()> {
    let mut filter = matching;
    filter.insert("endedAt", Bson::Null);
    let set = doc! { "$set": { "endedAt": { "$max": ["$startedAt", at] }, "endReason": why, "endedByServer": true } };
    coll(&records.db, SESSIONS)
        .update_many(filter, vec![set])
        .await?;
    Ok(())
}

/// Somebody left the organization.
pub async fn left(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    end(records, org, email).await?;
    let theirs = doc! { "org": org, "email": email, "revokedAt": Bson::Null };
    let set = doc! { "$set": { "revokedAt": now(), "revokedBy": "" } };
    coll(&records.db, DEVICES).update_many(theirs, set).await?;
    Ok(())
}

/// Keeps the zone a person's days are counted in: their own choice, else the computer's, else the organization's.
pub async fn settle_zone(
    records: &Records,
    org: &str,
    g: &Grant,
    device: &str,
) -> ApiResult<String> {
    let own = if g.own_zone.is_empty() {
        device
    } else {
        g.own_zone.as_str()
    };
    if own == g.zone {
        return Ok(g.zone.clone());
    }
    let org_zone = zone::of_org(&records.db, org).await?;
    let zone = zone::first_known(&records.db, &[own, &org_zone]).await?;
    if zone != g.zone {
        let set = doc! { "$set": { "zone": &zone } };
        coll(&records.db, ACCESS)
            .update_one(doc! { "_id": key(org, &g.email, "") }, set)
            .await?;
    }
    Ok(zone)
}

pub async fn choose_zone(
    records: &Records,
    org: &str,
    g: &Grant,
    wanted: &str,
    device: &str,
) -> ApiResult<String> {
    let wanted = wanted.trim();
    if !wanted.is_empty() && !zone::known(&records.db, wanted).await? {
        let mut wrong = FieldErrors::new();
        wrong.insert(
            "timeZone".into(),
            "Use a time zone like Europe/Lisbon.".into(),
        );
        return Err(ApiError::invalid(wrong));
    }
    let set = doc! { "$set": { "ownZone": wanted } };
    coll(&records.db, ACCESS)
        .update_one(doc! { "_id": key(org, &g.email, "") }, set)
        .await?;
    let g = Grant {
        own_zone: wanted.to_owned(),
        ..g.clone()
    };
    settle_zone(records, org, &g, device).await
}

/// What a person says they are doing now.
pub const STATES: [&str; 5] = ["working", "lunch", "break", "meeting", "away"];

pub async fn set_presence(
    records: &Records,
    org: &str,
    email: &str,
    state: &str,
    note: &str,
) -> ApiResult<Value> {
    let mut wrong = FieldErrors::new();
    if !STATES.contains(&state) {
        wrong.insert("state".into(), format!("Use one of {}.", STATES.join(", ")));
    }
    if note.chars().count() > 140 {
        wrong.insert("note".into(), "Use at most 140 characters.".into());
    }
    if !wrong.is_empty() {
        return Err(ApiError::invalid(wrong));
    }
    let presence = doc! { "state": state, "note": note.trim(), "since": now() };
    let set = doc! { "$set": { "presence": presence } };
    coll(&records.db, ACCESS)
        .update_one(doc! { "_id": key(org, email, "") }, set)
        .await?;
    let g = find(records, org, email).await?.unwrap_or_default();
    breaks::change(records, org, &g, state).await?;
    Ok(g.presence())
}

/// The people who hear about somebody's time: their manager, or the owners and admins without one.
pub async fn bosses(records: &Records, org: &str, g: &Grant) -> ApiResult<Vec<String>> {
    if !g.manager.is_empty() {
        return Ok(vec![g.manager.clone()]);
    }
    let members = tenancy::members(&records.db, org).await?;
    Ok(members
        .into_iter()
        .filter(|m| m.role != "member")
        .map(|m| m.email)
        .collect())
}

/// The last sign of life of each person and the version of their app.
pub async fn last_seen(records: &Records, org: &str) -> ApiResult<Vec<Document>> {
    Ok(all(
        &records.db,
        DEVICES,
        doc! { "org": org, "revokedAt": Bson::Null },
        doc! { "lastSeenAt": -1 },
        MOST,
    )
    .await?)
}

pub fn seen_at(devices: &[Document], email: &str) -> Option<i64> {
    devices
        .iter()
        .filter(|d| text(d, "email") == email)
        .map(|d| int(d, "lastSeenAt"))
        .max()
}
