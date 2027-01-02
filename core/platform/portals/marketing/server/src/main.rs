//! The Marketing portal (marketing.dashapp.cloud). Most of it is its definition, `../portal.json`; this crate adds
//! what records alone cannot do: short-link redirects and click statistics, audience lists, outreach sequences,
//! coupons, sending campaigns, the publishing calendar and approvals, the social inbox, mail preferences, app pop-ups, analytics and the
//! scheduled jobs behind them.

mod agent_work;
mod agents;
mod ai_studio;
mod alerts;
mod analytics;
mod api_audiences;
mod api_campaigns;
mod api_coupons;
mod api_insights;
mod api_links;
mod api_outreach;
mod api_planner;
mod api_preferences;
mod api_public;
mod api_social;
mod asks;
mod audiences;
mod banners;
mod campaign_engine;
mod campaigns;
mod checks;
mod click_news;
mod common;
mod competitors;
mod contacts;
mod contests;
mod conversions;
mod coupons;
mod do_not_contact;
mod drafts;
mod email_design;
mod engagement;
mod facts;
mod first_message;
mod followups;
mod found;
mod funnel;
mod jobs;
mod journeys;
mod link_page;
mod links;
mod mail_rules;
mod mcp;
mod mcp_planner;
mod media;
mod missing;
mod own_fields;
mod planner;
mod popups;
mod post_files;
mod profiles;
mod push;
mod reels;
mod replies;
mod rules;
mod runs;
mod sequences;
mod series;
mod social;
mod social_campaigns;
mod spend;
mod store;
mod takedown;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_agents;
#[cfg(test)]
mod tests_campaigns;
#[cfg(test)]
mod tests_engagement;
#[cfg(test)]
mod tests_found;
#[cfg(test)]
mod tests_planner;
#[cfg(test)]
mod tests_profiles;
#[cfg(test)]
mod tests_reach;
#[cfg(test)]
mod tests_replies;
#[cfg(test)]
mod tests_social_campaigns;
#[cfg(test)]
mod tests_team;
#[cfg(test)]
mod tests_winback;
mod util;
mod wa_buttons;
mod website;
mod whatsapp;
mod winback;
mod workload;

use common::{
    CLICKS, MEMBERS, POPUP_SEEN, PREFERENCE_EVENTS, REDEMPTIONS, RUNS, SNAPSHOTS, STAGE_MOVES,
};
use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use portal_engine::ai::PromptDef;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use serde_json::Value;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

const CSP: &str = "default-src 'self'; img-src 'self' data: https:; media-src 'self' https:; \
style-src 'self' 'unsafe-inline'; font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; \
form-action 'self'; object-src 'none'";

