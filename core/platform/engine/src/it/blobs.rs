//! Files portals keep for themselves: kept per organization, read, shared for a while, removed, never swept.

use super::Harness;
use crate::blobs;
use mongodb::bson::{DateTime, doc};
use std::time::Duration;

#[tokio::test]
async fn kept_files_belong_to_their_organization_and_are_shared_for_a_while() {
    let h = Harness::new(crate::testdata::SAMPLE, false, false).await;
    let db = &h.records.db;
    blobs::ensure_indexes(db).await.unwrap();
    let b = blobs::put(
        db,
        "acme",
        "voice",
        "../voice.mp3",
        "audio/mpeg",
        b"sound",
        "a@b.co",
    )
    .await
    .unwrap();
    assert_eq!(
        (b.name.as_str(), b.size, b.kind.as_str()),
        ("voice.mp3", 5, "voice")
    );
    let (m, bytes) = blobs::read(db, "acme", &b.id).await.unwrap().unwrap();
    assert_eq!(
        (m.mime.as_str(), m.by.as_str(), bytes.as_slice()),
        ("audio/mpeg", "a@b.co", &b"sound"[..])
    );
    assert!(blobs::read(db, "other", &b.id).await.unwrap().is_none());
    assert!(blobs::meta(db, "acme", "nope").await.unwrap().is_none());

    // The sweep of record files leaves them alone.
    let later = DateTime::from_millis(DateTime::now().timestamp_millis() + 3 * 86_400_000);
    crate::files::sweep(&h.records, later).await.unwrap();
    assert!(blobs::meta(db, "acme", &b.id).await.unwrap().is_some());

    assert!(
        blobs::share(db, "other", &b.id, Duration::from_secs(60))
            .await
            .unwrap()
            .is_none()
    );
    let t = blobs::share(db, "acme", &b.id, Duration::from_secs(60))
        .await
        .unwrap()
        .unwrap();
    let (m, bytes) = blobs::shared(db, &t).await.unwrap().unwrap();
    assert_eq!((m.org.as_str(), bytes.len()), ("acme", 5));
    assert!(blobs::shared(db, "short").await.unwrap().is_none());
    assert!(blobs::shared(db, &"x".repeat(32)).await.unwrap().is_none());
    // A new token replaces the old one; an ended one reads nothing.
    let again = blobs::share(db, "acme", &b.id, Duration::ZERO)
        .await
        .unwrap()
        .unwrap();
    assert!(blobs::shared(db, &t).await.unwrap().is_none());
    assert!(blobs::shared(db, &again).await.unwrap().is_none());

    assert!(!blobs::remove(db, "other", &b.id).await.unwrap());
    assert!(blobs::remove(db, "acme", &b.id).await.unwrap());
    assert!(!blobs::remove(db, "acme", &b.id).await.unwrap());
    let left = db
        .collection::<mongodb::bson::Document>("_blobs.chunks")
        .count_documents(doc! {})
        .await
        .unwrap();
    assert_eq!(left, 0);
    h.drop().await;
}
