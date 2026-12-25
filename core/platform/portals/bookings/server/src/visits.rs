//! How many opened the page of an event or a service, and how many booked, for each day. Only a number for each day and
//! page is kept: nothing about who it was, no address and no cookie. The country is not kept, because this portal is not
//! told it.

use crate::bookings;
use crate::cx::{Cx, Read, bad, now};
use crate::events;
use crate::ratings;
use crate::setup::Setup;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const COLL: &str = "_visits";
/// How many days one report may have.
const MOST: i64 = 366;

/// Somebody opened the page of `id`, a record of `module`.
pub async fn seen(cx: Cx<'_>, setup: &Setup, module: &str, id: &str) -> ApiResult<()> {
    let day = setup.zone.day(now());
    let one = doc! { "_id": format!("{}/{day}/{id}", cx.org) };
    let set = doc! {
        "$inc": { "views": 1_i64 },
        "$setOnInsert": { "orgId": cx.org, "day": &day, "module": module, "item": id, "at": DateTime::now() },
    };
    cx.coll(COLL).update_one(one, set).upsert(true).await?;
    Ok(())
}

/// Which days and pages somebody asks about.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Asked {
    /// How many days back, today with them; 30 when it is left out.
    pub days: i64,
    /// Only this event or service (id).
    pub item: String,
}

#[derive(Default)]
struct Tally {
    views: i64,
    bookings: i64,
}

/// One figure for each day and page.
struct Row {
    day: String,
    module: String,
    item: String,
    views: i64,
    bookings: i64,
}

fn row(d: &Document) -> Row {
    let t = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
    let n = |k: &str| {
        let long = d.get_i64(k).ok();
        long.or_else(|| d.get_i32(k).ok().map(i64::from))
            .unwrap_or(0)
    };
    Row {
        day: t("day"),
        module: t("module"),
        item: t("item"),
        views: n("views"),
        bookings: n("bookings"),
    }
}

/// What the pages were opened, and what visitors booked themselves: what the team wrote down did not come from a page.
async fn rows(cx: Cx<'_>, setup: &Setup, from: &str, item: &str) -> ApiResult<Vec<Row>> {
    let mut seen = doc! { "orgId": cx.org, "day": { "$gte": from } };
    if !item.is_empty() {
        seen.insert("item", item);
    }
    let seen: Vec<Document> = cx.coll(COLL).find(seen).await?.try_collect().await?;
    let start = DateTime::from_millis(setup.zone.at(from, 0));
    let mut made = doc! { "orgId": cx.org, "deletedAt": null, "createdAt": { "$gte": start }, "values.channel": { "$ne": "staff" } };
    if !item.is_empty() {
        made.insert(
            "$or",
            vec![
                doc! { "values.event": item },
                doc! { "values.service": item },
            ],
        );
    }
    let day = doc! { "$dateToString": { "date": "$createdAt", "format": "%Y-%m-%d", "timezone": &setup.zone.name } };
    let event = doc! { "$eq": ["$values.kind", "event"] };
    let pipeline = vec![
        doc! { "$match": made },
        doc! { "$group": {
            "_id": { "day": day, "item": { "$ifNull": ["$values.event", "$values.service"] } }, "bookings": { "$sum": 1_i64 },
            "module": { "$first": { "$cond": [event, events::MODULE, "services"] } },
        } },
        doc! { "$project": { "day": "$_id.day", "item": "$_id.item", "module": 1, "bookings": 1 } },
    ];
    let booked = cx.coll(bookings::MODULE).aggregate(pipeline).await?;
    let booked: Vec<Document> = booked.try_collect().await?;
    Ok(seen.iter().chain(&booked).map(row).collect())
}

/// Views and bookings for each day and for each page, with the ratings of each.
pub async fn report(cx: Cx<'_>, setup: &Setup, a: &Asked) -> ApiResult<Value> {
    let n = if a.days == 0 { 30 } else { a.days };
    if !(1..=MOST).contains(&n) {
        return Err(bad("days", format!("Ask for 1 to {MOST} days.")));
    }
    let today = setup.zone.day(now());
    let from = add_days(&today, 1 - n);
    let rows = rows(cx, setup, &from, &a.item).await?;
    let mut days: BTreeMap<String, Tally> = (0..n)
        .map(|i| (add_days(&from, i), Tally::default()))
        .collect();
    let mut pages: BTreeMap<(String, String), Tally> = BTreeMap::new();
    for r in rows {
        let page = pages.entry((r.module, r.item)).or_default();
        for t in days.get_mut(&r.day).into_iter().chain([page]) {
            t.views += r.views;
            t.bookings += r.bookings;
        }
    }
    let rated = cx
        .find(ratings::MODULE, doc! {}, doc! { "createdAt": -1 })
        .await?;
    let mut items = Vec::new();
    for ((module, id), t) in &pages {
        let field = if module == events::MODULE {
            "event"
        } else {
            "service"
        };
        let of: Vec<_> = rated.iter().filter(|r| r.v.s(field) == id).collect();
        // What was deleted since has no name.
        let name = cx.get(module, id).await.map_or_else(
            |_| String::new(),
            |r| format!("{}{}", r.v.s("title"), r.v.s("name")),
        );
        items.push(json!({
            "kind": field, "id": id, "name": name, "views": t.views, "bookings": t.bookings, "rating": ratings::mean(&of),
        }));
    }
    items.sort_by_key(|i| std::cmp::Reverse((i["views"].as_i64(), i["bookings"].as_i64())));
    items.truncate(200);
    let sum = |pick: fn(&Tally) -> i64| days.values().map(pick).sum::<i64>();
    let here = |r: &&crate::cx::Rec| {
        a.item.is_empty() || r.v.s("event") == a.item || r.v.s("service") == a.item
    };
    let shown: Vec<_> = rated.iter().filter(here).collect();
    Ok(json!({
        "days": days.keys().collect::<Vec<_>>(), "views": days.values().map(|t| t.views).collect::<Vec<_>>(),
        "bookings": days.values().map(|t| t.bookings).collect::<Vec<_>>(), "items": items,
        "total": { "views": sum(|t| t.views), "bookings": sum(|t| t.bookings) }, "rating": ratings::mean(&shown),
    }))
}
