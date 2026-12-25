//! The pages of a team: who tracks now, everything about one day of one person, the list of people and their computers,
//! and the steps that set an organization up.

use crate::people::{self, Grant, Viewer};
use crate::settings::Settings;
use crate::store::{
    ACCESS, DEVICES, INTERVALS, MINUTE, SESSIONS, SETTINGS, all, coll, flag, int, json as plain,
    now, opt_int, text,
};
use crate::{
    attend, billing, claims, consent, hours, messages, places, releases, settings, shots, zone,
};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::collections::HashMap;

/// An app says something every minute; after two and a half it is not there.
const ONLINE: i64 = 5 * MINUTE / 2;

fn online(d: &Document) -> bool {
    now() - int(d, "lastSeenAt") <= ONLINE
}

/// Everybody a viewer manages, as they are now. No app names and no titles: those are on the page of the day.
pub async fn live(records: &Records, v: &Viewer) -> ApiResult<Value> {
    v.must_lead()?;
    let mut only = v.team();
    only.insert("active", true);
    let team = people::list(records, &v.org, only).await?;
    let devices = people::last_seen(records, &v.org).await?;
    let open = doc! { "org": &v.org, "endedAt": Bson::Null };
    let open: Vec<Document> = coll(&records.db, SESSIONS)
        .find(open)
        .sort(doc! { "startedAt": 1 })
        .await?
        .try_collect()
        .await?;
    let mut today: HashMap<String, hours::Line> = HashMap::new();
    for zone in team
        .iter()
        .map(|g| g.zone.as_str())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let here: Vec<Grant> = team.iter().filter(|g| g.zone == zone).cloned().collect();
        let day = zone::local(&records.db, zone, now()).await?.day;
        let sheet = hours::Sheet::load(records, &v.org, &here, vec![day.clone()]).await?;
        today.extend(here.iter().map(|g| (g.email.clone(), sheet.line(g, &day))));
    }
    let person = |g: &Grant| {
        let device = devices
            .iter()
            .filter(|d| text(d, "email") == g.email)
            .max_by_key(|d| int(d, "lastSeenAt"));
        let there = device.is_some_and(online);
        let session = open
            .iter()
            .rev()
            .find(|s| text(s, "email") == g.email && there);
        json!({
            "email": g.email, "name": g.called(), "online": there,
            "state": device.filter(|_| there).map_or("offline".to_owned(), |d| text(d, "state")),
            "presence": g.presence(), "lastSeenAt": device.map(|d| int(d, "lastSeenAt")),
            "appVersion": device.map(|d| text(d, "appVersion")), "connected": device.is_some(),
            "session": session.map(|s| json!({
                "startedAt": int(s, "startedAt"), "project": text(s, "projectName"), "task": text(s, "taskTitle"), "note": text(s, "note"),
            })),
            "today": today.get(&g.email), "timeZone": g.zone,
        })
    };
    Ok(json!({ "at": now(), "people": team.iter().map(person).collect::<Vec<_>>() }))
}

async fn sessions(records: &Records, org: &str, email: &str, day: &str) -> ApiResult<Vec<Value>> {
    let of_day = doc! { "org": org, "email": email, "day": day };
    let sums = [
        doc! { "$match": of_day.clone() },
        doc! { "$group": {
            "_id": "$session", "active": { "$sum": "$activeMs" }, "idle": { "$sum": "$idleMs" }, "keys": { "$sum": "$keys" },
            "clicks": { "$sum": "$clicks" }, "last": { "$max": "$endedAt" },
        } },
    ];
    let sums: Vec<Document> = coll(&records.db, INTERVALS)
        .aggregate(sums)
        .await?
        .try_collect()
        .await?;
    // A session that began the day before goes on here.
    let ids: Vec<String> = sums.iter().map(|s| text(s, "_id")).collect();
    let filter =
        doc! { "org": org, "email": email, "$or": [{ "day": day }, { "id": { "$in": ids } }] };
    let rows = all(
        &records.db,
        SESSIONS,
        filter,
        doc! { "startedAt": 1, "_id": 1 },
        500,
    )
    .await?;
    let row = |s: &Document| {
        let sum = sums.iter().find(|x| text(x, "_id") == text(s, "id"));
        let of = |k: &str| sum.map_or(0, |d| int(d, k));
        json!({
            "id": text(s, "id"), "startedAt": int(s, "startedAt"), "endedAt": opt_int(s, "endedAt"), "endReason": s.get_str("endReason").ok(),
            "project": text(s, "projectName"), "task": text(s, "taskTitle"), "note": text(s, "note"), "activeMs": of("active"),
            "idleMs": of("idle"), "keys": of("keys"), "clicks": of("clicks"),
        })
    };
    Ok(rows.iter().map(row).collect())
}

