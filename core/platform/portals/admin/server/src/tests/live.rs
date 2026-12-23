//! The live board: who is here now, counted once, and nothing about who it is.

use super::*;
use mongodb::bson::DateTime;

fn here(portal: &str, org: &str, people: &[&str], minutes_ago: i64) -> Envelope {
    let kind = format!("{portal}.presence.snapshot");
    let mut ev = Envelope::new(&kind, portal, org, "", 0, json!({ "people": people }));
    let at = DateTime::from_millis(DateTime::now().timestamp_millis() - minutes_ago * 60_000);
    ev.occurred_at = at.try_to_rfc3339_string().unwrap();
    ev
}

#[tokio::test]
async fn counts_who_is_here_now() {
    let w = world().await;
    let (own, adm, mem) = ("owner@acme.com", "admin@acme.com", "member@acme.com");
    w.h.send(here("crm", ORG, &[own, adm, "root@dashapp.cloud"], 0))
        .await;
    // At this moment too: a minute ago may be another half hour, and so another hour.
    w.h.send(here("crm", ORG, &[own], 0)).await;
    w.h.send(here("hr", ORG, &[own], 0)).await;
    // An hour and a half ago is another hour, and nobody who is here now.
    w.h.send(here("hr", ORG, &[mem], 90)).await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    w.h.send(here("crm", "globex", &[own], 0)).await;

    let open = async |who: &str| {
        let path = format!("/api/o/{ORG}/boards/live?tz=Asia/Kathmandu");
        w.h.call(Method::GET, &path, None, Some(who)).await
    };
    assert_eq!(open(&w.member).await.0, StatusCode::FORBIDDEN);
    let (s, v) = open(&w.owner).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let kpi = |id: &str| {
        let all = v["kpis"].as_array().unwrap();
        all.iter().find(|k| k["id"] == id).unwrap()["value"].clone()
    };
    assert_eq!(kpi("now"), 2, "in two portals is one person");
    let members = kpi("members");
    let charts = &v["charts"];
    assert_eq!(charts[1]["labels"], json!(["CRM", "HR"]));
    assert_eq!(charts[1]["series"][0]["data"], json!([2, 1]));
    let hours = charts[0]["series"][0]["data"].as_array().unwrap();
    assert_eq!(
        (hours.len(), charts[0]["labels"].as_array().unwrap().len()),
        (24, 24)
    );
    let there: i64 = hours.iter().map(|n| n.as_i64().unwrap()).sum();
    assert_eq!(there, 3, "{v}");
    assert_eq!(charts[2]["labels"].as_array().unwrap().len(), 14);
    assert!(members.as_i64().unwrap() >= 3);
    assert!(!v.to_string().contains("@acme.com"));
}

#[tokio::test]
async fn looks_at_one_city_and_at_an_earlier_day() {
    let w = world().await;
    let (own, adm, mem) = ("owner@acme.com", "admin@acme.com", "member@acme.com");
    for (who, email, city) in [
        (&w.owner, own, "Pune"),
        (&w.admin, adm, " pune"),
        (&w.owner, mem, "Delhi"),
    ] {
        let body = json!({ "values": { "name": "Someone", "city": city }, "reason": "First day" });
        let path = format!("/members/{email}/profile");
        let (s, v) = w.call(who, Method::PUT, &path, Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    let day = |back: i64| {
        let at = DateTime::now().timestamp_millis() - back * 86_400_000;
        DateTime::from_millis(at).try_to_rfc3339_string().unwrap()[..10].to_owned()
    };
    let seen =
        |org: &str, email: &str, back: i64| json!({ "org": org, "email": email, "day": day(back) });
    for (org, email, back) in [
        (ORG, own, 1),
        (ORG, mem, 1),
        (ORG, own, 5),
        (ORG, adm, 5),
        (ORG, mem, 9),
        ("globex", own, 5),
    ] {
        crate::activity::seen(&w.h.records, &seen(org, email, back))
            .await
            .unwrap();
    }
    w.h.send(here("crm", ORG, &[own, adm, mem], 0)).await;
    w.h.send(here("hr", ORG, &[own], 24 * 60)).await;

    let look = async |who: &str, query: &str| {
        w.call(who, Method::GET, &format!("/live-figures?{query}"), None)
            .await
    };
    let kpi = |v: &Value, id: &str| {
        let all = v["kpis"].as_array().unwrap();
        let found = all.iter().find(|k| k["id"] == id);
        found.map(|k| k["value"].as_i64().unwrap())
    };
    let ids = |v: &Value| -> Vec<String> {
        let all = v["charts"].as_array().unwrap().iter();
        all.map(|c| c["id"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(look(&w.member, "city=Pune").await.0, StatusCode::FORBIDDEN);

    // One city, now: the letters and the spaces around it do not matter.
    let (s, v) = look(&w.owner, "city=PUNE&tz=UTC").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((kpi(&v, "now"), kpi(&v, "members")), (Some(2), Some(2)));
    assert_eq!(look(&w.owner, "").await.1["kpis"][0]["value"], 3);
    let (_, v) = look(&w.owner, "city=Nowhere").await;
    assert_eq!((kpi(&v, "now"), kpi(&v, "week")), (Some(0), Some(0)));

    // Yesterday still has its hours and portals.
    let (_, v) = look(&w.owner, &format!("date={}", day(1))).await;
    assert_eq!(
        (kpi(&v, "day"), kpi(&v, "busiest")),
        (Some(2), Some(1)),
        "{v}"
    );
    assert_eq!(ids(&v), ["hours", "portals", "days"]);
    assert_eq!(v["charts"][1]["labels"], json!(["HR"]));

    // An older day has its people, and those of the days before it.
    let (_, v) = look(&w.owner, &format!("date={}", day(5))).await;
    assert_eq!((kpi(&v, "day"), kpi(&v, "week")), (Some(2), Some(3)), "{v}");
    assert_eq!(
        (kpi(&v, "busiest"), ids(&v)),
        (None, vec!["days".to_owned()])
    );
    let labels = v["charts"][0]["labels"].as_array().unwrap();
    assert_eq!((labels.len(), &labels[13]), (14, &json!(day(5))));
    let (_, v) = look(&w.owner, &format!("city=Delhi&date={}", day(5))).await;
    assert_eq!((kpi(&v, "day"), kpi(&v, "week")), (Some(0), Some(1)), "{v}");
    assert!(!v.to_string().contains("@acme.com"));

    for bad in [day(-2), day(402), "yesterday".to_owned()] {
        let (s, e) = look(&w.owner, &format!("date={bad}")).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {e}");
        assert!(e["fields"]["date"].is_string());
    }
    assert_eq!(look(&w.owner, "tz=a%24b").await.0, StatusCode::BAD_REQUEST);

    w.opens_mcp().await;
    let args = json!({ "org": ORG, "city": "Pune", "timezone": "UTC" });
    let mut mcp = w.h.mcp().await;
    let told = mcp.call("get_live_figures", args.clone()).await.unwrap();
    assert_eq!(kpi(&told, "now"), Some(2));
    let mut mcp = w.h.mcp_as(ORG, mem, true).await;
    assert!(mcp.call("get_live_figures", args).await.is_err());
    w.h.drop().await;
}
