//! The tech API end to end against MongoDB (`TEST_MONGODB_URI`): an owner and a member of one organization, records
//! seeded the way the module API writes them.

use crate::Tech;
use crate::clock::{format, now_ms, today};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::records::Actor;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");
pub const ORG: &str = "acme";

pub struct World {
    pub h: Harness,
    pub owner: String,
    pub dev: String,
    /// dashapp's platform team.
    pub root: String,
}

impl World {
    pub async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/o/{ORG}/tech{path}"), body, Some(who))
            .await
    }

    pub async fn seed(&self, module: &str, values: Value) -> String {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(ORG, module, &values, None, &Actor::person("seed@acme.com"))
            .await
            .unwrap_or_else(|e| panic!("seed {module}: {} {:?}", e.message, e.extra))
            .id
    }
}

async fn world() -> World {
    world_of(Tech::default()).await
}

pub async fn world_of(tech: Tech) -> World {
    world_with(tech, false).await
}

/// The same, with events to the other portals on or off.
pub async fn world_with(tech: Tech, events: bool) -> World {
    let h = Harness::with_ext(DEFINITION, true, events, Some(Arc::new(tech))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "olga@acme.com", "owner", &["tech"], 1))
        .await;
    h.send(member_event(ORG, "dev@acme.com", "member", &["tech"], 1))
        .await;
    World {
        h,
        owner: sso("olga@acme.com", false),
        dev: sso("dev@acme.com", false),
        root: sso("root@dashapp.cloud", true),
    }
}

