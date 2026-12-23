//! Figures other portals read from providers through a connection (Analytics asks for them): a GA4 report of a
//! property (`analytics.ga-report`, the Data API with the connection's service account), the reviews of an app in the
//! App Store (`applestats.reviews`) and Google Play (`playstats.reviews`), and what SonarQube measured of a project
//! (`sonarqube.quality`). Only the figures go back, never a key.

use crate::http::{Ctx, json_or_error};
use crate::oauth::value_str;
use crate::store::Conn;
use crate::stores::{app_store_token, google_token, service_account, unix_now};
use serde_json::{Value, json};

const GA_SCOPE: &str = "https://www.googleapis.com/auth/analytics.readonly";
const PLAY_SCOPE: &str = "https://www.googleapis.com/auth/androidpublisher";
const METRICS: [&str; 6] = [
    "activeUsers",
    "newUsers",
    "sessions",
    "screenPageViews",
    "engagementRate",
    "averageSessionDuration",
];

fn text(args: &Value, key: &str) -> String {
    value_str(&args[key]).trim().to_owned()
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit())
}

fn day(s: &str) -> bool {
    s.len() == 10
        && s.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}

async fn send(req: crate::http::Req, who: &str) -> Result<Value, String> {
    json_or_error(req.send().await.map_err(|e| e.to_string())?)
        .await
        .map_err(|e| format!("{who}: {e}"))
}

