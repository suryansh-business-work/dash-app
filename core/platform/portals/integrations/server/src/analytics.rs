//! Analytics: Google Analytics 4, Mixpanel, PostHog, Amplitude, Microsoft Clarity and Plausible. Each test uses the
//! call the provider documents for proving a credential, and says plainly when a provider cannot prove it.

use crate::http::{Ctx, json_or_error};
use crate::oauth::value_str;
use crate::store::Conn;
use serde_json::{Value, json};

#[cfg(test)]
pub fn supported(id: &str) -> bool {
    matches!(
        id,
        "google-analytics" | "mixpanel" | "posthog" | "amplitude" | "clarity" | "plausible"
    )
}

async fn call(req: crate::http::Req) -> Result<Value, String> {
    json_or_error(req.send().await.map_err(|e| e.to_string())?).await
}

/// A GA4 web stream id: `G-` and capital letters or digits.
pub fn measurement_id_ok(id: &str) -> bool {
    id.strip_prefix("G-").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    })
}

pub fn mixpanel_host(region: &str) -> &'static str {
    match region {
        "eu" => "https://eu.mixpanel.com",
        "in" => "https://in.mixpanel.com",
        _ => "https://mixpanel.com",
    }
}

pub fn posthog_host(conn: &Conn) -> String {
    match conn.cfg("region").as_str() {
        "eu" => "https://eu.posthog.com".into(),
        "custom" => conn.cfg("base_url").trim_end_matches('/').to_owned(),
        _ => "https://us.posthog.com".into(),
    }
}

/// Sessions in Clarity's "Traffic" metric, summed over its rows.
pub fn clarity_sessions(body: &Value) -> u64 {
    body.as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["metricName"] == "Traffic")
        .flat_map(|m| m["information"].as_array().cloned().unwrap_or_default())
        .map(|row| match &row["totalSessionCount"] {
            Value::String(s) => s.parse().unwrap_or(0),
            v => v.as_u64().unwrap_or(0),
        })
        .sum()
}

