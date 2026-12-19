//! Dashboards people build from what the other portals tell, what is behind a figure, insights, notes, the AI's words,
//! and alerts and mails on figures of their own.

use super::*;
use crate::period::{DAY_MS, day_key};

pub(super) fn link(org: &str) -> String {
    format!("https://analytics.example.test/o/{org}")
}

/// What another portal tells about one of its records, `days` ago.
pub(super) fn record(kind: &str, days: i64, values: Value, changed: &[&str]) -> Envelope {
    let portal = kind.split('.').next().unwrap();
    let data = json!({ "id": store::uuid_like(), "title": "Secret title", "values": values, "changed": changed, "source": null });
    let mut ev = Envelope::new(kind, portal, ORG, "asha@acme.com", 0, data);
    ev.occurred_at = iso(store::now() - days * DAY_MS);
    ev
}

fn deals(measure: &str, rest: Value) -> Value {
    let mut m =
        json!({ "source": "records", "portal": "crm", "module": "deals", "measure": measure });
    for (k, v) in rest.as_object().unwrap() {
        m[k] = v.clone();
    }
    m
}

impl World {
    /// Deals of two weeks: before 10 new ones, now 20 with 2 won; counted since long before.
    async fn deals(&self) {
        self.h.hear_definitions().await;
        self.h
            .send(record(
                "crm.deals.created",
                60,
                json!({ "stage": "lost" }),
                &[],
            ))
            .await;
        for n in 0..10 {
            let v = json!({ "name": "A name", "stage": "discovery", "value": 100 });
            self.h.send(record("crm.deals.created", 8, v, &[])).await;
            for _ in 0..2 {
                let v = json!({ "stage": "proposal", "value": 50 });
                self.h
                    .send(record("crm.deals.created", n % 6, v, &[]))
                    .await;
            }
        }
        for _ in 0..2 {
            let v = json!({ "stage": "won", "value": 700 });
            self.h
                .send(record("crm.deals.updated", 1, v, &["stage"]))
                .await;
        }
    }

    pub(super) async fn post(&self, who: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::POST, path, Some(body)).await
    }

    async fn read_metric(&self, who: &str, m: Value) -> (StatusCode, Value) {
        let (s, v) = self.post(who, "/analytics/metrics/read?days=7", m).await;
        (
            s,
            if s.is_success() {
                v["reading"].clone()
            } else {
                v
            },
        )
    }

    async fn dashboard(&self, who: &str, rest: Value) -> Value {
        let mut d = json!({ "name": "Sales", "widgets": [
            { "id": "new", "chart": "line", "metric": deals("created", json!({})) },
            { "id": "stages", "title": "Stages", "chart": "parts", "metric": deals("reached", json!({ "field": "stage" })) },
        ] });
        for (k, v) in rest.as_object().unwrap() {
            d[k] = v.clone();
        }
        let (s, v) = self.post(who, "/analytics/dashboards", d).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v
    }
}

