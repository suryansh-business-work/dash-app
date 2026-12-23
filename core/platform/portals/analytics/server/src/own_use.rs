//! How DashApp's own portals are used by the organization's people: every portal tells it (`<portal>.usage.created`,
//! sent by the shared UI through the engine's `usage.rs`). Pages opened and clicks are counted here; the whole visit is
//! kept as a replay (replays.rs) only where owners switched replays on. People are hashes from the start: the board
//! counts them and never names them. Owners and admins read it; the platform team reads all organizations at once.

use crate::business::{Board, Slice, Table};
use crate::departments::{line, parts, trend, up};
use crate::period::{PeriodQuery, Window, day_key};
use crate::replays;
use crate::routes::{manager, scope, window_json};
use crate::store::{self, coll};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

const VIEWS: &str = "_own_views";
const CLICKS: &str = "_own_clicks";
const SETTINGS: &str = "_own_settings";
/// Counts are kept this long.
const KEEP_DAYS: i64 = 400;
const SHOWN: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct OwnSettings {
    /// Count pages and clicks of the people of the organization.
    pub count: bool,
    /// Keep whole visits to watch again.
    pub replay: bool,
    /// Days a replay is kept, 1 to 90.
    pub replay_days: i64,
}

impl Default for OwnSettings {
    fn default() -> Self {
        Self {
            count: true,
            replay: false,
            replay_days: 30,
        }
    }
}

pub async fn settings(db: &Database, org: &str) -> ApiResult<OwnSettings> {
    let found = coll(db, SETTINGS).find_one(doc! { "_id": org }).await?;
    Ok(found
        .and_then(|d| {
            d.get_str("v")
                .ok()
                .and_then(|v| serde_json::from_str(v).ok())
        })
        .unwrap_or_default())
}

pub async fn save_settings(
    records: &Records,
    org: &str,
    by: &str,
    s: OwnSettings,
) -> ApiResult<OwnSettings> {
    if !(1..=90).contains(&s.replay_days) {
        let mut e = portal_engine::values::FieldErrors::new();
        e.insert("replayDays".into(), "Keep replays 1 to 90 days.".into());
        return Err(ApiError::invalid(e));
    }
    let v = serde_json::to_string(&s).unwrap_or_default();
    coll(&records.db, SETTINGS)
        .update_one(
            doc! { "_id": org },
            doc! { "$set": { "v": v, "by": by, "at": DateTime::now() } },
        )
        .upsert(true)
        .await?;
    if !s.replay {
        replays::forget_org(&records.db, org).await?;
    }
    crate::audit::publish(
        records,
        org,
        by,
        "own-use-settings.updated",
        (org, "Use of DashApp"),
        json!(s),
    )
    .await;
    Ok(s)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    for name in [VIEWS, CLICKS] {
        coll(db, name)
            .create_indexes([
                store::index(doc! { "orgId": 1, "at": 1 }, false),
                store::index(doc! { "at": 1 }, false),
                store::gone_after("endsAt", Duration::ZERO),
            ])
            .await?;
    }
    replays::ensure_indexes(db).await
}

fn s(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .chars()
        .take(120)
        .collect()
}

/// The portal a batch came from, when it is one: `<portal>.usage.created` sent by that portal.
fn portal_of(ev: &Envelope) -> Option<&str> {
    let portal = ev.kind.strip_suffix(".usage.created")?;
    (portal == ev.source && !portal.is_empty() && !ev.org_id.is_empty()).then_some(portal)
}

