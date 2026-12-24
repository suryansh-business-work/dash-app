//! The set-up the lead tests share: an organization with an owner, a member and (when asked) a second member, the
//! calls they make against the CRM, and a lead created through the form route.

use crate::Crm;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) const DEFINITION: &str = include_str!("../../../portal.json");
pub(crate) const ORG: &str = "acme";

pub(crate) struct Crew {
    pub(crate) h: Harness,
    pub(crate) owner: String,
    pub(crate) member: String,
    pub(crate) other: String,
}

impl Crew {
    /// The organization `acme` with its owner and member Sam; `third` adds Ravi, a second member.
    pub(crate) async fn new(events: bool, third: bool) -> Self {
        let ext = Crm::new("http://127.0.0.1:9/dns-query");
        let h = Harness::with_ext(DEFINITION, true, events, Some(Arc::new(ext))).await;
        h.send(org_event(ORG, 1, "Acme")).await;
        h.send(member_event(ORG, "owner@acme.com", "owner", &["crm"], 1))
            .await;
        h.send(member_event(ORG, "sam@acme.com", "member", &["crm"], 2))
            .await;
        if third {
            h.send(member_event(ORG, "ravi@acme.com", "member", &["crm"], 3))
                .await;
        }
        Self {
            h,
            owner: sso("owner@acme.com", false),
            member: sso("sam@acme.com", false),
            other: sso("ravi@acme.com", false),
        }
    }

    /// A call to the organization's API; `path` starts after `/api/o/acme`.
    pub(crate) async fn raw(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/o/{ORG}{path}"), body, Some(who))
            .await
    }

    /// A call to the CRM's routes.
    pub(crate) async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.raw(who, method, &format!("/crm{path}"), body).await
    }

    pub(crate) async fn ok(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Value {
        self.raw_ok(who, method, &format!("/crm{path}"), body).await
    }

    /// [`Self::raw`] that must succeed, and its answer.
    pub(crate) async fn raw_ok(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Value {
        let (s, v) = self.raw(who, method, path, body).await;
        assert!(s.is_success(), "{path}: {s} {v}");
        v
    }

    /// Delivers an event of another portal about one record, as the queue would.
    pub(crate) async fn hear(&self, kind: &str, id: &str, values: Value) {
        self.hear_titled(kind, id, id, values).await;
    }

    /// The same, for a record whose title is not its id.
    pub(crate) async fn hear_titled(&self, kind: &str, id: &str, title: &str, values: Value) {
        let source = kind.split('.').next().unwrap_or_default();
        let data =
            json!({ "id": id, "title": title, "values": values, "changed": [], "source": null });
        let ev = Envelope::new(kind, source, ORG, "someone@acme.com", 0, data);
        self.h.send(ev).await;
    }

    /// Creates a lead as Sam from `values`, with every key of `extra` set over them, and returns its id.
    pub(crate) async fn create(&self, mut values: Value, extra: Value) -> String {
        for (k, v) in extra.as_object().unwrap() {
            values[k] = v.clone();
        }
        let (s, body) = self
            .call(
                &self.member,
                Method::POST,
                "/leads",
                Some(json!({ "values": values })),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{body}");
        body["lead"]["id"].as_str().unwrap().to_owned()
    }
}
