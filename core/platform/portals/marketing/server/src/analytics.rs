//! Marketing analytics: the window, engagement rates, follower growth, the contact funnel, best time to post,
//! week-on-week change and the dashboard's insights, worked out the same way everywhere.

use crate::util::{percent, round1, round2};
use portal_engine::calendar::day_number;
use serde::Serialize;
use std::collections::HashMap;

pub const MAX_WINDOW_DAYS: i64 = 366;
pub const MAX_INSIGHTS: usize = 6;
pub const MIN_SAMPLE: i64 = 50;
pub const MIN_WEEKLY_CHANGE: f64 = 10.0;
/// The funnel's rungs; "lost" is not one.
pub const LADDER: [&str; 5] = ["new", "contacted", "replied", "qualified", "converted"];

/// Checks a window of days (both included) and gives its length.
pub fn window(from: &str, to: &str) -> Result<i64, String> {
    let a = day_number(from).ok_or("from must be a day written yyyy-MM-dd.")?;
    let b = day_number(to).ok_or("to must be a day written yyyy-MM-dd.")?;
    if b < a {
        return Err("The window ends before it starts.".into());
    }
    if b - a + 1 > MAX_WINDOW_DAYS {
        return Err("Pick at most 366 days.".into());
    }
    Ok(b - a + 1)
}

/// Average engagement per post as a share of followers, in percent with two decimals.
#[allow(clippy::cast_precision_loss)]
pub fn engagement_rate(engagement: f64, posts: i64, followers: f64) -> f64 {
    if posts > 0 && followers > 0.0 {
        round2(engagement / posts as f64 / followers * 100.0)
    } else {
        0.0
    }
}

/// One post's engagement as a share of its account's followers, in percent with two decimals.
pub fn post_rate(engagement: f64, followers: f64) -> f64 {
    if followers > 0.0 {
        (engagement / followers * 10000.0).round() / 100.0
    } else {
        0.0
    }
}

/// Followers gained over a window from daily snapshots `(day, followers)`: the last snapshot on or before `from`
/// (else the first inside), to the last inside (else the opening). 0 without snapshots.
pub fn follower_growth(snapshots: &[(String, f64)], from: &str, to: &str) -> f64 {
    let mut s: Vec<&(String, f64)> = snapshots.iter().collect();
    s.sort_by(|a, b| a.0.cmp(&b.0));
    let opening = s
        .iter()
        .rev()
        .find(|(d, _)| d.as_str() <= from)
        .or_else(|| {
            s.iter()
                .find(|(d, _)| d.as_str() >= from && d.as_str() <= to)
        })
        .map(|(_, n)| *n);
    let Some(opening) = opening else {
        return 0.0;
    };
    let closing = s
        .iter()
        .rev()
        .find(|(d, _)| d.as_str() >= from && d.as_str() <= to)
        .map_or(opening, |(_, n)| *n);
    closing - opening
}

/// The followers of an account on each of these days: what was counted last by then, none before the first count.
pub fn followers_daily(snapshots: &[(String, f64)], days: &[String]) -> Vec<Option<f64>> {
    let known = |day: &String| {
        let by_then = snapshots.iter().filter(|(d, _)| d <= day);
        by_then.max_by(|a, b| a.0.cmp(&b.0)).map(|(_, n)| *n)
    };
    days.iter().map(known).collect()
}

pub fn rung(stage: &str) -> Option<usize> {
    LADDER.iter().position(|s| *s == stage)
}

#[derive(Debug, Serialize, PartialEq)]
pub struct FunnelStep {
    pub stage: &'static str,
    pub reached: i64,
    pub conversion: f64,
}

/// A contact in the cohort: its stage now and every stage it moved from or to.
pub struct Journey<'a> {
    pub stage: &'a str,
    pub moves: Vec<(&'a str, &'a str)>,
}

