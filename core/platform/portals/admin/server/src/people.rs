//! The organization's people: their profiles, the custom roles they hold, changes of their access, and the history of
//! all of it. The super-admin owns memberships, so a change of access made here is a request (`member-changes`) that
//! waits until the super-admin's own event says it happened; only then is it done. The rules are in [`crate::access`].

use crate::access::{self, Action, Pending, Rank};
use crate::place::Place;
use crate::rbac;
use crate::routes::{invalid, live, manager_only, one, save, str_of, today};
use crate::settings;
use axum::http::{HeaderMap, StatusCode};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mcp::ToolCall;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::tenancy::{self, Member};
use portal_engine::values::{FieldErrors, is_email, parse_date};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

pub const PROFILES: &str = "member-profiles";
pub const CHANGES: &str = "member-changes";
pub const HISTORY: &str = "member-history";
/// Who a record names when nobody's email is known: the platform's operator, or the super-admin itself.
const OPERATOR: &str = "operator@dashapp.cloud";
/// What a person may change about themselves; the rest is for owners and admins.
const OWN_FIELDS: [&str; 8] = [
    "name",
    "phone",
    "whatsapp",
    "dateOfBirth",
    "city",
    "address",
    "bio",
    "photo",
];
const WORK_FIELDS: [&str; 5] = ["jobTitle", "department", "location", "manager", "joinedOn"];

/// An email for an email field: `email`, or the operator's when it is none (`mcp@admin`).
pub fn address(email: &str) -> String {
    let email = email.trim().to_lowercase();
    if is_email(&email) {
        email
    } else {
        OPERATOR.to_owned()
    }
}

/// Who acts, and how much say they have.
#[derive(Debug, Clone)]
pub struct Caller {
    pub email: String,
    pub rank: Rank,
    /// The places an admin is limited to ([`crate::place`]); none: not limited.
    pub place: Option<Place>,
}

impl Caller {
    pub async fn signed_in(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Self> {
        let (user, access) = state.org(headers, org).await?;
        let rank = if user.admin {
            Rank::Platform
        } else {
            Rank::of_role(&access.role)
        };
        let place = Self::limit(&state.records, org, &user.email, rank).await?;
        Ok(Self {
            rank,
            email: user.email,
            place,
        })
    }

    /// The caller of an MCP tool: a member has the say of their role, the operator that of an admin (so over MCP
    /// nobody but an owner changes an owner).
    pub async fn of_tool(call: &ToolCall) -> ApiResult<Self> {
        let email = call.actor.email.to_lowercase();
        let members = tenancy::members(&call.state.records.db, &call.org).await?;
        let rank = members
            .iter()
            .find(|m| m.email == email)
            .map_or(Rank::Admin, |m| Rank::of_role(&m.role));
        let place = Self::limit(&call.state.records, &call.org, &email, rank).await?;
        Ok(Self { email, rank, place })
    }

    /// The places an admin is limited to; owners and the DashApp team never are.
    pub async fn limit(
        records: &Records,
        org: &str,
        email: &str,
        rank: Rank,
    ) -> ApiResult<Option<Place>> {
        match rank {
            Rank::Admin => Place::of(records, org, email).await,
            _ => Ok(None),
        }
    }

    /// Owners, admins and the DashApp team go on; plain members do not.
    pub fn must_manage(&self) -> ApiResult<()> {
        if self.rank.manages() {
            Ok(())
        } else {
            Err(manager_only())
        }
    }

    fn actor(&self) -> Actor {
        Actor::person(&self.email)
    }
}

// ---- Everyone ----

/// What is known about the people of one organization, read once.
struct People {
    members: Vec<Member>,
    profiles: HashMap<String, RecordView>,
    waiting: Vec<RecordView>,
    /// Name and time of the last sign-in to this portal, by email.
    seen: HashMap<String, (String, Option<String>)>,
}

pub fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// A stored instant as text, however the driver hands it over.
fn instant(v: Option<&Value>) -> Option<String> {
    let date = v?.get("$date")?;
    let ms = match date {
        Value::String(s) => return Some(s.clone()),
        Value::Number(n) => n.as_i64()?,
        other => other.get("$numberLong")?.as_str()?.parse().ok()?,
    };
    let secs = ms.div_euclid(1000);
    let day = portal_engine::values::civil_from_days(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400);
    Some(format!(
        "{day}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    ))
}

/// The names and times of these people's sign-ins to this portal.
async fn sign_ins(
    records: &Records,
    emails: &[&str],
) -> ApiResult<HashMap<String, (String, Option<String>)>> {
    let Value::Object(filter) = json!({ "_id": { "$in": emails } }) else {
        return Ok(HashMap::new());
    };
    let filter = filter.try_into().map_err(|e| ApiError::internal(&e))?;
    let mut rows = records
        .db
        .collection::<Value>(portal_engine::staff::PEOPLE)
        .find(filter)
        .await?;
    let mut out = HashMap::new();
    while rows.advance().await? {
        let row = rows.deserialize_current()?;
        let text = |k: &str| row.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        out.insert(text("_id"), (text("name"), instant(row.get("seenAt"))));
    }
    Ok(out)
}

async fn waiting(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let matching = Map::from_iter([("status".to_owned(), json!("waiting"))]);
    records.all(org, CHANGES, &matching).await
}

pub async fn profile_of(
    records: &Records,
    org: &str,
    email: &str,
) -> ApiResult<Option<RecordView>> {
    let matching = Map::from_iter([("email".to_owned(), json!(email))]);
    Ok(records
        .all(org, PROFILES, &matching)
        .await?
        .into_iter()
        .next())
}

/// The keys of the custom roles someone holds.
pub async fn roles_of(records: &Records, org: &str, email: &str) -> ApiResult<Vec<String>> {
    let profile = profile_of(records, org, &email.trim().to_lowercase()).await?;
    Ok(strings(
        profile.as_ref().and_then(|p| p.values.get("roles")),
    ))
}

fn pending(changes: &[RecordView]) -> Vec<Pending> {
    changes
        .iter()
        .map(|c| Pending {
            email: str_of(&c.values, "email").to_owned(),
            to: match Action::parse(str_of(&c.values, "action")) {
                Some(a) if a.takes_away() => None,
                _ => Some(str_of(&c.values, "role").to_owned()),
            },
        })
        .collect()
}

/// A phone number reduced to what makes it one person's: its digits without the country code.
pub fn phone_key(raw: &str) -> Option<String> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_start_matches('0');
    (!digits.is_empty()).then(|| digits[digits.len().saturating_sub(10)..].to_owned())
}

/// What is missing or wrong in someone's details, as keys the pages explain.
fn issues(
    name: &str,
    phone: &str,
    role: &str,
    portals: &[String],
    phones: &HashMap<String, usize>,
) -> Vec<&'static str> {
    let mut out = Vec::new();
    if name.is_empty() {
        out.push("no-name");
    }
    match phone_key(phone) {
        None => out.push("no-phone"),
        Some(k) if k.len() < 8 => out.push("bad-phone"),
        Some(k) if phones.get(&k).is_some_and(|n| *n > 1) => out.push("same-phone"),
        Some(_) => {}
    }
    if role == "member" && portals.is_empty() {
        out.push("no-portal");
    }
    out
}

impl People {
    async fn load(records: &Records, org: &str) -> ApiResult<Self> {
        let members = tenancy::members(&records.db, org).await?;
        let mut profiles = records.all(org, PROFILES, &Map::new()).await?;
        records
            .with_refs(org, records.module(PROFILES)?, &mut profiles)
            .await?;
        let emails: Vec<&str> = members.iter().map(|m| m.email.as_str()).collect();
        let seen = sign_ins(records, &emails).await?;
        Ok(Self {
            waiting: waiting(records, org).await?,
            profiles: profiles
                .into_iter()
                .map(|p| (str_of(&p.values, "email").to_owned(), p))
                .collect(),
            members,
            seen,
        })
    }

