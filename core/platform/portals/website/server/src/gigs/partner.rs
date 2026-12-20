//! Gigs partners ask for. They sign in to the Client portal, which sends [`REQUEST`]; this portal checks it, keeps the
//! gig and answers with [`STATE`]: what became of the post, and who is interested, without contacts. A contact a partner
//! asks for is written down like any other look and goes to the partner's own address by email, never by event.
//!
//! The Client portal puts the address of the signed-in person in `email`; this portal trusts only that portal for it.

use super::{people, posts, read, refuse, reveal, setup};
use crate::mail::Letter;
use crate::routes::{merge, portal_page};
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const REQUEST: &str = "client.gig-requests.created";
pub const STATE: &str = "website.gig-posts.snapshot";
pub const POSTERS: &str = "_gig_posters";
/// Gigs of one partner that may be open or wait at once.
const AT_ONCE: usize = 20;
/// Who a gig's history names for what a partner did: the team reads it without opening a contact.
const PARTNER: &str = "partner@website";

/// The partner behind a gig. Kept beside the record, so that no list or event has the contact.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Poster {
    #[serde(rename = "_id")]
    id: String,
    org: String,
    gig: String,
    /// The Client portal's own id of the post.
    post: String,
    pub email: String,
    pub name: String,
    pub phone: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Asked {
    request: String,
    /// `save`, `close`, `reopen`, `delete` or `contact`.
    action: String,
    post: String,
    email: String,
    name: String,
    phone: String,
    gig: Map<String, Value>,
    interest: String,
    reason: String,
}

fn posters(records: &Records) -> Collection<Poster> {
    records.db.collection(POSTERS)
}

/// The partner who posted a gig; none when the team did.
pub async fn of(records: &Records, org: &str, gig: &str) -> ApiResult<Option<Poster>> {
    let one = doc! { "_id": format!("{org}:{gig}"), "org": org };
    Ok(posters(records).find_one(one).await?)
}

/// Queues an event of this portal's own.
pub async fn say(
    records: &Records,
    org: &str,
    kind: &str,
    title: &str,
    values: Value,
) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let data = json!({ "title": title, "values": values });
    let ev = Envelope::new(kind, "website", org, "system@website", 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// Tells the Client portal how a partner's gig stands now. Nothing for the team's own gigs.
pub async fn tell(
    records: &Records,
    org: &str,
    g: &RecordView,
    status: Option<&str>,
) -> ApiResult<()> {
    let Some(p) = of(records, org, &g.id).await? else {
        return Ok(());
    };
    let interests: Vec<Value> = match status {
        Some(_) => Vec::new(),
        None => people::interested(records, org, &g.id).await?,
    };
    let values = json!({
        "email": p.email, "post": p.post, "ok": true, "status": status.map_or_else(|| posts::standing(g), str::to_owned),
        "note": g.values.get("reviewNote"), "gig": g.values, "interests": interests,
    });
    say(records, org, STATE, &posts::title(g), values).await
}

/// Does what a partner asks, and answers the Client portal either way.
pub async fn hear(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let org = &ev.org_id;
    let mut asked: Asked = match ev.data["values"].as_object().map(read) {
        Some(Ok(asked)) => asked,
        _ => return Ok(()),
    };
    asked.email = asked.email.trim().to_lowercase();
    if !is_email(&asked.email) || asked.post.is_empty() || asked.post.len() > 80 {
        return Ok(());
    }
    let mut answer = json!({ "email": asked.email, "post": asked.post, "request": asked.request, "action": asked.action });
    match act(records, org, &asked).await {
        Ok(()) => answer["ok"] = json!(true),
        // Ours to mend: the event comes again.
        Err(e) if e.status.is_server_error() => return Err(e),
        Err(e) => {
            answer["ok"] = json!(false);
            answer["problem"] = json!(e.message);
            answer["fields"] = e.extra.map_or(Value::Null, |(_, fields)| fields);
        }
    }
    say(records, org, STATE, "Gig request", answer).await
}

async fn act(records: &Records, org: &str, a: &Asked) -> ApiResult<()> {
    let source = format!("client.gig-requests:{}", a.post);
    let now = records.find_by_source(org, posts::GIGS, &source).await?;
    if let Some(g) = &now {
        let mine = of(records, org, &g.id).await?;
        if mine.is_none_or(|p| p.email != a.email) {
            return Err(ApiError::not_found("This is not a post of yours."));
        }
    }
    let Some(g) = now else {
        if a.action == "save" {
            return first(records, org, a, &source).await;
        }
        return Err(ApiError::not_found("This gig is not there any more."));
    };
    match a.action.as_str() {
        "save" => again(records, org, a, &g).await,
        "close" => posts::set_status(records, org, &g.id, "closed", "", PARTNER)
            .await
            .map(|_| ()),
        // Its words may have changed while it was closed, so it starts like a new post.
        "reopen" if posts::standing(&g) == "closed" => {
            let s = setup::load(records, org).await?;
            room(records, org, &a.email).await?;
            restart(records, org, &s, &g, start(&s)?).await
        }
        "reopen" => Err(refuse("Only a closed gig can be opened again.")),
        "delete" => posts::delete(records, org, &g.id, PARTNER).await,
        "contact" => contact(records, org, a, &g).await,
        _ => Err(refuse("This cannot be done with a gig.")),
    }
}

/// How a post of a partner starts, or that there are none here.
fn start(s: &setup::Setup) -> ApiResult<&'static str> {
    match s.partner_posts.as_str() {
        "off" => Err(refuse("Partners cannot post gigs here.")),
        "publish" => Ok("open"),
        _ => Ok("review"),
    }
}

