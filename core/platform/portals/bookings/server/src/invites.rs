//! Others who come along or join a call: whoever books gives their addresses, and each of them gets the invite once the
//! booking is sure, and hears of a new time or that it is off. Their link shows the visit and their ticket and nothing
//! else: only the booker can move or cancel.
//!
//! In a booking of several people the first address is that of the second person, and so on, so nobody gets in without
//! a place. An appointment that is for one booking alone may have [`ALONE`] guests who take no place: a call with
//! colleagues.

use crate::bookings::{self, Booking, MODULE};
use crate::cx::{Cx, Read, Tx, Values, bad, taken};
use crate::lengths;
use crate::notices::{Letter, facts, new_key, page};
use crate::setup::Setup;
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};

/// How many addresses an appointment for one booking alone may have.
const ALONE: i64 = 10;
/// How many may be added to one booking after it was made, so that nobody writes to the whole world with it.
const LATER: i64 = 50;

/// Somebody who gets the invite.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Invite {
    pub email: String,
    /// Hashes of the private links that show them the visit.
    pub keys: Vec<String>,
    /// They have the invite, so they hear of changes.
    pub told: bool,
}

/// How many addresses a service may have whatever the number of people; 0: one for each person after the first.
pub fn alone(service: &Values) -> i64 {
    if lengths::chosen(service) || service.n("seats") <= 1 {
        ALONE
    } else {
        0
    }
}

/// The addresses in what was typed: one on each line, or with commas between them.
pub fn clean(given: &[String], own: &str, most: i64) -> ApiResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    let words = given
        .iter()
        .flat_map(|g| g.split(|c: char| c.is_whitespace() || c == ',' || c == ';'));
    for word in words.filter(|w| !w.is_empty()) {
        let email = word.to_lowercase();
        if !is_email(&email) {
            let word: String = word.chars().take(60).collect();
            return Err(bad("invites", format!("{word} is not an email address.")));
        }
        if email != own && !out.contains(&email) {
            out.push(email);
        }
    }
    if i64::try_from(out.len()).unwrap_or(i64::MAX) > most {
        let why = match most {
            0 => "Book for more people to invite somebody.".to_owned(),
            _ => format!("You can invite at most {most}."),
        };
        return Err(bad("invites", why));
    }
    Ok(out)
}

/// How many this booking may have.
pub fn most(b: &Booking) -> i64 {
    b.detail.alone.max(b.rec.v.n("guests") - 1)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum News {
    New,
    Changed,
    Off,
}

fn letter(
    tx: &Tx<'_>,
    setup: &Setup,
    b: &Booking,
    i: usize,
    one: &mut Invite,
    news: News,
) -> Letter {
    let v = &b.rec.v;
    let (what, by) = (v.s("what"), v.s("name"));
    let (subject, line) = match news {
        News::New => (
            format!("You are invited: {what}"),
            format!("{by} invites you."),
        ),
        News::Changed => (
            format!("Changed: {what}"),
            format!("The visit {by} invited you to has changed."),
        ),
        News::Off => (
            format!("Cancelled: {what}"),
            format!("The visit {by} invited you to is off for you."),
        ),
    };
    let mut lines = vec![line];
    let mut link = None;
    if news != News::Off {
        lines.push(b.detail.prepare.clone());
        if !b.link().is_empty() {
            lines.push(format!("Join here: {}", b.link()));
        }
        let key = new_key(&mut one.keys);
        let to = page(tx.cx.org, &format!("/invite#{key}"));
        link = Some(("See it and add it to your calendar", to));
    }
    let guest = b.detail.guests.get(i + 1);
    // What was paid is between the booker and the team.
    let shown = ["What", "Ticket", "When", "Where", "With"];
    let mut rows = facts(setup, b);
    rows.retain(|r| shown.contains(&r.0));
    Letter {
        kind: "invite",
        subject,
        name: guest.map_or_else(String::new, |g| g.name.clone()),
        lines,
        rows,
        link,
        booking: b.rec.id.clone(),
        secret: true,
    }
}

/// Tells everybody invited what they do not know yet; `changed`: the time, the place or the link is new. Call it before
/// the booking is saved: the hashes of their links go into `detail`.
pub async fn tell(tx: &mut Tx<'_>, setup: &Setup, b: &mut Booking, changed: bool) -> ApiResult<()> {
    if !b.live() && b.rec.v.s("status") != "cancelled" {
        // It is over: nothing about it is news.
        return Ok(());
    }
    let mut all = std::mem::take(&mut b.detail.invites);
    let sure = b.rec.v.s("status") == "confirmed";
    for (i, one) in all.iter_mut().enumerate() {
        let news = match (sure, one.told) {
            (true, false) => News::New,
            (true, true) if changed => News::Changed,
            (false, true) => News::Off,
            _ => continue,
        };
        let l = letter(tx, setup, b, i, one, news);
        one.told = sure;
        l.send(tx, setup, &one.email, "").await?;
    }
    b.detail.invites = all;
    Ok(())
}

/// Changes who is invited: new ones get the invite, and who is taken off hears that it is off for them.
pub async fn change(
    tx: &mut Tx<'_>,
    setup: &Setup,
    b: &mut Booking,
    given: &[String],
) -> ApiResult<()> {
    let emails = clean(given, b.rec.v.s("email"), most(b))?;
    let mut old = std::mem::take(&mut b.detail.invites);
    for email in emails {
        let known = old.iter().position(|o| o.email == email);
        b.detail.invited += i64::from(known.is_none());
        b.detail.invites.push(known.map_or_else(
            || Invite {
                email,
                ..Invite::default()
            },
            |i| old.remove(i),
        ));
    }
    if b.detail.invited > LATER {
        return Err(taken("You changed this too often. Please contact us."));
    }
    for one in old.iter_mut().filter(|o| o.told) {
        let l = letter(tx, setup, b, usize::MAX - 1, one, News::Off);
        l.send(tx, setup, &one.email, "").await?;
    }
    Ok(())
}

/// The booking somebody was invited to, and which of the addresses they are.
pub async fn by_key(cx: Cx<'_>, key: &str) -> ApiResult<(Booking, usize)> {
    let of = doc! { "detail.invites.keys": token_hash(key) };
    let found = cx.find(MODULE, of, doc! {}).await?;
    let wrong = || ApiError::not_found("This link does not work any more. Ask who invited you.");
    let b = found.into_iter().next().ok_or_else(wrong)?;
    let b = bookings::Booking::new(b)?;
    let hash = token_hash(key);
    let at = b.detail.invites.iter().position(|i| i.keys.contains(&hash));
    at.map(|i| (b, i)).ok_or_else(wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_addresses_however_they_are_typed() {
        let said = ["Ann@x.test, bo@x.test;ann@x.test\nme@x.test".to_owned()];
        assert_eq!(
            clean(&said, "me@x.test", 2).unwrap(),
            ["ann@x.test", "bo@x.test"]
        );
        assert!(clean(&said, "me@x.test", 1).is_err());
        assert!(clean(&said, "me@x.test", 0).is_err());
        assert!(clean(&["nobody".into()], "", 5).is_err());
        assert!(clean(&[String::new()], "", 0).unwrap().is_empty());
    }
}