pub struct Marketing {
    /// Where the portal is served, for links in emails. None in tests: the jobs do not start.
    pub origin: Option<String>,
}

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    let index = |keys: Document| IndexModel::builder().keys(keys).build();
    let plan: [(&str, Vec<Document>); 43] = [
        (
            CLICKS,
            vec![
                doc! { "orgId": 1, "link": 1, "at": -1 },
                doc! { "orgId": 1, "at": 1 },
            ],
        ),
        (
            RUNS,
            vec![
                doc! { "orgId": 1, "startedAt": -1 },
                doc! { "orgId": 1, "agent": 1, "startedAt": -1 },
                doc! { "status": 1, "beat": 1 },
            ],
        ),
        (spend::CALLS, vec![doc! { "orgId": 1, "at": -1 }]),
        (
            found::FOUND,
            vec![
                doc! { "orgId": 1, "data.status": 1, "at": -1 },
                first_message::due_index(),
            ],
        ),
        (missing::LEFT, vec![doc! { "orgId": 1 }]),
        (agents::AGENTS, vec![doc! { "orgId": 1, "at": -1 }]),
        (
            agent_work::DRAFTS,
            vec![
                doc! { "orgId": 1, "data.status": 1, "at": -1 },
                doc! { "orgId": 1, "data.agent": 1 },
            ],
        ),
        (
            STAGE_MOVES,
            vec![doc! { "orgId": 1, "contact": 1, "at": -1 }],
        ),
        (
            api_outreach::SENDS,
            vec![doc! { "orgId": 1, "sequence": 1, "at": -1 }],
        ),
        (PREFERENCE_EVENTS, vec![doc! { "orgId": 1, "at": -1 }]),
        (media::FOLDERS, vec![doc! { "orgId": 1 }]),
        (click_news::NEWS, vec![doc! { "new": 1, "toldAt": 1 }]),
        (
            REDEMPTIONS,
            vec![doc! { "orgId": 1, "coupon": 1, "email": 1 }],
        ),
        (MEMBERS, vec![doc! { "orgId": 1 }]),
        (SNAPSHOTS, vec![doc! { "orgId": 1, "account": 1, "day": 1 }]),
        (POPUP_SEEN, vec![doc! { "orgId": 1, "visitor": 1 }]),
        (popups::PEOPLE, vec![doc! { "orgId": 1, "popup": 1 }]),
        (
            campaign_engine::EVENTS,
            vec![
                doc! { "orgId": 1, "campaign": 1, "at": 1 },
                doc! { "orgId": 1, "recipient": 1, "at": 1 },
                doc! { "orgId": 1, "at": 1 },
            ],
        ),
        (
            campaign_engine::RECIPIENTS,
            vec![
                doc! { "orgId": 1, "values.campaign": 1, "values.status": 1, "createdAt": 1 },
                doc! { "orgId": 1, "values.queuedAt": 1 },
                doc! { "orgId": 1, "values.email": 1 },
                doc! { "orgId": 1, "values.phone": 1 },
            ],
        ),
        (
            conversions::CONVERSIONS,
            vec![
                doc! { "orgId": 1, "campaign": 1, "at": -1 },
                doc! { "orgId": 1, "recipient": 1 },
            ],
        ),
        (
            followups::FOLLOWUPS,
            vec![
                doc! { "orgId": 1, "status": 1 },
                doc! { "orgId": 1, "campaign": 1 },
            ],
        ),
        (
            competitors::FIGURES,
            vec![doc! { "orgId": 1, "competitor": 1, "day": 1 }],
        ),
        (
            competitors::PAGES,
            vec![doc! { "orgId": 1, "competitor": 1, "first": -1 }],
        ),
        (
            competitors::ANALYSES,
            vec![doc! { "orgId": 1, "data.competitor": 1, "at": -1 }],
        ),
        (
            competitors::SITES,
            vec![doc! { "orgId": 1, "data.competitor": 1 }],
        ),
        (
            competitors::SUGGESTIONS,
            vec![doc! { "orgId": 1, "data.status": 1, "at": -1 }],
        ),
        (
            competitors::CANDIDATES,
            vec![doc! { "orgId": 1, "data.status": 1, "at": -1 }],
        ),
        (
            competitors::COMPETITORS,
            vec![doc! { "orgId": 1, "at": -1 }],
        ),
        (ai_studio::CHECKS, vec![doc! { "orgId": 1, "post": 1 }]),
        (ai_studio::ANALYSES, vec![doc! { "orgId": 1, "post": 1 }]),
        (
            engagement::DEVICES,
            vec![doc! { "orgId": 1, "values.key": 1 }],
        ),
        (
            engagement::INBOX,
            vec![doc! { "orgId": 1, "values.person": 1, "createdAt": -1 }],
        ),
        (
            journeys::JOURNEYS,
            vec![
                doc! { "orgId": 1, "link": 1, "at": -1 },
                doc! { "orgId": 1, "click": 1 },
            ],
        ),
        (
            series::SERIES,
            vec![
                doc! { "orgId": 1, "data.campaign": 1 },
                doc! { "orgId": 1, "data.next": 1 },
            ],
        ),
        (
            do_not_contact::LIST,
            vec![doc! { "orgId": 1, "data.lifted": 1, "data.reason": 1 }],
        ),
        (mail_rules::LEFT, vec![doc! { "orgId": 1, "kind": 1 }]),
        (winback::HEARD, vec![doc! { "orgId": 1 }]),
        (winback::NOTES, vec![doc! { "orgId": 1, "at": -1 }]),
        (whatsapp::MIRROR, vec![doc! { "orgId": 1, "kind": 1 }]),
        (website::CAMPAIGNS, vec![doc! { "orgId": 1, "at": -1 }]),
        (
            website::VERSIONS,
            vec![doc! { "orgId": 1, "data.campaign": 1, "at": -1 }],
        ),
        (
            website::STATS,
            vec![doc! { "orgId": 1, "campaign": 1, "day": 1 }],
        ),
        (
            website::LEADS,
            vec![
                doc! { "orgId": 1, "data.campaign": 1, "data.email": 1 },
                doc! { "orgId": 1, "at": -1 },
            ],
        ),
    ];
    for (coll, keys) in plan
        .into_iter()
        .chain(social::indexes())
        .chain(contests::indexes())
        .chain(reels::indexes())
    {
        db.collection::<Document>(coll)
            .create_indexes(keys.into_iter().map(index))
            .await?;
    }
    // Who saw a website campaign or a pop-up, when a customer was seen, and what a question to AI took, is forgotten
    // at the day written in the document.
    let ttl = mongodb::options::IndexOptions::builder()
        .expire_after(Duration::ZERO)
        .build();
    let gone = IndexModel::builder()
        .keys(doc! { "expireAt": 1 })
        .options(ttl)
        .build();
    for people in [
        website::PEOPLE,
        popups::PEOPLE,
        POPUP_SEEN,
        spend::CALLS,
        winback::HEARD,
    ] {
        db.collection::<Document>(people)
            .create_index(gone.clone())
            .await?;
    }
    Ok(())
}

