//! The growth planner: what it takes to reach a goal. A model names the figures somebody types (inputs), what is
//! calculated from them (results, each with its formula) and the charts; three come ready, and an organization writes
//! its own. A plan is a model with somebody's figures in it, kept under a name. A plan keeps the model it was made with,
//! so that a later change of the model never changes what was planned.
//!
//! Everything is calculated here, once: the page, a saved plan and an assistant get the same figures.

use crate::audit;
use crate::formula::{self, Expr};
use crate::kept::Kept;
use crate::metrics::Viewer;
use crate::period::iso;
use crate::store;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::Database;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

const MODELS: &str = "_planner_models";
const PLANS: &str = "_growth_plans";
const MAX_MODELS: i64 = 50;
const MAX_PLANS: i64 = 500;
const MAX_INPUTS: usize = 20;
const MAX_RESULTS: usize = 30;
const MAX_CHARTS: usize = 6;
const MAX_LINES: usize = 8;
const MONTHS: i64 = 12;
const MOST: f64 = 1e12;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    #[default]
    Number,
    Money,
    /// Typed and shown as 20 for 20%; a formula reads 0.2.
    Percent,
}

impl Unit {
    /// The figure a formula reads for what somebody typed.
    fn read(self, v: f64) -> f64 {
        if self == Self::Percent { v / 100.0 } else { v }
    }