/// Counts the pages opened and the clicks of a batch, and keeps it for a replay where that is on.
pub async fn hear(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(portal) = portal_of(ev) else {
        return Ok(());
    };
    let db = &records.db;
    let org = &ev.org_id;
    let set = settings(db, org).await.map_err(|e| e.message)?;
    let v = &ev.data["values"];
    let (session, person) = (s(v, "session"), s(v, "person"));
    let steps = v["steps"].as_array().cloned().unwrap_or_default();
    if set.count {
        let ends = DateTime::from_millis(store::now() + KEEP_DAYS * crate::period::DAY_MS);
        let mut page = String::new();
        let (mut views, mut clicks) = (Vec::new(), Vec::new());
        for step in &steps {
            let at = DateTime::from_millis(step["t"].as_i64().unwrap_or_else(store::now));
            let base = doc! { "orgId": org, "portal": portal, "session": &session, "person": &person, "at": at, "endsAt": ends };
            match step["k"].as_str() {
                Some("view") => {
                    page = s(step, "page");
                    let mut d = base;
                    d.insert("page", &page);
                    views.push(d);
                }
                Some("click") => {
                    let mut d = base;
                    d.insert("page", &page);
                    d.insert("label", s(step, "label"));
                    d.insert("kind", s(step, "kind"));
                    clicks.push(d);
                }
                _ => {}
            }
        }
        for (name, rows) in [(VIEWS, views), (CLICKS, clicks)] {
            if !rows.is_empty() {
                coll(db, name)
                    .insert_many(rows)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    if set.replay {
        replays::keep(
            db,
            org,
            portal,
            (&session, &person),
            &steps,
            set.replay_days,
        )
        .await
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    pub portal: String,
    pub page: String,
    pub person: String,
    pub session: String,
    pub label: String,
    pub at: i64,
}

fn seen_of(d: &Document) -> Seen {
    let t = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
    Seen {
        portal: t("portal"),
        page: t("page"),
        person: t("person"),
        session: t("session"),
        label: t("label"),
        at: d
            .get_datetime("at")
            .map(|x| x.timestamp_millis())
            .unwrap_or(0),
    }
}

async fn between(
    db: &Database,
    name: &str,
    org: Option<&str>,
    (from, to): (i64, i64),
) -> ApiResult<Vec<Seen>> {
    let mut f =
        doc! { "at": { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) } };
    if let Some(o) = org {
        f.insert("orgId", o);
    }
    let rows: Vec<Document> = coll(db, name)
        .find(f)
        .limit(200_000)
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().map(seen_of).collect())
}

fn distinct<'a>(list: impl Iterator<Item = &'a str>) -> f64 {
    list.collect::<HashSet<_>>().len() as f64
}

/// Pages and clicks of both periods as a dashboard, with the most clicked elements beside it.
pub fn board(
    [views, before]: [&[Seen]; 2],
    [clicks, clicked_before]: [&[Seen]; 2],
    w: &Window,
) -> (Board, Vec<Value>) {
    let people = |l: &[Seen]| Some(distinct(l.iter().map(|x| x.person.as_str())));
    let visits = |l: &[Seen]| Some(distinct(l.iter().map(|x| x.session.as_str())));
    let many = |l: &[Seen]| Some(l.len() as f64);
    let tiles = vec![
        up(
            "dashapp-people",
            "People",
            "number",
            [people(views), people(before)],
            "People of the organization who opened a page.",
        ),
        up(
            "dashapp-visits",
            "Visits",
            "number",
            [visits(views), visits(before)],
            "Open tabs, each counted once.",
        ),
        up(
            "dashapp-pages",
            "Pages opened",
            "number",
            [many(views), many(before)],
            "",
        ),
        up(
            "dashapp-clicks",
            "Clicks",
            "number",
            [many(clicks), many(clicked_before)],
            "",
        ),
    ];
    let mut by_day: BTreeMap<String, HashSet<&str>> = BTreeMap::new();
    for v in views {
        by_day
            .entry(day_key(v.at, w.offset))
            .or_default()
            .insert(&v.person);
    }
    let people_days = w
        .buckets
        .iter()
        .map(|b| by_day.get(b).map_or(0.0, |p| p.len() as f64));
    let daily = trend(
        "dashapp-days",
        "People and pages per day",
        "number",
        vec![
            crate::business::Line {
                key: "people".into(),
                label: "People".into(),
                values: people_days.collect(),
            },
            line(
                "pages",
                "Pages opened",
                views.iter().map(|v| (v.at, 1.0)),
                w,
            ),
        ],
        w,
    );
    let mut portals: HashMap<&str, f64> = HashMap::new();
    for v in views {
        *portals.entry(&v.portal).or_default() += 1.0;
    }
    let mut slices: Vec<Slice> = portals
        .into_iter()
        .map(|(p, n)| Slice {
            key: p.into(),
            label: p.into(),
            value: n,
        })
        .collect();
    slices.sort_by(|a, b| b.value.total_cmp(&a.value).then(a.key.cmp(&b.key)));
    let mut pages: HashMap<(String, String), (f64, HashSet<&str>)> = HashMap::new();
    for v in views {
        let e = pages.entry((v.portal.clone(), v.page.clone())).or_default();
        e.0 += 1.0;
        e.1.insert(&v.person);
    }
    let mut rows: Vec<(String, Vec<Option<f64>>)> = pages
        .into_iter()
        .map(|((portal, page), (n, who))| {
            (
                format!("{portal} {page}"),
                vec![Some(n), Some(who.len() as f64)],
            )
        })
        .collect();
    rows.sort_by(|a, b| {
        b.1[0]
            .unwrap_or(0.0)
            .total_cmp(&a.1[0].unwrap_or(0.0))
            .then(a.0.cmp(&b.0))
    });
    rows.truncate(SHOWN);
    let table = (!rows.is_empty()).then(|| Table {
        title: "Most opened pages".into(),
        columns: vec![("Opened".into(), "number"), ("People".into(), "number")],
        rows,
    });
    let mut counted: HashMap<(&str, &str, &str), u64> = HashMap::new();
    for c in clicks.iter().filter(|c| !c.label.is_empty()) {
        *counted.entry((&c.portal, &c.page, &c.label)).or_default() += 1;
    }
    let mut top: Vec<Value> = counted
        .into_iter()
        .map(|((portal, page, label), n)| json!({ "portal": portal, "page": page, "label": label, "clicks": n }))
        .collect();
    top.sort_by(|a, b| {
        b["clicks"]
            .as_u64()
            .cmp(&a["clicks"].as_u64())
            .then(a["label"].to_string().cmp(&b["label"].to_string()))
    });
    top.truncate(SHOWN);
    let b = Board {
        tiles,
        trends: vec![daily],
        breakdowns: vec![parts(
            "dashapp-portals",
            "Pages opened by portal",
            "number",
            slices,
        )],
        table,
    };
    (b, top)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct All {
    /// For the platform team: every organization at once.
    all: bool,
}

pub async fn use_of(db: &Database, org: &str, q: &PeriodQuery, all: bool) -> ApiResult<Value> {
    let (w, _) = scope(db, org, q).await?;
    let only = (!all).then_some(org);
    let views = between(db, VIEWS, only, (w.from, w.to)).await?;
    let before = between(db, VIEWS, only, (w.prev_from, w.prev_to)).await?;
    let clicks = between(db, CLICKS, only, (w.from, w.to)).await?;
    let clicked = between(db, CLICKS, only, (w.prev_from, w.prev_to)).await?;
    let (b, top) = board([&views, &before], [&clicks, &clicked], &w);
    Ok(
        json!({ "window": window_json(&w), "board": b, "clicks": top, "settings": settings(db, org).await?, "all": all }),
    )
}

async fn read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(a): Query<All>,
) -> ApiResult<Json<Value>> {
    let user = manager(
        &state,
        &headers,
        &org,
        "see how the people of the organization use DashApp",
    )
    .await?;
    if a.all && !user.admin {
        return Err(ApiError::forbidden(
            "Every organization at once is for dashapp's platform team.",
        ));
    }
    Ok(Json(use_of(&state.records.db, &org, &q, a.all).await?))
}

async fn read_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<OwnSettings>> {
    manager(
        &state,
        &headers,
        &org,
        "see how the people of the organization use DashApp",
    )
    .await?;
    Ok(Json(settings(&state.records.db, &org).await?))
}

async fn write_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<OwnSettings>,
) -> ApiResult<Json<OwnSettings>> {
    let user = manager(
        &state,
        &headers,
        &org,
        "choose what is kept of the use of DashApp",
    )
    .await?;
    Ok(Json(
        save_settings(&state.records, &org, &user.email, s).await?,
    ))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/dashapp-use", get(read))
        .route(
            "/o/{org}/analytics/dashapp-use/settings",
            get(read_settings).put(write_settings),
        )
        .merge(replays::router())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fortnight, noon, value};

    fn seen(day: i64, portal: &str, page: &str, person: &str, label: &str) -> Seen {
        Seen {
            portal: portal.into(),
            page: page.into(),
            person: person.into(),
            session: format!("{person}-s"),
            label: label.into(),
            at: noon(day),
        }
    }

    #[test]
    fn counts_people_pages_and_clicks() {
        let w = fortnight();
        let views = [
            seen(3, "crm", "/o/:org/m/deals", "p1", ""),
            seen(3, "crm", "/o/:org/m/deals", "p2", ""),
            seen(4, "hr", "/o/:org/m/employees", "p1", ""),
        ];
        let clicks = [
            seen(3, "crm", "/o/:org/m/deals", "p1", "Save"),
            seen(3, "crm", "/o/:org/m/deals", "p2", "Save"),
            seen(3, "crm", "x", "p2", ""),
        ];
        let (b, top) = board([&views, &[]], [&clicks, &[]], &w);
        assert_eq!(value(&b.tiles, "dashapp-people"), Some(2.0));
        assert_eq!(value(&b.tiles, "dashapp-visits"), Some(2.0));
        assert_eq!(value(&b.tiles, "dashapp-pages"), Some(3.0));
        assert_eq!(value(&b.tiles, "dashapp-clicks"), Some(3.0));
        assert_eq!(b.breakdowns[0].slices[0].key, "crm");
        let t = b.table.unwrap();
        assert_eq!(
            t.rows[0],
            ("crm /o/:org/m/deals".to_owned(), vec![Some(2.0), Some(2.0)])
        );
        assert_eq!(top.len(), 1);
        assert_eq!(top[0]["clicks"], 2.0);
        assert_eq!(b.trends[0].series[0].values.iter().sum::<f64>(), 3.0);
        let (empty, none) = board([&[], &[]], [&[], &[]], &w);
        assert!(empty.table.is_none() && none.is_empty());
    }

    #[test]
    fn only_a_portals_own_batches_count() {
        let ev = |kind: &str, source: &str, org: &str| {
            Envelope::new(kind, source, org, "usage", 0, json!({}))
        };
        assert_eq!(
            portal_of(&ev("crm.usage.created", "crm", "acme")),
            Some("crm")
        );
        assert_eq!(portal_of(&ev("crm.usage.created", "hr", "acme")), None);
        assert_eq!(portal_of(&ev("crm.usage.created", "crm", "")), None);
        assert_eq!(portal_of(&ev("crm.deals.created", "crm", "acme")), None);
        assert_eq!(OwnSettings::default().replay_days, 30);
    }
}
