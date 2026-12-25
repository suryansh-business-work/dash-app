//! Complaints: a review with low stars, what a guest told privately, or what the team heard. Each has an owner who hears
//! about it by email, a state and a due day; it ends only with a word on what was done.

use super::{ReviewRules, up_to};
use crate::kit::{Get, find, invalid, local_text, must, notice, now_ms, patch, stamp, vals};
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use portal_engine::kit::rules_of;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_date;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

const OPEN: [&str; 2] = ["new", "working"];

/// Refuses an owner who is not of the team; nobody is fine.
pub async fn owner(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    if email.is_empty() || records.staff().is_staff(org, email).await? {
        return Ok(());
    }
    Err(invalid("owner", "Choose someone who can open this portal."))
}

/// Who gets a new complaint: the owner of the place, else the one of the rules, while they are of the team.
async fn owner_of(
    records: &Records,
    org: &str,
    place: &RecordView,
    rules: &ReviewRules,
) -> ApiResult<String> {
    for email in [place.s("owner"), &rules.owner] {
        if !email.is_empty() && records.staff().is_staff(org, email).await? {
            return Ok(email.to_owned());
        }
    }
    Ok(String::new())
}

async fn tell_owner(records: &Records, org: &str, c: &RecordView, subject: &str) -> ApiResult<()> {
    let to = c.s("owner");
    if to.is_empty() {
        return Ok(());
    }
    let place = must(records, org, "places", c.s("place")).await;
    let place = place.map(|p| p.s("name").to_owned()).unwrap_or_default();
    let body = format!(
        "{place}: {}\n\nPlease take care of it until {}. You find it in the Customers portal under Complaints.",
        c.s("text"),
        c.s("due")
    );
    notice(
        records,
        org,
        ("email", to),
        "complaint",
        (subject, &body),
        json!({}),
    )
    .await
}

/// What somebody complained about.
pub struct Told {
    pub origin: &'static str,
    pub stars: Option<u32>,
    pub text: String,
    pub name: String,
    pub phone: String,
    pub email: String,
    pub customer: Option<String>,
    pub link: Option<String>,
    pub review: Option<String>,
}

pub async fn open(
    records: &Records,
    org: &str,
    place: &RecordView,
    t: Told,
    rules: &ReviewRules,
    who: &Actor,
) -> ApiResult<RecordView> {
    let today = local_text(records, org, now_ms()).await;
    let short: String = t
        .text
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(80)
        .collect();
    let title = if short.is_empty() {
        format!("{} stars without words", t.stars.unwrap_or_default())
    } else {
        short
    };
    let v = vals(json!({
        "title": title, "place": place.id, "origin": t.origin, "rating": t.stars, "text": t.text, "name": t.name,
        "phone": t.phone, "email": t.email, "customer": t.customer, "link": t.link, "review": t.review,
        "owner": owner_of(records, org, place, rules).await?, "status": "new",
        "due": add_days(&today[..10], i64::from(rules.due_days)),
    }));
    let made = records.create(org, "complaints", &v, None, who).await?;
    tell_owner(records, org, &made, "A new complaint").await?;
    Ok(made)
}

