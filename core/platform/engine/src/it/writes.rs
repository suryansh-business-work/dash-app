//! A record, its event and its row in the change log are written together, also when somebody is in the way.

use super::Harness;
use crate::changes::CHANGES;
use crate::events::OUTBOX;
use crate::testdata::SAMPLE;
use axum::http::{Method, StatusCode};
use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use serde_json::json;
use std::time::Duration;

/// Keeps new writes out of a collection for a moment: an index waits for an open transaction, and everyone who comes
/// later waits for the index.
async fn in_the_way(h: &Harness, name: &str) -> tokio::task::JoinHandle<()> {
    let coll = h.records.db.collection::<Document>(name);
    let mut open = h.records.client.start_session().await.unwrap();
    open.start_transaction().await.unwrap();
    let row = coll.insert_one(doc! { "_id": "open" });
    row.session(&mut open).await.unwrap();
    let index = tokio::spawn(async move {
        let index = IndexModel::builder().keys(doc! { "inTheWay": 1 }).build();
        coll.create_index(index).await.unwrap();
        coll.drop_index("inTheWay_1").await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        open.abort_transaction().await.unwrap();
        index.await.unwrap();
    })
}

#[tokio::test]
async fn a_write_waits_for_whoever_is_in_the_way() {
    let h = Harness::new(SAMPLE, false, true).await;
    let values = |name: &str| json!({ "name": name, "stage": "won", "value": 1 });
    let deals = "/api/o/demo/m/deals";
    let (s, made) = h.post(deals, json!({ "values": values("A") })).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let path = format!("{deals}/{}", made["id"].as_str().unwrap());

    let busy = in_the_way(&h, CHANGES).await;
    let body = json!({ "values": values("B"), "version": 1 });
    let (s, v) = h.put(&path, body).await;
    assert_eq!((s, &v["version"]), (StatusCode::OK, &json!(2)), "{v}");
    busy.await.unwrap();
    let busy = in_the_way(&h, CHANGES).await;
    let (s, v) = h.post(deals, json!({ "values": values("C") })).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    busy.await.unwrap();
    let busy = in_the_way(&h, OUTBOX).await;
    let (s, _) = h.call(Method::DELETE, &path, None, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    busy.await.unwrap();

    // Each was kept once.
    let rows = h.records.db.collection::<Document>(CHANGES);
    assert_eq!(rows.count_documents(doc! {}).await.unwrap(), 4);
    h.drop().await;
}
