//! What people write back, and the do-not-contact list, end to end against MongoDB.

use crate::do_not_contact::verdict;
use crate::tests::{ORG, World, world};
use crate::util::{instant, now_ms};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const DAY: i64 = 86_400_000;

impl World {
    async fn whatsapp_in(&self, from: &str, words: &str, at: i64) {
        self.inbound(
            "messages",
            json!({ "channel": "whatsapp", "from": from, "text": words, "at": instant(at) }),
        )
        .await;
    }

    async fn mail_in(&self, from: &str, words: &str, automated: bool, at: i64) {
        let v = json!({ "channel": "email", "from": from, "subject": "Re: Spring", "text": words,
            "automated": automated, "at": instant(at) });
        self.inbound("emails", v).await;
    }

    async fn inbound(&self, what: &str, values: Value) {
        let data =
            json!({ "id": "i1", "title": "x", "values": values, "changed": [], "source": null });
        let kind = format!("integrations.inbound-{what}.created");
        let ev = Envelope::new(&kind, "integrations", ORG, "integrations@events", 0, data);
        self.h.send(ev).await;
    }

    async fn listed(&self, query: &str) -> Value {
        let path = format!("/do-not-contact?{query}");
        self.ok(&self.member, Method::GET, &path, None).await
    }

    async fn reached(&self, contact: &str, more: Value) -> String {
        let campaign = json!({ "name": "Spring", "channel": "email", "status": "completed" });
        let campaign = self.seed("campaigns", campaign).await;
        let mut v = json!({ "title": "Somebody", "campaign": campaign, "channel": "email", "contact": contact, "status": "sent",
            "queuedAt": instant(now_ms() - DAY), "sentAt": instant(now_ms() - DAY) });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        self.seed("campaign-recipients", v).await
    }

    async fn enrolled(&self, sequence: &str, contact: &str, status: &str) -> String {
        self.seed(
            "enrollments",
            json!({ "title": "x", "sequence": sequence, "contact": contact, "status": status }),
        )
        .await
    }

    async fn sequence(&self, name: &str, stop: bool) -> String {
        self.seed(
            "sequences",
            json!({ "name": name, "steps": "[]", "stopOnReply": stop, "active": true }),
        )
        .await
    }
}

