//! The rest of the portal on the phone: the numbers, and the other pages' records to look up, add and change.

use super::lead_forms::said;
use super::{Form, Page, blank, count, goto, joined, list, s, saved, signal};
use crate::leads::activity::{self, ActivityQuery};
use crate::leads::insights::LeadFilter;
use crate::leads::reports;
use dashapp_sdui::ui::{
    self, badge, button, card, chart, column, empty, funnel, grid, key_values, kpi, row, search,
    text,
};
use dashapp_sdui::{Action, Badge, ListItem, Screen, tone};
use portal_engine::calendar::{add_days, day_label, month_name};
use portal_engine::clock::Times;
use portal_engine::def::{Field, FieldType, Module};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::money::money;
use portal_engine::records::{ListQuery, RecordView};
use serde_json::{Map, Value, json};

/// Pages with a phone screen of their own, and the lists settings are made of.
const ELSEWHERE: [&str; 6] = [
    "leads",
    "reminders",
    "email-assets",
    "broadcast-messages",
    "option-lists",
    "option-list-values",
];
/// What can be added and changed here: plain records without rules of their own.
const EDITED: [&str; 3] = ["deals", "contacts", "call-scripts"];
const RANGES: [(&str, &str); 4] = [
    ("7", "7 days"),
    ("30", "30 days"),
    ("90", "90 days"),
    ("all", "All time"),
];

/// Whether the phone's forms can hold the field: files and links to records are left as they are.
fn typed_here(f: &Field) -> bool {
    !matches!(
        f.kind,
        FieldType::File | FieldType::Ref | FieldType::Datetime
    )
}

