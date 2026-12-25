//! Messages and what they cost, campaigns by channel, and content on its way to being published (departments.rs).

use crate::business::{Board, Slice, top_slices};
use crate::departments::{
    average, count, down, grouped, line, made, or, parts, rounded, sums, table, trend, up,
};
use crate::facts::{self, Fact};
use crate::period::{DAY_MS, Window, rate};
use crate::worktime::words;
use mongodb::Database;

const MOST_SLICES: usize = 10;
type DbResult<T> = Result<T, mongodb::error::Error>;

/// Whether a record is or ever was in one of these states.
pub fn got_to(f: &Fact, states: &[&str]) -> bool {
    states.contains(&f.text("status")) || f.first(states).is_some()
}

fn number(f: &Fact, key: &str) -> f64 {
    f.num(key).unwrap_or(0.0)
}

fn total(list: &[&Fact], key: &str) -> f64 {
    rounded(list.iter().map(|f| number(f, key)).sum())
}

/// The share of those in `of` that `is` takes, in percent.
fn share(list: &[&Fact], is: impl Fn(&Fact) -> bool, of: impl Fn(&Fact) -> bool) -> Option<f64> {
    rate(count(list, |f| is(f)), count(list, |f| of(f)))
}

/// A channel as people write it.
pub fn channel(key: &str) -> String {
    match key {
        "sms" => "SMS".into(),
        "whatsapp" => "WhatsApp".into(),
        "linkedin" => "LinkedIn".into(),
        "youtube" => "YouTube".into(),
        "x" => "X".into(),
        "" => "No channel".into(),
        other => words(other),
    }
}

/// By the day the record was made.
fn points<'a>(
    list: &[&'a Fact],
    of: impl Fn(&Fact) -> f64 + 'a,
) -> impl Iterator<Item = (i64, f64)> + 'a {
    let list = list.to_vec();
    list.into_iter()
        .filter_map(move |f| Some((f.created?, of(f))))
}

fn one_if(yes: bool) -> f64 {
    f64::from(u8::from(yes))
}

fn refs(list: &[Vec<Fact>; 2], is: fn(&Fact) -> bool) -> [Vec<&Fact>; 2] {
    [0, 1].map(|i| list[i].iter().filter(|f| is(f)).collect())
}

// ---- Messages ----

const OUT: [&str; 3] = ["sent", "delivered", "read"];

fn went_out(f: &Fact) -> bool {
    got_to(f, &OUT)
}

fn delivered(f: &Fact) -> bool {
    got_to(f, &OUT[1..])
}

fn read(f: &Fact) -> bool {
    got_to(f, &OUT[2..])
}

fn failed(f: &Fact) -> bool {
    f.text("status") == "failed"
}

/// It went out or could not: a draft or a message still waiting says nothing yet.
fn ended(f: &Fact) -> bool {
    went_out(f) || failed(f)
}

fn is_message(f: &Fact) -> bool {
    f.text("origin") != "test"
}

/// What one message costs: of those that went out with a price.
fn each(list: &[&Fact]) -> Option<f64> {
    let priced = list.iter().filter(|f| went_out(f));
    let priced: Vec<f64> = priced
        .filter_map(|f| f.num("cost"))
        .filter(|c| *c > 0.0)
        .collect();
    // A message costs little: cents would hide the difference between two purposes.
    let n = priced.len() as f64;
    (n > 0.0).then(|| (priced.iter().sum::<f64>() / n * 10_000.0).round() / 10_000.0)
}

