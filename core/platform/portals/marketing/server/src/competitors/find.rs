//! What the connected searches say: the rating of a competitor, the pages of its website, and businesses that are not
//! on the list yet. The questions go through the Integrations portal, which holds the keys and counts what they cost.

use super::{Competitor, Input, PAGES, PLACE, SITE, create, detail, keep_figures, setup};
use crate::common::{RunStep, conflict, fields, log_run, refuse};
use crate::links::normalize_domain;
use crate::store::{self, Kept, Row};
use crate::util::{DAY_MS, day_key, now_ms, num, text};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::lookups::{Lookup, PLACES, WEB};
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// Businesses a search found, waiting for a yes or no.
pub const CANDIDATES: &str = "_competitor_candidates";
/// Competitors one pass of the clock refreshes per organization.
const PER_PASS: usize = 5;
pub const CONNECT: &str =
    "Connect a places search or a web search in the Integrations portal first.";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Candidate {
    pub name: String,
    pub website: String,
    pub place: String,
    pub category: String,
    pub rating: Option<f64>,
    pub reviews: Option<f64>,
    pub url: String,
    /// new, added or dismissed.
    pub status: String,
}

impl Kept for Candidate {
    const COLL: &'static str = CANDIDATES;
    const GONE: &'static str = "This suggestion no longer exists.";
}

fn question(kind: &str, query: &str, limit: u32, by: &str) -> Lookup {
    let l = Lookup::new(kind, query).limit(limit);
    if is_email(by) { l.by(by) } else { l }
}

/// Asks one of the connected searches; its call shows with the run it is a part of.
pub async fn ask(
    records: &Records,
    org: &str,
    kind: &str,
    query: &str,
    limit: u32,
    by: &str,
) -> Result<Vec<Map<String, Value>>, String> {
    let name = if kind == PLACES {
        "Places search"
    } else {
        "Web search"
    };
    let l = question(kind, query, limit, by);
    let answer = crate::runs::lookup(records, org, name, query, l).await;
    let answer = answer.map_err(|e| e.message)?;
    Ok(answer["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| i.as_object().cloned())
        .collect())
}

/// The place that is this competitor: the one with its website, or else the one with exactly its name.
fn same_place<'a>(
    c: &Competitor,
    found: &'a [Map<String, Value>],
) -> Option<&'a Map<String, Value>> {
    let host = c.host();
    let by_site = found
        .iter()
        .find(|p| host.is_some() && text(p, "website").and_then(|w| normalize_domain(&w)) == host);
    by_site.or_else(|| {
        let name = c.name.to_lowercase();
        found
            .iter()
            .find(|p| text(p, "title").is_some_and(|t| t.to_lowercase() == name))
    })
}

/// Its place on the map: the rating and how many people gave one.
async fn rating(
    records: &Records,
    org: &str,
    row: &mut Row<Competitor>,
    day: &str,
    by: &str,
) -> Result<String, String> {
    let c = &row.data;
    let query = format!("{} {}", c.name, c.place);
    let found = ask(records, org, PLACES, query.trim(), 8, by).await?;
    let Some(p) = same_place(c, &found) else {
        return Ok("Not found on the map. Add its website or city to help the search".into());
    };
    let mut set = Document::new();
    for (key, from) in [("rating", "rating"), ("reviews", "ratingCount")] {
        if let Some(n) = num(p, from) {
            set.insert(key, n);
        }
    }
    let said = match (num(p, "rating"), num(p, "ratingCount")) {
        (Some(r), n) => format!("{r} stars from {} ratings", n.unwrap_or(0.0)),
        _ => "Found, without ratings".into(),
    };
    if !set.is_empty() {
        keep_figures(records, org, &row.id, PLACE, day, set)
            .await
            .map_err(|e| e.message)?;
    }
    if let Some(url) = text(p, "url") {
        row.data.maps_url = url;
    }
    Ok(said)
}

