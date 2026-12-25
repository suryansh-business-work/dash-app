//! Sending email and WhatsApp campaigns. A launched campaign gets one `campaign-recipients` record per person (with
//! the reason when somebody is left out); every half minute the waiting ones are handed over as `tasks`, which
//! Communications sends, within the organization's quiet hours and rate. What Communications answers, and the opens
//! and clicks of the tracking addresses, move each record on, so `marketing.campaign-recipients.created` and
//! `.updated` tell other portals who got which campaign and what they did with it.

use crate::api_audiences::{clock, definition_of, marks, resolve};
use crate::api_public::signing_key;
use crate::campaigns::{self, ByHand, CAPPED, Person, Settings, Wrap};
use crate::common::{RunStep, live, log_run, refuse, save};
use crate::mail_rules;
use crate::util::{DAY_MS, MINUTE_MS, email_key, instant, int, now_ms, parse_instant, text};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::tenancy::ORGS;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const RECIPIENTS: &str = "campaign-recipients";
/// Lists and people added or left out by hand, one document per campaign.
pub const PEOPLE: &str = "_campaign_people";
/// Opens and clicks, one document each.
pub const EVENTS: &str = "_campaign_events";
/// Campaigns whose counters changed since they were last written to the campaign.
const DIRTY: &str = "_campaign_dirty";
pub const ACTOR: &str = "campaigns@dashapp.cloud";
/// What stands for the recipient in the links of a test, before the campaign's id.
pub const TEST: &str = "test-";
/// Recipient records made, or cancelled, in one pass.
const CHUNK: usize = 500;
/// A hand-over that did not finish in this time is picked up again.
const STALE: i64 = 10 * MINUTE_MS;

/// Campaign fields only the engine writes.
const OWNED: [&str; 4] = ["launchedAt", "launchedBy", "preparedAt", "error"];
/// Counters of a launched campaign, kept by the engine.
const COUNTERS: [&str; 7] = [
    "recipients",
    "opens",
    "clicks",
    "unsubscribes",
    "conversions",
    "revenue",
    "sentAt",
];
/// What cannot change once a campaign is launched or waits for approval.
const LOCKED: [(&str, &str); 13] = [
    ("status", "status"),
    ("channel", "channel"),
    ("audience", "audience"),
    ("subject", "subject"),
    ("preheader", "preview text"),
    ("bodyMode", "message format"),
    ("body", "message"),
    ("design", "message"),
    ("template", "template"),
    ("params", "template values"),
    ("buttonLinks", "button links"),
    ("mediaUrl", "header media"),
    ("scheduledAt", "send time"),
];

pub async fn settings(records: &Records, org: &str) -> ApiResult<Settings> {
    crate::common::settings(records, org, "campaigns").await
}

/// Saves the limits; None when someone else saved first (`s.version` is the one the caller read).
pub async fn save_settings(
    records: &Records,
    org: &str,
    mut s: Settings,
    by: &str,
) -> ApiResult<Option<Settings>> {
    if settings(records, org).await?.version != s.version {
        return Ok(None);
    }
    s.version += 1;
    crate::common::keep_settings(records, org, "campaigns", &s, by).await?;
    Ok(Some(s))
}

pub async fn by_hand(records: &Records, org: &str, campaign: &str) -> ApiResult<ByHand> {
    let d = records
        .db
        .collection::<Document>(PEOPLE)
        .find_one(doc! { "_id": format!("{org}:{campaign}") })
        .await?;
    Ok(d.and_then(|d| d.get_document("hand").ok().cloned())
        .and_then(|h| mongodb::bson::from_document(h).ok())
        .unwrap_or_default())
}

