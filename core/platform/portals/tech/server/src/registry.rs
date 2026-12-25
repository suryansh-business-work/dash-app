//! What a registry says about a domain beside the day it ends (RDAP, RFC 9083): whether it is locked against a move to
//! another registrar, who it is registered to as far as that is public, and where it stands after its last day.

use serde_json::{Value, json};

/// The people of a registration, by the word RDAP uses for each.
const ROLES: [(&str, &str); 4] = [
    ("registrant", "Registrant"),
    ("administrative", "Admin"),
    ("technical", "Technical"),
    ("billing", "Billing"),
];
const LINES: usize = 20;

fn short(text: &str) -> String {
    text.trim().chars().take(120).collect()
}

/// The words of one property of a contact card (jCard: `[name, {…}, type, value, …]`), all its parts in one line.
fn on_card(card: &Value, property: &str) -> Option<String> {
    let lines = card["vcardArray"][1].as_array()?;
    let line = lines.iter().find(|l| l[0] == property)?.as_array()?;
    let mut words = Vec::new();
    for v in line.iter().skip(3) {
        match v {
            Value::String(s) => words.push(s.as_str()),
            Value::Array(parts) => words.extend(parts.iter().filter_map(Value::as_str)),
            _ => {}
        }
    }
    words.retain(|w| !w.trim().is_empty());
    let all = words.join(", ");
    (!all.is_empty()).then(|| short(all.strip_prefix("tel:").unwrap_or(&all)))
}

/// Registries write this where a person's data is kept from the public.
fn hidden(text: &str) -> bool {
    let text = text.to_lowercase();
    [
        "redacted",
        "privacy",
        "whoisguard",
        "withheld",
        "not disclosed",
        "proxy",
    ]
    .iter()
    .any(|w| text.contains(w))
}

/// Everybody named in an answer. A contact may hold others.
fn everybody<'a>(at: &'a Value, all: &mut Vec<&'a Value>) {
    for one in at["entities"].as_array().into_iter().flatten().take(LINES) {
        all.push(one);
        if all.len() < 100 {
            everybody(one, all);
        }
    }
}

fn contacts(answer: &Value) -> Vec<Value> {
    let mut all = Vec::new();
    // Not the people of the registrar itself.
    let own = answer["entities"].as_array().into_iter().flatten();
    for one in own.filter(|e| !has_role(e, "registrar")).take(LINES) {
        all.push(one);
        everybody(one, &mut all);
    }
    let shown = |(role, label): (&str, &str)| {
        let card = all.iter().find(|e| has_role(e, role))?;
        let parts = ["fn", "org", "email", "tel", "adr"].map(|p| on_card(card, p));
        let covered = parts.iter().flatten().any(|t| hidden(t));
        if parts.iter().all(Option::is_none) {
            return None;
        }
        let [name, company, email, phone, address] =
            parts.map(|p| p.filter(|t| !t.to_lowercase().contains("redacted")));
        Some(
            json!({ "role": label, "name": name, "company": company, "email": email, "phone": phone, "address": address, "hidden": covered }),
        )
    };
    ROLES.into_iter().filter_map(shown).collect()
}

fn has_role(e: &Value, role: &str) -> bool {
    e["roles"]
        .as_array()
        .is_some_and(|r| r.iter().any(|x| x == role))
}

/// The day something happened to the registration.
pub fn day(answer: &Value, action: &str) -> Option<String> {
    let events = answer["events"].as_array()?;
    let on = events.iter().find(|e| e["eventAction"] == action)?;
    let day = on["eventDate"].as_str()?.get(..10)?;
    portal_engine::values::is_date(day).then(|| day.to_owned())
}

/// Who sold the registration.
pub fn registrar(answer: &Value) -> Option<String> {
    let all = answer["entities"].as_array()?;
    on_card(all.iter().find(|e| has_role(e, "registrar"))?, "fn")
}

/// Where the registrar itself tells more: registries of the big endings keep no contacts of their own.
pub fn registrar_answer(answer: &Value) -> Option<&str> {
    let links = answer["links"].as_array()?;
    let further = links
        .iter()
        .find(|l| l["rel"] == "related" && l["type"].as_str().is_none_or(|t| t.contains("rdap")))?;
    further["href"].as_str()
}

