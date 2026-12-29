//! MCP tools of the post planner, the AI help with posts, push checks, follow-ups and campaign comparison. Tools are
//! for owners and admins (the engine checks), so they may schedule and publish like an owner in the portal.

use crate::ai_studio::{self, CaptionInput, IdeaInput};
use crate::api_planner::{self as planner, Bulk, ByHand, Compose};
use crate::common::{Viewer, refuse};
use crate::followups::{self, Step};
use crate::planner::Planner;
use crate::push;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct TimesArgs {
    /// One network, or empty for any.
    #[serde(default)]
    network: String,
    /// 1 to 20; 5 when left out.
    #[serde(default)]
    count: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PostArgs {
    /// The post's id (a `posts` record).
    post_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PostsArgs {
    /// 1 to 10 ids of `posts` records.
    post_ids: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ByHandArgs {
    post_id: String,
    task: ByHand,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PostedArgs {
    post_id: String,
    /// The post's address on the network.
    url: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct GuardArgs {
    /// True stops all publishing, false starts it again.
    stop: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PlannerArgs {
    /// The whole `settings` object from get_post_planner, changed; keep its `version`.
    settings: Value,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct MediaArgs {
    /// The file's id (a `media` record).
    media_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ReachArgs {
    /// An `audiences` record's id; empty for every contact.
    #[serde(default)]
    audience_id: String,
    /// "web", "ios" or "android"; empty for all.
    #[serde(default)]
    platform: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PushTestArgs {
    /// The push's id (a `notifications` record).
    notification_id: String,
    /// 1 to 10 email addresses.
    to: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct CompareArgs {
    /// Two to five ids of `campaigns` records.
    campaign_ids: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct CampaignArgs {
    campaign_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct StepArgs {
    campaign_id: String,
    step: Step,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct DropArgs {
    campaign_id: String,
    step_id: String,
}

fn who(c: &ToolCall) -> Viewer {
    Viewer {
        email: c.actor.email.clone(),
        manager: true,
    }
}

fn plain(v: impl Serialize) -> ApiResult<Value> {
    serde_json::to_value(v).map_err(|e| ApiError::internal(&e))
}

pub fn tools() -> Vec<McpTool> {
    let mut out = reads();
    out.extend(writes());
    out
}

fn reads() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_post_planner",
            "How the organization plans social posts: what each network takes, whether posts need approval, labels, hashtag groups, posting times, this week's goals, the times that worked best, whether publishing is stopped, and the accounts.",
            |c: ToolCall, _: NoArgs| async move { planner::overview(&c.state.records, &c.org).await },
        ),
        McpTool::read(
            "find_posting_times",
            "The next posting times nothing is planned at yet, from the planner's weekly times.",
            |c: ToolCall, a: TimesArgs| async move {
                planner::times(&c.state.records, &c.org, &a.network, a.count.unwrap_or(5)).await
            },
        ),
        McpTool::read(
            "get_post_detail",
            "One social post with what is still missing, its figures next to the network's average, its last quality check and analysis, approvals and hand-publishing tasks.",
            |c: ToolCall, a: PostArgs| async move {
                planner::detail(&c.state.records, &c.org, &a.post_id).await
            },
        ),
        McpTool::read(
            "get_post_quality",
            "How good the social posts are that are not out yet: the average of their last AI checks, by what the AI looks at (0 to 10) and by network (0 to 100), the posts to improve first with their weakest point, and which ones still need a check.",
            |c: ToolCall, _: NoArgs| async move { ai_studio::quality(&c.state.records, &c.org).await },
        ),
        McpTool::read(
            "estimate_push_reach",
            "How many people a push notification would reach now, how many of them have a device, and how many are left out.",
            |c: ToolCall, a: ReachArgs| async move {
                push::reach(&c.state.records, &c.org, &a.audience_id, &a.platform).await
            },
        ),
        McpTool::read(
            "compare_campaigns",
            "Two to five email or WhatsApp campaigns next to each other: reached, delivered, opened, clicked, unsubscribed and failed, with the best at each.",
            |c: ToolCall, a: CompareArgs| async move {
                followups::compare(&c.state.records, &c.org, &a.campaign_ids).await
            },
        ),
        McpTool::read(
            "list_campaign_followups",
            "The steps that run by themselves after a campaign, with what each did.",
            |c: ToolCall, a: CampaignArgs| async move {
                followups::steps_of(&c.state.records, &c.org, &a.campaign_id).await
            },
        ),
    ]
}

fn writes() -> Vec<McpTool> {
    let mut out = post_writes();
    out.extend(other_writes());
    out
}

fn post_writes() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "compose_social_post",
            "Writes one post for one or more networks, each with its own text and format (post, carousel, reel or story) if wanted, with one or more pictures or videos and a first comment, and saves it as a draft, sends it for approval, schedules it or publishes it now. Show the user the text before \"schedule\" or \"now\".",
            |c: ToolCall, a: Compose| async move {
                planner::compose(&c.state.records, &c.org, &a, &who(&c)).await
            },
        )
        .confirmed(),
        McpTool::write(
            "change_social_posts",
            "Changes up to 100 posts at once: schedule, shift their times, add or remove labels, publish, take back to draft, send for approval, copy, delete published ones at their network, or delete the entries. Each post answers for itself.",
            |c: ToolCall, a: Bulk| async move {
                planner::bulk(&c.state.records, &c.org, &a, &who(&c)).await
            },
        )
        .confirmed(),
        McpTool::write(
            "write_captions",
            "Asks AI for a caption and hashtags per network from a short brief. Nothing is saved.",
            |c: ToolCall, a: CaptionInput| async move {
                plain(ai_studio::captions(&c.state.records, &c.org, &a, &c.actor.email).await?)
            },
        ),
        McpTool::write(
            "suggest_content_ideas",
            "Asks AI for content ideas on a topic, without repeating what is planned. Nothing is saved: create `content` records for the ones to keep.",
            |c: ToolCall, a: IdeaInput| async move {
                plain(ai_studio::ideas(&c.state.records, &c.org, &a, &c.actor.email).await?)
            },
        ),
        McpTool::write(
            "check_post_quality",
            "Asks AI to score up to 10 posts against the planner's own list, and keeps each score with its post.",
            |c: ToolCall, a: PostsArgs| async move {
                ai_studio::check_many(&c.state.records, &c.org, &a.post_ids, &c.actor.email).await
            },
        ),
        McpTool::write(
            "analyse_post_results",
            "Asks AI what made a published post work, from its figures next to the network's average, and keeps the answer with the post.",
            |c: ToolCall, a: PostArgs| async move {
                ai_studio::analyse(&c.state.records, &c.org, &a.post_id, &c.actor.email).await
            },
        ),
        McpTool::write(
            "delete_post_at_network",
            "Deletes a published post at its network, so nobody sees it there any more; its entry here stays. It cannot be undone. Instagram allows this only in its app. The answer comes after some seconds: get_post_detail then says \"removed\", or \"published\" with the reason in \"error\".",
            |c: ToolCall, a: PostArgs| async move {
                planner::act(&c.state.records, &c.org, &a.post_id, "take-down", &who(&c))
                    .await
                    .map(|p| json!({ "post": p.json() }))
            },
        )
        .confirmed(),
        McpTool::write(
            "ask_to_publish_by_hand",
            "Gives somebody a task to publish a post on the network themselves; the post goes back to draft so it is not also sent.",
            |c: ToolCall, a: ByHandArgs| async move {
                planner::by_hand(&c.state.records, &c.org, &a.post_id, &a.task, &who(&c)).await
            },
        ),
        McpTool::write(
            "mark_post_published",
            "Notes that a post was published by hand, with its address as proof, and closes its tasks.",
            |c: ToolCall, a: PostedArgs| async move {
                planner::posted(&c.state.records, &c.org, &a.post_id, &a.url, &c.actor.email).await
            },
        ),
        McpTool::write(
            "stop_publishing",
            "Stops all social publishing of the organization at once (the reason is shown to the team), or starts it again. Scheduled posts wait while it is stopped.",
            |c: ToolCall, a: GuardArgs| async move {
                let why = c.reason.clone().unwrap_or_default();
                let why: String = why.chars().take(300).collect();
                plain(planner::set_guard(&c.state.records, &c.org, a.stop, &why, &c.actor.email).await?)
            },
        )
        .confirmed(),
        McpTool::write(
            "update_post_planner",
            "Replaces the post planner's settings: approval rule, voice, quality list and lowest score, weekly posting times, labels, hashtag groups and weekly goals. Read them with get_post_planner first.",
            |c: ToolCall, a: PlannerArgs| async move {
                let p: Planner = serde_json::from_value(a.settings)
                    .map_err(|e| refuse(format!("Check the settings: {e}")))?;
                plain(planner::save_planner(&c.state.records, &c.org, p, &c.actor.email).await?)
            },
        )
        .confirmed(),
        McpTool::write(
            "get_media_address",
            "A public address of a picture or a PDF in the media library: a picture for a post, a PDF to hand over with a keyword rule. Anyone with the address can see it.",
            |c: ToolCall, a: MediaArgs| async move {
                planner::media_address(&c.state.records, &c.org, &c.state.cfg.public_origin, &a.media_id).await
            },
        ),
    ]
}

fn other_writes() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "send_push_test",
            "Sends a push notification to up to 10 people now, marked as a test. The notification itself stays as it is.",
            |c: ToolCall, a: PushTestArgs| async move {
                push::test(&c.state.records, &c.org, &a.notification_id, &a.to, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "add_campaign_followup",
            "Plans a step that runs by itself some hours after a campaign went out: enroll a group (for example those who did not open it) in a sequence, keep it as an audience list, or send it a notification.",
            |c: ToolCall, a: StepArgs| async move {
                followups::add(&c.state.records, &c.org, &a.campaign_id, &a.step, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "remove_campaign_followup",
            "Takes a planned step after a campaign off.",
            |c: ToolCall, a: DropArgs| async move {
                followups::drop_step(&c.state.records, &c.org, &a.campaign_id, &a.step_id)
                    .await
                    .map(|v| json!({ "left": v["items"] }))
            },
        ),
    ]
}
