//! The phones and tablets a customer is signed in on (`profile/devices`): they see them all and end the others.

use crate::kit::{Get, find, must, now_ms, stamp};
use crate::public::{Answer, WRITE, app, customer, end};
use crate::screens::{Page, day};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use dashapp_sdui::ui::{badge, button, card, column, text};
use dashapp_sdui::{Action, Screen, tone};
use portal_engine::customer::{HEADER, fingerprint};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde_json::json;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/public/customers/{org}/me/devices/{id}/end", post(one))
        .route(
            "/public/customers/{org}/me/devices/end-others",
            post(others),
        )
}

/// The fingerprint of the key this request came with.
pub fn this(h: &HeaderMap) -> String {
    let key = h.get(HEADER).and_then(|v| v.to_str().ok());
    fingerprint(key.unwrap_or_default())
}

/// Where they are signed in now, the newest first.
async fn open(records: &Records, org: &str, id: &str) -> ApiResult<Vec<RecordView>> {
    let mine = json!({ "customer": id, "status": "active" });
    let mut all = find(records, org, "sign-ins", mine).await?;
    let now = stamp(now_ms());
    all.retain(|s| s.s("until") > now.as_str());
    all.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(all)
}

async fn one(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    let s = must(&st.records, &org, "sign-ins", &id).await?;
    if s.s("customer") != c.id {
        return Err(ApiError::not_found("This device is not signed in."));
    }
    end(&st.records, &org, &id, &app()).await?;
    Ok(Json(json!({ "ended": 1 })))
}

async fn others(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    let mut all = open(&st.records, &org, &c.id).await?;
    all.retain(|s| s.s("keyHash") != this(&h));
    for s in &all {
        end(&st.records, &org, &s.id, &app()).await?;
    }
    Ok(Json(json!({ "ended": all.len() })))
}

pub async fn screen(p: &Page<'_>, h: &HeaderMap) -> ApiResult<Screen> {
    let all = open(p.records, p.org, &p.who.id).await?;
    let stop = |path: &str, title: &str| {
        let then = vec![Action::toast("Signed out", tone::SUCCESS), Action::Reload];
        let send = Action::send("POST", p.at(path), json!({}), "devices", then);
        let text = "A code is needed to sign in there again.";
        vec![Action::confirm(title, text, "Sign out", vec![send])]
    };
    let mut parts = vec![text("Your account is open on these devices.", "body")];
    for s in &all {
        let name = [s.s("device"), s.s("app"), "A device"];
        let name = name.into_iter().find(|n| !n.is_empty());
        let mut about = vec![format!("Since {}", day(&s.created_at))];
        if !s.s("app").is_empty() {
            about.insert(0, s.s("app").to_owned());
        }
        let last = if s.s("keyHash") == this(h) {
            badge("This device", tone::SUCCESS)
        } else {
            let path = format!("/devices/{}/end", s.id);
            button("Sign out", "text", stop(&path, "Sign this device out?"))
                .set("busy", "devices.busy")
        };
        parts.push(card(name, [text(about.join(" · "), "caption"), last]));
    }
    if all.len() > 1 {
        let ask = stop("/devices/end-others", "Sign out everywhere else?");
        parts.push(button("Sign out the others", "danger", ask).set("busy", "devices.busy"));
    }
    Ok(Screen::new("customer-devices", "My devices", column(parts)).form("devices", &[]))
}
