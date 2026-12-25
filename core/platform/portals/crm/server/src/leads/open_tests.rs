//! Open survey links end to end against MongoDB (`TEST_MONGODB_URI`): sharing, anonymous and proven answers, the
//! code and the copy by email, the match with a lead, responses, the numbers, permissions, another organization and
//! the MCP tools.

use crate::Crm;
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../../portal.json");

struct World {
    h: Harness,
    owner: String,
    member: String,
    stranger: String,
}

async fn world() -> World {
    let ext = Crm::new("http://127.0.0.1:9/dns-query");
    let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(ext))).await;
    for (i, org) in ["acme", "other"].iter().enumerate() {
        h.send(org_event(org, 1, if i == 0 { "Acme" } else { "Other" }))
            .await;
    }
    for (org, who, role, v) in [
        ("acme", "owner@acme.com", "owner", 1),
        ("acme", "sam@acme.com", "member", 2),
        ("other", "boss@other.com", "owner", 1),
    ] {
        h.send(member_event(org, who, role, &["crm"], v)).await;
    }
    World {
        h,
        owner: sso("owner@acme.com", false),
        member: sso("sam@acme.com", false),
        stranger: sso("boss@other.com", false),
    }
}

impl World {
    async fn to(
        &self,
        org: &str,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let path = format!("/api/o/{org}/crm{path}");
        self.h.call(method, &path, body, Some(who)).await
    }

    async fn ok(&self, who: &str, method: Method, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.to("acme", who, method, path, body).await;
        assert!(s.is_success(), "{path}: {s} {v}");
        v
    }

    async fn survey(&self) -> String {
        let body = json!({ "title": "After the visit", "questions": [
            { "type": "TEXT", "label": "Your name", "required": true },
            { "type": "RATING", "label": "The room", "required": true },
            { "type": "NPS", "label": "Recommend us?" },
            { "type": "MCQ", "label": "Days", "multi": true, "options": ["Sat", "Sun"] },
        ] });
        let v = self
            .ok(&self.owner, Method::POST, "/surveys", Some(body))
            .await;
        assert_eq!(v["share"]["state"], "none");
        v["id"].as_str().unwrap().to_owned()
    }

    async fn share(&self, id: &str, mode: &str) -> String {
        let body = json!({ "mode": mode, "thanks": "See you soon" });
        let path = format!("/surveys/{id}/share");
        let v = self.ok(&self.owner, Method::PUT, &path, Some(body)).await;
        assert_eq!(v["share"]["state"], "live");
        let url = v["share"]["url"].as_str().unwrap();
        url.rsplit("/s/").next().unwrap().to_owned()
    }

    async fn act(&self, token: &str, body: Value) -> (StatusCode, Value) {
        let path = format!("/api/t/{token}");
        self.h.call(Method::POST, &path, Some(body), None).await
    }

    async fn did(&self, token: &str, body: Value) -> Value {
        let (s, v) = self.act(token, body).await;
        assert!(s.is_success(), "{s} {v}");
        v
    }

    async fn begin(&self, token: &str, source: &str) -> String {
        let v = self
            .did(
                token,
                json!({ "action": "open", "source": source, "device": "phone" }),
            )
            .await;
        v["visit"].as_str().unwrap().to_owned()
    }

    /// The newest email of a kind, as Communications is told to send it.
    async fn mail(&self, kind: &str) -> Value {
        let rows = self.h.told("crm.survey-mails.created").await;
        let mut mine = rows.into_iter().filter(|values| values["kind"] == kind);
        mine.next_back().expect("an email")
    }

    async fn code(&self) -> String {
        let mail = self.mail("code").await;
        let body = mail["body"].as_str().unwrap().to_owned();
        let at = body.find("4px\"><b>").unwrap() + 8;
        body[at..at + 6].to_owned()
    }