/// Notes a contact's stage change for the funnel and time in stage: the stage it left, the one it reached, and how
/// many hours it spent in the first.
pub async fn note_stage(records: &Records, ev: &Envelope) -> Result<(), String> {
    let action = ev.kind.rsplit('.').next().unwrap_or_default();
    let data = &ev.data;
    let changed = data["changed"]
        .as_array()
        .is_some_and(|c| c.iter().any(|k| k == "stage"));
    if !(action == "created" || action == "updated" && changed) {
        return Ok(());
    }
    let (Some(id), Some(stage)) = (data["id"].as_str(), data["values"]["stage"].as_str()) else {
        return Ok(());
    };
    let coll = records.db.collection::<Document>(STAGE_MOVES);
    let now = util::parse_instant(&ev.occurred_at).unwrap_or_else(util::now_ms);
    let mut move_doc = doc! { "orgId": &ev.org_id, "contact": id, "to": stage, "at": now };
    if action == "updated" {
        let last = coll
            .find_one(doc! { "orgId": &ev.org_id, "contact": id })
            .sort(doc! { "at": -1 })
            .await
            .map_err(|e| e.to_string())?;
        let (from, since) = match &last {
            Some(l) => (
                l.get_str("to").unwrap_or("new").to_owned(),
                l.get_i64("at").ok(),
            ),
            None => {
                let created = records
                    .get(&ev.org_id, "contacts", id)
                    .await
                    .map_err(|e| e.message)?
                    .and_then(|c| util::parse_instant(&c.created_at));
                ("new".to_owned(), created)
            }
        };
        if from == stage {
            return Ok(());
        }
        move_doc.insert("from", from);
        if let Some(s) = since {
            move_doc.insert("hours", rules::hours_between(s, now));
        }
    }
    coll.insert_one(move_doc).await.map_err(|e| e.to_string())?;
    Ok(())
}

