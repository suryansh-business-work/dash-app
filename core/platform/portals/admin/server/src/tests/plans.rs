//! Telling the people who wait for a plan that it is open: once each, never twice, and what became of it.

use super::*;

impl World {
    async fn tells(&self, who: &str, change: Value) -> (StatusCode, Value) {
        let path = "/plan-interest/tell";
        self.call(who, Method::POST, path, Some(change)).await
    }

    async fn waits_for(&self, plan: &str, email: &str, name: &str, status: &str) {
        let values = json!({ "email": email, "name": name, "plan": plan, "status": status });
        self.seed("membership-subscribers", "owner@acme.com", values)
            .await;
    }
}

#[tokio::test]
async fn each_who_waits_for_a_plan_gets_one_email() {
    let w = world_with(true).await;
    let plan = json!({ "name": "Gold", "key": "gold", "billing": "monthly", "active": true });
    let (gold, _) = w.seed("membership-plans", "owner@acme.com", plan).await;
    let plan = json!({ "name": "Silver", "key": "silver", "billing": "monthly", "active": true });
    let (silver, _) = w.seed("membership-plans", "owner@acme.com", plan).await;
    w.waits_for(&gold, "gita@rao.test", "Gita <b>", "subscribed")
        .await;
    w.waits_for(&gold, "ravi@rao.test", "see http://x.test", "subscribed")
        .await;
    w.waits_for(&gold, "out@rao.test", "", "unsubscribed").await;
    w.waits_for(&silver, "sam@rao.test", "Sam", "subscribed")
        .await;

    let (_, v) = w.call(&w.owner, Method::GET, "/plan-interest", None).await;
    let of = |name: &str| {
        v["plans"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["plan"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(of("Gold")["id"], json!(gold));
    assert_eq!(
        (&of("Gold")["toTell"], &of("Gold")["told"]),
        (&json!(2), &json!(0))
    );

    let ok = json!({ "plan": gold, "subject": "{{plan}} is open", "text": "Hello {{name}},\n\n{{plan}} & more." });
    for (change, field) in [
        (json!({ "plan": gold }), "subject"),
        (
            json!({ "plan": gold, "subject": "x", "text": "x".repeat(4001) }),
            "text",
        ),
        (json!({ "subject": "x", "text": "x" }), "plan"),
        (
            json!({ "plan": "nothing", "subject": "x", "text": "x" }),
            "plan",
        ),
    ] {
        let (s, e) = w.tells(&w.admin, change).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {e}");
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }
    let (s, _) = w.tells(&w.member, ok.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let (s, v) = w.tells(&w.admin, ok.clone()).await;
    assert_eq!(
        (s, &v),
        (StatusCode::OK, &json!({ "sent": 2, "left": 0 })),
        "{v}"
    );
    let (_, v) = w.tells(&w.admin, ok.clone()).await;
    assert_eq!(v["sent"], 0, "nobody is told twice");
    let letters = w.h.told("admin.mails.created").await;
    assert_eq!(
        letters.len(),
        2,
        "not the one who unsubscribed, not the other plan"
    );
    let find = |email: &str| {
        letters
            .iter()
            .find(|l| l["email"] == email)
            .unwrap()
            .clone()
    };
    let gita = find("gita@rao.test");
    assert_eq!(
        (&gita["category"], &gita["subject"]),
        (&json!("marketing"), &json!("Gold is open"))
    );
    let body = gita["body"].as_str().unwrap();
    assert!(
        body.contains("Hello Gita &lt;b&gt;,") && body.contains("Gold &amp; more."),
        "{body}"
    );
    assert!(
        find("ravi@rao.test")["body"]
            .as_str()
            .unwrap()
            .contains("Hello there,"),
        "a link is no name"
    );

    // Somebody who joins later is the only one told the next time.
    w.waits_for(&gold, "new@rao.test", "New", "subscribed")
        .await;
    let (_, v) = w.tells(&w.owner, ok.clone()).await;
    assert_eq!(v["sent"], 1);

    // Communications says how it went.
    let rows =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>("_plan_letters");
    for (email, status) in [("gita@rao.test", "sent"), ("ravi@rao.test", "skipped")] {
        let row = rows
            .find_one(mongodb::bson::doc! { "email": email })
            .await
            .unwrap()
            .unwrap();
        let source = format!("admin.mails:{}", row.get_str("letter").unwrap());
        let data = json!({ "id": "m1", "source": source, "values": { "status": status, "error": "Unsubscribed" } });
        w.h.send(Envelope::new(
            "communications.messages.updated",
            "communications",
            ORG,
            "",
            0,
            data,
        ))
        .await;
    }
    let (_, v) = w.call(&w.owner, Method::GET, "/plan-interest", None).await;
    let gold = v["plans"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["plan"] == "Gold")
        .unwrap()
        .clone();
    assert_eq!(
        (&gold["told"], &gold["notReached"], &gold["toTell"]),
        (&json!(2), &json!(1), &json!(0))
    );

    let mut mcp = w.h.mcp_as(ORG, "admin@acme.com", true).await;
    let mut args = json!({ "plan": silver, "subject": "Silver", "text": "It is open.", "reason": "It opened" });
    assert!(
        mcp.call("tell_plan_subscribers", args.clone())
            .await
            .is_err(),
        "needs a yes"
    );
    args["confirm"] = json!(true);
    assert_eq!(
        mcp.call("tell_plan_subscribers", args).await.unwrap()["sent"],
        1
    );
}
