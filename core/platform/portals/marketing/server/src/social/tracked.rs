//! Links in direct messages that say when they were opened: each address becomes a short link made for that one chat.

use super::cut;
use super::people::addresses;
use crate::api_links;
use crate::common::{fields, live};
use crate::store::{self, Kept, Row};
use crate::util::{int, text};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const LINKS: &str = "_social_links";
/// At most this many addresses of one message, and clicks shown for one link.
const MOST: usize = 5;
const SHOWN: usize = 50;

/// A short link that went into one chat.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sent {
    pub chat: String,
    pub link: String,
    pub url: String,
}

impl Kept for Sent {
    const COLL: &'static str = LINKS;
    const GONE: &'static str = "This link is not here any more.";
}

/// The message with every address made a short link of this chat's own.
pub async fn shorten(
    records: &Records,
    org: &str,
    origin: &str,
    (chat, person, network): (&str, &str, &str),
    words: &str,
    by: &str,
) -> ApiResult<String> {
    let ours = format!("{origin}/api/r/");
    let mut all: Vec<&str> = addresses(words).filter(|u| !u.starts_with(&ours)).collect();
    // The longest first, so an address that begins with another one is not cut in two.
    all.sort_by_key(|u| std::cmp::Reverse(u.len()));
    all.dedup();
    if all.len() > MOST {
        return Err(fields(&[("text", "Track at most 5 links in one message")]));
    }
    let mut out = words.to_owned();
    for url in all {
        let channel = if network == "x" { "x-twitter" } else { network };
        let label = cut(&format!("Message to {person}"), 120);
        let input = json!({ "label": label, "destination": url, "channel": channel, "medium": "messaging" });
        let made = api_links::make(records, org, &input, by).await;
        let link = made.map_err(|e| match &e.extra {
            Some((_, f)) if f["destination"].is_string() => {
                fields(&[("text", f["destination"].as_str().unwrap_or_default())])
            }
            _ => e,
        })?;
        let code = text(&link.values, "code").unwrap_or_default();
        let sent = Sent {
            chat: chat.to_owned(),
            link: link.id,
            url: url.to_owned(),
        };
        store::add(records, org, sent, by).await?;
        out = out.replace(url, &format!("{ours}{org}/{code}"));
    }
    Ok(out)
}

/// The links of a chat, newest first, with every time one was opened. A link is made for one person, so its clicks
/// are theirs (or of whoever they gave it to).
pub async fn of(records: &Records, org: &str, chat: &str) -> ApiResult<Vec<Value>> {
    let mine = doc! { "data.chat": chat };
    let rows = store::some::<Sent>(records, org, mine, doc! { "at": -1 }, 0, 50).await?;
    let mut out = Vec::new();
    for Row { at, by, data, .. } in rows {
        let Ok(link) = live(records, org, "links", &data.link).await else {
            continue;
        };
        let clicks = api_links::clicks_of(records, org, &data.link, 0).await?;
        let shown: Vec<Value> = clicks
            .iter()
            .take(SHOWN)
            .map(|c| json!({ "at": c.at, "device": c.device, "browser": c.browser, "country": c.country, "city": c.city }))
            .collect();
        out.push(json!({
            "link": data.link, "url": data.url, "code": text(&link.values, "code"), "sentAt": at, "by": by,
            "clicks": int(&link.values, "clicks").unwrap_or(0), "opened": shown,
        }));
    }
    Ok(out)
}
