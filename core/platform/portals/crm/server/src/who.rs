//! Who is asking: the person's email and whether they manage the organization (an owner, an admin or the operator).

use axum::http::HeaderMap;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;

pub struct Who {
    pub email: String,
    pub manager: bool,
}

pub async fn who(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Who> {
    let (user, access) = state.org(headers, org).await?;
    let manager = user.admin || matches!(access.role.as_str(), "owner" | "admin");
    Ok(Who {
        email: user.email,
        manager,
    })
}

/// The person, or a refusal with `message` when they do not manage the organization.
pub async fn manager(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    message: &str,
) -> ApiResult<Who> {
    let w = who(state, headers, org).await?;
    if !w.manager {
        return Err(ApiError::forbidden(message));
    }
    Ok(w)
}
