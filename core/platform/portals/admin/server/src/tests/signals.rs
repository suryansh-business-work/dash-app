//! What others tell Admin: a person's new email, the days people were here, and requests of other portals. And the
//! people of partner companies and the theme colours, which the generic pages do not write.

use super::*;
use mongodb::bson::doc;

impl World {
    /// Something the super-admin says.
    async fn says(&self, kind: &str, data: Value) {
        self.h
            .send(Envelope::new(
                kind,
                "superadmin",
                "",
                "root@dashapp.cloud",
                0,
                data,
            ))
            .await;
    }

    async fn new_email(&self, from: &str, to: &str, role: &str) {
        self.h
            .send(member_event(ORG, to, role, &["admin"], 1))
            .await;
        let moved = json!({ "org": ORG, "from": from, "to": to });
        for _ in 0..2 {
            let data = moved.clone();
            self.says("superadmin.member.email-changed", data).await;
        }
        let gone = json!({ "org": ORG, "email": from });
        self.says("superadmin.member.removed", gone).await;
    }

    async fn portal_says(&self, portal: &str, org: &str, what: &str, data: Value) {
        let kind = format!("{portal}.approval-requests.{what}");
        self.h
            .send(Envelope::new(&kind, portal, org, "ravi@acme.com", 0, data))
            .await;
    }

    async fn rows(&self, org: &str, module: &str) -> Vec<portal_engine::records::RecordView> {
        self.h.records.all(org, module, &Map::new()).await.unwrap()
    }

