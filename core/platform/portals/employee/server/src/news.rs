//! Announcements, as Communications publishes them. They are kept apart from the modules, because the module API would
//! show drafts and news for managers to everyone; here each person sees what is out and meant for them.

use crate::notices::{self, Notice};
use crate::rules::text;
use crate::store::{self, Me};
use crate::team;
use futures::TryStreamExt;
use mongodb::IndexModel;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const NEWS: &str = "_announcements";
pub const EVENTS: [&str; 3] = [
    "communications.announcements.created",
    "communications.announcements.updated",
    "communications.announcements.deleted",
];
/// What the page shows at most.
const SHOWN: i64 = 200;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct News {
    #[serde(rename = "_id")]
    key: String,
    org_id: String,
    id: String,
    pub title: String,
    body: Option<String>,
    audience: String,
    published: bool,
    /// YYYY-MM-DD; empty while it is a draft without a day.
    day: String,
    author: Option<String>,
    pinned: bool,
    /// What it is about (general, policy, event, reminder, urgent).
    #[serde(default)]
    category: Option<String>,
    /// YYYY-MM-DD, the last day it shows; empty while it has no end.
    #[serde(default)]
    expires: String,
}

/// What a category is called on the page.
fn category_label(category: &str) -> Option<&'static str> {
    match category {
        "policy" => Some("Policy"),
        "event" => Some("Event"),
        "reminder" => Some("Reminder"),
        "urgent" => Some("Urgent"),
        _ => None,
    }
}

impl News {
    pub fn view(&self) -> Value {
        json!({ "id": self.id, "title": self.title, "body": self.body, "date": self.day, "author": self.author,
            "pinned": self.pinned, "audience": self.audience,
            "category": self.category.as_deref().and_then(category_label), "until": self.expires })
    }

    fn is_out(&self, today: &str) -> bool {
        self.published
            && self.day.as_str() <= today
            && (self.expires.is_empty() || self.expires.as_str() >= today)
    }

    fn for_staff(&self) -> bool {
        matches!(self.audience.as_str(), "everyone" | "employees")
    }
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let by_day = IndexModel::builder()
        .keys(doc! { "orgId": 1, "day": -1 })
        .build();
    records
        .db
        .collection::<News>(NEWS)
        .create_index(by_day)
        .await
        .map(|_| ())
}

pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let all = records.db.collection::<News>(NEWS);
    let id = ev.data["id"].as_str().unwrap_or_default();
    let key = format!("{}|{id}", ev.org_id);
    if ev.kind == EVENTS[2] {
        all.delete_one(doc! { "_id": &key }).await?;
        return Ok(());
    }
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let published = text(v, "status").as_deref() == Some("published");
    let day = match text(v, "publishDate") {
        Some(day) => day,
        // Out from the day it was published here first, so that it grows old like the others.
        None if published => {
            let before = all
                .find_one(doc! { "_id": &key, "published": true })
                .await?;
            match before {
                Some(n) => n.day,
                None => store::today(records, &ev.org_id).await,
            }
        }
        None => String::new(),
    };
    let news = News {
        key,
        org_id: ev.org_id.clone(),
        id: id.to_owned(),
        title: text(v, "title").unwrap_or_default(),
        body: text(v, "body"),
        audience: text(v, "audience").unwrap_or_default(),
        published,
        day,
        author: text(v, "author"),
        pinned: v.get("pinned").and_then(Value::as_bool) == Some(true),
        category: text(v, "category"),
        expires: text(v, "expiresOn").unwrap_or_default(),
    };
    all.replace_one(doc! { "_id": &news.key }, &news)
        .upsert(true)
        .await?;
    announce(records, &ev.org_id).await
}

async fn out_now(records: &Records, org: &str) -> ApiResult<Vec<News>> {
    let today = store::today(records, org).await;
    let rows: Vec<News> = records
        .db
        .collection::<News>(NEWS)
        .find(doc! { "orgId": org, "published": true })
        .sort(doc! { "pinned": -1, "day": -1, "_id": 1 })
        .limit(SHOWN)
        .await?
        .try_collect()
        .await?;
    Ok(rows.into_iter().filter(|n| n.is_out(&today)).collect())
}

/// What is out and meant for this person, pinned first, then the newest.
pub async fn list(me: &Me<'_>) -> ApiResult<Vec<News>> {
    let leads = !team::own_reports(me).await?.is_empty();
    let mut all = out_now(me.records, me.org).await?;
    all.retain(|n| n.for_staff() || (leads && n.audience == "managers"));
    Ok(all)
}

/// Tells the people an announcement is for, once, when its day has come. Older news than a month is not told any more
/// (the keys that remember who was told are kept longer than that).
pub async fn announce(records: &Records, org: &str) -> ApiResult<()> {
    let today = store::today(records, org).await;
    let since = portal_engine::calendar::add_days(&today, -30);
    let mut fresh = out_now(records, org).await?;
    fresh.retain(|n| n.day > since);
    if fresh.is_empty() {
        return Ok(());
    }
    let profiles = store::every(records, org, "profiles").await?;
    let here: Vec<String> = profiles
        .iter()
        .filter(|p| !store::exited(p))
        .filter_map(|p| text(&p.values, "email"))
        .collect();
    for n in fresh {
        let to: Vec<String> = match n.audience.as_str() {
            "managers" => here
                .iter()
                .filter(|e| !store::reports_of(&profiles, e).is_empty())
                .cloned()
                .collect(),
            _ if n.for_staff() => here.clone(),
            _ => continue,
        };
        let notice = Notice {
            kind: "news",
            subject: n.title.clone(),
            text: format!("New announcement: {}", n.title),
            link: notices::link("employee", org, "announcements"),
        };
        notices::tell(records, org, &format!("news:{}", n.id), &to, &notice, 0).await?;
    }
    Ok(())
}

/// What the page and the tool show.
pub async fn page(me: &Me<'_>) -> ApiResult<Value> {
    let all = list(me).await?;
    Ok(json!({ "items": all.iter().map(News::view).collect::<Vec<_>>() }))
}
