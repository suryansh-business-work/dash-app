//! AI at the counter and in the office, through the organization's own AI settings (prompts editable per
//! organization, usage and limits in the AI portal). Care advice reads a garment, its fabric and what was noticed at
//! intake and answers how to treat it; the brief reads the plant's figures of the day and answers what to act on.

use crate::kit::{Get, find, invalid};
use crate::plant;
use portal_engine::ai::{AiAsk, PromptDef};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::system(
            "laundry.care.system",
            "Garment care rules",
            "You are the head of a laundry and dry-cleaning plant. You advise how to treat one garment safely: which \
             stages it needs (sorting, stain, washing, dry-cleaning, drying, ironing), the highest wash temperature, \
             what can go wrong and one short sentence the counter can tell the customer about risk. Be careful with \
             silk, wool, leather, sequins, embroidery and dark colours. Never promise a stain will come out.",
        ),
        PromptDef::user(
            "laundry.care.user",
            "Advise on one garment",
            "Garment: {{garment}}\nFabric: {{fabric}}\nCare rules of the fabric: {{care}}\nNoticed at intake: \
             {{remarks}}\nNotes: {{notes}}",
        )
        .require(&["garment"]),
        PromptDef::system(
            "laundry.brief.system",
            "Daily brief rules",
            "You run operations of a laundry. From the figures given, write what the manager must act on today: \
             late orders, stages that pile up, machines that are down or short, stock, claims. At most six short \
             points, most urgent first. Use only the figures given.",
        ),
        PromptDef::user("laundry.brief.user", "Brief the manager", "Figures of today:\n{{figures}}").require(&["figures"]),
    ]
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Care {
    /// Id of the garment in the catalogue.
    pub garment: String,
    /// Id of the fabric (the garment's usual one when left out).
    #[serde(default)]
    pub fabric: String,
    #[serde(default)]
    pub remarks: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Advice {
    /// Stages in order, from: sorting, stain, washing, dry-cleaning, drying, ironing.
    pub stages: Vec<String>,
    /// Highest wash temperature in °C, 0 when it must not be washed in water.
    pub max_temp: u32,
    pub warnings: Vec<String>,
    /// One sentence for the customer.
    pub customer_note: String,
}

pub async fn care(records: &Records, org: &str, c: &Care, by: &str) -> ApiResult<Value> {
    if c.notes.chars().count() > 1000 {
        return Err(invalid("notes", "Use at most 1000 characters."));
    }
    let g = records
        .get(org, "garments", &c.garment)
        .await?
        .ok_or_else(|| invalid("garment", "Choose a garment."))?;
    let fabric_id = if c.fabric.is_empty() {
        g.s("fabric").to_owned()
    } else {
        c.fabric.clone()
    };
    let f = if fabric_id.is_empty() {
        None
    } else {
        records.get(org, "fabrics", &fabric_id).await?
    };
    let ask = AiAsk::new("laundry.care.user")
        .system("laundry.care.system")
        .var("garment", g.s("name"))
        .var("fabric", f.as_ref().map_or("not known", |f| f.s("name")))
        .var(
            "care",
            f.as_ref()
                .map_or_else(String::new, |f| f.list("care").join(", ")),
        )
        .var("remarks", c.remarks.join(", "))
        .var("notes", c.notes.trim())
        .by(by);
    let mut advice: Advice = records.ai().ask_json(org, ask).await?;
    let known = [
        "sorting",
        "stain",
        "washing",
        "dry-cleaning",
        "drying",
        "ironing",
    ];
    advice.stages.retain(|s| known.contains(&s.as_str()));
    Ok(serde_json::to_value(advice).unwrap_or_default())
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Brief {
    pub points: Vec<String>,
}

/// The figures of the day, and the AI's points about them.
pub async fn brief(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    let figures = figures(records, org).await?;
    let ask = AiAsk::new("laundry.brief.user")
        .system("laundry.brief.system")
        .var(
            "figures",
            serde_json::to_string_pretty(&figures).unwrap_or_default(),
        )
        .by(by);
    let b: Brief = records.ai().ask_json(org, ask).await?;
    Ok(json!({ "points": b.points, "figures": figures }))
}

pub async fn figures(records: &Records, org: &str) -> ApiResult<Value> {
    let load = plant::load(records, org, "").await?;
    let machines = find(records, org, "machines", json!({})).await?;
    let down: Vec<&str> = machines
        .iter()
        .filter(|m| matches!(m.s("status"), "down" | "service"))
        .map(|m| m.s("name"))
        .collect();
    let stock = find(records, org, "consumables", json!({})).await?;
    let low: Vec<Value> = stock
        .iter()
        .filter(|c| c.f("reorderAt") > 0.0 && c.f("stock") <= c.f("reorderAt"))
        .map(|c| json!({ "name": c.s("name"), "left": c.f("stock"), "unit": c.s("unit") }))
        .collect();
    let issues = find(records, org, "issues", json!({})).await?;
    let open = issues
        .iter()
        .filter(|i| matches!(i.s("status"), "open" | "rework" | "claim"))
        .count();
    Ok(json!({
        "stages": load["stages"], "machineHours": load["machines"], "lateOrders": load["overdue"],
        "dueByTomorrow": load["dueByTomorrow"], "dailyCapacity": load["dailyCapacity"], "machinesDown": down,
        "lowStock": low, "openIssues": open,
    }))
}