/// The pages a web search shows for its website; new ones are remembered with the day they were first seen.
async fn pages(
    records: &Records,
    org: &str,
    id: &str,
    host: &str,
    day: &str,
    by: &str,
) -> Result<String, String> {
    let found = ask(records, org, WEB, &format!("site:{host}"), 20, by).await?;
    let coll = records.db.collection::<Document>(PAGES);
    let (mut count, mut fresh, now) = (0_u32, 0, now_ms());
    for p in &found {
        let Some(link) = text(p, "link") else {
            continue;
        };
        if !normalize_domain(&link).is_some_and(|h| h == host || h.ends_with(&format!(".{host}"))) {
            continue;
        }
        count += 1;
        let t = |k: &str| -> String { text(p, k).unwrap_or_default().chars().take(400).collect() };
        let r = coll
            .update_one(
                doc! { "_id": format!("{org}:{id}:{link}") },
                doc! {
                    "$set": { "title": t("title"), "snippet": t("snippet"), "last": now },
                    "$setOnInsert": { "orgId": org, "competitor": id, "link": &link, "first": now },
                },
            )
            .upsert(true)
            .await
            .map_err(|e| e.to_string())?;
        fresh += u32::from(r.upserted_id.is_some());
    }
    let set = doc! { "pages": f64::from(count) };
    keep_figures(records, org, id, SITE, day, set)
        .await
        .map_err(|e| e.message)?;
    Ok(format!("{count} pages, {fresh} new"))
}

/// Asks the connected searches about one competitor and keeps today's figures.
pub async fn refresh(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let mut row = store::get::<Competitor>(records, org, id).await?;
    if row.data.archived() {
        return Err(conflict(
            "This competitor is archived. Make it active first.",
        ));
    }
    let kinds = records.lookups().available(org).await;
    let mut steps: Vec<(&str, Result<String, String>)> = Vec::new();
    let offset = crate::api_planner::clock(records, org).await?;
    let day = day_key(now_ms(), offset);
    if kinds.contains(PLACES) {
        let r = rating(records, org, &mut row, &day, by).await;
        steps.push(("Places search", r));
    }
    if kinds.contains(WEB) {
        let r = match row.data.host() {
            Some(host) => pages(records, org, id, &host, &day, by).await,
            None => Ok("No website given".into()),
        };
        steps.push(("Web search", r));
    }
    if steps.is_empty() {
        return Err(refuse(CONNECT));
    }
    row.data.refreshed_at = Some(now_ms());
    row.data.problem = steps
        .iter()
        .filter_map(|(label, r)| r.as_ref().err().map(|e| format!("{label}: {e}")))
        .collect::<Vec<_>>()
        .join(" ");
    store::put(records, &row).await?;
    let mut v = detail(records, org, id).await?;
    v["steps"] = steps
        .iter()
        .map(|(label, r)| {
            let (ok, said) = match r {
                Ok(s) => (true, s),
                Err(s) => (false, s),
            };
            json!({ "label": label, "ok": ok, "detail": said })
        })
        .collect();
    Ok(v)
}

/// The clock's part: the active ones nobody looked at for the set number of days, a few per pass.
pub async fn run(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    let s = setup(records, org).await?;
    if !s.auto {
        return Ok(());
    }
    let mut due: Vec<Row<Competitor>> =
        store::find(records, org, doc! { "data.status": "active" }).await?;
    due.retain(|c| now - c.data.refreshed_at.unwrap_or(0) >= s.refresh_days * DAY_MS);
    if due.is_empty() || records.lookups().available(org).await.is_empty() {
        return Ok(());
    }
    due.sort_by_key(|c| c.data.refreshed_at);
    let mut steps = Vec::new();
    for c in due.iter().take(PER_PASS) {
        let (ok, detail) = match refresh(records, org, &c.id, "automation").await {
            Ok(v) => {
                let problem = v["competitor"]["problem"].as_str().unwrap_or_default();
                (
                    problem.is_empty(),
                    if problem.is_empty() {
                        "Refreshed"
                    } else {
                        problem
                    }
                    .to_owned(),
                )
            }
            Err(e) => (false, e.message),
        };
        steps.push(RunStep {
            label: c.data.name.clone(),
            ok,
            detail,
        });
    }
    log_run(
        &records.db,
        org,
        "competitors",
        "Competitors",
        "schedule",
        now,
        &steps,
    )
    .await;
    Ok(())
}

// ---- Finding new ones ----

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Search {
    /// What they are ("yoga studios"); the one from the settings when empty.
    pub what: String,
    /// City or area; the one from the settings when empty.
    pub area: String,
}

/// The businesses waiting for a yes or no.
pub async fn candidates(records: &Records, org: &str) -> ApiResult<Value> {
    let new: Vec<Row<Candidate>> = store::find(records, org, doc! { "data.status": "new" }).await?;
    Ok(json!({ "items": new.iter().map(Row::json).collect::<Vec<_>>() }))
}