    /// What is shown for a calculated figure.
    fn show(self, v: f64) -> f64 {
        if self == Self::Percent { v * 100.0 } else { v }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Input {
    /// What formulas call it: small letters, digits and _.
    pub key: String,
    pub label: String,
    pub unit: Unit,
    /// What it starts with.
    pub value: f64,
    pub hint: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Figure {
    pub key: String,
    pub label: String,
    pub unit: Unit,
    /// Arithmetic over inputs and the results before it: "ceil(customers / win_rate)". Also floor, round, min and max.
    pub formula: String,
    /// What it means, under the figure.
    pub note: String,
    /// Shown large, above the others.
    pub main: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A year of monthly figures, added up month by month.
    Year,
    /// The figures side by side.
    #[default]
    Compare,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Chart {
    pub title: String,
    pub kind: Kind,
    /// Keys of inputs or results, all of one unit.
    pub of: Vec<String>,
    /// For a year: the key of the figure each line starts from, like the money spent before the first month.
    pub start: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Model {
    pub name: String,
    pub description: String,
    /// 1 to 20.
    pub inputs: Vec<Input>,
    /// 1 to 30.
    pub results: Vec<Figure>,
    /// At most 6.
    pub charts: Vec<Chart>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Plan {
    pub name: String,
    pub notes: String,
    /// The currency's code, like EUR; empty shows plain figures.
    pub currency: String,
    /// The model it came from, while that one is there.
    pub model_id: String,
    pub model: Model,
    pub values: BTreeMap<String, f64>,
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    for name in [MODELS, PLANS] {
        store::coll(db, name)
            .create_index(store::index(doc! { "orgId": 1, "updatedAt": -1 }, false))
            .await?;
    }
    Ok(())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/analytics/planner/models",
            get(models).post(add_model),
        )
        .route(
            "/o/{org}/analytics/planner/models/{id}",
            axum::routing::put(change_model).delete(remove_model),
        )
        .route("/o/{org}/analytics/planner/calculate", post(calculate))
        .route(
            "/o/{org}/analytics/planner/plans",
            get(plans).post(add_plan),
        )
        .route(
            "/o/{org}/analytics/planner/plans/{id}",
            get(plan).put(change_plan).delete(remove_plan),
        )
}

// ---- The models that come ready ----

type Typed = (&'static str, &'static str, Unit, f64, &'static str);
type Worked = (
    &'static str,
    &'static str,
    Unit,
    &'static str,
    &'static str,
    bool,
);
type Drawn = (&'static str, Kind, &'static [&'static str], &'static str);

fn model(
    (name, description): (&str, &str),
    inputs: &[Typed],
    results: &[Worked],
    charts: &[Drawn],
) -> Model {
    Model {
        name: name.into(),
        description: description.into(),
        inputs: inputs
            .iter()
            .map(|(key, label, unit, value, hint)| Input {
                key: (*key).into(),
                label: (*label).into(),
                unit: *unit,
                value: *value,
                hint: (*hint).into(),
            })
            .collect(),
        results: results
            .iter()
            .map(|(key, label, unit, formula, note, main)| Figure {
                key: (*key).into(),
                label: (*label).into(),
                unit: *unit,
                formula: (*formula).into(),
                note: (*note).into(),
                main: *main,
            })
            .collect(),
        charts: charts
            .iter()
            .map(|(title, kind, of, start)| Chart {
                title: (*title).into(),
                kind: *kind,
                of: of.iter().map(|k| (*k).into()).collect(),
                start: (*start).into(),
            })
            .collect(),
    }
}

/// The models every organization starts with, by the id a plan names them by.
fn ready() -> Vec<(&'static str, Model)> {
    use Kind::{Compare, Year};
    use Unit::{Money, Number, Percent};
    vec![
        (
            "leads",
            model(
                (
                    "Leads to revenue",
                    "How many leads a monthly revenue needs, what they cost and what is left.",
                ),
                &[
                    (
                        "revenue_target",
                        "Revenue to reach in a month",
                        Money,
                        100_000.0,
                        "",
                    ),
                    (
                        "order_value",
                        "What one customer pays",
                        Money,
                        500.0,
                        "On average, in a month.",
                    ),
                    ("win_rate", "Good leads that buy", Percent, 20.0, ""),
                    (
                        "good_rate",
                        "Leads that are good",
                        Percent,
                        40.0,
                        "Reached, interested and able to buy.",
                    ),
                    (
                        "lead_cost",
                        "Cost of one lead",
                        Money,
                        10.0,
                        "Advertising and tools.",
                    ),
                    (
                        "other_costs",
                        "Other costs in a month",
                        Money,
                        20_000.0,
                        "Salaries, rent and the rest.",
                    ),
                ],
                &[
                    (
                        "customers",
                        "Customers needed",
                        Number,
                        "ceil(revenue_target / order_value)",
                        "",
                        true,
                    ),
                    (
                        "good_leads",
                        "Good leads needed",
                        Number,
                        "ceil(customers / win_rate)",
                        "",
                        false,
                    ),
                    (
                        "leads",
                        "Leads needed",
                        Number,
                        "ceil(good_leads / good_rate)",
                        "",
                        true,
                    ),
                    (
                        "leads_a_day",
                        "Leads needed a day",
                        Number,
                        "ceil(leads / 30)",
                        "",
                        false,
                    ),
                    (
                        "revenue",
                        "Revenue",
                        Money,
                        "customers * order_value",
                        "",
                        false,
                    ),
                    (
                        "lead_costs",
                        "Spent on leads",
                        Money,
                        "leads * lead_cost",
                        "",
                        true,
                    ),
                    (
                        "customer_cost",
                        "Cost to win a customer",
                        Money,
                        "lead_costs / customers",
                        "",
                        false,
                    ),
                    (
                        "profit",
                        "Left in a month",
                        Money,
                        "revenue - lead_costs - other_costs",
                        "Before tax.",
                        true,
                    ),
                    (
                        "margin",
                        "Left of the revenue",
                        Percent,
                        "profit / revenue",
                        "",
                        false,
                    ),
                ],
                &[
                    ("Money over a year", Year, &["revenue", "profit"], ""),
                    (
                        "From lead to customer",
                        Compare,
                        &["leads", "good_leads", "customers"],
                        "",
                    ),
                ],
            ),
        ),
        (
            "capacity",
            model(
                (
                    "Growth by places",
                    "What more places, vehicles or people that earn bring in, and when the money spent on them is back.",
                ),
                &[
                    (
                        "places",
                        "Places that earn",
                        Number,
                        5.0,
                        "Branches, rooms, vehicles or people.",
                    ),
                    ("orders", "Orders of one place in a month", Number, 80.0, ""),
                    ("order_value", "Value of an order", Money, 50.0, ""),
                    (
                        "kept_share",
                        "Share you keep of it",
                        Percent,
                        30.0,
                        "After materials, partners and fees.",
                    ),
                    (
                        "place_costs",
                        "Running costs of one place",
                        Money,
                        500.0,
                        "In a month.",
                    ),
                    (
                        "fixed_costs",
                        "Costs that stay the same",
                        Money,
                        1_500.0,
                        "In a month, however many places there are.",
                    ),
                    ("set_up", "Cost to open one place", Money, 2_000.0, "Once."),
                ],
                &[
                    (
                        "turnover",
                        "Value of all orders",
                        Money,
                        "places * orders * order_value",
                        "In a month.",
                        false,
                    ),
                    (
                        "kept",
                        "Income",
                        Money,
                        "turnover * kept_share",
                        "The share you keep.",
                        true,
                    ),
                    (
                        "costs",
                        "Costs",
                        Money,
                        "places * place_costs + fixed_costs",
                        "In a month.",
                        false,
                    ),
                    (
                        "profit",
                        "Left in a month",
                        Money,
                        "kept - costs",
                        "Before tax.",
                        true,
                    ),
                    (
                        "place_profit",
                        "One place adds",
                        Money,
                        "orders * order_value * kept_share - place_costs",
                        "In a month.",
                        false,
                    ),
                    (
                        "needed",
                        "Places to cover the costs",
                        Number,
                        "ceil(fixed_costs / place_profit)",
                        "Below zero: a place costs more than it brings.",
                        true,
                    ),
                    (
                        "spent_first",
                        "Spent before the first month",
                        Money,
                        "-places * set_up",
                        "",
                        false,
                    ),
                    (
                        "months_back",
                        "Months until it is paid back",
                        Number,
                        "ceil(places * set_up / profit)",
                        "Below zero: it is never paid back.",
                        true,
                    ),
                ],
                &[
                    (
                        "Money over a year, opening costs included",
                        Year,
                        &["profit"],
                        "spent_first",
                    ),
                    ("A month", Compare, &["kept", "costs", "profit"], ""),
                ],
            ),
        ),
        (
            "subscriptions",
            model(
                (
                    "Subscriptions",
                    "Where a subscription business settles when the same number joins every month and a share leaves.",
                ),
                &[
                    ("joining", "New subscribers in a month", Number, 50.0, ""),
                    (
                        "leaving",
                        "Subscribers who leave in a month",
                        Percent,
                        5.0,
                        "",
                    ),
                    ("price", "Price in a month", Money, 20.0, ""),
                    ("serve_cost", "Cost to serve one", Money, 5.0, "In a month."),
                    ("win_cost", "Cost to win one", Money, 60.0, "Once."),
                    (
                        "fixed_costs",
                        "Costs that stay the same",
                        Money,
                        3_000.0,
                        "In a month.",
                    ),
                ],
                &[
                    (
                        "settled",
                        "Subscribers it settles at",
                        Number,
                        "round(joining / leaving)",
                        "As many leave as join.",
                        true,
                    ),
                    (
                        "stay",
                        "Months one stays",
                        Number,
                        "1 / leaving",
                        "On average.",
                        false,
                    ),
                    (
                        "revenue",
                        "Revenue in a month by then",
                        Money,
                        "settled * price",
                        "",
                        true,
                    ),
                    (
                        "costs",
                        "Costs in a month by then",
                        Money,
                        "settled * serve_cost + joining * win_cost + fixed_costs",
                        "",
                        false,
                    ),
                    (
                        "profit",
                        "Left in a month by then",
                        Money,
                        "revenue - costs",
                        "Before tax.",
                        true,
                    ),
                    (
                        "lifetime",
                        "What one brings in all",
                        Money,
                        "(price - serve_cost) * stay",
                        "After the cost to serve.",
                        false,
                    ),
                    (
                        "worth",
                        "Brought for each 1 spent to win one",
                        Number,
                        "lifetime / win_cost",
                        "3 or more is healthy.",
                        true,
                    ),
                ],
                &[
                    (
                        "A month, once it settles",
                        Compare,
                        &["revenue", "costs", "profit"],
                        "",
                    ),
                    ("One subscriber", Compare, &["win_cost", "lifetime"], ""),
                ],
            ),
        ),
    ]
}

// ---- Rules ----

fn short(e: &mut FieldErrors, key: String, v: &mut String, most: usize, must: bool) {
    *v = v.trim().to_owned();
    if must && v.is_empty() {
        e.insert(key, "Fill this in.".into());
    } else if v.chars().count() > most {
        e.insert(key, format!("Keep it under {most} characters."));
    }
}

fn counted(e: &mut FieldErrors, key: &str, n: usize, (least, most): (usize, usize)) {
    if !(least..=most).contains(&n) {
        e.insert(key.into(), format!("Use {least} to {most}."));
    }
}

/// Fits the name a formula calls a figure by: one name, one figure.
fn named(e: &mut FieldErrors, at: String, key: &str, known: &HashMap<String, Unit>) {
    if !formula::is_name(key) {
        let why = "Start with a small letter, then small letters, digits and _.";
        e.insert(at, why.into());
    } else if known.contains_key(key) {
        e.insert(at, "Another figure already has this name.".into());
    }
}

impl Model {
    /// The model as it is kept, or what is wrong with it, by field.
    pub fn checked(mut self) -> Result<Self, FieldErrors> {
        let mut e = FieldErrors::new();
        short(&mut e, "name".into(), &mut self.name, 80, true);
        short(
            &mut e,
            "description".into(),
            &mut self.description,
            300,
            false,
        );
        counted(&mut e, "inputs", self.inputs.len(), (1, MAX_INPUTS));
        counted(&mut e, "results", self.results.len(), (1, MAX_RESULTS));
        counted(&mut e, "charts", self.charts.len(), (0, MAX_CHARTS));
        if !e.is_empty() {
            return Err(e);
        }
        let mut known: HashMap<String, Unit> = HashMap::new();
        for (i, f) in self.inputs.iter_mut().enumerate() {
            let at = |k: &str| format!("inputs.{i}.{k}");
            named(&mut e, at("key"), &f.key, &known);
            short(&mut e, at("label"), &mut f.label, 80, true);
            short(&mut e, at("hint"), &mut f.hint, 200, false);
            if f.value.abs() > MOST {
                e.insert(at("value"), "This number is too large.".into());
            }
            known.insert(f.key.clone(), f.unit);
        }
        for (i, f) in self.results.iter_mut().enumerate() {
            let at = |k: &str| format!("results.{i}.{k}");
            named(&mut e, at("key"), &f.key, &known);
            short(&mut e, at("label"), &mut f.label, 80, true);
            short(&mut e, at("note"), &mut f.note, 200, false);
            f.formula = f.formula.trim().to_owned();
            let wrong = match formula::parse(&f.formula) {
                Err(why) => Some(why),
                Ok(x) => x
                    .names()
                    .into_iter()
                    .find(|n| !known.contains_key(*n))
                    .map(|n| format!("\"{n}\" is no input and no result above this one.")),
            };
            if let Some(why) = wrong {
                e.insert(at("formula"), why);
            }
            known.insert(f.key.clone(), f.unit);
        }
        for (i, c) in self.charts.iter_mut().enumerate() {
            let at = |k: &str| format!("charts.{i}.{k}");
            short(&mut e, at("title"), &mut c.title, 80, true);
            if c.kind == Kind::Compare {
                c.start.clear();
            }
            let start = Some(&c.start).filter(|s| !s.is_empty());
            let units: Option<Vec<Unit>> =
                c.of.iter()
                    .chain(start)
                    .map(|k| known.get(k).copied())
                    .collect();
            let why = match units {
                None => Some("Choose from the inputs and results of this model.".into()),
                _ if c.of.is_empty() || c.of.len() > MAX_LINES => {
                    Some(format!("Choose 1 to {MAX_LINES} figures."))
                }
                Some(u) if u.iter().any(|x| *x != u[0]) => Some(
                    "Figures in one chart share one unit: all money, all numbers or all percent."
                        .into(),
                ),
                Some(_) => None,
            };
            if let Some(why) = why {
                e.insert(at("of"), why);
            }
        }
        if e.is_empty() { Ok(self) } else { Err(e) }
    }

    /// Every figure of the model for these inputs; a figure nobody typed keeps what the model starts with.
    fn figures(&self, values: &BTreeMap<String, f64>) -> HashMap<String, Option<f64>> {
        let mut out = HashMap::new();
        for i in &self.inputs {
            let v = values.get(&i.key).copied().unwrap_or(i.value);
            out.insert(i.key.clone(), Some(i.unit.read(v)));
        }
        for f in &self.results {
            let v = formula::parse(&f.formula)
                .ok()
                .and_then(|x: Expr| x.value(&out));
            out.insert(f.key.clone(), v);
        }
        out
    }

    fn label_of(&self, key: &str) -> (&str, Unit) {
        let input = self.inputs.iter().find(|i| i.key == key);
        let typed = input.map(|i| (i.label.as_str(), i.unit));
        let result = || self.results.iter().find(|f| f.key == key);
        typed
            .or_else(|| result().map(|f| (f.label.as_str(), f.unit)))
            .unwrap_or(("", Unit::Number))
    }

    /// What the page shows: each result with its formula in words, and what each chart draws.
    pub fn answer(&self, values: &BTreeMap<String, f64>) -> Value {
        let all = self.figures(values);
        let of = |key: &str| all.get(key).copied().flatten();
        let results: Vec<Value> = self
            .results
            .iter()
            .map(|f| {
                json!({
                    "key": f.key, "label": f.label, "unit": f.unit, "note": f.note, "main": f.main,
                    "value": of(&f.key).map(|v| f.unit.show(v)),
                    "formula": formula::words(&f.formula, |k| self.label_of(k).0.to_owned()),
                })
            })
            .collect();
        let charts: Vec<Value> = self
            .charts
            .iter()
            .map(|c| {
                let unit = self.label_of(&c.of[0]).1;
                let begins = if c.start.is_empty() {
                    Some(0.0)
                } else {
                    of(&c.start)
                };
                let lines: Vec<Value> =
                    c.of.iter()
                        .map(|k| {
                            let v = of(k);
                            let at = |m: i64| Some(unit.show(begins? + v? * m as f64));
                            let points: Vec<Option<f64>> = match c.kind {
                                Kind::Year => (1..=MONTHS).map(at).collect(),
                                Kind::Compare => vec![v.map(|v| unit.show(v))],
                            };
                            json!({ "key": k, "label": self.label_of(k).0, "points": points })
                        })
                        .collect();
                json!({ "title": c.title, "kind": c.kind, "unit": unit, "lines": lines })
            })
            .collect();
        json!({ "results": results, "charts": charts })
    }
}

// ---- Models ----

fn model_json(m: &Kept<Model>, v: &Viewer) -> Value {
    let mut out = json!(m.body);
    out["id"] = json!(m.id);
    out["version"] = json!(m.version);
    out["ready"] = json!(false);
    out["mayChange"] = json!(v.all);
    out
}

/// The ready models first, then the organization's own.
pub async fn models_of(db: &Database, org: &str, v: &Viewer) -> ApiResult<Value> {
    let mut out: Vec<Value> = Vec::new();
    for (id, m) in ready() {
        let mut one = json!(m);
        one["id"] = json!(id);
        one["version"] = json!(0);
        one["ready"] = json!(true);
        one["mayChange"] = json!(false);
        out.push(one);
    }
    let order = (doc! { "body.name": 1, "_id": 1 }, MAX_MODELS);
    let own = Kept::<Model>::list(db, MODELS, org, Document::new(), order).await?;
    out.extend(own.iter().map(|m| model_json(m, v)));
    Ok(json!({ "models": out, "mayAdd": v.all }))
}

async fn model_of(db: &Database, org: &str, id: &str) -> ApiResult<Model> {
    if let Some((_, m)) = ready().into_iter().find(|(k, _)| *k == id) {
        return Ok(m);
    }
    Ok(own_model(db, org, id).await?.body)
}

async fn own_model(db: &Database, org: &str, id: &str) -> ApiResult<Kept<Model>> {
    Kept::find(db, MODELS, org, id)
        .await?
        .ok_or_else(|| ApiError::not_found("No such model."))
}

/// What is sent to make or change one.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ModelIn {
    /// The version that was read, for a change.
    pub version: i64,
    pub model: Model,
}

fn models_by(v: &Viewer) -> ApiResult<()> {
    if v.all {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "Only the organization's owners and admins can change models.",
    ))
}

async fn full(db: &Database, coll: &str, org: &str, most: i64, what: &str) -> ApiResult<()> {
    let n = store::coll(db, coll)
        .count_documents(doc! { "orgId": org })
        .await?;
    if n >= most as u64 {
        let why = format!("There are {most} {what} already. Delete one you no longer use.");
        return Err(ApiError::bad_request(why));
    }
    Ok(())
}

async fn tell(records: &Records, org: &str, by: &str, what: &str, (id, name): (&str, &str)) {
    audit::publish(records, org, by, what, (id, name), json!({ "name": name })).await;
}

/// Keeps a model: a new one without `id`.
pub async fn save_model(
    records: &Records,
    org: &str,
    v: &Viewer,
    id: Option<&str>,
    m: ModelIn,
) -> ApiResult<Value> {
    models_by(v)?;
    let body = m.model.checked().map_err(ApiError::invalid)?;
    let db = &records.db;
    let (saved, what) = match id {
        None => {
            full(db, MODELS, org, MAX_MODELS, "models").await?;
            let one = Kept::add(db, MODELS, org, &v.email, body).await?;
            (one, "planner-models.created")
        }
        Some(id) => {
            let was = own_model(db, org, id).await?;
            let at = (v.email.as_str(), m.version);
            let one = was.replace(db, MODELS, org, at, body).await?;
            (Some(one), "planner-models.updated")
        }
    };
    let saved = saved.ok_or_else(|| ApiError::bad_request("Save it once more."))?;
    tell(records, org, &v.email, what, (&saved.id, &saved.body.name)).await;
    Ok(model_json(&saved, v))
}

pub async fn drop_model(records: &Records, org: &str, v: &Viewer, id: &str) -> ApiResult<Value> {
    models_by(v)?;
    let was = own_model(&records.db, org, id).await?;
    was.remove(&records.db, MODELS, org).await?;
    let about = (was.id.as_str(), was.body.name.as_str());
    tell(records, org, &v.email, "planner-models.deleted", about).await;
    Ok(json!({ "deleted": true }))
}

// ---- Calculating ----

/// What to calculate: a model that is there, or one that is still being written.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Sum {
    /// A model's id, from list_growth_models.
    pub model_id: String,
    /// A saved plan's id: calculates with the model that plan keeps.
    pub plan_id: String,
    /// The model itself, to try one out before it is saved.
    pub model: Option<Model>,
    /// The inputs by key, percent as 20 for 20%. One left out keeps what the model starts with.
    pub values: BTreeMap<String, f64>,
}

/// Only what the model asks for, and nothing beyond what can be calculated with.
fn values_for(m: &Model, values: BTreeMap<String, f64>) -> ApiResult<BTreeMap<String, f64>> {
    let mut e = FieldErrors::new();
    let mut out = BTreeMap::new();
    for i in &m.inputs {
        let v = values.get(&i.key).copied().unwrap_or(i.value);
        if v.abs() > MOST {
            e.insert(
                format!("values.{}", i.key),
                "This number is too large.".into(),
            );
        }
        out.insert(i.key.clone(), v);
    }
    if e.is_empty() {
        Ok(out)
    } else {
        Err(ApiError::invalid(e))
    }
}

async fn model_for(db: &Database, org: &str, model_id: &str, plan_id: &str) -> ApiResult<Model> {
    if plan_id.is_empty() {
        model_of(db, org, model_id).await
    } else {
        Ok(kept_plan(db, org, plan_id).await?.body.model)
    }
}

pub async fn calculate_of(db: &Database, org: &str, s: Sum) -> ApiResult<Value> {
    let m = match s.model {
        Some(m) => m.checked().map_err(ApiError::invalid)?,
        None => model_for(db, org, &s.model_id, &s.plan_id).await?,
    };
    let values = values_for(&m, s.values)?;
    Ok(m.answer(&values))
}

// ---- Plans ----

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct PlanIn {
    /// The version that was read, for a change.
    pub version: i64,
    pub name: String,
    pub notes: String,
    /// The currency's code, like EUR; left out, money is shown as plain figures.
    pub currency: String,
    /// The model of a new plan. A saved plan keeps its own.
    pub model_id: String,
    /// Copies this plan's model instead: for a copy of a plan.
    pub plan_id: String,
    /// The inputs by key, percent as 20 for 20%.
    pub values: BTreeMap<String, f64>,
}

fn may_change(p: &Kept<Plan>, v: &Viewer) -> bool {
    v.all || p.owner == v.email
}

fn plan_json(p: &Kept<Plan>, v: &Viewer, whole: bool) -> Value {
    let answer = p.body.model.answer(&p.body.values);
    let mut out = json!({
        "id": p.id, "version": p.version, "name": p.body.name, "notes": p.body.notes, "currency": p.body.currency,
        "modelId": p.body.model_id, "modelName": p.body.model.name, "madeBy": p.owner, "createdAt": iso(p.created),
        "updatedAt": iso(p.updated), "updatedBy": p.updated_by, "mayChange": may_change(p, v),
    });
    if whole {
        out["model"] = json!(p.body.model);
        out["values"] = json!(p.body.values);
        out["results"] = answer["results"].clone();
        out["charts"] = answer["charts"].clone();
    } else {
        let results = answer["results"].as_array().cloned().unwrap_or_default();
        let main = results.into_iter().filter(|r| r["main"] == true).take(3);
        out["main"] = main.collect();
    }
    out
}

async fn kept_plan(db: &Database, org: &str, id: &str) -> ApiResult<Kept<Plan>> {
    Kept::find(db, PLANS, org, id)
        .await?
        .ok_or_else(|| ApiError::not_found("No such plan."))
}

pub async fn plans_of(db: &Database, org: &str, v: &Viewer) -> ApiResult<Value> {
    let order = (doc! { "updatedAt": -1, "_id": 1 }, MAX_PLANS);
    let rows = Kept::<Plan>::list(db, PLANS, org, Document::new(), order).await?;
    let plans: Vec<Value> = rows.iter().map(|p| plan_json(p, v, false)).collect();
    Ok(json!({ "plans": plans }))
}

pub async fn plan_of(db: &Database, org: &str, v: &Viewer, id: &str) -> ApiResult<Value> {
    Ok(plan_json(&kept_plan(db, org, id).await?, v, true))
}

/// For the overview: how many plans there are, and the newest.
pub async fn summary(db: &Database, org: &str) -> ApiResult<Value> {
    let count = store::coll(db, PLANS)
        .count_documents(doc! { "orgId": org })
        .await?;
    let order = (doc! { "updatedAt": -1, "_id": 1 }, 1);
    let rows = Kept::<Plan>::list(db, PLANS, org, Document::new(), order).await?;
    let nobody = Viewer::everything("");
    let latest = rows.first().map(|p| plan_json(p, &nobody, false));
    Ok(json!({ "count": count, "latest": latest }))
}

/// Keeps a plan: a new one without `id`. Its maker changes it, and so do owners and admins.
pub async fn save_plan(
    records: &Records,
    org: &str,
    v: &Viewer,
    id: Option<&str>,
    mut p: PlanIn,
) -> ApiResult<Value> {
    let db = &records.db;
    let was = match id {
        None => None,
        Some(id) => Some(kept_plan(db, org, id).await?),
    };
    if was.as_ref().is_some_and(|w| !may_change(w, v)) {
        let why =
            "Only who made this plan, an owner or an admin can change it. Save a copy instead.";
        return Err(ApiError::forbidden(why));
    }
    let mut e = FieldErrors::new();
    short(&mut e, "name".into(), &mut p.name, 80, true);
    short(&mut e, "notes".into(), &mut p.notes, 2000, false);
    p.currency = p.currency.trim().to_uppercase();
    let code = p.currency.len() == 3 && p.currency.chars().all(|c| c.is_ascii_uppercase());
    if !code && !p.currency.is_empty() {
        e.insert("currency".into(), "Use three letters, like EUR.".into());
    }
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    let (model, model_id) = match &was {
        Some(w) => (w.body.model.clone(), w.body.model_id.clone()),
        None if p.plan_id.is_empty() => (model_of(db, org, &p.model_id).await?, p.model_id),
        None => {
            let from = kept_plan(db, org, &p.plan_id).await?.body;
            (from.model, from.model_id)
        }
    };
    let body = Plan {
        name: p.name,
        notes: p.notes,
        currency: p.currency,
        values: values_for(&model, p.values)?,
        model_id,
        model,
    };
    let (saved, what) = match was {
        None => {
            full(db, PLANS, org, MAX_PLANS, "plans").await?;
            let one = Kept::add(db, PLANS, org, &v.email, body).await?;
            (one, "growth-plans.created")
        }
        Some(w) => {
            let at = (v.email.as_str(), p.version);
            let one = w.replace(db, PLANS, org, at, body).await?;
            (Some(one), "growth-plans.updated")
        }
    };
    let saved = saved.ok_or_else(|| ApiError::bad_request("Save it once more."))?;
    tell(records, org, &v.email, what, (&saved.id, &saved.body.name)).await;
    Ok(plan_json(&saved, v, true))
}

pub async fn drop_plan(records: &Records, org: &str, v: &Viewer, id: &str) -> ApiResult<Value> {
    let was = kept_plan(&records.db, org, id).await?;
    if !may_change(&was, v) {
        let why = "Only who made this plan, an owner or an admin can delete it.";
        return Err(ApiError::forbidden(why));
    }
    was.remove(&records.db, PLANS, org).await?;
    let about = (was.id.as_str(), was.body.name.as_str());
    tell(records, org, &v.email, "growth-plans.deleted", about).await;
    Ok(json!({ "deleted": true }))
}

// ---- Routes ----

type Here = (State<AppState>, HeaderMap);

async fn viewer((State(state), headers): &Here, org: &str) -> ApiResult<Viewer> {
    let (user, access) = state.org(headers, org).await?;
    Ok(Viewer::of(&user, &access))
}

async fn models(here: Here, Path(org): Path<String>) -> ApiResult<Json<Value>> {
    let v = viewer(&here, &org).await?;
    Ok(Json(models_of(&here.0.records.db, &org, &v).await?))
}

async fn add_model(
    here: Here,
    Path(org): Path<String>,
    Json(m): Json<ModelIn>,
) -> ApiResult<Response> {
    let v = viewer(&here, &org).await?;
    let saved = save_model(&here.0.records, &org, &v, None, m).await?;
    Ok((StatusCode::CREATED, Json(saved)).into_response())
}

async fn change_model(
    here: Here,
    Path((org, id)): Path<(String, String)>,
    Json(m): Json<ModelIn>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&here, &org).await?;
    Ok(Json(
        save_model(&here.0.records, &org, &v, Some(&id), m).await?,
    ))
}

async fn remove_model(
    here: Here,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&here, &org).await?;
    Ok(Json(drop_model(&here.0.records, &org, &v, &id).await?))
}

async fn calculate(
    here: Here,
    Path(org): Path<String>,
    Json(s): Json<Sum>,
) -> ApiResult<Json<Value>> {
    viewer(&here, &org).await?;
    Ok(Json(calculate_of(&here.0.records.db, &org, s).await?))
}

async fn plans(here: Here, Path(org): Path<String>) -> ApiResult<Json<Value>> {
    let v = viewer(&here, &org).await?;
    Ok(Json(plans_of(&here.0.records.db, &org, &v).await?))
}

async fn plan(here: Here, Path((org, id)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let v = viewer(&here, &org).await?;
    Ok(Json(plan_of(&here.0.records.db, &org, &v, &id).await?))
}

async fn add_plan(
    here: Here,
    Path(org): Path<String>,
    Json(p): Json<PlanIn>,
) -> ApiResult<Response> {
    let v = viewer(&here, &org).await?;
    let saved = save_plan(&here.0.records, &org, &v, None, p).await?;
    Ok((StatusCode::CREATED, Json(saved)).into_response())
}

async fn change_plan(
    here: Here,
    Path((org, id)): Path<(String, String)>,
    Json(p): Json<PlanIn>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&here, &org).await?;
    Ok(Json(
        save_plan(&here.0.records, &org, &v, Some(&id), p).await?,
    ))
}

async fn remove_plan(
    here: Here,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&here, &org).await?;
    Ok(Json(drop_plan(&here.0.records, &org, &v, &id).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ready_models_pass_their_own_rules_and_calculate() {
        for (id, m) in ready() {
            let m = m.checked().unwrap_or_else(|e| panic!("{id}: {e:?}"));
            let a = m.answer(&BTreeMap::new());
            for r in a["results"].as_array().unwrap() {
                assert!(r["value"].is_number(), "{id}: {r}");
            }
        }
    }

    #[test]
    fn leads_to_revenue_calculates_in_steps() {
        let (_, m) = ready().remove(0);
        let a = m.answer(&BTreeMap::from([("win_rate".into(), 25.0)]));
        let of = |key: &str| {
            let all = a["results"].as_array().unwrap();
            all.iter().find(|r| r["key"] == key).unwrap().clone()
        };
        assert_eq!(of("customers")["value"], 200.0);
        assert_eq!(of("good_leads")["value"], 800.0);
        assert_eq!(of("leads")["value"], 2000.0);
        assert_eq!(of("profit")["value"], 60_000.0);
        assert_eq!(of("margin")["value"], 60.0);
        assert_eq!(
            of("leads")["formula"],
            "round up(Good leads needed / Leads that are good)"
        );
        let year = &a["charts"][0]["lines"][1]["points"];
        assert_eq!(
            (year[0].clone(), year[11].clone()),
            (json!(60_000.0), json!(720_000.0))
        );
        let nothing = m.answer(&BTreeMap::from([("order_value".into(), 0.0)]));
        assert!(nothing["results"][0]["value"].is_null());
        assert!(nothing["charts"][0]["lines"][0]["points"][0].is_null());
    }

    #[test]
    fn a_model_says_what_is_wrong_by_field() {
        let one = |change: &dyn Fn(&mut Model)| {
            let mut m = ready().remove(0).1;
            change(&mut m);
            m.checked().unwrap_err()
        };
        let e = one(&|m| {
            m.name = " ".into();
            m.inputs.clear();
        });
        assert_eq!(e["name"], "Fill this in.");
        assert_eq!(e["inputs"], "Use 1 to 20.");
        let e = one(&|m| {
            m.inputs[0].key = "Not good".into();
            m.inputs[1].value = 1e13;
            m.inputs[2].key = "order_value".into();
            m.inputs[3].hint = "x".repeat(201);
            m.results[0].formula = "profit * 2".into();
            m.results[1].formula = "2 +".into();
            m.charts[0].of = vec!["profit".into(), "customers".into()];
            m.charts[1].of = vec!["nothing".into()];
        });
        assert!(e["inputs.0.key"].starts_with("Start with"));
        assert!(e["inputs.1.value"].contains("too large"));
        assert!(e["inputs.2.key"].contains("already"));
        assert!(e["inputs.3.hint"].contains("under 200"));
        assert_eq!(
            e["results.0.formula"],
            "\"profit\" is no input and no result above this one."
        );
        assert_eq!(e["results.1.formula"], "The formula ends too early.");
        assert!(e["charts.0.of"].contains("one unit"));
        assert!(e["charts.1.of"].contains("Choose from"));
        let e = one(&|m| m.charts[0].of.clear());
        assert_eq!(e["charts.0.of"], "Choose 1 to 8 figures.");
    }
}
