//! Freelancers: the profile they keep themselves and their "I'm interested". A profile starts on the public page and
//! counts only after its owner opened the private link in the email and saved it; one nobody confirms goes by itself.
//! Taking it down deletes the profile, the links and every interest at once.

use super::setup::{self, Setup};
use super::{check_text, has_contact, partner, posts, read, refuse, words};
use crate::mail::Letter;
use crate::routes::portal_page;
use crate::rules::{Errors, is_web_link, now_millis, text};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::oid::ObjectId;
use mongodb::bson::{Bson, DateTime, Document, doc, to_bson};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::mcp::schemars;
use portal_engine::records::{RecordView, Records};
use portal_engine::seal::token;
use portal_engine::values::{is_email, stamp};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub const PEOPLE: &str = "_freelancers";
pub const LINKS: &str = "_freelancer_links";
pub const INTERESTS: &str = "_gig_interests";
const DAY_MS: i64 = 24 * 3_600_000;
/// Days a profile waits for its owner to confirm it.
const WAIT_DAYS: i64 = 7;
/// Days a private link works.
const LINK_DAYS: i64 = 180;
/// Links one person gets by email in a day: anyone can type any address into the form.
const LINKS_A_DAY: u64 = 3;
/// Gigs one person may show interest in within a day.
const INTERESTS_A_DAY: u64 = 40;
const PAGE: i64 = 25;
const NO_PERSON: &str = "Freelancer not found";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    #[serde(rename = "_id")]
    pub id: String,
    pub org: String,
    pub email: String,
    #[serde(flatten)]
    pub profile: Profile,
    pub confirmed: bool,
    pub blocked: bool,
    /// When they agreed to the consent text.
    pub consent_at: DateTime,
    pub created_at: DateTime,
    /// Set until the profile is confirmed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expire_at: Option<DateTime>,
}

/// What a freelancer says about themselves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Profile {
    pub name: String,
    pub phone: String,
    pub categories: Vec<String>,
    pub skills: Vec<String>,
    pub city: String,
    pub area: String,
    pub bio: String,
    pub portfolio_url: String,
    pub experience_years: f64,
    pub available: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: String::new(),
            phone: String::new(),
            categories: Vec::new(),
            skills: Vec::new(),
            city: String::new(),
            area: String::new(),
            bio: String::new(),
            portfolio_url: String::new(),
            experience_years: 0.0,
            available: true,
        }
    }
}

impl Profile {
    /// Trims and checks. A category `before` had stays allowed after it is switched off.
    pub fn settle(mut self, s: &Setup, before: &[String]) -> Result<Self, Errors> {
        for t in [
            &mut self.name,
            &mut self.phone,
            &mut self.city,
            &mut self.area,
            &mut self.bio,
            &mut self.portfolio_url,
        ] {
            *t = t.trim().to_owned();
        }
        self.categories = words(&self.categories);
        self.skills = words(&self.skills);
        let mut e = Errors::new();
        for (key, value, max) in [
            ("name", &self.name, 80),
            ("city", &self.city, 80),
            ("area", &self.area, 120),
            ("bio", &self.bio, 1000),
        ] {
            check_text(&mut e, key, value, max);
        }
        let mut say = |key: &str, message: &str| {
            e.entry(key.to_owned())
                .or_insert_with(|| message.to_owned());
        };
        if self.name.chars().count() < 2 {
            say("name", "Name is required");
        }
        if self.city.is_empty() {
            say("city", "City is required");
        }
        let digits = self.phone.chars().filter(char::is_ascii_digit).count();
        let typed = |c: char| c.is_ascii_digit() || "+ ()-".contains(c);
        if !(6..=15).contains(&digits) || !self.phone.chars().all(typed) || self.phone.len() > 24 {
            say("phone", "Enter a valid phone number");
        }
        let known = |id: &String| {
            s.category(id)
                .is_some_and(|c| c.active || before.contains(id))
        };
        if self.categories.is_empty() || !self.categories.iter().all(known) {
            say("categories", "Pick at least one category from the list");
        } else if self.categories.len() > 5 {
            say("categories", "Pick at most 5 categories");
        }
        if self.skills.is_empty() {
            say("skills", "Add at least one skill");
        } else if self.skills.len() > 15 || self.skills.iter().any(|x| x.chars().count() > 40) {
            say("skills", "Use at most 15 skills of 40 characters");
        } else if self.skills.iter().any(|x| has_contact(x)) {
            say("skills", super::NO_CONTACT);
        }
        let portfolio = &self.portfolio_url;
        if !portfolio.is_empty() && (portfolio.len() > 1000 || !is_web_link(portfolio)) {
            say("portfolioUrl", "Use a full link starting with https://");
        }
        let years = self.experience_years;
        if years.fract() != 0.0 || !(0.0..=60.0).contains(&years) {
            say("experienceYears", "Enter a whole number from 0 to 60");
        }
        if e.is_empty() { Ok(self) } else { Err(e) }
    }
}