pub async fn test(ctx: &Ctx, conn: &mut Conn) -> Result<String, String> {
    let (name, line) = match conn.provider.id.as_str() {
        "google-analytics" => {
            let id = conn.cfg("measurement_id");
            if !measurement_id_ok(&id) {
                return Err(
                    "The measurement ID looks like G-XXXXXXXXXX: copy it from the web stream."
                        .into(),
                );
            }
            let host = if conn.cfg("region") == "eu" {
                "https://region1.google-analytics.com"
            } else {
                "https://www.google-analytics.com"
            };
            // The validation server checks the request and records nothing.
            let res = call(
                ctx.http
                    .post(ctx.url(&format!("{host}/debug/mp/collect")))
                    .query(&[
                        ("measurement_id", id.as_str()),
                        ("api_secret", conn.secret("api_secret").as_str()),
                    ])
                    .json(&json!({
                        "client_id": "dashapp.connection-test",
                        "events": [{ "name": "connection_test", "params": { "engagement_time_msec": 1 } }]
                    })),
            )
            .await
            .map_err(|e| format!("Google Analytics: {e}"))?;
            if let Some(first) = res["validationMessages"].as_array().and_then(|m| m.first()) {
                return Err(format!(
                    "Google Analytics: {}",
                    value_str(&first["description"])
                ));
            }
            (
                id,
                "The measurement ID and the event format are accepted. Google never confirms an API secret: check \
                 Realtime in Google Analytics once events arrive."
                    .to_owned(),
            )
        }
        "mixpanel" => {
            let me = call(
                ctx.http
                    .get(ctx.url(&format!(
                        "{}/api/app/me",
                        mixpanel_host(&conn.cfg("region"))
                    )))
                    .basic_auth(
                        conn.cfg("service_account_username"),
                        Some(conn.secret("service_account_secret")),
                    ),
            )
            .await
            .map_err(|e| format!("Mixpanel: {e}"))?;
            let project = conn.cfg("project_id");
            let projects = &me["results"]["projects"];
            if !project.is_empty() && projects.is_object() && projects.get(&project).is_none() {
                return Err(format!(
                    "Mixpanel: the service account cannot see project {project}. Add it to the project, or check \
                     the data residency."
                ));
            }
            let who = value_str(&me["results"]["user_name"]);
            let name = projects
                .get(&project)
                .map(|p| value_str(&p["name"]))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| conn.cfg("service_account_username"));
            (
                name.clone(),
                if who.is_empty() {
                    format!("The service account works ({name}).")
                } else {
                    format!("Signed in as {who}; working in {name}.")
                },
            )
        }
        "posthog" => {
            let me = call(
                ctx.http
                    .get(ctx.url(&format!("{}/api/users/@me/", posthog_host(conn))))
                    .bearer_auth(conn.secret("personal_api_key")),
            )
            .await
            .map_err(|e| format!("PostHog: {e}"))?;
            let email = value_str(&me["email"]);
            let team = value_str(&me["team"]["name"]);
            (
                if team.is_empty() {
                    email.clone()
                } else {
                    team.clone()
                },
                if team.is_empty() {
                    format!("Signed in as {email}.")
                } else {
                    format!("Signed in as {email}; current project {team}.")
                },
            )
        }
        "amplitude" => {
            let host = if conn.cfg("region") == "eu" {
                "https://api.eu.amplitude.com"
            } else {
                "https://api2.amplitude.com"
            };
            // Amplitude has no read-only check for an ingestion key: one clearly named event proves it.
            call(
                ctx.http
                    .post(ctx.url(&format!("{host}/2/httpapi")))
                    .json(&json!({
                        "api_key": conn.secret("api_key"),
                        "events": [{
                            "user_id": "dashapp-connection-test",
                            "event_type": "dashapp_connection_test",
                            "time": mongodb::bson::DateTime::now().timestamp_millis(),
                            "insert_id": uuid::Uuid::new_v4().to_string(),
                        }],
                        "options": { "min_id_length": 1 }
                    })),
            )
            .await
            .map_err(|e| format!("Amplitude: {e}"))?;
            (
                "Amplitude".to_owned(),
                "The API key works. Amplitude recorded one event named dashapp_connection_test."
                    .to_owned(),
            )
        }
        "clarity" => {
            let res = call(
                ctx.http
                    .get(ctx.url(
                        "https://www.clarity.ms/export-data/api/v1/project-live-insights",
                    ))
                    .query(&[("numOfDays", "1")])
                    .bearer_auth(conn.secret("api_token")),
            )
            .await
            .map_err(|e| {
                if e.starts_with("429") {
                    "Clarity: today's 10 API calls for this project are used up. Try again tomorrow.".to_owned()
                } else {
                    format!("Clarity: {e}")
                }
            })?;
            (
                "Clarity".to_owned(),
                format!(
                    "The token works: {} sessions in the last 24 hours. Clarity allows 10 API calls a day per \
                     project, and each test uses one.",
                    clarity_sessions(&res)
                ),
            )
        }
        "plausible" => {
            let base = conn.cfg("base_url");
            let base = if base.is_empty() {
                "https://plausible.io".to_owned()
            } else {
                base.trim_end_matches('/').to_owned()
            };
            let site = conn.cfg("site_id");
            let res = call(
                ctx.http
                    .post(ctx.url(&format!("{base}/api/v2/query")))
                    .bearer_auth(conn.secret("api_key"))
                    .json(
                        &json!({ "site_id": site, "metrics": ["visitors"], "date_range": "day" }),
                    ),
            )
            .await
            .map_err(|e| format!("Plausible: {e}"))?;
            let visitors = value_str(&res["results"][0]["metrics"][0]);
            (
                site.clone(),
                format!(
                    "Reading {site}: {} visitors today.",
                    if visitors.is_empty() { "0" } else { &visitors }
                ),
            )
        }
        other => return Err(format!("{other} is not an analytics provider.")),
    };
    conn.account.insert("name".into(), json!(name));
    Ok(line)
}

/// The name of an event as every analytics tool takes it.
pub fn event_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_ .-".contains(c))
}