    fn member(&self, email: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.email == email)
    }

    fn waits(&self, email: &str) -> Option<&RecordView> {
        self.waiting
            .iter()
            .find(|c| str_of(&c.values, "email") == email)
    }

    /// Every email the pages show: members, people invited, and those who were members.
    fn emails(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .members
            .iter()
            .map(|m| m.email.clone())
            .chain(self.profiles.keys().cloned())
            .chain(
                self.waiting
                    .iter()
                    .map(|c| str_of(&c.values, "email").to_owned()),
            )
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// How many current members use each phone number.
    fn phones(&self) -> HashMap<String, usize> {
        let mut out = HashMap::new();
        for m in &self.members {
            let phone = self
                .profiles
                .get(&m.email)
                .and_then(|p| phone_key(str_of(&p.values, "phone")));
            if let Some(k) = phone {
                *out.entry(k).or_default() += 1;
            }
        }
        out
    }

    /// One person's line; `full` with what only owners, admins and the person themselves see.
    fn row(&self, email: &str, phones: &HashMap<String, usize>, full: bool) -> Value {
        let none = Map::new();
        let profile = self.profiles.get(email);
        let v = profile.map_or(&none, |p| &p.values);
        let member = self.member(email);
        let change = self.waits(email);
        let (seen_name, seen_at) = self.seen.get(email).cloned().unwrap_or_default();
        let name = [
            str_of(v, "name"),
            seen_name.as_str(),
            change.map_or("", |c| str_of(&c.values, "name")),
        ]
        .into_iter()
        .find(|n| !n.is_empty())
        .unwrap_or("")
        .to_owned();
        let status = if member.is_some() {
            "active"
        } else if change.is_some_and(|c| str_of(&c.values, "action") == "invite") {
            "invited"
        } else if str_of(v, "status") == "suspended" {
            "suspended"
        } else {
            "left"
        };
        let role = member.map_or_else(
            || match change {
                Some(c) if status == "invited" => str_of(&c.values, "role"),
                _ => str_of(v, "heldRole"),
            },
            |m| m.role.as_str(),
        );
        let mut row = json!({
            "email": email, "name": name, "role": role, "status": status,
            "jobTitle": v.get("jobTitle"), "photo": v.get("photo"),
            "department": profile.and_then(|p| p.refs.get("department")),
            "location": profile.and_then(|p| p.refs.get("location")),
        });
        if full {
            let portals = match (member, change) {
                (Some(m), _) => m.portals.clone(),
                (None, Some(c)) if status == "invited" => strings(c.values.get("portals")),
                _ => strings(v.get("heldPortals")),
            };
            let problems = if member.is_some() {
                issues(&name, str_of(v, "phone"), role, &portals, phones)
            } else {
                Vec::new()
            };
            row["portals"] = json!(portals);
            row["phone"] = json!(v.get("phone"));
            row["roles"] = json!(strings(v.get("roles")));
            row["joinedOn"] = json!(v.get("joinedOn"));
            row["lastSeen"] = json!(seen_at);
            row["issues"] = json!(problems);
            row["waiting"] = json!(change.map(change_json));
        }
        row
    }
}

fn change_json(c: &RecordView) -> Value {
    let mut out = Value::Object(c.values.clone());
    out["id"] = json!(c.id);
    out["version"] = json!(c.version);
    out["createdAt"] = json!(c.created_at);
    out
}

/// Everyone the caller may see. Owners and admins see all of it; a plain member sees who works here, in short.
pub async fn list(records: &Records, org: &str, who: &Caller) -> ApiResult<Value> {
    let people = People::load(records, org).await?;
    let phones = people.phones();
    let manages = who.rank.manages();
    let items: Vec<Value> = people
        .emails()
        .iter()
        .filter(|e| manages || people.member(e).is_some())
        .filter(|e| who.sees(people.profiles.get(*e), e))
        .map(|e| people.row(e, &phones, manages))
        .collect();
    Ok(json!({ "items": items, "manager": who.rank.manages() }))
}

/// Why the caller may not change this person's access, if they may not.
fn refusal(who: &Caller, email: &str, role: Option<&str>) -> Option<String> {
    access::may_change(who.rank, &who.email, email, role, None)
        .err()
        .map(|e| e.message)
}

/// One person: their line, their profile, what their custom roles open, and the changes asked for them.
pub async fn detail(records: &Records, org: &str, who: &Caller, email: &str) -> ApiResult<Value> {
    let email = email.trim().to_lowercase();
    let people = People::load(records, org).await?;
    let known = people.emails().contains(&email);
    let visible = who.rank.manages() || people.member(&email).is_some();
    if !known || !visible || !who.sees(people.profiles.get(&email), &email) {
        return Err(ApiError::not_found(
            "This person is not in the organization.",
        ));
    }
    let own = email == who.email;
    let full = who.rank.manages() || own;
    let mut out = people.row(&email, &people.phones(), full);
    out["full"] = json!(full);
    if !full {
        return Ok(out);
    }
    if !who.rank.manages() {
        out["waiting"] = Value::Null; // a suspension is not announced to the person it is about
    }
    let profile = people.profiles.get(&email);
    let role = people.member(&email).map(|m| m.role.as_str());
    let held = strings(profile.and_then(|p| p.values.get("roles")));
    let matching = Map::from_iter([("email".to_owned(), json!(email))]);
    let mut changes = records.all(org, CHANGES, &matching).await?;
    changes.reverse();
    changes.truncate(20);
    out["profile"] = json!(profile.map(RecordView::json));
    out["access"] = json!(opened_by(records, org, &held).await?);
    out["changes"] = if who.rank.manages() {
        changes.iter().map(change_json).collect()
    } else {
        json!([])
    };
    let no_access = refusal(who, &email, role);
    out["can"] = json!({
        "contact": own || may_edit(who, &email, role).is_ok(),
        "work": may_edit(who, &email, role).is_ok(),
        "access": no_access.is_none(),
        "why": no_access,
    });
    Ok(out)
}

/// What the active roles among `keys` open, portal by portal, without the portals they leave closed.
async fn opened_by(
    records: &Records,
    org: &str,
    keys: &[String],
) -> ApiResult<BTreeMap<String, String>> {
    let roles: Vec<BTreeMap<String, String>> = records
        .all(org, "roles", &Map::new())
        .await?
        .iter()
        .filter(|r| str_of(&r.values, "status") != "archived")
        .filter(|r| keys.iter().any(|k| k == str_of(&r.values, "key")))
        .map(|r| rbac::parse(r.values.get("permissions")))
        .collect();
    Ok(catalog()
        .ids()
        .into_iter()
        .map(|p| (p.clone(), rbac::effective(&roles, &p).to_owned()))
        .filter(|(_, level)| level != "none")
        .collect())
}

// ---- History ----

/// One line of someone's history.
pub struct Line<'a> {
    pub email: &'a str,
    pub action: &'a str,
    /// saved, asked, done, refused or cancelled.
    pub step: &'a str,
    pub changes: Vec<Value>,
    pub reason: &'a str,
    pub by: &'a str,
}