fn people(records: &Records) -> Collection<Person> {
    records.db.collection(PEOPLE)
}

fn links(records: &Records) -> Collection<Document> {
    records.db.collection(LINKS)
}

fn shows(records: &Records) -> Collection<Document> {
    records.db.collection(INTERESTS)
}

fn ahead(days: i64) -> DateTime {
    DateTime::from_millis(now_millis() + days * DAY_MS)
}

/// The fields of a profile as the database keeps them, for `$set`.
fn kept(p: &Profile) -> ApiResult<Document> {
    match to_bson(p) {
        Ok(Bson::Document(d)) => Ok(d),
        Ok(_) => Err(refuse("This profile cannot be kept.")),
        Err(e) => Err(ApiError::internal(&e)),
    }
}

// ---- Joining ----

/// Keeps a new profile until its owner confirms it, and sends them the private link. Someone who is here already gets
/// a link to their own profile instead, and the page cannot tell the two apart.
pub async fn join(
    records: &Records,
    org: &str,
    s: &Setup,
    given: &Map<String, Value>,
) -> ApiResult<()> {
    let email = text(given, "email").unwrap_or_default().to_lowercase();
    let profile = read::<Profile>(given)?.settle(s, &[]);
    let agreed = given.get("consent") == Some(&Value::Bool(true));
    let mut e = profile.as_ref().err().cloned().unwrap_or_default();
    if !is_email(&email) {
        e.insert("email".into(), "Enter a valid email".into());
    }
    if !agreed {
        let help = "Agree to this to join".to_owned();
        e.insert("consent".into(), help);
    }
    let profile = match profile {
        Ok(p) if e.is_empty() => p,
        _ => return Err(ApiError::invalid(e)),
    };
    let now = DateTime::now();
    let new = Person {
        id: ObjectId::new().to_hex(),
        org: org.to_owned(),
        email: email.clone(),
        profile,
        confirmed: false,
        blocked: false,
        consent_at: now,
        created_at: now,
        expire_at: Some(ahead(WAIT_DAYS)),
    };
    if let Err(e) = people(records).insert_one(&new).await {
        if !e.to_string().contains("E11000") {
            return Err(e.into());
        }
        // The same person, or a first try that was never confirmed: then the newer words count.
        let waits = doc! { "org": org, "email": &email, "confirmed": false };
        let set = doc! { "$set": kept(&new.profile)? };
        people(records).update_one(waits, set).await?;
    }
    send_link(records, org, &email).await
}

