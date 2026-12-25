//! Tax registrations. Every country writes its numbers its own way and most carry a check digit, so a typing error is
//! found before it is printed on an invoice. A country without its own kind here uses `other`: any number.

use crate::rules::{flag, text};
use portal_engine::values::FieldErrors;
use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;

fn pattern(p: &str) -> Regex {
    Regex::new(p).expect("tax pattern")
}

static GSTIN: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^\d{2}[A-Z]{5}\d{4}[A-Z][A-Z0-9]Z[A-Z0-9]$"));
static VAT_EU: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^(ATU\d{8}|BE[01]\d{9}|BG\d{9,10}|CY\d{8}[A-Z]|CZ\d{8,10}|DE\d{9}|DK\d{8}|EE\d{9}|EL\d{9}|ES[A-Z0-9]\d{7}[A-Z0-9]|FI\d{8}|FR[A-Z0-9]{2}\d{9}|HR\d{11}|HU\d{8}|IE\d[A-Z0-9]\d{5}[A-Z]{1,2}|IT\d{11}|LT(\d{9}|\d{12})|LU\d{8}|LV\d{11}|MT\d{8}|NL\d{9}B\d{2}|PL\d{10}|PT\d{9}|RO\d{2,10}|SE\d{12}|SI\d{8}|SK\d{10}|XI\d{9})$",
    )
});
static VAT_GB: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(GB)?\d{9}(\d{3})?$"));
static EIN: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\d{9}$"));
static ABN: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\d{11}$"));
static GST_CA: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\d{9}(RT\d{4})?$"));
static TRN: LazyLock<Regex> = LazyLock::new(|| pattern(r"^100\d{12}$"));
static OTHER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Z0-9][A-Z0-9 ./-]{3,29}$"));

/// The kinds of tax registration, as `settings.taxKind` names them.
pub const KINDS: [&str; 8] = [
    "gst-in", "vat-eu", "vat-gb", "ein-us", "abn-au", "gst-ca", "trn-ae", "other",
];

fn ds(s: &str) -> Vec<u32> {
    s.chars().filter_map(|c| c.to_digit(10)).collect()
}

/// India: each of the first 14 characters (as 0 to 35) counts once or twice, its quotient and remainder by 36 added.
pub fn gstin(n: &str) -> bool {
    let v: Vec<u32> = n.chars().filter_map(|c| c.to_digit(36)).collect();
    if !GSTIN.is_match(n) || v.len() != 15 {
        return false;
    }
    let sum: u32 = v[..14]
        .iter()
        .enumerate()
        .map(|(i, d)| d * if i % 2 == 0 { 1 } else { 2 })
        .map(|p| p / 36 + p % 36)
        .sum();
    (36 - sum % 36) % 36 == v[14]
}

/// Britain: the first seven digits weighted 8 to 2, and the last two, leave 0 (or 42 for newer numbers) by 97.
fn vat_gb(n: &str) -> bool {
    let d = ds(n);
    if !VAT_GB.is_match(n) {
        return false;
    }
    let sum: u32 = d[..7].iter().zip((2..=8).rev()).map(|(a, w)| a * w).sum();
    let all = sum + d[7] * 10 + d[8];
    all.is_multiple_of(97) || (all + 55).is_multiple_of(97)
}

/// Australia: one taken off the first digit, the eleven weighted digits are a multiple of 89.
fn abn(n: &str) -> bool {
    let d = ds(n);
    if !ABN.is_match(n) || d[0] == 0 {
        return false;
    }
    let weights = [10, 1, 3, 5, 7, 9, 11, 13, 15, 17, 19];
    let sum: u32 = d.iter().zip(weights).map(|(a, w)| a * w).sum();
    (sum - 10).is_multiple_of(89)
}

/// Canada: the nine digits of the business number pass the Luhn check.
fn gst_ca(n: &str) -> bool {
    let d = ds(n);
    GST_CA.is_match(n)
        && d[..9]
            .iter()
            .enumerate()
            .map(|(i, a)| {
                if i % 2 == 1 {
                    a * 2 / 10 + a * 2 % 10
                } else {
                    *a
                }
            })
            .sum::<u32>()
            % 10
            == 0
}

