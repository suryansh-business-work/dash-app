//! What the engine checks on its own writes and the shop checks on its own: linked records must exist in the
//! organization, files must have been uploaded to it and fit the field.

use crate::util::Values;
use mongodb::bson::{Bson, doc};
use portal_engine::def::FieldType;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::records::{Records, module_of};
use portal_engine::values::FieldErrors;
use serde_json::Value;

fn ids(v: &Value) -> Vec<String> {
    let one = |v: &Value| {
        v.as_str()
            .or_else(|| v.get("id").and_then(Value::as_str))
            .map(str::to_owned)
    };
    match v {
        Value::Array(a) => a.iter().filter_map(one).collect(),
        v => one(v).into_iter().collect(),
    }
}

/// Checks the `ref` and `file` values of `values` (already normalized) that differ from `before`, and completes files
/// with their stored name, type and size.
pub async fn check(
    records: &Records,
    org: &str,
    module: &str,
    values: &mut Values,
    before: Option<&Values>,
) -> ApiResult<()> {
    let def = records.def_for(org);
    let mut errors = FieldErrors::new();
    for f in &module_of(&def, module)?.fields {
        let Some(value) = values.get(&f.key).filter(|v| !v.is_null()).cloned() else {
            continue;
        };
        match f.kind {
            FieldType::Ref if before.and_then(|b| b.get(&f.key)) != Some(&value) => {
                let target = module_of(&def, f.module.as_deref().unwrap_or_default())?;
                let filter = doc! { "_id": value.as_str().unwrap_or_default(), "orgId": org, "deletedAt": Bson::Null };
                if records.coll(&target.id).count_documents(filter).await? == 0 {
                    errors.insert(
                        f.key.clone(),
                        format!("Choose an existing {}.", target.singular.to_lowercase()),
                    );
                }
            }
            FieldType::File => {
                let wanted = ids(&value);
                let stored = files::lookup(&records.db, org, &wanted).await?;
                let mut out = Vec::new();
                for id in &wanted {
                    let problem = match stored.get(id) {
                        None => "A file is missing: upload it again.".into(),
                        Some(m) if !f.accepts(&m.mime) => {
                            format!("{} does not take {} files.", f.label, m.mime)
                        }
                        Some(m) if m.size > f.max_bytes() => {
                            format!("Use files of at most {} MB.", f.max_bytes() / (1024 * 1024))
                        }
                        Some(m) => {
                            out.push(m.json());
                            continue;
                        }
                    };
                    errors.insert(f.key.clone(), problem);
                }
                let kept = if f.multiple {
                    Value::Array(out)
                } else {
                    out.pop().unwrap_or(Value::Null)
                };
                values.insert(f.key.clone(), kept);
            }
            _ => {}
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(errors))
    }
}