    async fn later(&self, change: Document) {
        let visits = self
            .h
            .records
            .db
            .collection::<Document>("crm_survey_visits");
        visits
            .update_many(doc! {}, doc! { "$set": change })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn anybody_answers_a_shared_survey_without_a_name() {
    let w = world().await;
    let id = w.survey().await;
    let share = format!("/surveys/{id}/share");
    let anonymous = json!({ "mode": "anonymous" });
    let (s, _) = w
        .to(
            "acme",
            &w.member,
            Method::PUT,
            &share,
            Some(anonymous.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "members do not open surveys");
    let (s, _) = w
        .to("other", &w.stranger, Method::PUT, &share, Some(anonymous))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "another organization's survey");
    for bad in [
        json!({ "mode": "secret" }),
        json!({ "mode": "anonymous", "thanks": "x".repeat(1001) }),
    ] {
        let (s, _) = w.to("acme", &w.owner, Method::PUT, &share, Some(bad)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    let token = w.share(&id, "anonymous").await;
    assert_eq!(w.share(&id, "anonymous").await, token, "the link stays");

    let (s, page) =
        w.h.call(Method::GET, &format!("/api/t/{token}"), None, None)
            .await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(page["kind"], "open-survey");
    assert_eq!(page["page"]["mode"], "anonymous");
    assert_eq!(page["page"]["thanks"], "See you soon");
    assert_eq!(
        page["page"]["sections"][0]["questions"][2]["options"][10],
        "10"
    );

    let visit = w.begin(&token, "  News Letter ").await;
    let kept = json!({ "action": "save", "visit": visit, "answers": { "q1": "Asha", "q2": "9" } });
    w.did(&token, kept).await;
    let again = w
        .did(&token, json!({ "action": "open", "visit": visit }))
        .await;
    assert_eq!(again["state"], "started");
    assert_eq!(
        again["answers"],
        json!({ "q1": "Asha" }),
        "a wrong answer is not kept"
    );

    let list = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/surveys/{id}/responses"),
            None,
        )
        .await;
    assert_eq!(list["items"][0]["stoppedAfter"], "Your name");
    assert_eq!(list["items"][0]["state"], "started");

    let finish = |answers: Value| json!({ "action": "finish", "visit": visit, "answers": answers });
    let (s, v) = w.act(&token, finish(json!({ "q1": "Asha" }))).await;
    assert_eq!(
        (s, &v["error"]),
        (StatusCode::BAD_REQUEST, &json!("Please answer The room"))
    );
    let all = json!({ "q1": "Asha", "q2": "4", "q3": "9", "q4": ["Sun"] });
    assert_eq!(
        w.did(&token, finish(all.clone())).await,
        json!({ "state": "done" })
    );
    let (s, v) = w.act(&token, finish(all)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let back = w
        .did(&token, json!({ "action": "open", "visit": visit }))
        .await;
    assert_eq!(
        back,
        json!({ "visit": visit, "state": "done", "answers": {} })
    );
    assert!(w.h.told("crm.survey-mails.created").await.is_empty());
    let told = w.h.told("crm.survey-answers.created").await;
    assert_eq!(told.len(), 1, "an answer without a name is told once");
    assert_eq!(told[0]["kind"], "anonymous");
    assert_eq!(told[0]["survey"], "After the visit");

    for bad in [
        json!({ "action": "nothing" }),
        json!({ "action": "save", "visit": "unknown" }),
        json!({ "action": "save", "answers": { "q1": "x".repeat(100_001) } }),
        json!({ "action": 4 }),
    ] {
        assert_eq!(w.act(&token, bad).await.0, StatusCode::BAD_REQUEST);
    }

    let (s, _) = w.to("acme", &w.member, Method::DELETE, &share, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let v = w.ok(&w.owner, Method::DELETE, &share, None).await;
    assert_eq!(
        (&v["share"]["state"], &v["share"]["url"]),
        (&json!("closed"), &Value::Null)
    );
    let (s, _) =
        w.h.call(Method::GET, &format!("/api/t/{token}"), None, None)
            .await;
    assert_eq!(s, StatusCode::GONE);
    let (s, _) = w.to("acme", &w.owner, Method::DELETE, &share, None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "nothing to stop");
    assert_ne!(
        w.share(&id, "anonymous").await,
        token,
        "a new share, a new address"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_proven_address_gets_a_copy_and_its_lead() {
    let w = world().await;
    let lead = json!({ "name": "Blue Cafe", "category": "Cafe", "city": "Pune", "leadType": "business",
        "contacts": [{ "name": "Asha", "role": "Owner", "phone": "+91 98765 43210", "whatsapp": "", "email": "asha@blue.in" }] });
    let lead = w
        .ok(
            &w.member,
            Method::POST,
            "/leads",
            Some(json!({ "values": lead })),
        )
        .await["lead"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let id = w.survey().await;
    let token = w.share(&id, "verified").await;
    let visit = w.begin(&token, "").await;
    let answers = json!({ "q1": "Asha <b>", "q2": "5", "q3": "10" });
    let finish = |email: &str| json!({ "action": "finish", "visit": visit, "answers": answers, "email": email });
    let step = |action: &str, code: &str| json!({ "action": action, "visit": visit, "code": code });

    assert_eq!(
        w.act(&token, step("resend", "")).await.0,
        StatusCode::BAD_REQUEST,
        "nothing was sent yet"
    );
    assert_eq!(
        w.act(&token, finish("nobody")).await.0,
        StatusCode::BAD_REQUEST
    );
    let v = w.did(&token, finish(" Asha@Blue.in ")).await;
    assert_eq!(v, json!({ "state": "waiting", "email": "asha@blue.in" }));
    let mail = w.mail("code").await;
    assert_eq!(
        (&mail["secret"], &mail["email"], &mail["status"]),
        (&json!(true), &json!("asha@blue.in"), &json!("queued"))
    );
    let code = w.code().await;
    assert!(!mail["subject"].as_str().unwrap().contains(&code));
    let rows =
        w.h.call(
            Method::GET,
            "/api/o/acme/m/survey-mails",
            None,
            Some(&w.owner),
        )
        .await
        .1;
    assert!(
        !rows.to_string().contains(&code),
        "the code is in no record"
    );

    w.did(&token, finish("asha@blue.in")).await;
    assert_eq!(
        w.h.told("crm.survey-mails.created").await.len(),
        1,
        "no second code within a minute"
    );
    assert_eq!(
        w.act(&token, step("resend", "")).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    let late = json!({ "action": "save", "visit": visit, "answers": { "q1": "Other" } });
    w.did(&token, late).await;
    let wrong = if code == "000000" { "000001" } else { "000000" };
    let (s, v) = w.act(&token, step("verify", wrong)).await;
    assert_eq!(
        (s, &v["error"]),
        (
            StatusCode::BAD_REQUEST,
            &json!("This is not the code we sent.")
        )
    );
    w.did(&token, step("verify", &format!(" {code} "))).await;
    assert_eq!(
        w.act(&token, step("verify", &code)).await.0,
        StatusCode::BAD_REQUEST
    );

    let copy = w.mail("copy").await;
    assert_eq!(copy["secret"], false);
    let body = copy["body"].as_str().unwrap();
    assert!(body.contains("Asha &lt;b&gt;") && body.contains("Recommend us?"));
    let list = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/surveys/{id}/responses?state=done&email=BLUE"),
            None,
        )
        .await;
    let one = &list["items"][0];
    assert_eq!(
        (&one["lead"], &one["leadName"], &one["verified"]),
        (&json!(lead), &json!("Blue Cafe"), &json!(true))
    );
    let tab = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{lead}/surveys"),
            None,
        )
        .await;
    assert_eq!(tab["entries"][0]["source"], "OPEN");
    assert_eq!(tab["entries"][0]["answers"]["q1"], "Asha <b>");

    w.ok(
        &w.owner,
        Method::DELETE,
        &format!("/leads/{lead}/form"),
        None,
    )
    .await;
    let list = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/surveys/{id}/responses"),
            None,
        )
        .await;
    assert!(list["items"][0]["lead"].is_null(), "a deleted lead is gone");
    w.h.drop().await;
}

#[tokio::test]
async fn codes_run_out_and_are_few() {
    let w = world().await;
    let id = w.survey().await;
    let token = w.share(&id, "verified").await;
    let visit = w.begin(&token, "").await;
    let finish = json!({ "action": "finish", "visit": visit, "answers": { "q1": "A", "q2": "1" }, "email": "a@b.co" });
    let step = |action: &str, code: &str| json!({ "action": action, "visit": visit, "code": code });
    w.did(&token, finish).await;
    let code = w.code().await;
    let wrong = if code == "111111" { "222222" } else { "111111" };
    for _ in 0..5 {
        assert_eq!(
            w.act(&token, step("verify", wrong)).await.1["error"],
            "This is not the code we sent."
        );
    }
    assert_eq!(
        w.act(&token, step("verify", &code)).await.1["error"],
        "This code has run out. Ask for a new one.",
        "five tries, then not even the right one"
    );
    for _ in 0..4 {
        w.later(doc! { "codeAt": DateTime::from_millis(0) }).await;
        w.did(&token, step("resend", "")).await;
    }
    w.later(doc! { "codeAt": DateTime::from_millis(0) }).await;
    assert_eq!(
        w.act(&token, step("resend", "")).await.0,
        StatusCode::TOO_MANY_REQUESTS,
        "five codes an hour for an address"
    );
    let code = w.code().await;
    w.later(doc! { "codeUntil": DateTime::from_millis(0) })
        .await;
    assert_eq!(
        w.act(&token, step("verify", &code)).await.0,
        StatusCode::BAD_REQUEST,
        "ten minutes are over"
    );
    // Somebody proves nothing about this address with a code that went to their own.
    let other = w.begin(&token, "").await;
    let sent = |email: &str| json!({ "action": "finish", "visit": other, "answers": { "q1": "A", "q2": "1" }, "email": email });
    w.did(&token, sent("c@d.co")).await;
    let code = w.code().await;
    let (full, _) = w.act(&token, sent("a@b.co")).await;
    assert_eq!(full, StatusCode::TOO_MANY_REQUESTS);
    let prove = json!({ "action": "verify", "visit": other, "code": code });
    assert_eq!(w.act(&token, prove).await.0, StatusCode::BAD_REQUEST);
    let t = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/surveys/{id}/insights"),
            None,
        )
        .await;
    assert_eq!(
        (&t["totals"]["waiting"], &t["totals"]["completions"]),
        (&json!(2), &json!(0)),
        "answers nobody proved do not count"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_numbers_of_every_survey_and_of_one() {
    let w = world().await;
    let id = w.survey().await;
    let token = w.share(&id, "anonymous").await;
    for (source, name, stars, nps) in [("news", "A", "5", "10"), ("news", "B", "4", "3")] {
        let visit = w.begin(&token, source).await;
        let answers = json!({ "q1": name, "q2": stars, "q3": nps });
        w.did(
            &token,
            json!({ "action": "finish", "visit": visit, "answers": answers }),
        )
        .await;
    }
    w.begin(&token, "").await;
    let d = w
        .ok(
            &w.member,
            Method::GET,
            "/survey-dashboard?range=today&utcOffset=0",
            None,
        )
        .await;
    assert_eq!(
        (&d["totals"]["views"], &d["totals"]["completions"]),
        (&json!(3), &json!(2))
    );
    assert_eq!(d["states"], json!({ "live": 1, "closed": 0, "none": 0 }));
    assert_eq!(
        d["sources"],
        json!([{ "key": "news", "views": 2, "completions": 2 }, { "key": "", "views": 1, "completions": 0 }])
    );
    assert_eq!(d["devices"][0]["key"], "phone");
    assert_eq!(d["surveys"][0]["id"], id);
    let i = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/surveys/{id}/insights"),
            None,
        )
        .await;
    assert_eq!(i["questions"][1]["average"], 4.5);
    assert_eq!(i["questions"][2]["nps"]["score"], 0.0);
    assert_eq!(i["questions"][3]["answered"], 0);
    assert_eq!(i["trend"]["points"].as_array().unwrap().len(), 1);
    let old = w
        .ok(
            &w.member,
            Method::GET,
            "/survey-dashboard?range=custom&from=2020-01-01&to=2020-01-31",
            None,
        )
        .await;
    assert_eq!(old["totals"]["views"], 0);
    for path in [
        "/survey-dashboard?range=never".to_owned(),
        "/survey-dashboard?range=custom&from=x".to_owned(),
        format!("/surveys/{id}/responses?state=odd"),
    ] {
        let (s, v) = w.to("acme", &w.member, Method::GET, &path, None).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{path}: {v}");
    }

    let theirs = w
        .to("other", &w.stranger, Method::GET, "/survey-dashboard", None)
        .await
        .1;
    assert_eq!(theirs["totals"]["views"], 0);
    assert_eq!(theirs["surveys"], json!([]));
    for path in ["insights", "responses"] {
        let path = format!("/surveys/{id}/{path}");
        let there = w.to("other", &w.stranger, Method::GET, &path, None).await.0;
        assert_eq!(there, StatusCode::NOT_FOUND);
        let here = w.to("acme", &w.stranger, Method::GET, &path, None).await.0;
        assert!(here.is_client_error());
    }

    let list = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/surveys/{id}/responses?page=1"),
            None,
        )
        .await;
    assert_eq!(
        (&list["total"], &list["pageSize"]),
        (&json!(2), &json!(25)),
        "who only looked is not a response"
    );
    let gone = format!(
        "/survey-responses/{}",
        list["items"][0]["id"].as_str().unwrap()
    );
    let (s, _) = w.to("acme", &w.member, Method::DELETE, &gone, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .to("other", &w.stranger, Method::DELETE, &gone, None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.ok(&w.owner, Method::DELETE, &gone, None).await;
    let off = json!({ "title": "After", "active": false, "questions": [{ "type": "TEXT", "label": "Name" }] });
    w.ok(&w.owner, Method::PUT, &format!("/surveys/{id}"), Some(off))
        .await;
    let (s, _) =
        w.h.call(Method::GET, &format!("/api/t/{token}"), None, None)
            .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "a survey that is off is closed");
    w.ok(&w.owner, Method::DELETE, &format!("/surveys/{id}"), None)
        .await;
    let (s, _) =
        w.h.call(Method::GET, &format!("/api/t/{token}"), None, None)
            .await;
    assert_eq!(s, StatusCode::GONE);
    let left = w.h.records.db.collection::<Document>("crm_survey_visits");
    assert_eq!(left.count_documents(doc! {}).await.unwrap(), 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_survey_that_is_off_is_not_shared() {
    let w = world().await;
    let off = json!({ "title": "Off", "active": false, "questions": [{ "type": "TEXT", "label": "Name" }] });
    let v = w.ok(&w.owner, Method::POST, "/surveys", Some(off)).await;
    let path = format!("/surveys/{}/share", v["id"].as_str().unwrap());
    let (s, v) = w
        .to(
            "acme",
            &w.owner,
            Method::PUT,
            &path,
            Some(json!({ "mode": "anonymous" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn assistants_share_read_and_stop_surveys() {
    let w = world().await;
    let id = w.survey().await;
    let mut mcp = w.h.mcp().await;
    let share = json!({ "org": "acme", "reason": "Ask guests", "survey": id, "mode": "anonymous" });
    assert!(
        mcp.call("crm_share_survey", share.clone()).await.is_err(),
        "the user is asked first"
    );
    let sure = |mut v: Value| {
        v["confirm"] = json!(true);
        v
    };
    let v = mcp.call("crm_share_survey", sure(share)).await.unwrap();
    let token = v["share"]["url"]
        .as_str()
        .unwrap()
        .rsplit("/s/")
        .next()
        .unwrap()
        .to_owned();
    let visit = w.begin(&token, "").await;
    w.did(
        &token,
        json!({ "action": "finish", "visit": visit, "answers": { "q1": "A", "q2": "3" } }),
    )
    .await;
    let d = mcp
        .call(
            "crm_survey_dashboard",
            json!({ "org": "acme", "range": "month" }),
        )
        .await
        .unwrap();
    assert_eq!(d["totals"]["completions"], 1);
    let i = mcp
        .call(
            "crm_survey_insights",
            json!({ "org": "acme", "survey": id }),
        )
        .await
        .unwrap();
    assert_eq!(i["questions"][1]["average"], 3.0);
    let list = mcp
        .call(
            "crm_list_survey_responses",
            json!({ "org": "acme", "survey": id }),
        )
        .await
        .unwrap();
    let one = list["items"][0]["id"].clone();
    let elsewhere = json!({ "org": "other", "survey": id });
    assert!(
        mcp.call("crm_list_survey_responses", elsewhere)
            .await
            .is_err()
    );
    let erase = sure(json!({ "org": "acme", "reason": "Spam", "id": one }));
    mcp.call("crm_delete_survey_response", erase).await.unwrap();
    let stop = sure(json!({ "org": "acme", "reason": "Over", "survey": id }));
    let v = mcp.call("crm_stop_survey", stop).await.unwrap();
    assert_eq!(v["share"]["state"], "closed");
    let gone = sure(json!({ "org": "acme", "reason": "Old", "survey": id }));
    mcp.call("crm_delete_survey", gone.clone()).await.unwrap();
    assert!(mcp.call("crm_delete_survey", gone).await.is_err());
    w.h.drop().await;
}

#[tokio::test]
async fn a_link_closes_after_its_last_day_or_its_last_answer() {
    let w = world().await;
    let id = w.survey().await;
    let path = format!("/surveys/{id}/share");
    let share = |closes: &str, most: Value| json!({ "mode": "anonymous", "closesOn": closes, "maxAnswers": most });
    for (body, field) in [
        (share("2020-01-01", Value::Null), "closesOn"),
        (share("2026-02-31", Value::Null), "closesOn"),
        (share("", json!(0)), "maxAnswers"),
    ] {
        let (s, v) = w.to("acme", &w.owner, Method::PUT, &path, Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let open = async |body: Value| {
        let v = w.ok(&w.owner, Method::PUT, &path, Some(body)).await;
        let url = v["share"]["url"].as_str().unwrap().to_owned();
        url.rsplit("/s/").next().unwrap().to_owned()
    };
    let state =
        async || w.ok(&w.owner, Method::GET, "/surveys", None).await["surveys"][0]["share"].clone();
    let token = open(share("2999-12-31", json!(1))).await;
    assert_eq!(
        (&state().await["closesOn"], &state().await["maxAnswers"]),
        (&json!("2999-12-31"), &json!(1))
    );
    let (first, late) = (w.begin(&token, "").await, w.begin(&token, "").await);
    let finish = |visit: &str| json!({ "action": "finish", "visit": visit, "answers": { "q1": "A", "q2": "3" } });
    w.did(&token, finish(&first)).await;
    assert_eq!(state().await["state"], "closed");
    assert!(!w.act(&token, finish(&late)).await.0.is_success());

    // Shared again it counts from the start; then its last day passes.
    let token = open(share("", json!(1))).await;
    w.begin(&token, "").await;
    let surveys = crate::store::coll(&w.h.records.db, crate::leads::surveys::SURVEYS);
    let past = doc! { "$set": { "share.closesOn": "2020-01-01" } };
    surveys.update_one(doc! { "_id": &id }, past).await.unwrap();
    let (s, v) = w
        .act(
            &token,
            json!({ "action": "open", "source": "", "device": "phone" }),
        )
        .await;
    assert_eq!(
        (s, &v["error"]),
        (StatusCode::NOT_FOUND, &json!("This survey is closed."))
    );
    assert_eq!(state().await["state"], "closed");
    w.h.drop().await;
}
