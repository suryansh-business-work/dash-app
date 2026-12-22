//! What other portals see and ask of a portal: file events, record actions of workflows, and `private` fields.

use super::{Harness, member_event, org_event};
use crate::events::Envelope;
use crate::testdata::{LINKED, OWNED, SAMPLE};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use serde_json::{Value, json};

const BOSS: &str = "boss@acme.com";
const ASHA: &str = "asha@acme.com";
const RAVI: &str = "ravi@acme.com";

/// The events of one kind waiting to be sent, oldest first.
async fn sent(h: &Harness, kind: &str) -> Vec<Value> {
    let rows: Vec<Document> = h
        .records
        .db
        .collection::<Document>(crate::events::OUTBOX)
        .find(doc! { "routingKey": kind })
        .sort(doc! { "createdAt": 1 })
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    rows.iter()
        .map(|r| serde_json::from_str(r.get_str("body").unwrap()).unwrap())
        .collect()
}

async fn clear(h: &Harness) {
    h.records
        .db
        .collection::<Document>(crate::events::OUTBOX)
        .delete_many(doc! {})
        .await
        .unwrap();
}

/// What the Workflows portal sends for one step.
fn action(values: Value) -> Envelope {
    let id = uuid::Uuid::new_v4().simple().to_string();
    Envelope::new(
        "workflows.record-actions.created",
        "workflows",
        "acme",
        BOSS,
        1,
        json!({ "id": id, "title": "Step 1", "values": values, "changed": [], "source": null }),
    )
}

/// The one answer to `ev`.
async fn answer(h: &Harness, ev: &Envelope) -> Value {
    h.send(ev.clone()).await;
    let portal = &h.records.def.id;
    let source = format!(
        "workflows.record-actions:{}",
        ev.data["id"].as_str().unwrap()
    );
    let mut all: Vec<Value> = sent(h, &format!("{portal}.record-action-results.created"))
        .await
        .into_iter()
        .filter(|e| e["data"]["source"] == json!(source))
        .collect();
    assert_eq!(all.len(), 1, "one answer per request");
    let e = all.remove(0);
    assert_eq!(e["hops"], json!(ev.hops + 1));
    e["data"]["values"].clone()
}