#[tokio::test]
async fn flags_groups_targeting_and_files() {
    let w = world().await;
    let (s, group) = w
        .call(
            &w.dev,
            Method::POST,
            "/flags",
            Some(json!({ "key": "checkout", "name": "Checkout", "enabled": true })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{group}");
    let gid = group["flag"]["id"].as_str().unwrap().to_owned();
    let (s, child) = w
        .call(
            &w.dev,
            Method::POST,
            "/flags",
            Some(json!({ "key": "new-cart", "name": "New cart", "enabled": true, "group": gid, "rolloutPercent": 0, "includeEmails": "vip@example.com", "includeDomains": ["@Acme.com"] })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{child}");
    let cid = child["flag"]["id"].as_str().unwrap().to_owned();
    // Bad key, and a group inside a group.
    let (s, bad) = w
        .call(
            &w.dev,
            Method::POST,
            "/flags",
            Some(json!({ "key": "Bad Key", "name": "x", "group": cid })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        bad["fields"]["key"],
        "Key may contain lowercase letters, digits, dashes and underscores"
    );
    assert_eq!(
        bad["fields"]["group"],
        "\"new-cart\" sits inside another group, so it cannot be a group."
    );
    // Targeting.
    let (_, d) = w
        .call(
            &w.dev,
            Method::POST,
            "/flags/evaluate",
            Some(json!({ "email": "vip@example.com" })),
        )
        .await;
    let cart = d["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["key"] == "new-cart")
        .unwrap()
        .clone();
    assert_eq!(cart["on"], true);
    assert_eq!(cart["reason"], "This person is targeted.");
    let (_, d) = w
        .call(
            &w.dev,
            Method::POST,
            "/flags/evaluate",
            Some(json!({ "email": "a@acme.com" })),
        )
        .await;
    assert_eq!(
        d["decisions"][1]["reason"],
        "Their email domain is targeted."
    );
    // Switching the group off switches the child off.
    let (s, _) = w
        .call(
            &w.dev,
            Method::POST,
            &format!("/flags/{gid}/toggle"),
            Some(json!({ "enabled": false, "version": 1 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (_, list) = w.call(&w.dev, Method::GET, "/flags", None).await;
    let c = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == cid)
        .unwrap()
        .clone();
    assert_eq!(c["effective"], false);
    assert_eq!(c["groupKey"], "checkout");
    // The key never changes; a stale version is refused.
    let (s, e) = w
        .call(
            &w.dev,
            Method::PUT,
            &format!("/flags/{cid}"),
            Some(json!({ "version": 1, "key": "other", "name": "New cart" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["key"], "A flag's key cannot change.");
    let (s, _) = w
        .call(
            &w.dev,
            Method::PUT,
            &format!("/flags/{gid}"),
            Some(json!({ "version": 1, "name": "Checkout" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    // A group with flags inside cannot go.
    let (s, e) = w
        .call(&w.dev, Method::DELETE, &format!("/flags/{gid}"), None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(
        e["error"],
        "This group still has flags inside it. Move or delete them first."
    );
    // Export, then import into the same organization with one new flag.
    let (_, file) = w.call(&w.dev, Method::GET, "/flags/export", None).await;
    assert_eq!(file["flagExport"], 1);
    assert_eq!(file["flags"][1]["parentKey"], "checkout");
    let mut flags = file["flags"].as_array().unwrap().clone();
    flags.push(json!({ "key": "dark-mode", "name": "Dark mode", "enabled": true, "parentKey": "checkout" }));
    let (s, r) = w
        .call(
            &w.dev,
            Method::POST,
            "/flags/import",
            Some(json!({ "flags": flags })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        (r["created"].as_i64(), r["updated"].as_i64()),
        (Some(1), Some(2))
    );
    let (s, r) = w
        .call(
            &w.dev,
            Method::POST,
            "/flags/import",
            Some(json!({ "nope": [] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    w.h.drop().await;
}

#[tokio::test]
async fn settings_belong_to_owners_and_admins() {
    let w = world().await;
    let (s, all) = w.call(&w.dev, Method::GET, "/settings", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(all["canManage"], false);
    assert_eq!(all["settings"]["deletions"]["retentionDays"], 30);
    let (s, _) = w
        .call(
            &w.dev,
            Method::PUT,
            "/settings/deletions",
            Some(json!({ "retentionDays": 10 })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings/deletions",
            Some(json!({ "retentionDays": 400 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["retentionDays"],
        "Use a whole number of days from 1 to 365."
    );
    let (s, saved) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings/deletions",
            Some(json!({ "retentionDays": 10 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(saved["settings"]["deletions"]["retentionDays"], 10);
    // What dashapp runs for everyone is the platform team's, even for an owner.
    for section in [
        "rate-limits",
        "authentication",
        "backups",
        "installers",
        "note-taker",
    ] {
        assert!(saved["settings"].get(section).is_none(), "{section}");
        let (s, _) = w
            .call(
                &w.owner,
                Method::PUT,
                &format!("/settings/{section}"),
                Some(json!({})),
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{section}");
    }
    let (_, all) = w.call(&w.root, Method::GET, "/settings", None).await;
    assert_eq!(all["settings"].as_object().unwrap().len(), 10);
    let (s, _) = w
        .call(&w.owner, Method::PUT, "/settings/nope", Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // A deletion asked for now waits the new 10 days.
    let (s, r) = w
        .call(
            &w.dev,
            Method::POST,
            "/deletions",
            Some(json!({ "email": "Gone@Example.com", "reason": "Moving on" })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    assert_eq!(
        r["request"]["values"]["scheduledDeleteAt"],
        add_days(&today(), 10)
    );
    let id = r["request"]["id"].as_str().unwrap().to_owned();
    let (s, _) = w
        .call(
            &w.dev,
            Method::POST,
            "/deletions",
            Some(json!({ "email": "gone@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (_, list) = w.call(&w.dev, Method::GET, "/deletions", None).await;
    assert_eq!(list["items"][0]["daysRemaining"], 10);
    // Members cannot close a request; rejecting needs a reason; closing happens once.
    let (s, _) = w
        .call(
            &w.dev,
            Method::POST,
            &format!("/deletions/{id}/complete"),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/deletions/{id}/reject"),
            Some(json!({ "note": " " })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["note"], "Say why the request is rejected.");
    let (s, done) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/deletions/{id}/complete"),
            Some(json!({ "purgeLog": "profile, orders" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(done["request"]["values"]["status"], "completed");
    assert_eq!(done["request"]["values"]["decidedBy"], "olga@acme.com");
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/deletions/{id}/reject"),
            Some(json!({ "note": "late" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    w.h.drop().await;
}

#[tokio::test]
async fn verification_requests_are_decided_once_by_someone_else() {
    let w = world().await;
    let id = w
        .seed("login-verifications", json!({ "email": "olga@acme.com", "method": "location", "outcome": "failed", "exceptionStatus": "pending", "exceptionReason": "Travelling" }))
        .await;
    let other = w
        .seed("login-verifications", json!({ "email": "sam@acme.com", "method": "location", "outcome": "failed", "exceptionStatus": "pending" }))
        .await;
    w.seed(
        "login-verifications",
        json!({ "email": "sam@acme.com", "method": "email-code", "outcome": "passed" }),
    )
    .await;
    let (_, own) = w.call(&w.dev, Method::GET, "/verifications", None).await;
    assert_eq!(own["items"], json!([]), "members see only their own");
    let (_, list) = w.call(&w.owner, Method::GET, "/verifications", None).await;
    assert_eq!(
        list["items"].as_array().unwrap().len(),
        2,
        "plain checks are not requests"
    );
    let (s, _) = w
        .call(
            &w.dev,
            Method::POST,
            &format!("/verifications/{other}/decide"),
            Some(json!({ "approve": true })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/verifications/{id}/decide"),
            Some(json!({ "approve": true })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(e["error"], "You cannot decide your own request.");
    let (s, r) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/verifications/{other}/decide"),
            Some(json!({ "approve": false, "note": "Use the VPN" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["request"]["values"]["exceptionStatus"], "rejected");
    assert_eq!(r["request"]["values"]["decisionNote"], "Use the VPN");
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/verifications/{other}/decide"),
            Some(json!({ "approve": true })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    w.h.drop().await;
}

#[tokio::test]
async fn staging_hosts_sync_and_expiry() {
    let w = world().await;
    let soon = add_days(&today(), 10);
    let d = w
        .seed(
            "domains",
            json!({ "domain": "example.com", "expiresOn": soon, "autoRenew": false }),
        )
        .await;
    w.seed(
        "ssl-certificates",
        json!({ "hostname": "app.example.com", "domain": d, "expiresOn": add_days(&today(), -1) }),
    )
    .await;
    for (name, value) in [
        ("app", "10.0.0.1"),
        ("app", "10.0.0.2"),
        ("staging.app", "10.9.9.9"),
        ("api", "10.0.0.3"),
    ] {
        w.seed("dns-records", json!({ "domain": d, "type": "a", "name": name, "value": value, "proxyTarget": if name == "api" { Value::from("http://127.0.0.1:4000") } else { Value::Null } })).await;
    }
    let (s, c) = w
        .call(
            &w.root,
            Method::GET,
            &format!("/dns/staging?domain={d}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["compare"]["differs"], 1);
    assert_eq!(c["compare"]["missingStaging"], 1);
    assert_eq!(c["compare"]["inSync"], false);
    let (s, r) = w
        .call(
            &w.root,
            Method::POST,
            "/dns/staging/sync",
            Some(json!({ "domain": d, "type": "A", "name": "app" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        (
            r["updated"].as_i64(),
            r["created"].as_i64(),
            r["removed"].as_i64()
        ),
        (Some(1), Some(1), Some(0))
    );
    w.call(
        &w.root,
        Method::POST,
        "/dns/staging/sync-all",
        Some(json!({ "domain": d })),
    )
    .await;
    let (_, c) = w
        .call(
            &w.root,
            Method::GET,
            &format!("/dns/staging?domain={d}"),
            None,
        )
        .await;
    assert_eq!(c["compare"]["inSync"], true, "{c}");
    let (_, routes) = w.call(&w.root, Method::GET, "/dns/routes", None).await;
    assert_eq!(routes["routes"][0]["domain"], "api.example.com");
    assert_eq!(routes["routes"][0]["port"], 4000);
    let (_, e) = w.call(&w.root, Method::GET, "/expiry", None).await;
    assert_eq!(e["domains"][0]["daysLeft"], 10);
    assert_eq!(e["domains"][0]["level"], "critical");
    assert_eq!(e["domains"][0]["renewWarning"], true);
    assert_eq!(e["certificates"][0]["level"], "expired");
    let (_, e) = w.call(&w.owner, Method::GET, "/expiry", None).await;
    assert_eq!(e["domains"][0]["daysLeft"], 10, "an owner's own domains");
    assert_eq!(
        e["certificates"],
        json!([]),
        "certificates are the platform team's"
    );
    w.h.drop().await;
}

fn rule(name: &str) -> Value {
    json!({ "name": name, "enabled": true, "mode": "enforce", "priority": 10, "surface": "all", "app": "*", "channel": "all",
        "audience": "all", "operations": "", "operationType": "all", "paths": "", "methods": [], "keyBy": "ip",
        "algorithm": "fixed-window", "limit": 2, "windowSeconds": 60, "burst": 0, "blockSeconds": 0, "exemptRoles": [],
        "exemptIps": "", "message": "", "notifyTeam": false })
}

#[tokio::test]
async fn rate_limit_rules_tester_simulator_and_systems() {
    let w = world().await;
    let mut bad = rule("ab");
    bad["burst"] = json!(5);
    let (s, e) = w
        .call(&w.root, Method::POST, "/rate-limits/rules", Some(bad))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["name"],
        "Give the rule a name of at least 3 characters."
    );
    assert_eq!(
        e["fields"]["burst"],
        "A burst only applies to the token bucket."
    );
    let (s, r) = w
        .call(
            &w.root,
            Method::POST,
            "/rate-limits/rules",
            Some(rule("Login")),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let id = r["rule"]["id"].as_str().unwrap().to_owned();
    let (_, t) = w
        .call(
            &w.root,
            Method::POST,
            "/rate-limits/test",
            Some(
                json!({ "channel": "rest", "surface": "website", "app": "shop", "ip": "10.0.0.1" }),
            ),
        )
        .await;
    assert_eq!(t["outcome"], "counted", "{t}");
    let (_, sim) = w
        .call(
            &w.root,
            Method::POST,
            "/rate-limits/simulate",
            Some(json!({ "ruleId": id, "offsets": [0, 1000, 2000, 61000] })),
        )
        .await;
    assert_eq!(sim["allowed"], 3, "{sim}");
    assert_eq!(sim["steps"][2]["allowed"], false);
    // Rate limiting switched off: everything passes.
    let (s, _) = w
        .call(
            &w.root,
            Method::PUT,
            "/settings/rate-limits",
            Some(json!({ "enabled": false, "defaultMessage": "Slow down", "headers": true, "logBlocks": true, "logDays": 30, "alertAfter": 10 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (_, t) = w
        .call(
            &w.root,
            Method::POST,
            "/rate-limits/test",
            Some(json!({ "ip": "10.0.0.1" })),
        )
        .await;
    assert_eq!(t["outcome"], "off");
    let b = w
        .seed("blocked-clients", json!({ "client": "10.0.0.1", "keyBy": "ip", "surface": "website", "app": "shop", "rule": id, "status": "blocked", "blockedAt": format(now_ms()) }))
        .await;
    let (_, sys) = w
        .call(&w.root, Method::GET, "/rate-limits/systems", None)
        .await;
    assert_eq!(sys["systems"][0]["blocked"], 1, "{sys}");
    let (s, l) = w
        .call(&w.root, Method::POST, &format!("/blocked/{b}/lift"), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{l}");
    assert_eq!(l["client"]["values"]["status"], "lifted");
    let (s, _) = w
        .call(&w.root, Method::POST, &format!("/blocked/{b}/lift"), None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    w.h.drop().await;
}

#[tokio::test]
async fn runtime_packages_backups_and_environments() {
    let (net, _) = crate::probe::tests::internet().await;
    let w = world_of(Tech {
        net,
        ..Tech::default()
    })
    .await;
    let now = now_ms();
    w.seed("runtime-errors", json!({ "message": "boom", "level": "error", "crash": true, "app": "shop", "page": "/cart", "occurredAt": format(now - 60_000) })).await;
    w.seed("runtime-errors", json!({ "message": "old", "level": "error", "app": "shop", "occurredAt": format(now - 3 * 86_400_000) })).await;
    let (_, rt) = w
        .call(&w.root, Method::GET, "/runtime?hours=24", None)
        .await;
    assert_eq!(rt["totals"]["errors"], 1, "{rt}");
    assert_eq!(rt["totals"]["crashes"], 1);
    let (_, rt) = w
        .call(&w.root, Method::GET, "/runtime?hours=99999", None)
        .await;
    assert_eq!(rt["hours"], 720);
    assert_eq!(rt["trend"]["bucket"], "day");

    w.seed(
        "package-updates",
        json!({ "package": "react", "project": "web", "range": "^18.2.0", "latest": "19.2.0" }),
    )
    .await;
    w.seed(
        "package-updates",
        json!({ "package": "@acme/ui", "project": "web", "range": "workspace:*" }),
    )
    .await;
    let (_, r) = w
        .call(&w.root, Method::POST, "/packages/refresh", None)
        .await;
    assert_eq!(r["changed"], 2, "{r}");
    let (_, rep) = w.call(&w.root, Method::GET, "/packages", None).await;
    assert_eq!(rep["counts"]["major"], 1);
    assert_eq!(rep["counts"]["internal"], 1);
    assert_eq!(rep["projects"][0]["outdated"], 1);
    let (_, c) = w
        .call(
            &w.root,
            Method::POST,
            "/packages/check",
            Some(json!({ "range": ">=5", "latest": "9.4.0" })),
        )
        .await;
    assert_eq!(c["updateType"], "up-to-date");

    for day in 1..=3 {
        w.seed("backups", json!({ "name": format!("nightly {day}"), "kind": "scheduled", "status": "completed", "startedAt": format!("2026-11-0{day}T03:00:00Z") })).await;
    }
    w.seed("backups", json!({ "name": "before migration", "kind": "manual", "status": "completed", "startedAt": "2026-10-01T03:00:00Z" })).await;
    w.call(&w.root, Method::PUT, "/settings/backups", Some(json!({ "enabled": true, "frequency": "daily", "timeOfDay": "03:00", "weekday": 0, "keepLast": 1, "utcOffset": "+05:30" }))).await;
    let (_, sum) = w.call(&w.root, Method::GET, "/backups/summary", None).await;
    assert_eq!(sum["toExpire"], 2, "{sum}");
    assert_eq!(sum["due"], true);
    let (_, p) = w.call(&w.root, Method::POST, "/backups/prune", None).await;
    assert_eq!(p["expired"], 2);

    w.seed("env-keys", json!({ "name": "DATABASE_URL", "environment": "staging", "service": "api", "required": true, "present": false })).await;
    w.seed("env-keys", json!({ "name": "SLACK_BOT_TOKEN", "environment": "staging", "service": "api", "required": true, "present": false })).await;
    let (_, env) = w.call(&w.root, Method::GET, "/environments", None).await;
    assert_eq!(
        env["missing"], 1,
        "a key of an outside service is never missing: {env}"
    );
    assert_eq!(env["rows"][0]["cells"]["staging"]["present"], false);
    let slack = env["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "SLACK_BOT_TOKEN")
        .unwrap();
    assert_eq!(slack["cells"]["staging"]["managed"], true);
    w.h.drop().await;
}

#[tokio::test]
async fn the_table_token_reads_as_its_owner() {
    let w = world().await;
    w.seed(
        "issues",
        json!({ "title": "Broken login", "type": "bug", "priority": "high", "status": "backlog" }),
    )
    .await;
    let (_, info) = w.call(&w.dev, Method::GET, "/table-token", None).await;
    assert_eq!(info["hasToken"], false);
    let (s, made) = w.call(&w.dev, Method::POST, "/table-token", None).await;
    assert_eq!(s, StatusCode::OK);
    let token = made["token"].as_str().unwrap().to_owned();
    let (_, info) = w.call(&w.dev, Method::GET, "/table-token", None).await;
    assert_eq!(info["hasToken"], true);
    assert!(info.get("token").is_none(), "the token is shown once");
    let url = |t: &str| format!("/api/tech/table/{ORG}/issues?token={t}&page=1&pageSize=25");
    let (s, page) = w.h.get(&url(&token)).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(page["total"], 1);
    let (s, _) = w.h.get(&url(&token).replace("/issues?", "/backups?")).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "a token opens no more than its owner"
    );
    let (s, _) = w.h.get(&url("tt_wrong")).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) =
        w.h.get(&format!("/api/tech/table/other/issues?token={token}"))
            .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // Rotating retires the old token; so does leaving the organization.
    let (_, again) = w.call(&w.dev, Method::POST, "/table-token", None).await;
    let (s, _) = w.h.get(&url(&token)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let fresh = again["token"].as_str().unwrap().to_owned();
    w.h.send(member_event(ORG, "dev@acme.com", "member", &[], 2))
        .await;
    let (s, _) = w.h.get(&url(&fresh)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    w.h.drop().await;
}

#[tokio::test]
async fn server_keys_are_for_platform_admins_and_every_reveal_is_logged() {
    use crate::secrets::{SecretsFile, parse};
    let path = std::env::temp_dir().join(format!("tech-secrets-{}.list", std::process::id()));
    std::fs::write(
        &path,
        "platform/hr.env:HR_SEAL_KEY=c2VhbGVkLWtleQ==\nrabbitmq.env:RABBITMQ_DEFAULT_PASS=rabbit-pass-1\n",
    )
    .unwrap();
    let tech = Tech {
        secrets: SecretsFile(Some(path.clone())),
        ..Tech::default()
    };
    let h = Harness::with_ext(DEFINITION, true, false, Some(Arc::new(tech))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "olga@acme.com", "owner", &["tech"], 1))
        .await;
    let owner = sso("olga@acme.com", false);
    let root = sso("root@dashapp.cloud", true);
    let list = format!("/api/o/{ORG}/tech/secrets");
    let hr_key = parse(&std::fs::read_to_string(&path).unwrap())[0]
        .id
        .clone();
    let reveal = format!("/api/o/{ORG}/tech/secrets/{hr_key}/reveal");

    // Organization owners never see the server's keys.
    let (s, _) = h.call(Method::GET, &list, None, Some(&owner)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = h.call(Method::POST, &reveal, None, Some(&owner)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Platform admins see the list without any value.
    let (s, l) = h.call(Method::GET, &list, None, Some(&root)).await;
    assert_eq!(s, StatusCode::OK, "{l}");
    assert_eq!(l["configured"], true);
    assert_eq!(l["secrets"].as_array().unwrap().len(), 2);
    assert_eq!(l["secrets"][0]["name"], "HR_SEAL_KEY");
    assert_eq!(l["secrets"][0]["service"], "HR portal");
    assert_eq!(l["secrets"][0]["fingerprint"].as_str().unwrap().len(), 12);
    assert!(l["secrets"][0]["note"].is_string());
    let text = l.to_string();
    assert!(
        !text.contains("c2VhbGVkLWtleQ") && !text.contains("rabbit-pass-1"),
        "{text}"
    );

    // A reveal answers the value and is logged.
    let (s, r) = h.call(Method::POST, &reveal, None, Some(&root)).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["value"], "c2VhbGVkLWtleQ==");
    let (s, _) = h
        .call(
            Method::POST,
            &format!("/api/o/{ORG}/tech/secrets/0000000000000000/reveal"),
            None,
            Some(&root),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, l) = h.call(Method::GET, &list, None, Some(&root)).await;
    assert_eq!(l["reveals"].as_array().unwrap().len(), 1, "{l}");
    assert_eq!(l["reveals"][0]["name"], "HR_SEAL_KEY");
    assert_eq!(l["reveals"][0]["by"], "root@dashapp.cloud");
    h.drop().await;
    let _ = std::fs::remove_file(&path);

    // Without a mounted file the page says so.
    let w = world().await;
    let (s, l) = w.h.call(Method::GET, &list, None, Some(&root)).await;
    assert_eq!(s, StatusCode::OK, "{l}");
    assert_eq!(l["configured"], false);
    w.h.drop().await;
}

#[tokio::test]
async fn platform_admins_set_the_razorpay_account_with_sealed_secrets() {
    use crate::payments::{AAD, Payments};
    use base64::Engine;
    use portal_engine::seal::{DEV_KEY, Sealer};
    let sealer = Sealer::from_base64(DEV_KEY, "PAYMENTS_KEY").unwrap();
    let tech = Tech {
        payments: Payments(Some(Arc::new(sealer.clone()))),
        ..Tech::default()
    };
    let h = Harness::with_ext(DEFINITION, true, false, Some(Arc::new(tech))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "olga@acme.com", "owner", &["tech"], 1))
        .await;
    let owner = sso("olga@acme.com", false);
    let root = sso("root@dashapp.cloud", true);
    let url = format!("/api/o/{ORG}/tech/payments");

    let (s, _) = h.call(Method::GET, &url, None, Some(&owner)).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "organization owners do not set how clients pay"
    );
    let (s, _) = h
        .call(
            Method::PUT,
            &url,
            Some(json!({ "keyId": "rzp_test_x" })),
            Some(&owner),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let (s, v) = h.call(Method::GET, &url, None, Some(&root)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["configured"], true);
    assert_eq!(v["keySecretSet"], false);
    assert_eq!(
        v["webhookUrl"],
        "https://client.dashapp.cloud/api/client/razorpay/webhook"
    );

    let (s, e) = h
        .call(
            Method::PUT,
            &url,
            Some(json!({ "keyId": "pk_live_nope" })),
            Some(&root),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(e["fields"]["keyId"].is_string());
    assert!(
        e["fields"]["keySecret"].is_string(),
        "both secrets are needed the first time"
    );
    assert!(e["fields"]["webhookSecret"].is_string());

    let body = json!({ "keyId": " rzp_live_AbC123 ", "keySecret": "top-secret-value", "webhookSecret": "hook-secret", "enabled": true });
    let (s, v) = h.call(Method::PUT, &url, Some(body), Some(&root)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["keyId"], "rzp_live_AbC123");
    assert_eq!(v["mode"], "live");
    assert_eq!(v["keySecretSet"], true);
    assert_eq!(v["webhookSecretSet"], true);
    assert!(
        !v.to_string().contains("top-secret-value"),
        "the page never gets a secret back"
    );

    // The record (and so its events and the audit log) holds only ciphertext, which opens with PAYMENTS_KEY.
    let rows = h
        .records
        .all(ORG, "payment-gateways", &Map::new())
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    let stored = Value::Object(rows[0].values.clone()).to_string();
    assert!(
        !stored.contains("top-secret-value") && !stored.contains("hook-secret"),
        "{stored}"
    );
    let sealed = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(rows[0].values["credentials"].as_str().unwrap())
        .unwrap();
    let open = sealer.open(&sealed, AAD).unwrap();
    assert_eq!(open["keySecret"], "top-secret-value");

    // Changing the key id keeps the secrets already set; switching off stops payments.
    let (s, v) = h
        .call(
            Method::PUT,
            &url,
            Some(json!({ "keyId": "rzp_test_Zz9", "enabled": false })),
            Some(&root),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["mode"], "test");
    assert_eq!(v["enabled"], false);
    assert_eq!(v["keySecretSet"], true);
    let rows = h
        .records
        .all(ORG, "payment-gateways", &Map::new())
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "one record, updated");
    h.drop().await;
}

#[tokio::test]
async fn payments_need_the_payments_key() {
    let h = Harness::with_ext(DEFINITION, true, false, Some(Arc::new(Tech::default()))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    let root = sso("root@dashapp.cloud", true);
    let url = format!("/api/o/{ORG}/tech/payments");
    let (s, v) = h.call(Method::GET, &url, None, Some(&root)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["configured"], false);
    let body = json!({ "keyId": "rzp_test_a", "keySecret": "s", "webhookSecret": "w" });
    let (s, _) = h.call(Method::PUT, &url, Some(body), Some(&root)).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    h.drop().await;
}

/// Servers, builds, limits, certificates and backups are dashapp's: an owner of an organization gets 403 from the
/// pages' own routes and from the records alike.
#[tokio::test]
async fn the_platforms_own_pages_are_closed_to_organizations() {
    let w = world().await;
    for (method, path) in [
        (Method::GET, "/dns/staging"),
        (Method::POST, "/dns/staging/sync"),
        (Method::POST, "/dns/staging/sync-all"),
        (Method::GET, "/dns/routes"),
        (Method::POST, "/rate-limits/rules"),
        (Method::PUT, "/rate-limits/rules/r1"),
        (Method::POST, "/rate-limits/test"),
        (Method::POST, "/rate-limits/simulate"),
        (Method::GET, "/rate-limits/systems"),
        (Method::GET, "/rate-limits/stats"),
        (Method::POST, "/rate-limits/rules/r1/switch"),
        (Method::DELETE, "/rate-limits/rules/r1"),
        (Method::POST, "/blocked/lift-all"),
        (Method::POST, "/blocked/b1/lift"),
        (Method::GET, "/backups/summary"),
        (Method::POST, "/backups/prune"),
        (Method::GET, "/runtime"),
        (Method::GET, "/packages"),
        (Method::POST, "/packages/refresh"),
        (Method::POST, "/packages/check"),
        (Method::POST, "/packages/import"),
        (Method::POST, "/certificates/check"),
        (Method::POST, "/environments/names"),
        (Method::POST, "/environments/server"),
        (Method::GET, "/server"),
        (Method::GET, "/database"),
        (Method::GET, "/environments"),
        (Method::GET, "/secrets"),
        (Method::GET, "/payments"),
    ] {
        let body = match path {
            "/dns/staging/sync" => Some(json!({ "domain": "d", "type": "A", "name": "app" })),
            "/dns/staging/sync-all" => Some(json!({ "domain": "d" })),
            "/rate-limits/rules/r1/switch" => Some(json!({ "enabled": true, "version": 1 })),
            "/packages/import" => Some(json!({ "project": "web", "text": "{}" })),
            "/certificates/check" => Some(json!({})),
            "/environments/names" => {
                Some(json!({ "service": "a", "environment": "staging", "names": ["A"] }))
            }
            "/environments/server" => Some(json!({ "environment": "staging" })),
            "/rate-limits/simulate" => Some(json!({ "ruleId": "r1", "offsets": [0] })),
            "/packages/check" => Some(json!({ "range": "1", "latest": "1" })),
            "/rate-limits/rules" => Some(rule("Login")),
            "/rate-limits/rules/r1" => {
                let mut r = rule("Login");
                r["version"] = json!(1);
                Some(r)
            }
            "/rate-limits/test" => Some(json!({ "ip": "10.0.0.1" })),
            _ => None,
        };
        let (s, r) = w.call(&w.owner, method.clone(), path, body).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method} {path}: {r}");
    }
    for module in [
        "runtime-errors",
        "package-updates",
        "env-keys",
        "ssl-certificates",
        "rate-limit-rules",
        "blocked-clients",
        "backups",
        "payment-gateways",
    ] {
        let (s, _) =
            w.h.call(
                Method::GET,
                &format!("/api/o/{ORG}/m/{module}"),
                None,
                Some(&w.owner),
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{module}");
    }
    // An organization's own technical records stay open.
    for module in ["issues", "incidents", "domains", "dns-records"] {
        let (s, _) =
            w.h.call(
                Method::GET,
                &format!("/api/o/{ORG}/m/{module}"),
                None,
                Some(&w.dev),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{module}");
    }
    w.h.drop().await;
}
