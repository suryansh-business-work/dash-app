//! The gigs themselves: what one must say, its standing, and what the team does with it.

use super::setup::{self, Setup};
use super::{check_text, partner, people, read, refuse, words};
use crate::routes::{merge, view};
use crate::rules::{Errors, text};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::is_date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub const GIGS: &str = "gigs";
const NO_GIG: &str = "Gig not found";
const BUDGET_MAX: f64 = 1_000_000_000.0;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Gig {
    pub title: String,
    pub description: String,
    pub category: String,
    pub roles: Vec<String>,
    pub work_start: String,
    pub work_end: String,
    pub city: String,
    pub area: String,
    pub place: String,
    pub budget: Option<f64>,
    pub budget_per: String,
    pub openings: f64,
}

impl Default for Gig {
    fn default() -> Self {
        Self {
            title: String::new(),
            description: String::new(),
            category: String::new(),
            roles: Vec::new(),
            work_start: String::new(),
            work_end: String::new(),
            city: String::new(),
            area: String::new(),
            place: String::new(),
            budget: None,
            budget_per: "gig".into(),
            openings: 1.0,
        }
    }
}

impl Gig {
    /// Trims and checks it against the setup. What `before` had stays allowed after a category or role is switched off.
    pub fn settle(mut self, s: &Setup, before: Option<&Self>) -> ApiResult<Map<String, Value>> {
        for t in [
            &mut self.title,
            &mut self.description,
            &mut self.category,
            &mut self.city,
            &mut self.area,
            &mut self.place,
            &mut self.work_start,
            &mut self.work_end,
        ] {
            *t = t.trim().to_owned();
        }
        self.roles = words(&self.roles);
        let mut e = Errors::new();
        for (key, value, max) in [
            ("title", &self.title, 120),
            ("description", &self.description, 2000),
            ("city", &self.city, 80),
            ("area", &self.area, 120),
            ("place", &self.place, 160),
        ] {
            check_text(&mut e, key, value, max);
        }
        if self.title.chars().count() < 3 {
            e.insert("title".into(), "Say what the work is".into());
        }
        if self.city.is_empty() {
            e.insert("city".into(), "City is required".into());
        }
        self.check_roles(s, before, &mut e);
        self.check_days(&mut e);
        if self
            .budget
            .is_some_and(|b| !(0.0..=BUDGET_MAX).contains(&b))
        {
            e.insert("budget".into(), "Enter an amount of 0 or more".into());
        }
        if !["gig", "day", "hour"].contains(&self.budget_per.as_str()) {
            e.insert("budgetPer".into(), "Choose one of the options".into());
        }
        if self.openings.fract() != 0.0 || !(1.0..=1000.0).contains(&self.openings) {
            let help = "Enter a whole number from 1 to 1000";
            e.insert("openings".into(), help.into());
        }
        if !e.is_empty() {
            return Err(ApiError::invalid(e));
        }
        let mut out = json!(self).as_object().cloned().unwrap_or_default();
        // A day that is not set is nothing, not an empty text.
        for v in out.values_mut().filter(|v| *v == "") {
            *v = Value::Null;
        }
        Ok(out)
    }

    fn check_roles(&self, s: &Setup, before: Option<&Self>, e: &mut Errors) {
        let kept = before.filter(|b| b.category == self.category);
        let Some(c) = s
            .category(&self.category)
            .filter(|c| c.active || kept.is_some())
        else {
            e.insert("category".into(), "Choose a category".into());
            return;
        };
        let known = |r: &String| c.roles.contains(r) || kept.is_some_and(|b| b.roles.contains(r));
        let wrong = if self.roles.is_empty() && !c.roles.is_empty() {
            "Pick at least one role"
        } else if self.roles.len() > 10 {
            "Pick at most 10 roles"
        } else if !self.roles.iter().all(known) {
            "Pick roles of the category"
        } else {
            return;
        };
        e.insert("roles".into(), wrong.into());
    }

    fn check_days(&self, e: &mut Errors) {
        for (key, day) in [("workStart", &self.work_start), ("workEnd", &self.work_end)] {
            if !day.is_empty() && !is_date(day) {
                e.insert(key.into(), "Enter a date".into());
            }
        }
        if self.work_end.is_empty() || e.contains_key("workEnd") {
            return;
        }
        if self.work_start.is_empty() {
            e.insert("workStart".into(), "Enter the first day too".into());
        } else if self.work_end < self.work_start {
            let help = "The last day is before the first";
            e.insert("workEnd".into(), help.into());
        }
    }
}

pub async fn live(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    crate::routes::live(records, org, GIGS, id, NO_GIG).await
}

pub fn standing(g: &RecordView) -> String {
    text(&g.values, "status").unwrap_or_default()
}

