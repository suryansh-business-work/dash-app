//! The Leads section end to end against MongoDB (`TEST_MONGODB_URI`): the lead form's rules, duplicates, the
//! forward-only status, the table with filters and Nearby, the rescore job, dynamic fields, the stage suggestion and
//! the lead MCP tools.

use crate::Crm;
use axum::http::{Method, StatusCode};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../../portal.json");
pub(super) const ORG: &str = "acme";

pub(super) struct World {
    pub(super) h: Harness,
    pub(super) owner: String,
    pub(super) member: String,
}

impl World {
    pub(super) async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/o/{ORG}/crm{path}"), body, Some(who))
            .await
    }

    async fn create(&self, values: Value) -> (StatusCode, Value) {
        self.call(
            &self.member,
            Method::POST,
            "/leads",
            Some(json!({ "values": values })),
        )
        .await
    }

    pub(super) async fn created(&self, values: Value) -> Value {
        let (s, body) = self.create(values).await;
        assert_eq!(s, StatusCode::CREATED, "{body}");
        body["lead"].clone()
    }
}

async fn world_with(events: bool) -> World {
    let ext = Crm::new("http://127.0.0.1:9/dns-query");
    let h = Harness::with_ext(DEFINITION, true, events, Some(Arc::new(ext))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "owner@acme.com", "owner", &["crm"], 1))
        .await;
    h.send(member_event(ORG, "sam@acme.com", "member", &["crm"], 2))
        .await;
    World {
        h,
        owner: sso("owner@acme.com", false),
        member: sso("sam@acme.com", false),
    }
}

pub(super) async fn world() -> World {
    world_with(false).await
}

pub(super) fn cafe(name: &str, phone: &str) -> Value {
    json!({
        "name": name,
        "category": "Cafe",
        "city": "Lucknow",
        "contacts": [{ "name": "Asha", "role": "Owner", "phone": phone, "whatsapp": "", "email": "" }],
    })
}