    async fn ok(&self, who: &str, path: &str) -> Value {
        let (s, v) = self.call(who, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }
}

#[tokio::test]
async fn a_new_email_keeps_who_they_are_and_dodges_nothing() {
    let w = world().await;
    let details = json!({ "values": { "name": "Anil", "phone": "+91 90000 11111", "city": "Pune" }, "reason": "First day" });
    let own = "/members/admin@acme.com/profile";
    let (s, v) = w.call(&w.admin, Method::PUT, own, Some(details)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let ask = json!({ "values": { "title": "New desk", "type": "purchase" } });
    let (_, mine) = w
        .call(&w.admin, Method::POST, "/approvals", Some(ask))
        .await;
    let suspend =
        json!({ "action": "suspend", "email": "admin@acme.com", "reason": "Left the team" });
    let (s, v) = w
        .call(&w.owner, Method::POST, "/member-changes", Some(suspend))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let seen = json!({ "org": ORG, "email": "admin@acme.com", "day": crate::routes::today() });
    w.says("superadmin.member.seen", seen).await;

    w.new_email("admin@acme.com", "anil@acme.com", "admin")
        .await;
    let anil = sso("anil@acme.com", false);
    let now = w.ok(&w.owner, "/members/anil@acme.com").await;
    assert_eq!(
        (&now["name"], &now["phone"]),
        (&json!("Anil"), &json!("+91 90000 11111"))
    );
    assert_eq!(now["status"], "active");
    assert_eq!(
        now["waiting"]["action"], "suspend",
        "the suspension follows them"
    );
    let year = w.ok(&anil, "/members/anil@acme.com/activity").await;
    assert_eq!(year["days"], json!([crate::routes::today()]));

    let before = w.ok(&w.owner, "/members/admin@acme.com").await;
    assert_eq!(before["status"], "left");
    assert!(before["phone"].is_null() && before["profile"]["values"]["city"].is_null());
    assert!(before["waiting"].is_null());
    let log = w.ok(&w.owner, "/members/anil@acme.com/history").await;
    let moves: Vec<&Value> = log["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l["changes"][0]["field"] == "email")
        .collect();
    assert_eq!(moves.len(), 1, "told twice, written once: {log}");

    // Their own request stays their own.
    let path = format!("/approvals/{}/decide", mine["id"].as_str().unwrap());
    let yes = json!({ "decision": "approve" , "version": mine["version"].as_i64().unwrap() + 1 });
    let (s, e) = w.call(&anil, Method::POST, &path, Some(yes)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{e}");

    // The suspension is done when the new membership ends.
    let gone = json!({ "org": ORG, "email": "anil@acme.com" });
    w.says("superadmin.member.removed", gone).await;
    let now = w.ok(&w.owner, "/members/anil@acme.com").await;
    assert_eq!(now["status"], "suspended");
    w.h.drop().await;
}

#[tokio::test]
async fn odd_news_about_an_email_changes_nothing() {
    let w = world().await;
    for data in [
        json!({}),
        json!({ "org": ORG, "from": "member@acme.com", "to": "member@acme.com" }),
        json!({ "org": ORG, "from": "member@acme.com", "to": "nonsense" }),
        json!({ "org": "globex", "from": "member@acme.com", "to": "new@acme.com" }),
    ] {
        w.says("superadmin.member.email-changed", data).await;
    }
    let member = w.ok(&w.owner, "/members/member@acme.com").await;
    assert_eq!(member["status"], "active");
    let (s, _) = w
        .call(&w.owner, Method::GET, "/members/new@acme.com", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_dashboard_counts_who_joined_left_and_was_here() {
    let w = world().await;
    let today = crate::routes::today();
    let (y, m, d) = portal_engine::values::parse_date(&today).unwrap();
    let end = portal_engine::values::days_from_civil(y, m, d);
    let ago = |days: i64| portal_engine::values::civil_from_days(end - days);
    for (email, back) in [
        ("member@acme.com", 0),
        ("member@acme.com", 0),
        ("member@acme.com", 1),
        ("owner@acme.com", 1),
        ("owner@acme.com", 9),
        ("member@acme.com", 300),
    ] {
        let data = json!({ "org": ORG, "email": email, "day": ago(back) });
        w.says("superadmin.member.seen", data).await;
    }
    for data in [
        json!({ "org": "globex", "email": "member@acme.com", "day": today }),
        json!({ "org": ORG, "email": "", "day": today }),
        json!({ "org": ORG, "email": "x@acme.com", "day": "yesterday" }),
    ] {
        w.says("superadmin.member.seen", data).await;
    }
    let path = "/members/member@acme.com/profile";
    let body = json!({ "values": { "joinedOn": ago(2), "city": "Pune" }, "reason": "First day" });
    let (s, v) = w.call(&w.owner, Method::PUT, path, Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let gone = json!({ "org": ORG, "email": "admin@acme.com" });
    w.says("superadmin.member.removed", gone).await;
    let body = json!({ "values": { "targetMembers": 5, "targetActive": 80 } });
    let (s, v) = w
        .call(&w.owner, Method::PUT, "/settings/app", Some(body))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");

    let (s, _) = w.call(&w.member, Method::GET, "/member-stats", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let v = w.ok(&w.owner, "/member-stats?days=1").await;
    assert_eq!(v["days"].as_array().unwrap().len(), 7, "seven at least");
    for (key, want) in [
        ("members", 2),
        ("undated", 1),
        ("joined", 1),
        ("left", 1),
        ("active", 2),
        ("activeToday", 1),
    ] {
        assert_eq!(v[key], want, "{key}: {v}");
    }
    assert_eq!(
        v["previous"],
        json!({ "joined": 0, "left": 0, "active": 1 })
    );
    assert_eq!(v["trend"]["active"], json!([0, 0, 0, 0, 0, 2, 1]));
    assert_eq!(v["trend"]["joined"], json!([0, 0, 0, 0, 1, 0, 0]));
    assert_eq!(v["cities"], json!([{ "label": "Pune", "count": 1 }]));
    assert_eq!(
        v["map"],
        json!([{ "label": "Pune", "count": 1, "lat": null, "lon": null }])
    );
    let place = json!({ "name": "Pune office", "type": "branch-office", "city": " pune ", "latitude": 18.52, "longitude": 73.86 });
    w.seed("locations", "owner@acme.com", place).await;
    let v = w.ok(&w.owner, "/member-stats?days=1").await;
    assert_eq!(
        v["map"],
        json!([{ "label": "Pune", "count": 1, "lat": 18.52, "lon": 73.86 }])
    );
    assert_eq!(v["targets"], json!({ "members": 5, "active": 80 }));

    // Everyone sees their own year, and only owners and admins somebody else's.
    let year = w.ok(&w.member, "/members/member@acme.com/activity").await;
    assert_eq!(year["days"], json!([ago(300), ago(1), today]));
    let path = "/members/owner@acme.com/activity";
    let (s, _) = w.call(&w.member, Method::GET, path, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    w.opens_mcp().await;
    let mut mcp = w.h.mcp_as(ORG, "member@acme.com", true).await;
    let mine = mcp
        .call("get_member_activity", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(mine["days"], year["days"]);
    let theirs = json!({ "org": ORG, "email": "owner@acme.com" });
    assert!(mcp.call("get_member_activity", theirs).await.is_err());
    let mut mcp = w.h.mcp().await;
    let stats = mcp
        .call("get_member_stats", json!({ "org": ORG, "days": 7 }))
        .await
        .unwrap();
    assert_eq!(stats["active"], 2);
    w.h.drop().await;
}

#[tokio::test]
async fn requests_of_other_portals_come_in_once_and_undecided() {
    let w = world().await;
    let asked = json!({ "ref": "exp-1", "title": "Train to Pune", "type": "expense", "requestedBy": "Member@Acme.com",
        "summary": "x".repeat(3000), "details": "Amount: 4000", "subjectEmail": "nobody", "dueDate": "soon",
        "link": "/o/acme/expenses/1", "status": "approved", "reviewedBy": "member@acme.com" });
    for _ in 0..2 {
        w.portal_says("finance", ORG, "asked", asked.clone()).await;
    }
    let rows = w.rows(ORG, "approvals").await;
    assert_eq!(rows.len(), 1);
    let v = &rows[0].values;
    for (key, want) in [
        ("status", "pending"),
        ("type", "expense"),
        ("sourcePortal", "finance"),
        ("requestedBy", "member@acme.com"),
        ("link", "/o/acme/expenses/1"),
    ] {
        assert_eq!(v[key], want, "{key}");
    }
    assert_eq!(v["summary"].as_str().unwrap().len(), 2000);
    for key in ["subjectEmail", "dueDate", "reviewedBy"] {
        assert!(v.get(key).is_none_or(Value::is_null), "{key}");
    }
    assert_eq!(rows[0].source.as_deref(), Some("finance:exp-1"));

    // What cannot be answered, or does not say who sent it, is left out.
    let good = json!({ "ref": "2", "title": "Odd", "requestedBy": "member@acme.com" });
    w.portal_says("nowhere", ORG, "asked", good.clone()).await;
    w.portal_says("admin", ORG, "asked", good.clone()).await;
    let forged = Envelope::new("finance.approval-requests.asked", "crm", ORG, "x", 0, good);
    w.h.send(forged).await;
    for data in [
        json!({ "ref": "3", "title": "No asker" }),
        json!({ "ref": "4", "requestedBy": "member@acme.com" }),
        json!({ "title": "No ref", "requestedBy": "member@acme.com" }),
    ] {
        w.portal_says("crm", ORG, "asked", data).await;
    }
    let other = json!({ "ref": "5", "title": "A bad link", "type": "tv", "requestedBy": "member@acme.com", "link": "//evil.example" });
    w.portal_says("crm", ORG, "asked", other).await;
    let rows = w.rows(ORG, "approvals").await;
    assert_eq!(rows.len(), 2);
    let odd = rows
        .iter()
        .find(|r| r.values["title"] == "A bad link")
        .unwrap();
    assert_eq!(odd.values["type"], "other");
    assert!(odd.values.get("link").is_none_or(Value::is_null));

    // The portal may take it back while it waits; a decided one stays decided, and the answer says which it was.
    w.portal_says("crm", ORG, "closed", json!({ "ref": "5" }))
        .await;
    let one = rows.iter().find(|r| r.id != odd.id).unwrap();
    let path = format!("/approvals/{}/decide", one.id);
    let yes = json!({ "decision": "approve", "version": one.version });
    let (s, v) = w.call(&w.owner, Method::POST, &path, Some(yes)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    w.portal_says("finance", ORG, "closed", json!({ "ref": "exp-1" }))
        .await;
    let states: Vec<String> = w
        .rows(ORG, "approvals")
        .await
        .iter()
        .map(|r| r.values["status"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(states, ["approved", "withdrawn"]);
    w.h.drop().await;
}

#[tokio::test]
async fn a_partner_has_people() {
    let w = world().await;
    let values = json!({ "name": "Brightline", "type": ["reseller"], "status": "active" });
    let (id, version) = w.seed("partners", "owner@acme.com", values).await;
    let path = format!("/partners/{id}/people");
    let put =
        |people: Value, version: &Value| Some(json!({ "people": people, "version": version }));
    let good = json!([{ "name": " Tara ", "email": "Tara@Brightline.com", "role": "Sales" }, { "name": "Om" }]);
    let at = json!(version);
    let (s, _) = w
        .call(&w.member, Method::PUT, &path, put(good.clone(), &at))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let bad = json!([{ "name": "" }, { "name": "A", "email": "x" }, { "name": "B", "email": "b@b.com" }, { "name": "C", "email": "B@b.com", "role": "r".repeat(121), "phone": "1".repeat(31) }]);
    let (s, e) = w.call(&w.owner, Method::PUT, &path, put(bad, &at)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let mut wrong: Vec<&String> = e["fields"].as_object().unwrap().keys().collect();
    wrong.sort();
    assert_eq!(
        wrong,
        [
            "people.0.name",
            "people.1.email",
            "people.3.email",
            "people.3.phone",
            "people.3.role"
        ]
    );
    let many: Vec<Value> = (0..101).map(|i| json!({ "name": i.to_string() })).collect();
    let (s, _) = w
        .call(&w.owner, Method::PUT, &path, put(json!(many), &at))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let (s, v) = w
        .call(&w.owner, Method::PUT, &path, put(good.clone(), &at))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let people: Value = serde_json::from_str(v["values"]["people"].as_str().unwrap()).unwrap();
    assert_eq!(people[0]["name"], "Tara");
    assert_eq!(people[0]["email"], "tara@brightline.com");
    let (s, _) = w.call(&w.owner, Method::PUT, &path, put(good, &at)).await;
    assert_eq!(s, StatusCode::CONFLICT);

    // The list page saves the company and leaves the people alone.
    let one = format!("/api/o/{ORG}/m/partners/{id}");
    let body = json!({ "values": { "name": "Brightline Ltd", "type": ["reseller"], "status": "active", "people": "[]" }, "version": v["version"] });
    let (s, v) =
        w.h.call(Method::PUT, &one, Some(body), Some(&w.owner))
            .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["values"]["people"].as_str().unwrap().contains("Tara"));

    let mut mcp = w.h.mcp().await;
    let none = json!({ "org": ORG, "id": id, "people": [], "reason": "They left" });
    let v = mcp.call("set_partner_people", none).await.unwrap();
    assert!(v["values"]["people"].is_null());
    w.h.drop().await;
}

#[tokio::test]
async fn the_brand_keeps_theme_colours() {
    let w = world().await;
    let put = async |tokens: Value| {
        let body = json!({ "values": { "appName": "Acme", "tokens": tokens } });
        w.call(&w.owner, Method::PUT, "/settings/branding", Some(body))
            .await
    };
    let (s, e) = put(json!({ "light": { "shadow": "#000" } })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["tokens"],
        "\"shadow\" is not a colour of a theme."
    );
    let (s, v) = put(json!({ "light": { "mutedText": "#cccccc" } })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(
        v["record"]["values"]["tokens"],
        r##"{"light":{"mutedText":"#cccccc"},"dark":{}}"##
    );
    let (_, v) = put(json!("")).await;
    assert!(v["record"]["values"]["tokens"].is_null());
    w.h.drop().await;
}

#[tokio::test]
async fn every_portal_hears_how_the_organization_looks() {
    let w = world_with(true).await;
    let outbox = w.h.records.coll("_outbox");
    let told = async || {
        let row = outbox
            .find_one(doc! { "routingKey": portal_engine::brand::EVENT })
            .await
            .unwrap();
        let body = row.map(|r| r.get_str("body").unwrap().to_owned());
        body.map(|b| serde_json::from_str::<Envelope>(&b).unwrap())
    };
    let png = b"\x89PNG\r\n\x1a\n and more";
    let (s, logo) =
        w.h.upload("/api/o/acme/files", "logo.png", png, Some(&w.owner))
            .await;
    assert_eq!(s, StatusCode::CREATED, "{logo}");
    let mut huge = png.to_vec();
    huge.resize(portal_engine::brand::PICTURE_MAX + 1, 0);
    let (_, huge) =
        w.h.upload("/api/o/acme/files", "big.png", &huge, Some(&w.owner))
            .await;
    let body = json!({ "values": { "appName": "Acme Foods", "primaryColor": "#115e59", "logo": logo, "emailLogo": huge,
        "tokens": { "light": { "surface": "#fafafa" } } } });
    let (s, v) = w
        .call(&w.owner, Method::PUT, "/settings/branding", Some(body))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(
        v["warnings"][0]
            .as_str()
            .unwrap()
            .starts_with("The email logo is not shown")
    );
    let ev = told().await.expect("the event");
    assert_eq!(ev.org_id, ORG);
    let values = &ev.data["values"];
    assert_eq!(
        (&values["name"], &values["primary"]),
        (&json!("Acme Foods"), &json!("#115e59"))
    );
    assert_eq!(values["tokens"]["light"]["surface"], "#fafafa");
    assert!(values["pictures"]["logo"].is_string() && values["pictures"]["emailLogo"].is_null());
    // Here at once, and for a portal that starts later.
    let mine = w.h.records.brand(ORG).await.unwrap().unwrap();
    assert!(mine.name() == "Acme Foods" && mine.picture("logo").is_some());
    outbox.delete_many(doc! {}).await.unwrap();
    let start = Envelope::new(setup::SNAPSHOT_REQUEST, "crm", "", "", 0, json!({}));
    w.h.send(start).await;
    assert_eq!(told().await.expect("the event again").id, ev.id);
    w.h.drop().await;
}