fn messages_board(all: &[Vec<Fact>; 2], w: &Window) -> Board {
    let lists = refs(all, is_message);
    let both = |f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&lists[0]), f(&lists[1])];
    let now = &lists[0];
    let tiles = vec![
        up(
            "messages-sent",
            "Went out",
            "number",
            both(&|l| Some(count(l, |f| went_out(f)))),
            "By the day they were written; tests do not count",
        ),
        up(
            "messages-delivered",
            "Delivered",
            "percent",
            both(&|l| share(l, delivered, went_out)),
            "Of those that went out; only where the provider says so",
        ),
        up(
            "messages-read",
            "Read",
            "percent",
            both(&|l| share(l, read, went_out)),
            "Of those that went out; only where the provider says so",
        ),
        down(
            "messages-failed",
            "Failed",
            "percent",
            both(&|l| share(l, failed, ended)),
            "Of those that went out or failed",
        ),
        down(
            "messages-cost",
            "Cost",
            "currency",
            both(&|l| Some(total(l, "cost"))),
            "What Communications wrote down per message",
        ),
        down(
            "messages-each",
            "Cost of one",
            "currency",
            both(&each),
            "Of messages that went out with a price",
        ),
        up(
            "messages-free",
            "Without a cost",
            "percent",
            both(&|l| share(l, |f| went_out(f) && number(f, "cost") <= 0.0, went_out)),
            "Went out free, or its price is not set",
        ),
    ];
    let days = vec![
        line("out", "Went out", points(now, |f| one_if(went_out(f))), w),
        line("read", "Read", points(now, |f| one_if(read(f))), w),
        line("failed", "Failed", points(now, |f| one_if(failed(f))), w),
    ];
    let of_campaigns = |yes: bool| {
        points(now, move |f| {
            number(f, "cost") * one_if((f.text("origin") == "campaign") == yes)
        })
    };
    let cost = vec![
        line("campaigns", "Campaigns", of_campaigns(true), w),
        line("rest", "All other messages", of_campaigns(false), w),
    ];
    let cost_by = |key: &str, label: fn(&str) -> String| {
        let by = sums(now.iter().copied(), |f| {
            (f.text(key).to_owned(), number(f, "cost"))
        });
        top_slices(by, MOST_SLICES, label)
    };
    let place = |f: &Fact| {
        let purpose = or(f.text("category"), "no purpose");
        format!("{}: {}", channel(f.text("channel")), purpose)
    };
    Board {
        tiles,
        trends: vec![
            trend("messages-day", "Messages", "number", days, w),
            trend("messages-cost-day", "Cost", "currency", cost, w),
        ],
        breakdowns: vec![
            parts(
                "messages-purposes",
                "Cost by purpose",
                "currency",
                cost_by("category", words),
            ),
            parts(
                "messages-channels",
                "Cost by channel",
                "currency",
                cost_by("channel", channel),
            ),
        ],
        table: table(
            "By channel and purpose",
            &[
                ("Went out", "number"),
                ("Delivered", "percent"),
                ("Read", "percent"),
                ("Failed", "percent"),
                ("Cost", "currency"),
                ("Cost of one", "currency"),
            ],
            grouped(now.iter().copied(), place),
            |l| {
                vec![
                    Some(count(l, |f| went_out(f))),
                    share(l, delivered, went_out),
                    share(l, read, went_out),
                    share(l, failed, ended),
                    Some(total(l, "cost")),
                    each(l),
                ]
            },
        ),
    }
}

pub async fn messages(db: &Database, org: &str, w: &Window) -> DbResult<Board> {
    let all = made(db, org, facts::MESSAGES, w).await?;
    Ok(messages_board(&all, w))
}

// ---- Campaigns ----

fn filled(f: &Fact, key: &str) -> bool {
    !f.text(key).is_empty()
}

fn opened(f: &Fact) -> bool {
    filled(f, "openedAt") || filled(f, "clickedAt")
}

fn clicked(f: &Fact) -> bool {
    filled(f, "clickedAt")
}

fn left(f: &Fact) -> bool {
    filled(f, "unsubscribedAt")
}

/// The people campaigns wrote to, and the campaigns with what was spent on them.
struct Campaigns {
    people: [Vec<Fact>; 2],
    campaigns: [Vec<Fact>; 2],
}

