//! The language of the screens: what a portal keeps of an organization's languages and texts, what its web app gets,
//! and what it tells the Localization portal.

use super::{Harness, member_event, org_event, sso};
use crate::events::{Envelope, OUTBOX, bindings};
use axum::http::{Method, StatusCode};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use serde_json::{Value, json};

async fn harness(def: &str) -> Harness {
    let h = Harness::new(def, true, true).await;
    for org in ["acme", "beta"] {
        h.send(org_event(org, 1, org)).await;
        let portals = [h.records.def.id.as_str()];
        h.send(member_event(org, "asha@acme.com", "member", &portals, 1))
            .await;
    }
    h
}

fn from(portal: &str, kind: &str, org: &str, data: Value) -> Envelope {
    Envelope::new(kind, portal, org, "", 0, data)
}

fn languages(version: i64, default: &str) -> Envelope {
    let all = json!([
        { "code": "en", "name": "English", "nativeName": "English" },
        { "code": "hi", "name": "Hindi", "nativeName": "हिन्दी" },
        { "code": "ar", "name": "Arabic", "nativeName": "العربية", "rtl": true },
    ]);
    from(
        "localization",
        "localization.languages.snapshot",
        "acme",
        json!({ "version": version, "default": default, "languages": all }),
    )
}

fn texts(version: i64, locale: &str, body: Value) -> Envelope {
    let mut data = json!({ "version": version, "locale": locale });
    data.as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    from(
        "localization",
        "localization.texts-crm.snapshot",
        "acme",
        data,
    )
}

/// What the portal queued for the others under `key`.
async fn told(h: &Harness, key: &str) -> Vec<Envelope> {
    let rows: Vec<Document> = h
        .records
        .db
        .collection::<Document>(OUTBOX)
        .find(doc! { "routingKey": key })
        .sort(doc! { "createdAt": 1 })
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    rows.iter()
        .map(|d| serde_json::from_str(d.get_str("body").unwrap()).unwrap())
        .collect()
}

