//! Payment health, payouts, and links and coupons (departments.rs).

use crate::business::{Board, band_slices, top_slices};
use crate::departments::{
    average, count, down, grouped, line, made, or, parts, sums, table, trend, up,
};
use crate::facts::{self, Fact};
use crate::link_clicks::{self, Clicked};
use crate::period::{DAY_MS, Window, day_key, rate, round1};
use crate::settings;
use crate::store::Narrow;
use crate::traffic::{self, Ask, Filters};
use crate::worktime::words;
use mongodb::Database;
use mongodb::bson::doc;
use std::collections::{BTreeMap, HashMap, HashSet};

const MOST_SLICES: usize = 8;

fn amount(f: &Fact, key: &str) -> f64 {
    f.num(key).unwrap_or(0.0)
}

// ---- Payments ----

pub const PAID: [&str; 3] = ["success", "partially-refunded", "refunded"];

pub fn went_through(f: &Fact) -> bool {
    f.first(&PAID).is_some() || PAID.contains(&f.text("status"))
}

pub fn failed(f: &Fact) -> bool {
    f.text("status") == "failed"
}

fn ever_failed(f: &Fact) -> bool {
    failed(f) || f.first(&["failed"]).is_some()
}

fn retried(f: &Fact) -> bool {
    f.num("attempts").is_some_and(|n| n >= 2.0)
}

fn success_rate<'a>(list: impl IntoIterator<Item = &'a Fact>) -> Option<f64> {
    let (mut paid, mut lost) = (0.0, 0.0);
    for f in list {
        if went_through(f) {
            paid += 1.0;
        } else if failed(f) {
            lost += 1.0;
        }
    }
    rate(paid, paid + lost)
}

fn lost_amount<'a>(list: impl IntoIterator<Item = &'a Fact>) -> f64 {
    let lost = list.into_iter().filter(|f| failed(f));
    lost.map(|f| amount(f, "total")).sum()
}

fn payments_board(now: &[Fact], before: &[Fact], open: f64, w: &Window) -> Board {
    let both = |f: &dyn Fn(&[Fact]) -> Option<f64>| [f(now), f(before)];
    let won_back = |l: &[Fact]| {
        let won = count(l, |f| ever_failed(f) && went_through(f));
        rate(won, count(l, ever_failed))
    };
    let tiles = vec![
        up(
            "payments-tried",
            "Payments started",
            "number",
            both(&|l| Some(l.len() as f64)),
            "By the day they were started",
        ),
        up(
            "payments-success-rate",
            "Success rate",
            "percent",
            both(&|l| success_rate(l)),
            "Of the payments that went through or failed",
        ),
        down(
            "payments-failed",
            "Failed",
            "number",
            both(&|l| Some(count(l, failed))),
            "Still failed now",
        ),
        down(
            "payments-failed-amount",
            "Amount failed",
            "currency",
            both(&|l| Some(lost_amount(l))),
            "What those payments were for",
        ),
        down(
            "payments-retried",
            "Tried more than once",
            "number",
            both(&|l| Some(count(l, retried))),
            "Payments with two tries or more",
        ),
        up(
            "payments-won-back",
            "Won back",
            "percent",
            both(&won_back),
            "Payments that failed first and went through later",
        ),
        down(
            "payments-open-cases",
            "Failed payments to look at",
            "number",
            [Some(open), None],
            "Cases in Finance nobody decided yet, as of now",
        ),
    ];
    let at = |is: fn(&Fact) -> bool| {
        now.iter()
            .filter(move |f| is(f))
            .filter_map(|f| Some((f.created?, 1.0)))
    };
    let reasons = sums(now.iter().filter(|f| ever_failed(f)), |f| {
        (or(f.text("error"), "No reason given"), 1.0)
    });
    let methods = sums(now.iter().filter(|f| failed(f)), |f| {
        (f.text("method").to_owned(), 1.0)
    });
    let tries: Vec<f64> = now.iter().filter_map(|f| f.num("attempts")).collect();
    let bands = [
        ("1", "One try", 0.0),
        ("2", "Two tries", 2.0),
        ("3", "Three tries", 3.0),
        ("4-plus", "Four or more", 4.0),
    ];
    let tries = if tries.is_empty() {
        Vec::new()
    } else {
        band_slices(&tries, &bands)
    };
    let reasons = top_slices(reasons, MOST_SLICES, str::to_owned);
    let methods = top_slices(methods, MOST_SLICES, words);
    let days = vec![
        line("paid", "Went through", at(went_through), w),
        line("failed", "Failed", at(failed), w),
        line("retried", "Tried more than once", at(retried), w),
    ];
    let title = "Payments that went through and failed";
    Board {
        tiles,
        trends: vec![trend("payments-day", title, "number", days, w)],
        breakdowns: vec![
            parts("payments-reasons", "Why payments failed", "number", reasons),
            parts(
                "payments-methods",
                "Failed, by way of paying",
                "number",
                methods,
            ),
            parts(
                "payments-tries",
                "Payments by number of tries",
                "number",
                tries,
            ),
        ],
        table: table(
            "By payment provider",
            &[
                ("Started", "number"),
                ("Success rate", "percent"),
                ("Failed", "number"),
                ("Amount failed", "currency"),
                ("Tried more than once", "number"),
            ],
            grouped(now, |f| or(f.text("gateway"), "No provider")),
            |l| {
                vec![
                    Some(l.len() as f64),
                    success_rate(l.iter().copied()),
                    Some(count(l, |f| failed(f))),
                    Some(lost_amount(l.iter().copied())),
                    Some(count(l, |f| retried(f))),
                ]
            },
        ),
    }
}