#[tokio::test]
async fn the_lead_form_checks_every_field_and_fills_defaults() {
    let w = world().await;
    let (s, body) = w
        .create(json!({ "name": "A", "contacts": [{ "phone": "12", "email": "nope" }], "website": "not a site" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let f = &body["fields"];
    assert_eq!(f["name"], "Lead name is too short");
    assert_eq!(f["contacts.0.phone"], "Enter a valid number");
    assert_eq!(f["contacts.0.email"], "Enter a valid email");
    assert!(f["website"].is_string(), "{f}");

    let (s, body) = w
        .create(json!({ "name": "Blue Cafe", "contacts": [] }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["fields"]["contacts"], "Add at least one contact");

    let lead = w.created(cafe("Blue Cafe", "+91 98765 43210")).await;
    let v = &lead["values"];
    assert_eq!(v["pipelineStage"], "new");
    assert_eq!(v["priority"], "medium");
    assert_eq!(v["leadType"], "business");
    // The primary contact is copied to the plain fields.
    assert_eq!(v["phone"], "+91 98765 43210");
    // The member who is not in the staff directory cannot be assigned.
    let (s, body) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/leads/{}/form", lead["id"].as_str().unwrap()),
            Some(json!({ "values": { "assignee": "ghost@else.com" }, "version": lead["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["fields"]["assignee"], "Pick a member of the CRM team");
    w.h.drop().await;
}

#[tokio::test]
async fn duplicates_are_refused_and_found_live() {
    let w = world().await;
    let first = w.created(cafe("Blue Cafe", "+91 98765 43210")).await;
    let (s, body) = w.create(cafe("Red Cafe", "+91 98765 43210")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(body["fields"]["contacts.0.phone"].is_string(), "{body}");

    let (s, body) = w
        .call(
            &w.member,
            Method::POST,
            "/leads/duplicates",
            Some(json!({ "contacts": [{ "phone": "+91 98765 43210" }] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["items"][0]["id"], first["id"]);
    assert_eq!(body["items"][0]["name"], "Blue Cafe");
    // The lead being edited is left out.
    let (_, body) = w
        .call(
            &w.member,
            Method::POST,
            "/leads/duplicates",
            Some(json!({ "contacts": [{ "phone": "+91 98765 43210" }], "exclude": first["id"] })),
        )
        .await;
    assert_eq!(body["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn a_lead_only_moves_forward() {
    let w = world().await;
    let lead = w.created(cafe("Blue Cafe", "+91 98765 43210")).await;
    let id = lead["id"].as_str().unwrap();
    let (s, body) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/status"),
            Some(json!({ "stage": "qualified", "version": lead["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["lead"]["values"]["pipelineStage"], "qualified");
    let allowed: Vec<bool> = body["status"]["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["allowed"].as_bool().unwrap())
        .collect();
    assert_eq!(&allowed[..3], &[false, false, true]);

    let (s, body) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/status"),
            Some(json!({ "stage": "new" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["fields"]["pipelineStage"]
            .as_str()
            .unwrap()
            .starts_with("A lead only moves forward")
    );

    let (s, body) = w
        .call(&w.member, Method::GET, &format!("/leads/{id}/status"), None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["pipelineStage"], "qualified");
    w.h.drop().await;
}

#[tokio::test]
async fn the_table_searches_filters_sorts_and_finds_nearby_leads() {
    let w = world().await;
    w.created(cafe("Blue Cafe", "+91 98765 43210")).await;
    let mut far = cafe("Mumbai Studio", "+91 98765 43211");
    far["city"] = json!("Mumbai");
    w.created(far).await;
    let mut pinned = cafe("Hazratganj Bakery", "+91 98765 43212");
    pinned["mapLink"] = json!("https://www.google.com/maps/@26.8500,80.9490,17z");
    pinned["priority"] = json!("high");
    w.created(pinned).await;

    let (s, body) = w
        .call(&w.member, Method::GET, "/leads?q=bakery", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["total"], 1);
    assert_eq!(body["items"][0]["values"]["name"], "Hazratganj Bakery");

    let filters =
        urlencoding(&json!([{ "field": "priority", "op": "eq", "value": "high" }]).to_string());
    let (_, body) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/leads?filters={filters}"),
            None,
        )
        .await;
    assert_eq!(body["total"], 1);

    let (_, body) = w
        .call(
            &w.member,
            Method::GET,
            "/leads?sort=name&dir=desc&pageSize=10",
            None,
        )
        .await;
    let names: Vec<&str> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["values"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Mumbai Studio", "Hazratganj Bakery", "Blue Cafe"]);

    // Nearby Lucknow's centre: the Mumbai lead is far away; nearest first.
    let (_, body) = w
        .call(
            &w.member,
            Method::GET,
            "/leads?lat=26.8467&lng=80.9462&radiusKm=10",
            None,
        )
        .await;
    assert_eq!(body["total"], 2, "{body}");
    assert!(
        body["items"][0]["distanceKm"].as_f64().unwrap()
            <= body["items"][1]["distanceKm"].as_f64().unwrap()
    );

    let (s, _) = w
        .call(&w.member, Method::GET, "/leads?filters=nope", None)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

pub(super) fn urlencoding(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[tokio::test]
async fn editing_deleting_and_stale_versions() {
    let w = world().await;
    let lead = w.created(cafe("Blue Cafe", "+91 98765 43210")).await;
    let id = lead["id"].as_str().unwrap();
    let (s, body) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/leads/{id}/form"),
            Some(json!({ "values": { "notes": "Called" }, "version": lead["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["lead"]["values"]["notes"], "Called");
    assert_eq!(body["lead"]["values"]["name"], "Blue Cafe");

    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/leads/{id}/form"),
            Some(json!({ "values": { "notes": "Old" }, "version": lead["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);

    let (s, body) = w
        .call(&w.member, Method::GET, &format!("/leads/{id}/form"), None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["lead"]["id"], json!(id));
    assert!(body["stages"][0]["allowed"].is_boolean());
    assert!(
        body["cities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c == "Lucknow")
    );

    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/leads/{id}/form"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = w
        .call(&w.member, Method::GET, &format!("/leads/{id}/form"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn recalculating_scores_runs_as_a_job() {
    let w = world().await;
    w.created(cafe("Blue Cafe", "+91 98765 43210")).await;
    w.created(cafe("Red Cafe", "+91 98765 43211")).await;
    let (s, job) = w
        .call(&w.member, Method::POST, "/leads/rescore", None)
        .await;
    assert_eq!(s, StatusCode::CREATED, "{job}");
    assert_eq!(job["kind"], "lead-rescore");
    w.h.run_jobs().await;
    let (_, list) =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/jobs/{}", job["id"].as_str().unwrap()),
            None,
            Some(&w.member),
        )
        .await;
    assert_eq!(list["status"], "completed", "{list}");
    assert_eq!(list["succeeded"], 2);
    w.h.drop().await;
}

#[tokio::test]
async fn dynamic_fields_change_one_at_a_time() {
    let w = world().await;
    let field = json!({ "label": "Seats", "kind": "number", "required": false, "leadTypes": [] });
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/settings/fields/new",
            Some(field.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, body) = w
        .call(&w.owner, Method::PUT, "/settings/fields/new", Some(field))
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let key = body["field"]["key"].as_str().unwrap().to_owned();
    let (s, body) = w
        .call(&w.owner, Method::PUT, "/settings/fields/new", Some(json!({ "label": "Vibe", "kind": "select", "options": [{ "value": "calm", "label": "Calm" }] })))
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let vibe = body["field"]["key"].as_str().unwrap().to_owned();

    let (s, body) = w
        .call(
            &w.owner,
            Method::POST,
            "/settings/fields/reorder",
            Some(json!({ "keys": [vibe, key] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["fields"][0]["key"], json!(vibe));

    // Switching it off keeps it but hides it from the form.
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/settings/fields/{key}"),
            Some(json!({ "label": "Seats", "kind": "number", "active": false })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (_, meta) = w.call(&w.member, Method::GET, "/leads/meta", None).await;
    assert_eq!(meta["fields"].as_array().unwrap().len(), 1);

    let mut lead = cafe("Blue Cafe", "+91 98765 43210");
    lead["customValues"] = json!({ vibe.clone(): "loud" });
    let (s, body) = w.create(lead).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["fields"][format!("custom.{vibe}")].is_string(),
        "{body}"
    );

    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/settings/fields/{key}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, body) = w
        .call(&w.owner, Method::GET, "/settings/fields", None)
        .await;
    assert_eq!(body["fields"].as_array().unwrap().len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn removing_a_stage_with_leads_needs_a_destination() {
    let w = world().await;
    w.created(cafe("Blue Cafe", "+91 98765 43210")).await;
    let (_, body) = w
        .call(&w.owner, Method::GET, "/settings/stages", None)
        .await;
    let kept: Vec<Value> = body["stages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["key"] != "new")
        .cloned()
        .collect();
    let (s, err) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings/stages",
            Some(json!({ "stages": kept, "revision": body["revision"] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["issues"][0]["code"], "STAGE_HAS_LEADS");
    let (s, saved) = w
        .call(&w.owner, Method::PUT, "/settings/stages", Some(json!({ "stages": kept, "revision": body["revision"], "reassign": { "new": "contacted" } })))
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["moved"], 1);
    w.h.drop().await;
}

/// The stages of a lead type as the settings page reads them.
async fn stages_for(w: &World, lead_type: &str) -> Value {
    let (s, body) = w
        .call(
            &w.owner,
            Method::GET,
            &format!("/settings/stages?type={lead_type}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    body
}

fn keys(stages: &Value) -> Vec<&str> {
    stages
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["key"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn a_lead_type_gets_its_own_stages_and_can_share_again() {
    let w = world().await;
    let biz = w.created(cafe("Blue Cafe", "+91 98765 43210")).await;
    let mut v = cafe("Red Partner", "+91 98765 43211");
    v["leadType"] = json!("partner");
    let partner = w.created(v).await;
    let (biz, partner) = (
        biz["id"].as_str().unwrap().to_owned(),
        partner["id"].as_str().unwrap().to_owned(),
    );

    // Until it is saved, a type reads the shared list.
    let read = stages_for(&w, "partner").await;
    assert_eq!(
        (&read["own"], &read["revision"]),
        (&json!(false), &json!(0))
    );
    assert_eq!(keys(&read["stages"]).len(), 7);
    assert_eq!(read["counts"], json!({ "new": 1 }), "only partner leads");
    let (s, _) = w
        .call(&w.owner, Method::GET, "/settings/stages?type=nobody", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Its own list: New, Agreement (new here), Won and Lost.
    let mut own: Vec<Value> = read["stages"].as_array().unwrap().clone();
    own.retain(|s| ["new", "converted", "lost"].contains(&s["key"].as_str().unwrap()));
    let mut agreement = own[0].clone();
    agreement["key"] = json!("");
    agreement["name"] = json!("Agreement");
    own.insert(1, agreement);
    let save = |stages: &[Value], revision: i64| json!({ "leadType": "partner", "stages": stages, "revision": revision });
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/settings/stages",
            Some(save(&own, 0)),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, saved) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings/stages",
            Some(save(&own, 0)),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(
        (&saved["own"], &saved["revision"]),
        (&json!(true), &json!(1))
    );
    assert_eq!(
        keys(&saved["stages"]),
        ["new", "agreement", "converted", "lost"]
    );
    let flags: Vec<(&str, bool)> = saved["leadTypes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["value"].as_str().unwrap(), t["own"].as_bool().unwrap()))
        .collect();
    assert!(flags.contains(&("partner", true)) && flags.contains(&("business", false)));
    // The shared list did not change, and counts only the leads that use it.
    let shared = stages_for(&w, "").await;
    assert_eq!(keys(&shared["stages"]).len(), 7);
    assert_eq!(shared["counts"], json!({ "new": 1 }));

    // A key means one outcome everywhere: every report over all types reads it that way.
    let mut clash = own.clone();
    clash[0]["outcome"] = json!("lost");
    clash.swap(0, 3);
    let (s, err) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings/stages",
            Some(save(&clash, 1)),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        err["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["code"] == "OUTCOME_SHARED"),
        "{err}"
    );

    // A partner lead moves through its own stages; a business lead cannot use them.
    let status = |id: &str| format!("/leads/{id}/status");
    let (s, moved) = w
        .call(
            &w.member,
            Method::POST,
            &status(&partner),
            Some(json!({ "stage": "agreement" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{moved}");
    assert_eq!(keys(&moved["status"]["stages"]).len(), 4);
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &status(&biz),
            Some(json!({ "stage": "agreement" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // The board, the all-types filter and the form know both lists.
    let (_, board) = w.call(&w.member, Method::GET, "/pipeline", None).await;
    assert_eq!(keys(&board["columns"]).len(), 8, "{board}");
    assert_eq!(keys(&board["stages"]).len(), 7);
    assert_eq!(keys(&board["stagesByType"]["partner"]).len(), 4);
    let (_, board) = w
        .call(&w.member, Method::GET, "/pipeline?type=partner", None)
        .await;
    assert_eq!(
        keys(&board["columns"]),
        ["new", "agreement", "converted", "lost"]
    );
    assert_eq!(board["columns"][1]["total"], 1);
    let (_, all) = w
        .call(&w.member, Method::GET, "/settings/stages/all", None)
        .await;
    assert_eq!(keys(&all["stages"]).len(), 8);

    // A lead that changes type keeps the nearest stage its new type has.
    let (s, changed) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/leads/{partner}/form"),
            Some(json!({ "values": { "leadType": "business" }, "version": moved["lead"]["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{changed}");
    assert_eq!(changed["lead"]["values"]["pipelineStage"], "new");
    let (_, back) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/leads/{partner}/form"),
            Some(json!({ "values": { "leadType": "partner" }, "version": changed["lead"]["version"] })),
        )
        .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &status(&partner),
            Some(json!({ "stage": "agreement" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{back}");

    // Back to the shared list: the leads of a stage it does not have need a place to go.
    let share = |to: Value| json!({ "leadType": "partner", "revision": 1, "reassign": to });
    let path = "/settings/stages/share";
    let (s, _) = w
        .call(&w.member, Method::POST, path, Some(share(json!({}))))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, err) = w
        .call(&w.owner, Method::POST, path, Some(share(json!({}))))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["issues"][0]["stage"], "agreement");
    let (s, done) = w
        .call(
            &w.owner,
            Method::POST,
            path,
            Some(share(json!({ "agreement": "negotiation" }))),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!((&done["own"], &done["moved"]), (&json!(false), &json!(1)));
    let lead =
        w.h.records
            .get(ORG, "leads", &partner)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(lead.values["pipelineStage"], "negotiation");
    assert_eq!(lead.values["stage"], "qualified");
    // Nothing of its own is left to remove.
    let (s, _) = w
        .call(&w.owner, Method::POST, path, Some(share(json!({}))))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_stage_mcp_tools_take_a_lead_type_and_ask_first() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let read = mcp
        .call(
            "crm_list_stages",
            json!({ "org": ORG, "leadType": "partner" }),
        )
        .await
        .unwrap();
    let mut own = read["stages"].clone();
    own.as_array_mut().unwrap().remove(1);
    let save = json!({ "org": ORG, "reason": "Partners skip a call", "confirm": true, "leadType": "partner", "stages": own, "revision": 0 });
    let saved = mcp.call("crm_save_stages", save).await.unwrap();
    assert_eq!(
        (&saved["own"], &saved["revision"]),
        (&json!(true), &json!(1))
    );
    let share =
        json!({ "org": ORG, "reason": "One list again", "leadType": "partner", "revision": 1 });
    assert!(mcp.call("crm_share_stages", share.clone()).await.is_err());
    let mut sure = share;
    sure["confirm"] = json!(true);
    let shared = mcp.call("crm_share_stages", sure).await.unwrap();
    assert_eq!(shared["own"], false);
    assert_eq!(keys(&shared["stages"]).len(), 7);
    w.h.drop().await;
}

#[tokio::test]
async fn the_ai_suggests_stages_without_saving_them() {
    let w = world_with(true).await;
    let (s, body) = w
        .call(
            &w.owner,
            Method::POST,
            "/settings/stages/suggest",
            Some(json!({ "goal": "x".repeat(601) })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["fields"]["goal"].is_string());
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/settings/stages/suggest",
            Some(json!({ "goal": "Cafes" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let h = w.h.records.clone();
    let task = tokio::spawn(async move {
        crate::leads::settings::suggest_stages(
            &h,
            ORG,
            "",
            "Win cafes in Lucknow",
            "owner@acme.com",
        )
        .await
    });
    w.h.ai_reply(
        ORG,
        Ok(r#"{ "stages": [
            { "name": "New", "description": "Just added", "exitCriteria": "Called", "phase": "marketing", "outcome": "open", "probability": 5, "targetDays": 2, "tone": "info" },
            { "name": "Tasting booked", "description": "", "exitCriteria": "", "phase": "sales", "outcome": "open", "probability": 50, "targetDays": 7, "tone": "accent" },
            { "name": "Won", "description": "", "exitCriteria": "", "phase": "sales", "outcome": "won", "probability": 100, "targetDays": null, "tone": "success" },
            { "name": "Lost", "description": "", "exitCriteria": "", "phase": "sales", "outcome": "lost", "probability": 0, "targetDays": null, "tone": "error" }
        ], "reason": "Short and simple." }"#),
        100,
    )
    .await;
    let answer = task.await.unwrap().unwrap();
    assert_eq!(answer["stages"][0]["key"], "new");
    assert_eq!(answer["stages"].as_array().unwrap().len(), 4);
    assert_eq!(answer["reason"], "Short and simple.");
    // Nothing was saved.
    let (_, body) = w
        .call(&w.owner, Method::GET, "/settings/stages", None)
        .await;
    assert_eq!(body["stages"].as_array().unwrap().len(), 7);
    w.h.drop().await;
}

#[tokio::test]
async fn the_lead_mcp_tools_work_leads_and_ask_before_hard_changes() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let names: Vec<String> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for n in [
        "crm_search_leads",
        "crm_get_lead",
        "crm_create_lead",
        "crm_update_lead",
        "crm_delete_lead",
        "crm_lead_status",
        "crm_move_lead_stage",
        "crm_list_staff",
        "crm_assign_lead",
        "crm_check_duplicates",
        "crm_email_statuses",
        "crm_recalculate_scores",
        "crm_job_status",
        "crm_list_stages",
        "crm_save_stages",
        "crm_share_stages",
        "crm_suggest_stages",
        "crm_list_custom_fields",
        "crm_save_custom_field",
        "crm_delete_custom_field",
        "crm_reorder_custom_fields",
        "crm_set_lead_custom_values",
    ] {
        assert!(names.iter().any(|x| x == n), "missing {n}");
    }

    let made = mcp
        .call("crm_create_lead", json!({ "org": ORG, "reason": "Adding a lead from research", "values": cafe("Blue Cafe", "+91 98765 43210") }))
        .await
        .unwrap();
    let id = made["lead"]["id"].as_str().unwrap().to_owned();
    let found = mcp
        .call("crm_search_leads", json!({ "org": ORG, "q": "blue" }))
        .await
        .unwrap();
    assert_eq!(found["total"], 1);

    let staff = mcp
        .call("crm_list_staff", json!({ "org": ORG }))
        .await
        .unwrap();
    assert!(
        staff["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["email"] == "sam@acme.com"),
        "{staff}"
    );
    let assigned = mcp
        .call("crm_assign_lead", json!({ "org": ORG, "reason": "Sam covers Lucknow", "id": id, "assignee": "sam@acme.com" }))
        .await
        .unwrap();
    assert_eq!(assigned["lead"]["values"]["assignee"], "sam@acme.com");

    // Moving the status needs confirm.
    let refused = mcp
        .call(
            "crm_move_lead_stage",
            json!({ "org": ORG, "reason": "They replied", "id": id, "stage": "contacted" }),
        )
        .await;
    assert!(refused.is_err());
    let moved = mcp
        .call("crm_move_lead_stage", json!({ "org": ORG, "reason": "They replied", "confirm": true, "id": id, "stage": "contacted" }))
        .await
        .unwrap();
    assert_eq!(moved["lead"]["values"]["pipelineStage"], "contacted");
    let status = mcp
        .call("crm_lead_status", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(status["stages"][0]["allowed"], false);

    let dups = mcp
        .call(
            "crm_check_duplicates",
            json!({ "org": ORG, "contacts": [{ "phone": "+91 98765 43210" }] }),
        )
        .await
        .unwrap();
    assert_eq!(dups["items"][0]["id"], json!(id));

    let field = mcp
        .call("crm_save_custom_field", json!({ "org": ORG, "reason": "Track seats", "field": { "label": "Seats", "kind": "number" } }))
        .await
        .unwrap();
    let key = field["field"]["key"].as_str().unwrap().to_owned();
    let set = mcp
        .call(
            "crm_set_lead_custom_values",
            json!({ "org": ORG, "reason": "Counted", "id": id, "values": { key.clone(): 40 } }),
        )
        .await
        .unwrap();
    assert!(set.to_string().contains("40"), "{set}");
    let fields = mcp
        .call("crm_list_custom_fields", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(fields["fields"].as_array().unwrap().len(), 1);

    let stages = mcp
        .call("crm_list_stages", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(stages["counts"]["contacted"], 1);

    let job = mcp
        .call(
            "crm_recalculate_scores",
            json!({ "org": ORG, "reason": "Model changed" }),
        )
        .await
        .unwrap();
    w.h.run_jobs().await;
    let done = mcp
        .call("crm_job_status", json!({ "org": ORG, "id": job["id"] }))
        .await
        .unwrap();
    assert_eq!(done["status"], "completed");

    let statuses = mcp
        .call(
            "crm_email_statuses",
            json!({ "org": ORG, "emails": ["a@b.com"] }),
        )
        .await
        .unwrap();
    assert_eq!(statuses["statuses"]["a@b.com"]["status"], "not-checked");

    assert!(
        mcp.call(
            "crm_delete_lead",
            json!({ "org": ORG, "reason": "Closed down", "id": id })
        )
        .await
        .is_err()
    );
    mcp.call(
        "crm_delete_lead",
        json!({ "org": ORG, "reason": "Closed down", "confirm": true, "id": id }),
    )
    .await
    .unwrap();
    let found = mcp
        .call("crm_search_leads", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(found["total"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_lead_that_changed_mid_save_rolls_the_whole_stage_save_back() {
    let w = world().await;
    let lead = w.created(cafe("Blue Cafe", "+91 98765 43210")).await;
    let id = lead["id"].as_str().unwrap().to_owned();
    let records = &w.h.records;
    let stale = records
        .get(ORG, crate::leads::service::MODULE, &id)
        .await
        .unwrap()
        .unwrap();
    // Someone edits the lead after it was read for the move.
    let mut values = stale.values.clone();
    values.insert("website".into(), json!("https://blue.cafe"));
    let done = records
        .update(
            ORG,
            crate::leads::service::MODULE,
            &id,
            &values,
            stale.version,
            &portal_engine::records::Actor::person("sam@acme.com"),
        )
        .await
        .unwrap();
    assert!(matches!(done, portal_engine::records::Outcome::Done(_)));
    let before = crate::store::pipelines_of(&records.db, ORG).await.unwrap();
    let revision = before.shared.revision;
    let mut next = before.shared.stages.clone();
    next.retain(|s| s.key != "new");
    let target = crate::leads::settings::Target {
        kind: crate::store::stages_kind(None),
        next: &next,
        keep: true,
        revision,
    };
    let moves = vec![(stale, "new".to_owned(), "contacted".to_owned())];
    let err =
        crate::leads::settings::save_and_move(records, ORG, &target, &moves, "owner@acme.com")
            .await
            .unwrap_err();
    assert_eq!(err.status, StatusCode::CONFLICT);
    // Nothing was saved: the pipeline still has "new" and the lead is still in it.
    let after = crate::store::pipelines_of(&records.db, ORG).await.unwrap();
    assert_eq!(after, before);
    let lead = records
        .get(ORG, crate::leads::service::MODULE, &id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lead.values["pipelineStage"], "new");
    w.h.drop().await;
}

#[tokio::test]
async fn leads_sit_on_their_area_and_nearby_starts_from_the_location_list() {
    let w = world().await;
    let (_, list) = w
        .call(&w.member, Method::GET, "/settings/locations", None)
        .await;
    assert_eq!(list["revision"], 0);
    let mut cities = list["cities"].as_array().unwrap().clone();
    let lucknow = cities.iter_mut().find(|c| c["name"] == "Lucknow").unwrap();
    lucknow["areas"] = json!([{ "name": "Gomti Nagar", "lat": 26.8500, "lng": 81.0000 }]);
    // Members cannot change the list; a bad list is refused field by field.
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/settings/locations",
            Some(json!({ "cities": cities, "revision": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, err) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings/locations",
            Some(json!({ "cities": [{ "name": "", "lat": 1, "lng": 1 }], "revision": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["fields"]["cities.0.name"], "City name is required");
    let (s, saved) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings/locations",
            Some(json!({ "cities": cities, "revision": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["job"]["kind"], "lead-locate");
    w.h.run_jobs().await;

    let mut v = cafe("Gomti Cafe", "+91 98765 43210");
    v["area"] = json!("Gomti Nagar");
    w.created(v).await;
    w.created(cafe("City Cafe", "+91 98765 43211")).await;
    let (_, places) = w.call(&w.member, Method::GET, "/places", None).await;
    assert!(
        places["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["areas"][0]["name"] == "Gomti Nagar")
    );

    // Around the area: the area lead is AREA-precise and nearest.
    let (s, body) = w
        .call(
            &w.member,
            Method::GET,
            "/leads?city=Lucknow&area=Gomti%20Nagar&radiusKm=10",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["total"], 2, "{body}");
    assert_eq!(body["items"][0]["values"]["name"], "Gomti Cafe");
    assert_eq!(body["items"][0]["geoPrecision"], "area");
    assert_eq!(body["items"][1]["geoPrecision"], "city");
    let (s, _) = w
        .call(
            &w.member,
            Method::GET,
            "/leads?city=Atlantis&radiusKm=10",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::PRECONDITION_FAILED);
    let (s, _) = w
        .call(&w.member, Method::GET, "/leads?lat=26.8&radiusKm=10", None)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // "Locate leads" places every lead again in the background.
    let (s, job) = w.call(&w.member, Method::POST, "/leads/locate", None).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(job["kind"], "lead-locate");
    w.h.run_jobs().await;
    w.h.drop().await;
}

#[tokio::test]
async fn the_lead_form_needs_a_category_and_offers_its_catalogue_services() {
    let w = world().await;
    let mut v = cafe("Blue Cafe", "+91 98765 43210");
    v["category"] = json!("  ");
    let (s, err) = w.create(v).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["fields"]["category"], "Category is required");
    let (_, meta) = w.call(&w.member, Method::GET, "/leads/meta", None).await;
    assert!(meta["categories"].is_array(), "{meta}");
    assert!(meta["areas"].is_object());
    // No category yet: no services.
    let (s, body) = w
        .call(
            &w.member,
            Method::GET,
            "/leads/service-titles?leadType=business&category=",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["titles"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn a_field_on_an_option_list_follows_the_list() {
    let w = world().await;
    let lists = "/option-lists";
    let (s, made) = w
        .call(
            &w.owner,
            Method::POST,
            lists,
            Some(json!({ "name": "Amenities", "starter": ["Parking", "Stage"] })),
        )
        .await;
    assert!(s.is_success(), "{made}");
    let field = |list: &str| json!({ "label": "Amenity", "kind": "select", "optionList": list, "leadTypes": ["business"] });
    let path = "/settings/fields/new";
    let (s, e) = w
        .call(&w.owner, Method::PUT, path, Some(field("nothing")))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["0.optionList"],
        "Pick one of your option lists."
    );
    let (s, saved) = w
        .call(&w.owner, Method::PUT, path, Some(field("amenities")))
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    let key = saved["field"]["key"].as_str().unwrap().to_owned();
    let offered = |v: &Value| -> Vec<String> {
        v["fields"][0]["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["value"].as_str().unwrap().to_owned())
            .collect()
    };
    let (_, meta) = w.call(&w.member, Method::GET, "/leads/meta", None).await;
    assert_eq!(offered(&meta), ["Parking", "Stage", "Other"]);

    let mut v = cafe("Blue Cafe", "+91 98765 43210");
    v["customValues"] = json!({ key.clone(): "Stage" });
    let lead = w.created(v.clone()).await;
    let id = lead["id"].as_str().unwrap();

    // The entry is switched off: new leads lose it, this lead keeps it and can still be saved.
    let (_, rows) = w
        .call(
            &w.owner,
            Method::GET,
            "/option-lists/amenities/values",
            None,
        )
        .await;
    let stage = rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "Stage")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/option-lists/amenities/values/{stage}"),
            Some(json!({ "active": false })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (_, meta) = w.call(&w.member, Method::GET, "/leads/meta", None).await;
    assert_eq!(offered(&meta), ["Parking", "Other"]);
    v["company"] = json!("Blue Foods");
    let (s, body) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/leads/{id}/form"),
            Some(json!({ "values": v, "version": lead["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let mut other = cafe("Red Cafe", "+91 98765 43211");
    other["customValues"] = json!({ key.clone(): "Stage" });
    let (s, e) = w.create(other).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"][format!("custom.{key}")],
        "Pick one of the options for Amenity"
    );

    // The assistant reads the stage, the source and the dynamic values by their names.
    let (text, _) = crate::leads::ai::context(&w.h.records, ORG, id)
        .await
        .unwrap();
    for line in ["Type: Business", "Stage: New", "Amenity: Stage"] {
        assert!(text.contains(line), "{line} is not in {text}");
    }

    // A list in use stays, and so does one the lead form reads.
    let (s, e) = w
        .call(&w.owner, Method::DELETE, "/option-lists/amenities", None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(e["error"].as_str().unwrap().contains(": Amenity."), "{e}");
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            "/option-lists/community-types",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    w.h.drop().await;
}

#[tokio::test]
async fn the_community_and_collaboration_lists_are_the_organizations_own() {
    let w = world().await;
    let (_, meta) = w.call(&w.member, Method::GET, "/leads/meta", None).await;
    assert_eq!(
        meta["options"]["meetupFrequencies"],
        json!([
            { "value": "One-time", "label": "One-time" }, { "value": "Weekly", "label": "Weekly" },
            { "value": "Monthly", "label": "Monthly" }, { "value": "Frequently", "label": "Frequently" },
            { "value": "Other", "label": "Other" },
        ])
    );
    // Adding an entry makes the list the organization's own, with the entries it started from.
    let (s, body) = w
        .call(
            &w.owner,
            Method::POST,
            "/option-lists/meetup-frequencies/values",
            Some(json!({ "name": "Daily" })),
        )
        .await;
    assert!(s.is_success(), "{body}");
    let (_, meta) = w.call(&w.member, Method::GET, "/leads/meta", None).await;
    let names: Vec<&str> = meta["options"]["meetupFrequencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["value"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "One-time",
            "Weekly",
            "Monthly",
            "Frequently",
            "Daily",
            "Other"
        ]
    );
    // Two calls at once make each built-in list once.
    let get = || w.call(&w.owner, Method::GET, "/option-lists", None);
    let _ = tokio::join!(get(), get());
    let (_, all) = get().await;
    let keys: Vec<&str> = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "collaboration-types",
            "community-types",
            "lead-categories",
            "meetup-frequencies"
        ]
    );
    assert!(
        all["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["builtIn"] == true)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_lead_form_shows_its_details_for_the_types_an_admin_picks() {
    let w = world().await;
    let path = "/settings/lead-form";
    let (_, now) = w.call(&w.member, Method::GET, path, None).await;
    assert_eq!(now["revision"], 0);
    assert_eq!(now["groups"][1]["id"], "creator");
    assert_eq!(now["groups"][1]["leadTypes"], json!(["creator"]));
    let change = json!({ "groups": { "creator": { "every": false, "leadTypes": ["partner"] }, "services": { "every": false, "leadTypes": [] } }, "revision": 0 });
    let (s, _) = w
        .call(&w.member, Method::PUT, path, Some(change.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, saved) = w
        .call(&w.owner, Method::PUT, path, Some(change.clone()))
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["revision"], 1);
    let (s, _) = w.call(&w.owner, Method::PUT, path, Some(change)).await;
    assert_eq!(s, StatusCode::CONFLICT, "a stale revision");
    let (_, meta) = w.call(&w.member, Method::GET, "/leads/meta", None).await;
    assert_eq!(
        meta["groups"]["creator"],
        json!({ "every": false, "leadTypes": ["partner"] })
    );
    assert_eq!(
        meta["groups"]["services"],
        json!({ "every": false, "leadTypes": [] })
    );
    assert_eq!(
        meta["groups"]["community"]["leadTypes"],
        json!(["community"])
    );

    let mut mcp = w.h.mcp().await;
    let read = mcp
        .call("crm_get_lead_form", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(read["revision"], 1);
    let out = mcp
        .call("crm_save_lead_form", json!({ "org": ORG, "reason": "Everyone has a handle", "groups": { "online": { "every": true } }, "revision": 1 }))
        .await
        .unwrap();
    assert_eq!(out["groups"][0]["every"], true);
    assert_eq!(out["groups"][1]["leadTypes"], json!(["partner"]));
    w.h.drop().await;
}

#[tokio::test]
async fn the_city_list_starts_empty_outside_india() {
    let w = world().await;
    let cities = || w.call(&w.member, Method::GET, "/settings/locations", None);
    let (_, india) = cities().await;
    assert!(india["cities"].as_array().unwrap().len() > 30);
    let euros = json!({ "id": "1", "title": "App settings", "values": { "currency": "EUR" }, "changed": ["currency"] });
    w.h.send(portal_engine::events::Envelope::new(
        "admin.app-settings.updated",
        "admin",
        ORG,
        "owner@acme.com",
        0,
        euros,
    ))
    .await;
    let (_, abroad) = cities().await;
    assert_eq!(abroad["cities"], json!([]));
    w.h.drop().await;
}
