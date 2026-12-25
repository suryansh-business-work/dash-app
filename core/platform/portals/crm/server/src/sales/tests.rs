//! Companies, contacts, deals and activities, over HTTP.

use crate::leads::support::Crew;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

async fn make(c: &Crew, module: &str, values: Value) -> Value {
    let body = Some(json!({ "values": values }));
    c.raw_ok(&c.member, Method::POST, &format!("/m/{module}"), body)
        .await
}

fn id(v: &Value) -> &str {
    v["id"].as_str().unwrap()
}

async fn change(c: &Crew, module: &str, r: &Value, set: Value) -> Value {
    let mut v = r["values"].clone();
    for (k, x) in set.as_object().unwrap() {
        v[k] = x.clone();
    }
    let body = Some(json!({ "values": v, "version": r["version"] }));
    c.raw_ok(
        &c.member,
        Method::PUT,
        &format!("/m/{module}/{}", id(r)),
        body,
    )
    .await
}

/// Delivers an event of a record: its `id` and `values`.
async fn hear(c: &Crew, kind: &str, v: Value) {
    c.hear(kind, id(&v), v["values"].clone()).await;
}

#[tokio::test]
async fn names_and_links_complete_each_other() {
    let c = Crew::new(false, false).await;
    let blue = make(&c, "companies", json!({ "name": "Blue Ltd" })).await;
    let red = make(&c, "companies", json!({ "name": "Red Ltd" })).await;
    // A name finds its company, a company gives its name.
    let asha = make(
        &c,
        "contacts",
        json!({ "name": "Asha", "company": "blue ltd " }),
    )
    .await;
    assert_eq!(asha["values"]["account"], blue["id"]);
    let deal = make(
        &c,
        "deals",
        json!({ "name": "D", "value": 10, "person": asha["id"] }),
    )
    .await;
    assert_eq!(deal["values"]["account"], blue["id"]);
    assert_eq!(deal["values"]["company"], "Blue Ltd");
    assert_eq!(deal["values"]["contact"], "Asha");
    let moved = change(&c, "deals", &deal, json!({ "account": red["id"] })).await;
    assert_eq!(moved["values"]["company"], "Red Ltd");
    let billed = change(&c, "deals", &moved, json!({ "company": "Red Billing" })).await;
    assert_eq!(billed["values"]["company"], "Red Billing");
    let free = make(
        &c,
        "contacts",
        json!({ "name": "Ravi", "company": "Unknown" }),
    )
    .await;
    assert!(free["values"]["account"].is_null());
    let body = json!({ "values": { "name": "No company", "value": 1 } });
    let (s, v) = c.raw(&c.member, Method::POST, "/m/deals", Some(body)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["fields"]["account"], "Pick or add the company.");
    // A call without a time was just had; a note is never open; a task stays to do.
    let call = make(
        &c,
        "activities",
        json!({ "title": "Rang", "kind": "call", "person": asha["id"] }),
    )
    .await;
    assert_eq!(call["values"]["status"], "done");
    assert!(call["values"]["dueAt"].is_string());
    let task = make(&c, "activities", json!({ "title": "Do", "kind": "task" })).await;
    assert_eq!(task["values"]["status"], "open");
    assert!(task["values"]["dueAt"].is_null());
}

