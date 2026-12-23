//! What happens by itself, every few minutes for each organization: holds and cost sheets that ran out, demands that
//! fall due (by date, or because a construction stage is done), reminders and late interest, RERA filings to make,
//! rent for the month, purchase orders received and listings that expired.

use crate::kit::{Cx, Letter, Read, Values, rupees, share, today, values};
use crate::ledger::{self, DUES};
use crate::settings::Settings;
use crate::{inventory, quotes, stock};
use mongodb::bson::{Bson, doc};
use portal_engine::calendar::{add_days, calendar_days, days_in_month, years_between};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::schedule::orgs;
use serde_json::{Value, json};

pub const CLOCK: &str = "clock@realstate";

pub async fn round(records: Records) -> Result<(), String> {
    for org in orgs(&records).await? {
        let cx = Cx {
            r: &records,
            org: &org,
            who: Actor::person(CLOCK),
            boss: true,
        };
        if let Err(e) = run(&cx).await {
            tracing::warn!(org = %org, error = %e.message, "realstate clock");
        }
    }
    Ok(())
}

/// One organization's round; what each part did, for the "run now" button.
pub async fn run(cx: &Cx<'_>) -> ApiResult<Value> {
    let s = Settings::load(cx).await?;
    Ok(json!({
        "holdsEnded": inventory::expire(cx).await?,
        "costSheetsExpired": quotes::expire(cx).await?,
        "demanded": demands(cx, &s).await?,
        "reminded": reminders(cx, &s).await?,
        "filings": filings(cx).await?,
        "rent": rent(cx, &s).await?,
        "ordersSettled": stock::settle_orders(cx).await?,
        "listingsExpired": listings(cx).await?,
    }))
}

/// Is the construction stage a due waits for done, for the tower of its unit?
async fn stage_done(cx: &Cx<'_>, due: &Values) -> ApiResult<bool> {
    let tower = match cx.opt("units", due.s("unit")).await? {
        Some(u) => u.values.s("tower").to_owned(),
        None => String::new(),
    };
    let done = cx
        .find("works", doc! {
            "values.project": due.s("project"), "values.stage": due.s("stage"), "values.status": { "$in": ["completed", "certified"] },
            "$or": [{ "values.tower": &tower }, { "values.tower": { "$in": [Bson::Null, ""] } }],
        }, doc! {})
        .await?;
    Ok(!done.is_empty())
}

/// Demands dues whose day comes within the days a buyer has to pay, and those whose construction stage is done.
pub async fn demands(cx: &Cx<'_>, s: &Settings) -> ApiResult<usize> {
    let waiting = cx
        .find(DUES, doc! { "values.status": { "$in": ["upcoming", "due", "partly-paid"] }, "values.demandNumber": { "$in": [Bson::Null, ""] }, "values.trigger": { "$in": ["booking", "days", "date", "stage"] } }, doc! { "createdAt": 1 })
        .await?;
    let soon = add_days(&today(), s.demand_days);
    let mut n = 0;
    for d in waiting {
        let ready = match d.values.s("trigger") {
            "stage" => stage_done(cx, &d.values).await?,
            _ => !d.values.s("dueOn").is_empty() && d.values.s("dueOn") <= soon.as_str(),
        };
        if ready && ledger::demand(cx, &d, s).await.is_ok() {
            n += 1;
        }
    }
    Ok(n)
}

/// Late interest on what is left of a due, at the project's yearly rate.
#[allow(clippy::cast_precision_loss)]
pub fn interest(balance: i64, percent: f64, days: i64) -> i64 {
    if days <= 0 {
        return 0;
    }
    share(balance, percent * days as f64 / 365.0)
}