#[tokio::test]
async fn stop_on_whatsapp_is_a_no_until_start() {
    let w = world().await;
    let (list, ids) = w.audience().await;
    let asha = &ids[0];
    let seq = w.sequence("Welcome", false).await;
    let e = w.enrolled(&seq, asha, "active").await;
    let r = w
        .reached(
            asha,
            json!({ "channel": "whatsapp", "phone": "+91 98765 43210" }),
        )
        .await;
    w.whatsapp_in("919876543210", " STOP. ", now_ms() + 1000)
        .await;
    assert_eq!(w.values("contacts", asha).await["whatsappOptedOut"], true);
    let r = w.values("campaign-recipients", &r).await;
    assert!(r["unsubscribedAt"].is_string() && r.get("repliedAt").is_none_or(Value::is_null));
    assert_eq!(w.values("enrollments", &e).await["status"], "opted-out");
    let all = w.listed("q=%2B91+98765-43210").await;
    assert_eq!(
        (&all["total"], &all["asked"]["why"]),
        (&json!(1), &json!("Asked not to get marketing"))
    );
    assert_eq!(all["items"][0]["source"], "whatsapp");
    // A new contact with the same number gets nothing either.
    let again = json!({ "name": "Asha again", "phone": "+91 9876543210" });
    let again = w.seed("contacts", again).await;
    let c = json!({ "name": "News", "channel": "whatsapp", "audience": list, "template": "hello" });
    let c = w.seed("campaigns", c).await;
    let out = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/campaigns/{c}/people?show=left-out"),
            None,
        )
        .await;
    let why = |id: &str| {
        let all = out["items"].as_array().unwrap();
        all.iter().find(|p| p["id"] == *id).unwrap()["reason"].clone()
    };
    assert_eq!(why(&again), "Asked not to get marketing");
    // START undoes it, for the contacts too; a second START and a second STOP of nobody known change nothing.
    w.whatsapp_in("919876543210", "Start", now_ms()).await;
    assert_eq!(w.values("contacts", asha).await["whatsappOptedOut"], false);
    w.whatsapp_in("919876543210", "Start", now_ms()).await;
    assert_eq!(w.listed("").await["total"], 0);
    assert_eq!(
        w.listed("lifted=true").await["items"][0]["history"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    w.whatsapp_in("", "stop", now_ms()).await;
    assert_eq!(w.listed("").await["total"], 0);
    let log = w
        .ok(&w.member, Method::GET, "/preferences/summary", None)
        .await;
    assert_eq!((&log["optOuts"], &log["cameBack"]), (&json!(1), &json!(1)));
    w.h.drop().await;
}

#[tokio::test]
async fn an_answer_counts_for_its_campaign_and_ends_sequences() {
    let w = world().await;
    let (_, ids) = w.audience().await;
    let (asha, ben) = (&ids[0], &ids[1]);
    let (ends, goes_on) = (
        w.sequence("Ends", true).await,
        w.sequence("Goes on", false).await,
    );
    let stopped = w.enrolled(&ends, ben, "paused").await;
    let kept = w.enrolled(&goes_on, ben, "active").await;
    let done = w.enrolled(&ends, asha, "done").await;
    let task =
        json!({ "title": "Write to Ben", "kind": "dm", "status": "open", "enrollment": stopped });
    let task = w.seed("tasks", task).await;
    let mail = json!({ "email": "ben@example.com" });
    let r = w.reached(ben, mail.clone()).await;
    let old = json!({ "email": "ben@example.com", "queuedAt": instant(now_ms() - 40 * DAY) });
    let old = w.reached(ben, old).await;
    let at = now_ms() + 1000;
    // An answering machine is nobody.
    w.mail_in("ben@example.com", "I am away", true, at).await;
    assert_eq!(w.values("enrollments", &stopped).await["status"], "paused");
    w.mail_in("Ben@Example.com", "Tell me more", false, at)
        .await;
    let v = w.values("campaign-recipients", &r).await;
    assert_eq!(
        (&v["repliedAt"], &v["opens"], &v["status"]),
        (&json!(instant(at)), &json!(1), &json!("delivered"))
    );
    assert!(
        w.values("campaign-recipients", &old)
            .await
            .get("repliedAt")
            .is_none_or(Value::is_null)
    );
    assert_eq!(w.values("enrollments", &stopped).await["status"], "replied");
    assert_eq!(
        w.values("enrollments", &stopped).await["lastEvent"],
        "Replied by email"
    );
    assert_eq!(w.values("tasks", &task).await["status"], "cancelled");
    assert_eq!(w.values("enrollments", &kept).await["status"], "active");
    assert_eq!(w.values("enrollments", &done).await["status"], "done");
    assert_eq!(
        w.values("contacts", ben).await["lastActivity"],
        json!(instant(at))
    );
    // Told twice, or once more an hour later: the first answer stays.
    w.mail_in("ben@example.com", "And one more", false, at + 7000)
        .await;
    assert_eq!(
        w.values("campaign-recipients", &r).await["repliedAt"],
        json!(instant(at))
    );
    // Somebody put in after an old message was written keeps getting theirs.
    let cara = &ids[2];
    let late = w.enrolled(&ends, cara, "active").await;
    w.mail_in("cara@example.com", "From last week", false, at - 7 * DAY)
        .await;
    assert_eq!(w.values("enrollments", &late).await["status"], "active");
    // One word by email is an opt-out.
    w.mail_in("ben@example.com", "\nUnsubscribe\n> Hi Ben", false, at)
        .await;
    assert_eq!(
        w.values("contacts", ben).await["optedOut"],
        json!(["marketing"])
    );
    assert_eq!(
        w.listed("why=unsubscribed").await["items"][0]["source"],
        "reply"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn mail_that_comes_back_for_good_stops_mail() {
    for (error, is) in [
        (
            "550 5.1.1 The email account that you tried to reach does not exist",
            Some("bounced"),
        ),
        ("Spam Reporting Address", Some("complaint")),
        ("550 5.2.2 Full mailbox", None),
        ("Sender address does not exist", None),
        ("Connection timed out", None),
    ] {
        assert_eq!(verdict(error), is, "{error}");
    }
    let w = world().await;
    w.audience().await;
    let failed = |channel: &str, to: &str, error: &str| json!({ "status": "failed", "channel": channel, "recipient": to, "error": error });
    w.say(
        "none",
        "updated",
        failed("email", "ben@example.com", "550 No such user"),
    )
    .await;
    w.say(
        "none",
        "updated",
        failed("email", "asha@example.com", "Mailbox full"),
    )
    .await;
    w.say(
        "none",
        "created",
        failed("whatsapp", "+919876543210", "(131050) not delivered"),
    )
    .await;
    w.say("none", "updated", json!({ "status": "sent", "channel": "email", "recipient": "cara@example.com", "error": "no such user" })).await;
    // Only a mail server's own words count, and only about a contact.
    let words = "550 5.1.1 user unknown <cara@example.com>: said mx.example.com. To: nobody@example.com asha@example.com";
    w.mail_in("someone@example.com", words, true, now_ms())
        .await;
    let all = w.listed("").await;
    assert_eq!(
        all["counts"],
        json!({ "bounced": 1, "unsubscribed": 1, "complaint": 0, "do-not-contact": 0 })
    );
    w.mail_in("MAILER-DAEMON@mx.example.com", words, true, now_ms())
        .await;
    let all = w.listed("why=bounced").await;
    let who: Vec<&Value> = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["address"])
        .collect();
    assert_eq!(who, ["cara@example.com", "ben@example.com"]);
    // The next campaign leaves them out.
    let list = w
        .seed(
            "audiences",
            json!({ "name": "All", "kind": "segment", "mode": "live" }),
        )
        .await;
    let c = w.email(&list).await;
    let people = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/campaigns/{c}/people"),
            None,
        )
        .await;
    assert_eq!(people["reached"], 1);
    assert!(
        people["reasons"]
            .to_string()
            .contains("Emails to this address come back"),
        "{people}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_team_keeps_the_do_not_contact_list() {
    let w = world().await;
    let (_, ids) = w.audience().await;
    let add = |v: Value| w.ok(&w.member, Method::POST, "/do-not-contact", Some(v));
    let paste = "name,email,phone\n\"Asha\",Asha@Example.com,+91 98765 43210\nEva <eva@other.org>; asha@example.com\nbad@nowhere";
    let done = add(json!({ "addresses": paste, "why": "do-not-contact", "note": "Asked on the phone", "fromFile": true })).await;
    assert_eq!(
        done,
        json!({ "added": 3, "already": 0, "bad": 1, "badOnes": ["bad@nowhere"] })
    );
    let done =
        add(json!({ "addresses": "eva@other.org\nnew@other.org", "why": "do-not-contact" })).await;
    assert_eq!((&done["added"], &done["already"]), (&json!(1), &json!(1)));
    for (body, field) in [
        (
            json!({ "addresses": "x", "why": "do-not-contact" }),
            "addresses",
        ),
        (json!({ "addresses": "a@b.co", "why": "spite" }), "why"),
        (
            json!({ "addresses": "a@b.co", "why": "bounced", "note": "x".repeat(501) }),
            "note",
        ),
        (
            json!({ "addresses": (0..5001).map(|n| format!("p{n}@b.co\n")).collect::<String>(), "why": "bounced" }),
            "addresses",
        ),
    ] {
        let (s, v) = w
            .call(&w.member, Method::POST, "/do-not-contact", Some(body))
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let found = w.listed("q=EVA&why=do-not-contact").await;
    assert_eq!(
        (
            &found["total"],
            &found["items"][0]["source"],
            &found["asked"]
        ),
        (&json!(1), &json!("import"), &Value::Null)
    );
    let eva = found["items"][0]["id"].as_str().unwrap().to_owned();
    let path = format!("/do-not-contact/{eva}");
    // A sequence does not write to them either.
    let steps = json!([{ "kind": "email", "subject": "Hi", "body": "Hello" }]).to_string();
    let seq = json!({ "name": "One", "steps": steps, "dailyLimit": 10, "quietStart": 0, "quietEnd": 0, "active": true });
    let seq = w.seed("sequences", seq).await;
    let e = w.enrolled(&seq, &ids[0], "active").await;
    let due = json!({ "status": "active", "nextAt": instant(now_ms() - 1000) });
    let due = due.as_object().unwrap().clone();
    crate::social::keep(&w.h.records, ORG, "enrollments", &e, &due, "x@example.com")
        .await
        .unwrap();
    crate::api_outreach::run(&w.h.records, ORG, now_ms(), "https://m.example.com", "test")
        .await
        .unwrap();
    let e = w.values("enrollments", &e).await;
    assert_eq!(
        (&e["status"], &e["lastEvent"]),
        (&json!("opted-out"), &json!("On the do-not-contact list"))
    );

    // Any member lifts what the team wrote; a person's own no only an owner or admin.
    let v = w
        .ok(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "lifted": true, "note": "Wrong one" })),
        )
        .await;
    assert_eq!(
        (&v["lifted"], &v["note"]),
        (&json!(true), &json!("Wrong one"))
    );
    assert_eq!(v["history"].as_array().unwrap().len(), 3);
    w.ok(
        &w.member,
        Method::POST,
        &path,
        Some(json!({ "lifted": false })),
    )
    .await;
    let long = Some(json!({ "note": "x".repeat(501) }));
    let (s, _) = w.call(&w.member, Method::POST, &path, long).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let no = json!({ "email": "ben@example.com", "category": "marketing", "enabled": false });
    w.ok(&w.owner, Method::POST, "/preferences/set", Some(no))
        .await;
    w.whatsapp_in("+91 98765 43210", "stop", now_ms()).await;
    let ben = w.listed("q=ben@example.com").await;
    assert_eq!(ben["asked"]["why"], "Asked not to get marketing");
    let asha = w.listed("q=9876543210").await;
    // The person's own word replaced the team's reason.
    assert_eq!(asha["items"][0]["reason"], "unsubscribed");
    for one in [&ben, &asha] {
        let path = format!(
            "/do-not-contact/{}",
            one["items"][0]["id"].as_str().unwrap()
        );
        let lift = Some(json!({ "lifted": true }));
        let (s, _) = w.call(&w.member, Method::POST, &path, lift.clone()).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        w.ok(&w.owner, Method::POST, &path, lift).await;
    }
    assert!(w.values("contacts", &ids[1]).await["optedOut"].is_null());
    assert_eq!(
        w.values("contacts", &ids[0]).await["whatsappOptedOut"],
        false
    );
    // Somebody who opted out before there was a list is found too.
    assert_eq!(
        w.listed("q=cara@example.com").await["asked"]["why"],
        "Asked not to get marketing"
    );
    let add = Some(json!({ "addresses": "cara@example.com", "why": "complaint" }));
    w.ok(&w.member, Method::POST, "/do-not-contact", add).await;
    let back = json!({ "email": "cara@example.com", "category": "marketing", "enabled": true });
    w.ok(&w.owner, Method::POST, "/preferences/set", Some(back))
        .await;
    assert_eq!(
        w.listed("q=cara@example.com").await["asked"]["why"],
        Value::Null
    );
    w.foreign(Method::POST, &path.clone(), json!({ "lifted": true }))
        .await;

    // The same for an AI client, which lifts no person's own no.
    let mut mcp = w.h.mcp().await;
    let all = mcp
        .call("list_do_not_contact", json!({ "org": ORG, "q": "eva" }))
        .await
        .unwrap();
    assert_eq!(all["total"], 1, "{all}");
    let more = json!({ "org": ORG, "addresses": "zed@example.com", "why": "complaint", "reason": "She asked" });
    assert_eq!(
        mcp.call("add_do_not_contact", more).await.unwrap()["added"],
        1
    );
    let zed = w.listed("q=zed").await["items"][0]["id"].clone();
    let lift =
        json!({ "org": ORG, "entry_id": zed, "lifted": true, "reason": "Wrong", "confirm": true });
    let no = mcp.call("change_do_not_contact", lift).await.unwrap_err();
    assert!(no.contains("owner or admin"), "{no}");
    w.h.drop().await;
}