/// Counts one event (`name`, `params`, `clientId`) in the connection's analytics tool.
pub async fn track(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let name = value_str(&args["name"]).trim().to_owned();
    if !event_name_ok(&name) {
        return Err(
            "Name the event with letters, digits, spaces, _ . or -, up to 40 characters.".into(),
        );
    }
    let params = if args["params"].is_object() {
        args["params"].clone()
    } else {
        json!({})
    };
    if params.to_string().len() > 8_000 {
        return Err("Keep the event's values under 8,000 characters.".into());
    }
    let client = Some(value_str(&args["clientId"]).trim().to_owned())
        .filter(|c| !c.is_empty() && c.len() <= 100)
        .unwrap_or_else(|| "dashapp".into());
    let sent = match conn.provider.id.as_str() {
        "google-analytics" => {
            let host = if conn.cfg("region") == "eu" {
                "https://region1.google-analytics.com"
            } else {
                "https://www.google-analytics.com"
            };
            let req = ctx.http.post(ctx.url(&format!("{host}/mp/collect")))
                .query(&[("measurement_id", conn.cfg("measurement_id").as_str()), ("api_secret", conn.secret("api_secret").as_str())])
                .json(&json!({ "client_id": client, "events": [{ "name": name.replace([' ', '.', '-'], "_"), "params": params }] }));
            call(req).await
        }
        "mixpanel" => {
            let token = conn.cfg("project_token");
            if token.is_empty() {
                return Err(
                    "Add the project token to this Mixpanel connection to count events.".into(),
                );
            }
            let host = match conn.cfg("region").as_str() {
                "eu" => "https://api-eu.mixpanel.com",
                "in" => "https://api-in.mixpanel.com",
                _ => "https://api.mixpanel.com",
            };
            let mut props = params.as_object().cloned().unwrap_or_default();
            props.insert("token".into(), json!(token));
            props.insert("distinct_id".into(), json!(client));
            call(
                ctx.http
                    .post(ctx.url(&format!("{host}/track")))
                    .query(&[("verbose", "1")])
                    .json(&json!([{ "event": name, "properties": props }])),
            )
            .await
        }
        "posthog" => {
            let key = conn.cfg("project_api_key");
            if key.is_empty() {
                return Err(
                    "Add the project API key to this PostHog connection to count events.".into(),
                );
            }
            let host = match conn.cfg("region").as_str() {
                "eu" => "https://eu.i.posthog.com".to_owned(),
                "custom" => posthog_host(conn),
                _ => "https://us.i.posthog.com".to_owned(),
            };
            call(ctx.http.post(ctx.url(&format!("{host}/capture/"))).json(&json!({ "api_key": key, "event": name, "distinct_id": client, "properties": params }))).await
        }
        "amplitude" => {
            let host = if conn.cfg("region") == "eu" {
                "https://api.eu.amplitude.com"
            } else {
                "https://api2.amplitude.com"
            };
            let body = json!({ "api_key": conn.secret("api_key"), "events": [{ "user_id": client, "event_type": name, "event_properties": params,
                "time": mongodb::bson::DateTime::now().timestamp_millis(), "insert_id": uuid::Uuid::new_v4().to_string() }], "options": { "min_id_length": 1 } });
            call(
                ctx.http
                    .post(ctx.url(&format!("{host}/2/httpapi")))
                    .json(&body),
            )
            .await
        }
        other => {
            return Err(format!(
                "{other} only reports; it does not take events from here."
            ));
        }
    };
    sent.map(|_| json!({ "sent": true, "name": name }))
        .map_err(|e| format!("{}: {e}", conn.provider.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_ids_hosts_and_sessions() {
        assert!(measurement_id_ok("G-AB12CD34EF"));
        assert!(!measurement_id_ok("UA-1234-1"));
        assert!(!measurement_id_ok("G-"));
        assert!(!measurement_id_ok("G-ab12"));
        assert_eq!(mixpanel_host("eu"), "https://eu.mixpanel.com");
        assert_eq!(mixpanel_host("in"), "https://in.mixpanel.com");
        assert_eq!(mixpanel_host(""), "https://mixpanel.com");
        let body = json!([
            { "metricName": "Traffic", "information": [{ "totalSessionCount": "9554" }, { "totalSessionCount": 6 }] },
            { "metricName": "ScrollDepth", "information": [{ "totalSessionCount": "100" }] }
        ]);
        assert_eq!(clarity_sessions(&body), 9560);
        assert_eq!(clarity_sessions(&Value::Null), 0);
    }
}
