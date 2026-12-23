//! Leads from property portals (99acres, Magicbricks, Housing.com and others) and the organization's own website:
//! `POST /public/realstate/{org}/leads` with the organization's key in `x-realstate-key`. A buyer already known by phone or
//! email gets a note instead of a second record; the listing the lead came from counts it.

use crate::kit::{Cx, Read, iso, now_ms, values};
use crate::settings::Settings;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Actor;
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::{Value, json};

pub const VIA: &str = "leads@realstate";
const PORTALS: [&str; 7] = [
    "99acres",
    "magicbricks",
    "housing",
    "nobroker",
    "square-yards",
    "website",
    "other",
];

pub fn router() -> Router<AppState> {
    Router::new().route("/public/realstate/{org}/leads", post(take))
}

/// One lead as a portal sends it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Lead {
    pub name: String,
    pub phone: String,
    pub email: String,
    /// 99acres, magicbricks, housing, nobroker, square-yards, website or other.
    pub portal: String,
    /// The listing's id on the portal.
    pub listing: String,
    pub message: String,
    pub budget_max: f64,
    pub configuration: String,
    pub location: String,
}

/// Digits of a phone number, keeping a leading `+`.
pub fn phone(text: &str) -> String {
    let t = text.trim();
    let digits: String = t.chars().filter(char::is_ascii_digit).collect();
    if t.starts_with('+') {
        format!("+{digits}")
    } else {
        digits
    }
}

fn check(l: &Lead) -> ApiResult<()> {
    let bad = |m: &str| Err(ApiError::bad_request(m));
    if l.name.trim().is_empty() || l.name.len() > 120 {
        return bad("Give the name of the person, at most 120 characters.");
    }
    let p = phone(&l.phone);
    if p.trim_start_matches('+').len() < 7 && !is_email(l.email.trim()) {
        return bad("Give a phone number or an email address.");
    }
    if !l.email.trim().is_empty() && !is_email(l.email.trim()) {
        return bad("The email address does not look right.");
    }
    if l.message.len() > 4000 || l.listing.len() > 200 || l.location.len() > 200 {
        return bad("The lead is too long.");
    }
    Ok(())
}

/// Takes a lead: notes it on the buyer already known, or makes a new buyer. Answers the buyer's id and whether it was new.
pub async fn take_lead(cx: &Cx<'_>, l: &Lead) -> ApiResult<Value> {
    check(l)?;
    let portal = if PORTALS.contains(&l.portal.as_str()) {
        l.portal.as_str()
    } else {
        "other"
    };
    let p = phone(&l.phone);
    let email = l.email.trim().to_lowercase();
    let mut any = Vec::new();
    if p.len() >= 7 {
        any.push(doc! { "values.phone": &p });
    }
    if !email.is_empty() {
        any.push(doc! { "values.email": &email });
    }
    let known = cx
        .find("buyers", doc! { "$or": any }, doc! { "createdAt": 1 })
        .await?;
    let when = iso(now_ms());
    let said = format!(
        "{when} lead from {portal}{}{}",
        if l.listing.is_empty() {
            String::new()
        } else {
            format!(" (listing {})", l.listing)
        },
        if l.message.trim().is_empty() {
            String::new()
        } else {
            format!(": {}", l.message.trim())
        }
    );
    let (id, fresh) = if let Some(b) = known.into_iter().next() {
        let notes = b.values.s("notes");
        let notes = if notes.is_empty() {
            said
        } else {
            format!("{notes}\n{said}")
        };
        let mut set = values(json!({ "notes": notes }));
        if b.values.s("stage") == "lost" {
            set.insert("stage".into(), json!("new"));
        }
        cx.save("buyers", &b, set).await?;
        (b.id, false)
    } else {
        let mut v = values(json!({
            "name": l.name.trim(),
            "stage": "new",
            "origin": if portal == "website" { "website" } else { "property-portal" },
            "notes": said,
        }));
        if p.len() >= 7 {
            v.insert("phone".into(), json!(p));
        }
        if !email.is_empty() {
            v.insert("email".into(), json!(email));
        }
        if l.budget_max > 0.0 {
            v.insert("budgetMax".into(), json!(l.budget_max));
        }
        if !l.location.trim().is_empty() {
            v.insert("locations".into(), json!([l.location.trim()]));
        }
        if !l.configuration.trim().is_empty() {
            let known = cx.r.choices(cx.org, "buyers", "configurations");
            if known
                .iter()
                .any(|(value, _)| value == l.configuration.trim())
            {
                v.insert("configurations".into(), json!([l.configuration.trim()]));
            }
        }
        (cx.create("buyers", v).await?.id, true)
    };
    if !l.listing.is_empty() {
        let found = cx
            .find(
                "listings",
                doc! { "values.externalId": &l.listing },
                doc! { "createdAt": 1 },
            )
            .await?;
        if let Some(listing) = found.into_iter().next() {
            let leads = listing.values.int("leads") + 1;
            cx.save("listings", &listing, values(json!({ "leads": leads })))
                .await?;
        }
    }
    Ok(json!({ "buyer": id, "new": fresh }))
}

async fn take(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(l): Json<Lead>,
) -> ApiResult<Json<Value>> {
    st.limiter.check(
        "realstate.leads",
        client_ip(&h).as_deref(),
        &org,
        Limit::per_minute(30, 600),
    )?;
    let cx = Cx {
        r: &st.records,
        org: &org,
        who: Actor::person(VIA),
        boss: true,
    };
    let key = h
        .get("x-realstate-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !Settings::load(&cx).await?.takes(key) {
        return Err(ApiError::new(
            axum::http::StatusCode::UNAUTHORIZED,
            "This key is not right.",
        ));
    }
    Ok(Json(take_lead(&cx, &l).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones_keep_digits() {
        assert_eq!(phone(" +91 98765-43210 "), "+919876543210");
        assert_eq!(phone("(022) 2345 6789"), "02223456789");
    }

    #[test]
    fn leads_need_a_way_to_reach() {
        let mut l = Lead {
            name: "Asha".into(),
            ..Lead::default()
        };
        assert!(check(&l).is_err());
        l.phone = "9876543210".into();
        assert!(check(&l).is_ok());
        l.email = "not mail".into();
        assert!(check(&l).is_err());
    }
}