/// Who worked on one project between two days, on which task, and their sessions.
pub async fn project_time(
    records: &Records,
    v: &Viewer,
    project: &str,
    from: &str,
    to: &str,
) -> ApiResult<Value> {
    v.must_lead()?;
    hours::range(from, to)?;
    let names = billing::names(records, &v.org).await?;
    let (name, client) = names
        .get(project)
        .cloned()
        .ok_or_else(|| ApiError::not_found("There is no such project."))?;
    let called: HashMap<String, String> = people::list(records, &v.org, v.team())
        .await?
        .into_iter()
        .map(|g| (g.email.clone(), g.called()))
        .collect();
    let days = doc! { "$gte": from, "$lte": to };
    let mut filter = v.team();
    filter.extend(doc! { "org": &v.org, "project": project, "day": days });
    let newest = doc! { "startedAt": -1, "_id": 1 };
    let rows = all(&records.db, SESSIONS, filter, newest, 2000).await?;
    let ids: Vec<String> = rows.iter().map(|s| text(s, "id")).collect();
    let sums: Vec<Document> = coll(&records.db, INTERVALS)
        .aggregate([
            doc! { "$match": { "org": &v.org, "session": { "$in": ids } } },
            doc! { "$group": { "_id": { "email": "$email", "session": "$session" }, "ms": { "$sum": "$activeMs" } } },
        ])
        .await?
        .try_collect()
        .await?;
    let spent: HashMap<(String, String), i64> = sums
        .iter()
        .map(|d| {
            let id = d.get_document("_id").cloned().unwrap_or_default();
            ((text(&id, "email"), text(&id, "session")), int(d, "ms"))
        })
        .collect();
    let row = |s: &Document| {
        let email = text(s, "email");
        let ms = spent.get(&(email.clone(), text(s, "id"))).copied();
        json!({
            "id": text(s, "id"), "name": called.get(&email).unwrap_or(&email), "day": text(s, "day"), "startedAt": int(s, "startedAt"),
            "endedAt": opt_int(s, "endedAt"), "task": text(s, "taskTitle"), "note": text(s, "note"), "activeMs": ms.unwrap_or(0),
            "email": email,
        })
    };
    let away: Vec<Value> = claims::approved(records, &v.org, from, to)
        .await?
        .into_iter()
        .filter(|(email, of, _)| of == project && called.contains_key(email))
        .map(|(email, _, minutes)| json!({ "name": called[&email], "email": email, "ms": minutes * MINUTE }))
        .collect();
    Ok(json!({
        "project": { "id": project, "name": name, "client": client }, "sessions": rows.iter().map(row).collect::<Vec<_>>(),
        "away": away,
    }))
}

async fn line(
    records: &Records,
    org: &str,
    g: &Grant,
    day: &str,
) -> ApiResult<(hours::Line, Value, bool)> {
    let days = hours::range(day, day)?;
    let sheet = hours::Sheet::load(records, org, std::slice::from_ref(g), days).await?;
    let sum = sheet.sum(g, day);
    Ok((
        sheet.line(g, day),
        hours::apps(sum),
        sum.is_some_and(|d| flag(d, "detailsGone")),
    ))
}

