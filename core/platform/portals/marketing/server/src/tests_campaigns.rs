//! Email and WhatsApp campaigns end to end: the check, the launch, the clock, what Communications answers, opens and
//! clicks, and what stays locked.

use crate::campaign_engine::{self as engine, RECIPIENTS};
use crate::tests::{BROWSER, ORG, World, world};
use crate::util::{DAY_MS, MINUTE_MS, day_key, instant, now_ms};
use axum::http::{Method, StatusCode};
use http_body_util::BodyExt;
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Map, Value, json};

const ORIGIN: &str = "https://m.example";

impl World {
    pub async fn ok(&self, who: &str, method: Method, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.call(who, method, path, body).await;
        assert_eq!(s, StatusCode::OK, "{path}: {v}");
        v
    }

    pub async fn refused(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
        status: StatusCode,
    ) -> Value {
        let (s, v) = self.call(who, method, path, body).await;
        assert_eq!(s, status, "{path}: {v}");
        v
    }

    /// One pass of the clock.
    pub async fn pass(&self, now: i64) {
        engine::run(&self.h.records, ORG, ORIGIN, now)
            .await
            .unwrap_or_else(|e| panic!("{} {:?}", e.message, e.extra));
    }

    pub async fn status(&self, campaign: &str) -> String {
        self.values("campaigns", campaign).await["status"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// The recipient record of a contact.
    pub async fn got(&self, campaign: &str, contact: &str) -> (String, Map<String, Value>) {
        let mut m = Map::new();
        m.insert("campaign".into(), json!(campaign));
        m.insert("contact".into(), json!(contact));
        let r = self.h.records.all(ORG, RECIPIENTS, &m).await.unwrap();
        assert_eq!(r.len(), 1, "one record per person");
        (r[0].id.clone(), r[0].values.clone())
    }

    /// Communications' word on the message of a recipient.
    pub async fn say(&self, task: &str, kind: &str, values: Value) {
        let data = json!({ "id": "m1", "title": "x", "values": values, "changed": ["status"], "source": format!("marketing.tasks:{task}") });
        self.h
            .send(Envelope::new(
                &format!("communications.messages.{kind}"),
                "communications",
                ORG,
                "x@example.com",
                3,
                data,
            ))
            .await;
    }

    /// Four contacts (one opted out, one without an email) in a live list of everybody.
    pub async fn audience(&self) -> (String, Vec<String>) {
        let list = self
            .seed(
                "audiences",
                json!({ "name": "Everyone", "kind": "segment", "mode": "live" }),
            )
            .await;
        let mut ids = Vec::new();
        for c in [
            json!({ "name": "Asha Rao", "email": "asha@example.com", "phone": "+91 98765 43210", "city": "Pune" }),
            json!({ "name": "Ben", "email": "ben@example.com" }),
            json!({ "name": "Cara", "email": "cara@example.com", "optedOut": ["marketing"] }),
            json!({ "name": "Dev", "phone": "+91 98765 00000", "whatsappOptedOut": true }),
        ] {
            ids.push(self.seed("contacts", c).await);
        }
        (list, ids)
    }

    pub async fn email(&self, list: &str) -> String {
        self.seed("campaigns", json!({
            "name": "Spring sale", "channel": "email", "audience": list, "subject": "Hi {{first_name|there}}", "preheader": "For {{city|you}}",
            "body": "Hello {{name}}\n\nSee https://shop.example.com/sale?x=1 or https://shop.example.com/new",
        }))
        .await
    }

    pub async fn no_quiet(&self, more: Value) -> Value {
        let mut s = self
            .ok(&self.member, Method::GET, "/campaigns/settings", None)
            .await;
        s["quietOn"] = json!(false);
        for (k, v) in more.as_object().unwrap() {
            s[k] = v.clone();
        }
        self.ok(&self.owner, Method::PUT, "/campaigns/settings", Some(s))
            .await
    }
}

fn path_of(body: &str, kind: &str) -> String {
    let at = body
        .find(&format!("{ORIGIN}/api/p/{ORG}/{kind}/"))
        .unwrap_or_else(|| panic!("no {kind} address in {body}"));
    body[at + ORIGIN.len()..]
        .split('"')
        .next()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn an_email_campaign_goes_out_and_hears_back() {
    let w = world().await;
    let (list, people) = w.audience().await;
    let c = w.email(&list).await;
    let base = format!("/campaigns/{c}");

    // Before: who gets it, and what they get.
    let check = w
        .ok(&w.member, Method::GET, &format!("{base}/people"), None)
        .await;
    assert_eq!(
        (&check["reached"], &check["leftOut"]),
        (&json!(2), &json!(2))
    );
    assert_eq!(check["items"][0]["name"], "Asha Rao");
    let out = w
        .ok(
            &w.member,
            Method::GET,
            &format!("{base}/people?show=left-out&q=cara"),
            None,
        )
        .await;
    assert_eq!(out["items"][0]["reason"], "Opted out of marketing email");
    assert_eq!(out["total"], 1);
    let seen = w
        .ok(
            &w.member,
            Method::GET,
            &format!("{base}/preview?contact={}", people[1]),
            None,
        )
        .await;
    assert_eq!(seen["subject"], "Hi Ben");
    assert_eq!(seen["preheader"], "For you");
    assert_eq!(seen["problems"], json!({}));
    assert!(!seen["body"].as_str().unwrap().contains("/api/p/acme/o/"));

    // Launching is for managers, once.
    let go = format!("{base}/do/launch");
    w.refused(&w.member, Method::POST, &go, None, StatusCode::FORBIDDEN)
        .await;
    let done = w.ok(&w.owner, Method::POST, &go, None).await;
    assert_eq!(done["reached"], 2);
    assert_eq!(done["campaign"]["values"]["status"], "active");
    w.refused(&w.owner, Method::POST, &go, None, StatusCode::CONFLICT)
        .await;

    // The clock lists everybody, but nothing goes out in quiet hours.
    let night = crate::util::parse_instant("2026-12-18T18:30:00Z").unwrap();
    w.pass(night).await;
    assert_eq!(w.got(&c, &people[0]).await.1["status"], "pending");
    assert_eq!(w.got(&c, &people[2]).await.1["status"], "skipped");
    assert_eq!(w.got(&c, &people[3]).await.1["reason"], "No email address");
    w.no_quiet(json!({ "emailPerMinute": 1 })).await;
    let now = now_ms();
    w.pass(now).await;
    let (_, asha) = w.got(&c, &people[0]).await;
    assert_eq!(asha["status"], "queued");
    assert_eq!(w.got(&c, &people[1]).await.1["status"], "pending");
    w.pass(now + 1000).await; // one a minute
    assert_eq!(w.got(&c, &people[1]).await.1["status"], "pending");
    assert_eq!(w.status(&c).await, "active");
    w.pass(now + 2 * MINUTE_MS).await;
    let (ben_id, ben) = w.got(&c, &people[1]).await;
    assert_eq!(ben["status"], "queued");
    assert_eq!(w.status(&c).await, "completed");

    // One task each, with the tracked links.
    let tasks = w.h.records.all(ORG, "tasks", &Map::new()).await.unwrap();
    assert_eq!(tasks.len(), 2);
    let task = &tasks[0].values;
    assert_eq!(task["toEmail"], "asha@example.com");
    assert_eq!(task["subject"], "Hi Asha");
    let body = task["body"].as_str().unwrap().to_owned();
    assert!(body.contains("For Pune") && body.contains("Hello Asha Rao"));
    assert!(body.contains("Acme"), "the organization's name");

    // Communications answers, in whatever order.
    let asha_task = asha["task"].as_str().unwrap();
    w.say(
        asha_task,
        "updated",
        json!({ "status": "delivered", "deliveredAt": "2026-12-18T10:01:00Z" }),
    )
    .await;
    w.say(
        asha_task,
        "updated",
        json!({ "status": "sent", "sentAt": "2026-12-18T10:00:00Z" }),
    )
    .await;
    let (_, asha) = w.got(&c, &people[0]).await;
    assert_eq!(asha["status"], "delivered");
    assert_eq!(asha["deliveredAt"], "2026-12-18T10:01:00Z");
    let ben_task = ben["task"].as_str().unwrap().to_owned();
    w.say(
        &ben_task,
        "updated",
        json!({ "status": "failed", "error": "Mailbox full\nTry later" }),
    )
    .await;
    assert_eq!(
        w.got(&c, &people[1]).await.1["reason"],
        "Mailbox full Try later"
    );
    for (task, values) in [
        ("nope", json!({ "status": "sent" })),
        (asha_task, json!({ "status": "held" })),
    ] {
        w.say(task, "updated", values).await;
    }

    // Opens and clicks: people count, crawlers do not, and a wrong signature goes nowhere.
    let open = path_of(&body, "o");
    let click = path_of(&body, "c");
    let (s, h, _) = w
        .public(&open, &[("user-agent", "SomeBot/1.0 (crawler)")])
        .await;
    assert_eq!(
        (s, h["content-type"].to_str().unwrap()),
        (StatusCode::OK, "image/gif")
    );
    w.public(&open, &[("user-agent", "Mozilla/5.0")]).await; // a mail app, on its own
    assert_eq!(w.got(&c, &people[0]).await.1["openedAt"], Value::Null);
    for _ in 0..2 {
        w.public(&open, &[("user-agent", BROWSER), ("sec-gpc", "1")])
            .await;
    }
    let (s, h, _) = w
        .public(&click, &[("user-agent", BROWSER), ("cf-ipcountry", "in")])
        .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let to = h["location"].to_str().unwrap();
    assert!(
        to.starts_with("https://shop.example.com/sale?x=1&utm_source=email")
            && to.contains("utm_campaign=spring_sale"),
        "{to}"
    );
    let last = if click.ends_with('0') { "1" } else { "0" };
    let wrong = format!("{}{last}", &click[..click.len() - 1]);
    let (s, _, _) = w.public(&wrong, &[("user-agent", BROWSER)]).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (asha_id, asha) = w.got(&c, &people[0]).await;
    assert_eq!((&asha["opens"], &asha["clicks"]), (&json!(2), &json!(1)));
    assert!(asha["clickedAt"].is_string());

    // Leaving through the campaign's link, and coming back.
    let at = body.find("/api/p/acme/unsubscribe").unwrap();
    let unsubscribe = body[at..].split('"').next().unwrap().replace("&amp;", "&");
    let (s, _, html) = w.public(&unsubscribe, &[]).await;
    assert!(s.is_success() && html.contains(&format!("r={asha_id}")));
    assert_eq!(w.got(&c, &people[0]).await.1["unsubscribedAt"], Value::Null);
    let stop = format!("{unsubscribe}&c=marketing&confirm=1");
    w.public(&stop, &[]).await;
    assert!(w.got(&c, &people[0]).await.1["unsubscribedAt"].is_string());

    // The results.
    w.pass(now + 3 * MINUTE_MS).await;
    let v = w.values("campaigns", &c).await;
    assert_eq!(v["recipients"].as_f64(), Some(1.0));
    assert_eq!(v["opens"].as_f64(), Some(1.0));
    assert_eq!(v["clicks"].as_f64(), Some(1.0));
    assert_eq!(v["unsubscribes"].as_f64(), Some(1.0));
    let d = w
        .ok(&w.member, Method::GET, &format!("{base}/detail"), None)
        .await;
    assert_eq!(d["counts"]["all"], 4);
    assert_eq!(d["counts"]["reached"], 1);
    assert_eq!(d["counts"]["failed"], 1);
    assert_eq!(d["machineOpens"], 1);
    assert_eq!(
        d["failures"],
        json!([{ "reason": "Mailbox full Try later", "count": 1 }])
    );
    assert_eq!(d["leftOut"].as_array().unwrap().len(), 2);
    assert_eq!(d["links"][0]["clicks"], 1);
    assert_eq!(d["links"][1]["clicks"], 0);
    let phone = json!({ "value": "mobile", "count": d["facts"]["device"][0]["count"] });
    assert_eq!(d["facts"]["device"][0], phone);
    let sum = |list: &str, what: &str| -> i64 {
        let all = d[list].as_array().unwrap().iter();
        all.map(|x| x[what].as_i64().unwrap()).sum()
    };
    assert_eq!(d["hours"].as_array().unwrap().len(), 24);
    assert_eq!((sum("hours", "clicks"), sum("days", "clicks")), (1, 1));
    assert_eq!(sum("hours", "opens"), sum("days", "opens"));
    assert_eq!(d["campaign"]["refs"]["audience"]["title"], "Everyone");

    let list_of = |which: &str| format!("{base}/recipients?which={which}");
    let opened = w.ok(&w.member, Method::GET, &list_of("opened"), None).await;
    assert_eq!(opened["items"][0]["name"], "Asha Rao");
    w.refused(
        &w.member,
        Method::GET,
        &list_of("nonsense"),
        None,
        StatusCode::BAD_REQUEST,
    )
    .await;
    let res =
        w.h.raw(
            Method::GET,
            &format!("/api/o/{ORG}{base}/recipients.csv?which=opened"),
            axum::body::Body::empty(),
            None,
            Some(&w.member),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let name = res.headers()["content-disposition"].to_str().unwrap();
    assert!(name.contains("campaign-people.csv"));
    let csv = res.into_body().collect().await.unwrap().to_bytes();
    let csv = String::from_utf8_lossy(&csv).into_owned();
    assert!(csv.contains("asha@example.com") && !csv.contains("ben@example.com"));

    let story = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/campaign-people/{asha_id}/events"),
            None,
        )
        .await;
    let kinds: Vec<&str> = story["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    for k in [
        "listed",
        "queued",
        "sent",
        "delivered",
        "machine-open",
        "open",
        "click",
        "unsubscribed",
    ] {
        assert!(kinds.contains(&k), "{k} in {kinds:?}");
    }
    let past = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/contacts/{}/campaigns", people[0]),
            None,
        )
        .await;
    assert_eq!(past["items"][0]["campaignName"], "Spring sale");
    assert_eq!((&past["reached"], &past["clicked"]), (&json!(1), &json!(1)));

    let today = day_key(now_ms(), 330);
    let dash = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/campaigns/dashboard?from={today}&to={today}"),
            None,
        )
        .await;
    assert_eq!(dash["totals"]["reached"], 1);
    assert_eq!(dash["totals"]["openRate"], 100.0);
    assert_eq!(dash["channels"][0]["channel"], "email");
    assert_eq!(dash["best"][0]["name"], "Spring sale");
    let hits: i64 = dash["heat"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|d| d.as_array().unwrap())
        .map(|n| n.as_i64().unwrap())
        .sum();
    assert_eq!(hits, 3);
    w.refused(
        &w.member,
        Method::GET,
        "/campaigns/dashboard?from=x&to=y",
        None,
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;

    // A follow-up list, and the failed one again. An answer about the first try no longer counts.
    let kept = w
        .ok(
            &w.member,
            Method::POST,
            &format!("{base}/audience"),
            Some(json!({ "name": "Openers", "which": "opened" })),
        )
        .await;
    assert_eq!(kept["people"], 1);
    let inside = w
        .ok(
            &w.member,
            Method::GET,
            &format!(
                "/audiences/{}/members",
                kept["list"]["id"].as_str().unwrap()
            ),
            None,
        )
        .await;
    assert_eq!(inside["items"][0]["id"], people[0]);
    for (name, which) in [("", "opened"), ("Nobody", "cancelled")] {
        w.refused(
            &w.member,
            Method::POST,
            &format!("{base}/audience"),
            Some(json!({ "name": name, "which": which })),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    }
    let retry = format!("{base}/do/retry");
    let again = w.ok(&w.owner, Method::POST, &retry, None).await;
    assert_eq!(again["retried"], 1);
    w.refused(&w.owner, Method::POST, &retry, None, StatusCode::CONFLICT)
        .await;
    w.pass(now + 9 * MINUTE_MS).await;
    let (_, ben) = w.got(&c, &people[1]).await;
    assert_eq!(
        (&ben["status"], &ben["attempt"]),
        (&json!("queued"), &json!(2))
    );
    w.say(&ben_task, "updated", json!({ "status": "failed" }))
        .await;
    assert_eq!(w.got(&c, &people[1]).await.1["status"], "queued");
    w.say(
        ben["task"].as_str().unwrap(),
        "updated",
        json!({ "status": "sent" }),
    )
    .await;
    assert_eq!(w.got(&c, &people[1]).await.1["status"], "sent");
    assert_eq!(w.got(&c, &people[1]).await.0, ben_id);
    w.refused(
        &w.owner,
        Method::POST,
        &retry,
        None,
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    w.h.drop().await;
}

#[tokio::test]
async fn scheduled_campaigns_wait_pause_and_cancel() {
    let w = world().await;
    let (list, people) = w.audience().await;
    w.no_quiet(json!({})).await;
    let c = w.email(&list).await;
    let at = now_ms() + 60 * MINUTE_MS;
    let mut v = w.values("campaigns", &c).await;
    v.insert("scheduledAt".into(), json!(instant(at)));
    let path = format!("/m/campaigns/{c}");
    let saved = w
        .ok(
            &w.member,
            Method::PUT,
            &path,
            Some(json!({ "values": v, "version": 1 })),
        )
        .await;
    let act = |a: &str| format!("/campaigns/{c}/do/{a}");
    w.refused(
        &w.owner,
        Method::POST,
        &act("pause"),
        None,
        StatusCode::CONFLICT,
    )
    .await;
    let r = w.ok(&w.owner, Method::POST, &act("launch"), None).await;
    assert_eq!(r["campaign"]["values"]["status"], "scheduled");

    // Launched: the form may change the goal, not the message; the engine's own fields are not the form's to set.
    let version = r["campaign"]["version"].clone();
    let mut v = r["campaign"]["values"].as_object().unwrap().clone();
    v.insert("goal".into(), json!("200 orders"));
    v.insert("launchedAt".into(), Value::Null);
    v.insert("recipients".into(), json!(999));
    let saved2 = w
        .ok(
            &w.member,
            Method::PUT,
            &path,
            Some(json!({ "values": v, "version": version })),
        )
        .await;
    assert!(saved2["values"]["launchedAt"].is_string());
    assert_eq!(saved2["values"]["recipients"], Value::Null);
    let mut v = saved2["values"].as_object().unwrap().clone();
    v.insert("body".into(), json!("Something else"));
    let no = w
        .refused(
            &w.member,
            Method::PUT,
            &path,
            Some(json!({ "values": v, "version": saved2["version"] })),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(
        no["error"]
            .as_str()
            .unwrap()
            .contains("its message cannot change")
    );
    let no = w
        .refused(
            &w.owner,
            Method::DELETE,
            &path,
            None,
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(no["error"].as_str().unwrap().starts_with("Cancel"));
    w.refused(
        &w.member,
        Method::PUT,
        &format!("/campaigns/{c}/people"),
        Some(json!({ "exclude": [list] })),
        StatusCode::CONFLICT,
    )
    .await;

    w.pass(now_ms()).await;
    assert_eq!(w.status(&c).await, "scheduled");
    for (a, s) in [("pause", "paused"), ("resume", "scheduled")] {
        w.ok(&w.owner, Method::POST, &act(a), None).await;
        assert_eq!(w.status(&c).await, s);
    }
    w.refused(
        &w.owner,
        Method::POST,
        &act("resume"),
        None,
        StatusCode::CONFLICT,
    )
    .await;
    w.refused(
        &w.owner,
        Method::POST,
        &act("dance"),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    w.refused(
        &w.owner,
        Method::POST,
        &act("withdraw"),
        None,
        StatusCode::CONFLICT,
    )
    .await;

    // Its time comes in quiet hours: the people are listed and wait; then it is cancelled.
    w.no_quiet(json!({ "quietOn": true, "quietFrom": 0, "quietTo": 23, "offset": 0 }))
        .await;
    let noon = (at / DAY_MS + 1) * DAY_MS + DAY_MS / 2;
    w.pass(noon).await;
    assert_eq!(w.status(&c).await, "active");
    assert_eq!(w.got(&c, &people[0]).await.1["status"], "pending");
    w.ok(&w.owner, Method::POST, &act("cancel"), None).await;
    w.pass(noon + MINUTE_MS).await;
    assert_eq!(w.got(&c, &people[0]).await.1["status"], "cancelled");
    w.refused(
        &w.owner,
        Method::POST,
        &act("cancel"),
        None,
        StatusCode::CONFLICT,
    )
    .await;
    assert_eq!(saved["values"]["status"], "planned");

    // A copy starts clean.
    let copy = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/campaigns/{c}/duplicate"),
            None,
        )
        .await;
    let v = &copy["campaign"]["values"];
    assert_eq!(v["name"], "Spring sale (copy)");
    assert_eq!(v["status"], "planned");
    assert_eq!(v["scheduledAt"], Value::Null);
    assert_eq!(v["launchedAt"], Value::Null);
    w.h.drop().await;
}

#[tokio::test]
async fn people_are_chosen_by_hand_and_limited() {
    let w = world().await;
    let (list, people) = w.audience().await;
    let vips = w
        .seed(
            "audiences",
            json!({ "name": "VIPs", "kind": "segment", "mode": "live", "search": "ben" }),
        )
        .await;
    let first = w.email(&list).await;
    let path = format!("/campaigns/{first}/people");
    w.refused(
        &w.member,
        Method::PUT,
        &path,
        Some(json!({ "exclude": ["gone"] })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    let many: Vec<String> = (0..21).map(|n| n.to_string()).collect();
    w.refused(
        &w.member,
        Method::PUT,
        &path,
        Some(json!({ "exclude": many })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    w.ok(
        &w.member,
        Method::PUT,
        &path,
        Some(json!({ "exclude": [vips], "include": [people[0]], "leaveOut": [people[0]] })),
    )
    .await;
    let check = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!(check["reached"], 0);
    assert_eq!(
        check["hand"]["include"],
        json!([]),
        "leaving out wins over adding"
    );
    let no = w
        .refused(
            &w.owner,
            Method::POST,
            &format!("/campaigns/{first}/do/launch"),
            None,
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(no["error"].as_str().unwrap().starts_with("Nobody"));
    w.ok(&w.member, Method::PUT, &path, Some(json!({}))).await;

    // One campaign message a week; the second campaign leaves them out, except the one added by hand.
    w.no_quiet(json!({ "cap": 1, "capDays": 7, "utm": false }))
        .await;
    let second = w.email(&list).await;
    w.ok(
        &w.member,
        Method::PUT,
        &format!("/campaigns/{second}/people"),
        Some(json!({ "include": [people[1]] })),
    )
    .await;
    for c in [&first, &second] {
        w.ok(
            &w.owner,
            Method::POST,
            &format!("/campaigns/{c}/do/launch"),
            None,
        )
        .await;
        if c == &first {
            w.pass(now_ms()).await;
        }
    }
    w.pass(now_ms()).await;
    assert_eq!(
        w.got(&second, &people[0]).await.1["reason"],
        crate::campaigns::CAPPED
    );
    assert_eq!(w.got(&second, &people[1]).await.1["status"], "queued");
    w.h.drop().await;
}

#[tokio::test]
async fn people_who_change_after_the_list_was_made_are_left_out() {
    let w = world().await;
    let (list, people) = w.audience().await;
    let c = w.email(&list).await;
    w.ok(
        &w.owner,
        Method::POST,
        &format!("/campaigns/{c}/do/launch"),
        None,
    )
    .await;
    let night = crate::util::parse_instant("2026-12-18T18:30:00Z").unwrap();
    w.pass(night).await;
    crate::api_preferences::change(
        &w.h.records,
        ORG,
        "asha@example.com",
        "marketing",
        false,
        "link",
        "asha@example.com",
        None,
    )
    .await
    .unwrap();
    w.h.records
        .set_deleted(
            ORG,
            "contacts",
            &people[1],
            true,
            None,
            &Actor::person("owner@acme.com"),
        )
        .await
        .unwrap();
    w.no_quiet(json!({})).await;
    w.pass(now_ms()).await;
    assert_eq!(
        w.got(&c, &people[0]).await.1["reason"],
        "Opted out of marketing email"
    );
    assert_eq!(
        w.got(&c, &people[1]).await.1["reason"],
        "The contact was deleted"
    );
    let v = w.values("campaigns", &c).await;
    assert_eq!(v["status"], "failed");
    assert!(v["error"].as_str().unwrap().starts_with("Nobody got it"));

    // An audience that is deleted after the launch stops the campaign, with the reason.
    let c = w.email(&list).await;
    w.seed(
        "contacts",
        json!({ "name": "Eve", "email": "eve@example.com" }),
    )
    .await;
    w.ok(
        &w.owner,
        Method::POST,
        &format!("/campaigns/{c}/do/launch"),
        None,
    )
    .await;
    w.h.records
        .set_deleted(
            ORG,
            "audiences",
            &list,
            true,
            None,
            &Actor::person("owner@acme.com"),
        )
        .await
        .unwrap();
    w.pass(now_ms()).await;
    assert!(
        w.values("campaigns", &c).await["error"]
            .as_str()
            .unwrap()
            .contains("no longer exists")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn whatsapp_campaigns_send_templates_and_read_receipts_count() {
    let w = world().await;
    let (list, people) = w.audience().await;
    w.no_quiet(json!({})).await;
    let c = w.seed("campaigns", json!({ "name": "Offer", "channel": "whatsapp", "audience": list, "template": "spring_offer", "params": "{{first_name|friend}}\n20%" })).await;
    let sent = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/campaigns/{c}/test"),
            Some(json!({ "to": ["+91 90000 00000"] })),
        )
        .await;
    assert_eq!(sent["sent"].as_array().unwrap().len(), 1);
    w.ok(
        &w.owner,
        Method::POST,
        &format!("/campaigns/{c}/do/launch"),
        None,
    )
    .await;
    w.pass(now_ms()).await;
    let (_, asha) = w.got(&c, &people[0]).await;
    let task = asha["task"].as_str().unwrap().to_owned();
    let t = w.values("tasks", &task).await;
    assert_eq!(t["kind"], "whatsapp");
    assert_eq!(t["subject"], "spring_offer");
    assert_eq!(t["body"], "Asha\n20%");
    assert_eq!(w.got(&c, &people[1]).await.1["reason"], "No phone number");
    assert_eq!(
        w.got(&c, &people[3]).await.1["reason"],
        "Opted out of WhatsApp"
    );
    w.say(
        &task,
        "updated",
        json!({ "status": "read", "readAt": "2026-12-18T10:05:00Z" }),
    )
    .await;
    let (id, asha) = w.got(&c, &people[0]).await;
    assert_eq!(
        (&asha["status"], &asha["openedAt"], &asha["opens"]),
        (
            &json!("delivered"),
            &json!("2026-12-18T10:05:00Z"),
            &json!(1)
        )
    );
    let story = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/campaign-people/{id}/events"),
            None,
        )
        .await;
    assert!(
        story["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "open")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn messages_that_all_fail_fail_the_campaign_and_skips_are_told() {
    let w = world().await;
    let (list, people) = w.audience().await;
    w.no_quiet(json!({})).await;
    let c = w.email(&list).await;
    w.ok(
        &w.owner,
        Method::POST,
        &format!("/campaigns/{c}/do/launch"),
        None,
    )
    .await;
    w.pass(now_ms()).await;
    assert_eq!(w.status(&c).await, "completed");
    let task = |v: &Map<String, Value>| v["task"].as_str().unwrap().to_owned();
    let (a, b) = (
        task(&w.got(&c, &people[0]).await.1),
        task(&w.got(&c, &people[1]).await.1),
    );
    w.say(
        &a,
        "created",
        json!({ "status": "skipped", "error": "On the blocked list" }),
    )
    .await;
    w.say(
        &b,
        "updated",
        json!({ "status": "failed", "error": "No email account" }),
    )
    .await;
    assert_eq!(
        w.got(&c, &people[0]).await.1["reason"],
        "On the blocked list"
    );
    w.pass(now_ms()).await;
    let v = w.values("campaigns", &c).await;
    assert_eq!(v["status"], "failed");
    assert_eq!(
        v["error"],
        "Every message failed. Most common reason: No email account"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn approving_a_campaign_launches_it() {
    let w = world().await;
    let (list, _) = w.audience().await;
    let c = w.email(&list).await;
    let submit = format!("/campaigns/{c}/submit");
    let ask = json!({ "reviewer": "owner@acme.com", "note": "For Friday" });
    let sent = w
        .ok(&w.member, Method::POST, &submit, Some(ask.clone()))
        .await;
    assert_eq!(sent["campaign"]["values"]["status"], "pending-approval");
    assert_eq!(
        sent["approval"]["values"]["details"],
        "Goes to 2 people. For Friday"
    );
    w.refused(
        &w.member,
        Method::POST,
        &submit,
        Some(json!({})),
        StatusCode::CONFLICT,
    )
    .await;
    let path = format!("/m/campaigns/{c}");
    let mut v = w.values("campaigns", &c).await;
    v.insert("subject".into(), json!("Changed after the review"));
    let no = w
        .refused(
            &w.member,
            Method::PUT,
            &path,
            Some(json!({ "values": v, "version": sent["campaign"]["version"] })),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(no["error"].as_str().unwrap().contains("waits for approval"));
    w.refused(
        &w.owner,
        Method::DELETE,
        &path,
        None,
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    let first = sent["approval"]["id"].as_str().unwrap().to_owned();
    w.ok(
        &w.member,
        Method::POST,
        &format!("/campaigns/{c}/do/withdraw"),
        None,
    )
    .await;
    assert_eq!(w.values("approvals", &first).await["status"], "rejected");
    assert_eq!(w.status(&c).await, "planned");

    // Sent back, then approved.
    let decide = |id: &str| format!("/approvals/{id}/decide");
    for (decision, note, status) in [
        ("changes-requested", "Shorter subject", "planned"),
        ("approved", "", "active"),
    ] {
        let sent = w
            .ok(&w.member, Method::POST, &submit, Some(json!({})))
            .await;
        let id = sent["approval"]["id"].as_str().unwrap().to_owned();
        let body = json!({ "decision": decision, "note": note });
        w.refused(
            &w.member,
            Method::POST,
            &decide(&id),
            Some(body.clone()),
            StatusCode::FORBIDDEN,
        )
        .await;
        let r = w.ok(&w.owner, Method::POST, &decide(&id), Some(body)).await;
        assert_eq!(r["campaign"]["values"]["status"], status);
        assert_eq!(r["approval"]["values"]["status"], decision);
    }
    // A manager may launch what waits for approval: that decides it.
    let c = w.email(&list).await;
    let sent = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/campaigns/{c}/submit"),
            Some(json!({})),
        )
        .await;
    w.ok(
        &w.owner,
        Method::POST,
        &format!("/campaigns/{c}/do/launch"),
        None,
    )
    .await;
    let a = w
        .values("approvals", sent["approval"]["id"].as_str().unwrap())
        .await;
    assert_eq!(a["status"], "approved");
    w.h.drop().await;
}

#[tokio::test]
async fn bad_input_and_other_organizations_are_refused() {
    let w = world().await;
    let (list, people) = w.audience().await;
    let empty = w
        .seed("campaigns", json!({ "name": "Empty", "channel": "email" }))
        .await;
    let err = w
        .refused(
            &w.owner,
            Method::POST,
            &format!("/campaigns/{empty}/do/launch"),
            None,
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert_eq!(err["fields"]["subject"], "Write a subject");
    let seen = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/campaigns/{empty}/preview"),
            None,
        )
        .await;
    assert_eq!(seen["problems"]["body"], "Write the message");
    assert_eq!(seen["contact"], Value::Null);
    w.refused(
        &w.member,
        Method::GET,
        &format!("/campaigns/{empty}/people"),
        None,
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    let events = w
        .seed("campaigns", json!({ "name": "Fair", "channel": "events" }))
        .await;
    w.refused(
        &w.owner,
        Method::POST,
        &format!("/campaigns/{events}/do/launch"),
        None,
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;

    // The generic form cannot start one.
    for status in ["scheduled", "pending-approval"] {
        w.refused(
            &w.owner,
            Method::POST,
            "/m/campaigns",
            Some(json!({ "values": { "name": "x", "channel": "email", "status": status } })),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    }
    let (_, made) = w
        .call(
            &w.owner,
            Method::POST,
            "/m/campaigns",
            Some(json!({ "values": { "name": "x", "channel": "events", "status": "active", "launchedAt": "2026-12-01T00:00:00Z" } })),
        )
        .await;
    assert_eq!(made["values"]["launchedAt"], Value::Null, "{made}");

    // Tests: addresses are checked; an email test is marked and not tracked.
    let c = w.email(&list).await;
    let test = format!("/campaigns/{c}/test");
    let many: Vec<String> = (0..11).map(|n| format!("a{n}@example.com")).collect();
    for to in [json!([]), json!(["nope"]), json!(many)] {
        let err = w
            .refused(
                &w.member,
                Method::POST,
                &test,
                Some(json!({ "to": to })),
                StatusCode::UNPROCESSABLE_ENTITY,
            )
            .await;
        assert!(err["fields"]["to"].is_string());
    }
    w.refused(
        &w.member,
        Method::POST,
        &format!("/campaigns/{empty}/test"),
        Some(json!({ "to": ["a@example.com"] })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    w.no_quiet(json!({ "testAddresses": [" QA@Example.com ", ""] }))
        .await;
    let sent = w
        .ok(
            &w.member,
            Method::POST,
            &test,
            Some(json!({ "contact": people[1] })),
        )
        .await;
    assert_eq!(sent["sent"], json!(["qa@example.com"]));
    let t = &w.h.records.all(ORG, "tasks", &Map::new()).await.unwrap()[0].values;
    assert_eq!(t["subject"], "[Test] Hi Ben");
    let body = t["body"].as_str().unwrap();
    assert!(!body.contains("/api/p/acme/c/") && body.contains("e=qa%40example.com"));

    // A message that cannot fit is refused before anybody gets it.
    let long = w.seed("campaigns", json!({ "name": "Long", "channel": "email", "audience": list, "subject": "s", "body": "x".repeat(9900) })).await;
    let err = w
        .refused(
            &w.owner,
            Method::POST,
            &format!("/campaigns/{long}/do/launch"),
            None,
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(err["error"].as_str().unwrap().contains("too long"));

    // Settings: managers only, checked, and one change at a time.
    let mut s = w
        .ok(&w.member, Method::GET, "/campaigns/settings", None)
        .await;
    w.refused(
        &w.member,
        Method::PUT,
        "/campaigns/settings",
        Some(s.clone()),
        StatusCode::FORBIDDEN,
    )
    .await;
    s["version"] = json!(0);
    w.refused(
        &w.owner,
        Method::PUT,
        "/campaigns/settings",
        Some(s.clone()),
        StatusCode::CONFLICT,
    )
    .await;
    s["cap"] = json!(101);
    let err = w
        .refused(
            &w.owner,
            Method::PUT,
            "/campaigns/settings",
            Some(s),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(err["fields"]["cap"].is_string());

    // Another organization sees and reaches nothing of this one.
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "eve@other.com",
        "owner",
        &["marketing"],
        1,
    ))
    .await;
    let eve = sso("eve@other.com", false);
    for path in [
        format!("campaigns/{c}/detail"),
        format!("campaigns/{c}/people"),
        format!("campaigns/{c}/recipients"),
        format!("contacts/{}/campaigns", people[0]),
    ] {
        for (org, status) in [
            (ORG, StatusCode::FORBIDDEN),
            ("other", StatusCode::NOT_FOUND),
        ] {
            let (s, v) =
                w.h.call(
                    Method::GET,
                    &format!("/api/o/{org}/{path}"),
                    None,
                    Some(&eve),
                )
                .await;
            assert_eq!(s, status, "{org} {path} {v}");
        }
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_stopped_hand_over_is_picked_up_once() {
    let w = world().await;
    let (list, people) = w.audience().await;
    w.no_quiet(json!({})).await;
    let c = w.email(&list).await;
    w.ok(
        &w.owner,
        Method::POST,
        &format!("/campaigns/{c}/do/launch"),
        None,
    )
    .await;
    let now = now_ms();
    w.pass(now).await;
    // As if the portal stopped right after it made the task, and after it claimed the message.
    let (id, v) = w.got(&c, &people[0]).await;
    let coll = w.h.records.coll(RECIPIENTS);
    coll.update_one(
        doc! { "_id": &id },
        doc! { "$set": { "values.status": "pending", "claim": now } },
    )
    .await
    .unwrap();
    w.h.records
        .coll("campaigns")
        .update_one(
            doc! { "_id": &c },
            doc! { "$set": { "values.status": "active" } },
        )
        .await
        .unwrap();
    w.pass(now + MINUTE_MS).await;
    assert_eq!(w.got(&c, &people[0]).await.1["status"], "pending");
    w.pass(now + 11 * MINUTE_MS).await;
    let (_, after) = w.got(&c, &people[0]).await;
    assert_eq!(after["status"], "queued");
    assert_eq!(
        after["task"], v["task"],
        "the same task, not a second email"
    );
    assert_eq!(
        w.h.records
            .coll("tasks")
            .count_documents(doc! {})
            .await
            .unwrap(),
        2
    );
    let runs =
        w.h.records
            .db
            .collection::<Document>(crate::common::RUNS)
            .count_documents(doc! { "workflow": "campaigns" })
            .await
            .unwrap();
    assert_eq!(runs, 2);
    w.h.drop().await;
}

#[tokio::test]
async fn the_mcp_tools_run_a_campaign() {
    let w = world().await;
    let (list, people) = w.audience().await;
    let c = w.email(&list).await;
    let mut mcp = w.h.mcp().await;
    let go = |more: Value| {
        let mut a = json!({ "org": ORG, "campaign_id": c });
        for (k, v) in more.as_object().unwrap() {
            a[k] = v.clone();
        }
        a
    };
    let sure = json!({ "reason": "Asked by the owner", "confirm": true });
    let check = mcp
        .call("check_campaign_audience", go(json!({ "left_out": true })))
        .await
        .unwrap();
    assert_eq!(check["total"], 2);
    let seen = mcp
        .call("preview_campaign_message", go(json!({})))
        .await
        .unwrap();
    assert_eq!(seen["subject"], "Hi Asha");
    let hand = mcp
        .call(
            "set_campaign_people",
            go(json!({ "leave_out_contacts": [people[1]], "reason": "Asked by the owner" })),
        )
        .await
        .unwrap();
    assert_eq!(hand["reached"], 1);
    assert!(
        mcp.call(
            "launch_campaign",
            go(json!({ "reason": "Asked by the owner" }))
        )
        .await
        .is_err()
    );
    let sent = mcp
        .call(
            "submit_campaign_for_approval",
            go(json!({ "reason": "Asked by the owner" })),
        )
        .await
        .unwrap();
    let approval = sent["approval"]["id"].clone();
    let r = mcp
        .call("decide_approval", json!({ "org": ORG, "approval_id": approval, "decision": "approved", "reason": "Looks good", "confirm": true }))
        .await
        .unwrap();
    assert_eq!(r["campaign"]["values"]["status"], "active");
    let mut pause = sure.clone();
    pause["action"] = json!("launch");
    assert!(
        mcp.call("change_campaign_run", go(pause.clone()))
            .await
            .is_err()
    );
    pause["action"] = json!("pause");
    mcp.call("change_campaign_run", go(pause)).await.unwrap();
    assert!(mcp.call("launch_campaign", go(sure.clone())).await.is_err());
    let d = mcp
        .call("get_campaign_results", go(json!({})))
        .await
        .unwrap();
    assert_eq!(d["counts"]["all"], 0);
    let copy = mcp
        .call(
            "duplicate_campaign",
            go(json!({ "reason": "Asked by the owner" })),
        )
        .await
        .unwrap();
    assert_eq!(copy["campaign"]["values"]["status"], "planned");
    let mut test = sure.clone();
    test["to"] = json!(["qa@example.com"]);
    mcp.call("send_campaign_test", go(test)).await.unwrap();
    mcp.call("list_campaign_people", go(json!({ "which": "all" })))
        .await
        .unwrap();
    assert!(
        mcp.call(
            "save_campaign_audience",
            go(json!({ "which": "opened", "name": "Openers", "reason": "Asked by the owner" }))
        )
        .await
        .is_err()
    );
    let org = json!({ "org": ORG });
    let dash = mcp
        .call("get_campaign_dashboard", org.clone())
        .await
        .unwrap();
    assert_eq!(dash["days"].as_array().unwrap().len(), 30);
    let mut s = mcp
        .call("get_campaign_settings", org.clone())
        .await
        .unwrap();
    s["cap"] = json!(3);
    let saved = mcp
        .call(
            "update_campaign_settings",
            json!({ "org": ORG, "settings": s, "reason": "Fewer messages", "confirm": true }),
        )
        .await
        .unwrap();
    assert_eq!(saved["cap"], 3);
    assert!(
        mcp.call("update_campaign_settings", json!({ "org": ORG, "settings": { "what": 1 }, "reason": "Fewer messages", "confirm": true }))
            .await
            .is_err()
    );
    let size = mcp
        .call(
            "get_audience_size",
            json!({ "org": ORG, "audience_id": list }),
        )
        .await
        .unwrap();
    assert_eq!(size["list"], "Everyone");
    let past = mcp
        .call(
            "get_contact_campaigns",
            json!({ "org": ORG, "contact_id": people[0] }),
        )
        .await
        .unwrap();
    assert_eq!(past["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn other_portals_hear_about_every_recipient() {
    let h = portal_engine::testing::Harness::with_ext(
        include_str!("../../portal.json"),
        true,
        true,
        Some(std::sync::Arc::new(crate::Marketing { origin: None })),
    )
    .await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(
        ORG,
        "owner@acme.com",
        "owner",
        &["marketing"],
        1,
    ))
    .await;
    let w = World {
        h,
        owner: sso("owner@acme.com", false),
        member: sso("owner@acme.com", false),
    };
    w.h.send(Envelope::new(
        "crm.leads.created",
        "crm",
        ORG,
        "x@example.com",
        0,
        json!({ "id": "lead1", "title": "Asha", "values": { "email": "asha@example.com", "stage": "new" }, "changed": [], "source": null }),
    ))
    .await;
    w.no_quiet(json!({})).await;
    let list = w
        .seed(
            "audiences",
            json!({ "name": "Everyone", "kind": "segment", "mode": "live" }),
        )
        .await;
    let c = w.email(&list).await;
    w.ok(
        &w.owner,
        Method::POST,
        &format!("/campaigns/{c}/do/launch"),
        None,
    )
    .await;
    assert_eq!(
        w.h.run_schedules()
            .await
            .iter()
            .filter(|n| n.contains("marketing."))
            .count(),
        6
    );
    let outbox = w.h.records.coll("_outbox");
    let of = |action: &str| {
        outbox.find_one(
            doc! { "$or": [{ "type": format!("marketing.campaign-recipients.{action}") }, { "event.type": format!("marketing.campaign-recipients.{action}") }, { "kind": format!("marketing.campaign-recipients.{action}") }, { "routingKey": format!("marketing.campaign-recipients.{action}") }] },
        )
    };
    for action in ["created", "updated"] {
        let e = of(action).await.unwrap().expect(action);
        let text = format!("{e}");
        for part in ["lead1", "Spring sale", "asha@example.com"] {
            assert!(text.contains(part), "{part} in {text}");
        }
    }
    w.h.drop().await;
}
