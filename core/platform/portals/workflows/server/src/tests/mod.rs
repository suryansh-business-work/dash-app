//! The portal over its real API: the engine's harness with a throwaway database, events sent by hand and the
//! background work run on demand.

mod agent;
mod drawn;
mod people;
mod running;
mod starts;
mod thinking;
mod tools;
mod trust;
mod waits;

use crate::Workflows;
use crate::drawing::Drawing;
pub use crate::drawing::tests::draw;
use crate::net::Net;
use crate::store::{self, later};
pub use axum::http::{Method, StatusCode};
pub use mongodb::bson::doc;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::testing::{Harness, member_event, org_event, sso};
pub use serde_json::{Value, json};
use std::sync::Arc;

pub const CEO: &str = "ceo@acme.co";
pub const ADMIN: &str = "admin@acme.co";
pub const ASHA: &str = "asha@acme.co";
pub const RAVI: &str = "ravi@acme.co";
pub const BOSS: &str = "boss@globex.co";

pub struct World {
    pub h: Harness,
}

impl World {
    /// Acme (an owner, an admin and two members) and Globex, another organization.
    pub async fn new() -> Self {
        Self::reaching(None).await
    }

    /// `base`: the local server every web request goes to.
    pub async fn reaching(base: Option<String>) -> Self {
        let w = Self::silent(base).await;
        w.h.hear_definitions().await;
        w
    }

    /// [`World::reaching`] before any portal said what it is made of.
    pub async fn silent(base: Option<String>) -> Self {
        let ext = Workflows {
            net: Net { base },
            ..Workflows::default()
        };
        let h = Harness::with_ext(crate::DEFINITION, true, true, Some(Arc::new(ext))).await;
        for (org, name) in [("acme", "Acme"), ("globex", "Globex")] {
            h.send(org_event(org, 1, name)).await;
        }
        for (org, email, role) in [
            ("acme", CEO, "owner"),
            ("acme", ADMIN, "admin"),
            ("acme", ASHA, "member"),
            ("acme", RAVI, "member"),
            ("globex", BOSS, "owner"),
        ] {
            h.send(member_event(org, email, role, &["workflows"], 1))
                .await;
        }
        Self { h }
    }

