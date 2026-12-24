//! What other portals tell and hear: the invoice Finance made of a request, Legal's policy as the consent text. And the
//! parts that follow from settings of the organization: breaks, whose task it is, the default project.

use crate::store::{BREAKS, CONSENTS, HOUR, MINUTE, POLICIES, coll, now};
use crate::tests::*;
use crate::tests_device::set;
use crate::tests_team::{events, worked};
use mongodb::bson::{DateTime, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::{Harness, member_event, org_event};
use serde_json::{Value, json};

const GINA: &str = "gina@x.test";

async fn globex(h: &Harness) {
    h.send(org_event("globex", 1, "Globex")).await;
    h.send(member_event("globex", GINA, "owner", &[], 1)).await;
}

/// A portal says this, `after` milliseconds from now: far enough apart that a slow test changes nothing.
fn word(kind: &str, org: &str, after: i64, data: Value) -> Envelope {
    let source = kind.split('.').next().unwrap();
    let mut ev = Envelope::new(kind, source, org, "someone@x.test", 0, data);
    ev.occurred_at = DateTime::from_millis(now() + after)
        .try_to_rfc3339_string()
        .unwrap();
    ev
}

#[tokio::test]
async fn a_request_shows_what_became_of_its_invoice() {
    let h = desk().await;
    globex(&h).await;
    let (_, day, project) = worked(&h).await;
    let rate = json!({ "kind": "project", "id": project, "rate": 100 });
    ask(&h, OWNER, "PUT", "/billing/rates", Some(rate)).await;
    let period = json!({ "project": project, "from": day, "to": day });
    let again = async || ask(&h, OWNER, "POST", "/billing/invoices", Some(period.clone())).await;
    let id = again().await.1["invoice"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let shown = async || {
        let path = format!("/m/invoice-requests/{id}");
        ask(&h, OWNER, "GET", &path, None).await.1["values"].clone()
    };
    assert_eq!(shown().await["status"], "asked");
    let source = format!("tracker.invoice-requests:{id}");
    let said = |status: &str, number: &str| json!({ "id": "inv1", "title": "Globex", "source": source, "changed": [], "values": { "status": status, "number": number } });
    let tell = async |kind: &str, org: &str, after: i64, data: Value| {
        h.send(word(kind, org, after, data)).await;
        shown().await
    };

    // Not its own, not Finance, not a state: nothing changes.
    let elsewhere = tell(
        "finance.invoices.created",
        "globex",
        0,
        said("paid", "INV-9"),
    )
    .await;
    assert_eq!(elsewhere["status"], "asked", "another organization");
    let other = json!({ "id": "inv2", "source": "crm.deals:1", "values": { "status": "paid" } });
    assert_eq!(
        tell("finance.invoices.created", "acme", 0, other).await["status"],
        "asked"
    );
    let mut forged = word("finance.invoices.created", "acme", 0, said("paid", ""));
    forged.source = "crm".into();
    crate::invoices::heard(&h.records, &forged).await.unwrap();
    assert_eq!(shown().await["status"], "asked", "only Finance says so");
    assert_eq!(
        tell("finance.invoices.updated", "acme", 0, said("lost", "")).await["status"],
        "asked"
    );

    let draft = tell("finance.invoices.created", "acme", 1, said("draft", "")).await;
    assert_eq!(draft["status"], "draft");
    let link = draft["invoice"].as_str().unwrap();
    assert!(link.ends_with("/o/acme/invoices?invoice=inv1"), "{link}");
    let sent = tell(
        "finance.invoices.updated",
        "acme",
        100_000,
        said("sent", "INV-1"),
    )
    .await;
    assert_eq!(
        (&sent["status"], &sent["invoiceNumber"]),
        (&json!("sent"), &json!("INV-1"))
    );
    let late = tell(
        "finance.invoices.updated",
        "acme",
        50_000,
        said("draft", ""),
    )
    .await;
    assert_eq!(late["status"], "sent", "an older word changes nothing");
    assert_eq!(again().await.0, 409);
    let gone = tell(
        "finance.invoices.deleted",
        "acme",
        200_000,
        said("sent", "INV-1"),
    )
    .await;
    assert_eq!(gone["status"], "deleted");
    assert_eq!(gone["invoice"].as_str().unwrap_or_default(), "");
    assert_eq!(again().await.0, 200, "nothing bills this time any more");

    let path = format!("/m/invoice-requests/{id}");
    let (status, out) = ask(&h, OWNER, "DELETE", &path, None).await;
    assert_eq!(status, 403, "{out}: only the billing page writes these");
    let nobodys = json!({ "id": "inv3", "source": "tracker.invoice-requests:666000000000000000000000", "values": { "status": "paid" } });
    let unknown = word("finance.invoices.updated", "acme", 300_000, nobodys);
    crate::invoices::heard(&h.records, &unknown).await.unwrap();
    assert_eq!(shown().await["status"], "deleted");
    h.drop().await;
}

fn policy(hash: &str, status: &str, content: &str) -> Value {
    json!({ "id": "pol1", "title": "Monitoring at work", "source": null, "changed": [],
        "values": { "status": status, "revision": "2", "content": content, "contentHash": hash } })
}

#[tokio::test]
async fn a_policy_of_legal_is_signed_before_time_is_tracked() {
    let h = desk().await;
    globex(&h).await;
    let t = connect(&h, ANA, "m1").await;
    let told = async |after: i64, kind: &str, data: Value| {
        h.send(word(&format!("legal.policies.{kind}"), "acme", after, data))
            .await;
    };
    let choose = async |id: &str| {
        let (_, now_is) = ask(&h, OWNER, "GET", "/settings", None).await;
        let mut s = now_is["settings"].clone();
        s["consentPolicy"] = json!(id);
        let body = json!({ "settings": s, "version": now_is["version"] });
        ask(&h, OWNER, "PUT", "/settings", Some(body)).await
    };
    let (status, out) = choose("pol1").await;
    assert_eq!(status, 422, "{out}: no such policy yet");
    told(1, "created", policy("h0", "draft", "<p>Soon</p>")).await;
    assert_eq!(choose("pol1").await.0, 422, "a draft is nobody's to sign");
    told(
        100_000,
        "updated",
        policy("h1", "published", "<h2>Why</h2><p>We bill hours.</p>"),
    )
    .await;
    let (_, offered) = ask(&h, OWNER, "GET", "/settings", None).await;
    assert_eq!(
        offered["policies"],
        json!([{ "id": "pol1", "name": "Monitoring at work" }])
    );
    let theirs = call(&h, GINA, "GET", "/api/o/globex/settings", None)
        .await
        .1;
    assert_eq!(theirs["policies"], json!([]), "each has its own");
    set(&h, |s| s["consentText"] = json!("Ask Lee.")).await;
    let (status, saved) = choose("pol1").await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(
        (
            &saved["consent"]["own"],
            &saved["consent"]["policy"]["revision"]
        ),
        (&json!("Ask Lee."), &json!("2"))
    );

    let (_, text) = app(&h, &t, "/consent", None).await;
    assert_eq!(
        text["text"], "Ask Lee.\n\nMonitoring at work\n\nWhy\n\nWe bill hours.",
        "the app shows every word of it"
    );
    assert_eq!(text["nameRequired"], json!(true));
    let yes =
        |v: &Value, name: &str| Some(json!({ "version": v, "answer": "accept", "name": name }));
    assert_eq!(
        app(&h, &t, "/consent", yes(&text["version"], "")).await.0,
        422
    );
    let signed = yes(&text["version"], "Ana Silva");
    assert_eq!(app(&h, &t, "/consent", signed.clone()).await.0, 200);
    assert_eq!(
        app(&h, &t, "/consent", signed).await.0,
        200,
        "once is enough"
    );
    let kept = events(&h, crate::policies::ACCEPTED).await;
    assert_eq!(kept.len(), 1);
    let kept = kept[0].to_string();
    for word in [ANA, "pol1", "h1", "Ana Silva", "acceptedAt"] {
        assert!(kept.contains(word), "{word} in {kept}");
    }
    let row = coll(&h.records.db, CONSENTS).find_one(doc! {}).await;
    assert_eq!(row.unwrap().unwrap().get_str("policyHash"), Ok("h1"));

    told(
        50_000,
        "updated",
        policy("h9", "published", "<p>Older words</p>"),
    )
    .await;
    let same = app(&h, &t, "/consent", None).await.1;
    assert_eq!(same["accepted"], json!(true), "older words came late");
    told(200_000, "updated", policy("h2", "published", "New words")).await;
    let newer = app(&h, &t, "/consent", None).await.1;
    assert_eq!(newer["accepted"], json!(false), "other words ask again");
    told(300_000, "deleted", policy("h2", "published", "New words")).await;
    let without = app(&h, &t, "/consent", None).await.1;
    assert_eq!(
        (&without["text"], &without["policy"]),
        (&json!("Ask Lee."), &Value::Null)
    );
    let mut forged = word(
        "legal.policies.updated",
        "acme",
        900_000,
        policy("h3", "published", "Forged"),
    );
    forged.source = "crm".into();
    crate::policies::heard(&h.records, &forged).await.unwrap();
    let one = coll(&h.records.db, POLICIES).find_one(doc! {}).await;
    assert_eq!(one.unwrap().unwrap().get_bool("published"), Ok(false));
    h.drop().await;
}

#[tokio::test]
async fn breaks_are_kept_only_where_the_organization_and_the_person_agreed() {
    let h = desk().await;
    let t = connect(&h, ANA, "m1").await;
    consent(&h, &t).await;
    let say = async |state: &str| {
        let body = json!({ "state": state });
        assert_eq!(app(&h, &t, "/presence", Some(body)).await.0, 200);
    };
    let rows = async |open: bool| {
        let until = if open {
            doc! { "until": null }
        } else {
            doc! { "until": { "$ne": null } }
        };
        coll(&h.records.db, BREAKS)
            .count_documents(until)
            .await
            .unwrap()
    };
    let moved = async |by: i64, also: mongodb::bson::Document| {
        let mut set = doc! { "from": now() - by };
        set.extend(also);
        coll(&h.records.db, BREAKS)
            .update_many(doc! { "until": null }, doc! { "$set": set })
            .await
            .unwrap();
    };
    say("lunch").await;
    assert_eq!(rows(true).await, 0, "the organization did not turn it on");
    set(&h, |s| s["breaks"] = json!(true)).await;
    say("break").await;
    assert_eq!(rows(true).await, 0, "a new text, and no yes to it yet");
    consent(&h, &t).await;

    say("lunch").await;
    say("lunch").await;
    assert_eq!(rows(true).await, 1, "another note is the same lunch");
    moved(30 * MINUTE, doc! {}).await;
    say("meeting").await;
    moved(10 * MINUTE, doc! {}).await;
    say("working").await;
    assert_eq!((rows(true).await, rows(false).await), (0, 2));
    say("away").await;
    moved(9 * HOUR, doc! { "dayEnds": now() - HOUR }).await;
    say("working").await;
    assert_eq!(rows(false).await, 2, "nobody knows when that one ended");

    let (_, b) = app(&h, &t, "/heartbeat", Some(beat("stopped"))).await;
    let day = b["today"]["day"].as_str().unwrap().to_owned();
    let mine = app(&h, &t, &format!("/days?from={day}&to={day}"), None)
        .await
        .1;
    let near = |v: &Value, minutes: i64| (v.as_i64().unwrap() - minutes * MINUTE).abs() < MINUTE;
    let taken = &mine["days"][0]["breaks"];
    assert!(
        near(&taken["lunch"], 30) && near(&taken["meeting"], 10),
        "{mine}"
    );
    assert_eq!(
        (&taken["away"], &mine["total"]["workedMs"]),
        (&json!(0), &json!(0)),
        "never work"
    );
    let report = format!("/reports/hours?from={day}&to={day}");
    let (_, team) = ask(&h, LEE, "GET", &report, None).await;
    assert!(near(&team["total"]["breaks"]["lunch"], 30), "{team}");
    let cookie = portal_engine::testing::sso(LEE, false);
    for (kind, has) in [("csv", "In a meeting"), ("pdf", "%PDF")] {
        let path = format!("/api/o/acme/reports/hours/{kind}?from={day}&to={day}");
        let file = h
            .raw(
                axum::http::Method::GET,
                &path,
                axum::body::Body::empty(),
                None,
                Some(&cookie),
            )
            .await;
        let bytes = axum::body::to_bytes(file.into_body(), usize::MAX).await;
        let bytes = bytes.unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains(has), "{kind}");
    }

    for stop in ["consent", "setting", "access"] {
        say("break").await;
        assert_eq!(rows(true).await, 1, "before {stop}");
        match stop {
            "consent" => {
                let no = json!({ "version": "", "answer": "withdraw" });
                app(&h, &t, "/consent", Some(no)).await;
                assert_eq!(rows(true).await, 0);
                say("working").await;
                consent(&h, &t).await;
            }
            "setting" => {
                set(&h, |s| s["breaks"] = json!(false)).await;
                assert_eq!(rows(true).await, 0);
                say("working").await;
                set(&h, |s| s["breaks"] = json!(true)).await;
            }
            _ => {
                let path = format!("/people/{ANA}");
                assert_eq!(ask(&h, OWNER, "DELETE", &path, None).await.0, 200);
                assert_eq!(rows(true).await, 0);
            }
        }
    }
    h.drop().await;
}

#[tokio::test]
async fn a_persons_own_tasks_come_first_and_unnamed_time_has_a_home() {
    let h = desk().await;
    let (t, day, website) = worked(&h).await;
    let add = async |module: &str, values: Value| {
        let path = format!("/m/{module}");
        ask(&h, OWNER, "POST", &path, Some(json!({ "values": values }))).await
    };
    let project = async |values: Value| {
        add("projects", values).await.1["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let general = project(json!({ "name": "General", "status": "open" })).await;
    let closed = project(json!({ "name": "Attic", "status": "closed" })).await;
    let secret = json!({ "name": "Secret", "status": "open", "people": BOB });
    let secret = project(secret).await;
    let task = async |project: &str, title: &str, who: &str| {
        let values =
            json!({ "project": project, "title": title, "status": "open", "assignee": who });
        add("tasks", values).await
    };
    task(&website, "Homepage", "").await;
    task(&website, "Contact page", BOB).await;
    task(&website, "Footer", ANA).await;
    let (status, out) = task(&secret, "Hidden", ANA).await;
    assert_eq!(status, 422, "{out}");
    assert!(
        out["fields"]["assignee"]
            .as_str()
            .unwrap()
            .contains("not for them")
    );

    let (_, list) = app(&h, &t, "/projects", None).await;
    let first = &list["projects"][0];
    assert_eq!(first["name"], "Website", "her task waits there");
    let tasks: Vec<(&Value, &Value)> = first["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (&t["title"], &t["mine"]))
        .collect();
    assert_eq!(tasks[0], (&json!("Footer"), &json!(true)));
    assert_eq!(tasks[1], (&json!("Homepage"), &json!(false)));
    assert!(
        !portal_engine::testing::said(&list).contains(BOB),
        "whose the others are is not hers to know"
    );
    assert_eq!(list["defaultProject"], Value::Null);

    let choose = async |id: &str| {
        let (_, now_is) = ask(&h, OWNER, "GET", "/settings", None).await;
        let mut s = now_is["settings"].clone();
        s["defaultProject"] = json!(id);
        let body = json!({ "settings": s, "version": now_is["version"] });
        ask(&h, OWNER, "PUT", "/settings", Some(body)).await.0
    };
    assert_eq!(choose(&closed).await, 422);
    assert_eq!(choose(&general).await, 200);
    let newer = app(&h, &t, "/projects", None).await.1;
    assert_eq!(newer["defaultProject"], json!(general));
    assert_ne!(newer["version"], list["version"], "the app asks again");
    let start = now() - 50 * MINUTE;
    let end = start + 10 * MINUTE;
    let mut own = session(32, end, Some(end + 10 * MINUTE));
    own["project"] = json!(website);
    let (_, out) = sync(
        &h,
        &t,
        vec![session(31, start, Some(end)), own],
        vec![interval(41, 31, start), interval(42, 32, end)],
    )
    .await;
    assert_eq!(said(&out["intervals"]), ["stored", "stored"]);
    let report = format!("/reports/hours?from={day}&to={day}&person={ANA}");
    let (_, r) = ask(&h, LEE, "GET", &report, None).await;
    let of = |name: &str| {
        let all = r["projects"].as_array().unwrap();
        all.iter().find(|p| p["name"] == name).unwrap()["ms"].clone()
    };
    assert_eq!(
        (of("General"), of("Website")),
        (json!(9 * MINUTE), json!(18 * MINUTE))
    );

    let claim = |n: u32, project: &str| {
        Some(
            json!({ "id": uuid(n), "day": day, "minutes": 5, "reason": "meeting", "project": project, "note": "Visit" }),
        )
    };
    let (_, made) = app(&h, &t, "/claims", claim(51, "")).await;
    assert_eq!(made["claim"]["project"], json!(general), "{made}");
    let (status, out) = app(&h, &t, "/claims", claim(52, &closed)).await;
    assert_eq!(
        (status, &out["fields"]["project"]),
        (422, &json!("Choose an open project.")),
        "a wrong choice is not corrected in silence"
    );
    // The default project is not for her: her time has none.
    assert_eq!(choose(&secret).await, 200);
    let (_, made) = app(&h, &t, "/claims", claim(53, "")).await;
    assert_eq!(made["claim"]["project"], Value::Null);
    h.drop().await;
}

fn arrangement(who: &str, minutes: Value, days: Value) -> Value {
    json!({ "id": "e1", "title": "Someone", "source": null, "changed": ["targetMinutes", "days"],
        "values": { "employee": who, "targetMinutes": minutes, "days": days, "workFrom": "office" } })
}

#[tokio::test]
async fn working_time_follows_what_hr_decides() {
    let h = desk().await;
    globex(&h).await;
    let tell = async |after: i64, org: &str, who: &str, minutes: Value, days: Value| {
        let ev = word(
            "hr.work-arrangements.updated",
            org,
            after,
            arrangement(who, minutes, days),
        );
        h.send(ev).await;
    };
    let ana = async || {
        let (_, team) = ask(&h, OWNER, "GET", "/people", None).await;
        let all = team["people"].as_array().unwrap().clone();
        let me = all.into_iter().find(|p| p["email"] == ANA).unwrap();
        (me["targetMinutes"].clone(), me["days"].clone())
    };
    // A person already here follows HR: hours a day and own work days.
    tell(0, "acme", ANA, json!(240), json!(["mon", "tue", "wed"])).await;
    assert_eq!(ana().await, (json!(240), json!(["mon", "tue", "wed"])));
    // Nobody is hurt by an older word, a wrong one, another organization or somebody without access.
    tell(-50_000, "acme", ANA, json!(60), json!(["sun"])).await;
    tell(100_000, "globex", ANA, json!(30), json!(["sat"])).await;
    tell(100_000, "acme", "nobody@x.test", json!(30), json!([])).await;
    assert_eq!(ana().await, (json!(240), json!(["mon", "tue", "wed"])));
    // Their own days are gone: the organization's week and hours again; hours out of range count as none.
    tell(200_000, "acme", ANA, json!(5000), json!([])).await;
    assert_eq!(ana().await, (Value::Null, Value::Null));
    // Somebody given access later starts from what HR said about them.
    tell(300_000, "acme", BOB, json!(360), json!(["mon", "fri"])).await;
    let give = json!({ "email": BOB });
    assert_eq!(ask(&h, OWNER, "POST", "/people", Some(give)).await.0, 200);
    let (_, team) = ask(&h, OWNER, "GET", "/people", None).await;
    let bob = team["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["email"] == BOB)
        .unwrap()
        .clone();
    assert_eq!(
        (&bob["targetMinutes"], &bob["days"]),
        (&json!(360), &json!(["mon", "fri"]))
    );
    // What a manager chooses at the moment of giving access stays theirs.
    let own = json!({ "email": LEE, "targetMinutes": 120 });
    tell(400_000, "acme", LEE, json!(480), json!([])).await;
    assert_eq!(ask(&h, OWNER, "POST", "/people", Some(own)).await.0, 200);
    let (_, team) = ask(&h, OWNER, "GET", "/people", None).await;
    let lee = team["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["email"] == LEE)
        .unwrap()
        .clone();
    assert_eq!(lee["targetMinutes"], json!(120));
    h.drop().await;
}

#[tokio::test]
async fn a_holiday_is_free_only_where_it_is_kept() {
    let h = desk().await;
    let day = zone_day(&h).await;
    let holiday = |id: &str, name: &str, countries: &[&str]| {
        let values = json!({ "name": name, "date": day, "optional": false, "countries": countries, "regions": [], "cities": [], "exceptCountries": [] });
        json!({ "id": id, "title": name, "source": null, "changed": ["name"], "values": values })
    };
    let tell = async |kind: &str, data: Value| {
        h.send(portal_engine::events::Envelope::new(
            kind,
            "hr",
            "acme",
            "hr@x.test",
            0,
            data,
        ))
        .await;
    };
    let place = |country: &str| json!({ "id": "e1", "values": { "employee": ANA, "country": country, "city": "Goa" } });
    let today = async || {
        let (status, r) = ask(&h, ANA, "GET", &format!("/days?from={day}&to={day}"), None).await;
        assert_eq!(status, 200, "{r}");
        r["days"][0]["name"].clone()
    };
    tell("hr.people-details.updated", place("in")).await;
    tell(
        "hr.holidays.created",
        holiday("h1", "National Day", &["ae"]),
    )
    .await;
    assert_eq!(today().await, Value::Null, "kept in another country");
    // Two countries may be free on the same day for their own reasons.
    tell("hr.holidays.created", holiday("h2", "Goa Day", &["in"])).await;
    assert_eq!(today().await, "Goa Day");
    tell("hr.people-details.updated", place("ae")).await;
    assert_eq!(today().await, "National Day");
    h.drop().await;
}

/// Today where Ana is, before she chose a zone.
async fn zone_day(h: &Harness) -> String {
    let local = crate::zone::local(&h.records.db, "UTC", crate::store::now()).await;
    local.unwrap().day
}
