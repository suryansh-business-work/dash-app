//! The social accounts as Integrations knows them and their newest posts. Each is joined with its record of the
//! `channels` module, which gets the real figures: follower growth, reports and reminders read them there.

use super::{SYSTEM, at, cut, keep, plain, web};
use crate::common::{every, fields, live, opt, refuse, s};
use crate::reels::made::LINE;
use crate::store::{self, Kept, Row, key};
use crate::util::{day_key, instant, parse_instant};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const ACCOUNTS: &str = "_social_accounts";
pub const POSTS: &str = "_social_posts";

/// What the network and the permissions of the connection allow.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Can {
    pub reply: bool,
    pub hide: bool,
    pub remove: bool,
    pub message: bool,
    pub private: bool,
    pub mentions: bool,
    pub hashtags: bool,
}

/// How its webhooks do; the log of every call is in Integrations.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hooks {
    /// The network can call at all.
    pub possible: bool,
    /// An address was made for it.
    pub address: bool,
    /// Its calls are signed with a secret we know.
    pub signed: bool,
    pub last_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Account {
    /// The connection's id in Integrations.
    pub connection: String,
    pub network: String,
    pub name: String,
    pub handle: String,
    pub url: String,
    pub picture: String,
    pub followers: Option<i64>,
    pub posts: Option<i64>,
    /// connected, reconnect, error or off.
    pub status: String,
    pub error: String,
    /// What the connection is called in Integrations.
    pub label: String,
    pub can: Can,
    pub webhooks: Hooks,
    pub expires: Option<String>,
    /// When its figures were read last.
    pub synced: Option<i64>,
    /// How new this news is.
    pub told: i64,
    /// Its record of the `channels` module.
    pub channel: Option<String>,
}

impl Kept for Account {
    const COLL: &'static str = ACCOUNTS;
    const GONE: &'static str = "This account is not connected in Integrations.";
}

impl Account {
    pub fn title(&self) -> &str {
        [&self.name, &self.handle, &self.label]
            .into_iter()
            .find(|t| !t.is_empty())
            .map_or("This account", String::as_str)
    }

    /// May something be done there now?
    pub fn ready(&self, kind: &str) -> bool {
        self.status == "connected"
            && match kind {
                "reply" => self.can.reply,
                "hide" | "unhide" => self.can.hide,
                "delete" => self.can.remove,
                "message" => self.can.message,
                "private-reply" => self.can.private,
                "hashtag" => self.can.hashtags,
                _ => true,
            }
    }
}

pub async fn of(records: &Records, org: &str, connection: &str) -> ApiResult<Row<Account>> {
    store::get(records, org, &key(org, connection)).await
}

pub async fn all(records: &Records, org: &str) -> ApiResult<Vec<Row<Account>>> {
    let mut rows = store::find::<Account>(records, org, doc! {}).await?;
    rows.sort_by_key(|r| (r.data.network.clone(), r.data.title().to_lowercase()));
    Ok(rows)
}

fn heard(old: Account, v: &Value, told: i64) -> Account {
    let mut a = Account {
        network: s(&v["network"]),
        status: s(&v["status"]),
        error: cut(&s(&v["error"]), 500),
        label: s(&v["label"]),
        can: serde_json::from_value(v["can"].clone()).unwrap_or_default(),
        webhooks: serde_json::from_value(v["webhooks"].clone()).unwrap_or_default(),
        expires: opt(&v["expiresAt"]),
        told,
        ..old
    };
    if a.status == "connected" {
        a.name = s(&v["name"]);
        a.handle = s(&v["handle"]);
        a.url = web(&v["url"]).unwrap_or_default();
        a.picture = web(&v["picture"]).unwrap_or_default();
        a.followers = v["followers"].as_i64().or(a.followers);
        a.posts = v["posts"].as_i64().or(a.posts);
        a.synced = Some(told);
    }
    a
}