/// Sends the next reminder of every demanded due on its day, and works out late interest.
pub async fn reminders(cx: &Cx<'_>, s: &Settings) -> ApiResult<usize> {
    let open = cx.find(DUES, doc! { "values.status": { "$in": ["due", "partly-paid"] }, "values.dueOn": { "$type": "string" } }, doc! {}).await?;
    let now = today();
    let mut sent = 0;
    for d in open {
        let v = &d.values;
        let late = calendar_days(v.s("dueOn"), &now);
        let percent = match cx.opt("projects", v.s("project")).await? {
            Some(p) if v.s("kind") != "rent" => p.values.f("latePercent"),
            _ => 0.0,
        };
        let mut set =
            values(json!({ "interest": rupees(interest(v.paise("balance"), percent, late)) }));
        let reached = s.reminder_days.iter().filter(|o| **o <= late).count();
        let had = usize::try_from(v.int("reminders")).unwrap_or(0);
        let fresh = reached > had && v.s("remindedOn") != now;
        if fresh {
            set.insert("reminders".into(), json!(reached));
            set.insert("remindedOn".into(), json!(now));
        }
        let saved = cx.save(DUES, &d, set).await?;
        if fresh {
            remind(cx, &saved, late, s).await?;
            sent += 1;
        }
    }
    Ok(sent)
}

async fn remind(cx: &Cx<'_>, d: &RecordView, late: i64, s: &Settings) -> ApiResult<()> {
    let v = &d.values;
    let (email, name, booking) = match cx.opt("bookings", v.s("booking")).await? {
        Some(b) => {
            let buyer = cx.opt("buyers", b.values.s("buyer")).await?;
            let (e, n) = buyer
                .map(|x| {
                    (
                        x.values.s("email").to_owned(),
                        x.values.s("name").to_owned(),
                    )
                })
                .unwrap_or_default();
            (e, n, b.id)
        }
        None => match cx.opt("leases", v.s("lease")).await? {
            Some(l) => (
                l.values.s("tenantEmail").to_owned(),
                l.values.s("tenant").to_owned(),
                String::new(),
            ),
            None => return Ok(()),
        },
    };
    let when = match late {
        ..0 => format!("is due on {}", v.s("dueOn")),
        0 => "is due today".to_owned(),
        n => format!("was due {n} days ago, on {}", v.s("dueOn")),
    };
    let mut l = Letter::new(&email, "reminder", format!("Reminder: {}", v.s("title")));
    l.name = name;
    l.booking = booking;
    l.from = s.from();
    l = l
        .line(format!(
            "{} of {} {when}.",
            cx.money(v.paise("balance")),
            v.s("title")
        ))
        .row("Demand letter", v.s("demandNumber"))
        .row(
            "Late interest so far",
            if v.paise("interest") > 0 {
                cx.money(v.paise("interest"))
            } else {
                String::new()
            },
        );
    cx.notify(&l).await
}

/// The last quarter that ended on or before `day`: its last day.
pub fn quarter_end(day: &str) -> String {
    let (y, m): (i64, u32) = (
        day[..4].parse().unwrap_or(2000),
        day[5..7].parse().unwrap_or(1),
    );
    match m {
        1..=3 => format!("{}-12-31", y - 1),
        4..=6 => format!("{y}-03-31"),
        7..=9 => format!("{y}-06-30"),
        _ => format!("{y}-09-30"),
    }
}

/// RERA's quarterly update and annual audit for every registered project being built, and an extension before the
/// registration runs out. Each is made once.
pub async fn filings(cx: &Cx<'_>) -> ApiResult<usize> {
    let building = cx
        .find("projects", doc! { "values.reraNumber": { "$nin": [Bson::Null, ""] }, "values.status": { "$in": ["pre-launch", "launched", "under-construction"] } }, doc! {})
        .await?;
    let now = today();
    let mut made = 0;
    for p in building {
        let name = p.values.s("name");
        let q = quarter_end(&now);
        let mut wanted = vec![(
            format!("realstate.qpr:{}:{q}", p.id),
            values(
                json!({ "title": format!("RERA quarterly update of {name}, quarter to {q}"), "kind": "quarterly-update", "dueOn": add_days(&q, 15) }),
            ),
        )];
        let year: i64 = now[..4].parse().unwrap_or(2000);
        let fy_end = if &now[5..] > "03-31" {
            format!("{year}-03-31")
        } else {
            format!("{}-03-31", year - 1)
        };
        wanted.push((
            format!("realstate.audit:{}:{fy_end}", p.id),
            values(json!({ "title": format!("RERA annual audit of {name}, year to {fy_end}"), "kind": "annual-audit", "dueOn": add_days(&fy_end, 183) })),
        ));
        let until = p.values.s("reraValidUntil");
        if !until.is_empty() && add_days(&now, 90).as_str() >= until {
            wanted.push((
                format!("realstate.extend:{}:{until}", p.id),
                values(json!({ "title": format!("Extend the RERA registration of {name}"), "kind": "rera-extension", "dueOn": add_days(until, -30), "reference": p.values.s("reraNumber") })),
            ));
        }
        for (source, mut v) in wanted {
            v.insert("project".into(), json!(p.id));
            v.insert("status".into(), json!("todo"));
            if p.values.s("manager").contains('@') {
                v.insert("owner".into(), json!(p.values.s("manager")));
            }
            let before = cx.r.find_by_source(cx.org, "compliance", &source).await?;
            if before.is_none() {
                cx.once("compliance", &source, v).await?;
                made += 1;
            }
        }
    }
    Ok(made)
}

