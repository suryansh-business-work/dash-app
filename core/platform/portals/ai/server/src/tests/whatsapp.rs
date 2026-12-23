//! WhatsApp flows run for real: a message to the organization's number starts them, the contact's answer goes on
//! where a wait stopped, a message is a queued `flow-messages` record (the Communications portal sends it), and a web
//! address is called from here.

use super::*;
use crate::runs::{STATE, resume};
use mongodb::bson::{Document, doc};

const CHAT: &str = r#"{
  "nodes": [
    { "id": "t", "kind": "trigger", "config": { "keywords": "price, cost", "connection": "c1" } },
    { "id": "hi", "kind": "send_text", "config": { "text": "Hi {{ contact.name }}, what is your budget?" } },
    { "id": "w", "kind": "wait_for_reply", "config": { "timeoutHours": 2 } },
    { "id": "ok", "kind": "condition", "config": { "variable": "reply", "operator": "contains", "value": "5" } },
    { "id": "offer", "kind": "send_whatsapp", "config": { "template": "offer", "language": "en", "params": "{{ reply }}\n{{ contact.name }}" } },
    { "id": "late", "kind": "send_text", "config": { "text": "Still there?" } },
    { "id": "h", "kind": "handover" }
  ],
  "edges": [
    { "from": "t", "exit": "next", "to": "hi" }, { "from": "hi", "exit": "next", "to": "w" },
    { "from": "w", "exit": "reply", "to": "ok" }, { "from": "w", "exit": "timeout", "to": "late" },
    { "from": "ok", "exit": "yes", "to": "offer" }, { "from": "ok", "exit": "no", "to": "h" }
  ]
}"#;

fn inbound(id: &str, over: Value) -> Envelope {
    let mut v = json!({ "channel": "whatsapp", "connection": "c1", "number": "+911111111111", "from": "919876543210",
        "name": "Ravi", "kind": "text", "text": "What is the price?", "at": iso_now() });
    for (k, part) in over.as_object().unwrap() {
        v[k] = part.clone();
    }
    let mut ev = Envelope::new(
        crate::inbound::MESSAGE_IN,
        "integrations",
        ORG,
        "system",
        1,
        json!({ "id": id, "values": v }),
    );
    ev.id = format!("in-{id}");
    ev
}

fn iso_now() -> String {
    crate::util::iso(crate::util::now_ms())
}

fn told(kind: &str, id: &str, values: Value) -> Envelope {
    let data = json!({ "id": id, "values": values });
    Envelope::new(kind, "integrations", ORG, "system", 1, data)
}

impl World {
    async fn chat_flow(&self, over: Value) -> String {
        let mut v = json!({ "name": "Price chat", "channel": "whatsapp", "status": "active", "trigger": "inbound-message", "graph": CHAT, "testMode": false });
        for (k, part) in over.as_object().unwrap() {
            v[k] = part.clone();
        }
        self.seed("flows", v).await
    }

    async fn runs(&self) -> Vec<Value> {
        let all = self.get(&self.admin, "/m/flow-runs?pageSize=50").await.1;
        let mut runs: Vec<Value> = all["items"].as_array().unwrap().clone();
        runs.reverse();
        runs
    }