pub async fn note(
    records: &Records,
    org: &str,
    line: Line<'_>,
    source: Option<String>,
) -> ApiResult<()> {
    let values = Map::from_iter([
        ("email".to_owned(), json!(line.email)),
        ("action".to_owned(), json!(line.action)),
        ("step".to_owned(), json!(line.step)),
        (
            "changes".to_owned(),
            json!(Value::Array(line.changes).to_string()),
        ),
        ("reason".to_owned(), json!(line.reason)),
        ("changedBy".to_owned(), json!(address(line.by))),
    ]);
    records
        .create(org, HISTORY, &values, source, &Actor::person(line.by))
        .await
        .map(|_| ())
}

/// A value as the history shows it.
fn shown(v: Option<&Value>) -> Value {
    match v {
        None | Some(Value::Null) => Value::Null,
        Some(Value::Array(a)) => json!(
            a.iter()
                .map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_owned))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Some(Value::Object(o)) => o.get("name").or_else(|| o.get("id")).cloned().into(),
        Some(v) => v.clone(),
    }
}

pub fn moved(field: &str, before: Value, after: Value) -> Option<Value> {
    (before != after).then(|| json!({ "field": field, "before": before, "after": after }))
}

/// The access lines of a change: from the role and portals someone had to those they get.
fn access_moves(before: Option<(&str, &[String])>, after: Option<(&str, &[String])>) -> Vec<Value> {
    let role = |a: Option<(&str, &[String])>| {
        a.filter(|(r, _)| !r.is_empty())
            .map_or(Value::Null, |(r, _)| json!(r))
    };
    let portals = |a: Option<(&str, &[String])>| {
        a.filter(|(_, p)| !p.is_empty())
            .map_or(Value::Null, |(_, p)| json!(p.join(", ")))
    };
    [
        moved("role", role(before), role(after)),
        moved("portals", portals(before), portals(after)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Someone's history, newest first, with the moves unpacked. People read their own too: what happened, without the
/// reasons and without what was only asked for.
pub async fn history(records: &Records, org: &str, who: &Caller, email: &str) -> ApiResult<Value> {
    let email = email.trim().to_lowercase();
    if email != who.email {
        who.must_manage()?;
        who.must_see(records, org, &email).await?;
    }
    let matching = Map::from_iter([("email".to_owned(), json!(email))]);
    let mut rows = records.all(org, HISTORY, &matching).await?;
    rows.reverse();
    let manages = who.rank.manages();
    let items: Vec<Value> = rows
        .iter()
        .filter(|r| manages || ["saved", "done"].contains(&str_of(&r.values, "step")))
        .map(|r| {
            let changes: Value =
                serde_json::from_str(str_of(&r.values, "changes")).unwrap_or_else(|_| json!([]));
            json!({ "id": r.id, "at": r.created_at, "action": r.values.get("action"), "step": r.values.get("step"),
                "by": r.values.get("changedBy"), "reason": r.values.get("reason").filter(|_| manages), "changes": changes })
        })
        .collect();
    Ok(json!({ "items": items }))
}

// ---- Profiles ----

/// May the caller change this person's details? Their own contact details anyone may.
fn may_edit(who: &Caller, email: &str, role: Option<&str>) -> ApiResult<()> {
    who.must_manage()?;
    if role == Some("owner") && who.rank == Rank::Admin && email != who.email {
        return Err(ApiError::forbidden("Only an owner can change an owner."));
    }
    Ok(())
}

/// Whole years from `born` to `on` (both like 2026-12-31).
fn age(born: &str, on: &str) -> Option<i64> {
    let (by, bm, bd) = parse_date(born)?;
    let (y, m, d) = parse_date(on)?;
    Some(y - by - i64::from((m, d) < (bm, bd)))
}

async fn min_age(records: &Records, org: &str) -> ApiResult<i64> {
    Ok(records
        .all(org, "app-settings", &Map::new())
        .await?
        .iter()
        .find(|r| str_of(&r.values, "key") == "default")
        .and_then(|r| r.values.get("minSignupAge").and_then(Value::as_i64))
        .unwrap_or(settings::DEFAULT_AGE))
}

#[derive(Debug, Deserialize)]
pub struct ProfileInput {
    pub values: Map<String, Value>,
    /// The version the page edited; absent when there was no profile yet.
    pub version: Option<i64>,
    #[serde(default)]
    pub reason: String,
}

async fn check_profile(
    records: &Records,
    org: &str,
    email: &str,
    members: &[Member],
    values: &Map<String, Value>,
) -> ApiResult<()> {
    let mut errors = FieldErrors::new();
    let long = |key: &str, max: usize| str_of(values, key).chars().count() > max;
    for (key, max) in [
        ("name", 120),
        ("jobTitle", 120),
        ("city", 120),
        ("bio", 1000),
    ] {
        if long(key, max) {
            errors.insert(key.into(), format!("Use at most {max} characters."));
        }
    }
    let manager = str_of(values, "manager").to_lowercase();
    if manager == email {
        errors.insert("manager".into(), "Someone cannot manage themselves.".into());
    } else if !manager.is_empty() && !members.iter().any(|m| m.email == manager) {
        errors.insert(
            "manager".into(),
            "Choose someone of the organization.".into(),
        );
    }
    let born = str_of(values, "dateOfBirth");
    if let Some(years) = age(born, &today()) {
        let min = min_age(records, org).await?;
        if years < min {
            errors.insert(
                "dateOfBirth".into(),
                format!("People here must be at least {min} years old."),
            );
        } else if years > 120 {
            errors.insert("dateOfBirth".into(), "Check the year.".into());
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(invalid(errors))
    }
}

/// Saves someone's details. Everybody may change their own contact details; the rest needs an owner or admin.
pub async fn save_profile(
    records: &Records,
    org: &str,
    who: &Caller,
    email: &str,
    input: ProfileInput,
) -> ApiResult<RecordView> {
    let email = email.trim().to_lowercase();
    let members = tenancy::members(&records.db, org).await?;
    let member = members.iter().find(|m| m.email == email);
    let role = member.map(|m| m.role.as_str());
    let current = profile_of(records, org, &email).await?;
    let own = email == who.email;
    if !own {
        may_edit(who, &email, role)?;
        who.must_change(records, org, &email).await?;
    }
    if member.is_none() && current.is_none() {
        return Err(ApiError::not_found(
            "This person is not in the organization.",
        ));
    }
    let allowed =
        |key: &str| OWN_FIELDS.contains(&key) || (WORK_FIELDS.contains(&key) && who.rank.manages());
    if let Some(key) = input.values.keys().find(|k| !allowed(k)) {
        return Err(one(key, "You cannot change this here."));
    }
    check_profile(records, org, &email, &members, &input.values).await?;
    let saved = put_profile(
        records,
        org,
        &email,
        current.as_ref(),
        input.values,
        input.version,
        &who.actor(),
    )
    .await?;
    let before = current.map(|c| c.values).unwrap_or_default();
    let module = records.module(PROFILES)?;
    let changes: Vec<Value> = OWN_FIELDS
        .iter()
        .chain(&WORK_FIELDS)
        .filter(|k| before.get(**k).unwrap_or(&Value::Null) != saved.values.get(**k).unwrap_or(&Value::Null))
        .map(|k| {
            // A private value is never copied into the history, only that it changed.
            if module.field(k).is_some_and(|f| f.private) {
                json!({ "field": k, "private": true })
            } else {
                json!({ "field": k, "before": shown(before.get(*k)), "after": shown(saved.values.get(*k)) })
            }
        })
        .collect();
    if !changes.is_empty() {
        // A new number is not the one that was proven for sign-in codes.
        let number = changes
            .iter()
            .any(|c| matches!(c["field"].as_str(), Some("phone" | "whatsapp")));
        let line = Line {
            email: &email,
            action: "profile",
            step: "saved",
            changes,
            reason: input.reason.trim(),
            by: &who.email,
        };
        note(records, org, line, None).await?;
        if number {
            crate::code_channels::number_changed(records, org, &email).await?;
        }
    }
    Ok(saved)
}

/// Creates the person's profile, or writes `set` over it.
async fn put_profile(
    records: &Records,
    org: &str,
    email: &str,
    current: Option<&RecordView>,
    mut set: Map<String, Value>,
    version: Option<i64>,
    actor: &Actor,
) -> ApiResult<RecordView> {
    match current {
        Some(c) => {
            let version = version.unwrap_or(c.version);
            save(records, org, PROFILES, c, set, version, &actor.email).await
        }
        None => {
            set.insert("email".into(), json!(email));
            records.create(org, PROFILES, &set, None, actor).await
        }
    }
}

/// Gives a member these custom roles (their keys) instead of the ones they hold.
pub async fn save_roles(
    records: &Records,
    org: &str,
    who: &Caller,
    email: &str,
    roles: &[String],
    reason: &str,
) -> ApiResult<RecordView> {
    let email = email.trim().to_lowercase();
    let members = tenancy::members(&records.db, org).await?;
    let member = members
        .iter()
        .find(|m| m.email == email)
        .ok_or_else(|| ApiError::not_found("This person is not a member."))?;
    access::may_change(
        who.rank,
        &who.email,
        &email,
        Some(&member.role),
        Some(&member.role),
    )?;
    who.must_change(records, org, &email).await?;
    let reason = access::reason(reason).map_err(invalid)?;
    let keys = known_roles(records, org, roles).await?;
    let current = profile_of(records, org, &email).await?;
    let before = strings(current.as_ref().and_then(|c| c.values.get("roles")));
    if before == keys {
        return current.ok_or_else(|| one("roles", "Choose at least one role."));
    }
    let set = Map::from_iter([("roles".to_owned(), json!(keys))]);
    let saved = put_profile(
        records,
        org,
        &email,
        current.as_ref(),
        set,
        None,
        &who.actor(),
    )
    .await?;
    let text = |keys: &[String]| {
        if keys.is_empty() {
            Value::Null
        } else {
            json!(keys.join(", "))
        }
    };
    let line = Line {
        email: &email,
        action: "roles",
        step: "saved",
        changes: moved("roles", text(&before), text(&keys))
            .into_iter()
            .collect(),
        reason: &reason,
        by: &who.email,
    };
    note(records, org, line, None).await?;
    Ok(saved)
}

/// These role keys, sorted, if each is an active role.
async fn known_roles(records: &Records, org: &str, keys: &[String]) -> ApiResult<Vec<String>> {
    let active = Map::from_iter([("status".to_owned(), json!("active"))]);
    let roles = records.all(org, "roles", &active).await?;
    let mut out: Vec<String> = keys.iter().map(|k| k.trim().to_owned()).collect();
    out.retain(|k| !k.is_empty());
    out.sort();
    out.dedup();
    match out
        .iter()
        .find(|k| !roles.iter().any(|r| str_of(&r.values, "key") == k.as_str()))
    {
        Some(k) => Err(one("roles", &format!("There is no active role \"{k}\"."))),
        None => Ok(out),
    }
}

// ---- Changes of access ----

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Ask {
    /// invite, access, remove, suspend or restore.
    pub action: String,
    pub email: String,
    pub name: String,
    pub role: String,
    pub portals: Vec<String>,
    /// Custom roles for someone invited.
    pub roles: Vec<String>,
    pub reason: String,
}

/// A change that the rules allow, apart from what waits for the same person.
struct Allowed {
    action: Action,
    email: String,
    role: Option<String>,
    portals: Vec<String>,
    roles: Vec<String>,
    reason: String,
    members: Vec<Member>,
}

async fn allowed(records: &Records, org: &str, who: &Caller, input: &Ask) -> ApiResult<Allowed> {
    who.must_manage()?;
    let action = Action::parse(&input.action).ok_or_else(|| {
        one(
            "action",
            "Choose invite, access, remove, suspend or restore.",
        )
    })?;
    let email = input.email.trim().to_lowercase();
    if !is_email(&email) {
        return Err(one(
            "email",
            "Enter an email address like name@example.com.",
        ));
    }
    who.must_change(records, org, &email).await?;
    let members = tenancy::members(&records.db, org).await?;
    let member = members.iter().find(|m| m.email == email);
    let profile = profile_of(records, org, &email).await?;
    let suspended = member.is_none()
        && profile
            .as_ref()
            .is_some_and(|p| str_of(&p.values, "status") == "suspended");
    let held = |key: &str| profile.as_ref().and_then(|p| p.values.get(key));
    let (role, portals) = match action {
        Action::Remove | Action::Suspend => (None, Vec::new()),
        Action::Restore => (
            held("heldRole").and_then(Value::as_str).map(str::to_owned),
            strings(held("heldPortals")),
        ),
        Action::Invite | Action::Access => {
            (Some(input.role.trim().to_owned()), input.portals.clone())
        }
    };
    let from = member.map(|m| m.role.as_str());
    access::may_change(who.rank, &who.email, &email, from, role.as_deref())?;
    match action {
        Action::Invite if member.is_some() => {
            return Err(one("email", "This person is already a member."));
        }
        Action::Invite if suspended => {
            return Err(one(
                "email",
                "This person is suspended. Restore their access instead.",
            ));
        }
        Action::Restore if !suspended => {
            return Err(ApiError::bad_request(
                "Only a suspended person can be restored.",
            ));
        }
        Action::Access | Action::Remove | Action::Suspend if member.is_none() => {
            return Err(ApiError::not_found("This person is not a member."));
        }
        _ => {}
    }
    let reason = access::reason(&input.reason).map_err(invalid)?;
    let portals = match &role {
        Some(r) => access::clean_portals(r, &portals, &catalog().ids()).map_err(invalid)?,
        None => Vec::new(),
    };
    let same = member.is_some_and(|m| {
        let mut now = m.portals.clone();
        now.sort();
        role.as_deref() == Some(m.role.as_str()) && (m.role != "member" || now == portals)
    });
    if same {
        return Err(one("role", "That is the access they have now."));
    }
    let roles = known_roles(records, org, &input.roles).await?;
    Ok(Allowed {
        action,
        email,
        role,
        portals,
        roles,
        reason,
        members,
    })
}

/// Could [`ask`] do this `now`? For a later day, what waits today does not count.
pub async fn may_ask(
    records: &Records,
    org: &str,
    who: &Caller,
    input: &Ask,
    now: bool,
) -> ApiResult<()> {
    let a = allowed(records, org, who, input).await?;
    let waits = match now {
        true => waiting(records, org).await?,
        false => Vec::new(),
    };
    check_waiting(&a.members, &waits, &a.email, a.role.as_deref())
}

/// Asks for a change of someone's access. It waits until the super-admin applied it ([`on_member`]).
pub async fn ask(
    records: &Records,
    org: &str,
    who: &Caller,
    input: &Ask,
    source: Option<String>,
) -> ApiResult<RecordView> {
    let Allowed {
        action,
        email,
        role,
        portals,
        roles,
        reason,
        members,
    } = allowed(records, org, who, input).await?;
    let waits = waiting(records, org).await?;
    check_waiting(&members, &waits, &email, role.as_deref())?;

    let member = members.iter().find(|m| m.email == email);
    let old = member.map(|m| (m.role.clone(), m.portals.clone()));
    let name = input.name.trim();
    let mut values = Map::from_iter([
        ("email".to_owned(), json!(email)),
        ("action".to_owned(), json!(action.key())),
        ("status".to_owned(), json!("waiting")),
        ("role".to_owned(), json!(role)),
        ("portals".to_owned(), json!(portals)),
        ("oldRole".to_owned(), json!(old.as_ref().map(|o| &o.0))),
        ("oldPortals".to_owned(), json!(old.as_ref().map(|o| &o.1))),
        ("reason".to_owned(), json!(reason)),
        ("requestedBy".to_owned(), json!(address(&who.email))),
    ]);
    if action == Action::Invite {
        values.insert("name".into(), json!(name));
        values.insert("roles".into(), json!(roles));
    }
    let asked = records
        .create(org, CHANGES, &values, source, &who.actor())
        .await?;
    // Two people may have asked at the same moment: the rules must still hold with both, or this one goes.
    let others: Vec<RecordView> = waiting(records, org)
        .await?
        .into_iter()
        .filter(|c| c.id != asked.id)
        .collect();
    if let Err(e) = check_waiting(&members, &others, &email, role.as_deref()) {
        close(records, org, &asked, "cancelled", &e.message, &who.email).await?;
        return Err(e);
    }
    let after = role.as_deref().map(|r| (r, portals.as_slice()));
    let line = Line {
        email: &email,
        action: action.key(),
        step: "asked",
        changes: access_moves(old.as_ref().map(|o| (o.0.as_str(), o.1.as_slice())), after),
        reason: &reason,
        by: &who.email,
    };
    note(records, org, line, None).await?;
    Ok(asked)
}

/// One change per person at a time, and always an owner left.
fn check_waiting(
    members: &[Member],
    waiting: &[RecordView],
    email: &str,
    to: Option<&str>,
) -> ApiResult<()> {
    let waiting = pending(waiting);
    if waiting.iter().any(|w| w.email == email) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "A change for this person is already waiting. Cancel it first.",
        ));
    }
    if !access::keeps_an_owner(members, &waiting, email, to) {
        return Err(ApiError::forbidden(
            "This is the organization's last owner. Make someone else an owner first.",
        ));
    }
    Ok(())
}

/// [`close`], and the request it came from says how it ended too. That one first: news that comes again finds both.
async fn finish(
    records: &Records,
    org: &str,
    change: &RecordView,
    status: &str,
    response: &str,
    by: &str,
) -> ApiResult<RecordView> {
    crate::access_requests::settled(records, org, change, (status, response), by).await?;
    close(records, org, change, status, response, by).await
}

async fn close(
    records: &Records,
    org: &str,
    change: &RecordView,
    status: &str,
    response: &str,
    by: &str,
) -> ApiResult<RecordView> {
    let set = Map::from_iter([
        ("status".to_owned(), json!(status)),
        ("response".to_owned(), json!(response)),
        ("settledAt".to_owned(), json!(crate::routes::now_rfc3339())),
    ]);
    save(records, org, CHANGES, change, set, change.version, by).await
}

/// Takes back a change that still waits.
pub async fn cancel(
    records: &Records,
    org: &str,
    who: &Caller,
    id: &str,
    reason: &str,
) -> ApiResult<RecordView> {
    who.must_manage()?;
    let change = live(records, org, CHANGES, id).await?;
    who.must_change(records, org, str_of(&change.values, "email"))
        .await?;
    let v = &change.values;
    let text = |k: &str| Some(str_of(v, k)).filter(|s| !s.is_empty());
    access::may_change(
        who.rank,
        &who.email,
        str_of(v, "email"),
        text("oldRole"),
        text("role"),
    )?;
    if str_of(v, "status") != "waiting" {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This change is already settled.",
        ));
    }
    let reason = access::reason(reason).map_err(invalid)?;
    let done = finish(records, org, &change, "cancelled", &reason, &who.email).await?;
    let line = Line {
        email: str_of(v, "email"),
        action: str_of(v, "action"),
        step: "cancelled",
        changes: vec![],
        reason: &reason,
        by: &who.email,
    };
    note(records, org, line, None).await?;
    Ok(done)
}

