//! Checks of Indian identity numbers, through Surepass, Cashfree Secure ID or Sandbox. Every one costs money and needs
//! the consent of the person or business, and none of the numbers is written into a log or repeated in an answer.
//!
//! - `kyc-pan`: the number, or JSON `{ number, name?, dateOfBirth? }`; `kyc-gstin`: the number. The answer is
//!   `{ valid, name, tradeName, state, reason }`, with `nameMatches` and `birthDateMatches` for what was given.
//! - `kyc-aadhaar-otp`: the number; `{ reference }`, and the person gets a code on the phone their Aadhaar knows.
//! - `kyc-aadhaar`: JSON `{ reference, code, name?, dateOfBirth? }`; `{ valid, name, birthDate, gender, address, reason }`
//!   and the same two comparisons. The photo and the papers a provider sends along are dropped here.
//!
//! Dates are `YYYY-MM-DD`.

use crate::http::{Ctx, Req, truncate};
use crate::lookups::{Fault, read};
use crate::oauth::value_str;
use crate::services::no;
use crate::store::Conn;
use serde_json::{Value, json};

pub const AADHAAR_OTP: &str = "kyc-aadhaar-otp";
pub const AADHAAR: &str = "kyc-aadhaar";
/// What a provider is told the check is for.
const REASON: &str = "Identity check with the consent of the person";

/// What somebody says about themselves, to be compared with what the register knows.
#[derive(Debug, Default)]
struct Asked {
    number: String,
    name: String,
    born: String,
}

fn text(v: &Value, k: &str) -> String {
    value_str(&v[k]).trim().to_owned()
}

/// `2001-12-31`, as three parts.
fn date(s: &str) -> Option<[&str; 3]> {
    let parts: Vec<&str> = s.split('-').collect();
    let [y, m, d] = parts[..] else { return None };
    let sized = (y.len(), m.len(), d.len()) == (4, 2, 2);
    let digits = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    let between = |p: &str, most: u8| (1..=most).contains(&p.parse().unwrap_or(0));
    (sized && digits(y) && between(m, 12) && between(d, 31)).then_some([y, m, d])
}

/// A date of a register in our order: it writes `31-12-2001` or `31/12/2001` as often as `2001-12-31`.
fn iso(s: &str) -> String {
    let s = s.trim().replace('/', "-");
    if date(&s).is_some() {
        return s;
    }
    let mut parts: Vec<&str> = s.split('-').collect();
    parts.reverse();
    let turned = parts.join("-");
    if date(&turned).is_some() {
        turned
    } else {
        String::new()
    }
}

impl Asked {
    fn of(query: &str) -> Result<Self, Fault> {
        let v: Value = serde_json::from_str(query).unwrap_or_default();
        if !v.is_object() {
            return Ok(Self {
                number: query.to_owned(),
                ..Self::default()
            });
        }
        let asked = Self {
            number: text(&v, "number"),
            name: text(&v, "name"),
            born: text(&v, "dateOfBirth"),
        };
        if !asked.born.is_empty() && date(&asked.born).is_none() {
            return Err(no("Write the date of birth like 1990-12-31."));
        }
        Ok(asked)
    }

    /// Adds whether what was given is what the register has. The provider's own word goes first: it compares with
    /// the whole entry, and shows us a part of it.
    fn compare(&self, answer: &mut Value, name: Option<bool>, born: Option<bool>) {
        if !self.name.is_empty() {
            let known = answer["name"].as_str().map(|n| same_name(n, &self.name));
            answer["nameMatches"] = json!(name.or(known));
        }
        if !self.born.is_empty() {
            let known = answer["birthDate"].as_str().map(|d| d == self.born);
            answer["birthDateMatches"] = json!(born.or(known));
        }
    }
}

/// The same name, whatever the case, the dots and the order of its words. One may leave out words of the other (a
/// middle name) as long as two are the same, or the only one there is.
fn same_name(a: &str, b: &str) -> bool {
    let words = |s: &str| -> Vec<String> {
        let mut all: Vec<String> = s
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect();
        all.sort();
        all.dedup();
        all
    };
    let (a, b) = (words(a), words(b));
    let (few, many) = if a.len() < b.len() { (a, b) } else { (b, a) };
    let all = !few.is_empty() && few.iter().all(|w| many.contains(w));
    all && (few.len() > 1 || many.len() == 1)
}

