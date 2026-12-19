//! A website's Google tag: an organization writes the tag's id beside its website under Tracking setup, and the
//! tracker that is already on the site loads it, for visitors who may be tracked only.

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::Draft as Write;
use portal_engine::http::AppState;
use portal_engine::values::FieldErrors;
use serde_json::{Value, json};

use crate::intake;

/// `G-`, `GT-` or `AW-` and the letters and digits Google gave.
fn is_tag(id: &str) -> bool {
    let Some((kind, rest)) = id.split_once('-') else {
        return false;
    };
    matches!(kind, "G" | "GT" | "AW")
        && (4..=20).contains(&rest.len())
        && rest
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// Before a source is saved: the id as Google writes it, on a website only.
pub fn check_source(w: &mut Write) -> ApiResult<()> {
    let id = w.text("googleTag").trim().to_uppercase();
    let on = w.values.get("googleTagOn") == Some(&Value::Bool(true));
    let site = matches!(w.text("kind"), "website" | "web-app");
    let mut e = FieldErrors::new();
    if !id.is_empty() && !is_tag(&id) {
        let why = "Use the tag's id as Google shows it, like G-AB12CD34EF.";
        e.insert("googleTag".into(), why.into());
    } else if on && id.is_empty() {
        e.insert("googleTag".into(), "Write the tag's id first.".into());
    } else if on && !site {
        let why = "Only a website or web app can load a Google tag.";
        e.insert("googleTagOn".into(), why.into());
    }
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    if !id.is_empty() {
        w.values.insert("googleTag".into(), json!(id));
    }
    Ok(())
}

/// `GET /api/analytics/site`: what the tracker of the site with this key does beside tracking.
pub async fn site(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let from = intake::source_of(&state, &headers).await?;
    from.at_home()?;
    let tag = from
        .values
        .get("googleTag")
        .filter(|_| from.values.get("googleTagOn") == Some(&Value::Bool(true)))
        .filter(|_| from.values.get("status") != Some(&json!("paused")));
    Ok(Json(json!({ "googleTag": tag })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_google_tag() {
        for id in ["G-AB12CD34EF", "GT-XYZ12", "AW-123456789"] {
            assert!(is_tag(id), "{id}");
        }
        for id in [
            "",
            "G-",
            "UA-12345-1",
            "G-ab12cd",
            "G-AB12\"><script>",
            "GAB12CD",
        ] {
            assert!(!is_tag(id), "{id}");
        }
    }
}