/// Emails the private link of a profile. Says nothing when there is none: nobody may find out who is here.
pub async fn send_link(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    let mine = doc! { "org": org, "email": email.trim().to_lowercase(), "blocked": false };
    let Some(p) = people(records).find_one(mine).await? else {
        return Ok(());
    };
    let since = DateTime::from_millis(now_millis() - DAY_MS);
    let today = doc! { "person": &p.id, "at": { "$gte": since } };
    if links(records).count_documents(today).await? >= LINKS_A_DAY {
        return Ok(());
    }
    let secret = token(24);
    let row = doc! {
        "_id": token_hash(&secret), "org": org, "person": &p.id, "at": DateTime::now(), "expireAt": ahead(LINK_DAYS),
    };
    links(records).insert_one(row).await?;
    let line = if p.confirmed {
        "This link opens your freelancer profile. With it you can change the profile, answer gigs or take it down."
    } else {
        "Open your profile and save it once. Until then nobody sees it, and after a week it is deleted."
    };
    Letter {
        kind: "gig-alert",
        category: "transactional",
        subject: "Your freelancer profile".into(),
        name: p.profile.name,
        lines: vec![
            line.into(),
            "Keep this link to yourself: whoever has it can use your profile. If you did not ask for it, do nothing.".into(),
        ],
        // After the #, so that no server on the way writes it down.
        button: Some(("Open my profile", format!("{}#me={secret}", super::board::page_url(org)))),
        ..Letter::default()
    }
    .send_secret(records, org, &p.email)
    .await
}

// ---- With the private link ----

/// Whose link this is.
pub async fn holder(records: &Records, org: &str, secret: &str) -> ApiResult<Person> {
    let mine =
        doc! { "_id": token_hash(secret), "org": org, "expireAt": { "$gt": DateTime::now() } };
    let gone = || ApiError::not_found("This link does not work any more. Ask for a new one.");
    let link = links(records).find_one(mine).await?.ok_or_else(gone)?;
    let id = link.get_str("person").unwrap_or_default();
    let one = doc! { "_id": id, "org": org, "blocked": false };
    people(records).find_one(one).await?.ok_or_else(gone)
}

/// Their own profile, with the gigs they are interested in.
pub async fn mine(records: &Records, p: &Person) -> ApiResult<Value> {
    let gigs = gigs_of(records, &p.org, &p.id).await?;
    Ok(json!({
        "email": p.email, "profile": p.profile, "confirmed": p.confirmed, "interested": gigs,
    }))
}

/// Saves their profile; the first save also confirms it.
pub async fn save_mine(
    records: &Records,
    s: &Setup,
    p: &Person,
    given: &Map<String, Value>,
) -> ApiResult<Value> {
    let profile = read::<Profile>(given)?
        .settle(s, &p.profile.categories)
        .map_err(ApiError::invalid)?;
    let mut set = kept(&profile)?;
    set.insert("confirmed", true);
    let change = doc! { "$set": set, "$unset": { "expireAt": "" } };
    people(records)
        .update_one(doc! { "_id": &p.id, "org": &p.org }, change)
        .await?;
    let now = Person {
        profile,
        confirmed: true,
        ..p.clone()
    };
    mine(records, &now).await
}

/// One tap: "I'm interested", or not any more.
pub async fn show_interest(
    records: &Records,
    s: &Setup,
    p: &Person,
    gig: &str,
    message: &str,
    on: bool,
) -> ApiResult<()> {
    let org = &p.org;
    let g = posts::live(records, org, gig).await?;
    let id = token_hash(&format!("{org}:{gig}:{}", p.id));
    if !on {
        shows(records).delete_one(doc! { "_id": id }).await?;
        return partner::tell(records, org, &g, None).await;
    }
    if !p.confirmed {
        return Err(refuse("Save your profile first."));
    }
    if posts::standing(&g) != "open" || posts::is_over(&g.values, &records.today(org).await) {
        return Err(refuse("This gig is closed."));
    }
    let message = message.trim();
    let mut e = Errors::new();
    check_text(&mut e, "message", message, 500);
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    let since = DateTime::from_millis(now_millis() - DAY_MS);
    let today = doc! { "org": org, "person": &p.id, "at": { "$gte": since } };
    if shows(records).count_documents(today).await? >= INTERESTS_A_DAY {
        return Err(refuse("That is enough for today. Go on tomorrow."));
    }
    let row = doc! {
        "_id": id, "org": org, "gig": gig, "person": &p.id, "message": message, "at": DateTime::now(),
    };
    match shows(records).insert_one(row).await {
        Ok(_) => {}
        // A double tap: it counts and tells once.
        Err(e) if e.to_string().contains("E11000") => return Ok(()),
        Err(e) => return Err(e.into()),
    }
    partner::tell(records, org, &g, None).await?;
    // The interest is kept: an email that could not be queued changes nothing for them.
    let _ = alert(records, s, p, &g, message).await;
    Ok(())
}

