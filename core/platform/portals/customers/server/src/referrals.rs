//! Friends a customer sends (`profile/friends`). A new customer joins with the code of a friend, and both get points once
//! the first order or visit of the new one is done. The shop thanks for its own orders, so those do not count here.

use crate::kit::{
    Get, conflict, find, invalid, locked, must, now_ms, patch, random_code, stamp, vals,
};
use crate::notify;
use crate::points::{self, Why};
use crate::public::{Answer, WRITE, app, customer};
use crate::screens::Page;
use crate::settings::{self, Settings};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use dashapp_sdui::ui::{
    badge, button, card, column, empty, key_values, row, section, submit, text, text_field,
};
use dashapp_sdui::{Action, Condition, Node, Screen, signal, tone};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

const MODULE: &str = "referrals";
/// Portals whose orders are not a friend's first one: the shop has rewards of its own, a deal is no visit.
const OUTSIDE: [&str; 2] = ["ecomm", "crm"];

pub fn router() -> Router<AppState> {
    Router::new().route("/public/customers/{org}/me/friends", post(came))
}

/// Whether friends are thanked now.
pub fn open(rules: &Settings) -> bool {
    rules.loyalty_on && rules.referrals_on
}

#[derive(Deserialize)]
struct Code {
    code: String,
}

async fn came(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Code>,
) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    join(&st.records, &org, &c, &b.code).await?;
    Ok(Json(json!({ "joined": true })))
}

fn first_name(c: &RecordView) -> &str {
    c.s("name").split_whitespace().next().unwrap_or("A friend")
}

/// The referral that brought a customer.
async fn brought(records: &Records, org: &str, friend: &str) -> ApiResult<Option<RecordView>> {
    let all = find(records, org, MODULE, json!({ "friend": friend })).await?;
    Ok(all.into_iter().find(|r| r.s("status") != "refused"))
}

/// Notes who sent a new customer: once for each, never themselves, and not after their first order.
pub async fn join(records: &Records, org: &str, friend: &RecordView, code: &str) -> ApiResult<()> {
    let code = code.trim().to_uppercase();
    if !open(&settings::load(records, org).await?) {
        return Err(invalid("code", "Friends' codes are not in use now."));
    }
    let of = find(records, org, "customers", json!({ "referralCode": code })).await?;
    let by = of.into_iter().next().filter(|_| !code.is_empty());
    let by = by.ok_or_else(|| invalid("code", "Nobody has this code."))?;
    if by.id == friend.id {
        return Err(invalid("code", "This is your own code."));
    }
    locked(records, org, "referrals", async {
        if brought(records, org, &friend.id).await?.is_some() {
            return Err(conflict("You already gave the code of a friend."));
        }
        if must(records, org, "customers", &friend.id).await?.f("visits") > 0.0 {
            return Err(conflict("A code is for new customers, before their first order or visit."));
        }
        let back = brought(records, org, &by.id).await?;
        if back.is_some_and(|r| r.s("customer") == friend.id) {
            return Err(invalid("code", "You sent this friend yourself."));
        }
        let v = vals(json!({
            "name": friend.s("name"), "friend": friend.id, "customer": by.id, "status": "joined", "joinedAt": stamp(now_ms()),
        }));
        records.create(org, MODULE, &v, None, &app()).await?;
        Ok(())
    })
    .await
}

/// A timeline entry changed: the first one that is done thanks both, and one that is called off later takes that back.
pub async fn heard(
    records: &Records,
    org: &str,
    rules: &Settings,
    entry: &RecordView,
    who: &Actor,
) -> ApiResult<()> {
    if OUTSIDE.contains(&entry.s("portal"))
        || brought(records, org, entry.s("customer")).await?.is_none()
    {
        return Ok(());
    }
    let told = locked(records, org, "referrals", async {
        let Some(r) = brought(records, org, entry.s("customer")).await? else {
            return Ok(None);
        };
        let done = entry.yes("counted");
        let thanks = done && r.s("status") == "joined" && open(rules);
        let back = !done && r.s("status") == "rewarded" && r.s("order") == entry.id;
        if !thanks && !back {
            return Ok(None);
        }
        let (given, friend_given) = if thanks {
            (f64::from(rules.referral_points), f64::from(rules.friend_points))
        } else {
            (-r.f("points"), -r.f("friendPoints"))
        };
        let kind = if thanks { "given" } else { "taken-back" };
        for (id, n, label) in [
            (r.s("customer"), given, "A friend you sent"),
            (r.s("friend"), friend_given, "Joined through a friend"),
        ] {
            let why = Why { kind, label, about: &r.id };
            points::change(records, org, id, n, &why, rules.expire_days, who).await?;
        }
        let v = if thanks {
            json!({ "status": "rewarded", "order": entry.id, "points": given, "friendPoints": friend_given, "doneAt": stamp(now_ms()) })
        } else {
            json!({ "status": "joined", "order": null, "points": 0, "friendPoints": 0, "doneAt": null })
        };
        let after = patch(records, org, MODULE, &r.id, &vals(v), who).await?;
        Ok(thanks.then_some(after))
    })
    .await?;
    if let Some(r) = told {
        for (id, n, why) in [
            (r.s("customer"), r.f("points"), "a friend you sent came"),
            (
                r.s("friend"),
                r.f("friendPoints"),
                "you came through a friend",
            ),
        ] {
            let c = must(records, org, "customers", id).await?;
            if n > 0.0 {
                notify::points(records, org, &c, n, why).await?;
            }
        }
    }
    Ok(())
}