#[tokio::test]
async fn a_deal_moves_its_client_forward() {
    let c = Crew::new(false, false).await;
    let blue = make(
        &c,
        "companies",
        json!({ "name": "Blue", "origin": "typed" }),
    )
    .await;
    let asha = make(
        &c,
        "contacts",
        json!({ "name": "Asha", "lifecycle": "fan" }),
    )
    .await;
    // Where they came from cannot be typed, on a new record or an old one.
    assert_eq!(blue["values"]["origin"], "Added by sam@acme.com");
    let blue = change(&c, "companies", &blue, json!({ "origin": "other" })).await;
    assert_eq!(blue["values"]["origin"], "Added by sam@acme.com");
    let see = async |module: &str, r: &Value, key: &str| {
        let path = format!("/m/{module}/{}", id(r));
        c.raw_ok(&c.owner, Method::GET, &path, None).await["values"][key].clone()
    };
    let read = async || see("companies", &blue, "status").await;
    let deal = json!({ "id": "d1", "title": "D", "values": { "stage": "proposal", "account": blue["id"], "person": asha["id"] }, "changed": ["stage"] });
    hear(&c, "crm.deals.updated", deal.clone()).await;
    assert_eq!(read().await, "prospect");
    assert_eq!(see("companies", &blue, "lifecycle").await, "opportunity");
    let mut won = deal;
    won["values"]["stage"] = json!("won");
    hear(&c, "crm.deals.updated", won).await;
    assert_eq!(read().await, "client");
    assert_eq!(see("companies", &blue, "lifecycle").await, "customer");
    assert_eq!(see("contacts", &asha, "lifecycle").await, "fan");
}