/// The rows of a GA4 report as `{ dimension: value, metric: number }`.
pub fn ga_rows(report: &Value) -> Vec<Value> {
    let names = |k: &str| -> Vec<String> {
        report[k]
            .as_array()
            .map(|a| a.iter().map(|h| value_str(&h["name"])).collect())
            .unwrap_or_default()
    };
    let (dims, mets) = (names("dimensionHeaders"), names("metricHeaders"));
    report["rows"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .map(|r| {
                    let mut o = serde_json::Map::new();
                    for (i, d) in dims.iter().enumerate() {
                        o.insert(
                            d.clone(),
                            json!(value_str(&r["dimensionValues"][i]["value"])),
                        );
                    }
                    for (i, m) in mets.iter().enumerate() {
                        let n: f64 = value_str(&r["metricValues"][i]["value"])
                            .parse()
                            .unwrap_or(0.0);
                        o.insert(m.clone(), json!(n));
                    }
                    Value::Object(o)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `20261201` as `2026-12-01`.
fn ga_day(d: &str) -> String {
    if d.len() == 8 {
        format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..])
    } else {
        d.to_owned()
    }
}

/// The answer Analytics reads, from the five reports of one batch.
pub fn ga_answer(batch: &Value) -> Value {
    let reports = batch["reports"].as_array().cloned().unwrap_or_default();
    let report = |i: usize| ga_rows(reports.get(i).unwrap_or(&Value::Null));
    let totals = report(0);
    // The first report has the dateRange dimension: date_range_0 is the period, date_range_1 the compared one.
    let range = |name: &str| {
        let row = totals
            .iter()
            .find(|r| r["dateRange"] == name)
            .cloned()
            .unwrap_or(json!({}));
        json!({
            "activeUsers": row["activeUsers"], "newUsers": row["newUsers"], "sessions": row["sessions"],
            "views": row["screenPageViews"], "engagementRate": row["engagementRate"],
            "averageSessionDuration": row["averageSessionDuration"],
        })
    };
    let pick = |rows: Vec<Value>, from: &str, to: &str, metrics: &[(&str, &str)]| -> Vec<Value> {
        rows.iter()
            .map(|r| {
                let mut o = serde_json::Map::new();
                o.insert(to.into(), json!(value_str(&r[from])));
                for (m, as_) in metrics {
                    o.insert((*as_).into(), r[*m].clone());
                }
                Value::Object(o)
            })
            .collect()
    };
    let days: Vec<Value> = report(1)
        .iter()
        .map(|r| json!({ "day": ga_day(&value_str(&r["date"])), "activeUsers": r["activeUsers"], "sessions": r["sessions"], "views": r["screenPageViews"] }))
        .collect();
    json!({
        "totals": range("date_range_0"),
        "previous": range("date_range_1"),
        "days": days,
        "pages": pick(report(2), "pagePath", "path", &[("screenPageViews", "views"), ("activeUsers", "users")]),
        "sources": pick(report(3), "sessionSourceMedium", "source", &[("sessions", "sessions")]),
        "countries": pick(report(4), "country", "country", &[("activeUsers", "users")]),
        "devices": pick(report(5), "deviceCategory", "device", &[("activeUsers", "users")]),
    })
}

fn ga_request(args: &Value) -> Result<(String, Value), String> {
    let property = text(args, "property");
    if !digits(&property) {
        return Err("Write the GA4 property id, a number.".into());
    }
    let (from, to, pfrom, pto) = (
        text(args, "from"),
        text(args, "to"),
        text(args, "previousFrom"),
        text(args, "previousTo"),
    );
    if ![&from, &to, &pfrom, &pto].iter().all(|d| day(d)) {
        return Err("Send the days as YYYY-MM-DD.".into());
    }
    let now = json!([{ "startDate": from, "endDate": to }]);
    let metric = |names: &[&str]| -> Value { names.iter().map(|n| json!({ "name": n })).collect() };
    let by = |dim: &str, metrics: &[&str], order: &str, limit: u32| {
        json!({ "dateRanges": now, "dimensions": [{ "name": dim }], "metrics": metric(metrics),
            "orderBys": [{ "metric": { "metricName": order }, "desc": true }], "limit": limit })
    };
    let body = json!({ "requests": [
        { "dateRanges": [{ "startDate": from, "endDate": to }, { "startDate": pfrom, "endDate": pto }],
          "dimensions": [{ "name": "dateRange" }], "metrics": metric(&METRICS) },
        { "dateRanges": now, "dimensions": [{ "name": "date" }], "metrics": metric(&["activeUsers", "sessions", "screenPageViews"]), "limit": 400 },
        by("pagePath", &["screenPageViews", "activeUsers"], "screenPageViews", 50),
        by("sessionSourceMedium", &["sessions"], "sessions", 10),
        by("country", &["activeUsers"], "activeUsers", 10),
    ] });
    Ok((property, body))
}

/// GA4 takes at most five requests a batch: devices go in a second one.
async fn ga_report(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let (property, body) = ga_request(args)?;
    let account = service_account(conn).map_err(|e| {
        format!("{e} Reading reports needs a service account with Viewer access to the property.")
    })?;
    let token = google_token(ctx, &account, GA_SCOPE).await?;
    let base = format!("https://analyticsdata.googleapis.com/v1beta/properties/{property}");
    let first = send(
        ctx.http
            .post(ctx.url(&format!("{base}:batchRunReports")))
            .bearer_auth(&token)
            .json(&body),
        "Google Analytics",
    )
    .await?;
    let devices = json!({ "dateRanges": body["requests"][1]["dateRanges"], "dimensions": [{ "name": "deviceCategory" }],
        "metrics": [{ "name": "activeUsers" }] });
    let second = send(
        ctx.http
            .post(ctx.url(&format!("{base}:runReport")))
            .bearer_auth(&token)
            .json(&devices),
        "Google Analytics",
    )
    .await?;
    let mut reports = first["reports"].as_array().cloned().unwrap_or_default();
    reports.push(second);
    Ok(ga_answer(&json!({ "reports": reports })))
}

/// App Store reviews: `{ reviews: [{ rating, title, text, author, at, territory, reply }] }`.
pub fn apple_answer(v: &Value) -> Value {
    let replies: Vec<&Value> = v["included"]
        .as_array()
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let reviews: Vec<Value> = v["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|r| {
                    let at = &r["attributes"];
                    let reply_id = value_str(&r["relationships"]["response"]["data"]["id"]);
                    let reply = replies
                        .iter()
                        .find(|x| !reply_id.is_empty() && value_str(&x["id"]) == reply_id)
                        .map_or_else(String::new, |x| value_str(&x["attributes"]["responseBody"]));
                    json!({ "rating": at["rating"], "title": at["title"], "text": at["body"], "author": at["reviewerNickname"],
                        "at": at["createdDate"], "territory": at["territory"], "reply": reply })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({ "reviews": reviews })
}

async fn apple_reviews(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let app = text(args, "appId");
    if !digits(&app) {
        return Err("Write the Apple ID of the app, a number.".into());
    }
    let token = app_store_token(conn, unix_now())?;
    let url = format!(
        "https://api.appstoreconnect.apple.com/v1/apps/{app}/customerReviews?sort=-createdDate&limit=200&include=response"
    );
    let v = send(
        ctx.http.get(ctx.url(&url)).bearer_auth(token),
        "App Store Connect",
    )
    .await?;
    Ok(apple_answer(&v))
}

/// Google Play reviews (Google keeps the last week's): the newest comment of the user and the developer's reply.
pub fn play_answer(v: &Value) -> Value {
    let reviews: Vec<Value> = v["reviews"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|r| {
                    let comments = r["comments"].as_array().cloned().unwrap_or_default();
                    let user = comments.iter().find(|c| c["userComment"].is_object()).map(|c| c["userComment"].clone()).unwrap_or(json!({}));
                    let reply = comments
                        .iter()
                        .find(|c| c["developerComment"].is_object())
                        .map_or_else(String::new, |c| value_str(&c["developerComment"]["text"]));
                    let secs = value_str(&user["lastModified"]["seconds"]).parse::<i64>().unwrap_or(0);
                    let at = mongodb::bson::DateTime::from_millis(secs * 1000).try_to_rfc3339_string().unwrap_or_default();
                    json!({ "rating": user["starRating"], "title": "", "text": value_str(&user["text"]).trim(), "author": r["authorName"],
                        "at": at, "version": user["appVersionName"], "territory": user["reviewerLanguage"], "reply": reply })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({ "reviews": reviews })
}

pub fn package_ok(p: &str) -> bool {
    let parts: Vec<&str> = p.split('.').collect();
    parts.len() >= 2
        && parts.iter().all(|x| {
            x.starts_with(|c: char| c.is_ascii_alphabetic())
                && x.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

async fn play_reviews(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let package = text(args, "package");
    if !package_ok(&package) {
        return Err("Write the package name like com.example.app.".into());
    }
    let account = service_account(conn)?;
    let token = google_token(ctx, &account, PLAY_SCOPE).await?;
    let url = format!(
        "https://androidpublisher.googleapis.com/androidpublisher/v3/applications/{package}/reviews?maxResults=100"
    );
    let v = send(
        ctx.http.get(ctx.url(&url)).bearer_auth(token),
        "Google Play",
    )
    .await?;
    Ok(play_answer(&v))
}

/// What SonarQube measured: the gate with its conditions, the measures and the worst open issues.
pub fn sonar_answer(gate: &Value, measures: &Value, issues: &Value) -> Value {
    let status = &gate["projectStatus"];
    let conditions: Vec<Value> = status["conditions"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| json!({ "metric": c["metricKey"], "status": c["status"], "actual": c["actualValue"], "threshold": c["errorThreshold"] }))
                .collect()
        })
        .unwrap_or_default();
    let mut m = serde_json::Map::new();
    for x in measures["component"]["measures"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        if let Ok(n) = value_str(&x["value"]).parse::<f64>() {
            m.insert(value_str(&x["metric"]), json!(n));
        }
    }
    let issues: Vec<Value> = issues["issues"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|i| json!({ "type": i["type"], "severity": i["severity"], "message": i["message"], "rule": i["rule"],
                    "component": value_str(&i["component"]).split_once(':').map_or_else(|| value_str(&i["component"]), |(_, f)| f.to_owned()),
                    "line": i["line"] }))
                .collect()
        })
        .unwrap_or_default();
    json!({ "gate": status["status"], "conditions": conditions, "measures": m, "issues": issues,
        "analysedAt": measures["component"]["analysisDate"] })
}

async fn sonar_quality(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let project = text(args, "project");
    if project.is_empty() || project.contains(char::is_whitespace) {
        return Err("Write the project key as SonarQube shows it.".into());
    }
    let enc = |s: &str| -> String { url::form_urlencoded::byte_serialize(s.as_bytes()).collect() };
    let branch = text(args, "branch");
    let tail = if branch.is_empty() {
        String::new()
    } else {
        format!("&branch={}", enc(&branch))
    };
    let base = conn.cfg("base_url");
    let base = base.trim_end_matches('/');
    let read = |path: String| {
        send(
            ctx.http
                .get(ctx.url(&format!("{base}{path}")))
                .bearer_auth(conn.secret("token")),
            "SonarQube",
        )
    };
    let p = enc(&project);
    let gate = read(format!(
        "/api/qualitygates/project_status?projectKey={p}{tail}"
    ))
    .await?;
    let keys = "bugs,vulnerabilities,security_hotspots,code_smells,coverage,duplicated_lines_density,sqale_index,ncloc";
    let measures = read(format!(
        "/api/measures/component?component={p}&metricKeys={keys}{tail}"
    ))
    .await?;
    let issues = read(format!(
        "/api/issues/search?componentKeys={p}&resolved=false&ps=100&s=SEVERITY&asc=false{tail}"
    ))
    .await?;
    Ok(sonar_answer(&gate, &measures, &issues))
}

/// One piece of work of this file, by its kind.
pub async fn work(ctx: &Ctx, conn: &Conn, kind: &str, args: &Value) -> Result<Value, String> {
    match kind {
        "analytics.ga-report" if conn.provider.id == "google-analytics" => {
            ga_report(ctx, conn, args).await
        }
        "analytics.ga-report" => {
            Err("Reports are read from a Google Analytics 4 connection.".into())
        }
        "applestats.reviews" => apple_reviews(ctx, conn, args).await,
        "playstats.reviews" => play_reviews(ctx, conn, args).await,
        "sonarqube.quality" if conn.provider.id == "sonarqube" => {
            sonar_quality(ctx, conn, args).await
        }
        _ => Err("Code quality is read from a SonarQube connection.".into()),
    }
}

/// The kinds this file does.
pub fn is_read(kind: &str) -> bool {
    matches!(
        kind,
        "analytics.ga-report" | "applestats.reviews" | "playstats.reviews" | "sonarqube.quality"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_tests::{conn, mock, ok};

    const KEY: &str = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7\n-----END PRIVATE KEY-----\n";

    #[test]
    fn a_ga_batch_becomes_the_answer() {
        let report = |dims: &[&str], mets: &[&str], rows: Value| {
            json!({ "dimensionHeaders": dims.iter().map(|d| json!({ "name": d })).collect::<Vec<_>>(),
                "metricHeaders": mets.iter().map(|m| json!({ "name": m })).collect::<Vec<_>>(), "rows": rows })
        };
        let row = |dims: &[&str], mets: &[&str]| {
            json!({ "dimensionValues": dims.iter().map(|d| json!({ "value": d })).collect::<Vec<_>>(),
                "metricValues": mets.iter().map(|m| json!({ "value": m })).collect::<Vec<_>>() })
        };
        let batch = json!({ "reports": [
            report(&["dateRange"], &METRICS, json!([row(&["date_range_0"], &["120", "80", "300", "900", "0.61", "75.5"]), row(&["date_range_1"], &["100", "70", "250", "800", "0.5", "60"])])),
            report(&["date"], &["activeUsers", "sessions", "screenPageViews"], json!([row(&["20261201"], &["10", "20", "40"])])),
            report(&["pagePath"], &["screenPageViews", "activeUsers"], json!([row(&["/"], &["500", "90"])])),
            report(&["sessionSourceMedium"], &["sessions"], json!([row(&["google / organic"], &["200"])])),
            report(&["country"], &["activeUsers"], json!([row(&["India"], &["x"])])),
            report(&["deviceCategory"], &["activeUsers"], json!([row(&["mobile"], &["70"])])),
        ] });
        let a = ga_answer(&batch);
        assert_eq!(a["totals"]["activeUsers"], 120.0);
        assert_eq!(a["previous"]["views"], 800.0);
        assert_eq!(
            a["days"][0],
            json!({ "day": "2026-12-01", "activeUsers": 10.0, "sessions": 20.0, "views": 40.0 })
        );
        assert_eq!(
            a["pages"][0],
            json!({ "path": "/", "views": 500.0, "users": 90.0 })
        );
        assert_eq!(
            a["countries"][0]["users"], 0.0,
            "a number GA did not give is 0"
        );
        assert_eq!(a["devices"][0]["device"], "mobile");
        assert_eq!(ga_answer(&json!({}))["totals"]["sessions"], Value::Null);
        assert_eq!(ga_day("2026"), "2026");
    }

    #[test]
    fn asks_are_checked_before_a_provider_is_called() {
        let ok_days = json!({ "property": "123", "from": "2026-12-01", "to": "2026-12-14", "previousFrom": "2026-11-17", "previousTo": "2026-11-30" });
        let (p, body) = ga_request(&ok_days).unwrap();
        assert_eq!(
            (p.as_str(), body["requests"].as_array().unwrap().len()),
            ("123", 5)
        );
        assert!(
            ga_request(&json!({ "property": "G-1" }))
                .unwrap_err()
                .contains("property")
        );
        assert!(
            ga_request(&json!({ "property": "1", "from": "1 Dec" }))
                .unwrap_err()
                .contains("YYYY-MM-DD")
        );
        assert!(package_ok("com.example.app") && !package_ok("example") && !package_ok("com.1x"));
        assert!(is_read("sonarqube.quality") && !is_read("analytics.track"));
    }

    #[test]
    fn reviews_of_both_stores_read_alike() {
        let apple = json!({ "data": [
            { "id": "r1", "attributes": { "rating": 5, "title": "Great", "body": "Love it", "reviewerNickname": "A", "createdDate": "2026-12-02T10:00:00Z", "territory": "IND" },
              "relationships": { "response": { "data": { "id": "p1" } } } },
            { "id": "r2", "attributes": { "rating": 2 }, "relationships": {} } ],
            "included": [{ "id": "p1", "attributes": { "responseBody": "Thanks" } }] });
        let a = apple_answer(&apple);
        assert_eq!(
            (
                a["reviews"][0]["reply"].as_str(),
                a["reviews"][1]["reply"].as_str()
            ),
            (Some("Thanks"), Some(""))
        );
        assert_eq!(a["reviews"][0]["text"], "Love it");
        let play = json!({ "reviews": [{ "authorName": "B", "comments": [
            { "userComment": { "text": " Crashes ", "starRating": 1, "lastModified": { "seconds": "1796210400" }, "appVersionName": "2.1", "reviewerLanguage": "en" } },
            { "developerComment": { "text": "Fixed in 2.2" } } ] }, { "authorName": "C" }] });
        let p = play_answer(&play);
        assert_eq!(p["reviews"][0]["text"], "Crashes");
        assert_eq!(p["reviews"][0]["reply"], "Fixed in 2.2");
        assert_eq!(p["reviews"][0]["at"], "2026-12-02T11:20:00Z");
        assert_eq!(p["reviews"][1]["reply"], "");
        assert_eq!(apple_answer(&json!({}))["reviews"], json!([]));
        assert_eq!(play_answer(&json!({}))["reviews"], json!([]));
    }

    #[tokio::test]
    async fn sonarqube_is_read_with_the_token() {
        let (ctx, seen) = mock(vec![
            ("/api/qualitygates/project_status", ok(json!({ "projectStatus": { "status": "ERROR", "conditions": [{ "metricKey": "coverage", "status": "ERROR", "actualValue": "70", "errorThreshold": "80" }] } }))),
            ("/api/measures/component", ok(json!({ "component": { "analysisDate": "2026-12-02T10:00:00+0000", "measures": [{ "metric": "bugs", "value": "3" }, { "metric": "x", "value": "n/a" }] } }))),
            ("/api/issues/search", ok(json!({ "issues": [{ "type": "BUG", "severity": "MAJOR", "message": "Null", "component": "acme:src/a.ts", "line": 4 }, { "component": "plain" }] }))),
        ])
        .await;
        let c = conn(
            "sonarqube",
            json!({ "base_url": "https://sonar.example/" }),
            json!({ "token": "squ" }),
        );
        let args = json!({ "project": "acme", "branch": "main" });
        let a = work(&ctx, &c, "sonarqube.quality", &args).await.unwrap();
        assert_eq!(
            (a["gate"].as_str(), a["measures"]["bugs"].as_f64()),
            (Some("ERROR"), Some(3.0))
        );
        assert_eq!(a["conditions"][0]["threshold"], "80");
        assert_eq!(
            (
                a["issues"][0]["component"].as_str(),
                a["issues"][1]["component"].as_str()
            ),
            (Some("src/a.ts"), Some("plain"))
        );
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen[0].auth, "Bearer squ");
            assert_eq!(seen[0].query, "projectKey=acme&branch=main");
        }
        assert!(
            work(&ctx, &c, "sonarqube.quality", &json!({ "project": "a b" }))
                .await
                .unwrap_err()
                .contains("project key")
        );
        let ga = conn("google-analytics", json!({}), json!({}));
        assert!(
            work(&ctx, &ga, "sonarqube.quality", &args)
                .await
                .unwrap_err()
                .contains("SonarQube")
        );
        assert!(
            work(&ctx, &c, "analytics.ga-report", &args)
                .await
                .unwrap_err()
                .contains("Google Analytics 4")
        );
        let days = json!({ "property": "123", "from": "2026-12-01", "to": "2026-12-14", "previousFrom": "2026-11-17", "previousTo": "2026-11-30" });
        let said = work(&ctx, &ga, "analytics.ga-report", &days)
            .await
            .unwrap_err();
        assert!(said.contains("Viewer access"), "{said}");
        let bad = conn(
            "google-analytics",
            json!({}),
            json!({ "service_account_json": json!({ "type": "service_account", "client_email": "a@b", "private_key": KEY }).to_string() }),
        );
        assert!(
            work(&ctx, &bad, "analytics.ga-report", &days)
                .await
                .unwrap_err()
                .contains("damaged")
        );
        let play = conn("google-play", json!({}), json!({}));
        assert!(
            work(&ctx, &play, "playstats.reviews", &json!({ "package": "x" }))
                .await
                .unwrap_err()
                .contains("package")
        );
        assert!(
            work(
                &ctx,
                &play,
                "playstats.reviews",
                &json!({ "package": "com.a.b" })
            )
            .await
            .is_err()
        );
        let apple = conn("app-store-connect", json!({}), json!({}));
        assert!(
            work(&ctx, &apple, "applestats.reviews", &json!({ "appId": "x" }))
                .await
                .unwrap_err()
                .contains("Apple ID")
        );
        assert!(
            work(
                &ctx,
                &apple,
                "applestats.reviews",
                &json!({ "appId": "123456" })
            )
            .await
            .is_err()
        );
    }
}