#[tokio::test]
async fn a_person_reads_the_portal_in_their_language() {
    let h = harness(crate::testdata::SAMPLE).await;
    let asha = sso("asha@acme.com", false);
    let session = async || {
        let (_, s) = h.call(Method::GET, "/api/session", None, Some(&asha)).await;
        (s["orgs"][0]["i18n"].clone(), s["orgs"][1]["i18n"].clone())
    };
    let choose = async |language: Value| {
        let body = json!({ "language": language });
        h.call(Method::PUT, "/api/o/acme/language", Some(body), Some(&asha))
            .await
    };
    let read = async |org: &str, locale: &str, who: Option<&str>| {
        let path = format!("/api/o/{org}/i18n/{locale}");
        h.call(Method::GET, &path, None, who).await
    };

    assert_eq!(session().await, (Value::Null, Value::Null));
    assert_eq!(choose(json!("hi")).await.0, StatusCode::BAD_REQUEST);

    h.send(languages(2, "hi")).await;
    h.send(languages(1, "en")).await; // an older one that comes late changes nothing
    let (acme, beta) = session().await;
    assert_eq!(
        (&acme["locale"], &acme["version"]),
        (&json!("hi"), &json!(""))
    );
    assert_eq!(acme["languages"][2]["rtl"], true);
    assert_eq!(acme["languages"][1]["nativeName"], "हिन्दी");
    assert_eq!(beta, Value::Null, "another organization");

    // A text with dots and dollar signs, plural forms, and the organization's own English word.
    let hindi = json!({ "texts": { "Deals": "सौदे", "Cost in $ (approx.)": "लागत", "{{count}} deals": { "one": "{{count}} सौदा", "other": "{{count}} सौदे" } } });
    h.send(texts(3, "hi", hindi)).await;
    h.send(texts(2, "hi", json!({ "texts": { "Deals": "old" } })))
        .await;
    h.send(texts(1, "en", json!({ "texts": { "Deals": "Jobs", "Won": "Booked" }, "places": { "deals.stage": { "New": "Fresh" } } })))
        .await;
    assert_eq!(session().await.0["version"], "3.1");
    let (s, b) = read("acme", "hi", Some(&asha)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["texts"]["Deals"], "सौदे");
    assert_eq!(b["texts"]["Won"], "Booked");
    assert_eq!(b["texts"]["Cost in $ (approx.)"], "लागत");
    assert_eq!(b["texts"]["{{count}} deals"]["one"], "{{count}} सौदा");
    assert_eq!(b["places"]["deals.stage"]["New"], "Fresh");
    let (_, words) = read("acme", "en", Some(&asha)).await;
    assert_eq!(words["texts"]["Deals"], "Jobs");
    assert_eq!(
        read("acme", "fr", Some(&asha)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        read("beta", "hi", Some(&asha)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(read("acme", "hi", None).await.0, StatusCode::UNAUTHORIZED);
    let other = sso("eve@else.com", false);
    assert_eq!(
        read("acme", "hi", Some(&other)).await.0,
        StatusCode::FORBIDDEN
    );

    // Their own choice wins over the default, here and in the other portals.
    let (s, made) = choose(json!("ar")).await;
    assert_eq!((s, &made["locale"]), (StatusCode::OK, &json!("ar")));
    let (acme, _) = session().await;
    assert_eq!(
        (&acme["locale"], &acme["chosen"]),
        (&json!("ar"), &json!("ar"))
    );
    assert_eq!(acme["version"], "0.1");
    let records = &h.records;
    assert_eq!(
        records.language("acme", "Asha@acme.com").await.unwrap(),
        "ar"
    );
    assert_eq!(
        records.language("beta", "asha@acme.com").await.unwrap(),
        "en"
    );
    assert_eq!(choose(json!("fr")).await.0, StatusCode::BAD_REQUEST);
    let sent = told(&h, "crm.person-languages.updated").await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].org_id, "");
    assert_eq!(sent[0].data["language"], "ar");
    let (_, back) = choose(Value::Null).await;
    assert_eq!(
        (&back["locale"], &back["chosen"]),
        (&json!("hi"), &Value::Null)
    );

    // Another portal's news: the latest choice counts, whatever the order.
    let news = |language: &str, at: &str| json!({ "email": "asha@acme.com", "language": language, "at": at });
    let hr = |v: Value| from("hr", "hr.person-languages.updated", "", v);
    h.send(hr(news("en", "2999-01-02T00:00:00Z"))).await;
    h.send(hr(news("ar", "2999-01-01T00:00:00Z"))).await;
    h.send(hr(json!({ "email": "asha@acme.com" }))).await;
    assert_eq!(session().await.0["locale"], "en");
    let people = json!({ "people": [news("ar", "2999-01-03T00:00:00Z")] });
    h.send(from(
        "localization",
        "localization.people.snapshot",
        "",
        people,
    ))
    .await;
    assert_eq!(session().await.0["locale"], "ar");
    h.drop().await;
}

#[tokio::test]
async fn dates_read_as_the_organization_set_them() {
    let h = harness(crate::testdata::SAMPLE).await;
    let asha = sso("asha@acme.com", false);
    let set = |values: Value| {
        from(
            "admin",
            "admin.app-settings.updated",
            "acme",
            json!({ "values": values }),
        )
    };
    h.send(set(json!({ "currency": "AED" }))).await;
    h.send(set(
        json!({ "dateFormat": "dd/MM/yyyy", "timeFormat": "HH:mm" }),
    ))
    .await;
    let (_, s) = h.call(Method::GET, "/api/session", None, Some(&asha)).await;
    let i18n = &s["orgs"][0]["i18n"];
    assert_eq!(
        (&i18n["dateFormat"], &i18n["timeFormat"], &i18n["locale"]),
        (&json!("dd/MM/yyyy"), &json!("HH:mm"), &json!("en"))
    );
    assert_eq!(i18n["languages"].as_array().unwrap().len(), 1);
    h.drop().await;
}

/// Who chose a format in their profile reads it everywhere, also where the organization chose nothing.
#[tokio::test]
async fn the_formats_of_a_person_beat_those_of_the_organization() {
    let h = harness(crate::testdata::SAMPLE).await;
    let now = jsonwebtoken::get_current_timestamp();
    let asha = crate::testing::token(json!({
        "sub": "u1", "email": "asha@acme.com", "name": "Asha", "dfm": "yyyy-MM-dd",
        "iss": crate::auth::ISSUER, "aud": crate::auth::AUDIENCE, "iat": now, "exp": now + 600
    }));
    let read = async || {
        let (_, s) = h.call(Method::GET, "/api/session", None, Some(&asha)).await;
        let i18n = &s["orgs"][0]["i18n"];
        (i18n["dateFormat"].clone(), i18n["timeFormat"].clone())
    };
    assert_eq!(read().await, (json!("yyyy-MM-dd"), Value::Null));
    let formats = json!({ "dateFormat": "dd/MM/yyyy", "timeFormat": "HH:mm" });
    h.send(from(
        "admin",
        "admin.app-settings.updated",
        "acme",
        json!({ "values": formats }),
    ))
    .await;
    assert_eq!(read().await, (json!("yyyy-MM-dd"), json!("HH:mm")));
    h.drop().await;
}

#[tokio::test]
async fn admin_answers_a_portal_that_starts_with_the_formats() {
    let def = crate::testdata::SAMPLE
        .replace("\"crm\"", "\"admin\"")
        .replace("\"deals\"", "\"app-settings\"");
    let h = harness(&def).await;
    let row = doc! { "_id": "s1", "orgId": "acme", "version": 4_i64, "deletedAt": null, "updatedAt": mongodb::bson::DateTime::now(),
    "values": { "key": "default", "dateFormat": "yyyy-MM-dd", "timeFormat": "HH:mm", "timeZone": "Pacific/Kiritimati" } };
    h.records
        .coll("app-settings")
        .insert_one(row)
        .await
        .unwrap();
    for _ in 0..2 {
        h.send(from("crm", "platform.snapshot.requested", "", json!({})))
            .await;
    }
    let sent = told(&h, "admin.screen-formats.snapshot").await;
    assert_eq!(sent.len(), 1, "one event per version of the settings");
    assert_eq!(sent[0].org_id, "acme");
    assert_eq!(sent[0].data["values"]["dateFormat"], "yyyy-MM-dd");
    assert_eq!(sent[0].data["values"]["timeZone"], "Pacific/Kiritimati");
    h.drop().await;
}

#[tokio::test]
async fn the_day_follows_the_time_zone_of_the_organization() {
    let h = harness(crate::testdata::SAMPLE).await;
    let set = |kind: &str, at: &str, values: Value| {
        let mut ev = from("admin", kind, "acme", json!({ "values": values }));
        ev.occurred_at = at.to_owned();
        ev
    };
    let (changed, snapshot) = (
        "admin.app-settings.updated",
        "admin.screen-formats.snapshot",
    );
    let utc = h.records.today("acme").await;
    assert_eq!(utc.len(), 10);
    // What an earlier version of this portal kept of the same settings: the formats without the zone.
    let at = "2026-12-18T10:00:00Z";
    let formats = json!({ "dateFormat": "dd/MM/yyyy", "timeFormat": "HH:mm" });
    h.send(set(changed, at, formats.clone())).await;
    // 26 hours apart: never the same day.
    let zone = |zone: &str| {
        let mut v = formats.clone();
        v["timeZone"] = json!(zone);
        v
    };
    h.send(set(snapshot, at, zone("Pacific/Kiritimati"))).await;
    let early = h.records.today("acme").await;
    h.send(set(changed, "2026-12-18T11:00:00Z", zone("Etc/GMT+12")))
        .await;
    let late = h.records.today("acme").await;
    assert!(late < early, "{late} {early}");
    // Older news changes nothing, and another organization has a day of its own.
    h.send(set(snapshot, at, zone("Pacific/Kiritimati"))).await;
    assert_eq!(h.records.today("acme").await, late);
    assert_eq!(h.records.today("beta").await, h.records.today("none").await);
    h.send(set(changed, "2026-12-18T12:00:00Z", zone("Nowhere/Land")))
        .await;
    assert_eq!(
        h.records.today("acme").await,
        h.records.today("beta").await,
        "an unknown zone is UTC"
    );
    h.drop().await;
}

#[tokio::test]
async fn tells_which_texts_the_portal_shows() {
    let h = harness(crate::testdata::SAMPLE).await;
    let dir = std::env::temp_dir().join(format!("i18n-{}", crate::instance()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("texts.json"),
        r#"{ "screen": ["Won by us"], "message": [] }"#,
    )
    .unwrap();
    let key = "crm.screen-texts.snapshot";
    crate::i18n::announce(&h.records, &dir).await.unwrap();
    crate::i18n::announce(&h.records, &dir).await.unwrap();
    let sent = told(&h, key).await;
    assert_eq!(sent.len(), 1, "a restart tells nothing new");
    assert_eq!(sent[0].data["portal"], "crm");
    let all = sent[0].data["texts"].as_array().unwrap();
    let won = all.iter().find(|t| t["text"] == "Won").unwrap();
    assert!(
        won["uses"]
            .as_array()
            .unwrap()
            .contains(&json!({ "place": "deals.stage", "kind": "option" }))
    );
    assert!(all.iter().any(|t| t["text"] == "Won by us"));
    // Localization lost them, or is new here.
    h.send(from(
        "localization",
        "localization.text-requests.created",
        "",
        json!({}),
    ))
    .await;
    assert_eq!(told(&h, key).await.len(), 2);
    std::fs::remove_dir_all(dir).unwrap();
    let keys = bindings(&h.records);
    for k in [
        "localization.texts-crm.snapshot",
        "localization.languages.snapshot",
        "*.person-languages.updated",
    ] {
        assert!(keys.contains(&k.to_owned()), "{k}");
    }
    h.drop().await;
}
