//! The AI agent: its tools and their limits, what it waits for, and that nothing is done twice or behind a person's
//! back.

use super::thinking::{start, with_ai};
use super::*;

/// One turn of the AI.
pub fn turn(tool: &str, args: Value) -> String {
    json!({ "why": format!("Because of {tool}"), "tool": tool, "args": args }).to_string()
}

pub fn lead(city: &str) -> Value {
    json!({ "portal": "CRM", "module": "leads", "action": "update", "record": "l1", "values": { "city": city } })
}

fn agent(config: Value) -> Drawing {
    let mut all = json!({ "goal": "Put the lead in order" });
    all.as_object_mut()
        .unwrap()
        .extend(config.as_object().cloned().unwrap());
    single("agent", all)
}

async fn turns(w: &World, run: &str, answers: &[String]) -> Value {
    let all: Vec<Result<&str, &str>> = answers.iter().map(|a| Ok(a.as_str())).collect();
    with_ai(w, run, &all).await
}

/// The subjects of the messages to this address.
pub async fn mails(w: &World, to: &str) -> Vec<String> {
    let sent = w.sent("workflows.messages.created").await;
    let mine = sent
        .iter()
        .filter(|m| m.data["values"]["recipient"] == to)
        .map(|m| text(&m.data["values"]["subject"]));
    mine.collect()
}

fn log(run: &Value) -> Vec<Value> {
    step(run, "a")["log"].as_array().unwrap().clone()
}

async fn ask_first(w: &World, portals: Value) {
    let mut settings = w.get(CEO, "~/flow-settings").await["settings"].clone();
    settings["askFirst"] = portals;
    w.put(CEO, "~/flow-settings", settings).await;
}

#[tokio::test]
async fn it_changes_records_turn_by_turn_and_can_be_undone() {
    let w = World::new().await;
    let shape = rows(json!({ "city": "Where they are" }));
    let d = agent(json!({ "records": ["crm.leads"], "shape": shape }));
    let run = start(&w, &d).await;
    // A module it may not touch, then the right one.
    let hr = json!({ "portal": "hr", "module": "employees", "action": "create", "values": { "name": "X" } });
    let first = [
        turn("change_record", hr),
        turn("change_record", lead("Goa")),
    ];
    let run = turns(&w, &run, &first).await;
    let id = text(&run["id"]);
    assert_eq!(step(&run, "a")["wait"], "record", "{run}");
    assert!(
        log(&run)[0]["result"]["error"]
            .as_str()
            .unwrap()
            .contains("hr.employees")
    );
    assert_eq!(w.sent("workflows.record-actions.created").await.len(), 1);
    // The answer of another portal, and an answer to an earlier turn, change nothing.
    let mut late = w
        .sent("workflows.record-actions.created")
        .await
        .pop()
        .unwrap();
    assert_eq!(late.data["values"]["portal"], "crm");
    let turn_id = text(&late.data["id"]);
    let step_id = text(&step(&run, "a")["id"]);
    for (from, about) in [("hr", turn_id.as_str()), ("crm", &format!("{step_id}-1"))] {
        let data = json!({ "id": "r", "title": "x", "changed": [], "source": format!("workflows.record-actions:{about}"),
            "values": { "status": "done", "record": "l1" } });
        late = Envelope::new(
            &format!("{from}.record-action-results.created"),
            from,
            "acme",
            CEO,
            1,
            data,
        );
        w.h.send(late.clone()).await;
        assert_eq!(step(&w.after(&id).await, "a")["wait"], "record", "{from}");
    }
    let done = json!({ "status": "done", "record": "l1", "before": { "city": "Pune" }, "after": { "city": "Goa" } });
    w.answer_action(done).await;
    let run = turns(
        &w,
        &id,
        &[turn("finish", json!({ "answer": { "city": "Goa" } }))],
    )
    .await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(run["changes"], 1);
    assert_eq!(run["tokens"], 120);
    let out = &step(&run, "a")["output"];
    assert_eq!(
        (&out["data"]["city"], &out["turns"]),
        (&json!("Goa"), &json!(3))
    );
    assert_eq!(log(&run)[1]["why"], "Because of change_record");
    // Its own change does not start the workflow again.
    let own = event(
        "crm.leads.updated",
        "acme",
        1,
        "l1",
        json!({ "city": "Goa" }),
        json!(["city"]),
    );
    let flow = text(&run["workflow"]);
    assert!(
        crate::runner::own_change(&w.h.records, &flow, &own)
            .await
            .unwrap()
    );
    // Undo puts back what it changed.
    assert_eq!(run["undo"]["updates"][0]["changed"], "crm.leads:l1");
    let back = w
        .post(CEO, &format!("~/flow-runs/{id}/undo"), json!({}))
        .await;
    w.after(&text(&back["id"])).await;
    let asked = w
        .sent("workflows.record-actions.created")
        .await
        .pop()
        .unwrap();
    assert_eq!(asked.data["values"]["values"], json!({ "city": "Pune" }));
    assert_eq!(asked.data["values"]["record"], "l1");
    w.h.drop().await;
}