pub fn title(g: &RecordView) -> String {
    text(&g.values, "title").unwrap_or_default()
}

/// The last day of work is over: nobody can take it any more.
pub fn is_over(values: &Map<String, Value>, today: &str) -> bool {
    text(values, "workEnd")
        .or_else(|| text(values, "workStart"))
        .is_some_and(|day| day.as_str() < today)
}

/// Every gig for the team, newest first, and the numbers above them.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let s = setup::load(records, org).await?;
    let today = records.today(org).await;
    let interests = people::counts(records, org, "gig").await?;
    let mut all = records.all(org, GIGS, &Map::new()).await?;
    all.reverse();
    let count = |status: &str| all.iter().filter(|g| standing(g) == status).count();
    // Every partner counts once, and the team once if it posted anything.
    let posters: HashSet<String> = all
        .iter()
        .map(|g| text(&g.values, "poster").unwrap_or_default())
        .collect();
    let numbers = json!({
        "total": all.len(), "open": count("open"), "closed": count("closed"), "review": count("review"),
        "interests": interests.values().sum::<i64>(), "freelancers": people::how_many(records, org).await?,
        "posters": posters.len(), "categories": s.offered().len(),
    });
    let rows: Vec<Value> = all
        .iter()
        .map(|g| {
            json!({
                "gig": view(g), "categoryName": s.name_of(&text(&g.values, "category").unwrap_or_default()),
                "over": is_over(&g.values, &today), "interests": interests.get(&g.id).copied().unwrap_or(0),
            })
        })
        .collect();
    Ok(json!({ "rows": rows, "numbers": numbers }))
}

/// Saves the team's gig: a new one without `id`. Fields that are left out stay as they are.
pub async fn save(
    records: &Records,
    org: &str,
    id: Option<&str>,
    given: &Map<String, Value>,
    version: Option<i64>,
    by: &str,
) -> ApiResult<Value> {
    let s = setup::load(records, org).await?;
    let saved = match id {
        None => {
            let mut values = read::<Gig>(given)?.settle(&s, None)?;
            values.insert("status".into(), json!("open"));
            values.insert("postedBy".into(), json!("team"));
            let by = Actor::person(by);
            records.create(org, GIGS, &values, None, &by).await?
        }
        Some(id) => {
            let mut now = live(records, org, id).await?;
            now.version = version.unwrap_or(now.version);
            change(records, org, &now, given, &s, by).await?
        }
    };
    partner::tell(records, org, &saved, None).await?;
    Ok(view(&saved))
}

/// Puts `given` over a gig. Its standing and who posted it are not fields of the form.
pub async fn change(
    records: &Records,
    org: &str,
    now: &RecordView,
    given: &Map<String, Value>,
    s: &Setup,
    by: &str,
) -> ApiResult<RecordView> {
    let before: Gig = read(&now.values)?;
    let mut whole = now.values.clone();
    whole.extend(given.clone());
    let mut values = now.values.clone();
    values.extend(read::<Gig>(&whole)?.settle(s, Some(&before))?);
    let by = Actor::person(by);
    let done = records.update(org, GIGS, &now.id, &values, now.version, &by);
    match done.await? {
        Outcome::Done(v) => Ok(v),
        Outcome::Conflict(c) => Err(ApiError::conflict(view(&c))),
        Outcome::NotFound => Err(ApiError::not_found(NO_GIG)),
    }
}

/// Closes a gig, opens it again, or decides about a partner's.
pub async fn set_status(
    records: &Records,
    org: &str,
    id: &str,
    status: &str,
    note: &str,
    by: &str,
) -> ApiResult<Value> {
    let was = standing(&live(records, org, id).await?);
    let note = note.trim();
    match status {
        "open" => {}
        "closed" if was == "open" => {}
        "closed" => return Err(refuse("Only an open gig can be closed.")),
        "rejected" if was != "review" => {
            return Err(refuse("Only a gig that waits for review can be refused."));
        }
        "rejected" if !(3..=1000).contains(&note.chars().count()) => {
            let help = "Tell the partner why, in 3 to 1000 characters";
            let why = [("note".to_owned(), help.to_owned())];
            return Err(ApiError::invalid(why.into()));
        }
        "rejected" => {}
        _ => return Err(refuse("A gig is open, closed or rejected.")),
    }
    let mut set = Map::new();
    set.insert("status".into(), json!(status));
    let why = (status == "rejected").then_some(note);
    set.insert("reviewNote".into(), json!(why));
    let saved = merge(records, org, GIGS, id, set, by).await?;
    partner::tell(records, org, &saved, None).await?;
    Ok(view(&saved))
}