async fn alert(
    records: &Records,
    s: &Setup,
    p: &Person,
    g: &RecordView,
    message: &str,
) -> ApiResult<()> {
    if s.alert_email.is_empty() {
        return Ok(());
    }
    let title = posts::title(g);
    Letter {
        kind: "gig-alert",
        category: "internal",
        subject: format!("{} is interested in {title}", p.profile.name),
        lines: vec![format!("A freelancer is interested in the gig {title}.")],
        quote: message.to_owned(),
        button: Some((
            "See who is interested",
            portal_page(&p.org, &format!("gigs?gig={}", g.id)),
        )),
        facts: vec![
            ("Name", p.profile.name.clone()),
            ("Skills", p.profile.skills.join(", ")),
            ("City", p.profile.city.clone()),
        ],
        ..Letter::default()
    }
    .send(records, &p.org, &s.alert_email, "visitor@website")
    .await
}

// ---- For the team ----

/// A freelancer as the team sees them in a list: never how to reach them.
fn seen(p: &Person, s: &Setup) -> Value {
    let f = &p.profile;
    let names: Vec<String> = f.categories.iter().map(|c| s.name_of(c)).collect();
    json!({
        "freelancer": p.id, "name": f.name, "categories": names, "skills": f.skills, "city": f.city, "area": f.area, "bio": f.bio,
        "portfolioUrl": f.portfolio_url, "experienceYears": f.experience_years, "available": f.available, "blocked": p.blocked,
        "joinedAt": stamp(p.created_at),
    })
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Wanted {
    /// Words of the name, the skills or the profile.
    q: String,
    /// A category's id, from get_gig_setup.
    category: String,
    city: String,
    /// true: only those who take work now.
    available: Option<bool>,
    /// From 1, 25 on each.
    page: Option<i64>,
}

/// The directory, newest first. The search never looks into contacts: whoever may not see them cannot guess them.
pub async fn directory(records: &Records, org: &str, w: &Wanted) -> ApiResult<Value> {
    let s = setup::load(records, org).await?;
    let mut only = doc! { "org": org, "confirmed": true };
    if !w.q.trim().is_empty() {
        let has = doc! { "$regex": regex::escape(w.q.trim()), "$options": "i" };
        let fields = ["name", "skills", "bio", "city", "area"];
        let any: Vec<Document> = fields.iter().map(|f| doc! { *f: &has }).collect();
        only.insert("$or", any);
    }
    if !w.category.is_empty() {
        only.insert("categories", &w.category);
    }
    if !w.city.trim().is_empty() {
        let city = format!("^{}$", regex::escape(w.city.trim()));
        only.insert("city", doc! { "$regex": city, "$options": "i" });
    }
    if let Some(free) = w.available {
        only.insert("available", free);
    }
    let table = people(records);
    let page = w.page.unwrap_or(1).clamp(1, 10_000);
    let total = table.count_documents(only.clone()).await?;
    let found = table
        .find(only)
        .sort(doc! { "createdAt": -1, "_id": 1 })
        .skip(u64::try_from((page - 1) * PAGE).unwrap_or(0))
        .limit(PAGE);
    let found: Vec<Person> = found.await?.try_collect().await?;
    let counts = counts(records, org, "person").await?;
    let items: Vec<Value> = found
        .iter()
        .map(|p| {
            let mut out = seen(p, &s);
            out["interests"] = json!(counts.get(&p.id).copied().unwrap_or(0));
            out
        })
        .collect();
    let here = doc! { "org": org, "confirmed": true };
    let mut cities = table.distinct("city", here).await?;
    cities.sort_by_key(|c| c.as_str().unwrap_or_default().to_lowercase());
    Ok(json!({
        "items": items, "total": total, "page": page, "pageSize": PAGE, "cities": cities.iter().filter_map(Bson::as_str).collect::<Vec<_>>(),
    }))
}

/// Who is interested in a gig, the newest first, with what they wrote. Blocked people are left out.
pub async fn interested(records: &Records, org: &str, gig: &str) -> ApiResult<Vec<Value>> {
    let s = setup::load(records, org).await?;
    let table = shows(records);
    let rows = table
        .find(doc! { "org": org, "gig": gig })
        .sort(doc! { "at": -1 })
        .limit(500);
    let rows: Vec<Document> = rows.await?.try_collect().await?;
    let of = |d: &Document, key: &str| d.get_str(key).unwrap_or_default().to_owned();
    let ids: Vec<String> = rows.iter().map(|r| of(r, "person")).collect();
    let theirs = doc! { "org": org, "_id": { "$in": ids }, "blocked": false };
    let who: Vec<Person> = people(records).find(theirs).await?.try_collect().await?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let person = of(r, "person");
            let mut out = seen(who.iter().find(|p| p.id == person)?, &s);
            out["id"] = json!(of(r, "_id"));
            out["message"] = json!(of(r, "message"));
            out["at"] = json!(r.get_datetime("at").ok().map(|at| stamp(*at)));
            Some(out)
        })
        .collect())
}

