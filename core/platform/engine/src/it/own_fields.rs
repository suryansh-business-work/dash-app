//! The fields an organization adds to a module itself: forms, filters, sheets of columns and other organizations.

use super::{Harness, member_event, org_event, sso};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use serde_json::{Value, json};

const DEF: &str = r#"{
  "id": "crm", "name": "CRM", "description": "Sales.",
  "modules": [{
    "id": "contacts", "name": "Contacts", "singular": "Contact", "description": "People.", "titleField": "name",
    "defaultSort": { "field": "createdAt", "dir": "desc" }, "ownFields": true,
    "fields": [
      { "key": "name", "label": "Name", "type": "text", "required": true, "list": true },
      { "key": "city", "label": "City", "type": "text" }
    ]
  }, {
    "id": "calls", "name": "Calls", "singular": "Call", "description": "Calls.", "titleField": "name",
    "defaultSort": { "field": "createdAt", "dir": "desc" },
    "fields": [{ "key": "name", "label": "Name", "type": "text", "required": true, "list": true },
               { "key": "note", "label": "Note", "type": "text" }]
  }],
  "kpis": [], "widgets": [],
  "sections": [{ "id": "overview", "label": "Overview", "kind": "overview" },
               { "id": "contacts", "label": "Contacts", "kind": "module", "module": "contacts" },
               { "id": "calls", "label": "Calls", "kind": "module", "module": "calls" }]
}"#;

const OWN: &str = "/api/o/acme/own-fields";
const CONTACTS: &str = "/api/o/acme/own-fields/contacts";

async fn harness() -> (Harness, String) {
    let h = Harness::new(DEF, true, true).await;
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(org_event("beta", 1, "Beta")).await;
    for (email, role) in [("asha@acme.com", "owner"), ("ravi@acme.com", "member")] {
        h.send(member_event("acme", email, role, &["crm"], 1)).await;
    }
    h.send(member_event("beta", "bela@beta.com", "owner", &["crm"], 1))
        .await;
    (h, sso("asha@acme.com", false))
}

fn fields() -> Value {
    json!([
        { "label": "Contract no.", "type": "text", "help": "From the paper file", "list": true },
        { "label": "Size", "type": "select", "radio": true, "options": [{ "label": "Small" }, { "label": "Large" }] },
        { "label": "भाषा", "type": "multiselect", "options": [{ "label": "Hindi" }, { "label": "Tamil" }] },
        { "label": "Papers", "type": "file", "multiple": true, "radio": true },
        { "label": "Budget", "type": "currency" },
    ])
}

