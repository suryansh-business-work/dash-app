//! Reviews of a business's places (a shop, a restaurant): written down, brought in from a file or read from Google, and
//! answered by a person.
//!
//! - `links`: the pages behind review links and QR codes, and how often they were opened.
//! - `complaints`: low stars and private complaints, each with an owner, a state and a due day.
//! - `google`: the places' Google Business Profile, asked through Integrations.
//! - `ai`: drafts of replies, and what reviews are about. Nothing an AI wrote goes out before a person says so.
//! - `desk`: the team's API, the MCP tools and the figures.

pub mod ai;
pub mod complaints;
pub mod desk;
pub mod google;
pub mod links;
#[cfg(test)]
mod tests;

use crate::kit::{Get, Rules, conflict, find, invalid, locked, must, now_ms, patch, stamp, vals};
use portal_engine::customer::fingerprint;
use portal_engine::error::ApiResult;
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::kit::rules_of;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::sheets;
use portal_engine::values::is_date;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const DAY_MS: i64 = 86_400_000;
/// Older reviews that come in for the first time make no complaint: that was long ago.
const FRESH_MS: i64 = 30 * DAY_MS;
/// Rows of a file that are taken at once.
const IMPORT_MAX: usize = 500;

/// What an organization sets for its reviews.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ReviewRules {
    /// A review with this many stars or less becomes a complaint (0: never).
    pub low_stars: u32,
    /// Days until a complaint is due.
    pub due_days: u32,
    /// Who gets a complaint when its place names nobody (an email of the team).
    pub owner: String,
    /// How the answers should sound, for the AI.
    pub tone: String,
    pub saved_at: String,
    pub saved_by: String,
}

impl Default for ReviewRules {
    fn default() -> Self {
        Self {
            low_stars: 2,
            due_days: 3,
            owner: String::new(),
            tone: "Warm and polite, in plain words.".into(),
            saved_at: String::new(),
            saved_by: String::new(),
        }
    }
}

impl Rules for ReviewRules {
    const COLL: &'static str = "_customers_review_rules";

    fn check(&self) -> ApiResult<()> {
        if self.low_stars > 4 {
            return Err(invalid("lowStars", "Use 0 to 4."));
        }
        if !(1..=60).contains(&self.due_days) {
            return Err(invalid("dueDays", "Use 1 to 60."));
        }
        if !self.owner.is_empty() && !portal_engine::values::is_email(&self.owner) {
            return Err(invalid("owner", "Choose someone of your team."));
        }
        up_to("tone", &self.tone, 300)
    }

    fn sign(&mut self, at: String, by: String) {
        self.saved_at = at;
        self.saved_by = by;
    }
}

pub async fn indexes(records: &Records) -> Result<(), String> {
    let wanted = [
        ("reviews", "values.key"),
        ("reviews", "values.place"),
        ("complaints", "values.review"),
        ("complaints", "values.status"),
        ("review-links", "values.code"),
        (links::COUNTS, "link"),
    ];
    crate::kit::indexes(records, &wanted).await?;
    google::LINE
        .ensure_indexes(&records.db)
        .await
        .map_err(|e| e.to_string())
}

/// A text of at most `most` letters.
pub fn up_to(field: &str, text: &str, most: usize) -> ApiResult<()> {
    if text.chars().count() > most {
        return Err(invalid(field, format!("Use up to {most} letters.")));
    }
    Ok(())
}

fn owned_by_google(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    [
        "search.google.com",
        "www.google.com",
        "maps.google.com",
        "maps.app.goo.gl",
        "g.page",
    ]
    .contains(&host)
}

/// Where a guest writes a review of a place on Google; empty while the place has no Google page.
pub fn google_link(place: &RecordView) -> String {
    let (own, id) = (place.s("reviewLink"), place.s("googlePlace"));
    if !own.is_empty() || id.is_empty() {
        return own.to_owned();
    }
    format!("https://search.google.com/local/writereview?placeid={id}")
}

/// What this portal keeps by itself on the records the team edits.
const KEPT: [(&str, &[&str]); 2] = [
    (
        "places",
        &["googleLocation", "googleName", "readAt", "readProblem"],
    ),
    ("review-links", &["code"]),
];

