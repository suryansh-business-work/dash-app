//! HR maths and input rules with no database in them. Money is whole paise (`i64`) inside; records keep rupees
//! with two decimals, the engine's currency fields. Dates are `YYYY-MM-DD` day keys (see `portal_engine::calendar`).

pub mod amount;
pub mod deductions;
pub mod employee;
pub mod input;
pub mod leave;
pub mod org;
pub mod pay_types;
pub mod payroll;
pub mod place;
pub mod starter;
pub mod tax;

/// Rupees (as sent and stored) to whole paise, without float drift: 1234.56 is 123 456 paise.
#[allow(clippy::cast_possible_truncation)]
pub fn to_paise(rupees: f64) -> i64 {
    (rupees * 100.0).round() as i64
}

/// Whole paise to rupees with two decimals.
#[allow(clippy::cast_precision_loss)]
pub fn to_rupees(paise: i64) -> f64 {
    paise as f64 / 100.0
}

/// Today's day key in UTC; the desk works by the organization's own day (`store::today`).
pub fn today() -> String {
    now()[..10].to_owned()
}

/// Now, RFC 3339 (UTC).
pub fn now() -> String {
    mongodb::bson::DateTime::now()
        .try_to_rfc3339_string()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_rupees_to_whole_paise_and_back_without_float_drift() {
        assert_eq!(to_paise(1234.56), 123_456);
        assert_eq!(to_paise(0.1 + 0.2), 30);
        assert!((to_rupees(123_457) - 1234.57).abs() < 1e-9);
        assert_eq!(today().len(), 10);
    }
}