// ---- Asking for portals ----

/// A member asks for portals they cannot open yet: a request in the approvals inbox.
pub async fn ask_portals(
    records: &Records,
    org: &str,
    who: &Caller,
    portals: &[String],
    reason: &str,
) -> ApiResult<RecordView> {
    let members = tenancy::members(&records.db, org).await?;
    let member = members
        .iter()
        .find(|m| m.email == who.email)
        .ok_or_else(|| ApiError::forbidden("Only members can ask for a portal."))?;
    if member.role != "member" {
        return Err(one("portals", "You already open every portal."));
    }
    let mut wanted = access::clean_portals("member", portals, &catalog().ids()).map_err(invalid)?;
    wanted.retain(|p| !member.portals.contains(p));
    if wanted.is_empty() {
        return Err(one("portals", "You already open these portals."));
    }
    let reason = access::reason(reason).map_err(invalid)?;
    let mine = Map::from_iter([
        ("status".to_owned(), json!("pending")),
        ("requestedBy".to_owned(), json!(who.email)),
    ]);
    let waits = records.all(org, "approvals", &mine).await?;
    if waits
        .iter()
        .any(|a| !strings(a.values.get("portals")).is_empty())
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "You already asked for access. Wait for the answer first.",
        ));
    }
    let names: Vec<&str> = wanted
        .iter()
        .map(|p| catalog().app(p).map_or(p.as_str(), |a| a.name.as_str()))
        .collect();
    let mut values = Map::from_iter([
        (
            "title".to_owned(),
            json!(format!("Access to {}", names.join(", "))),
        ),
        ("portals".to_owned(), json!(wanted)),
        ("summary".to_owned(), json!(reason)),
        ("status".to_owned(), json!("pending")),
        ("sourcePortal".to_owned(), json!("admin")),
        ("requestedBy".to_owned(), json!(who.email)),
    ]);
    // An organization may have dropped this type from its own list.
    let def = records.def_for(org);
    if def
        .module("approvals")
        .and_then(|m| m.field("type"))
        .is_some_and(|f| f.has_option("access"))
    {
        values.insert("type".into(), json!("access"));
    }
    records
        .create(org, "approvals", &values, None, &who.actor())
        .await
}

