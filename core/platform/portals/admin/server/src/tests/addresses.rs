//! A member's saved addresses: theirs alone, one default, a pin and a place id that are checked, and the tools.

use super::*;

const MINE: &str = "/members/member@acme.com/addresses";

fn home() -> Value {
    json!({ "line1": " 12 Park Road ", "city": "Lucknow", "state": "UP", "postalCode": "226001", "country": "India" })
}

impl World {
    async fn add(&self, body: Value) -> (StatusCode, Value) {
        self.call(&self.member, Method::POST, MINE, Some(body))
            .await
    }

    async fn mine(&self) -> Vec<Value> {
        let (s, v) = self.call(&self.member, Method::GET, MINE, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["items"].as_array().unwrap().clone()
    }
}

fn labels(all: &[Value]) -> Vec<String> {
    all.iter()
        .map(|a| a["label"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn the_first_address_is_the_default_and_the_default_can_move() {
    let w = world().await;
    assert!(w.mine().await.is_empty());
    let (s, v) = w.add(home()).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let first = &v["items"][0];
    assert_eq!(
        (
            &first["label"],
            &first["line1"],
            &first["isDefault"],
            &v["most"]
        ),
        (
            &json!("Home"),
            &json!("12 Park Road"),
            &json!(true),
            &json!(20)
        )
    );
    let mut work = home();
    work["label"] = json!("Work");
    let (_, v) = w.add(work.clone()).await;
    let work_id = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["label"] == "Work")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        labels(&w.mine().await),
        ["Home", "Work"],
        "the default stays first"
    );

    let (s, v) = w
        .call(
            &w.member,
            Method::POST,
            &format!("{MINE}/{work_id}/default"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(labels(v["items"].as_array().unwrap()), ["Work", "Home"]);
    let defaults = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["isDefault"] == true)
        .count();
    assert_eq!(defaults, 1);

    // A new address can ask to be the default.
    let mut third = home();
    third["label"] = json!("Mum");
    third["isDefault"] = json!(true);
    let (_, v) = w.add(third).await;
    assert_eq!(labels(v["items"].as_array().unwrap())[0], "Mum");
    assert_eq!(
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["isDefault"] == true)
            .count(),
        1
    );

    // Taking the default away gives the place to the newest of the rest.
    let mum = v["items"][0]["id"].as_str().unwrap().to_owned();
    let (s, v) = w
        .call(&w.member, Method::DELETE, &format!("{MINE}/{mum}"), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["items"].as_array().unwrap().len(), 2);
    assert_eq!(v["items"][0]["isDefault"], true);
    assert_eq!(v["items"][1]["isDefault"], false);
    w.h.drop().await;
}

#[tokio::test]
async fn an_address_is_checked_and_can_carry_a_pin() {
    let w = world().await;
    for (change, field) in [
        (json!({ "line1": "" }), "line1"),
        (json!({ "city": "  " }), "city"),
        (json!({ "line1": "x".repeat(201) }), "line1"),
        (json!({ "label": "x".repeat(61) }), "label"),
        (json!({ "phone": "call me" }), "phone"),
        (json!({ "postalCode": "<b>" }), "postalCode"),
        (json!({ "postalCode": "1" }), "postalCode"),
        (json!({ "lat": 12.5 }), "lat"),
        (json!({ "lat": 91.0, "lng": 10.0 }), "lat"),
        (json!({ "lat": 10.0, "lng": 181.0 }), "lng"),
        (json!({ "placeId": "two words" }), "placeId"),
        (json!({ "placeId": "p".repeat(201) }), "placeId"),
    ] {
        let mut body = home();
        body.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let (s, v) = w.add(body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {v}");
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let (s, _) = w
        .add(json!({ "line1": "x", "city": "y", "colour": "red" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "an unknown field");
    assert!(w.mine().await.is_empty(), "nothing was saved");

    let mut body = home();
    body.as_object_mut().unwrap().extend(
        json!({ "lat": 26.8467, "lng": 80.9462, "placeId": "ChIJx", "phone": "+91 98765 43210", "name": " Asha " })
            .as_object()
            .unwrap()
            .clone(),
    );
    let (s, v) = w.add(body.clone()).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let id = v["items"][0]["id"].as_str().unwrap().to_owned();
    let a = &v["items"][0];
    assert_eq!(
        (&a["lat"], &a["lng"], &a["placeId"], &a["name"]),
        (
            &json!(26.8467),
            &json!(80.9462),
            &json!("ChIJx"),
            &json!("Asha")
        )
    );

    // Changing it keeps the rest; leaving the pin out takes it away.
    body["city"] = json!("Kanpur");
    body.as_object_mut().unwrap().remove("lat");
    body.as_object_mut().unwrap().remove("lng");
    let (s, v) = w
        .call(&w.member, Method::PUT, &format!("{MINE}/{id}"), Some(body))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let a = &v["items"][0];
    assert_eq!(
        (&a["city"], &a["lat"], &a["isDefault"]),
        (&json!("Kanpur"), &Value::Null, &json!(true))
    );
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("{MINE}/nothing"),
            Some(home()),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("{MINE}/{id}"),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = w
        .call(&w.member, Method::DELETE, &format!("{MINE}/nothing"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("{MINE}/nothing/default"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn nobody_else_reads_them_and_a_person_keeps_twenty() {
    let w = world().await;
    let (_, v) = w.add(home()).await;
    let id = v["items"][0]["id"].as_str().unwrap().to_owned();
    for who in [&w.owner, &w.admin] {
        for (method, path, body) in [
            (Method::GET, MINE.to_owned(), None),
            (Method::POST, MINE.to_owned(), Some(home())),
            (Method::PUT, format!("{MINE}/{id}"), Some(home())),
            (Method::DELETE, format!("{MINE}/{id}"), None),
            (Method::POST, format!("{MINE}/{id}/default"), None),
        ] {
            let (s, _) = w.call(who, method.clone(), &path, body).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "{method} {path}");
        }
    }
    // Their own list is their own, and another person's id is no id.
    let mine = "/members/admin@acme.com/addresses";
    let (_, v) = w.call(&w.admin, Method::POST, mine, Some(home())).await;
    let theirs = v["items"][0]["id"].as_str().unwrap().to_owned();
    let (s, _) = w
        .call(&w.member, Method::DELETE, &format!("{MINE}/{theirs}"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(w.mine().await.len(), 1);

    for _ in 1..20 {
        assert_eq!(w.add(home()).await.0, StatusCode::CREATED);
    }
    let (s, v) = w.add(home()).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert!(v["error"].as_str().unwrap().contains("20 addresses"));
    w.h.drop().await;
}

#[tokio::test]
async fn the_tools_work_for_the_caller_only() {
    let w = world().await;
    w.opens_mcp().await;
    let mut mcp = w.h.mcp_as(ORG, "member@acme.com", true).await;
    let saved = mcp
        .call(
            "save_my_address",
            json!({ "address": { "line1": "1 High St", "city": "Pune" }, "reason": "A new flat" }),
        )
        .await
        .unwrap();
    let id = saved["items"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(saved["items"][0]["isDefault"], true);
    let changed = mcp
        .call("save_my_address", json!({ "id": id, "address": { "line1": "2 High St", "city": "Pune", "label": "Flat" }, "reason": "Moved door" }))
        .await
        .unwrap();
    assert_eq!(
        (&changed["items"][0]["line1"], &changed["items"][0]["label"]),
        (&json!("2 High St"), &json!("Flat"))
    );
    let second = mcp
        .call(
            "save_my_address",
            json!({ "address": { "line1": "3 Low St", "city": "Pune" }, "reason": "Another" }),
        )
        .await
        .unwrap();
    let other = second["items"][1]["id"].as_str().unwrap().to_owned();
    let v = mcp
        .call(
            "set_default_address",
            json!({ "id": other, "reason": "Closer" }),
        )
        .await
        .unwrap();
    assert_eq!(v["items"][0]["id"], json!(other));
    assert_eq!(
        mcp.call("list_my_addresses", json!({})).await.unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let args = json!({ "id": other, "reason": "Not mine now" });
    assert!(
        mcp.call("remove_my_address", args.clone()).await.is_err(),
        "needs a yes"
    );
    let mut args = args;
    args["confirm"] = json!(true);
    let v = mcp.call("remove_my_address", args).await.unwrap();
    assert_eq!(
        (
            v["items"].as_array().unwrap().len(),
            &v["items"][0]["isDefault"]
        ),
        (1, &json!(true))
    );
    w.h.drop().await;
}
