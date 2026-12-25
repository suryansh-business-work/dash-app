//! One AI budget for the whole organization, counted per calendar month in the organization's time zone whatever
//! period the allowances follow. The owners and admins get an email before it is used up and one when it is; then AI
//! stops for everybody until the month ends or the budget is raised. People's own AI apps cost the organization
//! nothing, so they are neither counted nor stopped.

use crate::allowances::{Mail, admins, queue};
use crate::calls::Spent;
use crate::desk::{Desk, checked, limit_settings, obj, settings_record};
use crate::limits::{
    self, MAX_USD, Period, Reason, Refusal, Scope, Settings, State, first_day, money, period_bounds,
};
use crate::util::{day_of, iso, now_ms, round1, round6, text};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The key a refusal and an email name the whole organization by.
const KEY: &str = "organization";
pub const WARNING: &str = "budget-warning";
pub const USED_UP: &str = "budget-used-up";

/// The month a moment falls in: `(2026-12, its start, the start of the next one)`.
pub fn month(now: i64, offset_min: i64) -> (String, i64, i64) {
    let today = day_of(now, offset_min);
    let (from, until) = period_bounds(Period::Month, &today, offset_min);
    (
        first_day(Period::Month, &today)[0..7].to_owned(),
        from,
        until,
    )
}

/// Where the budget stands this month.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Budget {
    /// USD for the month; None = no budget is set.
    pub limit_usd: Option<f64>,
    /// The share of it after which the admins are warned.
    pub warn_percent: f64,
    pub used_usd: f64,
    pub percent: f64,
    /// `ok`, `near` (past the warning), `reached`, or `unlimited` without a budget.
    pub state: State,
    pub month: String,
    pub resets_at: String,
}

impl Budget {
    pub fn of(settings: &Settings, spent: &[Spent], month: &str, resets: i64) -> Self {
        let ours = spent
            .iter()
            .filter(|s| !s.skipped && s.channel != limits::OWN_AI_APP);
        let used = round6(ours.map(|s| s.cost_usd).sum());
        let warn = settings.budget_warn_percent;
        let percent = match settings.monthly_budget_usd {
            None => 0.0,
            Some(l) if l <= 0.0 => 100.0,
            Some(l) => used / l * 100.0,
        };
        let state = match settings.monthly_budget_usd {
            None => State::Unlimited,
            Some(_) if percent >= 100.0 => State::Reached,
            Some(_) if percent >= warn => State::Near,
            Some(_) => State::Ok,
        };
        Self {
            limit_usd: settings.monthly_budget_usd,
            warn_percent: warn,
            used_usd: used,
            percent: round1(percent),
            state,
            month: month.to_owned(),
            resets_at: iso(resets),
        }
    }

    /// Why the next call may not run, when the budget is used up.
    pub fn refusal(&self) -> Option<Refusal> {
        let limit = self.limit_usd.filter(|_| self.state == State::Reached)?;
        Some(Refusal {
            scope: Scope::Organization,
            key: KEY.into(),
            reason: Reason::Usd,
            limit_usd: self.limit_usd,
            limit_tokens: None,
            used_usd: self.used_usd,
            used_tokens: 0.0,
            period: Period::Month,
            resets_at: self.resets_at.clone(),
            message: format!(
                "The AI budget of your organization for this month, {}, is used up. AI starts again on {}, or when an owner or admin raises the budget.",
                money(limit),
                &self.resets_at[0..10],
            ),
        })
    }

    /// The email this moment calls for: what it is about, its subject and its text.
    fn news(&self) -> Option<(&'static str, String, String)> {
        let limit = money(self.limit_usd?);
        let used = money(self.used_usd);
        match self.state {
            State::Near => Some((
                WARNING,
                "The AI budget of this month is nearly used up".into(),
                format!(
                    "{used} of the {limit} AI budget for {} is used ({}%). When all of it is used, AI stops for everybody in the organization until {}.\n\nYou can raise the budget in the AI portal, under Usage and limits.",
                    self.month,
                    self.percent,
                    &self.resets_at[0..10],
                ),
            )),
            State::Reached => Some((
                USED_UP,
                "The AI budget of this month is used up".into(),
                format!(
                    "The {limit} AI budget for {} is used up. AI has stopped for everybody in the organization until {}.\n\nTo start it again sooner, raise the budget in the AI portal, under Usage and limits.",
                    self.month,
                    &self.resets_at[0..10],
                ),
            )),
            _ => None,
        }
    }
}