/// `GET /api/device/day`
pub async fn device_day(records: &Records, org: &str, g: &Grant, day: &str) -> ApiResult<Value> {
    let (line, apps, _) = line(records, org, g, day).await?;
    let (s, _) = settings::read(records, org).await?;
    Ok(json!({
        "day": line, "sessions": sessions(records, org, &g.email, day).await?, "apps": apps,
        "screenshots": shots::of_day(records, org, &g.email, day, &s).await?,
        "attendance": attend::of_day(records, org, &g.email, day).await?,
    }))
}

/// One day of one person with everything the page shows. The viewer may see this person: the caller checked that.
pub async fn day(records: &Records, v: &Viewer, g: &Grant, day: &str) -> ApiResult<Value> {
    let mut out = device_day(records, &v.org, g, day).await?;
    let filter = doc! { "org": &v.org, "email": &g.email, "day": day };
    let rows = all(
        &records.db,
        INTERVALS,
        filter,
        doc! { "startedAt": 1, "_id": 1 },
        2000,
    )
    .await?;
    let apps = |d: &Document| {
        plain(doc! { "apps": d.get_array("apps").cloned().unwrap_or_default() })["apps"].clone()
    };
    let interval = |d: &Document| {
        json!({
            "startedAt": int(d, "startedAt"), "endedAt": int(d, "endedAt"), "activeMs": int(d, "activeMs"), "idleMs": int(d, "idleMs"),
            "keys": int(d, "keys"), "clicks": int(d, "clicks"), "project": text(d, "projectName"), "apps": apps(d),
        })
    };
    let map = places::seen(records, v, g, day, day).await?;
    let of_day = doc! { "values.employee": &g.email, "values.day": day };
    out["intervals"] = json!(rows.iter().map(interval).collect::<Vec<_>>());
    out["places"] = json!(map);
    out["claims"] = json!(claims::list(records, &v.org, of_day, 100).await?);
    out["person"] = json!({ "email": g.email, "name": g.called(), "timeZone": g.zone });
    out["detailsGone"] = json!(line(records, &v.org, g, day).await?.2);
    out["mayDelete"] = json!(v.all || v.email == g.email);
    Ok(out)
}

/// Everything about oneself but the hours: access, consent, computers, who looked.
pub async fn me(records: &Records, v: &Viewer) -> ApiResult<Value> {
    let (s, _) = settings::read(records, &v.org).await?;
    let mut out = json!({
        "email": v.email, "name": v.name, "leads": v.leads(), "manages": v.all, "access": null, "offComputer": s.off_computer.enabled,
        "login": s.login_link,
    });
    if let Some(g) = people::find(records, &v.org, &v.email).await? {
        let text = consent::current(records, &v.org).await?;
        let yes = consent::Consents::load(records, &v.org, &v.email).await?;
        out["access"] = g.json();
        out["presence"] = g.presence();
        out["consent"] = text.json();
        out["consent"]["acceptedAt"] = json!(yes.accepted(&text.version));
        out["consent"]["nameRequired"] = json!(s.asks_name());
        out["consents"] = json!(yes.history());
        out["looks"] = json!(shots::looks(records, &v.org, &v.email).await?);
        out["notices"] = json!(messages::unseen(records, &v.org, &v.email).await?);
        out["unread"] =
            json!(messages::unread(records, &v.org, &v.email, messages::Side::Person).await?);
        out["devices"] = json!(devices(records, v, doc! { "email": &v.email }).await?);
        out["today"] = hours::today(records, &v.org, &g).await?;
    }
    Ok(out)
}

