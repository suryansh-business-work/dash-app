//! Where people name the organization, and the top posts of hashtags it looks at.

use super::accounts::{self, Account};
use super::queue::{self, Action};
use super::{DAY, SYSTEM, at, cut, web};
use crate::common::{Viewer, conflict, fields, refuse, s};
use crate::store::{self, Kept, Row, key};
use crate::util::now_ms;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MENTIONS: &str = "_social_mentions";
const TAGS: &str = "_social_hashtags";
/// Instagram looks up 30 different hashtags for one account in seven days.
const TAGS_A_WEEK: i64 = 30;
pub const PAGE: i64 = 24;

/// A post or comment where somebody named or tagged the organization; also a found post of a hashtag.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Mention {
    pub connection: String,
    pub network: String,
    /// mention or tagged.
    pub kind: String,
    pub text: String,
    pub author: String,
    pub url: String,
    pub picture: String,
    pub likes: Option<i64>,
    pub comments: Option<i64>,
    pub at: i64,
    /// Somebody looked at it.
    pub done: bool,
}

impl Kept for Mention {
    const COLL: &'static str = MENTIONS;
    const GONE: &'static str = "This mention is not here any more.";
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hashtag {
    pub connection: String,
    pub tag: String,
    /// asking, ready or failed.
    pub state: String,
    pub error: String,
    pub asked: i64,
    pub posts: Vec<Mention>,
}

impl Kept for Hashtag {
    const COLL: &'static str = TAGS;
    const GONE: &'static str = "Nobody looked this hashtag up.";
}

fn read(v: &Value, network: &str, connection: &str) -> Mention {
    Mention {
        connection: connection.to_owned(),
        network: network.to_owned(),
        kind: s(&v["kind"]),
        text: cut(&s(&v["text"]), 2000),
        author: cut(&s(&v["author"]), 200),
        url: web(&v["url"]).unwrap_or_default(),
        picture: web(&v["picture"]).unwrap_or_default(),
        likes: v["likes"].as_i64(),
        comments: v["comments"].as_i64(),
        at: at(&v["at"]),
        done: false,
    }
}

pub async fn on_mention(records: &Records, org: &str, v: &Value) -> ApiResult<()> {
    let (connection, id) = (s(&v["connection"]), s(&v["id"]));
    if !connection.is_empty() && !id.is_empty() {
        let m = read(v, &s(&v["network"]), &connection);
        store::once(records, org, &format!("{connection}:{id}"), m, SYSTEM).await?;
    }
    Ok(())
}

/// Mentions of one kind (all when empty), the open ones or all, newest first.
pub async fn list(
    records: &Records,
    org: &str,
    kind: &str,
    everything: bool,
    page: i64,
) -> ApiResult<Value> {
    let mut filter = doc! {};
    if !kind.is_empty() {
        filter.insert("data.kind", kind);
    }
    if !everything {
        filter.insert("data.done", false);
    }
    let total = store::count::<Mention>(records, org, filter.clone()).await?;
    let skip = u64::try_from((page.max(1) - 1) * PAGE).unwrap_or(0);
    let newest = doc! { "data.at": -1 };
    let rows = store::some::<Mention>(records, org, filter, newest, skip, PAGE).await?;
    Ok(
        json!({ "mentions": rows.iter().map(Row::json).collect::<Vec<_>>(), "total": total, "pageSize": PAGE,
        "accounts": accounts::list(records, org).await? }),
    )
}

pub async fn mark(records: &Records, org: &str, id: &str, done: bool) -> ApiResult<Value> {
    Ok(
        store::change::<Mention>(records, org, id, |m| m.done = done)
            .await?
            .json(),
    )
}

// ---- Hashtags ----

pub async fn tags(records: &Records, org: &str) -> ApiResult<Value> {
    let newest = doc! { "data.asked": -1 };
    let rows = store::some::<Hashtag>(records, org, doc! {}, newest, 0, 30).await?;
    Ok(json!({ "hashtags": rows.iter().map(Row::json).collect::<Vec<_>>() }))
}

/// Asks the network for the top posts of a hashtag; the answer comes into [`found`].
pub async fn look(
    records: &Records,
    org: &str,
    tag: &str,
    connection: &str,
    who: &Viewer,
) -> ApiResult<Value> {
    let tag = tag.trim().trim_start_matches('#').to_lowercase();
    let fine = (1..=100).contains(&tag.chars().count())
        && tag.chars().all(|c| c.is_alphanumeric() || c == '_');
    if !fine {
        return Err(fields(&[(
            "tag",
            "Write one hashtag, without spaces or signs",
        )]));
    }
    let able = accounts::all(records, org).await?;
    let mut able = able.iter().filter(|a| a.data.ready("hashtag"));
    let Some(a) = able.find(|a| connection.is_empty() || a.data.connection == connection) else {
        return Err(refuse(
            "Looking up hashtags needs a Facebook connection with \"Mentions and tags\" switched on in Integrations, \
             and an Instagram account linked to its page.",
        ));
    };
    ask(records, org, &a.data, &tag, who).await
}

async fn ask(
    records: &Records,
    org: &str,
    a: &Account,
    tag: &str,
    who: &Viewer,
) -> ApiResult<Value> {
    let now = now_ms();
    let about = format!("{}:{tag}", a.connection);
    let old = store::seek::<Hashtag>(records, org, &key(org, &about)).await?;
    if old.as_ref().is_some_and(|o| o.data.state == "asking") {
        return Err(conflict("This hashtag is being looked up already."));
    }
    let week = doc! { "data.connection": &a.connection, "data.asked": { "$gt": now - 7 * DAY } };
    let used = store::count::<Hashtag>(records, org, week).await?;
    if used >= TAGS_A_WEEK && old.is_none_or(|o| o.data.asked < now - 7 * DAY) {
        return Err(conflict(
            "The network looks up 30 different hashtags in seven days. Try again in some days.",
        ));
    }
    let first = Hashtag {
        connection: a.connection.clone(),
        tag: tag.to_owned(),
        ..Hashtag::default()
    };
    store::once(records, org, &about, first, &who.email).await?;
    let with = |h: &mut Hashtag| {
        h.state = "asking".into();
        h.error.clear();
        h.asked = now;
    };
    let row = store::change::<Hashtag>(records, org, &key(org, &about), with).await?;
    let a = Action {
        kind: "hashtag".into(),
        connection: a.connection.clone(),
        network: a.network.clone(),
        tag: tag.to_owned(),
        ..Action::default()
    };
    queue::go(records, org, a, &who.email).await?;
    Ok(row.json())
}

/// What came of a search; what was found before stays when it failed.
pub async fn found(
    records: &Records,
    row: &Row<Action>,
    good: bool,
    error: &str,
    v: &Value,
) -> ApiResult<()> {
    let a = &row.data;
    let posts = v["posts"].as_array().into_iter().flatten();
    let posts: Vec<Mention> = posts
        .take(50)
        .map(|p| read(p, "instagram", &a.connection))
        .collect();
    let id = key(&row.org, &format!("{}:{}", a.connection, a.tag));
    let with = |h: &mut Hashtag| {
        h.state = if good { "ready" } else { "failed" }.into();
        error.clone_into(&mut h.error);
        if good {
            h.posts.clone_from(&posts);
        }
    };
    store::change::<Hashtag>(records, &row.org, &id, with).await?;
    Ok(())
}