    /// The messages the flows queued for WhatsApp, oldest first.
    async fn chats(&self) -> Vec<Value> {
        let all = self
            .get(&self.admin, "/m/flow-messages?pageSize=100")
            .await
            .1;
        let mut all: Vec<Value> = all["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["values"].clone())
            .collect();
        all.reverse();
        all
    }

    async fn run_now(&self, run: &Value) -> Value {
        let path = format!("/m/flow-runs/{}", run["id"].as_str().unwrap());
        self.get(&self.admin, &path).await.1["values"].clone()
    }

    async fn knows_offer(&self, status: &str) {
        let values = json!({ "name": "offer", "language": "en", "status": status, "variables": 2 });
        self.h
            .send(told("integrations.templates.created", "tpl1", values))
            .await;
    }
}

#[tokio::test]
async fn a_message_starts_a_flow_and_the_answer_goes_on() {
    let w = world_with_events().await;
    w.chat_flow(json!({})).await;
    w.knows_offer("approved").await;

    // Words and number have to fit.
    w.h.send(inbound("0", json!({ "text": "hello there" })))
        .await;
    w.h.send(inbound(
        "1",
        json!({ "text": "the price?", "connection": "c2" }),
    ))
    .await;
    w.h.send(inbound("2", json!({ "text": "" }))).await;
    w.h.send(inbound("3", json!({ "from": "12" }))).await;
    assert!(w.runs().await.is_empty());

    w.h.send(inbound("4", json!({}))).await;
    let run = w.runs().await[0].clone();
    let waits = w.stands(&run).await;
    assert_eq!(waits["status"], "waiting-reply", "{waits}");
    assert_eq!(
        (&waits["contactPhone"], &waits["channel"]),
        (&json!("+919876543210"), &json!("whatsapp"))
    );
    let said = w.chats().await;
    assert_eq!(
        (&said[0]["recipient"], &said[0]["body"], &said[0]["status"]),
        (
            &json!("+919876543210"),
            &json!("Hi Ravi, what is your budget?"),
            &json!("queued")
        )
    );

    // A message that comes while the run waits is that run's answer.
    w.h.send(inbound("5", json!({ "text": "About 5 dollars" })))
        .await;
    let done = w.run_now(&run).await;
    assert_eq!(done["status"], "completed", "{done}");
    let said = w.chats().await;
    assert_eq!(said.len(), 2);
    assert_eq!(
        (
            &said[1]["template"],
            &said[1]["templateLanguage"],
            &said[1]["body"]
        ),
        (
            &json!("offer"),
            &json!("en"),
            &json!("About 5 dollars\nRavi")
        )
    );
    let steps: Value = serde_json::from_str(done["transcript"].as_str().unwrap()).unwrap();
    assert_eq!(steps[2]["note"], "Waits up to 2 hours for a reply");
    assert_eq!(steps[3]["note"], "Reply: About 5 dollars");
    // The same message told again starts nothing.
    w.h.send(inbound("4", json!({}))).await;
    assert_eq!(w.runs().await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_wait_for_a_reply_gives_up_and_a_stop_ends_the_run() {
    let w = world_with_events().await;
    w.chat_flow(json!({})).await;
    w.h.send(inbound("1", json!({}))).await;
    let run = w.runs().await[0].clone();
    w.stands(&run).await;
    resume(w.h.records.clone()).await.unwrap();
    assert_eq!(
        w.run_now(&run).await["status"],
        "waiting-reply",
        "two hours are not over"
    );
    let states = w.h.records.db.collection::<Document>(STATE);
    states
        .update_many(doc! {}, doc! { "$set": { "due": 1_i64 } })
        .await
        .unwrap();
    resume(w.h.records.clone()).await.unwrap();
    let done = w.run_now(&run).await;
    assert_eq!(done["status"], "completed", "{done}");
    // The contact wrote a few seconds ago: free text is still fine.
    assert_eq!(w.chats().await[1]["body"], "Still there?");
    let steps: Value = serde_json::from_str(done["transcript"].as_str().unwrap()).unwrap();
    assert_eq!(steps[3]["note"], "No reply in time");

    // STOP ends what is running for that number and starts nothing.
    w.h.send(inbound("2", json!({ "text": "price" }))).await;
    let second = w.runs().await[1].clone();
    assert_eq!(w.stands(&second).await["status"], "waiting-reply");
    w.h.send(inbound("3", json!({ "text": " Stop " }))).await;
    let ended = w.run_now(&second).await;
    assert_eq!(ended["status"], "cancelled");
    assert!(ended["error"].as_str().unwrap().contains("asked to stop"));
    assert_eq!(w.runs().await.len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn a_hand_over_leaves_the_contact_to_a_person() {
    let w = world_with_events().await;
    w.chat_flow(json!({})).await;
    w.h.send(inbound("1", json!({}))).await;
    let run = w.runs().await[0].clone();
    w.stands(&run).await;
    w.h.send(inbound("2", json!({ "text": "much less" }))).await;
    let done = w.run_now(&run).await;
    assert_eq!(done["status"], "handed-over", "{done}");
    // For a day nothing answers this contact; another one is served.
    w.h.send(inbound("3", json!({}))).await;
    assert_eq!(w.runs().await.len(), 1);
    w.h.send(inbound("4", json!({ "from": "919800000001" })))
        .await;
    assert_eq!(w.runs().await.len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn flows_that_listen_for_words_come_before_the_ones_that_answer_everything() {
    let w = world_with_events().await;
    let all = r#"{"nodes":[{"id":"t","kind":"trigger"},{"id":"m","kind":"send_text","config":{"text":"Welcome"}}],"edges":[{"from":"t","exit":"next","to":"m"}]}"#;
    w.chat_flow(json!({ "name": "Catch all", "graph": all }))
        .await;
    w.h.send(inbound("1", json!({ "text": "hello" }))).await;
    let run = w.runs().await[0].clone();
    assert_eq!(w.stands(&run).await["status"], "completed");
    w.chat_flow(json!({})).await;
    w.h.send(inbound(
        "2",
        json!({ "from": "919800000002", "text": "the price please" }),
    ))
    .await;
    let titles: Vec<String> = w
        .runs()
        .await
        .iter()
        .map(|r| r["values"]["title"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(titles, ["Catch all with Ravi", "Price chat with Ravi"]);
    w.h.drop().await;
}

#[tokio::test]
async fn a_run_started_by_hand_may_only_send_templates_and_only_approved_ones() {
    let w = world_with_events().await;
    let id = w.chat_flow(json!({ "trigger": "manual" })).await;
    let start =
        |phone: &str| json!({ "contactPhone": phone, "contactName": "Ravi", "text": "price" });
    let path = format!("/flows/{id}/run");
    let (s, e) = w
        .post(&w.admin, &path, json!({ "contactPhone": "12" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(
        e["fields"]["contactPhone"]
            .as_str()
            .unwrap()
            .contains("country code")
    );
    let (s, run) = w.post(&w.admin, &path, start("+91 98765 43210")).await;
    assert_eq!(s, StatusCode::CREATED, "{run}");
    let failed = w.stands(&run).await;
    assert_eq!(failed["status"], "failed");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("within 24 hours"),
        "{failed}"
    );
    assert!(w.chats().await.is_empty());
    let (s, again) = w.post(&w.admin, &path, start("919876543210")).await;
    assert_eq!(s, StatusCode::CREATED, "{again}");

    let only = r#"{"nodes":[{"id":"t","kind":"trigger"},{"id":"o","kind":"send_whatsapp","config":{"template":"offer","params":"{{ nothing }}\n{{ contact.name }}"}}],"edges":[{"from":"t","exit":"next","to":"o"}]}"#;
    let id = w
        .chat_flow(json!({ "trigger": "manual", "graph": only }))
        .await;
    let path = format!("/flows/{id}/run");
    // A value that is not known is left as written: a template value is never empty by accident.
    w.knows_offer("approved").await;
    let (_, run) = w.post(&w.admin, &path, start("919876543212")).await;
    let ended = w.stands(&run).await;
    assert_eq!(ended["status"], "completed", "{ended}");
    assert_eq!(w.chats().await[0]["body"], "{{ nothing }}\nRavi");
    w.h.drop().await;
}

#[tokio::test]
async fn templates_are_checked_before_they_go() {
    let w = world_with_events().await;
    let only = |params: &str| {
        format!(
            r#"{{"nodes":[{{"id":"t","kind":"trigger"}},{{"id":"o","kind":"send_whatsapp","config":{{"template":"offer","params":"{params}"}}}}],"edges":[{{"from":"t","exit":"next","to":"o"}}]}}"#
        )
    };
    let fail = async |w: &World, graph: String, phone: &str| {
        let id = w
            .chat_flow(json!({ "trigger": "manual", "graph": graph }))
            .await;
        let (_, run) = w
            .post(
                &w.admin,
                &format!("/flows/{id}/run"),
                json!({ "contactPhone": phone }),
            )
            .await;
        w.stands(&run).await
    };
    // Nothing is known yet: the template goes as it was typed.
    let typed = fail(&w, only("a"), "919800000011").await;
    assert_eq!(typed["status"], "completed", "{typed}");
    w.knows_offer("pending").await;
    let pending = fail(&w, only("a"), "919800000012").await;
    assert!(
        pending["error"].as_str().unwrap().contains("is pending"),
        "{pending}"
    );
    w.knows_offer("approved").await;
    let other = only("a").replace("\"offer\"", "\"other\"");
    let unknown = fail(&w, other, "919800000014").await;
    assert!(
        unknown["error"]
            .as_str()
            .unwrap()
            .contains("not one of your WhatsApp templates"),
        "{unknown}"
    );
    let blank = r#"{"nodes":[{"id":"t","kind":"trigger"},{"id":"s","kind":"set_variable","config":{"name":"x","value":""}},{"id":"o","kind":"send_whatsapp","config":{"template":"offer","params":"a\n{{ x }}"}}],"edges":[{"from":"t","exit":"next","to":"s"},{"from":"s","exit":"next","to":"o"}]}"#;
    let empty = fail(&w, blank.to_owned(), "919800000015").await;
    assert!(
        empty["error"]
            .as_str()
            .unwrap()
            .contains("Value 2 of the template came out empty"),
        "{empty}"
    );
    // A template taken back is forgotten.
    w.h.send(told("integrations.templates.deleted", "tpl1", json!({})))
        .await;
    w.h.send(told("integrations.templates.deleted", "tpl1", json!({})))
        .await;
    let again = fail(&w, only("a"), "919800000016").await;
    assert_eq!(again["status"], "completed", "{again}");
    w.h.drop().await;
}

/// A local stand-in for the address a flow calls.
async fn serve() -> String {
    use axum::routing::get;
    let app = axum::Router::new()
        .route("/lookup", get(|q: axum::extract::Query<std::collections::HashMap<String, String>>| async move {
            axum::Json(json!({ "plan": "gold", "seats": 12, "ok": true, "who": q.get("name"), "deep": { "x": 1 } }))
        }))
        .route("/plain", get(|| async { "just words" }))
        .route("/down", get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "the database is down") }))
        .route("/echo", axum::routing::post(|body: String| async move { body }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    base
}

#[tokio::test]
async fn a_flow_calls_a_web_address_and_keeps_what_it_says() {
    let w = world_with_events().await;
    *crate::webcall::BASE.lock().unwrap() = Some(serve().await);
    let graph = |url: &str, method: &str, body: &str| {
        format!(
            r#"{{"nodes":[{{"id":"t","kind":"trigger"}},{{"id":"c","kind":"http_request","config":{{"method":"{method}","url":"{url}","body":"{body}","output":"crm"}}}},{{"id":"m","kind":"send_email","config":{{"subject":"Plan {{{{ crm.plan }}}}","text":"{{{{ crm.who }}}} has {{{{ crm.seats }}}} seats ({{{{ crm.status }}}}) {{{{ crm }}}}"}}}}],"edges":[{{"from":"t","exit":"next","to":"c"}},{{"from":"c","exit":"next","to":"m"}}]}}"#
        )
    };
    let go = async |graph: String, email: &str| {
        let id = w.seed("flows", json!({ "name": "Lookup", "channel": "email", "status": "active", "trigger": "manual", "graph": graph })).await;
        let body = json!({ "contactEmail": email, "contactName": "Ravi" });
        let (s, run) = w.post(&w.admin, &format!("/flows/{id}/run"), body).await;
        assert_eq!(s, StatusCode::CREATED, "{run}");
        w.stands(&run).await
    };
    let done = go(
        graph(
            "https://api.example.com/lookup?name={{ contact.name }}",
            "GET",
            "",
        ),
        "a@shop.com",
    )
    .await;
    assert_eq!(done["status"], "completed", "{done}");
    let mail = &w.flow_mails().await[0];
    assert_eq!(mail["subject"], "Plan gold");
    assert!(
        mail["body"]
            .as_str()
            .unwrap()
            .starts_with("Ravi has 12 seats (200) {"),
        "{mail}"
    );
    let steps: Value = serde_json::from_str(done["transcript"].as_str().unwrap()).unwrap();
    assert_eq!(steps[1]["note"], "GET api.example.com answered 200");

    let plain = go(
        graph("https://api.example.com/plain", "GET", ""),
        "b@shop.com",
    )
    .await;
    assert_eq!(plain["status"], "completed", "{plain}");
    assert!(
        w.flow_mails().await[1]["body"]
            .as_str()
            .unwrap()
            .contains("{{ crm.who }}")
    );
    let posted = go(
        graph(
            "https://api.example.com/echo",
            "POST",
            "Hello {{ contact.name }}",
        ),
        "c@shop.com",
    )
    .await;
    assert_eq!(posted["status"], "completed", "{posted}");
    assert!(
        w.flow_mails().await[2]["body"]
            .as_str()
            .unwrap()
            .contains("Hello Ravi")
    );

    let down = go(
        graph("https://api.example.com/down", "GET", ""),
        "d@shop.com",
    )
    .await;
    assert_eq!(down["status"], "failed");
    assert!(
        down["error"]
            .as_str()
            .unwrap()
            .contains("answered 500: the database is down"),
        "{down}"
    );
    for (url, why) in [
        ("http://api.example.com/x", "Only https"),
        ("https://127.0.0.1/x", "not a number"),
        ("https://intranet/x", "not a public address"),
        ("https://db.internal/x", "not a public address"),
        ("https://me:pw@api.example.com/x", "names and passwords"),
        ("nope", "not an address"),
    ] {
        let refused = go(graph(url, "GET", ""), "e@shop.com").await;
        assert_eq!(refused["status"], "failed", "{url}");
        assert!(
            refused["error"].as_str().unwrap().contains(why),
            "{url}: {refused}"
        );
        w.h.records
            .db
            .collection::<Document>(STATE)
            .delete_many(doc! {})
            .await
            .unwrap();
    }
    // A loop of calls stops at ten.
    let around = r#"{"nodes":[{"id":"t","kind":"trigger"},{"id":"c","kind":"http_request","config":{"method":"GET","url":"https://api.example.com/plain"}}],"edges":[{"from":"t","exit":"next","to":"c"},{"from":"c","exit":"next","to":"c"}]}"#;
    let looped = go(around.to_owned(), "f@shop.com").await;
    assert!(
        looped["error"]
            .as_str()
            .unwrap()
            .contains("10 web addresses"),
        "{looped}"
    );
    *crate::webcall::BASE.lock().unwrap() = None;
    w.h.drop().await;
}

#[tokio::test]
async fn a_name_that_leads_nowhere_is_never_called() {
    // Looked up on its own: `call` sends everything to a local server while another test holds `BASE`.
    let said = portal_engine::net::public_addresses("nothing-here.invalid").await;
    assert!(said.err().unwrap().contains("was not found"));
    let said = crate::webcall::call("FETCH ME", "https://api.example.com/", "").await;
    assert!(said.err().unwrap().contains("is not a method"));
}

#[tokio::test]
async fn the_builder_offers_what_is_connected() {
    let w = world_with_events().await;
    w.knows_offer("approved").await;
    w.h.send(told("integrations.numbers.created", "c1", json!({ "channel": "whatsapp", "number": "+911111111111", "label": "Shop line", "connection": "c1" }))).await;
    w.h.send(told(
        "integrations.numbers.created",
        "s1",
        json!({ "channel": "sms", "number": "+911", "label": "Texts", "connection": "s1" }),
    ))
    .await;
    w.h.send(told(
        "integrations.numbers.created",
        "c2",
        json!({ "channel": "whatsapp", "number": "+912", "label": "Old line", "connection": "c2" }),
    ))
    .await;
    w.h.send(told("integrations.numbers.deleted", "c2", json!({})))
        .await;
    let at = json!({ "id": "m1", "values": { "mailbox": "Care@Acme.com", "from": "ravi@shop.com", "automated": true } });
    w.h.send(Envelope::new(
        crate::runs::MAIL_IN,
        "integrations",
        ORG,
        "system",
        1,
        at,
    ))
    .await;
    w.seed("flows", json!({ "name": "Mail", "channel": "email", "trigger": "inbound-email", "graph": r#"{"nodes":[{"id":"t","kind":"trigger","config":{"mailbox":"jobs@acme.com"}}],"edges":[]}"# })).await;
    w.seed("prompts", json!({ "title": "Friendly", "kind": "library", "role": "system", "category": "general", "prompt": "Be kind.", "status": "approved" })).await;
    w.seed("prompts", json!({ "title": "Old", "kind": "library", "role": "system", "category": "general", "prompt": "Be old.", "status": "deprecated" })).await;
    w.seed("prompts", json!({ "title": "Feature", "kind": "feature", "role": "system", "category": "general", "prompt": "x", "status": "approved" })).await;
    assert_eq!(
        w.get(&w.asha, "/flows/options").await.0,
        StatusCode::FORBIDDEN
    );
    let (s, o) = w.get(&w.admin, "/flows/options").await;
    assert_eq!(s, StatusCode::OK, "{o}");
    assert_eq!(
        o["templates"],
        json!([{ "name": "offer", "language": "en", "status": "approved", "variables": 2 }])
    );
    assert_eq!(
        o["numbers"],
        json!([{ "id": "c1", "label": "Shop line", "number": "+911111111111" }])
    );
    assert_eq!(o["mailboxes"], json!(["care@acme.com", "jobs@acme.com"]));
    assert_eq!(o["prompts"].as_array().unwrap().len(), 1);
    assert_eq!(o["prompts"][0]["title"], "Friendly");
    let mut dev = w.h.mcp_as(ORG, "dev@acme.com", false).await;
    let same = dev
        .call("list_ai_flow_options", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(same["numbers"], o["numbers"]);
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_step_may_start_from_a_library_prompt() {
    let w = world_with_events().await;
    let approved = w.seed("prompts", json!({ "title": "Friendly", "kind": "library", "role": "system", "category": "general", "prompt": "Always be kind.", "status": "approved" })).await;
    let old = w.seed("prompts", json!({ "title": "Old", "kind": "library", "role": "system", "category": "general", "prompt": "Be old.", "status": "deprecated" })).await;
    let graph = |id: &str| {
        format!(
            r#"{{"nodes":[{{"id":"t","kind":"trigger"}},{{"id":"a","kind":"ai_compose","config":{{"promptId":"{id}","instruction":"Answer","output":"answer"}}}},{{"id":"m","kind":"send_email","config":{{"subject":"Hi","text":"{{{{ answer }}}}"}}}}],"edges":[{{"from":"t","exit":"next","to":"a"}},{{"from":"a","exit":"next","to":"m"}}]}}"#
        )
    };
    let go = async |id: &str, email: &str| {
        let flow = w.seed("flows", json!({ "name": "Kind", "channel": "email", "status": "active", "trigger": "manual", "graph": graph(id) })).await;
        let (_, run) = w
            .post(
                &w.admin,
                &format!("/flows/{flow}/run"),
                json!({ "contactEmail": email }),
            )
            .await;
        run
    };
    let run = go(&approved, "a@shop.com").await;
    w.h.ai_reply(ORG, Ok("Hello!"), 10).await;
    let sent = w.stands(&run).await;
    assert_eq!(sent["status"], "completed", "{sent}");
    let asked = super::assistant::chat::outbox(&w).await;
    assert!(asked[0].contains("Always be kind."), "{}", asked[0]);
    let gone = go(&old, "b@shop.com").await;
    let failed = w.stands(&gone).await;
    assert!(
        failed["error"].as_str().unwrap().contains("library prompt"),
        "{failed}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn ai_apps_start_a_whatsapp_flow_with_a_number() {
    let w = world_with_events().await;
    let id = w.chat_flow(json!({ "trigger": "manual" })).await;
    let mut dev = w.h.mcp_as(ORG, "dev@acme.com", true).await;
    let call = json!({ "org": ORG, "id": id, "contact_phone": "+91 98765 43210", "contact_name": "Ravi", "reason": "Asked by Ravi", "confirm": true });
    let run = dev.call("run_ai_flow", call).await.unwrap();
    assert_eq!(run["values"]["channel"], "whatsapp", "{run}");
    assert_eq!(run["values"]["contactPhone"], "+919876543210");
    w.h.drop().await;
}

const BOOK: &str = r#"{
  "nodes": [
    { "id": "t", "kind": "trigger", "config": { "keywords": "book" } },
    { "id": "b", "kind": "book_meeting", "config": { "service": "Intro call", "days": 5, "count": 2, "timeoutHours": 1, "email": "{{ contact.email }}" } },
    { "id": "yes", "kind": "send_text", "config": { "text": "See you {{ booking.when }}" } },
    { "id": "no", "kind": "send_text", "config": { "text": "Sorry: {{ booking.error }}" } },
    { "id": "full", "kind": "send_text", "config": { "text": "Nothing free" } }
  ],
  "edges": [
    { "from": "t", "exit": "next", "to": "b" }, { "from": "b", "exit": "booked", "to": "yes" },
    { "from": "b", "exit": "failed", "to": "no" }, { "from": "b", "exit": "none", "to": "full" }
  ]
}"#;

impl World {
    /// The asks the flows sent to Bookings, oldest first.
    async fn asks(&self) -> Vec<Value> {
        let outbox = self
            .h
            .records
            .db
            .collection::<Document>(portal_engine::events::OUTBOX);
        let mut rows = outbox
            .find(doc! { "routingKey": crate::runs::book::ASK })
            .sort(doc! { "createdAt": 1 })
            .await
            .unwrap();
        let mut found: Vec<Document> = Vec::new();
        while rows.advance().await.unwrap() {
            found.push(rows.deserialize_current().unwrap());
        }
        found
            .iter()
            .map(|d| {
                serde_json::from_str::<Value>(d.get_str("body").unwrap()).unwrap()["data"].clone()
            })
            .collect()
    }

    async fn answer(&self, data: Value) {
        let ev = Envelope::new(
            crate::runs::book::ANSWER,
            "bookings",
            ORG,
            "visitor@bookings",
            1,
            data,
        );
        self.h.send(ev).await;
    }
}

#[tokio::test]
async fn a_chat_books_a_meeting_through_bookings() {
    let w = world_with_events().await;
    w.chat_flow(json!({ "name": "Book", "graph": BOOK })).await;
    w.h.send(inbound("1", json!({ "text": "book a call" })))
        .await;
    let run = w.runs().await[0].clone();
    assert_eq!(w.stands(&run).await["status"], "waiting-booking");
    let asks = w.asks().await;
    assert_eq!(asks.len(), 1, "{asks:?}");
    let ask = asks[0].clone();
    assert_eq!(
        (&ask["kind"], &ask["service"], &ask["days"], &ask["count"]),
        (&json!("slots"), &json!("Intro call"), &json!(5), &json!(2))
    );

    // An answer to nobody's ask changes nothing; the right one sends the times.
    w.answer(json!({ "ask": "other", "kind": "slots", "slots": [] }))
        .await;
    w.answer(json!({ "ask": "" })).await;
    let slots = json!([{ "start": "2027-01-04T04:00:00Z", "label": "Mon 4 Jan, 09:30" }, { "start": "2027-01-05T04:30:00Z", "label": "Tue 5 Jan, 10:00" }]);
    w.answer(
        json!({ "ask": ask["ask"], "kind": "slots", "service": "Intro call", "slots": slots }),
    )
    .await;
    assert_eq!(w.run_now(&run).await["status"], "waiting-reply");
    assert_eq!(
        w.chats().await[0]["body"],
        "Reply with the number of the time that suits you:\n1. Mon 4 Jan, 09:30\n2. Tue 5 Jan, 10:00"
    );

    // The contact picks the second; Bookings books it.
    w.h.send(inbound("2", json!({ "text": "2" }))).await;
    let asks = w.asks().await;
    let book = asks[1].clone();
    assert_eq!(
        (&book["kind"], &book["start"], &book["name"], &book["phone"]),
        (
            &json!("book"),
            &json!("2027-01-05T04:30:00Z"),
            &json!("Ravi"),
            &json!("+919876543210")
        )
    );
    assert_eq!(w.run_now(&run).await["status"], "waiting-booking");
    w.answer(
        json!({ "ask": book["ask"], "kind": "book", "booking": "bk1", "when": "Tue 5 Jan, 10:00" }),
    )
    .await;
    let done = w.run_now(&run).await;
    assert_eq!(done["status"], "completed", "{done}");
    assert_eq!(w.chats().await[1]["body"], "See you Tue 5 Jan, 10:00");
    w.h.drop().await;
}

#[tokio::test]
async fn a_booking_step_says_why_it_could_not_book() {
    let w = world_with_events().await;
    w.chat_flow(json!({ "name": "Book", "graph": BOOK })).await;
    let reply =
        |id: &str, from: &str, text: &str| inbound(id, json!({ "from": from, "text": text }));

    // Bookings refuses.
    w.h.send(reply("1", "919800000001", "book")).await;
    let first = w.runs().await[0].clone();
    w.stands(&first).await;
    let ask = w.asks().await[0].clone();
    w.answer(json!({ "ask": ask["ask"], "kind": "slots", "error": "No service called \"Intro call\" is on the booking page." })).await;
    assert_eq!(w.run_now(&first).await["status"], "completed");
    assert_eq!(
        w.chats().await[0]["body"],
        "Sorry: No service called \"Intro call\" is on the booking page."
    );

    // Nothing is free.
    w.h.send(reply("2", "919800000002", "book")).await;
    let second = w.runs().await[1].clone();
    w.stands(&second).await;
    let ask = w.asks().await[1].clone();
    w.answer(json!({ "ask": ask["ask"], "kind": "slots", "service": "Intro call", "slots": [] }))
        .await;
    assert_eq!(w.chats().await[1]["body"], "Nothing free");

    // A reply that is not one of the numbers.
    w.h.send(reply("3", "919800000003", "book")).await;
    let third = w.runs().await[2].clone();
    w.stands(&third).await;
    let ask = w.asks().await[2].clone();
    w.answer(json!({ "ask": ask["ask"], "kind": "slots", "slots": [{ "start": "2027-01-04T04:00:00Z", "label": "Mon 4 Jan, 09:30" }] })).await;
    w.h.send(reply("4", "919800000003", "tomorrow")).await;
    assert_eq!(
        w.chats().await[3]["body"],
        "Sorry: The reply was not one of the numbers offered"
    );

    // Bookings never answers, or the contact never picks.
    w.h.send(reply("5", "919800000005", "book")).await;
    let fifth = w.runs().await[3].clone();
    w.stands(&fifth).await;
    w.h.send(reply("6", "919800000006", "book")).await;
    let sixth = w.runs().await[4].clone();
    w.stands(&sixth).await;
    let ask = w.asks().await[4].clone();
    w.answer(json!({ "ask": ask["ask"], "kind": "slots", "slots": [{ "start": "2027-01-04T04:00:00Z", "label": "Mon 4 Jan, 09:30" }] })).await;
    let states = w.h.records.db.collection::<Document>(STATE);
    states
        .update_many(doc! {}, doc! { "$set": { "due": 1_i64 } })
        .await
        .unwrap();
    resume(w.h.records.clone()).await.unwrap();
    let bodies: Vec<Value> = w.chats().await.iter().map(|c| c["body"].clone()).collect();
    assert!(
        bodies.contains(&json!("Sorry: Bookings did not answer in time")),
        "{bodies:?}"
    );
    assert!(
        bodies.contains(&json!("Sorry: No reply in time")),
        "{bodies:?}"
    );
    w.h.drop().await;
}
