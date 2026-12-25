//! The overview: KPI values and chart data built from the definition's `kpis` and `widgets` (README "Kpi", "Widget").

use crate::cache::{Ask, read_from};
use crate::def::{
    ChartType, FieldType, Filter, Format, Kpi, KpiKind, Module, Op, Widget, WidgetKind,
};
use crate::error::{ApiError, ApiResult};
use crate::records::{Records, module_of};
use crate::values::{civil_from_days, days_from_civil, parse_date};
use futures::TryStreamExt;
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;

pub const TREND_DAYS: i64 = 30;
/// Linked records a group chart over a `ref` field looks at (the largest groups).
const REF_GROUPS: i64 = 50;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct KpiValue {
    pub id: String,
    pub label: String,
    pub value: Option<f64>,
    pub format: Format,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Series {
    pub key: String,
    pub label: String,
    pub data: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ChartSpec {
    pub id: String,
    pub title: String,
    pub description: String,
    #[serde(rename = "type")]
    pub kind: ChartType,
    pub axis: &'static str,
    pub labels: Vec<String>,
    pub series: Vec<Series>,
    pub format: Format,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

/// A time zone name MongoDB can use (`Asia/Kolkata`, `UTC`, `+05:30`).
pub fn valid_tz(tz: &str) -> bool {
    (1..=40).contains(&tz.len())
        && tz
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/_+-:".contains(&c))
}

/// Today's date in UTC (`YYYY-MM-DD`), for when the browser did not send one.
pub fn utc_today() -> String {
    civil_from_days(DateTime::now().timestamp_millis().div_euclid(86_400_000))
}

/// The last `TREND_DAYS` dates ending with `today`, oldest first.
pub fn trend_days(today: &str) -> Vec<String> {
    let (y, m, d) = parse_date(today).unwrap_or((1970, 1, 1));
    let end = days_from_civil(y, m, d);
    (0..TREND_DAYS)
        .rev()
        .map(|i| civil_from_days(end - i))
        .collect()
}

/// A MongoDB filter for definition filters. `$today` becomes the viewer's date.
pub fn compile(filters: &[Filter], today: &str) -> ApiResult<Vec<Document>> {
    filters
        .iter()
        .map(|f| {
            let value = if f.value == Value::String("$today".into()) {
                Value::String(today.into())
            } else {
                f.value.clone()
            };
            let v = bson::to_bson(&value).map_err(|e| ApiError::internal(&e))?;
            let path = format!("values.{}", f.field);
            Ok(match f.op {
                Op::Eq => doc! { path: v },
                Op::Ne => doc! { path: { "$ne": v } },
                Op::In => doc! { path: { "$in": v } },
                Op::Nin => doc! { path: { "$nin": v } },
                Op::Lte => doc! { path: { "$lte": v } },
                Op::Gte => doc! { path: { "$gte": v } },
            })
        })
        .collect()
}

/// Live records of `module` in `org`; only the viewer's own when `viewer` is set and the module has an owner.
fn scope(org: &str, module: &Module, viewer: Option<&str>) -> Document {
    let mut d = doc! { "orgId": org, "deletedAt": Bson::Null };
    if let (Some(field), Some(email)) = (&module.owner, viewer) {
        d.insert(format!("values.{field}"), email);
    }
    d
}

fn matcher(
    org: &str,
    module: &Module,
    viewer: Option<&str>,
    filters: &[Filter],
    today: &str,
) -> ApiResult<Document> {
    let mut and = vec![scope(org, module, viewer)];
    and.extend(compile(filters, today)?);
    Ok(doc! { "$and": and })
}

fn as_f64(b: Option<&Bson>) -> f64 {
    match b {
        Some(Bson::Double(d)) => *d,
        Some(Bson::Int32(i)) => f64::from(*i),
        #[allow(clippy::cast_precision_loss)]
        Some(Bson::Int64(i)) => *i as f64,
        _ => 0.0,
    }
}

fn currency_of(module: &Module, field: Option<&str>) -> Option<String> {
    field
        .and_then(|f| module.field(f))
        .filter(|f| f.kind == FieldType::Currency)
        .and_then(|f| f.currency.clone())
}

/// One KPI. `viewer`: the email a member's view is limited to (owned modules only), or None.
pub async fn kpi(
    records: &Records,
    org: &str,
    k: &Kpi,
    today: &str,
    viewer: Option<&str>,
) -> ApiResult<KpiValue> {
    let def = records.def_for(org);
    let module = module_of(&def, &k.module)?;
    let coll = records.coll(&k.module);
    #[allow(clippy::cast_precision_loss)]
    let value = match k.kind {
        KpiKind::Count => Some(
            coll.count_documents(matcher(org, module, viewer, &k.filters, today)?)
                .await? as f64,
        ),
        KpiKind::Ratio => {
            let part = coll
                .count_documents(matcher(org, module, viewer, &k.filters, today)?)
                .await?;
            let whole = coll
                .count_documents(matcher(org, module, viewer, &k.of, today)?)
                .await?;
            (whole > 0).then_some(part as f64 / whole as f64)
        }
        KpiKind::Sum => {
            let field = k.field.as_deref().unwrap_or_default();
            let row = coll
                .aggregate(vec![
                    doc! { "$match": matcher(org, module, viewer, &k.filters, today)? },
                    doc! { "$group": { "_id": Bson::Null, "total": { "$sum": { "$ifNull": [format!("$values.{field}"), 0] } } } },
                ])
                .await?
                .try_next()
                .await?;
            Some(row.map_or(0.0, |r| as_f64(r.get("total"))))
        }
    };
    Ok(KpiValue {
        id: k.id.clone(),
        label: k.label.clone(),
        value,
        format: k.format,
        currency: if k.format == Format::Currency {
            currency_of(module, k.field.as_deref())
        } else {
            None
        },
        hint: k.hint.clone(),
    })
}

pub async fn chart(
    records: &Records,
    org: &str,
    w: &Widget,
    tz: &str,
    today: &str,
    viewer: Option<&str>,
) -> ApiResult<ChartSpec> {
    let def = records.def_for(org);
    let module = module_of(&def, &w.module)?;
    let field = module.field(&w.field);
    let value_expr: Bson = match &w.sum_field {
        Some(s) => doc! { "$sum": { "$ifNull": [format!("$values.{s}"), 0] } }.into(),
        None => doc! { "$sum": 1 }.into(),
    };
    let base = scope(org, module, viewer);
    let path = format!("$values.{}", w.field);
    let (labels, keys, axis, pipeline): (Vec<String>, Vec<Bson>, &str, Vec<Document>) = match w.kind
    {
        WidgetKind::Group => {
            let f = field.ok_or_else(|| ApiError::internal(&"widget field"))?;
            let mut p = vec![doc! { "$match": base }];
            if f.kind.is_list() {
                p.push(doc! { "$unwind": &path });
            }
            p.push(doc! { "$group": { "_id": &path, "v": value_expr } });
            match f.kind {
                FieldType::Boolean => (
                    vec!["Yes".into(), "No".into()],
                    vec![Bson::Boolean(true), Bson::Boolean(false)],
                    "category",
                    p,
                ),
                FieldType::Tags => {
                    p.push(doc! { "$match": { "_id": { "$ne": Bson::Null } } });
                    p.push(doc! { "$sort": { "v": -1, "_id": 1 } });
                    p.push(doc! { "$limit": 12 });
                    (vec![], vec![], "category", p)
                }
                FieldType::Ref => {
                    // By linked record; their titles are looked up (and equal titles merged) below.
                    p.push(doc! { "$match": { "_id": { "$ne": Bson::Null } } });
                    p.push(doc! { "$sort": { "v": -1, "_id": 1 } });
                    p.push(doc! { "$limit": REF_GROUPS });
                    (vec![], vec![], "category", p)
                }
                _ => (
                    f.options.iter().map(|o| o.label.clone()).collect(),
                    f.options
                        .iter()
                        .map(|o| Bson::String(o.value.clone()))
                        .collect(),
                    "category",
                    p,
                ),
            }
        }
        WidgetKind::Trend => {
            let days = trend_days(today);
            let first = days[0].clone();
            let (match_doc, date_expr) = match field.map(|f| f.kind) {
                Some(FieldType::Date) => (doc! { &path[1..]: { "$gte": &first, "$lte": today } }, Bson::String(path.clone())),
                Some(FieldType::Datetime) => (
                    doc! { &path[1..]: { "$ne": Bson::Null } },
                    doc! { "$dateToString": { "format": "%Y-%m-%d", "timezone": tz, "date": { "$dateFromString": { "dateString": &path } } } }.into(),
                ),
                _ => {
                    let (y, m, d) = parse_date(&first).unwrap_or((1970, 1, 1));
                    let since = DateTime::from_millis((days_from_civil(y, m, d) - 1) * 86_400_000);
                    (doc! { "createdAt": { "$gte": since } }, doc! { "$dateToString": { "format": "%Y-%m-%d", "timezone": tz, "date": "$createdAt" } }.into())
                }
            };
            let mut m = base;
            m.extend(match_doc);
            let p = vec![
                doc! { "$match": m },
                doc! { "$group": { "_id": date_expr, "v": value_expr } },
            ];
            let keys = days.iter().map(|d| Bson::String(d.clone())).collect();
            (days, keys, "date", p)
        }
    };
    let rows: Vec<Document> = records
        .coll(&w.module)
        .aggregate(pipeline)
        .await
        .map_err(|e| {
            if e.to_string().contains("timezone") {
                ApiError::bad_request("Unknown time zone.")
            } else {
                ApiError::from(e)
            }
        })?
        .try_collect()
        .await?;
    let link = field
        .filter(|f| w.kind == WidgetKind::Group && f.kind == FieldType::Ref)
        .and_then(|f| f.module.as_deref());
    let (labels, data) = if let Some(target) = link {
        let ids: Vec<String> = rows
            .iter()
            .filter_map(|r| r.get_str("_id").ok().map(str::to_owned))
            .collect();
        let titles = records.titles(org, target, &ids).await?;
        group_by_title(&rows, &titles)
    } else if keys.is_empty() {
        // Tags: the most used, in the order MongoDB returned them.
        rows.iter()
            .map(|r| {
                (
                    r.get_str("_id").unwrap_or_default().to_owned(),
                    as_f64(r.get("v")),
                )
            })
            .unzip()
    } else {
        // An option the organization hid shows only while records still have it.
        let hidden = |k: &Bson| {
            field.is_some_and(|f| {
                f.options
                    .iter()
                    .any(|o| o.hidden && k.as_str() == Some(o.value.as_str()))
            })
        };
        keys.iter()
            .zip(labels)
            .map(|(k, label)| {
                let v = rows
                    .iter()
                    .find(|r| r.get("_id") == Some(k))
                    .map_or(0.0, |r| as_f64(r.get("v")));
                (k, label, v)
            })
            .filter(|(k, _, v)| *v != 0.0 || !hidden(k))
            .map(|(_, label, v)| (label, v))
            .unzip()
    };
    let currency = w
        .sum_field
        .as_deref()
        .and_then(|s| currency_of(module, Some(s)));
    Ok(ChartSpec {
        id: w.id.clone(),
        title: w.title.clone(),
        description: w.description.clone(),
        kind: w.chart,
        axis,
        labels,
        series: vec![Series {
            key: w.id.clone(),
            label: w.title.clone(),
            data,
        }],
        format: if currency.is_some() {
            Format::Currency
        } else {
            Format::Number
        },
        currency,
    })
}

/// Labels and values of a group chart over a `ref` field: rows `{ _id: record id, v }` become the linked records'
/// titles (records that no longer exist show their id), equal titles add up, largest first, at most 12.
fn group_by_title(
    rows: &[Document],
    titles: &HashMap<String, (String, bool)>,
) -> (Vec<String>, Vec<f64>) {
    let mut groups: Vec<(String, f64)> = Vec::new();
    for r in rows {
        let id = r.get_str("_id").unwrap_or_default();
        let label = titles
            .get(id)
            .map(|t| t.0.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| id.to_owned());
        let v = as_f64(r.get("v"));
        match groups.iter_mut().find(|g| g.0 == label) {
            Some(g) => g.1 += v,
            None => groups.push((label, v)),
        }
    }
    groups.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    groups.truncate(12);
    groups.into_iter().unzip()
}

/// Does a number or chart of the overview show a `private` field of `module`?
fn shows_private(module: &Module, fields: &[Option<&str>]) -> bool {
    let mut fields = fields.iter().flatten().filter_map(|f| module.field(f));
    fields.any(|f| f.private)
}

/// Every KPI and chart of the portal, featured first.
pub async fn summary(
    records: &Records,
    org: &str,
    tz: &str,
    today: &str,
    viewer: Option<&str>,
    platform: bool,
) -> ApiResult<Value> {
    if !valid_tz(tz) {
        return Err(ApiError::bad_request("Unknown time zone."));
    }
    if parse_date(today).is_none() {
        return Err(ApiError::bad_request("today must be YYYY-MM-DD."));
    }
    let own = records.def_for(org);
    let def = records.def.clone();
    // Numbers of a module only the platform team may open stay with the platform team.
    let shown = |module: &str| platform || !def.admin_only(module);
    let mut kpis: Vec<&Kpi> = def.kpis.iter().filter(|k| shown(&k.module)).collect();
    kpis.sort_by_key(|k| !k.featured);
    let mut widgets: Vec<&Widget> = def.widgets.iter().filter(|w| shown(&w.module)).collect();
    widgets.sort_by_key(|w| !w.featured);
    let private = kpis
        .iter()
        .map(|k| (&k.module, [k.field.as_deref(), None]))
        .chain(widgets.iter().map(|w| {
            let fields = [Some(w.field.as_str()), w.sum_field.as_deref()];
            (&w.module, fields)
        }))
        .any(|(m, fields)| def.module(m).is_some_and(|m| shows_private(m, &fields)));
    let read: Vec<&Module> = kpis
        .iter()
        .map(|k| &k.module)
        .chain(widgets.iter().map(|w| &w.module))
        .filter_map(|m| def.module(m))
        .collect();
    let ask = Ask {
        org,
        def: &own,
        what: "summary",
        modules: read.iter().flat_map(|m| read_from(m)).collect(),
        // Who asks only matters where records have an owner.
        viewer: json!([
            viewer.filter(|_| read.iter().any(|m| m.owner.is_some())),
            platform
        ]),
        query: format!("{tz} {today}"),
    };
    let load = async {
        let mut kv = Vec::new();
        for k in &kpis {
            kv.push(kpi(records, org, k, today, viewer).await?);
        }
        let mut charts = Vec::new();
        for w in &widgets {
            charts.push(chart(records, org, w, tz, today, viewer).await?);
        }
        Ok(json!({ "kpis": kv, "charts": charts }))
    };
    if private {
        load.await
    } else {
        records.cache.read(&ask, load).await
    }
}

/// How much waits on each page that says so: `{ section: count }`, without the pages where nothing waits.
/// `open`: the modules a member may see, when they may open only some pages.
pub async fn waiting(
    records: &Records,
    org: &str,
    today: &str,
    viewer: Option<&str>,
    platform: bool,
    open: Option<&[String]>,
) -> ApiResult<Value> {
    if parse_date(today).is_none() {
        return Err(ApiError::bad_request("today must be YYYY-MM-DD."));
    }
    let own = records.def_for(org);
    let def = records.def.clone();
    let shown = |k: &Kpi| {
        (platform || !def.admin_only(&k.module))
            && open.is_none_or(|modules| modules.contains(&k.module))
    };
    let pages: Vec<(&str, &Kpi)> = def
        .sections
        .iter()
        .filter(|s| platform || !s.admin)
        .filter_map(|s| {
            let id = s.waiting.as_ref()?;
            let k = def.kpis.iter().find(|k| k.id == *id && shown(k))?;
            Some((s.id.as_str(), k))
        })
        .collect();
    let read: Vec<&Module> = pages
        .iter()
        .filter_map(|(_, k)| def.module(&k.module))
        .collect();
    let ids: Vec<&str> = pages.iter().map(|(id, _)| *id).collect();
    let ask = Ask {
        org,
        def: &own,
        what: "waiting",
        modules: read.iter().flat_map(|m| read_from(m)).collect(),
        viewer: json!(viewer.filter(|_| read.iter().any(|m| m.owner.is_some()))),
        query: format!("{today} {}", ids.join(" ")),
    };
    let load = async {
        let mut counts = serde_json::Map::new();
        for (id, k) in &pages {
            let module = module_of(&own, &k.module)?;
            let filter = matcher(org, module, viewer, &k.filters, today)?;
            let n = records.coll(&k.module).count_documents(filter).await?;
            if n > 0 {
                counts.insert((*id).to_owned(), n.into());
            }
        }
        Ok(Value::Object(counts))
    };
    records.cache.read(&ask, load).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_filters_with_today() {
        let f: Vec<Filter> = serde_json::from_value(serde_json::json!([
            { "field": "due", "op": "lte", "value": "$today" },
            { "field": "stage", "op": "nin", "value": ["won", "lost"] },
            { "field": "x", "op": "eq", "value": true },
            { "field": "x", "op": "ne", "value": 1 },
            { "field": "x", "op": "in", "value": ["a"] },
            { "field": "x", "op": "gte", "value": 2 }
        ]))
        .unwrap();
        let c = compile(&f, "2026-12-12").unwrap();
        assert_eq!(c[0], doc! { "values.due": { "$lte": "2026-12-12" } });
        assert_eq!(c[1], doc! { "values.stage": { "$nin": ["won", "lost"] } });
        assert_eq!(c[2], doc! { "values.x": true });
        assert_eq!(c.len(), 6);
    }

    #[test]
    fn builds_trend_days_and_checks_zones() {
        let d = trend_days("2026-03-01");
        assert_eq!(d.len(), 30);
        assert_eq!(d[29], "2026-03-01");
        assert_eq!(d[0], "2026-01-31");
        assert!(
            valid_tz("Asia/Kolkata") && valid_tz("+05:30") && !valid_tz("x;y") && !valid_tz("")
        );
        assert_eq!(utc_today().len(), 10);
        assert_eq!(as_f64(Some(&Bson::Int32(3))), 3.0);
        assert_eq!(as_f64(None), 0.0);
    }

    #[test]
    fn groups_links_by_title() {
        let rows = vec![
            doc! { "_id": "a", "v": 3_i32 },
            doc! { "_id": "b", "v": 1_i32 },
            doc! { "_id": "c", "v": 4_i32 },
            doc! { "_id": "gone", "v": 1_i32 },
        ];
        let titles: HashMap<String, (String, bool)> = [
            ("a".to_owned(), ("Sales".to_owned(), false)),
            ("b".to_owned(), ("Sales".to_owned(), true)),
            ("c".to_owned(), ("Ops".to_owned(), false)),
        ]
        .into_iter()
        .collect();
        let (labels, data) = group_by_title(&rows, &titles);
        assert_eq!(labels, vec!["Ops", "Sales", "gone"]); // equal totals: by name
        assert_eq!(data, vec![4.0, 4.0, 1.0]);
    }
}