/// How many interests each `gig` or `person` of the organization has.
pub async fn counts(records: &Records, org: &str, by: &str) -> ApiResult<HashMap<String, i64>> {
    let steps = vec![
        doc! { "$match": { "org": org } },
        doc! { "$group": { "_id": format!("${by}"), "n": { "$sum": 1_i64 } } },
    ];
    let rows: Vec<Document> = shows(records).aggregate(steps).await?.try_collect().await?;
    let row = |d: &Document| Some((d.get_str("_id").ok()?.to_owned(), d.get_i64("n").ok()?));
    Ok(rows.iter().filter_map(row).collect())
}

pub async fn how_many(records: &Records, org: &str) -> ApiResult<u64> {
    let here = doc! { "org": org, "confirmed": true, "blocked": false };
    Ok(people(records).count_documents(here).await?)
}

/// Does a profile name this category?
pub async fn takes(records: &Records, org: &str, category: &str) -> ApiResult<bool> {
    let one = doc! { "org": org, "categories": category };
    Ok(people(records).find_one(one).await?.is_some())
}

pub async fn get(records: &Records, org: &str, id: &str) -> ApiResult<Person> {
    let one = doc! { "_id": id, "org": org, "confirmed": true };
    let found = people(records).find_one(one).await?;
    found.ok_or_else(|| ApiError::not_found(NO_PERSON))
}

/// The freelancer behind one interest in `gig`.
pub async fn behind(records: &Records, org: &str, gig: &str, interest: &str) -> ApiResult<Person> {
    let one = doc! { "_id": interest, "org": org, "gig": gig };
    let row = shows(records).find_one(one).await?;
    let person = row.as_ref().and_then(|r| r.get_str("person").ok());
    get(records, org, person.unwrap_or_default()).await
}

/// Blocked: out of every list, their links stop, and their address cannot join again.
pub async fn block(records: &Records, org: &str, id: &str, blocked: bool) -> ApiResult<()> {
    get(records, org, id).await?;
    let set = doc! { "$set": { "blocked": blocked } };
    people(records)
        .update_one(doc! { "_id": id, "org": org }, set)
        .await?;
    tell_posters(records, org, gigs_of(records, org, id).await?).await
}

