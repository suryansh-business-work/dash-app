//! The note taker at the online meetings of bookings. It is the AI portal's: this portal asks it to join, hears what
//! came of it, and keeps a copy of the notes so that the team reads them on the booking and on one page. It never reads
//! the AI portal's data; a link opens the whole meeting there.
//!
//! What is asked follows from the booking: its link, its time and its name. Everybody booked for one event sits in one
//! meeting, so its notes belong to the event and show on each of its bookings. Visitors see nothing of this.

use crate::bookings::Booking;
use crate::change;
use crate::cx::{Cx, HOUR, Read, Values, bad, bson_of, iso, new_id, now, read, taken, values};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use mongodb::{Database, IndexModel};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const HEARD: [&str; 5] = [
    "ai.meetings.created",
    "ai.meetings.updated",
    "ai.meetings.deleted",
    "ai.meeting-notes.created",
    "ai.meeting-requests.answered",
];
const MEETINGS: &str = "bookings_meetings";
const ASKS: &str = "bookings_meeting_asks";
const KINDS: [&str; 5] = ["general", "sales", "standup", "interview", "support"];
const LANGUAGES: [&str; 5] = ["", "mixed", "auto", "hi", "en"];
/// How many meetings and requests one answer holds.
const SHOWN: i64 = 300;

/// What a meeting is about, in the Note Taker's words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct About {
    portal: String,
    /// `bookings` or `events`.
    module: String,
    id: String,
    label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Item {
    text: String,
    owner: String,
    due: String,
    done: bool,
    ticked_by: String,
}

/// The notes somebody read through in the Note Taker.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Notes {
    summary: String,
    decisions: Vec<String>,
    action_items: Vec<Item>,
    follow_ups: Vec<String>,
    blockers: Vec<String>,
    reviewed_by: String,
}

pub async fn indexes(db: &Database) -> mongodb::error::Result<()> {
    for coll in [MEETINGS, ASKS] {
        for keys in [
            doc! { "orgId": 1, "startsAt": -1 },
            doc! { "orgId": 1, "about.id": 1 },
        ] {
            let index = IndexModel::builder().keys(keys).build();
            db.collection::<Document>(coll).create_index(index).await?;
        }
    }
    Ok(())
}

fn key(cx: Cx<'_>, id: &str) -> String {
    format!("{}/{id}", cx.org)
}

fn about(b: &Booking) -> About {
    let v = &b.rec.v;
    let (module, id, label) = match v.s("event") {
        "" => (
            "bookings",
            b.rec.id.as_str(),
            format!("{} {}", v.s("number"), v.s("what")),
        ),
        event => ("events", event, v.s("what").to_owned()),
    };
    About {
        portal: "bookings".into(),
        module: module.into(),
        id: id.into(),
        label,
    }
}

// ---- What the Note Taker tells ----

pub async fn heard(cx: Cx<'_>, ev: &Envelope) -> ApiResult<()> {
    let id = ev.data["id"].as_str().unwrap_or_default();
    let v = values(ev.data["values"].clone());
    match ev.kind.as_str() {
        "ai.meetings.deleted" => {
            let one = doc! { "_id": key(cx, id) };
            cx.coll(MEETINGS).delete_one(one).await?;
        }
        "ai.meeting-requests.answered" => answered(cx, id, &v).await?,
        "ai.meeting-notes.created" => {
            let of = serde_json::from_value(v.get("link").cloned().unwrap_or_default());
            let notes = noted(cx, id, &v).await?;
            let mut set = doc! { "notes": bson_of(&notes)? };
            if let Some(title) = ev.data["title"].as_str() {
                set.insert("title", title);
            }
            keep(cx, id, &of.unwrap_or_default(), set).await?;
        }
        _ => {
            let of = About {
                portal: v.s("linkedPortal").into(),
                module: v.s("linkedModule").into(),
                id: v.s("linkedId").into(),
                label: v.s("linkedLabel").into(),
            };
            let set = doc! {
                "title": v.s("title"), "status": v.s("status"), "startsAt": v.s("scheduledAt"), "use": v.s("use"),
            };
            keep(cx, id, &of, set).await?;
        }
    }
    Ok(())
}

/// Keeps what came about a meeting of this portal. One that is about something else now is not ours any more.
async fn keep(cx: Cx<'_>, id: &str, of: &About, mut set: Document) -> ApiResult<()> {
    let one = doc! { "_id": key(cx, id) };
    let ours = of.portal == "bookings" && !of.id.is_empty() && !id.is_empty();
    if !ours {
        cx.coll(MEETINGS).delete_one(one).await?;
        return Ok(());
    }
    set.insert("orgId", cx.org);
    set.insert("id", id);
    set.insert("about", bson_of(of)?);
    let set = doc! { "$set": set };
    cx.coll(MEETINGS).update_one(one, set).upsert(true).await?;
    Ok(())
}

