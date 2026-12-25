//! MCP tools of Admin: what its pages do, through the same functions, so the same rules hold. The caller has the say
//! of their own role in the organization ([`Caller::of_tool`]); every write keeps its reason, and what is hard to
//! undo, or opens a door to someone, also needs `confirm: true`.

use crate::Admin;
use crate::access_requests;
use crate::activity;
use crate::awards;
use crate::email_reports::{self, LogQuery};
use crate::health::{self, Points};
use crate::live::{self, Look};
use crate::locations::{self, Place, Zone};
use crate::onboarding::{self, Act, Settings, Which};
use crate::partners::{self, Contact};
use crate::payments;
use crate::people::{self, Ask, Caller, ProfileInput};
use crate::place;
use crate::plan_letters::{self, Tell};
use crate::plans;
use crate::rbac;
use crate::roles;
use crate::routes::{self, str_of};
use crate::waitlist::{self, Launch};
use portal_engine::error::ApiResult;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;

macro_rules! args {
    ($name:ident { $($(#[$field_doc:meta])* $field:ident: $kind:ty,)* }) => {
        #[derive(Deserialize, schemars::JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct $name { $($(#[$field_doc])* $field: $kind,)* }
    };
}

args!(NoArgs {});
args!(ListArgs {
    /// Words in the name, email, job title or phone.
    #[serde(default)]
    q: String,
    /// active, invited, suspended or left; left out, everyone.
    #[serde(default)]
    status: String,
    /// true: only people with missing, wrong or repeated details.
    #[serde(default)]
    with_issues: bool,
});
args!(PersonArgs {
    /// The person's email.
    email: String,
});
args!(AccessArgs {
    /// invite (someone new), access (another role or other portals), suspend (locked out, can be restored), restore,
    /// or remove.
    action: String,
    /// The person's email.
    email: String,
    /// For invite and access: owner, admin or member. Only an owner makes or changes an owner.
    #[serde(default)]
    role: String,
    /// For the role member: the ids of every portal they may open (ids like crm, hr, finance).
    #[serde(default)]
    portals: Vec<String>,
    /// For invite: the person's name.
    #[serde(default)]
    name: String,
    /// For invite: keys of custom roles they get when they join.
    #[serde(default)]
    roles: Vec<String>,
});
args!(JoinArgs {
    /// The request's id.
    id: String,
    /// true approves it, false declines it.
    approve: bool,
    /// What the person reads. Needed to decline.
    #[serde(default)]
    text: String,
    /// For an application: the id of a partner there is already, to add the person to; left out, a new partner.
    #[serde(default)]
    partner: String,
});
args!(ActArgs {
    /// The request's id.
    id: String,
    /// take (look after it yourself), check, note (only the team reads it), ask, reply or close.
    action: String,
    /// The note, question or answer.
    #[serde(default)]
    text: String,
    /// For check: the key of the check, and whether it is done.
    #[serde(default)]
    key: String,
    #[serde(default)]
    done: bool,
});
args!(IdArgs {
    /// The record's id.
    id: String,
});
args!(ProfileArgs {
    /// The person's email.
    email: String,
    /// Only what changes: name, phone, whatsapp, dateOfBirth, city, address, bio, jobTitle, department and location
    /// (record ids), manager (an email), joinedOn.
    values: Map<String, Value>,
});
args!(MemberRolesArgs {
    /// The person's email.
    email: String,
    /// The keys of every custom role they hold from now on; an empty list takes all away.
    roles: Vec<String>,
});
args!(MemberPlacesArgs {
    /// The admin's email.
    email: String,
    /// The ids of the records of the Locations module they are limited to from now on; an empty list lifts the limit.
    places: Vec<String>,
});
args!(RoleArgs {
    /// The role to change; left out, a new one is made.
    #[serde(default)]
    id: Option<String>,
    /// For a new role: the id of the role whose permissions it starts with.
    #[serde(default)]
    copy: Option<String>,
    /// name, key (new roles only), description, status (active or archived).
    values: Map<String, Value>,
});
args!(PermissionArgs {
    /// The role's id.
    id: String,
    /// Portal id to level (view, edit or manage), for every portal the role opens; the others are closed to it.
    permissions: Map<String, Value>,
});
args!(DecideArgs {
    /// The request's id.
    id: String,
    /// approve or deny. Approving a request for portals also asks for that access.
    decision: String,
});
args!(RequestArgs {
    /// title (required), type (a value of the approval types list), summary, details ("Label: value" lines), dueDate,
    /// subjectName, subjectEmail, sourcePortal (a portal id).
    values: Map<String, Value>,
});
args!(RequestsArgs {
    /// pending, approved, denied or withdrawn; left out, all.
    #[serde(default)]
    status: String,
});
args!(LockArgs {
    /// The category's id.
    id: String,
    /// true locks it, false unlocks it.
    locked: bool,
});
args!(ZonesArgs {
    /// The location's id.
    id: String,
    /// Every zone the location serves from now on, each with its PIN codes.
    zones: Vec<Zone>,
});
args!(PartnerArgs {
    /// The partner's id.
    id: String,
    /// Everyone who works for the partner from now on: name, email, phone and role (what they do there).
    people: Vec<Contact>,
});
args!(PlaceArgs {
    /// The city.
    city: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    country: String,
});
args!(PinArgs {
    /// The PIN (postal) code.
    pin: String,
});
args!(JoiningArgs {
    /// From 7 to 365; 30 when left out.
    days: Option<i64>,
    /// The time zone that says when today is, like Europe/London; UTC when left out.
    tz: Option<String>,
});

args!(StatsArgs {
    /// How many days up to today: 7 to 365, 30 when left out.
    #[serde(default)]
    days: Option<i64>,
});
args!(LiveArgs {
    /// Only people whose profile names this city; left out, everyone.
    #[serde(default)]
    city: String,
    /// An earlier day (YYYY-MM-DD), at most 399 days ago; left out, now.
    #[serde(default)]
    date: String,
    /// The time zone of the clock and the days, such as Asia/Kolkata; UTC when left out.
    #[serde(default)]
    timezone: String,
});
args!(LogArgs {
    /// Part of the address, or of who checked it.
    #[serde(default)]
    q: String,
    /// valid, risky or invalid.
    #[serde(default)]
    verdict: String,
    /// single or bulk.
    #[serde(default)]
    mode: String,
    /// The id of the portal that asked.
    #[serde(default)]
    portal: String,
    /// The first day, like 2026-12-31.
    #[serde(default)]
    from: String,
    /// The last day.
    #[serde(default)]
    to: String,
    /// The page, from 1; 25 checks each.
    #[serde(default)]
    page: usize,
});
args!(WhoseArgs {
    /// The person's email; left out, the caller's own.
    #[serde(default)]
    email: String,
});
args!(GiveArgs {
    /// The badge's id.
    badge: String,
    /// The email of the member who gets it.
    email: String,
});
args!(PointsArgs {
    /// The person's email.
    email: String,
    /// 1 to 100 gives points, -1 to -100 takes them.
    points: i64,
    /// To correct points given before: their id, from get_member_health.
    #[serde(default)]
    id: Option<String>,
});
args!(EntryArgs {
    /// The person's email.
    email: String,
    /// The id of the points, from get_member_health.
    id: String,
});
args!(ValuesArgs {
    /// Only the values that change; list_records on the module shows the fields.
    values: Map<String, Value>,
});
args!(CategoryArgs {
    /// The category to change; left out, a new one is made.
    #[serde(default)]
    id: Option<String>,
    /// name, description, icon, iconDark, sortOrder, active; for a new one also level (super, category or sub) and parent.
    values: Map<String, Value>,
});

fn why(call: &ToolCall) -> &str {
    call.reason.as_deref().unwrap_or_default()
}

/// A request without what people read only in the portal.
fn for_tool(mut one: Value) -> Value {
    if let Some(all) = one.as_object_mut() {
        all.retain(|k, _| !["phone", "files", "filesAt"].contains(&k.as_str()));
        all.insert("hidden".into(), json!(["phone", "files"]));
    }
    one
}

fn record(view: &RecordView) -> Value {
    json!({ "id": view.id, "version": view.version, "values": view.values })
}

async fn list(call: ToolCall, a: ListArgs) -> ApiResult<Value> {
    let who = Caller::of_tool(&call).await?;
    let mut out = people::list(&call.state.records, &call.org, &who).await?;
    let q = a.q.trim().to_lowercase();
    if let Some(items) = out["items"].as_array_mut() {
        items.retain(|p| {
            let has = |k: &str| {
                p[k].as_str()
                    .is_some_and(|s| s.to_lowercase().contains(q.as_str()))
            };
            (q.is_empty() || ["name", "email", "jobTitle", "phone"].into_iter().any(has))
                && (a.status.is_empty() || p["status"] == a.status.as_str())
                && (!a.with_issues || p["issues"].as_array().is_some_and(|i| !i.is_empty()))
        });
    }
    Ok(out)
}

/// One person, without what the profile marks private.
async fn get(call: ToolCall, a: PersonArgs) -> ApiResult<Value> {
    let who = Caller::of_tool(&call).await?;
    let records = &call.state.records;
    let mut out = people::detail(records, &call.org, &who, &a.email).await?;
    let shared = out["profile"]["values"]
        .as_object()
        .map(|v| records.shareable(people::PROFILES, v));
    if let Some(values) = shared {
        out["profile"]["values"] = Value::Object(values);
    }
    Ok(out)
}

async fn change_access(call: ToolCall, a: AccessArgs) -> ApiResult<Value> {
    let who = Caller::of_tool(&call).await?;
    let input = Ask {
        action: a.action,
        email: a.email,
        name: a.name,
        role: a.role,
        portals: a.portals,
        roles: a.roles,
        reason: why(&call).to_owned(),
    };
    let asked = people::ask(&call.state.records, &call.org, &who, &input, None).await?;
    let mut out = record(&asked);
    out["note"] = json!("Asked. It takes effect once DashApp applied it; get_member shows when.");
    Ok(out)
}

async fn save_profile(call: ToolCall, a: ProfileArgs) -> ApiResult<Value> {
    let who = Caller::of_tool(&call).await?;
    who.must_manage()?;
    let input = ProfileInput {
        values: a.values,
        version: None,
        reason: why(&call).to_owned(),
    };
    let records = &call.state.records;
    let saved = people::save_profile(records, &call.org, &who, &a.email, input).await?;
    Ok(json!({ "email": a.email, "values": records.shareable(people::PROFILES, &saved.values) }))
}

async fn list_roles(call: ToolCall, _: NoArgs) -> ApiResult<Value> {
    let roles = call
        .state
        .records
        .all(&call.org, "roles", &Map::new())
        .await?;
    let items: Vec<Value> = roles
        .iter()
        .map(|r| {
            json!({ "id": r.id, "name": r.values.get("name"), "key": r.values.get("key"),
                "status": r.values.get("status"), "description": r.values.get("description"),
                "permissions": rbac::parse(r.values.get("permissions")) })
        })
        .collect();
    Ok(json!({ "items": items }))
}

async fn save_role(call: ToolCall, a: RoleArgs) -> ApiResult<Value> {
    let who = Caller::of_tool(&call).await?;
    who.must_manage()?;
    let (records, reason) = (&call.state.records, Some(why(&call)));
    let saved = match &a.id {
        Some(id) => roles::edit(records, &call.org, &who, id, &a.values, None, reason).await?,
        None => {
            let copy = a.copy.as_deref();
            roles::add(records, &call.org, &who, &a.values, copy, reason).await?
        }
    };
    Ok(record(&saved))
}

async fn decide(call: ToolCall, a: DecideArgs) -> ApiResult<Value> {
    let who = Caller::of_tool(&call).await?;
    let records = &call.state.records;
    let notes = Some(why(&call));
    let decided = routes::settle(records, &call.org, &who, &a.id, &a.decision, notes, None).await?;
    Ok(record(&decided))
}

/// Requests with their figures short: a plain member's own, everyone's for owners and admins.
async fn requests(call: ToolCall, a: RequestsArgs) -> ApiResult<Value> {
    let who = Caller::of_tool(&call).await?;
    let mut matching = Map::new();
    if !a.status.is_empty() {
        matching.insert("status".into(), json!(a.status));
    }
    if !who.rank.manages() {
        matching.insert("requestedBy".into(), json!(people::address(&who.email)));
    }
    let mut rows = call
        .state
        .records
        .all(&call.org, "approvals", &matching)
        .await?;
    rows.reverse();
    rows.truncate(100);
    Ok(json!({ "items": rows.iter().map(record).collect::<Vec<_>>() }))
}

async fn get_settings(call: ToolCall, _: NoArgs) -> ApiResult<Value> {
    let records = &call.state.records;
    let mut out = json!({});
    for (name, module) in [("branding", "branding"), ("app", "app-settings")] {
        let r = routes::settings_record(records, &call.org, module, "key", "default").await?;
        out[name] = json!(r.map(|r| r.values));
    }
    Ok(out)
}

async fn save_category(call: ToolCall, a: CategoryArgs) -> ApiResult<Value> {
    let who = Caller::of_tool(&call).await?;
    who.must_manage()?;
    let (records, by) = (&call.state.records, who.email.as_str());
    let saved = match &a.id {
        Some(id) => routes::edit_category(records, &call.org, by, id, a.values, None).await?,
        None => routes::add_category(records, &call.org, by, a.values).await?,
    };
    Ok(record(&saved))
}

pub fn tools(ext: &Arc<Admin>) -> Vec<McpTool> {
    let verifier = ext.clone();
    vec![
        McpTool::read(
            "list_members",
            "The organization's people with role, portals, status, contact details and what is missing or repeated in them.",
            list,
        ),
        McpTool::read(
            "get_member",
            "One person: profile, role, portals, custom roles and what those open, and changes of access asked for them.",
            get,
        ),
        McpTool::read(
            "get_member_history",
            "Every change of one person's details, roles and access: old and new values, who and why.",
            |call: ToolCall, a: PersonArgs| async move {
                let who = Caller::of_tool(&call).await?;
                people::history(&call.state.records, &call.org, &who, &a.email).await
            },
        ),
        McpTool::write(
            "change_member_access",
            "Ask to invite someone, change a member's role or portals, suspend, restore or remove them. Nobody changes \
             their own access, only an owner changes or makes an owner, and the last owner stays. DashApp applies it.",
            change_access,
        )
        .confirmed(),
        McpTool::write(
            "cancel_member_change",
            "Take back a change of access that still waits (its id is in get_member under waiting).",
            |call: ToolCall, a: IdArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let records = &call.state.records;
                let done = people::cancel(records, &call.org, &who, &a.id, why(&call)).await?;
                Ok(record(&done))
            },
        ),
        McpTool::write(
            "save_member_profile",
            "Change a person's contact and work details. Their history keeps the old and new values.",
            save_profile,
        ),
        McpTool::write(
            "set_member_roles",
            "Set the custom roles a member holds. Nobody changes their own.",
            |call: ToolCall, a: MemberRolesArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let records = &call.state.records;
                let saved =
                    people::save_roles(records, &call.org, &who, &a.email, &a.roles, why(&call))
                        .await?;
                Ok(json!({ "email": a.email, "roles": saved.values.get("roles") }))
            },
        ),
        McpTool::write(
            "set_member_places",
            "Limit an admin to some places of the organization (or lift the limit with an empty list). They then see and change only people, \
             waiting lists and documents of those places. Only an owner does it.",
            |call: ToolCall, a: MemberPlacesArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let records = &call.state.records;
                let saved = place::save_scope(records, &call.org, &who, &a.email, &a.places, why(&call)).await?;
                Ok(json!({ "email": a.email, "places": saved.values.get(place::FIELD) }))
            },
        ),
        McpTool::read(
            "list_roles",
            "The organization's custom roles and what each may do in every portal.",
            list_roles,
        ),
        McpTool::read(
            "get_role_history",
            "Who holds a custom role, and every change of it: what each portal's level was and became, who and why.",
            |call: ToolCall, a: IdArgs| async move {
                let who = Caller::of_tool(&call).await?;
                roles::about(&call.state.records, &call.org, &who, &a.id).await
            },
        ),
        McpTool::write(
            "save_role",
            "Make a custom role or change its name, description or status. set_role_permissions says what it opens.",
            save_role,
        ),
        McpTool::write(
            "set_role_permissions",
            "Set what a custom role may do in every portal. It replaces the role's whole list. An admin cannot give more to \
             a role they hold themselves.",
            |call: ToolCall, a: PermissionArgs| async move {
                let who = Caller::of_tool(&call).await?;
                who.must_manage()?;
                let records = &call.state.records;
                let (levels, reason) = (&a.permissions, Some(why(&call)));
                let saved =
                    roles::set_permissions(records, &call.org, &who, &a.id, levels, None, reason)
                        .await?;
                Ok(json!({ "id": saved.id, "permissions": rbac::parse(saved.values.get("permissions")) }))
            },
        ),
        McpTool::write(
            "delete_role",
            "Delete a custom role. System roles stay.",
            |call: ToolCall, a: IdArgs| async move {
                let who = Caller::of_tool(&call).await?;
                who.must_manage()?;
                let records = &call.state.records;
                roles::remove(records, &call.org, &who, &a.id, None, Some(why(&call))).await?;
                Ok(json!({ "deleted": a.id }))
            },
        )
        .confirmed(),
        McpTool::read(
            "list_approvals",
            "The newest 100 approval requests. A plain member sees the ones they made.",
            requests,
        )
        .for_members(),
        McpTool::write(
            "raise_approval",
            "Ask the owners and admins to approve something. For access to portals use the Members page instead.",
            |call: ToolCall, a: RequestArgs| async move {
                let who = Caller::of_tool(&call).await?;
                routes::raise(&call.state.records, &call.org, &who.email, &a.values)
                    .await
                    .map(|r| record(&r))
            },
        )
        .for_members(),
        McpTool::write(
            "withdraw_approval",
            "Take back a request that still waits. Only the person who made it can.",
            |call: ToolCall, a: IdArgs| async move {
                let who = Caller::of_tool(&call).await?;
                routes::take_back(&call.state.records, &call.org, &who, &a.id, None)
                    .await
                    .map(|r| record(&r))
            },
        )
        .for_members(),
        McpTool::write(
            "decide_approval",
            "Approve or deny a pending request; the reason is kept as the review notes. Nobody approves their own. \
             A request with an accessAction (invite, access, suspend, restore, remove) changes that person's access on \
             its dueDate, or at once without one: only an owner or admin of the organization approves it.",
            decide,
        )
        .confirmed(),
        McpTool::write(
            "cancel_approved_access",
            "Take back a change of access that was approved for a later day and is still planned (accessStatus).",
            |call: ToolCall, a: IdArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let records = &call.state.records;
                access_requests::cancel(records, &call.org, &who, &a.id, why(&call))
                    .await
                    .map(|r| record(&r))
            },
        )
        .confirmed(),
        McpTool::read(
            "get_organization_settings",
            "The organization's branding and app settings (formats, time zone, currency, minimum age).",
            get_settings,
        ),
        McpTool::write(
            "save_branding",
            "Change the organization's brand: appName, tagline, colours (primaryColor, accentColor and their Dark twins), \
             tokens (the other colours by theme, as {\"light\": {\"surface\": \"#ffffff\"}, \"dark\": {}}, with the keys \
             background, surface, text, mutedText, border, success, warning, danger and info; it replaces both themes), \
             font, support contacts and legal links. The answer warns about colours that are hard to read.",
            |call: ToolCall, a: ValuesArgs| async move {
                let who = Caller::of_tool(&call).await?;
                who.must_manage()?;
                let records = &call.state.records;
                let saved =
                    routes::save_branding(records, &call.org, &who.email, a.values, None).await?;
                let mut out = record(&saved);
                out["warnings"] = json!(routes::brand_warnings(&saved.values));
                Ok(out)
            },
        ),
        McpTool::write(
            "save_app_settings",
            "Change dateFormat, timeFormat, timeZone, currency, weekStart, minSignupAge, header features and the targets of \
             the members dashboard (targetMembers, targetActive in percent).",
            |call: ToolCall, a: ValuesArgs| async move {
                let who = Caller::of_tool(&call).await?;
                who.must_manage()?;
                let records = &call.state.records;
                routes::save_app(records, &call.org, &who.email, a.values, None)
                    .await
                    .map(|r| record(&r))
            },
        ),
        McpTool::write(
            "save_category",
            "Make or change a category of the three-level catalogue.",
            save_category,
        ),
        McpTool::write(
            "delete_category",
            "Delete a category and everything under it.",
            |call: ToolCall, a: IdArgs| async move {
                let who = Caller::of_tool(&call).await?;
                who.must_manage()?;
                let records = &call.state.records;
                let n = routes::remove_category(records, &call.org, &who.email, &a.id, None).await?;
                Ok(json!({ "deleted": n }))
            },
        )
        .confirmed(),
        McpTool::write(
            "lock_category",
            "Lock a category so nobody renames, hides or deletes it, or unlock it. Only an owner may.",
            |call: ToolCall, a: LockArgs| async move {
                let who = Caller::of_tool(&call).await?;
                routes::set_locked(&call.state.records, &call.org, &who, &a.id, a.locked, None)
                    .await
                    .map(|r| record(&r))
            },
        ),
        McpTool::read(
            "check_service_area",
            "Which places serve a PIN code, in which zone, and whether they are live yet.",
            |call: ToolCall, a: PinArgs| async move {
                locations::covering(&call.state.records, &call.org, &a.pin, false).await
            },
        )
        .for_members(),
        McpTool::write(
            "set_location_zones",
            "Set the zones a location serves, with their PIN codes. It replaces the location's whole list.",
            |call: ToolCall, a: ZonesArgs| async move {
                let who = Caller::of_tool(&call).await?;
                locations::save_zones(&call.state.records, &call.org, &who, &a.id, &a.zones, None)
                    .await
                    .map(|r| record(&r))
            },
        ),
        McpTool::read(
            "suggest_location_zones",
            "Ask the organization's AI for a city's neighbourhoods and PIN codes. Nothing is saved: show them to the \
             user, then use set_location_zones.",
            |call: ToolCall, a: PlaceArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let place = Place {
                    city: a.city,
                    state: a.state,
                    country: a.country,
                };
                locations::suggest(&call.state.records, &call.org, &who, &place).await
            },
        ),
        McpTool::read(
            "get_location_waitlist",
            "How many people wait for each planned place, and for cities without one, and how many were told. Counts only, never who.",
            |call: ToolCall, _: NoArgs| async move {
                let who = Caller::of_tool(&call).await?;
                waitlist::counts(&call.state.records, &call.org, &who).await
            },
        ),
        McpTool::write(
            "send_launch_message",
            "Email everybody who still waits for a place or a city, once each. It cannot be taken back: show the user the \
             text and how many wait first.",
            |call: ToolCall, a: Launch| async move {
                let who = Caller::of_tool(&call).await?;
                waitlist::launch(&call.state.records, &call.org, &who, &a).await
            },
        )
        .confirmed(),
        McpTool::write(
            "set_partner_people",
            "Set the people who work for a partner company. It replaces the partner's whole list.",
            |call: ToolCall, a: PartnerArgs| async move {
                let who = Caller::of_tool(&call).await?;
                partners::save_people(&call.state.records, &call.org, &who, &a.id, &a.people, None)
                    .await
                    .map(|r| record(&r))
            },
        ),
        McpTool::read(
            "list_partner_requests",
            "What people outside asked: applications to become a partner, documents to check, other services and questions.",
            |call: ToolCall, a: Which| async move {
                let who = Caller::of_tool(&call).await?;
                onboarding::list(&call.state.records, &call.org, &who, &a).await
            },
        ),
        McpTool::read(
            "get_partner_request",
            "One request with its answers, conversation, checks, notes and history. Phone numbers and files are only shown in the portal.",
            |call: ToolCall, a: IdArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let one = onboarding::detail(&call.state.records, &call.org, &who, &a.id).await?;
                Ok(for_tool(one))
            },
        ),
        McpTool::write(
            "answer_partner_request",
            "Take a request, tick a check, note something for the team, ask the person, reply, or close a question. \
             The person gets an email about a question, reply or closing. To approve or decline use decide_partner_request.",
            |call: ToolCall, a: ActArgs| async move {
                let who = Caller::of_tool(&call).await?;
                if ["approve", "decline"].contains(&a.action.as_str()) {
                    return Err(routes::one("action", "Use decide_partner_request."));
                }
                let act = Act { action: a.action, text: a.text, key: a.key, done: a.done, ..Act::default() };
                let one = onboarding::act(&call.state.records, &call.org, &who, &a.id, &act).await?;
                Ok(for_tool(one))
            },
        ),
        McpTool::write(
            "decide_partner_request",
            "Approve or decline an application, a document or another service. The person gets an email. An approved \
             application makes a partner whose person may sign in.",
            |call: ToolCall, a: JoinArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let action = if a.approve { "approve" } else { "decline" };
                let act = Act { action: action.into(), text: a.text, partner: a.partner, ..Act::default() };
                let one = onboarding::act(&call.state.records, &call.org, &who, &a.id, &act).await?;
                Ok(for_tool(one))
            },
        )
        .confirmed(),
        McpTool::read(
            "get_partner_onboarding_figures",
            "How many applied over the last days, where they stand, how long a decision takes, what is \
             late and today's meetings.",
            |call: ToolCall, a: JoiningArgs| async move {
                let who = Caller::of_tool(&call).await?;
                onboarding::figures(&call.state.records, &call.org, &who, a.days.unwrap_or_default(), &a.tz.unwrap_or_default()).await
            },
        ),
        McpTool::read(
            "get_partner_settings",
            "What the organization calls its partners, the public form to apply, the documents and the checks.",
            |call: ToolCall, _: NoArgs| async move {
                let who = Caller::of_tool(&call).await?;
                onboarding::read_settings(&call.state.records, &call.org, &who).await
            },
        ),
        McpTool::write(
            "set_partner_settings",
            "Change them: read them first and send all of them back, with their version. Opening applications puts a \
             page online for anyone.",
            |call: ToolCall, a: Settings| async move {
                let who = Caller::of_tool(&call).await?;
                onboarding::save_settings(&call.state.records, &call.org, &who, a).await
            },
        )
        .confirmed(),
        McpTool::read(
            "get_member_stats",
            "Who joined, left and was active over the last days next to the period before, by day, with cities and targets.",
            |call: ToolCall, a: StatsArgs| async move {
                let who = Caller::of_tool(&call).await?;
                activity::stats(&call.state.records, &call.org, &who, a.days).await
            },
        ),
        McpTool::read(
            "get_live_figures",
            "The live board: how many people are on now, in which portals and cities, by hour and by day. For one city, \
             an earlier day, or both. Counts only, never who. Hours and portals are known for today and yesterday.",
            |call: ToolCall, a: LiveArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let at = Look { city: a.city, date: a.date, tz: a.timezone };
                live::look(&call.state.records, &call.org, &who, &at).await
            },
        ),
        McpTool::read(
            "get_member_activity",
            "The days of the last year a person used DashApp. A plain member sees only their own.",
            |call: ToolCall, a: WhoseArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let email = if a.email.trim().is_empty() {
                    who.email.clone()
                } else {
                    a.email
                };
                activity::year(&call.state.records, &call.org, &who, &email).await
            },
        )
        .for_members(),
        McpTool::read(
            "get_member_health",
            "The health score of a person (everyone starts at 100), with every time points were given or taken, why, and the appeals against it. A plain member sees only their own.",
            |call: ToolCall, a: WhoseArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let email = if a.email.trim().is_empty() { who.email.clone() } else { a.email };
                health::read(&call.state.records, &call.org, &who, &email).await
            },
        )
        .for_members(),
        McpTool::read(
            "get_member_payments",
            "What a person paid, as Finance told it: the totals paid and refunded, and their newest payments (up to 100). A plain member sees only their own.",
            |call: ToolCall, a: WhoseArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let email = if a.email.trim().is_empty() { who.email.clone() } else { a.email };
                let look = payments::Page { page: 1, page_size: 100 };
                payments::read(&call.state.records, &call.org, &who, &email, &look).await
            },
        )
        .for_members(),
        McpTool::write(
            "change_member_points",
            "Give points to a person or take them, or correct points given before (id). They see the reason. Nobody changes their own.",
            |call: ToolCall, a: PointsArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let (records, org) = (&call.state.records, &call.org);
                let input = Points { points: a.points, reason: why(&call).to_owned() };
                match a.id {
                    Some(id) => health::correct(records, org, &who, (&a.email, &id), &input).await,
                    None => health::give(records, org, &who, &a.email, &input).await,
                }
            },
        ),
        McpTool::write(
            "remove_member_points",
            "Take back points given to or taken from a person: they stay in the list and no longer count.",
            |call: ToolCall, a: EntryArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let which = (a.email.as_str(), a.id.as_str());
                health::remove(&call.state.records, &call.org, &who, which, why(&call)).await
            },
        )
        .confirmed(),
        McpTool::read(
            "get_plan_interest",
            "How many people wait to hear about each membership plan, became members or unsubscribed.",
            |call: ToolCall, _: NoArgs| async move {
                let who = Caller::of_tool(&call).await?;
                plans::interest(&call.state.records, &call.org, &who).await
            },
        ),
        McpTool::write(
            "tell_plan_subscribers",
            "Email everybody who waits to hear about a plan and was not told yet, once each. It cannot be taken back: show \
             the user the text and how many wait first (get_plan_interest says it as toTell).",
            |call: ToolCall, a: Tell| async move {
                let who = Caller::of_tool(&call).await?;
                plan_letters::tell(&call.state.records, &call.org, &who, &a).await
            },
        )
        .confirmed(),
        McpTool::read(
            "get_badge_progress",
            "Every badge with whether a person holds it and how far they are. A plain member sees only their own.",
            |call: ToolCall, a: WhoseArgs| async move {
                let who = Caller::of_tool(&call).await?;
                awards::progress(&call.state.records, &call.org, &who, &a.email).await
            },
        )
        .for_members(),
        McpTool::write(
            "give_badge",
            "Give a member a badge by hand. Nobody gives one to themselves.",
            |call: ToolCall, a: GiveArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let input = awards::Give {
                    badge: a.badge,
                    email: a.email,
                    reason: why(&call).to_owned(),
                };
                awards::give(&call.state.records, &call.org, &who, &input)
                    .await
                    .map(|r| record(&r))
            },
        ),
        McpTool::write(
            "revoke_badge",
            "Take a badge back from someone (the id of the badge given, from get_badge_progress under award).",
            |call: ToolCall, a: IdArgs| async move {
                let who = Caller::of_tool(&call).await?;
                awards::revoke(&call.state.records, &call.org, &who, &a.id, why(&call))
                    .await
                    .map(|r| record(&r))
            },
        )
        .confirmed(),
        McpTool::read(
            "get_email_check_stats",
            "How email checks went over the last days next to the period before: verdicts, addresses, portals, failing tests.",
            |call: ToolCall, a: StatsArgs| async move {
                email_reports::stats(&call.state.records, &call.org, a.days, None).await
            },
        ),
        McpTool::read(
            "list_email_checks",
            "The log of email checks, newest first, by address, verdict, mode, portal and days.",
            |call: ToolCall, a: LogArgs| async move {
                let query = LogQuery {
                    q: a.q,
                    verdict: a.verdict,
                    mode: a.mode,
                    portal: a.portal,
                    from: a.from,
                    to: a.to,
                    page: a.page,
                    page_size: 25,
                };
                email_reports::log(&call.state.records, &call.org, &query).await
            },
        ),
        McpTool::write(
            "check_email",
            "Check that an email address is well formed and takes mail. The result is kept in the log.",
            move |call: ToolCall, a: PersonArgs| {
                let ext = verifier.clone();
                async move {
                    let who = Caller::of_tool(&call).await?;
                    who.must_manage()?;
                    let records = &call.state.records;
                    let out =
                        routes::new_check(&ext, records, &call.org, &who.email, &a.email, None)
                            .await?;
                    Ok(json!({ "email": str_of(out["record"]["values"].as_object().unwrap_or(&Map::new()), "email"),
                        "verdict": out["record"]["values"]["verdict"], "checks": out["checks"] }))
                }
            },
        ),
    ]
}