pub async fn payments(
    db: &Database,
    org: &str,
    w: &Window,
) -> Result<Board, mongodb::error::Error> {
    let [now, before] = made(db, org, facts::PAYMENTS, w).await?;
    let open = facts::all(db, org, facts::RETRIES, doc! { "v.status": "open" }).await?;
    Ok(payments_board(&now, &before, open.len() as f64, w))
}

// ---- Payouts ----

const WAITING: [&str; 4] = ["pending", "approved", "partially-approved", "processing"];

pub fn payout_amount(f: &Fact) -> f64 {
    f.num("approvedAmount")
        .or_else(|| f.num("amountRequested"))
        .unwrap_or(0.0)
}

fn total(list: &[&Fact]) -> f64 {
    list.iter().map(|f| payout_amount(f)).sum()
}

pub fn paid_at(f: &Fact) -> Option<i64> {
    if f.text("status") != "paid" {
        return None;
    }
    f.instant("paidAt").or_else(|| f.first(&["paid"]))
}

fn is_waiting(f: &Fact) -> bool {
    WAITING.contains(&f.text("status"))
}

/// Days from asking to being paid.
fn days_to_pay(f: &Fact) -> Option<f64> {
    let took = paid_at(f)? - f.created?;
    (took >= 0).then_some(took as f64 / DAY_MS as f64)
}

pub fn inside(at: Option<i64>, (from, to): (i64, i64)) -> bool {
    at.is_some_and(|at| (from..to).contains(&at))
}

