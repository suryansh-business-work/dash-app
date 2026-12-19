//! Documents this portal keeps beside the engine's records (team targets, growth plans and the planner's models): each
//! belongs to one organization, and a change names the version it was made from, so that two people at once cannot
//! silently undo each other.

use crate::store;
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc, from_document, to_document};
use portal_engine::error::{ApiError, ApiResult};
use serde::Serialize;
use serde::de::DeserializeOwned;

#[derive(Debug, Clone, PartialEq)]
pub struct Kept<T> {
    pub id: String,
    /// Who made it.
    pub owner: String,
    pub version: i64,
    pub created: i64,
    pub updated: i64,
    pub updated_by: String,
    pub body: T,
}

fn body_of<T: Serialize>(body: &T) -> ApiResult<Document> {
    to_document(body).map_err(|e| ApiError::internal(&e))
}

impl<T: Serialize + DeserializeOwned> Kept<T> {
    fn from_doc(d: &Document) -> Option<Self> {
        Some(Self {
            id: store::s(d, "_id"),
            owner: store::s(d, "owner"),
            version: store::int(d, "version"),
            created: store::ms(d, "createdAt"),
            updated: store::ms(d, "updatedAt"),
            updated_by: store::s(d, "updatedBy"),
            body: from_document(d.get_document("body").ok()?.clone()).ok()?,
        })
    }

    pub async fn find(
        db: &Database,
        coll: &str,
        org: &str,
        id: &str,
    ) -> Result<Option<Self>, mongodb::error::Error> {
        let d = store::coll(db, coll)
            .find_one(doc! { "_id": id, "orgId": org })
            .await?;
        Ok(d.as_ref().and_then(Self::from_doc))
    }

    /// The organization's own, narrowed by `filter` (paths into `body`), at most `limit` in the order of `sort`.
    pub async fn list(
        db: &Database,
        coll: &str,
        org: &str,
        filter: Document,
        (sort, limit): (Document, i64),
    ) -> Result<Vec<Self>, mongodb::error::Error> {
        let mut f = filter;
        f.insert("orgId", org);
        let rows: Vec<Document> = store::coll(db, coll)
            .find(f)
            .sort(sort)
            .limit(limit)
            .await?
            .try_collect()
            .await?;
        Ok(rows.iter().filter_map(Self::from_doc).collect())
    }

    /// Keeps a new one; None when a unique index already holds its like.
    pub async fn add(
        db: &Database,
        coll: &str,
        org: &str,
        by: &str,
        body: T,
    ) -> ApiResult<Option<Self>> {
        let now = store::now();
        let one = Self {
            id: store::uuid_like(),
            owner: by.to_owned(),
            version: 1,
            created: now,
            updated: now,
            updated_by: by.to_owned(),
            body,
        };
        let at = DateTime::from_millis(now);
        let d = doc! {
            "_id": &one.id, "orgId": org, "owner": by, "version": 1_i64, "body": body_of(&one.body)?,
            "createdAt": at, "updatedAt": at, "updatedBy": by,
        };
        match store::coll(db, coll).insert_one(d).await {
            Ok(_) => Ok(Some(one)),
            Err(e) if store::is_duplicate(&e) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Puts `body` in place of the version that was read; a newer one wins with a refusal.
    pub async fn replace(
        self,
        db: &Database,
        coll: &str,
        org: &str,
        (by, version): (&str, i64),
        body: T,
    ) -> ApiResult<Self> {
        let next = Self {
            version: version + 1,
            updated: store::now(),
            updated_by: by.to_owned(),
            body,
            ..self
        };
        let set = doc! { "body": body_of(&next.body)?, "version": next.version, "updatedBy": by, "updatedAt": DateTime::from_millis(next.updated) };
        let r = store::coll(db, coll)
            .update_one(
                doc! { "_id": &next.id, "orgId": org, "version": version },
                doc! { "$set": set },
            )
            .await?;
        if r.matched_count == 0 {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "This was changed a moment ago. Reload it and try again.",
            ));
        }
        Ok(next)
    }

    pub async fn remove(
        &self,
        db: &Database,
        coll: &str,
        org: &str,
    ) -> Result<(), mongodb::error::Error> {
        store::coll(db, coll)
            .delete_one(doc! { "_id": &self.id, "orgId": org })
            .await
            .map(|_| ())
    }
}