/// A value as a person reads it; empty when there is none.
fn shown(f: &Field, r: &RecordView, times: &Times) -> String {
    let named = |v: &str| {
        f.options
            .iter()
            .find(|o| o.value == v)
            .map_or_else(|| v.to_owned(), |o| o.label.clone())
    };
    match (&f.kind, r.values.get(&f.key).unwrap_or(&Value::Null)) {
        (_, Value::Null) => String::new(),
        (FieldType::Ref, _) => r.refs[&f.key]["title"]
            .as_str()
            .unwrap_or("A deleted record")
            .to_owned(),
        (FieldType::Currency, Value::Number(n)) => money(
            n.as_f64().unwrap_or(0.0),
            f.currency.as_deref().unwrap_or("INR"),
        ),
        (FieldType::Date, Value::String(d)) => day_label(d),
        (FieldType::Datetime, Value::String(d)) => times.label(d),
        (_, Value::Bool(b)) => if *b { "Yes" } else { "No" }.to_owned(),
        (_, Value::String(x)) => named(x),
        (FieldType::File, v) => v["name"].as_str().unwrap_or("Files").to_owned(),
        (_, Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(named)
            .collect::<Vec<_>>()
            .join(", "),
        (_, v) => said(v),
    }
}

impl Page<'_> {
    /// The page's module, when the phone shows it and the person may see it.
    pub async fn module(&self, id: &str) -> ApiResult<(Module, Option<String>)> {
        if ELSEWHERE.contains(&id) {
            return Err(ApiError::not_found("No such page."));
        }
        let (_, _, owner) = self.state.scoped(self.headers, self.org, id).await?;
        let def = self.records.def_for(self.org);
        let module = def.modules.iter().find(|m| m.id == id).cloned();
        let module = module.ok_or_else(|| ApiError::not_found("No such page."))?;
        Ok((module, owner))
    }

    async fn times_of(&self, m: &Module, rows: &[RecordView]) -> ApiResult<Times> {
        let mut at: Vec<&str> = vec![];
        for f in m.fields.iter().filter(|f| f.kind == FieldType::Datetime) {
            for r in rows {
                at.extend(r.values.get(&f.key).and_then(Value::as_str));
            }
        }
        self.clock.read(at).await
    }

    pub async fn more(&self) -> ApiResult<Screen> {
        let def = self.records.def_for(self.org);
        let mut pages = vec![];
        for m in &def.modules {
            if self.module(&m.id).await.is_ok() {
                pages.push(
                    column([
                        goto(&m.name, format!("records/{}", m.id)),
                        text(&m.description, "caption"),
                    ])
                    .set("gap", 2),
                );
            }
        }
        let mut first = vec![
            goto("Search", "search".into()),
            goto("Dial pad", "dial".into()),
            goto("Ask AI", "ask".into()),
            goto("Bulk sends", "sends".into()),
            goto("Dashboard", "dashboard".into()),
            goto("Reminders", "reminders".into()),
        ];
        if self.notetaker {
            first.push(goto("Note taker", "notetaker".into()));
        }
        let root = column([card(None, first), card(Some("Pages"), pages)]);
        Ok(Screen::new("crm-more", "More", root))
    }

    pub async fn records_of(&self, id: &str) -> ApiResult<Screen> {
        let (m, _) = self.module(id).await?;
        let mut parts = vec![];
        if EDITED.contains(&id) {
            let to = vec![Action::navigate(format!("record-new/{id}"))];
            let label = format!("New {}", m.singular.to_lowercase());
            parts.push(button(&label, "primary", to));
        }
        parts.push(
            ui::list(
                "records",
                &self.api(&format!("phone/lists/records/{id}")),
                json!({ "q": signal("q") }),
                "Nothing here yet",
                &[],
            )
            .set("search", search("q", "Search")),
        );
        Ok(Screen::new("crm-records", &m.name, column(parts)).state("q", ""))
    }

    /// One page of a module's records, as the phone's list reads them.
    pub async fn record_rows(&self, id: &str, q: &str, page: u64) -> ApiResult<Value> {
        let (m, owner) = self.module(id).await?;
        let ask = ListQuery {
            q: Some(q.to_owned()).filter(|q| !q.trim().is_empty()),
            page,
            page_size: 25,
            sort: None,
            dir: None,
            filters: vec![],
            deleted: false,
            owner,
            shareable: false,
        };
        let (mut rows, total) = self.records.list(self.org, id, &ask).await?;
        self.records.with_refs(self.org, &m, &mut rows).await?;
        let times = self.times_of(&m, &rows).await?;
        let state = m
            .board_field
            .as_ref()
            .and_then(|k| m.fields.iter().find(|f| f.key == *k));
        let items = rows
            .iter()
            .map(|r| {
                let under: Vec<String> = m
                    .fields
                    .iter()
                    .filter(|f| f.list && f.key != m.title_field)
                    .filter(|f| state.is_none_or(|x| x.key != f.key))
                    .map(|f| shown(f, r, &times))
                    .filter(|x| !x.is_empty())
                    .take(3)
                    .collect();
                ListItem {
                    id: r.id.clone(),
                    title: Self::title_of(&m, r),
                    subtitle: Some(under.join(" · ")).filter(|x| !x.is_empty()),
                    badge: state.map(|f| Badge::new(shown(f, r, &times), tone::NEUTRAL)),
                    on_click: vec![Action::navigate(format!("record/{id}/{}", r.id))],
                    ..Default::default()
                }
            })
            .collect();
        Ok(dashapp_sdui::list_page(items, total, page, 25))
    }

    pub fn title_of(m: &Module, r: &RecordView) -> String {
        let title = r.values.get(&m.title_field).and_then(Value::as_str);
        title.unwrap_or(&m.singular).to_owned()
    }

    async fn one(&self, m: &Module, owner: Option<&str>, id: &str) -> ApiResult<RecordView> {
        self.records
            .get(self.org, &m.id, id)
            .await?
            .filter(|r| r.deleted_at.is_none())
            .filter(|r| match (&m.owner, owner) {
                (Some(k), Some(me)) => r.values.get(k).and_then(Value::as_str) == Some(me),
                _ => true,
            })
            .ok_or_else(|| ApiError::not_found("This record does not exist."))
    }

    pub async fn record(&self, module: &str, id: &str) -> ApiResult<Screen> {
        let (m, owner) = self.module(module).await?;
        let mut one = [self.one(&m, owner.as_deref(), id).await?];
        self.records.with_refs(self.org, &m, &mut one).await?;
        let times = self.times_of(&m, &one).await?;
        let r = &one[0];
        let (long, short): (Vec<&Field>, Vec<&Field>) = m
            .fields
            .iter()
            .filter(|f| f.key != m.title_field)
            .partition(|f| f.kind == FieldType::Longtext);
        let facts = short
            .into_iter()
            .map(|f| (f.label.clone(), shown(f, r, &times)))
            .filter(|(_, x)| !x.is_empty());
        let mut parts = vec![text(Self::title_of(&m, r), "title"), key_values(facts)];
        for f in long {
            let said = shown(f, r, &times);
            if !said.is_empty() {
                parts.push(card(Some(&f.label), [text(said, "body")]));
            }
        }
        if let Some(lead) = r.values.get("lead").and_then(Value::as_str) {
            parts.push(goto("Open the lead", format!("lead/{lead}")));
        }
        if EDITED.contains(&module) {
            let to = vec![Action::navigate(format!("record/{module}/{id}/edit"))];
            parts.push(button("Edit", "primary", to));
        }
        Ok(Screen::new("crm-record", &m.singular, column(parts)))
    }

    /// The form of a plain record. It calls the same route as the web's form, with the values it does not show as
    /// they are.
    pub async fn record_form(&self, module: &str, id: Option<&str>) -> ApiResult<Screen> {
        let (m, owner) = self.module(module).await?;
        if !EDITED.contains(&module) {
            return Err(ApiError::not_found("This page is changed on the web."));
        }
        let was = match id {
            Some(id) => Some(self.one(&m, owner.as_deref(), id).await?),
            None => None,
        };
        let mut f = Form::new("record");
        let values = was.as_ref().map_or_else(Map::new, |r| r.values.clone());
        for x in m.fields.iter().filter(|x| typed_here(x)) {
            let first = match &was {
                Some(r) => r.values.get(&x.key),
                None => x.default_value.as_ref(),
            };
            let first = said(first.unwrap_or(&Value::Null));
            let label = if x.required {
                format!("{} *", x.label)
            } else {
                x.label.clone()
            };
            let key = x.key.as_str();
            match x.kind {
                FieldType::Select => {
                    let mut options: Vec<(String, String)> =
                        if x.required { vec![] } else { blank("None") };
                    options.extend(x.options.iter().map(|o| (o.value.clone(), o.label.clone())));
                    f.pick(key, &label, &options, &first);
                }
                FieldType::Boolean => {
                    let options = [("true", "Yes"), ("false", "No")]
                        .map(|(v, l)| (v.to_owned(), l.to_owned()));
                    let first = if first == "true" { "true" } else { "false" };
                    f.pick(key, &label, &options, first);
                }
                FieldType::Longtext => {
                    f.text(key, &label, &first).long();
                }
                FieldType::Date => {
                    f.text(key, &label, &first).typed("date");
                }
                FieldType::Email => {
                    f.text(key, &label, &first).typed("email");
                }
                FieldType::Number | FieldType::Currency => {
                    f.text(key, &label, &first).typed("number");
                }
                _ => {
                    f.text(key, &label, &first);
                }
            }
        }
        f.nest("values", values);
        let base = format!("/api/o/{}/m/{module}", self.org);
        let send = match &was {
            Some(r) => {
                f.fixed("version", r.version);
                f.send("PUT", format!("{base}/{}", r.id), saved("Saved"))
            }
            None => f.send("POST", base, saved("Added")),
        };
        let title = match id {
            Some(_) => format!("Edit {}", m.singular.to_lowercase()),
            None => format!("New {}", m.singular.to_lowercase()),
        };
        let nodes = f.with_button("Save", send);
        Ok(f.on(Screen::new("crm-record-form", &title, column(nodes))))
    }

    pub async fn dashboard(&self, days: &str) -> ApiResult<Screen> {
        let now = self.clock.now().await?;
        let today = &now[..10];
        if !RANGES.iter().any(|(v, _)| *v == days) {
            return Err(ApiError::not_found("No such period."));
        }
        let back = days.parse::<i64>().ok();
        let from = back.map(|n| add_days(today, 1 - n));
        let f = LeadFilter {
            from: from.clone().unwrap_or_default(),
            to: back.map(|_| today.to_owned()).unwrap_or_default(),
            ..Default::default()
        };
        let mine = ActivityQuery {
            from: from.unwrap_or_else(|| add_days(today, -364)),
            to: today.to_owned(),
            utc_offset: None,
        };
        let (d, me) = futures::try_join!(
            reports::dashboard(self.records, self.org, &f),
            activity::mine(self.records, self.org, &self.who.email, &mine),
        )?;
        let t = &d["totals"];
        let percent = |v: &Value| {
            v.as_f64()
                .map_or_else(|| "–".to_owned(), |x| format!("{:.0}%", x * 100.0))
        };
        let ranges = RANGES.iter().map(|(v, label)| {
            let look = if *v == days { "primary" } else { "text" };
            button(
                label,
                look,
                vec![Action::navigate(format!("dashboard/{v}"))],
            )
        });
        let mut parts = vec![
            row(ranges).set("wrap", true),
            grid(
                140,
                [
                    kpi("New leads", count(&t["total"]), None),
                    kpi("Still open", count(&t["open"]), None),
                    kpi("Won", count(&t["won"]), None),
                    kpi("Lost", count(&t["lost"]), None),
                    kpi("Win rate", percent(&t["winRate"]), None),
                    kpi("Late follow-ups", count(&t["overdueFollowUps"]), None),
                    kpi("High priority", count(&t["highPriority"]), None),
                    kpi("With nobody", count(&t["unassigned"]), None),
                ],
            ),
        ];
        if t["total"].as_u64().unwrap_or(0) == 0 {
            parts.push(empty("No lead in this time", "Pick a longer time above."));
        } else {
            let steps = list(&d, "stages")
                .iter()
                .filter(|x| x["count"].as_u64().unwrap_or(0) > 0)
                .map(|x| {
                    (
                        s(x, "name").to_owned(),
                        x["count"].as_f64().unwrap_or(0.0),
                        None,
                    )
                });
            parts.push(card(Some("Where they are"), [funnel(steps)]));
            let trend = list(&d, "trend");
            let series = |k: &str| trend.iter().map(|x| x[k].as_f64().unwrap_or(0.0)).collect();
            let labels = trend
                .iter()
                .map(|x| match s(x, "period") {
                    p if p.len() == 10 => day_label(p),
                    p => month_name(p),
                })
                .collect();
            let lines = vec![
                ("New".to_owned(), series("total")),
                ("Won".to_owned(), series("won")),
            ];
            parts.push(card(
                Some("New leads over time"),
                [chart("line", labels, lines, "number")],
            ));
            let owners: Vec<_> = list(&d, "owners")
                .iter()
                .map(|o| {
                    let of = |k: &str, word: &str| match o[k].as_u64().unwrap_or(0) {
                        0 => String::new(),
                        n => format!("{n} {word}"),
                    };
                    let said = [of("open", "open"), of("won", "won"), of("overdue", "late")];
                    (
                        match s(o, "name") {
                            "" => "Nobody".to_owned(),
                            n => n.to_owned(),
                        },
                        joined(said.iter().map(String::as_str)),
                    )
                })
                .collect();
            if !owners.is_empty() {
                parts.push(card(Some("By person"), [key_values(owners)]));
            }
        }
        let did = [
            ("Calls", "calls"),
            ("Stages moved", "statusChanges"),
            ("Notes", "manualLogs"),
        ]
        .map(|(label, key)| badge(format!("{label} {}", count(&me[key])), tone::INFO));
        parts.push(card(Some("What you did"), [row(did).set("wrap", true)]));
        Ok(Screen::new("crm-dashboard", "Dashboard", column(parts)))
    }
}
