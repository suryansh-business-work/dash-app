//! Custom roles: every change leaves a line in their history, and nobody gives more to a role they hold.

use super::*;

impl World {
    /// Gives `email` these custom roles, as the owner.
    async fn holds(&self, email: &str, roles: &[&str]) {
        let body = json!({ "roles": roles, "reason": "New season" });
        let path = format!("/members/{email}/roles");
        let (s, v) = self.call(&self.owner, Method::PUT, &path, Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }

    async fn role(&self, name: &str, key: &str, permissions: Value) -> Value {
        let body = json!({ "values": { "name": name, "key": key, "status": "active" } });
        let (s, made) = self
            .call(&self.owner, Method::POST, "/roles", Some(body))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{made}");
        let path = format!("/roles/{}/permissions", made["id"].as_str().unwrap());
        let body = json!({ "permissions": permissions, "version": made["version"] });
        let (s, v) = self.call(&self.owner, Method::PUT, &path, Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    async fn about(&self, role: &Value) -> Value {
        let path = format!("/roles/{}/about", role["id"].as_str().unwrap());
        let (s, v) = self.call(&self.owner, Method::GET, &path, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    /// What the roles' history says, oldest first: the action and who did it.
    async fn role_lines(&self) -> Vec<(String, String)> {
        let all = self.h.records.all(ORG, "role-history", &Map::new()).await;
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        all.unwrap()
            .iter()
            .map(|r| (text(&r.values["action"]), text(&r.values["changedBy"])))
            .collect()
    }
}

#[tokio::test]
async fn every_change_of_a_role_is_kept() {
    let w = world().await;
    let role = w.role("Sales", "sales", json!({ "crm": "edit" })).await;
    let path = format!("/roles/{}", role["id"].as_str().unwrap());
    let edit = json!({ "values": { "name": "Sales team", "status": "archived" }, "version": role["version"],
        "reason": "The team is closed" });
    let (s, v) = w.call(&w.admin, Method::PUT, &path, Some(edit)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // Saving what is there already is no change.
    let same = json!({ "values": { "name": "Sales team" }, "version": v["version"] });
    let (_, v) = w.call(&w.admin, Method::PUT, &path, Some(same)).await;
    let back = json!({ "values": { "status": "active" }, "version": v["version"] });
    let (s, _) = w.call(&w.owner, Method::PUT, &path, Some(back)).await;
    assert_eq!(s, StatusCode::OK);
    w.holds("member@acme.com", &["sales"]).await;

    let about = w.about(&role).await;
    assert_eq!(about["holders"][0]["email"], "member@acme.com");
    assert_eq!(about["holders"].as_array().unwrap().len(), 1);
    let lines = about["history"].as_array().unwrap();
    let actions: Vec<&str> = lines
        .iter()
        .map(|l| l["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["activated", "archived", "permissions", "created"]);
    assert_eq!(lines[1]["reason"], "The team is closed");
    assert_eq!(lines[1]["by"], "admin@acme.com");
    assert_eq!(
        lines[1]["changes"][0],
        json!({ "field": "name", "before": "Sales", "after": "Sales team" })
    );
    assert_eq!(
        lines[2]["changes"],
        json!([{ "field": "portal:crm", "before": null, "after": "edit" }])
    );

    let gone = format!("{path}?reason=Not%20needed%20any%20more");
    let (s, _) = w.call(&w.owner, Method::DELETE, &gone, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let last = w.role_lines().await.pop().unwrap();
    assert_eq!(
        last,
        ("deleted".to_owned(), "owner@acme.com".to_owned()),
        "even a deleted role keeps its history"
    );

    // Members see none of it, and nobody writes it by hand.
    let (s, _) = w
        .call(&w.member, Method::GET, &format!("{path}/about"), None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let list = format!("/api/o/{ORG}/m/role-history");
    let (s, v) = w.h.call(Method::GET, &list, None, Some(&w.member)).await;
    assert_eq!((s, &v["total"]), (StatusCode::OK, &json!(0)));
    let forged = json!({ "values": { "role": "x", "roleKey": "x", "action": "deleted", "changedBy": "admin@acme.com" } });
    let (s, _) =
        w.h.call(Method::POST, &list, Some(forged), Some(&w.owner))
            .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn nobody_gives_more_to_a_role_they_hold() {
    let w = world().await;
    let role = w
        .role("Helpers", "helpers", json!({ "crm": "view", "hr": "edit" }))
        .await;
    w.holds("admin@acme.com", &["helpers"]).await;
    let path = format!("/roles/{}", role["id"].as_str().unwrap());
    let levels = format!("{path}/permissions");
    let before = w.role_lines().await.len();

    for more in [
        json!({ "crm": "manage", "hr": "edit" }),
        json!({ "finance": "view" }),
    ] {
        let body = json!({ "permissions": more, "version": role["version"] });
        let (s, e) = w.call(&w.admin, Method::PUT, &levels, Some(body)).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{e}");
        assert!(e["error"].as_str().unwrap().contains("You hold this role"));
    }
    assert_eq!(w.role_lines().await.len(), before, "nothing happened");

    // Less is fine, and so is what they do not hold; an owner opens everything already.
    let less = json!({ "permissions": { "crm": "view" }, "version": role["version"] });
    let (s, v) = w.call(&w.admin, Method::PUT, &levels, Some(less)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let version = v["version"].clone();
    let off = json!({ "values": { "status": "archived" }, "version": version });
    let (s, v) = w.call(&w.owner, Method::PUT, &path, Some(off)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let on = json!({ "values": { "status": "active" }, "version": v["version"] });
    let (s, _) = w.call(&w.admin, Method::PUT, &path, Some(on.clone())).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "opening it again gives them more");
    let (s, _) = w.call(&w.owner, Method::PUT, &path, Some(on)).await;
    assert_eq!(s, StatusCode::OK);

    // Deleting the role and making it again with more is the same trick.
    let rich = w.role("Rich", "rich", json!({ "finance": "manage" })).await;
    let (s, _) = w.call(&w.admin, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let again = json!({ "values": { "name": "Helpers", "key": "helpers" }, "copy": rich["id"] });
    let (s, e) = w.call(&w.admin, Method::POST, "/roles", Some(again)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{e}");
    // A copy under another key is a role like any other.
    let copy = json!({ "values": { "name": "Rich too", "key": "rich-too" }, "copy": rich["id"], "reason": "Second team" });
    let (s, made) = w.call(&w.admin, Method::POST, "/roles", Some(copy)).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    assert_eq!(made["values"]["permissionCount"], 1);
    assert_eq!(made["values"]["permissions"], "{\"finance\":\"manage\"}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_system_role_stays_as_it_is_and_reasons_have_to_say_something() {
    let w = world().await;
    let system = json!({ "name": "Owner", "key": "owner", "system": true, "status": "active" });
    let (id, version) = w.seed("roles", "owner@acme.com", system).await;
    let path = format!("/roles/{id}");
    let body = json!({ "values": { "status": "archived" }, "version": version });
    let (_, v) = w.call(&w.owner, Method::PUT, &path, Some(body)).await;
    assert_eq!(v["values"]["status"], "active");
    let short =
        json!({ "values": { "description": "x" }, "version": v["version"], "reason": "ok" });
    let (s, e) = w.call(&w.owner, Method::PUT, &path, Some(short)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    let none = json!({ "values": { "description": "x" } });
    let (s, _) = w.call(&w.owner, Method::PUT, &path, Some(none)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "the version is needed");
    w.h.drop().await;
}

#[tokio::test]
async fn the_role_tools_follow_the_role_of_their_caller() {
    let w = world().await;
    let role = w.role("Helpers", "helpers", json!({ "crm": "view" })).await;
    w.holds("admin@acme.com", &["helpers"]).await;
    w.opens_mcp().await;
    let more = json!({ "org": ORG, "id": role["id"], "permissions": { "crm": "manage" }, "reason": "More for me" });

    let mut admin = w.h.mcp_as(ORG, "admin@acme.com", true).await;
    let e = admin.call("set_role_permissions", more.clone()).await;
    assert!(e.unwrap_err().contains("You hold this role"));

    let mut member = w.h.mcp_as(ORG, "member@acme.com", true).await;
    for (tool, args) in [
        ("set_role_permissions", more.clone()),
        (
            "save_role",
            json!({ "org": ORG, "values": { "name": "Mine", "key": "mine" }, "reason": "For me" }),
        ),
        ("get_role_history", json!({ "org": ORG, "id": role["id"] })),
        (
            "set_member_roles",
            json!({ "org": ORG, "email": "member@acme.com", "roles": ["helpers"], "reason": "For me" }),
        ),
    ] {
        assert!(member.call(tool, args).await.is_err(), "{tool}");
    }

    let mut owner = w.h.mcp_as(ORG, "owner@acme.com", true).await;
    owner.call("set_role_permissions", more).await.unwrap();
    let log = owner
        .call("get_role_history", json!({ "org": ORG, "id": role["id"] }))
        .await
        .unwrap();
    assert_eq!(log["history"][0]["reason"], "More for me");
    assert_eq!(log["history"][0]["by"], "owner@acme.com");
    assert_eq!(log["holders"][0]["email"], "admin@acme.com");
    w.h.drop().await;
}

#[tokio::test]
async fn whoever_a_role_lets_only_look_is_told_to_every_portal() {
    const TOLD: &str = "admin.role-readers.snapshot";
    let w = world_with(true).await;
    let role = w
        .role("Looks", "looks", json!({ "crm": "view", "hr": "edit" }))
        .await;
    w.holds("member@acme.com", &["looks"]).await;
    let changed = |kind: &str, fields: Value| {
        Envelope::new(
            kind,
            "admin",
            ORG,
            "owner@acme.com",
            0,
            json!({ "changed": fields }),
        )
    };
    w.h.send(changed("admin.member-profiles.updated", json!(["roles"])))
        .await;
    let told = w.h.told(TOLD).await;
    assert_eq!(
        told.last().unwrap()["readers"],
        json!({ "crm": ["member@acme.com"] })
    );

    w.h.send(changed("admin.member-profiles.updated", json!(["bio"])))
        .await;
    assert_eq!(w.h.told(TOLD).await.len(), told.len());

    let path = format!("/roles/{}/permissions", role["id"].as_str().unwrap());
    let body =
        json!({ "permissions": { "crm": "edit", "hr": "manage" }, "version": role["version"] });
    let (s, v) = w.call(&w.owner, Method::PUT, &path, Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    w.h.send(changed("admin.roles.updated", json!(["permissions"])))
        .await;
    let told = w.h.told(TOLD).await;
    let last = told.last().unwrap();
    assert_eq!(last["readers"], json!({}));
    assert_eq!(last["managers"], json!({ "hr": ["member@acme.com"] }));

    let before = w.h.told(TOLD).await.len();
    crate::role_readers::tell_all(&w.h.records).await.unwrap();
    assert_eq!(w.h.told(TOLD).await.len(), before + 1);
    w.h.drop().await;
}
