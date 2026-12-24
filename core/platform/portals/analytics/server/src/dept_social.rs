//! The dashboard of social accounts, from what Marketing tells: the followers of each account
//! (`marketing.channels.*`, remembered once a day) and what people did with the posts (`marketing.posts.*`).

use crate::business::Board;
use crate::departments::{
    carried, count, down, grouped, line, made, parts, sums, table, trend, up,
};
use crate::dept_reach::{channel, got_to};
use crate::facts::{self, Fact};
use crate::period::{Window, round1};
use crate::readings::{self, FOLLOWERS, Reading};
use mongodb::Database;
use mongodb::bson::Document;
use std::collections::{BTreeMap, HashMap, HashSet};

pub const AREA: &str = "social";
const REACTIONS: [&str; 3] = ["likes", "comments", "shares"];

fn sum(list: &[&Fact], key: &str) -> f64 {
    list.iter().filter_map(|f| f.num(key)).sum()
}

fn reactions(list: &[&Fact]) -> f64 {
    REACTIONS.iter().map(|k| sum(list, k)).sum()
}

fn published(f: &Fact) -> bool {
    got_to(f, &["published"])
}

fn on_a_network(f: &Fact) -> bool {
    !f.text("network").is_empty()
}

/// The accounts of a network, and its posts.
type Network<'a> = (Vec<&'a Fact>, Vec<&'a Fact>);

/// Followers per account at an instant: the last that was told by then.
fn followers_at(told: &[(String, i64, f64)], at: i64) -> HashMap<&str, f64> {
    let by_then = told.iter().filter(|(_, t, _)| *t < at);
    by_then.map(|(id, _, n)| (id.as_str(), *n)).collect()
}

/// Followers told of accounts that still exist, the oldest first.
fn known_accounts(list: &[Reading], accounts: &[&Fact]) -> Vec<(String, i64, f64)> {
    let ids: HashSet<&str> = accounts.iter().map(|a| a.id.as_str()).collect();
    let all = list.iter().flat_map(|r| r.parts.iter().map(|p| (r.at, p)));
    all.filter(|(_, (id, _))| ids.contains(id.as_str()))
        .filter_map(|(at, (id, v))| Some((id.clone(), at, *v.get(FOLLOWERS)?)))
        .collect()
}

pub fn board(
    accounts: &[Fact],
    told: &[Reading],
    [now, before]: [&[Fact]; 2],
    w: &Window,
) -> Board {
    let accounts: Vec<&Fact> = accounts.iter().filter(|a| on_a_network(a)).collect();
    let told = known_accounts(told, &accounts);
    let out = |l: &[Fact]| -> Vec<Fact> { l.iter().filter(|f| published(f)).cloned().collect() };
    let (now, before) = (out(now), out(before));
    let (now, before): (Vec<&Fact>, Vec<&Fact>) = (now.iter().collect(), before.iter().collect());
    let both = |f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&now), f(&before)];
    let followers = [w.to, w.prev_to].map(|at| {
        let known = followers_at(&told, at);
        (!known.is_empty()).then(|| known.values().sum::<f64>())
    });
    let lost = count(&accounts, |a| {
        ["reconnect", "error"].contains(&a.text("status"))
    });
    let each = |l: &[&Fact]| (!l.is_empty()).then(|| round1(reactions(l) / l.len() as f64));
    let tiles = vec![
        up(
            "social-followers",
            "Followers",
            "number",
            followers,
            "Of all accounts, at the end of the period.",
        ),
        up(
            "social-accounts",
            "Accounts",
            "number",
            [Some(accounts.len() as f64), None],
            "Connected now.",
        ),
        down(
            "social-lost",
            "Accounts to reconnect",
            "number",
            [Some(lost), None],
            "Marketing cannot read or post to them now.",
        ),
        up(
            "social-posts",
            "Posts published",
            "number",
            both(&|l| Some(l.len() as f64)),
            "Written in the period and published since.",
        ),
        up(
            "social-reactions",
            "Reactions",
            "number",
            both(&|l| Some(reactions(l))),
            "Likes, comments and shares of these posts.",
        ),
        up(
            "social-each",
            "Reactions per post",
            "number",
            both(&each),
            "",
        ),
        up(
            "social-views",
            "Views",
            "number",
            both(&|l| Some(sum(l, "views"))),
            "As the networks count them; not every network tells.",
        ),
    ];
    let course = carried("followers", "Followers", told.iter().cloned(), w, |l| {
        Some(l.iter().sum())
    });
    let mut trends: Vec<_> = course
        .map(|c| c.titled("social-growth", "Followers", "number"))
        .into_iter()
        .collect();
    let posts = now.iter().filter_map(|f| Some((f.created?, 1.0)));
    let liked = now
        .iter()
        .filter_map(|f| Some((f.created?, reactions(&[f]))));
    trends.push(trend(
        "social-days",
        "Posts and their reactions, by the day they were written",
        "number",
        vec![
            line("posts", "Posts", posts, w),
            line("reactions", "Reactions", liked, w),
        ],
        w,
    ));
    let (last, first) = (followers_at(&told, w.to), followers_at(&told, w.from));
    let network = |f: &&Fact| channel(f.text("network"));
    let mut rows: BTreeMap<String, Vec<Network>> = BTreeMap::new();
    for (name, list) in grouped(accounts.iter().copied(), |f| network(&f)) {
        rows.entry(name).or_insert_with(|| vec![(vec![], vec![])])[0].0 = list;
    }
    for (name, list) in grouped(now.iter().copied(), |f| network(&f)) {
        rows.entry(name).or_insert_with(|| vec![(vec![], vec![])])[0].1 = list;
    }
    let table = table(
        "By network",
        &[
            ("Followers", "number"),
            ("Gained", "number"),
            ("Posts", "number"),
            ("Likes", "number"),
            ("Comments", "number"),
            ("Shares", "number"),
            ("Views", "number"),
        ],
        rows,
        |one| {
            let (accounts, posts) = &one[0];
            let of = |at: &HashMap<&str, f64>| {
                let known: Vec<f64> = accounts
                    .iter()
                    .filter_map(|a| at.get(a.id.as_str()).copied())
                    .collect();
                (!known.is_empty()).then(|| known.iter().sum::<f64>())
            };
            // An account that was not known when the period began gained nothing that can be told.
            let gained: Vec<f64> = accounts
                .iter()
                .filter_map(|a| Some(last.get(a.id.as_str())? - first.get(a.id.as_str())?))
                .collect();
            vec![
                of(&last),
                (!gained.is_empty()).then(|| gained.iter().sum()),
                Some(posts.len() as f64),
                Some(sum(posts, "likes")),
                Some(sum(posts, "comments")),
                Some(sum(posts, "shares")),
                Some(sum(posts, "views")),
            ]
        },
    );
    let formats = sums(now.iter().copied(), |f| {
        (f.text("format").to_owned(), reactions(&[f]))
    });
    let slices = crate::business::top_slices(formats, 10, crate::worktime::words);
    Board {
        tiles,
        trends,
        breakdowns: vec![parts(
            "social-formats",
            "Reactions by kind of post",
            "number",
            slices,
        )],
        table,
    }
}