/// How far the cohort got: a contact's rung is the highest of its stage now and every stage of its moves.
/// `conversion[i]` is reached[i] out of reached[i-1] (the first step out of itself).
pub fn funnel(cohort: &[Journey]) -> Vec<FunnelStep> {
    let rungs: Vec<usize> = cohort
        .iter()
        .map(|j| {
            std::iter::once(j.stage)
                .chain(j.moves.iter().flat_map(|(a, b)| [*a, *b]))
                .filter_map(rung)
                .max()
                .unwrap_or(0)
        })
        .collect();
    let reached: Vec<i64> = (0..LADDER.len())
        .map(|i| i64::try_from(rungs.iter().filter(|r| **r >= i).count()).unwrap_or(0))
        .collect();
    LADDER
        .iter()
        .enumerate()
        .map(|(i, stage)| FunnelStep {
            stage,
            reached: reached[i],
            conversion: percent(reached[i], if i == 0 { reached[0] } else { reached[i - 1] }),
        })
        .collect()
}

/// Median hours spent in each stage before moving on, one decimal; stages with no moves are left out.
pub fn time_in_stage(moves: &[(String, f64)]) -> Vec<(String, f64)> {
    let mut by: HashMap<&str, Vec<f64>> = HashMap::new();
    for (stage, hours) in moves {
        by.entry(stage.as_str()).or_default().push(*hours);
    }
    LADDER
        .iter()
        .chain(["lost"].iter())
        .filter_map(|s| {
            by.get(s)
                .map(|h| ((*s).to_owned(), round1(crate::util::median(h))))
        })
        .collect()
}

/// Average engagement per post in each slot (one decimal; empty slots 0) and the best slot (ties: the earlier one;
/// None when there are no posts).
#[allow(clippy::cast_precision_loss)]
pub fn best_slot(posts: &[(usize, f64)], slots: usize) -> (Vec<f64>, Option<usize>) {
    let mut sum = vec![0.0; slots];
    let mut count = vec![0_u32; slots];
    for (slot, engagement) in posts {
        if *slot < slots {
            sum[*slot] += engagement;
            count[*slot] += 1;
        }
    }
    let avg: Vec<f64> = (0..slots)
        .map(|i| {
            if count[i] > 0 {
                round1(sum[i] / f64::from(count[i]))
            } else {
                0.0
            }
        })
        .collect();
    if posts.is_empty() {
        return (avg, None);
    }
    let mut best = 0;
    for i in 1..slots {
        if avg[i] > avg[best] {
            best = i;
        }
    }
    (avg, Some(best))
}

/// Change of the last 7 whole days against the 7 before, in percent. The last value (today) is dropped; needs 14
/// whole days and something in the earlier week.
pub fn week_on_week(daily: &[f64]) -> Option<f64> {
    if daily.len() < 15 {
        return None;
    }
    let whole = &daily[..daily.len() - 1];
    let n = whole.len();
    let before: f64 = whole[n - 14..n - 7].iter().sum();
    let after: f64 = whole[n - 7..].iter().sum();
    (before > 0.0).then_some((after - before) / before * 100.0)
}

/// Completed out of the runs that finished (running and cancelled ones are left out).
pub fn success_rate(completed: i64, partial: i64, failed: i64) -> f64 {
    percent(completed, completed + partial + failed)
}

