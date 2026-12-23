//! Checks before a shift opens: the register is free, a device is paired for it, a receipt printer is set up, the
//! drawer holds the cash a shift starts with, and the settings a bill needs are there. Each says OK or what is wrong; a
//! shift may open all the same, and keeps what the checks found.

use crate::desk::{Desk, minor, text};
use crate::rules::Rules;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use serde_json::{Value, json};

fn check(id: &str, label: &str, problem: Option<String>) -> Value {
    json!({ "id": id, "label": label, "ok": problem.is_none(), "problem": problem.unwrap_or_default() })
}

/// The checks for opening `register` with `cash` in the drawer.
pub async fn run(d: &Desk<'_>, register: &str, cash: f64) -> ApiResult<Vec<Value>> {
    let rules = Rules::load(d).await?;
    let reg = d.maybe("registers", register).await?;
    let in_use = reg
        .as_ref()
        .is_some_and(|r| r.values.get("active") != Some(&json!(false)));
    let busy = in_use && crate::shifts::open_on(d, register).await?.is_some();
    let devices = d
        .find(
            "devices",
            doc! { "values.status": "paired", "values.kind": { "$ne": "kitchen" } },
        )
        .await?;
    let paired = devices.iter().any(|x| {
        let at = text(&x.values, "register");
        at.is_empty() || at == register
    });
    let float = minor(rules.cash_float);
    let money = |c: i64| d.money(c);
    Ok(vec![
        check(
            "register",
            "Register",
            match (in_use, busy) {
                (false, _) => Some("Choose a register that is in use.".into()),
                (true, true) => Some("A shift is already open on this register.".into()),
                _ => None,
            },
        ),
        check(
            "device",
            "Device paired",
            (!paired)
                .then(|| "No paired device sells at this register. Pair one under Devices.".into()),
        ),
        check(
            "printer",
            "Receipt printer",
            rules
                .printer
                .trim()
                .is_empty()
                .then(|| "No receipt printer is set up in Settings.".into()),
        ),
        check(
            "cash",
            "Cash in the drawer",
            (float > 0 && minor(cash) != float).then(|| {
                format!(
                    "The drawer should start with {}, not {}.",
                    money(float),
                    money(minor(cash))
                )
            }),
        ),
        check(
            "settings",
            "Settings for the bill",
            match (rules.shop.trim().is_empty(), rules.default_tax.is_empty()) {
                (true, _) => Some("Write the shop's name for the bill in Settings.".into()),
                (false, true) => Some("Choose the tax of items with none in Settings.".into()),
                _ => None,
            },
        ),
    ])
}

/// One line of what the checks found, kept on the shift.
pub fn summary(found: &[Value]) -> String {
    let wrong: Vec<&str> = found
        .iter()
        .filter(|c| c["ok"] == false)
        .filter_map(|c| c["label"].as_str())
        .collect();
    if wrong.is_empty() {
        format!("All {} checks OK", found.len())
    } else {
        format!(
            "{} of {} not OK: {}",
            wrong.len(),
            found.len(),
            wrong.join(", ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_up_the_checks() {
        let ok = check("a", "A", None);
        let bad = check("b", "Printer", Some("none".into()));
        assert_eq!(summary(&[ok.clone(), ok.clone()]), "All 2 checks OK");
        assert_eq!(summary(&[ok, bad]), "1 of 2 not OK: Printer");
    }
}
