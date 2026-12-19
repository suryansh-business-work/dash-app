//! Before a visitor sees it: what one page shows at a moment on a kind of device, what stays away and why, and what
//! the team should look at (campaigns in each other's way, one that nobody sees, leads nobody answered).

use super::{Safety, WebCampaign, all, results, safety, web_link};
use crate::common::fields;
use crate::store::Row;
use crate::util::{DAY_MS, instant, now_ms, parse_instant};
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A visit that never happens.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Visit {
    /// The page, as a path like /sale; the front page when empty.
    pub page: String,
    /// mobile or desktop; desktop when empty.
    pub device: String,
    /// When, as an ISO 8601 instant; now when empty.
    pub at: String,
    /// Ids of the campaigns this visitor closed a moment ago.
    pub closed: Vec<String>,
    /// An id of a campaign to treat as started, to try a draft.
    pub started: String,
}

/// The page patterns the script understands: an exact path, or everything under one with a star.
fn fits(patterns: &[String], page: &str) -> bool {
    patterns.iter().any(|p| match p.strip_suffix('*') {
        Some(start) => page.starts_with(start),
        None => page == p || page.strip_suffix('/') == Some(p.as_str()),
    })
}

/// Why this campaign does not fit the visit by itself; None when it does.
fn kept_away(id: &str, c: &WebCampaign, v: &Visit, now: i64) -> Option<String> {
    let state = c.state(now);
    if state != "live" {
        return Some(match (state, c.days(now).0) {
            ("draft", _) => "It is a draft".into(),
            ("waiting", _) => "It waits for approval".into(),
            ("paused", _) => "It is paused".into(),
            ("scheduled", Some(_)) => "Its first day is still to come".into(),
            _ => "Its last day is over".into(),
        });
    }
    if !c.pages.is_empty() && !fits(&c.pages, &v.page) {
        return Some("It shows on other pages".into());
    }
    if fits(&c.except_pages, &v.page) {
        return Some("It never shows on this page".into());
    }
    if c.device != "any" && c.device != v.device {
        let only = if c.device == "mobile" {
            "phones"
        } else {
            "computers"
        };
        return Some(format!("It is for {only} only"));
    }
    if v.closed.iter().any(|x| x == id) {
        return Some(if c.again_hours == 0 {
            "The visitor closed it, and it never comes back".into()
        } else {
            format!(
                "The visitor closed it; it comes back after {} hours",
                c.again_hours
            )
        });
    }
    None
}

/// What has to happen on the page first, with the order things come in.
fn moment(c: &WebCampaign, device: &str) -> (i64, String) {
    match (c.trigger.as_str(), device) {
        ("delay", _) => (
            c.trigger_value,
            format!("After {} seconds", c.trigger_value),
        ),
        // A phone has no pointer that leaves the page: the script waits half a minute.
        ("exit", "mobile") => (30, "After 30 seconds, as phones have no pointer".into()),
        ("exit", _) => (900, "When the pointer leaves the page".into()),
        ("scroll", _) => (
            700,
            format!("After {}% of the page was scrolled", c.trigger_value),
        ),
        _ => (0, "At once".into()),
    }
}

pub async fn visit(records: &Records, org: &str, v: Visit) -> ApiResult<Value> {
    let mut v = v;
    v.page = Some(v.page.trim().to_owned())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "/".into());
    if v.device.is_empty() {
        v.device = "desktop".into();
    }
    let now = if v.at.is_empty() {
        Some(now_ms())
    } else {
        parse_instant(&v.at)
    };
    let mut problems = Vec::new();
    if !(v.page.starts_with('/') && web_link(&v.page)) {
        problems.push(("page", "Write a path like / or /sale"));
    }
    if !["mobile", "desktop"].contains(&v.device.as_str()) {
        problems.push(("device", "Pick a phone or a computer"));
    }
    if now.is_none() {
        problems.push(("at", "Pick a day and time"));
    }
    let Some(now) = now.filter(|_| problems.is_empty()) else {
        return Err(fields(&problems));
    };
    let mut rows = all(records, org).await?;
    for r in &mut rows {
        if r.id == v.started && r.data.status != "ended" {
            r.data.status = "on".into();
        }
    }
    Ok(outcome(&rows, &v, &safety(records, org).await?, now))
}

