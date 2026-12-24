//! What stands between a write and the database: the extension's say over generic writes (API, MCP tools and
//! reactions), modules only the platform team opens, and who may decide on their own request.

use super::{Harness, member_event, org_event, sso};
use crate::error::{ApiError, ApiResult};
use crate::events::Envelope;
use crate::extension::{BoxFuture, Draft, Extension, Via, WriteKind};
use crate::records::{Actor, Records};
use crate::tenancy::may_decide_own;
use crate::writes;
use axum::http::{Method, StatusCode};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};

const DEF: &str = r#"{
  "id": "crm", "name": "CRM", "description": "Sales.",
  "modules": [{
    "id": "deals", "name": "Deals", "singular": "Deal", "description": "Open deals.", "titleField": "name",
    "defaultSort": { "field": "createdAt", "dir": "desc" },
    "fields": [
      { "key": "name", "label": "Name", "type": "text", "required": true, "list": true },
      { "key": "note", "label": "Note", "type": "text" }
    ]
  }, {
    "id": "servers", "name": "Servers", "singular": "Server", "description": "The platform's own.", "titleField": "name",
    "defaultSort": { "field": "createdAt", "dir": "desc" },
    "fields": [{ "key": "name", "label": "Name", "type": "text", "required": true, "list": true },
               { "key": "region", "label": "Region", "type": "text" }]
  }],
  "kpis": [{ "id": "deals", "label": "Deals", "module": "deals", "kind": "count", "format": "number", "hint": "All" },
           { "id": "servers", "label": "Servers", "module": "servers", "kind": "count", "format": "number", "hint": "All" }],
  "widgets": [],
  "sections": [{ "id": "overview", "label": "Overview", "kind": "overview" },
               { "id": "deals", "label": "Deals", "kind": "module", "module": "deals" },
               { "id": "servers", "label": "Servers", "kind": "module", "module": "servers", "admin": true }],
  "reactions": [{ "on": "finance.invoices.created", "action": "create", "module": "deals", "set": { "name": "$title" } },
                { "on": "finance.invoices.updated", "action": "update", "module": "deals", "set": { "note": "$values.note" } }]
}"#;

type Asked = Arc<Mutex<Vec<(Via, WriteKind, String, String, String)>>>;

/// Refuses a deal named "no", a note "no" and deleting "keep"; tidies every other name. Remembers what it was asked.
struct Guard(Asked);

impl Extension for Guard {
    fn before_write<'a>(
        &'a self,
        _records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            self.0.lock().unwrap().push((
                draft.via,
                draft.kind,
                draft.actor.clone(),
                draft.was("name").to_owned(),
                draft.text("name").to_owned(),
            ));
            if draft.module != "deals" {
                return Ok(());
            }
            let name = draft.text("name").trim().to_owned();
            if name == "no"
                || draft.text("note") == "no"
                || (draft.kind == WriteKind::Delete && name == "keep")
            {
                return Err(ApiError::forbidden("This portal does not allow that."));
            }
            draft.values.insert("name".into(), json!(name));
            Ok(())
        })
    }
}

async fn harness() -> (Harness, Asked) {
    let asked = Asked::default();
    let h = Harness::with_ext(DEF, true, true, Some(Arc::new(Guard(asked.clone())))).await;
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(member_event("acme", "asha@acme.com", "owner", &["crm"], 1))
        .await;
    (h, asked)
}

