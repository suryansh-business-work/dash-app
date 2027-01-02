//! The same work for AI clients. What sends something to a network, or lets it be sent by itself, asks the user first.

use super::automation::{self, Automation};
use super::chats::{self, Ask, Change, Send};
use super::comments::Batch;
use super::people::{self, Person};
use super::replies::{self, Saved};
use super::review::{self, Period};
use super::rules::{self, Rule};
use super::{accounts, api, comments, mentions, queue, triage};
use crate::common::Viewer;
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Value, json};

macro_rules! args {
    ($($(#[$m:meta])* $name:ident { $($(#[$f:meta])* $field:ident: $ty:ty),* $(,)? })*) => {$(
        $(#[$m])*
        #[derive(Deserialize, JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        #[serde(deny_unknown_fields)]
        struct $name { $($(#[$f])* $field: $ty),* }
    )*};
}

args! {
    Nothing {}
    ById {
        /// As the list gives it.
        id: String,
    }
    InsightsArgs {
        /// The account's `connection`, from list_social_accounts. Leave it out for a `posts` record.
        #[serde(default)]
        account: String,
        /// The post's `post` from list_account_posts, or the id of a `posts` record.
        post: String,
    }
    AccountId {
        /// The account's `connection`, from list_social_accounts.
        account: String,
    }
    StateArgs {
        /// waiting, scheduled, sent, failed, skipped, rejected, or empty for all.
        #[serde(default)]
        state: String,
    }
    ReplyArgs {
        /// The `inbox` record.
        comment_id: String,
        text: String,
        /// To the person alone, as a direct message, instead of under the post.
        #[serde(default)]
        private: bool,
    }
    ModerateArgs {
        /// The `inbox` record.
        comment_id: String,
        /// hide, unhide or delete.
        action: String,
    }
    PageArgs {
        /// The connection, from list_social_accounts.
        account: String,
        /// The Page's id, from list_account_pages.
        page: String,
    }
    ReadArgs {
        /// Up to 20 `inbox` records; none for the newest open ones AI did not read.
        #[serde(default)]
        comment_ids: Vec<String>,
    }
    RuleArgs {
        /// The rule to change; none to add one.
        id: Option<String>,
        rule: Rule,
    }
    SavedArgs {
        /// The saved reply to change; none to add one.
        id: Option<String>,
        reply: Saved,
    }
    DecideArgs {
        /// From list_automatic_answers.
        id: String,
        /// Yes sends it now, no drops it.
        yes: bool,
        /// Other words to send instead.
        text: Option<String>,
    }
    ThreadArgs {
        chat_id: String,
        /// Only messages before this moment (milliseconds), to read further back.
        before: Option<i64>,
    }
    SendArgs {
        chat_id: String,
        message: Send,
    }
    ChangeArgs {
        chat_id: String,
        change: Change,
    }
    ChatId {
        chat_id: String,
    }
    KeepArgs {
        chat_id: String,
        person: Person,
    }
    DraftArgs {
        chat_id: String,
        /// What the team wants to say, in a few words.
        #[serde(default)]
        hint: String,
        /// English, Hindi, Hinglish, Bengali, Gujarati, Kannada, Malayalam, Marathi, Punjabi, Tamil, Telugu, Arabic
        /// or Spanish; empty: the one in the settings, else the person's own.
        #[serde(default)]
        language: String,
    }
    MentionArgs {
        /// mention, tagged or empty for both.
        #[serde(default)]
        kind: String,
        /// Also those somebody looked at.
        #[serde(default)]
        everything: bool,
        page: Option<i64>,
    }
    MarkArgs {
        id: String,
        done: bool,
    }
    LookArgs {
        tag: String,
        /// A `connection`; none for the first account that can.
        #[serde(default)]
        account: String,
    }
}

fn who(c: &ToolCall) -> Viewer {
    Viewer {
        email: c.actor.email.clone(),
        manager: true,
    }
}

async fn my_comment(c: ToolCall, a: ReplyArgs) -> ApiResult<Value> {
    let (records, who) = (&c.state.records, who(&c));
    let item = comments::reply(records, &c.org, &a.comment_id, &a.text, a.private, &who);
    Ok(item.await?.json())
}

pub fn tools() -> Vec<McpTool> {
    let mut all = reads();
    all.extend(writes());
    all.extend(super::followers::tools());
    all.extend(super::audit::tools());
    all
}

fn reads() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_social_accounts",
            "The connected social accounts with their real followers, what may be done on each (reply, hide, direct messages, mentions), their last error and whether their webhooks work.",
            |c: ToolCall, _: Nothing| async move {
                Ok(json!({ "accounts": accounts::list(&c.state.records, &c.org).await? }))
            },
        ),
        McpTool::read(
            "list_account_posts",
            "The newest 50 posts of a connected account as they stand at the network: text, link, likes, comments, shares and views.",
            |c: ToolCall, a: AccountId| async move {
                accounts::newest(&c.state.records, &c.org, &a.account).await
            },
        ),
        McpTool::read(
            "get_post_insights",
            "Everything the network tells about one post, read now: views, reach, likes, comments, shares, saves, watch time, the last 28 days, countries and cities, ages, how people found it and their devices. YouTube tells likes by country; Facebook minutes by region; Instagram the places of the account's people, not of one post; LinkedIn no places. `notes` says what is missing and why.",
            |c: ToolCall, a: InsightsArgs| async move {
                let (r, org, by) = (&c.state.records, &c.org, &c.actor.email);
                if a.account.is_empty() {
                    accounts::insights_of(r, org, &a.post, by).await
                } else {
                    accounts::insights(r, org, &a.account, &a.post, by).await
                }
            },
        ),
        McpTool::read(
            "get_social_totals",
            "Likes, comments, shares and views of every post that was read, in all and for each account, with followers, the newest 50 posts and the 10 most liked; under `boost` the money spent on boosted posts and ads in each currency with the 50 dearest ads.",
            |c: ToolCall, _: Nothing| async move { accounts::totals(&c.state.records, &c.org).await },
        ),
        McpTool::read(
            "get_comment_context",
            "One comment of the `inbox` module with its whole text, the post it is under, what may be done with it and every answer so far.",
            |c: ToolCall, a: ById| async move {
                comments::detail(&c.state.records, &c.org, &a.id).await
            },
        ),
        McpTool::read(
            "get_social_automation",
            "What goes out without a person: AI reading and answering comments, keyword rules, the accounts, limits, quiet hours and hold words.",
            |c: ToolCall, _: Nothing| async move {
                automation::view(&c.state.records, &c.org, &who(&c)).await
            },
        ),
        McpTool::read(
            "list_auto_reply_rules",
            "The keyword rules that answer comments and direct messages, with how often each answered this week.",
            |c: ToolCall, _: Nothing| async move { rules::list(&c.state.records, &c.org).await },
        ),
        McpTool::read(
            "list_automatic_answers",
            "Automatic answers that wait for a yes, are scheduled, went out, failed or were skipped, with the reason.",
            |c: ToolCall, a: StateArgs| async move {
                queue::list(&c.state.records, &c.org, &a.state).await
            },
        ),
        McpTool::read(
            "get_chat_overview",
            "Direct messages at a glance: open, unread, waiting and hot chats per account, the usual time to an answer, and who waits longest.",
            |c: ToolCall, _: Nothing| async move {
                chats::overview(&c.state.records, &c.org, &c.actor.email).await
            },
        ),
        McpTool::read(
            "list_chats",
            "Direct message chats, newest first, 25 a page.",
            |c: ToolCall, a: Ask| async move {
                chats::list(&c.state.records, &c.org, &a, &c.actor.email).await
            },
        ),
        McpTool::read(
            "read_chat",
            "One chat with its newest 50 messages, what is on its way, and whether the network takes a message now.",
            |c: ToolCall, a: ThreadArgs| async move {
                chats::thread(&c.state.records, &c.org, &a.chat_id, a.before).await
            },
        ),
        McpTool::read(
            "get_chat_person",
            "Who the person of a chat is: AI's score and mood, the contact they are, links and files of the chat, and when the tracked links sent to them were opened.",
            |c: ToolCall, a: ChatId| async move {
                people::details(&c.state.records, &c.org, &a.chat_id).await
            },
        ),
        McpTool::read(
            "list_chat_reviews",
            "The reviews AI wrote of the direct messages of some days, newest first.",
            |c: ToolCall, _: Nothing| async move { review::list(&c.state.records, &c.org).await },
        ),
        McpTool::read(
            "list_saved_replies",
            "Answers the team saved for direct messages, with their placeholders.",
            |c: ToolCall, _: Nothing| async move { replies::list(&c.state.records, &c.org).await },
        ),
        McpTool::read(
            "list_mentions",
            "Posts and comments where somebody named or tagged the organization, 24 a page.",
            |c: ToolCall, a: MentionArgs| async move {
                let page = a.page.unwrap_or(1);
                mentions::list(&c.state.records, &c.org, &a.kind, a.everything, page).await
            },
        ),
        McpTool::read(
            "list_hashtags",
            "The hashtags somebody looked up, with the top posts of each.",
            |c: ToolCall, _: Nothing| async move { mentions::tags(&c.state.records, &c.org).await },
        ),
    ]
}

fn writes() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "sync_social_account",
            "Reads an account at its network now: profile, posts, comments, messages and mentions.",
            |c: ToolCall, a: AccountId| async move {
                api::sync(&c.state.records, &c.org, &a.account, &who(&c)).await
            },
        ),
        McpTool::read(
            "list_account_pages",
            "The Facebook or LinkedIn Pages the sign-in of a connected account may post as, and which one is chosen.",
            |c: ToolCall, a: AccountId| async move {
                let (records, by) = (&c.state.records, &c.actor.email);
                super::accounts::pages(records, &c.org, &a.account, by).await
            },
        ),
        McpTool::write(
            "choose_account_page",
            "The connected account posts as another Page of its sign-in from now on, everywhere in the organization.",
            |c: ToolCall, a: PageArgs| async move {
                let (records, by) = (&c.state.records, &c.actor.email);
                super::accounts::choose(records, &c.org, &a.account, &a.page, by).await
            },
        )
        .confirmed(),
        McpTool::write(
            "reply_to_comment",
            "Answers a comment at its network, under the post or in a direct message to its author.",
            my_comment,
        )
        .confirmed(),
        McpTool::write(
            "moderate_comment",
            "Hides a comment at its network, shows it again, or deletes it there for good.",
            |c: ToolCall, a: ModerateArgs| async move {
                let (records, who) = (&c.state.records, who(&c));
                let done = comments::moderate(records, &c.org, &a.comment_id, &a.action, &who);
                Ok(done.await?.json())
            },
        )
        .confirmed(),
        McpTool::write(
            "update_comments",
            "Closes, opens, gives away or flags up to 100 messages of the inbox at once. Nothing goes to a network.",
            |c: ToolCall, a: Batch| async move {
                comments::batch(&c.state.records, &c.org, &a, &c.actor.email).await
            },
        ),
        McpTool::write(
            "read_comments_with_ai",
            "AI reads comments and writes sentiment, urgency, lead, flag and a suggested answer on their records. Sends nothing.",
            |c: ToolCall, a: ReadArgs| async move {
                triage::by_hand(&c.state.records, &c.org, &a.comment_ids, &c.actor.email).await
            },
        ),
        McpTool::write(
            "save_social_automation",
            "Changes what goes out without a person. Send every setting with the `version` get_social_automation gave.",
            |c: ToolCall, a: Automation| async move {
                automation::store(&c.state.records, &c.org, a, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "save_auto_reply_rule",
            "Adds or changes a keyword rule. It works only while rules are switched on in the automation settings.",
            |c: ToolCall, a: RuleArgs| async move {
                let (records, by) = (&c.state.records, &c.actor.email);
                rules::store(records, &c.org, a.id.as_deref(), None, a.rule, by).await
            },
        )
        .confirmed(),
        McpTool::write(
            "remove_auto_reply_rule",
            "Removes a keyword rule.",
            |c: ToolCall, a: ById| async move {
                rules::remove(&c.state.records, &c.org, &a.id).await
            },
        )
        .confirmed(),
        McpTool::write(
            "decide_automatic_answer",
            "Sends an automatic answer that waits for a person, perhaps with other words, or drops it.",
            |c: ToolCall, a: DecideArgs| async move {
                let (records, who) = (&c.state.records, who(&c));
                queue::decide(records, &c.org, &a.id, a.yes, a.text.as_deref(), &who).await
            },
        )
        .confirmed(),
        McpTool::write(
            "send_chat_message",
            "Sends a direct message, a picture or both into a chat. Networks take one within 24 hours of the person's last message.",
            |c: ToolCall, a: SendArgs| async move {
                let origin = c.state.cfg.public_origin.trim_end_matches('/');
                let (records, who) = (&c.state.records, who(&c));
                chats::send(records, &c.org, origin, &a.chat_id, &a.message, &who).await
            },
        )
        .confirmed(),
        McpTool::write(
            "update_chat",
            "Marks a chat read, closes or opens it, gives it to somebody, sets how good a lead it is stops automatic messages, or pauses AI in it and lets it go on. Sends nothing.",
            |c: ToolCall, a: ChangeArgs| async move {
                chats::update(&c.state.records, &c.org, &a.chat_id, &a.change).await
            },
        ),
        McpTool::write(
            "draft_chat_replies",
            "AI reads a chat and gives two or three answers to choose from, and how good a lead the person is. Sends nothing.",
            |c: ToolCall, a: DraftArgs| async move {
                let (records, by) = (&c.state.records, &c.actor.email);
                chats::draft(records, &c.org, &a.chat_id, &a.hint, &a.language, by).await
            },
        ),
        McpTool::write(
            "judge_chat",
            "AI reads a chat: a score from 0 to 100, mood, what the person needs, and the name, email and phone they wrote. Sends nothing.",
            |c: ToolCall, a: ChatId| async move {
                people::judge(&c.state.records, &c.org, &a.chat_id, &c.actor.email).await
            },
        ),
        McpTool::write(
            "keep_chat_person",
            "Makes the person of a chat a contact, or ties the chat to a contact that is there; with pass_on the CRM hears of them.",
            |c: ToolCall, a: KeepArgs| async move {
                let (records, by) = (&c.state.records, &c.actor.email);
                people::keep(records, &c.org, &a.chat_id, &a.person, by).await
            },
        )
        .confirmed(),
        McpTool::write(
            "review_chats",
            "AI reads the direct messages of some days: an overview, hot and missed leads, complaints, common questions and what to do next. Sends nothing.",
            |c: ToolCall, a: Period| async move {
                review::write(&c.state.records, &c.org, &a, &c.actor.email).await
            },
        ),
        McpTool::write(
            "remove_chat_review",
            "Removes a review of direct messages.",
            |c: ToolCall, a: ById| async move {
                review::remove(&c.state.records, &c.org, &a.id).await
            },
        )
        .confirmed(),
        McpTool::write(
            "save_saved_reply",
            "Adds or changes a saved reply.",
            |c: ToolCall, a: SavedArgs| async move {
                let (records, by) = (&c.state.records, &c.actor.email);
                replies::store(records, &c.org, a.id.as_deref(), None, a.reply, by).await
            },
        ),
        McpTool::write(
            "remove_saved_reply",
            "Removes a saved reply.",
            |c: ToolCall, a: ById| async move {
                replies::remove(&c.state.records, &c.org, &a.id).await
            },
        )
        .confirmed(),
        McpTool::write(
            "mark_mention",
            "Marks a mention as dealt with, or puts it back on the list.",
            |c: ToolCall, a: MarkArgs| async move {
                mentions::mark(&c.state.records, &c.org, &a.id, a.done).await
            },
        ),
        McpTool::write(
            "look_up_hashtag",
            "Asks Instagram for the top posts of a hashtag; list_hashtags has them a moment later. 30 different ones in seven days.",
            |c: ToolCall, a: LookArgs| async move {
                mentions::look(&c.state.records, &c.org, &a.tag, &a.account, &who(&c)).await
            },
        ),
    ]
}