/// The complaint of a review with low stars, made once.
pub async fn of_review(
    records: &Records,
    org: &str,
    r: &RecordView,
    rules: &ReviewRules,
    who: &Actor,
) -> ApiResult<()> {
    if !find(records, org, "complaints", json!({ "review": r.id }))
        .await?
        .is_empty()
    {
        return Ok(());
    }
    let place = must(records, org, "places", r.s("place")).await?;
    let told = Told {
        origin: "review",
        stars: Some(if r.f("rating") < 2.0 {
            1
        } else {
            r.f("rating") as u32
        }),
        text: r.s("text").to_owned(),
        name: r.s("author").to_owned(),
        phone: String::new(),
        email: String::new(),
        customer: None,
        link: None,
        review: Some(r.id.clone()),
    };
    open(records, org, &place, told, rules, who).await?;
    Ok(())
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Heard {
    /// Id of the place.
    pub place: String,
    /// What happened.
    pub text: String,
    /// Who complained.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub phone: String,
}

/// A complaint the team heard at the counter or on the phone.
pub async fn hear(records: &Records, org: &str, c: &Heard, who: &Actor) -> ApiResult<RecordView> {
    let place = must(records, org, "places", &c.place).await?;
    if c.text.trim().is_empty() {
        return Err(invalid("text", "Write what happened."));
    }
    up_to("text", &c.text, 2000)?;
    let rules: ReviewRules = rules_of(records, org).await?;
    let told = Told {
        origin: "team",
        stars: None,
        text: c.text.trim().to_owned(),
        name: c.name.trim().to_owned(),
        phone: c.phone.trim().to_owned(),
        email: String::new(),
        customer: None,
        link: None,
        review: None,
    };
    open(records, org, &place, told, &rules, who).await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    /// new, working, solved or closed; as it is when left out.
    pub status: Option<String>,
    /// Email of the one who takes care of it; empty for nobody.
    pub owner: Option<String>,
    /// YYYY-MM-DD.
    pub due: Option<String>,
    /// What was done, needed to solve or close it.
    pub outcome: Option<String>,
}

pub async fn change(
    records: &Records,
    org: &str,
    id: &str,
    c: &Change,
    who: &Actor,
) -> ApiResult<RecordView> {
    let was = must(records, org, "complaints", id).await?;
    let mut v = vals(json!({}));
    if let Some(o) = &c.outcome {
        up_to("outcome", o, 2000)?;
        v.insert("outcome".into(), json!(o.trim()));
    }
    if let Some(status) = &c.status {
        let over = ["solved", "closed"].contains(&status.as_str());
        if !over && !OPEN.contains(&status.as_str()) {
            return Err(invalid("status", "Choose from the list."));
        }
        let said = c.outcome.as_deref().unwrap_or_else(|| was.s("outcome"));
        if over && said.trim().is_empty() {
            return Err(invalid("outcome", "Write what was done."));
        }
        v.insert("status".into(), json!(status));
        let ended = match (over, was.s("solvedAt")) {
            (false, _) => json!(null),
            (true, "") => json!(stamp(now_ms())),
            (true, at) => json!(at),
        };
        v.insert("solvedAt".into(), ended);
    }
    if let Some(due) = &c.due {
        if !is_date(due) {
            return Err(invalid("due", "Write the day like 2026-12-24."));
        }
        v.insert("due".into(), json!(due));
        v.insert("reminded".into(), json!(false));
    }
    let taker = c
        .owner
        .as_deref()
        .map(str::trim)
        .filter(|o| *o != was.s("owner"));
    if let Some(email) = taker {
        owner(records, org, email).await?;
        v.insert("owner".into(), json!(email));
    }
    let after = patch(records, org, "complaints", id, &v, who).await?;
    if taker.is_some_and(|t| t != who.email) && OPEN.contains(&after.s("status")) {
        tell_owner(records, org, &after, "A complaint is yours now").await?;
    }
    Ok(after)
}

/// Tells owners once that a complaint is late.
pub async fn remind(records: &Records, org: &str, who: &Actor) -> ApiResult<()> {
    let today = local_text(records, org, now_ms()).await;
    let open = find(
        records,
        org,
        "complaints",
        json!({ "status": { "$in": OPEN } }),
    )
    .await?;
    let late = |c: &&RecordView| {
        c.s("due") < &today[..10] && !c.yes("reminded") && !c.s("owner").is_empty()
    };
    for c in open.iter().filter(late) {
        patch(
            records,
            org,
            "complaints",
            &c.id,
            &vals(json!({ "reminded": true })),
            who,
        )
        .await?;
        tell_owner(records, org, c, "A complaint is late").await?;
    }
    Ok(())
}
