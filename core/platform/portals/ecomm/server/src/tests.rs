//! The shop end to end against MongoDB (`TEST_MONGODB_URI`): an owner, a member of the same organization and the owner
//! of another one, signed in with cookies.

mod accounts;
mod app;
mod app_more;
mod bank;
mod catalogue;
mod desk;
mod found;
mod gift_orders;
mod giftcards;
mod online;
mod orders;
mod parcels;
mod payouts;
mod people;
mod programs;
mod returns;
mod sections;
mod seller_page;
mod shelves;
mod store;
mod subscriptions;
mod tools;
mod vendors;
mod warehouses;

use crate::Ecomm;
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");
const ORG: &str = "acme";
const OK: StatusCode = StatusCode::OK;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;
const NOT_FOUND: StatusCode = StatusCode::NOT_FOUND;
const BAD: StatusCode = StatusCode::BAD_REQUEST;

struct World {
    h: Harness,
    owner: String,
    member: String,
    /// The owner of the organization "other".
    other: String,
}

async fn world() -> World {
    let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Ecomm))).await;
    for (org, name) in [(ORG, "Acme"), ("other", "Other")] {
        h.send(org_event(org, 1, name)).await;
    }
    for (org, email, role) in [
        (ORG, "olga@acme.com", "owner"),
        (ORG, "mina@acme.com", "member"),
        ("other", "otto@other.com", "owner"),
    ] {
        h.send(member_event(org, email, role, &["ecomm"], 1)).await;
    }
    World {
        h,
        owner: sso("olga@acme.com", false),
        member: sso("mina@acme.com", false),
        other: sso("otto@other.com", false),
    }
}

/// A shop whose products only need a price to go on sale.
async fn shop() -> World {
    let w = world().await;
    w.settings(json!({ "publishNeeds": [] })).await;
    w
}

impl World {
    async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let path = format!("/api/o/{ORG}/shop{path}");
        self.h.call(method, &path, body, Some(who)).await
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&self.member, Method::POST, path, Some(body))
            .await
    }

    /// A member's write that must work.
    async fn done(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.post(path, body).await;
        assert_eq!(s, OK, "{path}: {v}");
        v
    }

    /// The owner's write that must work.
    async fn managed(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.call(&self.owner, Method::POST, path, Some(body)).await;
        assert_eq!(s, OK, "{path}: {v}");
        v
    }

    /// A member's write that must be refused with `status`; its message, or the problem of `field`.
    async fn refused(&self, path: &str, body: Value, status: StatusCode, field: &str) -> String {
        let (s, v) = self.post(path, body).await;
        assert_eq!(s, status, "{path}: {v}");
        let text = if field.is_empty() {
            &v["error"]
        } else {
            &v["fields"][field]
        };
        text.as_str()
            .unwrap_or_else(|| panic!("no problem of {field:?}: {v}"))
            .to_owned()
    }

    async fn get(&self, path: &str) -> Value {
        let (s, v) = self.call(&self.member, Method::GET, path, None).await;
        assert_eq!(s, OK, "{path}: {v}");
        v
    }

    async fn settings(&self, body: Value) -> Value {
        let (s, v) = self
            .call(&self.owner, Method::PUT, "/settings", Some(body))
            .await;
        assert_eq!(s, OK, "{v}");
        v
    }

    /// Writes a record through the engine's own API.
    async fn record(&self, who: &str, module: &str, values: Value) -> (StatusCode, Value) {
        let path = format!("/api/o/{ORG}/m/{module}");
        let body = json!({ "values": values });
        self.h
            .call(Method::POST, &path, Some(body), Some(who))
            .await
    }

    async fn made(&self, module: &str, values: Value) -> String {
        let (s, v) = self.record(&self.owner, module, values).await;
        assert!(s.is_success(), "{module}: {v}");
        v["id"].as_str().expect("id").to_owned()
    }

    /// A product on sale without options: its record id, and its variant is named by the SKU.
    async fn product(&self, name: &str, sku: &str, price: &str, stock: i64) -> String {
        let v = self
            .done(
                "/products",
                json!({
                    "values": { "name": name, "status": "active" },
                    "variants": [{ "sku": sku, "price": price, "stock": stock }],
                }),
            )
            .await;
        v["record"]["id"].as_str().unwrap().to_owned()
    }

    async fn values(&self, module: &str, id: &str) -> Map<String, Value> {
        let r = self.h.records.get(ORG, module, id).await.unwrap();
        r.unwrap_or_else(|| panic!("no {module} {id}")).values
    }

    async fn stock_of(&self, id: &str) -> i64 {
        self.values("products", id).await["stock"].as_i64().unwrap()
    }

    /// Every record of a module, newest last, as its values.
    async fn list(&self, module: &str) -> Vec<Map<String, Value>> {
        let all = self.h.records.all(ORG, module, &Map::new()).await.unwrap();
        all.into_iter().map(|r| r.values).collect()
    }

    /// The queued events, `kind` of each.
    async fn events(&self, kind: &str) -> u64 {
        self.h
            .records
            .db
            .collection::<Document>("_outbox")
            .count_documents(doc! { "routingKey": kind })
            .await
            .unwrap()
    }

    /// Places an order of `(SKU, pieces)` for Asha, paid by card when `paid`.
    async fn order(&self, lines: &[(&str, i64)], paid: bool) -> Value {
        let lines: Vec<Value> = lines
            .iter()
            .map(|(sku, n)| json!({ "variant": sku, "quantity": n }))
            .collect();
        let mut body = json!({ "name": "Asha Rao", "email": "Asha@Example.com", "phone": "+91 98765 43210", "lines": lines });
        if paid {
            body["payment"] = json!({ "method": "card", "reference": "TX-1" });
        }
        self.done("/orders", body).await
    }

    /// A paid order that was delivered.
    async fn delivered(&self, lines: &[(&str, i64)]) -> Value {
        let o = self.order(lines, true).await;
        let path = format!("/orders/{}/status", id_of(&o));
        self.done(&path, json!({ "status": "delivered" })).await
    }
}

fn id_of(v: &Value) -> String {
    v["record"]["id"].as_str().expect("record id").to_owned()
}