#[tokio::test]
async fn counts_what_other_portals_tell_and_keeps_no_names() {
    let w = world().await;
    w.deals().await;
    let (s, new) = w.read_metric(&w.owner, deals("created", json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{new}");
    assert_eq!(
        (
            &new["value"],
            &new["previous"],
            &new["state"],
            &new["label"]
        ),
        (
            &json!(20.0),
            &json!(10.0),
            &json!("ok"),
            &json!("Deals created")
        )
    );
    let drawn: f64 = new["series"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_f64().unwrap())
        .sum();
    assert_eq!((drawn, new["buckets"].as_array().unwrap().len()), (20.0, 7));
    assert_eq!(
        new["place"],
        json!({ "portal": "crm", "section": "deals", "label": "Deals" })
    );

    // Sums and averages of a number, and what reached a value whenever it was made.
    let won = deals(
        "reached",
        json!({ "field": "stage", "value": "won", "number": "value" }),
    );
    let (_, won) = w.read_metric(&w.owner, won).await;
    assert_eq!(
        (&won["value"], &won["format"], &won["label"]),
        (
            &json!(1400.0),
            &json!("currency"),
            &json!("Deals: Value (Stage: Won)")
        )
    );
    let (_, mean) = w
        .read_metric(&w.owner, deals("average", json!({ "number": "value" })))
        .await;
    assert_eq!(
        (&mean["value"], &mean["previous"]),
        (&json!(50.0), &json!(100.0))
    );
    let (_, by) = w
        .read_metric(&w.owner, deals("created", json!({ "field": "stage" })))
        .await;
    assert_eq!(
        by["parts"][0],
        json!({ "key": "proposal", "label": "Proposal", "value": 20.0, "previous": 0.0 })
    );

    // Nothing but counts is kept, and nothing of this portal's own or of nobody's records.
    w.h.send(record(
        "crm.unknown.created",
        0,
        json!({ "stage": "won" }),
        &[],
    ))
    .await;
    let mut other = record("crm.deals.created", 0, json!({}), &[]);
    other.source = "marketing".into();
    w.h.send(other).await;
    w.seed(
        "goals",
        json!({ "name": "G", "target": 1, "status": "on-track" }),
    )
    .await;
    let mut kept = store::coll(&w.h.records.db, crate::activity::DAYS)
        .find(doc! {})
        .await
        .unwrap();
    while let Some(d) = futures::TryStreamExt::try_next(&mut kept).await.unwrap() {
        let text = format!("{d:?}");
        assert!(
            !text.contains("A name") && !text.contains("Secret title"),
            "{text}"
        );
        assert_eq!(
            (store::s(&d, "portal"), store::s(&d, "module")),
            ("crm".into(), "deals".into())
        );
    }

    // What cannot be counted is refused in words.
    for (bad, why) in [
        (json!({ "source": "guess" }), "what to count"),
        (deals("reached", json!({})), "field and value"),
        (deals("average", json!({})), "number to average"),
        (
            deals("average", json!({ "number": "value", "field": "stage" })),
            "leave the split out",
        ),
        (deals("deleted", json!({ "field": "stage" })), "as a whole"),
        (
            deals("created", json!({ "field": "name" })),
            "cannot be split",
        ),
        (deals("created", json!({ "number": "name" })), "no number"),
        (deals("sold", json!({})), "Choose created"),
        (
            deals("created", json!({ "module": "nothing" })),
            "Choose a portal",
        ),
        (
            json!({ "source": "events", "event": "Bad Name" }),
            "snake_case",
        ),
        (
            json!({ "source": "events", "event": "sign_up", "field": "userId" }),
            "Split events",
        ),
        (
            json!({ "source": "figures", "figure": "testing-coverage" }),
            "Choose a figure",
        ),
    ] {
        let (s, v) = w.read_metric(&w.owner, bad).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(v["error"].as_str().unwrap().contains(why), "{v} {why}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_figure_is_taken_apart_by_what_moved_it() {
    let w = world().await;
    w.deals().await;
    w.paid("upi", 1000).await;
    let behind = async |m: Value| {
        let path = "/analytics/metrics/behind?days=7";
        let (s, v) = w.post(&w.owner, path, m).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["splits"].clone()
    };
    let splits = behind(deals("created", json!({}))).await;
    let stage = splits
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "stage")
        .unwrap();
    assert_eq!(
        (&stage["parts"][0]["label"], &stage["parts"][1]["previous"]),
        (&json!("Proposal"), &json!(10.0))
    );
    assert_eq!(behind(deals("deleted", json!({}))).await, json!([]));
    let money = behind(json!({ "source": "figures", "figure": "revenue-collected" })).await;
    assert_eq!(money[0]["key"], "by-method");

    // Events of the own apps, by platform, screen and version.
    let source = w
        .seed(
            "sources",
            json!({ "name": "Web", "kind": "web-app", "status": "active" }),
        )
        .await;
    let key = w.key_for(&source).await;
    assert_eq!(
        w.ingest(Some(&key), None, visit()).await.0,
        StatusCode::ACCEPTED
    );
    let event = json!({ "source": "events", "event": "sign_up", "field": "platform" });
    let (_, r) = w.read_metric(&w.owner, event.clone()).await;
    assert_eq!(
        (&r["value"], &r["parts"][0]["key"]),
        (&json!(1.0), &json!("web"))
    );
    let mut narrowed = event.clone();
    narrowed["value"] = json!("ios");
    let (_, r) = w.read_metric(&w.owner, narrowed.clone()).await;
    assert_eq!(
        (&r["value"], &r["label"]),
        (&json!(0.0), &json!("sign_up (ios)"))
    );
    assert_eq!(behind(narrowed).await[0]["parts"], json!([]));
    assert_eq!(behind(event).await.as_array().unwrap().len(), 3);
    for (figure, first) in [
        ("product-events", "eventName"),
        ("product-errors", "eventName"),
        ("product-frustration", "eventName"),
        ("growth-signups", "platform"),
        ("product-sessions", "platform"),
    ] {
        let splits = behind(json!({ "source": "figures", "figure": figure })).await;
        assert_eq!(splits[0]["key"], first, "{figure}");
    }
    let (_, r) = w
        .read_metric(
            &w.owner,
            json!({ "source": "figures", "figure": "revenue-collected" }),
        )
        .await;
    assert_eq!((&r["value"], &r["series"]), (&json!(1000.0), &json!([])));
    w.h.drop().await;
}

impl World {
    async fn paid(&self, method: &str, amount: i64) {
        let today = day_key(store::now(), 0);
        let v = json!({ "reference": "P", "amount": amount, "status": "captured", "method": method, "paidOn": today });
        self.seed("revenue", v).await;
    }

    async fn grant(&self, portals: &[&str]) {
        self.h
            .send(member_event(ORG, "max@acme.com", "member", portals, 2))
            .await;
    }
}

#[tokio::test]
async fn people_see_only_dashboards_and_figures_that_are_for_them() {
    let w = world().await;
    w.deals().await;
    // A member without CRM can neither read nor place its figures, and is not offered them.
    let (s, _) = w.read_metric(&w.member, deals("created", json!({}))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let offered = async |who: &str| {
        let (s, v) = w.call(who, Method::GET, "/analytics/metrics", None).await;
        assert_eq!(s, StatusCode::OK);
        let ids = v["portals"].as_array().unwrap().clone();
        (ids.iter().any(|p| p["id"] == "crm"), v)
    };
    let (crm, all) = offered(&w.owner).await;
    assert!(crm);
    assert!(!offered(&w.member).await.0);
    assert!(all["figures"].as_array().unwrap().len() > 20);
    assert!(!all.to_string().contains("dashboard-figure") && !all.to_string().contains("testing-"));

    let private = w.dashboard(&w.owner, json!({})).await;
    let team = w
        .dashboard(&w.owner, json!({ "name": "Team", "sharing": "team" }))
        .await;
    let mine = json!({ "name": "For Max", "sharing": "people", "people": ["Max@acme.com", "max@acme.com"] });
    let people = w.dashboard(&w.owner, mine).await;
    assert_eq!(people["people"], json!(["max@acme.com"]));
    let (_, seen) = w
        .call(&w.member, Method::GET, "/analytics/dashboards", None)
        .await;
    let mut names: Vec<&str> = seen["dashboards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["For Max", "Team"]);
    let keys = |v: &Value| v["templates"].to_string();
    assert!(!keys(&seen).contains("\"sales\"") && keys(&seen).contains("\"apps\""));
    let (_, owners) = w.get("/analytics/dashboards").await;
    assert!(keys(&owners).contains("\"sales\"") && keys(&owners).contains("\"support\""));

    let path = |d: &Value, rest: &str| {
        format!("/analytics/dashboards/{}{rest}", d["id"].as_str().unwrap())
    };
    let data = async |d: &Value| {
        w.call(&w.member, Method::GET, &path(d, "/data"), None)
            .await
    };
    assert_eq!(data(&private).await.0, StatusCode::NOT_FOUND);
    let (s, v) = data(&team).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            &v["widgets"][1]["state"],
            &v["widgets"][1]["value"],
            &v["widgets"][1]["metric"]
        ),
        (&json!("hidden"), &Value::Null, &Value::Null)
    );
    assert!(!v["widgets"].to_string().contains("Stages"));
    assert_eq!(v["dashboard"]["mayEdit"], false);
    w.grant(&["analytics", "crm"]).await;
    let (_, v) = data(&team).await;
    assert_eq!(v["widgets"][0]["value"], 30.0, "its own 30 days");
    assert_eq!(v["widgets"][1]["title"], "Stages");

    // Only who made it, or an owner or admin it is shared with, changes it.
    let change = async |who: &str, d: &Value, version: i64, to: Value| {
        let body = json!({ "version": version, "dashboard": to });
        w.call(who, Method::PUT, &path(d, ""), Some(body)).await
    };
    let to = json!({ "name": "Renamed", "sharing": "team" });
    assert_eq!(
        change(&w.member, &team, 1, to.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, v) = change(&w.owner, &team, 1, to.clone()).await;
    assert_eq!(
        (s, &v["version"], &v["name"]),
        (StatusCode::OK, &json!(2), &json!("Renamed"))
    );
    assert_eq!(change(&w.owner, &team, 1, to).await.0, StatusCode::CONFLICT);
    let delete =
        async |who: &str, d: &Value| w.call(who, Method::DELETE, &path(d, ""), None).await.0;
    assert_eq!(delete(&w.member, &people).await, StatusCode::FORBIDDEN);
    assert_eq!(delete(&w.owner, &people).await, StatusCode::OK);
    assert_eq!(delete(&w.owner, &people).await, StatusCode::NOT_FOUND);

    // Another organization's dashboards are not there.
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "olga@acme.com",
        "owner",
        &["analytics"],
        1,
    ))
    .await;
    let at = format!("/api/o/other{}", path(&team, ""));
    let (s, _) = w.h.call(Method::GET, &at, None, Some(&w.owner)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn a_dashboard_is_checked_before_it_is_kept() {
    let w = world_with(true).await;
    w.deals().await;
    let refused = async |who: &str, body: Value, field: &str| {
        let (s, v) = w.post(who, "/analytics/dashboards", body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    };
    let widget = |chart: &str, m: Value| json!({ "chart": chart, "metric": m });
    let with = |w: Value| json!({ "name": "X", "widgets": [w] });
    let ready = json!({ "source": "figures", "figure": "revenue-net" });
    for (body, field) in [
        (json!({ "name": " " }), "name"),
        (
            json!({ "name": "X", "description": "d".repeat(501) }),
            "description",
        ),
        (json!({ "name": "X", "days": 3 }), "days"),
        (json!({ "name": "X", "compare": "decade" }), "compare"),
        (json!({ "name": "X", "sharing": "world" }), "sharing"),
        (json!({ "name": "X", "sharing": "people" }), "people"),
        (
            json!({ "name": "X", "sharing": "people", "people": ["max"] }),
            "people",
        ),
        (
            json!({ "name": "X", "mail": { "every": "hourly" } }),
            "mail.every",
        ),
        (
            json!({ "name": "X", "mail": { "every": "daily" } }),
            "mail.recipients",
        ),
        (
            json!({ "name": "X", "widgets": vec![widget("number", ready.clone()); 25] }),
            "widgets",
        ),
        (with(widget("pie", ready.clone())), "widgets.0"),
        (with(widget("line", ready.clone())), "widgets.0"),
        (
            with(widget("list", deals("created", json!({})))),
            "widgets.0",
        ),
        (
            with(widget("number", deals("sold", json!({})))),
            "widgets.0",
        ),
        (
            with(json!({ "id": "Not plain", "chart": "number", "metric": ready })),
            "widgets.0",
        ),
        (
            with(json!({ "title": "t".repeat(121), "chart": "number", "metric": ready })),
            "widgets.0",
        ),
    ] {
        refused(&w.owner, body, field).await;
    }
    refused(
        &w.member,
        with(widget("number", deals("created", json!({})))),
        "widgets.0",
    )
    .await;

    // Mails are an owner's or admin's to set; everything else a member may make for themselves.
    let mail = json!({ "every": "daily", "recipients": ["a@acme.com"] });
    let own = json!({ "name": "Mine", "widgets": [widget("number", ready)] });
    let mut mailed = own.clone();
    mailed["mail"] = mail;
    let path = "/analytics/dashboards";
    assert_eq!(
        w.post(&w.member, path, mailed).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, made) = w.post(&w.member, path, own).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    assert_eq!(made["widgets"][0]["id"].as_str().unwrap().len(), 12);
    assert_eq!(
        (&made["sharing"], &made["days"]),
        (&json!("private"), &json!(30))
    );

    // A manager's change keeps a figure they may see; a member keeps one they may not, but adds none.
    let shared = json!({ "name": "Ours", "sharing": "people", "people": ["olga@acme.com"] });
    let (_, ours) = w.post(&w.member, path, shared).await;
    let at = format!("{path}/{}", ours["id"].as_str().unwrap());
    let mut next = json!({ "name": "Ours", "sharing": "people", "people": ["olga@acme.com"],
        "widgets": [widget("number", deals("created", json!({})))] });
    let put = async |who: &str, version: i64, d: &Value| {
        let body = json!({ "version": version, "dashboard": d });
        w.call(who, Method::PUT, &at, Some(body)).await
    };
    let (s, v) = put(&w.owner, 1, &next).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    next["widgets"] = v["widgets"].clone();
    next["name"] = json!("Ours too");
    assert_eq!(put(&w.member, 2, &next).await.0, StatusCode::OK);
    next["widgets"][0]["metric"]["measure"] = json!("deleted");
    assert_eq!(
        put(&w.member, 3, &next).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(w.told("analytics.dashboards.updated").await.len(), 2);
    let told = w.told("analytics.dashboards.created").await;
    assert!(
        !told.iter().any(|t| t.to_string().contains("Mine")),
        "{told:?}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_dashboard_is_downloaded_and_mailed_on_schedule() {
    let w = world().await;
    w.deals().await;
    let d = w
        .dashboard(&w.owner, json!({ "name": "Sales <now>", "sharing": "team", "days": 7,
            "mail": { "every": "daily", "recipients": ["Ana@acme.com", "olga@acme.com"], "summary": true } }))
        .await;
    let at = format!("/analytics/dashboards/{}", d["id"].as_str().unwrap());
    let (_, rows) = w.get(&format!("{at}/export?format=json")).await;
    assert_eq!(
        rows[0],
        json!({ "Figure": "Deals created", "Of": "Total", "Value": 20.0, "Compared period": 10.0, "Unit": "number" })
    );
    let of = |name: &str| rows.as_array().unwrap().iter().any(|r| r["Of"] == name);
    assert!(of("Won") && of(&day_key(store::now(), 0)));
    let export = format!("{at}/export");
    let (s, _) = w.call(&w.member, Method::GET, &export, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let send = format!("{at}/send");
    assert_eq!(
        w.post(&w.member, &send, json!({})).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, v) = w.post(&w.owner, &send, json!({})).await;
    assert_eq!((s, &v["sent"]), (StatusCode::CREATED, &json!(2)), "{v}");
    let mail = &w.deliveries().await[0]["values"];
    assert_eq!(mail["subject"], "Dashboard: Sales <now>");
    let body = mail["body"].as_str().unwrap();
    assert!(
        body.starts_with("<div") && body.contains("Sales &lt;now&gt;") && body.contains("Acme")
    );
    assert!(body.contains("+100%, better") && body.contains("— Won"));
    let page = format!("/o/acme/dashboards?id={}", d["id"].as_str().unwrap());
    assert!(body.contains(&page));
    assert!(
        !body.contains("written by AI"),
        "no AI here: it goes without"
    );

    let on = json!({ "enabled": true, "time": "00:00", "weekday": 1, "offset": 0 });
    let path = "/analytics/mail-settings";
    w.call(&w.owner, Method::PUT, path, Some(on)).await;
    let state = async || w.get("/analytics/mail-state").await.1[d["id"].as_str().unwrap()].clone();
    assert!(state().await["nextAt"].is_string());
    let tomorrow = store::now() + DAY_MS;
    assert_eq!(mails::run_due(&w.h.records, tomorrow, link).await, 2);
    assert_eq!(mails::run_due(&w.h.records, tomorrow, link).await, 0);
    assert_eq!(state().await["status"], "queued");

    let bare = w.dashboard(&w.owner, json!({})).await;
    let send = format!(
        "/analytics/dashboards/{}/send",
        bare["id"].as_str().unwrap()
    );
    assert_eq!(
        w.post(&w.owner, &send, json!({})).await.0,
        StatusCode::BAD_REQUEST
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_alert_watches_a_figure_of_a_dashboard() {
    let w = world().await;
    w.deals().await;
    let d = w.dashboard(&w.owner, json!({ "sharing": "team" })).await;
    let id = d["id"].as_str().unwrap();
    let alert = |figure: &str| {
        json!({ "values": { "name": "Many deals", "tile": "dashboard-figure", "figure": figure,
        "condition": "rises-by", "threshold": 50, "days": "7", "recipients": ["olga@acme.com"], "active": true } })
    };
    let add = async |who: &str, figure: &str| w.post(who, "/m/alerts", alert(figure)).await;
    for (who, figure) in [
        (&w.owner, ""),
        (&w.owner, "nope/new"),
        (&w.owner, &format!("{id}/gone")),
        // The dashboard is for everybody, its CRM figures are not.
        (&w.member, &format!("{id}/new")),
    ] {
        let (s, v) = add(who, figure).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{figure}");
        assert!(v["fields"]["figure"].is_string());
    }
    let (s, made) = add(&w.owner, &format!("{id}/new")).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let alert_id = made["id"].as_str().unwrap().to_owned();
    let check = format!("/analytics/alerts/{alert_id}/check");
    let (_, out) = w.post(&w.owner, &check, json!({})).await;
    assert_eq!(
        (
            &out["status"],
            &out["value"],
            &out["change"],
            &out["notified"]
        ),
        (
            &json!("triggered"),
            &json!(20.0),
            &json!(100.0),
            &json!(true)
        )
    );
    let body = w.deliveries().await[0]["values"]["body"].clone();
    let body = body.as_str().unwrap();
    assert!(body.contains("Deals created rose by at least 50%"));
    assert!(body.contains(&format!("/o/acme/dashboards?id={id}")));

    // A member sees that it tripped, not the number of a portal they do not open.
    let path = "/analytics/alerts/state";
    let (_, v) = w.call(&w.member, Method::GET, path, None).await;
    assert_eq!(
        (&v[&alert_id]["status"], &v[&alert_id]["value"]),
        (&json!("triggered"), &Value::Null)
    );
    assert_eq!(w.get(path).await.1[&alert_id]["value"], 20.0);

    // An alert on another figure names none; a dashboard that is gone says so.
    let mut other = alert("left/over");
    other["values"]["tile"] = json!("revenue-net");
    let (_, v) = w.post(&w.owner, "/m/alerts", other).await;
    assert!(
        v["values"]["figure"]
            .as_str()
            .unwrap_or_default()
            .is_empty(),
        "{v}"
    );
    let at = format!("/analytics/dashboards/{id}");
    w.call(&w.owner, Method::DELETE, &at, None).await;
    let (_, out) = w.post(&w.owner, &check, json!({})).await;
    assert_eq!(
        (&out["status"], &out["error"]),
        (&json!("error"), &json!("tile-gone"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn insights_name_missed_targets_and_large_changes() {
    let w = world().await;
    let list = async |who: &str| {
        let path = "/analytics/insights?days=7";
        let (s, v) = w.call(who, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["insights"].as_array().unwrap().clone()
    };
    assert!(list(&w.owner).await.is_empty());
    w.deals().await;
    w.paid("upi", 100).await;
    w.call(
        &w.owner,
        Method::PUT,
        "/analytics/targets/revenue-collected",
        Some(json!({ "value": 3000 })),
    )
    .await;
    let found = list(&w.owner).await;
    assert_eq!(
        (
            &found[0]["kind"],
            &found[0]["metric"]["figure"],
            &found[0]["target"]
        ),
        (&json!("target"), &json!("revenue-collected"), &json!(700.0))
    );
    let deals = found
        .iter()
        .find(|i| i["title"] == "Deals created")
        .expect("deals doubled");
    assert_eq!(
        (&deals["change"], &deals["kind"]),
        (&json!(100.0), &json!("change"))
    );
    assert!(
        found
            .iter()
            .any(|i| i["kind"] == "new" && i["title"] == "Deals (Stage: Proposal)")
    );
    let theirs = list(&w.member).await;
    assert!(!theirs.iter().any(|i| i["metric"]["portal"] == "crm"));
    w.h.drop().await;
}

#[tokio::test]
async fn notes_are_shown_in_the_period_they_fall_in() {
    let w = world().await;
    let day = |ago: i64| day_key(store::now() - ago * DAY_MS, 0);
    w.seed(
        "chart-notes",
        json!({ "text": "New prices", "date": day(2) }),
    )
    .await;
    w.seed(
        "chart-notes",
        json!({ "text": "Long ago", "date": day(40) }),
    )
    .await;
    let path = "/analytics/notes?days=7";
    let (s, v) = w.call(&w.member, Method::GET, path, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["notes"].as_array().unwrap().len(), 1);
    assert_eq!(
        (&v["notes"][0]["text"], &v["notes"][0]["date"]),
        (&json!("New prices"), &json!(day(2)))
    );
    let d = w.dashboard_bare().await;
    let data = format!("/analytics/dashboards/{d}/data");
    assert_eq!(w.get(&data).await.1["notes"][0]["text"], "New prices");
    w.h.drop().await;
}

impl World {
    async fn dashboard_bare(&self) -> String {
        let d = json!({ "name": "Empty", "days": 7 });
        let (_, v) = self.post(&self.owner, "/analytics/dashboards", d).await;
        v["id"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn the_ai_explains_from_the_figures_and_unknown_numbers_are_named() {
    let w = world_with(true).await;
    w.deals().await;
    let explain = "/analytics/metrics/explain?days=7";
    let metric = deals("created", json!({}));
    let (asked, _) = tokio::join!(
        w.post(&w.owner, explain, metric.clone()),
        w.h.ai_reply(
            ORG,
            Ok("New deals rose from 10 to 20, about 35 next week."),
            60
        )
    );
    assert_eq!(asked.0, StatusCode::OK, "{}", asked.1);
    assert_eq!(asked.1["unsupported"], json!(["35"]));
    let request = w.told("analytics.ai-requests.created").await[0].clone();
    let prompt = request["values"]["prompt"].as_str().unwrap();
    assert!(
        prompt.contains("Proposal") && !prompt.contains("A name"),
        "{prompt}"
    );
    let s = w.post(&w.member, explain, metric).await.0;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let lines = "/analytics/insights/explain?days=7";
    let (asked, _) = tokio::join!(
        w.post(&w.owner, lines, json!({})),
        w.h.ai_reply(ORG, Ok("Twice as many deals."), 60)
    );
    assert_eq!(
        asked.1,
        json!({ "text": "Twice as many deals.", "unsupported": [] })
    );
    let (s, _) = w.post(&w.member, lines, json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "nothing to explain");

    // A mail takes the summary when every number in it is known, and goes without one otherwise.
    let d = w
        .dashboard(&w.owner, json!({ "days": 7, "mail": { "every": "weekly", "recipients": ["olga@acme.com"], "summary": true } }))
        .await;
    let send = format!("/analytics/dashboards/{}/send", d["id"].as_str().unwrap());
    for (words, kept) in [("Deals doubled to 20.", true), ("Expect 999 soon.", false)] {
        let (sent, _) = tokio::join!(
            w.post(&w.owner, &send, json!({})),
            w.h.ai_reply(ORG, Ok(words), 60)
        );
        assert_eq!(sent.0, StatusCode::CREATED);
        let mails = w.deliveries().await;
        let has = mails
            .iter()
            .any(|m| m["values"]["body"].as_str().unwrap().contains(words));
        assert_eq!(has, kept, "{words}");
    }
    let sub = json!({ "name": "Olga", "email": "olga@acme.com", "pages": ["revenue"], "frequency": "daily", "days": "7",
        "active": true, "aiSummary": true });
    let sub = w.seed("mail-subscribers", sub).await;
    let send = format!("/analytics/mail-subscribers/{sub}/send");
    let (sent, _) = tokio::join!(
        w.post(&w.owner, &send, json!({})),
        w.h.ai_reply(ORG, Ok("No payments yet."), 60)
    );
    assert_eq!(sent.0, StatusCode::CREATED);
    let mails = w.deliveries().await;
    assert!(mails.iter().any(|m| {
        m["values"]["body"]
            .as_str()
            .unwrap()
            .contains("No payments yet.")
    }));
    w.h.drop().await;
}

#[tokio::test]
async fn assistants_build_and_read_dashboards_as_their_person() {
    let w = world().await;
    w.deals().await;
    let all = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    w.h.send(Envelope::new(
        "mcp.access.snapshot",
        "mcp",
        "platform",
        "system",
        0,
        all,
    ))
    .await;
    let mut owner = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    let mut member = w.h.mcp_as(ORG, "max@acme.com", true).await;
    let metric = deals("created", json!({}));
    let period = json!({ "days": 7 });
    let args = |rest: Value| {
        let mut a = json!({ "org": ORG });
        for (k, v) in rest.as_object().unwrap() {
            a[k] = v.clone();
        }
        a
    };
    let figures = owner.call("list_figures_to_chart", args(json!({}))).await;
    assert!(figures.unwrap().to_string().contains("\"deals\""));
    let one = args(json!({ "metric": metric, "period": period }));
    let read = owner.call("read_figure", one.clone()).await.unwrap();
    assert_eq!(read["reading"]["value"], 20.0);
    assert!(member.call("read_figure", one.clone()).await.is_err());
    let moved = owner.call("find_what_moved_a_figure", one).await.unwrap();
    assert!(moved["splits"].to_string().contains("Proposal"));
    let found = owner
        .call("get_insights", args(json!({ "period": period })))
        .await;
    assert!(found.unwrap().to_string().contains("Deals created"));
    let notes = member
        .call("list_chart_notes", args(json!({ "period": period })))
        .await;
    assert_eq!(notes.unwrap()["notes"], json!([]));

    let body = json!({ "name": "By the assistant", "sharing": "team",
        "widgets": [{ "id": "a", "chart": "number", "metric": metric }] });
    let new = args(json!({ "reason": "asked for it", "dashboard": body }));
    assert!(
        member.call("create_dashboard", new.clone()).await.is_err(),
        "no CRM there"
    );
    let made = owner.call("create_dashboard", new).await.unwrap();
    let id = made["id"].as_str().unwrap();
    let list = member
        .call("list_dashboards", args(json!({})))
        .await
        .unwrap();
    assert_eq!(list["dashboards"][0]["id"], id);
    let open = args(json!({ "dashboard_id": id, "period": period }));
    let shown = member.call("read_dashboard", open).await.unwrap();
    assert_eq!(shown["widgets"][0]["state"], "hidden");
    let mut next = body.clone();
    next["name"] = json!("Better name");
    let change =
        json!({ "reason": "a better name", "dashboard_id": id, "version": 1, "dashboard": next });
    let changed = owner.call("update_dashboard", args(change)).await.unwrap();
    assert_eq!(changed["version"], 2);
    let mail = args(json!({ "reason": "send it now", "dashboard_id": id, "confirm": true }));
    let refused = owner.call("send_dashboard_mail", mail).await.unwrap_err();
    assert!(refused.contains("somebody to mail it to"), "{refused}");
    let gone = json!({ "reason": "not needed", "dashboard_id": id });
    assert!(
        owner
            .call("delete_dashboard", args(gone.clone()))
            .await
            .is_err(),
        "it asks first"
    );
    let mut sure = gone;
    sure["confirm"] = json!(true);
    assert!(
        member
            .call("delete_dashboard", args(sure.clone()))
            .await
            .is_err()
    );
    let out = owner.call("delete_dashboard", args(sure)).await.unwrap();
    assert_eq!(out["deleted"], true);
    assert!(
        owner
            .call("explain_figure", args(json!({ "metric": metric })))
            .await
            .is_err(),
        "AI is off"
    );
    w.h.drop().await;
}