/// Two records of one person were joined: the friend is the one who is left, once, and nobody is their own friend.
pub async fn joined(
    records: &Records,
    org: &str,
    into: &str,
    from: &str,
    who: &Actor,
) -> ApiResult<()> {
    for r in find(records, org, MODULE, json!({ "friend": from })).await? {
        let twice = brought(records, org, into).await?.is_some();
        let mut v = vals(json!({ "friend": into }));
        if twice && r.s("status") == "joined" {
            v.insert("status".into(), json!("refused"));
        }
        patch(records, org, MODULE, &r.id, &v, who).await?;
    }
    for r in find(
        records,
        org,
        MODULE,
        json!({ "friend": into, "customer": into }),
    )
    .await?
    {
        patch(
            records,
            org,
            MODULE,
            &r.id,
            &vals(json!({ "status": "refused" })),
            who,
        )
        .await?;
    }
    Ok(())
}

/// A customer's own code, made the first time it is needed.
async fn code_of(records: &Records, org: &str, c: &RecordView) -> ApiResult<String> {
    if !c.s("referralCode").is_empty() {
        return Ok(c.s("referralCode").to_owned());
    }
    locked(records, org, "referrals", async {
        let now = must(records, org, "customers", &c.id).await?;
        if !now.s("referralCode").is_empty() {
            return Ok(now.s("referralCode").to_owned());
        }
        let code = random_code(8);
        let v = vals(json!({ "referralCode": code }));
        patch(records, org, "customers", &c.id, &v, &app()).await?;
        Ok(code)
    })
    .await
}

/// `application/x-www-form-urlencoded` text for the address of a link.
fn escaped(text: &str) -> String {
    let one = |b: u8| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' => char::from(b).to_string(),
        _ => format!("%{b:02X}"),
    };
    text.bytes().map(one).collect()
}

/// `profile/friends`.
pub async fn screen(p: &Page<'_>) -> ApiResult<Screen> {
    let rules = settings::load(p.records, p.org).await?;
    if !open(&rules) {
        let node = empty(
            "Not now",
            "There is nothing for sending friends at the moment.",
        );
        return Ok(Screen::new("customer-friends", "Send a friend", node));
    }
    let code = code_of(p.records, p.org, &p.who).await?;
    let shop = portal_engine::tenancy::org_name(&p.records.db, p.org).await?;
    let words = format!(
        "Try {shop}! Sign in to their app and give my code {code}, and we both get something."
    );
    let gets = [
        ("You get", rules.referral_points),
        ("Your friend gets", rules.friend_points),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .map(|(who, n)| (who.to_owned(), format!("{n} points")));
    let share = Action::OpenUrl {
        url: format!("https://wa.me/?text={}", escaped(&words)),
    };
    let mut parts = vec![
        text("Your code", "label"),
        text(code, "title"),
        key_values(gets),
        text(
            "Both get the points after the first order or visit of your friend.",
            "caption",
        ),
        button("Send it on WhatsApp", "primary", vec![share]),
    ];
    let mut friends = p.own(MODULE).await?;
    friends.retain(|r| r.s("status") != "refused");
    if !friends.is_empty() {
        parts.push(section("Friends who came", friends.iter().map(friend_row)));
    }
    if p.who.f("visits") == 0.0 && brought(p.records, p.org, &p.who.id).await?.is_none() {
        parts.push(asks_code(p));
    }
    Ok(
        Screen::new("customer-friends", "Send a friend", column(parts))
            .form("friend", &[("code", json!(""))]),
    )
}

/// One friend, with no more than a first name.
fn friend_row(r: &RecordView) -> Node {
    let (word, colour) = if r.s("status") == "rewarded" {
        (format!("+{}", r.f("points")), tone::SUCCESS)
    } else {
        ("Joined".to_owned(), tone::NEUTRAL)
    };
    row([text(first_name(r), "body"), badge(word, colour)])
}

fn asks_code(p: &Page<'_>) -> Node {
    let then = vec![Action::toast("Thank you", tone::SUCCESS), Action::Reload];
    let body: Value = json!({ "code": signal("friend.code") });
    let send = Action::send("POST", p.at("/friends"), body, "friend", then);
    card(
        Some("Did a friend send you?"),
        [
            text_field("friend.code", "Their code", "friend.errors", "code"),
            submit(
                "Use it",
                "friend.busy",
                Some(Condition::not_empty("friend.code")),
                vec![send],
            ),
        ],
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn words_fit_in_a_link() {
        assert_eq!(super::escaped("Hi A&B é"), "Hi%20A%26B%20%C3%A9");
    }
}
