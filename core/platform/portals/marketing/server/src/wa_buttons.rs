//! The link buttons of WhatsApp templates. A button whose address ends in a place for a value is filled for each
//! person: with their own tracked address when the template leads to this portal, else with the words a campaign gives.
//! A button that always opens the same short link is counted by that link.

use crate::campaigns::{self, Person};
use crate::common::CLICKS;
use crate::util::{parse_instant, text};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde::Serialize;
use serde_json::{Map, Value, json};

const PLACE: &str = "{{1}}";

/// A button that opens an address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Button {
    /// Its place among all the buttons of the template, from 0.
    pub index: usize,
    pub text: String,
    /// The address without the place for the value.
    pub url: String,
    /// Whether it needs a value for each person.
    pub personal: bool,
    /// Whether that value is a tracked address of this portal, so a campaign gives the page it opens.
    pub ours: bool,
}

/// Where the tracked addresses of campaigns start.
pub fn base(origin: &str, org: &str) -> String {
    format!("{}/api/p/{org}/c/", origin.trim_end_matches('/'))
}

/// The link buttons of a template, as its provider wrote them: the words and keys differ, the meaning does not.
pub fn read(template: &Map<String, Value>, base: &str) -> Vec<Button> {
    let raw = text(template, "buttons").unwrap_or_default();
    let all: Vec<Value> = serde_json::from_str(&raw).unwrap_or_default();
    let first = |b: &Value, keys: &[&str]| {
        keys.iter()
            .find_map(|k| b[*k].as_str())
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    all.iter()
        .enumerate()
        .filter_map(|(index, b)| {
            let address = first(b, &["url", "value"]);
            if !address.starts_with("http") {
                return None;
            }
            let url = address.strip_suffix(PLACE);
            Some(Button {
                index,
                text: first(b, &["text", "title"]),
                personal: url.is_some(),
                ours: url == Some(base),
                url: url.unwrap_or(&address).to_owned(),
            })
        })
        .collect()
}

fn lines(values: &Map<String, Value>) -> Vec<String> {
    let given = text(values, "buttonLinks").unwrap_or_default();
    given.lines().map(|l| l.trim().to_owned()).collect()
}

/// Why the buttons of a campaign cannot be sent yet: a value is missing, or is no page.
pub fn problem(values: &Map<String, Value>, buttons: &[Button]) -> Option<String> {
    let given = lines(values);
    for (n, b) in buttons.iter().filter(|b| b.personal).enumerate() {
        let value = given.get(n).map_or("", String::as_str);
        if value.is_empty() {
            return Some(format!("Say what the button “{}” opens", b.text));
        }
        if b.ours && !(value.starts_with("https://") && crate::website::web_link(value)) {
            return Some(format!(
                "The button “{}” needs the address of a page, starting with https://",
                b.text
            ));
        }
    }
    None
}

/// The values of the personal buttons for one person, as JSON `[{ index, value }]`; None without such a button.
/// `track` gives the end of the tracked address of a link.
pub fn values(
    campaign: &Map<String, Value>,
    buttons: &[Button],
    who: &Person,
    track: impl Fn(usize) -> String,
) -> Option<String> {
    let links = campaigns::message_links(campaign);
    let filled: Vec<Value> = buttons
        .iter()
        .filter(|b| b.personal)
        .zip(lines(campaign))
        .map(|(b, line)| {
            let n = links.iter().position(|l| *l == line).filter(|_| b.ours);
            let value = n.map_or_else(|| campaigns::fill(&line, who, false), &track);
            json!({ "index": b.index, "value": value })
        })
        .collect();
    (!filled.is_empty()).then(|| json!(filled).to_string())
}

/// The buttons that open the same address for everybody, with the clicks of the short link behind them since the
/// campaign was launched (none: the address is not one of ours, so nobody counts it).
pub async fn fixed(
    records: &Records,
    org: &str,
    campaign: &RecordView,
    buttons: &[Button],
) -> ApiResult<Vec<Value>> {
    let since = text(&campaign.values, "launchedAt").and_then(|t| parse_instant(&t));
    let mut out = Vec::new();
    for b in buttons.iter().filter(|b| !b.personal) {
        let code = b.url.split_once(&format!("/api/r/{org}/")).map(|(_, c)| c);
        let link = match code {
            Some(code) => crate::api_public::link_by_code(records, org, code).await?,
            None => None,
        };
        let clicks = match (link, since) {
            (None, _) => None,
            (Some(_), None) => Some(0),
            (Some(l), Some(since)) => {
                let clicks = records.db.collection::<Document>(CLICKS);
                let of = doc! { "orgId": org, "link": l.id, "at": { "$gte": since } };
                Some(clicks.count_documents(of).await?)
            }
        };
        out.push(json!({ "text": b.text, "url": b.url, "clicks": clicks }));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://m.example/api/p/acme/c/";

    #[test]
    fn reads_the_buttons_of_every_provider() {
        let raw = json!([
            { "type": "QUICK_REPLY", "text": "Yes" },
            { "type": "URL", "text": "Shop", "url": format!("{BASE}{PLACE}") },
            { "text": "Order", "kind": "url", "value": "https://shop.example/o/{{1}}" },
            { "type": "URL", "title": "Site", "url": "https://shop.example/" },
        ]);
        let t = json!({ "buttons": raw.to_string() });
        let b = read(t.as_object().unwrap(), BASE);
        let short: Vec<_> = b
            .iter()
            .map(|b| (b.index, b.text.as_str(), b.personal, b.ours))
            .collect();
        assert_eq!(
            short,
            [
                (1, "Shop", true, true),
                (2, "Order", true, false),
                (3, "Site", false, false)
            ]
        );
        assert!(read(&Map::new(), BASE).is_empty());

        let given = |s: &str| {
            let v = json!({ "channel": "whatsapp", "buttonLinks": s });
            v.as_object().unwrap().clone()
        };
        for (links, says) in [
            ("", Some("“Shop” opens")),
            ("my page\nx", Some("page, starting")),
            ("https://shop.example/sale", Some("“Order” opens")),
            ("https://shop.example/sale\n{{first_name}}", None),
        ] {
            let why = problem(&given(links), &b);
            assert_eq!(why.is_none(), says.is_none(), "{links}: {why:?}");
            assert!(says.is_none_or(|s| why.unwrap().contains(s)), "{links}");
        }
        let who = campaigns::person(
            &Map::new(),
            "Acme",
            &crate::own_fields::OwnFields::default(),
        );
        let c = given("https://shop.example/sale\n{{organization}}");
        let v: Value =
            serde_json::from_str(&values(&c, &b, &who, |n| format!("r1/{n}/sig")).unwrap())
                .unwrap();
        assert_eq!(
            v,
            json!([{ "index": 1, "value": "r1/0/sig" }, { "index": 2, "value": "Acme" }])
        );
        assert_eq!(values(&c, &b[2..], &who, |_| String::new()), None);
    }
}