/// Is it written like a number of its kind? Nothing is paid for a typing mistake.
fn written(kind: &str, number: &str) -> bool {
    let b = number.as_bytes();
    let pan = |b: &[u8]| {
        b.len() == 10
            && b[..5].iter().all(u8::is_ascii_uppercase)
            && b[5..9].iter().all(u8::is_ascii_digit)
            && b[9].is_ascii_uppercase()
    };
    match kind {
        "kyc-pan" => pan(b),
        "kyc-gstin" => {
            b.len() == 15
                && b[..2].iter().all(u8::is_ascii_digit)
                && pan(&b[2..12])
                && b[12..]
                    .iter()
                    .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        }
        _ => b.len() == 12 && b.iter().all(u8::is_ascii_digit) && b[0] > b'1' && verhoeff(b),
    }
}

/// The check digit of an Aadhaar number (Verhoeff): the sum over the dihedral group of ten.
fn verhoeff(digits: &[u8]) -> bool {
    let times = |a: usize, b: usize| match (a < 5, b < 5) {
        (true, true) => (a + b) % 5,
        (true, false) => (a + b - 5) % 5 + 5,
        (false, true) => (a + 5 - b) % 5 + 5,
        (false, false) => (a + 5 - b) % 5,
    };
    const TURN: [usize; 10] = [1, 5, 7, 6, 2, 8, 3, 0, 9, 4];
    let mut sum = 0;
    for (place, d) in digits.iter().rev().enumerate() {
        let mut d = usize::from(d - b'0');
        for _ in 0..place % 8 {
            d = TURN[d];
        }
        sum = times(sum, d);
    }
    sum == 0
}

fn host(conn: &Conn) -> &'static str {
    match (conn.provider.id.as_str(), conn.cfg("mode") == "test") {
        ("surepass", false) => "https://kyc-api.surepass.io/api/v1",
        ("surepass", true) => "https://sandbox.surepass.io/api/v1",
        ("cashfree", false) => "https://api.cashfree.com/verification",
        ("cashfree", true) => "https://sandbox.cashfree.com/verification",
        (_, false) => "https://api.sandbox.co.in",
        (_, true) => "https://test-api.sandbox.co.in",
    }
}

/// Sandbox works with a token that its two keys are traded for.
async fn token(ctx: &Ctx, conn: &Conn) -> Result<String, Fault> {
    let req = ctx
        .http
        .post(ctx.url(&format!("{}/authenticate", host(conn))))
        .header("x-api-key", conn.secret("api_key"))
        .header("x-api-secret", conn.secret("api_secret"))
        .header("x-api-version", "1.0");
    let v = read(&conn.provider.name, req).await?;
    let found = ["/data/access_token", "/access_token"]
        .iter()
        .filter_map(|p| v.pointer(p))
        .map(value_str)
        .find(|t| !t.is_empty());
    found.ok_or_else(|| Fault {
        http: Some(401),
        message: "Sandbox does not know these keys.".into(),
    })
}

async fn post(ctx: &Ctx, conn: &Conn, path: &str, body: &Value) -> Result<Value, Fault> {
    let req: Req = ctx.http.post(ctx.url(&format!("{}/{path}", host(conn))));
    let req = match conn.provider.id.as_str() {
        "surepass" => req.bearer_auth(conn.secret("api_token")),
        "cashfree" => req
            .header("x-client-id", conn.cfg("client_id"))
            .header("x-client-secret", conn.secret("client_secret")),
        _ => req
            .header("authorization", token(ctx, conn).await?)
            .header("x-api-key", conn.secret("api_key"))
            .header("x-api-version", "1.0"),
    };
    read(&conn.provider.name, req.json(body)).await
}