#[derive(Debug, Default, Clone)]
pub struct Facts {
    pub failed_posts: i64,
    pub accounts_attention: i64,
    pub connected_accounts: i64,
    pub campaigns_failed: i64,
    pub approvals_waiting: i64,
    pub inbox_flagged: i64,
    pub inbox_unassigned: i64,
    pub inbox_mine: i64,
    pub upcoming_posts: i64,
    /// Engagement per day, oldest first, today last.
    pub engagement_daily: Vec<f64>,
    pub recipients: i64,
    pub opens: i64,
    pub clicks: i64,
    /// Engagement per network over the period.
    pub by_network: Vec<(String, f64)>,
    pub days: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Insight {
    pub key: &'static str,
    pub severity: &'static str,
    pub text: String,
    pub section: Option<&'static str>,
}

fn plural(n: i64, one: &str, many: &str) -> String {
    if n == 1 {
        one.replace("{n}", "1")
    } else {
        many.replace("{n}", &group(n))
    }
}

/// 1280 → "1,280".
pub fn group(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

fn severity_rank(s: &str) -> u8 {
    match s {
        "error" => 0,
        "warning" => 1,
        "success" => 2,
        _ => 3,
    }
}

/// What is worth acting on, most urgent first, at most six.
#[allow(clippy::cast_possible_truncation)]
pub fn insights(f: &Facts) -> Vec<Insight> {
    let mut out = Vec::new();
    let mut add = |key, severity, text: String, section| {
        out.push(Insight {
            key,
            severity,
            text,
            section,
        })
    };
    if f.failed_posts > 0 {
        add(
            "failedPosts",
            "error",
            plural(
                f.failed_posts,
                "1 post failed to publish — retry it from the calendar",
                "{n} posts failed to publish — retry them from the calendar",
            ),
            Some("calendar"),
        );
    }
    if f.accounts_attention > 0 {
        add(
            "accountsAttention",
            "error",
            plural(
                f.accounts_attention,
                "1 social account needs reconnecting",
                "{n} social accounts need reconnecting",
            ),
            Some("channels"),
        );
    }
    if f.campaigns_failed > 0 {
        add(
            "campaignsFailed",
            "error",
            plural(
                f.campaigns_failed,
                "1 campaign failed to send",
                "{n} campaigns failed to send",
            ),
            Some("campaigns"),
        );
    }
    if f.approvals_waiting > 0 {
        add(
            "approvalsWaiting",
            "warning",
            plural(
                f.approvals_waiting,
                "1 item is waiting for approval",
                "{n} items are waiting for approval",
            ),
            Some("approvals"),
        );
    }
    if f.inbox_flagged > 0 {
        add(
            "inboxFlagged",
            "warning",
            plural(
                f.inbox_flagged,
                "1 flagged message is waiting in the inbox",
                "{n} flagged messages are waiting in the inbox",
            ),
            Some("inbox"),
        );
    }
    if f.inbox_unassigned > 0 {
        add(
            "inboxUnassigned",
            "warning",
            plural(
                f.inbox_unassigned,
                "1 open message in the inbox has nobody on it",
                "{n} open messages in the inbox have nobody on them",
            ),
            Some("inbox"),
        );
    }
    if f.inbox_mine > 0 {
        add(
            "inboxMine",
            "warning",
            plural(
                f.inbox_mine,
                "1 inbox message is assigned to you",
                "{n} inbox messages are assigned to you",
            ),
            Some("inbox"),
        );
    }
    if f.connected_accounts == 0 {
        add(
            "connectAccount",
            "info",
            "Add a social account to start publishing and reading engagement".into(),
            Some("channels"),
        );
    } else if f.upcoming_posts == 0 {
        add(
            "nothingScheduled",
            "warning",
            "No posts are scheduled — plan the next ones on the calendar".into(),
            Some("calendar"),
        );
    }
    if let Some(change) = week_on_week(&f.engagement_daily).filter(|c| c.abs() >= MIN_WEEKLY_CHANGE)
    {
        let pct = format!("{}%", change.abs().round() as i64);
        if change > 0.0 {
            add(
                "engagementUp",
                "success",
                format!(
                    "Posts from the last 7 days earned {pct} more engagement than the week before"
                ),
                Some("analytics"),
            );
        } else {
            add(
                "engagementDown",
                "info",
                format!(
                    "Posts from the last 7 days earned {pct} less engagement than the week before"
                ),
                Some("analytics"),
            );
        }
    }
    if f.recipients >= MIN_SAMPLE {
        add(
            "emailRates",
            "info",
            format!(
                "Campaigns were opened by {}% and clicked by {}% of recipients",
                fmt_pct(percent(f.opens, f.recipients)),
                fmt_pct(percent(f.clicks, f.recipients))
            ),
            Some("campaigns"),
        );
    }
    let total: f64 = f.by_network.iter().map(|(_, n)| n).sum();
    if f.by_network.iter().filter(|(_, n)| *n > 0.0).count() >= 2 && total > 0.0 {
        let top = f
            .by_network
            .iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .cloned()
            .unwrap_or_default();
        let share = (top.1 / total * 100.0).round() as i64;
        add(
            "bestNetwork",
            "info",
            format!(
                "{} brought {share}% of engagement in the last {} days",
                top.0, f.days
            ),
            Some("analytics"),
        );
    }
    out.sort_by_key(|i| severity_rank(i.severity));
    out.truncate(MAX_INSIGHTS);
    out
}

fn fmt_pct(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        format!("{n}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn followers_of_each_day_are_the_last_count() {
        let snaps = [("2026-01-04", 12.0), ("2026-01-02", 10.0)].map(|(d, n)| (d.to_owned(), n));
        let days = ["01", "02", "03", "04", "05"].map(|d| format!("2026-01-{d}"));
        assert_eq!(
            followers_daily(&snaps, &days),
            [None, Some(10.0), Some(10.0), Some(12.0), Some(12.0)]
        );
    }

    #[test]
    fn windows() {
        assert_eq!(window("2026-10-01", "2026-10-03"), Ok(3));
        assert_eq!(window("2025-01-01", "2026-01-01"), Ok(366));
        assert_eq!(
            window("2025-01-01", "2026-01-02").unwrap_err(),
            "Pick at most 366 days."
        );
        assert_eq!(
            window("2026-10-03", "2026-10-01").unwrap_err(),
            "The window ends before it starts."
        );
        assert!(window("yesterday", "2026-10-01").is_err());
    }

    #[test]
    fn engagement_rates() {
        // Instagram 1000 followers (posts with 30 and 10), Facebook 200 (one post with 4).
        assert!((engagement_rate(44.0, 3, 1200.0) - 1.22).abs() < 1e-9);
        assert!((engagement_rate(40.0, 2, 1000.0) - 2.0).abs() < 1e-9);
        assert!((engagement_rate(4.0, 1, 200.0) - 2.0).abs() < 1e-9);
        assert!((engagement_rate(30.0, 1, 1200.0) - 2.5).abs() < 1e-9);
        assert!((engagement_rate(14.0, 2, 1200.0) - 0.58).abs() < 1e-9);
        assert!(engagement_rate(0.0, 0, 1200.0).abs() < 1e-9);
        assert!((post_rate(30.0, 400.0) - 7.5).abs() < 1e-9);
        assert!((post_rate(10.0, 100.0) - 10.0).abs() < 1e-9);
        assert!(post_rate(10.0, 0.0).abs() < 1e-9);
    }

    #[test]
    fn growth_from_snapshots() {
        let ig = vec![
            ("2026-09-30".to_owned(), 1000.0),
            ("2026-10-02".to_owned(), 1250.0),
            ("2026-10-09".to_owned(), 1300.0),
        ];
        assert!((follower_growth(&ig, "2026-10-01", "2026-10-03") - 250.0).abs() < 1e-9);
        let fb = vec![
            ("2026-10-01".to_owned(), 70.0),
            ("2026-10-03".to_owned(), 90.0),
        ];
        assert!((follower_growth(&fb, "2026-10-01", "2026-10-03") - 20.0).abs() < 1e-9);
        assert!(follower_growth(&[], "2026-10-01", "2026-10-03").abs() < 1e-9);
    }

    #[test]
    fn funnel_counts_the_highest_rung() {
        let cohort = vec![
            Journey {
                stage: "converted",
                moves: vec![
                    ("new", "contacted"),
                    ("contacted", "qualified"),
                    ("qualified", "converted"),
                ],
            },
            Journey {
                stage: "lost",
                moves: vec![("new", "lost")],
            },
            Journey {
                stage: "contacted",
                moves: vec![("new", "contacted")],
            },
        ];
        let f = funnel(&cohort);
        let got: Vec<(i64, f64)> = f.iter().map(|s| (s.reached, s.conversion)).collect();
        assert_eq!(
            got,
            vec![(3, 100.0), (2, 66.7), (1, 50.0), (1, 100.0), (1, 100.0)]
        );
        // A stage reached once counts even after moving back.
        let back = funnel(&[Journey {
            stage: "contacted",
            moves: vec![("contacted", "replied"), ("replied", "contacted")],
        }]);
        assert_eq!(back[2].reached, 1);
        let hours = vec![
            ("new".to_owned(), 10.0),
            ("new".to_owned(), 2.0),
            ("new".to_owned(), 816.0),
            ("contacted".to_owned(), 36.0),
        ];
        assert_eq!(
            time_in_stage(&hours),
            vec![("new".to_owned(), 10.0), ("contacted".to_owned(), 36.0)]
        );
    }

    #[test]
    fn best_time_to_post() {
        let (avg, best) = best_slot(&[(4, 10.0), (6, 40.0), (6, 40.0)], 7);
        assert_eq!(avg, vec![0.0, 0.0, 0.0, 0.0, 10.0, 0.0, 40.0]);
        assert_eq!(best, Some(6));
        assert_eq!(best_slot(&[(0, 40.0)], 24).1, Some(0));
        assert_eq!(best_slot(&[], 24).1, None);
        assert!((success_rate(1, 1, 1) - 33.3).abs() < 1e-9);
        assert!((success_rate(2, 0, 2) - 50.0).abs() < 1e-9);
    }

    #[test]
    fn week_on_week_change() {
        let mut d = vec![10.0; 7];
        d.extend(vec![15.0; 7]);
        d.push(1000.0);
        assert_eq!(week_on_week(&d), Some(50.0));
        assert_eq!(week_on_week(&[1.0; 14]), None);
        let mut zero = vec![0.0; 7];
        zero.extend(vec![4.0; 7]);
        zero.push(0.0);
        assert_eq!(week_on_week(&zero), None);
    }

    fn trend(before: f64, after: f64) -> Vec<f64> {
        let mut d = vec![before; 7];
        d.extend(vec![after; 7]);
        d.push(5.0);
        d
    }

    #[test]
    fn insights_rank_and_cap() {
        let up = insights(&Facts {
            connected_accounts: 1,
            upcoming_posts: 1,
            engagement_daily: trend(10.0, 20.0),
            ..Facts::default()
        });
        assert_eq!(up[0].key, "engagementUp");
        assert!(up[0].text.contains("100%"));
        let down = insights(&Facts {
            connected_accounts: 1,
            upcoming_posts: 1,
            engagement_daily: trend(40.0, 30.0),
            ..Facts::default()
        });
        assert!(down[0].key == "engagementDown" && down[0].text.contains("25%"));
        let flat = insights(&Facts {
            connected_accounts: 1,
            upcoming_posts: 1,
            engagement_daily: trend(100.0, 105.0),
            ..Facts::default()
        });
        assert!(flat.is_empty());
        let net = insights(&Facts {
            connected_accounts: 1,
            upcoming_posts: 1,
            by_network: vec![("Instagram".into(), 4200.0), ("Threads".into(), 1400.0)],
            days: 30,
            ..Facts::default()
        });
        assert_eq!(
            net[0].text,
            "Instagram brought 75% of engagement in the last 30 days"
        );
        let all_zero = insights(&Facts {
            connected_accounts: 1,
            upcoming_posts: 1,
            by_network: vec![("Instagram".into(), 0.0), ("Threads".into(), 0.0)],
            ..Facts::default()
        });
        assert!(all_zero.is_empty());
        let waiting = insights(&Facts {
            connected_accounts: 1,
            upcoming_posts: 1,
            approvals_waiting: 1200,
            ..Facts::default()
        });
        assert_eq!(waiting[0].text, "1,200 items are waiting for approval");
        let ranked = insights(&Facts {
            failed_posts: 2,
            campaigns_failed: 1,
            approvals_waiting: 3,
            inbox_unassigned: 4,
            connected_accounts: 1,
            engagement_daily: trend(10.0, 20.0),
            ..Facts::default()
        });
        let keys: Vec<&str> = ranked.iter().map(|i| i.key).collect();
        assert_eq!(
            keys,
            vec![
                "failedPosts",
                "campaignsFailed",
                "approvalsWaiting",
                "inboxUnassigned",
                "nothingScheduled",
                "engagementUp"
            ]
        );
        let everything = insights(&Facts {
            failed_posts: 1,
            accounts_attention: 1,
            campaigns_failed: 1,
            approvals_waiting: 1,
            inbox_flagged: 1,
            inbox_unassigned: 1,
            inbox_mine: 1,
            connected_accounts: 1,
            ..Facts::default()
        });
        assert_eq!(everything.len(), 6);
        assert!(everything.iter().all(|i| i.key != "inboxMine"));
        let email = insights(&Facts {
            connected_accounts: 1,
            upcoming_posts: 1,
            recipients: 200,
            opens: 100,
            clicks: 40,
            ..Facts::default()
        });
        assert_eq!(
            email[0].text,
            "Campaigns were opened by 50% and clicked by 20% of recipients"
        );
        assert_eq!(insights(&Facts::default())[0].key, "connectAccount");
    }
}