/// Approving a request for portals asks for that change of access, as the reviewer. Other requests pass.
pub async fn grant_portals(
    records: &Records,
    org: &str,
    who: &Caller,
    approval: &RecordView,
) -> ApiResult<()> {
    let wanted = strings(approval.values.get("portals"));
    if wanted.is_empty() {
        return Ok(());
    }
    let email = str_of(&approval.values, "requestedBy");
    let members = tenancy::members(&records.db, org).await?;
    let member = members.iter().find(|m| m.email == email).ok_or_else(|| {
        ApiError::bad_request("This person is no member any more. Deny the request instead.")
    })?;
    if member.role != "member" || wanted.iter().all(|p| member.portals.contains(p)) {
        return Ok(()); // they got it in the meantime
    }
    let title = str_of(&approval.values, "title");
    let input = Ask {
        action: Action::Access.key().to_owned(),
        email: email.to_owned(),
        role: "member".to_owned(),
        portals: member.portals.iter().cloned().chain(wanted).collect(),
        reason: format!("Approved request: {title}")
            .chars()
            .take(access::REASON_MAX)
            .collect(),
        ..Ask::default()
    };
    ask(
        records,
        org,
        who,
        &input,
        Some(format!("approvals:{}", approval.id)),
    )
    .await
    .map(|_| ())
}