#[tokio::test]
async fn a_lead_becomes_a_contact_a_company_and_a_deal() {
    let c = Crew::new(false, false).await;
    let lead = c
        .create(json!({ "name": "Blue Cafe", "company": "Blue Ltd", "city": "Lucknow", "value": 5000, "leadType": "business",
            "contacts": [{ "name": "Asha", "phone": "+91 98765 43210", "email": "asha@blue.in" }] }), json!({}))
        .await;
    let path = format!("/leads/{lead}/convert");
    let p = c.ok(&c.member, Method::GET, &path, None).await;
    assert_eq!(
        (&p["contact"], &p["company"], &p["deal"]),
        (&json!("Asha"), &json!("Blue Ltd"), &json!("Blue Cafe"))
    );
    assert_eq!(
        (&p["found"]["contact"], &p["converted"]),
        (&Value::Null, &json!(false))
    );
    let (s, _) = c
        .call(
            &c.member,
            Method::POST,
            &path,
            Some(json!({ "contact": " " })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let body = json!({ "company": "Blue Ltd", "contact": "Asha", "withDeal": true, "deal": "", "expectedClose": "2027-01-31" });
    let made = c
        .ok(&c.member, Method::POST, &path, Some(body.clone()))
        .await;
    let deal = c
        .raw_ok(
            &c.member,
            Method::GET,
            &format!("/m/deals/{}", id(&made["deal"])),
            None,
        )
        .await;
    let v = &deal["values"];
    assert_eq!(
        (&v["account"], &v["person"], &v["lead"]),
        (&made["company"]["id"], &made["contact"]["id"], &json!(lead))
    );
    let theirs = format!("/m/contacts/{}", id(&made["contact"]));
    let asha = c.raw_ok(&c.member, Method::GET, &theirs, None).await;
    assert_eq!(asha["values"]["origin"], "Lead: Blue Cafe");
    assert_eq!(
        (&v["value"], &v["name"], &v["company"]),
        (&json!(5000.0), &json!("Blue Cafe"), &json!("Blue Ltd"))
    );
    let l = c
        .raw_ok(&c.member, Method::GET, &format!("/m/leads/{lead}"), None)
        .await;
    assert_eq!(l["values"]["stage"], "converted");
    // Again: the same three.
    assert_eq!(c.ok(&c.member, Method::POST, &path, Some(body)).await, made);
    let p = c.ok(&c.member, Method::GET, &path, None).await;
    assert_eq!(
        (&p["found"]["company"]["name"], &p["converted"]),
        (&json!("Blue Ltd"), &json!(true))
    );

    // A private lead whose person the CRM already knows: the contact is linked, with the company they are at.
    let green = make(&c, "companies", json!({ "name": "Green" })).await;
    let known = json!({ "name": "Ravi", "email": "ravi@green.in", "account": green["id"] });
    let ravi = make(&c, "contacts", known).await;
    let person = json!([{ "name": "Ravi", "phone": "+91 98765 43299", "email": "Ravi@green.in" }]);
    let values = json!({ "name": "Ravi home", "leadType": "individual", "contacts": person });
    let second = c.create(values, json!({})).await;
    let path = format!("/leads/{second}/convert");
    let p = c.ok(&c.member, Method::GET, &path, None).await;
    assert_eq!(p["found"]["contact"]["id"], ravi["id"]);
    assert_eq!(p["found"]["company"]["id"], green["id"]);
    let body = Some(json!({ "contact": "Ravi" }));
    let again = c.ok(&c.member, Method::POST, &path, body).await;
    assert_eq!(again["contact"]["id"], ravi["id"]);
    assert!(again["company"].is_null() && again["deal"].is_null());
}

#[tokio::test]
async fn an_ai_app_converts_a_lead() {
    let c = Crew::new(false, false).await;
    let lead = c
        .create(
            json!({ "name": "Red Cafe", "company": "Red Ltd", "leadType": "business",
            "contacts": [{ "name": "Ira", "phone": "+91 98765 43211", "email": "ira@red.in" }] }),
            json!({}),
        )
        .await;
    let mut mcp = c.h.mcp().await;
    let seen = mcp
        .call(
            "crm_preview_lead_conversion",
            json!({ "org": "acme", "id": lead }),
        )
        .await
        .unwrap();
    assert_eq!(seen["converted"], false);
    let made = mcp
        .call("crm_convert_lead", json!({ "org": "acme", "reason": "They signed", "id": lead, "company": "Red Ltd", "contact": "Ira", "withDeal": true }))
        .await
        .unwrap();
    assert!(made["company"]["id"].is_string() && made["deal"]["id"].is_string());
    c.h.drop().await;
}

#[tokio::test]
async fn a_page_shows_everything_that_happened() {
    let c = Crew::new(false, false).await;
    let lead = c
        .create(json!({ "name": "Blue Cafe", "leadType": "business", "contacts": [{ "name": "Asha", "phone": "+91 98765 43210", "email": "asha@blue.in" }] }), json!({}))
        .await;
    let body = json!({ "company": "Blue Ltd", "contact": "Asha", "withDeal": true, "value": 900 });
    let made = c
        .ok(
            &c.member,
            Method::POST,
            &format!("/leads/{lead}/convert"),
            Some(body),
        )
        .await;
    let (company, contact, deal) = (
        id(&made["company"]),
        id(&made["contact"]),
        id(&made["deal"]),
    );
    make(
        &c,
        "activities",
        json!({ "title": "Kickoff", "kind": "meeting", "deal": deal }),
    )
    .await;
    make(
        &c,
        "activities",
        json!({ "title": "Likes blue", "kind": "note", "person": contact }),
    )
    .await;
    make(
        &c,
        "activities",
        json!({ "title": "Credit check", "kind": "task", "account": company }),
    )
    .await;
    make(&c, "reminders", json!({ "title": "Ring", "dueAt": "2027-01-01T10:00:00Z", "lead": lead, "status": "pending" })).await;
    c.ok(
        &c.member,
        Method::POST,
        &format!("/leads/{lead}/notes"),
        Some(json!({ "summary": "Met them", "bodyHtml": "<p>Nice</p>" })),
    )
    .await;
    hear(&c, "integrations.inbound-emails.created", json!({ "id": "m1", "values": { "mailbox": "hi@acme.com", "from": "asha@blue.in", "name": "Asha", "subject": "Order", "text": "Ten please", "messageId": "<1@blue>" } })).await;
    let ticket = json!({ "id": "t1", "values": { "ticketNo": "T-1", "subject": "Broken", "email": "ASHA@blue.in", "status": "open", "description": "It broke" } });
    hear(&c, "support.tickets.created", ticket.clone()).await;
    hear(&c, "support.chats.created", json!({ "id": "c1", "values": { "chatNo": "C-1", "email": "asha@blue.in", "status": "closed", "lastMessage": "Bye" } })).await;
    hear(
        &c,
        "support.chats.created",
        json!({ "id": "c2", "values": { "chatNo": "C-2", "status": "closed" } }),
    )
    .await;
    hear(&c, "website.submissions.created", json!({ "id": "f1", "values": { "name": "Asha", "email": "asha@blue.in", "subject": "Quote", "formType": "other", "message": "How much?", "status": "new" } })).await;

    let kinds = async |module: &str, id: &str| -> Vec<String> {
        let p = c
            .ok(
                &c.member,
                Method::GET,
                &format!("/{module}/{id}/page"),
                None,
            )
            .await;
        let mut k: Vec<String> = p["timeline"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["kind"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(p["totals"]["timeline"], k.len());
        k.sort();
        k
    };
    let all = [
        "chat", "deal", "email", "form", "lead", "meeting", "note", "note", "reminder", "task",
        "ticket",
    ];
    assert_eq!(kinds("companies", company).await, all);
    let of_person = [
        "chat", "deal", "email", "form", "lead", "meeting", "note", "note", "reminder", "ticket",
    ];
    assert_eq!(kinds("contacts", contact).await, of_person);
    let of_deal = kinds("deals", deal).await;
    assert!(
        of_deal.contains(&"meeting".to_owned()) && !of_deal.contains(&"task".to_owned()),
        "{of_deal:?}"
    );

    let p = c
        .ok(
            &c.member,
            Method::GET,
            &format!("/companies/{company}/page"),
            None,
        )
        .await;
    assert_eq!(
        (&p["totals"]["open"], &p["totals"]["won"]),
        (&json!(900.0), &json!(0.0))
    );
    assert_eq!(
        (
            &p["contacts"][0]["id"],
            &p["deals"][0]["id"],
            &p["leads"][0]["id"]
        ),
        (&json!(contact), &json!(deal), &json!(lead))
    );
    let line = |k: &str| {
        p["timeline"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["kind"] == k)
            .unwrap()
            .clone()
    };
    assert_eq!(line("ticket")["title"], "T-1 Broken");
    assert!(
        line("ticket")["link"]
            .as_str()
            .unwrap()
            .ends_with("/o/acme/tickets")
    );
    assert_eq!(line("email")["detail"], "Ten please");
    assert_eq!(line("deal")["link"], format!("/deals/{deal}"));
    // A meeting that names no lead goes where its guests are; one with strangers goes nowhere.
    let met = |guests: Value| json!({ "id": "g1", "values": { "title": "Tasting", "status": "completed", "scheduledAt": "2026-12-24T10:00:00Z", "owner": "sam@acme.com", "guests": guests } });
    let meetings = async |module: &str, id: &str| {
        kinds(module, id)
            .await
            .iter()
            .filter(|k| *k == "meeting")
            .count()
    };
    hear(
        &c,
        "ai.meetings.created",
        met(json!(["x@y.in", "Second@blue.in"])),
    )
    .await;
    assert_eq!(meetings("contacts", contact).await, 1);
    let second = make(
        &c,
        "contacts",
        json!({ "name": "Bina", "email": "second@blue.in", "account": company }),
    )
    .await;
    let second = second["id"].as_str().unwrap();
    hear(
        &c,
        "ai.meetings.updated",
        met(json!(["x@y.in", "Second@blue.in"])),
    )
    .await;
    assert_eq!(
        (
            meetings("contacts", contact).await,
            meetings("contacts", second).await,
            meetings("companies", company).await
        ),
        (1, 1, 2)
    );
    let notes = json!({ "id": "g1", "values": { "summary": "They liked it", "reviewedBy": "sam@acme.com" } });
    hear(&c, "ai.meeting-notes.created", notes).await;
    let p = c
        .ok(
            &c.member,
            Method::GET,
            &format!("/contacts/{second}/page"),
            None,
        )
        .await;
    assert_eq!(p["timeline"][0]["detail"], "They liked it", "{p}");
    let (_, all) = c.call(&c.member, Method::GET, "/meetings", None).await;
    assert!(!all.to_string().contains("Tasting"), "{all}");
    // With a lead among the guests it is the lead's; the company shows it once.
    hear(
        &c,
        "ai.meetings.updated",
        met(json!(["second@blue.in", "asha@blue.in"])),
    )
    .await;
    assert_eq!(
        (
            meetings("companies", company).await,
            meetings("contacts", contact).await
        ),
        (2, 2)
    );
    hear(&c, "ai.meetings.updated", met(json!([]))).await;
    assert_eq!(meetings("companies", company).await, 1);
    // What other portals have of them: by the address of their people, or by the company's name.
    let of = |id: &str, values: Value| json!({ "id": id, "values": values });
    let invoice = |status: &str| {
        of(
            "i1",
            json!({ "number": "INV-1", "customer": "Blue Ltd", "customerEmail": "asha@blue.in", "amount": 500.0, "balanceDue": 200.0, "status": status, "dueDate": "2027-01-10" }),
        )
    };
    hear(&c, "finance.invoices.updated", invoice("sent")).await;
    hear(&c, "finance.payments.created", of("p1", json!({ "reference": "PAY-1", "customerEmail": "asha@blue.in", "total": 300, "status": "success" }))).await;
    hear(
        &c,
        "tracker.projects.created",
        of(
            "j1",
            json!({ "name": "Shop fit", "client": " blue  LTD ", "status": "open" }),
        ),
    )
    .await;
    hear(
        &c,
        "tracker.projects.created",
        of("j2", json!({ "name": "Inside work", "status": "open" })),
    )
    .await;
    hear(&c, "legal.contracts.created", of("k1", json!({ "contractNo": "C-1", "title": "Supply", "counterparty": "Blue Ltd", "status": "active", "value": 900 }))).await;
    let page = async |who: &str, path: String| c.ok(who, Method::GET, &path, None).await;
    // Sam may open only the CRM: no invoices, projects or contracts.
    let p = page(&c.member, format!("/companies/{company}/page")).await;
    assert_eq!(
        (&p["business"], &p["totals"]["owed"]),
        (&json!([]), &json!(0.0))
    );
    let p = page(&c.owner, format!("/companies/{company}/page")).await;
    let mut titles: Vec<&str> = p["business"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["title"].as_str().unwrap())
        .collect();
    titles.sort_unstable();
    assert_eq!(
        titles,
        ["C-1 Supply", "Invoice INV-1", "Payment PAY-1", "Shop fit"]
    );
    assert_eq!(p["totals"]["owed"], 200.0);
    let one = p["business"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["kind"] == "invoice")
        .unwrap();
    assert_eq!(
        (&one["amount"], &one["due"]),
        (&json!(500.0), &json!("2027-01-10"))
    );
    assert!(one["link"].as_str().unwrap().ends_with("/o/acme/invoices"));
    // A person's page goes by their address alone; a cancelled invoice is not owed, one back in draft is gone.
    hear(&c, "finance.invoices.updated", invoice("cancelled")).await;
    let p = page(&c.owner, format!("/contacts/{contact}/page")).await;
    assert_eq!(
        (
            p["business"].as_array().unwrap().len(),
            &p["totals"]["owed"]
        ),
        (2, &json!(0.0))
    );
    hear(&c, "finance.invoices.updated", invoice("draft")).await;
    let p = page(&c.owner, format!("/contacts/{contact}/page")).await;
    assert_eq!(p["business"].as_array().unwrap().len(), 1);
    hear(&c, "support.tickets.deleted", ticket).await;
    assert!(
        !kinds("contacts", contact)
            .await
            .contains(&"ticket".to_owned())
    );
    let (s, _) = c
        .call(&c.member, Method::GET, "/companies/none/page", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_file_fills_the_fields_an_organization_added() {
    let c = Crew::new(false, false).await;
    let fields = json!([
        { "label": "Contract no.", "type": "text" },
        { "label": "Size", "type": "select", "radio": true, "options": [{ "label": "Small" }, { "label": "Large" }] },
        { "label": "Papers", "type": "file" },
    ]);
    for module in ["companies", "contacts", "deals"] {
        let path = format!("/own-fields/{module}");
        let body = json!({ "fields": fields, "version": 0 });
        c.raw_ok(&c.owner, Method::PUT, &path, Some(body)).await;
    }
    let shown = c
        .ok(&c.member, Method::GET, "/import/contacts", None)
        .await
        .to_string();
    assert!(
        shown.contains("ownContractNo") && !shown.contains("ownPapers"),
        "{shown}"
    );
    let rows =
        json!([{ "name": "Asha", "company": "Blue", "ownContractNo": "C-7", "ownSize": "Large" }]);
    let body = json!({ "rows": rows });
    let r = c
        .ok(&c.member, Method::POST, "/import/contacts", Some(body))
        .await;
    assert_eq!(r["inserted"], 1, "{r}");
    let list = c
        .raw_ok(
            &c.member,
            Method::GET,
            "/m/contacts?f.ownSize=large&q=C-7",
            None,
        )
        .await;
    assert_eq!(list["items"][0]["values"]["name"], "Asha", "{list}");
    c.h.drop().await;
}

#[tokio::test]
async fn files_of_companies_contacts_and_deals_are_imported() {
    let c = Crew::new(false, false).await;
    let send = async |module: &str, rows: Value| {
        c.ok(
            &c.member,
            Method::POST,
            &format!("/import/{module}"),
            Some(json!({ "rows": rows })),
        )
        .await
    };
    let r = send("companies", json!([{ "name": "Blue", "status": "Client", "size": "11-50", "revenue": "₹ 1,20,000", "tags": "vip; north" }, { "name": "blue" }, { "city": "Delhi" }])).await;
    assert_eq!(
        (&r["inserted"], &r["failed"]),
        (&json!(1), &json!(2)),
        "{r}"
    );
    assert_eq!(r["errors"][0]["row"], 3);
    let blue = c
        .raw_ok(
            &c.owner,
            Method::GET,
            &format!("/m/companies/{}", r["ids"][0].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(
        (
            &blue["values"]["status"],
            &blue["values"]["revenue"],
            &blue["values"]["tags"]
        ),
        (
            &json!("client"),
            &json!(120_000.0),
            &json!(["vip", "north"])
        )
    );
    let r = send("contacts", json!([{ "name": "Asha", "company": "Blue", "email": "asha@blue.in" }, { "name": "Ravi", "company": "Green" }, { "name": "Asha 2", "email": "asha@blue.in" }])).await;
    assert_eq!(
        (&r["inserted"], &r["errors"][0]["row"]),
        (&json!(2), &json!(4)),
        "{r}"
    );
    let made = c
        .raw_ok(&c.owner, Method::GET, "/m/companies?q=Green", None)
        .await;
    assert_eq!(made["total"], 1);
    let r = send("deals", json!([{ "name": "D1", "company": "Blue", "contact": "asha@blue.in", "value": "500", "expectedClose": "31/12/2026", "stage": "Proposal" }, { "name": "D2", "value": "1" }])).await;
    assert_eq!(
        (&r["inserted"], &r["failed"]),
        (&json!(1), &json!(1)),
        "{r}"
    );
    let d = c
        .raw_ok(
            &c.owner,
            Method::GET,
            &format!("/m/deals/{}", r["ids"][0].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(
        (
            &d["values"]["account"],
            &d["values"]["expectedClose"],
            &d["values"]["contact"]
        ),
        (&blue["id"], &json!("2026-12-31"), &json!("Asha"))
    );
    let f = c.ok(&c.member, Method::GET, "/import/deals", None).await;
    let need: Vec<&str> = f["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["required"] == true)
        .filter_map(|x| x["key"].as_str())
        .collect();
    assert_eq!(need, ["name", "company", "value"]);
    for (path, want) in [
        ("/import/companies/template", StatusCode::OK),
        ("/import/leads", StatusCode::NOT_FOUND),
    ] {
        let (s, _) = c.call(&c.member, Method::GET, path, None).await;
        assert_eq!(s, want);
    }
    let (s, v) = c
        .call(
            &c.member,
            Method::POST,
            "/import/deals",
            Some(json!({ "rows": [] })),
        )
        .await;
    assert_eq!(
        (s, &v["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("The file has no rows to import.")
        )
    );
    let many: Vec<Value> = (0..2001).map(|_| json!({})).collect();
    let (s, _) = c
        .call(
            &c.member,
            Method::POST,
            "/import/deals",
            Some(json!({ "rows": many })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn the_forecast_weighs_scores_and_says_what_stands_out() {
    let c = Crew::new(false, false).await;
    let deal = async |v: Value| {
        let mut all = json!({ "company": "Blue Ltd", "owner": "Sam" });
        all.as_object_mut()
            .unwrap()
            .extend(v.as_object().unwrap().clone());
        make(&c, "deals", all).await
    };
    let big = deal(
        json!({ "name": "Big", "value": 1000, "probability": 50, "expectedClose": "2020-05-10" }),
    )
    .await;
    let since = big["values"]["stageSince"].as_str().unwrap().to_owned();
    assert_eq!(since.len(), 10);
    deal(json!({ "name": "Small", "value": 100, "stage": "proposal" })).await;
    let gone = deal(json!({ "name": "Gone", "value": 7, "stage": "negotiation" })).await;
    let gone = change(&c, "deals", &gone, json!({ "stage": "lost" })).await;
    assert_eq!(gone["values"]["closedOn"], since);
    let back = change(&c, "deals", &gone, json!({ "stage": "won" })).await;
    assert_eq!(back["values"]["closedOn"], since);
    // An old deal keeps its date while it does not move, and loses the closing day when it is opened again.
    let old = change(&c, "deals", &big, json!({ "stageSince": "2020-01-01" })).await;
    assert_eq!(old["values"]["stageSince"], "2020-01-01");
    let id = id(&big).to_owned();
    make(
        &c,
        "activities",
        json!({ "title": "Call", "kind": "call", "deal": id }),
    )
    .await;
    make(
        &c,
        "activities",
        json!({ "title": "Send it", "kind": "task", "deal": id, "dueAt": "2020-01-01T10:00:00Z" }),
    )
    .await;

    let v = c.ok(&c.member, Method::GET, "/sales/forecast", None).await;
    assert_eq!(
        v["totals"],
        json!({ "open": 2, "value": 1100.0, "weighted": 540.0, "won": 7.0, "lost": 0 })
    );
    assert_eq!(v["months"][0]["month"], "");
    assert_eq!(
        v["months"][1],
        json!({ "month": "2020-05", "value": 1000.0, "weighted": 500.0, "deals": 1 })
    );
    assert_eq!(
        v["owners"],
        json!([{ "owner": "Sam", "won": 7.0, "deals": 1, "open": 1100.0 }])
    );
    let mine = v["deals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == id.as_str())
        .unwrap();
    let why: Vec<&str> = mine["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        (why[0], why[3]),
        ("50% chance of winning", "1 overdue task")
    );
    assert!(why[2].starts_with("Last activity today"), "{why:?}");
    let words: Vec<&str> = v["hints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        words,
        [
            "1 deal has not moved for 30 days",
            "1 open deal is past its close date",
            "1 open deal has no close date",
            "Sam has won the most: 1 deal"
        ]
    );
    c.h.drop().await;
}

#[tokio::test]
async fn a_file_changes_the_records_that_are_here_when_asked() {
    let c = Crew::new(false, false).await;
    let send = async |module: &str, mode: &str, rows: Value| {
        let body = json!({ "rows": rows, "mode": mode });
        let path = if module == "leads" {
            "/leads/import".to_owned()
        } else {
            format!("/import/{module}")
        };
        let r = c.ok(&c.member, Method::POST, &path, Some(body)).await;
        [
            r["inserted"].as_i64(),
            r["updated"].as_i64(),
            r["failed"].as_i64(),
        ]
        .map(Option::unwrap_or_default)
    };
    let blue = json!([{ "name": "Blue", "website": "https://www.blue.in/about", "city": "Pune" }]);
    assert_eq!(send("companies", "update", blue.clone()).await, [0, 0, 1]);
    assert_eq!(send("companies", "both", blue).await, [1, 0, 0]);
    let moved =
        json!([{ "website": "blue.in", "city": "Delhi" }, { "name": "blue", "industry": "Food" }]);
    assert_eq!(send("companies", "update", moved).await, [0, 2, 0]);
    let all = c.raw_ok(&c.owner, Method::GET, "/m/companies", None).await;
    let v = &all["items"][0]["values"];
    assert_eq!(
        (&v["name"], &v["city"], &v["industry"]),
        (&json!("blue"), &json!("Delhi"), &json!("Food"))
    );

    let asha = json!([{ "name": "Asha", "email": "asha@blue.in", "company": "Blue" }]);
    assert_eq!(send("contacts", "both", asha).await, [1, 0, 0]);
    let owner = json!([{ "email": "Asha@blue.in", "jobTitle": "Owner" }, { "name": "No address" }]);
    assert_eq!(send("contacts", "update", owner).await, [0, 1, 1]);
    let deal = json!([{ "name": "Lunch", "company": "Blue", "value": "5" }]);
    assert_eq!(send("deals", "both", deal.clone()).await, [1, 0, 0]);
    assert_eq!(send("deals", "both", deal.clone()).await, [0, 1, 0]);
    assert_eq!(send("deals", "create", deal.clone()).await, [1, 0, 0]);
    assert_eq!(send("deals", "both", deal).await, [0, 0, 1], "two match");

    let lead = json!([{ "name": "Cafe", "phone": "+91 98765 43210", "city": "Pune" }]);
    assert_eq!(send("leads", "update", lead.clone()).await, [0, 0, 1]);
    assert_eq!(send("leads", "both", lead).await, [1, 0, 0]);
    let city = json!([{ "phone": "98765 43210", "city": "Agra" }]);
    assert_eq!(send("leads", "update", city).await, [0, 1, 0]);
    let all = c.raw_ok(&c.owner, Method::GET, "/m/leads", None).await;
    let v = &all["items"][0]["values"];
    assert_eq!((&v["name"], &v["city"]), (&json!("Cafe"), &json!("Agra")));
    c.h.drop().await;
}

/// A buyer typed into Real Estate is added to the contacts; one picked from here is there already.
#[tokio::test]
async fn a_new_real_estate_buyer_becomes_a_contact() {
    let c = Crew::new(false, false).await;
    let link = "https://crm.example.com/o/acme?openRecord=contacts:c1";
    let picked = json!({ "name": "Asha", "email": "asha@blue.in", "crmRecord": link });
    c.hear_titled("realstate.buyers.created", "b1", "Asha", picked)
        .await;
    let typed = json!({ "name": "Ravi", "phone": "+91 98765 43210" });
    c.hear_titled("realstate.buyers.created", "b2", "Ravi", typed)
        .await;
    let found = c.raw_ok(&c.member, Method::GET, "/m/contacts", None).await;
    let items = found["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["values"]["name"], "Ravi");
    assert_eq!(items[0]["values"]["type"], "prospect");
}
