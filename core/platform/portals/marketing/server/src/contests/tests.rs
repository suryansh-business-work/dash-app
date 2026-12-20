//! Contests end to end: who may do what, what people on the public page can and cannot do, and who wins.

use super::play::{Answer, Entry, initials};
use super::results::{self, best, place_of};
use super::{Contest, Question, Row, get, store};
use crate::tests::{ORG, World, world, world_of};
use crate::util::{DAY_MS, instant, now_ms, parse_instant};
use axum::http::{Method, StatusCode as S};
use mongodb::bson::{Document, doc};
use portal_engine::testing::said;
use serde_json::{Value, json};

const LIST: &str = "/contests";
const NOTICE: &str = super::play::MAIL_EVENT;

/// A quiz of two questions; `more` replaces or adds details.
pub fn quiz(more: Value) -> Value {
    let mut c = json!({
        "name": "Tea quiz", "about": "How well do you know tea?", "consent": "I agree to the rules.",
        "questions": [
            { "text": "Where is Assam?", "options": [{ "text": "India" }, { "text": "Peru" }], "correct": 0, "points": 10,
              "explain": "A state in the north-east." },
            { "text": "Best water?", "options": [{ "text": "60 °C" }, { "text": "95 °C" }], "correct": 1, "points": 5 },
        ],
        "rewards": [{ "from": 1, "to": 1, "title": "A teapot" }, { "from": 2, "to": 3, "title": "A cup" }],
        "checkEmail": false,
    });
    for (k, v) in more.as_object().unwrap() {
        c[k] = v.clone();
    }
    c
}

impl World {
    /// A draft of the owner; its id.
    pub async fn contest(&self, c: Value) -> String {
        let made = self
            .ok(
                &self.owner,
                Method::POST,
                LIST,
                Some(json!({ "contest": c })),
            )
            .await;
        made["id"].as_str().unwrap().to_owned()
    }

    pub async fn contest_do(&self, id: &str, action: &str) -> Value {
        self.ok(
            &self.owner,
            Method::POST,
            &format!("{LIST}/{id}/{action}"),
            None,
        )
        .await
    }

    pub async fn live_contest(&self, c: Value) -> String {
        let id = self.contest(c).await;
        assert_eq!(self.contest_do(&id, "start").await["state"], "live");
        id
    }

    /// Somebody on the public page, each from an address of their own.
    pub async fn visit(&self, path: &str, body: Value) -> (S, Value) {
        let n = uuid::Uuid::new_v4().into_bytes();
        let ip = format!("10.{}.{}.{}", n[0], n[1], n[2]);
        let path = format!("/api/p/{ORG}{path}");
        self.h
            .call_with(
                Method::POST,
                &path,
                Some(body),
                None,
                &[("x-real-ip", ip.as_str())],
            )
            .await
    }

    async fn can(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.visit(path, body).await;
        assert_eq!(s, S::OK, "{path}: {v}");
        v
    }

    async fn cannot(&self, path: &str, body: Value, status: S) -> Value {
        let (s, v) = self.visit(path, body).await;
        assert_eq!(s, status, "{path}: {v}");
        v
    }

    async fn page(&self, path: &str) -> Value {
        let (s, v) = self.h.get(&format!("/api/p/{ORG}{path}")).await;
        assert_eq!(s, S::OK, "{path}: {v}");
        v
    }

    /// Enters a contest that checks no addresses; the token of the browser.
    async fn join(&self, id: &str, name: &str, email: &str) -> String {
        let body = json!({ "name": name, "email": email, "consent": true });
        let got = self.can(&format!("{LIST}/{id}/enter"), body).await;
        got["token"]
            .as_str()
            .unwrap_or_else(|| panic!("no token: {got}"))
            .to_owned()
    }

    async fn reply(&self, id: &str, token: &str, question: &str, pick: &str) -> Value {
        let body = json!({ "token": token, "question": question, "pick": pick });
        self.can(&format!("{LIST}/{id}/answer"), body).await
    }

    /// The emails that went out, as (kind, address, body).
    async fn mails(&self) -> Vec<(String, String, String)> {
        let get = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let all = self.h.told(NOTICE).await;
        all.iter()
            .map(|v| (get(v, "kind"), get(v, "email"), get(v, "body")))
            .collect()
    }

    /// Somebody who is done, kept without playing.
    async fn played(&self, contest: &str, email: &str, score: i64, last: i64, took: i64) -> String {
        let e = Entry {
            contest: contest.into(),
            email: email.into(),
            name: email.split('@').next().unwrap().into(),
            shown: initials(email),
            confirmed: true,
            done: true,
            score,
            last,
            took,
            started: last - took,
            answers: [(
                "q1".to_owned(),
                Answer {
                    pick: "o1".into(),
                    ..Answer::default()
                },
            )]
            .into(),
            ..Entry::default()
        };
        store::add(&self.h.records, ORG, e, "test")
            .await
            .unwrap()
            .id
    }

    async fn publish(&self, about: &str, reason: &str) -> Value {
        let body = json!({ "about": about, "reason": reason });
        self.ok(
            &self.owner,
            Method::POST,
            "/contest-results/publish",
            Some(body),
        )
        .await
    }
}

fn code_in(body: &str) -> String {
    let digits = |w: &&str| w.len() == 6 && w.bytes().all(|b| b.is_ascii_digit());
    body.split(|c: char| !c.is_ascii_alphanumeric())
        .find(digits)
        .expect("a code")
        .to_owned()
}

fn names(rows: &Value) -> Vec<String> {
    let name = |r: &Value| format!("{} {}", r["rank"], r["name"].as_str().unwrap());
    rows.as_array().unwrap().iter().map(name).collect()
}

// ---- Rules ----