    pub async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let cookie = sso(who, who.starts_with("root@"));
        let path = path.replacen('~', "/api/o/acme", 1);
        self.h.call(method, &path, body, Some(&cookie)).await
    }

    /// `~` in a path stands for `/api/o/acme`.
    pub async fn get(&self, who: &str, path: &str) -> Value {
        let (s, v) = self.call(who, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::OK, "GET {path}: {v}");
        v
    }

    pub async fn post(&self, who: &str, path: &str, body: Value) -> Value {
        let (s, v) = self.call(who, Method::POST, path, Some(body)).await;
        assert!(s.is_success(), "POST {path}: {s} {v}");
        v
    }

    pub async fn put(&self, who: &str, path: &str, body: Value) -> Value {
        let (s, v) = self.call(who, Method::PUT, path, Some(body)).await;
        assert!(s.is_success(), "PUT {path}: {s} {v}");
        v
    }

    /// The status and message of a call that is refused.
    pub async fn refused(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Value,
    ) -> (u16, String) {
        let (s, v) = self.call(who, method, path, Some(body)).await;
        assert!(!s.is_success(), "{path} was not refused: {v}");
        (
            s.as_u16(),
            v["error"].as_str().unwrap_or_default().to_owned(),
        )
    }

    /// A draft of `who` with this drawing.
    pub async fn draft(&self, who: &str, name: &str, d: &Drawing) -> String {
        let body = json!({ "name": name, "drawing": d });
        let v = self.post(who, "~/flows", body).await;
        text(&v["workflow"]["id"])
    }

    /// A live workflow of the owner.
    pub async fn live(&self, name: &str, d: &Drawing) -> String {
        let id = self.draft(CEO, name, d).await;
        self.post(CEO, &format!("~/flows/{id}/live"), json!({}))
            .await;
        id
    }

    pub async fn run(&self, who: &str, id: &str, inputs: Value) -> String {
        let body = json!({ "inputs": inputs });
        let v = self.post(who, &format!("~/flows/{id}/run"), body).await;
        text(&v["id"])
    }

    pub async fn work(&self) {
        for _ in 0..20 {
            if self.h.run_jobs().await == 0 {
                break;
            }
        }
    }

    /// Does the background work, and reads the run.
    pub async fn after(&self, run: &str) -> Value {
        self.work().await;
        self.get(CEO, &format!("~/flow-runs/{run}")).await
    }

    /// Runs a drawing from start to where it stops.
    pub async fn whole(&self, d: &Drawing, inputs: Value) -> Value {
        let id = self.live("One", d).await;
        let run = self.run(CEO, &id, inputs).await;
        self.after(&run).await
    }

    /// Lets every moment waited for come.
    pub async fn skip_time(&self) {
        store::of(&self.h.records)
            .raw(store::STEPS)
            .update_many(
                doc! { "status": "waiting" },
                doc! { "$set": { "wakeAt": later(-1) } },
            )
            .await
            .unwrap();
        self.tick().await;
    }

    pub async fn tick(&self) {
        crate::runner::tick(&self.h.records).await.unwrap();
        crate::schedules::tick(&self.h.records).await.unwrap();
    }

    /// The events of one kind this portal sent, oldest first.
    pub async fn sent(&self, kind: &str) -> Vec<Envelope> {
        use futures::TryStreamExt;
        let rows: Vec<mongodb::bson::Document> = self
            .h
            .records
            .db
            .collection(OUTBOX)
            .find(doc! { "routingKey": kind })
            .sort(doc! { "createdAt": 1 })
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        rows.iter()
            .map(|d| serde_json::from_str(d.get_str("body").unwrap()).unwrap())
            .collect()
    }

    /// The target portal answers the newest record action; the request is given back.
    pub async fn answer_action(&self, values: Value) -> Envelope {
        let ask = self
            .sent("workflows.record-actions.created")
            .await
            .pop()
            .expect("no record action was sent");
        let portal = text(&ask.data["values"]["portal"]);
        let source = format!("workflows.record-actions:{}", text(&ask.data["id"]));
        let data =
            json!({ "id": "r1", "title": "x", "values": values, "changed": [], "source": source });
        let kind = format!("{portal}.record-action-results.created");
        self.h
            .send(Envelope::new(
                &kind,
                &portal,
                "acme",
                CEO,
                ask.hops + 1,
                data,
            ))
            .await;
        ask
    }

    /// Integrations says how the newest message went.
    pub async fn answer_message(&self, status: &str, error: &str) -> Envelope {
        let m = self
            .sent("workflows.messages.created")
            .await
            .pop()
            .expect("no message was sent");
        let source = format!("workflows.messages:{}", text(&m.data["id"]));
        let values =
            json!({ "status": status, "error": error, "provider": "brevo", "reference": "r-1" });
        let data = json!({ "id": "d1", "title": "x", "values": values, "changed": ["status"], "source": source });
        self.h
            .send(Envelope::new(
                "integrations.deliveries.updated",
                "integrations",
                "acme",
                "integrations@events",
                m.hops + 1,
                data,
            ))
            .await;
        m
    }
}

pub fn event(
    kind: &str,
    org: &str,
    hops: u32,
    id: &str,
    values: Value,
    changed: Value,
) -> Envelope {
    let source = kind.split('.').next().unwrap();
    let data = json!({ "id": id, "title": "Cafe Blue", "values": values, "changed": changed, "source": null });
    Envelope::new(kind, source, org, "someone@acme.co", hops, data)
}

pub fn text(v: &Value) -> String {
    v.as_str()
        .unwrap_or_else(|| panic!("not a text: {v}"))
        .to_owned()
}

/// The key and value rows of a step's settings.
pub fn rows(v: Value) -> Value {
    v.as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| json!({ "key": k, "value": v }))
        .collect()
}

pub fn set(values: Value) -> Value {
    json!({ "values": rows(values) })
}

/// A drawing of one step after the start, under the id `a`.
pub fn single(kind: &str, config: Value) -> Drawing {
    draw(&[("a", kind, config)], &["start>a"])
}

pub fn with_inputs(mut d: Drawing, inputs: Value) -> Drawing {
    d.inputs = serde_json::from_value(inputs).unwrap();
    d
}

/// The step of a run by its key.
pub fn step<'a>(run: &'a Value, key: &str) -> &'a Value {
    run["stepRows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == json!(key))
        .unwrap_or_else(|| panic!("no step {key} in {run}"))
}

pub fn says(run: &Value, what: &str) {
    let error = run["error"].as_str().unwrap_or_default();
    assert!(error.contains(what), "\"{what}\" is not in {run}");
}
