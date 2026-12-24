//! The IT register end to end: devices and seats go to people and come back, requests are decided and carried out,
//! and the desk shows who starts, who leaves, what ends and what it costs.

use crate::clock::today;
use crate::tests::{ORG, World, world_with};
use crate::{Tech, it, it_desk};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const OWNER: &str = "olga@acme.com";
const DEV: &str = "dev@acme.com";

impl World {
    /// Saves a record the way the ordinary form does.
    async fn form(&self, who: &str, module: &str, values: Value) -> (StatusCode, Value) {
        let path = format!("/api/o/{ORG}/m/{module}");
        let body = Some(json!({ "values": values }));
        self.h.call(Method::POST, &path, body, Some(who)).await
    }

    async fn made(&self, module: &str, values: Value) -> String {
        let (status, v) = self.form(&self.owner, module, values).await;
        assert_eq!(status, StatusCode::CREATED, "{module}: {v}");
        v["id"].as_str().unwrap().to_owned()
    }

    async fn it(&self, who: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::POST, &format!("/it{path}"), Some(body))
            .await
    }

    async fn look(&self, who: &str, path: &str) -> Value {
        let (status, v) = self
            .call(who, Method::GET, &format!("/it{path}"), None)
            .await;
        assert_eq!(status, StatusCode::OK, "{path}: {v}");
        v
    }

    async fn employee(&self, id: &str, values: Value) {
        let data =
            json!({ "id": id, "title": "x", "values": values, "changed": [], "source": null });
        let kind = "hr.employees.updated";
        self.h
            .send(Envelope::new(kind, "hr", ORG, "hr@acme.com", 1, data))
            .await;
    }

    /// The letters that went to an address.
    async fn wrote(&self, to: &str) -> Vec<String> {
        let all = self.letters().await;
        let all = all.iter().filter(|l| l["values"]["email"] == to);
        all.map(Value::to_string).collect()
    }
}

async fn world() -> World {
    world_with(Tech::default(), true).await
}