/// Deletes a gig with the interest people showed in it and the contact of who posted it.
pub async fn delete(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<()> {
    let gone = live(records, org, id).await?;
    let by = Actor::person(by);
    records.set_deleted(org, GIGS, id, true, None, &by).await?;
    partner::tell(records, org, &gone, Some("deleted")).await?;
    for table in [people::INTERESTS, partner::POSTERS] {
        let rows = records.db.collection::<Document>(table);
        rows.delete_many(doc! { "org": org, "gig": id }).await?;
    }
    Ok(())
}

/// The fields everyone may read of a gig: never who posted it nor how to reach them.
const SHOWN: [&str; 12] = [
    "title",
    "description",
    "category",
    "roles",
    "workStart",
    "workEnd",
    "city",
    "area",
    "place",
    "budget",
    "budgetPer",
    "openings",
];

pub fn public(g: &RecordView, s: &Setup) -> Value {
    let mut out = json!({
        "id": g.id, "categoryName": s.name_of(&text(&g.values, "category").unwrap_or_default()), "postedAt": g.created_at,
    });
    for key in SHOWN {
        out[key] = g.values.get(key).cloned().unwrap_or(Value::Null);
    }
    out
}

/// The open gigs of the board, newest first.
pub async fn open(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let today = records.today(org).await;
    let mut only = Map::new();
    only.insert("status".into(), json!("open"));
    let mut all = records.all(org, GIGS, &only).await?;
    all.retain(|g| !is_over(&g.values, &today));
    all.reverse();
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gigs::setup::Category;

    fn photo() -> Setup {
        let photo = Category {
            id: "photo".into(),
            name: "Photo".into(),
            roles: vec!["Photographer".into(), "Editor".into()],
            ..Category::default()
        };
        let off = Category {
            id: "old".into(),
            name: "Old".into(),
            active: false,
            ..Category::default()
        };
        Setup {
            categories: vec![photo, off],
            ..Setup::default()
        }
    }

    fn gig(extra: &Value) -> Gig {
        let mut v = json!({ "title": "Shoot our fair", "category": "photo", "roles": ["Photographer"], "city": "Pune" });
        let v = v.as_object_mut().unwrap();
        v.extend(extra.as_object().unwrap().clone());
        read(v).unwrap()
    }

    #[test]
    fn a_gig_says_what_is_wrong_with_it() {
        let s = photo();
        let good = json!({ "workStart": "2026-12-20", "workEnd": "2026-12-21", "budget": 5000 });
        let kept = gig(&good).settle(&s, None).unwrap();
        assert_eq!(kept["budget"], 5000.0);
        assert_eq!(kept["area"], Value::Null);
        let many: Vec<String> = (0..11).map(|n| n.to_string()).collect();
        for (wrong, key) in [
            (json!({ "title": "x" }), "title"),
            (json!({ "title": "Call 98765 43210 now" }), "title"),
            (
                json!({ "description": "Write to asha@acme.com" }),
                "description",
            ),
            (json!({ "description": "x".repeat(2001) }), "description"),
            (json!({ "city": " " }), "city"),
            (json!({ "category": "old" }), "category"),
            (json!({ "category": "" }), "category"),
            (json!({ "roles": [] }), "roles"),
            (json!({ "roles": ["Cook"] }), "roles"),
            (json!({ "roles": many }), "roles"),
            (json!({ "workStart": "2026-02-30" }), "workStart"),
            (json!({ "workEnd": "2026-12-20" }), "workStart"),
            (
                json!({ "workStart": "2026-12-20", "workEnd": "2026-12-19" }),
                "workEnd",
            ),
            (json!({ "budget": -1 }), "budget"),
            (json!({ "budgetPer": "year" }), "budgetPer"),
            (json!({ "openings": 1.5 }), "openings"),
        ] {
            let e = gig(&wrong).settle(&s, None).unwrap_err();
            let said = format!("{e:?}");
            assert!(said.contains(key), "{wrong}: {said}");
        }
        // What it had stays, though the category and the role are gone now.
        let old = gig(&json!({ "category": "old", "roles": ["Cook"] }));
        assert!(old.clone().settle(&s, None).is_err());
        assert!(old.clone().settle(&s, Some(&old)).is_ok());
        assert!(read::<Gig>(json!({ "openings": "many" }).as_object().unwrap()).is_err());
    }

    #[test]
    fn a_gig_is_over_after_its_last_day() {
        let over = |v: Value| is_over(v.as_object().unwrap(), "2026-12-19");
        assert!(over(json!({ "workStart": "2026-12-18" })));
        assert!(!over(
            json!({ "workStart": "2026-12-18", "workEnd": "2026-12-19" })
        ));
        assert!(!over(json!({})));
    }
}
