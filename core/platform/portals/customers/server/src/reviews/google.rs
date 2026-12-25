//! The places' Google Business Profile. This portal holds no Google key: it asks Integrations
//! (`customers.connection-requests.created`), which keeps the connection and answers.

use super::Found;
use crate::kit::{Get, conflict, find, invalid, ms, must, now_ms, patch, stamp, vals};
use portal_engine::asks::{HEARD, Line};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Value, json};

pub const LINE: Line = Line {
    portal: "customers",
    table: "_customers_connection_requests",
    fallback: "Google could not be reached.",
};
/// Pages of 50 reviews that are read of a place at once.
const PAGES: usize = 20;
/// What a review of Google is known by here.
const KEY: &str = "google:";

/// Keeps Integrations' answer to a question of this portal. False for every other event.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<bool, String> {
    if ev.kind != HEARD {
        return Ok(false);
    }
    LINE.heard(records, ev).await?;
    Ok(true)
}

/// The places of the connected Google account, to choose from.
pub async fn locations(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    Ok(LINE
        .ask(records, org, "googlebusiness.locations", "", json!({}), by)
        .await?)
}

/// Ties a place to one of Google's (or lets go of it, when `location` is empty) and reads its reviews.
pub async fn connect(
    records: &Records,
    org: &str,
    id: &str,
    location: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    let place = must(records, org, "places", id).await?;
    if location.is_empty() {
        let v = json!({ "googleLocation": null, "googleName": null, "readAt": null, "readProblem": null });
        return patch(records, org, "places", id, &vals(v), who).await;
    }
    let all = locations(records, org, &who.email).await?;
    let mut all = all["locations"].as_array().into_iter().flatten();
    let one = all
        .find(|l| l["location"] == location)
        .ok_or_else(|| invalid("location", "Choose from the list."))?;
    let taken = find(
        records,
        org,
        "places",
        json!({ "googleLocation": location }),
    )
    .await?;
    if let Some(other) = taken.iter().find(|p| p.id != id) {
        return Err(conflict(format!(
            "{} has this Google place already.",
            other.s("name")
        )));
    }
    let mut v =
        json!({ "googleLocation": location, "googleName": one["name"], "readProblem": null });
    // What Google says of its own page is right; what it leaves out stays as the team wrote it.
    for (key, said) in [
        ("googlePlace", &one["placeId"]),
        ("reviewLink", &one["reviewLink"]),
    ] {
        let said = said
            .as_str()
            .filter(|s| key != "reviewLink" || super::owned_by_google(s));
        if let Some(s) = said.filter(|s| !s.is_empty()) {
            v[key] = json!(s);
        }
    }
    let place = patch(records, org, "places", &place.id, &vals(v), who).await?;
    read(records, org, &place, who).await?;
    must(records, org, "places", id).await
}

fn found(place: &str, r: &Value) -> Option<Found> {
    let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let at = |v: &Value| ms(v.as_str()?);
    let name = word(&r["review"]);
    let reply = &r["reply"];
    Some(Found {
        place: place.to_owned(),
        author: word(&r["author"]),
        stars: u32::try_from(r["stars"].as_u64()?).ok()?,
        text: word(&r["text"]),
        at: at(&r["at"]).or_else(|| at(&r["changedAt"]))?,
        origin: "google",
        key: (!name.is_empty()).then(|| format!("{KEY}{name}"))?,
        reply: reply.is_object().then(|| {
            (
                word(&reply["text"]),
                at(&reply["at"]).unwrap_or_else(now_ms),
            )
        }),
    })
}

async fn pages(records: &Records, org: &str, place: &RecordView, who: &Actor) -> ApiResult<usize> {
    let (mut page, mut changed) = (String::new(), 0);
    for _ in 0..PAGES {
        let args = json!({ "location": place.s("googleLocation"), "pageToken": page });
        let said = LINE
            .ask(records, org, "googlebusiness.reviews", "", args, &who.email)
            .await?;
        let all = said["reviews"].as_array().into_iter().flatten();
        let all: Vec<Found> = all.filter_map(|r| found(&place.id, r)).collect();
        let n = super::keep_all(records, org, &all, who).await?;
        changed += n;
        page = said["nextPageToken"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        // The ones that changed last come first, so after a page without news there is none.
        if n == 0 || page.is_empty() {
            break;
        }
    }
    Ok(changed)
}

/// Reads what is new about a place; the place says when it was read and what went wrong. How many reviews were new or changed.
pub async fn read(
    records: &Records,
    org: &str,
    place: &RecordView,
    who: &Actor,
) -> ApiResult<usize> {
    if place.s("googleLocation").is_empty() {
        return Err(conflict("Connect this place to Google first."));
    }
    let said = pages(records, org, place, who).await;
    let v = match &said {
        Ok(_) => json!({ "readAt": stamp(now_ms()), "readProblem": null }),
        Err(e) => json!({ "readProblem": e.message }),
    };
    patch(records, org, "places", &place.id, &vals(v), who).await?;
    said
}

/// Every place that is tied to Google. The first that cannot be read ends the round: the others would fail the same way.
pub async fn read_all(records: &Records, org: &str, who: &Actor) -> ApiResult<()> {
    let tied = json!({ "googleLocation": { "$gt": "" } });
    for place in find(records, org, "places", tied).await? {
        if let Err(e) = read(records, org, &place, who).await {
            tracing::warn!(org, error = %e.message, "reading Google reviews");
            break;
        }
    }
    Ok(())
}

/// Puts the business's answer under a review on Google.
pub async fn reply(
    records: &Records,
    org: &str,
    r: &RecordView,
    words: &str,
    by: &str,
) -> ApiResult<()> {
    let name = r
        .s("key")
        .strip_prefix(KEY)
        .ok_or_else(|| ApiError::not_found("This review is not on Google."))?;
    let args = json!({ "review": name, "text": words });
    LINE.ask(records, org, "googlebusiness.reply", "", args, by)
        .await?;
    Ok(())
}