/// The rent of a lease in a month: the first rent raised by the yearly increase for each full year since the start.
pub fn rent_for(v: &Values, month_start: &str) -> i64 {
    let years = years_between(v.s("start"), month_start).max(0);
    let mut rent = v.paise("rent");
    for _ in 0..years {
        rent += share(rent, v.f("escalation"));
    }
    rent
}

/// This month's rent and maintenance of every active lease, demanded on its day; leases past their end are ended.
pub async fn rent(cx: &Cx<'_>, s: &Settings) -> ApiResult<usize> {
    let now = today();
    let month = &now[..7];
    let first = format!("{month}-01");
    let leases = cx
        .find(
            "leases",
            doc! { "values.status": { "$in": ["active", "notice"] } },
            doc! {},
        )
        .await?;
    let mut made = 0;
    for l in leases {
        let v = &l.values;
        if v.s("end") < now.as_str() {
            cx.save("leases", &l, values(json!({ "status": "ended" })))
                .await?;
            continue;
        }
        if v.s("start") > now.as_str() {
            continue;
        }
        let (y, m): (i64, u32) = (
            month[..4].parse().unwrap_or(2000),
            month[5..7].parse().unwrap_or(1),
        );
        let day = v.int("dueDay").clamp(1, i64::from(days_in_month(y, m)));
        let due_on = format!("{month}-{day:02}");
        for (kind, label, amount) in [
            ("rent", "Rent", rent_for(v, &first)),
            ("maintenance", "Maintenance", v.paise("maintenance")),
        ] {
            if amount <= 0 {
                continue;
            }
            let source = format!("realstate.{kind}:{}:{month}", l.id);
            if cx.r.find_by_source(cx.org, DUES, &source).await?.is_some() {
                continue;
            }
            let due = ledger::due(values(json!({
                "title": format!("{label} for {month}, {}", v.s("tenant")), "lease": l.id, "project": v.s("project"), "unit": v.s("unit"),
                "kind": kind, "trigger": "date", "amount": rupees(amount), "dueOn": due_on,
            })));
            let made_due = cx.once(DUES, &source, due).await?;
            ledger::demand(cx, &made_due, s).await?;
            made += 1;
        }
    }
    Ok(made)
}

async fn listings(cx: &Cx<'_>) -> ApiResult<usize> {
    let old = cx.find("listings", doc! { "values.status": "live", "values.expiresOn": { "$lt": today(), "$type": "string" } }, doc! {}).await?;
    let mut n = 0;
    for l in old {
        cx.save("listings", &l, values(json!({ "status": "expired" })))
            .await?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn works_out_quarters_interest_and_rent() {
        assert_eq!(quarter_end("2027-02-10"), "2026-12-31");
        assert_eq!(quarter_end("2027-05-01"), "2027-03-31");
        assert_eq!(quarter_end("2027-08-31"), "2027-06-30");
        assert_eq!(quarter_end("2027-12-31"), "2027-09-30");
        assert_eq!(interest(365_000_00, 12.0, 30), 3_600_00);
        assert_eq!(interest(100, 12.0, 0), 0);
        let lease = values(json!({ "start": "2025-04-01", "rent": 20000, "escalation": 5 }));
        assert_eq!(rent_for(&lease, "2026-03-01"), 20_000_00);
        assert_eq!(rent_for(&lease, "2026-04-01"), 21_000_00);
        assert_eq!(rent_for(&lease, "2027-05-01"), 22_050_00);
    }
}
