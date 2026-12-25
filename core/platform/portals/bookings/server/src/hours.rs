//! Opening hours: of the organization, of a place, and of each person, room and piece of equipment. A week, and days
//! that differ from it (a late evening, a day off). Hours are kept as the clock shows them, so they do not move when
//! the clocks change.

use crate::cx::{Cx, HOUR, bad, bson_of, read};
use crate::zone::{Zone, minutes};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::calendar::{add_days, weekday};
use portal_engine::error::ApiResult;
use portal_engine::values::is_date;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const COLL: &str = "_hours";
/// Whose hours are used where a place or person has none of its own.
pub const COMMON: &str = "common";

/// From and until when, as `09:30`; `24:00` is the end of the day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Span {
    /// Start, such as 09:30.
    pub from: String,
    /// End, such as 17:00 or 24:00.
    pub until: String,
}

/// A day that is not like its weekday.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Special {
    /// The day, such as 2027-03-28.
    pub date: String,
    /// The hours of that day; none means closed or away.
    #[serde(default)]
    pub spans: Vec<Span>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hours {
    /// Seven days, Sunday first.
    pub week: Vec<Vec<Span>>,
    #[serde(default)]
    pub days: Vec<Special>,
}

impl Default for Hours {
    /// Nine to five from Monday to Friday, until somebody says otherwise.
    fn default() -> Self {
        let office = || {
            vec![Span {
                from: "09:00".into(),
                until: "17:00".into(),
            }]
        };
        let week = (0..7).map(|d| {
            if (1..=5).contains(&d) {
                office()
            } else {
                Vec::new()
            }
        });
        Self {
            week: week.collect(),
            days: Vec::new(),
        }
    }
}

type Stretch = (i64, i64);

fn stretch(s: &Span) -> Option<Stretch> {
    let (from, until) = (minutes(&s.from)?, minutes(&s.until)?);
    (from < until).then_some((from, until))
}

fn check_day(field: &str, spans: &mut [Span]) -> ApiResult<()> {
    spans.sort_by(|a, b| a.from.cmp(&b.from));
    let mut free = 0;
    for s in spans.iter() {
        let Some((from, until)) = stretch(s) else {
            return Err(bad(
                field,
                "Use times like 09:30, the start before the end.",
            ));
        };
        if from < free {
            return Err(bad(field, "These hours overlap."));
        }
        free = until;
    }
    if spans.len() > 8 {
        return Err(bad(field, "Use at most 8 parts in a day."));
    }
    Ok(())
}

impl Hours {
    pub fn checked(mut self) -> ApiResult<Self> {
        if self.week.len() != 7 {
            return Err(bad("week", "Give the hours of seven days, Sunday first."));
        }
        for (i, day) in self.week.iter_mut().enumerate() {
            check_day(&format!("week.{i}"), day)?;
        }
        self.days.sort_by(|a, b| a.date.cmp(&b.date));
        if self.days.len() > 400 {
            return Err(bad("days", "Use at most 400 special days."));
        }
        for i in 0..self.days.len() {
            let field = format!("days.{i}");
            if !is_date(&self.days[i].date) {
                return Err(bad(&field, "Use a date like 2026-12-31."));
            }
            if i > 0 && self.days[i - 1].date == self.days[i].date {
                return Err(bad(&field, "This day is there twice."));
            }
            check_day(&field, &mut self.days[i].spans)?;
        }
        Ok(self)
    }

    /// The hours its weekday always has.
    pub fn usual(&self, day: &str) -> Vec<Span> {
        let usual = weekday(day).and_then(|w| self.week.get(usize::try_from(w).ok()?));
        usual.cloned().unwrap_or_default()
    }

    /// The hours of one day in minutes.
    pub fn of(&self, day: &str) -> Vec<Stretch> {
        let special = self.days.iter().find(|d| d.date == day);
        let spans = special.map_or_else(|| self.usual(day), |d| d.spans.clone());
        spans.iter().filter_map(stretch).collect()
    }
}

/// When it is open from the day before `from` to the day after `until`, as moments; stretches that touch (an evening
/// that goes on after midnight) are one.
pub fn open(
    hours: &Hours,
    zone: &Zone,
    from: &str,
    until: &str,
    closed: &dyn Fn(&str) -> bool,
) -> Vec<Stretch> {
    let mut out: Vec<Stretch> = Vec::new();
    let (mut day, last) = (add_days(from, -1), add_days(until, 1));
    while day <= last {
        if !closed(&day) {
            for (a, b) in hours.of(&day) {
                let (a, b) = (zone.at(&day, a), zone.at(&day, b));
                match out.last_mut() {
                    Some(prev) if prev.1 >= a => prev.1 = prev.1.max(b),
                    _ if b > a => out.push((a, b)),
                    _ => {}
                }
            }
        }
        day = add_days(&day, 1);
    }
    out
}