/// The gigs somebody is interested in.
async fn gigs_of(records: &Records, org: &str, person: &str) -> ApiResult<Vec<String>> {
    let theirs = doc! { "org": org, "person": person };
    let rows: Vec<Document> = shows(records).find(theirs).await?.try_collect().await?;
    let gig = |r: &Document| r.get_str("gig").ok().map(str::to_owned);
    Ok(rows.iter().filter_map(gig).collect())
}

/// Who is interested in these gigs changed: the partners who posted them hear it.
async fn tell_posters(records: &Records, org: &str, gigs: Vec<String>) -> ApiResult<()> {
    for gig in gigs {
        if let Some(g) = records.get(org, posts::GIGS, &gig).await? {
            partner::tell(records, org, &g, None).await?;
        }
    }
    Ok(())
}

/// Takes a profile down, with its links and its interests. The log of who saw the contact stays, without the name.
pub async fn forget(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    let gone = people(records)
        .delete_one(doc! { "_id": id, "org": org })
        .await?;
    if gone.deleted_count == 0 {
        return Err(ApiError::not_found(NO_PERSON));
    }
    let theirs = doc! { "org": org, "person": id };
    links(records).delete_many(theirs.clone()).await?;
    let gigs = gigs_of(records, org, id).await?;
    shows(records).delete_many(theirs).await?;
    super::reveal::unname(records, org, id).await?;
    tell_posters(records, org, gigs).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gigs::setup::Category;

    #[test]
    fn a_profile_says_what_is_wrong_with_it() {
        let photo = Category {
            id: "photo".into(),
            name: "Photo".into(),
            active: false,
            ..Category::default()
        };
        let s = Setup {
            categories: vec![photo],
            ..Setup::default()
        };
        let had = ["photo".to_owned()];
        let good = json!({ "name": "Asha Rao", "phone": "+91 98765 43210", "categories": ["photo"], "skills": ["Photographer", " photographer "], "city": "Pune" });
        let with = |extra: Value| {
            let mut v = good.as_object().unwrap().clone();
            v.extend(extra.as_object().unwrap().clone());
            read::<Profile>(&v).unwrap()
        };
        let kept = with(json!({})).settle(&s, &had).unwrap();
        assert_eq!(kept.skills, ["Photographer"]);
        assert!(kept.available);
        for (wrong, key) in [
            (json!({ "name": "A" }), "name"),
            (json!({ "bio": "Call 98765 43210" }), "bio"),
            (json!({ "city": "" }), "city"),
            (json!({ "phone": "12" }), "phone"),
            (json!({ "phone": "call 9876543" }), "phone"),
            (json!({ "categories": [] }), "categories"),
            (
                json!({ "categories": ["photo", "a", "b", "c", "d", "e"] }),
                "categories",
            ),
            (json!({ "skills": [] }), "skills"),
            (json!({ "skills": ["x".repeat(41)] }), "skills"),
            (json!({ "skills": ["asha@x.co"] }), "skills"),
            (json!({ "portfolioUrl": "my site" }), "portfolioUrl"),
            (json!({ "experienceYears": 61 }), "experienceYears"),
        ] {
            let e = with(wrong).settle(&s, &had).unwrap_err();
            assert!(e.contains_key(key), "{key}: {e:?}");
        }
        // Nobody new takes a category that is switched off.
        let e = with(json!({})).settle(&s, &[]).unwrap_err();
        assert!(e.contains_key("categories"));
        let many = Setup {
            categories: "abcdef"
                .chars()
                .map(|c| Category {
                    id: c.into(),
                    ..Category::default()
                })
                .collect(),
            ..Setup::default()
        };
        let all = json!({ "categories": ["a", "b", "c", "d", "e", "f"] });
        assert!(with(all).settle(&many, &[]).unwrap_err()["categories"].contains("at most"));
    }
}
