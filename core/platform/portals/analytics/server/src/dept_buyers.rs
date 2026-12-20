//! What became of the money Finance took, and the customers of the shop (departments.rs).

use crate::business::{Board, Slice, band_slices, top_slices};
use crate::departments::{
    count, down, grouped, known, line, or, parts, rounded, sums, table, trend, up,
};
use crate::dept_money::{
    PAID, failed, inside, paid_at as paid_out_at, payout_amount, went_through,
};
use crate::facts::{self, Fact};
use crate::period::{DAY_MS, Window, rate};
use crate::worktime::words;
use mongodb::Database;
use mongodb::bson::{DateTime, doc};

const MOST_SLICES: usize = 10;
type DbResult<T> = Result<T, mongodb::error::Error>;

// ---- What became of the money ----

#[derive(Default)]
struct Money {
    payments: Vec<Fact>,
    refunds: Vec<Fact>,
    payouts: Vec<Fact>,
}

fn received_at(f: &Fact) -> Option<i64> {
    went_through(f)
        .then(|| f.instant("paidAt").or_else(|| f.first(&PAID)).or(f.created))
        .flatten()
}

fn refunded_at(f: &Fact) -> Option<i64> {
    if f.text("status") != "refunded" {
        return None;
    }
    f.instant("refundedAt").or_else(|| f.first(&["refunded"]))
}

fn number(f: &Fact, key: &str) -> f64 {
    f.num(key).unwrap_or(0.0)
}

/// What the payment provider kept, with the tax on it.
fn provider_fee(f: &Fact) -> f64 {
    number(f, "gatewayFee") + number(f, "gatewayTax")
}

fn add(list: &[&Fact], of: impl Fn(&Fact) -> f64) -> f64 {
    rounded(list.iter().map(|f| of(f)).sum())
}

/// One period of it.
struct Span<'a> {
    received: Vec<&'a Fact>,
    failed: Vec<&'a Fact>,
    refunded: Vec<&'a Fact>,
    paid_out: Vec<&'a Fact>,
}

impl<'a> Span<'a> {
    fn of(m: &'a Money, span: (i64, i64)) -> Self {
        let at = |list: &'a [Fact], when: fn(&Fact) -> Option<i64>| -> Vec<&'a Fact> {
            list.iter().filter(|f| inside(when(f), span)).collect()
        };
        Self {
            received: at(&m.payments, received_at),
            failed: at(&m.payments, |f| f.created.filter(|_| failed(f))),
            refunded: at(&m.refunds, refunded_at),
            paid_out: at(&m.payouts, paid_out_at),
        }
    }

    fn total(&self) -> f64 {
        add(&self.received, |f| number(f, "total"))
    }

    /// Where it went: what is left is the last one.
    fn went(&self) -> [(&'static str, &'static str, f64); 5] {
        let tax = add(&self.received, |f| number(f, "tax"));
        let fees = add(&self.received, provider_fee);
        let back = add(&self.refunded, |f| number(f, "amount"));
        let out = add(&self.paid_out, payout_amount);
        let rest = rounded(self.total() - tax - fees - back - out);
        [
            ("tax", "Tax", tax),
            ("fees", "Provider fees", fees),
            ("refunds", "Refunds", back),
            ("payouts", "Payouts", out),
            ("left", "Left", rest),
        ]
    }
}

