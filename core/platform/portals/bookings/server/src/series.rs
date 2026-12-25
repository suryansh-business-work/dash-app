//! Events that repeat: the same event every few days, weeks or months. The clock on the wall stays the same when the
//! clocks change. Events are added some weeks ahead, each one a normal event that can be changed or called off alone.

use crate::change;
use crate::cx::{Cx, Read, Rec, Tx, bad, now, taken, values};
use crate::events::{self, Plan};
use crate::setup::Setup;
use crate::slots::weekday_key;
use crate::zone::minutes;
use mongodb::bson::doc;
use portal_engine::calendar::{add_days, calendar_days, shift_month};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::values::is_date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MODULE: &str = "series";
/// At most this many events are added in one go.
const MOST: usize = 120;

/// When it repeats.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// day, week or month.
    pub every: String,
    /// Every how many days, weeks or months.
    pub interval: i64,
    /// For weekly events: mon, tue, wed, thu, fri, sat, sun. None means the weekday of the first one.
    #[serde(default)]
    pub weekdays: Vec<String>,
    /// The last day it may be on, such as 2027-12-31; empty for no end.
    #[serde(default)]
    pub until: String,
}

impl Rule {
    fn checked(&self, first: &str) -> ApiResult<()> {
        if !["day", "week", "month"].contains(&self.every.as_str()) {
            return Err(bad("every", "Choose one of the options."));
        }
        if !(1..=52).contains(&self.interval) {
            return Err(bad("interval", "Use a whole number from 1 to 52."));
        }
        if !self.until.is_empty() && (!is_date(&self.until) || self.until.as_str() < first) {
            return Err(bad("until", "Use a day after the first one."));
        }
        let days = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
        if !self.weekdays.iter().all(|d| days.contains(&d.as_str())) {
            return Err(bad("weekdays", "Choose from the options."));
        }
        Ok(())
    }

    /// Is `day` one of its days, counted from `first`?
    fn on(&self, first: &str, day: &str) -> bool {
        let gone = calendar_days(first, day) - 1;
        match self.every.as_str() {
            "day" => gone % self.interval == 0,
            "week" => {
                // Weeks are counted from the Monday of the first one.
                let monday = |d: &str| {
                    (0..7)
                        .map(|i| add_days(d, -i))
                        .find(|x| weekday_key(x) == "mon")
                        .unwrap_or_default()
                };
                let weeks = (calendar_days(&monday(first), day) - 1) / 7;
                let usual = vec![weekday_key(first).to_owned()];
                let days = if self.weekdays.is_empty() {
                    &usual
                } else {
                    &self.weekdays
                };
                weeks % self.interval == 0 && days.iter().any(|d| d == weekday_key(day))
            }
            // The 31st is skipped in months without one.
            _ => {
                let months = (0..1200).step_by(usize::try_from(self.interval).unwrap_or(1));
                let here = months
                    .map(|n| shift_month(&first[..7], n))
                    .take_while(|m| m.as_str() <= &day[..7]);
                day[7..] == first[7..] && here.last().as_deref() == Some(&day[..7])
            }
        }
    }