#[tokio::test]
async fn other_portals_hear_about_files() {
    let h = Harness::new(LINKED, false, true).await;
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x20\0\0\0\x10\x08\x06".to_vec();
    let (s, logo) = h
        .upload(
            "/api/o/demo/files?module=teams&field=logo",
            "logo.png",
            &png,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{logo}");
    let id = logo["id"].as_str().unwrap().to_owned();
    let created = sent(&h, "hr.files.created").await;
    assert_eq!(created.len(), 1);
    let v = &created[0]["data"]["values"];
    assert_eq!(created[0]["data"]["id"], json!(id));
    assert_eq!(created[0]["data"]["title"], json!("logo.png"));
    assert_eq!(
        (&v["mime"], &v["size"], &v["width"], &v["height"]),
        (
            &json!("image/png"),
            &json!(png.len()),
            &json!(32),
            &json!(16)
        )
    );
    assert_eq!(
        (&v["module"], &v["field"], &v["record"]),
        (&json!("teams"), &json!("logo"), &Value::Null)
    );
    let url = v["url"].as_str().unwrap();
    assert!(url.ends_with(&format!("/api/o/demo/files/{id}")), "{url}");

    // The record takes it up, then lets it go.
    let (s, team) = h
        .post(
            "/api/o/demo/m/teams",
            json!({ "values": { "name": "Ops", "logo": { "id": id } } }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{team}");
    let (s, _) = h
        .put(
            &format!("/api/o/demo/m/teams/{}", team["id"].as_str().unwrap()),
            json!({ "values": { "name": "Ops", "logo": null }, "version": 1 }),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let moved = sent(&h, "hr.files.updated").await;
    assert_eq!(moved.len(), 2);
    assert_eq!(moved[0]["data"]["values"]["record"], team["id"]);
    assert_eq!(moved[1]["data"]["values"]["record"], Value::Null);

    // Nothing is left to announce, until the Uploads portal asks again.
    assert_eq!(crate::file_events::announce(&h.records).await.unwrap(), 0);
    clear(&h).await;
    let files = h.records.db.collection::<Document>("_files.files");
    let old = DateTime::from_millis(DateTime::now().timestamp_millis() - 120_000);
    files
        .update_many(doc! {}, doc! { "$set": { "uploadDate": old } })
        .await
        .unwrap();
    let ask = |portal: Value| {
        Envelope::new(
            "uploads.sync-requests.created",
            "uploads",
            "demo",
            "",
            0,
            json!({ "id": "s1", "values": { "portal": portal } }),
        )
    };
    h.send(ask(json!("crm"))).await;
    assert!(
        sent(&h, "hr.files.created").await.is_empty(),
        "asked another"
    );
    h.send(ask(Value::Null)).await;
    assert_eq!(sent(&h, "hr.files.created").await.len(), 1);

    // A file nothing uses goes, and others hear that too.
    let later = DateTime::from_millis(DateTime::now().timestamp_millis() + 60_000);
    assert_eq!(crate::files::sweep(&h.records, later).await.unwrap(), 1);
    let gone = sent(&h, "hr.files.deleted").await;
    assert_eq!(gone[0]["data"]["id"], json!(id));
    assert_eq!(gone[0]["data"]["title"], json!("logo.png"));
    h.drop().await;
}

#[tokio::test]
async fn files_of_private_fields_are_kept_quiet() {
    let mut def: Value = serde_json::from_str(LINKED).unwrap();
    let logo = &mut def["modules"][0]["fields"][1];
    assert_eq!(logo["key"], json!("logo"));
    logo["private"] = json!(true);
    let h = Harness::new(&def.to_string(), false, true).await;
    let png = || b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06".to_vec();
    let (_, quiet) = h
        .upload(
            "/api/o/demo/files?module=teams&field=logo",
            "a.png",
            &png(),
            None,
        )
        .await;
    assert!(quiet["id"].is_string());
    assert!(sent(&h, "hr.files.created").await.is_empty());
    // One uploaded without a field was told about; others forget it once it is private.
    let (_, loose) = h.upload("/api/o/demo/files", "b.png", &png(), None).await;
    assert_eq!(sent(&h, "hr.files.created").await.len(), 1);
    let (s, _) = h
        .post(
            "/api/o/demo/m/teams",
            json!({ "values": { "name": "Ops", "logo": { "id": loose["id"] } } }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let gone = sent(&h, "hr.files.deleted").await;
    assert_eq!(gone[0]["data"]["id"], loose["id"]);
    assert_eq!(gone[0]["data"]["values"]["record"], Value::Null);
    h.drop().await;
}

#[tokio::test]
async fn workflows_write_records_as_the_person_they_run_as() {
    let h = Harness::new(SAMPLE, true, true).await;
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(member_event("acme", BOSS, "admin", &[], 1)).await;
    h.send(member_event("acme", RAVI, "member", &["hr"], 1))
        .await;
    let step = |action: &str, record: Value, values: Value| {
        json!({ "status": "queued", "portal": "crm", "module": "deals", "action": action, "record": record,
            "values": values, "person": BOSS, "run": "r1" })
    };

    let make = action(step("create", Value::Null, json!({ "name": "Cafe Blue" })));
    let made = answer(&h, &make).await;
    assert_eq!(made["status"], json!("done"), "{made}");
    assert_eq!(made["before"], Value::Null);
    assert_eq!(
        made["after"]["stage"],
        json!("new"),
        "defaults are filled in"
    );
    let id = made["record"].clone();
    let r = h
        .records
        .get("acme", "deals", id.as_str().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.created_by, BOSS);
    // The same request under another envelope does not make a second record.
    let mut again = make.clone();
    again.id = "other".into();
    h.send(again).await;
    let n = h.records.coll("deals").count_documents(doc! {}).await;
    assert_eq!(n.unwrap(), 1);

    let won = answer(
        &h,
        &action(step("update", id.clone(), json!({ "stage": "won" }))),
    )
    .await;
    assert_eq!(won["before"]["stage"], json!("new"));
    assert_eq!(won["after"]["stage"], json!("won"));
    assert_eq!(won["after"]["name"], json!("Cafe Blue"), "the rest stays");

    // Every refusal is an answer that says why.
    let refused = [
        (
            step("update", id.clone(), json!({ "code": "abc" })),
            "code: Three capitals",
        ),
        (step("update", json!("nope"), json!({})), "does not exist"),
        (step("remove", id.clone(), json!({})), "creates, updates"),
        (step("get", json!("nope"), json!({})), "does not exist"),
        (step("delete", json!("nope"), json!({})), "does not exist"),
    ];
    for (values, why) in refused {
        let v = answer(&h, &action(values)).await;
        assert_eq!(v["status"], json!("failed"));
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    }
    // Reading, deleting and bringing back.
    let got = answer(&h, &action(step("get", id.clone(), json!({})))).await;
    assert_eq!(got["after"]["name"], json!("Cafe Blue"), "{got}");
    assert_eq!(got["before"], Value::Null);
    let mut search = step("find", Value::Null, json!({ "stage": "won" }));
    search["search"] = json!("cafe");
    let found = answer(&h, &action(search.clone())).await;
    assert_eq!(found["after"]["total"], json!(1), "{found}");
    assert_eq!(found["after"]["items"][0]["id"], id);
    search["search"] = json!("zzz");
    let none = answer(&h, &action(search)).await;
    assert_eq!(none["after"]["items"], json!([]));
    let bad = answer(
        &h,
        &action(step("find", Value::Null, json!({ "nope": "x" }))),
    )
    .await;
    assert!(
        bad["error"].as_str().unwrap().contains("Cannot filter"),
        "{bad}"
    );
    let gone = answer(&h, &action(step("delete", id.clone(), json!({})))).await;
    assert_eq!(gone["status"], json!("done"), "{gone}");
    assert_eq!(gone["before"]["name"], json!("Cafe Blue"));
    assert_eq!(gone["after"], Value::Null);
    for read in ["get", "delete"] {
        let v = answer(&h, &action(step(read, id.clone(), json!({})))).await;
        assert!(
            v["error"].as_str().unwrap().contains("does not exist"),
            "{v}"
        );
    }
    let back = answer(&h, &action(step("restore", id.clone(), json!({})))).await;
    assert_eq!(back["after"]["name"], json!("Cafe Blue"), "{back}");
    let again = answer(&h, &action(step("restore", id.clone(), json!({})))).await;
    assert_eq!(again["status"], json!("failed"));
    let mut unknown = step("create", Value::Null, json!({ "name": "X" }));
    unknown["module"] = json!("nope");
    let mut outsider = step("create", Value::Null, json!({ "name": "X" }));
    outsider["person"] = json!(RAVI);
    let mut nobody = step("create", Value::Null, json!({ "name": "X" }));
    nobody["person"] = Value::Null;
    for (values, why) in [
        (unknown, "No such module"),
        (outsider, "cannot open CRM"),
        (nobody, "who it runs as"),
    ] {
        let v = answer(&h, &action(values)).await;
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    }
    let mut admin = step("create", Value::Null, json!({ "name": "By DashApp" }));
    admin["person"] = json!("root@dashapp.cloud");
    admin["platformAdmin"] = json!(true);
    assert_eq!(answer(&h, &action(admin)).await["status"], json!("done"));
    let mut looping = action(step("create", Value::Null, json!({ "name": "Y" })));
    looping.hops = crate::events::MAX_HOPS;
    let v = answer(&h, &looping).await;
    assert!(v["error"].as_str().unwrap().contains("too many workflows"));

    // A step for another portal is not this one's to answer.
    clear(&h).await;
    let mut other = step("create", Value::Null, json!({ "name": "Z" }));
    other["portal"] = json!("hr");
    h.send(action(other)).await;
    assert!(
        sent(&h, "crm.record-action-results.created")
            .await
            .is_empty()
    );
    h.drop().await;
}

#[tokio::test]
async fn workflows_keep_to_owners_closed_modules_and_private_fields() {
    let mut def: Value = serde_json::from_str(OWNED).unwrap();
    def["modules"][0]["fields"][2]["private"] = json!(true);
    let mut closed = def["modules"][0].clone();
    closed["id"] = json!("slips");
    closed["name"] = json!("Slips");
    closed["writes"] = json!("extension");
    def["modules"].as_array_mut().unwrap().push(closed);
    let h = Harness::new(&def.to_string(), true, true).await;
    h.send(org_event("acme", 1, "Acme")).await;
    for (who, role) in [(BOSS, "admin"), (ASHA, "member"), (RAVI, "member")] {
        h.send(member_event("acme", who, role, &["employee"], 1))
            .await;
    }
    let step = |who: &str, module: &str, record: Value, values: Value| {
        let kind = if record.is_null() { "create" } else { "update" };
        action(
            json!({ "portal": "employee", "module": module, "action": kind, "record": record, "values": values, "person": who }),
        )
    };
    let claim = json!({ "title": "Taxi", "employee": RAVI, "amount": 300 });
    let mine = answer(&h, &step(ASHA, "claims", Value::Null, claim.clone())).await;
    assert_eq!(mine["after"]["employee"], json!(ASHA), "{mine}");
    assert!(mine["after"].get("amount").is_none(), "private stays here");
    let id = mine["record"].clone();
    let change = json!({ "title": "Cab" });
    let v = answer(&h, &step(RAVI, "claims", id.clone(), change.clone())).await;
    assert!(v["error"].as_str().unwrap().contains("does not exist"));
    let v = answer(&h, &step(BOSS, "claims", id, change)).await;
    assert_eq!(v["after"]["title"], json!("Cab"));
    let v = answer(&h, &step(BOSS, "slips", Value::Null, claim)).await;
    assert_eq!(v["status"], json!("failed"));
    assert!(v["error"].as_str().unwrap().contains("own actions"), "{v}");
    h.drop().await;
}

#[tokio::test]
async fn mcp_never_shows_private_fields() {
    let mut def: Value = serde_json::from_str(SAMPLE).unwrap();
    let fields = def["modules"][0]["fields"].as_array_mut().unwrap();
    fields[2]["private"] = json!(true);
    fields[3]["private"] = json!(true);
    fields[3]["search"] = json!(true);
    let h = Harness::new(&def.to_string(), false, false).await;
    let mut mcp = h.mcp().await;
    let values = json!({ "name": "Cafe", "value": 900, "code": "ABC" });
    let made = mcp
        .call(
            "create_record",
            json!({ "org": "demo", "module": "deals", "values": values, "reason": "Asked to" }),
        )
        .await
        .unwrap();
    let hides = |r: &Value| {
        assert_eq!(r["hidden"], json!(["value", "code"]), "{r}");
        assert_eq!(r["values"], json!({ "name": "Cafe", "stage": "new" }));
    };
    hides(&made);
    let one = json!({ "org": "demo", "module": "deals", "id": made["id"] });
    hides(&mcp.call("get_record", one).await.unwrap());
    let list = |q: Value| json!({ "org": "demo", "module": "deals", "q": q });
    let all = mcp.call("list_records", list(Value::Null)).await.unwrap();
    hides(&all["items"][0]);
    // Nor can they be guessed at by searching.
    let guess = mcp.call("list_records", list(json!("ABC"))).await.unwrap();
    assert_eq!(guess["total"], json!(0));
    let d = mcp.call("describe_portal", json!({})).await.unwrap();
    assert!(d["modules"][0]["fields"][2]["private"].is_string());
    // The portal's own page still shows them.
    let (_, page) = h.get("/api/o/demo/m/deals?q=ABC").await;
    assert_eq!(page["items"][0]["values"]["value"], json!(900.0));
    h.drop().await;
}
