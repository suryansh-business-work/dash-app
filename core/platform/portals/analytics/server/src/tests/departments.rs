//! The department dashboards, made of what the other portals tell about single records, and app downloads: sent with a
//! key, imported from a file, and followed to a sign-up.

use super::*;
use crate::period::{DAY_MS, day_key};

/// What another portal tells about the record `id`, `hours` ago.
fn tells(kind: &str, id: &str, hours: i64, values: Value) -> Envelope {
    let portal = kind.split('.').next().unwrap();
    let data = json!({ "id": id, "title": "Secret title", "values": values, "changed": [], "source": null });
    let mut ev = Envelope::new(kind, portal, ORG, "asha@acme.com", 0, data);
    ev.occurred_at = iso(store::now() - hours * 60 * MINUTE);
    ev
}

fn day(n: i64) -> String {
    day_key(store::now() - n * DAY_MS, 0)
}

impl World {
    async fn board(&self, area: &str) -> Value {
        let (s, v) = self.get(&format!("/analytics/board/{area}?days=7")).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    async fn hears(&self, kind: &str, id: &str, hours: i64, values: Value) {
        self.h.send(tells(kind, id, hours, values)).await;
    }
}

fn tile(v: &Value, key: &str) -> Value {
    let tiles = v["board"]["tiles"].as_array().unwrap();
    let found = tiles.iter().find(|t| t["key"] == key);
    found.unwrap_or_else(|| panic!("no {key}: {v}"))["value"].clone()
}

fn row<'a>(v: &'a Value, name: &str) -> &'a Value {
    let rows = v["board"]["table"]["rows"].as_array();
    let rows = rows.unwrap_or_else(|| panic!("no table: {v}"));
    let found = rows.iter().find(|r| r[0] == name);
    &found.unwrap_or_else(|| panic!("no {name}: {rows:?}"))[1]
}

#[tokio::test]
async fn a_dashboard_is_empty_until_its_portal_told_something() {
    let w = world().await;
    w.h.hear_definitions().await;
    let v = w.board("payments").await;
    assert_eq!(
        (&v["since"], tile(&v, "payments-tried")),
        (&Value::Null, Value::Null)
    );
    let paid = json!({ "status": "success", "total": 500, "method": "card", "gateway": "Pay", "attempts": 1 });
    w.hears("finance.payments.created", "p1", 2, paid).await;
    let v = w.board("payments").await;
    assert!(v["since"].is_string());
    assert_eq!(tile(&v, "payments-tried"), 1.0);
    assert_eq!(
        v["board"]["tiles"][0]["previous"],
        Value::Null,
        "nothing is known of the days before"
    );
    // A portal that only claims to be finance, and another organization, change nothing.
    let mut fake = tells(
        "finance.payments.created",
        "p2",
        1,
        json!({ "status": "failed" }),
    );
    fake.source = "crm".into();
    w.h.send(fake).await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    let mut other = tells(
        "finance.payments.created",
        "p3",
        1,
        json!({ "status": "failed" }),
    );
    other.org_id = "globex".into();
    w.h.send(other).await;
    assert_eq!(tile(&w.board("payments").await, "payments-tried"), 1.0);
    w.h.drop().await;
}