/// One more gig of a partner may run or wait only below the limit.
async fn room(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    let mut active = 0;
    for g in records.all(org, posts::GIGS, &Map::new()).await? {
        let runs = ["open", "review"].contains(&posts::standing(&g).as_str());
        active += usize::from(
            runs && of(records, org, &g.id)
                .await?
                .is_some_and(|p| p.email == email),
        );
    }
    if active >= AT_ONCE {
        return Err(refuse(format!(
            "You have {AT_ONCE} gigs already. Close one first."
        )));
    }
    Ok(())
}

async fn first(records: &Records, org: &str, a: &Asked, source: &str) -> ApiResult<()> {
    let s = setup::load(records, org).await?;
    let status = start(&s)?;
    let deleted = doc! { "orgId": org, "source": source };
    if records.coll(posts::GIGS).find_one(deleted).await?.is_some() {
        return Err(ApiError::not_found("This gig is not there any more."));
    }
    room(records, org, &a.email).await?;
    let mut values = read::<posts::Gig>(&a.gig)?.settle(&s, None)?;
    let name: String = a.name.trim().chars().take(80).collect();
    let name = if name.is_empty() {
        "A partner".to_owned()
    } else {
        name
    };
    values.insert("status".into(), json!(status));
    values.insert("postedBy".into(), json!("partner"));
    values.insert("poster".into(), json!(name));
    let by = Actor::person(PARTNER);
    let source = Some(source.to_owned());
    let made = records
        .create(org, posts::GIGS, &values, source, &by)
        .await?;
    let poster = Poster {
        id: format!("{org}:{}", made.id),
        org: org.to_owned(),
        gig: made.id.clone(),
        post: a.post.clone(),
        email: a.email.clone(),
        name,
        phone: a.phone.trim().chars().take(24).collect(),
    };
    posters(records).insert_one(&poster).await?;
    if status == "review" {
        alert(records, org, &s, &made).await?;
    }
    tell(records, org, &made, None).await
}

async fn again(records: &Records, org: &str, a: &Asked, g: &RecordView) -> ApiResult<()> {
    let s = setup::load(records, org).await?;
    let status = start(&s)?;
    let saved = posts::change(records, org, g, &a.gig, &s, PARTNER).await?;
    let was = posts::standing(g);
    // New words are looked at like a new post; a closed one stays closed.
    if was != "closed" && was != status {
        return restart(records, org, &s, g, status).await;
    }
    tell(records, org, &saved, None).await
}

/// Puts a post on the board, or among those that wait for review.
async fn restart(
    records: &Records,
    org: &str,
    s: &setup::Setup,
    g: &RecordView,
    status: &str,
) -> ApiResult<()> {
    let mut set = Map::new();
    set.insert("status".into(), json!(status));
    set.insert("reviewNote".into(), Value::Null);
    let saved = merge(records, org, posts::GIGS, &g.id, set, PARTNER).await?;
    if status == "review" {
        alert(records, org, s, &saved).await?;
    }
    tell(records, org, &saved, None).await
}

async fn alert(records: &Records, org: &str, s: &setup::Setup, g: &RecordView) -> ApiResult<()> {
    if s.alert_email.is_empty() {
        return Ok(());
    }
    let title = posts::title(g);
    Letter {
        kind: "gig-alert",
        category: "internal",
        subject: format!("A partner's gig to review: {title}"),
        lines: vec![format!(
            "A partner posted the gig {title}. It is on the board when you accept it."
        )],
        button: Some((
            "Look at it",
            portal_page(org, &format!("gigs?gig={}", g.id)),
        )),
        ..Letter::default()
    }
    .send(records, org, &s.alert_email, "system@website")
    .await
}

/// Emails the partner how to reach one of the people interested in their gig.
async fn contact(records: &Records, org: &str, a: &Asked, g: &RecordView) -> ApiResult<()> {
    let p = people::behind(records, org, &g.id, &a.interest).await?;
    let seen = reveal::of_freelancer(records, org, &a.email, &p.id, Some(g), &a.reason).await?;
    let said = |key: &str| seen[key].as_str().unwrap_or_default().to_owned();
    let title = posts::title(g);
    Letter {
        kind: "gig-alert",
        category: "transactional",
        subject: format!("How to reach {}", said("name")),
        name: a.name.clone(),
        lines: vec![format!(
            "You asked for this contact for your gig {title}. Use it for this gig only."
        )],
        facts: vec![
            ("Name", said("name")),
            ("Phone", said("phone")),
            ("Email", said("email")),
        ],
        ..Letter::default()
    }
    .send_secret(records, org, &a.email)
    .await
}