fn campaigns_board(c: &Campaigns, w: &Window) -> Board {
    let people = refs(&c.people, |_| true);
    let runs = refs(&c.campaigns, |_| true);
    let both = |f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&people[0]), f(&people[1])];
    let of_runs = |f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&runs[0]), f(&runs[1])];
    let now = &people[0];
    let tiles = vec![
        up(
            "campaigns-new",
            "New campaigns",
            "number",
            of_runs(&|l| Some(l.len() as f64)),
            "By the day they were made",
        ),
        up(
            "campaigns-sent",
            "Messages that went out",
            "number",
            both(&|l| Some(count(l, |f| went_out(f)))),
            "One per person and campaign",
        ),
        up(
            "campaigns-delivered",
            "Delivered",
            "percent",
            both(&|l| share(l, delivered, went_out)),
            "Of those that went out",
        ),
        up(
            "campaigns-opened",
            "Read",
            "percent",
            both(&|l| share(l, opened, went_out)),
            "Opened an email or read a message",
        ),
        up(
            "campaigns-clicked",
            "Clicked",
            "percent",
            both(&|l| share(l, clicked, went_out)),
            "Of those that went out",
        ),
        down(
            "campaigns-failed",
            "Failed",
            "percent",
            both(&|l| share(l, failed, ended)),
            "Of those that went out or failed",
        ),
        down(
            "campaigns-left-out",
            "Left out",
            "number",
            both(&|l| Some(count(l, |f| f.text("status") == "skipped"))),
            "Not written to: no address, or they asked for no messages",
        ),
        down(
            "campaigns-unsubscribed",
            "Unsubscribed",
            "number",
            both(&|l| Some(count(l, |f| left(f)))),
            "Asked for no more after a campaign",
        ),
        down(
            "campaigns-spend",
            "Spent",
            "currency",
            of_runs(&|l| Some(total(l, "spend"))),
            "What is written on the campaigns made in the period",
        ),
        up(
            "campaigns-revenue",
            "Revenue",
            "currency",
            both(&|l| Some(total(l, "revenue"))),
            "From people a campaign wrote to",
        ),
    ];
    let of = |is: fn(&Fact) -> bool| points(now, move |f| one_if(is(f)));
    let days = vec![
        line("out", "Went out", of(went_out), w),
        line("read", "Read", of(opened), w),
        line("clicked", "Clicked", of(clicked), w),
        line("failed", "Failed", of(failed), w),
    ];
    let spent = sums(runs[0].iter().copied(), |f| {
        (f.text("channel").to_owned(), number(f, "spend"))
    });
    let states = sums(runs[0].iter().copied(), |f| {
        (f.text("status").to_owned(), 1.0)
    });
    let best = grouped(now.iter().copied(), |f| {
        or(f.text("campaignName"), "No name")
    });
    let best = best
        .into_iter()
        .map(|(name, l)| (name, count(&l, |f| opened(f))));
    let best = best.filter(|(_, n)| *n > 0.0).collect();
    let mut groups = grouped(now.iter().copied(), |f| channel(f.text("channel")));
    let spends = grouped(runs[0].iter().copied(), |f| channel(f.text("channel")));
    for name in spends.keys() {
        groups.entry(name.clone()).or_default();
    }
    let named = groups.into_iter().map(|(name, l)| {
        let spend = spends.get(&name).map(|runs| total(runs, "spend"));
        (name, vec![(l, spend)])
    });
    Board {
        tiles,
        trends: vec![trend(
            "campaigns-day",
            "Messages of campaigns",
            "number",
            days,
            w,
        )],
        breakdowns: vec![
            parts(
                "campaigns-best",
                "Read most",
                "number",
                top_slices(best, MOST_SLICES, str::to_owned),
            ),
            parts(
                "campaigns-spend",
                "Spent by channel",
                "currency",
                top_slices(spent, MOST_SLICES, channel),
            ),
            parts(
                "campaigns-state",
                "New campaigns by state",
                "number",
                top_slices(states, MOST_SLICES, words),
            ),
        ],
        table: table(
            "By channel",
            &[
                ("Went out", "number"),
                ("Delivered", "percent"),
                ("Read", "percent"),
                ("Clicked", "percent"),
                ("Failed", "percent"),
                ("Spent", "currency"),
            ],
            named.collect(),
            |one: &[(Vec<&Fact>, Option<f64>)]| {
                let (l, spend) = &one[0];
                vec![
                    Some(count(l, |f| went_out(f))),
                    share(l, delivered, went_out),
                    share(l, opened, went_out),
                    share(l, clicked, went_out),
                    share(l, failed, ended),
                    *spend,
                ]
            },
        ),
    }
}

pub async fn campaigns(db: &Database, org: &str, w: &Window) -> DbResult<Board> {
    let c = Campaigns {
        people: made(db, org, facts::RECIPIENTS, w).await?,
        campaigns: made(db, org, facts::CAMPAIGNS, w).await?,
    };
    Ok(campaigns_board(&c, w))
}

// ---- Content ----

/// The states on the way to being published, in order, as a funnel names them.
type Way = [(&'static str, &'static str)];

const CONTENT: &Way = &[
    ("idea", "Planned"),
    ("drafting", "Being made"),
    ("in-review", "In review"),
    ("scheduled", "Scheduled"),
    ("published", "Published"),
];
const POSTS: &Way = &[
    ("draft", "Written"),
    ("pending-approval", "Waiting for approval"),
    ("scheduled", "Scheduled"),
    ("queued", "Being posted"),
    ("published", "Published"),
];