impl Extension for Marketing {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            reels::made::LINE
                .ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            portal_engine::blobs::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            media::drive::LINE
                .ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            if let Some(origin) = &self.origin {
                tokio::spawn(jobs::run_forever(records.clone(), origin.clone()));
            }
            Ok(())
        })
    }

    fn bindings(&self) -> Vec<String> {
        let mut bindings = vec![
            "marketing.contacts.#".into(),
            "communications.messages.created".into(),
            "communications.messages.updated".into(),
            push::EXPIRED.into(),
            push::SNAPSHOT.into(),
            takedown::ANSWER.into(),
        ];
        bindings.extend(whatsapp::bindings());
        bindings.extend(spend::bindings());
        bindings.extend(conversions::bindings());
        bindings.extend(social::bindings());
        bindings.extend(contests::bindings());
        bindings.extend(reels::bindings());
        bindings.extend(media::drive::bindings());
        bindings.extend(winback::bindings());
        bindings.extend(replies::bindings());
        bindings
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            campaign_engine::guard(draft)?;
            email_design::on_write(records, draft).await?;
            contacts::once(records, draft).await?;
            own_fields::on_write(records, draft).await?;
            media::check_write(draft)?;
            reels::check_write(draft)?;
            social::team::check_write(records, draft).await?;
            api_planner::check_write(records, draft).await
        })
    }

    /// The engine's policy, and videos of the media library from where they are kept.
    fn csp(&self) -> Option<&'static str> {
        Some(CSP)
    }

    /// Competitors are looked up with the organization's own searches.
    fn lookups(&self) -> bool {
        true
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        let mut prompts = ai_studio::prompts();
        prompts.extend(competitors::prompts());
        prompts.extend(drafts::prompts());
        prompts.extend(first_message::prompts());
        prompts.extend(social::prompts());
        prompts.extend(agent_work::prompts());
        prompts.extend(banners::prompts());
        prompts.extend(profiles::prompts());
        prompts.extend(reels::prompts());
        prompts
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        let mut tools = mcp::tools();
        tools.extend(mcp_planner::tools());
        tools.extend(competitors::tools());
        tools.extend(website::tools());
        tools.extend(contests::tools());
        tools.extend(journeys::tools());
        tools.extend(alerts::tools());
        tools.extend(whatsapp::tools());
        tools.extend(drafts::tools());
        tools.extend(series::tools());
        tools.extend(social::tools());
        tools.extend(media::tools());
        tools.extend(reels::tools());
        tools.extend(banners::tools());
        tools.extend(profiles::tools());
        tools.extend(asks::tools());
        tools.extend(own_fields::tools());
        tools.extend(mail_rules::tools());
        tools.extend(email_design::tools());
        tools.extend(social_campaigns::tools());
        tools.extend(popups::tools());
        tools.extend(agents::tools());
        tools.extend(found::tools());
        tools.extend(first_message::tools());
        tools.extend(missing::tools());
        tools.extend(funnel::tools());
        tools.extend(runs::tools());
        tools.extend(spend::tools());
        tools.extend(winback::tools());
        tools.extend(do_not_contact::tools());
        tools.extend(workload::tools());
        tools
    }

    /// Campaigns move every half minute (their rate is per minute), push notifications every minute.
    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let origin = self
            .origin
            .clone()
            .unwrap_or_else(|| "https://marketing.example.com".into());
        vec![
            Schedule::every(
                "marketing.campaigns",
                Duration::from_secs(30),
                move |records: Records| {
                    let origin = origin.clone();
                    async move {
                        campaign_engine::tick(&records, &origin, util::now_ms())
                            .await
                            .map_err(|e| e.message)
                    }
                },
            ),
            Schedule::every(
                "marketing.competitors",
                Duration::from_secs(3600),
                |records: Records| async move {
                    for org in jobs::orgs(&records).await.map_err(|e| e.message)? {
                        let job = competitors::run(&records, &org, util::now_ms());
                        if let Err(e) = jobs::own(job).await {
                            tracing::warn!(org = %org, error = %e.message, "refreshing competitors failed");
                        }
                    }
                    Ok(())
                },
            ),
            Schedule::every(
                "marketing.publishing",
                Duration::from_secs(60),
                |records: Records| async move {
                    jobs::publishing(&records, util::now_ms())
                        .await
                        .map_err(|e| e.message)
                },
            ),
            Schedule::every(
                "marketing.social",
                Duration::from_secs(60),
                |records: Records| async move {
                    social::tick(&records, util::now_ms())
                        .await
                        .map_err(|e| e.message)
                },
            ),
            Schedule::every(
                "marketing.agents",
                Duration::from_secs(60),
                |records: Records| async move {
                    agents::tick(&records, util::now_ms())
                        .await
                        .map_err(|e| e.message)
                },
            ),
            Schedule::every(
                "marketing.link-clicks",
                Duration::from_secs(60),
                click_news::run,
            ),
            Schedule::every(
                "marketing.engagement",
                Duration::from_secs(60),
                |records: Records| async move {
                    engagement::tick(&records, util::now_ms())
                        .await
                        .map_err(|e| e.message)
                },
            ),
        ]
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if ev.kind == push::EXPIRED {
                return push::on_expired(records, ev).await.map_err(|e| e.message);
            }
            if ev.kind == push::SNAPSHOT {
                return push::on_snapshot(records, ev).await.map_err(|e| e.message);
            }
            if ev.kind == takedown::ANSWER {
                return takedown::on_answer(records, ev)
                    .await
                    .map_err(|e| e.message);
            }
            if reels::on_event(records, ev).await.map_err(|e| e.message)? {
                return Ok(());
            }
            if media::drive::on_event(records, ev)
                .await
                .map_err(|e| e.message)?
            {
                return Ok(());
            }
            spend::on_event(records, ev).await.map_err(|e| e.message)?;
            if social::on_event(records, ev).await.map_err(|e| e.message)? {
                return Ok(());
            }
            if replies::on_event(records, ev)
                .await
                .map_err(|e| e.message)?
            {
                return Ok(());
            }
            winback::on_event(records, ev)
                .await
                .map_err(|e| e.message)?;
            contacts::link(records, ev).await.map_err(|e| e.message)?;
            if ev.kind.starts_with("integrations.") {
                return whatsapp::on_event(records, ev).await.map_err(|e| e.message);
            }
            conversions::on_event(records, ev)
                .await
                .map_err(|e| e.message)?;
            contests::on_event(records, ev)
                .await
                .map_err(|e| e.message)?;
            if ev.kind.starts_with("communications.messages.") {
                campaign_engine::on_message(records, ev)
                    .await
                    .map_err(|e| e.message)?;
                do_not_contact::on_message(records, ev)
                    .await
                    .map_err(|e| e.message)?;
            }
            if ev.kind.starts_with("marketing.contacts.")
                && ev.data.get("values").is_some_and(Value::is_object)
            {
                note_stage(records, ev).await?;
            }
            Ok(())
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        axum::Router::new()
            .merge(api_links::router())
            .merge(api_audiences::router())
            .merge(api_campaigns::router())
            .merge(engagement::router())
            .merge(push::router())
            .merge(followups::router())
            .merge(competitors::router())
            .merge(website::router())
            .merge(contests::router())
            .merge(journeys::router())
            .merge(alerts::router())
            .merge(whatsapp::router())
            .merge(drafts::router())
            .merge(series::router())
            .merge(social::router())
            .merge(media::router())
            .merge(reels::router())
            .merge(banners::router())
            .merge(profiles::router())
            .merge(asks::router())
            .merge(own_fields::router())
            .merge(mail_rules::router())
            .merge(email_design::router())
            .merge(social_campaigns::router())
            .merge(api_planner::router())
            .merge(ai_studio::router())
            .merge(api_outreach::router())
            .merge(api_coupons::router())
            .merge(api_social::router())
            .merge(api_insights::router())
            .merge(api_preferences::router())
            .merge(api_public::router())
            .merge(popups::router())
            .merge(agents::router())
            .merge(found::router())
            .merge(first_message::router())
            .merge(missing::router())
            .merge(funnel::router())
            .merge(runs::router())
            .merge(winback::router())
            .merge(do_not_contact::router())
            .merge(workload::router())
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        popups::public_router()
            .merge(engagement::public_router())
            .merge(website::public_router())
            .merge(contests::public_router())
            .merge(journeys::public_router())
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    let origin = std::env::var("PUBLIC_ORIGIN").unwrap_or_else(|_| {
        format!(
            "http://localhost:{}",
            std::env::var("PORT").unwrap_or_else(|_| "9106".into())
        )
    });
    portal_engine::run_with(
        DEFINITION,
        Some(Arc::new(Marketing {
            origin: Some(origin),
        })),
    )
}
