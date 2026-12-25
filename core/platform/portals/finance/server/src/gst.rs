//! The state a GST invoice is for. Inside the seller's own state the tax is CGST and SGST (UTGST in a union territory
//! without a legislature), half each; to another state it is IGST. Which one it is follows from the seller's GSTIN and
//! the place of supply, so nobody picks it by hand.

use crate::billing::{Line, TaxPart};
use crate::documents::TaxId;
use crate::tax::gstin;
use serde_json::{Value, json};

/// The states and union territories by their GST code. 97 is other territory (at sea).
const STATES: [(&str, &str); 38] = [
    ("01", "Jammu and Kashmir"),
    ("02", "Himachal Pradesh"),
    ("03", "Punjab"),
    ("04", "Chandigarh"),
    ("05", "Uttarakhand"),
    ("06", "Haryana"),
    ("07", "Delhi"),
    ("08", "Rajasthan"),
    ("09", "Uttar Pradesh"),
    ("10", "Bihar"),
    ("11", "Sikkim"),
    ("12", "Arunachal Pradesh"),
    ("13", "Nagaland"),
    ("14", "Manipur"),
    ("15", "Mizoram"),
    ("16", "Tripura"),
    ("17", "Meghalaya"),
    ("18", "Assam"),
    ("19", "West Bengal"),
    ("20", "Jharkhand"),
    ("21", "Odisha"),
    ("22", "Chhattisgarh"),
    ("23", "Madhya Pradesh"),
    ("24", "Gujarat"),
    ("26", "Dadra and Nagar Haveli and Daman and Diu"),
    ("27", "Maharashtra"),
    ("29", "Karnataka"),
    ("30", "Goa"),
    ("31", "Lakshadweep"),
    ("32", "Kerala"),
    ("33", "Tamil Nadu"),
    ("34", "Puducherry"),
    ("35", "Andaman and Nicobar Islands"),
    ("36", "Telangana"),
    ("37", "Andhra Pradesh"),
    ("38", "Ladakh"),
    ("96", "Outside India"),
    ("97", "Other territory"),
];
/// Union territories without a legislature of their own.
const UNION: [&str; 6] = ["04", "26", "31", "35", "38", "97"];

fn name_of(code: &str) -> Option<&'static str> {
    STATES.iter().find(|(c, _)| *c == code).map(|(_, n)| *n)
}

/// "27 Maharashtra"; nothing for no code.
pub fn state_label(code: &str) -> String {
    name_of(code).map_or_else(String::new, |n| format!("{code} {n}"))
}

/// The state of a GSTIN; none for a number that is not one.
fn state_of(number: &str) -> Option<String> {
    let number = number.trim().to_uppercase();
    let code = number.get(..2)?;
    (gstin(&number) && name_of(code).is_some()).then(|| code.to_owned())
}

/// The seller's own state, when it is registered for GST.
pub fn own_state(tax: &TaxId) -> Option<String> {
    tax.registered.then(|| state_of(&tax.number)).flatten()
}

/// The place of supply of an invoice: the one chosen, else the state of the customer's GSTIN, else none.
pub fn place(chosen: &str, customer_number: &str) -> Result<String, &'static str> {
    match chosen.trim() {
        "" => Ok(state_of(customer_number).unwrap_or_default()),
        code if name_of(code).is_some() => Ok(code.to_owned()),
        _ => Err("Choose a state from the list."),
    }
}

/// The states to choose from, for a seller with a GSTIN.
pub fn choices(tax: &TaxId) -> Vec<Value> {
    let on = own_state(tax).is_some();
    STATES
        .iter()
        .filter(|_| on)
        .map(|(code, name)| json!({ "code": code, "name": name }))
        .collect()
}

/// Splits the tax of each line the way its place of supply asks. A cess stays one tax. Without a GSTIN or a place the
/// rates keep the parts they were set up with.
pub fn split(lines: &mut [Line], own: Option<&str>, place: &str) {
    let Some(own) = own.filter(|_| !place.is_empty()) else {
        return;
    };
    for l in lines {
        if l.tax_pct <= 0.0 || l.tax_name.to_lowercase().contains("cess") {
            continue;
        }
        let part = |name: &str, pct: f64| TaxPart {
            name: name.into(),
            pct,
        };
        l.tax_parts = if own == place {
            let half = l.tax_pct / 2.0;
            let second = if UNION.contains(&own) {
                "UTGST"
            } else {
                "SGST"
            };
            vec![part("CGST", half), part(second, half)]
        } else {
            vec![part("IGST", l.tax_pct)]
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MH: &str = "27AAPFU0939F1ZV";

    fn line(name: &str, pct: f64) -> Line {
        Line {
            tax: name.into(),
            tax_name: name.into(),
            tax_pct: pct,
            ..Line::default()
        }
    }

    fn names(l: &Line) -> Vec<(&str, f64)> {
        l.tax_parts
            .iter()
            .map(|p| (p.name.as_str(), p.pct))
            .collect()
    }

    #[test]
    fn the_state_decides_the_kind_of_tax() {
        let tax = TaxId {
            registered: true,
            number: MH.into(),
            ..TaxId::default()
        };
        let own = own_state(&tax);
        assert_eq!(own.as_deref(), Some("27"));
        assert_eq!(choices(&tax).len(), STATES.len());
        assert!(choices(&TaxId::default()).is_empty());
        assert_eq!(own_state(&TaxId::default()), None);

        let mut lines = [line("GST", 18.0), line("Cess", 1.0), line("", 0.0)];
        split(&mut lines, own.as_deref(), "27");
        assert_eq!(names(&lines[0]), [("CGST", 9.0), ("SGST", 9.0)]);
        assert!(names(&lines[1]).is_empty() && names(&lines[2]).is_empty());
        split(&mut lines, own.as_deref(), "29");
        assert_eq!(names(&lines[0]), [("IGST", 18.0)]);
        split(&mut lines, Some("04"), "04");
        assert_eq!(names(&lines[0]), [("CGST", 9.0), ("UTGST", 9.0)]);
        // Without a place or a GSTIN nothing changes.
        split(&mut lines, None, "27");
        split(&mut lines, Some("27"), "");
        assert_eq!(names(&lines[0])[1].0, "UTGST");
    }

    #[test]
    fn a_place_is_chosen_or_read_from_the_customers_number() {
        assert_eq!(place("", MH), Ok("27".into()));
        assert_eq!(place("29", MH), Ok("29".into()));
        assert_eq!(place("", "GB123456789"), Ok(String::new()));
        assert!(place("99", "").is_err());
        assert_eq!(state_label("27"), "27 Maharashtra");
        assert_eq!(state_label(""), "");
    }
}
