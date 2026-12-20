//! How dashapp's own portals are, for its platform team: each one's `/health`, asked at the address people use.

use futures::StreamExt;
use portal_engine::catalog::catalog;
use portal_engine::config::portal_url;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(6);
const AT_ONCE: usize = 8;

/// What a portal says, or why it says nothing. `ok` also needs its database and its events.
async fn ask(client: &reqwest::Client, id: &str, name: &str, base: &str) -> Value {
    let started = Instant::now();
    let answer = client.get(format!("{base}/health")).send().await;
    let ms = started.elapsed().as_millis() as u64;
    let mut row =
        json!({ "id": id, "name": name, "url": base, "ms": ms, "state": "down", "error": null });
    match answer {
        Err(e) if e.is_timeout() => row["error"] = json!("No answer within 6 seconds."),
        Err(_) => row["error"] = json!("It could not be reached."),
        Ok(answer) => {
            let status = answer.status();
            let said = answer.json::<Value>().await.unwrap_or_default();
            if said["status"].is_string() {
                let healthy =
                    status.is_success() && said["status"] == "ok" && said["database"] == "ok";
                let limps = said["events"] != "ok" || said["cache"]["status"] == "down";
                row["state"] = json!(if !healthy {
                    "down"
                } else if limps {
                    "degraded"
                } else {
                    "ok"
                });
                for key in ["database", "events", "cache", "mode"] {
                    row[key] = said[key].clone();
                }
            } else {
                row["error"] = json!(format!(
                    "It answered {} without its health.",
                    status.as_u16()
                ));
            }
        }
    }
    row
}

/// Every other portal, asked at once.
async fn asked(records: &Records) -> Vec<Value> {
    let client = reqwest::Client::builder()
        .timeout(PATIENCE)
        .no_proxy()
        .build()
        .unwrap_or_default();
    let me = records.def.id.clone();
    let apps = catalog().apps.iter();
    let others: Vec<(String, String)> = apps
        .filter(|a| a.id != me)
        .map(|a| (a.id.clone(), a.name.clone()))
        .collect();
    futures::stream::iter(others)
        .map(|(id, name)| {
            let client = client.clone();
            async move { ask(&client, &id, &name, &portal_url(&id)).await }
        })
        .buffer_unordered(AT_ONCE)
        .collect()
        .await
}

/// Who answers and how fast, as Analytics hears it.
pub async fn answers(records: &Records) -> Vec<Value> {
    let part = |r: &Value| json!({ "name": r["name"], "v": { "ms": r["ms"], "up": i64::from(r["state"] != "down") } });
    asked(records).await.iter().map(part).collect()
}

pub async fn all(state: &AppState) -> Value {
    let mut items = asked(&state.records).await;
    items.sort_by_key(|i| {
        (
            i["state"] == "ok",
            i["name"].as_str().unwrap_or_default().to_owned(),
        )
    });
    json!({ "items": items, "at": crate::clock::format(crate::clock::now_ms()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::tests::{internet, say};

    #[tokio::test]
    async fn a_portal_is_as_well_as_it_says() {
        let (net, world) = internet().await;
        let base = net.base.unwrap();
        say(
            &world,
            "/a/health",
            200,
            r#"{"status":"ok","database":"ok","events":"ok","cache":{"status":"ok","hits":3,"misses":1}}"#,
        );
        say(
            &world,
            "/b/health",
            503,
            r#"{"status":"degraded","database":"down","events":"ok"}"#,
        );
        say(&world, "/c/health", 200, "<html>");
        say(
            &world,
            "/d/health",
            200,
            r#"{"status":"ok","database":"ok","events":"down"}"#,
        );
        let client = reqwest::Client::new();
        let ask = |id: &'static str| {
            let (c, b) = (client.clone(), format!("{base}/{id}"));
            async move { ask(&c, id, id, &b).await }
        };
        let a = ask("a").await;
        assert_eq!(
            (&a["state"], &a["cache"]["hits"]),
            (&json!("ok"), &json!(3))
        );
        assert_eq!(ask("b").await["state"], "down");
        assert_eq!(
            ask("c").await["error"],
            "It answered 200 without its health."
        );
        assert_eq!(ask("d").await["state"], "degraded");
        let gone = super::ask(&client, "e", "E", "http://127.0.0.1:1").await;
        assert_eq!(gone["error"], "It could not be reached.");
    }
}