/// Rules of places and review links on the generic screens and MCP.
pub async fn guard(records: &Records, d: &mut Draft) -> ApiResult<()> {
    if !matches!(d.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let Some((module, kept)) = KEPT.iter().find(|(m, _)| *m == d.module) else {
        return Ok(());
    };
    for key in *kept {
        let was = d.current.as_ref().and_then(|c| c.values.get(*key)).cloned();
        d.values
            .insert((*key).to_owned(), was.unwrap_or(json!(null)));
    }
    if *module == "review-links" {
        if d.was("code").is_empty() {
            let code = portal_engine::kit::random_code(10);
            d.values.insert("code".into(), json!(code));
        }
        return Ok(());
    }
    let id = d.values.s("googlePlace").trim();
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(invalid(
            "googlePlace",
            "Paste the Place ID, letters like ChIJN1t_tDeuEmsRUsoyG83frY4.",
        ));
    }
    let link = d.values.s("reviewLink").trim();
    if !link.is_empty() && !owned_by_google(link) {
        return Err(invalid(
            "reviewLink",
            "Paste the link Google gives you, like https://g.page/r/…/review.",
        ));
    }
    if d.values.s("owner") != d.was("owner") {
        complaints::owner(records, &d.org, d.values.s("owner")).await?;
    }
    Ok(())
}

/// What a review says it is about, told by words in it. An AI may sort it better later.
const THEMES: [(&str, &[&str]); 8] = [
    (
        "quality",
        &[
            "quality",
            "taste",
            "tasty",
            "fresh",
            "delicious",
            "food",
            "stale",
            "khana",
            "product",
        ],
    ),
    (
        "staff",
        &[
            "staff",
            "rude",
            "friendly",
            "polite",
            "waiter",
            "behaviour",
            "behavior",
            "helpful",
        ],
    ),
    (
        "waiting",
        &["wait", "slow", "late", "delay", "queue", "quick", "fast"],
    ),
    (
        "price",
        &[
            "price",
            "expensive",
            "cheap",
            "value for money",
            "overpriced",
            "mehnga",
            "cost",
        ],
    ),
    (
        "cleanliness",
        &["clean", "dirty", "hygien", "smell", "washroom", "toilet"],
    ),
    (
        "place",
        &[
            "ambience",
            "ambiance",
            "atmosphere",
            "music",
            "parking",
            "crowd",
            "seating",
            "noisy",
        ],
    ),
    ("billing", &["bill", "refund", "payment", "overcharge"]),
    (
        "delivery",
        &["deliver", "packing", "packaging", "takeaway", "parcel"],
    ),
];

pub fn themes_of(text: &str) -> Vec<&'static str> {
    let text = text.to_lowercase();
    let said = |words: &[&str]| words.iter().any(|w| text.contains(w));
    THEMES
        .iter()
        .filter(|(_, words)| said(words))
        .map(|(theme, _)| *theme)
        .collect()
}

pub fn is_theme(theme: &str) -> bool {
    THEMES.iter().any(|(t, _)| *t == theme)
}

pub fn feeling(stars: f64) -> &'static str {
    if stars <= 2.0 {
        "negative"
    } else if stars < 4.0 {
        "mixed"
    } else {
        "positive"
    }
}

/// A review as it was found somewhere.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub place: String,
    pub author: String,
    pub stars: u32,
    pub text: String,
    /// When it was written, in milliseconds.
    pub at: i64,
    pub origin: &'static str,
    /// Tells it apart from every other one.
    pub key: String,
    /// The business's answer, and when it was given.
    pub reply: Option<(String, i64)>,
}