fn money_board(m: &Money, w: &Window) -> Board {
    let spans = [(w.from, w.to), (w.prev_from, w.prev_to)].map(|s| Span::of(m, s));
    let both = |f: &dyn Fn(&Span) -> f64| [Some(f(&spans[0])), Some(f(&spans[1]))];
    let went = |i: usize| both(&move |s| s.went()[i].2);
    let now = &spans[0];
    let tiles = vec![
        up(
            "money-received",
            "Received",
            "currency",
            both(&|s| s.total()),
            "Payments that went through, by the day they were paid",
        ),
        down(
            "money-failed",
            "Failed",
            "currency",
            both(&|s| add(&s.failed, |f| number(f, "total"))),
            "What payments were for that are still failed, by the day they were started",
        ),
        down(
            "money-refunded",
            "Refunded",
            "currency",
            went(2),
            "Refunds that were paid back, by that day",
        ),
        down(
            "money-refunds",
            "Refunds",
            "number",
            both(&|s| s.refunded.len() as f64),
            "How many were paid back",
        ),
        up(
            "money-tax",
            "Tax",
            "currency",
            went(0),
            "Inside what was received: it goes to the tax office",
        ),
        up(
            "money-charges",
            "Fees customers paid",
            "currency",
            both(&|s| add(&s.received, |f| number(f, "fee"))),
            "Inside what was received",
        ),
        down(
            "money-fees",
            "Provider fees",
            "currency",
            went(1),
            "What the payment provider kept, with the tax on it, once it told",
        ),
        down(
            "money-payouts",
            "Paid out",
            "currency",
            went(3),
            "Payouts and withdrawals, by the day they were paid",
        ),
        up(
            "money-left",
            "Left",
            "currency",
            went(4),
            "Received, less tax, provider fees, refunds and payouts",
        ),
    ];
    let at = |list: &[&Fact], when: fn(&Fact) -> Option<i64>, of: fn(&Fact) -> f64| {
        let points = list.iter().filter_map(|f| Some((when(f)?, of(f))));
        points.collect::<Vec<_>>()
    };
    let total = |f: &Fact| number(f, "total");
    let amount = |f: &Fact| number(f, "amount");
    let moves = vec![
        line(
            "received",
            "Received",
            at(&now.received, received_at, total),
            w,
        ),
        line(
            "refunded",
            "Refunded",
            at(&now.refunded, refunded_at, amount),
            w,
        ),
        line(
            "paid-out",
            "Paid out",
            at(&now.paid_out, paid_out_at, payout_amount),
            w,
        ),
    ];
    let cuts = vec![
        line(
            "tax",
            "Tax",
            at(&now.received, received_at, |f| number(f, "tax")),
            w,
        ),
        line(
            "fees",
            "Provider fees",
            at(&now.received, received_at, provider_fee),
            w,
        ),
    ];
    let went = now.went().into_iter().filter(|(_, _, n)| *n > 0.0);
    let went = went.map(|(key, label, value)| Slice {
        key: key.into(),
        label: label.into(),
        value,
    });
    let refunds_by = |key: &str| {
        let by = sums(now.refunded.iter().copied(), |f| {
            (f.text(key).to_owned(), amount(f))
        });
        top_slices(by, MOST_SLICES, words)
    };
    let tried = now.received.iter().chain(&now.failed).copied();
    Board {
        tiles,
        trends: vec![
            trend(
                "money-moves",
                "Received, refunded and paid out",
                "currency",
                moves,
                w,
            ),
            trend("money-cuts", "Tax and provider fees", "currency", cuts, w),
        ],
        breakdowns: vec![
            parts(
                "money-went",
                "What became of it",
                "currency",
                went.collect(),
            ),
            parts(
                "money-refund-kinds",
                "Refunds by kind",
                "currency",
                refunds_by("kind"),
            ),
            parts(
                "money-refund-modes",
                "Refunds by way back",
                "currency",
                refunds_by("mode"),
            ),
        ],
        table: table(
            "By payment provider",
            &[
                ("Received", "currency"),
                ("Payments", "number"),
                ("Failed", "currency"),
                ("Tax", "currency"),
                ("Provider fees", "currency"),
                ("Fees of what was received", "percent"),
            ],
            grouped(tried, |f| or(f.text("gateway"), "No provider")),
            |l| {
                let (lost, paid): (Vec<&Fact>, Vec<&Fact>) = l.iter().partition(|f| failed(f));
                let (got, fees) = (add(&paid, total), add(&paid, provider_fee));
                vec![
                    Some(got),
                    Some(paid.len() as f64),
                    Some(add(&lost, total)),
                    Some(add(&paid, |f| number(f, "tax"))),
                    Some(fees),
                    rate(fees, got),
                ]
            },
        ),
    }
}

/// Figures that need fields of a payment Analytics did not always keep.
const OF_FIELDS: [&str; 4] = ["money-tax", "money-charges", "money-fees", "money-left"];

pub async fn money(db: &Database, org: &str, w: &Window) -> DbResult<Board> {
    // What was paid, failed or paid back in a period was told in it or later.
    let lately = || doc! { "at": { "$gte": DateTime::from_millis(w.prev_from) } };
    let all = async |of| facts::all(db, org, of, lately()).await;
    let mut payouts = all(facts::PAYOUTS).await?;
    payouts.extend(all(facts::WITHDRAWALS).await?);
    let m = Money {
        payments: all(facts::PAYMENTS).await?,
        refunds: all(facts::REFUNDS).await?,
        payouts,
    };
    let mut board = money_board(&m, w);
    let since = facts::since_field(db, org, facts::PAYMENTS, "paidAt").await?;
    for t in &mut board.tiles {
        if OF_FIELDS.contains(&t.key.as_str()) {
            known(std::slice::from_mut(t), since, w);
        }
    }
    Ok(board)
}

// ---- Customers ----

/// How long after the last order somebody is called away.
const AWAY_DAYS: i64 = 90;
/// What a complete profile has: each is kept only as filled or not.
const PROFILE: [(&str, &str); 4] = [
    ("+email", "Email"),
    ("+phone", "Phone"),
    ("+line1", "Address"),
    ("city", "City"),
];

