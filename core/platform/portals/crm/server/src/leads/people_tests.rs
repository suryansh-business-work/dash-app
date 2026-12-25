//! "Already a member or customer" end to end against MongoDB (`TEST_MONGODB_URI`): the people other portals tell of,
//! the matches by email and phone, the badge and filter in the leads table, what a person says by hand, and the MCP
//! tools. The other portals are played by events the tests deliver.

use super::people::PEOPLE;
use super::tab_tests::{Lead, ORG, World, world};
use super::tests::urlencoding;
use crate::store;
use axum::http::{Method, StatusCode};
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use portal_engine::testing::sso;
use serde_json::{Value, json};

impl World {
    async fn people(&self, lead: &str) -> Value {
        self.ok(
            &self.member,
            Method::GET,
            &format!("/leads/{lead}/people"),
            None,
        )
        .await
    }

    /// The leads table with one filter on who is known.
    async fn known(&self, op: &str, value: &str) -> Vec<String> {
        self.having("known", op, value).await
    }

    async fn having(&self, field: &str, op: &str, value: &str) -> Vec<String> {
        let filters = json!([{ "field": field, "op": op, "value": value }]).to_string();
        let path = format!("/leads?filters={}", urlencoding(&filters));
        let table = self.ok(&self.member, Method::GET, &path, None).await;
        let names = table["items"].as_array().unwrap().iter();
        names
            .map(|r| r["values"]["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

fn contact(email: &str, phone: &str) -> Value {
    json!({ "contacts": [{ "name": "Contact", "role": "", "phone": phone, "whatsapp": "", "email": email }] })
}

/// Two leads that are known elsewhere (the first by email and phone, the second by phone and by email) and one that is not.
async fn known_leads(w: &World) -> (String, String, String) {
    let mut blue = contact("asha@blue.in", "+91 98765 43210");
    blue["name"] = json!("Blue Cafe");
    let blue = w.lead(blue).await;
    let mut red = contact("ravi@red.in", "+91 98765 43299");
    red["name"] = json!("Red Studio");
    red["profile"] = json!({ "handle": "@redstudio" });
    let red = w.lead(red).await;
    let mut plain = contact("nobody@plain.in", "+91 98765 40000");
    plain["name"] = json!("Plain Shop");
    plain["profile"] = json!({ "handle": "@plain" });
    let plain = w.lead(plain).await;
    w.hear(
        "ecomm.customers.created",
        "c1",
        json!({ "name": "Asha Rao", "email": "Asha@Blue.in", "phone": "098765 43210" }),
    )
    .await;
    w.hear(
        "laundry.customers.created",
        "l1",
        json!({ "name": "Ravi K", "phone": "+91 98765 43299", "email": "" }),
    )
    .await;
    w.hear(
        "admin.membership-subscribers.created",
        "s1",
        json!({ "name": "Ravi Kumar", "email": "ravi@red.in", "status": "active" }),
    )
    .await;
    (blue, red, plain)
}

#[tokio::test]
async fn leads_are_matched_with_the_people_other_portals_told_of() {
    let w = world(true).await;
    let (blue, red, plain) = known_leads(&w).await;
    // Told but of nobody the CRM could match, from a portal that is not the source, or not a person's event.
    w.hear(
        "admin.member-profiles.created",
        "p1",
        json!({ "name": "Sam", "email": "sam@acme.com", "phone": "+91 98765 41111" }),
    )
    .await;
    w.hear(
        "ecomm.customers.created",
        "c2",
        json!({ "name": "No contact" }),
    )
    .await;
    w.hear(
        "ecomm.customers.created",
        "",
        json!({ "name": "No id", "email": "x@y.in" }),
    )
    .await;
    let ev = Envelope::new(
        "ecomm.customers.created",
        "marketing",
        ORG,
        "x",
        0,
        json!({ "id": "c3", "values": { "email": "nobody@plain.in" } }),
    );
    w.h.send(ev).await;
    w.hear(
        "ecomm.orders.created",
        "o1",
        json!({ "email": "nobody@plain.in" }),
    )
    .await;
    assert_eq!(
        store::coll(&w.h.records.db, PEOPLE)
            .count_documents(doc! { "org": ORG })
            .await
            .unwrap(),
        4
    );

    let seen = w.people(&blue).await;
    let items = seen["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{seen}");
    assert_eq!(
        (
            &items[0]["key"],
            &items[0]["kind"],
            &items[0]["label"],
            &items[0]["via"],
            &items[0]["name"],
            &items[0]["email"]
        ),
        (
            &json!("ecomm.customers:c1"),
            &json!("customer"),
            &json!("Customer"),
            &json!("email"),
            &json!("Asha Rao"),
            &json!("asha@blue.in")
        )
    );
    // Two people: the one matched by email first, then by phone.
    let two = w.people(&red).await;
    let kinds: Vec<(&str, &str)> = two["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["kind"].as_str().unwrap(), i["via"].as_str().unwrap()))
        .collect();
    assert_eq!(kinds, [("member", "email"), ("customer", "phone")]);
    assert_eq!(w.people(&plain).await["items"], json!([]));
    // The lead page brings the same people with it.
    let view = w
        .ok(&w.member, Method::GET, &format!("/leads/{blue}/view"), None)
        .await;
    assert_eq!(view["known"], w.people(&blue).await);

    // The table: the badge on each row and a filter on who is known.
    let all = w.ok(&w.member, Method::GET, "/leads", None).await;
    let known = |name: &str| {
        all["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["values"]["name"] == name)
            .unwrap()["knownPerson"]
            .clone()
    };
    assert_eq!(
        known("Blue Cafe"),
        json!({ "kind": "customer", "label": "Customer", "count": 1, "lastSeen": "", "devices": [] })
    );
    assert_eq!(
        known("Red Studio"),
        json!({ "kind": "member", "label": "Member", "count": 2, "lastSeen": "", "devices": [] })
    );
    assert_eq!(known("Plain Shop"), Value::Null);
    assert_eq!(w.known("eq", "customer").await, ["Blue Cafe"]);
    assert_eq!(w.known("eq", "member").await, ["Red Studio"]);
    assert_eq!(w.known("eq", "none").await, ["Plain Shop"]);
    assert_eq!(w.known("ne", "none").await.len(), 2);

    // The same person changes their number: the match follows; a deleted person no longer matches.
    w.hear(
        "ecomm.customers.updated",
        "c1",
        json!({ "name": "Asha Rao", "email": "", "phone": "+91 90000 00000" }),
    )
    .await;
    assert_eq!(w.people(&blue).await["items"], json!([]));
    w.hear("laundry.customers.deleted", "l1", json!({})).await;
    assert_eq!(w.people(&red).await["items"].as_array().unwrap().len(), 1);
    let (s, _) = w
        .call(&w.member, Method::GET, "/leads/ghost/people", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let stranger = sso("olga@other.com", false);
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/crm/leads/{red}/people"),
            None,
            Some(&stranger),
        )
        .await;
    assert_ne!(s, StatusCode::OK);
    w.h.drop().await;
}

#[tokio::test]
async fn a_person_says_a_lead_is_the_same_or_not() {
    let w = world(true).await;
    let (blue, _, plain) = known_leads(&w).await;
    let path = |lead: &str| format!("/leads/{lead}/people");
    let say = |lead: &str, person: &str, same: bool| {
        let body = json!({ "person": person, "same": same });
        let path = path(lead);
        let crew = &w;
        async move {
            crew.call(&crew.member, Method::PUT, &path, Some(body))
                .await
        }
    };

    // Search for a person to link (nothing shorter than two letters, nothing of another organization).
    let (s, _) = w.call(&w.member, Method::GET, "/people?q=a", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let found = w.ok(&w.member, Method::GET, "/people?q=ravi", None).await;
    assert_eq!(found["items"].as_array().unwrap().len(), 2, "{found}");
    let by_phone = w
        .ok(
            &w.member,
            Method::GET,
            "/people?q=98765%2043299&limit=1",
            None,
        )
        .await;
    assert_eq!(by_phone["items"].as_array().unwrap().len(), 1);
    let none = w.ok(&w.member, Method::GET, "/people?q=zzzz", None).await;
    assert_eq!(none["items"], json!([]));

    // A lead nothing matches is linked by hand, and unlinked again.
    let (s, linked) = say(&plain, "ecomm.customers:c1", true).await;
    assert_eq!(s, StatusCode::OK, "{linked}");
    assert_eq!(
        (&linked["items"][0]["via"], &linked["items"][0]["byHand"]),
        (&json!("hand"), &json!(true))
    );
    let table = w.known("eq", "customer").await;
    assert!(table.contains(&"Plain Shop".to_owned()), "{table:?}");
    let (_, back) = say(&plain, "ecomm.customers:c1", false).await;
    assert_eq!(back["items"], json!([]));
    assert_eq!(back["rejected"], json!([]));

    // A match that is wrong is turned down, and can be taken back.
    let (_, down) = say(&blue, "ecomm.customers:c1", false).await;
    assert_eq!(
        (&down["items"], down["rejected"].as_array().unwrap().len()),
        (&json!([]), 1)
    );
    assert_eq!(w.known("eq", "none").await.len(), 2);
    let (_, up) = say(&blue, "ecomm.customers:c1", true).await;
    assert_eq!(
        (
            up["items"].as_array().unwrap().len(),
            &up["items"][0]["byHand"],
            &up["items"][0]["via"]
        ),
        (1, &json!(true), &json!("email"))
    );

    // What cannot be: a person nobody told of, a made-up key, a lead that is not here.
    for key in ["ecomm.customers:nobody", "not a key", ""] {
        assert_eq!(
            say(&blue, key, true).await.0,
            StatusCode::NOT_FOUND,
            "{key}"
        );
    }
    assert_eq!(
        say("ghost", "ecomm.customers:c1", true).await.0,
        StatusCode::NOT_FOUND
    );

    // A lead that is deleted takes what was said about it along.
    super::service::delete(&w.h.records, ORG, &blue, None, "sam@acme.com")
        .await
        .unwrap();
    let left = store::coll(&w.h.records.db, super::people::LINKS)
        .count_documents(doc! { "org": ORG, "lead": &blue })
        .await
        .unwrap();
    assert_eq!(left, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn known_people_are_reached_by_mcp_tools() {
    let w = world(true).await;
    let (blue, _, plain) = known_leads(&w).await;
    let mut mcp = w.h.mcp().await;
    let seen = mcp
        .call("crm_lead_known_people", json!({ "org": ORG, "id": blue }))
        .await
        .unwrap();
    assert_eq!(seen["items"][0]["name"], "Asha Rao");
    let found = mcp
        .call(
            "crm_search_known_people",
            json!({ "org": ORG, "q": "asha" }),
        )
        .await
        .unwrap();
    assert_eq!(found["items"][0]["key"], "ecomm.customers:c1");
    let linked = mcp
        .call("crm_set_lead_same_person", json!({ "org": ORG, "reason": "Same person", "lead": plain, "person": "ecomm.customers:c1", "same": true }))
        .await
        .unwrap();
    assert_eq!(linked["items"][0]["byHand"], true);
    let err = mcp
        .call("crm_search_known_people", json!({ "org": ORG, "q": "a" }))
        .await
        .unwrap_err();
    assert!(err.contains("two letters"), "{err}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_chat_visitor_support_passes_on_becomes_one_contact() {
    let w = world(true).await;
    let at = "2026-12-24T10:00:00Z";
    let hear = |changed: &str, values: Value| {
        let data = json!({ "id": "h1", "title": "Asha", "values": values, "changed": [changed], "source": null });
        let kind = "support.chats.updated";
        w.h.send(Envelope::new(
            kind,
            "support",
            ORG,
            "agent@acme.com",
            0,
            data,
        ))
    };
    let asha = json!({ "visitor": "Asha", "email": "Asha@x.in", "phone": "+91 98765 43210", "chatNo": "CH-1", "customerAt": at });
    hear("lastMessage", asha.clone()).await;
    hear("customerAt", asha.clone()).await;
    hear("customerAt", asha).await;
    // The same number written another way, and a visitor nobody could reach.
    let same = json!({ "visitor": "Asha R", "phone": "098765 43210", "customerAt": at });
    hear("customerAt", same).await;
    hear(
        "customerAt",
        json!({ "visitor": "Guest", "customerAt": at }),
    )
    .await;
    let page = w.raw_ok(&w.member, Method::GET, "/m/contacts", None).await;
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{page}");
    let v = &items[0]["values"];
    assert_eq!(
        json!([v["name"], v["email"], v["type"], v["notes"]]),
        json!(["Asha", "asha@x.in", "customer", "From live chat CH-1"])
    );
    let ravi = json!({ "visitor": "Ravi", "phone": "+91 98765 40000", "customerAt": at });
    hear("customerAt", ravi).await;
    let page = w.raw_ok(&w.member, Method::GET, "/m/contacts", None).await;
    assert_eq!(page["items"].as_array().unwrap().len(), 2, "{page}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_lead_who_uses_an_app_shows_the_phone_and_the_last_visit() {
    let w = world(true).await;
    let mut lead = contact("asha@blue.in", "+91 98765 43210");
    lead["name"] = json!("Blue Cafe");
    let blue = w.lead(lead).await;
    let who = json!({ "name": "Asha", "phone": "9876543210", "lastSeen": "2026-01-02T10:00:00Z" });
    w.hear("customers.customers.created", "k1", who.clone())
        .await;
    let person = async || w.people(&blue).await["items"][0].clone();
    assert_eq!(person().await["lastSeen"], "2026-01-02T10:00:00Z");
    assert_eq!(w.having("devices", "eq", "app").await.len(), 0);
    let on = |until: &str, status: &str| json!({ "customer": "k1", "app": "Shop", "device": "Pixel 9", "until": until, "status": status });
    let far = "2999-01-01T00:00:00Z";
    w.hear("customers.sign-ins.created", "s1", on(far, "active"))
        .await;
    w.hear("customers.sign-ins.created", "s2", on(far, "active"))
        .await;
    w.hear(
        "customers.sign-ins.created",
        "s3",
        on("2020-01-01T00:00:00Z", "active"),
    )
    .await;
    // One that names nobody, or whose id is no id, is left alone.
    w.hear("customers.sign-ins.created", "s4", json!({})).await;
    w.hear("customers.sign-ins.created", "s.4", on(far, "active"))
        .await;
    let p = person().await;
    assert_eq!(
        p["devices"],
        json!([{ "app": "Shop", "device": "Pixel 9" }])
    );
    assert!(
        p["lastSeen"].as_str().unwrap() > "2026-01-02T10:00:00Z",
        "{p}"
    );
    // The next word of the customer does not take the phones or the later visit away.
    w.hear("customers.customers.updated", "k1", who).await;
    assert_eq!(person().await, p);
    assert_eq!(w.having("devices", "eq", "app").await, ["Blue Cafe"]);
    assert_eq!(
        w.having("lastSeen", "gte", "2026-01-02").await,
        ["Blue Cafe"]
    );
    w.hear("customers.sign-ins.updated", "s1", on(far, "ended"))
        .await;
    w.hear("customers.sign-ins.deleted", "s2", on(far, "active"))
        .await;
    assert_eq!(person().await["devices"], json!([]));
    w.h.drop().await;
}
