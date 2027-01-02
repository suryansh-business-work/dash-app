//! Addresses that social networks fetch a post's pictures and videos at. A file of the library is only for people who are
//! signed in; when a post goes out, Marketing asks (inside the platform only) for an address that opens this one file for
//! a week, without making the file public. The file's name is at the end of it, because the networks and Integrations tell a
//! video from a picture by it. A post that is sent again gets the same address for another week. Private files get none.

use crate::content;
use crate::library::missing;
use crate::model::LIBRARY;
use crate::store;
use axum::response::Response;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::seal;
use std::time::Duration;

const PASSES: &str = "posting_passes";
const WEEK_MS: i64 = 7 * 86_400_000;
/// An address that ended can be opened again for a post that is sent again; after this long it is forgotten.
const KEEP: Duration = Duration::from_secs(400 * 86_400);

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    let keep = IndexOptions::builder().expire_after(KEEP).build();
    let old = IndexModel::builder()
        .keys(doc! { "until": 1 })
        .options(keep)
        .build();
    let passes = store::coll(db, PASSES);
    passes.create_index(old).await?;
    let by_file = IndexModel::builder()
        .keys(doc! { "org": 1, "file": 1 })
        .build();
    passes.create_index(by_file).await?;
    Ok(())
}

/// The file an address of this portal is about: `(is it a posting address, the id in it)`.
fn named<'a>(url: &'a str, org: &str) -> Option<(bool, &'a str)> {
    named_at(url, &portal_url(LIBRARY), org)
}

/// [`named`], for the library at `base`.
fn named_at<'a>(url: &'a str, base: &str, org: &str) -> Option<(bool, &'a str)> {
    let path = url.strip_prefix(base)?;
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let (posting, rest) = match path.strip_prefix("/api/posted-files/") {
        Some(rest) => (true, rest),
        None => (
            false,
            path.strip_prefix(&format!("/api/o/{org}/library/files/"))?,
        ),
    };
    let id = rest.split('/').next().unwrap_or_default();
    (!id.is_empty()).then_some((posting, id))
}

/// A name that is safe in an address and keeps its ending.
fn plain(name: &str) -> String {
    let (stem, ending) = name.rsplit_once('.').unwrap_or((name, "bin"));
    let tidy = |s: &str, most: usize| -> String {
        s.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .take(most)
            .collect()
    };
    format!("{}.{}", tidy(stem, 60), tidy(ending, 8).to_lowercase())
}

/// The address the networks may fetch the file behind `url` at, for a week from now.
pub async fn address(records: &Records, org: &str, url: &str) -> ApiResult<String> {
    let gone =
        || ApiError::not_found("This file is not in the library any more, or it is private.");
    let (posting, id) = named(url.trim(), org).ok_or_else(gone)?;
    let passes = store::coll(&records.db, PASSES);
    let file = if posting {
        let p = passes.find_one(doc! { "_id": id, "org": org }).await?;
        let p = p.ok_or_else(gone)?;
        p.get_str("file").unwrap_or_default().to_owned()
    } else {
        id.to_owned()
    };
    let f = store::files(&records.db)
        .find_one(doc! {
            "_id": &file, "org": org, "portal": LIBRARY, "deletedAt": Bson::Null, "visibility": { "$ne": "private" },
        })
        .await?
        .ok_or_else(gone)?;
    let until = DateTime::from_millis(DateTime::now().timestamp_millis() + WEEK_MS);
    let had = passes
        .find_one_and_update(
            doc! { "org": org, "file": &file },
            doc! { "$set": { "until": until } },
        )
        .await?;
    let pass = match had {
        Some(p) => p.get_str("_id").unwrap_or_default().to_owned(),
        None => {
            let pass = seal::token(32);
            passes
                .insert_one(doc! { "_id": &pass, "org": org, "file": &file, "until": until })
                .await?;
            pass
        }
    };
    Ok(format!(
        "{}/api/posted-files/{pass}/{}",
        portal_url(LIBRARY),
        plain(&f.name)
    ))
}

/// The file behind a posting address, while it works.
pub async fn read(records: &Records, pass: &str, asked: Option<&str>) -> ApiResult<Response> {
    let p: Document = store::coll(&records.db, PASSES)
        .find_one(doc! { "_id": pass, "until": { "$gt": DateTime::now() } })
        .await?
        .ok_or_else(missing)?;
    let text = |k: &str| p.get_str(k).unwrap_or_default().to_owned();
    let f = store::files(&records.db)
        .find_one(doc! {
            "_id": text("file"), "org": text("org"), "deletedAt": Bson::Null, "visibility": { "$ne": "private" },
        })
        .await?
        .ok_or_else(missing)?;
    let blob = f.blob.as_deref().ok_or_else(missing)?;
    content::fetched(records, &f, blob, asked).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_of_this_organizations_library_are_known() {
        // A fixed address: the portals' own can be set by another test while this one runs.
        let base = "https://library.example";
        let at = |path: &str| format!("{base}{path}");
        let named = |url: &str| named_at(url, base, "acme").map(|(p, id)| (p, id.to_owned()));
        assert_eq!(
            named(&at("/api/o/acme/library/files/f1/content?v=2")),
            Some((false, "f1".to_owned()))
        );
        assert_eq!(
            named(&at("/api/posted-files/p1/a.mp4")),
            Some((true, "p1".to_owned()))
        );
        for other in [
            at("/api/o/beta/library/files/f1/content"),
            at("/api/o/acme/library/files/"),
            "https://example.com/api/o/acme/library/files/f1/content".into(),
        ] {
            assert_eq!(named(&other), None, "{other}");
        }
    }

    #[test]
    fn a_name_keeps_its_ending() {
        assert_eq!(plain("What is MCP? (1).MP4"), "What-is-MCP---1-.mp4");
        assert_eq!(plain("odd"), "odd.bin");
        assert_eq!(plain("एक.png"), "--.png");
    }
}
