//! Reading an alert's tile and deciding whether it tripped.
//!
//! A tripped alert tells people the moment it trips, then once a day while it stays tripped; one back under the line
//! goes quiet until it trips again. Every active alert is read once an hour, each claimed before it is read so two
//! servers ticking together never mail the same trip twice. What an alert last saw is kept in `_alert_state`, not on
//! the record, so an hourly check does not make a new version (and an event) of every alert.

use crate::boards;
use crate::business::{Board, Tile, change_pct};
use crate::dashboards;
use crate::letter::{Letter, Part, Row};
use crate::mails;
use crate::metrics::OWN_FIGURE;
use crate::period::last_days;
use crate::settings;
use crate::store::{self, ALERT_STATE};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::Draft as Write;
use portal_engine::money::money;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Serialize;
use serde_json::{Map, Value, json};

const HOUR_MS: i64 = 3_600_000;
/// A tripped alert reminds people this often while it stays tripped.
pub const REMIND_MS: i64 = 24 * HOUR_MS;
/// Who the scheduler writes as.
pub const SYSTEM: &str = "analytics@system";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    Above,
    Below,
    RisesBy,
    FallsBy,
}

impl Condition {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "above" => Self::Above,
            "below" => Self::Below,
            "rises-by" => Self::RisesBy,
            "falls-by" => Self::FallsBy,
            _ => return None,
        })
    }

    fn reads_change(self) -> bool {
        matches!(self, Self::RisesBy | Self::FallsBy)
    }

    fn trips(self, seen: f64, threshold: f64) -> bool {
        match self {
            Self::Above => seen > threshold,
            Self::Below => seen < threshold,
            Self::RisesBy => seen >= threshold,
            Self::FallsBy => -seen >= threshold,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Above => "is above",
            Self::Below => "is below",
            Self::RisesBy => "rose by at least",
            Self::FallsBy => "fell by at least",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Ok,
    Triggered,
    Error,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Triggered => "triggered",
            Self::Error => "error",
        }
    }
}

/// Why an alert could not be judged; the page words each one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    TileGone,
    NoComparison,
    LoadFailed,
    BadCondition,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub status: Status,
    pub value: Option<f64>,
    pub change: Option<f64>,
    pub error: Option<ErrorCode>,
}

fn failed(error: ErrorCode, value: Option<f64>) -> Verdict {
    Verdict {
        status: Status::Error,
        value,
        change: None,
        error: Some(error),
    }
}

/// One alert against the numbers its dashboard shows right now.
pub fn judge(board: &Board, tile_key: &str, condition: &str, threshold: f64) -> Verdict {
    let Some(condition) = Condition::parse(condition) else {
        return failed(ErrorCode::BadCondition, None);
    };
    let Some(tile) = board.value(tile_key) else {
        return failed(ErrorCode::TileGone, None);
    };
    let change = change_pct(tile);
    let seen = if condition.reads_change() {
        change
    } else {
        tile.value
    };
    let Some(seen) = seen else {
        return failed(ErrorCode::NoComparison, tile.value);
    };
    let status = if condition.trips(seen, threshold) {
        Status::Triggered
    } else {
        Status::Ok
    };
    Verdict {
        status,
        value: tile.value,
        change,
        error: None,
    }
}

/// Whether people hear about this verdict: on tripping, then daily, or always when asked by hand.
pub fn owes_notice(
    last_status: Option<&str>,
    last_notified: Option<i64>,
    verdict: &Verdict,
    now: i64,
    force: bool,
) -> bool {
    if verdict.status != Status::Triggered {
        return false;
    }
    match (force, last_status, last_notified) {
        (true, ..) | (_, _, None) => true,
        (_, Some(s), Some(_)) if s != "triggered" => true,
        (_, None, _) => true,
        (_, _, Some(at)) => now - at >= REMIND_MS,
    }
}

