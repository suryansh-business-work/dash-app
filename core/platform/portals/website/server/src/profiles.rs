//! The organization's social accounts, for the live block that links to them. Marketing keeps the accounts; this portal
//! keeps the profile link of each active one from its events.

use mongodb::bson::{Document, doc};
use mongodb::options::UpdateOptions;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::mail::escape;
use portal_engine::records::Records;
use std::fmt::Write as _;

pub const EVENTS: &str = "marketing.channels.*";
const KEPT: &str = "website_profiles";
/// The networks as people know them, in the order they are shown; any other account goes by its own name.
const NETWORKS: [(&str, &str); 6] = [
    ("instagram", "Instagram"),
    ("facebook", "Facebook"),
    ("youtube", "YouTube"),
    ("linkedin", "LinkedIn"),
    ("x", "X"),
    ("threads", "Threads"),
];
/// The most links one block shows.
const MOST: usize = 24;

/// Keeps the link of an account, or drops it when the account is off, deleted or has none.
pub async fn keep(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(action) = ev.kind.strip_prefix("marketing.channels.") else {
        return Ok(());
    };
    let Some(id) = ev.data["id"].as_str().filter(|i| !i.is_empty()) else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let said = |key: &str| v[key].as_str().unwrap_or_default().trim();
    let coll = records.db.collection::<Document>(KEPT);
    let one = doc! { "_id": format!("{}:{id}", ev.org_id) };
    let shown = action != "deleted" && v["active"] != false;
    let url = Some(said("profileUrl")).filter(|u| shown && u.starts_with("https://"));
    let done = if let Some(url) = url {
        let set = doc! {
            "orgId": &ev.org_id, "url": url, "network": said("network"), "name": said("name"),
        };
        coll.update_one(one, doc! { "$set": set })
            .with_options(UpdateOptions::builder().upsert(true).build())
            .await
            .map(|_| ())
    } else {
        coll.delete_one(one).await.map(|_| ())
    };
    done.map_err(|e| e.to_string())
}

/// The links, or None when there are none. An account goes by its network; two of one network go by their names, and
/// so does every account with `names`.
pub async fn draw(records: &Records, org: &str, names: bool) -> ApiResult<Option<String>> {
    let mut cursor = records
        .db
        .collection::<Document>(KEPT)
        .find(doc! { "orgId": org })
        .await?;
    let mut all: Vec<(usize, String, String)> = Vec::new();
    while cursor.advance().await? {
        let d = cursor.deserialize_current()?;
        let said = |key: &str| d.get_str(key).unwrap_or_default().to_owned();
        let network = said("network");
        let place = NETWORKS.iter().position(|(k, _)| *k == network);
        all.push((place.unwrap_or(NETWORKS.len()), said("name"), said("url")));
    }
    all.sort();
    let mut out = String::new();
    for (place, name, url) in all.iter().take(MOST) {
        let alone = all.iter().filter(|(p, ..)| p == place).count() == 1;
        let label = match NETWORKS.get(*place) {
            Some((_, network)) if alone && !names => (*network).to_owned(),
            Some((_, network)) => format!("{network}: {name}"),
            None => name.clone(),
        };
        let _ = write!(
            out,
            "<li><a href=\"{}\" target=\"_blank\" rel=\"me noopener noreferrer\">{}</a></li>",
            escape(url),
            escape(&label)
        );
    }
    Ok((!out.is_empty()).then(|| format!("<ul class=\"cms-tags cms-profiles\">{out}</ul>")))
}
