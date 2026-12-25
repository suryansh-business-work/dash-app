//! The AI portal's look at pictures stored here (its "Upload checks"). It hears of a new picture from this portal's file
//! events, which carry no bytes, and reads it once at `/api/internal/o/{org}/files/{id}` with this portal's own
//! `FILES_TOKEN`, made from the `FILES_KEY` that only the AI portal holds. Nginx lets no such call in from outside.
//!
//! It gets pictures only, never one of a `private` field or of a module where people see just their own records: what
//! the AI says about a picture is read by others than its owner.
//!
//! Its verdict comes back as `ai.checks.updated`. A picture that waits for a person's decision, or was blocked, is held
//! back: only owners and admins of the organization still open it ([`crate::files::lookup`]).

use crate::ai::IMAGE_BYTES_MAX;
use crate::error::{ApiError, ApiResult};
use crate::events::Envelope;
use crate::file_events::{self, Place};
use crate::files;
use crate::http::AppState;
use crate::records::Records;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use mongodb::bson::doc;

const VERDICT: &str = "ai.checks.updated";
/// The key [`crate::config::Config::for_tests`] makes its token from.
#[cfg(any(test, feature = "testing"))]
pub const TEST_KEY: &str = "files-key-of-the-tests-0123456789";

/// The `source` of the check of a file: which portal holds it, and its id there.
pub fn source(portal: &str, file: &str) -> String {
    format!("{portal}.files:{file}")
}

/// The portal and the file of a check's `source`.
pub fn file_of(source: &str) -> Option<(&str, &str)> {
    source.split_once(".files:")
}

/// Is a picture with this verdict held back?
pub fn holds(action: &str) -> bool {
    matches!(action, "flagged" | "blocked")
}

pub(crate) fn bindings(records: &Records) -> Option<String> {
    (records.def.id != "ai").then(|| VERDICT.to_owned())
}

pub(crate) async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.kind != VERDICT || ev.source != "ai" {
        return Ok(());
    }
    let about = ev.data["source"].as_str().and_then(file_of);
    let Some((_, file)) = about.filter(|(p, _)| *p == records.def.id) else {
        return Ok(());
    };
    let change = if holds(ev.data["values"]["action"].as_str().unwrap_or_default()) {
        doc! { "$set": { "metadata.held": true } }
    } else {
        doc! { "$unset": { "metadata.held": "" } }
    };
    files::files_coll(&records.db)
        .update_one(doc! { "_id": file, "metadata.orgId": &ev.org_id }, change)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/internal/o/{org}/files/{id}", get(picture))
}

/// May what the AI says about a file at this place be read by others than its owner?
fn open(records: &Records, place: &Place) -> bool {
    let module = place.module.as_deref().and_then(|m| records.def.module(m));
    module.is_none_or(|m| m.owner.is_none()) && !file_events::hidden(records, place)
}

