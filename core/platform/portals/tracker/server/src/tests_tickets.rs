//! The board: keys, columns, sprints, comments, who may do what, the emails and the health of projects.

use crate::store::{DAY, now};
use crate::tests::{ANA, BOB, LEE, OWNER, ask, desk};
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use portal_engine::testing::Harness;
use portal_engine::values::civil_from_days;
use serde_json::{Value, json};

async fn make(h: &Harness, who: &str, module: &str, values: Value) -> (u16, Value) {
    let body = json!({ "values": values });
    ask(h, who, "POST", &format!("/m/{module}"), Some(body)).await
}

async fn made(h: &Harness, who: &str, module: &str, values: Value) -> Value {
    let (status, r) = make(h, who, module, values).await;
    assert_eq!(status, 201, "{r}");
    r
}

fn id(r: &Value) -> &str {
    r["id"].as_str().unwrap()
}

async fn board(h: &Harness, who: &str, project: &str) -> Value {
    let (status, b) = ask(h, who, "GET", &format!("/board?project={project}"), None).await;
    assert_eq!(status, 200, "{b}");
    b
}

fn called<'a>(b: &'a Value, name: &str) -> &'a str {
    let all = b["board"]["columns"].as_array().unwrap();
    id(all.iter().find(|c| c["name"] == name).unwrap())
}

/// Everything the portal told itself since the last time, as its queue brings it back.
async fn hear(h: &Harness) {
    let outbox = h
        .records
        .db
        .collection::<mongodb::bson::Document>("_outbox");
    let own = doc! { "routingKey": { "$regex": r"^tracker\.(tasks|comments)\." } };
    use futures::TryStreamExt;
    let rows: Vec<_> = outbox
        .find(own.clone())
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    for r in rows {
        let ev: Envelope = serde_json::from_str(r.get_str("body").unwrap()).unwrap();
        h.send(ev).await;
    }
    outbox.delete_many(own).await.unwrap();
}

async fn mails(h: &Harness) -> Vec<(String, String)> {
    let out = h.told("tracker.notices.created").await;
    let kept = out.iter().filter(|m| m["kind"] == "task");
    let one = |m: &Value| {
        let of = |k: &str| m[k].as_str().unwrap().to_owned();
        (of("email"), of("subject"))
    };
    kept.map(one).collect()
}