// ---- What the super-admin says ----

/// `superadmin.member.upserted`, `.removed`, `.email-changed` and `superadmin.member-change.updated`.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let text = |k: &str| ev.data.get(k).and_then(Value::as_str).unwrap_or("");
    let org = text("org");
    let done = match ev.kind.as_str() {
        "superadmin.member.upserted" => {
            let mut portals = strings(ev.data.get("portals"));
            portals.sort();
            let now = (text("role").to_owned(), portals);
            on_member(records, org, &text("email").to_lowercase(), Some(now), ev).await
        }
        "superadmin.member.removed" => {
            on_member(records, org, &text("email").to_lowercase(), None, ev).await
        }
        "superadmin.member.email-changed" => {
            let [from, to] = ["from", "to"].map(|k| text(k).trim().to_lowercase());
            on_moved(records, org, &from, &to, ev).await
        }
        "superadmin.member-change.updated" if text("status") == "refused" => {
            on_refused(records, org, text("id"), text("response"), ev).await
        }
        _ => Ok(()),
    };
    done.map_err(|e| e.message)
}

/// Is `now` what this waiting change asked for?
fn matches(change: &RecordView, now: Option<&(String, Vec<String>)>) -> bool {
    let takes_away =
        Action::parse(str_of(&change.values, "action")).is_some_and(Action::takes_away);
    match now {
        None => takes_away,
        Some((role, portals)) => {
            !takes_away
                && str_of(&change.values, "role") == role
                && (role != "member" || strings(change.values.get("portals")) == *portals)
        }
    }
}