fn payouts_board(all: &[Fact], today: &str, w: &Window) -> Board {
    let spans = [(w.from, w.to), (w.prev_from, w.prev_to)];
    let paid: [Vec<&Fact>; 2] =
        spans.map(|span| all.iter().filter(|f| inside(paid_at(f), span)).collect());
    let of_paid = |f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&paid[0]), f(&paid[1])];
    let failed_in = spans.map(|span| Some(count(all, |f| inside(f.first(&["failed"]), span))));
    let waiting: Vec<&Fact> = all.iter().filter(|f| is_waiting(f)).collect();
    let late = count(&waiting, |f| {
        !f.text("dueOn").is_empty() && f.text("dueOn") < today
    });
    let asked: Vec<&Fact> = all.iter().filter(|f| inside(f.created, spans[0])).collect();
    let statuses = sums(asked.iter().copied(), |f| {
        (f.text("status").to_owned(), 1.0)
    });
    let kinds = sums(paid[0].iter().copied(), |f| {
        (f.text("kind").to_owned(), payout_amount(f))
    });
    let tiles = vec![
        up(
            "payouts-paid",
            "Paid out",
            "currency",
            of_paid(&|l| Some(total(l))),
            "By the day it was paid",
        ),
        up(
            "payouts-count",
            "Payouts paid",
            "number",
            of_paid(&|l| Some(l.len() as f64)),
            "Payouts and withdrawals",
        ),
        down(
            "payouts-waiting",
            "Still to pay",
            "currency",
            [Some(total(&waiting)), None],
            "Asked for or approved and not paid yet, as of now",
        ),
        down(
            "payouts-overdue",
            "Past their due day",
            "number",
            [Some(late), None],
            "Waiting payouts whose due day has passed",
        ),
        down(
            "payouts-failed",
            "Failed",
            "number",
            failed_in,
            "By the day they failed",
        ),
        down(
            "payouts-days",
            "Days to pay",
            "days",
            of_paid(&|l| average(l.iter().filter_map(|f| days_to_pay(f)))),
            "From asking to being paid, on average",
        ),
    ];
    let done = paid[0]
        .iter()
        .filter_map(|f| Some((paid_at(f)?, payout_amount(f))));
    let wanted = asked
        .iter()
        .filter_map(|f| Some((f.created?, f.num("amountRequested")?)));
    let days = vec![
        line("paid", "Paid", done, w),
        line("asked", "Asked for", wanted, w),
    ];
    // Only who was paid in this period or still waits is in the table.
    let shown = all
        .iter()
        .filter(|f| is_waiting(f) || inside(paid_at(f), spans[0]));
    Board {
        tiles,
        trends: vec![trend(
            "payouts-day",
            "Asked for and paid",
            "currency",
            days,
            w,
        )],
        breakdowns: vec![
            parts(
                "payouts-status",
                "Asked for in the period, by state",
                "number",
                top_slices(statuses, MOST_SLICES, words),
            ),
            parts(
                "payouts-kinds",
                "Paid, by who gets it",
                "currency",
                top_slices(kinds, MOST_SLICES, words),
            ),
        ],
        table: table(
            "By person or company",
            &[
                ("Paid", "currency"),
                ("Payouts", "number"),
                ("Still to pay", "currency"),
                ("Days to pay", "days"),
            ],
            grouped(shown, |f| or(f.text("payee"), "No name")),
            |l| {
                let (open, done): (Vec<&Fact>, Vec<&Fact>) = l.iter().partition(|f| is_waiting(f));
                vec![
                    Some(total(&done)),
                    Some(done.len() as f64),
                    Some(total(&open)),
                    average(done.iter().filter_map(|f| days_to_pay(f))),
                ]
            },
        ),
    }
}

pub async fn payouts(
    db: &Database,
    org: &str,
    w: &Window,
    now: i64,
) -> Result<Board, mongodb::error::Error> {
    let mut all = facts::all(db, org, facts::PAYOUTS, doc! {}).await?;
    all.extend(facts::all(db, org, facts::WITHDRAWALS, doc! {}).await?);
    Ok(payouts_board(&all, &day_key(now, w.offset), w))
}

// ---- Links and coupons ----

/// The campaign tags of a link or a visit: source, medium, campaign, in lowercase.
type Tags = [String; 3];

fn tags_of(f: &Fact) -> Tags {
    ["utmSource", "utmMedium", "utmCampaign"].map(|k| f.text(k).to_lowercase())
}

fn tagged(v: &crate::visit::Visit) -> Tags {
    [&v.source, &v.medium, &v.campaign].map(|t| t.to_lowercase())
}