#[tokio::test]
async fn a_board_has_keys_columns_and_rules() {
    let h = desk().await;
    let empty = ask(&h, ANA, "GET", "/board", None).await.1;
    assert_eq!(
        (&empty["board"], &empty["mayPlan"]),
        (&Value::Null, &json!(false))
    );
    let web = made(
        &h,
        OWNER,
        "projects",
        json!({ "name": "Web shop", "status": "open" }),
    )
    .await;
    let other = made(
        &h,
        OWNER,
        "projects",
        json!({ "name": "Wet sand", "status": "planning", "people": BOB }),
    )
    .await;
    let task = json!({ "title": "Homepage", "project": id(&web), "status": "open", "assignee": BOB, "priority": "low" });
    let first = made(&h, ANA, "tasks", task).await;
    assert_eq!(
        (&first["values"]["key"], &first["values"]["reporter"]),
        (&json!("WS-1"), &json!(ANA))
    );
    // A project for others is not there for Ana, and their letters differ.
    let hidden = json!({ "title": "Sand", "project": id(&other), "status": "open" });
    assert_eq!(make(&h, ANA, "tasks", hidden.clone()).await.0, 403);
    assert_eq!(
        made(&h, OWNER, "tasks", hidden).await["values"]["key"],
        "WS2-1"
    );
    assert_eq!(
        board(&h, ANA, "").await["projects"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(ask(&h, ANA, "GET", "/tickets/ws2-1", None).await.0, 404);
    // Tasks from before the board get what they miss.
    let set =
        doc! { "$set": { "values.key": null, "values.column": null, "values.status": "done" } };
    h.records
        .coll("tasks")
        .update_one(doc! { "_id": id(&first) }, set)
        .await
        .unwrap();
    let b = board(&h, ANA, id(&web)).await;
    let card = &b["board"]["tasks"][0];
    assert_eq!(
        (&card["key"], card["column"].as_str().unwrap()),
        (&json!("WS-2"), called(&b, "Done"))
    );

    // The column says whether a task is done, and the other way round.
    let go = json!({ "task": id(&first), "column": called(&b, "In progress") });
    let (status, moved) = ask(&h, ANA, "POST", "/board/move", Some(go)).await;
    assert_eq!((status, &moved["task"]["status"]), (200, &json!("open")));
    let path = format!("/m/tasks/{}", id(&first));
    let now_is = ask(&h, ANA, "GET", &path, None).await.1;
    let mut values = now_is["values"].clone();
    values["status"] = json!("done");
    values["key"] = json!("MINE-1");
    let put = json!({ "values": values, "version": now_is["version"] });
    let done = ask(&h, ANA, "PUT", &path, Some(put)).await.1;
    assert_eq!(
        (
            done["values"]["column"].as_str().unwrap(),
            &done["values"]["key"]
        ),
        (called(&b, "Done"), &json!("WS-2"))
    );
    let sand = board(&h, OWNER, id(&other)).await;
    let astray = json!({ "task": id(&first), "column": called(&sand, "Done") });
    assert_eq!(
        ask(&h, OWNER, "POST", "/board/move", Some(astray)).await.0,
        400
    );

    // Columns are the owners' to keep. The tasks of one that is gone stay on the board.
    let save = async |who: &str, columns: Value| {
        let body = json!({ "project": id(&web), "columns": columns });
        ask(&h, who, "POST", "/board/columns", Some(body)).await.0
    };
    let (todo, doing) = (called(&b, "To do"), called(&b, "In progress"));
    assert_eq!(save(ANA, json!([])).await, 403);
    assert_eq!(
        save(
            OWNER,
            json!([{ "name": "A" }, { "name": "a ", "done": true }])
        )
        .await,
        400
    );
    assert_eq!(save(OWNER, json!([{ "name": "A" }])).await, 400);
    let swapped = json!([{ "id": doing, "name": "To do" }, { "id": todo, "name": "In progress" }, { "name": "Shipped", "done": true }]);
    assert_eq!(save(OWNER, swapped).await, 200);
    let b = board(&h, OWNER, id(&web)).await;
    let names: Vec<&Value> = b["board"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["name"])
        .collect();
    assert_eq!(names, ["To do", "In progress", "Shipped"]);
    assert_eq!(
        b["board"]["tasks"][0]["column"].as_str().unwrap(),
        called(&b, "Shipped")
    );
    let same = json!([{ "id": doing, "name": "To do", "done": true }, { "id": todo, "name": "In progress" }]);
    assert_eq!(save(OWNER, same).await, 200);
    let b = board(&h, OWNER, id(&web)).await;
    assert_eq!(b["board"]["tasks"][0]["column"], doing);
    h.drop().await;
}

#[tokio::test]
async fn sprints_hold_one_projects_work_and_hand_on_what_is_left() {
    let h = desk().await;
    let web = made(
        &h,
        OWNER,
        "projects",
        json!({ "name": "Website", "code": "WEB", "status": "open" }),
    )
    .await;
    let app = made(
        &h,
        OWNER,
        "projects",
        json!({ "name": "App", "status": "open" }),
    )
    .await;
    let sprint =
        |name: &str, p: &Value| json!({ "name": name, "project": id(p), "status": "planned" });
    assert_eq!(make(&h, ANA, "sprints", sprint("One", &web)).await.0, 403);
    let one = made(&h, OWNER, "sprints", sprint("One", &web)).await;
    let two = made(&h, OWNER, "sprints", sprint("Two", &web)).await;
    let theirs = made(&h, OWNER, "sprints", sprint("One", &app)).await;
    let early = json!({ "name": "Three", "project": id(&web), "status": "active" });
    assert_eq!(make(&h, OWNER, "sprints", early).await.0, 422);

    let task = |title: &str, more: Value| {
        let mut v = json!({ "title": title, "project": id(&web), "status": "open", "sprint": id(&one), "points": 3 });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    assert_eq!(
        make(
            &h,
            ANA,
            "tasks",
            task("X", json!({ "sprint": id(&theirs) }))
        )
        .await
        .0,
        422
    );
    let epic = made(
        &h,
        ANA,
        "tasks",
        task("Shop", json!({ "type": "epic", "sprint": null })),
    )
    .await;
    let left = made(&h, ANA, "tasks", task("Cart", json!({ "epic": id(&epic) }))).await;
    made(
        &h,
        ANA,
        "tasks",
        task("Search", json!({ "status": "done" })),
    )
    .await;
    assert_eq!(
        make(&h, ANA, "tasks", task("Y", json!({ "epic": id(&left) })))
            .await
            .0,
        422
    );

    let step = async |who: &str, s: &Value, what: &str, body: Value| {
        ask(
            &h,
            who,
            "POST",
            &format!("/sprints/{}/{what}", id(s)),
            Some(body),
        )
        .await
    };
    assert_eq!(step(ANA, &one, "start", json!({})).await.0, 403);
    assert_eq!(step(OWNER, &one, "complete", json!({})).await.0, 409);
    let started = step(OWNER, &one, "start", json!({})).await.1;
    assert_eq!(started["sprint"]["status"], "active");
    assert!(started["sprint"]["startDate"].is_string());
    assert_eq!(
        step(OWNER, &two, "start", json!({})).await.0,
        409,
        "one at a time"
    );
    assert_eq!(
        step(OWNER, &one, "complete", json!({ "to": id(&theirs) }))
            .await
            .0,
        422
    );
    let (status, end) = step(OWNER, &one, "complete", json!({ "to": id(&two) })).await;
    assert_eq!((status, end), (200, json!({ "moved": 1, "done": 1 })));
    let b = board(&h, ANA, id(&web)).await;
    let of = |title: &str| {
        b["board"]["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["title"] == title)
            .unwrap()
            .clone()
    };
    assert_eq!(
        (&of("Cart")["sprint"], &of("Search")["sprint"]),
        (&two["id"], &one["id"])
    );
    let kept = b["board"]["sprints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "One")
        .unwrap();
    assert_eq!(
        (&kept["status"], &kept["pointsDone"], &kept["pointsPlanned"]),
        (&json!("completed"), &json!(3), &json!(6))
    );
    assert_eq!(step(OWNER, &two, "start", json!({})).await.0, 200);
    assert_eq!(step(OWNER, &two, "complete", json!({})).await.1["moved"], 1);
    let seen = ask(&h, ANA, "GET", "/tickets/web-1", None).await.1;
    assert_eq!(
        (&seen["task"]["values"]["title"], &seen["parts"][0]["title"]),
        (&json!("Shop"), &json!("Cart"))
    );
    assert_eq!(seen["parts"][0]["sprint"], Value::Null, "the backlog");
    h.drop().await;
}

#[tokio::test]
async fn people_hear_about_their_tasks() {
    let h = desk().await;
    let web = made(
        &h,
        OWNER,
        "projects",
        json!({ "name": "Website", "code": "WEB", "status": "open" }),
    )
    .await;
    let day = |by: i64| civil_from_days(now().div_euclid(DAY) + by);
    let task = json!({ "title": "Cart", "project": id(&web), "status": "open", "assignee": BOB, "reporter": LEE, "dueDate": day(-2) });
    let cart = made(&h, ANA, "tasks", task).await;
    hear(&h).await;
    assert_eq!(
        mails(&h).await,
        [(BOB.to_owned(), "WEB-1: Cart".to_owned())]
    );

    let say = async |who: &str, text: &str| {
        make(
            &h,
            who,
            "comments",
            json!({ "about": "x", "task": id(&cart), "text": text, "author": OWNER }),
        )
        .await
    };
    let (status, said) = say(ANA, "Which colour?").await;
    assert_eq!(
        (status, &said["values"]["author"], &said["values"]["about"]),
        (201, &json!(ANA), &json!("WEB-1"))
    );
    hear(&h).await;
    say(BOB, "Blue.").await;
    hear(&h).await;
    let all = mails(&h).await;
    let to: Vec<&str> = all[1..].iter().map(|m| m.0.as_str()).collect();
    assert_eq!(to, [BOB, LEE, LEE, ANA]);
    // A comment is its author's; an owner may only take it away.
    let path = format!("/m/comments/{}", id(&said));
    let put = |text: &str| {
        Some(json!({ "values": { "about": "x", "task": id(&cart), "text": text }, "version": 1 }))
    };
    assert_eq!(ask(&h, BOB, "PUT", &path, put("Red?")).await.0, 403);
    assert_eq!(ask(&h, OWNER, "PUT", &path, put("Red?")).await.0, 403);
    assert_eq!(
        ask(&h, ANA, "PUT", &path, put("Which one?")).await.1["values"]["author"],
        ANA
    );
    assert_eq!(ask(&h, BOB, "DELETE", &path, None).await.0, 403);
    assert!(ask(&h, OWNER, "DELETE", &path, None).await.0 < 300);
    let seen = ask(&h, ANA, "GET", "/tickets/WEB-1", None).await.1;
    assert_eq!(seen["comments"].as_array().unwrap().len(), 1);

    let share = async |to: Value| {
        ask(
            &h,
            ANA,
            "POST",
            "/tickets/WEB-1/share",
            Some(json!({ "to": to, "note": "Have a look" })),
        )
        .await
    };
    assert_eq!(share(json!([])).await.0, 400);
    assert_eq!(
        share(json!([LEE, LEE, "stranger@y.test"])).await.1["sent"],
        1
    );

    // Late tasks are named every morning, once. The schedule waits for eight o'clock where the person is.
    let zone = crate::tests::noon();
    h.records
        .db
        .collection::<mongodb::bson::Document>("_access")
        .insert_one(
            doc! { "_id": format!("acme|{BOB}"), "org": "acme", "email": BOB, "zone": &zone },
        )
        .await
        .unwrap();
    let before = mails(&h).await.len();
    for _ in 0..2 {
        crate::tickets::remind(&h.records).await.unwrap();
    }
    let now_all = mails(&h).await;
    let expect =
        usize::from(zone != "UTC" || crate::store::now().rem_euclid(DAY) / crate::store::HOUR >= 8);
    assert_eq!(now_all.len(), before + expect);
    if expect == 1 {
        assert_eq!(
            now_all[before],
            (BOB.to_owned(), "1 of your tasks are due".to_owned())
        );
    }

    let b = board(&h, ANA, id(&web)).await;
    let go = json!({ "task": id(&cart), "column": called(&b, "Done") });
    assert_eq!(ask(&h, ANA, "POST", "/board/move", Some(go)).await.0, 200);
    hear(&h).await;
    let end = mails(&h).await;
    let to: Vec<&str> = end[now_all.len()..].iter().map(|m| m.0.as_str()).collect();
    assert_eq!(to, [BOB, LEE]);
    h.drop().await;
}

#[tokio::test]
async fn owners_see_how_projects_are_doing() {
    let h = desk().await;
    let day = |by: i64| civil_from_days(now().div_euclid(DAY) + by);
    let late =
        json!({ "name": "Late", "status": "open", "startDate": day(-20), "endDate": day(-3) });
    let late = made(&h, OWNER, "projects", late).await;
    let calm =
        json!({ "name": "Calm", "status": "open", "startDate": day(-1), "endDate": day(30) });
    let calm = made(&h, OWNER, "projects", calm).await;
    made(
        &h,
        OWNER,
        "projects",
        json!({ "name": "Over", "status": "completed" }),
    )
    .await;
    made(&h, OWNER, "tasks", json!({ "title": "A", "project": id(&late), "status": "open", "type": "bug", "dueDate": day(-5) })).await;
    made(
        &h,
        OWNER,
        "milestones",
        json!({ "name": "Launch", "project": id(&late), "status": "planned", "dueDate": day(-4) }),
    )
    .await;
    made(
        &h,
        OWNER,
        "tasks",
        json!({ "title": "A", "project": id(&calm), "status": "done" }),
    )
    .await;
    let budget = json!({ "kind": "project", "id": id(&calm), "budgetHours": 10 });
    let (status, said) = ask(&h, OWNER, "PUT", "/billing/rates", Some(budget)).await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(ask(&h, ANA, "GET", "/board/health", None).await.0, 403);
    let all = ask(&h, OWNER, "GET", "/board/health", None).await.1;
    let all = all["projects"].as_array().unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(
        (
            &all[0]["name"],
            &all[0]["level"],
            &all[0]["openBugs"],
            &all[0]["late"]
        ),
        (&json!("Late"), &json!("risk"), &json!(1), &json!(1))
    );
    let codes: Vec<&Value> = all[0]["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["code"])
        .collect();
    assert_eq!(codes, ["ended", "milestones", "late"]);
    assert_eq!(
        (
            &all[1]["score"],
            &all[1]["progress"],
            &all[1]["budgetHours"]
        ),
        (&json!(100), &json!(100), &json!(10.0))
    );
    h.drop().await;
}

#[tokio::test]
async fn a_bug_of_tests_becomes_one_ticket() {
    let h = desk().await;
    let shop = json!({ "name": "Shop", "status": "open", "people": ANA });
    let shop = made(&h, OWNER, "projects", shop).await;
    let ask_for = |bug: &str, project: &str, from: &str, who: &str| {
        let values = json!({ "title": "Cart is empty", "project": project, "severity": "critical", "assignee": who,
            "description": "It is", "link": "https://tests.example.com/o/acme/bugs?bug=b1" });
        let data = json!({ "id": bug, "title": "", "values": values, "changed": [], "source": format!("tests.bugs:{bug}") });
        Envelope::new("tests.ticket-requests.created", from, "acme", LEE, 0, data)
    };
    h.send(ask_for("bug-aaaaaa", "shop", "crm", ANA)).await;
    for _ in 0..2 {
        h.send(ask_for("bug-aaaaaa", "shop", "tests", ANA)).await;
    }
    // Bob is not on the project's list, and the name is taken.
    h.send(ask_for("bug-bbbbbb", "Shop", "tests", BOB)).await;
    let find = async |source: &str| {
        let found = h.records.find_by_source("acme", "tasks", source).await;
        found.unwrap().unwrap()
    };
    let first = find("tests.bugs:bug-aaaaaa").await.values;
    assert_eq!(first["project"], shop["id"]);
    assert_eq!(
        (&first["key"], &first["type"], &first["priority"]),
        (&json!("SHOP-1"), &json!("bug"), &json!("highest"))
    );
    assert_eq!(
        (&first["assignee"], &first["reporter"]),
        (&json!(ANA), &json!(LEE))
    );
    assert!(!first["column"].is_null());
    let second = find("tests.bugs:bug-bbbbbb").await.values;
    assert_eq!(second["title"], "Cart is empty (bbbbbb)");
    assert_eq!(second["key"], "SHOP-2");
    assert!(second.get("assignee").is_none_or(Value::is_null));
    // No project of that name: one is made, and no name at all still finds a place.
    h.send(ask_for("bug-cccccc", "Till", "tests", "")).await;
    h.send(ask_for("bug-dddddd", " ", "tests", "")).await;
    let third = find("tests.bugs:bug-cccccc").await.values;
    assert_eq!(third["key"], "TILL-1");
    assert_eq!(find("tests.bugs:bug-dddddd").await.values["key"], "BUGS-1");
}