pub async fn social(db: &Database, org: &str, w: &Window) -> Result<Board, mongodb::error::Error> {
    let accounts = facts::all(db, org, facts::ACCOUNTS, Document::new()).await?;
    let told = readings::between(db, org, FOLLOWERS, (0, w.to)).await?;
    let [now, before] = made(db, org, facts::POSTS, w).await?;
    Ok(board(&accounts, &told, [&now, &before], w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fact, fortnight, noon, value};
    use serde_json::json;

    fn account(id: &str, network: &str, status: &str) -> Fact {
        Fact {
            id: id.into(),
            ..fact(1, json!({ "network": network, "status": status }))
        }
    }

    fn told(id: &str, day: i64, n: f64) -> Reading {
        let v = HashMap::from([(FOLLOWERS.to_owned(), n)]);
        Reading {
            at: noon(day),
            parts: vec![(id.into(), v)],
            ..Reading::default()
        }
    }

    #[test]
    fn followers_are_the_last_told_and_posts_the_published_ones() {
        let accounts = [
            account("a", "instagram", "connected"),
            account("b", "x", "reconnect"),
            account("mail", "", ""),
        ];
        let list = [
            told("a", -20, 90.0),
            told("a", 2, 100.0),
            told("gone", 2, 999.0),
            told("b", 5, 10.0),
            told("a", 6, 130.0),
        ];
        let mut post = fact(
            4,
            json!({ "network": "instagram", "format": "reel", "status": "published", "likes": 7, "comments": 2, "shares": 1, "views": 50 }),
        );
        post.reached.insert("published".into(), noon(4));
        let draft = fact(
            5,
            json!({ "network": "instagram", "status": "draft", "likes": 9 }),
        );
        let b = board(&accounts, &list, [&[post, draft], &[]], &fortnight());
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(
            (of("social-followers"), b.tiles[0].previous),
            (Some(140.0), Some(90.0))
        );
        assert_eq!(
            (of("social-accounts"), of("social-lost")),
            (Some(2.0), Some(1.0))
        );
        assert_eq!(
            (
                of("social-posts"),
                of("social-reactions"),
                of("social-each")
            ),
            (Some(1.0), Some(10.0), Some(10.0))
        );
        assert_eq!(
            b.trends[0].series[0].values[..6],
            [90.0, 100.0, 100.0, 100.0, 110.0, 140.0]
        );
        let t = b.table.unwrap();
        assert_eq!(
            t.rows[0],
            (
                "Instagram".into(),
                [130.0, 40.0, 1.0, 7.0, 2.0, 1.0, 50.0].map(Some).to_vec()
            )
        );
        assert_eq!((t.rows[1].0.as_str(), t.rows[1].1[1]), ("X", None));
        assert_eq!(b.breakdowns[0].slices[0].label, "Reel");
    }
}