#[tokio::test]
async fn the_extension_has_a_say_in_every_generic_write() {
    let (h, asked) = harness().await;
    let asha = sso("asha@acme.com", false);
    let call = async |m: Method, path: &str, body: Option<Value>| {
        h.call(m, &format!("/api/o/acme/m/deals{path}"), body, Some(&asha))
            .await
    };
    let last = || asked.lock().unwrap().last().cloned().unwrap();

    let (s, _) = call(
        Method::POST,
        "",
        Some(json!({ "values": { "name": "no" } })),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, a) = call(
        Method::POST,
        "",
        Some(json!({ "values": { "name": "  Alpha " } })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{a}");
    assert_eq!(
        a["values"]["name"], "Alpha",
        "the extension's value is saved"
    );
    assert_eq!(
        last(),
        (
            Via::Api,
            WriteKind::Create,
            "asha@acme.com".into(),
            String::new(),
            "  Alpha ".into()
        )
    );
    let id = format!("/{}", a["id"].as_str().unwrap());
    let (s, _) = call(
        Method::PUT,
        &id,
        Some(json!({ "version": 1, "values": { "name": "no" } })),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!((last().1, last().3), (WriteKind::Update, "Alpha".into()));
    let before = asked.lock().unwrap().len();
    let (s, _) = call(
        Method::PUT,
        &id,
        Some(json!({ "version": 9, "values": { "name": "no" } })),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "a stale form is a conflict, not a refusal"
    );
    assert_eq!(asked.lock().unwrap().len(), before);
    let (s, r) = call(
        Method::PUT,
        &id,
        Some(json!({ "version": 1, "values": { "name": "keep" } })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (s, _) = call(Method::DELETE, &format!("{id}?version=2"), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, r) = call(
        Method::PUT,
        &id,
        Some(json!({ "version": 2, "values": { "name": "Beta" } })),
    )
    .await;
    assert_eq!(r["version"], 3);
    let (s, _) = call(Method::DELETE, &format!("{id}?version=3"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(Method::POST, &format!("{id}/restore"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(last().1, WriteKind::Restore);

    // The operator's MCP tools.
    let mut mcp = h.mcp().await;
    let refused = mcp
        .call(
            "create_record",
            json!({ "org": "acme", "module": "deals", "values": { "name": "no" }, "reason": "A test" }),
        )
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(last().0, Via::Mcp);

    // Reactions: a refusal skips the reaction and leaves the record alone.
    let invoice = |kind: &str, title: &str, note: &str| {
        Envelope::new(
            kind,
            "finance",
            "acme",
            "asha@acme.com",
            0,
            json!({ "id": "i1", "title": title, "values": { "note": note }, "changed": ["note"] }),
        )
    };
    h.send(invoice("finance.invoices.created", "no", "")).await;
    assert_eq!(last().0, Via::Reaction);
    let deal = async || {
        h.records
            .find_by_source("acme", "deals", "finance.invoices:i1")
            .await
            .unwrap()
    };
    assert!(deal().await.is_none());
    h.send(invoice("finance.invoices.created", " Bill 1 ", ""))
        .await;
    assert_eq!(deal().await.unwrap().values["name"], "Bill 1");
    h.send(invoice("finance.invoices.updated", "Bill 1", "no"))
        .await;
    assert!(
        deal()
            .await
            .unwrap()
            .values
            .get("note")
            .is_none_or(Value::is_null)
    );
    h.send(invoice("finance.invoices.updated", "Bill 1", "paid"))
        .await;
    assert_eq!(deal().await.unwrap().values["note"], "paid");

    // The portal's own code is trusted.
    let before = asked.lock().unwrap().len();
    let mut own = Map::new();
    own.insert("name".into(), json!("no"));
    h.records
        .create("acme", "deals", &own, None, &Actor::person("asha@acme.com"))
        .await
        .unwrap();
    assert_eq!(asked.lock().unwrap().len(), before);
    h.drop().await;
}

#[tokio::test]
async fn the_platform_teams_modules_stay_with_the_platform_team() {
    let (h, _) = harness().await;
    let (asha, root) = (sso("asha@acme.com", false), sso("root@dashapp.cloud", true));
    let body = json!({ "values": { "name": "web-1" } });
    let (s, made) = h
        .call(
            Method::POST,
            "/api/o/acme/m/servers",
            Some(body.clone()),
            Some(&root),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let record = format!("/api/o/acme/m/servers/{}", made["id"].as_str().unwrap());
    for (m, path, body) in [
        (Method::GET, "/api/o/acme/m/servers".to_owned(), None),
        (Method::GET, record.clone(), None),
        (Method::POST, "/api/o/acme/m/servers".to_owned(), Some(body)),
        (Method::DELETE, format!("{record}?version=1"), None),
    ] {
        let (s, r) = h.call(m.clone(), &path, body, Some(&asha)).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "an owner, {m} {path}: {r}");
    }
    let kpis = async |cookie: &str| {
        let (_, r) = h
            .call(
                Method::GET,
                "/api/o/acme/summary?tz=UTC",
                None,
                Some(cookie),
            )
            .await;
        r["kpis"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(kpis(&asha).await, ["deals"]);
    assert_eq!(kpis(&root).await, ["deals", "servers"]);
    h.drop().await;
}

#[tokio::test]
async fn nobody_decides_their_own_request_unless_they_are_alone() {
    let (h, _) = harness().await;
    let db = &h.records.db;
    h.send(member_event("acme", "ravi@acme.com", "member", &["crm"], 1))
        .await;
    assert!(
        may_decide_own(db, "acme", "Asha@acme.com").await.unwrap(),
        "a one-person business has nobody else to ask"
    );
    h.send(member_event("acme", "meera@acme.com", "admin", &["crm"], 1))
        .await;
    assert!(!may_decide_own(db, "acme", "asha@acme.com").await.unwrap());
    h.drop().await;
}

#[tokio::test]
async fn a_record_is_read_live_and_saved_over_its_own_values() {
    let h = Harness::new(DEF, false, false).await;
    let by = "ravi@acme.com";
    let values = |v: Value| v.as_object().cloned().unwrap_or_default();
    let first = values(json!({ "name": "Cafe", "note": "warm" }));
    let deal = writes::create(&h.records, "o1", "deals", first, by).await;
    let deal = deal.unwrap();

    let read = writes::live(&h.records, "o1", "deals", &deal.id)
        .await
        .unwrap();
    assert_eq!(read.values["note"], "warm");
    let other = writes::live(&h.records, "o2", "deals", &deal.id)
        .await
        .unwrap_err();
    assert_eq!(
        (other.status, other.message.as_str()),
        (StatusCode::NOT_FOUND, "Deal not found")
    );

    let set = values(json!({ "note": "won" }));
    let merge = |current, set| writes::save(&h.records, "o1", "deals", current, set, by);
    let saved = merge(&read, set.clone()).await.unwrap();
    assert_eq!(
        (&saved.values["name"], &saved.values["note"]),
        (&json!("Cafe"), &json!("won"))
    );
    let late = merge(&read, set.clone()).await.unwrap_err();
    assert_eq!(late.status, StatusCode::CONFLICT);
    let mut gone = saved.clone();
    gone.id = "0".repeat(24);
    assert_eq!(
        merge(&gone, set).await.unwrap_err().status,
        StatusCode::NOT_FOUND
    );
}

/// Its shared route says who asks; the one beside it stays this portal's own.
struct Lent;

impl Extension for Lent {
    fn routes(self: Arc<Self>) -> axum::Router<crate::http::AppState> {
        use axum::extract::{Path, State};
        use axum::http::HeaderMap;
        async fn who(
            State(s): State<crate::http::AppState>,
            headers: HeaderMap,
            Path(org): Path<String>,
        ) -> ApiResult<axum::Json<Value>> {
            Ok(axum::Json(
                json!({ "email": s.org(&headers, &org).await?.0.email }),
            ))
        }
        let who = axum::routing::get(who).post(who).delete(who);
        axum::Router::new()
            .route("/o/{org}/lent", who.clone())
            .route("/o/{org}/own", who)
    }

    fn shared(&self) -> &'static [&'static str] {
        &["lent"]
    }
}

#[tokio::test]
async fn a_shared_route_answers_the_other_portals_and_nobody_else() {
    let h = Harness::with_ext(DEF, true, false, Some(Arc::new(Lent))).await;
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(member_event("acme", "asha@acme.com", "member", &["crm"], 1))
        .await;
    let asha = sso("asha@acme.com", false);
    let ask = |method: Method, path: &'static str, origin: &'static str, cookie: Option<&str>| {
        let mut req = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .header("origin", origin)
            .header("x-portal-request", "1");
        if let Some(c) = cookie {
            req = req.header("cookie", format!("{}={c}", crate::auth::COOKIE));
        }
        let req = req.body(axum::body::Body::empty()).unwrap();
        tower::ServiceExt::oneshot(h.app.clone(), req)
    };
    const HR: &str = "http://localhost:9101";
    const EVIL: &str = "https://evil.example";
    const LENT: &str = "/api/o/acme/lent";
    const OWN: &str = "/api/o/acme/own";
    let open = "access-control-allow-origin";

    let res = ask(Method::OPTIONS, LENT, HR, None).await.unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(res.headers()[open], HR);
    assert_eq!(res.headers()["access-control-allow-credentials"], "true");
    assert_eq!(res.headers()["access-control-allow-methods"], "GET, POST");

    for method in [Method::GET, Method::POST] {
        let res = ask(method, LENT, HR, Some(&asha)).await.unwrap();
        assert_eq!(
            (res.status(), &res.headers()[open]),
            (StatusCode::OK, &HR.parse().unwrap())
        );
    }
    // Nobody is let in without their own sign-in, and the page may read why.
    let res = ask(Method::POST, LENT, HR, None).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(res.headers().contains_key(open));

    for (method, path, origin) in [
        (Method::DELETE, LENT, HR),
        (Method::POST, OWN, HR),
        (Method::POST, LENT, EVIL),
    ] {
        let res = ask(method, path, origin, Some(&asha)).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{path} {origin}");
    }
    for (path, origin) in [(OWN, HR), (LENT, EVIL)] {
        let res = ask(Method::OPTIONS, path, origin, None).await.unwrap();
        assert!(!res.headers().contains_key(open), "{path} {origin}");
    }
    h.drop().await;
}