async fn picture(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let auth = headers.get(header::AUTHORIZATION);
    let auth = auth.and_then(|v| v.to_str().ok());
    let expected = s.cfg.files_token.as_deref();
    if !expected.is_some_and(|t| crate::token_matches(t, auth)) {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "This internal call is not allowed.",
        ));
    }
    // Uploaded a moment ago, it may hang on no record yet.
    let meant = file_events::meant_for(&s.records, &org, &id).await?;
    let now = file_events::place_of(&s.records, &org, &id).await?;
    if !open(&s.records, &meant) || !open(&s.records, &now) {
        return Err(ApiError::forbidden(
            "Only the person it belongs to sees this picture, so it is not checked.",
        ));
    }
    let missing = || ApiError::not_found("The picture is no longer there.");
    let one = std::slice::from_ref(&id);
    let found = files::any(&s.records.db, &org, one).await?.remove(&id);
    let meta = found.ok_or_else(missing)?;
    if !meta.mime.starts_with("image/") || meta.size > IMAGE_BYTES_MAX as u64 {
        let mb = IMAGE_BYTES_MAX / 1024 / 1024;
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Only PNG, JPEG and WebP pictures up to {mb} MB can be checked."),
        ));
    }
    let bytes = files::read(&s.records.db, &id).await?;
    Ok(([(header::CONTENT_TYPE, meta.mime)], bytes).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::internal::records_token;
    use crate::testing::{Harness, member_event, org_event, sso};
    use axum::body::Body;
    use axum::http::{Method, Request};
    use http_body_util::BodyExt;
    use serde_json::json;
    use tower::ServiceExt;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x20\0\0\0\x10\x08\x06";
    /// Shops with a logo and a private paper, and claims people see only their own of.
    const SHOPS: &str = r#"{
      "id": "crm", "name": "CRM", "description": "Sales.",
      "modules": [{
        "id": "shops", "name": "Shops", "singular": "Shop", "description": "Shops.", "titleField": "name",
        "defaultSort": { "field": "createdAt", "dir": "desc" },
        "fields": [
          { "key": "name", "label": "Name", "type": "text", "required": true, "list": true },
          { "key": "logo", "label": "Logo", "type": "file" },
          { "key": "paper", "label": "Paper", "type": "file", "private": true }
        ]
      }, {
        "id": "claims", "name": "Claims", "singular": "Claim", "description": "Claims.", "titleField": "name", "owner": "of",
        "defaultSort": { "field": "createdAt", "dir": "desc" },
        "fields": [
          { "key": "name", "label": "Name", "type": "text", "required": true, "list": true },
          { "key": "of", "label": "Of", "type": "email", "required": true },
          { "key": "bill", "label": "Bill", "type": "file" }
        ]
      }],
      "kpis": [{ "id": "n", "label": "Shops", "module": "shops", "kind": "count", "format": "number", "hint": "All", "featured": true }],
      "widgets": [],
      "sections": [{ "id": "overview", "label": "Overview", "kind": "overview" },
                   { "id": "shops", "label": "Shops", "kind": "module", "module": "shops" },
                   { "id": "claims", "label": "Claims", "kind": "module", "module": "claims" }]
    }"#;

    struct Shops {
        h: Harness,
        olga: String,
        max: String,
    }

    async fn shops() -> Shops {
        let h = Harness::new(SHOPS, true, true).await;
        for org in ["acme", "beta"] {
            h.send(org_event(org, 1, org)).await;
        }
        for (who, role) in [("olga@acme.com", "owner"), ("max@acme.com", "member")] {
            h.send(member_event("acme", who, role, &["crm"], 1)).await;
        }
        Shops {
            h,
            olga: sso("olga@acme.com", false),
            max: sso("max@acme.com", false),
        }
    }

    impl Shops {
        async fn stored(&self, place: &str, bytes: &[u8]) -> String {
            let path = format!("/api/o/acme/files{place}");
            let (s, f) = self.h.upload(&path, "a.png", bytes, Some(&self.olga)).await;
            assert_eq!(s, StatusCode::CREATED, "{f}");
            f["id"].as_str().unwrap().to_owned()
        }

        async fn asked(&self, token: &str, path: &str) -> (u16, Vec<u8>) {
            let req = Request::builder()
                .uri(format!("/api/internal/o/{path}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap();
            let app = crate::http::router(self.h.state.clone());
            let res = app.oneshot(req).await.unwrap();
            let status = res.status().as_u16();
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            (status, bytes.to_vec())
        }

        async fn opens(&self, who: &str, id: &str) -> u16 {
            let path = format!("/api/o/acme/files/{id}");
            let res = self
                .h
                .raw(Method::GET, &path, Body::empty(), None, Some(who))
                .await;
            res.status().as_u16()
        }

        async fn verdict(&self, org: &str, from: &str, source: &str, action: &str) {
            let data = json!({ "id": "c1", "source": source, "values": { "action": action } });
            let ev = Envelope::new(VERDICT, from, org, "olga@acme.com", 0, data);
            self.h.send(ev).await;
        }
    }

    #[tokio::test]
    async fn the_ai_portal_reads_open_pictures_only() {
        let w = shops().await;
        let token = records_token(TEST_KEY, "crm");
        let logo = w.stored("?module=shops&field=logo", PNG).await;
        let path = format!("acme/files/{logo}");
        assert_eq!(w.asked(&token, &path).await, (200, PNG.to_vec()));
        // Another portal's token, the one for records, another organization, and no such file.
        let records = records_token(crate::internal::TEST_TOKEN, "crm");
        for wrong in [records_token(TEST_KEY, "hr"), records] {
            assert_eq!(w.asked(&wrong, &path).await.0, 401);
        }
        assert_eq!(w.asked(&token, &format!("beta/files/{logo}")).await.0, 404);
        assert_eq!(w.asked(&token, "acme/files/nope").await.0, 404);
        // Private, or only its owner's: by what it was uploaded for, and by where it hangs now.
        for place in ["?module=shops&field=paper", "?module=claims&field=bill"] {
            let id = w.stored(place, PNG).await;
            let (s, _) = w.asked(&token, &format!("acme/files/{id}")).await;
            assert_eq!(s, 403, "{place}");
        }
        let bill = w.stored("", PNG).await;
        let claim =
            json!({ "values": { "name": "Taxi", "of": "max@acme.com", "bill": { "id": bill } } });
        let all = "/api/o/acme/m/claims";
        let (s, _) =
            w.h.call(Method::POST, all, Some(claim), Some(&w.olga))
                .await;
        assert_eq!(s, StatusCode::CREATED);
        assert_eq!(w.asked(&token, &format!("acme/files/{bill}")).await.0, 403);
        let text = w.stored("", b"%PDF-1.4 words").await;
        assert_eq!(w.asked(&token, &format!("acme/files/{text}")).await.0, 422);
        w.h.drop().await;
    }

    #[tokio::test]
    async fn what_waits_for_a_person_is_held_back() {
        let w = shops().await;
        let logo = w.stored("?module=shops&field=logo", PNG).await;
        let shop = json!({ "values": { "name": "Oven", "logo": { "id": logo } } });
        let all = "/api/o/acme/m/shops";
        let (_, shop) = w.h.call(Method::POST, all, Some(shop), Some(&w.olga)).await;
        let about = source("crm", &logo);
        assert_eq!(w.opens(&w.max, &logo).await, 200);
        // Somebody else's word, another portal's file, another organization's: nothing happens.
        w.verdict("acme", "hr", &about, "blocked").await;
        w.verdict("acme", "ai", &source("hr", &logo), "blocked")
            .await;
        w.verdict("beta", "ai", &about, "blocked").await;
        assert_eq!(w.opens(&w.max, &logo).await, 200);

        for action in ["flagged", "blocked"] {
            w.verdict("acme", "ai", &about, action).await;
            assert_eq!(w.opens(&w.max, &logo).await, 404, "{action}");
            assert_eq!(w.opens(&w.olga, &logo).await, 200, "an owner decides");
        }
        let one = [logo.clone()];
        let shown = files::lookup(&w.h.records.db, "acme", &one).await.unwrap();
        assert!(shown.is_empty(), "nor on a public page");
        // The record it hangs on can still be changed.
        let path = format!("{all}/{}", shop["id"].as_str().unwrap());
        let mut values = shop["values"].clone();
        values["name"] = json!("Oven 2");
        let change = json!({ "values": values, "version": shop["version"] });
        let (s, saved) =
            w.h.call(Method::PUT, &path, Some(change), Some(&w.olga))
                .await;
        assert_eq!(s, StatusCode::OK, "{saved}");
        w.verdict("acme", "ai", &about, "allowed").await;
        assert_eq!(w.opens(&w.max, &logo).await, 200);
        w.h.drop().await;
    }
}