fn has(f: &Fact, key: &str) -> bool {
    f.yes(key) || !f.text(key).is_empty()
}

fn complete(f: &Fact) -> bool {
    PROFILE.iter().all(|(key, _)| has(f, key))
}

fn status(f: &Fact, now: i64) -> &'static str {
    let last = f.instant("lastOrderAt");
    match (number(f, "orders"), last) {
        (n, _) if n < 1.0 => "never",
        (_, Some(at)) if now - at > AWAY_DAYS * DAY_MS => "away",
        (n, _) if n < 2.0 => "once",
        _ => "regular",
    }
}

const STATUSES: [(&str, &str); 4] = [
    ("never", "Never bought"),
    ("once", "Bought once"),
    ("regular", "Bought more than once"),
    ("away", "Not for 90 days"),
];

fn customers_board(all: &[Fact], now: i64, w: &Window) -> Board {
    let spans = [(w.from, w.to), (w.prev_from, w.prev_to)];
    let new = spans.map(|s| Some(count(all, |f| inside(f.created, s))));
    let active = count(all, |f| inside(f.instant("lastOrderAt"), spans[0]));
    let of_all = |is: fn(&Fact) -> bool| [rate(count(all, is), all.len() as f64), None];
    let spent: f64 = all.iter().map(|f| number(f, "spent")).sum();
    let buyers = count(all, |f| number(f, "orders") >= 1.0);
    let worth = (buyers > 0.0).then(|| rounded(spent / buyers));
    let tiles = vec![
        up(
            "customers-all",
            "Customers",
            "number",
            [Some(all.len() as f64), None],
            "Those the shop told about, as of now",
        ),
        up(
            "customers-new",
            "New",
            "number",
            new,
            "By the day they were added",
        ),
        up(
            "customers-active",
            "Active",
            "number",
            [Some(active), None],
            "Whose last order was in the period",
        ),
        up(
            "customers-worth",
            "Spent by one",
            "currency",
            [worth, None],
            "All orders of those who ever bought, per person",
        ),
        up(
            "customers-account",
            "With an account",
            "percent",
            of_all(|f| f.yes("account")),
            "Can sign in to the shop",
        ),
        up(
            "customers-marketing",
            "Want news",
            "percent",
            of_all(|f| f.yes("marketing")),
            "Agreed to marketing messages",
        ),
        up(
            "customers-complete",
            "Complete profile",
            "percent",
            of_all(complete),
            "Email, phone, address and city are filled in",
        ),
    ];
    let mut states: Vec<Slice> = STATUSES
        .iter()
        .map(|(key, label)| Slice {
            key: (*key).into(),
            label: (*label).into(),
            value: count(all, |f| status(f, now) == *key),
        })
        .collect();
    if all.is_empty() {
        states.clear();
    }
    let cities = sums(all, |f| (f.text("city").to_owned(), 1.0));
    let filled = PROFILE.iter().map(|(key, label)| Slice {
        key: key.trim_start_matches('+').into(),
        label: (*label).into(),
        value: rate(count(all, |f| has(f, key)), all.len() as f64).unwrap_or(0.0),
    });
    let orders: Vec<f64> = all.iter().map(|f| number(f, "orders")).collect();
    let bands = [
        ("0", "None", 0.0),
        ("1", "One", 1.0),
        ("2", "Two to four", 2.0),
        ("5", "Five or more", 5.0),
    ];
    let days = vec![
        line(
            "new",
            "New",
            all.iter().filter_map(|f| Some((f.created?, 1.0))),
            w,
        ),
        line(
            "active",
            "Last order",
            all.iter()
                .filter_map(|f| Some((f.instant("lastOrderAt")?, 1.0))),
            w,
        ),
    ];
    Board {
        tiles,
        trends: vec![trend(
            "customers-day",
            "New and active customers",
            "number",
            days,
            w,
        )],
        breakdowns: vec![
            parts("customers-status", "By status", "number", states),
            parts(
                "customers-city",
                "By city",
                "number",
                top_slices(cities, MOST_SLICES, str::to_owned),
            ),
            parts(
                "customers-profile",
                "What is filled in (%)",
                "percent",
                if all.is_empty() {
                    Vec::new()
                } else {
                    filled.collect()
                },
            ),
            parts(
                "customers-orders",
                "By number of orders",
                "number",
                if all.is_empty() {
                    Vec::new()
                } else {
                    band_slices(&orders, &bands)
                },
            ),
        ],
        table: table(
            "Cities",
            &[
                ("Customers", "number"),
                ("New", "number"),
                ("Bought", "percent"),
                ("Spent", "currency"),
            ],
            grouped(all, |f| or(f.text("city"), "No city")),
            |l| {
                vec![
                    Some(l.len() as f64),
                    Some(count(l, |f| inside(f.created, spans[0]))),
                    rate(count(l, |f| number(f, "orders") >= 1.0), l.len() as f64),
                    Some(add(l, |f| number(f, "spent"))),
                ]
            },
        ),
    }
}