/// New notes. What the team ticked stays ticked where an action item still says the same.
async fn noted(cx: Cx<'_>, id: &str, v: &Values) -> ApiResult<Notes> {
    let said = serde_json::from_value(Value::Object(v.clone()));
    let mut notes: Notes = said.map_err(|e| ApiError::internal(&e))?;
    let one = doc! { "_id": key(cx, id) };
    let before = cx.coll(MEETINGS).find_one(one).await?;
    let before = before.as_ref().map(notes_of).transpose()?.flatten();
    let ticked = before.map_or_else(Vec::new, |n| n.action_items);
    for item in &mut notes.action_items {
        if let Some(b) = ticked.iter().find(|b| b.done && b.text == item.text) {
            *item = b.clone();
        }
    }
    Ok(notes)
}

async fn answered(cx: Cx<'_>, id: &str, v: &Values) -> ApiResult<()> {
    let id = match v.s("requestId") {
        "" => id,
        asked => asked,
    };
    let (state, error) = match (v.on("ok"), v.s("error")) {
        (true, _) => ("booked", ""),
        (_, "") => ("refused", "The note taker could not be sent."),
        (_, why) => ("refused", why),
    };
    let open = doc! { "_id": key(cx, id), "state": "sent" };
    let set = doc! { "$set": { "state": state, "error": error, "meeting": v.s("meetingId") } };
    cx.coll(ASKS).update_one(open, set).await?;
    Ok(())
}

// ---- What the team reads ----

fn notes_of(m: &Document) -> ApiResult<Option<Notes>> {
    m.get_document("notes").ok().map(read).transpose()
}

fn text<'a>(d: &'a Document, field: &str) -> &'a str {
    d.get_str(field).unwrap_or_default()
}

/// The whole meeting in the Note Taker.
fn whole(cx: Cx<'_>, id: &str) -> Value {
    if id.is_empty() {
        return Value::Null;
    }
    json!(format!(
        "{}/o/{}/notetaker?meeting={id}",
        portal_url("ai"),
        cx.org
    ))
}

fn about_json(d: &Document) -> ApiResult<Value> {
    let of: About = d
        .get_document("about")
        .map_or_else(|_| Ok(About::default()), read)?;
    Ok(json!({ "module": of.module, "id": of.id, "label": of.label }))
}

fn row(cx: Cx<'_>, m: &Document) -> ApiResult<Value> {
    let notes = notes_of(m)?;
    let open = notes
        .as_ref()
        .map_or(0, |n| n.action_items.iter().filter(|i| !i.done).count());
    let id = text(m, "id");
    let status = Some(text(m, "status")).filter(|s| !s.is_empty());
    Ok(json!({
        "id": id, "title": text(m, "title"), "status": status.unwrap_or("completed"), "startsAt": text(m, "startsAt"),
        "use": text(m, "use"), "about": about_json(m)?, "hasNotes": notes.is_some(), "openItems": open, "url": whole(cx, id),
    }))
}

async fn some(cx: Cx<'_>, coll: &str, of: Option<&About>) -> ApiResult<Vec<Document>> {
    let mut mine = doc! { "orgId": cx.org };
    if let Some(of) = of {
        mine.insert("about.module", &of.module);
        mine.insert("about.id", &of.id);
    }
    let latest = doc! { "startsAt": -1, "_id": -1 };
    let found = cx.coll(coll).find(mine).sort(latest).limit(SHOWN).await?;
    Ok(found.try_collect().await?)
}

/// The meetings and what was asked for, of one booking or of all, newest first.
pub async fn list(cx: Cx<'_>, of: Option<&Booking>) -> ApiResult<Value> {
    let of = of.map(about);
    let met = some(cx, MEETINGS, of.as_ref()).await?;
    let asks = some(cx, ASKS, of.as_ref()).await?;
    let items = met.iter().map(|m| row(cx, m));
    // What is booked shows as a meeting, so only the other requests are news.
    let asks = asks.iter().filter(|a| {
        let id = text(a, "meeting");
        id.is_empty() || !met.iter().any(|m| text(m, "id") == id)
    });
    let asks = asks.map(|a| {
        Ok(json!({
            "id": text(a, "id"), "title": text(a, "title"), "startsAt": text(a, "startsAt"), "use": text(a, "use"),
            "state": text(a, "state"), "error": text(a, "error"), "by": text(a, "by"), "about": about_json(a)?,
        }))
    });
    Ok(json!({
        "items": items.collect::<ApiResult<Vec<Value>>>()?, "requests": asks.collect::<ApiResult<Vec<Value>>>()?,
    }))
}

async fn found(cx: Cx<'_>, id: &str) -> ApiResult<Document> {
    let one = doc! { "_id": key(cx, id) };
    let found = cx.coll(MEETINGS).find_one(one).await?;
    found.ok_or_else(|| ApiError::not_found("This meeting is not here any more."))
}