#[test]
fn dates_and_actions_decide_the_state() {
    let at = |s: &str| parse_instant(s).unwrap();
    let mut c = Contest {
        status: "on".into(),
        starts_at: "2026-03-01T00:00:00Z".into(),
        ends_at: "2026-03-08T00:00:00Z".into(),
        ..Contest::default()
    };
    assert_eq!(c.state(at("2026-02-01T00:00:00Z")), "scheduled");
    assert_eq!(c.state(at("2026-03-02T00:00:00Z")), "live");
    assert_eq!(c.state(at("2026-03-08T00:00:00Z")), "ended");
    c.status = "paused".into();
    assert_eq!(c.state(at("2026-03-02T00:00:00Z")), "paused");
    assert_eq!(c.state(at("2026-03-09T00:00:00Z")), "ended");
    for (status, open) in [
        ("draft", false),
        ("waiting", false),
        ("cancelled", false),
        ("archived", false),
        ("ended", true),
    ] {
        c.status = status.into();
        assert_eq!(c.open(at("2026-03-02T00:00:00Z")), open, "{status}");
    }
    assert_eq!(initials("  asha  devi rao das "), "A. D. R.");
    assert_eq!(initials(" - "), "Somebody");
}

#[test]
fn questions_and_options_get_ids_of_their_own() {
    let q = |id: &str| Question {
        id: id.into(),
        text: " Why? ".into(),
        ..Question::default()
    };
    let c = Contest {
        questions: vec![q("q2"), q(""), q("q2"), q("no id!")],
        ..Contest::default()
    }
    .tidy();
    let ids: Vec<&str> = c.questions.iter().map(|q| q.id.as_str()).collect();
    assert_eq!(ids, ["q2", "q1", "q3", "q4"]);
    assert_eq!(c.questions[0].text, "Why?");
}