/// A person's access is `now` this (`None`: they are no member any more). Settles the change that asked for it, keeps
/// the profile's copy, and writes the history. The same news told again changes nothing.
async fn on_member(
    records: &Records,
    org: &str,
    email: &str,
    now: Option<(String, Vec<String>)>,
    ev: &Envelope,
) -> ApiResult<()> {
    let change = waiting(records, org)
        .await?
        .into_iter()
        .find(|c| str_of(&c.values, "email") == email && matches(c, now.as_ref()));
    let profile = profile_of(records, org, email).await?;
    let none = Map::new();
    let was = profile.as_ref().map_or(&none, |p| &p.values);
    let before_role = str_of(was, "heldRole").to_owned();
    let before_portals = strings(was.get("heldPortals"));
    let was_active = profile.is_some() && str_of(was, "status") == "active";
    let action = change
        .as_ref()
        .and_then(|c| Action::parse(str_of(&c.values, "action")));

    let mut set = Map::new();
    match &now {
        Some((role, portals)) => {
            set.insert("status".into(), json!("active"));
            set.insert("heldRole".into(), json!(role));
            set.insert("heldPortals".into(), json!(portals));
        }
        None => {
            let kept = if action == Some(Action::Suspend) {
                "suspended"
            } else {
                "left"
            };
            set.insert("status".into(), json!(kept));
        }
    }
    if let Some(c) = &change {
        if now.is_none() && before_role.is_empty() {
            // Nothing was known about them yet: what they had is in the change.
            set.insert("heldRole".into(), json!(str_of(&c.values, "oldRole")));
            set.insert("heldPortals".into(), json!(c.values.get("oldPortals")));
        }
        if action == Some(Action::Invite) {
            for key in ["name", "roles"] {
                if let Some(v) = c.values.get(key).filter(|v| !v.is_null()) {
                    set.insert(key.into(), v.clone());
                }
            }
            set.insert("joinedOn".into(), json!(today()));
        }
    }
    let by = change.as_ref().map_or_else(
        || address(&ev.actor),
        |c| str_of(&c.values, "requestedBy").to_owned(),
    );
    let same = |k: &str| was.get(k).unwrap_or(&Value::Null) == set.get(k).unwrap_or(&Value::Null);
    let portals_same = strings(set.get("heldPortals")) == before_portals;
    let told_before = profile.is_some()
        && same("status")
        && (now.is_none() || (same("heldRole") && portals_same));
    if told_before && change.is_none() {
        return Ok(());
    }
    put_profile(
        records,
        org,
        email,
        profile.as_ref(),
        set,
        None,
        &Actor::person(&ev.actor),
    )
    .await?;
    let reason = match &change {
        Some(c) => {
            finish(records, org, c, "done", "", &ev.actor).await?;
            str_of(&c.values, "reason").to_owned()
        }
        None if before_role.is_empty() => "The access DashApp has on record.".to_owned(),
        None => "Changed by the DashApp team.".to_owned(),
    };
    let before = was_active.then_some((before_role.as_str(), before_portals.as_slice()));
    let after = now.as_ref().map(|(r, p)| (r.as_str(), p.as_slice()));
    let fallback = if now.is_some() { "access" } else { "remove" };
    let line = Line {
        email,
        action: action.map_or(fallback, Action::key),
        step: "done",
        changes: access_moves(before, after),
        reason: &reason,
        by: &by,
    };
    note(records, org, line, Some(format!("superadmin:{}", ev.id))).await
}

/// Writes `to` wherever an open record of `module` names `from` in one of `fields`.
async fn rename(
    records: &Records,
    org: &str,
    (module, fields): (&str, &[&str]),
    open: &Map<String, Value>,
    (from, to): (&str, &str),
    by: &str,
) -> ApiResult<()> {
    for record in records.all(org, module, open).await? {
        let set: Map<String, Value> = fields
            .iter()
            .filter(|f| str_of(&record.values, f).eq_ignore_ascii_case(from))
            .map(|f| ((*f).to_owned(), json!(to)))
            .collect();
        if !set.is_empty() {
            save(records, org, module, &record, set, record.version, by).await?;
        }
    }
    Ok(())
}