/// The signed-in computers that match, the last one heard of first.
pub async fn devices(records: &Records, v: &Viewer, only: Document) -> ApiResult<Vec<Value>> {
    let mut filter = only;
    filter.extend(doc! { "org": &v.org, "revokedAt": Bson::Null });
    let rows = all(
        &records.db,
        DEVICES,
        filter,
        doc! { "lastSeenAt": -1, "_id": 1 },
        1000,
    )
    .await?;
    let row = |d: &Document| {
        let waiting = d.get_document("waiting").cloned().unwrap_or_default();
        json!({
            "id": text(d, "_id"), "email": text(d, "email"), "name": text(d, "name"), "platform": text(d, "platform"),
            "osName": text(d, "osName"), "osVersion": text(d, "osVersion"), "arch": text(d, "arch"), "appVersion": text(d, "appVersion"),
            "cpuModel": text(d, "cpuModel"), "memoryMb": opt_int(d, "memoryMb"), "resolution": text(d, "resolution"),
            "screens": opt_int(d, "screens"), "timeZone": text(d, "timeZone"), "online": online(d), "state": text(d, "state"),
            "lastSeenAt": int(d, "lastSeenAt"), "createdAt": int(d, "createdAt"), "clockOffsetMs": int(d, "clockOffsetMs"),
            "waiting": int(&waiting, "intervals") + int(&waiting, "screenshots"),
        })
    };
    Ok(rows.iter().map(row).collect())
}

/// The people with access (and those who had it), with what stands between them and tracking.
pub async fn roster(records: &Records, v: &Viewer) -> ApiResult<Vec<Value>> {
    v.must_lead()?;
    let devices = people::last_seen(records, &v.org).await?;
    let version = consent::current(records, &v.org).await?.version;
    let mut out = Vec::new();
    for g in people::list(records, &v.org, v.team()).await? {
        let yes = consent::Consents::load(records, &v.org, &g.email).await?;
        let mut row = g.json();
        row["consentAt"] = json!(yes.accepted(&version));
        row["consentName"] = json!(yes.signed(&version));
        row["devices"] = json!(
            devices
                .iter()
                .filter(|d| text(d, "email") == g.email)
                .count()
        );
        row["lastSeenAt"] = json!(people::seen_at(&devices, &g.email));
        out.push(row);
    }
    Ok(out)
}

// ── Setting an organization up ───────────────────────────────────────────────────────────────────────────────────────

/// The steps of the first run. Each is done once its work is, whoever did it.
pub async fn setup(records: &Records, v: &Viewer) -> ApiResult<Value> {
    v.must_own()?;
    let (s, version): (Settings, i64) = settings::read(records, &v.org).await?;
    let d = coll(&records.db, SETTINGS)
        .find_one(doc! { "_id": format!("{}|setup", v.org) })
        .await?
        .unwrap_or_default();
    let any = async |name: &str| {
        coll(&records.db, name)
            .find_one(doc! { "org": &v.org })
            .await
            .map(|d| d.is_some())
    };
    let (people, computers) = (any(ACCESS).await?, any(DEVICES).await?);
    let text = consent::current(records, &v.org).await?;
    let read = crate::store::text(&d, "consent") == text.version;
    Ok(json!({
        "steps": [
            { "id": "settings", "done": version > 0 },
            { "id": "consent", "done": read },
            { "id": "people", "done": people },
            { "id": "app", "done": computers },
        ],
        "hidden": flag(&d, "hidden"), "consent": text.json(), "login": s.login_link,
        "releases": releases::list(records, "", true).await?.len(),
    }))
}

/// An owner read the consent text their people will see, or wants the steps out of the way.
pub async fn setup_step(
    records: &Records,
    v: &Viewer,
    consent_version: Option<&str>,
    hidden: Option<bool>,
) -> ApiResult<Value> {
    v.must_own()?;
    let mut set = doc! { "org": &v.org, "by": &v.email, "at": now() };
    if let Some(version) = consent_version {
        set.insert("consent", version);
    }
    if let Some(hidden) = hidden {
        set.insert("hidden", hidden);
    }
    let id = doc! { "_id": format!("{}|setup", v.org) };
    coll(&records.db, SETTINGS)
        .update_one(id, doc! { "$set": set })
        .upsert(true)
        .await?;
    setup(records, v).await
}