pub async fn customers(db: &Database, org: &str, w: &Window, now: i64) -> DbResult<Board> {
    let all = facts::all(db, org, facts::CUSTOMERS, doc! {}).await?;
    Ok(customers_board(&all, now, w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fact, fortnight, noon, value};
    use serde_json::json;

    #[test]
    fn follows_the_money_until_it_is_spent() {
        let w = fortnight();
        let m = Money {
            payments: vec![
                fact(
                    2,
                    json!({ "status": "success", "total": 118, "tax": 18, "fee": 4, "gateway": "Pay", "gatewayFee": 2, "gatewayTax": 0.36, "paidAt": "2026-12-03T12:00:00Z" }),
                ),
                fact(
                    4,
                    json!({ "status": "failed", "total": 50, "gateway": "Pay" }),
                ),
                fact(5, json!({ "status": "pending", "total": 9 })),
            ],
            refunds: vec![
                fact(
                    6,
                    json!({ "status": "refunded", "amount": 20, "kind": "order", "mode": "to-source", "refundedAt": "2026-12-06T12:00:00Z" }),
                ),
                fact(6, json!({ "status": "requested", "amount": 70 })),
            ],
            payouts: vec![fact(
                7,
                json!({ "status": "paid", "approvedAmount": 30, "paidAt": "2026-12-08T12:00:00Z" }),
            )],
        };
        let b = money_board(&m, &w);
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(of("money-received"), Some(118.0));
        assert_eq!(of("money-failed"), Some(50.0));
        assert_eq!(
            (of("money-refunded"), of("money-refunds")),
            (Some(20.0), Some(1.0))
        );
        assert_eq!(
            (of("money-tax"), of("money-charges")),
            (Some(18.0), Some(4.0))
        );
        assert_eq!(
            (of("money-fees"), of("money-payouts")),
            (Some(2.36), Some(30.0))
        );
        assert_eq!(of("money-left"), Some(47.64));
        let parts: f64 = b.breakdowns[0].slices.iter().map(|s| s.value).sum();
        assert_eq!(rounded(parts), 118.0);
        assert_eq!(b.breakdowns[1].slices[0].label, "Order");
        let row = [118.0, 1.0, 50.0, 18.0, 2.36, 2.0].map(Some).to_vec();
        assert_eq!(b.table.unwrap().rows, [("Pay".into(), row)]);
    }

    #[test]
    fn customers_by_status_city_and_profile() {
        let w = fortnight();
        let now = noon(14);
        let mut old = fact(
            1,
            json!({ "city": "Pune", "orders": 5, "spent": 300, "lastOrderAt": "2026-06-01T12:00:00Z", "+email": true, "+phone": true, "+line1": true, "account": true }),
        );
        old.created = None;
        let all = [
            old,
            fact(
                3,
                json!({ "city": "Pune", "orders": 1, "spent": 100, "lastOrderAt": "2026-12-04T12:00:00Z", "+email": true }),
            ),
            fact(4, json!({ "orders": 0, "+email": true, "marketing": true })),
            fact(
                4,
                json!({ "orders": 3, "spent": 0, "lastOrderAt": "2026-12-05T12:00:00Z" }),
            ),
        ];
        let b = customers_board(&all, now, &w);
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(
            (of("customers-all"), of("customers-new")),
            (Some(4.0), Some(3.0))
        );
        assert_eq!(of("customers-active"), Some(2.0));
        assert_eq!(of("customers-worth"), Some(133.33));
        assert_eq!(of("customers-complete"), Some(25.0));
        let states: Vec<f64> = b.breakdowns[0].slices.iter().map(|s| s.value).collect();
        assert_eq!(states, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(b.breakdowns[1].slices[0].label, "Pune");
        assert_eq!(b.breakdowns[2].slices[0].value, 75.0);
        let rows = b.table.unwrap().rows;
        assert_eq!(rows[0].0, "No city");
        assert_eq!(rows[1].1, [2.0, 1.0, 100.0, 400.0].map(Some));
        let none = customers_board(&[], now, &w);
        assert!(none.breakdowns.iter().all(|b| b.slices.is_empty()));
        assert_eq!(value(&none.tiles, "customers-worth"), None);
    }
}