/// What two lists of stretches share.
pub fn both(a: &[Stretch], b: &[Stretch]) -> Vec<Stretch> {
    let pairs = a
        .iter()
        .flat_map(|x| b.iter().map(move |y| (x.0.max(y.0), x.1.min(y.1))));
    pairs.filter(|(from, until)| from < until).collect()
}

/// The hours of everyone who has their own, by owner.
pub async fn all(cx: Cx<'_>) -> ApiResult<HashMap<String, Hours>> {
    let rows = cx.coll(COLL).find(doc! { "orgId": cx.org }).await?;
    let rows: Vec<Document> = rows.try_collect().await?;
    let mut out = HashMap::new();
    for row in rows {
        let owner = row.get_str("owner").unwrap_or_default().to_owned();
        out.insert(
            owner,
            read(row.get_document("hours").unwrap_or(&Document::new()))?,
        );
    }
    Ok(out)
}

/// Keeps `hours` for `owner`; `None` takes them away, so the place's or the common ones count again.
pub async fn keep(cx: Cx<'_>, owner: &str, hours: Option<Hours>) -> ApiResult<()> {
    let id = doc! { "_id": format!("{}/{owner}", cx.org) };
    let Some(hours) = hours else {
        cx.coll(COLL).delete_one(id).await?;
        return Ok(());
    };
    let set = doc! { "orgId": cx.org, "owner": owner, "hours": bson_of(&hours.checked()?)? };
    let coll = cx.coll(COLL);
    coll.update_one(id, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

/// How long open stretches are in hours.
#[allow(clippy::cast_precision_loss)]
pub fn length(stretches: &[Stretch]) -> f64 {
    stretches.iter().map(|(a, b)| (b - a) as f64).sum::<f64>() / HOUR as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(from: &str, until: &str) -> Span {
        Span {
            from: from.into(),
            until: until.into(),
        }
    }

    #[test]
    fn a_special_day_replaces_its_weekday() {
        let mut h = Hours::default();
        assert_eq!(h.of("2027-01-04"), [(540, 1020)], "a Monday");
        assert!(h.of("2027-01-03").is_empty(), "a Sunday");
        h.days = vec![
            Special {
                date: "2027-01-04".into(),
                spans: vec![],
                note: "Away".into(),
            },
            Special {
                date: "2027-01-03".into(),
                spans: vec![span("10:00", "12:00")],
                note: String::new(),
            },
        ];
        let h = h.checked().unwrap();
        assert_eq!(h.days[0].date, "2027-01-03", "sorted");
        assert!(h.of("2027-01-04").is_empty());
        assert_eq!(h.of("2027-01-03"), [(600, 720)]);
    }

    #[test]
    fn refuses_hours_that_make_no_sense() {
        let with = |spans: Vec<Span>| {
            let mut h = Hours::default();
            h.week[1] = spans;
            h.checked()
                .map_err(|e| e.extra.unwrap().1["week.1"].to_string())
        };
        assert!(with(vec![span("14:00", "18:00"), span("09:00", "12:00")]).is_ok());
        assert!(
            with(vec![span("18:00", "09:00")])
                .unwrap_err()
                .contains("start before")
        );
        assert!(
            with(vec![span("09:00", "12:00"), span("11:00", "13:00")])
                .unwrap_err()
                .contains("overlap")
        );
        let many = (0..9)
            .map(|i| span(&format!("0{i}:00"), &format!("0{i}:30")))
            .collect();
        assert!(with(many).unwrap_err().contains("at most 8"));
        let week = Hours {
            week: vec![],
            days: vec![],
        };
        assert!(week.checked().is_err());
        let day = |date: &str| Special {
            date: date.into(),
            spans: vec![],
            note: String::new(),
        };
        let days = |days| {
            Hours {
                days,
                ..Hours::default()
            }
            .checked()
        };
        assert!(days(vec![day("soon")]).is_err());
        assert!(days(vec![day("2027-01-04"), day("2027-01-04")]).is_err());
        assert!(days(vec![day("2027-01-04"); 401]).is_err());
    }

    #[test]
    fn shares_what_both_are_open() {
        assert_eq!(both(&[(0, 10), (20, 30)], &[(5, 25)]), [(5, 10), (20, 25)]);
        assert!(both(&[(0, 5)], &[(5, 9)]).is_empty());
        assert!((length(&[(0, HOUR), (0, HOUR / 2)]) - 1.5).abs() < 1e-9);
    }
}