#[tokio::test]
async fn it_looks_at_records_it_may_read_and_changes_nothing_by_it() {
    let w = World::new().await;
    let d = agent(json!({ "reads": ["crm.leads"], "records": ["crm.leads"] }));
    let run = start(&w, &d).await;
    let hr = json!({ "portal": "hr", "module": "employees", "search": "asha" });
    let find = json!({ "portal": "crm", "module": "leads", "search": "cafe", "filters": { "stage": "new" } });
    let run = turns(
        &w,
        &run,
        &[turn("read_records", hr), turn("read_records", find)],
    )
    .await;
    let id = text(&run["id"]);
    let said = log(&run)[0]["result"]["error"].as_str().unwrap().to_owned();
    assert!(said.contains("may not read hr.employees"), "{said}");
    assert_eq!(step(&run, "a")["wait"], "record", "{run}");
    let ask = w
        .sent("workflows.record-actions.created")
        .await
        .pop()
        .unwrap();
    let v = &ask.data["values"];
    assert_eq!(
        (&v["action"], &v["search"]),
        (&json!("find"), &json!("cafe"))
    );
    assert_eq!(v["values"], json!({ "stage": "new" }));
    let items = json!({ "items": [{ "id": "l1", "name": "Cafe Blue" }], "total": 1 });
    w.answer_action(json!({ "status": "done", "record": "", "before": null, "after": items }))
        .await;
    let run = turns(
        &w,
        &id,
        &[turn(
            "read_records",
            json!({ "portal": "crm", "module": "leads", "record": "l1" }),
        )],
    )
    .await;
    assert_eq!(
        log(&run)[1]["result"]["items"][0]["name"],
        "Cafe Blue",
        "{run}"
    );
    let ask = w
        .sent("workflows.record-actions.created")
        .await
        .pop()
        .unwrap();
    assert_eq!(ask.data["values"]["action"], "get");
    assert_eq!(ask.data["values"]["record"], "l1");
    let refused = json!({ "status": "failed", "error": "This record does not exist." });
    w.answer_action(refused).await;
    let run = turns(
        &w,
        &id,
        &[turn("finish", json!({ "answer": "Nothing to change" }))],
    )
    .await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert!(
        log(&run)[2]["result"]["error"]
            .as_str()
            .unwrap()
            .contains("does not exist")
    );
    // A look is no change: there is nothing to undo.
    assert_eq!(run["changes"], 0);
    assert_eq!(run["undo"]["updates"], json!([]));
    // An agent that may not read has no such tool.
    let none = agent(json!({ "records": ["crm.leads"] }));
    let run = start(&w, &none).await;
    let run = turns(
        &w,
        &run,
        &[turn(
            "read_records",
            json!({ "portal": "crm", "module": "leads" }),
        )],
    )
    .await;
    assert!(
        log(&run)[0]["result"]["error"]
            .as_str()
            .unwrap()
            .contains("Use one of your tools")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_person_allows_what_it_changes_and_sends() {
    let w = World::new().await;
    ask_first(&w, json!(["crm"])).await;
    let d = agent(json!({ "records": ["crm.leads"], "message": true, "approvers": [ASHA] }));
    let run = start(&w, &d).await;
    let run = turns(&w, &run, &[turn("change_record", lead("Goa"))]).await;
    let id = text(&run["id"]);
    // The people named in the step answer its questions, but do not allow changes.
    assert_eq!(w.get(ASHA, "~/flow-approvals").await["items"], json!([]));
    let ask = w.get(ADMIN, "~/flow-approvals").await["items"][0].clone();
    assert_eq!(ask["kind"], "allow");
    assert!(
        text(&ask["message"]).contains("city: Goa") && text(&ask["message"]).contains("Because")
    );
    assert!(w.sent("workflows.record-actions.created").await.is_empty());
    let answer = |ask: &Value| format!("~/flow-approvals/{}", text(&ask["id"]));
    let no = json!({ "choice": "refuse", "comment": "Not him" });
    w.post(ADMIN, &answer(&ask), no).await;
    // It hears the no and tries something else, which is asked about too.
    let mail = json!({ "channel": "email", "to": "sam@cafe.com", "subject": "Hi", "message": "Hello Sam" });
    let run = turns(&w, &id, &[turn("send_message", mail)]).await;
    assert!(
        log(&run)[0]["result"]["error"]
            .as_str()
            .unwrap()
            .contains("Not him"),
        "{run}"
    );
    let ask = w.get(ADMIN, "~/flow-approvals").await["items"][0].clone();
    assert!(text(&ask["message"]).contains("Hello Sam"), "{ask}");
    assert!(mails(&w, "sam@cafe.com").await.is_empty());
    w.post(ADMIN, &answer(&ask), json!({ "choice": "allow" }))
        .await;
    // The next change asks again: a yes is for one action.
    let run = turns(&w, &id, &[turn("change_record", lead("Pune"))]).await;
    assert_eq!(mails(&w, "sam@cafe.com").await.len(), 1);
    assert_eq!(step(&run, "a")["wait"], "allow", "{run}");
    let ask = w.get(ADMIN, "~/flow-approvals").await["items"][0].clone();
    w.post(ADMIN, &answer(&ask), json!({ "choice": "allow" }))
        .await;
    w.after(&id).await;
    assert_eq!(w.sent("workflows.record-actions.created").await.len(), 1);
    w.answer_action(json!({ "status": "failed", "error": "No such lead" }))
        .await;
    let run = turns(&w, &id, &[turn("finish", json!({ "answer": "Gave up" }))]).await;
    assert_eq!(step(&run, "a")["output"]["text"], "Gave up", "{run}");
    assert_eq!(log(&run)[2]["result"]["error"], "No such lead");
    assert_eq!(run["changes"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn it_asks_people_and_tells_the_team() {
    let w = World::new().await;
    let d = agent(json!({ "ask": true, "tell": true, "approvers": [ASHA] }));
    let run = start(&w, &d).await;
    let question = json!({ "question": "Which one?", "answers": ["The red one", "The blue one"] });
    let run = turns(&w, &run, &[turn("ask_person", question)]).await;
    let id = text(&run["id"]);
    assert_eq!(step(&run, "a")["wait"], "approval", "{run}");
    let ask = w.get(ASHA, "~/flow-approvals").await["items"][0].clone();
    assert_eq!(ask["options"][1]["label"], "The blue one");
    let path = format!("~/flow-approvals/{}", text(&ask["id"]));
    w.post(
        ASHA,
        &path,
        json!({ "choice": "answer_2", "comment": "Cheaper" }),
    )
    .await;
    let mail = |to: &str| {
        turn(
            "tell_team",
            json!({ "to": to, "subject": "Blue", "message": "It is blue" }),
        )
    };
    let more = [
        mail("sam@cafe.com"),
        turn("tell_team", json!({ "to": ASHA })),
        mail(""),
        turn("ask_person", json!({ "question": "Sure?" })),
    ];
    let run = turns(&w, &id, &more).await;
    let said: Vec<String> = log(&run).iter().map(|t| t["result"].to_string()).collect();
    assert!(
        said[0].contains("blue one") && said[0].contains("Cheaper"),
        "{said:?}"
    );
    assert!(said[1].contains("not a colleague") && said[2].contains("subject"));
    // Only the last one went out, to the owner.
    let subjects = mails(&w, CEO).await;
    assert_eq!(subjects.iter().filter(|s| *s == "Blue").count(), 1);
    assert!(mails(&w, ASHA).await.iter().all(|s| s != "Blue"));
    // Nobody answers: it hears that and goes on.
    w.skip_time().await;
    let run = turns(&w, &id, &[turn("finish", json!({ "answer": "Blue" }))]).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert!(
        log(&run)[4]["result"]["error"]
            .as_str()
            .unwrap()
            .contains("Nobody")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn it_reads_only_the_addresses_of_the_step() {
    let (base, server) = super::running::server().await;
    let w = World::reaching(Some(base)).await;
    let d = agent(json!({ "sites": ["api.example.com"] }));
    let run = start(&w, &d).await;
    let read = |url: &str| turn("read_web", json!({ "url": url }));
    let answers = [
        read("https://evil.example.org/ok?lead=secret"),
        read("https://api.example.com/ok"),
        turn("change_record", lead("Goa")),
        turn("finish", json!({ "answer": "" })),
        turn("finish", json!({ "answer": "Pune" })),
    ];
    let run = turns(&w, &run, &answers).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    let log = log(&run);
    assert!(log[0]["result"].to_string().contains("api.example.com"));
    assert_eq!(log[1]["result"]["body"]["got"], "", "{log:?}");
    // A tool that was not offered, and an empty answer, are turned down.
    assert!(
        log[2]["result"]
            .to_string()
            .contains("Use one of your tools")
    );
    assert!(log[3]["result"].to_string().contains("empty"));
    server.abort();
    w.h.drop().await;
}

#[tokio::test]
async fn it_ends_when_it_goes_round_or_runs_out_of_turns() {
    let w = World::new().await;
    let same = turn("tell_team", json!({}));
    let run = start(&w, &agent(json!({ "tell": true }))).await;
    let run = turns(&w, &run, &[same.clone(), same.clone(), same.clone()]).await;
    says(&run, "round in circles");
    let run = start(&w, &agent(json!({ "tell": true, "maxTurns": 2 }))).await;
    let run = turns(&w, &run, &[same.clone(), same.clone()]).await;
    says(&run, "not done after 2 turns");
    // A person tries again: it goes on with what it knows, and gets new turns.
    let id = text(&run["id"]);
    w.post(CEO, &format!("~/flow-runs/{id}/retry"), json!({}))
        .await;
    let run = turns(&w, &id, &[turn("finish", json!({ "answer": "Done" }))]).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(log(&run).len(), 4);
    // AI that does not answer fails the step, and its tokens count against the run.
    let run = start(&w, &agent(json!({}))).await;
    says(
        &with_ai(&w, &run, &[Err("No AI provider")]).await,
        "No AI provider",
    );
    let mut d = agent(json!({ "tell": true }));
    d.limits.max_tokens = 30;
    let run = start(&w, &d).await;
    says(&turns(&w, &run, &[same]).await, "token");
    w.h.drop().await;
}

#[tokio::test]
async fn a_test_changes_and_sends_nothing() {
    let w = World::new().await;
    let all = json!({ "records": ["crm.leads"], "tell": true, "message": true, "ask": true });
    let id = w.draft(CEO, "Try", &agent(all)).await;
    let path = format!("~/flows/{id}/run");
    let run = text(&w.post(CEO, &path, json!({ "test": true })).await["id"]);
    let mail = json!({ "channel": "sms", "to": "+44 20 7946 0000", "message": "Hello" });
    let answers = [
        turn("change_record", lead("Goa")),
        turn("send_message", mail),
        turn("tell_team", json!({ "subject": "Hi", "message": "There" })),
        turn("ask_person", json!({ "question": "Sure?" })),
        turn("finish", json!({ "answer": "Ready" })),
    ];
    let run = turns(&w, &run, &answers).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(log(&run)[3]["result"]["answer"], "Yes");
    for kind in ["record-actions", "messages"] {
        let sent = w.sent(&format!("workflows.{kind}.created")).await;
        assert!(sent.is_empty(), "{kind}");
    }
    assert_eq!(w.get(CEO, "~/flow-approvals").await["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn what_it_may_change_is_checked_before_it_goes_live() {
    let w = World::new().await;
    let d = agent(json!({ "records": ["crm", "nope.things", "workflows.runs", "crm.leads"] }));
    let id = w.draft(CEO, "Wide", &d).await;
    let v = w.get(CEO, &format!("~/flows/{id}")).await;
    assert_eq!(v["issues"].as_array().unwrap().len(), 3, "{v}");
    let mut settings = w.get(CEO, "~/flow-settings").await["settings"].clone();
    settings["blocked"] = json!(["crm.leads"]);
    w.put(CEO, "~/flow-settings", settings).await;
    let path = format!("~/flows/{id}/live");
    assert_eq!(w.refused(CEO, Method::POST, &path, json!({})).await.0, 422);
    let v = w.get(CEO, &format!("~/flows/{id}")).await;
    assert_eq!(v["issues"].as_array().unwrap().len(), 4, "{v}");
    w.h.drop().await;
}
