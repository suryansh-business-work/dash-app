//! Integration tests of the home dashboard, leads dashboard, funnel, audience, broadcasts and import against
//! MongoDB (`TEST_MONGODB_URI`), through the routes and the MCP tools.

use super::support::{Crew, ORG};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

type World = Crew;

trait Lead {
    async fn lead(&self, name: &str, phone: &str, extra: Value) -> String;
}

impl Lead for World {
    async fn lead(&self, name: &str, phone: &str, extra: Value) -> String {
        self.create(
            json!({
                "name": name, "category": "Cafe", "city": "Lucknow",
                "contacts": [{ "name": "Asha", "role": "Owner", "phone": phone, "whatsapp": "", "email": "" }],
            }),
            extra,
        )
        .await
    }
}

async fn world() -> World {
    Crew::new(true, false).await
}

#[tokio::test]
async fn the_home_dashboard_leads_dashboard_and_funnel_read_on_the_server() {
    let w = world().await;
    w.lead(
        "Blue Cafe",
        "+91 98765 43210",
        json!({ "priority": "high", "leadSource": "referral" }),
    )
    .await;
    w.lead(
        "Red Cafe",
        "+91 98765 43211",
        json!({ "leadType": "partner", "city": "Pune" }),
    )
    .await;
    w.lead("Green Cafe", "+91 98765 43212", json!({})).await;

    let home = w.ok(&w.member, Method::GET, "/home?range=all", None).await;
    assert_eq!(home["totals"]["total"], 3, "{home}");
    assert_eq!(home["range"], "all");
    let business = home["totals"]["byType"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["leadType"] == "business")
        .unwrap()
        .clone();
    assert_eq!(business["count"], 2);
    assert_eq!(home["totals"]["conversionRate"].as_f64(), Some(0.0));
    let (s, bad) = w
        .call(
            &w.member,
            Method::GET,
            "/home?range=custom&from=2026-02-01&to=2026-01-01",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");

    let d = w.ok(&w.member, Method::GET, "/leads-dashboard", None).await;
    assert_eq!(d["totals"]["total"], 3, "{d}");
    assert_eq!(d["totals"]["open"], 3);
    assert_eq!(d["totals"]["highPriority"], 1);
    assert!(d["totals"]["winRate"].is_null(), "no lead closed yet: {d}");
    assert_eq!(d["trendBucket"], "DAY");
    assert!(d["generatedAt"].is_string());
    let pune = w
        .ok(&w.member, Method::GET, "/leads-dashboard?city=PUNE", None)
        .await;
    assert_eq!(pune["totals"]["total"], 1);
    let typed = w
        .ok(
            &w.member,
            Method::GET,
            "/leads-dashboard?type=partner",
            None,
        )
        .await;
    assert_eq!(typed["totals"]["total"], 1);
    assert_eq!(typed["entityType"], "partner");
    assert!(
        typed["whatsapp"].is_null(),
        "a type filter hides the WhatsApp block"
    );
    let (s, _) = w
        .call(
            &w.member,
            Method::GET,
            "/leads-dashboard?priority=urgent",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let f = w.ok(&w.member, Method::GET, "/leads-funnel", None).await;
    assert_eq!(f["funnel"]["totals"]["leads"], 3, "{f}");
    assert_eq!(f["truncated"], false);
    assert_eq!(f["maxLeads"], 50_000);
    assert!(f["stages"].as_array().unwrap().len() >= 3);
    let (s, _) = w
        .call(&w.owner, Method::GET, "/leads-funnel?from=2026-13-01", None)
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // The AI insights: advice from the numbers, a malformed answer refused.
    let ask = w.call(
        &w.member,
        Method::POST,
        "/leads-funnel/insights",
        Some(json!({})),
    );
    let answer = json!({ "summary": "Early days.", "bottleneck": null, "actions": [
        { "title": "Call the new leads", "detail": "Three wait.", "stage": "New", "priority": "HIGH" },
        { "title": "x", "detail": "y", "stage": null, "priority": "URGENT" }
    ], "risks": ["Thin data"] })
    .to_string();
    let reply = w.h.ai_reply(ORG, Ok(&answer), 40);
    let ((s, out), _) = tokio::join!(ask, reply);
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!(out["summary"], "Early days.");
    assert_eq!(out["actions"].as_array().unwrap().len(), 2);
    assert_eq!(out["actions"][1]["priority"], "MEDIUM");

    // MCP: the same numbers.
    let mut mcp = w.h.mcp().await;
    let names: Vec<String> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    for n in [
        "crm_home_summary",
        "crm_leads_dashboard",
        "crm_lead_funnel",
        "crm_lead_funnel_insights",
    ] {
        assert!(names.contains(&n.to_owned()), "{n}");
    }
    let home = mcp
        .call("crm_home_summary", json!({ "org": ORG, "range": "today" }))
        .await
        .unwrap();
    assert_eq!(home["totals"]["total"], 3);
    let d = mcp
        .call(
            "crm_leads_dashboard",
            json!({ "org": ORG, "source": "referral" }),
        )
        .await
        .unwrap();
    assert_eq!(d["totals"]["total"], 1);
    let f = mcp
        .call("crm_lead_funnel", json!({ "org": ORG, "type": "business" }))
        .await
        .unwrap();
    assert_eq!(f["funnel"]["totals"]["leads"], 2);
    w.h.drop().await;
}

#[tokio::test]
async fn my_activity_counts_only_what_the_person_did() {
    let w = world().await;
    let id = w.lead("Blue Cafe", "+91 98765 43210", json!({})).await;
    let today = crate::leads::insights::local_day(crate::store::now_ms(), 330);
    let path = format!("/my-activity?from={today}&to={today}&utcOffset=330");
    let empty = w.ok(&w.member, Method::GET, &path, None).await;
    // Creating a lead puts it in its first stage; that is not a stage change.
    assert_eq!(empty["statusChanges"], 0, "{empty}");
    assert_eq!(empty["bucket"], "DAY");
    assert_eq!(
        empty["trend"],
        json!([{ "period": today, "calls": 0, "statusChanges": 0, "manualLogs": 0 }])
    );

    let db = &w.h.records.db;
    crate::store::add_history(db, ORG, &id, "new", "contacted", "sam@acme.com")
        .await
        .unwrap();
    crate::store::add_history(db, ORG, &id, "contacted", "won", "owner@acme.com")
        .await
        .unwrap();
    let call = |to: &str, kind: &str, by: &str| crate::leads::comms::NewLog {
        kind: kind.into(),
        lead: id.clone(),
        contact_value: to.into(),
        by: by.into(),
        ..Default::default()
    };
    for n in [
        call("+919876543210", "CALL", "sam@acme.com"),
        call("+919876543210", "CALL", "sam@acme.com"),
        call("+919876543211", "CALL", "sam@acme.com"),
        call("a@b.com", "EMAIL", "sam@acme.com"),
        call("+919876543212", "CALL", "owner@acme.com"),
    ] {
        crate::leads::comms::create(&w.h.records, ORG, n)
            .await
            .unwrap();
    }
    let notes = format!("/leads/{id}/notes");
    let body = json!({ "summary": "Visit", "bodyHtml": "<p>Met the owner</p>" });
    let note = w
        .ok(&w.member, Method::POST, &notes, Some(body.clone()))
        .await;
    let one = format!("{notes}/{}", note["id"].as_str().unwrap());
    w.ok(&w.member, Method::PUT, &one, Some(body)).await;
    w.ok(&w.member, Method::DELETE, &one, None).await;

    let mine = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!(mine["calls"], 3, "{mine}");
    assert_eq!(mine["peopleCalled"], 2);
    assert_eq!(mine["statusChanges"], 1);
    assert_eq!(mine["manualLogs"], 3);
    for k in ["manualLogsAdded", "manualLogsEdited", "manualLogsDeleted"] {
        assert_eq!(mine[k], 1, "{k}");
    }
    assert_eq!(mine["trend"][0]["calls"], 3);
    let owner = w.ok(&w.owner, Method::GET, &path, None).await;
    assert_eq!(owner["calls"], 1);
    assert_eq!(owner["manualLogs"], 0);

    let year = format!(
        "/my-activity?from={}&to={today}",
        crate::store::now_iso()[..4].to_owned() + "-01-01"
    );
    let year = w.ok(&w.member, Method::GET, &year, None).await;
    assert_eq!(year["calls"], 3);
    let (s, e) = w
        .call(&w.member, Method::GET, "/my-activity?from=2026-12-01", None)
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["to"].is_string(), "{e}");

    let mut mcp = w.h.mcp().await;
    let read = mcp
        .call(
            "crm_my_activity",
            json!({ "org": ORG, "from": today, "to": today, "utcOffset": 330 }),
        )
        .await
        .unwrap();
    assert!(read["trend"].is_array());
    w.h.drop().await;
}

#[tokio::test]
async fn the_audience_filters_lists_bulk_edits_and_cleans() {
    let w = world().await;
    let a = w
        .lead("Blue Cafe", "+91 98765 43210", json!({ "tags": ["vip"] }))
        .await;
    let b = w
        .lead("Red Cafe", "+91 98765 43211", json!({ "city": "Pune" }))
        .await;
    w.lead("Green Cafe", "+91 98765 43212", json!({})).await;

    let stats = w.ok(&w.member, Method::GET, "/audience/stats", None).await;
    assert_eq!(stats["total"], 3, "{stats}");
    let facets = w.ok(&w.member, Method::GET, "/audience/facets", None).await;
    assert!(facets["fields"].as_array().unwrap().len() >= 20);

    let pune = json!({ "match": "ALL", "rules": [{ "field": "city", "op": "contains", "value": "pune" }], "groups": [] });
    let c = w
        .ok(
            &w.member,
            Method::POST,
            "/audience/count",
            Some(json!({ "filter": pune })),
        )
        .await;
    assert_eq!(c["count"], 1, "{c}");
    assert_eq!(c["sendable"], 1);
    let too_many = json!({ "match": "ALL", "rules": (0..21).map(|_| json!({ "field": "city", "op": "is_empty" })).collect::<Vec<_>>(), "groups": [] });
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/audience/count",
            Some(json!({ "filter": too_many })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let t = w
        .ok(
            &w.member,
            Method::POST,
            "/audience/table",
            Some(json!({ "q": "cafe", "pageSize": 10 })),
        )
        .await;
    assert_eq!(t["total"], 3, "{t}");

    // Lists: a saved filter and one by hand.
    let list = w
        .ok(
            &w.member,
            Method::POST,
            "/audience/lists",
            Some(json!({ "name": "Pune", "kind": "filter", "filter": pune })),
        )
        .await;
    let list_id = list["id"]
        .as_str()
        .unwrap_or_else(|| list["list"]["id"].as_str().unwrap())
        .to_owned();
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/audience/lists",
            Some(json!({ "name": "pune", "kind": "filter", "filter": pune })),
        )
        .await;
    assert!(s.is_client_error(), "a name used twice is refused");
    let manual = w
        .ok(
            &w.member,
            Method::POST,
            "/audience/lists",
            Some(json!({ "name": "Hot", "kind": "manual" })),
        )
        .await;
    let manual_id = manual["id"]
        .as_str()
        .unwrap_or_else(|| manual["list"]["id"].as_str().unwrap())
        .to_owned();
    let edit = w
        .ok(&w.member, Method::POST, "/audience/bulk", Some(json!({ "ids": [a, b], "edit": { "addTags": ["spring"], "addLists": [manual_id] } })))
        .await;
    assert_eq!(edit["changed"], 2, "{edit}");
    let lists = w.ok(&w.member, Method::GET, "/audience/lists", None).await;
    let counts: Vec<(String, u64)> = lists["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["name"].as_str().unwrap().to_owned(),
                l["count"].as_u64().unwrap_or(0),
            )
        })
        .collect();
    assert!(counts.contains(&("Pune".into(), 1)), "{lists}");
    assert!(counts.contains(&("Hot".into(), 2)), "{lists}");
    let in_list = w
        .ok(
            &w.member,
            Method::POST,
            "/audience/count",
            Some(json!({ "list": manual_id })),
        )
        .await;
    assert_eq!(in_list["count"], 2);
    let spring = json!({ "match": "ALL", "rules": [{ "field": "tags", "op": "in", "values": ["spring"] }], "groups": [] });
    let tagged = w
        .ok(
            &w.member,
            Method::POST,
            "/audience/count",
            Some(json!({ "filter": spring })),
        )
        .await;
    assert_eq!(tagged["count"], 2);
    w.ok(
        &w.member,
        Method::DELETE,
        &format!("/audience/lists/{list_id}"),
        None,
    )
    .await;

    // Deleting in bulk and cleaning need an owner or admin.
    let (s, _) = w
        .call(&w.member, Method::POST, "/audience/clean", None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/audience/bulk-delete",
            Some(json!({ "ids": [b] })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let cleaned = w.ok(&w.owner, Method::POST, "/audience/clean", None).await;
    assert_eq!(cleaned["remaining"], 3, "{cleaned}");
    let del = w
        .ok(
            &w.owner,
            Method::POST,
            "/audience/bulk-delete",
            Some(json!({ "ids": [b] })),
        )
        .await;
    assert_eq!(del["deleted"], 1);

    // MCP: count, lists (delete needs confirm), bulk.
    // The export holds every match, whatever page is open.
    let csv = w
        .ok(
            &w.member,
            Method::POST,
            "/audience/export",
            Some(json!({ "sort": "name", "page": 2, "pageSize": 10 })),
        )
        .await;
    let text = csv["csv"].as_str().unwrap();
    assert_eq!(
        text.lines().count() as u64,
        csv["total"].as_u64().unwrap() + 1,
        "{csv}"
    );
    assert!(text.contains("Name,Phone,WhatsApp,Email,City,Area,Type,Stage,Tags,Left out"));
    assert!(text.contains("Blue Cafe"));
    let mut mcp = w.h.mcp().await;
    let rows = mcp
        .call("crm_export_audience", json!({ "org": ORG, "ids": [a] }))
        .await
        .unwrap();
    assert_eq!(rows["total"], 1);
    assert_eq!(rows["rows"][0][0], "Blue Cafe");
    assert_eq!(rows["rows"][0][6], "Business");
    let c = mcp
        .call(
            "crm_count_audience",
            json!({ "org": ORG, "selector": { "q": "blue" } }),
        )
        .await
        .unwrap();
    assert_eq!(c["count"], 1);
    let saved = mcp
        .call("crm_save_list", json!({ "org": ORG, "reason": "Pune push", "list": { "name": "Lucknow", "kind": "filter", "filter": { "match": "ALL", "rules": [{ "field": "city", "op": "contains", "value": "lucknow" }], "groups": [] } } }))
        .await
        .unwrap();
    let sid = saved["id"]
        .as_str()
        .unwrap_or_else(|| saved["list"]["id"].as_str().unwrap())
        .to_owned();
    assert!(
        mcp.call(
            "crm_delete_list",
            json!({ "org": ORG, "reason": "Done", "id": sid })
        )
        .await
        .is_err()
    );
    mcp.call(
        "crm_delete_list",
        json!({ "org": ORG, "reason": "Done", "confirm": true, "id": sid }),
    )
    .await
    .unwrap();
    let bulk = mcp
        .call("crm_bulk_update_leads", json!({ "org": ORG, "reason": "Tag VIPs", "selector": { "ids": [a] }, "edit": { "campaign": "exclude" } }))
        .await
        .unwrap();
    assert_eq!(bulk["changed"], 1);
    let after = w
        .ok(
            &w.member,
            Method::POST,
            "/audience/count",
            Some(json!({ "ids": [a] })),
        )
        .await;
    assert_eq!(after["sendable"], 0, "left out of campaigns");
    assert!(
        mcp.call(
            "crm_clean_audience",
            json!({ "org": ORG, "reason": "Tidy" })
        )
        .await
        .is_err()
    );
    w.h.drop().await;
}

async fn broadcast(w: &World, values: Value) -> String {
    let b = w
        .raw_ok(
            &w.member,
            Method::POST,
            "/m/broadcasts",
            Some(json!({ "values": values })),
        )
        .await;
    b["id"]
        .as_str()
        .or(b["record"]["id"].as_str())
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn a_broadcast_runs_through_the_throttled_sender_and_counts_outcomes() {
    let w = world().await;
    let a = w.lead("Blue Cafe", "+91 98765 43210", json!({})).await;
    w.lead("Red Cafe", "+91 98765 43211", json!({})).await;
    w.lead(
        "Green Cafe",
        "+91 98765 43212",
        json!({ "doNotContact": true }),
    )
    .await;
    let id = broadcast(&w, json!({ "name": "Spring menu", "channel": "whatsapp", "message": "Hi {{ first_name }}, our spring menu is out.", "status": "draft" })).await;

    let check = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/broadcasts/{id}/check"),
            None,
        )
        .await;
    assert_eq!(check["eligible"], 2, "{check}");
    assert_eq!(check["skipped"]["do-not-contact"], 1);
    assert_eq!(check["perDay"], 60);
    assert_eq!(check["days"], 1);
    assert_eq!(check["warnings"], json!(["MOSTLY_STRANGERS"]));
    assert!(
        check["samples"][0]["body"]
            .as_str()
            .unwrap()
            .starts_with("Hi ")
    );

    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/broadcasts/{id}/status"),
            Some(json!({ "action": "start" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], "Tick the box first.");
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/broadcasts/{id}/status"),
            Some(json!({ "action": "pause" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "a draft cannot pause");
    let started = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/broadcasts/{id}/status"),
            Some(json!({ "action": "start", "agree": true })),
        )
        .await;
    assert_eq!(started["result"]["queued"], 2, "{started}");
    assert_eq!(started["broadcast"]["values"]["status"], "running");

    let paused = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/broadcasts/{id}/status"),
            Some(json!({ "action": "pause" })),
        )
        .await;
    assert_eq!(paused["result"]["paused"], 2);
    let d = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/broadcasts/{id}/detail"),
            None,
        )
        .await;
    assert_eq!(d["state"], "paused");
    assert_eq!(d["actions"], json!(["resume", "cancel"]));
    assert_eq!(d["counters"]["paused"], 2);
    w.ok(
        &w.member,
        Method::POST,
        &format!("/broadcasts/{id}/status"),
        Some(json!({ "action": "resume" })),
    )
    .await;

    // Safety: only an owner or admin saves it; no gaps or quiet hours so the test sends now.
    let safety = w
        .ok(&w.member, Method::GET, "/broadcast-safety", None)
        .await;
    assert_eq!(safety["policy"]["dailyCap"], 60, "{safety}");
    let open = json!({ "dailyCap": 0, "hourlyCap": 0, "minGapSeconds": 0, "maxGapSeconds": 0, "quietStart": "00:00", "quietEnd": "00:00", "paused": false, "autoPause": true, "version": 0 });
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/broadcast-safety",
            Some(open.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, bad) = w
        .call(
            &w.owner,
            Method::PUT,
            "/broadcast-safety",
            Some(json!({ "minGapSeconds": 50, "maxGapSeconds": 10, "quietStart": "25:00" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    w.ok(&w.owner, Method::PUT, "/broadcast-safety", Some(open))
        .await;
    portal_engine::sender::tick(&w.h.records).await.unwrap();
    portal_engine::sender::tick(&w.h.records).await.unwrap();

    let messages =
        w.h.records
            .all(ORG, "broadcast-messages", &serde_json::Map::new())
            .await
            .unwrap();
    assert_eq!(
        messages.len(),
        2,
        "each recipient became a message for Communications"
    );
    assert!(
        messages
            .iter()
            .all(|m| m.values["status"] == "queued" && m.values["channel"] == "whatsapp")
    );
    let r = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/broadcasts/{id}/recipients?status=sent"),
            None,
        )
        .await;
    assert_eq!(r["total"], 2, "{r}");

    // A reply and an opt-out; the opt-out leaves the lead out of later campaigns.
    w.ok(
        &w.member,
        Method::POST,
        &format!("/broadcasts/{id}/recipients/{a}/outcome"),
        Some(json!({ "outcome": "opted-out" })),
    )
    .await;
    let lead = w.h.records.get(ORG, "leads", &a).await.unwrap().unwrap();
    assert_eq!(lead.values["doNotContact"], true);
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/broadcasts/{id}/recipients/{a}/outcome"),
            Some(json!({ "outcome": "maybe" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let d = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/broadcasts/{id}/detail"),
            None,
        )
        .await;
    assert_eq!(d["counters"]["sent"], 2, "{d}");
    assert_eq!(d["counters"]["optedOut"], 1);

    // The minute sweep marks it done.
    crate::leads::broadcasts::sweep(&w.h.records).await.unwrap();
    let d = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/broadcasts/{id}/detail"),
            None,
        )
        .await;
    assert_eq!(d["state"], "done", "{d}");
    assert_eq!(d["broadcast"]["values"]["sent"], 2);

    // MCP: preview, status needs confirm, recipients, safety, pause all.
    let second = broadcast(&w, json!({ "name": "Second", "channel": "email", "subject": "Hello", "message": "Hi {{ first_name }}", "status": "draft" })).await;
    let mut mcp = w.h.mcp().await;
    let p = mcp
        .call("crm_preview_broadcast", json!({ "org": ORG, "id": second }))
        .await
        .unwrap();
    assert_eq!(p["eligible"], 0, "no lead has an email: {p}");
    assert!(
        mcp.call(
            "crm_set_broadcast_status",
            json!({ "org": ORG, "reason": "Stop it", "id": second, "action": "cancel" })
        )
        .await
        .is_err()
    );
    let c = mcp.call("crm_set_broadcast_status", json!({ "org": ORG, "reason": "Stop it", "confirm": true, "id": second, "action": "cancel" })).await.unwrap();
    assert_eq!(c["broadcast"]["values"]["status"], "cancelled");
    let rec = mcp
        .call("crm_broadcast_recipients", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(rec["total"], 2);
    let all = mcp
        .call(
            "crm_pause_all_broadcasts",
            json!({ "org": ORG, "reason": "Too many complaints", "on": true }),
        )
        .await
        .unwrap();
    assert_eq!(all["paused"], true);
    let s = mcp
        .call("crm_get_safety", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(s["policy"]["paused"], true);
    w.h.drop().await;
}

#[tokio::test]
async fn too_many_opt_outs_pause_a_running_broadcast() {
    let w = world().await;
    let mut ids = Vec::new();
    for i in 0..21 {
        ids.push(
            w.lead(
                &format!("Cafe {i:02}"),
                &format!("+91 98765 432{i:02}"),
                json!({}),
            )
            .await,
        );
    }
    let id = broadcast(&w, json!({ "name": "Big", "channel": "sms", "message": "Hi {{ first_name }}", "status": "draft" })).await;
    w.ok(&w.owner, Method::PUT, "/broadcast-safety", Some(json!({ "dailyCap": 0, "minGapSeconds": 0, "maxGapSeconds": 0, "quietStart": "00:00", "quietEnd": "00:00", "autoPause": true, "version": 0 }))).await;
    w.ok(
        &w.member,
        Method::POST,
        &format!("/broadcasts/{id}/status"),
        Some(json!({ "action": "start", "agree": true })),
    )
    .await;
    portal_engine::sender::tick(&w.h.records).await.unwrap();
    // One left waiting so the broadcast is still running.
    let c =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(portal_engine::sender::QUEUE);
    c.update_one(
        mongodb::bson::doc! { "batch": &id, "key": &ids[20] },
        mongodb::bson::doc! { "$set": { "status": "pending" } },
    )
    .await
    .unwrap();
    w.ok(
        &w.member,
        Method::POST,
        &format!("/broadcasts/{id}/recipients/{}/outcome", ids[0]),
        Some(json!({ "outcome": "opted-out" })),
    )
    .await;
    crate::leads::broadcasts::sweep(&w.h.records).await.unwrap();
    let d = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/broadcasts/{id}/detail"),
            None,
        )
        .await;
    assert_eq!(d["state"], "paused", "{d}");
    assert!(
        d["broadcast"]["values"]["pausedReason"]
            .as_str()
            .unwrap()
            .contains("asked to stop")
    );
    w.h.drop().await;
}

async fn download(w: &World, path: &str) -> (StatusCode, Vec<u8>) {
    let r =
        w.h.raw(
            Method::GET,
            &format!("/api/o/{ORG}/crm{path}"),
            axum::body::Body::empty(),
            None,
            Some(&w.member),
        )
        .await;
    let s = r.status();
    let b = axum::body::to_bytes(r.into_body(), usize::MAX)
        .await
        .unwrap();
    (s, b.to_vec())
}

#[tokio::test]
async fn leads_import_export_and_fill_with_ai() {
    let w = world().await;
    let f = w
        .ok(&w.member, Method::GET, "/leads/import-fields", None)
        .await;
    assert_eq!(f["fields"][0]["key"], "name");
    assert_eq!(f["fields"][0]["required"], true);
    let rows = json!([
        { "name": "Blue Cafe", "phone": "+91 98765 43210", "city": "Lucknow", "leadType": "Business", "priority": "High" },
        { "name": "", "phone": "+91 98765 43211" },
        { "name": "Blue Copy", "phone": "+91 98765 43210" },
        { "name": "Bad", "phone": "12" }
    ]);
    let r = w
        .ok(
            &w.member,
            Method::POST,
            "/leads/import",
            Some(json!({ "rows": rows })),
        )
        .await;
    assert_eq!(r["inserted"], 1, "{r}");
    assert_eq!(r["failed"], 3);
    assert_eq!(r["errors"][0]["row"], 3);
    assert_eq!(r["errors"][0]["message"], "Name is required.");
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/leads/import",
            Some(json!({ "rows": [] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let (s, bytes) = download(&w, "/leads/export?format=csv").await;
    assert_eq!(s, StatusCode::OK);
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("Blue Cafe"), "{text}");
    assert!(text.contains("Name,Company"));
    let (s, x) = download(&w, "/leads/import-template").await;
    assert_eq!(s, StatusCode::OK);
    assert!(x.starts_with(b"PK"), "an xlsx file");

    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/leads/parse",
            Some(json!({ "text": "" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let ask = w.call(
        &w.member,
        Method::POST,
        "/leads/parse",
        Some(json!({ "text": "Green Cafe, Pune, +91 98765 43299" })),
    );
    let answer = json!({ "records": [{ "name": "Green Cafe", "city": "Pune", "phone": "+91 98765 43299" }, { "name": "" }] }).to_string();
    let reply = w.h.ai_reply(ORG, Ok(&answer), 30);
    let ((s, out), _) = tokio::join!(ask, reply);
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!(out["count"], 1);
    assert_eq!(out["records"][0]["city"], "Pune");

    // MCP: import with a mapping, export.
    let mut mcp = w.h.mcp().await;
    let r = mcp
        .call("crm_import_leads", json!({ "org": ORG, "reason": "Trade fair list", "rows": [{ "Business Name": "Fair Cafe", "Mobile": "+91 98765 43255", "Town": "Agra" }], "mapping": { "Town": "city" } }))
        .await
        .unwrap();
    assert_eq!(r["inserted"], 1, "{r}");
    let e = mcp
        .call("crm_export_leads", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(e["total"], 2);
    let city = e["headers"]
        .as_array()
        .unwrap()
        .iter()
        .position(|h| h == "City")
        .unwrap();
    assert!(
        e["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r[city] == "Agra")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_audience_ai_filters_tags_reads_and_writes() {
    let w = world().await;
    let a = w
        .lead("Blue Cafe", "+91 98765 43210", json!({ "city": "Pune" }))
        .await;
    w.lead("Red Cafe", "+91 98765 43211", json!({})).await;

    // A sentence becomes filter rules with their count; nothing is saved.
    let ask = w.call(
        &w.member,
        Method::POST,
        "/audience/ai-filter",
        Some(json!({ "ask": "cafes in Pune" })),
    );
    let answer = json!({ "match": "ALL", "rules": [{ "field": "city", "op": "contains", "value": "pune" }], "groups": [] }).to_string();
    let reply = w.h.ai_reply(ORG, Ok(&answer), 20);
    let ((s, out), _) = tokio::join!(ask, reply);
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!(out["count"], 1);
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/audience/ai-filter",
            Some(json!({ "ask": " " })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // Suggested lists: an invalid one is dropped.
    let ask = w.call(&w.member, Method::POST, "/audience/ai-lists", None);
    let answer = json!({ "lists": [
        { "name": "Pune cafes", "description": "Close by", "filter": { "match": "ALL", "rules": [{ "field": "city", "op": "contains", "value": "pune" }], "groups": [] } },
        { "name": "", "filter": { "match": "ALL", "rules": [], "groups": [] } }
    ] })
    .to_string();
    let reply = w.h.ai_reply(ORG, Ok(&answer), 20);
    let ((s, out), _) = tokio::join!(ask, reply);
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!(out["items"].as_array().unwrap().len(), 1);
    assert_eq!(out["items"][0]["count"], 1);

    // The insight on one contact is kept for its Insight tab.
    let path = format!("/audience/insight/{a}");
    let ask = w.call(&w.member, Method::POST, &path, None);
    let answer = json!({ "summary": "A busy cafe.", "intent": "Curious", "nextStep": "Call", "reply": "Hi!" }).to_string();
    let reply = w.h.ai_reply(ORG, Ok(&answer), 20);
    let ((s, out), _) = tokio::join!(ask, reply);
    assert_eq!(s, StatusCode::OK, "{out}");
    let kept = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/audience/insight/{a}"),
            None,
        )
        .await;
    assert_eq!(kept["insight"]["summary"], "A busy cafe.", "{kept}");

    // The tagging job.
    let job = w
        .ok(
            &w.member,
            Method::POST,
            "/audience/ai-tag",
            Some(json!({ "ids": [a] })),
        )
        .await;
    assert!(job["id"].is_string(), "{job}");
    let run = w.h.run_jobs();
    let answer = json!({ "leads": [{ "id": a, "tags": ["Coffee", "coffee", "Weekend"], "confidence": 0.8 }] }).to_string();
    let reply = w.h.ai_reply(ORG, Ok(&answer), 20);
    tokio::join!(run, reply);
    let kept = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/audience/insight/{a}"),
            None,
        )
        .await;
    assert_eq!(kept["aiTags"], json!(["coffee", "weekend"]), "{kept}");
    let tagged = json!({ "match": "ALL", "rules": [{ "field": "aiTags", "op": "in", "values": ["coffee"] }], "groups": [] });
    let c = w
        .ok(
            &w.member,
            Method::POST,
            "/audience/count",
            Some(json!({ "filter": tagged })),
        )
        .await;
    assert_eq!(c["count"], 1);

    // The broadcast writer.
    let ask = w.call(
        &w.member,
        Method::POST,
        "/broadcasts-write",
        Some(json!({ "goal": "Invite to the tasting", "channel": "whatsapp" })),
    );
    let answer =
        json!({ "subject": "x", "message": "Hi {{ first_name }}, join our tasting on Friday." })
            .to_string();
    let reply = w.h.ai_reply(ORG, Ok(&answer), 20);
    let ((s, out), _) = tokio::join!(ask, reply);
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!(out["subject"], "", "only email has a subject");
    assert_eq!(out["warnings"], json!([]));
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/broadcasts-write",
            Some(json!({ "goal": "x", "channel": "fax" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // Every new MCP tool is listed.
    let mut mcp = w.h.mcp().await;
    let names: Vec<String> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    for n in [
        "crm_audience_stats",
        "crm_audience_fields",
        "crm_count_audience",
        "crm_list_audience",
        "crm_list_lists",
        "crm_save_list",
        "crm_delete_list",
        "crm_bulk_update_leads",
        "crm_bulk_delete_leads",
        "crm_clean_audience",
        "crm_ai_filter",
        "crm_ai_suggest_lists",
        "crm_audience_insight",
        "crm_start_ai_tagging",
        "crm_get_broadcast",
        "crm_preview_broadcast",
        "crm_set_broadcast_status",
        "crm_broadcast_recipients",
        "crm_set_recipient_outcome",
        "crm_get_safety",
        "crm_save_safety",
        "crm_pause_all_broadcasts",
        "crm_write_broadcast_message",
        "crm_lead_import_fields",
        "crm_import_leads",
        "crm_export_leads",
        "crm_parse_leads_from_text",
    ] {
        assert!(names.contains(&n.to_owned()), "{n}");
    }
    let stats = mcp
        .call("crm_audience_stats", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(stats["total"], 2);
    let page = mcp
        .call("crm_list_audience", json!({ "org": ORG, "q": "blue" }))
        .await
        .unwrap();
    assert_eq!(page["total"], 1);
    let fields = mcp
        .call("crm_lead_import_fields", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(fields["maxRows"], 2000);
    w.h.drop().await;
}