pub async fn on_account(records: &Records, org: &str, v: &Value) -> ApiResult<()> {
    let connection = s(&v["connection"]);
    if connection.is_empty() {
        return Ok(());
    }
    let told = at(&v["at"]);
    let first = Account {
        connection: connection.clone(),
        ..Account::default()
    };
    store::once(records, org, &connection, first, SYSTEM).await?;
    let mut row = of(records, org, &connection).await?;
    if row.data.told > told {
        return Ok(());
    }
    row.data = heard(row.data, v, told);
    if row.data.status != "off" {
        let others = all(records, org).await?;
        let taken: Vec<&str> = others
            .iter()
            .filter(|o| o.id != row.id)
            .filter_map(|o| o.data.channel.as_deref())
            .collect();
        row.data.channel = channel(records, org, &row.data, &taken, v).await?;
    }
    store::put(records, &row).await?;
    Ok(())
}

/// The account's record: the one it has, one somebody wrote by hand for it, or a new one.
async fn channel(
    records: &Records,
    org: &str,
    a: &Account,
    taken: &[&str],
    v: &Value,
) -> ApiResult<Option<String>> {
    let known = every(records, org, "channels").await?;
    let is = |c: &RecordView, k: &str| s(c.values.get(k).unwrap_or(&Value::Null));
    let same = |c: &&RecordView| {
        // Somebody who writes "Acme YouTube" means the account Acme there.
        let name = plain(&is(c, "name"));
        let short = name.strip_suffix(&a.network).map_or("", str::trim_end);
        is(c, "network") == a.network
            && !taken.contains(&c.id.as_str())
            && [&a.handle, &a.name]
                .into_iter()
                .filter(|x| !x.is_empty())
                .map(|x| plain(x))
                .any(|x| plain(&is(c, "handle")) == x || name == x || short == x)
    };
    let mine = known
        .iter()
        .find(|c| a.channel.as_deref() == Some(&c.id))
        .or_else(|| known.iter().find(same));
    let expires = a.expires.as_deref().and_then(parse_instant);
    let error = Some(&a.error).filter(|e| !e.is_empty());
    let mut set = Map::new();
    let mut put = |k: &str, x: Value| set.insert(k.to_owned(), x);
    put("status", json!(a.status));
    put("lastError", json!(error));
    put("tokenExpires", json!(expires.map(|t| day_key(t, 0))));
    if a.status == "connected" {
        put("lastSynced", json!(instant(a.told)));
        for (field, from) in [
            ("followers", "followers"),
            ("following", "following"),
            ("postsCount", "posts"),
        ] {
            if let Some(n) = v[from].as_i64() {
                put(field, json!(n));
            }
        }
        if !a.url.is_empty() {
            put("profileUrl", json!(a.url));
        }
        if !a.handle.is_empty() {
            put("handle", json!(cut(&a.handle, 500)));
        }
    }
    if let Some(c) = mine {
        keep(records, org, "channels", &c.id, &set, SYSTEM).await?;
        return Ok(Some(c.id.clone()));
    }
    // One that never worked is no account of the business yet.
    if a.status != "connected" {
        return Ok(None);
    }
    let title = cut(a.title(), 400);
    let names = [
        title.clone(),
        format!("{title} ({})", a.network),
        format!("{title} ({} {})", a.network, a.connection),
    ];
    let used = |n: &&String| known.iter().any(|c| is(c, "name").eq_ignore_ascii_case(n));
    let name = names.iter().find(|n| !used(n)).unwrap_or(&names[2]);
    set.insert("name".into(), json!(name));
    set.insert("type".into(), json!("social"));
    set.insert("network".into(), json!(a.network));
    let by = Actor::person(SYSTEM);
    let made = records.create(org, "channels", &set, None, &by).await?;
    Ok(Some(made.id))
}

// ---- Pages ----

/// A connection at Facebook or LinkedIn, whose sign-in may reach several Pages.
async fn with_pages(records: &Records, org: &str, connection: &str) -> ApiResult<Row<Account>> {
    let row = of(records, org, connection).await?;
    if ["facebook", "linkedin"].contains(&row.data.network.as_str()) {
        Ok(row)
    } else {
        Err(refuse(
            "Only a Facebook or LinkedIn connection has Pages to choose from.",
        ))
    }
}

