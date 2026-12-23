//! Outside sources: mail, chat, code and tools read through Integrations, kept as entries nobody else can reach.

use super::*;
use crate::outside::{self, ASKS, HEARD, Input, SOURCES, checked, items_of};
use std::future::Future;
use std::time::Duration;

/// What the request said when it went out (kept with its row; the outbox may be emptied at any moment).
async fn sent(h: &Harness, id: &str) -> Value {
    let found = h
        .records
        .db
        .collection::<Document>(ASKS)
        .find_one(doc! { "_id": id })
        .await
        .unwrap()
        .expect("the request");
    serde_json::from_str(found.get_str("asked").unwrap()).unwrap()
}

async fn queued(h: &Harness) -> String {
    loop {
        let row = h
            .records
            .db
            .collection::<Document>(ASKS)
            .find_one(doc! { "status": "queued" })
            .await
            .unwrap();
        if let Some(d) = row {
            return d.get_str("_id").unwrap().to_owned();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// While `work` runs, answers every request the way Integrations would, by what `brain` says of its `{ kind,
/// connection, args }`. Gives back what `work` gave and every request, oldest first.
async fn serve<T>(
    h: &Harness,
    work: impl Future<Output = T>,
    brain: impl Fn(&Value) -> Result<Value, String>,
) -> (T, Vec<Value>) {
    let mut asked = Vec::new();
    let mut work = std::pin::pin!(work);
    let end = tokio::time::Instant::now() + Duration::from_secs(25);
    loop {
        tokio::select! {
            () = tokio::time::sleep_until(end) => {
                let rows: Vec<Document> = h.records.db.collection::<Document>(ASKS).find(doc! {}).await.unwrap().try_collect().await.unwrap();
                panic!("nobody finished in time; asked: {asked:?}; rows: {rows:?}");
            }
            out = &mut work => return (out, asked),
            id = queued(h) => {
                let values = sent(h, &id).await;
                let back = match brain(&values) {
                    Ok(data) => json!({ "kind": values["kind"], "status": "completed", "data": data, "secret": true }),
                    Err(why) => json!({ "kind": values["kind"], "status": "failed", "error": why, "secret": true }),
                };
                asked.push(values);
                let data = json!({ "id": "a1", "title": "Connection answer", "values": back, "changed": [],
                    "source": format!("intel.connection-requests:{id}") });
                h.send(Envelope::new(HEARD, "integrations", ORG, "integrations@events", 1, data)).await;
            }
        }
    }
}

fn input(kind: &str, target: &str) -> Value {
    json!({ "kind": kind, "name": format!("Reads {kind}"), "connection": "", "target": target, "everyHours": 24, "shared": "admins" })
}

fn mails() -> Value {
    json!({ "items": [
        { "id": "m1", "subject": "Invoice 7 is overdue", "from": "raj@vendor.example", "name": "Raj", "to": ["amy@acme.com"],
          "text": "<p>The invoice of the <b>scaffolding</b> is overdue. password: hunter22</p>", "at": 1_760_000_000_000_i64, "automated": false },
        { "id": "m2", "subject": "Newsletter", "from": "no-reply@vendor.example", "name": "", "to": [], "text": "Sale", "automated": true },
        { "id": "m3", "subject": "", "from": "lee@vendor.example", "name": "Lee", "to": [], "text": "Call me back about the roof." },
    ] })
}

impl World {
    async fn add(&self, body: Value) -> Value {
        let (s, c) = self
            .call(&self.amy, Method::POST, "outside", Some(body))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{c}");
        c
    }

    async fn source(&self, id: &str) -> Value {
        let list = self.get(&self.amy, "outside").await;
        list["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("no source {id}"))
    }

    /// Reads a source now and waits until the reading ended; what Integrations was asked.
    async fn read(
        &self,
        id: &str,
        brain: impl Fn(&Value) -> Result<Value, String>,
    ) -> (Value, Vec<Value>) {
        let work = async {
            let (s, c) = self
                .call(&self.amy, Method::POST, &format!("outside/{id}/sync"), None)
                .await;
            assert_eq!(s, StatusCode::OK, "{c}");
            for _ in 0..300 {
                let now = self.source(id).await;
                if now["status"] != "waiting" && now["status"] != "syncing" {
                    return now;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            panic!("still reading");
        };
        serve(&self.h, work, brain).await
    }

    /// Lets the next hand reading happen at once.
    async fn rested(&self, id: &str) {
        self.h
            .records
            .db
            .collection::<Document>(SOURCES)
            .update_one(doc! { "_id": id }, doc! { "$set": { "doneAt": 0_i64 } })
            .await
            .unwrap();
    }
}

#[test]
fn what_integrations_answers_becomes_entries() {
    let at = 5_000;
    let m = items_of("gmail", "Inbox", "x", &mails(), at);
    // The newsletter is automated mail: not read.
    assert_eq!(
        m.iter().map(|i| i.record.as_str()).collect::<Vec<_>>(),
        ["m1", "m3"]
    );
    assert_eq!(m[0].title, "Invoice 7 is overdue");
    assert_eq!(m[0].at, 1_760_000_000_000);
    assert_eq!(m[1].title, "Mail without a subject");
    assert_eq!(m[1].at, at);
    assert_eq!(m[0].fields[0].2, "Raj <raj@vendor.example>");

    let chat = json!({ "items": [
        { "ts": "1760000000.000100", "who": "Asha", "text": "Roof is done", "event": false },
        { "ts": "1760000001.000200", "who": "App", "text": "Asha joined the channel", "event": true },
        { "ts": "1760000002.000300", "who": "Raj", "text": "  " },
    ] });
    let s = items_of("slack", "General", "C0123456789", &chat, at);
    assert_eq!(s.len(), 1);
    assert_eq!(
        (s[0].record.as_str(), s[0].at),
        ("1760000000.000100", 1_760_000_000_000)
    );
    let odd = json!({ "items": [{ "ts": "soon", "who": "Asha", "text": "Hello" }] });
    assert_eq!(
        items_of("slack", "General", "C0123456789", &odd, at)[0].at,
        at
    );

    let issues = json!({ "items": [
        { "number": 7, "title": "Roof leaks", "state": "open", "pull": false, "author": "asha", "body": "Water", "url": "https://git.example/7" },
        { "number": 8, "title": "Fix roof", "state": "open", "pull": true, "author": "raj", "body": "", "url": "" },
    ] });
    let g = items_of("github-issues", "Platform", "dashapp/platform", &issues, at);
    assert_eq!(g[0].title, "#7 Roof leaks");
    assert_eq!(g[0].fields[0].2, "Issue");
    assert_eq!(g[1].fields[0].2, "Pull request");
    let r = items_of(
        "github-readme",
        "Docs",
        "dashapp/platform",
        &json!({ "text": "# Platform" }),
        at,
    );
    assert_eq!(
        (r[0].record.as_str(), r[0].title.as_str()),
        ("readme", "README of dashapp/platform")
    );
    let t = items_of(
        "mcp",
        "Leads",
        "list_leads",
        &json!({ "tool": "list_leads", "text": "3 leads" }),
        at,
    );
    assert_eq!(t[0].title, "Leads: list_leads");
    // Nothing to keep when the answer has no text.
    assert!(items_of("github-readme", "Docs", "a/b", &json!({}), at).is_empty());
    assert!(items_of("gmail", "Inbox", "x", &json!({}), at).is_empty());
}

fn make(kind: &str, name: &str, target: &str) -> Input {
    serde_json::from_value(json!({ "kind": kind, "name": name, "target": target, "everyHours": 6 }))
        .unwrap()
}

#[test]
fn a_source_needs_what_its_kind_needs() {
    let bad = |i: Input, field: &str| {
        let e = checked(&i).unwrap_err();
        assert!(format!("{e:?}").contains(field), "{field}: {e:?}");
    };
    let ok = checked(&make("gmail", "  Inbox ", " label:inbox ")).unwrap();
    assert_eq!(
        (ok.name.as_str(), ok.target.as_str(), ok.shared.as_str()),
        ("Inbox", "label:inbox", "admins")
    );
    bad(make("fax", "Inbox", "x"), "kind");
    bad(make("gmail", "I", "x"), "name");
    bad(make("gmail", "Inbox", ""), "target");
    bad(make("gmail", "Inbox", &"x".repeat(201)), "target");
    bad(make("slack", "Chat", "general"), "target");
    assert!(checked(&make("slack", "Chat", "C0123456789")).is_ok());
    bad(make("github-issues", "Code", "platform"), "target");
    bad(make("github-readme", "Code", "a/b/c"), "target");
    assert!(checked(&make("github-readme", "Code", "dashapp-cloud/platform.rs")).is_ok());
    bad(make("mcp", "Tool", ""), "target");
    let mut i = make("mcp", "Tool", "list_leads");
    i.arguments = "[1]".into();
    bad(i.clone(), "arguments");
    i.arguments = "{\"limit\": 5}".into();
    assert!(checked(&i).is_ok());
    i.arguments = format!("{{\"a\": \"{}\"}}", "x".repeat(2_000));
    bad(i, "arguments");
    // Arguments belong to MCP tools only.
    let mut g = make("gmail", "Inbox", "x");
    g.arguments = "{}".into();
    assert_eq!(checked(&g).unwrap().arguments, "");
    let mut c = make("gmail", "Inbox", "x");
    c.connection = "no spaces".into();
    bad(c, "connection");
    let mut e = make("gmail", "Inbox", "x");
    e.every_hours = 5;
    bad(e, "everyHours");
    let mut s = make("gmail", "Inbox", "x");
    s.shared = "nobody".into();
    bad(s, "shared");
}

#[tokio::test]
async fn a_source_is_read_through_integrations_and_found_by_those_it_is_shared_with() {
    let w = world().await;
    let made = w.add(input("gmail", "label:inbox")).await;
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (&made["status"], &made["on"], &made["count"]),
        (&json!("idle"), &json!(true), &json!(0))
    );

    // Only owners and admins set it up.
    for (method, path, body) in [
        (Method::GET, "outside".to_owned(), None),
        (
            Method::POST,
            "outside".to_owned(),
            Some(input("gmail", "x")),
        ),
        (
            Method::PUT,
            format!("outside/{id}"),
            Some(input("gmail", "x")),
        ),
        (Method::DELETE, format!("outside/{id}"), None),
        (
            Method::PUT,
            format!("outside/{id}/switch"),
            Some(json!({ "on": false })),
        ),
        (Method::POST, format!("outside/{id}/sync"), Some(json!({}))),
        (Method::GET, "outside/channels".to_owned(), None),
    ] {
        let (s, c) = w.call(&w.sam, method, &path, body).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}: {c}");
    }

    let (done, asked) = w.read(&id, |_| Ok(mails())).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!((&done["count"], &done["error"]), (&json!(2), &json!("")));
    assert_eq!(done["runs"].as_array().unwrap().len(), 1);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["kind"], "gmail.search");
    assert_eq!(
        asked[0]["args"],
        json!({ "query": "label:inbox", "limit": 30 })
    );
    assert_eq!(asked[0]["status"], "queued");

    // Owners and admins find it; the keys inside are hidden; a member does not, until it is shared.
    assert_eq!(
        w.finds(&w.amy, "scaffolding").await,
        ["Invoice 7 is overdue"]
    );
    assert!(w.finds(&w.sam, "scaffolding").await.is_empty());
    let found = w.get(&w.amy, "search?q=scaffolding").await;
    assert_eq!(found["results"][0]["portalName"], "Gmail");
    assert_eq!(found["results"][0]["kind"], "Mail");
    let record = w
        .get(&w.amy, &format!("records/outside/gmail/{id}%3Am1"))
        .await;
    let text = record["fields"].to_string();
    assert!(
        text.contains("scaffolding") && !text.contains("hunter22"),
        "{text}"
    );
    let (s, _) = w
        .call(
            &w.sam,
            Method::GET,
            &format!("records/outside/gmail/{id}%3Am1"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let mut shared = input("gmail", "label:inbox");
    shared["shared"] = json!("everyone");
    shared["name"] = json!("Inbox");
    let c = w
        .send(&w.amy, Method::PUT, &format!("outside/{id}"), shared)
        .await;
    assert_eq!(
        (&c["shared"], &c["name"]),
        (&json!("everyone"), &json!("Inbox"))
    );
    assert_eq!(
        w.finds(&w.sam, "scaffolding").await,
        ["Invoice 7 is overdue"]
    );
    let home = w.get(&w.sam, "home").await;
    assert!(
        home["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == "outside" && s["name"] == "Outside sources" && s["records"] == 2)
    );
    // Back to owners and admins: the member loses it at once.
    let mut back = input("gmail", "label:inbox");
    back["name"] = json!("Inbox");
    w.send(&w.amy, Method::PUT, &format!("outside/{id}"), back)
        .await;
    assert!(w.finds(&w.sam, "scaffolding").await.is_empty());

    // Read again right away: too soon. Later, mail that is gone from the source is gone from Intel.
    let (s, _) = w
        .call(
            &w.amy,
            Method::POST,
            &format!("outside/{id}/sync"),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    w.rested(&id).await;
    let (done, _) = w
        .read(&id, |_| Ok(json!({ "items": [{ "id": "m9", "subject": "Quote for tiles", "from": "a@b.example", "text": "Tiles" }] })))
        .await;
    assert_eq!(done["count"], 1);
    assert_eq!(done["runs"].as_array().unwrap().len(), 2);
    assert!(w.finds(&w.amy, "scaffolding").await.is_empty());
    assert_eq!(w.finds(&w.amy, "tiles").await, ["Quote for tiles"]);

    // A refusal is kept with the reading; what was read stays.
    w.rested(&id).await;
    let (done, _) = w
        .read(&id, |_| {
            Err("Turn on reading mail for this connection first.".into())
        })
        .await;
    assert_eq!(done["status"], "failed");
    assert!(
        done["error"]
            .as_str()
            .unwrap()
            .contains("Turn on reading mail")
    );
    assert_eq!(done["runs"][0]["error"], done["error"]);
    assert_eq!(w.finds(&w.amy, "tiles").await, ["Quote for tiles"]);

    // The audit says who did what, never what was read.
    let lines = w.get(&w.amy, "audit").await.to_string();
    for action in ["outside-added", "outside-changed", "outside-read"] {
        assert!(lines.contains(action), "{action}: {lines}");
    }
    assert!(!lines.contains("scaffolding"));
}

#[tokio::test]
async fn chat_code_and_tools_are_read_with_what_each_needs() {
    let w = world().await;
    let slack = w.add(input("slack", "C0123456789")).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut with = input("github-issues", "dashapp-cloud/platform");
    with["connection"] = json!("gh1");
    let issues = w.add(with).await["id"].as_str().unwrap().to_owned();
    let readme = w
        .add(input("github-readme", "dashapp-cloud/platform"))
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut tool = input("mcp", "list_leads");
    tool["arguments"] = json!("{\"limit\": 5}");
    let tool = w.add(tool).await["id"].as_str().unwrap().to_owned();
    let brain = |v: &Value| match v["kind"].as_str().unwrap() {
        "slack.history" => Ok(
            json!({ "items": [{ "ts": "1760000000.000100", "who": "Asha", "text": "The roof tiles arrived" }] }),
        ),
        "github.issues" => Ok(
            json!({ "items": [{ "number": 7, "title": "Gutter leaks", "state": "open", "pull": false, "author": "asha", "body": "Water", "url": "" }] }),
        ),
        "github.readme" => Ok(json!({ "text": "# Platform handbook" })),
        "mcp.call" => {
            Ok(json!({ "tool": "list_leads", "text": "Lead: Blue Hotel", "untrusted": true }))
        }
        other => panic!("{other}"),
    };
    let mut all = Vec::new();
    for id in [&slack, &issues, &readme, &tool] {
        let (done, asked) = w.read(id, brain).await;
        assert_eq!(done["status"], "done", "{done}");
        assert_eq!(done["count"], 1);
        all.extend(asked);
    }
    assert_eq!(all[0]["args"], json!({ "channel": "C0123456789" }));
    assert_eq!(
        (&all[1]["connection"], &all[1]["args"]),
        (
            &json!("gh1"),
            &json!({ "owner": "dashapp-cloud", "repo": "platform" })
        )
    );
    assert_eq!(
        all[3]["args"],
        json!({ "tool": "list_leads", "arguments": { "limit": 5 } })
    );
    for (q, title, place, kind) in [
        ("tiles", "The roof tiles arrived", "Slack", "Chat message"),
        ("gutter", "#7 Gutter leaks", "GitHub", "Code page"),
        (
            "handbook",
            "README of dashapp-cloud/platform",
            "GitHub",
            "Code page",
        ),
        (
            "hotel",
            "Reads mcp: list_leads",
            "an outside MCP server",
            "Tool answer",
        ),
    ] {
        let r = w.get(&w.amy, &format!("search?q={q}")).await;
        let first = &r["results"][0];
        assert_eq!(
            (
                first["title"].as_str(),
                first["portalName"].as_str(),
                first["kind"].as_str()
            ),
            (Some(title), Some(place), Some(kind)),
            "{q}: {r}"
        );
    }
    // What a person asks Intel can name only some sources; the outside ones are among those a person may use.
    let narrow = w.get(&w.amy, "search?q=tiles&portals=crm").await;
    assert!(narrow["results"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn the_channels_of_the_workspace_are_asked_for_and_private_ones_left_out() {
    let w = world().await;
    let work = async {
        let first = w.get(&w.amy, "outside/channels?connection=sl1").await;
        let second = w.get(&w.amy, "outside/channels").await;
        (first, second)
    };
    let ((first, _), asked) = serve(&w.h, work, |v| {
        assert_eq!(v["kind"], "slack.channels");
        Ok(json!({ "team": "Acme", "channels": [
            { "id": "C0123456789", "name": "general", "private": false, "member": true },
            { "id": "C0000000000", "name": "board", "private": true, "member": true },
        ] }))
    })
    .await;
    assert_eq!(first["team"], "Acme");
    assert_eq!(
        first["channels"],
        json!([{ "id": "C0123456789", "name": "general" }])
    );
    assert_eq!(asked[0]["connection"], "sl1");
    assert_eq!(asked[1]["connection"], "");
    // Integrations refusing is said as it is.
    let work = async { w.call(&w.amy, Method::GET, "outside/channels", None).await };
    let ((s, e), _) = serve(&w.h, work, |_| Err("Connect Slack first.".into())).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert!(
        e["error"]
            .as_str()
            .unwrap()
            .contains("Connect Slack first."),
        "{e}"
    );
}

#[tokio::test]
async fn a_source_is_changed_switched_and_deleted_with_what_it_read() {
    let w = world().await;
    let id = w.add(input("gmail", "label:inbox")).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (done, _) = w.read(&id, |_| Ok(mails())).await;
    assert_eq!(done["count"], 2);
    assert_eq!(w.finds(&w.amy, "scaffolding").await.len(), 1);

    // What it reads cannot change; an unknown source is not found.
    let (s, _) = w
        .call(
            &w.amy,
            Method::PUT,
            &format!("outside/{id}"),
            Some(input("slack", "C0123456789")),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = w
        .call(
            &w.amy,
            Method::PUT,
            "outside/nope",
            Some(input("gmail", "x")),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, c) = w
        .call(
            &w.amy,
            Method::POST,
            "outside",
            Some(json!({ "kind": "gmail", "name": "x", "target": "x", "bogus": 1 })),
        )
        .await;
    assert!(s.is_client_error(), "{c}");

    // Off: its entries leave the index at once, and it is not read.
    let off = w
        .send(
            &w.amy,
            Method::PUT,
            &format!("outside/{id}/switch"),
            json!({ "on": false }),
        )
        .await;
    assert_eq!(
        (&off["on"], &off["status"], &off["count"]),
        (&json!(false), &json!("idle"), &json!(0))
    );
    assert!(w.finds(&w.amy, "scaffolding").await.is_empty());
    let (s, c) = w
        .call(
            &w.amy,
            Method::POST,
            &format!("outside/{id}/sync"),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{c}");
    let on = w
        .send(
            &w.amy,
            Method::PUT,
            &format!("outside/{id}/switch"),
            json!({ "on": true }),
        )
        .await;
    assert_eq!(on["on"], true);
    w.rested(&id).await;
    let (done, _) = w.read(&id, |_| Ok(mails())).await;
    assert_eq!(done["count"], 2);

    // Deleted: the source and every entry go.
    let gone = w
        .send(&w.amy, Method::DELETE, &format!("outside/{id}"), json!({}))
        .await;
    assert_eq!(gone["removed"], 2);
    assert!(w.finds(&w.amy, "scaffolding").await.is_empty());
    assert!(
        w.get(&w.amy, "outside").await["sources"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let left = index::docs(&w.h.records.db)
        .count_documents(doc! { "portal": "outside" })
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn an_organization_has_at_most_twenty_sources() {
    let w = world().await;
    for n in 0..20 {
        w.add(input("gmail", &format!("label:l{n}"))).await;
    }
    let (s, c) = w
        .call(&w.amy, Method::POST, "outside", Some(input("gmail", "x")))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{c}");
    assert!(c.to_string().contains("at most 20"));
}

#[tokio::test]
async fn the_schedule_reads_what_is_due_and_does_not_hammer_what_failed() {
    let w = world().await;
    let due = w.add(input("gmail", "label:inbox")).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let fresh = w.add(input("gmail", "label:fresh")).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let failed = w.add(input("gmail", "label:failed")).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let by_hand = w
        .add({
            let mut v = input("gmail", "label:hand");
            v["everyHours"] = json!(0);
            v
        })
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let off = w.add(input("gmail", "label:off")).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.send(
        &w.amy,
        Method::PUT,
        &format!("outside/{off}/switch"),
        json!({ "on": false }),
    )
    .await;
    let now = outside::now();
    let set = |id: &str, set: Document| {
        let coll = w.h.records.db.collection::<Document>(SOURCES);
        let id = id.to_owned();
        async move {
            coll.update_one(doc! { "_id": id }, doc! { "$set": set })
                .await
                .unwrap();
        }
    };
    set(
        &due,
        doc! { "status": "done", "doneAt": now - 25 * 3_600_000 },
    )
    .await;
    set(&fresh, doc! { "status": "done", "doneAt": now - 3_600_000 }).await;
    set(
        &failed,
        doc! { "status": "failed", "startedAt": now - 600_000, "doneAt": 0_i64 },
    )
    .await;
    set(&by_hand, doc! { "status": "done", "doneAt": 1_i64 }).await;
    let records = w.h.records.clone();
    let ((), asked) = serve(&w.h, async { outside::due(records).await.unwrap() }, |_| {
        Ok(mails())
    })
    .await;
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["args"]["query"], "label:inbox");
    assert_eq!(w.source(&due).await["count"], 2);
    assert_eq!(w.source(&fresh).await["status"], "done");
    // An hour after it failed it is tried again.
    set(&failed, doc! { "startedAt": now - 2 * 3_600_000 }).await;
    let records = w.h.records.clone();
    let ((), asked) = serve(&w.h, async { outside::due(records).await.unwrap() }, |_| {
        Err("Still no.".into())
    })
    .await;
    assert_eq!(asked.len(), 1);
    assert_eq!(w.source(&failed).await["error"], "Still no.");
}

#[tokio::test]
async fn answers_that_are_not_for_intel_change_nothing() {
    let w = world().await;
    let id = w.add(input("gmail", "x")).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let asks = w.h.records.db.collection::<Document>(ASKS);
    asks.insert_one(doc! { "_id": "q1", "orgId": ORG, "status": "queued", "at": mongodb::bson::DateTime::now() }).await.unwrap();
    let answer = |source: &str, org: &str, kind: &str| {
        let data = json!({ "id": "a", "title": "", "values": { "status": "completed", "data": {} }, "changed": [], "source": source });
        Envelope::new(kind, "integrations", org, "integrations@events", 1, data)
    };
    for ev in [
        answer("tech.connection-requests:q1", ORG, HEARD),
        answer("intel.connection-requests:q1", "other", HEARD),
        answer(
            "intel.connection-requests:q1",
            ORG,
            "integrations.alerts.created",
        ),
        answer("someone", ORG, HEARD),
    ] {
        outside::LINE.heard(&w.h.records, &ev).await.unwrap();
    }
    let row = asks.find_one(doc! { "_id": "q1" }).await.unwrap().unwrap();
    assert_eq!(row.get_str("status").unwrap(), "queued");
    outside::LINE
        .heard(
            &w.h.records,
            &answer("intel.connection-requests:q1", ORG, HEARD),
        )
        .await
        .unwrap();
    let row = asks.find_one(doc! { "_id": "q1" }).await.unwrap().unwrap();
    assert_eq!(row.get_str("status").unwrap(), "answered");
    // The organization is deleted: its sources go too.
    let mut gone = Envelope::new(
        "superadmin.org.deleted",
        "superadmin",
        ORG,
        "root",
        0,
        json!({ "slug": ORG }),
    );
    gone.occurred_at = "2026-05-01T10:00:09.000Z".into();
    w.h.send(gone).await;
    let left =
        w.h.records
            .db
            .collection::<Document>(SOURCES)
            .count_documents(doc! { "_id": &id })
            .await
            .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn ai_clients_set_up_and_read_outside_sources_as_owners_and_admins() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let look = |who: &str, rest: Value| {
        let mut v = rest;
        v["org"] = json!(ORG);
        v["person"] = json!(who);
        v
    };
    let args = |who: &str, rest: Value| {
        let mut v = look(who, rest);
        v["reason"] = json!("a test");
        v
    };
    let sure = |who: &str, rest: Value| {
        let mut v = args(who, rest);
        v["confirm"] = json!(true);
        v
    };
    for (name, body) in [
        ("list_outside_sources", look(SAM, json!({}))),
        ("list_outside_slack_channels", look(SAM, json!({}))),
        (
            "save_outside_source",
            args(
                SAM,
                json!({ "kind": "gmail", "name": "Inbox", "target": "x" }),
            ),
        ),
        ("read_outside_source", args(SAM, json!({ "id": "x" }))),
        (
            "switch_outside_source",
            sure(SAM, json!({ "id": "x", "on": false })),
        ),
        ("delete_outside_source", sure(SAM, json!({ "id": "x" }))),
    ] {
        let e = mcp.call(name, body).await.unwrap_err();
        assert!(e.contains("owners and admins"), "{name}: {e}");
    }
    let made = mcp
        .call("save_outside_source", args(AMY, json!({ "kind": "gmail", "name": "Inbox", "target": "label:inbox", "everyHours": 6, "shared": "everyone" })))
        .await
        .unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    let changed = mcp
        .call(
            "save_outside_source",
            args(
                AMY,
                json!({ "id": id, "kind": "gmail", "name": "Inbox 2", "target": "label:inbox" }),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        (&changed["name"], &changed["everyHours"]),
        (&json!("Inbox 2"), &json!(0))
    );
    let listed = mcp
        .call("list_outside_sources", look(AMY, json!({})))
        .await
        .unwrap();
    assert_eq!(listed["sources"].as_array().unwrap().len(), 1);
    assert_eq!(listed["kinds"].as_array().unwrap().len(), 5);
    let work = async {
        let started = mcp
            .call("read_outside_source", args(AMY, json!({ "id": id })))
            .await
            .unwrap();
        assert!(["waiting", "syncing"].contains(&started["status"].as_str().unwrap()));
        for _ in 0..300 {
            if w.source(&id).await["status"] == "done" {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("still reading");
    };
    serve(&w.h, work, |_| Ok(mails())).await;
    assert_eq!(w.finds(&w.amy, "scaffolding").await.len(), 1);
    let off = mcp
        .call(
            "switch_outside_source",
            sure(AMY, json!({ "id": id, "on": false })),
        )
        .await
        .unwrap();
    assert_eq!(off["on"], false);
    let work = async {
        mcp.call(
            "list_outside_slack_channels",
            look(AMY, json!({ "connection": "sl1" })),
        )
        .await
        .unwrap()
    };
    let (c, _) = serve(&w.h, work, |_| Ok(json!({ "team": "Acme", "channels": [{ "id": "C0123456789", "name": "general", "private": false }] }))).await;
    assert_eq!(c["channels"][0]["name"], "general");
    let gone = mcp
        .call("delete_outside_source", sure(AMY, json!({ "id": id })))
        .await
        .unwrap();
    assert_eq!(gone["id"], id);
}
