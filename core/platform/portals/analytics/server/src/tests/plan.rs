//! Tracking rules, the history of the settings with its way back, its file, and grants for a while.

use super::*;

const SETTINGS: &str = "/analytics/settings";
const RULES: &str = "/analytics/rules";
const GRANTS: &str = "/analytics/grants";

fn days(n: i64) -> String {
    iso(store::now() + n * 24 * 60 * MINUTE)
}

impl World {
    pub(super) async fn ok(&self, method: Method, path: &str, body: Value) -> Value {
        let (s, v) = self.call(&self.owner, method, path, Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{path}: {v}");
        v
    }

    async fn rule(&self, rule: Value) -> Value {
        self.ok(Method::POST, RULES, rule).await
    }

    pub(super) async fn source_key(&self) -> String {
        let of = json!({ "name": "App", "kind": "web-app", "status": "active" });
        let source = self.seed("sources", of).await;
        self.key_for(&source).await
    }

    /// How many of one event per platform are taken.
    async fn taken(&self, key: &str, id: &str, platform: &str, version: &str) -> i64 {
        let batch = json!({ "deviceId": "dev-1", "userId": "u-1", "events": [{
            "eventName": "screen_view", "clientEventId": id, "sessionId": "s1", "occurredAt": ago(1),
            "platform": platform, "appVersion": version, "screenName": "Home",
        }] });
        let (_, v) = self.ingest(Some(key), None, batch).await;
        v["accepted"].as_i64().unwrap_or(-1)
    }
}

#[tokio::test]
async fn rules_decide_what_is_taken_and_say_why() {
    let w = world().await;
    let key = w.source_key().await;
    let made = w
        .rule(json!({ "scope": "platform", "match": "ios", "action": "leave-out", "enabled": true, "reason": "Broken release" }))
        .await;
    assert_eq!(made["state"], "active");
    assert_eq!(made["updatedBy"], "olga@acme.com");
    assert_eq!(w.taken(&key, "a", "ios", "2.0").await, 0);
    assert_eq!(w.taken(&key, "b", "android", "2.0").await, 1);
    // A version that is fine again is let through; the platform's rule stays for the others.
    w.rule(json!({ "scope": "version", "match": ">=2.1", "platform": "ios", "action": "track", "enabled": true, "reason": "Fixed in 2.1" }))
        .await;
    assert_eq!(w.taken(&key, "c", "ios", "2.1.3").await, 1);
    assert_eq!(w.taken(&key, "d", "ios", "2.0.9").await, 0);
    let (_, why) = w
        .get("/analytics/rules/effective?platform=ios&version=2.0.9")
        .await;
    assert_eq!(
        why,
        json!({ "tracked": false, "percent": 100, "because": ["Platform ios: left out"] })
    );

    // Switching it off, deleting it.
    let id = made["id"].as_str().unwrap();
    let one = format!("{RULES}/{id}");
    let mut off = made.clone();
    off.as_object_mut().unwrap().remove("state");
    off["enabled"] = json!(false);
    assert_eq!(w.ok(Method::PUT, &one, off.clone()).await["state"], "off");
    assert_eq!(w.taken(&key, "e", "ios", "2.0").await, 1);
    let (s, left) = w.call(&w.owner, Method::DELETE, &one, None).await;
    assert_eq!(
        (s, left["rules"].as_array().unwrap().len()),
        (StatusCode::OK, 1)
    );
    let (s, _) = w.call(&w.owner, Method::DELETE, &one, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w.call(&w.owner, Method::PUT, &one, Some(off)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, bad) = w
        .call(&w.owner, Method::POST, RULES, Some(json!({ "scope": "person", "match": "u-1", "action": "track", "enabled": true, "reason": "Debug" })))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        bad["fields"]["endsAt"]
            .as_str()
            .unwrap()
            .contains("30 days")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn every_change_is_kept_and_can_be_put_back() {
    let w = world_with(true).await;
    let (_, none) = w.get("/analytics/settings/versions").await;
    assert_eq!(none, json!({ "current": 0, "versions": [] }));
    let (_, start) = w.get(SETTINGS).await;
    let mut half = start.clone();
    half["samplePercent"] = json!(50);
    w.ok(Method::PUT, SETTINGS, half.clone()).await;
    // Saving the same again is no change.
    w.ok(Method::PUT, SETTINGS, half).await;
    w.rule(json!({ "scope": "event", "match": "scroll", "action": "leave-out", "enabled": true, "reason": "Too many" }))
        .await;
    let (_, h) = w.get("/analytics/settings/versions").await;
    let all = h["versions"].as_array().unwrap();
    assert_eq!((h["current"].as_i64(), all.len()), (Some(3), 3));
    assert_eq!(
        all[0]["changes"],
        json!(["New rule. Event scroll: left out"])
    );
    assert_eq!(all[0]["rules"], json!(["Event scroll: left out"]));
    assert_eq!(
        all[1]["changes"],
        json!(["Visitors tracked (%): 100 to 50"])
    );
    assert_eq!(
        (all[1]["by"].as_str(), all[2]["action"].as_str()),
        (Some("olga@acme.com"), Some("started"))
    );

    // Saving settings keeps the rules beside them.
    let (_, rules) = w.get(RULES).await;
    assert_eq!(rules["rules"].as_array().unwrap().len(), 1);

    let back = "/analytics/settings/versions/1/restore";
    let (s, _) = w.call(&w.owner, Method::POST, back, Some(json!({}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let v = w
        .ok(Method::POST, back, json!({ "reason": "Back to the start" }))
        .await;
    assert_eq!(v["version"], 4);
    assert_eq!(w.get(SETTINGS).await.1, start);
    assert_eq!(w.get(RULES).await.1["rules"], json!([]));
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            "/analytics/settings/versions/99/restore",
            Some(json!({ "reason": "Nothing there" })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let told = w.told("analytics.tracking-settings.updated").await;
    assert_eq!(told.len(), 3);
    assert_eq!(told[2]["values"]["action"], "restored 1");
    w.h.drop().await;
}

#[tokio::test]
async fn a_plan_travels_as_a_file_and_can_be_reset() {
    let w = world().await;
    w.rule(json!({ "scope": "person", "match": "u-7", "action": "leave-out", "enabled": true, "reason": "Our own tester" }))
        .await;
    w.rule(json!({ "scope": "page", "match": "/admin", "action": "leave-out", "enabled": true, "reason": "Staff only" }))
        .await;
    let (_, mut file) = w.get("/analytics/settings/export").await;
    assert_eq!(
        (
            file["rules"].as_array().unwrap().len(),
            file["peopleLeftOut"].as_i64()
        ),
        (1, Some(1))
    );
    assert_eq!(file["rules"][0]["updatedBy"], "");
    let import = "/analytics/settings/import";
    let same = w
        .ok(
            Method::POST,
            import,
            json!({ "file": file, "preview": true }),
        )
        .await;
    assert_eq!(same, json!({ "changes": [], "deletesOlder": false }));
    file["settings"]["retentionDays"] = json!(60);
    file["rules"] = json!([]);
    let seen = w
        .ok(
            Method::POST,
            import,
            json!({ "file": file, "preview": true }),
        )
        .await;
    assert_eq!(
        seen,
        json!({ "changes": ["Days events are kept: not set to 60", "Rule deleted. Page /admin: left out"], "deletesOlder": true })
    );
    assert_eq!(
        w.get(SETTINGS).await.1["retentionDays"],
        Value::Null,
        "only looked"
    );
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            import,
            Some(json!({ "file": file })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "asks why");
    w.ok(
        Method::POST,
        import,
        json!({ "file": file, "reason": "Same as our other company" }),
    )
    .await;
    let (_, rules) = w.get(RULES).await;
    assert_eq!(rules["rules"][0]["match"], "u-7", "people stay");
    let (s, bad) = w
        .call(
            &w.owner,
            Method::POST,
            import,
            Some(json!({ "file": { "a": 1 }, "reason": "Wrong one" })),
        )
        .await;
    assert_eq!(
        (s, bad["fields"]["file"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("This is not a file of tracking settings.")
        )
    );

    w.ok(
        Method::POST,
        "/analytics/settings/reset",
        json!({ "reason": "Start over" }),
    )
    .await;
    assert_eq!(w.get(RULES).await.1["rules"], json!([]));
    assert_eq!(w.get(SETTINGS).await.1["retentionDays"], Value::Null);
    w.h.drop().await;
}

#[tokio::test]
async fn a_member_gets_access_for_a_while() {
    let w = world_with(true).await;
    let key = w.source_key().await;
    let (s, _) = w.ingest(Some(&key), None, visit()).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let (_, mine) = w
        .call(&w.member, Method::GET, "/analytics/my-rights", None)
        .await;
    assert_eq!(mine, json!({ "rights": ["people"], "manages": false }));
    let (_, all) = w.get("/analytics/my-rights").await;
    assert_eq!(
        all["rights"],
        json!(["people", "export", "settings", "delete"])
    );

    // Closed: reports stay, without anybody's name in them.
    let (_, mut now) = w.get(SETTINGS).await;
    now["membersSeePeople"] = json!(false);
    w.ok(Method::PUT, SETTINGS, now).await;
    let one = "/analytics/event-list?days=7";
    for path in [
        "/analytics/users?days=7",
        "/analytics/users/u-1",
        "/analytics/sessions?days=7",
        "/analytics/sessions/s1",
        one,
    ] {
        let (s, v) = w.call(&w.member, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
        assert!(
            v["error"]
                .as_str()
                .unwrap()
                .contains("An owner or admin can give it to you"),
            "{v}"
        );
    }
    for (path, at) in [
        ("/analytics/events?days=7&name=sign_up", "/recent"),
        (
            "/analytics/elements?days=7&element=cta&screen=Home",
            "/detail/people",
        ),
        ("/analytics/time-spent?days=7", "/timeSpent/users"),
        ("/analytics/live", "/feed"),
    ] {
        let (_, named) = w.get(path).await;
        assert!(
            !named.pointer(at).unwrap().as_array().unwrap().is_empty(),
            "{path}: {named}"
        );
        let (s, v) = w.call(&w.member, Method::GET, path, None).await;
        assert_eq!(
            (s, v.pointer(at)),
            (StatusCode::OK, Some(&json!([]))),
            "{path}"
        );
    }

    // A grant opens it, for what it says and until it ends.
    let (s, _) = w.call(&w.member, Method::GET, GRANTS, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, bad) = w
        .call(
            &w.owner,
            Method::POST,
            GRANTS,
            Some(json!({ "email": "olga@acme.com" })),
        )
        .await;
    assert_eq!(
        (s, bad["fields"].as_object().unwrap().len()),
        (StatusCode::UNPROCESSABLE_ENTITY, 4)
    );
    let given = w
        .ok(Method::POST, GRANTS, json!({ "email": "max@acme.com", "rights": ["people", "settings"], "reason": "Looks into sign-ups", "endsAt": days(7) }))
        .await;
    let (s, _) = w.call(&w.member, Method::GET, one, None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = w.call(&w.member, Method::GET, RULES, None).await;
    assert_eq!(s, StatusCode::OK);
    for (method, path) in [
        (Method::GET, "/analytics/export/events?days=7"),
        (Method::GET, "/analytics/person-data?person=u-1"),
    ] {
        assert_eq!(
            w.call(&w.member, method, path, None).await.0,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    let (_, listed) = w.get(GRANTS).await;
    assert_eq!(
        (listed["grants"][0]["holds"].as_bool(), &listed["members"]),
        (Some(true), &json!(["max@acme.com"]))
    );

    let end = format!("{GRANTS}/{}/end", given["id"].as_str().unwrap());
    w.ok(Method::POST, &end, json!({})).await;
    let (s, _) = w.call(&w.owner, Method::POST, &end, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w.call(&w.member, Method::GET, one, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, listed) = w.get(GRANTS).await;
    assert_eq!(listed["grants"][0]["endedBy"], "olga@acme.com");
    assert_eq!(w.told("analytics.data-grants.given").await.len(), 1);
    assert_eq!(w.told("analytics.data-grants.ended").await.len(), 1);

    // One whose time is over holds nothing.
    let of = json!({ "email": "max@acme.com", "rights": ["people"], "reason": "Once more", "endsAt": days(1) });
    let id = w.ok(Method::POST, GRANTS, of).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    store::coll(&w.h.records.db, crate::access::GRANTS)
        .update_one(
            doc! { "_id": &id },
            doc! { "$set": { "endsAt": DateTime::from_millis(store::now() - 1) } },
        )
        .await
        .unwrap();
    assert_eq!(
        w.call(&w.member, Method::GET, one, None).await.0,
        StatusCode::FORBIDDEN
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_person_is_opened_for_a_reason() {
    let w = world_with(true).await;
    let key = w.source_key().await;
    w.ingest(Some(&key), None, visit()).await;
    let (_, mut now) = w.get(SETTINGS).await;
    now["reasonToOpenPeople"] = json!(true);
    w.ok(Method::PUT, SETTINGS, now).await;
    for path in [
        "/analytics/users/u-1",
        "/analytics/event-list?days=7&person=u-1",
    ] {
        let (s, v) = w.get(path).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{path}");
        assert!(v["fields"]["reason"].is_string());
        let why = if path.contains('?') { "&" } else { "?" };
        let (s, _) = w.get(&format!("{path}{why}reason=Ticket%20118")).await;
        assert_eq!(s, StatusCode::OK, "{path}");
    }
    let told = w.told("analytics.person-data.opened").await;
    assert_eq!(
        told[0]["values"],
        json!({ "person": "u-1", "reason": "Ticket 118" })
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_assistant_keeps_the_rules_too() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let mut call = async |tool: &str, args: Value| {
        let mut args = args;
        args["org"] = json!(ORG);
        mcp.call(tool, args).await
    };
    let why = "The owner asked for it";
    let rule = call("save_tracking_rule", json!({ "reason": why, "scope": "screen", "about": "Checkout*", "action": "sample", "percent": 30 }))
        .await
        .unwrap();
    assert_eq!(
        (rule["state"].as_str(), rule["reason"].as_str()),
        (Some("active"), Some(why))
    );
    for bad in [
        json!({ "reason": why, "scope": "planet", "action": "sample" }),
        json!({ "reason": why, "scope": "everyone", "action": "drop" }),
    ] {
        assert!(call("save_tracking_rule", bad).await.is_err());
    }
    let seen = call("explain_tracking", json!({ "screen": "Checkout / Pay" }))
        .await
        .unwrap();
    assert_eq!(seen["percent"], 30);
    assert_eq!(
        call("list_tracking_rules", json!({})).await.unwrap()["rules"][0]["match"],
        "Checkout*"
    );
    let file = call("export_tracking_settings", json!({})).await.unwrap();
    let id = &rule["id"];
    assert!(
        call("delete_tracking_rule", json!({ "reason": why, "id": id }))
            .await
            .is_err(),
        "asks first"
    );
    call(
        "delete_tracking_rule",
        json!({ "reason": why, "confirm": true, "id": id }),
    )
    .await
    .unwrap();
    call(
        "restore_tracking_version",
        json!({ "reason": why, "confirm": true, "version": 2 }),
    )
    .await
    .unwrap();
    call(
        "reset_tracking_settings",
        json!({ "reason": why, "confirm": true }),
    )
    .await
    .unwrap();
    let took = call(
        "import_tracking_settings",
        json!({ "reason": why, "confirm": true, "file": file }),
    )
    .await
    .unwrap();
    assert_eq!(took["version"], 6);
    let versions = call("list_tracking_versions", json!({})).await.unwrap();
    assert_eq!(versions["versions"][0]["action"], "imported");
    let given = call("give_data_access", json!({ "reason": why, "confirm": true, "email": "max@acme.com", "rights": ["export"], "ends_at": days(3) }))
        .await
        .unwrap();
    assert_eq!(
        call("list_data_access", json!({})).await.unwrap()["grants"][0]["id"],
        given["id"]
    );
    call(
        "end_data_access",
        json!({ "reason": why, "id": given["id"] }),
    )
    .await
    .unwrap();
    w.h.drop().await;
}

#[tokio::test]
async fn the_time_tracker_s_days_make_a_dashboard() {
    let w = world().await;
    let tell = async |kind: &str, id: &str, at: i64, values: Value| {
        let mut ev = Envelope::new(
            &format!("tracker.{kind}"),
            "tracker",
            ORG,
            "asha@acme.com",
            0,
            json!({ "id": id, "title": "x", "values": values }),
        );
        ev.occurred_at = ago(at);
        w.h.send(ev).await;
    };
    let board = "/analytics/board/tracker?days=7";
    let (_, none) = w.get(board).await;
    assert!(
        none["board"]["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["value"].is_null()),
        "not known is not zero: {none}"
    );
    let today = &iso(store::now())[..10];
    let day = |worked: i64| json!({ "employee": "Asha@acme.com", "day": today, "workedMinutes": worked, "activeMinutes": worked, "offComputerMinutes": 0, "idleMinutes": 30, "targetMinutes": 480 });
    tell("daily-totals.created", "d1", 30, day(60)).await;
    tell("daily-totals.updated", "d1", 10, day(240)).await;
    // An older telling that arrives late changes nothing.
    tell("daily-totals.updated", "d1", 20, day(120)).await;
    let claim = |status: &str| json!({ "employee": "asha@acme.com", "day": today, "minutes": 90, "reason": "client-visit", "status": status });
    tell("claims.created", "c1", 9, claim("pending")).await;
    tell("claims.created", "c2", 9, claim("approved")).await;
    tell("claims.created", "c3", 9, claim("pending")).await;
    tell("claims.deleted", "c3", 8, json!({})).await;
    let (_, v) = w.get(board).await;
    let tile = |key: &str| {
        let all = v["board"]["tiles"].as_array().unwrap();
        all.iter().find(|t| t["key"] == key).unwrap()["value"].clone()
    };
    assert_eq!(
        (
            tile("tracker-hours"),
            tile("tracker-target"),
            tile("tracker-claims-waiting")
        ),
        (json!(4.0), json!(50.0), json!(1.5))
    );
    assert_eq!(
        v["board"]["breakdowns"][0]["slices"][0]["label"],
        "Client visit"
    );
    assert_eq!(v["board"]["table"]["rows"][0][0], "asha@acme.com");
    let (s, _) = w.call(&w.member, Method::GET, board, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let file = "/analytics/export/tracker?days=7";
    let (s, _) = w.call(&w.member, Method::GET, file, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn estimates_wait_for_enough_people() {
    let w = world().await;
    let key = w.source_key().await;
    let come = async |from: usize, to: usize| {
        for i in from..to {
            let events: Vec<Value> = [2, 3]
                .iter()
                .map(|d| json!({ "eventName": "sign_up", "clientEventId": format!("{i}-{d}"), "sessionId": format!("s{i}-{d}"),
                    "occurredAt": ago(d * 24 * 60), "platform": "web", "userId": format!("u-{i}") }))
                .collect();
            let (s, _) = w
                .ingest(
                    Some(&key),
                    None,
                    json!({ "deviceId": format!("d-{i}"), "events": events }),
                )
                .await;
            assert_eq!(s, StatusCode::ACCEPTED);
        }
    };
    come(0, 3).await;
    let (_, few) = w.get("/analytics/predictions").await;
    assert_eq!(
        (
            few["enough"].as_bool(),
            few["people"].as_i64(),
            few.get("mayLeave")
        ),
        (Some(false), Some(3), None)
    );
    come(3, 20).await;
    let (_, v) = w.get("/analytics/predictions").await;
    assert_eq!(
        (
            v["enough"].as_bool(),
            v["leaving"].as_i64(),
            v["reaching"].as_i64()
        ),
        (Some(true), Some(0), Some(20)),
        "{v}"
    );
    assert_eq!(v["lookBack"], Value::Null, "nobody was here two weeks ago");
    assert_eq!(
        v["mayReach"][0]["reasons"][1],
        "Reached a goal 2 times in four weeks"
    );
    w.h.drop().await;
}