/// The Pages the connection may post as: `{ pages: [{ id, name, chosen }] }`. Integrations asks the network.
pub async fn pages(records: &Records, org: &str, connection: &str, by: &str) -> ApiResult<Value> {
    with_pages(records, org, connection).await?;
    let ask = LINE.ask(records, org, "social.pages", connection, json!({}), by);
    Ok(ask.await?)
}

/// The connection posts as another Page from now on, and that Page is read as an account of its own.
pub async fn choose(
    records: &Records,
    org: &str,
    connection: &str,
    page: &str,
    by: &str,
) -> ApiResult<Value> {
    let page = page.trim();
    if page.is_empty() || page.len() > 100 {
        return Err(fields(&[("page", "Pick a Page")]));
    }
    let row = with_pages(records, org, connection).await?;
    let args = json!({ "page": page });
    let ask = LINE.ask(records, org, "social.choose-page", connection, args, by);
    let said = ask.await?;
    let name = s(&said["name"]);
    let with = |a: &mut Account| {
        if a.name != name {
            // The figures and the record of the Page before are not this one's.
            a.name.clone_from(&name);
            a.handle.clear();
            a.url.clear();
            a.picture.clear();
            (a.followers, a.posts, a.synced, a.channel) = (None, None, None, None);
        }
    };
    let row = store::change::<Account>(records, org, &row.id, with).await?;
    Ok(row.json())
}

// ---- Posts ----

/// A post as it stands at its network.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Post {
    pub connection: String,
    pub network: String,
    pub post: String,
    pub text: String,
    pub url: String,
    pub picture: String,
    pub at: i64,
    pub likes: Option<i64>,
    pub comments: Option<i64>,
    pub shares: Option<i64>,
    pub views: Option<i64>,
    /// The `posts` record it was published from.
    pub record: Option<String>,
}

impl Kept for Post {
    const COLL: &'static str = POSTS;
    const GONE: &'static str = "That post was not read.";
}

pub async fn post(
    records: &Records,
    org: &str,
    connection: &str,
    post: &str,
) -> ApiResult<Option<Post>> {
    let id = key(org, &format!("{connection}:{post}"));
    Ok(store::seek::<Post>(records, org, &id)
        .await?
        .map(|p| p.data))
}

pub async fn on_posts(records: &Records, org: &str, v: &Value) -> ApiResult<()> {
    for p in v["posts"].as_array().into_iter().flatten() {
        let post = Post {
            connection: s(&v["connection"]),
            network: s(&v["network"]),
            post: s(&p["id"]),
            text: cut(&s(&p["text"]), 5000),
            url: web(&p["url"]).unwrap_or_default(),
            picture: web(&p["picture"]).unwrap_or_default(),
            at: at(&p["at"]),
            likes: p["likes"].as_i64(),
            comments: p["comments"].as_i64(),
            shares: p["shares"].as_i64(),
            views: p["views"].as_i64(),
            record: opt(&p["record"]),
        };
        if post.post.is_empty() {
            continue;
        }
        let about = format!("{}:{}", post.connection, post.post);
        let new = store::once(records, org, &about, post.clone(), SYSTEM).await?;
        if new.is_none() {
            let id = key(org, &about);
            store::change::<Post>(records, org, &id, |d| d.clone_from(&post)).await?;
        }
        figures(records, org, &post).await?;
    }
    Ok(())
}

/// The figures of a post this portal published, on its record.
async fn figures(records: &Records, org: &str, p: &Post) -> ApiResult<()> {
    let Some(id) = &p.record else { return Ok(()) };
    let Ok(record) = live(records, org, "posts", id).await else {
        return Ok(());
    };
    let mut set = Map::new();
    for (field, n) in [
        ("likes", p.likes),
        ("comments", p.comments),
        ("shares", p.shares),
        ("views", p.views),
    ] {
        if n.is_some() && n != crate::util::int(&record.values, field) {
            set.insert(field.into(), json!(n));
        }
    }
    if !set.is_empty() {
        keep(records, org, "posts", id, &set, SYSTEM).await?;
    }
    Ok(())
}