/// One period's visits with who came, and its goals with what they were worth.
#[derive(Default)]
struct Arrivals {
    visits: Vec<(Tags, String)>,
    goals: Vec<(Tags, f64)>,
}

/// How many came with tags that `is` takes: visits, people, goals and what the goals were worth.
fn came(a: &Arrivals, is: impl Fn(&Tags) -> bool) -> [f64; 4] {
    let visits: Vec<&str> = a
        .visits
        .iter()
        .filter(|v| is(&v.0))
        .map(|v| v.1.as_str())
        .collect();
    let people: HashSet<&str> = visits.iter().copied().collect();
    let goals: Vec<f64> = a.goals.iter().filter(|g| is(&g.0)).map(|g| g.1).collect();
    [
        visits.len() as f64,
        people.len() as f64,
        goals.len() as f64,
        round1(goals.iter().sum()),
    ]
}

/// An order somebody gave a coupon's code with; a test or a cancelled one does not count.
fn with_coupon(f: &Fact) -> bool {
    !f.text("discountCode").is_empty() && !f.yes("test") && f.text("status") != "cancelled"
}

struct Marketing<'a> {
    links: &'a [Fact],
    coupons: &'a [Fact],
    arrivals: [Arrivals; 2],
    orders: [Vec<Fact>; 2],
    /// None: not heard of, or not all of the period.
    clicks: [Option<Vec<Clicked>>; 2],
}

/// Links that a visit cannot tell apart: one row of the table.
#[derive(Default)]
struct Row<'a> {
    names: Vec<String>,
    /// None for a link without tags: its visits look like any other.
    tags: Option<&'a Tags>,
    clicks: f64,
}

