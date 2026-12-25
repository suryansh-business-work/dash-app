//! The newer parts of the partners' pages: an agreement signed with the application, a phone number proven by SMS, the
//! numbers of a partner's bookings, the parts of its banners, the switch, and the page about AI apps.

use super::partners::{PNG, Site, admin_says, application, form, record};
use crate::partners::{PHONES, SIGNED, phones};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::mcp_access::hash;
use portal_engine::testing::{member_event, said, sso};
use portal_engine::values::stamp;
use serde_json::{Value, json};

const GITA: &str = "gita@rao.test";
const DAY: i64 = 86_400_000;

fn policy(id: &str, kind: &str, text: &str) -> Envelope {
    let v = json!({ "title": "Partner terms", "status": "published", "policyType": kind, "revision": "v2", "content": text });
    record("legal.policies.updated", "acme", id, v)
}

#[tokio::test]
async fn an_agreement_is_signed_in_the_wording_that_was_read() {
    let w = Site::new().await;
    let (_, v) = w.h.get("/api/apply/acme").await;
    assert_eq!(v["agreements"], json!([]), "nothing to sign by itself");
    w.h.send(policy("p1", " Partner Agreement ", "Be fair.\n"))
        .await;
    w.h.send(policy("p2", "Privacy", "We keep little.")).await;
    let (_, v) = w.h.get("/api/apply/acme").await;
    let print = hash("Be fair.\n");
    assert_eq!(
        v["agreements"],
        json!([{ "title": "Partner terms", "text": "Be fair.\n", "version": "v2", "hash": print }])
    );
    let (_, other) = w.h.get("/api/apply/globex").await;
    assert_eq!(other["agreements"], json!([]));

    let key = w.key("acme", GITA).await;
    let signing = |name: &str, hashes: Value| {
        let mut body = application();
        body["agreement"] = json!({ "name": name, "hashes": hashes });
        body
    };
    for (body, field) in [
        (application(), "agreement.name"),
        (signing("Gita Rao", json!(["old"])), "agreement.hashes"),
        (signing(" ", json!([print])), "agreement.name"),
    ] {
        let (s, v) = w.post("acme/mine", &key, body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let (s, v) = w
        .post("acme/mine", &key, signing(" Gita Rao ", json!([print])))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let line = &v["answers"][1];
    assert_eq!(line["label"], "Signed: Partner terms");
    let value = line["value"].as_str().unwrap();
    assert!(
        value.starts_with("Gita Rao on ") && value.ends_with(&print),
        "{value}"
    );

    // The wording changes afterwards: what was signed stays readable for who signed it.
    w.h.send(policy("p1", "Partner agreement", "Be very fair."))
        .await;
    let (_, v) = w.apply(Method::GET, "acme/mine", &key, None).await;
    let signed = &v["signed"][0];
    assert_eq!(
        (&signed["text"], &signed["name"], &signed["hash"]),
        (&json!("Be fair.\n"), &json!("Gita Rao"), &json!(print))
    );
    let texts = w.h.records.db.collection::<Document>(SIGNED);
    assert_eq!(texts.count_documents(doc! {}).await.unwrap(), 1);
    w.h.drop().await;
}

impl Site {
    /// Communications says how the newest code stands.
    async fn code_is(&self, org: &str, status: &str, page: &str, error: &str) {
        let all = self.h.records.db.collection::<Document>(PHONES);
        let newest = all.find_one(doc! {}).sort(doc! { "at": -1 }).await.unwrap();
        let id = newest.unwrap().get_str("_id").unwrap().to_owned();
        let data = json!({
            "id": "o1", "source": format!("client.otp-requests:{id}"),
            "values": { "status": status, "page": page, "error": error },
        });
        let kind = "communications.otp-logs.updated";
        let ev = Envelope::new(kind, "communications", org, "", 0, data);
        self.h.send(ev).await;
    }
}

#[tokio::test]
async fn a_phone_number_is_proven_by_its_owner_alone() {
    let w = Site::new().await;
    let key = w.key("acme", GITA).await;
    let phone = "acme/mine/phone";
    assert_eq!(
        w.post(phone, "", json!({ "phone": "+91 98765 43210" }))
            .await
            .0,
        StatusCode::FORBIDDEN,
        "only with a proven address"
    );
    let (_, v) = w.apply(Method::GET, phone, &key, None).await;
    assert_eq!(v, Value::Null);
    let (s, v) = w.post(phone, &key, json!({ "phone": "98765" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["fields"]["phone"].is_string());

    let number = json!({ "phone": "+91 98765 43210" });
    let (s, v) = w.post(phone, &key, number.clone()).await;
    assert_eq!((s, &v["status"]), (StatusCode::OK, &json!("asked")), "{v}");
    // A second click is the same code.
    w.post(phone, &key, number).await;
    let asked = w.h.told(phones::ASKED).await;
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (&asked[0]["identifier"], &asked[0]["channel"]),
        (&json!("+919876543210"), &json!("sms"))
    );
    w.code_is("globex", "verified", "", "").await;
    w.code_is("acme", "sent", "https://codes.test/x", "").await;
    let (_, v) = w.apply(Method::GET, phone, &key, None).await;
    assert_eq!(
        (&v["status"], &v["page"]),
        (&json!("sent"), &json!("https://codes.test/x"))
    );
    w.code_is("acme", "verified", "", "").await;
    w.code_is("acme", "failed", "", "Too late").await;
    let (_, v) = w.apply(Method::GET, phone, &key, None).await;
    assert_eq!((&v["status"], &v["page"]), (&json!("verified"), &json!("")));

    // The application says so for this number, not for another one.
    let mut body = application();
    body["phone"] = json!("0091 98765-43210");
    let (s, v) = w.post("acme/mine", &key, body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["answers"][1]["label"], "Phone confirmed by SMS");

    // The same person as a partner has it already; a colleague and another organization do not.
    w.partner("acme", "rao", true, &[GITA, "ravi@rao.test"])
        .await;
    w.partner("globex", "gil", true, &[GITA]).await;
    let at = |who: &'static str, path: &'static str| w.mine(who, Method::GET, path, None);
    assert_eq!(at(GITA, "/acme/rao/phone").await.1["status"], "verified");
    assert_eq!(at("ravi@rao.test", "/acme/rao/phone").await.1, Value::Null);
    assert_eq!(at(GITA, "/globex/gil/phone").await.1, Value::Null);
    let help = json!({ "kind": "support", "title": "Hi", "text": "There" });
    w.mine(GITA, Method::POST, "/acme/rao/cases", Some(help))
        .await;
    let told = w.h.told("client.partner-cases.created").await;
    assert_eq!(told.last().unwrap()["phone"], "+919876543210");

    let ask = |phone: String| {
        let body = Some(json!({ "phone": phone }));
        w.mine("ravi@rao.test", Method::POST, "/acme/rao/phone", body)
    };
    ask("+44 20 7946 0000".into()).await;
    w.code_is("acme", "failed", "", "SMS is stopped").await;
    let (_, v) = at("ravi@rao.test", "/acme/rao/phone").await;
    assert_eq!(v["problem"], "SMS is stopped");
    ask("+44 20 7946 0001".into()).await;
    ask("+44 20 7946 0002".into()).await;
    let (s, _) = ask("+44 20 7946 0003".into()).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    w.h.drop().await;
}

fn booking(org: &str, id: &str, in_days: i64, status: &str, more: Value) -> Envelope {
    let at = DateTime::from_millis(DateTime::now().timestamp_millis() + in_days * DAY);
    let mut v = json!({
        "what": "Haircut", "startsAt": stamp(at), "status": status, "guests": 2, "resource": "r1",
        "name": "Vera Visitor", "email": "vera@visitor.test", "phone": "+4420", "note": "Secret",
    });
    let v_map = v.as_object_mut().unwrap();
    v_map.extend(more.as_object().unwrap().clone());
    record("bookings.bookings.updated", org, id, v)
}

#[tokio::test]
async fn bookings_are_counted_for_the_partner_that_holds_them() {
    let w = Site::new().await;
    w.partner("acme", "rao", true, &[GITA]).await;
    w.partner("acme", "zed", true, &["zed@zed.test"]).await;
    let home = |who: &'static str, path: &'static str| w.mine(who, Method::GET, path, None);
    assert_eq!(home(GITA, "/acme/rao").await.1["bookings"], Value::Null);
    let none = json!({});
    for ev in [
        // A booking may be heard of before who holds it.
        booking("acme", "b1", 3, "confirmed", none.clone()),
        booking("acme", "b2", -1, "completed", none.clone()),
        booking("acme", "b3", -1, "confirmed", none.clone()),
        booking("acme", "b4", -1, "cancelled", none.clone()),
        booking("acme", "b5", -1, "no-show", none.clone()),
        booking(
            "acme",
            "b6",
            1,
            "pending",
            json!({ "resource": null, "event": "e1", "what": "Class" }),
        ),
        booking("acme", "b7", 2, "confirmed", json!({ "resource": "r2" })),
        booking("globex", "b8", 2, "confirmed", none.clone()),
        booking("acme", "b9", 2, "confirmed", none.clone()),
        record(
            "bookings.bookings.deleted",
            "acme",
            "b9",
            json!({ "startsAt": stamp(DateTime::now()) }),
        ),
        record(
            "bookings.bookings.updated",
            "acme",
            "b10",
            json!({ "startsAt": "soon" }),
        ),
        record(
            "bookings.resources.created",
            "acme",
            "r1",
            json!({ "name": "Gita", "email": "Gita@rao.test" }),
        ),
        record(
            "bookings.resources.created",
            "acme",
            "r2",
            json!({ "name": "Zed", "email": "zed@zed.test" }),
        ),
        record("bookings.resources.deleted", "acme", "r1", json!({})),
        record(
            "bookings.events.created",
            "acme",
            "e1",
            json!({ "leader": "r1" }),
        ),
    ] {
        w.h.send(ev).await;
    }
    let (_, v) = home(GITA, "/acme/rao").await;
    let b = &v["bookings"];
    let counts =
        ["coming", "done", "cancelled", "missed", "guests"].map(|k| b[k].as_i64().unwrap());
    assert_eq!(counts, [2, 2, 1, 1, 4], "{b}");
    let next: Vec<&Value> = b["next"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| &n["what"])
        .collect();
    assert_eq!(next, ["Class", "Haircut"]);
    let done = b["trend"]["done"].as_array().unwrap();
    assert_eq!(done.iter().filter_map(Value::as_i64).sum::<i64>(), 2);
    assert_eq!(done.len(), 12);
    assert_eq!(
        home("zed@zed.test", "/acme/zed").await.1["bookings"]["coming"],
        1
    );
    // Nothing of the visitor came along.
    let kept = w.h.records.db.collection::<Document>("_partner_bookings");
    let one = kept.find_one(doc! {}).await.unwrap().unwrap().to_string();
    assert!(!one.contains("isitor") && !one.contains("Secret"), "{one}");
    w.h.drop().await;
}

#[tokio::test]
async fn the_parts_of_a_banner_are_the_partners_own() {
    let w = Site::new().await;
    w.partner("acme", "rao", true, &[GITA, "ravi@rao.test"])
        .await;
    w.partner("acme", "zed", true, &["zed@zed.test"]).await;
    let at = "/acme/rao/banner";
    let put = |who: &'static str, body: Value| w.mine(who, Method::PUT, at, Some(body));
    let send = |name: &'static str, bytes: &'static [u8]| async move {
        let path = format!(
            "/api/partner/acme/rao/files?name={name}&size={}",
            bytes.len()
        );
        (path, bytes.to_vec())
    };
    let (path, bytes) = send("l.png", PNG).await;
    let (_, logo) = w.bytes(&path, "", GITA, bytes).await;
    let (path, bytes) = send("p.pdf", b"%PDF-1.4 paper").await;
    let (_, paper) = w.bytes(&path, "", GITA, bytes).await;
    for (body, field) in [
        (json!({ "colour": "red" }), "colour"),
        (json!({ "colour": "#12345g" }), "colour"),
        (
            json!({ "colour": "#123456", "tagline": "x".repeat(121) }),
            "tagline",
        ),
        (json!({ "colour": "#123456", "logo": "nothing" }), "logo"),
        (
            json!({ "colour": "#123456", "photo": paper["id"] }),
            "photo",
        ),
    ] {
        let (s, v) = put(GITA, body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let body = json!({ "colour": "#AB3456", "tagline": " Fresh daily ", "logo": logo["id"] });
    assert_eq!(
        put("ravi@rao.test", body.clone()).await.0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a file somebody else sent"
    );
    let (s, v) = put(GITA, body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["colour"], &v["tagline"], &v["photo"]),
        (&json!("#ab3456"), &json!("Fresh daily"), &Value::Null)
    );
    // Left out, a picture stays; empty, it goes.
    let (_, v) = put("ravi@rao.test", json!({ "colour": "#000000" })).await;
    let picture = v["logo"].as_str().unwrap().replace("/api/partner", "");
    let site = &w;
    let of = |who: &'static str, path: String| async move {
        site.mine(who, Method::GET, &path, None).await.0
    };
    assert_eq!(of("ravi@rao.test", picture.clone()).await, StatusCode::OK);
    assert_eq!(of("zed@zed.test", picture).await, StatusCode::NOT_FOUND);
    assert_eq!(of(GITA, format!("{at}/kit")).await, StatusCode::NOT_FOUND);
    let (_, v) = put(GITA, json!({ "colour": "#000000", "logo": "" })).await;
    assert_eq!(v["logo"], Value::Null);
    w.h.drop().await;
}

#[tokio::test]
async fn the_switch_names_partners_and_memberships() {
    let w = Site::new().await;
    w.partner("acme", "rao", true, &[GITA]).await;
    w.partner("globex", "gil", true, &[GITA]).await;
    w.h.send(member_event("globex", GITA, "member", &["client"], 1))
        .await;
    let (_, v) = w.mine(GITA, Method::GET, "", None).await;
    assert_eq!(v["partners"].as_array().unwrap().len(), 2);
    assert_eq!(v["member"], json!([{ "slug": "globex", "name": "Globex" }]));
    // A platform admin is no member by that.
    let (_, v) =
        w.h.call(
            Method::GET,
            "/api/partner",
            None,
            Some(&sso("root@dashapp.cloud", true)),
        )
        .await;
    assert_eq!(v["member"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn the_ai_page_says_which_portals_are_open_and_why_others_are_not() {
    let w = Site::new().await;
    let site = &w;
    let at = |who: &'static str| async move {
        let path = "/api/o/acme/client/ai";
        site.h
            .call(Method::GET, path, None, Some(&sso(who, false)))
            .await
    };
    let of = |v: &Value, id: &str| {
        let all = v["portals"].as_array().unwrap();
        all.iter().find(|p| p["id"] == id).unwrap().clone()
    };
    let (_, v) = at("olga@acme.com").await;
    let client = of(&v, "client");
    assert_eq!(client["closed"], Value::Null, "{client}");
    assert!(client["url"].as_str().unwrap().ends_with("/mcp"));
    let (_, v) = at("max@acme.com").await;
    assert_eq!(of(&v, "client")["closed"], "role");
    let rules = json!({ "settings": [{
        "org": "acme", "enabled": true, "readOnly": true, "portals": ["client", "crm"], "blockedTools": ["*.delete_record"],
        "who": "everyone", "perHour": 50, "trustedHosts": [], "version": 2,
    }] });
    w.h.send(Envelope::new(
        "mcp.access.snapshot",
        "mcp",
        "",
        "",
        0,
        rules,
    ))
    .await;
    let (_, v) = at("max@acme.com").await;
    assert_eq!(
        (&v["readOnly"], &v["perHour"], &of(&v, "client")["toolsOff"]),
        (&json!(true), &json!(50), &json!(1))
    );
    let closed = ["client", "crm", "hr"].map(|id| of(&v, id)["closed"].clone());
    assert_eq!(closed, [Value::Null, json!("access"), json!("portal")]);
    assert_eq!(at("nobody@else.test").await.0, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn a_closed_form_asks_for_no_signature() {
    let w = Site::new().await;
    w.h.send(policy("p1", "Partner agreement", "Be fair."))
        .await;
    let mut shut = form();
    shut["open"] = json!(false);
    w.h.send(admin_says("admin.partner-forms.snapshot", "acme", shut))
        .await;
    let (_, v) = w.h.get("/api/apply/acme").await;
    assert!(!said(&v).contains("Be fair."), "{v}");
    w.h.drop().await;
}
