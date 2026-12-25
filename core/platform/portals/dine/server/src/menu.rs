//! The menu: what is served now, sizes and extras, what a line of an order costs, and what a dish costs to make.

use crate::kit::{Get, find, invalid, local_text, locked, now_ms, patch, rupees, vals};
use portal_engine::calendar::{add_days, weekday};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

/// A dish somebody orders.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pick {
    /// Id of the dish.
    pub dish: String,
    pub quantity: f64,
    /// Ids of the sizes and extras.
    #[serde(default)]
    pub choices: Vec<String>,
    /// For the kitchen: no onion.
    #[serde(default)]
    pub note: String,
}

/// A line of an order with its price.
#[derive(Debug, Clone)]
pub struct Line {
    pub dish: String,
    pub what: String,
    pub options: String,
    pub picked: Vec<String>,
    pub quantity: f64,
    pub price: f64,
    pub tax_percent: f64,
    pub station: String,
    pub note: String,
}

impl Line {
    pub fn total(&self) -> f64 {
        rupees(self.price * self.quantity)
    }
}

/// Whether `at` (`HH:MM`) lies between two times; a span over midnight is one too, and no times are always.
pub fn within(from: &str, until: &str, at: &str) -> bool {
    match (from, until) {
        ("", "") => true,
        (f, "") => at >= f,
        ("", u) => at < u,
        (f, u) if f <= u => f <= at && at < u,
        (f, u) => at >= f || at < u,
    }
}

/// Whether a restaurant is open at a local moment (`YYYY-MM-DD HH:MM`). The hours after midnight belong to the evening before.
pub fn open_at(branch: &RecordView, at: &str) -> bool {
    let (day, clock) = (&at[..10], &at[11..16]);
    let (opens, closes) = (branch.s("opens"), branch.s("closes"));
    let evening = if opens > closes && clock < closes {
        add_days(day, -1)
    } else {
        day.to_owned()
    };
    let names = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
    let name = weekday(&evening).map_or("", |d| names[d as usize % 7]);
    on(branch, "active")
        && within(opens, closes, clock)
        && !branch.list("closedDays").iter().any(|d| d == name)
}

/// A switch that is on until somebody turns it off.
pub fn on(r: &RecordView, key: &str) -> bool {
    r.values.get(key) != Some(&json!(false))
}

/// Dishes and their choices, read once for an order or a page.
pub struct Menu {
    pub dishes: Vec<RecordView>,
    choices: HashMap<String, Vec<RecordView>>,
}

impl Menu {
    pub async fn load(records: &Records, org: &str) -> ApiResult<Self> {
        let mut choices: HashMap<String, Vec<RecordView>> = HashMap::new();
        for c in find(
            records,
            org,
            "choices",
            json!({ "active": { "$ne": false } }),
        )
        .await?
        {
            choices.entry(c.s("dish").to_owned()).or_default().push(c);
        }
        Ok(Self {
            dishes: find(records, org, "dishes", json!({})).await?,
            choices,
        })
    }

    /// Prices what somebody orders at a restaurant, or says what is wrong with it.
    pub fn price(
        &self,
        branch: &RecordView,
        kind: &str,
        clock: &str,
        picks: &[Pick],
    ) -> ApiResult<Vec<Line>> {
        if picks.is_empty() || picks.len() > 100 {
            return Err(invalid("lines", "Choose 1 to 100 dishes."));
        }
        picks
            .iter()
            .map(|p| self.line(branch, kind, clock, p))
            .collect()
    }