#[tokio::test]
async fn an_organization_adds_fields_that_work_like_the_others() {
    let (h, asha) = harness().await;
    let ravi = sso("ravi@acme.com", false);
    let call = async |method: Method, path: &str, body: Option<Value>, who: &str| {
        h.call(method, path, body, Some(who)).await
    };

    let (s, all) = call(Method::GET, OWN, None, &asha).await;
    assert_eq!(s, StatusCode::OK, "{all}");
    assert_eq!(
        all["items"].as_array().unwrap().len(),
        1,
        "only modules that allow it"
    );
    assert_eq!(
        (&all["items"][0]["fields"], &all["items"][0]["version"]),
        (&json!([]), &json!(0))
    );
    let body = json!({ "fields": fields(), "version": 0 });
    let (s, _) = call(Method::PUT, CONTACTS, Some(body.clone()), &ravi).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let calls = "/api/o/acme/own-fields/calls";
    let (s, _) = call(Method::PUT, calls, Some(body.clone()), &asha).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, saved) = call(Method::PUT, CONTACTS, Some(body.clone()), &asha).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    let keys: Vec<&str> = saved["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "ownContractNo",
            "ownSize",
            "ownField",
            "ownPapers",
            "ownBudget"
        ]
    );
    assert_eq!(saved["updatedBy"], "asha@acme.com");
    let (s, stale) = call(Method::PUT, CONTACTS, Some(body), &asha).await;
    assert_eq!(
        (s, &stale["current"]["version"]),
        (StatusCode::CONFLICT, &json!(1))
    );

    // The web app gets them with the session, ready to add to the module.
    let (_, session) = call(Method::GET, "/api/session", None, &ravi).await;
    let shown = &session["orgs"][0]["setup"]["fields"]["contacts"];
    assert_eq!(
        (
            &shown[0]["list"],
            &shown[0]["search"],
            &shown[1]["filter"],
            &shown[1]["radio"],
            &shown[4]["currency"]
        ),
        (
            &json!(true),
            &json!(true),
            &json!(true),
            &json!(true),
            &json!("INR")
        )
    );
    assert!(shown[3].get("radio").is_none(), "{shown}");

    // Everyone fills them in; the values are checked, filtered and searched like any other.
    let add = async |who: &str, org: &str, values: Value| {
        let path = format!("/api/o/{org}/m/contacts");
        h.call(
            Method::POST,
            &path,
            Some(json!({ "values": values })),
            Some(who),
        )
        .await
    };
    let (s, wrong) = add(&ravi, "acme", json!({ "name": "A", "ownSize": "huge" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}");
    let values =
        json!({ "name": "A", "ownSize": "large", "ownContractNo": "C-77", "ownField": ["tamil"] });
    let (s, a) = add(&ravi, "acme", values).await;
    assert_eq!(s, StatusCode::CREATED, "{a}");
    assert_eq!(
        add(&ravi, "acme", json!({ "name": "B" })).await.0,
        StatusCode::CREATED
    );
    let bela = sso("bela@beta.com", false);
    let (s, _) = add(&bela, "beta", json!({ "name": "C", "ownSize": "large" })).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "of one organization only"
    );
    for (q, n) in [
        ("f.ownSize=large", 1),
        ("f.ownField=tamil", 1),
        ("q=C-77", 1),
        ("q=nothing", 0),
    ] {
        let path = format!("/api/o/acme/m/contacts?{q}");
        let (_, list) = call(Method::GET, &path, None, &ravi).await;
        assert_eq!(list["total"], n, "{q}: {list}");
    }

    // An old page that does not know the fields leaves them as they are.
    let record = format!("/api/o/acme/m/contacts/{}", a["id"].as_str().unwrap());
    let change = json!({ "values": { "name": "A2", "city": "Pune" }, "version": 1 });
    let (s, b) = call(Method::PUT, &record, Some(change), &ravi).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(
        (&b["values"]["city"], &b["values"]["ownContractNo"]),
        (&json!("Pune"), &json!("C-77"))
    );
    h.drop().await;
}

#[tokio::test]
async fn a_field_in_use_is_hidden_and_an_unused_one_goes() {
    let (h, asha) = harness().await;
    let put = async |fields: &Value, version: i64| {
        let body = json!({ "fields": fields, "version": version });
        h.call(Method::PUT, CONTACTS, Some(body), Some(&asha)).await
    };
    let (_, saved) = put(&fields(), 0).await;
    let values = json!({ "name": "A", "ownContractNo": "C-1", "ownSize": "small" });
    let body = Some(json!({ "values": values }));
    let (s, record) = h
        .call(Method::POST, "/api/o/acme/m/contacts", body, Some(&asha))
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let mut now = saved["fields"].clone();
    for f in now.as_array_mut().unwrap() {
        f.as_object_mut().unwrap().remove("used");
    }

    let mut without = now.clone();
    without.as_array_mut().unwrap().remove(0);
    let (s, no) = put(&without, 1).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(
        no["error"],
        "1 record uses \"Contract no.\": hide it instead of removing it."
    );
    let mut fewer = now.clone();
    fewer[1]["options"] = json!([{ "value": "large", "label": "Large" }, { "label": "Medium" }]);
    let (s, no) = put(&fewer, 1).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(no["error"].as_str().unwrap().contains("\"Small\""), "{no}");

    // Hidden: the web app no longer shows it, records keep it. Unused: gone from every record.
    let mut next = now.clone();
    next[0]["hidden"] = json!(true);
    next[0]["label"] = json!("Old contract no.");
    next.as_array_mut().unwrap().truncate(2);
    let (s, saved) = put(&next, 1).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(
        (&saved["fields"][0]["used"], &saved["fields"][0]["key"]),
        (&json!(1), &json!("ownContractNo"))
    );
    let (_, session) = h.call(Method::GET, "/api/session", None, Some(&asha)).await;
    let shown = session["orgs"][0]["setup"]["fields"]["contacts"].clone();
    assert_eq!(shown.as_array().unwrap().len(), 1, "{shown}");
    let row: Document = h
        .records
        .coll("contacts")
        .find_one(doc! { "_id": record["id"].as_str().unwrap() })
        .await
        .unwrap()
        .unwrap();
    let values = row.get_document("values").unwrap();
    assert_eq!(values.get_str("ownContractNo").unwrap(), "C-1");
    assert!(!values.contains_key("ownBudget"));
    h.drop().await;
}