/// Emails the owners and admins that the budget is nearly or fully used: once each per month, and again when a
/// raised budget gets there too.
pub async fn tell(
    records: &Records,
    org: &str,
    settings: &Settings,
    budget: &Budget,
    actor: &str,
) -> ApiResult<()> {
    let Some((about, subject, body)) = budget.news() else {
        return Ok(());
    };
    let target = money(budget.limit_usd.unwrap_or_default());
    let key = obj(json!({ "about": about, "target": target, "period": budget.month }));
    let told = records.all(org, "limit-alerts", &key).await?;
    for to in admins(records, org, settings).await? {
        let to = to.trim().to_lowercase();
        if told
            .iter()
            .any(|r| text(&r.values, "recipient").as_deref() == Some(&to))
        {
            continue;
        }
        let mail = Mail {
            about,
            recipient: &to,
            scope: Scope::Organization.as_str(),
            target: &target,
            period: &budget.month,
            subject: &subject,
            body: &body,
        };
        queue(records, org, actor, mail).await?;
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct BudgetInput {
    /// USD per month; none takes the budget away.
    pub limit_usd: Option<f64>,
    pub warn_percent: Option<f64>,
}

fn check(input: &BudgetInput) -> Map<String, Value> {
    let mut e = Map::new();
    if input
        .limit_usd
        .is_some_and(|n| !(0.0..=MAX_USD).contains(&n))
    {
        let why = format!("Enter an amount from 0 to {MAX_USD}.");
        e.insert("limitUsd".into(), why.into());
    }
    if input
        .warn_percent
        .is_some_and(|n| n.fract() != 0.0 || !(1.0..=99.0).contains(&n))
    {
        let why = "Enter a whole number from 1 to 99.";
        e.insert("warnPercent".into(), why.into());
    }
    e
}

impl Desk {
    /// Set, change or take away the monthly budget.
    pub async fn set_budget(&self, input: &BudgetInput) -> ApiResult<Value> {
        checked(check(input))?;
        let mut values = obj(json!({ "monthlyBudgetUsd": input.limit_usd }));
        if let Some(n) = input.warn_percent {
            values.insert("budgetWarnPercent".into(), n.into());
        }
        match settings_record(&self.records, &self.org).await? {
            Some(rec) => self.patch("limit-settings", &rec, values).await?,
            None => {
                // The first settings of the organization: everything else as it already works without them.
                let d = Settings::default();
                let mut all = obj(json!({
                    "name": "default", "enabled": d.enabled, "period": "month",
                    "defaultPersonUsd": d.default_person_usd, "defaultChannelUsd": d.default_channel_usd,
                }));
                all.extend(values);
                self.create("limit-settings", &all).await?
            }
        };
        let settings = limit_settings(&self.records, &self.org).await?;
        let (name, from, until) = month(now_ms(), settings.utc_offset_minutes);
        let spent = crate::calls::spent_in(&self.records, &self.org, from, until).await?;
        let budget = Budget::of(&settings, &spent, &name, until);
        if settings.enabled {
            tell(&self.records, &self.org, &settings, &budget, &self.email).await?;
        }
        Ok(json!(budget))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spent(channel: &str, cost_usd: f64, skipped: bool) -> Spent {
        Spent {
            person: String::new(),
            channel: channel.into(),
            app: "crm".into(),
            skipped,
            calls: 1,
            cost_usd,
            tokens: 0.0,
            last_at: None,
        }
    }

    #[test]
    fn counts_what_the_organization_pays_and_says_where_it_stands() {
        let at = |limit: Option<f64>, cost: f64| {
            let settings = Settings {
                monthly_budget_usd: limit,
                ..Settings::default()
            };
            let rows = [
                spent("web", cost, false),
                spent("web", 50.0, true),
                spent(limits::OWN_AI_APP, 50.0, false),
            ];
            Budget::of(&settings, &rows, "2026-12", 0)
        };
        assert_eq!(at(None, 5.0).state, State::Unlimited);
        assert_eq!(at(None, 5.0).news(), None);
        let ok = at(Some(10.0), 7.9);
        assert_eq!((ok.state, ok.used_usd, ok.percent), (State::Ok, 7.9, 79.0));
        assert_eq!(ok.news(), None);
        let near = at(Some(10.0), 8.0);
        assert_eq!((near.state, near.refusal()), (State::Near, None));
        assert!(near.news().unwrap().2.starts_with("$8.00 of the $10.00"));
        let gone = at(Some(10.0), 10.0);
        assert_eq!(gone.news().unwrap().0, USED_UP);
        let refused = gone.refusal().unwrap();
        assert!(refused.message.contains("$10.00, is used up"));
        assert_eq!(at(Some(0.0), 0.0).state, State::Reached);
    }

    #[test]
    fn a_month_starts_at_the_midnight_of_the_organization() {
        let now = crate::util::instant_ms("2026-11-30T20:00:00Z").unwrap();
        let (name, from, until) = month(now, 330);
        assert_eq!(
            (name.as_str(), iso(from), iso(until)),
            (
                "2026-12",
                "2026-11-30T18:30:00.000Z".to_owned(),
                "2026-12-31T18:30:00.000Z".to_owned()
            )
        );
    }
}