/// Keeps a review once: a new one is added, one that was changed is changed. True when something was.
pub async fn keep(
    records: &Records,
    org: &str,
    f: &Found,
    rules: &ReviewRules,
    who: &Actor,
) -> ApiResult<bool> {
    let author = if f.author.trim().is_empty() {
        "A guest"
    } else {
        f.author.trim()
    };
    let mut v = json!({
        "author": author.chars().take(100).collect::<String>(), "place": f.place, "rating": f.stars,
        "text": f.text.trim(), "at": stamp(f.at), "origin": f.origin, "key": f.key,
    });
    let sorted = json!({ "sentiment": feeling(f64::from(f.stars)), "themes": themes_of(&f.text), "sortedBy": "words" });
    let answered = f.reply.as_ref().map(|(words, at)| {
        vals(json!({ "status": "answered", "reply": words, "repliedAt": stamp(*at), "draft": null, "problem": null }))
    });
    let known = find(records, org, "reviews", json!({ "key": f.key }))
        .await?
        .into_iter()
        .next();
    let review = if let Some(old) = known {
        let mut change = vals(json!({}));
        if old.s("text") != f.text.trim() || (old.f("rating") - f64::from(f.stars)).abs() > 0.1 {
            v.as_object_mut().map(|v| v.remove("place"));
            change.extend(vals(v));
            change.extend(vals(sorted));
        }
        if let Some(a) = answered.filter(|a| a.s("reply") != old.s("reply")) {
            change.extend(a);
        }
        if change.is_empty() {
            return Ok(false);
        }
        patch(records, org, "reviews", &old.id, &change, who).await?
    } else {
        let mut v = vals(v);
        v.insert("status".into(), json!("new"));
        v.extend(vals(sorted));
        v.extend(answered.unwrap_or_default());
        records.create(org, "reviews", &v, None, who).await?
    };
    if f.stars <= rules.low_stars && f.at > now_ms() - FRESH_MS {
        complaints::of_review(records, org, &review, rules, who).await?;
    }
    Ok(true)
}