#[tokio::test]
async fn what_is_wrong_is_said_at_its_field() {
    let w = world().await;
    let bad = json!({ "contest": {
        "name": "", "about": "x".repeat(2001), "rules": "x".repeat(10_001), "kind": "quiz", "startsAt": "soon", "endsAt": "later",
        "scale": 11, "winner": "options", "winners": 0, "tie": "nobody", "drawFrom": 101, "rewards": [{ "from": 2, "to": 1, "title": "x" }],
        "results": "x", "reveal": "x", "news": "x".repeat(401), "maxEntries": -1, "thanks": "x".repeat(501),
    } });
    let e = w
        .refused(
            &w.member,
            Method::POST,
            LIST,
            Some(bad),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    for k in [
        "name",
        "about",
        "rules",
        "startsAt",
        "endsAt",
        "questions",
        "scale",
        "winner",
        "winners",
        "tie",
        "drawFrom",
        "rewards",
        "results",
        "reveal",
        "consent",
        "news",
        "maxEntries",
        "thanks",
    ] {
        assert!(e["fields"][k].is_string(), "{k}: {e}");
    }
    let two = json!([{ "text": "A" }, { "text": "B" }]);
    let says = async |more: Value| {
        let body = json!({ "contest": quiz(more) });
        let e = w
            .refused(
                &w.owner,
                Method::POST,
                LIST,
                Some(body),
                S::UNPROCESSABLE_ENTITY,
            )
            .await;
        e["fields"].to_string()
    };
    for (question, part) in [
        (json!({ "text": "" }), "Write each question"),
        (
            json!({ "text": "Q", "options": [{ "text": "A" }] }),
            "2 to 50 options",
        ),
        (
            json!({ "text": "Q", "options": [{ "text": "A" }, { "text": "" }] }),
            "Write each option",
        ),
        (
            json!({ "text": "Q", "options": [{ "text": "A" }, { "text": "B", "image": "http://x.example/a.png" }] }),
            "https://",
        ),
        (
            json!({ "text": "Q", "options": two, "correct": 2 }),
            "Mark the right answer",
        ),
        (
            json!({ "text": "Q", "options": two, "points": 0 }),
            "1 to 1,000",
        ),
        (
            json!({ "text": "Q", "options": two, "points": 5, "explain": "x".repeat(501) }),
            "explanation",
        ),
    ] {
        let e = says(json!({ "questions": [question] })).await;
        assert!(e.contains(part), "{part}: {e}");
    }
    let e =
        says(json!({ "startsAt": "2026-02-02T00:00:00Z", "endsAt": "2026-02-01T00:00:00Z" })).await;
    assert!(e.contains("end after"), "{e}");
    assert!(
        says(json!({ "kind": "race" }))
            .await
            .contains("Pick what it is")
    );
    assert!(
        says(json!({ "rewards": [{ "from": 1, "to": 1, "title": "" }] }))
            .await
            .contains("Name each reward")
    );
}

// ---- The life of a contest ----

#[tokio::test]
async fn members_write_drafts_and_owners_open_them() {
    let w = world_of(true).await;
    let made = w
        .ok(
            &w.member,
            Method::POST,
            LIST,
            Some(json!({ "contest": quiz(json!({})) })),
        )
        .await;
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (&made["state"], &made["can"]),
        (&json!("draft"), &json!(["start", "cancel"]))
    );
    let path = format!("{LIST}/{id}");
    w.refused(
        &w.member,
        Method::POST,
        &format!("{path}/start"),
        None,
        S::FORBIDDEN,
    )
    .await;
    let (s, _) = w.h.get(&format!("/api/p/{ORG}{path}")).await;
    assert_eq!(s, S::NOT_FOUND, "nobody sees a draft");

    // A member asks; nothing changes while it waits.
    let edit = |more: Value, rev: &Value| Some(json!({ "contest": quiz(more), "rev": rev }));
    let ask = format!("{path}/ask");
    let asked = w
        .ok(
            &w.member,
            Method::POST,
            &ask,
            Some(json!({ "note": "For Monday" })),
        )
        .await;
    assert_eq!(asked["state"], "waiting");
    w.refused(
        &w.member,
        Method::PUT,
        &path,
        edit(json!({}), &asked["rev"]),
        S::CONFLICT,
    )
    .await;
    w.refused(&w.owner, Method::POST, &ask, Some(json!({})), S::CONFLICT)
        .await;
    for action in ["pause", "remove"] {
        w.refused(
            &w.owner,
            Method::POST,
            &format!("{path}/{action}"),
            None,
            S::CONFLICT,
        )
        .await;
    }
    let request = async |status: &str| {
        let all =
            w.h.records
                .all(ORG, "approvals", &serde_json::Map::new())
                .await
                .unwrap();
        let with = |a: &&portal_engine::records::RecordView| a.values["status"] == status;
        all.iter().find(with).unwrap().clone()
    };
    let a = request("pending").await;
    assert_eq!(
        (&a.values["kind"], &a.values["work"]),
        (&json!("contest"), &json!(id))
    );
    assert!(a.values["details"].as_str().unwrap().contains("For Monday"));
    let decide = async |id: &str, decision: &str| {
        let body = json!({ "decision": decision, "note": "Add a date" });
        w.ok(
            &w.owner,
            Method::POST,
            &format!("/approvals/{id}/decide"),
            Some(body),
        )
        .await
    };
    let d = decide(&a.id, "changes-requested").await;
    assert_eq!(d["work"]["state"], "draft");

    // Planned, taken back, opened by the yes to a second request.
    let later = json!({ "startsAt": instant(now_ms() + DAY_MS) });
    let saved = w
        .ok(
            &w.member,
            Method::PUT,
            &path,
            edit(later, &d["work"]["rev"]),
        )
        .await;
    w.refused(
        &w.member,
        Method::PUT,
        &path,
        edit(json!({}), &json!(1)),
        S::CONFLICT,
    )
    .await;
    w.ok(&w.member, Method::POST, &ask, Some(json!({}))).await;
    let d = decide(&request("pending").await.id, "approved").await;
    assert_eq!(
        (&d["work"]["state"], &d["approval"]["values"]["status"]),
        (&json!("scheduled"), &json!("approved"))
    );
    w.refused(
        &w.member,
        Method::PUT,
        &path,
        edit(json!({}), &saved["rev"]),
        S::FORBIDDEN,
    )
    .await;
    assert_eq!(
        w.page(&path).await["contest"]["questions"],
        Value::Null,
        "no questions before it opens"
    );
    w.cannot(
        &format!("{path}/enter"),
        json!({ "name": "A", "email": "a@example.com", "consent": true }),
        S::CONFLICT,
    )
    .await;
    assert_eq!(w.contest_do(&id, "recall").await["state"], "draft");
    let now = w.ok(&w.owner, Method::GET, &path, None).await;
    w.ok(
        &w.owner,
        Method::PUT,
        &path,
        edit(json!({}), &now["contest"]["rev"]),
    )
    .await;

    for (action, state) in [
        ("start", "live"),
        ("pause", "paused"),
        ("resume", "live"),
        ("end", "ended"),
        ("archive", "archived"),
    ] {
        assert_eq!(w.contest_do(&id, action).await["state"], state);
    }
    w.refused(
        &w.owner,
        Method::POST,
        &format!("{path}/start"),
        None,
        S::CONFLICT,
    )
    .await;
    w.refused(
        &w.owner,
        Method::POST,
        &format!("{path}/nope"),
        None,
        S::UNPROCESSABLE_ENTITY,
    )
    .await;

    // A copy to play again, one that is over, and the end of both.
    let copy = w
        .ok(&w.member, Method::POST, &format!("{path}/copy"), None)
        .await;
    assert_eq!(
        (&copy["name"], &copy["state"], &copy["endsAt"]),
        (&json!("Tea quiz (copy)"), &json!("draft"), &json!(""))
    );
    let past =
        json!({ "startsAt": instant(now_ms() - 2 * DAY_MS), "endsAt": instant(now_ms() - DAY_MS) });
    let old = w.contest(quiz(past)).await;
    for (who, what, body) in [
        (&w.owner, "start", None),
        (&w.member, "ask", Some(json!({}))),
    ] {
        w.refused(
            who,
            Method::POST,
            &format!("{LIST}/{old}/{what}"),
            body,
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    }
    assert_eq!(w.contest_do(&old, "remove").await["removed"], "Tea quiz");
    w.refused(
        &w.owner,
        Method::GET,
        &format!("{LIST}/{old}"),
        None,
        S::NOT_FOUND,
    )
    .await;
    assert_eq!(
        w.ok(&w.member, Method::GET, LIST, None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let told = w.h.told("marketing.contests.created").await;
    assert_eq!(told.len(), 3);
    assert!(
        !told[0].to_string().contains("Assam"),
        "the questions stay here"
    );

    // A request for something that is gone.
    let gone = super::decided(&w.h.records, ORG, "nope", "approved", "owner@acme.com").await;
    assert_eq!(gone.unwrap_err().status, S::UNPROCESSABLE_ENTITY);
    for (id, decision) in [("nope", "rejected"), (id.as_str(), "approved")] {
        let same = super::decided(&w.h.records, ORG, id, decision, "owner@acme.com").await;
        assert_eq!(same.unwrap(), Value::Null);
    }
    w.h.drop().await;
}

#[tokio::test]
async fn another_organization_sees_and_changes_nothing() {
    let w = world().await;
    let id = w.live_contest(quiz(json!({}))).await;
    let token = w.join(&id, "Asha Rao", "asha@example.com").await;
    w.reply(&id, &token, "q1", "o1").await;
    let c = json!({ "contest": quiz(json!({})) });
    let path = format!("{LIST}/{id}");
    for (method, path, body) in [
        (Method::GET, path.clone(), json!({})),
        (Method::PUT, path.clone(), c.clone()),
        (Method::GET, format!("{path}/entries"), json!({})),
        (
            Method::POST,
            format!("{path}/entries/x/out"),
            json!({ "why": "Twice" }),
        ),
        (Method::POST, format!("{path}/ask"), json!({})),
        (Method::POST, format!("{path}/copy"), json!({})),
        (Method::POST, format!("{path}/end"), json!({})),
        (Method::POST, format!("{path}/remove"), json!({})),
        (
            Method::POST,
            "/contest-results/publish".into(),
            json!({ "about": format!("contest:{id}") }),
        ),
        (
            Method::POST,
            "/contest-results/ask".into(),
            json!({ "about": format!("contest:{id}") }),
        ),
        (
            Method::POST,
            "/contest-results/given".into(),
            json!({ "about": format!("contest:{id}"), "who": "x", "given": true }),
        ),
    ] {
        w.foreign(method, &path, body).await;
    }
    let eve = w.eve().await;
    let (s, v) =
        w.h.call(Method::GET, "/api/o/other/contests", None, Some(&eve))
            .await;
    assert_eq!((s, &v["items"]), (S::OK, &json!([])));
    let (s, _) = w.h.get(&format!("/api/p/other{path}")).await;
    assert_eq!(s, S::NOT_FOUND);
    let body = json!({ "token": token, "question": "q2", "pick": "o2" });
    let (s, _) = w.h.post(&format!("/api/p/other{path}/answer"), body).await;
    assert_eq!(s, S::NOT_FOUND);
    let (s, _) = w.h.get("/api/p/nobody/contests").await;
    assert_eq!(s, S::NOT_FOUND);
    w.h.drop().await;
}

// ---- The public page ----

#[tokio::test]
async fn a_quiz_is_played_once_and_keeps_its_answers_until_then() {
    let w = world_of(true).await;
    let id = w
        .live_contest(quiz(
            json!({ "checkEmail": true, "news": "Tell me of new teas.", "tie": "quick" }),
        ))
        .await;
    let path = format!("{LIST}/{id}");
    let seen = w.page(&path).await;
    assert_eq!(
        (&seen["contest"]["asks"], &seen["contest"]["questions"]),
        (&json!(2), &Value::Null)
    );
    let list = w.page(LIST).await;
    assert_eq!(
        (list["items"].as_array().unwrap().len(), &list["boards"]),
        (1, &json!([]))
    );

    // Entering needs a name, an address and the tick; a made-up name gives nothing away.
    let enter = format!("{path}/enter");
    let bad = json!({ "name": "", "email": "nope", "shown": "call 98765 43210" });
    let e = w.cannot(&enter, bad, S::UNPROCESSABLE_ENTITY).await;
    for k in ["name", "email", "shown", "consent"] {
        assert!(e["fields"][k].is_string(), "{k}: {e}");
    }
    let me =
        json!({ "name": "Asha Rao", "email": "Asha@Example.com", "consent": true, "news": true });
    assert_eq!(w.can(&enter, me.clone()).await, json!({ "code": true }));
    let filled =
        json!({ "name": "Bot", "email": "bot@example.com", "consent": true, "website": "x" });
    assert_eq!(
        w.can(&enter, filled).await,
        json!({ "code": true }),
        "a machine learns nothing"
    );
    let mails = w.mails().await;
    assert_eq!(
        (mails.len(), mails[0].0.as_str(), mails[0].1.as_str()),
        (1, "code", "asha@example.com")
    );
    let code = code_in(&mails[0].2);
    let wrong = if code == "111111" { "222222" } else { "111111" };
    let confirm = format!("{path}/confirm");
    let with = |code: &str| json!({ "email": "asha@example.com", "code": code });
    w.cannot(&confirm, with(wrong), S::UNPROCESSABLE_ENTITY)
        .await;
    w.cannot(
        &confirm,
        json!({ "email": "ben@example.com", "code": code }),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    let token = w.can(&confirm, with(&code)).await["token"]
        .as_str()
        .unwrap()
        .to_owned();
    w.cannot(&confirm, with(&code), S::UNPROCESSABLE_ENTITY)
        .await;

    // Now the questions, still without what is right.
    let mine = w
        .can(&format!("{path}/me"), json!({ "token": token }))
        .await;
    assert_eq!(
        mine["contest"]["questions"][0]["options"][1]["text"],
        "Peru"
    );
    for hidden in [
        "correct",
        "explain",
        "north-east",
        "asha@example.com",
        "Asha Rao",
    ] {
        assert!(!said(&mine).contains(hidden), "{hidden}: {mine}");
    }
    let answer = format!("{path}/answer");
    let pick = |q: &str, o: &str| json!({ "token": token, "question": q, "pick": o });
    w.cannot(&answer, pick("q1", "o9"), S::UNPROCESSABLE_ENTITY)
        .await;
    w.cannot(&answer, pick("q9", "o1"), S::NOT_FOUND).await;
    w.cannot(
        &answer,
        json!({ "token": "x", "question": "q1", "pick": "o1" }),
        S::FORBIDDEN,
    )
    .await;

    // The same answer ten times at once counts once.
    let tries =
        futures::future::join_all((0..10).map(|_| w.visit(&answer, pick("q1", "o1")))).await;
    let good: Vec<&Value> = tries
        .iter()
        .filter(|(s, _)| *s == S::OK)
        .map(|(_, v)| v)
        .collect();
    assert_eq!(good.len(), 1);
    assert!(tries.iter().all(|(s, _)| [S::OK, S::CONFLICT].contains(s)));
    let entry = &good[0]["entry"];
    assert_eq!(
        (
            &entry["answers"]["q1"]["correct"],
            &entry["score"],
            &entry["done"]
        ),
        (&json!("o1"), &json!(10), &json!(false))
    );
    assert!(said(good[0]).contains("north-east") && !entry["answers"]["q2"].is_object());
    assert_eq!(
        good[0]["figures"].as_array().unwrap().len(),
        1,
        "only what they answered"
    );
    let done = w.reply(&id, &token, "q2", "o1").await;
    assert_eq!(
        (
            &done["entry"]["done"],
            &done["entry"]["score"],
            &done["entry"]["most"]
        ),
        (&json!(true), &json!(10), &json!(15))
    );
    assert_eq!(
        (&done["best"][0]["shown"], &done["place"]),
        (&json!("A. R."), &json!({ "rank": 1, "of": 1 }))
    );
    assert!(!said(&done).contains("asha@"));

    // With the same address somebody comes back to their own entry, not a second one.
    let again = json!({ "name": "Asha Two", "email": "asha@example.com", "consent": true });
    assert_eq!(w.can(&enter, again).await, json!({ "code": true }));
    let people = w
        .ok(&w.member, Method::GET, &format!("{path}/entries"), None)
        .await;
    assert_eq!(people["total"], 1);
    let p = &people["items"][0];
    assert_eq!(
        (&p["name"], &p["news"], &p["answers"][0]["said"]),
        (&json!("Asha Rao"), &json!(true), &json!("India"))
    );
    let contacts =
        w.h.records
            .all(ORG, "contacts", &serde_json::Map::new())
            .await
            .unwrap();
    assert_eq!(contacts.len(), 1, "the second tick makes a contact");
    assert!(
        contacts[0].values["notes"]
            .as_str()
            .unwrap()
            .contains("Tell me of new teas.")
    );

    // Once somebody took part the questions stay, the rest may change. A closed contest takes nothing more.
    let now = w.ok(&w.owner, Method::GET, &path, None).await["contest"].clone();
    let other = quiz(
        json!({ "checkEmail": true, "questions": [{ "text": "New?", "options": [{ "text": "a" }, { "text": "b" }], "points": 1 }] }),
    );
    let put = async |c: Value, status: S| {
        let body = json!({ "contest": c, "rev": now["rev"] });
        w.refused(&w.owner, Method::PUT, &path, Some(body), status)
            .await
    };
    put(other, S::CONFLICT).await;
    let mut same = quiz(json!({ "checkEmail": true, "tie": "quick", "about": "New words" }));
    same["questions"] = now["questions"].clone();
    put(same, S::OK).await;
    assert_eq!(w.contest_do(&id, "end").await["state"], "ended");
    w.cannot(&answer, pick("q2", "o2"), S::CONFLICT).await;
    w.cannot(
        &enter,
        json!({ "name": "Ben", "email": "ben@example.com", "consent": true }),
        S::CONFLICT,
    )
    .await;
    let over = w.page(&path).await;
    assert_eq!(
        (
            &over["figures"][0]["options"][0]["percent"],
            &over["best"][0]["score"]
        ),
        (&json!(100.0), &json!(10.0))
    );
    assert!(
        !said(&over).contains("\"correct\""),
        "right answers only with one's own"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn codes_and_signatures_let_people_in() {
    let w = world_of(true).await;
    let id = w.live_contest(json!({ "name": "Summer draw", "kind": "draw", "winner": "draw", "consent": "I agree.", "maxEntries": 2 })).await;
    let (enter, confirm) = (format!("{LIST}/{id}/enter"), format!("{LIST}/{id}/confirm"));
    let me = |email: &str| json!({ "name": "Asha", "email": email, "shown": "Tea fan", "consent": true });
    w.can(&enter, me("asha@example.com")).await;
    w.can(&enter, me("asha@example.com")).await;
    let mails = w.mails().await;
    assert_eq!(mails.len(), 1, "one code a minute");
    let code = code_in(&mails[0].2);
    for _ in 0..5 {
        let wrong = json!({ "email": "asha@example.com", "code": "abc" });
        w.cannot(&confirm, wrong, S::UNPROCESSABLE_ENTITY).await;
    }
    let right = json!({ "email": "asha@example.com", "code": code });
    w.cannot(&confirm, right.clone(), S::UNPROCESSABLE_ENTITY)
        .await;

    // A minute later there is a new one; a day later the count of codes starts again.
    let entries = w.h.records.db.collection::<Document>(super::ENTRIES);
    let back = async |ms: i64| {
        entries
            .update_many(
                doc! {},
                doc! { "$set": { "data.code_at": now_ms() - ms, "data.mails": 6 } },
            )
            .await
            .unwrap()
    };
    back(120_000).await;
    w.can(&enter, me("asha@example.com")).await;
    assert_eq!(w.mails().await.len(), 1, "no more than six a day");
    back(DAY_MS + 60_000).await;
    w.can(&enter, me("asha@example.com")).await;
    let code = code_in(&w.mails().await[1].2);
    let old = doc! { "$set": { "data.code_at": now_ms() - 16 * 60_000 } };
    entries.update_many(doc! {}, old).await.unwrap();
    w.cannot(
        &confirm,
        json!({ "email": "asha@example.com", "code": code }),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    entries
        .update_many(doc! {}, doc! { "$set": { "data.code_at": now_ms() } })
        .await
        .unwrap();
    w.can(
        &confirm,
        json!({ "email": "asha@example.com", "code": code }),
    )
    .await;

    // The organization's own app signs for its customer: no code.
    let key = w
        .ok(&w.owner, Method::GET, "/engagement/app-key", None)
        .await["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut ben = me("ben@example.com");
    ben["signature"] = json!("00");
    w.cannot(&enter, ben.clone(), S::FORBIDDEN).await;
    ben["signature"] = json!(crate::engagement::person_signature(&key, "ben@example.com"));
    for _ in 0..2 {
        assert!(w.can(&enter, ben.clone()).await["token"].is_string());
    }
    let full = w.cannot(&enter, me("cara@example.com"), S::CONFLICT).await;
    assert!(
        full["error"].as_str().unwrap_or_default().contains("full"),
        "{full}"
    );

    // Who never typed the code is forgotten after a day.
    let stale = Entry {
        contest: id.clone(),
        email: "old@example.com".into(),
        ..Entry::default()
    };
    let stale = store::add(&w.h.records, ORG, stale, "test")
        .await
        .unwrap()
        .id;
    let then = doc! { "$set": { "at": now_ms() - 2 * DAY_MS } };
    entries
        .update_one(doc! { "_id": &stale }, then)
        .await
        .unwrap();
    w.visit(&enter, me("dan@example.com")).await;
    assert!(
        store::seek::<Entry>(&w.h.records, ORG, &stale)
            .await
            .unwrap()
            .is_none()
    );
    w.h.drop().await;
}

#[tokio::test]
async fn votes_ratings_and_polls_show_their_counts_when_they_may() {
    let w = world().await;
    let ask = |kind: &str, results: &str| {
        let options = json!([{ "text": "Masala" }, { "text": "Green" }, { "text": "Oolong" }]);
        let winner = if kind == "poll" { "none" } else { "options" };
        json!({ "name": kind, "kind": kind, "winner": winner, "winners": 1, "results": results, "consent": "Yes", "checkEmail": false,
            "questions": [{ "text": "Which tea?", "options": options }] })
    };
    let vote = w.live_contest(ask("vote", "end")).await;
    let mut tokens = Vec::new();
    for (n, pick) in ["o2", "o2", "o1"].iter().enumerate() {
        let token = w
            .join(&vote, &format!("P {n}"), &format!("p{n}@example.com"))
            .await;
        let v = w.reply(&vote, &token, "q1", pick).await;
        assert_eq!(
            (&v["figures"], &v["best"]),
            (&json!([]), &json!([])),
            "nothing before the end"
        );
        tokens.push(token);
    }
    w.cannot(
        &format!("{LIST}/{vote}/enter"),
        json!({ "name": "P", "email": "p0@example.com", "consent": true }),
        S::CONFLICT,
    )
    .await;
    w.cannot(
        &format!("{LIST}/{vote}/answer"),
        json!({ "token": tokens[0], "question": "q1", "pick": "o1" }),
        S::CONFLICT,
    )
    .await;
    w.contest_do(&vote, "end").await;
    let v = w.page(&format!("{LIST}/{vote}")).await;
    let counts = v["figures"][0]["options"].as_array().unwrap();
    assert_eq!(
        counts
            .iter()
            .map(|o| o["count"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [1, 2, 0]
    );
    assert_eq!(
        names(&w.publish(&format!("contest:{vote}"), "").await["rows"]),
        ["1 Green"]
    );

    let rating = w.live_contest(ask("rating", "after")).await;
    let path = format!("{LIST}/{rating}/answer");
    for (email, stars) in [("a@example.com", [5, 4, 1]), ("b@example.com", [4, 5, 2])] {
        let token = w.join(&rating, "Asha", email).await;
        let part =
            json!({ "token": token, "question": "q1", "stars": { "o1": 5, "o2": 6, "o3": 1 } });
        w.cannot(&path, part, S::UNPROCESSABLE_ENTITY).await;
        let all = json!({ "token": token, "question": "q1", "stars": { "o1": stars[0], "o2": stars[1], "o3": stars[2] } });
        let v = w.can(&path, all).await;
        assert!(v["figures"][0]["options"][0]["stars"].as_f64().unwrap() >= 4.5);
    }
    let d = w
        .ok(&w.member, Method::GET, &format!("{LIST}/{rating}"), None)
        .await;
    assert_eq!(
        names(&d["standing"]),
        ["1 Masala", "1 Green", "3 Oolong"],
        "equal ones share their place"
    );
    assert_eq!(d["people"]["done"], 2);
    let entries = w
        .ok(
            &w.member,
            Method::GET,
            &format!("{LIST}/{rating}/entries"),
            None,
        )
        .await;
    assert!(
        entries["items"][0]["answers"][0]["said"]
            .as_str()
            .unwrap()
            .contains("Masala: ")
    );

    let poll = w.live_contest(ask("poll", "never")).await;
    let token = w.join(&poll, "Asha", "a@example.com").await;
    let v = w.reply(&poll, &token, "q1", "o3").await;
    assert_eq!(
        (&v["figures"], &v["entry"]["score"]),
        (&json!([]), &Value::Null)
    );
    w.contest_do(&poll, "end").await;
    assert_eq!(
        w.page(&format!("{LIST}/{poll}")).await["figures"],
        json!([])
    );
    let no = json!({ "about": format!("contest:{poll}") });
    w.refused(
        &w.owner,
        Method::POST,
        "/contest-results/publish",
        Some(no),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    w.h.drop().await;
}

// ---- Who wins ----

#[tokio::test]
async fn equal_scores_have_one_order() {
    let w = world().await;
    let (t, r) = (1_700_000_000_000, &w.h.records);
    for (tie, expect) in [
        ("first", ["1 cara", "2 asha", "3 ben", "4 dan"]),
        ("quick", ["1 cara", "2 ben", "3 asha", "4 dan"]),
        ("share", ["1 cara", "2 asha", "2 ben", "4 dan"]),
    ] {
        let id = w.contest(quiz(json!({ "tie": tie }))).await;
        let mut ids = std::collections::HashMap::new();
        for (who, score, last, took) in [
            ("asha", 10, t, 900),
            ("ben", 10, t + 5, 300),
            ("cara", 15, t + 9, 999),
            ("dan", 5, t - 9, 1),
        ] {
            ids.insert(
                who,
                w.played(&id, &format!("{who}@example.com"), score, last, took)
                    .await,
            );
        }
        let row = get(r, ORG, &id).await.unwrap();
        let rows = json!(best(r, &row, 10).await.unwrap());
        let mut got = names(&rows);
        if tie == "share" {
            got[1..3].sort();
        }
        assert_eq!(got, expect, "{tie}");
        for (n, p) in rows.as_array().unwrap().iter().enumerate() {
            let e: Row<Entry> = store::get(r, ORG, p["who"].as_str().unwrap())
                .await
                .unwrap();
            assert_eq!(
                place_of(r, &row, &e).await.unwrap(),
                json!({ "rank": p["rank"], "of": 4 }),
                "{tie} {n}"
            );
        }
    }
    w.h.drop().await;
}

#[tokio::test]
async fn winners_are_published_corrected_and_told() {
    let w = world_of(true).await;
    let plan = json!({ "boards": [{ "id": "fans", "name": "Fans", "top": 10 }], "rules": [
        { "name": "Won", "source": "contest-win", "board": "fans", "points": 50, "on": true },
        { "name": "Played", "source": "contest-entry", "board": "fans", "points": 2, "on": true },
    ] });
    w.ok(&w.owner, Method::PUT, "/points/plan", Some(plan))
        .await;
    let id = w
        .live_contest(quiz(
            json!({ "winners": 2, "rewards": [{ "from": 1, "to": 2, "title": "A cup" }] }),
        ))
        .await;
    let about = format!("contest:{id}");
    let publish = "/contest-results/publish";
    let body = |reason: &str| Some(json!({ "about": about, "reason": reason }));
    w.refused(&w.owner, Method::POST, publish, body(""), S::CONFLICT)
        .await;
    let nobody = w.contest(quiz(json!({}))).await;
    w.contest_do(&nobody, "start").await;
    w.contest_do(&nobody, "end").await;
    let empty = Some(json!({ "about": format!("contest:{nobody}") }));
    w.refused(&w.owner, Method::POST, publish, empty, S::CONFLICT)
        .await;
    for odd in ["race:1", "nothing"] {
        let odd = Some(json!({ "about": odd }));
        w.refused(
            &w.owner,
            Method::POST,
            publish,
            odd,
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    }

    for (name, picks) in [
        ("Asha Rao", ["o1", "o2"]),
        ("Ben Das", ["o1", "o1"]),
        ("Cara Lal", ["o2", "o2"]),
    ] {
        let email = format!(
            "{}@example.com",
            name.split(' ').next().unwrap().to_lowercase()
        );
        let token = w.join(&id, name, &email).await;
        for (q, o) in ["q1", "q2"].iter().zip(picks) {
            w.reply(&id, &token, q, o).await;
        }
    }
    w.contest_do(&id, "end").await;

    // A member asks, an owner says yes.
    w.refused(&w.member, Method::POST, publish, body(""), S::FORBIDDEN)
        .await;
    let ask = "/contest-results/ask";
    let a = w.ok(&w.member, Method::POST, ask, body("")).await;
    w.refused(&w.member, Method::POST, ask, body(""), S::CONFLICT)
        .await;
    assert!(w.page(&format!("{LIST}/{id}")).await["published"].is_null());
    let path = format!("/approvals/{}/decide", a["id"].as_str().unwrap());
    let d = w
        .ok(
            &w.owner,
            Method::POST,
            &path,
            Some(json!({ "decision": "approved" })),
        )
        .await;
    assert_eq!(names(&d["work"]["rows"]), ["1 Asha Rao", "2 Ben Das"]);
    let no = results::decided(&w.h.records, ORG, &about, "rejected", "", "owner@acme.com").await;
    assert_eq!(no.unwrap(), Value::Null);

    let public = w.page(&format!("{LIST}/{id}")).await["published"].clone();
    assert_eq!(
        public["rows"][0],
        json!({ "rank": 1, "shown": "A. R.", "score": 15.0, "reward": "A cup" })
    );
    assert!(!said(&public).contains("example.com") && !said(&public).contains("Asha"));
    let winners = |all: &[(String, String, String)]| {
        all.iter()
            .filter(|m| m.0 == "winner")
            .map(|m| m.1.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        winners(&w.mails().await),
        ["asha@example.com", "ben@example.com"]
    );
    let has = async |email: &str| {
        let p = w
            .ok(
                &w.owner,
                Method::GET,
                &format!("/points/person?email={email}"),
                None,
            )
            .await;
        p["boards"][0]["balance"].as_i64().unwrap()
    };
    assert_eq!(
        (has("asha@example.com").await, has("cara@example.com").await),
        (52, 2)
    );

    // The reward is handed over, then the winner turns out to have cheated.
    let entries = w
        .ok(&w.owner, Method::GET, &format!("{LIST}/{id}/entries"), None)
        .await;
    let who = |n: usize| entries["items"][n]["id"].as_str().unwrap().to_owned();
    let given = |who: &str| Some(json!({ "about": about, "who": who, "given": true }));
    let r = w
        .ok(
            &w.member,
            Method::POST,
            "/contest-results/given",
            given(&who(1)),
        )
        .await;
    assert_eq!(
        (&r["rows"][1]["given"], &r["rows"][1]["givenBy"]),
        (&json!(true), &json!("sam@acme.com"))
    );
    w.refused(
        &w.member,
        Method::POST,
        "/contest-results/given",
        given("nobody"),
        S::NOT_FOUND,
    )
    .await;
    let out = format!("{LIST}/{id}/entries/{}/out", who(0));
    w.refused(
        &w.member,
        Method::POST,
        &out,
        Some(json!({ "why": "Cheated" })),
        S::FORBIDDEN,
    )
    .await;
    w.refused(
        &w.owner,
        Method::POST,
        &out,
        Some(json!({ "why": "x".repeat(301) })),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    let other = format!("{LIST}/{nobody}/entries/{}/out", who(0));
    w.refused(
        &w.owner,
        Method::POST,
        &other,
        Some(json!({ "why": "Cheated" })),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    w.ok(
        &w.owner,
        Method::POST,
        &out,
        Some(json!({ "why": "Cheated" })),
    )
    .await;
    w.refused(
        &w.owner,
        Method::POST,
        publish,
        body(""),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    let two = w.publish(&about, "The first one cheated").await;
    assert_eq!(
        (&two["version"], names(&two["rows"])),
        (&json!(2), vec!["1 Ben Das".into(), "2 Cara Lal".into()])
    );
    assert_eq!(
        two["rows"][0]["given"], true,
        "what was handed over stays noted"
    );
    assert_eq!(
        (
            has("asha@example.com").await,
            has("ben@example.com").await,
            has("cara@example.com").await
        ),
        (0, 52, 52)
    );
    assert_eq!(
        winners(&w.mails().await)[2..],
        ["ben@example.com", "cara@example.com"]
    );
    let d = w
        .ok(&w.member, Method::GET, &format!("{LIST}/{id}"), None)
        .await;
    assert_eq!(
        (d["versions"].as_array().unwrap().len(), &d["people"]["out"]),
        (2, &json!(1))
    );
    assert_eq!(
        w.h.told("marketing.contest-results.created").await[1]["reason"],
        "The first one cheated"
    );
    let c = Some(json!({ "contest": quiz(json!({})) }));
    w.refused(
        &w.owner,
        Method::PUT,
        &format!("{LIST}/{id}"),
        c,
        S::CONFLICT,
    )
    .await;

    // Two corrections at the same moment make one version.
    let say = || w.call(&w.owner, Method::POST, publish, body("Once more"));
    let (a, b) = tokio::join!(say(), say());
    assert!(
        [a.0, b.0].contains(&S::OK)
            && [S::OK, S::CONFLICT].contains(&a.0)
            && [S::OK, S::CONFLICT].contains(&b.0)
    );
    let all = results::versions(&w.h.records, ORG, &about).await.unwrap();
    let mut numbers: Vec<i64> = all.iter().map(|v| v["version"].as_i64().unwrap()).collect();
    numbers.dedup();
    assert_eq!(numbers.len(), all.len());
    let back = w
        .ok(&w.owner, Method::POST, &out, Some(json!({ "why": "" })))
        .await;
    assert_eq!(back["out"], "");
    w.h.drop().await;
}

#[tokio::test]
async fn a_draw_is_fair_and_stays_when_corrected() {
    let w = world().await;
    let id = w.live_contest(quiz(json!({ "winner": "draw", "winners": 3, "drawFrom": 60, "rewards": [], "tellWinners": false }))).await;
    for n in 0..9 {
        let score = if n < 6 { 10 } else { 5 };
        w.played(&id, &format!("p{n}@example.com"), score, 1000 + n, 10)
            .await;
    }
    let d = w
        .ok(&w.owner, Method::GET, &format!("{LIST}/{id}"), None)
        .await;
    assert_eq!(
        (&d["people"]["inDraw"], &d["standing"]),
        (&json!(6), &json!([]))
    );
    w.contest_do(&id, "end").await;
    let about = format!("contest:{id}");
    let one = w.publish(&about, "").await;
    let first = names(&one["rows"]);
    assert!(
        first.len() == 3
            && first
                .iter()
                .all(|n| !["p6", "p7", "p8"].iter().any(|p| n.ends_with(p)))
    );
    let who = one["rows"][0]["who"].as_str().unwrap();
    let out = format!("{LIST}/{id}/entries/{who}/out");
    w.ok(
        &w.owner,
        Method::POST,
        &out,
        Some(json!({ "why": "Works here" })),
    )
    .await;
    let two = w.publish(&about, "The first works here").await;
    let person = |v: &Value, n: usize| v["rows"][n]["who"].clone();
    assert_eq!(
        (person(&two, 0), person(&two, 1)),
        (person(&one, 1), person(&one, 2)),
        "the others move up"
    );
    w.h.drop().await;
}

// ---- Templates and MCP ----

#[tokio::test]
async fn templates_start_new_contests() {
    let w = world().await;
    let path = "/contest-templates";
    let body = |name: &str, c: Value| Some(json!({ "name": name, "contest": c }));
    let dated =
        quiz(json!({ "startsAt": "2026-03-01T00:00:00Z", "endsAt": "2026-03-02T00:00:00Z" }));
    let t = w
        .ok(&w.member, Method::POST, path, body("Weekly quiz", dated))
        .await;
    assert_eq!(
        (&t["contest"]["startsAt"], &t["contest"]["name"]),
        (&json!(""), &json!("Tea quiz"))
    );
    let e = w
        .refused(
            &w.member,
            Method::POST,
            path,
            body(" ", quiz(json!({ "consent": "" }))),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(e["fields"]["template"].is_string() && e["fields"]["consent"].is_string());
    let one = format!("{path}/{}", t["id"].as_str().unwrap());
    let t = w
        .ok(
            &w.member,
            Method::PUT,
            &one,
            body("Monthly quiz", quiz(json!({}))),
        )
        .await;
    assert_eq!(t["name"], "Monthly quiz");
    w.foreign(
        Method::PUT,
        &one,
        json!({ "name": "Mine", "contest": quiz(json!({})) }),
    )
    .await;
    w.foreign(Method::POST, &format!("{one}/remove"), json!({}))
        .await;
    w.refused(
        &w.member,
        Method::POST,
        &format!("{one}/remove"),
        None,
        S::FORBIDDEN,
    )
    .await;
    assert_eq!(
        w.ok(&w.member, Method::GET, path, None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    w.ok(&w.owner, Method::POST, &format!("{one}/remove"), None)
        .await;
    assert_eq!(
        w.ok(&w.member, Method::GET, path, None).await["items"],
        json!([])
    );
    w.h.drop().await;
}

#[tokio::test]
async fn contests_over_mcp() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let with = |more: Value| {
        let mut args = json!({ "org": ORG, "reason": "asked by the owner", "confirm": true });
        for (k, v) in more.as_object().unwrap() {
            args[k] = v.clone();
        }
        args
    };
    let plain = |more: Value| {
        let mut args = with(more);
        args.as_object_mut().unwrap().remove("confirm");
        args
    };
    let read = |more: Value| {
        let mut args = plain(more);
        args.as_object_mut().unwrap().remove("reason");
        args
    };
    let c = mcp
        .call("save_contest", plain(json!({ "contest": quiz(json!({})) })))
        .await
        .unwrap();
    let id = c["id"].as_str().unwrap().to_owned();
    let edit = json!({ "contest_id": id, "contest": quiz(json!({ "name": "Big quiz" })) });
    assert_eq!(
        mcp.call("save_contest", plain(edit)).await.unwrap()["name"],
        "Big quiz"
    );
    let asked = mcp
        .call(
            "submit_contest_for_approval",
            plain(json!({ "contest_id": id })),
        )
        .await
        .unwrap();
    assert_eq!(asked["state"], "waiting");
    let act = |action: &str| json!({ "contest_id": id, "action": action });
    assert!(
        mcp.call("change_contest", plain(act("start")))
            .await
            .is_err(),
        "it wants a yes"
    );
    assert_eq!(
        mcp.call("change_contest", with(act("start")))
            .await
            .unwrap()["state"],
        "live"
    );
    let entry = w.played(&id, "asha@example.com", 15, 5, 5).await;
    w.played(&id, "ben@example.com", 10, 5, 5).await;
    let list = mcp.call("list_contests", read(json!({}))).await.unwrap();
    assert_eq!(list["items"][0]["entries"], 2);
    let people = mcp
        .call("list_contest_entries", read(json!({ "contest_id": id })))
        .await
        .unwrap();
    assert_eq!(people["items"][0]["id"], json!(entry));
    let out = json!({ "contest_id": id, "entry_id": entry, "why": "Works here" });
    assert_eq!(
        mcp.call("take_out_contest_entry", with(out)).await.unwrap()["out"],
        "Works here"
    );
    mcp.call("change_contest", with(act("end"))).await.unwrap();
    let about = format!("contest:{id}");
    mcp.call(
        "submit_contest_results_for_approval",
        plain(json!({ "about": about })),
    )
    .await
    .unwrap();
    let won = mcp
        .call("publish_contest_results", with(json!({ "about": about })))
        .await
        .unwrap();
    assert_eq!(names(&won["rows"]), ["1 ben"]);
    let given = json!({ "about": about, "who": won["rows"][0]["who"], "given": true });
    assert_eq!(
        mcp.call("mark_contest_reward_given", plain(given))
            .await
            .unwrap()["rows"][0]["given"],
        true
    );
    let d = mcp
        .call("get_contest", read(json!({ "contest_id": id })))
        .await
        .unwrap();
    assert_eq!(d["versions"][0]["version"], 1);
    let copy = mcp.call("change_contest", with(act("copy"))).await.unwrap();
    let copy = json!({ "contest_id": copy["id"], "action": "remove" });
    assert_eq!(
        mcp.call("change_contest", with(copy)).await.unwrap()["removed"],
        "Big quiz (copy)"
    );

    let t = json!({ "name": "Weekly", "contest": quiz(json!({})) });
    let t = mcp.call("save_contest_template", plain(t)).await.unwrap()["id"].clone();
    let t2 = json!({ "template_id": t, "name": "Daily", "contest": quiz(json!({})) });
    mcp.call("save_contest_template", plain(t2)).await.unwrap();
    let all = mcp
        .call("list_contest_templates", read(json!({})))
        .await
        .unwrap();
    assert_eq!(all["items"][0]["name"], "Daily");
    mcp.call("delete_contest_template", with(json!({ "template_id": t })))
        .await
        .unwrap();
    w.h.drop().await;
}
