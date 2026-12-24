//! The "AI connection" page: the address of each portal for an AI app (MCP), which of them the signed-in person may
//! connect, and why another one is closed. Every portal knows the organization's rules (the MCP portal tells them), and
//! the same check stands at each portal's own `/mcp`: this page only explains it.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use portal_engine::catalog::catalog;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp_access::{self, OrgSettings, Who};
use portal_engine::tenancy::{self, OrgAccess};
use serde_json::{Value, json};

/// Why the portal `id` is closed for `member`: a word for the page, and a sentence. None: it is open.
fn closed(
    settings: &OrgSettings,
    id: &str,
    name: &str,
    org: &str,
    member: Option<&OrgAccess>,
) -> Option<(&'static str, String)> {
    let Some(member) = member else {
        let why = format!("AI apps work only for members of {org}. Ask an owner to add you.");
        return Some(("access", why));
    };
    // What is off for everybody is said first: asking for access would not help.
    let settled = settings.problem(id, member, false);
    let kind = if !settings.enabled {
        "off"
    } else if settings
        .portals
        .as_ref()
        .is_some_and(|all| !all.iter().any(|p| p == id))
    {
        "portal"
    } else {
        "role"
    };
    if let Some(why) = settled {
        return Some((kind, why));
    }
    if member.portals.iter().any(|p| p == id) {
        return None;
    }
    let why = format!("You have no access to {name}. Ask an owner or admin of {org} for it.");
    Some(("access", why))
}

/// `GET /api/o/:org/client/ai`
pub async fn page(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    let db = &state.records.db;
    let settings = mcp_access::settings(db, &org).await?;
    // Being a platform admin does not count for an AI app, so only a real membership does.
    let plain = mcp_access::plain_user(&state.auth, &user.email, &user.name);
    let here = &state.records.def.id;
    let member = tenancy::access(db, &plain, here, &org, &catalog().ids()).await?;
    let portals = catalog().apps.iter().map(|a| {
        let shut = closed(&settings, &a.id, &a.name, &access.name, member.as_ref());
        let (closed, why) = shut.unzip();
        json!({
            "id": a.id, "name": a.name, "summary": a.summary, "url": mcp_access::resource(&state.cfg, &a.id),
            "closed": closed, "why": why, "toolsOff": settings.blocks(&a.id).len(),
        })
    });
    let desk = mcp_access::issuer(&state.cfg);
    Ok(Json(json!({
        "portals": portals.collect::<Vec<_>>(), "readOnly": settings.read_only, "perHour": settings.per_hour,
        "everyone": settings.who == Who::Everyone, "guide": format!("{desk}/guide"), "desk": format!("{desk}/o/{org}"),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_portal_says_what_would_open_it() {
        let member = OrgAccess {
            slug: "acme".into(),
            name: "Acme".into(),
            logo: None,
            role: "member".into(),
            portals: vec!["client".into()],
        };
        let open = OrgSettings {
            who: Who::Everyone,
            ..OrgSettings::default()
        };
        let of = |s: &OrgSettings, id: &str, m: Option<&OrgAccess>| {
            closed(s, id, "Portal", "Acme", m).map(|(kind, _)| kind)
        };
        assert_eq!(of(&open, "client", Some(&member)), None);
        assert_eq!(of(&open, "crm", Some(&member)), Some("access"));
        assert_eq!(of(&open, "client", None), Some("access"));
        let admins = OrgSettings::default();
        assert_eq!(of(&admins, "client", Some(&member)), Some("role"));
        let some = OrgSettings {
            portals: Some(vec!["client".into()]),
            ..open.clone()
        };
        assert_eq!(of(&some, "crm", Some(&member)), Some("portal"));
        let off = OrgSettings {
            enabled: false,
            ..open
        };
        assert_eq!(of(&off, "client", Some(&member)), Some("off"));
    }
}