fn outcome(rows: &[Row<WebCampaign>], v: &Visit, s: &Safety, now: i64) -> Value {
    let mut order: Vec<&Row<WebCampaign>> = rows.iter().collect();
    order.sort_by_key(|r| -r.data.priority);
    let mut first: BTreeMap<&str, &Row<WebCampaign>> = BTreeMap::new();
    let (mut shows, mut away) = (Vec::new(), Vec::new());
    for r in order {
        let c = &r.data;
        let mut why = kept_away(&r.id, c, v, now);
        if why.is_none() {
            if s.off {
                why = Some("Everything is switched off for the whole website".into());
            } else if let Some(other) = first.get(c.kind.as_str()) {
                why = Some(format!(
                    "{} takes this place, with priority {} against {}",
                    other.data.name, other.data.priority, c.priority
                ));
            } else {
                first.insert(&c.kind, r);
            }
        }
        match why {
            Some(why) => away.push((r, why)),
            None => shows.push((moment(c, &v.device), r)),
        }
    }
    shows.sort_by_key(|((at, _), _)| *at);
    let mut counted = 0;
    let line = |r: &Row<WebCampaign>| json!({ "id": r.id, "name": r.data.name, "kind": r.data.kind, "state": r.data.state(now), "priority": r.data.priority });
    let mut shown = Vec::new();
    for ((_, when), r) in shows {
        if ["popup", "card"].contains(&r.data.kind.as_str()) {
            counted += 1;
            if counted > s.max_per_visit {
                away.push((r, format!("One visit gets {} at most", s.max_per_visit)));
                continue;
            }
        }
        let mut one = line(r);
        one["when"] = json!(when);
        one["campaign"] = json!(r.data);
        shown.push(one);
    }
    let away: Vec<Value> = away
        .into_iter()
        .map(|(r, why)| {
            let mut one = line(r);
            one["why"] = json!(why);
            one
        })
        .collect();
    json!({ "at": instant(now), "page": v.page, "device": v.device, "off": s.off, "shows": shown, "away": away })
}

/// What the team should look at, the worst first.
pub async fn to_fix(records: &Records, org: &str) -> ApiResult<Value> {
    let now = now_ms();
    let rows = all(records, org).await?;
    let health = results::health(records, org).await?;
    let mut out: Vec<(i32, &str, &str, String)> = Vec::new();
    for (i, a) in rows.iter().enumerate() {
        let c = &a.data;
        for b in &rows[i + 1..] {
            if !c.meets(&b.data, now) {
                continue;
            }
            let (top, low) = if c.priority >= b.data.priority {
                (a, b)
            } else {
                (b, a)
            };
            if c.priority == b.data.priority {
                out.push((1, &a.id, &c.name, format!("It meets {} with the same priority, so nobody can say which one shows. Give one a higher number.", b.data.name)));
            } else {
                out.push((
                    2,
                    &low.id,
                    &low.data.name,
                    format!(
                        "{} shows in its place where they meet: it has the higher priority.",
                        top.data.name
                    ),
                ));
            }
        }
        let (from, until) = c.days(now);
        match c.state(now) {
            "live" => {
                if until.is_some_and(|u| u - now < 3 * DAY_MS) {
                    out.push((
                        3,
                        &a.id,
                        &c.name,
                        "Its last day comes within three days.".into(),
                    ));
                }
                let long = from.unwrap_or(a.at) < now - 2 * DAY_MS && a.at < now - 2 * DAY_MS;
                if long && results::views(records, org, &a.id).await? == 0 {
                    out.push((
                        1,
                        &a.id,
                        &c.name,
                        "It is on, but nobody has seen it. Check its pages and the script.".into(),
                    ));
                }
            }
            "draft" if from.is_some_and(|f| f < now) => {
                out.push((
                    2,
                    &a.id,
                    &c.name,
                    "Its first day has come, and it is still a draft.".into(),
                ));
            }
            _ => {}
        }
        for v in &c.variants {
            if v.button_link.starts_with("http://") {
                out.push((
                    3,
                    &a.id,
                    &c.name,
                    format!(
                        "The button of version {} goes to an address without https.",
                        v.id.to_uppercase()
                    ),
                ));
            }
        }
    }
    if health["off"] == true {
        out.push((
            0,
            "",
            "",
            "Everything is switched off for the whole website.".into(),
        ));
    }
    if health["errors"].as_i64().unwrap_or(0) > 0 {
        out.push((
            1,
            "",
            "",
            format!("The script had {} errors in a week.", health["errors"]),
        ));
    }
    if health["live"].as_i64().unwrap_or(0) > 0 && health["seenAt"].is_null() {
        out.push((
            0,
            "",
            "",
            "Campaigns are on, but the script has not been seen on your website.".into(),
        ));
    }
    let open = results::waiting_leads(records, org, now - 2 * DAY_MS).await?;
    if open > 0 {
        out.push((
            1,
            "",
            "",
            format!("{open} leads of the website wait longer than two days."),
        ));
    }
    out.sort_by_key(|(n, ..)| *n);
    let items: Vec<Value> = out
        .into_iter()
        .map(|(n, id, name, text)| {
            let level =
                ["error", "warning", "warning", "info"][usize::try_from(n).unwrap_or(3).min(3)];
            json!({ "level": level, "campaign": id, "name": name, "text": text })
        })
        .collect();
    Ok(json!({ "items": items }))
}