/// Where a tax number is asked for, and how.
fn question(conn: &Conn, kind: &str, a: &Asked) -> Result<(&'static str, Value), Fault> {
    let number = a.number.as_str();
    let (named, born) = (!a.name.is_empty(), !a.born.is_empty());
    Ok(match (conn.provider.id.as_str(), kind == "kyc-pan") {
        // Only the larger answer has the date of birth.
        ("surepass", true) if born => ("pan/pan-comprehensive", json!({ "id_number": number })),
        ("surepass", true) => ("pan/pan", json!({ "id_number": number })),
        ("surepass", false) => ("corporate/gstin", json!({ "id_number": number })),
        ("cashfree", true) if named && born => {
            let id = uuid::Uuid::new_v4().simple().to_string();
            (
                "pan-lite",
                json!({ "verification_id": id, "pan": number, "name": a.name, "dob": a.born }),
            )
        }
        ("cashfree", true) if named => ("pan", json!({ "pan": number, "name": a.name })),
        ("cashfree", true) => ("pan", json!({ "pan": number })),
        ("cashfree", false) => ("gstin", json!({ "GSTIN": number })),
        (_, true) => {
            let Some([y, m, d]) = date(&a.born).filter(|_| named) else {
                return Err(no(
                    "Sandbox checks a PAN together with the name and the date of birth.",
                ));
            };
            let asked = json!({ "@entity": "in.co.sandbox.kyc.pan_verification.request", "pan": number,
                "name_as_per_pan": a.name, "date_of_birth": format!("{d}/{m}/{y}"), "consent": "Y", "reason": REASON });
            ("kyc/pan/verify", asked)
        }
        (_, false) => (
            "gst/compliance/public/gstin/search",
            json!({ "gstin": number }),
        ),
    })
}

/// A provider's yes or no in one of its many words.
fn yes(v: &Value) -> Option<bool> {
    match value_str(v).to_lowercase().as_str() {
        "true" | "y" | "yes" | "direct_match" | "good_partial_match" => Some(true),
        "false" | "n" | "no" | "moderate_partial_match" | "poor_partial_match" | "no_match" => {
            Some(false)
        }
        _ => None,
    }
}

/// The provider's reason without the number it is about.
fn quiet(reason: &str, number: &str) -> String {
    let said = if number.is_empty() {
        reason.to_owned()
    } else {
        reason.replace(number, "the number")
    };
    truncate(&said, 200)
}

pub async fn tax_number(ctx: &Ctx, conn: &Conn, kind: &str, query: &str) -> Result<Value, Fault> {
    let mut a = Asked::of(query)?;
    a.number = a.number.replace([' ', '-'], "").to_ascii_uppercase();
    if !written(kind, &a.number) {
        return Err(no(if kind == "kyc-pan" {
            "A PAN has five letters, four digits and a letter."
        } else {
            "A GSTIN has 15 letters and digits."
        }));
    }
    let (path, body) = question(conn, kind, &a)?;
    let v = match post(ctx, conn, path, &body).await {
        Ok(v) => v,
        // "No such number" is an answer.
        Err(f) if matches!(f.http, Some(404 | 422)) => {
            return Ok(
                json!({ "valid": false, "name": null, "tradeName": null, "state": null, "reason": quiet(&f.message, &a.number) }),
            );
        }
        Err(mut f) => {
            f.message = quiet(&f.message, &a.number);
            return Err(f);
        }
    };
    let (valid, d) = match (conn.provider.id.as_str(), kind == "kyc-pan") {
        ("surepass", _) => (v["success"] == true, &v["data"]),
        ("cashfree", _) if path == "pan-lite" => (v["pan_status"] == "E", &v),
        ("cashfree", _) => (v["valid"] == true, &v),
        (_, true) => (
            value_str(&v["data"]["status"]).eq_ignore_ascii_case("valid"),
            &v["data"],
        ),
        // The register's own answer lies one level deeper.
        (_, false) => (v["data"]["data"]["gstin"].is_string(), &v["data"]["data"]),
    };
    let first = |keys: &[&str]| {
        let all = keys.iter().map(|k| value_str(&d[*k]));
        all.into_iter().find(|w| valid && !w.is_empty())
    };
    let name = first(&[
        "full_name",
        "registered_name",
        "legal_name",
        "legal_name_of_business",
        "lgnm",
    ]);
    let trade = first(&[
        "business_name",
        "trade_name",
        "trade_name_of_business",
        "tradeNam",
    ]);
    let state = first(&["gstin_status", "gst_in_status", "pan_status", "sts"]);
    let reason = (!valid).then(|| {
        let said = [&v["message"], &d["message"], &d["remarks"]]
            .map(value_str)
            .into_iter()
            .find(|m| !m.is_empty());
        quiet(&said.unwrap_or_default(), &a.number)
    });
    let mut out = json!({ "valid": valid, "name": name, "tradeName": trade, "state": state, "reason": reason });
    if valid && kind == "kyc-pan" {
        let said = |keys: &[&str]| keys.iter().find_map(|k| yes(&d[*k]));
        let named = said(&["name_as_per_pan_match", "name_match", "name_match_result"]);
        let known = Some(iso(&value_str(&d["dob"]))).filter(|d| !d.is_empty());
        let born = said(&["date_of_birth_match", "dob_match"]).or(known.map(|d| d == a.born));
        a.compare(&mut out, named, born);
    }
    Ok(out)
}

