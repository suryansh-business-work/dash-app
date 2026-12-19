//! Pictures of the shop's page sections. The engine keeps a file only as long as a record has it; sections are no
//! records, so their pictures move into a place of their own when a section is saved, and go when no section uses them.

use crate::util::bad_field;
use futures::AsyncWriteExt;
use mongodb::bson::{Bson, Document, doc};
use mongodb::gridfs::GridFsBucket;
use mongodb::options::GridFsBucketOptions;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::media::IMAGE_TYPES;
use portal_engine::records::Records;

const BUCKET: &str = "_shop_pictures";
const MOST_BYTES: usize = 5 * 1024 * 1024;

pub fn bucket(records: &Records) -> GridFsBucket {
    let options = GridFsBucketOptions::builder()
        .bucket_name(BUCKET.to_owned())
        .build();
    records.db.gridfs_bucket(options)
}

/// The type of a kept picture of the organization, or nothing when there is none.
pub async fn kind(records: &Records, org: &str, id: &str) -> ApiResult<Option<String>> {
    let filter = doc! { "_id": id, "metadata.orgId": org };
    let coll = format!("{BUCKET}.files");
    let found = records
        .db
        .collection::<Document>(&coll)
        .find_one(filter)
        .await?;
    let found = found.and_then(|d| d.get_document("metadata").ok().cloned());
    Ok(found.and_then(|m| m.get_str("mime").ok().map(str::to_owned)))
}

/// Keeps an uploaded file as a picture; `field` names it in a problem.
pub async fn keep(records: &Records, org: &str, id: &str, field: &str) -> ApiResult<()> {
    if kind(records, org, id).await?.is_some() {
        return Ok(());
    }
    let Some((meta, bytes)) = files::bytes(&records.db, org, id).await? else {
        return Err(bad_field(
            field,
            "This picture is gone. Choose it once more.",
        ));
    };
    if !IMAGE_TYPES.contains(&meta.mime.as_str()) || bytes.len() > MOST_BYTES {
        let why = "Use a PNG, JPEG, GIF or WebP picture of at most 5 MB.";
        return Err(bad_field(field, why));
    }
    let mut up = bucket(records)
        .open_upload_stream(&meta.name)
        .id(Bson::String(id.to_owned()))
        .metadata(doc! { "orgId": org, "mime": &meta.mime })
        .await?;
    let failed = |e: std::io::Error| ApiError::internal(&e);
    up.write_all(&bytes).await.map_err(failed)?;
    up.close().await.map_err(failed)
}

/// Removes pictures nothing uses any more.
pub async fn forget(records: &Records, org: &str, ids: &[String]) -> ApiResult<()> {
    for id in ids {
        if kind(records, org, id).await?.is_some() {
            bucket(records).delete(Bson::String(id.clone())).await?;
        }
    }
    Ok(())
}