/// Someone signs in with another email now. The super-admin tells the new membership first, then this, then that the
/// old one is gone. What waits goes with them, so nobody gets out of a suspension or approves their own request with a
/// new address; so do their details, custom roles, badges, reports and days. The old line keeps no contact details.
async fn on_moved(
    records: &Records,
    org: &str,
    from: &str,
    to: &str,
    ev: &Envelope,
) -> ApiResult<()> {
    if org.is_empty() || from == to || !is_email(from) || !is_email(to) {
        return Ok(());
    }
    let only = |field: &str, value: &str| Map::from_iter([(field.to_owned(), json!(value))]);
    for (module, fields, open) in [
        (
            CHANGES,
            &["email", "requestedBy"][..],
            only("status", "waiting"),
        ),
        (
            "approvals",
            &["requestedBy", "subjectEmail"][..],
            only("status", "pending"),
        ),
        (
            "approvals",
            &["requestedBy", "subjectEmail", "reviewedBy"][..],
            only("accessStatus", crate::access_requests::PLANNED),
        ),
        ("badge-awards", &["email"][..], only("email", from)),
        (PROFILES, &["manager"][..], only("manager", from)),
    ] {
        rename(records, org, (module, fields), &open, (from, to), &ev.actor).await?;
    }
    crate::activity::rename(records, org, from, to).await?;
    crate::health::rename(records, org, from, to).await?;
    crate::payments::rename(records, org, from, to).await?;
    crate::identity::rename(records, org, from, to).await?;
    let Some(old) = profile_of(records, org, from)
        .await?
        .filter(|p| str_of(&p.values, "status") == "active")
    else {
        return Ok(()); // nothing known, or told before
    };
    let new = profile_of(records, org, to).await?;
    let empty = |v: Option<&Value>| match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        Some(_) => false,
    };
    let moving = || OWN_FIELDS.iter().chain(&WORK_FIELDS).chain(&["roles"]);
    let set: Map<String, Value> = moving()
        .filter(|k| empty(new.as_ref().and_then(|n| n.values.get(**k))))
        .filter_map(|k| old.values.get(*k).map(|v| ((*k).to_owned(), v.clone())))
        .collect();
    let actor = Actor::person(&ev.actor);
    put_profile(records, org, to, new.as_ref(), set, None, &actor).await?;
    let mut left: Map<String, Value> = moving()
        .filter(|k| **k != "name")
        .map(|k| ((*k).to_owned(), Value::Null))
        .collect();
    left.insert("status".into(), json!("left"));
    save(records, org, PROFILES, &old, left, old.version, &ev.actor).await?;
    for (email, step) in [(to, "to"), (from, "from")] {
        let line = Line {
            email,
            action: "profile",
            step: "saved",
            changes: moved("email", json!(from), json!(to)).into_iter().collect(),
            reason: "They sign in with another address now.",
            by: &ev.actor,
        };
        note(
            records,
            org,
            line,
            Some(format!("superadmin:{}:{step}", ev.id)),
        )
        .await?;
    }
    Ok(())
}

async fn on_refused(
    records: &Records,
    org: &str,
    id: &str,
    response: &str,
    ev: &Envelope,
) -> ApiResult<()> {
    let Some(change) = records
        .get(org, CHANGES, id)
        .await?
        .filter(|c| str_of(&c.values, "status") == "waiting")
    else {
        return Ok(());
    };
    let response = if response.is_empty() {
        "The DashApp team refused this change."
    } else {
        response
    };
    finish(records, org, &change, "refused", response, &ev.actor).await?;
    let line = Line {
        email: str_of(&change.values, "email"),
        action: str_of(&change.values, "action"),
        step: "refused",
        changes: vec![],
        reason: response,
        by: &ev.actor,
    };
    note(records, org, line, Some(format!("superadmin:{}", ev.id))).await
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn finds_what_is_missing_or_wrong() {
        let phones = HashMap::from([("9876543210".to_owned(), 2)]);
        let portals = ["crm".to_owned()];
        assert_eq!(
            issues("", "", "member", &[], &phones),
            ["no-name", "no-phone", "no-portal"]
        );
        assert_eq!(
            issues("Asha", "+91 98765 43210", "member", &portals, &phones),
            ["same-phone"]
        );
        assert_eq!(
            issues("Asha", "1234567", "owner", &[], &phones),
            ["bad-phone"]
        );
        assert!(issues("Asha", "+91 90000 00000", "admin", &[], &phones).is_empty());
        assert_eq!(phone_key("+91 98765-43210"), phone_key("098765 43210"));
    }

    #[test]
    fn counts_whole_years() {
        assert_eq!(age("2008-12-19", "2026-12-19"), Some(18));
        assert_eq!(age("2008-12-20", "2026-12-19"), Some(17));
        assert_eq!(age("", "2026-12-19"), None);
    }

    #[test]
    fn reads_stored_instants() {
        let iso = "2026-12-19T10:20:30Z";
        assert_eq!(
            instant(Some(&json!({ "$date": iso }))).as_deref(),
            Some(iso)
        );
        let ms = json!({ "$date": { "$numberLong": "1797675630000" } });
        assert_eq!(instant(Some(&ms)).as_deref(), Some(iso));
        assert_eq!(
            instant(Some(&json!({ "$date": 1_797_675_630_000_i64 }))).as_deref(),
            Some(iso)
        );
        assert_eq!(instant(Some(&json!("soon"))), None);
        assert_eq!(instant(None), None);
    }

    #[test]
    fn history_shows_plain_values() {
        assert_eq!(shown(Some(&json!(["a", "b"]))), json!("a, b"));
        assert_eq!(
            shown(Some(&json!({ "id": "f1", "name": "me.png" }))),
            json!("me.png")
        );
        assert_eq!(shown(Some(&json!(null))), Value::Null);
        assert_eq!(shown(Some(&json!("x"))), json!("x"));
        assert_eq!(address("mcp@admin"), OPERATOR);
        assert_eq!(address(" Me@Acme.com "), "me@acme.com");
    }
}