/// The answer of the registry, and the registrar's own where there was one, as the page shows it.
pub fn details(registry: &Value, registrar: Option<&Value>) -> Value {
    let words = |key: &str| -> Vec<String> {
        let all = registry[key].as_array().into_iter().flatten();
        all.filter_map(Value::as_str)
            .take(LINES)
            .map(short)
            .collect()
    };
    let states = words("status");
    let is = |word: &str| states.iter().any(|s| s.eq_ignore_ascii_case(word));
    let locked = is("client transfer prohibited");
    let mut people = contacts(registry);
    if people.is_empty() {
        people = registrar.map(contacts).unwrap_or_default();
    }
    let covered = |a: &Value| a["redacted"].as_array().is_some_and(|r| !r.is_empty());
    let private = covered(registry)
        || registrar.is_some_and(covered)
        || people.iter().any(|p| p["hidden"] == true);
    // Nobody can say "not private" about an answer that names nobody.
    let private = (private || !people.is_empty()).then_some(private);
    let after = if is("pending delete") {
        Some(
            "It is being deleted: it cannot be renewed any more, and is free for anybody in a few days.",
        )
    } else if is("redemption period") {
        Some(
            "It has run out: only the registrar can bring it back now, for an extra fee, within about 30 days.",
        )
    } else if is("auto renew period") {
        Some(
            "It has just been renewed, or runs on the registrar's grace days: pay the registrar if it was not.",
        )
    } else {
        None
    };
    let servers: Vec<String> = registry["nameservers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n["ldhName"].as_str())
        .take(LINES)
        .map(|n| short(n).to_lowercase())
        .collect();
    json!({
        "states": states, "locked": locked, "transferProtected": locked || is("server transfer prohibited"),
        "deleteProtected": is("client delete prohibited") || is("server delete prohibited"),
        "private": private, "after": after, "contacts": people, "nameservers": servers,
        "registeredOn": day(registry, "registration"), "changedOn": day(registry, "last changed"),
        "signed": registry["secureDNS"]["delegationSigned"].as_bool(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(role: &str, lines: Value) -> Value {
        json!({ "roles": [role], "vcardArray": ["vcard", lines] })
    }

    #[test]
    fn a_registry_answer_is_read() {
        let answer = json!({
            "status": ["client transfer prohibited", "client delete prohibited", "auto renew period"],
            "events": [{ "eventAction": "registration", "eventDate": "2020-01-01T00:00:00Z" }, { "eventAction": "expiration", "eventDate": "2027-03-04T05:06:07Z" }, { "eventAction": "last changed", "eventDate": "soon" }],
            "nameservers": [{ "ldhName": "NS1.EXAMPLE.NET" }], "secureDNS": { "delegationSigned": true },
            "entities": [
                { "roles": ["abuse"] },
                { "roles": ["registrar"], "vcardArray": ["vcard", [["version", {}, "text", "4.0"], ["fn", {}, "text", "Example Names"]]], "entities": [card("technical", json!([["fn", {}, "text", "Not ours"]]))] },
                card("registrant", json!([["fn", {}, "text", "REDACTED FOR PRIVACY"], ["org", {}, "text", "Acme"], ["tel", {}, "uri", "tel:+91.1"], ["adr", {}, "text", ["", "", "", "Pune", "MH", "", "IN"]]])),
                card("billing", json!([["fn", {}, "text", ""]])),
            ],
        });
        assert_eq!(day(&answer, "expiration").unwrap(), "2027-03-04");
        assert_eq!(day(&answer, "last changed"), None);
        assert_eq!(registrar(&answer).unwrap(), "Example Names");
        assert_eq!(registrar_answer(&answer), None);
        let d = details(&answer, None);
        assert_eq!(
            (
                &d["locked"],
                &d["transferProtected"],
                &d["deleteProtected"],
                &d["private"],
                &d["signed"]
            ),
            (
                &json!(true),
                &json!(true),
                &json!(true),
                &json!(true),
                &json!(true)
            )
        );
        assert_eq!(d["registeredOn"], "2020-01-01");
        assert_eq!(d["nameservers"], json!(["ns1.example.net"]));
        assert!(d["after"].as_str().unwrap().contains("grace"));
        let who = &d["contacts"];
        assert_eq!(who.as_array().unwrap().len(), 1, "{who}");
        assert_eq!(
            (
                &who[0]["name"],
                &who[0]["company"],
                &who[0]["phone"],
                &who[0]["address"]
            ),
            (
                &Value::Null,
                &json!("Acme"),
                &json!("+91.1"),
                &json!("Pune, MH, IN")
            )
        );
    }

    #[test]
    fn a_registry_without_contacts_leaves_them_to_the_registrar() {
        let thin = json!({
            "status": ["redemption period", "server transfer prohibited"],
            "links": [{ "rel": "self", "href": "https://a.example/" }, { "rel": "related", "type": "application/rdap+json", "href": "https://b.example/d" }],
        });
        assert_eq!(registrar_answer(&thin), Some("https://b.example/d"));
        let open = details(&thin, None);
        assert_eq!(
            (
                &open["private"],
                &open["locked"],
                &open["transferProtected"]
            ),
            (&Value::Null, &json!(false), &json!(true))
        );
        assert!(open["after"].as_str().unwrap().contains("extra fee"));
        let theirs = json!({ "entities": [{ "roles": ["other"], "entities": [card("administrative", json!([["fn", {}, "text", "Ana"]]))] }] });
        let d = details(&thin, Some(&theirs));
        assert_eq!(
            (
                &d["contacts"][0]["role"],
                &d["contacts"][0]["name"],
                &d["private"]
            ),
            (&json!("Admin"), &json!("Ana"), &json!(false))
        );
        let covered = json!({ "redacted": [{ "name": {} }] });
        assert_eq!(
            details(&json!({ "status": ["pending delete"] }), Some(&covered))["private"],
            true
        );
    }
}