/// How many got to each step or past it; the first step is everything.
fn funnel(list: &[&Fact], way: &Way) -> Vec<Slice> {
    if list.is_empty() {
        return Vec::new();
    }
    let keys: Vec<&str> = way.iter().map(|(k, _)| *k).collect();
    let step = |(i, (key, label)): (usize, &(&str, &str))| Slice {
        key: (*key).into(),
        label: (*label).into(),
        value: if i == 0 {
            list.len() as f64
        } else {
            count(list, |f| got_to(f, &keys[i..]))
        },
    };
    way.iter().enumerate().map(step).collect()
}

fn published(f: &Fact) -> bool {
    got_to(f, &["published"])
}

fn days_to_publish(f: &Fact) -> Option<f64> {
    let took = f.first(&["published"])? - f.created?;
    (took >= 0).then_some(took as f64 / DAY_MS as f64)
}

fn content_board(content: &[Vec<Fact>; 2], posts: &[Vec<Fact>; 2], w: &Window) -> Board {
    let (content, posts) = (refs(content, |_| true), refs(posts, |_| true));
    let of = |f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&content[0]), f(&content[1])];
    let of_posts = |f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&posts[0]), f(&posts[1])];
    let tiles = vec![
        up(
            "content-planned",
            "Planned",
            "number",
            of(&|l| Some(l.len() as f64)),
            "New entries of the content plan",
        ),
        up(
            "content-published",
            "Published",
            "percent",
            of(&|l| share(l, published, |_| true)),
            "Of what was planned in the period",
        ),
        down(
            "content-days",
            "Days to publish",
            "days",
            of(&|l| average(l.iter().filter_map(|f| days_to_publish(f)))),
            "From the plan to being published, on average",
        ),
        up(
            "content-posts",
            "Social posts",
            "number",
            of_posts(&|l| Some(l.len() as f64)),
            "Written in the period",
        ),
        up(
            "content-posts-out",
            "Posts published",
            "percent",
            of_posts(&|l| share(l, published, |_| true)),
            "Of the posts written in the period",
        ),
        down(
            "content-posts-failed",
            "Posts that failed",
            "number",
            of_posts(&|l| Some(count(l, |f| failed(f)))),
            "Could not be posted",
        ),
        up(
            "content-views",
            "Views",
            "number",
            of_posts(&|l| Some(total(l, "views"))),
            "Of the posts written in the period, as the networks count them",
        ),
    ];
    let days = vec![
        line("planned", "Planned", points(&content[0], |_| 1.0), w),
        line("posts", "Social posts", points(&posts[0], |_| 1.0), w),
        line(
            "published",
            "Published",
            content[0]
                .iter()
                .chain(&posts[0])
                .filter_map(|f| Some((f.first(&["published"])?, 1.0))),
            w,
        ),
    ];
    let all = content[0].iter().chain(&posts[0]).copied();
    let place = |f: &Fact| {
        let network = f.text("network");
        channel(if network.is_empty() {
            f.text("channel")
        } else {
            network
        })
    };
    Board {
        tiles,
        trends: vec![trend(
            "content-day",
            "Made and published",
            "number",
            days,
            w,
        )],
        breakdowns: vec![
            parts(
                "content-way",
                "From plan to published",
                "number",
                funnel(&content[0], CONTENT),
            ),
            parts(
                "content-posts-way",
                "Social posts, from draft to published",
                "number",
                funnel(&posts[0], POSTS),
            ),
        ],
        table: table(
            "By channel",
            &[
                ("Made", "number"),
                ("Published", "percent"),
                ("Days to publish", "days"),
                ("Views", "number"),
            ],
            grouped(all, place),
            |l| {
                vec![
                    Some(l.len() as f64),
                    share(l, published, |_| true),
                    average(l.iter().filter_map(|f| days_to_publish(f))),
                    Some(total(l, "views")),
                ]
            },
        ),
    }
}