/// The newest posts of one account, with what people did with them.
pub async fn newest(records: &Records, org: &str, connection: &str) -> ApiResult<Value> {
    of(records, org, connection).await?;
    let filter = doc! { "data.connection": connection };
    let rows = store::some::<Post>(records, org, filter, doc! { "data.at": -1 }, 0, 50).await?;
    Ok(json!({ "posts": rows.iter().map(Row::json).collect::<Vec<_>>() }))
}

/// Everything its network tells about one post, asked for now: figures, days, places, ages and where people found it.
pub async fn insights(
    records: &Records,
    org: &str,
    connection: &str,
    post: &str,
    by: &str,
) -> ApiResult<Value> {
    of(records, org, connection).await?;
    let args = json!({ "post": post });
    let ask = LINE.ask(records, org, "social.insights", connection, args, by);
    Ok(ask.await?)
}

/// The same for a post this portal published, by its record.
pub async fn insights_of(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    live(records, org, "posts", id).await?;
    let which = doc! { "data.record": id };
    let rows = store::some::<Post>(records, org, which, doc! { "data.at": -1 }, 0, 1).await?;
    let Some(p) = rows.first().map(|r| &r.data) else {
        return Err(refuse(
            "This post was not read at its network yet. Set \"Read figures and comments\" of the account's connection to yes in Integrations, and look again in 15 minutes.",
        ));
    };
    insights(records, org, &p.connection, &p.post, by).await
}

/// What people did with a set of posts.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Sum {
    posts: i64,
    likes: i64,
    comments: i64,
    shares: i64,
    views: i64,
}

impl Sum {
    fn add(&mut self, p: &Post) {
        self.posts += 1;
        self.likes += p.likes.unwrap_or(0);
        self.comments += p.comments.unwrap_or(0);
        self.shares += p.shares.unwrap_or(0);
        self.views += p.views.unwrap_or(0);
    }
}

/// How many posts are listed.
const SHOWN: usize = 50;

/// The likes, comments, shares and views of every post that was read, in all and by account, with the newest posts
/// and those people liked most. A network hands out its latest 25 posts, so older ones keep their last figures.
pub async fn totals(records: &Records, org: &str) -> ApiResult<Value> {
    let mut posts = store::find::<Post>(records, org, doc! {}).await?;
    posts.sort_by_key(|p| std::cmp::Reverse(p.data.at));
    let mut total = Sum::default();
    let mut followers = 0;
    let mut accounts = Vec::new();
    for a in all(records, org).await? {
        let a = a.data;
        let mut sum = Sum::default();
        for p in posts.iter().filter(|p| p.data.connection == a.connection) {
            sum.add(&p.data);
            total.add(&p.data);
        }
        followers += a.followers.unwrap_or(0);
        accounts.push(
            json!({ "connection": a.connection, "network": a.network, "name": a.title(),
            "followers": a.followers, "sum": sum }),
        );
    }
    // Posts of an account that was taken away are history, not part of what the organization has now.
    let here: Vec<&str> = accounts
        .iter()
        .filter_map(|a| a["connection"].as_str())
        .collect();
    posts.retain(|p| here.contains(&p.data.connection.as_str()));
    let newest: Vec<Value> = posts.iter().take(SHOWN).map(Row::json).collect();
    posts.sort_by_key(|p| std::cmp::Reverse(p.data.likes.unwrap_or(0)));
    let top: Vec<Value> = posts.iter().take(10).map(Row::json).collect();
    let boost = super::ads::spent(records, org).await?;
    Ok(
        json!({ "total": total, "followers": followers, "accounts": accounts, "newest": newest, "top": top, "boost": boost }),
    )
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    Ok(all(records, org).await?.iter().map(Row::json).collect())
}
