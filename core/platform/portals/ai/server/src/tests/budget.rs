//! One monthly budget for everybody: the warning, the stop, and starting again when it is raised.

use super::log::delivery;
use super::*;

impl World {
    async fn budget_mails(&self) -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = self
            .h
            .records
            .all(ORG, "limit-alerts", &Map::new())
            .await
            .unwrap()
            .into_iter()
            .map(|r| {
                let part = |k: &str| r.values[k].as_str().unwrap().to_owned();
                (part("about"), part("recipient"))
            })
            .collect();
        all.sort();
        all
    }
}

fn pair(about: &str, to: &str) -> (String, String) {
    (about.to_owned(), to.to_owned())
}

#[tokio::test]
async fn warns_the_admins_then_stops_ai_for_everybody_until_the_budget_is_raised() {
    let w = world().await;
    let (_, none) = w.get(&w.admin, "/limits").await;
    assert_eq!(none["budget"]["state"], "unlimited", "{none}");

    let (s, set) = w
        .post(&w.admin, "/limits/budget", json!({ "limitUsd": 1 }))
        .await;
    assert_eq!(s, StatusCode::OK, "{set}");
    assert_eq!(
        (&set["state"], &set["warnPercent"]),
        (&json!("ok"), &json!(80.0))
    );

    // 2M tokens in at 0.15 and 1M out at 0.60: 90 cents of the dollar, for a portal nobody limits.
    let ran = |id: &str, tokens_in: u64| {
        delivery(
            id,
            json!({ "model": "gpt-4o-mini", "person": "", "tokensIn": tokens_in, "tokensOut": 1_000_000 }),
        )
    };
    w.h.send(ran("b1", 2_000_000)).await;
    let warned = [
        pair("budget-warning", "dev@acme.com"),
        pair("budget-warning", "olu@acme.com"),
    ];
    assert_eq!(w.budget_mails().await, warned);
    let ask = json!({ "person": "dev@acme.com", "channel": "web", "app": "support" });
    let (_, may) = w.post(&w.admin, "/limits/check", ask.clone()).await;
    assert_eq!(may["allowed"], true);

    w.h.send(ran("b2", 0)).await;
    let (_, may) = w.post(&w.admin, "/limits/check", ask.clone()).await;
    assert_eq!(
        (&may["allowed"], &may["refusal"]["scope"]),
        (&json!(false), &json!("organization")),
        "{may}"
    );
    let why = may["message"].as_str().unwrap();
    assert!(
        why.starts_with("The AI budget of your organization for this month, $1.00, is used up."),
        "{why}"
    );
    // One email each, however many calls are refused.
    w.post(&w.admin, "/limits/check", ask.clone()).await;
    assert_eq!(w.budget_mails().await.len(), 4);
    // A member reads why AI does not answer, not what it costs.
    let (_, mine) = w.get(&w.asha, "/limits/me").await;
    assert_eq!(mine["budget"]["state"], "reached");
    assert!(mine["budget"].get("usedUsd").is_none());
    // Their own AI app costs the organization nothing.
    let own = json!({ "person": "asha@acme.com", "channel": "own-ai-app" });
    let (_, own) = w.post(&w.admin, "/limits/check", own).await;
    assert_eq!(own["allowed"], true);

    // Raised: it runs again, and the new budget has its own warning.
    let raise = json!({ "limitUsd": 1.6, "warnPercent": 90 });
    let (_, up) = w.post(&w.admin, "/limits/budget", raise).await;
    assert_eq!(up["state"], "near", "{up}");
    assert_eq!(w.budget_mails().await.len(), 6);
    let (_, may) = w.post(&w.admin, "/limits/check", ask).await;
    assert_eq!(may["allowed"], true);
    let (_, off) = w.post(&w.admin, "/limits/budget", json!({})).await;
    assert_eq!(off["state"], "unlimited");
}

#[tokio::test]
async fn counts_the_month_also_when_allowances_start_again_every_day() {
    let w = world().await;
    let start = crate::budget::month(crate::util::now_ms(), 0).1;
    w.seed(
        "usage",
        json!({ "task": "a", "model": "m", "status": "success", "channel": "web", "cost": 3, "date": crate::util::day_of(start, 0), "at": crate::util::iso(start) }),
    )
    .await;
    let rec = crate::desk::settings_record(&w.h.records, ORG)
        .await
        .unwrap()
        .unwrap();
    let mut values = rec.values.clone();
    values.insert("period".into(), json!("day"));
    values.insert("monthlyBudgetUsd".into(), json!(2));
    let by = Actor::person("seed@acme.com");
    w.h.records
        .update(ORG, "limit-settings", &rec.id, &values, rec.version, &by)
        .await
        .unwrap();
    let (_, over) = w.get(&w.admin, "/limits").await;
    assert_eq!(
        (&over["budget"]["state"], &over["budget"]["usedUsd"]),
        (&json!("reached"), &json!(3.0)),
        "{over}"
    );
}

#[tokio::test]
async fn only_admins_set_it_and_only_to_an_amount_that_can_be() {
    let w = world().await;
    let limit = json!({ "limitUsd": 50 });
    let (s, _) = w.post(&w.asha, "/limits/budget", limit).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let wrong = json!({ "limitUsd": -1, "warnPercent": 100 });
    let (s, bad) = w.post(&w.admin, "/limits/budget", wrong).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        (&bad["fields"]["limitUsd"], &bad["fields"]["warnPercent"]),
        (
            &json!("Enter an amount from 0 to 100000."),
            &json!("Enter a whole number from 1 to 99.")
        )
    );

    // Another organization has its own, also when it never saved any settings.
    w.h.send(org_event("beta", 1, "Beta")).await;
    w.h.send(member_event("beta", "bo@beta.com", "owner", &["ai"], 1))
        .await;
    let bo = sso("bo@beta.com", false);
    let path = "/api/o/beta/limits/budget";
    let body = Some(json!({ "limitUsd": 9 }));
    let (s, theirs) = w.h.call(Method::POST, path, body, Some(&bo)).await;
    assert_eq!(s, StatusCode::OK, "{theirs}");
    let (_, ours) = w.get(&w.admin, "/limits").await;
    assert_eq!(ours["budget"]["limitUsd"], Value::Null);

    // Through an AI app: a yes is needed, and a member has no such tool.
    w.opens_mcp().await;
    let mut dev = w.h.mcp_as(ORG, "dev@acme.com", true).await;
    let mut args = json!({ "org": ORG, "limit_usd": 25, "reason": "The plan for this year" });
    assert!(dev.call("set_ai_budget", args.clone()).await.is_err());
    args["confirm"] = json!(true);
    let got = dev.call("set_ai_budget", args.clone()).await.unwrap();
    assert_eq!(got["limitUsd"], 25.0);
    let mut asha = w.h.mcp_as(ORG, "asha@acme.com", true).await;
    assert!(asha.call("set_ai_budget", args).await.is_err());
}