/// A figure as the dashboards write it.
pub fn format_value(v: Option<f64>, format: &str, currency: &str) -> String {
    let Some(v) = v else {
        return "—".into();
    };
    match format {
        "currency" => money(v, currency),
        "percent" => format!("{}%", trim(v, 1)),
        "duration" => {
            if v >= 3_600_000.0 {
                format!("{} h", trim(v / 3_600_000.0, 1))
            } else if v >= 60_000.0 {
                format!("{} min", trim(v / 60_000.0, 1))
            } else if v >= 1000.0 {
                format!("{} sec", trim(v / 1000.0, 1))
            } else {
                format!("{} ms", trim(v, 0))
            }
        }
        "seconds" => format!("{} sec", trim(v, 1)),
        "days" => format!("{} days", trim(v, 1)),
        _ => group(v, 1),
    }
}

fn trim(v: f64, digits: usize) -> String {
    let s = format!("{v:.digits$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

/// Thousands separated, at most `digits` decimals.
fn group(v: f64, digits: usize) -> String {
    let s = trim(v.abs(), digits);
    let (whole, frac) = s.split_once('.').map_or((s.as_str(), ""), |(a, b)| (a, b));
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    if v < 0.0 { format!("-{out}") } else { out }
}

/// What tripped, where its page is, and whose mail it is.
pub struct Trip<'a> {
    pub name: &'a str,
    pub tile: &'a Tile,
    pub condition: &'a str,
    pub threshold: f64,
    pub days: i64,
    pub currency: &'a str,
    pub org: String,
    pub link: String,
}

/// What a trip says in its mail.
pub fn notice(t: &Trip) -> (String, Letter) {
    let Trip {
        name,
        tile,
        condition,
        threshold,
        days,
        currency,
        ..
    } = *t;
    let cond = Condition::parse(condition).unwrap_or(Condition::Above);
    let line = if cond.reads_change() {
        format!("{}%", trim(threshold, 1))
    } else {
        format_value(Some(threshold), tile.format, currency)
    };
    let subject = format!("Alert: {name}");
    let said = format!(
        "{} {} {line} over the last {days} days.",
        tile.label,
        cond.words()
    );
    let change = change_pct(tile);
    let rows = vec![
        Row {
            label: "Now".into(),
            value: format_value(tile.value, tile.format, currency),
            change: dashboards::change_words(tile.value, tile.previous),
            good: change
                .filter(|c| *c != 0.0)
                .map(|c| (c > 0.0) == tile.higher_is_better),
        },
        Row {
            label: format!("The {days} days before"),
            value: format_value(tile.previous, tile.format, currency),
            ..Row::default()
        },
    ];
    let letter = Letter {
        from: t.org.clone(),
        title: name.to_owned(),
        parts: vec![Part::Text(said), Part::Figures(String::new(), rows)],
        open: Some(("Open the figure".into(), t.link.clone())),
        why: "You get this because you are on the alert's recipients. It repeats once a day while the alert stays tripped.".into(),
    };
    (subject, letter)
}

/// The notice as Slack shows it: the same words as the mail, as text.
pub fn slack_text(title: &str, letter: &Letter) -> String {
    let mut lines = vec![format!("*{title}*")];
    for p in &letter.parts {
        match p {
            Part::Text(t) | Part::Summary(t) => lines.push(t.clone()),
            Part::Figures(_, rows) => lines.extend(rows.iter().map(|r| {
                let change = Some(&r.change).filter(|c| !c.is_empty());
                let change = change.map(|c| format!(" ({c})")).unwrap_or_default();
                format!("{}: {}{change}", r.label, r.value)
            })),
        }
    }
    if let Some((words, link)) = &letter.open {
        lines.push(format!("{words}: {link}"));
    }
    lines.join("\n")
}

/// Before an alert is saved: its Slack channel as Slack knows it, by #name or by id.
pub fn check_channel(w: &mut Write) -> ApiResult<()> {
    let typed = w.text("slackChannel").trim().to_owned();
    if typed.is_empty() {
        return Ok(());
    }
    let id = typed.len() >= 9 && typed.starts_with(['C', 'G']) && {
        let mut all = typed.chars();
        all.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    };
    let name = typed.trim_start_matches('#').to_lowercase();
    let good = (1..=80).contains(&name.chars().count())
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !id && !good {
        let mut e = FieldErrors::new();
        let why = "Write one channel, like #alerts, or its id.";
        e.insert("slackChannel".into(), why.into());
        return Err(ApiError::invalid(e));
    }
    let channel = if id { typed } else { format!("#{name}") };
    w.values.insert("slackChannel".into(), json!(channel));
    Ok(())
}

// ---- Running ----

fn state_filter(org: &str, id: &str) -> Document {
    doc! { "orgId": org, "recordId": id }
}

pub async fn state_of(db: &Database, org: &str) -> Result<Vec<Document>, mongodb::error::Error> {
    store::coll(db, ALERT_STATE)
        .find(doc! { "orgId": org })
        .await?
        .try_collect()
        .await
}

/// Claims an alert for this check: true unless another server checked it within the hour.
async fn claim(db: &Database, org: &str, id: &str, now: i64) -> bool {
    let mut f = state_filter(org, id);
    f.insert(
        "$or",
        vec![
            doc! { "checkedAt": Bson::Null },
            doc! { "checkedAt": { "$lte": DateTime::from_millis(now - HOUR_MS) } },
        ],
    );
    store::coll(db, ALERT_STATE)
        .update_one(
            f,
            doc! { "$set": { "checkedAt": DateTime::from_millis(now) } },
        )
        .upsert(true)
        .await
        // A duplicate key: another server holds a fresh claim.
        .is_ok()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    #[serde(flatten)]
    pub verdict: Verdict,
    pub notified: bool,
}

fn recipients(values: &Map<String, Value>) -> Vec<String> {
    values
        .get("recipients")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter(|s| s.contains('@'))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Judges one alert, queues its notice when owed, and records what was found.
pub async fn check(
    records: &Records,
    org: &str,
    alert: &RecordView,
    (now, force): (i64, bool),
    link: &str,
) -> CheckResult {
    let db = &records.db;
    let v = &alert.values;
    let tile_key = boards::text(v, "tile");
    let condition = boards::text(v, "condition");
    let threshold = boards::num(v, "threshold").unwrap_or(0.0);
    let days = boards::text(v, "days").parse::<i64>().unwrap_or(7);
    let offset = settings::offset_for(db, org).await.unwrap_or(0);
    let w = last_days(days, offset, now);
    let own = tile_key == OWN_FIGURE;
    let figure = boards::text(v, "figure");
    let made = if own {
        dashboards::watched(records, org, &figure, &w).await
    } else {
        boards::load(db, org, boards::area_of(&tile_key), &w, now).await
    };
    let failed_to_load = made.is_err();
    let board = match made {
        Ok(b) => b,
        Err(e) => {
            tracing::error!(error = %e, alert = %alert.id, "alert board failed");
            None
        }
    };
    let verdict = match &board {
        Some(b) => judge(b, &tile_key, &condition, threshold),
        None if failed_to_load => failed(ErrorCode::LoadFailed, None),
        None => failed(ErrorCode::TileGone, None),
    };
    let prior = store::coll(db, ALERT_STATE)
        .find_one(state_filter(org, &alert.id))
        .await
        .ok()
        .flatten();
    let last_status = prior
        .as_ref()
        .and_then(|d| d.get_str("status").ok().map(str::to_owned));
    let last_notified = prior.as_ref().and_then(|d| {
        d.get_datetime("notifiedAt")
            .ok()
            .map(|t| t.timestamp_millis())
    });
    let mut notified = false;
    if owes_notice(last_status.as_deref(), last_notified, &verdict, now, force)
        && let Some(tile) = board.as_ref().and_then(|b| b.value(&tile_key))
    {
        let page = match figure.split_once('/') {
            Some((id, _)) if own => format!("dashboards?id={id}"),
            _ => boards::area_of(&tile_key).to_owned(),
        };
        let (subject, letter) = notice(&Trip {
            name: &boards::text(v, "name"),
            tile,
            condition: &condition,
            threshold,
            days,
            currency: &records.currency(org),
            org: mails::org_name(db, org).await,
            link: format!("{link}/{page}"),
        });
        let body = letter.html();
        let mut notices: Vec<(&str, Value)> = recipients(v)
            .iter()
            .map(|to| {
                let mail = json!({
                    "subject": subject, "recipient": to, "kind": "alert", "body": body, "status": "queued",
                });
                ("deliveries", mail)
            })
            .collect();
        let channel = boards::text(v, "slackChannel");
        if !channel.is_empty() {
            // Communications hands it to Integrations, which holds the organization's Slack connection.
            let text = slack_text(&subject, &letter);
            notices.push(("alert-messages", json!({
                "subject": subject, "channel": "slack", "to": channel, "body": text, "status": "queued",
            })));
        }
        for (module, values) in notices {
            let values = values.as_object().cloned().unwrap_or_default();
            match records
                .create(
                    org,
                    module,
                    &values,
                    Some(format!("alert:{}", alert.id)),
                    &Actor::person(SYSTEM),
                )
                .await
            {
                Ok(_) => notified = true,
                Err(e) => tracing::error!(error = %e.message, "alert delivery failed"),
            }
        }
    }
    let mut set = doc! {
        "checkedAt": DateTime::from_millis(now),
        "status": verdict.status.name(),
        "value": verdict.value.map_or(Bson::Null, Bson::Double),
        "change": verdict.change.map_or(Bson::Null, Bson::Double),
        "error": verdict.error.map_or(Bson::Null, |e| Bson::String(serde_json::to_value(e).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default())),
    };
    if notified {
        set.insert("notifiedAt", DateTime::from_millis(now));
    }
    if let Err(e) = store::coll(db, ALERT_STATE)
        .update_one(state_filter(org, &alert.id), doc! { "$set": set })
        .upsert(true)
        .await
    {
        tracing::error!(error = %e, "alert state failed");
    }
    CheckResult { verdict, notified }
}

/// Every active alert of every organization not checked in the last hour.
pub async fn check_due(records: &Records, now: i64, link: impl Fn(&str) -> String) -> usize {
    let rows: Vec<Document> = match records
        .coll("alerts")
        .find(doc! { "deletedAt": Bson::Null, "values.active": true })
        .await
    {
        Ok(c) => c.try_collect().await.unwrap_or_default(),
        Err(e) => {
            tracing::error!(error = %e, "reading alerts failed");
            return 0;
        }
    };
    let mut checked = 0;
    for d in rows {
        let view = RecordView::from_doc(&d);
        let Ok(org) = d.get_str("orgId") else {
            continue;
        };
        if !store::org_exists(&records.db, org).await
            || !claim(&records.db, org, &view.id, now).await
        {
            continue;
        }
        check(records, org, &view, (now, false), &link(org)).await;
        checked += 1;
    }
    checked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::business::tile;

    const NOW: i64 = 1_773_576_000_000; // 2026-03-15T12:00:00Z

    fn board(tiles: Vec<Tile>) -> Board {
        Board {
            tiles,
            trends: vec![],
            breakdowns: vec![],
            table: None,
        }
    }

    fn cancel_rate(value: f64, previous: Option<f64>) -> Tile {
        let mut t = tile(
            "revenue-refund-rate",
            "Refund rate",
            value,
            0.0,
            "percent",
            "",
        );
        t.previous = previous;
        t
    }

    #[test]
    fn trips_above_on_a_value_over_the_line() {
        let v = judge(
            &board(vec![cancel_rate(12.0, Some(10.0))]),
            "revenue-refund-rate",
            "above",
            8.0,
        );
        assert_eq!(
            (v.status, v.value, v.change, v.error),
            (Status::Triggered, Some(12.0), Some(20.0), None)
        );
        let quiet = judge(
            &board(vec![cancel_rate(12.0, Some(10.0))]),
            "revenue-refund-rate",
            "above",
            20.0,
        );
        assert_eq!((quiet.status, quiet.value), (Status::Ok, Some(12.0)));
    }

    #[test]
    fn below_is_strict() {
        let b = board(vec![cancel_rate(12.0, Some(10.0))]);
        assert_eq!(
            judge(&b, "revenue-refund-rate", "below", 12.0).status,
            Status::Ok
        );
        assert_eq!(
            judge(&b, "revenue-refund-rate", "below", 13.0).status,
            Status::Triggered
        );
    }

    #[test]
    fn rises_and_falls_read_the_change_against_the_period_before() {
        let b = board(vec![cancel_rate(70.0, Some(100.0))]);
        assert_eq!(
            judge(&b, "revenue-refund-rate", "falls-by", 30.0).status,
            Status::Triggered
        );
        assert_eq!(
            judge(&b, "revenue-refund-rate", "rises-by", 30.0).status,
            Status::Ok
        );
    }

    #[test]
    fn cannot_judge_a_change_with_no_previous_or_a_zero_previous() {
        for previous in [None, Some(0.0)] {
            let v = judge(
                &board(vec![cancel_rate(12.0, previous)]),
                "revenue-refund-rate",
                "rises-by",
                8.0,
            );
            assert_eq!(
                (v.status, v.error, v.value),
                (Status::Error, Some(ErrorCode::NoComparison), Some(12.0))
            );
        }
    }

    #[test]
    fn reports_a_tile_that_is_no_longer_on_the_dashboard() {
        let v = judge(
            &board(vec![cancel_rate(12.0, Some(10.0))]),
            "gone",
            "above",
            8.0,
        );
        assert_eq!(
            (v.status, v.error, v.value),
            (Status::Error, Some(ErrorCode::TileGone), None)
        );
        assert_eq!(
            judge(&board(vec![]), "x", "sideways", 1.0).error,
            Some(ErrorCode::BadCondition)
        );
    }

    #[test]
    fn reminds_once_a_day_and_always_on_force() {
        let tripped = Verdict {
            status: Status::Triggered,
            value: Some(12.0),
            change: None,
            error: None,
        };
        let lately = NOW - 3 * HOUR_MS;
        let stale = NOW - 25 * HOUR_MS;
        assert!(!owes_notice(
            Some("triggered"),
            Some(lately),
            &tripped,
            NOW,
            false
        ));
        assert!(owes_notice(
            Some("triggered"),
            Some(stale),
            &tripped,
            NOW,
            false
        ));
        assert!(owes_notice(
            Some("triggered"),
            Some(lately),
            &tripped,
            NOW,
            true
        ));
        // Tripped again after being OK: at once.
        assert!(owes_notice(Some("ok"), Some(NOW), &tripped, NOW, false));
        assert!(owes_notice(None, None, &tripped, NOW, false));
        let ok = Verdict {
            status: Status::Ok,
            ..tripped
        };
        assert!(!owes_notice(None, None, &ok, NOW, true));
    }

    #[test]
    fn writes_figures_as_the_dashboards_do() {
        assert_eq!(
            format_value(Some(1_234_567.5), "currency", "INR"),
            "₹12,34,567.50"
        );
        assert_eq!(format_value(Some(12.26), "percent", "INR"), "12.3%");
        assert_eq!(format_value(Some(850.0), "duration", "INR"), "850 ms");
        assert_eq!(format_value(Some(12_400.0), "duration", "INR"), "12.4 sec");
        assert_eq!(
            format_value(Some(2_310_000.0), "duration", "INR"),
            "38.5 min"
        );
        assert_eq!(format_value(Some(-1500.0), "number", "INR"), "-1,500");
        assert_eq!(format_value(None, "number", "INR"), "—");
    }

    #[test]
    fn words_a_trip() {
        let (subject, letter) = notice(&Trip {
            name: "Refunds up",
            tile: &cancel_rate(12.0, Some(10.0)),
            condition: "rises-by",
            threshold: 15.0,
            days: 7,
            currency: "INR",
            org: "Acme".into(),
            link: "https://analytics.example.test/o/acme/revenue".into(),
        });
        assert_eq!(subject, "Alert: Refunds up");
        let said = "Refund rate rose by at least 15% over the last 7 days.";
        assert_eq!(letter.parts[0], Part::Text(said.into()));
        let Part::Figures(_, rows) = &letter.parts[1] else {
            panic!("figures");
        };
        assert_eq!(
            (rows[0].value.as_str(), rows[1].value.as_str()),
            ("12%", "10%")
        );
        assert_eq!(rows[0].change, "+20%");
        let html = letter.html();
        assert!(html.contains("href=\"https://analytics.example.test/o/acme/revenue\""));
    }
}