/// Searches for businesses like the organization's own; what is on the list, or was dismissed, does not come back.
pub async fn discover(records: &Records, org: &str, i: &Search, by: &str) -> ApiResult<Value> {
    let s = setup(records, org).await?;
    let or = |given: &str, kept: &str| {
        let given = given.trim();
        if given.is_empty() { kept.trim() } else { given }.to_owned()
    };
    let (what, area) = (or(&i.what, &s.what), or(&i.area, &s.area));
    if what.is_empty() || what.chars().count() > 120 || area.chars().count() > 120 {
        return Err(fields(&[(
            "what",
            "Say what kind of business to look for, in a few words",
        )]));
    }
    let kinds = records.lookups().available(org).await;
    let query = format!("{what} {area}");
    let (kind, limit) = if kinds.contains(PLACES) {
        (PLACES, 20)
    } else if kinds.contains(WEB) {
        (WEB, 10)
    } else {
        return Err(refuse(CONNECT));
    };
    let found = ask(records, org, kind, query.trim(), limit, by)
        .await
        .map_err(refuse)?;
    let mut names = BTreeSet::new();
    let mut hosts = BTreeSet::new();
    for c in store::find::<Competitor>(records, org, doc! {}).await? {
        hosts.extend(c.data.host());
        names.insert(c.data.name.to_lowercase());
    }
    for c in store::find::<Candidate>(records, org, doc! {}).await? {
        hosts.extend(normalize_domain(&c.data.website));
        names.insert(c.data.name.to_lowercase());
    }
    let mut added = 0;
    for p in &found {
        let t = |k: &str| text(p, k).unwrap_or_default();
        let website = if kind == PLACES {
            t("website")
        } else {
            t("link")
        };
        let name: String = t("title").chars().take(120).collect();
        let host = normalize_domain(&website);
        if name.is_empty()
            || !names.insert(name.to_lowercase())
            || host.is_some_and(|h| !hosts.insert(h))
        {
            continue;
        }
        let c = Candidate {
            name,
            website,
            place: if kind == PLACES {
                t("address")
            } else {
                area.clone()
            },
            category: t("category"),
            rating: num(p, "rating"),
            reviews: num(p, "ratingCount"),
            url: t("url"),
            status: "new".into(),
        };
        store::add(records, org, c, by).await?;
        added += 1;
    }
    let mut v = candidates(records, org).await?;
    v["found"] = json!(found.len());
    v["added"] = json!(added);
    Ok(v)
}

/// Puts a found business on the list of competitors, or takes it away for good.
pub async fn decide(
    records: &Records,
    org: &str,
    id: &str,
    add: bool,
    by: &str,
) -> ApiResult<Value> {
    let mut row = store::get::<Candidate>(records, org, id).await?;
    if row.data.status != "new" {
        return Err(conflict("Somebody decided on this one already."));
    }
    let mut made = Value::Null;
    if add {
        let c = &row.data;
        let input = Input {
            name: c.name.clone(),
            website: c.website.clone(),
            place: c.place.chars().take(120).collect(),
            category: c.category.chars().take(120).collect(),
            ..Input::default()
        };
        let new = create(records, org, &input, by).await?;
        let mut set = Document::new();
        for (k, v) in [("rating", c.rating), ("reviews", c.reviews)] {
            if let Some(n) = v {
                set.insert(k, n);
            }
        }
        if !set.is_empty() {
            let offset = crate::api_planner::clock(records, org).await?;
            let day = day_key(now_ms(), offset);
            keep_figures(records, org, &new.id, PLACE, &day, set).await?;
        }
        made = new.json();
    }
    row.data.status = if add { "added" } else { "dismissed" }.into();
    store::put(records, &row).await?;
    let mut v = candidates(records, org).await?;
    v["competitor"] = made;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_the_competitor_by_website_or_exact_name() {
        let found: Vec<Map<String, Value>> = serde_json::from_value(json!([
            { "title": "Blue Cafe" }, { "title": "Blue Cafe and Bar", "website": "https://www.blue.example.com/menu" },
        ]))
        .unwrap();
        let c = |name: &str, website: &str| Competitor {
            name: name.into(),
            website: website.into(),
            ..Competitor::default()
        };
        let title = |c: &Competitor| same_place(c, &found).map(|p| p["title"].clone());
        assert_eq!(
            title(&c("Blue", "https://blue.example.com")),
            Some(json!("Blue Cafe and Bar"))
        );
        assert_eq!(title(&c("blue cafe", "")), Some(json!("Blue Cafe")));
        assert_eq!(title(&c("Green", "https://green.example.com")), None);
    }
}