#[tokio::test]
async fn payments_and_payouts_say_why_and_how_late() {
    let w = world().await;
    w.h.hear_definitions().await;
    let pay = |status: &str, attempts: i64, error: &str| json!({ "status": status, "total": 100, "method": "card", "gateway": "Pay", "attempts": attempts, "error": error });
    w.hears("finance.payments.created", "a", 5, pay("success", 1, ""))
        .await;
    w.hears(
        "finance.payments.created",
        "b",
        5,
        pay("failed", 1, "Card declined"),
    )
    .await;
    w.hears("finance.payments.updated", "b", 4, pay("success", 2, ""))
        .await;
    w.hears(
        "finance.payments.created",
        "c",
        3,
        pay("failed", 2, "Card declined"),
    )
    .await;
    // Told late and twice, an old event does not undo the newer one.
    w.hears(
        "finance.payments.created",
        "b",
        5,
        pay("failed", 1, "Card declined"),
    )
    .await;
    w.hears(
        "finance.failed-payments.created",
        "c",
        3,
        json!({ "status": "open", "amount": 100 }),
    )
    .await;
    let v = w.board("payments").await;
    assert_eq!(
        [
            "payments-tried",
            "payments-failed",
            "payments-failed-amount",
            "payments-retried",
            "payments-won-back",
            "payments-open-cases"
        ]
        .map(|k| tile(&v, k)),
        [
            json!(3.0),
            json!(1.0),
            json!(100.0),
            json!(2.0),
            json!(50.0),
            json!(1.0)
        ]
    );
    assert!(
        v["board"]["breakdowns"]
            .to_string()
            .contains("Card declined")
    );

    let out = |status: &str, due: i64| json!({ "payee": "Print House", "kind": "supplier", "amountRequested": 300, "status": status, "dueOn": day(due) });
    w.hears("finance.payouts.created", "x", 60, out("pending", 1))
        .await;
    let mut paid = out("paid", 1);
    paid["paidAt"] = json!(ago(12 * 60));
    w.hears("finance.payouts.updated", "x", 12, paid).await;
    w.hears("finance.payouts.created", "y", 60, out("approved", 1))
        .await;
    let v = w.board("payouts").await;
    assert_eq!(
        [
            "payouts-paid",
            "payouts-waiting",
            "payouts-overdue",
            "payouts-days"
        ]
        .map(|k| tile(&v, k)),
        [json!(300.0), json!(300.0), json!(1.0), json!(2.0)]
    );
    // Deleted there, gone here, with its values.
    w.hears("finance.payouts.deleted", "y", 1, json!({})).await;
    assert_eq!(tile(&w.board("payouts").await, "payouts-waiting"), 0.0);
    let gone = store::coll(&w.h.records.db, "_facts")
        .find_one(doc! { "record": "y" })
        .await
        .unwrap()
        .unwrap();
    assert!(!gone.to_string().contains("Print House"));
    w.h.drop().await;
}

