//! What became of messages that went through AiSensy. It answers for no single message, only who of a campaign got it,
//! read it, answered it or did not get it within a time. A message is found there by its campaign, its number and the
//! moment it went out; what is found is written like a report.

use crate::http::{Ctx, Req, json_or_error};
use crate::oauth::value_str;
use crate::receipts::{Report, State, millis};
use crate::store::Conn;
use mongodb::bson::{DateTime, Document};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Their answers, the weakest news first.
const OUTCOMES: [(&str, State); 4] = [
    ("DELIVERED", State::Delivered),
    ("READ", State::Read),
    ("REPLIED", State::Read),
    ("FAILED", State::Failed),
];
const PAGE: usize = 1000;
const PAGES: usize = 10;
/// Campaigns asked about at once; each is four questions.
const CAMPAIGNS: usize = 10;
/// Their clock and ours, and how long a message may take to leave.
const NEAR_MS: i64 = 30 * 60_000;
const DAY_MS: i64 = 86_400_000;

/// A call to the project of a connection; `path` starts behind its address.
pub fn project(ctx: &Ctx, c: &Conn, method: reqwest::Method, path: &str) -> Req {
    let id = c.cfg("project_id");
    let url = format!("https://apis.aisensy.com/project-apis/v1/project/{id}/{path}");
    ctx.http
        .request(method, ctx.url(&url))
        .header("X-AiSensy-Project-API-Pwd", c.secret("project_key"))
}

async fn read(req: Req) -> Result<Value, String> {
    json_or_error(req.send().await.map_err(|e| e.to_string())?).await
}

/// A delivery that has no news yet.
struct Waiting {
    reference: String,
    number: String,
    at: i64,
}

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// The deliveries by the campaign they went out with.
fn grouped(c: &Conn, rows: &[Document]) -> BTreeMap<String, Vec<Waiting>> {
    let mut out: BTreeMap<String, Vec<Waiting>> = BTreeMap::new();
    for v in rows.iter().filter_map(|d| d.get_document("values").ok()) {
        let s = |k: &str| v.get_str(k).unwrap_or_default().to_owned();
        let mut campaign = s("template");
        if campaign.is_empty() {
            campaign = c.cfg("campaign_name");
        }
        let Ok(at) = DateTime::parse_rfc3339_str(s("sentAt")) else {
            continue;
        };
        let w = Waiting {
            reference: s("reference"),
            number: digits(&s("recipient")),
            at: at.timestamp_millis(),
        };
        if ![&campaign, &w.reference, &w.number]
            .iter()
            .any(|x| x.is_empty())
        {
            out.entry(campaign).or_default().push(w);
        }
    }
    out
}

fn rows_of(v: &Value) -> Vec<Value> {
    ["/data", "/campaigns", "/data/campaigns"]
        .iter()
        .find_map(|k| v.pointer(k).and_then(Value::as_array))
        .or_else(|| v.as_array())
        .cloned()
        .unwrap_or_default()
}

/// The first of `keys` that holds something.
fn first(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .map(|k| value_str(&v[*k]))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// The ids of the project's campaigns, by name.
async fn campaigns(ctx: &Ctx, c: &Conn) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for page in 0..PAGES {
        let ask = json!({ "skip": page * 100, "limit": 100, "campaignType": "ALL" });
        let v = read(project(ctx, c, reqwest::Method::POST, "campaigns").json(&ask)).await?;
        let (found, before) = (rows_of(&v), out.len());
        for row in &found {
            let (id, name) = (
                first(row, &["_id", "id"]),
                first(row, &["name", "campaignName"]),
            );
            // The id goes into an address.
            if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()) && !name.is_empty() {
                out.entry(name).or_insert(id);
            }
        }
        if found.len() < 100 || out.len() == before {
            break;
        }
    }
    Ok(out)
}

/// Everybody one outcome happened to.
async fn audience(
    ctx: &Ctx,
    c: &Conn,
    campaign: &str,
    outcome: &str,
    (from, to): (i64, i64),
) -> Result<Vec<Value>, String> {
    let iso = |ms: i64| {
        DateTime::from_millis(ms)
            .try_to_rfc3339_string()
            .unwrap_or_default()
    };
    let path = format!("campaign/audience/{campaign}");
    let (mut out, mut after) = (Vec::new(), String::new());
    for _ in 0..PAGES {
        let mut req = project(ctx, c, reqwest::Method::GET, &path).query(&[
            ("category", outcome.to_owned()),
            ("startDate", iso(from)),
            ("endDate", iso(to)),
            ("limit", PAGE.to_string()),
        ]);
        if !after.is_empty() {
            req = req.query(&[("after", &after)]);
        }
        let v = read(req).await?;
        let found = rows_of(&v);
        let next = value_str(&v["paging"]["cursors"]["after"]);
        let last = found.len() < PAGE || next.is_empty() || next == after;
        out.extend(found);
        if last {
            break;
        }
        after = next;
    }
    Ok(out)
}

/// The one of `people` that is this message: the same number, and the send nearest to when it went out.
fn same<'a>(people: &'a [Value], w: &Waiting) -> Option<&'a Value> {
    people
        .iter()
        .filter(|p| digits(&value_str(&p["userNumber"])) == w.number)
        .map(|p| (millis(&p["sentAt"]).map_or(0, |at| (at - w.at).abs()), p))
        .filter(|(far, _)| *far <= NEAR_MS)
        .min_by_key(|(far, _)| *far)
        .map(|(_, p)| p)
}

fn report(w: &Waiting, state: State, p: &Value) -> Report {
    let (at, reason) = match state {
        State::Delivered => (millis(&p["deliveredAt"]), String::new()),
        State::Read => (millis(&p["readAt"]), String::new()),
        _ => {
            let keys = ["failureReason", "failedReason", "failure_reason", "reason"];
            let why = first(p, &keys);
            let silent = "The provider gave no reason.".to_owned();
            (None, if why.is_empty() { silent } else { why })
        }
    };
    Report {
        refs: vec![w.reference.clone()],
        state,
        at,
        reason,
        to: w.number.clone(),
        seconds: None,
        category: None,
        call: String::new(),
    }
}

/// Asks about deliveries without news: how many could be asked about, and what AiSensy said.
pub async fn news(ctx: &Ctx, c: &Conn, rows: &[Document]) -> Result<(u64, Vec<Report>), String> {
    if c.cfg("project_id").is_empty() || c.secret("project_key").is_empty() {
        return Err("Add the project ID and the project API password to the connection.".into());
    }
    let groups = grouped(c, rows);
    if groups.is_empty() {
        return Ok((0, Vec::new()));
    }
    let ids = campaigns(ctx, c).await?;
    let (mut asked, mut out) = (0, Vec::new());
    let known = groups
        .iter()
        .filter_map(|(name, all)| ids.get(name).map(|id| (id, all)));
    for (id, all) in known.take(CAMPAIGNS) {
        asked += all.len() as u64;
        let early = all.iter().map(|w| w.at).min().unwrap_or_default();
        let late = all.iter().map(|w| w.at).max().unwrap_or_default();
        let until = (late + 3 * DAY_MS).min(DateTime::now().timestamp_millis());
        for (outcome, state) in OUTCOMES {
            let people = audience(ctx, c, id, outcome, (early - NEAR_MS, until)).await?;
            out.extend(
                all.iter()
                    .filter_map(|w| same(&people, w).map(|p| report(w, state, p))),
            );
        }
    }
    Ok((asked, out))
}