/// What is wrong with a number of this kind.
fn problem(kind: &str, number: &str) -> Option<&'static str> {
    let n: String = number
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '.'))
        .collect();
    let (ok, why) = match kind {
        "gst-in" => (
            gstin(&n),
            "Check the GSTIN: 15 characters that add up, like 27AAPFU0939F1ZV.",
        ),
        "vat-eu" => (
            VAT_EU.is_match(&n),
            "Start with the country and write the number its way, like DE136695976.",
        ),
        "vat-gb" => (
            vat_gb(&n),
            "Check the VAT number: GB and 9 digits that add up.",
        ),
        "ein-us" => (EIN.is_match(&n), "An EIN is 9 digits, like 12-3456789."),
        "abn-au" => (abn(&n), "Check the ABN: 11 digits that add up."),
        "gst-ca" => (
            gst_ca(&n),
            "Check the GST/HST number: 9 digits that add up, then RT0001.",
        ),
        "trn-ae" => (TRN.is_match(&n), "A TRN is 15 digits that start with 100."),
        _ => (
            OTHER.is_match(number),
            "Use 4 to 30 letters and digits (spaces, dots, dashes and slashes are fine).",
        ),
    };
    (!ok).then_some(why)
}

/// The kind of these settings. An organization that never chose one: the Indian GST for a tax called GST in rupees.
pub fn kind_of(s: &Map<String, Value>, currency: &str) -> String {
    text(s, "taxKind").unwrap_or_else(|| {
        let gst = text(s, "taxName").is_some_and(|n| n.eq_ignore_ascii_case("GST"));
        if gst && currency == "INR" {
            "gst-in".into()
        } else {
            "other".into()
        }
    })
}

/// Checks the tax registration as it will be saved (`s`: the settings with the change in them).
pub fn check(s: &Map<String, Value>, currency: &str) -> FieldErrors {
    let mut e = FieldErrors::new();
    let name = text(s, "taxName").unwrap_or_default();
    if name.is_empty() || name.chars().count() > 30 {
        e.insert(
            "taxName".into(),
            "Name the tax, like GST or VAT (up to 30 characters).".into(),
        );
    }
    let kind = kind_of(s, currency);
    if !KINDS.contains(&kind.as_str()) {
        e.insert("taxKind".into(), "Choose the kind of registration.".into());
    }
    let number = text(s, "gstin").unwrap_or_default().to_uppercase();
    if number.is_empty() {
        if flag(s, "gstRegistered") == Some(true) {
            e.insert(
                "gstin".into(),
                format!("Enter the {name} number to turn {name} on."),
            );
        }
    } else if let Some(why) = problem(&kind, &number) {
        e.insert("gstin".into(), why.into());
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_are_checked_the_way_their_country_writes_them() {
        for (kind, good, bad) in [
            ("gst-in", "27AAPFU0939F1ZV", "27AAPFU0939F1ZW"),
            ("gst-in", "27AAPFU0939F1ZV", "27AAPFU0939F1"),
            ("vat-eu", "DE 136 695 976", "DE12"),
            ("vat-eu", "NL004495445B01", "GB123456789"),
            ("vat-gb", "GB 980 7806 84", "GB980780685"),
            ("vat-gb", "980780684", "98078"),
            ("ein-us", "12-3456789", "12-345678"),
            ("abn-au", "51 824 753 556", "51 824 753 557"),
            ("abn-au", "51824753556", "01824753556"),
            ("gst-ca", "123456782 RT0001", "123456789RT0001"),
            ("trn-ae", "100123456789012", "200123456789012"),
            ("other", "NO 123.456", "!"),
        ] {
            assert_eq!(problem(kind, good), None, "{kind} {good}");
            assert!(problem(kind, bad).is_some(), "{kind} {bad}");
        }
    }

    #[test]
    fn a_registration_names_its_kind() {
        let s = |v: Value| v.as_object().unwrap().clone();
        let old = s(json!({ "taxName": "gst", "gstin": "27aapfu0939f1zv" }));
        assert_eq!(kind_of(&old, "INR"), "gst-in");
        assert_eq!(kind_of(&old, "NZD"), "other");
        assert!(check(&old, "INR").is_empty());
        let on = s(json!({ "taxName": "VAT", "taxKind": "vat-eu", "gstRegistered": true }));
        assert_eq!(
            check(&on, "EUR")["gstin"],
            "Enter the VAT number to turn VAT on."
        );
        let odd = s(json!({ "taxKind": "moon", "gstin": "ABC123" }));
        let e = check(&odd, "EUR");
        assert!(e.contains_key("taxKind") && e.contains_key("taxName") && !e.contains_key("gstin"));
    }
}
