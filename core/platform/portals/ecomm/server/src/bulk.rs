//! The same change on many products: filing them under a category or brand, and their parcel sizes, also from a CSV
//! file. What cannot be changed is said line by line; the rest is saved.

use crate::activity;
use crate::in_tx;
use crate::products::{self, Detail, MISSING, MODULE, Variant};
use crate::settings::Settings;
use crate::tx::Save;
use crate::util::{bad_field, s};
use crate::warehouses;
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use portal_engine::sheets;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The parcel of a variant: grams and whole centimetres. What is left out stays as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Parcel {
    /// In grams.
    pub weight: Option<i64>,
    /// In whole centimetres.
    pub length: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

const MOST: i64 = 10_000_000;

impl Parcel {
    fn parts(&self) -> [(&'static str, Option<i64>); 4] {
        [
            ("weight", self.weight),
            ("length", self.length),
            ("width", self.width),
            ("height", self.height),
        ]
    }
    fn is_empty(&self) -> bool {
        self.parts().iter().all(|(_, n)| n.is_none())
    }
    /// Writes it on the variant. Says whether something changed.
    fn put(&self, v: &mut Variant) -> bool {
        let before = v.clone();
        for (to, n) in [
            (&mut v.weight, self.weight),
            (&mut v.length, self.length),
            (&mut v.width, self.width),
            (&mut v.height, self.height),
        ] {
            if n.is_some() {
                *to = n;
            }
        }
        *v != before
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Set {
    /// 1 to 100 product record ids.
    pub ids: Vec<String>,
    /// File them under this category (a record id).
    pub category: Option<String>,
    /// Give them this brand (a record id).
    pub brand: Option<String>,
    /// The parcel of every variant.
    pub parcel: Option<Parcel>,
    /// Where they lie: the id of a warehouse, or empty for the main one.
    pub warehouse: Option<String>,
}

/// Changes many products the same way. Answers what became of each.
pub async fn set(
    records: &Records,
    org: &str,
    input: &Set,
    actor: &Actor,
) -> ApiResult<Vec<Value>> {
    if input.ids.is_empty() || input.ids.len() > 100 {
        return Err(ApiError::bad_request("Choose 1 to 100 products."));
    }
    let parcel = input.parcel.filter(|p| !p.is_empty());
    let filed = input.category.is_some() || input.brand.is_some();
    if !filed && parcel.is_none() && input.warehouse.is_none() {
        return Err(ApiError::bad_request("Choose what to change."));
    }
    for (k, n) in parcel.unwrap_or_default().parts() {
        if n.is_some_and(|n| !(1..=MOST).contains(&n)) {
            return Err(bad_field(k, "Enter a whole number above 0."));
        }
    }
    for (k, module, id) in [
        ("category", "categories", &input.category),
        ("brand", "brands", &input.brand),
    ] {
        if let Some(id) = id
            && records
                .get(org, module, id)
                .await?
                .is_none_or(|r| r.deleted_at.is_some())
        {
            return Err(bad_field(k, "Choose an existing one."));
        }
    }
    let settings = Settings::of(records, org).await?;
    let mut out = Vec::new();
    for id in &input.ids {
        let one: ApiResult<String> = in_tx!(records, org, actor, |tx| {
            let p = tx.live(MODULE, id, MISSING).await?;
            let mut d: Detail = p.detail()?;
            let mut values = p.values().clone();
            for (k, id) in [("category", &input.category), ("brand", &input.brand)] {
                if let Some(id) = id {
                    values.insert(k.into(), json!(id));
                }
            }
            let mut changed = &values != p.values();
            if let Some(w) = input.warehouse.as_ref().filter(|w| **w != d.warehouse) {
                warehouses::hold(tx, w).await?;
                d.warehouse.clone_from(w);
                changed = true;
            }
            for v in &mut d.variants {
                changed |= parcel.is_some_and(|x| x.put(v));
            }
            if changed {
                products::figures(&mut values, &d.variants, &settings);
                let saved = tx.save(MODULE, &p, &values, Some(&d), Save::Change).await?;
                activity::note(tx, &p, &saved).await?;
            }
            Ok(s(&values, "name").to_owned())
        });
        out.push(match one {
            Ok(name) => json!({ "id": id, "name": name, "ok": true }),
            Err(e) if e.status.is_server_error() => return Err(e),
            Err(e) => json!({ "id": id, "ok": false, "error": e.message }),
        });
    }
    Ok(out)
}

const HEADERS: [&str; 7] = [
    "SKU",
    "Product",
    "Variant",
    "Weight (g)",
    "Length (cm)",
    "Width (cm)",
    "Height (cm)",
];

/// Every variant with its parcel, as a CSV file that [`import`] reads back.
pub async fn export(records: &Records, org: &str) -> ApiResult<Vec<u8>> {
    let mut found = records
        .coll(MODULE)
        .find(
            doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": { "$ne": "archived" } },
        )
        .sort(doc! { "values.name": 1, "_id": 1 })
        .await?;
    let mut rows: Vec<Vec<Value>> = Vec::new();
    while let Some(d) = found.try_next().await? {
        let p = crate::tx::Stored::new(d);
        for v in p.detail::<Detail>()?.variants {
            rows.push(vec![
                json!(v.sku),
                p.values()["name"].clone(),
                json!(v.label()),
                json!(v.weight),
                json!(v.length),
                json!(v.width),
                json!(v.height),
            ]);
        }
    }
    sheets::write_csv(&HEADERS, &rows).map_err(|e| ApiError::internal(&e))
}

/// A cell as a whole number; blank is None.
fn cell(row: &[String], at: Option<usize>) -> Result<Option<i64>, ()> {
    let text = at.and_then(|i| row.get(i)).map_or("", |t| t.trim());
    if text.is_empty() {
        return Ok(None);
    }
    let n = text.strip_suffix(".0").unwrap_or(text).parse::<i64>();
    n.ok()
        .filter(|n| (1..=MOST).contains(n))
        .map(Some)
        .ok_or(())
}

/// Reads parcels by SKU from a CSV text. A blank cell leaves what is there. Answers `{ changed, same, problems: [{ row,
/// sku, problem }] }`; rows with a problem are left out, the others are saved.
pub async fn import(records: &Records, org: &str, csv: &str, actor: &Actor) -> ApiResult<Value> {
    let sheet = sheets::read(csv.as_bytes(), "parcels.csv").map_err(|e| bad_field("csv", e))?;
    let column = |names: &[&str]| sheets::find_column(&sheet.headers, names);
    let Some(sku) = column(&["SKU"]) else {
        return Err(bad_field("csv", "The file needs a column SKU."));
    };
    let at = [
        column(&["Weight (g)", "Weight"]),
        column(&["Length (cm)", "Length"]),
        column(&["Width (cm)", "Width"]),
        column(&["Height (cm)", "Height"]),
    ];
    if at.iter().all(Option::is_none) {
        return Err(bad_field(
            "csv",
            "The file needs a column Weight (g), Length (cm), Width (cm) or Height (cm).",
        ));
    }
    let mut problems: Vec<Value> = Vec::new();
    let mut wanted: BTreeMap<String, (usize, Parcel)> = BTreeMap::new();
    for (i, row) in sheet.rows.iter().enumerate() {
        // As the person sees it in the file: the headers are row 1.
        let n = i + 2;
        let code = row.get(sku).map_or("", |t| t.trim()).to_uppercase();
        let read: Vec<Result<Option<i64>, ()>> = at.iter().map(|c| cell(row, *c)).collect();
        let problem = if code.is_empty() {
            Some("There is no SKU.")
        } else if read.iter().any(Result::is_err) {
            Some("Use whole numbers above 0, grams and centimetres.")
        } else if wanted.contains_key(&code) {
            Some("This SKU is in the file twice.")
        } else {
            None
        };
        if let Some(p) = problem {
            problems.push(json!({ "row": n, "sku": code, "problem": p }));
            continue;
        }
        let of = |i: usize| read[i].unwrap_or(None);
        let parcel = Parcel {
            weight: of(0),
            length: of(1),
            width: of(2),
            height: of(3),
        };
        wanted.insert(code, (n, parcel));
    }
    let skus: Vec<&String> = wanted.keys().collect();
    let found: Vec<Document> = records
        .coll(MODULE)
        .find(
            doc! { "orgId": org, "deletedAt": Bson::Null, "detail.variants.sku": { "$in": skus } },
        )
        .projection(doc! { "_id": 1 })
        .await?
        .try_collect()
        .await?;
    let settings = Settings::of(records, org).await?;
    let mut changed = 0_usize;
    let mut seen: Vec<String> = Vec::new();
    for id in found.iter().filter_map(|d| d.get_str("_id").ok()) {
        let (mut codes, n) = in_tx!(records, org, actor, |tx| {
            let mut codes: Vec<String> = Vec::new();
            let mut n = 0_usize;
            let Some(p) = tx.maybe(MODULE, id).await? else {
                return Ok((codes, n));
            };
            let mut d: Detail = p.detail()?;
            for v in &mut d.variants {
                if let Some((_, parcel)) = wanted.get(&v.sku) {
                    codes.push(v.sku.clone());
                    n += usize::from(parcel.put(v));
                }
            }
            if n > 0 {
                let mut values = p.values().clone();
                products::figures(&mut values, &d.variants, &settings);
                let saved = tx.save(MODULE, &p, &values, Some(&d), Save::Change).await?;
                activity::note(tx, &p, &saved).await?;
            }
            Ok((codes, n))
        })?;
        seen.append(&mut codes);
        changed += n;
    }
    for (code, (n, _)) in wanted.iter().filter(|(c, _)| !seen.contains(c)) {
        problems.push(json!({ "row": n, "sku": code, "problem": "No product has this SKU." }));
    }
    problems.sort_by_key(|p| p["row"].as_u64());
    Ok(json!({ "changed": changed, "same": seen.len() - changed, "problems": problems }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cells_and_parcels() {
        let row: Vec<String> = ["12", " 7.0 ", "", "0", "x"].map(String::from).to_vec();
        assert_eq!(cell(&row, Some(0)), Ok(Some(12)));
        assert_eq!(cell(&row, Some(1)), Ok(Some(7)));
        assert_eq!(cell(&row, Some(2)), Ok(None));
        assert_eq!(cell(&row, Some(9)), Ok(None));
        assert_eq!(cell(&row, None), Ok(None));
        assert!(cell(&row, Some(3)).is_err() && cell(&row, Some(4)).is_err());
        let mut v = Variant::default();
        let p = Parcel {
            weight: Some(5),
            ..Parcel::default()
        };
        assert!(p.put(&mut v) && !p.put(&mut v));
        assert_eq!((v.weight, v.length), (Some(5), None));
        assert!(Parcel::default().is_empty() && !p.is_empty());
    }
}
