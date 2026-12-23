//! The bank account a seller is paid into, and its check. The seller (or staff for them) gives the holder, the bank,
//! its branch code and the number; the shop keeps all but the number (only its last four), and asks Integrations to
//! check the account with the organization's payout connection (`ecomm.connection-requests.created`, kind
//! `bank.verify`), which answers with `integrations.connection-answers.created`. A check that is refused or not
//! answered says why and leaves the account unchecked; a payout is never held back by it.

use crate::util::{bad_field, clean, iso};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::asks::Line;
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// How the shop asks Integrations.
pub const LINE: Line = Line {
    portal: "ecomm",
    table: "_shop_connection_requests",
    fallback: "The bank account could not be checked.",
};
/// The work asked of Integrations.
pub const KIND: &str = "bank.verify";
const COLL: &str = "_shop_vendor_banks";
pub const VERIFIED: &str = "verified";
pub const MISMATCH: &str = "mismatch";
pub const UNCHECKED: &str = "unchecked";

/// The account a seller is paid into.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewBank {
    /// The name on the account.
    pub holder: String,
    /// The name of the bank.
    pub bank: String,
    /// The bank's code for the branch (IFSC, sort code, routing number).
    pub code: String,
    /// The account number; only its last four characters are kept.
    pub number: String,
}

impl NewBank {
    fn cleaned(&self) -> ApiResult<(String, String, String, String)> {
        let holder = clean(&self.holder, 120, "holder")?;
        if holder.is_empty() {
            return Err(bad_field("holder", "Enter the name on the account."));
        }
        let bank = clean(&self.bank, 120, "bank")?;
        let code: String = self
            .code
            .split_whitespace()
            .collect::<String>()
            .to_uppercase();
        if !(4..=20).contains(&code.len()) || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(bad_field(
                "code",
                "Use the bank's code: 4 to 20 letters and digits.",
            ));
        }
        let number: String = self.number.split_whitespace().collect();
        if !(6..=34).contains(&number.len()) || !number.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(bad_field(
                "number",
                "Use the account number: 6 to 34 letters and digits.",
            ));
        }
        Ok((holder, bank, code, number))
    }
}

fn rows(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(COLL)
}

/// The seller's account as the shop keeps it, or `null`.
pub async fn show(records: &Records, org: &str, vendor: &str) -> ApiResult<Value> {
    let found = rows(records)
        .find_one(doc! { "orgId": org, "vendor": vendor })
        .await?;
    Ok(found.map_or(Value::Null, |d| {
        let t = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
        json!({
            "holder": t("holder"), "bank": t("bank"), "code": t("code"), "last4": t("last4"), "status": t("status"),
            "registeredName": t("registeredName"), "note": t("note"), "by": t("by"),
            "checkedAt": d.get_datetime("checkedAt").ok().map(|at| iso(*at)),
        })
    }))
}

/// What Integrations said of the account: verified (with the name the bank has), a name that is not the holder's,
/// or unchecked with the reason.
fn outcome(answer: Result<Value, String>, holder: &str) -> (String, String, String) {
    match answer {
        Ok(data) => {
            let name = data["registeredName"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let ok = data["status"] == VERIFIED || data["verified"] == true;
            let same = name.is_empty() || same_name(&name, holder);
            match (ok, same) {
                (true, true) => (VERIFIED.into(), name, String::new()),
                (true, false) => {
                    let note = format!("The bank has this account in the name of {name}.");
                    (MISMATCH.into(), name, note)
                }
                (false, _) => {
                    let why = data["reason"]
                        .as_str()
                        .unwrap_or("The bank did not confirm the account.");
                    (UNCHECKED.into(), name, why.to_owned())
                }
            }
        }
        Err(why) => (UNCHECKED.into(), String::new(), why),
    }
}

/// Names match without minding case, spaces or dots.
fn same_name(a: &str, b: &str) -> bool {
    let plain = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    };
    plain(a) == plain(b)
}

/// Keeps the account (without its number) and has it checked; answers what the shop now keeps.
pub async fn save(
    records: &Records,
    org: &str,
    vendor: &str,
    input: &NewBank,
    by: &str,
) -> ApiResult<Value> {
    let (holder, bank, code, number) = input.cleaned()?;
    let last4 = number[number.len() - 4..].to_owned();
    let args = json!({ "holder": holder, "code": code, "number": number, "last4": last4 });
    let answer = LINE
        .ask(records, org, KIND, "", args, by)
        .await
        .map_err(|r| r.0);
    let (status, name, note) = outcome(answer, &holder);
    let set = doc! {
        "orgId": org, "vendor": vendor, "holder": &holder, "bank": &bank, "code": &code, "last4": &last4,
        "status": status, "registeredName": name, "note": note, "by": by, "checkedAt": DateTime::now(),
    };
    rows(records)
        .update_one(
            doc! { "orgId": org, "vendor": vendor },
            doc! { "$set": set },
        )
        .upsert(true)
        .await?;
    show(records, org, vendor).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_answers() {
        assert!(same_name("ASHA RAO", "Asha  Rao."));
        let ok = |v: Value| outcome(Ok(v), "Asha Rao").0;
        assert_eq!(ok(json!({ "status": "verified" })), VERIFIED);
        assert_eq!(
            ok(json!({ "verified": true, "registeredName": "B KUMAR" })),
            MISMATCH
        );
        let (s, _, why) = outcome(Ok(json!({ "status": "failed" })), "x");
        assert_eq!(
            (s.as_str(), why.as_str()),
            (UNCHECKED, "The bank did not confirm the account.")
        );
        assert_eq!(outcome(Err("No".into()), "x").2, "No");
    }
}