/// Sends the person a code: the first half of an Aadhaar check.
pub async fn send_code(ctx: &Ctx, conn: &Conn, query: &str) -> Result<Value, Fault> {
    let number = Asked::of(query)?.number.replace([' ', '-'], "");
    if !written(AADHAAR_OTP, &number) {
        return Err(no("An Aadhaar number has 12 digits: check them."));
    }
    let (path, body) = match conn.provider.id.as_str() {
        "surepass" => ("aadhaar-v2/generate-otp", json!({ "id_number": number })),
        "cashfree" => ("offline-aadhaar/otp", json!({ "aadhaar_number": number })),
        _ => (
            "kyc/aadhaar/okyc/otp",
            json!({ "@entity": "in.co.sandbox.kyc.aadhaar.okyc.otp.request", "aadhaar_number": number, "consent": "y", "reason": REASON }),
        ),
    };
    let v = post(ctx, conn, path, &body).await.map_err(|mut f| {
        f.message = quiet(&f.message, &number);
        f
    })?;
    let (reference, said) = match conn.provider.id.as_str() {
        "surepass" => (&v["data"]["client_id"], &v["message"]),
        "cashfree" => (&v["ref_id"], &v["message"]),
        _ => (&v["data"]["reference_id"], &v["data"]["message"]),
    };
    let (reference, said) = (value_str(reference), value_str(said));
    // Sandbox gives a reference to a number that does not exist too, and says so beside it.
    let refused = said.to_lowercase().contains("invalid") || v["data"]["otp_sent"] == false;
    if reference.is_empty() || refused {
        let why = quiet(&said, &number);
        return Err(no(format!("{}: {why}", conn.provider.name)));
    }
    Ok(json!({ "reference": reference }))
}

/// An address as one line, whether it came as one or in parts.
fn address(v: &Value) -> Option<String> {
    let line = match v {
        Value::Object(parts) => {
            let order = [
                "house", "street", "landmark", "loc", "locality", "po", "vtc", "subdist", "dist",
                "district", "state", "country", "pincode", "zip",
            ];
            let mut all: Vec<String> = order
                .iter()
                .filter_map(|k| parts.get(*k))
                .map(value_str)
                .filter(|p| !p.trim().is_empty())
                .collect();
            all.dedup();
            all.join(", ")
        }
        v => value_str(v),
    };
    (!line.trim().is_empty()).then(|| line.trim().to_owned())
}