/// One at a time, so nobody keeps the same review twice.
pub async fn keep_all(
    records: &Records,
    org: &str,
    all: &[Found],
    who: &Actor,
) -> ApiResult<usize> {
    let rules: ReviewRules = rules_of(records, org).await?;
    let mut n = 0;
    // Each on its own: a lock is not held for long.
    for f in all {
        let one = keep(records, org, f, &rules, who);
        n += usize::from(locked(records, org, "reviews", one).await?);
    }
    Ok(n)
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Written {
    /// Id of the place.
    pub place: String,
    /// Who wrote it.
    #[serde(default)]
    pub author: String,
    /// 1 to 5.
    pub stars: u32,
    #[serde(default)]
    pub text: String,
    /// The day it was written, YYYY-MM-DD.
    pub day: String,
}

fn check(w: &Written, origin: &'static str) -> ApiResult<Found> {
    if !(1..=5).contains(&w.stars) {
        return Err(invalid("stars", "Choose 1 to 5."));
    }
    up_to("text", &w.text, 5000)?;
    let day = w.day.trim();
    let at = crate::kit::ms(&format!("{day}T12:00:00Z")).filter(|_| is_date(day));
    let Some(at) = at.filter(|at| *at < now_ms() + DAY_MS) else {
        return Err(invalid(
            "day",
            "Write the day like 2026-12-24, not later than today.",
        ));
    };
    let facts = [
        &w.place,
        w.author.trim(),
        day,
        &w.stars.to_string(),
        w.text.trim(),
    ]
    .join("|");
    Ok(Found {
        place: w.place.clone(),
        author: w.author.clone(),
        stars: w.stars,
        text: w.text.clone(),
        at,
        origin,
        key: format!("written:{}", fingerprint(&facts)),
        reply: None,
    })
}

/// A review the team writes down, from another site or from paper.
pub async fn write_down(
    records: &Records,
    org: &str,
    w: &Written,
    who: &Actor,
) -> ApiResult<Value> {
    must(records, org, "places", &w.place).await?;
    let added = keep_all(records, org, &[check(w, "hand")?], who).await?;
    Ok(json!({ "added": added }))
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Import {
    /// Id of the place the reviews are about.
    pub place: String,
    /// A table as CSV, with the columns name, stars, review and date (YYYY-MM-DD).
    pub csv: String,
}

/// Reviews of a file. A row that cannot be read is named; a row that is there already is counted, not added.
pub async fn import(records: &Records, org: &str, i: &Import, who: &Actor) -> ApiResult<Value> {
    must(records, org, "places", &i.place).await?;
    let sheet = sheets::read(i.csv.as_bytes(), "reviews.csv").map_err(|e| invalid("csv", e))?;
    if sheet.rows.len() > IMPORT_MAX {
        return Err(invalid(
            "csv",
            format!("Use up to {IMPORT_MAX} rows at once."),
        ));
    }
    let column = |names: &[&str]| sheets::find_column(&sheet.headers, names);
    let stars = column(&["stars", "rating", "star rating", "score"]);
    let day = column(&["date", "day", "created", "review date"]);
    let (Some(stars), Some(day)) = (stars, day) else {
        return Err(invalid(
            "csv",
            "The first row must name the columns stars and date.",
        ));
    };
    let author = column(&["name", "author", "reviewer", "customer"]);
    let text = column(&["review", "text", "comment", "words"]);
    let (mut found, mut problems) = (vec![], vec![]);
    for (n, row) in sheet.rows.iter().enumerate() {
        let cell = |c: Option<usize>| c.and_then(|c| row.get(c)).cloned().unwrap_or_default();
        let w = Written {
            place: i.place.clone(),
            author: cell(author),
            stars: cell(Some(stars)).trim().parse().unwrap_or(0),
            text: cell(text),
            day: cell(Some(day)).chars().take(10).collect(),
        };
        match check(&w, "import") {
            Ok(f) => found.push(f),
            Err(e) => {
                let why = e
                    .extra
                    .as_ref()
                    .and_then(|(_, v)| v.as_object()?.values().next()?.as_str());
                let why = why.unwrap_or(&e.message);
                problems.push(json!({ "row": n + 2, "why": why }));
            }
        }
    }
    let added = keep_all(records, org, &found, who).await?;
    Ok(json!({ "added": added, "known": found.len() - added, "problems": problems }))
}

/// Words for an answer, saved to look at again; nothing goes out.
pub async fn draft(
    records: &Records,
    org: &str,
    id: &str,
    words: &str,
    by: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    let words = words.trim();
    up_to("text", words, 4000)?;
    let r = must(records, org, "reviews", id).await?;
    let mut v = vals(json!({ "draft": words, "draftBy": by }));
    if r.s("status") != "answered" {
        let status = if words.is_empty() { "new" } else { "draft" };
        v.insert("status".into(), json!(status));
    }
    patch(records, org, "reviews", id, &v, who).await
}

/// A person says these words are the answer. A Google review is answered on Google first; when Google refuses, the words
/// stay as a draft and the reason is shown.
pub async fn reply(
    records: &Records,
    org: &str,
    id: &str,
    words: &str,
    by: &str,
) -> ApiResult<RecordView> {
    let words = words.trim();
    if words.is_empty() {
        return Err(invalid("text", "Write the answer."));
    }
    if words.len() > 4000 {
        return Err(invalid("text", "This answer is too long. Use fewer words."));
    }
    let who = Actor::person(by);
    let r = must(records, org, "reviews", id).await?;
    if r.s("origin") == "google"
        && let Err(e) = google::reply(records, org, &r, words, by).await
    {
        let v = json!({ "status": "failed", "draft": words, "draftBy": "person", "problem": e.message });
        patch(records, org, "reviews", id, &vals(v), &who).await?;
        return Err(e);
    }
    let v = json!({
        "status": "answered", "reply": words, "repliedAt": stamp(now_ms()), "repliedBy": by, "draft": null, "draftBy": null, "problem": null,
    });
    patch(records, org, "reviews", id, &vals(v), &who).await
}

/// Takes a review off the list of those to answer.
pub async fn close(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    if must(records, org, "reviews", id).await?.s("status") == "answered" {
        return Err(conflict("This review has an answer already."));
    }
    let v = vals(json!({ "status": "closed", "draft": null, "problem": null }));
    patch(records, org, "reviews", id, &v, who).await
}

/// Every hour: what is new on Google, and complaints that are late.
pub async fn round(records: &Records, org: &str, who: &Actor) -> ApiResult<()> {
    complaints::remind(records, org, who).await?;
    google::read_all(records, org, who).await
}