fn links_board(m: &Marketing<'_>, w: &Window) -> Board {
    let clicked = m.clicks[0].as_deref().unwrap_or_default();
    let mut clicks: HashMap<&str, f64> = HashMap::new();
    for c in clicked {
        *clicks.entry(&c.link).or_default() += c.n;
    }
    let of = |l: &Fact| clicks.get(l.id.as_str()).copied().unwrap_or(0.0);
    let mut links: BTreeMap<Tags, (Vec<String>, f64)> = BTreeMap::new();
    let mut plain: Vec<Row<'_>> = Vec::new();
    for l in m.links {
        let tags = tags_of(l);
        let name = or(l.text("label"), l.text("code"));
        if !tags[0].is_empty() || !tags[2].is_empty() {
            let row = links.entry(tags).or_default();
            row.0.push(name);
            row.1 += of(l);
        } else if of(l) > 0.0 {
            plain.push(Row {
                names: vec![name],
                tags: None,
                clicks: of(l),
            });
        }
    }
    let channels = sums(m.links, |l| (words(&or(l.text("channel"), "other")), of(l)));
    let total = m
        .arrivals
        .each_ref()
        .map(|a| came(a, |t| links.contains_key(t)));
    let nth = |i: usize| total.map(|t| Some(t[i]));
    let used = m
        .orders
        .each_ref()
        .map(|o| o.iter().filter(|f| with_coupon(f)).collect::<Vec<_>>());
    let money = |key: &str| {
        used.each_ref()
            .map(|o| Some(o.iter().map(|f| amount(f, key)).sum::<f64>()))
    };
    let by_coupon = |key: &str| {
        let of = |f: &Fact| (f.text("discountCode").to_uppercase(), amount(f, key));
        top_slices(
            sums(used[0].iter().copied(), of),
            MOST_SLICES,
            str::to_owned,
        )
    };
    let uses = sums(m.coupons, |f| {
        (f.text("code").to_uppercase(), amount(f, "usedCount"))
    });
    let tagged = links.iter().map(|(tags, (names, clicks))| Row {
        names: names.clone(),
        tags: Some(tags),
        clicks: *clicks,
    });
    let mut rows: BTreeMap<String, Vec<Row<'_>>> = BTreeMap::new();
    for row in tagged.chain(plain) {
        rows.entry(row.names.join(", ")).or_default().push(row);
    }
    let told = m.clicks[0].is_some();
    let clicks_of = |c: &Option<Vec<Clicked>>| Some(c.as_ref()?.iter().map(|c| c.n).sum());
    Board {
        tiles: vec![
            up(
                "links-clicks",
                "Clicks of links",
                "number",
                m.clicks.each_ref().map(clicks_of),
                "Times a short link was opened, also when the visit was not tracked",
            ),
            up(
                "links-visits",
                "Visits from links",
                "number",
                nth(0),
                "Visits whose campaign tags are those of a link",
            ),
            up(
                "links-people",
                "People from links",
                "number",
                nth(1),
                "Different people in those visits",
            ),
            up(
                "links-goals",
                "Goals from links",
                "number",
                nth(2),
                "Goal events in those visits",
            ),
            up(
                "links-coupon-orders",
                "Orders with a coupon",
                "number",
                used.each_ref().map(|o| Some(o.len() as f64)),
                "Test and cancelled orders are left out",
            ),
            up(
                "links-coupon-sales",
                "Sales with a coupon",
                "currency",
                money("total"),
                "What those orders came to",
            ),
            down(
                "links-coupon-discount",
                "Given as discount",
                "currency",
                money("discount"),
                "What the coupons took off",
            ),
        ],
        trends: if told {
            let points = clicked.iter().map(|c| (c.at, c.n));
            let clicks = line("clicks", "Clicks", points, w);
            let title = "Clicks of links";
            vec![trend("links-by-day", title, "number", vec![clicks], w)]
        } else {
            Vec::new()
        },
        breakdowns: vec![
            parts(
                "links-clicks-by-channel",
                "Clicks by channel",
                "number",
                top_slices(channels, MOST_SLICES, str::to_owned),
            ),
            parts(
                "links-coupon-by-sales",
                "Sales by coupon",
                "currency",
                by_coupon("total"),
            ),
            parts(
                "links-coupon-by-discount",
                "Discount by coupon",
                "currency",
                by_coupon("discount"),
            ),
            parts(
                "links-coupon-uses",
                "Uses of each coupon since it was made",
                "number",
                top_slices(uses, MOST_SLICES, str::to_owned),
            ),
        ],
        table: table(
            "By link",
            &[
                ("Clicks", "number"),
                ("Visits", "number"),
                ("People", "number"),
                ("Goals", "number"),
                ("Goal value", "currency"),
            ],
            rows,
            |list: &[Row<'_>]| {
                let clicks = told.then(|| list.iter().map(|r| r.clicks).sum());
                let tags: Vec<&Tags> = list.iter().filter_map(|r| r.tags).collect();
                let came = came(&m.arrivals[0], |t| tags.contains(&t));
                let came = came.map(|n| (!tags.is_empty()).then_some(n));
                std::iter::once(clicks).chain(came).collect()
            },
        ),
    }
}

async fn arrivals(
    db: &Database,
    org: &str,
    span: (i64, i64),
    goal_events: &[String],
) -> Result<Arrivals, mongodb::error::Error> {
    let ask = Ask {
        narrow: &Narrow::default(),
        filters: &Filters::default(),
        goal_events,
        first_touch: false,
    };
    let read = traffic::read(db, org, span, &ask).await?;
    Ok(Arrivals {
        visits: read
            .sessions
            .into_iter()
            .map(|(s, who)| (tagged(&s.visit), who))
            .collect(),
        goals: read
            .goals
            .iter()
            .map(|g| (tagged(&g.credited.visit), g.value))
            .collect(),
    })
}