#[tokio::test]
async fn a_device_has_one_holder_and_a_past() {
    let w = world().await;
    let laptop = json!({ "tag": "LAP-1", "name": "Laptop 14", "kind": "laptop", "status": "in-stock", "currency": "inr", "holder": "x@acme.com" });
    let id = w.made(it::ASSETS, laptop.clone()).await;
    let mut wrong = laptop.clone();
    wrong["tag"] = json!("LAP-2");
    wrong["status"] = json!("assigned");
    let (s, _) = w.form(&w.owner, it::ASSETS, wrong.clone()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "nobody was chosen");
    wrong["status"] = json!("in-stock");
    wrong["cost"] = json!(-1);
    let (s, _) = w.form(&w.owner, it::ASSETS, wrong).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let give = |person: &str| json!({ "module": it::ASSETS, "item": id, "person": person, "note": "With charger" });
    assert_eq!(
        w.it(&w.dev, "/give", give("nobody")).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (s, v) = w.it(&w.dev, "/give", give(DEV)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let held = v["holding"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        w.it(&w.dev, "/give", give(DEV)).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        w.it(&w.dev, "/give", give(OWNER)).await.0,
        StatusCode::CONFLICT
    );

    // The form neither changes who has it nor puts it back in stock, and it cannot be deleted now.
    let path = format!("/api/o/{ORG}/m/{}/{id}", it::ASSETS);
    let (_, now) = w.h.call(Method::GET, &path, None, Some(&w.dev)).await;
    assert_eq!(now["values"]["holder"], DEV);
    let mut values = now["values"].clone();
    values["status"] = json!("in-stock");
    let body = json!({ "version": now["version"], "values": values });
    let (s, _) = w.h.call(Method::PUT, &path, Some(body), Some(&w.dev)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let gone = format!("{path}?version={}", now["version"]);
    let (s, _) = w.h.call(Method::DELETE, &gone, None, Some(&w.owner)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let end = format!("/holdings/{held}/end");
    assert_eq!(
        w.it(&w.dev, &end, json!({ "status": "sold" })).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (s, v) = w
        .it(
            &w.dev,
            &end,
            json!({ "status": "repair", "note": "Broken key" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(w.it(&w.dev, &end, json!({})).await.0, StatusCode::CONFLICT);
    let v = w.look(&w.dev, &format!("/items/{}/{id}", it::ASSETS)).await;
    assert_eq!(v["record"]["values"]["status"], "repair");
    assert_eq!(v["record"]["values"]["holder"], Value::Null);
    assert_eq!(v["holdings"][0]["values"]["endNote"], "Broken key");
    assert_eq!(v["canManage"], false);
    let (s, _) = w
        .call(&w.dev, Method::GET, &format!("/it/items/issues/{id}"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let nothing = json!({ "module": "issues", "item": id, "person": DEV });
    assert_eq!(
        w.it(&w.owner, "/give", nothing).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_licence_gives_no_more_than_its_seats() {
    let w = world().await;
    let figma = json!({ "name": "Figma", "vendor": "Figma", "seats": 1, "cost": 1200, "currency": "usd", "cycle": "yearly", "status": "active", "renewsOn": add_days(&today(), 10), "used": 9 });
    let id = w.made(it::LICENCES, figma.clone()).await;
    let mut half = figma.clone();
    half["name"] = json!("Half");
    half["seats"] = json!(1.5);
    assert_eq!(
        w.form(&w.owner, it::LICENCES, half).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let give = |person: &str| json!({ "module": it::LICENCES, "item": id, "person": person });
    let (s, v) = w.it(&w.dev, "/give", give(DEV)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let held = v["holding"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        w.it(&w.dev, "/give", give(OWNER)).await.0,
        StatusCode::CONFLICT
    );
    let mut past = give(OWNER);
    past["endsOn"] = json!("2020-01-01");
    assert_eq!(
        w.it(&w.dev, "/give", past).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let v = w.look(&w.dev, "/desk").await;
    assert_eq!(
        v["costs"]["months"],
        json!([{ "currency": "usd", "cost": 100.0 }])
    );
    assert_eq!(v["ending"][0]["name"], "Figma");
    assert_eq!(v["ending"][0]["note"], Value::Null, "the only seat is used");
    assert_eq!(
        w.it(&w.dev, &format!("/holdings/{held}/end"), json!({}))
            .await
            .0,
        StatusCode::OK
    );
    let v = w.look(&w.dev, "/desk").await;
    assert_eq!(v["ending"][0]["note"], "1 seats are unused.");

    // The day's email names it once, however often the round runs.
    it_desk::sweep(&w.h.records).await.unwrap();
    it_desk::sweep(&w.h.records).await.unwrap();
    let said = w.wrote(OWNER).await;
    assert_eq!(
        said.iter()
            .filter(|l| l.contains("Figma (licence)"))
            .count(),
        1
    );
    // A cancelled licence is given to nobody.
    let mut over = figma;
    over["name"] = json!("Old tool");
    over["status"] = json!("cancelled");
    let old = w.made(it::LICENCES, over).await;
    let give = json!({ "module": it::LICENCES, "item": old, "person": DEV });
    assert_eq!(w.it(&w.dev, "/give", give).await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn access_is_asked_decided_given_and_ends() {
    let w = world().await;
    let app = w
        .made(
            it::APPS,
            json!({ "name": "GitHub", "owner": "it@acme.com", "forEveryone": true }),
        )
        .await;
    let ask = |kind: &str| json!({ "kind": kind, "application": app, "person": DEV, "role": "editor", "reason": "New project", "status": "done", "decidedBy": OWNER });
    let (s, r) = w.form(&w.dev, it::ACCESS, ask("access")).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let v = &r["values"];
    assert_eq!(
        (&v["status"], &v["decidedBy"]),
        (&json!("requested"), &Value::Null)
    );
    assert_eq!(v["title"], format!("Access to GitHub for {DEV}"));
    let path = format!("/requests/{}/{}", it::ACCESS, r["id"].as_str().unwrap());
    let to = |to: &str| json!({ "to": to, "note": "" });
    assert_eq!(
        w.it(&w.dev, &path, to("approved")).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.it(&w.owner, &path, to("done")).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        w.it(&w.owner, &path, to("rejected")).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        w.it(&w.owner, &path, to("approved")).await.0,
        StatusCode::OK
    );
    let (s, v) = w.it(&w.owner, &path, to("done")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let said = w.wrote(DEV).await;
    assert!(said.iter().any(|l| l.contains("was approved")), "{said:?}");

    // What was decided cannot be edited or deleted; the ordinary give is for owners and admins here.
    let record = format!(
        "/api/o/{ORG}/m/{}/{}",
        it::ACCESS,
        r["id"].as_str().unwrap()
    );
    let (_, now) = w.h.call(Method::GET, &record, None, Some(&w.owner)).await;
    let body = json!({ "version": now["version"], "values": now["values"] });
    let (s, _) =
        w.h.call(Method::PUT, &record, Some(body), Some(&w.owner))
            .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) =
        w.h.call(
            Method::DELETE,
            &format!("{record}?version={}", now["version"]),
            None,
            Some(&w.owner),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let give = json!({ "module": it::APPS, "item": app, "person": OWNER });
    assert_eq!(w.it(&w.dev, "/give", give).await.0, StatusCode::FORBIDDEN);

    let v = w.look(&w.dev, &format!("/person?email={DEV}")).await;
    let held = v["holdings"][0].clone();
    assert_eq!(
        (&held["values"]["title"], &held["values"]["role"]),
        (&json!("GitHub"), &json!("editor"))
    );
    assert_eq!(v["requests"][0]["status"], "done");
    let end = format!("/holdings/{}/end", held["id"].as_str().unwrap());
    assert_eq!(w.it(&w.dev, &end, json!({})).await.0, StatusCode::FORBIDDEN);

    // A new password changes nothing, another role replaces the old one, and taking away ends it.
    for (kind, open) in [("password", 1), ("role", 1), ("remove", 0)] {
        let mut wanted = ask(kind);
        wanted["role"] = json!(kind);
        let (_, r) = w.form(&w.dev, it::ACCESS, wanted).await;
        let path = format!("/requests/{}/{}", it::ACCESS, r["id"].as_str().unwrap());
        for step in ["approved", "done"] {
            assert_eq!(
                w.it(&w.owner, &path, to(step)).await.0,
                StatusCode::OK,
                "{kind} {step}"
            );
        }
        let v = w.look(&w.dev, &format!("/person?email={DEV}")).await;
        let all = v["holdings"].as_array().unwrap();
        let now: Vec<&Value> = all
            .iter()
            .filter(|h| h["values"]["endedAt"].is_null())
            .collect();
        assert_eq!(now.len(), open, "{kind}");
        if kind == "role" {
            assert_eq!(now[0]["values"]["role"], "role");
        }
    }

    // Access with a last day ends by itself after it, and the application's owner hears of it.
    let past = json!({ "title": "GitHub", "kind": "access", "item": app, "person": DEV, "since": "2026-01-01T00:00:00Z", "endsOn": "2026-01-02" });
    w.seed(it::HOLDINGS, past).await;
    it_desk::sweep(&w.h.records).await.unwrap();
    assert!(
        w.wrote("it@acme.com")
            .await
            .iter()
            .any(|l| l.contains("Take it away"))
    );
    let v = w.look(&w.dev, &format!("/person?email={DEV}")).await;
    assert!(
        v["holdings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|h| !h["values"]["endedAt"].is_null())
    );
    let (s, _) = w
        .call(&w.dev, Method::GET, "/it/person?email=x", None)
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let mut late = ask("access");
    late["until"] = json!("2020-01-01");
    assert_eq!(
        w.form(&w.dev, it::ACCESS, late).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn purchases_and_changes_go_their_own_way() {
    let w = world().await;
    let (_, r) = w.form(&w.dev, it::PURCHASES, json!({ "title": "Two monitors", "kind": "hardware", "quantity": 2, "currency": "inr" })).await;
    let id = r["id"].as_str().unwrap().to_owned();
    // The people who decide are told, once.
    let created = json!({ "id": id, "title": "Two monitors", "values": r["values"], "changed": [], "source": null });
    for _ in 0..2 {
        let ev = Envelope::new(
            "tech.it-purchases.created",
            "tech",
            ORG,
            DEV,
            1,
            created.clone(),
        );
        it_desk::heard(&w.h.records, &ev).await.unwrap();
    }
    assert_eq!(
        w.wrote(OWNER)
            .await
            .iter()
            .filter(|l| l.contains("IT request"))
            .count(),
        1
    );
    let path = format!("/requests/{}/{id}", it::PURCHASES);
    for (who, to) in [
        (&w.owner, "approved"),
        (&w.owner, "ordered"),
        (&w.dev, "received"),
    ] {
        let (s, v) = w.it(who, &path, json!({ "to": to })).await;
        assert_eq!(s, StatusCode::OK, "{to}: {v}");
    }
    let none = json!({ "title": "Air", "kind": "hardware", "quantity": 0, "currency": "inr" });
    assert_eq!(
        w.form(&w.dev, it::PURCHASES, none).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let change = |kind: &str| json!({ "title": "New database", "kind": kind, "risk": "high", "environment": "production", "plan": "Move", "rollbackPlan": "Move back" });
    let (_, usual) = w.form(&w.dev, it::CHANGES, change("standard")).await;
    assert_eq!(usual["values"]["status"], "approved", "agreed in advance");
    let path = format!(
        "/requests/{}/{}",
        it::CHANGES,
        usual["id"].as_str().unwrap()
    );
    assert_eq!(
        w.it(&w.dev, &path, json!({ "to": "rolled-back" })).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        w.it(
            &w.dev,
            &path,
            json!({ "to": "rolled-back", "note": "Too slow" })
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, sudden) = w.form(&w.dev, it::CHANGES, change("emergency")).await;
    let v = w.look(&w.dev, "/desk").await;
    assert_eq!(v["waiting"][0]["urgent"], true);
    let path = format!(
        "/requests/{}/{}",
        it::CHANGES,
        sudden["id"].as_str().unwrap()
    );
    assert_eq!(
        w.it(&w.dev, &path, json!({ "to": "withdrawn" })).await.0,
        StatusCode::OK
    );
    assert_eq!(
        w.it(&w.dev, "/requests/issues/x", json!({ "to": "done" }))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn new_people_get_what_they_need_and_leavers_give_it_back() {
    let w = world().await;
    let app = w
        .made(it::APPS, json!({ "name": "Mail", "forEveryone": true }))
        .await;
    w.made(it::APPS, json!({ "name": "Rarely used" })).await;
    let soon = add_days(&today(), 5);
    w.employee(
        "e1",
        json!({ "name": "Nia", "email": "Nia@acme.com", "status": "onboarding", "joinDate": soon }),
    )
    .await;
    w.employee(
        "e2",
        json!({ "name": "Lee", "email": "lee@acme.com", "status": "on-notice", "exitDate": soon }),
    )
    .await;
    w.employee("e3", json!({ "name": "Old", "email": "old@acme.com", "status": "exited", "exitDate": "2020-01-01" })).await;
    w.employee("e4", json!({ "name": "None", "email": "" }))
        .await;
    let v = w.look(&w.dev, "/desk").await;
    assert_eq!(v["joiners"][0]["missing"], json!(["Mail"]));
    assert_eq!(
        v["leavers"].as_array().unwrap().len(),
        1,
        "who left long ago with nothing is not shown"
    );

    let v = w.look(&w.dev, "/people").await;
    let nia = json!({ "email": "nia@acme.com", "name": "Nia" });
    let all = v["items"].as_array().unwrap();
    assert!(all.contains(&nia) && all.contains(&json!({ "email": OWNER, "name": "" })));

    let nia = json!({ "email": "nia@acme.com" });
    assert_eq!(
        w.it(&w.dev, "/joiners", nia.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(w.it(&w.owner, "/joiners", nia.clone()).await.1["asked"], 1);
    assert_eq!(
        w.it(&w.owner, "/joiners", nia).await.1["asked"],
        0,
        "asked already"
    );

    let laptop = w.made(it::ASSETS, json!({ "tag": "L1", "name": "Laptop", "kind": "laptop", "status": "in-stock", "currency": "inr" })).await;
    for (module, item) in [(it::ASSETS, &laptop), (it::APPS, &app)] {
        let give = json!({ "module": module, "item": item, "person": "lee@acme.com" });
        assert_eq!(w.it(&w.owner, "/give", give).await.0, StatusCode::OK);
    }
    let asks = json!({ "kind": "role", "application": app, "person": "lee@acme.com" });
    w.form(&w.dev, it::ACCESS, asks).await;
    let lee = json!({ "email": "lee@acme.com" });
    assert_eq!(w.it(&w.owner, "/leavers", lee).await.1["ended"], 1);
    let v = w.look(&w.dev, "/person?email=lee@acme.com").await;
    assert_eq!(v["about"]["name"], "Lee");
    assert_eq!(v["requests"][0]["status"], "withdrawn");
    let open: Vec<&Value> = v["holdings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|h| h["values"]["endedAt"].is_null())
        .collect();
    assert_eq!(open.len(), 1, "the laptop is still there: {open:?}");
    assert_eq!(open[0]["values"]["kind"], "device");

    // Forgetting a person leaves what they still have to give back.
    let n = it_desk::drop_person(&w.h.records, ORG, "lee@acme.com", true)
        .await
        .unwrap();
    assert_eq!(n, 4);
    assert_eq!(
        it_desk::drop_person(&w.h.records, ORG, "lee@acme.com", false)
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn the_settings_say_who_is_told_and_when() {
    let w = world().await;
    let body = json!({ "warnDays": 3, "tell": ["Desk@acme.com"] });
    let (s, v) = w
        .call(&w.owner, Method::PUT, "/settings/it", Some(body))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["settings"]["it"],
        json!({ "warnDays": 3, "tell": ["desk@acme.com"] })
    );
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings/it",
            Some(json!({ "warnDays": 0, "tell": ["x"] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    for (name, days) in [("Near", 2), ("Far", 9)] {
        w.made("it-cloud", json!({ "name": name, "kind": "server", "provider": "Host", "monthlyCost": 10, "currency": "usd", "status": "active", "expiresOn": add_days(&today(), days) })).await;
    }
    w.made("it-vulnerabilities", json!({ "title": "Old library", "cve": "CVE-2026-12345", "severity": "high", "system": "Shop", "status": "open", "dueDate": today() })).await;
    w.seed("incidents", json!({ "title": "Down", "severity": "sev1", "status": "resolved", "startedAt": crate::clock::format(crate::clock::now_ms() - 7_200_000), "resolvedAt": crate::clock::format(crate::clock::now_ms()) })).await;
    w.seed(
        "domains",
        json!({ "domain": "acme.com", "status": "active", "expiresOn": add_days(&today(), 1) }),
    )
    .await;
    let v = w.look(&w.dev, "/desk").await;
    let names: Vec<&str> = v["ending"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Old library", "acme.com", "Near"]);
    assert_eq!(v["figures"]["repairs"][0]["hours"], 2.0);
    assert_eq!(v["costs"]["vendors"][0]["cost"], 20.0);
    it_desk::sweep(&w.h.records).await.unwrap();
    assert_eq!(w.wrote("desk@acme.com").await.len(), 1);
    assert!(w.wrote(OWNER).await.is_empty());
}