/// The code the person typed: the second half.
pub async fn check_code(ctx: &Ctx, conn: &Conn, query: &str) -> Result<Value, Fault> {
    let a = Asked::of(query)?;
    let v: Value = serde_json::from_str(query).unwrap_or_default();
    let (reference, code) = (text(&v, "reference"), text(&v, "code"));
    let digits = code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit());
    if reference.is_empty() || !digits {
        return Err(no("Give the reference and the six digits of the code."));
    }
    let (path, body) = match conn.provider.id.as_str() {
        "surepass" => (
            "aadhaar-v2/submit-otp",
            json!({ "client_id": reference, "otp": code }),
        ),
        "cashfree" => (
            "offline-aadhaar/verify",
            json!({ "ref_id": reference, "otp": code }),
        ),
        _ => (
            "kyc/aadhaar/okyc/otp/verify",
            json!({ "@entity": "in.co.sandbox.kyc.aadhaar.okyc.request", "reference_id": reference, "otp": code }),
        ),
    };
    let wrong = |why: &str| json!({ "valid": false, "name": null, "birthDate": null, "gender": null, "address": null, "reason": truncate(why, 200) });
    let v = match post(ctx, conn, path, &body).await {
        Ok(v) => v,
        Err(f) if matches!(f.http, Some(400 | 422)) => return Ok(wrong(&f.message)),
        Err(f) => return Err(f),
    };
    let d = if v["data"].is_object() {
        &v["data"]
    } else {
        &v
    };
    let valid = v["success"] == true || value_str(&d["status"]).eq_ignore_ascii_case("valid");
    if !valid {
        let said = [&d["message"], &v["message"]].map(value_str);
        let said = said.into_iter().find(|m| !m.is_empty());
        return Ok(wrong(&said.unwrap_or_default()));
    }
    let first = |keys: &[&str]| {
        keys.iter()
            .map(|k| value_str(&d[*k]))
            .find(|w| !w.is_empty())
    };
    let born = first(&["dob", "date_of_birth"]).map(|d| iso(&d));
    let gender = first(&["gender"]).map(|g| match g.to_lowercase().as_str() {
        "m" | "male" => "male",
        "f" | "female" => "female",
        _ => "other",
    });
    let place = ["full_address", "address", "split_address"]
        .iter()
        .find_map(|k| address(&d[*k]));
    let mut out = json!({ "valid": true, "name": first(&["full_name", "name"]), "birthDate": born.filter(|d| !d.is_empty()),
        "gender": gender, "address": place, "reason": null });
    a.compare(&mut out, None, None);
    Ok(out)
}

/// Proof that the keys work, without paying.
pub async fn test(ctx: &Ctx, conn: &Conn) -> Result<String, String> {
    if conn.provider.id == "sandbox" {
        token(ctx, conn).await.map_err(|f| f.message)?;
        return Ok("The keys work.".into());
    }
    // A number that cannot exist is refused for what it is only after the keys are accepted.
    let odd = Asked {
        number: "TEST".into(),
        ..Asked::default()
    };
    let (path, body) = question(conn, "kyc-pan", &odd).map_err(|f| f.message)?;
    match post(ctx, conn, path, &body).await {
        Err(f) if !matches!(f.http, Some(400 | 404 | 422)) => Err(if f.http == Some(403) {
            format!("{} Is this server's address allowed there?", f.message)
        } else {
            f.message
        }),
        _ => Ok("The keys work.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_dates_and_names() {
        // 2363 is Verhoeff's own example; the 12 digits are a made-up number with a right check digit.
        assert!(verhoeff(b"2363") && !verhoeff(b"2364"));
        for bad in ["1234", "012345678901", "abcdefghijkl"] {
            assert!(!written(AADHAAR, bad), "{bad}");
        }
        assert_eq!(iso("31-12-1990"), "1990-12-31");
        assert_eq!(iso("31/12/1990"), "1990-12-31");
        assert_eq!(iso("1990-12-31"), "1990-12-31");
        for bad in ["", "1990", "31-13-1990", "12-1990"] {
            assert_eq!(iso(bad), "", "{bad}");
        }
        for (a, b, same) in [
            ("ASHA RAO", "Rao, Asha", true),
            ("Asha Devi Rao", "asha rao", true),
            ("Asha Rao", "Asha", false),
            ("Asha", "asha", true),
            ("Asha Rao", "Asha Roy", false),
            ("Asha", "", false),
        ] {
            assert_eq!(same_name(a, b), same, "{a} / {b}");
        }
    }
}