    /// Its days after `after` up to `last`.
    pub fn days(&self, first: &str, after: &str, last: &str) -> Vec<String> {
        let last = if self.until.is_empty() || self.until.as_str() > last {
            last
        } else {
            &self.until
        };
        let mut day = if after < first {
            first.to_owned()
        } else {
            add_days(after, 1)
        };
        let mut out = Vec::new();
        while day.as_str() <= last && out.len() < MOST {
            if self.on(first, &day) {
                out.push(day.clone());
            }
            day = add_days(&day, 1);
        }
        out
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Detail {
    pub plan: Option<Plan>,
    pub rule: Option<Rule>,
    /// Open each event for booking as it is added.
    pub publish: bool,
    /// Days that could not be added, and why.
    pub skipped: Vec<String>,
}

/// Dates that repeat cannot all have the same page.
fn one_page(plan: &Plan) -> ApiResult<()> {
    if plan.link_name.is_empty() {
        return Ok(());
    }
    Err(bad(
        "linkName",
        "Give each date its own link name, not all of them.",
    ))
}

pub async fn create(
    cx: Cx<'_>,
    setup: &Setup,
    plan: &Plan,
    rule: &Rule,
    publish: bool,
) -> ApiResult<Rec> {
    let first = plan.start.get(..10).filter(|d| is_date(d));
    let first = first.ok_or_else(|| bad("start", "Use a date and time like 2027-03-28T18:30."))?;
    if plan.start.get(11..16).and_then(minutes).is_none() {
        return Err(bad("start", "Use a date and time like 2027-03-28T18:30."));
    }
    rule.checked(first)?;
    one_page(plan)?;
    // Every date has the same ticket types under the same ids.
    let plan = &plan.ready(&[])?;
    let v = values(json!({
        "title": plan.title, "every": rule.every, "interval": rule.interval, "weekdays": rule.weekdays, "from": first,
        "until": rule.until, "made": 0, "active": true,
    }));
    let detail = Detail {
        plan: Some(plan.clone()),
        rule: Some(rule.clone()),
        publish,
        skipped: Vec::new(),
    };
    let rec = change!(cx, |tx| tx.new_rec(MODULE, &v, &detail).await)?;
    match extend(cx, setup, &rec).await {
        Ok(()) => cx.get(MODULE, &rec.id).await,
        Err(e) => {
            // The event itself is wrong, so there is nothing to repeat.
            let filter = doc! { "_id": &rec.id, "orgId": cx.org };
            cx.coll(MODULE).delete_one(filter).await?;
            Err(e)
        }
    }
}

/// Adds the events that are missing up to the days ahead the organization chose.
pub async fn extend(cx: Cx<'_>, setup: &Setup, rec: &Rec) -> ApiResult<()> {
    let mut detail: Detail = rec.detail()?;
    let (Some(plan), Some(rule)) = (detail.plan.clone(), detail.rule.clone()) else {
        return Ok(());
    };
    let first = rec.v.s("from").to_owned();
    let today = setup.zone.day(now());
    // The first time goes from its first day on, also when that is far ahead.
    let start = if first > today { first.clone() } else { today };
    let last = add_days(&start, setup.settings.series_days);
    let days = rule.days(&first, rec.v.s("next"), &last);
    // What an earlier round added before it was stopped half-way.
    let there = cx
        .find(events::MODULE, doc! { "values.series": &rec.id }, doc! {})
        .await?;
    let there: Vec<String> = there
        .iter()
        .map(|e| setup.zone_of(e.v.s("place")).day(e.v.at("startsAt")))
        .collect();
    let mut made = rec.v.n("made");
    let time = plan.start.get(10..).unwrap_or_default().to_owned();
    for day in days.iter().filter(|d| !there.contains(d)) {
        let plan = Plan {
            start: format!("{day}{time}"),
            ..plan.clone()
        };
        if setup
            .zone_of(&plan.place)
            .parse(&plan.start)
            .is_some_and(|at| at <= now())
        {
            continue;
        }
        if setup.closed(day, &plan.place, &plan.leader) {
            detail.skipped.push(format!("{day}: holiday"));
            continue;
        }
        let event = events::create(cx, setup, &plan, &rec.id).await?;
        made += 1;
        if detail.publish
            && let Err(e) = events::publish(cx, setup, &event.id).await
        {
            // Somebody is booked that day: it stays a draft for the team to look at.
            detail.skipped.push(format!("{day}: {}", e.message));
        }
    }
    let over = !rule.until.is_empty() && rule.until <= last;
    change!(cx, |tx| {
        let mut rec = tx.rec(MODULE, &rec.id).await?;
        rec.v.insert("made".into(), made.into());
        rec.v.insert("next".into(), last.clone().into());
        if over {
            rec.v.insert("active".into(), Value::Bool(false));
        }
        tx.save(MODULE, &rec, Some(&detail)).await.map(|_| ())
    })
}

/// No more events are added. The ones that are there stay.
pub async fn stop(cx: Cx<'_>, id: &str) -> ApiResult<Rec> {
    change!(cx, |tx| set_active(tx, id).await)
}

async fn set_active(tx: &mut Tx<'_>, id: &str) -> ApiResult<Rec> {
    let mut rec = tx.rec(MODULE, id).await?;
    if !rec.v.on("active") {
        return Err(taken("This has ended already."));
    }
    rec.v.insert("active".into(), Value::Bool(false));
    tx.save::<Value>(MODULE, &rec, None).await
}

/// Changes every event of a series that is still to come: the new plan with each one's own day.
pub async fn update(cx: Cx<'_>, setup: &Setup, id: &str, plan: &Plan) -> ApiResult<usize> {
    let time = plan
        .start
        .get(10..16)
        .filter(|t| minutes(&t[1..]).is_some());
    let time = time.ok_or_else(|| bad("start", "Use a date and time like 2027-03-28T18:30."))?;
    one_page(plan)?;
    let rec = cx.get(MODULE, id).await?;
    let old = rec.detail::<Detail>()?.plan.map(|p| p.types);
    let plan = &plan.ready(&old.unwrap_or_default())?;
    let ahead = doc! {
        "values.series": id, "values.status": { "$in": ["draft", "published"] }, "values.startsAt": { "$gt": crate::cx::iso(now()) },
    };
    let all = cx
        .find(events::MODULE, ahead, doc! { "values.startsAt": 1 })
        .await?;
    for e in &all {
        let day = setup.zone_of(e.v.s("place")).day(e.v.at("startsAt"));
        let plan = Plan {
            start: format!("{day}{time}"),
            link_name: e.v.s("linkName").to_owned(),
            ..plan.clone()
        };
        events::update(cx, setup, &e.id, e.version, &plan)
            .await
            .map_err(|e| ApiError {
                message: format!("{day}: {}", e.message),
                ..e
            })?;
    }
    change!(cx, |tx| {
        let mut rec = tx.rec(MODULE, &rec.id).await?;
        let mut detail: Detail = rec.detail()?;
        detail.plan = Some(plan.clone());
        rec.v.insert("title".into(), plan.title.clone().into());
        tx.save(MODULE, &rec, Some(&detail)).await
    })?;
    Ok(all.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(every: &str, interval: i64, weekdays: &[&str]) -> Rule {
        Rule {
            every: every.into(),
            interval,
            weekdays: weekdays.iter().map(|d| (*d).to_owned()).collect(),
            until: String::new(),
        }
    }

    #[test]
    fn finds_its_days() {
        let days = |r: &Rule, first: &str, last: &str| r.days(first, "", last);
        assert_eq!(
            days(&rule("day", 3, &[]), "2027-01-01", "2027-01-08"),
            ["2027-01-01", "2027-01-04", "2027-01-07"]
        );
        // 6 January 2027 is a Wednesday; every second week.
        let r = rule("week", 2, &["mon", "wed"]);
        assert_eq!(
            days(&r, "2027-01-06", "2027-01-31"),
            ["2027-01-06", "2027-01-18", "2027-01-20"]
        );
        assert_eq!(
            days(&rule("week", 1, &[]), "2027-01-06", "2027-01-20").len(),
            3
        );
        let r = rule("month", 1, &[]);
        assert_eq!(
            days(&r, "2027-01-31", "2027-05-31"),
            ["2027-01-31", "2027-03-31", "2027-05-31"]
        );
        let r = rule("month", 3, &[]);
        assert_eq!(
            days(&r, "2027-01-15", "2027-08-01"),
            ["2027-01-15", "2027-04-15", "2027-07-15"]
        );
        assert_eq!(
            r.days("2027-01-15", "2027-04-15", "2027-08-01"),
            ["2027-07-15"],
            "goes on where it was"
        );
        let ends = Rule {
            until: "2027-01-04".into(),
            ..rule("day", 1, &[])
        };
        assert_eq!(ends.days("2027-01-01", "", "2027-02-01").len(), 4);
        assert_eq!(
            rule("day", 1, &[])
                .days("2027-01-01", "", "2028-01-01")
                .len(),
            MOST
        );
    }

    #[test]
    fn refuses_rules_that_make_no_sense() {
        assert!(rule("week", 1, &["mon"]).checked("2027-01-01").is_ok());
        for r in [
            rule("year", 1, &[]),
            rule("day", 0, &[]),
            rule("week", 1, &["monday"]),
            Rule {
                until: "2026-01-01".into(),
                ..rule("day", 1, &[])
            },
        ] {
            assert!(r.checked("2027-01-01").is_err(), "{r:?}");
        }
    }
}
