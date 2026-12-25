//! The language a customer reads: chosen in one of the apps, kept with the customer, and so the same on all their phones.
//! Empty while they chose none: then each phone's own language counts.

use crate::kit::{Get, invalid, patch, vals};
use crate::public::{Answer, LOOK, WRITE, app, customer};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use portal_engine::http::AppState;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::json;

/// The languages the apps speak, as the field `language` of a customer has them.
const SPOKEN: [&str; 2] = ["en", "hi"];

pub fn router() -> Router<AppState> {
    let at = "/public/customers/{org}/me/language";
    Router::new().route(at, get(read).put(choose))
}

fn said(c: &RecordView) -> Answer {
    Ok(Json(json!({ "language": c.s("language") })))
}

async fn read(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    said(&customer(&st, &h, &org, LOOK).await?)
}

#[derive(Deserialize)]
struct Choice {
    language: String,
}

async fn choose(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(new): Json<Choice>,
) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    let language = new.language.trim();
    if !language.is_empty() && !SPOKEN.contains(&language) {
        return Err(invalid("language", "Choose from the list."));
    }
    if c.s("language") == language {
        return said(&c);
    }
    let kept = vals(json!({ "language": (!language.is_empty()).then_some(language) }));
    said(&patch(&st.records, &org, "customers", &c.id, &kept, &app()).await?)
}

#[cfg(test)]
mod tests {
    use crate::tests::{World, ok};
    use axum::http::Method;
    use serde_json::json;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_language_chosen_on_one_phone_is_known_on_the_other() {
        let w = World::new().await;
        let enter = async |name: &str| {
            let v = w.sign_in("9876543210", name).await;
            v["session"].as_str().unwrap().to_owned()
        };
        let (one, other) = (enter("Ida").await, enter("").await);
        let at = "/me/language";
        let told = async |key: &str| ok(w.app(Method::GET, at, json!({}), key).await);
        let choose = async |language: &str| {
            let body = json!({ "language": language });
            w.app(Method::PUT, at, body, &one).await
        };
        assert_eq!(told(&other).await["language"], "");
        for language in ["hi", "hi", "en", ""] {
            assert_eq!(ok(choose(language).await)["language"], language);
            assert_eq!(told(&other).await["language"], language);
        }
        assert_eq!(choose("xx").await.0, 422);
        assert_eq!(w.app(Method::GET, at, json!({}), "x").await.0, 401);
        w.h.drop().await;
    }
}