/// One meeting with its notes; `null` until somebody read them through.
pub async fn page(cx: Cx<'_>, id: &str) -> ApiResult<Value> {
    let m = found(cx, id).await?;
    Ok(json!({ "meeting": row(cx, &m)?, "notes": notes_of(&m)? }))
}

/// Ticks an action item, or takes the tick back. `said` is what the item says, so that new notes tick no other one.
pub async fn tick(cx: Cx<'_>, id: &str, index: usize, said: &str, done: bool) -> ApiResult<Value> {
    let at = |field: &str| format!("notes.actionItems.{index}.{field}");
    let by = if done { cx.who.email.as_str() } else { "" };
    let one = doc! { "_id": key(cx, id), at("text"): said };
    let set = doc! { "$set": { at("done"): done, at("tickedBy"): by } };
    let hit = cx.coll(MEETINGS).update_one(one, set).await?;
    if hit.matched_count == 0 {
        found(cx, id).await?;
        return Err(taken(
            "The notes changed a moment ago. Reload them and try again.",
        ));
    }
    page(cx, id).await
}

// ---- Sending it ----

/// How the note taker goes to a booking's meeting.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Send {
    /// general, sales, standup, interview or support; general when left out.
    #[serde(rename = "use")]
    pub kind: String,
    /// mixed, auto, hi or en; left out, the organization's default.
    pub language: String,
    /// True only when a person said that everyone in the meeting was told it is recorded. Ask them.
    pub consent: bool,
}

/// `https://meet.google.com/abc-defg-hij`, the only kind of link the note taker can join, without what follows a `?`.
fn meet(link: &str) -> Option<String> {
    let link = link.trim().split(['?', '#']).next()?;
    let code = link.strip_prefix("https://meet.google.com/")?;
    let sizes: Vec<usize> = code.split('-').map(str::len).collect();
    let fits = sizes == [3, 4, 3] && code.bytes().all(|c| c == b'-' || c.is_ascii_lowercase());
    fits.then(|| link.to_owned())
}

/// Asks the note taker to join. Its answer comes later, as an event.
pub async fn send(cx: Cx<'_>, b: &Booking, how: &Send) -> ApiResult<()> {
    let v = &b.rec.v;
    let kind = match how.kind.as_str() {
        "" => "general",
        kind => kind,
    };
    if !KINDS.contains(&kind) {
        return Err(bad("use", "Choose one of the options."));
    }
    if !LANGUAGES.contains(&how.language.as_str()) {
        return Err(bad("language", "Choose one of the options."));
    }
    if !how.consent {
        return Err(bad(
            "consent",
            "Say that everyone in the meeting was told it is recorded.",
        ));
    }
    if v.s("status") != "confirmed" || v.at("endsAt") < now() - HOUR {
        return Err(taken(
            "The note taker goes to confirmed bookings that are not over yet.",
        ));
    }
    let link = meet(b.link()).ok_or_else(|| {
        taken("The note taker can only join Google Meet. Give the booking a link like https://meet.google.com/abc-defg-hij.")
    })?;
    let of = about(b);
    let starts = v.s("startsAt");
    // It joins at once when the meeting has begun.
    let at = (v.at("startsAt") > now()).then_some(starts);
    let id = new_id();
    let title: String = of.label.chars().take(120).collect();
    let language = Some(&how.language).filter(|l| !l.is_empty());
    let data = json!({
        "id": id, "title": title, "changed": [], "source": null,
        "values": {
            "title": title, "meetUrl": link, "scheduledAt": at, "language": language, "use": kind, "consent": true,
            "requestedBy": cx.who.email, "link": of,
        },
    });
    let ask = doc! {
        "_id": key(cx, &id), "orgId": cx.org, "id": &id, "title": title, "startsAt": starts, "link": &link, "use": kind,
        "state": "sent", "error": "", "meeting": "", "by": &cx.who.email, "about": bson_of(&of)?, "at": Bson::from(iso(now())),
    };
    change!(cx, |tx| {
        // One note taker for one meeting: two people who send it at once meet here.
        tx.lock(&[format!("meeting:{}", of.id)]).await?;
        let same = doc! { "orgId": cx.org, "about.id": &of.id, "startsAt": starts, "link": &link, "state": { "$ne": "refused" } };
        if tx.one(ASKS, same).await?.is_some() {
            return Err(taken("A note taker was sent to this meeting already."));
        }
        tx.add(ASKS, ask.clone()).await?;
        tx.say("meeting-requests.created", data.clone()).await
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_google_meet_can_be_joined() {
        let link = "https://meet.google.com/abc-defg-hij";
        assert_eq!(meet(&format!(" {link}?authuser=1 ")).as_deref(), Some(link));
        for no in [
            "",
            "http://meet.google.com/abc-defg-hij",
            "https://meet.google.com/abc",
            "https://meet.google.com/ABC-defg-hij",
            "https://evil.test/https://meet.google.com/abc-defg-hij",
        ] {
            assert_eq!(meet(no), None, "{no}");
        }
    }
}
