//! Members who only read or only open some pages, and the tours a person took.

use super::{Harness, member_event, org_event, sso};
use crate::events::Envelope;
use crate::testdata::LINKED;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const NO: StatusCode = StatusCode::FORBIDDEN;

struct World {
    h: Harness,
    asha: String,
    ravi: String,
}

/// Teams and the people in them, and a page of the portal's own that names its routes.
async fn world() -> World {
    let def = LINKED.replacen(
        r#""sections": ["#,
        r#""tours": [{ "id": "teams", "title": "Teams", "steps": [{ "section": "teams", "title": "Teams", "text": "All of them." }] }],
           "sections": ["#,
        1,
    );
    let mut def: Value = serde_json::from_str(&def).unwrap();
    let pages = def["sections"].as_array_mut().unwrap();
    pages[2]["waiting"] = json!("people");
    pages.push(json!({ "id": "report", "label": "Report", "kind": "custom", "paths": ["ai/usage", "POST ai/prompts/{key}/preview"] }));
    pages.push(json!({ "id": "secret", "label": "Secret", "kind": "custom" }));
    let h = Harness::new(&def.to_string(), true, true).await;
    h.send(org_event("acme", 1, "Acme")).await;
    for (email, role) in [("asha@acme.com", "owner"), ("ravi@acme.com", "member")] {
        h.send(member_event("acme", email, role, &["hr"], 1)).await;
    }
    World {
        h,
        asha: sso("asha@acme.com", false),
        ravi: sso("ravi@acme.com", false),
    }
}

impl World {
    async fn call(&self, who: &str, m: Method, path: &str, body: Value) -> (StatusCode, Value) {
        let path = format!("/api/o/acme/{path}");
        let body = (m != Method::GET).then_some(body);
        self.h.call(m, &path, body, Some(who)).await
    }

    async fn ravi(&self, m: Method, path: &str) -> StatusCode {
        self.call(&self.ravi, m, path, json!({})).await.0
    }

    async fn limit(&self, email: &str, limits: Value) -> StatusCode {
        let path = format!("access/{email}");
        self.call(&self.asha, Method::PUT, &path, limits).await.0
    }
}

#[tokio::test]
async fn a_member_may_only_read() {
    let w = world().await;
    let deal = json!({ "values": { "name": "Big deal" } });
    let made = w.call(&w.ravi, Method::POST, "m/teams", deal.clone()).await;
    assert_eq!(made.0, StatusCode::CREATED, "{}", made.1);
    let one = format!("m/teams/{}", made.1["id"].as_str().unwrap());

    assert_eq!(
        w.limit("Ravi@acme.com", json!({ "readOnly": true })).await,
        OK
    );
    for (m, path) in [
        (Method::POST, "m/teams"),
        (Method::POST, "m/t%65ams"),
        (Method::DELETE, &one),
        (Method::POST, "bulk-delete/teams"),
        (Method::PUT, "access/ravi@acme.com"),
    ] {
        assert_eq!(w.ravi(m.clone(), path).await, NO, "{m} {path}");
    }
    assert_eq!(w.ravi(Method::GET, &one).await, OK);
    // What is only theirs, and a question that changes nothing.
    let own = w.call(
        &w.ravi,
        Method::PUT,
        "language",
        json!({ "language": null }),
    );
    assert_eq!(own.await.0, OK);
    assert_ne!(w.ravi(Method::POST, "ai/prompts/x/preview").await, NO);

    let session = w.h.call(Method::GET, "/api/session", None, Some(&w.ravi));
    let limits = &session.await.1["orgs"][0]["limits"];
    assert_eq!(*limits, json!({ "readOnly": true, "pages": null }));
    let told = w.h.told("hr.member-access.updated").await;
    assert_eq!(told[0]["email"], "ravi@acme.com");

    // An admin since: no limits. And lifting them.
    w.h.send(member_event("acme", "ravi@acme.com", "admin", &["hr"], 2))
        .await;
    assert_eq!(
        w.call(&w.ravi, Method::GET, "access", json!({})).await.0,
        OK
    );
    w.h.send(member_event("acme", "ravi@acme.com", "member", &["hr"], 3))
        .await;
    assert_eq!(w.ravi(Method::DELETE, &one).await, NO);
    assert_eq!(w.limit("ravi@acme.com", json!({})).await, OK);
    let again = json!({ "values": { "name": "Another" } });
    let made = w.call(&w.ravi, Method::POST, "m/teams", again).await;
    assert_eq!(made.0, StatusCode::CREATED);
    w.h.drop().await;
}

#[tokio::test]
async fn a_member_opens_only_their_pages() {
    let w = world().await;
    for (email, limits, code) in [
        ("asha@acme.com", json!({ "readOnly": true }), 400),
        ("eve@acme.com", json!({ "readOnly": true }), 404),
        ("ravi@acme.com", json!({ "pages": [] }), 400),
        ("ravi@acme.com", json!({ "pages": ["secret"] }), 400),
        ("ravi@acme.com", json!({ "pages": ["teams"] }), 200),
    ] {
        assert_eq!(w.limit(email, limits).await.as_u16(), code, "{email}");
    }
    let (_, all) = w.call(&w.asha, Method::GET, "access", json!({})).await;
    let pages = all["pages"].as_array().unwrap().iter();
    let pages: Vec<&str> = pages.map(|p| p["id"].as_str().unwrap()).collect();
    assert!(
        pages.contains(&"report") && !pages.contains(&"secret"),
        "{pages:?}"
    );
    let ravi = &all["people"].as_array().unwrap()[1];
    assert_eq!(ravi["limits"]["pages"], json!(["teams"]));

    for (path, code) in [
        ("m/teams", OK),
        // Teams have no board, but theirs to ask.
        ("m/teams/board", StatusCode::BAD_REQUEST),
        ("changes/teams", OK),
        ("staff", OK),
        ("jobs", OK),
        ("m/employees", NO),
        ("m/%65mployees", NO),
        ("changes/employees", NO),
        ("summary", NO),
        ("ai/usage", NO),
        ("links", NO),
        ("access", NO),
    ] {
        assert_eq!(w.ravi(Method::GET, path).await, code, "{path}");
    }
    let pages = json!({ "pages": ["overview", "report"] });
    assert_eq!(w.limit("ravi@acme.com", pages).await, OK);
    assert_eq!(w.ravi(Method::GET, "summary").await, OK);
    assert_ne!(w.ravi(Method::GET, "ai/usage").await, NO);
    assert_eq!(w.ravi(Method::GET, "m/teams").await, NO);
    w.h.drop().await;
}

#[tokio::test]
async fn the_menu_says_how_much_waits_on_the_pages_a_person_may_open() {
    let w = world().await;
    let counts = async |who: &str| {
        let today = "waiting?today=2026-12-12";
        w.call(who, Method::GET, today, json!({})).await
    };
    assert_eq!(counts(&w.asha).await, (OK, json!({})), "nothing waits");
    let team = json!({ "values": { "name": "Sales" } });
    let (_, team) = w.call(&w.asha, Method::POST, "m/teams", team).await;
    let person =
        json!({ "values": { "name": "Mia", "email": "mia@acme.com", "team": team["id"] } });
    let made = w.call(&w.asha, Method::POST, "m/employees", person).await;
    assert_eq!(made.0, StatusCode::CREATED, "{}", made.1);
    assert_eq!(counts(&w.asha).await.1, json!({ "employees": 1 }));
    assert_eq!(counts(&w.ravi).await.1, json!({ "employees": 1 }));

    assert_eq!(
        w.limit("ravi@acme.com", json!({ "pages": ["teams"] }))
            .await,
        OK
    );
    assert_eq!(counts(&w.ravi).await, (OK, json!({})), "not their page");
    let wrong = w.ravi(Method::GET, "waiting?today=soon").await;
    assert_eq!(wrong, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

#[tokio::test]
async fn ai_apps_go_no_further_than_their_person() {
    let w = world().await;
    let everyone = json!({ "settings": [{ "org": "acme", "who": "everyone", "version": 1 }] });
    w.h.send(super::mcp_people::access(everyone)).await;
    let mut asha = w.h.mcp_as("acme", "asha@acme.com", true).await;
    let mut ask = json!({ "email": "ravi@acme.com", "readOnly": true, "pages": ["teams"], "reason": "Only looks at teams" });
    assert!(
        asha.call("set_member_access", ask.clone()).await.is_err(),
        "ask first"
    );
    ask["confirm"] = json!(true);
    asha.call("set_member_access", ask).await.unwrap();
    let all = asha
        .call("list_member_access", json!({ "q": "ravi" }))
        .await;
    assert_eq!(all.unwrap()["people"][0]["limits"]["readOnly"], true);

    let mut ravi = w.h.mcp_as("acme", "ravi@acme.com", true).await;
    let mine = |module: &str| json!({ "module": module });
    ravi.call("list_records", mine("teams")).await.unwrap();
    ravi.call("list_jobs", json!({})).await.unwrap();
    for (tool, args) in [
        ("list_records", mine("employees")),
        ("record_changes", mine("employees")),
        ("summary", json!({})),
        (
            "create_record",
            json!({ "module": "teams", "values": { "name": "X" }, "reason": "A new deal" }),
        ),
    ] {
        assert!(ravi.call(tool, args).await.is_err(), "{tool}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_tour_is_offered_once_in_every_portal() {
    let w = world().await;
    let path = |id: &str| format!("/api/tours/{id}");
    let mut codes = Vec::new();
    for id in ["start", "teams", "nothing"] {
        codes.push(
            w.h.call(Method::PUT, &path(id), Some(json!({})), Some(&w.ravi))
                .await
                .0
                .as_u16(),
        );
    }
    assert_eq!(codes, [204, 204, 404]);
    let seen = async |who: &str| {
        let s = w.h.call(Method::GET, "/api/session", None, Some(who)).await;
        s.1["tours"].clone()
    };
    assert_eq!(seen(&w.ravi).await, json!(["start", "teams"]));
    assert_eq!(seen(&w.asha).await, json!([]));
    assert_eq!(
        w.h.told("hr.tours-seen.updated").await.len(),
        1,
        "only the one all portals have"
    );
    let data = json!({ "email": "Asha@acme.com", "title": "asha@acme.com" });
    w.h.send(Envelope::new(
        "crm.tours-seen.updated",
        "crm",
        "",
        "asha@acme.com",
        0,
        data,
    ))
    .await;
    assert_eq!(seen(&w.asha).await, json!(["start"]));
    w.h.drop().await;
}

#[tokio::test]
async fn a_role_from_admin_lets_a_member_only_read() {
    let w = world().await;
    let told = |at: &str, readers: Value| {
        let data = json!({ "title": "Roles", "values": { "readers": readers } });
        let mut ev = Envelope::new("admin.role-readers.snapshot", "admin", "acme", "", 0, data);
        at.clone_into(&mut ev.occurred_at);
        ev
    };
    let both = json!({ "hr": ["Ravi@acme.com", "asha@acme.com"], "crm": ["x@acme.com"] });
    w.h.send(told("2026-12-02T10:00:00.000Z", both)).await;
    assert_eq!(w.ravi(Method::POST, "m/teams").await, NO);
    assert_eq!(w.ravi(Method::GET, "m/teams").await, OK);
    let team = json!({ "values": { "name": "Owners" } });
    let made = w.call(&w.asha, Method::POST, "m/teams", team).await;
    assert_eq!(made.0, StatusCode::CREATED, "an owner is never limited");
    let (_, list) = w.call(&w.asha, Method::GET, "access", json!({})).await;
    let people = list["people"].as_array().unwrap().iter();
    let by_role: Vec<_> = people.map(|p| (&p["role"], &p["byRole"])).collect();
    assert!(by_role.contains(&(&json!("owner"), &json!(false))));
    assert!(by_role.contains(&(&json!("member"), &json!(true))));

    // The pages somebody gave stay when the role goes, and an older word changes nothing.
    assert_eq!(
        w.limit("ravi@acme.com", json!({ "pages": ["teams"] }))
            .await,
        OK
    );
    assert_eq!(w.ravi(Method::POST, "m/teams").await, NO);
    w.h.send(told("2026-12-03T10:00:00.000Z", json!({}))).await;
    w.h.send(told(
        "2026-12-01T10:00:00.000Z",
        json!({ "hr": ["ravi@acme.com"] }),
    ))
    .await;
    let (s, me) = w
        .call(
            &w.ravi,
            Method::POST,
            "m/teams",
            json!({ "values": { "name": "Ours" } }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{me}");
}

#[tokio::test]
async fn a_role_from_admin_makes_a_member_run_a_portal_that_has_managers() {
    for runs in [true, false] {
        let mut def: Value = serde_json::from_str(LINKED).unwrap();
        def["roleManagers"] = json!(runs);
        let h = Harness::new(&def.to_string(), true, true).await;
        h.send(org_event("acme", 1, "Acme")).await;
        for (email, role, portals) in [
            ("asha@acme.com", "owner", vec!["hr"]),
            ("ravi@acme.com", "member", vec!["hr"]),
            ("nia@acme.com", "member", vec![]),
        ] {
            h.send(member_event("acme", email, role, &portals, 1)).await;
        }
        let ravi = sso("ravi@acme.com", false);
        let role = async |who: &str| {
            let (_, v) = h.call(Method::GET, "/api/session", None, Some(who)).await;
            v["orgs"][0]["role"].clone()
        };
        let told = |at: &str, managers: Value| {
            let data =
                json!({ "title": "Roles", "values": { "readers": {}, "managers": managers } });
            let mut ev = Envelope::new("admin.role-readers.snapshot", "admin", "acme", "", 0, data);
            at.clone_into(&mut ev.occurred_at);
            ev
        };
        assert_eq!(role(&ravi).await, "member");
        let all = json!({ "hr": ["Ravi@acme.com", "asha@acme.com", "nia@acme.com"], "crm": ["x@acme.com"] });
        h.send(told("2026-12-02T10:00:00.000Z", all)).await;
        let expected = if runs { "manager" } else { "member" };
        assert_eq!(role(&ravi).await, expected);
        assert_eq!(role(&sso("asha@acme.com", false)).await, "owner");
        let nia = role(&sso("nia@acme.com", false)).await;
        assert_eq!(nia, Value::Null, "the portal still has to be theirs");
        let get = async |path: &str| {
            let path = format!("/api/o/acme/{path}");
            h.call(Method::GET, &path, None, Some(&ravi)).await.0
        };
        assert_eq!(get("lists").await, if runs { OK } else { NO });
        assert_eq!(
            get("access").await,
            NO,
            "who may do what is not theirs to say"
        );
        for (who, yes) in [
            ("ravi@acme.com", runs),
            ("asha@acme.com", true),
            ("x@x.co", false),
        ] {
            let answer = crate::tenancy::runs(&h.records.db, "acme", who).await;
            assert_eq!(answer.unwrap(), yes, "{who}");
        }
        // The role goes, and so does what it gave.
        h.send(told("2026-12-03T10:00:00.000Z", json!({}))).await;
        assert_eq!(role(&ravi).await, "member");
        h.drop().await;
    }
}