pub async fn save_by_hand(
    records: &Records,
    org: &str,
    campaign: &str,
    hand: &ByHand,
    by: &str,
) -> ApiResult<()> {
    let body = mongodb::bson::to_bson(hand).map_err(|e| ApiError::internal(&e))?;
    records
        .db
        .collection::<Document>(PEOPLE)
        .update_one(
            doc! { "_id": format!("{org}:{campaign}") },
            doc! { "$set": { "orgId": org, "campaign": campaign, "hand": body, "by": by, "at": now_ms() } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// The organization's name, for the `{{organization}}` field and the unsubscribe line.
pub async fn organization(records: &Records, org: &str) -> ApiResult<String> {
    let d = records
        .db
        .collection::<Document>(ORGS)
        .find_one(doc! { "_id": org })
        .await?;
    Ok(d.and_then(|d| d.get_str("name").ok().map(str::to_owned))
        .unwrap_or_else(|| org.to_owned()))
}

/// Campaign messages each contact got in the limit's days (empty without a limit).
pub async fn recent(
    records: &Records,
    org: &str,
    s: &Settings,
    now: i64,
) -> ApiResult<HashMap<String, i64>> {
    let mut out = HashMap::new();
    if s.cap > 0 {
        let since = instant(now - s.cap_days * DAY_MS);
        let docs: Vec<Document> = records
            .coll(RECIPIENTS)
            .aggregate([
                doc! { "$match": { "orgId": org, "deletedAt": Bson::Null, "values.queuedAt": { "$gte": since }, "values.status": { "$in": ["queued", "sent", "delivered"] } } },
                doc! { "$group": { "_id": "$values.contact", "n": { "$sum": 1_i64 } } },
            ])
            .await?
            .try_collect()
            .await?;
        for d in docs {
            if let (Ok(c), Ok(n)) = (d.get_str("_id"), d.get_i64("n")) {
                out.insert(c.to_owned(), n);
            }
        }
    }
    Ok(out)
}

/// Everyone a campaign is about, with the reason they are left out, if any.
pub async fn people(
    records: &Records,
    org: &str,
    campaign: &RecordView,
    now: i64,
) -> ApiResult<Vec<(RecordView, Option<&'static str>)>> {
    let channel = text(&campaign.values, "channel").unwrap_or_default();
    let s = settings(records, org).await?;
    let hand = by_hand(records, org, &campaign.id).await?;
    let Some(audience) = text(&campaign.values, "audience") else {
        return Err(refuse("Pick the audience it goes to"));
    };
    let list = live(records, org, "audiences", &audience)
        .await
        .map_err(|_| refuse("The audience no longer exists. Pick another one."))?;
    // A list deleted since then excludes nobody.
    let mut without = Vec::new();
    for id in &hand.exclude {
        without.extend(live(records, org, "audiences", id).await);
    }
    let lists = without.iter().chain([&list]).map(definition_of);
    let contacts = crate::facts::contacts(records, org, &lists.collect::<Vec<_>>()).await?;
    let c = clock(Some(s.offset));
    let m = marks(records, org, &list.id).await?;
    let mut inside: HashSet<String> = resolve(&list, &contacts, &m, c)
        .into_iter()
        .map(|c| c.id.clone())
        .collect();
    inside.extend(hand.include.iter().cloned());
    let mut excluded = HashSet::new();
    for list in &without {
        let m = marks(records, org, &list.id).await?;
        let theirs = resolve(list, &contacts, &m, c).into_iter();
        excluded.extend(theirs.map(|c| c.id.clone()));
    }
    let recent = recent(records, org, &s, now).await?;
    let stops = crate::do_not_contact::stops(records, org).await?;
    let kind = if channel == "email" { &hand.kind } else { "" };
    let left = mail_rules::left(records, org, kind).await?;
    let gone = |c: &RecordView| {
        !left.is_empty() && text(&c.values, "email").is_some_and(|e| left.contains(&email_key(&e)))
    };
    let about = contacts.iter().filter(|c| inside.contains(&c.id)).collect();
    Ok(
        campaigns::reach(&channel, about, &excluded, &hand, &recent, s.cap, &stops)
            .into_iter()
            .map(|(c, why)| {
                (
                    c.clone(),
                    why.or_else(|| gone(c).then_some(mail_rules::OUT)),
                )
            })
            .collect(),
    )
}

/// Changes a recipient with `f` (false: nothing to change), again when someone else changed it at the same moment.
pub async fn touch(
    records: &Records,
    org: &str,
    id: &str,
    f: impl Fn(&mut Map<String, Value>) -> bool + Send + Sync,
) -> ApiResult<Option<RecordView>> {
    for _ in 0..8 {
        let Some(r) = records
            .get(org, RECIPIENTS, id)
            .await?
            .filter(|r| r.deleted_at.is_none())
        else {
            return Ok(None);
        };
        let mut values = r.values.clone();
        if !f(&mut values) {
            return Ok(Some(r));
        }
        if let Outcome::Done(v) = records
            .update(
                org,
                RECIPIENTS,
                id,
                &values,
                r.version,
                &Actor::person(ACTOR),
            )
            .await?
        {
            mark_dirty(
                records,
                org,
                &text(&v.values, "campaign").unwrap_or_default(),
            )
            .await?;
            return Ok(Some(v));
        }
    }
    Err(ApiError::internal(
        &"a campaign recipient kept changing while it was saved",
    ))
}

async fn mark_dirty(records: &Records, org: &str, campaign: &str) -> ApiResult<()> {
    records
        .db
        .collection::<Document>(DIRTY)
        .update_one(
            doc! { "_id": format!("{org}:{campaign}") },
            doc! { "$set": { "orgId": org, "campaign": campaign } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// Every recipient record of a campaign.
pub async fn recipients(
    records: &Records,
    org: &str,
    campaign: &str,
) -> ApiResult<Vec<RecordView>> {
    let docs: Vec<Document> = records
        .coll(RECIPIENTS)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.campaign": campaign })
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(docs.iter().map(RecordView::from_doc).collect())
}

/// The CRM lead behind a contact that arrived from the CRM.
pub fn lead_of(contact: &RecordView) -> Option<&str> {
    contact.source.as_deref()?.strip_prefix("crm.leads:")
}

/// Makes the next recipient records of a launched campaign; true when everybody has one.
async fn prepare(records: &Records, org: &str, c: &RecordView, now: i64) -> ApiResult<bool> {
    let have: HashSet<String> = recipients(records, org, &c.id)
        .await?
        .iter()
        .filter_map(|r| text(&r.values, "contact"))
        .collect();
    let missing: Vec<_> = people(records, org, c, now)
        .await?
        .into_iter()
        .filter(|(p, _)| !have.contains(&p.id))
        .collect();
    for (p, why) in missing.iter().take(CHUNK) {
        let mut v = Map::new();
        let get = |k: &str| json!(text(&p.values, k));
        v.insert("title".into(), get("name"));
        v.insert("campaign".into(), json!(c.id));
        v.insert("campaignName".into(), json!(text(&c.values, "name")));
        v.insert("channel".into(), json!(text(&c.values, "channel")));
        v.insert("contact".into(), json!(p.id));
        v.insert("lead".into(), json!(lead_of(p)));
        v.insert("email".into(), get("email"));
        v.insert("phone".into(), get("phone"));
        v.insert(
            "status".into(),
            json!(if why.is_some() { "skipped" } else { "pending" }),
        );
        v.insert("reason".into(), json!(why));
        records
            .create(org, RECIPIENTS, &v, None, &Actor::person(ACTOR))
            .await?;
    }
    Ok(missing.len() <= CHUNK)
}

/// The message of one person, as the values of the task that sends it. Without a `recipient` it is a preview or a
/// test: nothing is tracked.
pub async fn compose(
    records: &Records,
    org: &str,
    origin: &str,
    campaign: &RecordView,
    contact: &Map<String, Value>,
    recipient: Option<&str>,
) -> ApiResult<Map<String, Value>> {
    let v = &campaign.values;
    let get = |k: &str| text(v, k).unwrap_or_default();
    let own = crate::own_fields::own(records, org).await?;
    let who: Person = campaigns::person(contact, &organization(records, org).await?, &own);
    let mut task = Map::new();
    task.insert("kind".into(), json!(get("channel")));
    task.insert("status".into(), json!("queued"));
    let to = |k: &str| text(contact, k).unwrap_or_default();
    let body = if get("channel") == "whatsapp" {
        task.insert("toPhone".into(), json!(to("phone")));
        task.insert("subject".into(), json!(get("template")));
        let (template, own) = (get("template"), text(v, "mediaUrl"));
        let media = crate::whatsapp::media(records, org, &template, own);
        task.insert("mediaUrl".into(), json!(media.await?.ok().flatten()));
        let key = signing_key(&records.db).await?;
        // A test has links that work and count nothing.
        let id = recipient.map_or_else(|| format!("{TEST}{}", campaign.id), str::to_owned);
        let own = |n: usize| {
            let sig = campaigns::sign(&key, org, &id, &format!("click:{n}"));
            format!("{id}/{n}/{sig}")
        };
        let buttons = crate::whatsapp::buttons(records, org, origin, &template).await?;
        let filled = crate::wa_buttons::values(v, &buttons, &who, own);
        task.insert("buttonValues".into(), json!(filled));
        let base = crate::wa_buttons::base(origin, org);
        let links = campaigns::message_links(v);
        campaigns::render_params(&get("params"), &who, |url| {
            let n = links
                .iter()
                .position(|l| l == url)
                .filter(|_| recipient.is_some());
            n.map_or_else(|| url.to_owned(), |n| format!("{base}{}", own(n)))
        })
    } else {
        let email = to("email");
        let origin = origin.trim_end_matches('/');
        let mut unsubscribe =
            crate::api_outreach::unsubscribe_url(records, origin, org, &email).await?;
        let key = signing_key(&records.db).await?;
        let id = recipient.unwrap_or_default();
        let track = |n: usize| {
            let sig = campaigns::sign(&key, org, id, &format!("click:{n}"));
            format!("{origin}/api/p/{org}/c/{id}/{n}/{sig}")
        };
        let pixel = format!(
            "{origin}/api/p/{org}/o/{id}/{}",
            campaigns::sign(&key, org, id, "open")
        );
        if recipient.is_some() {
            unsubscribe.push_str(&format!("&r={id}"));
        }
        let kind = by_hand(records, org, &campaign.id).await?.kind;
        if !kind.is_empty() {
            unsubscribe.push_str(&format!("&k={kind}"));
        }
        let legal = mail_rules::lines(&mail_rules::load(records, org).await?.legal);
        task.insert("toEmail".into(), json!(email));
        task.insert(
            "subject".into(),
            json!(campaigns::fill(&get("subject"), &who, false)),
        );
        campaigns::render_email(
            &get("bodyMode"),
            &get("body"),
            &who,
            &Wrap {
                preheader: &get("preheader"),
                track: recipient.is_some().then_some(&track as _),
                unsubscribe: &unsubscribe,
                legal: &legal,
                pixel: recipient.is_some().then_some(pixel.as_str()),
            },
        )
    };
    if body.chars().count() > campaigns::MAX_MESSAGE {
        return Err(refuse(
            "The message is too long to send: with its tracked links it may have 10,000 characters. Shorten it.",
        ));
    }
    task.insert("body".into(), json!(body));
    Ok(task)
}

fn task_source(recipient: &str, attempt: i64) -> String {
    if attempt > 1 {
        format!("marketing.{RECIPIENTS}:{recipient}-{attempt}")
    } else {
        format!("marketing.{RECIPIENTS}:{recipient}")
    }
}

/// The recipient and the try a task was made for.
fn from_source(source: &str) -> Option<(&str, i64)> {
    let id = source
        .strip_prefix("marketing.")?
        .strip_prefix(RECIPIENTS)?
        .strip_prefix(':')?;
    Some(match id.split_once('-') {
        Some((id, n)) => (id, n.parse().ok()?),
        None => (id, 1),
    })
}

/// At most 500 characters on one line, for a note that came from elsewhere.
fn line(s: &str) -> String {
    s.replace(['\n', '\r'], " ").chars().take(500).collect()
}

fn end(status: &'static str, why: &str) -> impl Fn(&mut Map<String, Value>) -> bool + use<> {
    let why = line(why);
    move |v| {
        v.insert("status".into(), json!(status));
        v.insert("reason".into(), json!(why));
        true
    }
}

/// Why a person who was on the list must not get the message after all: they may have opted out, or got another
/// campaign, since the list was made.
async fn stopped(
    records: &Records,
    org: &str,
    campaign: &str,
    contact: Option<&RecordView>,
    channel: &str,
    s: &Settings,
    now: i64,
) -> ApiResult<Option<&'static str>> {
    let Some(contact) = contact else {
        return Ok(Some("The contact was deleted"));
    };
    if let Some(why) = campaigns::unreachable(&contact.values, channel) {
        return Ok(Some(why));
    }
    let listed = crate::do_not_contact::holds(records, org, &contact.values, channel).await?;
    if listed.is_some() {
        return Ok(listed);
    }
    let hand = by_hand(records, org, campaign).await?;
    let email = text(&contact.values, "email").unwrap_or_default();
    if channel == "email" && mail_rules::has_left(records, org, &hand.kind, &email).await? {
        return Ok(Some(mail_rules::OUT));
    }
    if s.cap > 0 {
        let got = recent(records, org, s, now)
            .await?
            .get(&contact.id)
            .copied();
        if campaigns::over_cap(got, s.cap) && !hand.include.contains(&contact.id) {
            return Ok(Some(CAPPED));
        }
    }
    Ok(None)
}

/// Hands one waiting message over to Communications (or leaves the person out); nothing when another runner has it.
async fn hand_over(
    records: &Records,
    org: &str,
    origin: &str,
    campaign: &RecordView,
    r: &RecordView,
    s: &Settings,
    now: i64,
) -> ApiResult<()> {
    let claimed = records
        .coll(RECIPIENTS)
        .update_one(
            doc! { "_id": &r.id, "orgId": org, "values.status": "pending", "$or": [{ "claim": Bson::Null }, { "claim": { "$lt": now - STALE } }] },
            doc! { "$set": { "claim": now } },
        )
        .await?;
    if claimed.matched_count == 0 {
        return Ok(());
    }
    let channel = text(&r.values, "channel").unwrap_or_default();
    let contact = records
        .get(
            org,
            "contacts",
            &text(&r.values, "contact").unwrap_or_default(),
        )
        .await?
        .filter(|c| c.deleted_at.is_none());
    if let Some(why) = stopped(
        records,
        org,
        &campaign.id,
        contact.as_ref(),
        &channel,
        s,
        now,
    )
    .await?
    {
        touch(records, org, &r.id, end("skipped", why)).await?;
        return Ok(());
    }
    let source = task_source(&r.id, int(&r.values, "attempt").unwrap_or(1));
    let made = match (
        // A runner that stopped halfway may have made the task already.
        records.find_by_source(org, "tasks", &source).await?,
        contact,
    ) {
        (Some(t), _) => Ok(t),
        (None, contact) => {
            let contact = contact.unwrap_or_else(|| r.clone());
            make_task(records, org, origin, campaign, &contact, &r.id, source).await
        }
    };
    match made {
        Ok(t) => {
            touch(records, org, &r.id, |v| {
                v.insert("task".into(), json!(t.id));
                v.insert("queuedAt".into(), json!(instant(now)));
                // Communications may have answered already.
                if text(v, "status").as_deref() == Some("pending") {
                    v.insert("status".into(), json!("queued"));
                }
                true
            })
            .await?;
        }
        Err(e) => {
            touch(records, org, &r.id, end("failed", &e.message)).await?;
        }
    }
    Ok(())
}

async fn make_task(
    records: &Records,
    org: &str,
    origin: &str,
    campaign: &RecordView,
    contact: &RecordView,
    recipient: &str,
    source: String,
) -> ApiResult<RecordView> {
    let mut task = compose(
        records,
        org,
        origin,
        campaign,
        &contact.values,
        Some(recipient),
    )
    .await?;
    let title = format!(
        "{} · {}",
        text(&contact.values, "name").unwrap_or_default(),
        text(&campaign.values, "name").unwrap_or_default()
    );
    task.insert("title".into(), json!(line(&title)));
    task.insert("contact".into(), json!(contact.id));
    records
        .create(org, "tasks", &task, Some(source), &Actor::person(ACTOR))
        .await
}

async fn waiting(
    records: &Records,
    org: &str,
    campaign: &str,
    limit: i64,
) -> ApiResult<Vec<RecordView>> {
    let docs: Vec<Document> = records
        .coll(RECIPIENTS)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.campaign": campaign, "values.status": "pending" })
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .limit(limit)
        .await?
        .try_collect()
        .await?;
    Ok(docs.iter().map(RecordView::from_doc).collect())
}

pub fn set(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// The reasons among `rows`, the most common first.
pub fn reasons<'a>(rows: impl Iterator<Item = &'a RecordView>) -> Vec<(String, usize)> {
    let mut tally: BTreeMap<String, usize> = BTreeMap::new();
    for r in rows {
        *tally
            .entry(text(&r.values, "reason").unwrap_or_else(|| "No reason given".into()))
            .or_default() += 1;
    }
    let mut out: Vec<(String, usize)> = tally.into_iter().collect();
    out.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    out
}

fn top(reasons: &[(String, usize)]) -> &str {
    reasons.first().map_or("", |(w, _)| w)
}

/// One pass over an organization's campaigns: starts the ones whose time has come, lists their people, hands over
/// what the limits allow, finishes the ones with nobody left, and writes changed counters to the campaigns.
pub async fn run(records: &Records, org: &str, origin: &str, now: i64) -> ApiResult<()> {
    let s = settings(records, org).await?;
    let docs: Vec<Document> = records
        .coll("campaigns")
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.channel": { "$in": campaigns::SENDS.to_vec() }, "values.status": { "$in": ["scheduled", "active"] }, "values.launchedAt": { "$type": "string" } })
        .sort(doc! { "values.launchedAt": 1 })
        .await?
        .try_collect()
        .await?;
    for d in &docs {
        if let Err(e) = advance(records, org, origin, RecordView::from_doc(d), &s, now).await {
            tracing::warn!(org, error = %e.message, "a campaign did not move on");
        }
    }
    cancel_waiting(records, org).await?;
    crate::social_campaigns::finish(records, org, now).await?;
    sync(records, org).await
}

async fn advance(
    records: &Records,
    org: &str,
    origin: &str,
    mut c: RecordView,
    s: &Settings,
    now: i64,
) -> ApiResult<()> {
    if text(&c.values, "status").as_deref() == Some("scheduled") {
        let due = text(&c.values, "scheduledAt").and_then(|t| parse_instant(&t));
        if due.is_some_and(|t| t > now) {
            return Ok(());
        }
        let start = set(vec![("status", json!("active"))]);
        c = save(records, org, "campaigns", &c, start, ACTOR).await?;
    }
    if text(&c.values, "preparedAt").is_none() {
        match prepare(records, org, &c, now).await {
            Ok(false) => return Ok(()),
            Ok(true) => {
                let done = set(vec![
                    ("preparedAt", json!(instant(now))),
                    ("sentAt", json!(instant(now))),
                ]);
                c = save(records, org, "campaigns", &c, done, ACTOR).await?;
            }
            Err(e) => {
                let failed = set(vec![
                    ("status", json!("failed")),
                    ("error", json!(line(&e.message))),
                ]);
                save(records, org, "campaigns", &c, failed, ACTOR).await?;
                return Ok(());
            }
        }
    }
    if !s.quiet(now) {
        let channel = text(&c.values, "channel").unwrap_or_default();
        let last_minute = records
            .coll(RECIPIENTS)
            .count_documents(doc! { "orgId": org, "values.channel": &channel, "values.queuedAt": { "$gt": instant(now - MINUTE_MS) } })
            .await?;
        let budget = s.per_minute(&channel) - i64::try_from(last_minute).unwrap_or(i64::MAX);
        if budget > 0 {
            for r in waiting(records, org, &c.id, budget).await? {
                hand_over(records, org, origin, &c, &r, s, now).await?;
            }
        }
    }
    if waiting(records, org, &c.id, 1).await?.is_empty() {
        finish(records, org, &c, now).await?;
    }
    Ok(())
}

async fn finish(records: &Records, org: &str, c: &RecordView, now: i64) -> ApiResult<()> {
    let rows = recipients(records, org, &c.id).await?;
    let count = |g: &str| {
        rows.iter()
            .filter(|r| campaigns::in_group(&r.values, g))
            .count()
    };
    let (skipped, failed) = (count("skipped"), count("failed"));
    let gone = rows.len() - skipped - failed;
    let error = if gone > 0 {
        None
    } else if rows.is_empty() {
        Some("Nobody is in the audience.".to_owned())
    } else {
        let why = reasons(rows.iter());
        Some(line(&format!(
            "Nobody got it. Most common reason: {}",
            top(&why)
        )))
    };
    let status = if error.is_some() {
        "failed"
    } else {
        "completed"
    };
    let done = set(vec![("status", json!(status)), ("error", json!(error))]);
    save(records, org, "campaigns", c, done, ACTOR).await?;
    let mut steps = vec![RunStep {
        label: "Messages handed over".into(),
        ok: gone > 0,
        detail: gone.to_string(),
    }];
    for (n, label, ok) in [
        (skipped, "People left out", true),
        (failed, "Messages that failed", false),
    ] {
        if n > 0 {
            steps.push(RunStep {
                label: label.into(),
                ok,
                detail: n.to_string(),
            });
        }
    }
    log_run(
        &records.db,
        org,
        "campaigns",
        &format!("Campaign: {}", text(&c.values, "name").unwrap_or_default()),
        "schedule",
        text(&c.values, "preparedAt")
            .and_then(|t| parse_instant(&t))
            .unwrap_or(now),
        &steps,
    )
    .await;
    Ok(())
}

/// The people still waiting in a cancelled or deleted campaign do not get it.
async fn cancel_waiting(records: &Records, org: &str) -> ApiResult<()> {
    let ids = records
        .coll(RECIPIENTS)
        .distinct(
            "values.campaign",
            doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": "pending" },
        )
        .await?;
    for id in ids.iter().filter_map(Bson::as_str) {
        let c = records.get(org, "campaigns", id).await?;
        let over = c.is_none_or(|c| {
            c.deleted_at.is_some() || text(&c.values, "status").as_deref() == Some("cancelled")
        });
        if over {
            for r in waiting(records, org, id, i64::try_from(CHUNK).unwrap_or(i64::MAX)).await? {
                touch(
                    records,
                    org,
                    &r.id,
                    end("cancelled", "The campaign was cancelled"),
                )
                .await?;
            }
        }
    }
    Ok(())
}

/// Writes the counters of campaigns whose people changed.
async fn sync(records: &Records, org: &str) -> ApiResult<()> {
    let dirty = records.db.collection::<Document>(DIRTY);
    let docs: Vec<Document> = dirty
        .find(doc! { "orgId": org })
        .await?
        .try_collect()
        .await?;
    for d in docs {
        // Unmarked first: a change during the count marks it again.
        dirty
            .delete_one(doc! { "_id": d.get_str("_id").unwrap_or_default() })
            .await?;
        let id = d.get_str("campaign").unwrap_or_default();
        let Some(c) = records
            .get(org, "campaigns", id)
            .await?
            .filter(|c| c.deleted_at.is_none())
        else {
            continue;
        };
        let rows = recipients(records, org, id).await?;
        let count = |g: &str| {
            rows.iter()
                .filter(|r| campaigns::in_group(&r.values, g))
                .count()
        };
        let (conversions, revenue) = crate::conversions::sums(rows.iter().map(|r| &r.values));
        let mut change = set(vec![
            ("conversions", json!(conversions)),
            ("revenue", json!(revenue)),
            ("recipients", json!(count("reached"))),
            ("opens", json!(count("opened"))),
            ("clicks", json!(count("clicked"))),
            ("unsubscribes", json!(count("unsubscribed"))),
        ]);
        let status = text(&c.values, "status").unwrap_or_default();
        if status == "completed" && count("reached") + count("waiting") == 0 && count("failed") > 0
        {
            let why = reasons(
                rows.iter()
                    .filter(|r| campaigns::in_group(&r.values, "failed")),
            );
            change.insert("status".into(), json!("failed"));
            change.insert(
                "error".into(),
                json!(line(&format!(
                    "Every message failed. Most common reason: {}",
                    top(&why)
                ))),
            );
        }
        if save(records, org, "campaigns", &c, change, ACTOR)
            .await
            .is_err()
        {
            // Someone changed the campaign meanwhile: the next pass counts again.
            mark_dirty(records, org, id).await?;
        }
    }
    Ok(())
}

/// The clock: every organization, one after another; a failure in one does not stop the rest.
pub async fn tick(records: &Records, origin: &str, now: i64) -> ApiResult<()> {
    for org in crate::jobs::orgs(records).await? {
        if let Err(e) = run(records, &org, origin, now).await {
            tracing::warn!(org = %org, error = %e.message, "campaign sending failed");
        }
    }
    Ok(())
}

/// What Communications says about a message moves the recipient it was for.
pub async fn on_message(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(task) = ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix("marketing.tasks:"))
    else {
        return Ok(());
    };
    let task = records.get(&ev.org_id, "tasks", task).await?;
    let Some((recipient, attempt)) = task
        .as_ref()
        .and_then(|t| t.source.as_deref())
        .and_then(from_source)
    else {
        return Ok(());
    };
    let values = &ev.data["values"];
    let Some((status, time)) = campaigns::outcome(values["status"].as_str().unwrap_or_default())
    else {
        return Ok(());
    };
    let said = |k: &str| {
        values[k]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(&ev.occurred_at)
            .to_owned()
    };
    let sent = said("sentAt");
    let at = match time {
        "openedAt" => said("readAt"),
        "deliveredAt" => said("deliveredAt"),
        _ => sent.clone(),
    };
    let why = line(values["error"].as_str().unwrap_or_default());
    touch(records, &ev.org_id, recipient, move |v| {
        // An answer about an earlier try says nothing about this one.
        if int(v, "attempt").unwrap_or(1) != attempt {
            return false;
        }
        let was = v.clone();
        let forward = campaigns::moves(&text(v, "status").unwrap_or_default(), status);
        if forward {
            v.insert("status".into(), json!(status));
        }
        if time.is_empty() {
            if forward {
                v.insert("reason".into(), json!(why));
            }
            return forward;
        }
        for (key, at) in [("sentAt", &sent), (time, &at)] {
            if text(v, key).is_none() {
                v.insert(key.into(), json!(at));
            }
        }
        if time == "openedAt" && int(v, "opens").unwrap_or(0) == 0 {
            v.insert("opens".into(), json!(1));
        }
        *v != was
    })
    .await?;
    Ok(())
}

/// Who opened or clicked, as far as a request tells.
#[derive(Debug, Clone, Default)]
pub struct Visit {
    pub device: String,
    pub os: String,
    pub browser: String,
    pub country: Option<String>,
    /// A mail app that loads every picture on its own (Apple's privacy protection): noted, not counted.
    pub machine: bool,
}

/// Records an open (`link` None) or a click. The first one moves the record, so other portals hear of it; later ones
/// only add to the counters.
pub async fn record(
    records: &Records,
    org: &str,
    recipient: &RecordView,
    link: Option<usize>,
    visit: &Visit,
    now: i64,
) -> ApiResult<()> {
    let campaign = text(&recipient.values, "campaign").unwrap_or_default();
    records
        .db
        .collection::<Document>(EVENTS)
        .insert_one(doc! {
            "orgId": org, "campaign": &campaign, "recipient": &recipient.id, "kind": if link.is_some() { "click" } else { "open" },
            "link": link.and_then(|n| i64::try_from(n).ok()), "at": now, "device": &visit.device, "os": &visit.os,
            "browser": &visit.browser, "country": visit.country.as_deref(), "machine": visit.machine,
        })
        .await?;
    if visit.machine {
        return Ok(());
    }
    let (first, counter) = if link.is_some() {
        ("clickedAt", "clicks")
    } else {
        ("openedAt", "opens")
    };
    if text(&recipient.values, first).is_some() {
        records
            .coll(RECIPIENTS)
            .update_one(
                doc! { "_id": &recipient.id, "orgId": org },
                doc! { "$inc": { format!("values.{counter}"): 1_i64, "version": 1_i64 } },
            )
            .await?;
        return Ok(());
    }
    let at = instant(now);
    touch(records, org, &recipient.id, |v| {
        v.insert(counter.into(), json!(int(v, counter).unwrap_or(0) + 1));
        // A click proves the email was opened, whether or not its pictures were loaded.
        if text(v, "openedAt").is_none() && counter == "clicks" {
            v.insert("opens".into(), json!(1));
        }
        for k in [first, "openedAt", "sentAt", "deliveredAt"] {
            if text(v, k).is_none() {
                v.insert(k.into(), json!(at));
            }
        }
        if campaigns::moves(&text(v, "status").unwrap_or_default(), "delivered") {
            v.insert("status".into(), json!("delivered"));
        }
        true
    })
    .await?;
    Ok(())
}

/// How long after a message an answer still counts for its campaign.
const ANSWER_DAYS: i64 = 30;

/// The person wrote back: the newest campaign that reached this address on this channel before then has a reply
/// (`repliedAt`), or a STOP (`unsubscribedAt`). An answer proves the message was seen.
pub async fn answered(
    records: &Records,
    org: &str,
    channel: &str,
    address: Document,
    what: &str,
    at: i64,
) -> ApiResult<()> {
    let mut f = doc! {
        "orgId": org, "deletedAt": Bson::Null, "values.channel": channel,
        "values.status": { "$in": ["queued", "sent", "delivered"] },
        "values.queuedAt": { "$gte": instant(at - ANSWER_DAYS * DAY_MS), "$lte": instant(at) },
    };
    f.extend(address);
    let coll = records.coll(RECIPIENTS);
    let newest = coll.find_one(f).sort(doc! { "values.queuedAt": -1 });
    let Some(d) = newest.await? else {
        return Ok(());
    };
    let when = instant(at);
    touch(records, org, &RecordView::from_doc(&d).id, |v| {
        if text(v, what).is_some() {
            return false;
        }
        if int(v, "opens").unwrap_or(0) == 0 {
            v.insert("opens".into(), json!(1));
        }
        for k in [what, "openedAt", "sentAt", "deliveredAt"] {
            if text(v, k).is_none() {
                v.insert(k.into(), json!(when));
            }
        }
        if campaigns::moves(&text(v, "status").unwrap_or_default(), "delivered") {
            v.insert("status".into(), json!("delivered"));
        }
        true
    })
    .await?;
    Ok(())
}

/// Notes that a person left through the unsubscribe link of a campaign (or came back with Undo).
pub async fn unsubscribed(
    records: &Records,
    org: &str,
    recipient: &str,
    email: &str,
    out: bool,
    now: i64,
) -> ApiResult<()> {
    touch(records, org, recipient, |v| {
        let theirs = text(v, "email").is_some_and(|e| e.eq_ignore_ascii_case(email.trim()));
        if !theirs || text(v, "unsubscribedAt").is_some() == out {
            return false;
        }
        let at = out.then(|| instant(now));
        v.insert("unsubscribedAt".into(), json!(at));
        true
    })
    .await?;
    Ok(())
}

/// The same value, whichever way "nothing" and a time are written.
fn same(key: &str, a: Option<&Value>, b: Option<&Value>) -> bool {
    let plain = |v: Option<&Value>| match v {
        Some(Value::String(s)) if s.trim().is_empty() => Value::Null,
        Some(Value::String(s)) if key == "scheduledAt" => {
            parse_instant(s).map_or_else(|| json!(s), |ms| json!(ms))
        }
        Some(Value::String(s)) => json!(s.trim()),
        Some(v) => v.clone(),
        None => Value::Null,
    };
    plain(a) == plain(b)
}

/// Guards campaigns against the generic forms, the board and the generic MCP tools: what the engine writes stays as
/// it is, and a campaign that was launched or waits for approval keeps its people, message and status.
pub fn guard(draft: &mut Draft) -> ApiResult<()> {
    if draft.module != "campaigns" || draft.kind == WriteKind::Restore {
        return Ok(());
    }
    let launched = !draft.was("launchedAt").is_empty();
    let status = draft.was("status").to_owned();
    let pending = status == "pending-approval";
    if draft.kind == WriteKind::Delete {
        if pending || launched && matches!(status.as_str(), "scheduled" | "active" | "paused") {
            return Err(refuse("Cancel this campaign before you delete it."));
        }
        let reached = draft
            .current
            .as_ref()
            .and_then(|c| int(&c.values, "recipients"))
            .unwrap_or(0);
        if launched && reached > 0 {
            return Err(refuse(
                "People got this campaign, so it stays: it is part of their history.",
            ));
        }
        return Ok(());
    }
    let current = draft.current.as_ref().map(|c| c.values.clone());
    let was = |k: &str| current.as_ref().and_then(|c| c.get(k)).cloned();
    let counters = COUNTERS.iter().filter(|_| launched);
    for k in OWNED.iter().chain(counters).copied() {
        match was(k) {
            Some(v) => draft.values.insert(k.into(), v),
            None => draft.values.remove(k),
        };
    }
    if launched || pending {
        let changed = LOCKED
            .iter()
            .find(|(k, _)| !same(k, was(k).as_ref(), draft.values.get(*k)));
        return match changed {
            None => Ok(()),
            Some((_, label)) if launched => Err(refuse(format!(
                "This campaign was launched, so its {label} cannot change here. Pause, resume or cancel it on its page, or duplicate it."
            ))),
            Some((_, label)) => Err(refuse(format!(
                "This campaign waits for approval, so its {label} cannot change. Take it back first."
            ))),
        };
    }
    let sends = campaigns::SENDS.contains(&draft.text("channel"));
    let social = draft.text("channel") == crate::social_campaigns::CHANNEL;
    let status = draft.text("status");
    if sends && status == "scheduled" || (sends || social) && status == "pending-approval" {
        return Err(refuse(
            "Launch this campaign, or send it for approval, on its page.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_names_the_recipient_and_the_try_it_is_for() {
        for n in [1, 3] {
            assert_eq!(from_source(&task_source("abc", n)), Some(("abc", n)));
        }
        assert_eq!(from_source("marketing.sequences:abc"), None);
        assert_eq!(from_source("marketing.campaign-recipients:abc-x"), None);
    }

    #[test]
    fn compares_values_however_nothing_and_times_are_written() {
        let (empty, null) = (json!(" "), Value::Null);
        assert!(same("body", Some(&empty), Some(&null)) && same("body", None, Some(&empty)));
        let (a, b) = (
            json!("2026-12-18T10:00:00Z"),
            json!("2026-12-18T10:00:00.000Z"),
        );
        assert!(same("scheduledAt", Some(&a), Some(&b)));
        assert!(!same("body", Some(&a), Some(&b)));
        assert!(!same("scheduledAt", Some(&json!("soon")), Some(&b)));
    }
}