pub async fn links(db: &Database, org: &str, w: &Window) -> Result<Board, mongodb::error::Error> {
    let goal_events = settings::load(db, org).await?.goal_events;
    let links = facts::all(db, org, facts::LINKS, doc! {}).await?;
    let coupons = facts::all(db, org, facts::COUPONS, doc! {}).await?;
    let m = Marketing {
        links: &links,
        coupons: &coupons,
        arrivals: [
            arrivals(db, org, (w.from, w.to), &goal_events).await?,
            arrivals(db, org, (w.prev_from, w.prev_to), &goal_events).await?,
        ],
        orders: made(db, org, facts::ORDERS, w).await?,
        clicks: link_clicks::of(db, org, w).await?,
    };
    Ok(links_board(&m, w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fact, fortnight, noon, value};
    use serde_json::json;

    #[test]
    fn says_why_payments_fail_and_which_were_won_back() {
        let w = fortnight();
        let mut back = fact(
            3,
            json!({ "status": "success", "attempts": 2, "total": 50, "gateway": "stripe", "error": "Card declined" }),
        );
        back.reached.insert("failed".into(), noon(3));
        let now = [
            fact(
                2,
                json!({ "status": "success", "attempts": 1, "total": 10, "gateway": "stripe" }),
            ),
            back,
            fact(
                4,
                json!({ "status": "failed", "attempts": 3, "total": 70, "gateway": "stripe", "method": "upi", "error": "Card declined" }),
            ),
            fact(4, json!({ "status": "failed", "total": 30 })),
            fact(5, json!({ "status": "pending", "total": 5 })),
        ];
        let b = payments_board(&now, &[], 2.0, &w);
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(of("payments-tried"), Some(5.0));
        assert_eq!(
            of("payments-success-rate"),
            Some(50.0),
            "a waiting one is neither"
        );
        assert_eq!(of("payments-failed"), Some(2.0));
        assert_eq!(of("payments-failed-amount"), Some(100.0));
        assert_eq!(of("payments-retried"), Some(2.0));
        assert_eq!(of("payments-won-back"), Some(33.3));
        assert_eq!(
            b.tiles[1].previous, None,
            "nothing was paid before: no rate"
        );
        let why: Vec<(&str, f64)> = b.breakdowns[0]
            .slices
            .iter()
            .map(|s| (s.label.as_str(), s.value))
            .collect();
        assert_eq!(why, [("Card declined", 2.0), ("No reason given", 1.0)]);
        assert_eq!(b.breakdowns[2].slices[3].value, 0.0);
        assert_eq!(b.trends[0].series[1].values.iter().sum::<f64>(), 2.0);
        let t = b.table.unwrap();
        let row = [3.0, 66.7, 1.0, 70.0, 2.0].map(Some).to_vec();
        assert_eq!(t.rows[0], ("stripe".into(), row));
        let none = payments_board(&[], &[], 0.0, &w);
        assert!(none.breakdowns[2].slices.is_empty() && none.table.is_none());
    }

    #[test]
    fn adds_payouts_up_by_person() {
        let w = fortnight();
        let all = [
            fact(
                1,
                json!({ "payee": "Asha", "kind": "partner", "amountRequested": 100, "approvedAmount": 90, "status": "paid", "paidAt": "2026-12-03T12:00:00Z" }),
            ),
            fact(
                2,
                json!({ "payee": "Asha", "amountRequested": 40, "status": "pending", "dueOn": "2026-12-05" }),
            ),
            fact(
                6,
                json!({ "payee": "Ravi", "amountRequested": 10, "status": "approved", "dueOn": "2026-12-30" }),
            ),
            fact(
                6,
                json!({ "payee": "Gina", "amountRequested": 10, "status": "rejected" }),
            ),
        ];
        let b = payouts_board(&all, "2026-12-14", &w);
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(of("payouts-paid"), Some(90.0));
        assert_eq!(of("payouts-count"), Some(1.0));
        assert_eq!(of("payouts-waiting"), Some(50.0));
        assert_eq!(of("payouts-overdue"), Some(1.0));
        assert_eq!(of("payouts-days"), Some(2.0));
        assert_eq!(of("payouts-failed"), Some(0.0));
        let t = b.table.unwrap();
        let row = [90.0, 1.0, 40.0, 2.0].map(Some).to_vec();
        assert_eq!(t.rows[0], ("Asha".into(), row));
        assert_eq!(
            t.rows.len(),
            2,
            "who has nothing paid or waiting is left out"
        );
        assert_eq!(t.rows[1].1[3], None);
        assert_eq!(b.breakdowns[0].slices.len(), 4);
    }

    #[test]
    fn credits_links_by_their_tags_and_coupons_by_orders() {
        let tags = |s: &str, c: &str| [s.to_owned(), String::new(), c.to_owned()];
        let link = |label: &str, source: &str, campaign: &str| Fact {
            id: label.to_lowercase(),
            ..fact(
                1,
                json!({ "label": label, "utmSource": source, "utmCampaign": campaign, "channel": "word-of-mouth" }),
            )
        };
        let click = |link: &str, day: i64, n: f64| Clicked {
            link: link.into(),
            at: noon(day),
            n,
        };
        let order = |code: &str, total: i64, status: &str, test: bool| {
            let v = json!({ "discountCode": code, "total": total, "discount": 10, "status": status, "test": test });
            fact(2, v)
        };
        let street = tags("street", "autumn");
        let m = Marketing {
            links: &[
                link("Poster", "Street", "autumn"),
                link("Flyer", "street", "autumn"),
                link("Bio", "insta", ""),
                link("Plain", "", ""),
            ],
            coupons: &[fact(1, json!({ "code": "ten", "usedCount": 12 }))],
            arrivals: [
                Arrivals {
                    visits: vec![
                        (street.clone(), "u-1".into()),
                        (street.clone(), "u-1".into()),
                        (tags("insta", ""), "u-2".into()),
                        (tags("", ""), "u-3".into()),
                    ],
                    goals: vec![(street, 99.0), (tags("", ""), 5.0)],
                },
                Arrivals::default(),
            ],
            orders: [
                vec![
                    order("ten", 90, "paid", false),
                    order("TEN", 45, "cancelled", false),
                    order("TEN", 45, "paid", true),
                    order("", 45, "paid", false),
                ],
                vec![],
            ],
            clicks: [
                Some(vec![
                    click("poster", 13, 4.0),
                    click("flyer", 14, 2.0),
                    click("plain", 14, 9.0),
                    click("deleted", 14, 1.0),
                ]),
                None,
            ],
        };
        let w = fortnight();
        let b = links_board(&m, &w);
        let got: Vec<Option<f64>> = b.tiles.iter().map(|t| t.value).collect();
        assert_eq!(got, [16.0, 3.0, 2.0, 1.0, 1.0, 90.0, 10.0].map(Some));
        assert_eq!(
            b.tiles[0].previous, None,
            "not all of the days before was heard"
        );
        assert_eq!(b.trends[0].series[0].values[12..], [4.0, 12.0]);
        assert_eq!(b.breakdowns[0].slices[0].label, "Word of mouth");
        assert_eq!(b.breakdowns[0].slices[0].value, 15.0);
        assert_eq!(b.breakdowns[3].slices[0].value, 12.0);
        let t = b.table.unwrap();
        assert_eq!(
            t.rows[0],
            ("Plain".into(), vec![Some(9.0), None, None, None, None]),
            "the visits of a link without tags look like any other"
        );
        let row = [6.0, 2.0, 1.0, 1.0, 99.0].map(Some).to_vec();
        assert_eq!(t.rows[1], ("Poster, Flyer".into(), row));
        assert_eq!(t.rows.len(), 3);
        // Marketing told of no click yet: nobody knows, which is not zero.
        let quiet = Marketing {
            clicks: [None, None],
            ..m
        };
        let b = links_board(&quiet, &w);
        assert!(b.tiles[0].value.is_none() && b.trends.is_empty());
        assert_eq!(b.table.unwrap().rows[0].1[0], None);
    }
}
