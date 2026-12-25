//! Sales and marketing results measured the way sales teams measure them (win rate, sales cycle, velocity,
//! pipeline coverage, lead conversion, cost per lead, CAC, ROAS, email engagement), each rated against a common
//! B2B benchmark. Pure functions over the organization's mirrored CRM and Marketing records.

use crate::fmt::{pct, times};
use chrono::{Datelike, Months, NaiveDate};
use dashapp_sdui::tone;
use portal_engine::money::money;

/// Results count deals closed and leads created in the last `WINDOW_DAYS` days.
pub const WINDOW_DAYS: i64 = 90;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Deal {
    pub value: f64,
    pub stage: String,
    pub probability: Option<f64>,
    pub opened: Option<NaiveDate>,
    pub closed: Option<NaiveDate>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lead {
    pub stage: String,
    pub source: Option<String>,
    pub created: Option<NaiveDate>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Campaign {
    pub name: String,
    pub status: String,
    pub budget: f64,
    pub spend: f64,
    pub leads: f64,
    pub recipients: f64,
    pub opens: f64,
    pub clicks: f64,
    pub unsubscribes: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rating {
    Good,
    Fair,
    Low,
    /// A figure with no common benchmark (deal size, cost per lead).
    Info,
    NoData,
}

impl Rating {
    pub fn tone(self) -> &'static str {
        match self {
            Self::Good => tone::SUCCESS,
            Self::Fair => tone::WARNING,
            Self::Low => tone::ERROR,
            Self::Info | Self::NoData => tone::NEUTRAL,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Good => "On target",
            Self::Fair => "Below target",
            Self::Low => "Needs attention",
            Self::Info => "",
            Self::NoData => "Not enough data yet",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Metric {
    pub id: &'static str,
    pub label: &'static str,
    pub value: Option<f64>,
    pub display: String,
    pub benchmark: &'static str,
    pub rating: Rating,
}

impl Metric {
    /// The line under the figure: the benchmark and how this result compares.
    pub fn hint(&self) -> String {
        match (self.rating, self.benchmark.is_empty()) {
            (Rating::NoData, _) => Rating::NoData.word().to_owned(),
            (Rating::Info, true) => String::new(),
            (Rating::Info, false) => self.benchmark.to_owned(),
            (r, _) => format!("{} · {}", r.word(), self.benchmark),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SourceRow {
    pub source: String,
    pub leads: u32,
    pub converted: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Insights {
    pub sales: Vec<Metric>,
    pub marketing: Vec<Metric>,
    /// Won revenue in each of the last six months, oldest first.
    pub won_by_month: Vec<(String, f64)>,
    /// Lead funnel: (step, leads, share of the first step).
    pub funnel: Vec<(String, f64, Option<String>)>,
    pub sources: Vec<SourceRow>,
    pub has_sales_data: bool,
    pub has_marketing_data: bool,
}

const OPEN: [&str; 3] = ["discovery", "proposal", "negotiation"];

fn default_probability(stage: &str) -> f64 {
    match stage {
        "proposal" => 0.4,
        "negotiation" => 0.7,
        _ => 0.1,
    }
}

fn is_open(d: &Deal) -> bool {
    d.stage.is_empty() || OPEN.contains(&d.stage.as_str())
}

fn ratio(a: f64, b: f64) -> Option<f64> {
    (b > 0.0).then_some(a / b)
}

fn mean(values: &[f64]) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)]
    let n = values.len() as f64;
    (n > 0.0).then(|| values.iter().sum::<f64>() / n)
}

/// Higher is better: Good from `good`, Fair from `fair`.
fn at_least(v: Option<f64>, good: f64, fair: f64) -> Rating {
    match v {
        None => Rating::NoData,
        Some(x) if x >= good => Rating::Good,
        Some(x) if x >= fair => Rating::Fair,
        Some(_) => Rating::Low,
    }
}

/// Lower is better: Good up to `good`, Fair up to `fair`.
fn at_most(v: Option<f64>, good: f64, fair: f64) -> Rating {
    match v {
        None => Rating::NoData,
        Some(x) if x <= good => Rating::Good,
        Some(x) if x <= fair => Rating::Fair,
        Some(_) => Rating::Low,
    }
}

fn metric(
    id: &'static str,
    label: &'static str,
    value: Option<f64>,
    show: impl Fn(f64) -> String,
    benchmark: &'static str,
    rating: Rating,
) -> Metric {
    Metric {
        id,
        label,
        value,
        display: value.map_or_else(|| "—".to_owned(), show),
        benchmark,
        rating: if value.is_none() {
            Rating::NoData
        } else {
            rating
        },
    }
}

fn in_window(d: Option<NaiveDate>, today: NaiveDate) -> bool {
    d.is_some_and(|d| d <= today && (today - d).num_days() < WINDOW_DAYS)
}

pub fn compute(
    deals: &[Deal],
    leads: &[Lead],
    campaigns: &[Campaign],
    today: NaiveDate,
    cur: &str,
) -> Insights {
    let in_cur = |v: f64| money(v, cur);
    let open: Vec<&Deal> = deals.iter().filter(|d| is_open(d)).collect();
    let pipeline: f64 = open.iter().map(|d| d.value).sum();
    let weighted: f64 = open
        .iter()
        .map(|d| {
            d.value
                * d.probability.map_or_else(
                    || default_probability(&d.stage),
                    |p| (p / 100.0).clamp(0.0, 1.0),
                )
        })
        .sum();
    let won: Vec<&Deal> = deals
        .iter()
        .filter(|d| d.stage == "won" && in_window(d.closed, today))
        .collect();
    let lost = deals
        .iter()
        .filter(|d| d.stage == "lost" && in_window(d.closed, today))
        .count();
    #[allow(clippy::cast_precision_loss)]
    let win_rate = ratio(won.len() as f64, (won.len() + lost) as f64);
    let won_values: Vec<f64> = won.iter().map(|d| d.value).collect();
    let won_revenue: f64 = won_values.iter().sum();
    let avg_deal = mean(&won_values);
    #[allow(clippy::cast_precision_loss)]
    let cycles: Vec<f64> = won
        .iter()
        .filter_map(|d| Some((d.closed? - d.opened?).num_days().max(0) as f64))
        .collect();
    let cycle = mean(&cycles);
    #[allow(clippy::cast_precision_loss)]
    let velocity = match (win_rate, avg_deal, cycle) {
        (Some(w), Some(a), Some(c)) => Some(open.len() as f64 * w * a / c.max(1.0)),
        _ => None,
    };
    let coverage = ratio(pipeline, won_revenue);

    let recent_leads: Vec<&Lead> = leads
        .iter()
        .filter(|l| in_window(l.created, today))
        .collect();
    let converted_recent = recent_leads
        .iter()
        .filter(|l| l.stage == "converted")
        .count();
    #[allow(clippy::cast_precision_loss)]
    let lead_conversion = ratio(converted_recent as f64, recent_leads.len() as f64);

    let sales = vec![
        metric(
            "pipeline",
            "Open pipeline",
            Some(pipeline),
            in_cur,
            "",
            Rating::Info,
        ),
        metric(
            "weighted",
            "Weighted pipeline",
            Some(weighted),
            in_cur,
            "Value × win probability",
            Rating::Info,
        ),
        metric(
            "win-rate",
            "Win rate",
            win_rate,
            pct,
            "B2B average 20–30%",
            at_least(win_rate, 0.25, 0.15),
        ),
        metric(
            "deal-size",
            "Average deal size",
            avg_deal,
            in_cur,
            "Won deals",
            Rating::Info,
        ),
        metric(
            "cycle",
            "Sales cycle",
            cycle,
            |d| format!("{d:.0} days"),
            "B2B SMB 30–90 days",
            at_most(cycle, 45.0, 90.0),
        ),
        metric(
            "velocity",
            "Sales velocity",
            velocity,
            |v| format!("{} / day", in_cur(v)),
            "Open deals × win rate × deal size ÷ cycle",
            Rating::Info,
        ),
        metric(
            "coverage",
            "Pipeline coverage",
            coverage,
            times,
            "Healthy at 3× the last 90 days' won revenue",
            at_least(coverage, 3.0, 2.0),
        ),
        metric(
            "lead-conversion",
            "Lead to customer",
            lead_conversion,
            pct,
            "B2B average 2–5%",
            at_least(lead_conversion, 0.05, 0.02),
        ),
    ];

    let spend: f64 = campaigns.iter().map(|c| c.spend).sum();
    let budget: f64 = campaigns.iter().map(|c| c.budget).sum();
    let campaign_leads: f64 = campaigns.iter().map(|c| c.leads).sum();
    let recipients: f64 = campaigns.iter().map(|c| c.recipients).sum();
    let opens: f64 = campaigns.iter().map(|c| c.opens).sum();
    let clicks: f64 = campaigns.iter().map(|c| c.clicks).sum();
    let unsubscribes: f64 = campaigns.iter().map(|c| c.unsubscribes).sum();
    let all_converted = leads.iter().filter(|l| l.stage == "converted").count();
    let all_won: f64 = deals
        .iter()
        .filter(|d| d.stage == "won")
        .map(|d| d.value)
        .sum();
    let budget_used = ratio(spend, budget);
    let cpl = ratio(spend, campaign_leads);
    #[allow(clippy::cast_precision_loss)]
    let cac = ratio(spend, all_converted as f64);
    let roas = ratio(all_won, spend);
    let open_rate = ratio(opens, recipients);
    let ctr = ratio(clicks, recipients);
    let unsub = ratio(unsubscribes, recipients);
    let marketing = vec![
        metric(
            "spend",
            "Marketing spend",
            Some(spend),
            in_cur,
            "",
            Rating::Info,
        ),
        metric(
            "budget-used",
            "Budget used",
            budget_used,
            pct,
            "Stay within 100%",
            at_most(budget_used, 1.0, 1.1),
        ),
        metric(
            "cpl",
            "Cost per lead",
            cpl,
            in_cur,
            "Spend ÷ campaign leads",
            Rating::Info,
        ),
        metric(
            "cac",
            "Customer acquisition cost",
            cac,
            in_cur,
            "Spend ÷ converted leads",
            Rating::Info,
        ),
        metric(
            "roas",
            "Return on ad spend",
            roas,
            times,
            "Target 4× or more (won revenue ÷ spend)",
            at_least(roas, 4.0, 2.0),
        ),
        metric(
            "open-rate",
            "Email open rate",
            open_rate,
            pct,
            "Average 20–25%",
            at_least(open_rate, 0.25, 0.15),
        ),
        metric(
            "ctr",
            "Click-through rate",
            ctr,
            pct,
            "Average 2–3%",
            at_least(ctr, 0.03, 0.015),
        ),
        metric(
            "unsubscribe",
            "Unsubscribe rate",
            unsub,
            pct,
            "Healthy below 0.5%",
            at_most(unsub, 0.003, 0.005),
        ),
    ];

    Insights {
        sales,
        marketing,
        won_by_month: won_by_month(deals, today),
        funnel: funnel(&recent_leads),
        sources: sources(&recent_leads),
        has_sales_data: !deals.is_empty() || !leads.is_empty(),
        has_marketing_data: !campaigns.is_empty(),
    }
}

/// Won revenue per calendar month, the current month last.
fn won_by_month(deals: &[Deal], today: NaiveDate) -> Vec<(String, f64)> {
    let first = today.with_day(1).unwrap_or(today);
    (0..6)
        .rev()
        .map(|back| {
            let start = first.checked_sub_months(Months::new(back)).unwrap_or(first);
            let total = deals
                .iter()
                .filter(|d| d.stage == "won")
                .filter_map(|d| d.closed.map(|c| (c, d.value)))
                .filter(|(c, _)| c.year() == start.year() && c.month() == start.month())
                .map(|(_, v)| v)
                .sum();
            (start.format("%b %Y").to_string(), total)
        })
        .collect()
}

const FUNNEL: [(&str, &[&str]); 4] = [
    (
        "Leads",
        &["new", "contacted", "qualified", "converted", "lost", ""],
    ),
    ("Contacted", &["contacted", "qualified", "converted"]),
    ("Qualified", &["qualified", "converted"]),
    ("Converted", &["converted"]),
];

fn funnel(leads: &[&Lead]) -> Vec<(String, f64, Option<String>)> {
    #[allow(clippy::cast_precision_loss)]
    let total = leads.len() as f64;
    FUNNEL
        .iter()
        .map(|(label, stages)| {
            #[allow(clippy::cast_precision_loss)]
            let n = leads
                .iter()
                .filter(|l| stages.contains(&l.stage.as_str()))
                .count() as f64;
            ((*label).to_owned(), n, ratio(n, total).map(pct))
        })
        .collect()
}

fn sources(leads: &[&Lead]) -> Vec<SourceRow> {
    let mut rows: Vec<SourceRow> = Vec::new();
    for l in leads {
        let source = l.source.clone().unwrap_or_else(|| "other".into());
        let row = match rows.iter_mut().find(|r| r.source == source) {
            Some(r) => r,
            None => {
                rows.push(SourceRow {
                    source,
                    leads: 0,
                    converted: 0,
                });
                rows.last_mut().expect("just pushed")
            }
        };
        row.leads += 1;
        if l.stage == "converted" {
            row.converted += 1;
        }
    }
    rows.sort_by(|a, b| b.leads.cmp(&a.leads).then_with(|| a.source.cmp(&b.source)));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn deal(value: f64, stage: &str, opened: &str, closed: Option<&str>) -> Deal {
        Deal {
            value,
            stage: stage.into(),
            probability: None,
            opened: Some(day(opened)),
            closed: closed.map(day),
        }
    }

    fn lead(stage: &str, source: Option<&str>, created: &str) -> Lead {
        Lead {
            stage: stage.into(),
            source: source.map(Into::into),
            created: Some(day(created)),
        }
    }

    fn find<'a>(list: &'a [Metric], id: &str) -> &'a Metric {
        list.iter().find(|m| m.id == id).unwrap()
    }

    #[test]
    fn sales_metrics_follow_the_standard_formulas() {
        let today = day("2026-12-13");
        let mut probable = deal(100_000.0, "proposal", "2026-11-01", None);
        probable.probability = Some(50.0);
        let deals = vec![
            probable,
            deal(200_000.0, "negotiation", "2026-11-10", None), // default 70%
            deal(50_000.0, "", "2026-12-01", None),             // no stage: open, 10%
            deal(300_000.0, "won", "2026-10-01", Some("2026-11-10")), // 40 days
            deal(100_000.0, "won", "2026-11-01", Some("2026-12-01")), // 30 days
            deal(80_000.0, "lost", "2026-10-01", Some("2026-11-20")),
            deal(999_999.0, "won", "2025-01-01", Some("2025-03-01")), // outside the window
            deal(10.0, "lost", "2025-01-01", None),                   // no close date
        ];
        let leads = vec![
            lead("converted", Some("referral"), "2026-12-01"),
            lead("new", Some("website"), "2026-12-02"),
            lead("qualified", Some("website"), "2026-11-02"),
            lead("contacted", None, "2026-10-20"),
            lead("lost", Some("ads"), "2026-09-20"),
            lead("converted", Some("ads"), "2025-01-01"), // outside the window
        ];
        let i = compute(&deals, &leads, &[], today, "INR");
        let s = &i.sales;
        assert_eq!(find(s, "pipeline").value, Some(350_000.0));
        assert_eq!(find(s, "pipeline").display, "₹3,50,000");
        assert_eq!(
            find(s, "weighted").value,
            Some(50_000.0 + 140_000.0 + 5_000.0)
        );
        let win = find(s, "win-rate");
        assert!((win.value.unwrap() - 2.0 / 3.0).abs() < 1e-9);
        assert_eq!(win.rating, Rating::Good);
        assert_eq!(win.display, "66.7%");
        assert_eq!(win.hint(), "On target · B2B average 20–30%");
        assert_eq!(find(s, "deal-size").value, Some(200_000.0));
        assert_eq!(find(s, "cycle").value, Some(35.0));
        assert_eq!(find(s, "cycle").display, "35 days");
        assert_eq!(find(s, "cycle").rating, Rating::Good);
        // 3 open deals × 2/3 × ₹2,00,000 ÷ 35 days
        let v = find(s, "velocity").value.unwrap();
        assert!((v - 3.0 * (2.0 / 3.0) * 200_000.0 / 35.0).abs() < 1e-6);
        assert!(find(s, "velocity").display.ends_with(" / day"));
        assert!((find(s, "coverage").value.unwrap() - 350_000.0 / 400_000.0).abs() < 1e-9);
        assert_eq!(find(s, "coverage").rating, Rating::Low);
        assert_eq!(find(s, "lead-conversion").value, Some(0.2));
        assert_eq!(find(s, "lead-conversion").rating, Rating::Good);
        assert!(i.has_sales_data);
        assert!(!i.has_marketing_data);

        assert_eq!(i.won_by_month.len(), 6);
        assert_eq!(i.won_by_month[5], ("Dec 2026".into(), 100_000.0));
        assert_eq!(i.won_by_month[4], ("Nov 2026".into(), 300_000.0));
        assert_eq!(i.won_by_month[0].0, "Jul 2026");

        let f: Vec<f64> = i.funnel.iter().map(|s| s.1).collect();
        assert_eq!(f, vec![5.0, 3.0, 2.0, 1.0]);
        assert_eq!(i.funnel[0].2.as_deref(), Some("100%"));
        assert_eq!(i.funnel[3].2.as_deref(), Some("20%"));

        assert_eq!(
            i.sources,
            vec![
                SourceRow {
                    source: "website".into(),
                    leads: 2,
                    converted: 0
                },
                SourceRow {
                    source: "ads".into(),
                    leads: 1,
                    converted: 0
                },
                SourceRow {
                    source: "other".into(),
                    leads: 1,
                    converted: 0
                },
                SourceRow {
                    source: "referral".into(),
                    leads: 1,
                    converted: 1
                },
            ]
        );
    }

    #[test]
    fn marketing_metrics_and_their_ratings() {
        let today = day("2026-12-13");
        let campaigns = vec![
            Campaign {
                name: "Diwali mail".into(),
                status: "completed".into(),
                budget: 50_000.0,
                spend: 40_000.0,
                leads: 40.0,
                recipients: 10_000.0,
                opens: 2_800.0,
                clicks: 350.0,
                unsubscribes: 20.0,
            },
            Campaign {
                name: "Search".into(),
                status: "active".into(),
                budget: 50_000.0,
                spend: 60_000.0,
                leads: 60.0,
                ..Campaign::default()
            },
        ];
        let deals = vec![deal(500_000.0, "won", "2026-11-01", Some("2026-11-20"))];
        let leads = vec![
            lead("converted", Some("ads"), "2026-11-01"),
            lead("converted", Some("ads"), "2026-11-02"),
        ];
        let i = compute(&deals, &leads, &campaigns, today, "INR");
        let m = &i.marketing;
        assert_eq!(find(m, "spend").value, Some(100_000.0));
        assert_eq!(find(m, "budget-used").value, Some(1.0));
        assert_eq!(find(m, "budget-used").rating, Rating::Good);
        assert_eq!(find(m, "cpl").value, Some(1_000.0));
        assert_eq!(find(m, "cpl").hint(), "Spend ÷ campaign leads");
        assert_eq!(find(m, "cac").value, Some(50_000.0));
        assert_eq!(find(m, "roas").value, Some(5.0));
        assert_eq!(find(m, "roas").display, "5.0×");
        assert_eq!(find(m, "roas").rating, Rating::Good);
        assert_eq!(find(m, "open-rate").value, Some(0.28));
        assert_eq!(find(m, "ctr").value, Some(0.035));
        assert_eq!(find(m, "ctr").rating, Rating::Good);
        assert_eq!(find(m, "unsubscribe").value, Some(0.002));
        assert_eq!(find(m, "unsubscribe").rating, Rating::Good);
        assert_eq!(find(m, "spend").hint(), "");
        assert!(i.has_marketing_data);
    }

    #[test]
    fn empty_data_says_so_instead_of_showing_zero_rates() {
        let i = compute(&[], &[], &[], day("2026-12-13"), "INR");
        for id in [
            "win-rate",
            "deal-size",
            "cycle",
            "velocity",
            "coverage",
            "lead-conversion",
        ] {
            let m = find(&i.sales, id);
            assert_eq!(m.value, None, "{id}");
            assert_eq!(m.display, "—");
            assert_eq!(m.rating, Rating::NoData);
            assert_eq!(m.hint(), "Not enough data yet");
        }
        assert_eq!(find(&i.sales, "pipeline").display, "₹0");
        assert_eq!(find(&i.marketing, "roas").rating, Rating::NoData);
        assert!(!i.has_sales_data);
        assert!(i.funnel.iter().all(|s| s.1 == 0.0 && s.2.is_none()));
        assert!(i.sources.is_empty());
    }

    #[test]
    fn ratings_cover_every_band_and_tone() {
        assert_eq!(at_least(Some(0.2), 0.25, 0.15), Rating::Fair);
        assert_eq!(at_least(Some(0.1), 0.25, 0.15), Rating::Low);
        assert_eq!(at_most(Some(60.0), 45.0, 90.0), Rating::Fair);
        assert_eq!(at_most(Some(120.0), 45.0, 90.0), Rating::Low);
        assert_eq!(at_most(None, 1.0, 2.0), Rating::NoData);
        let tones: Vec<&str> = [
            Rating::Good,
            Rating::Fair,
            Rating::Low,
            Rating::Info,
            Rating::NoData,
        ]
        .iter()
        .map(|r| r.tone())
        .collect();
        assert_eq!(tones, ["success", "warning", "error", "neutral", "neutral"]);
        assert_eq!(Rating::Fair.word(), "Below target");
        assert_eq!(Rating::Low.word(), "Needs attention");
        assert_eq!(Rating::Info.word(), "");
        assert_eq!(default_probability("proposal"), 0.4);
        // A probability outside 0–100 is clamped.
        let mut d = deal(100.0, "proposal", "2026-12-01", None);
        d.probability = Some(250.0);
        let i = compute(&[d], &[], &[], day("2026-12-13"), "INR");
        assert_eq!(find(&i.sales, "weighted").value, Some(100.0));
        // Closing before opening counts as a same-day close.
        let backwards = deal(10.0, "won", "2026-12-10", Some("2026-12-01"));
        let i = compute(&[backwards], &[], &[], day("2026-12-13"), "INR");
        assert_eq!(find(&i.sales, "cycle").value, Some(0.0));
        assert_eq!(find(&i.sales, "velocity").value, Some(0.0));
    }
}