    fn line(&self, branch: &RecordView, kind: &str, clock: &str, p: &Pick) -> ApiResult<Line> {
        let wrong = |message: String| Err(invalid("lines", message));
        let Some(dish) = self.dishes.iter().find(|d| d.id == p.dish) else {
            return wrong("One of the dishes is no longer on the menu.".into());
        };
        let name = dish.s("name");
        if !served(dish, branch, kind, clock) {
            return wrong(format!("{name} is not served now."));
        }
        if !(1.0..=500.0).contains(&p.quantity) || p.quantity.fract() != 0.0 {
            return wrong(format!("Order 1 to 500 of {name}."));
        }
        if p.note.chars().count() > 200 {
            return wrong("A note has up to 200 letters.".into());
        }
        let none = Vec::new();
        let offered = self.choices.get(&dish.id).unwrap_or(&none);
        let mut picked: Vec<&RecordView> = vec![];
        for id in &p.choices {
            match offered.iter().find(|c| &c.id == id) {
                Some(c) if !picked.iter().any(|x| x.id == c.id) => picked.push(c),
                _ => return wrong(format!("Choose the sizes and extras of {name} again.")),
            }
        }
        for c in offered.iter().filter(|c| c.s("pick") == "one") {
            let n = picked.iter().filter(|x| x.s("group") == c.s("group"));
            if n.count() != 1 {
                return wrong(format!(
                    "Choose one {} for {name}.",
                    c.s("group").to_lowercase()
                ));
            }
        }
        let extra: f64 = picked.iter().map(|c| c.f("price")).sum();
        let names: Vec<&str> = picked.iter().map(|c| c.s("name")).collect();
        Ok(Line {
            dish: dish.id.clone(),
            what: name.to_owned(),
            options: names.join(", "),
            picked: picked.iter().map(|c| c.id.clone()).collect(),
            quantity: p.quantity,
            price: rupees(dish.f("price") + extra).max(0.0),
            tax_percent: dish.f("taxPercent"),
            station: dish.s("station").to_owned(),
            note: p.note.trim().to_owned(),
        })
    }

    /// The menu of a restaurant as guests see it, by category; dishes that are not served now say so.
    pub fn shown(
        &self,
        records: &Records,
        org: &str,
        branch: &RecordView,
        kind: &str,
        clock: &str,
    ) -> Vec<Value> {
        let mut out = vec![];
        for (value, label) in records.offered(org, "dishes", "category") {
            let dishes: Vec<Value> = self
                .dishes
                .iter()
                .filter(|d| d.s("category") == value && here(d, branch) && for_kind(d, kind))
                .map(|d| self.dish(d, served(d, branch, kind, clock)))
                .collect();
            if !dishes.is_empty() {
                out.push(json!({ "id": value, "name": label, "dishes": dishes }));
            }
        }
        out
    }

    fn dish(&self, d: &RecordView, now: bool) -> Value {
        let mut groups: Vec<Value> = vec![];
        for c in self.choices.get(&d.id).into_iter().flatten() {
            let one = json!({ "id": c.id, "name": c.s("name"), "price": c.f("price") });
            match groups.iter_mut().find(|g| g["name"] == c.s("group")) {
                Some(g) => g["choices"].as_array_mut().expect("a list").push(one),
                None => groups.push(
                    json!({ "name": c.s("group"), "one": c.s("pick") == "one", "choices": [one] }),
                ),
            }
        }
        json!({
            "id": d.id, "name": d.s("name"), "description": d.s("description"), "price": d.f("price"), "diet": d.s("diet"),
            "popular": d.yes("popular"), "photo": photo(d), "now": now, "groups": groups,
        })
    }
}

/// The id of a record's photo ("" without one).
pub fn photo(r: &RecordView) -> &str {
    r.values
        .get("photo")
        .and_then(|p| p["id"].as_str())
        .unwrap_or_default()
}

fn here(dish: &RecordView, branch: &RecordView) -> bool {
    let only = dish.list("branches");
    only.is_empty()
        || only
            .iter()
            .any(|b| b.eq_ignore_ascii_case(branch.s("name")))
}

fn for_kind(dish: &RecordView, kind: &str) -> bool {
    let kinds = dish.list("kinds");
    kind.is_empty() || kinds.is_empty() || kinds.iter().any(|k| k == kind)
}