#[tokio::test]
async fn broken_fields_are_refused_with_a_reason() {
    let (h, asha) = harness().await;
    let refused = async |fields: Value| {
        let body = json!({ "fields": fields, "version": 0 });
        let (s, v) = h.call(Method::PUT, CONTACTS, Some(body), Some(&asha)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        v["fields"].clone()
    };
    let text = |label: &str| json!({ "label": label, "type": "text" });
    let wrong = refused(json!([
        text(" "), text("name"), text("x".repeat(61).as_str()), text("Twice"), text("twice"),
        { "label": "Choice", "type": "select", "options": [{ "label": "One" }] },
        { "label": "Same", "type": "select", "options": [{ "label": "One" }, { "label": "one" }] },
        { "label": "Link", "type": "ref", "help": "h".repeat(201) },
        { "label": "Lost", "type": "text", "key": "ownLost" },
    ]))
    .await;
    for (key, part) in [
        ("fields.0.label", "Give it a name"),
        ("fields.1.label", "already"),
        ("fields.2.label", "60"),
        ("fields.4.label", "already"),
        ("fields.5.options", "at least 2"),
        ("fields.6.options", "already"),
        ("fields.7.type", "another kind"),
        ("fields.7.help", "200"),
        ("fields.8.label", "is gone"),
    ] {
        assert!(
            wrong[key].as_str().is_some_and(|w| w.contains(part)),
            "{key}: {wrong}"
        );
    }
    let many: Vec<Value> = (0..21).map(|n| text(&format!("F{n}"))).collect();
    assert!(
        refused(json!(many)).await["fields"]
            .as_str()
            .unwrap()
            .contains("20")
    );
    let listed: Vec<Value> = (0..5)
        .map(|n| json!({ "label": format!("F{n}"), "type": "text", "list": true }))
        .collect();
    assert!(
        refused(json!(listed)).await["fields"]
            .as_str()
            .unwrap()
            .contains("4 of them")
    );

    // The kind of a field stays, and two fields of one name get keys of their own.
    let body = json!({ "fields": [text("A b"), text("A-B")], "version": 0 });
    let (_, saved) = h.call(Method::PUT, CONTACTS, Some(body), Some(&asha)).await;
    assert_eq!(saved["fields"][1]["key"], "ownAB2");
    let body =
        json!({ "fields": [{ "key": "ownAB", "label": "A b", "type": "number" }], "version": 1 });
    let (_, v) = h.call(Method::PUT, CONTACTS, Some(body), Some(&asha)).await;
    assert!(
        v["fields"]["fields.0.type"]
            .as_str()
            .unwrap()
            .contains("stays"),
        "{v}"
    );
    h.drop().await;
}

#[tokio::test]
async fn an_ai_app_reads_and_saves_own_fields() {
    let (h, _) = harness().await;
    let mut mcp = h.mcp().await;
    let ask = json!({ "org": "acme", "reason": "Track contracts", "confirm": true, "module": "contacts",
        "version": 0, "fields": [{ "label": "Contract no.", "type": "text" }] });
    let saved = mcp.call("save_own_fields", ask.clone()).await.unwrap();
    assert_eq!(saved["fields"][0]["key"], "ownContractNo");
    let got = mcp
        .call("get_own_fields", json!({ "org": "acme" }))
        .await
        .unwrap();
    assert!(got["items"].to_string().contains("ownContractNo"), "{got}");
    let mut wrong = ask;
    wrong["fields"] = json!([{ "nope": 1 }]);
    assert!(mcp.call("save_own_fields", wrong).await.is_err());
    h.drop().await;
}