#[tokio::test]
async fn support_people_and_staff_targets_are_told_apart() {
    let w = world().await;
    w.h.hear_definitions().await;
    let ticket = |who: &str, more: Value| {
        let mut t = json!({ "subject": "Help", "assignee": who, "status": "open" });
        for (k, v) in more.as_object().unwrap() {
            t[k] = v.clone();
        }
        t
    };
    w.hears(
        "support.tickets.created",
        "t1",
        10,
        ticket("asha@acme.com", json!({})),
    )
    .await;
    let answered = json!({ "status": "resolved", "firstResponseAt": ago(8 * 60), "resolvedAt": ago(60), "rating": 5 });
    w.hears(
        "support.tickets.updated",
        "t1",
        1,
        ticket("asha@acme.com", answered),
    )
    .await;
    w.hears("support.tickets.created", "t2", 5, ticket("", json!({})))
        .await;
    let v = w.board("support").await;
    assert_eq!(
        (tile(&v, "support-tickets"), tile(&v, "support-open")),
        (json!(2.0), json!(1.0))
    );
    let first = tile(&v, "support-first-reply").as_f64().unwrap();
    assert!((first - 2.0 * 3_600_000.0).abs() < 60_000.0, "{first}");
    assert_eq!(row(&v, "asha@acme.com")[0], 1.0);

    let person = |email: &str, dept: &str, more: Value| {
        let mut t = json!({ "name": "A name", "email": email, "department": dept, "status": "active", "joinDate": day(400) });
        for (k, v) in more.as_object().unwrap() {
            t[k] = v.clone();
        }
        t
    };
    w.hears(
        "hr.employees.created",
        "e1",
        400 * 24,
        person("asha@acme.com", "Sales", json!({})),
    )
    .await;
    w.hears(
        "hr.employees.created",
        "e2",
        400 * 24,
        person("ravi@acme.com", "Sales", json!({})),
    )
    .await;
    let left = json!({ "status": "exited", "exitDate": day(2) });
    w.hears(
        "hr.employees.updated",
        "e2",
        24,
        person("ravi@acme.com", "Sales", left),
    )
    .await;
    let v = w.board("people").await;
    assert_eq!(
        (tile(&v, "people-headcount"), tile(&v, "people-left")),
        (json!(1.0), json!(1.0))
    );
    let kept = store::coll(&w.h.records.db, "_facts")
        .find_one(doc! { "record": "e1" })
        .await
        .unwrap()
        .unwrap()
        .to_string();
    assert!(
        !kept.contains("asha@acme.com") && !kept.contains("A name"),
        "{kept}"
    );

    let month = day(0)[..7].to_owned();
    let target = json!({ "employee": "asha@acme.com", "month": month, "status": "reviewed", "completionPercent": 80 });
    w.hears("hr.targets.created", "g1", 2, target).await;
    // A month is in the period its first day is in.
    let (_, v) = w.get("/analytics/board/staff?days=31").await;
    assert_eq!(
        (tile(&v, "staff-targets"), tile(&v, "staff-achieved")),
        (json!(1.0), json!(80.0))
    );
    assert!(
        row(&v, "Sales").is_array(),
        "by the team of who has the target"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn policies_forms_links_and_coupons_have_their_rates() {
    let w = world().await;
    w.h.hear_definitions().await;
    let policy = json!({ "title": "Leave policy", "status": "published", "requiresAcceptance": true, "contentHash": "v2", "lastNotifiedCount": 4, "lastNotifiedHash": "v2" });
    w.hears("legal.policies.created", "pol", 24, policy).await;
    for (id, hash, who) in [
        ("1", "v1", "a@acme.com"),
        ("2", "v2", "a@acme.com"),
        ("3", "v1", "b@acme.com"),
    ] {
        let said =
            json!({ "policy": "pol", "contentHash": hash, "email": who, "acceptedAt": ago(60) });
        w.hears("legal.acceptances.created", id, 1, said).await;
    }
    let v = w.board("legal").await;
    assert_eq!(
        ["legal-acceptances", "legal-current", "legal-outdated"].map(|k| tile(&v, k)),
        [json!(3.0), json!(50.0), json!(1.0)]
    );
    assert_eq!(
        row(&v, "Leave policy")[2],
        25.0,
        "of the four people told about it"
    );

    let key = w.source_key().await;
    let seen = |device: &str, id: &str| {
        json!({ "deviceId": device, "context": { "utmSource": "poster", "utmCampaign": "spring" }, "events": [{
        "eventName": "screen_view", "clientEventId": id, "sessionId": format!("s-{device}"), "occurredAt": ago(90),
        "platform": "web", "screenName": "Contact", "path": "/contact",
    }] })
    };
    for d in ["d1", "d2", "d3", "d4"] {
        let (s, v) = w.ingest(Some(&key), None, seen(d, "v")).await;
        assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    }
    let sent = json!({ "name": "Asha", "formType": "contact", "pageUrl": "https://acme.com/contact?x=1", "status": "new" });
    w.hears("website.submissions.created", "f1", 1, sent).await;
    let v = w.board("forms").await;
    assert_eq!(
        ["forms-sent", "forms-people", "forms-rate"].map(|k| tile(&v, k)),
        [json!(1.0), json!(4.0), json!(25.0)],
        "{v}"
    );

    let order = |id: i64, code: &str| json!({ "number": id, "discountCode": code, "discount": 20, "total": 180, "status": "paid" });
    w.hears("marketing.links.created", "l1", 24, json!({ "code": "spring", "label": "Poster", "utmSource": "poster", "utmCampaign": "spring" })).await;
    w.hears(
        "marketing.coupons.created",
        "c1",
        24,
        json!({ "code": "HELLO", "usedCount": 1 }),
    )
    .await;
    w.hears("ecomm.orders.created", "o1", 2, order(1, "hello"))
        .await;
    w.hears("ecomm.orders.created", "o2", 2, order(2, "")).await;
    let v = w.board("links").await;
    assert_eq!(
        [
            "links-coupon-orders",
            "links-coupon-sales",
            "links-coupon-discount"
        ]
        .map(|k| tile(&v, k)),
        [json!(1.0), json!(180.0), json!(20.0)]
    );
    assert_eq!(tile(&v, "links-clicks"), Value::Null, "nobody told of any");
    w.h.drop().await;
}

#[tokio::test]
async fn clicks_of_links_are_counted_once_and_by_day() {
    let w = world().await;
    w.h.hear_definitions().await;
    const TOLD: &str = "marketing.link-clicks.updated";
    let says = |clicks: i64, added: i64| json!({ "link": "l1", "code": "spring", "label": "Poster", "clicks": clicks, "added": added });
    // The link itself is only told of when somebody changes it: the clicks count all the same.
    w.hears(TOLD, "l1", 30, says(12, 2)).await;
    w.hears(TOLD, "l1", 30, says(12, 2)).await;
    assert_eq!(tile(&w.board("links").await, "links-clicks"), 2.0);
    let poster = json!({ "code": "spring", "label": "Poster", "channel": "qr-code", "utmSource": "poster", "utmCampaign": "spring" });
    w.hears("marketing.links.created", "l1", 40, poster).await;
    // One event was lost on the way: the next one knows.
    w.hears(TOLD, "l1", 1, says(20, 5)).await;
    let v = w.board("links").await;
    assert_eq!(tile(&v, "links-clicks"), 10.0);
    assert_eq!(row(&v, "Poster")[0], 10.0);
    assert_eq!(v["board"]["breakdowns"][0]["slices"][0]["value"], 10.0);
    let days = v["board"]["trends"][0]["series"][0]["values"].clone();
    let days: f64 = days
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_f64)
        .sum();
    assert_eq!(days, 10.0);

    // Somebody who only says to be Marketing, an event without a count, and another organization.
    let mut fake = tells(TOLD, "l1", 1, says(900, 900));
    fake.source = "crm".into();
    w.h.send(fake).await;
    w.hears(TOLD, "l1", 1, json!({ "link": "l1" })).await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    let mut other = tells(TOLD, "l1", 1, says(50, 50));
    other.org_id = "globex".into();
    w.h.send(other).await;
    assert_eq!(tile(&w.board("links").await, "links-clicks"), 10.0);
    let kept = store::coll(&w.h.records.db, "_link_clicks");
    let theirs = kept.count_documents(doc! { "orgId": "globex" }).await;
    assert_eq!(theirs.unwrap(), 1);
    w.h.drop().await;
}

impl World {
    async fn installs(&self, key: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/analytics/installs")
            .header("content-type", "application/json")
            .header(KEY_HEADER, key)
            .body(Body::from(body.to_string()))
            .unwrap();
        let res = self.h.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
}

#[tokio::test]
async fn app_downloads_are_sent_imported_and_followed_to_a_sign_up() {
    let w = world_with(true).await;
    let app = json!({ "name": "Phone app", "kind": "ios", "status": "active" });
    let source = w.seed("sources", app).await;
    let key = w.key_for(&source).await;
    let site = w.source_key().await;
    let one = |day: String, installs: i64| json!({ "days": [{ "day": day, "platform": "ios", "country": "IN", "installs": installs }] });
    assert_eq!(
        w.installs("pak_wrong", one(day(1), 3)).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        w.installs(&site, one(day(1), 3)).await.0,
        StatusCode::FORBIDDEN,
        "a website's key is public"
    );
    let (s, v) = w.installs(&key, one("yesterday".into(), 3)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["fields"]["days.0.day"], "Use a day like 2026-12-31.");
    assert_eq!(
        w.installs(&key, one(day(1), 3)).await.0,
        StatusCode::ACCEPTED
    );
    // The stores correct a day later: the new number replaces the old one.
    assert_eq!(
        w.installs(&key, one(day(1), 4)).await.0,
        StatusCode::ACCEPTED
    );

    let import = "/analytics/installs/import";
    let file = |n: i64| {
        format!(
            "Date,Country,Downloads\n{},IN,{n}\n{},US,2\n",
            day(1),
            day(2)
        )
    };
    let body = |n: i64, preview: bool| json!({ "source": source, "platform": "ios", "file": file(n), "preview": preview });
    let (s, _) = w
        .call(&w.member, Method::POST, import, Some(body(8, true)))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let seen = w.ok(Method::POST, import, body(8, true)).await;
    assert_eq!(
        (&seen["days"], &seen["installs"], &seen["replaced"]),
        (&json!(2), &json!(10), &json!(1))
    );
    let v = w.board("installs").await;
    assert_eq!(tile(&v, "installs-store"), 4.0, "a preview changes nothing");
    let done = w.ok(Method::POST, import, body(8, false)).await;
    assert_eq!(done["done"], true);
    let (_, missing) = w.get("/analytics/installs/missing").await;
    assert_eq!(missing["days"].as_array().unwrap().len(), 29);
    let (s, v) = w
        .call(&w.owner, Method::POST, import, Some(json!({ "source": source, "platform": "ios", "file": "a,b\n1,2\n", "preview": true })))
        .await;
    assert_eq!(
        (s, v["fields"]["file"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("The file needs a column named day or date.")
        )
    );

    // Two devices start the app; on one of them somebody signs up.
    let start = |device: &str| {
        json!({ "deviceId": device, "events": [{
        "eventName": "app_install", "clientEventId": "i", "sessionId": format!("s-{device}"), "occurredAt": ago(50),
        "platform": "ios", "appVersion": "2.0",
    }] })
    };
    for d in ["d1", "d2"] {
        assert_eq!(
            w.ingest(Some(&key), None, start(d)).await.0,
            StatusCode::ACCEPTED
        );
    }
    let up = json!({ "deviceId": "d1", "userId": "u-1", "events": [{
        "eventName": "sign_up", "clientEventId": "u", "sessionId": "s-d1", "occurredAt": ago(40), "platform": "ios",
    }] });
    w.ingest(Some(&key), None, up).await;
    let v = w.board("installs").await;
    assert_eq!(
        [
            "installs-store",
            "installs-started",
            "installs-sign-ups",
            "installs-start-rate"
        ]
        .map(|k| tile(&v, k)),
        [json!(10.0), json!(2.0), json!(1.0), json!(50.0)]
    );
    assert_eq!(
        tile(&v, "installs-store-rate"),
        Value::Null,
        "five days have no store number"
    );
    assert_eq!(w.h.told("analytics.app-downloads.imported").await.len(), 1);

    // Every intake is in the log, the newest first, and only owners and admins read it.
    let (s, _) = w
        .call(&w.member, Method::GET, "/analytics/installs/log", None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let mut mcp = w.h.mcp().await;
    let record = json!({ "org": ORG, "source": source, "reason": "The store's report of yesterday", "days": [{ "day": day(3), "platform": "android", "country": "IN", "installs": 5 }] });
    mcp.call("record_app_downloads", record).await.unwrap();
    let (_, log) = w.get("/analytics/installs/log").await;
    let items = log["items"].as_array().unwrap();
    let how: Vec<(&str, bool)> = items
        .iter()
        .map(|i| (i["via"].as_str().unwrap(), i["ok"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        how,
        [
            ("assistant", true),
            ("file", true),
            ("key", true),
            ("key", true),
            ("key", false)
        ]
    );
    assert_eq!(
        (
            &items[1]["source"],
            &items[1]["days"],
            &items[1]["installs"],
            &items[1]["by"]
        ),
        (
            &json!("Phone app"),
            &json!(2),
            &json!(10),
            &json!("olga@acme.com")
        )
    );
    assert_eq!(
        (&items[0]["first"], &items[0]["installs"]),
        (&json!(day(3)), &json!(5))
    );
    assert!(items[4]["problem"].as_str().unwrap().contains("days.0.day"));
    assert_eq!((&log["total"], &log["page"]), (&json!(5), &json!(1)));
    let (_, empty) = w.get("/analytics/installs/log?page=2").await;
    assert_eq!(empty["items"], json!([]));
    let told = mcp
        .call("list_app_download_syncs", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(told["total"], 5);
    // A day sent for a source nobody has is refused and not logged: there is nothing it belongs to.
    assert!(
        mcp.call(
            "record_app_downloads",
            json!({ "org": ORG, "source": "nobody", "reason": "Try it out", "days": [] })
        )
        .await
        .is_err()
    );

    // Another organization sees none of it.
    w.h.send(org_event("globex", 1, "Globex")).await;
    w.h.send(member_event(
        "globex",
        "gina@globex.com",
        "owner",
        &["analytics"],
        1,
    ))
    .await;
    let gina = sso("gina@globex.com", false);
    let path = "/api/o/globex/analytics/board/installs?days=7";
    let (_, v) = w.h.call(Method::GET, path, None, Some(&gina)).await;
    assert_eq!(
        (tile(&v, "installs-store"), tile(&v, "installs-started")),
        (Value::Null, json!(0.0))
    );
    let path = "/api/o/globex/analytics/installs/log";
    let (_, theirs) = w.h.call(Method::GET, path, None, Some(&gina)).await;
    assert_eq!(theirs["total"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn money_customers_messages_campaigns_and_content_have_their_dashboards() {
    let w = world().await;
    w.h.hear_definitions().await;
    let paid = json!({ "status": "success", "total": 118, "tax": 18, "gatewayFee": 2, "gatewayTax": 0.36, "gateway": "Pay", "paidAt": ago(60) });
    w.hears("finance.payments.created", "p1", 2, paid).await;
    let back =
        json!({ "status": "refunded", "amount": 20, "kind": "order", "refundedAt": ago(30) });
    w.hears("finance.refunds.created", "r1", 1, back).await;
    let asha = json!({ "name": "Asha Rao", "email": "asha@home.example", "phone": "+15550100", "line1": "1 High Street", "city": "Pune", "orders": 1, "spent": 118, "lastOrderAt": ago(60) });
    w.hears("ecomm.customers.created", "c1", 2, asha).await;
    let sent = json!({ "channel": "whatsapp", "category": "marketing", "status": "read", "cost": 0.8, "origin": "campaign" });
    w.hears("communications.messages.created", "m1", 2, sent)
        .await;
    let run =
        json!({ "name": "Diwali", "channel": "whatsapp", "spend": 40, "status": "completed" });
    w.hears("marketing.campaigns.created", "k1", 2, run).await;
    let person = json!({ "campaignName": "Diwali", "channel": "whatsapp", "status": "delivered", "openedAt": ago(50), "phone": "+15550100" });
    w.hears("marketing.campaign-recipients.created", "k1p1", 2, person)
        .await;
    let plan = json!({ "title": "Our story", "status": "drafting", "channel": "website" });
    w.hears("marketing.content.created", "n1", 2, plan).await;

    let v = w.board("money").await;
    assert_eq!(
        (
            tile(&v, "money-tax"),
            tile(&v, "money-fees"),
            tile(&v, "money-left")
        ),
        (json!(18.0), json!(2.36), json!(77.64))
    );
    let v = w.board("customers").await;
    assert_eq!(tile(&v, "customers-complete"), 100.0);
    assert_eq!(row(&v, "Pune")[0], 1.0);
    let v = w.board("messages").await;
    assert_eq!(row(&v, "WhatsApp: marketing")[5], 0.8);
    let v = w.board("campaigns").await;
    assert_eq!(
        row(&v, "WhatsApp"),
        &json!([1.0, 100.0, 100.0, 0.0, 0.0, 40.0])
    );
    let v = w.board("content").await;
    assert_eq!(v["board"]["breakdowns"][0]["slices"][1]["value"], 1.0);

    // Only what the dashboards need is kept: who the people are is not.
    let facts = w.h.records.db.collection::<Document>(crate::facts::FACTS);
    let kept = facts
        .find_one(doc! { "of": "ecomm.customers" })
        .await
        .unwrap()
        .unwrap()
        .to_string();
    assert!(!kept.contains("asha") && !kept.contains("5550100") && !kept.contains("High Street"));
    // A member who may not open the portal does not see its numbers here, and another organization has none.
    let gina = w.globex().await;
    for area in ["money", "customers", "messages", "campaigns", "content"] {
        let path = format!("/analytics/board/{area}");
        let (s, _) = w.call(&w.member, Method::GET, &path, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{area}");
        let (s, v) = w.as_globex(&gina, Method::GET, &path, None).await;
        assert_eq!((s, &v["since"]), (StatusCode::OK, &Value::Null), "{area}");
        let tiles = v["board"]["tiles"].as_array().unwrap();
        assert!(tiles.iter().all(|t| t["value"].is_null()), "{area}: {v}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn tests_accounts_errors_safety_and_files_have_their_dashboards() {
    let w = world().await;
    w.h.hear_definitions().await;
    w.hears(
        "tests.projects.created",
        "p1",
        40,
        json!({ "name": "Shop app" }),
    )
    .await;
    let run = json!({ "title": "CI 7", "project": "p1", "kind": "unit", "status": "passed", "passed": 9, "failed": 1, "lineCoverage": 81.5, "author": "asha@acme.com" });
    w.hears("tests.test-runs.created", "r1", 5, run).await;
    let v = w.board("automated").await;
    assert_eq!(
        (tile(&v, "automated-runs"), tile(&v, "automated-lines")),
        (json!(1.0), json!(81.5))
    );
    assert_eq!(row(&v, "Shop app")[2], 81.5);
    let stress = json!({ "title": "Load", "project": "p1", "scenario": "soak", "status": "completed", "requests": 200, "errors": 1, "p95Ms": 220 });
    w.hears("tests.stress-runs.created", "s1", 4, stress).await;
    let path = "/analytics/board/stress?days=7";
    let (s, _) = w.get(path).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "Tests shows them to the platform team only"
    );
    let root = sso("root@dashapp.cloud", true);
    let (_, v) = w.call(&root, Method::GET, path, None).await;
    assert_eq!(
        (&row(&v, "Soak")[2], &row(&v, "Soak")[4]),
        (&json!(0.5), &json!(220.0))
    );

    // Followers are remembered day by day: the newest telling of a day stays.
    let account = |n: i64| json!({ "name": "Our Insta", "network": "instagram", "status": "connected", "followers": n });
    w.hears("marketing.channels.created", "c1", 24 * 9, account(100))
        .await;
    w.hears("marketing.channels.updated", "c1", 1, account(140))
        .await;
    w.hears("marketing.channels.updated", "c1", 24 * 9, account(90))
        .await;
    let post = json!({ "title": "Hi", "network": "instagram", "status": "published", "likes": 5, "comments": 1 });
    w.hears("marketing.posts.created", "m1", 3, post).await;
    let v = w.board("social").await;
    assert_eq!(
        (tile(&v, "social-followers"), tile(&v, "social-reactions")),
        (json!(140.0), json!(6.0))
    );
    assert_eq!(row(&v, "Instagram")[0], 140.0);

    let error = json!({ "title": "Null of asha@acme.com", "message": "secret", "fingerprint": "f", "status": "open", "count": 4, "app": "Shop", "firstRelease": "2.0" });
    w.hears("tech.error-groups.created", "e1", 3, error).await;
    assert_eq!(row(&w.board("errors").await, "2.0")[1], 4.0);
    let check = json!({ "email": "asha@acme.com", "ip": "10.1.1.1", "location": "Pune", "app": "Shop", "method": "device", "outcome": "failed" });
    w.hears("tech.login-verifications.created", "l1", 3, check)
        .await;
    let gone = json!({ "email": "ravi@acme.com", "status": "pending", "channel": "app" });
    w.hears("tech.deletion-requests.created", "x1", 2, gone)
        .await;
    let v = w.board("safety").await;
    assert_eq!(
        (tile(&v, "safety-refused"), tile(&v, "safety-waiting")),
        (json!(100.0), json!(1.0))
    );

    let file = |size: i64| json!({ "name": "cv of asha.pdf", "mime": "application/pdf", "size": size, "uploadedBy": "asha@acme.com" });
    w.hears("hr.files.created", "f1", 3, file(2_097_152)).await;
    w.hears("crm.files.created", "f1", 3, file(1_048_576)).await;
    w.hears("crm.files.deleted", "f1", 2, file(1_048_576)).await;
    let v = w.board("files").await;
    assert_eq!(
        (tile(&v, "files-size"), tile(&v, "files-count")),
        (json!(2.0), json!(1.0))
    );

    // Nobody is named, and no place is kept.
    let facts = w.h.records.db.collection::<Document>(crate::facts::FACTS);
    let all: Vec<Document> = futures::TryStreamExt::try_collect(facts.find(doc! {}).await.unwrap())
        .await
        .unwrap();
    let text = all.iter().map(ToString::to_string).collect::<String>();
    for secret in ["asha", "ravi@", "10.1.1.1", "Pune", "secret"] {
        assert!(!text.contains(secret), "{secret}");
    }
    let (s, _) = w
        .call(&w.member, Method::GET, "/analytics/board/safety", None)
        .await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "who may not open Tech does not see it here"
    );
    w.h.drop().await;
}

/// Answers, as Integrations, every question that waits until `n` were answered.
async fn answers(w: &World, n: usize, of: impl Fn(&str) -> Result<Value, &'static str>) {
    let asks = w.h.records.db.collection::<Document>("_asks");
    let mut done = 0;
    while done < n {
        let Some(d) = asks.find_one(doc! { "status": "queued" }).await.unwrap() else {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            continue;
        };
        let values = match of(d.get_str("kind").unwrap()) {
            Ok(data) => json!({ "status": "completed", "data": data }),
            Err(why) => json!({ "status": "failed", "error": why }),
        };
        let source = format!(
            "analytics.connection-requests:{}",
            d.get_str("_id").unwrap()
        );
        let data = json!({ "id": format!("a{done}"), "title": "", "values": values, "changed": [], "source": source });
        let kind = "integrations.connection-answers.created";
        w.h.send(Envelope::new(kind, "integrations", ORG, "", 0, data))
            .await;
        done += 1;
    }
}

#[tokio::test]
async fn the_stores_are_read_every_day_and_their_stars_kept() {
    let w = world_with(true).await;
    let (_, log) = w.get("/analytics/outside/stores/log").await;
    assert_eq!(log["pulls"], json!([]));
    let set = json!({ "appleAppId": "1234567890", "playPackage": "com.acme.shop" });
    let (s, v) = w
        .call(&w.owner, Method::PUT, "/analytics/outside", Some(set))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let at = |days: i64| iso(store::now() - days * DAY_MS);
    let old = json!({ "reviews": [
        { "rating": 2, "author": "Asha Rao", "text": "Slow", "at": at(3), "version": "1.0", "reply": "" }, { "text": "No stars" },
    ] });
    let first = |kind: &str| {
        if kind == "playstats.reviews" {
            Ok(old.clone())
        } else {
            Err("The key is not valid.")
        }
    };
    let (ran, ()) = tokio::join!(w.h.run_schedules(), answers(&w, 2, first));
    assert!(ran.iter().any(|j| j == "analytics.stores"), "{ran:?}");
    let (_, log) = w.get("/analytics/outside/stores/log").await;
    let line = |store: &str| {
        log["pulls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["store"] == store)
            .unwrap()
            .clone()
    };
    assert_eq!(
        (&line("Google Play")["read"], &line("Google Play")["new"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(line("App Store")["error"], "The key is not valid.");

    // Google Play no longer tells that review; its stars still count, without its words.
    let now = json!({ "reviews": [{ "rating": 5, "author": "Ravi", "text": "Better", "at": at(1), "reply": "Thanks" }] });
    let later = |kind: &str| {
        Ok(if kind == "playstats.reviews" {
            now.clone()
        } else {
            json!({ "reviews": [] })
        })
    };
    let (page, ()) = tokio::join!(
        w.get("/analytics/outside/stores?days=7&fresh=true"),
        answers(&w, 2, later)
    );
    let (s, v) = page;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (tile(&v, "store-rating"), tile(&v, "store-reviews")),
        (json!(3.5), json!(2.0))
    );
    assert_eq!(v["reviews"].as_array().unwrap().len(), 1);
    let stars = w.h.records.db.collection::<Document>("_store_stars");
    let kept = stars
        .find_one(doc! { "rating": 2.0 })
        .await
        .unwrap()
        .unwrap()
        .to_string();
    assert!(!kept.contains("Asha") && !kept.contains("Slow"), "{kept}");
    let gina = w.globex().await;
    let (_, other) = w
        .as_globex(&gina, Method::GET, "/analytics/outside/stores/log", None)
        .await;
    assert_eq!(other["pulls"], json!([]));
    w.h.drop().await;
}