fn served(dish: &RecordView, branch: &RecordView, kind: &str, clock: &str) -> bool {
    on(dish, "available")
        && here(dish, branch)
        && for_kind(dish, kind)
        && within(dish.s("from"), dish.s("until"), clock)
}

/// The organization's clock now, `YYYY-MM-DD HH:MM`.
pub async fn now(records: &Records, org: &str) -> String {
    local_text(records, org, now_ms()).await
}

/// What a dish costs to make, by dish, for those with a recipe.
pub async fn costs(records: &Records, org: &str) -> ApiResult<HashMap<String, f64>> {
    let cost: HashMap<String, f64> = find(records, org, "ingredients", json!({}))
        .await?
        .into_iter()
        .map(|i| (i.id.clone(), i.f("cost")))
        .collect();
    let mut out: HashMap<String, f64> = HashMap::new();
    for r in find(records, org, "recipes", json!({})).await? {
        let part = r.f("quantity") * cost.get(r.s("ingredient")).copied().unwrap_or(0.0);
        *out.entry(r.s("dish").to_owned()).or_default() += part;
    }
    Ok(out)
}

/// Food items of the Inventory portal are ingredients here too: the one that knows the item, else one of the same name. The
/// cost follows what the goods cost there.
pub async fn stocked(records: &Records, ev: &Envelope) -> Result<(), String> {
    let v = vals(ev.data["values"].clone());
    let item = ev.data["id"].as_str().unwrap_or_default();
    if ev.source != "inventory" || item.is_empty() || v.s("category") != "ingredients" {
        return Ok(());
    }
    let org = &ev.org_id;
    let who = Actor::person("inventory@dine");
    locked(records, org, "stocked", async {
        let mut known = find(records, org, "ingredients", json!({ "item": item })).await?;
        if known.is_empty() {
            let same = json!({ "name": v.s("name") });
            known = find(records, org, "ingredients", same).await?;
            known.retain(|i| i.s("item").is_empty() && i.s("unit") == v.s("unit"));
        }
        let new = vals(
            json!({ "name": v.s("name"), "unit": v.s("unit"), "cost": v.f("cost"), "item": item }),
        );
        match known.first() {
            None => records
                .create(org, "ingredients", &new, None, &who)
                .await
                .map(|_| ()),
            Some(i) if new.iter().all(|(k, v)| i.values.get(k) == Some(v)) => Ok(()),
            Some(i) => patch(records, org, "ingredients", &i.id, &new, &who)
                .await
                .map(|_| ()),
        }
    })
    .await
    .map_err(|e| e.message)
}

/// The menu as the team works with it: every dish, whether it is available, and what it costs and leaves.
pub async fn page(records: &Records, org: &str) -> ApiResult<Value> {
    let costs = costs(records, org).await?;
    let all = find(records, org, "dishes", json!({})).await?;
    let rows: Vec<Value> = all
        .iter()
        .map(|d| {
            let cost = costs.get(&d.id).map(|c| rupees(*c));
            let left = cost.filter(|_| d.f("price") > 0.0);
            let left = left.map(|c| ((d.f("price") - c) / d.f("price") * 100.0).round());
            json!({
                "id": d.id, "name": d.s("name"), "category": d.s("category"), "diet": d.s("diet"), "price": d.f("price"),
                "available": on(d, "available"), "cost": cost, "marginPercent": left,
            })
        })
        .collect();
    Ok(json!({ "dishes": rows }))
}

#[cfg(test)]
mod tests {
    use super::within;

    #[test]
    fn hours_may_run_over_midnight() {
        assert!(within("10:00", "23:00", "10:00") && !within("10:00", "23:00", "23:00"));
        assert!(within("18:00", "02:00", "01:30") && !within("18:00", "02:00", "12:00"));
        assert!(
            within("", "", "03:00")
                && within("07:00", "", "08:00")
                && !within("", "11:00", "11:00")
        );
    }
}