pub async fn content(db: &Database, org: &str, w: &Window) -> DbResult<Board> {
    let content = made(db, org, facts::CONTENT, w).await?;
    let posts = made(db, org, facts::POSTS, w).await?;
    Ok(content_board(&content, &posts, w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fact, fortnight, noon, value};
    use serde_json::json;

    #[test]
    fn a_message_costs_by_channel_and_purpose() {
        let w = fortnight();
        let one = |day, status: &str, cost: f64, category: &str| {
            fact(
                day,
                json!({ "channel": "whatsapp", "category": category, "status": status, "cost": cost, "origin": "campaign" }),
            )
        };
        let mut seen = one(2, "read", 0.8, "marketing");
        seen.reached.insert("delivered".into(), noon(2));
        let now = vec![
            seen,
            one(3, "sent", 0.4, "marketing"),
            one(3, "failed", 0.0, "marketing"),
            one(4, "delivered", 0.0, "service"),
            one(4, "queued", 0.0, "service"),
            fact(
                4,
                json!({ "channel": "sms", "status": "sent", "cost": 9, "origin": "test" }),
            ),
        ];
        let b = messages_board(&[now, vec![]], &w);
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(of("messages-sent"), Some(3.0));
        assert_eq!(of("messages-delivered"), Some(66.7));
        assert_eq!(of("messages-read"), Some(33.3));
        assert_eq!(of("messages-failed"), Some(25.0));
        assert_eq!(
            (of("messages-cost"), of("messages-each")),
            (Some(1.2), Some(0.6))
        );
        assert_eq!(of("messages-free"), Some(33.3));
        let of_campaigns = b.trends[1].series[0].values.iter().sum();
        assert_eq!(rounded(of_campaigns), 1.2);
        let rows = b.table.unwrap().rows;
        assert_eq!(rows[0].0, "WhatsApp: marketing");
        assert_eq!(rows[0].1[4..], [Some(1.2), Some(0.6)]);
        assert_eq!(rows[1].1[5], None, "nothing of it had a price");
    }

    #[test]
    fn campaigns_are_compared_by_channel() {
        let w = fortnight();
        let person = |channel: &str, status: &str, opened: &str| {
            fact(
                3,
                json!({ "channel": channel, "status": status, "openedAt": opened, "campaignName": "Diwali", "revenue": 5 }),
            )
        };
        let run =
            |channel: &str, spend: i64| fact(3, json!({ "channel": channel, "spend": spend }));
        let c = Campaigns {
            people: [
                vec![
                    person("email", "delivered", "2026-12-03T13:00:00Z"),
                    person("email", "sent", ""),
                    person("whatsapp", "failed", ""),
                    person("whatsapp", "skipped", ""),
                ],
                vec![],
            ],
            campaigns: [vec![run("email", 100), run("events", 40)], vec![]],
        };
        let b = campaigns_board(&c, &w);
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(of("campaigns-opened"), Some(50.0));
        assert_eq!(of("campaigns-failed"), Some(33.3));
        assert_eq!(of("campaigns-left-out"), Some(1.0));
        assert_eq!(of("campaigns-spend"), Some(140.0));
        assert_eq!(b.breakdowns[0].slices[0].label, "Diwali");
        let rows = b.table.unwrap().rows;
        let row = |name: &str| &rows.iter().find(|r| r.0 == name).unwrap().1;
        assert_eq!(
            row("Email")[2..],
            [Some(50.0), Some(0.0), Some(0.0), Some(100.0)]
        );
        assert_eq!(row("WhatsApp")[4..], [Some(100.0), None]);
        assert_eq!(row("Events")[5], Some(40.0));
    }

    #[test]
    fn content_is_followed_until_it_is_published() {
        let w = fortnight();
        let mut out = fact(2, json!({ "status": "published", "channel": "youtube" }));
        out.reached.insert("published".into(), noon(6));
        let plan = vec![
            out,
            fact(3, json!({ "status": "in-review", "channel": "website" })),
            fact(3, json!({ "status": "idea" })),
        ];
        let posts = vec![fact(
            3,
            json!({ "status": "published", "network": "youtube", "views": 30 }),
        )];
        let b = content_board(&[plan, vec![]], &[posts, vec![]], &w);
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(
            (of("content-published"), of("content-days")),
            (Some(33.3), Some(4.0))
        );
        let way: Vec<f64> = b.breakdowns[0].slices.iter().map(|s| s.value).collect();
        assert_eq!(way, [3.0, 2.0, 2.0, 1.0, 1.0]);
        let rows = b.table.unwrap().rows;
        assert_eq!(
            rows[0],
            (
                "YouTube".into(),
                vec![Some(2.0), Some(100.0), Some(4.0), Some(30.0)]
            )
        );
        assert!(funnel(&[], POSTS).is_empty());
    }
}
