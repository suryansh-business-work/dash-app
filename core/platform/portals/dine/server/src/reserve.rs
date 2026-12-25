//! Reservations. Each keeps one table for a while; the smallest free table that seats everyone is given.

use crate::kit::{
    Get, conflict, find, invalid, local_ms, local_text, locked, ms, must, now_ms, patch, stamp,
    vals,
};
use crate::orders::number;
use crate::{floor, menu, notify, settings};
use portal_engine::customer::Customer;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

const MINUTE: i64 = 60_000;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewReservation {
    /// Id of the restaurant.
    pub branch: String,
    pub name: String,
    pub phone: String,
    pub email: String,
    /// RFC 3339, or `2026-12-24 20:00` in the organization's time zone.
    pub starts_at: String,
    #[serde(deserialize_with = "number")]
    #[schemars(with = "f64")]
    pub guests: f64,
    /// Id of a table; empty for the smallest free one.
    pub table: String,
    pub note: String,
}

/// The tables of a restaurant and what is booked on them.
struct Book {
    branch: RecordView,
    tables: Vec<RecordView>,
    taken: Vec<(String, i64, i64)>,
    span: i64,
}

impl Book {
    async fn of(records: &Records, org: &str, branch: &str) -> ApiResult<Self> {
        let branch = must(records, org, "branches", branch).await?;
        let all = json!({ "branch": branch.id, "active": { "$ne": false } });
        let mut tables = find(records, org, "tables", all).await?;
        tables.sort_by(|a, b| a.f("seats").total_cmp(&b.f("seats")));
        let since = stamp(now_ms() - 12 * 60 * MINUTE);
        let kept = json!({ "branch": branch.id, "status": { "$in": ["booked", "seated"] }, "endsAt": { "$gt": since } });
        let taken = find(records, org, "reservations", kept).await?;
        let taken = taken.iter().map(|r| {
            let at = |k: &str| ms(r.s(k)).unwrap_or(0);
            (r.s("table").to_owned(), at("startsAt"), at("endsAt"))
        });
        Ok(Self {
            branch,
            tables,
            taken: taken.collect(),
            span: i64::from(settings::load(records, org).await?.table_minutes) * MINUTE,
        })
    }

    /// The table for so many guests at a moment.
    fn table(&self, guests: f64, at: i64, wanted: &str) -> Option<&RecordView> {
        self.tables.iter().find(|t| {
            let free = !self
                .taken
                .iter()
                .any(|(id, from, until)| *id == t.id && *from < at + self.span && at < *until);
            t.f("seats") >= guests && free && (wanted.is_empty() || t.id == wanted)
        })
    }
}

/// The times of a day at which a table is free, every half hour.
pub async fn free(
    records: &Records,
    org: &str,
    branch: &str,
    day: &str,
    guests: f64,
) -> ApiResult<Value> {
    let book = Book::of(records, org, branch).await?;
    let mut times = vec![];
    if let Some(start) = local_ms(records, org, &format!("{day} 00:00")).await {
        for n in 0..48 {
            let at = start + n * 30 * MINUTE;
            let local = local_text(records, org, at).await;
            if at > now_ms()
                && menu::open_at(&book.branch, &local)
                && book.table(guests, at, "").is_some()
            {
                times.push(json!({ "at": stamp(at), "time": local[11..16] }));
            }
        }
    } else {
        return Err(invalid("day", "Use a day such as 2026-12-24."));
    }
    Ok(json!({ "day": day, "times": times }))
}

pub async fn book(
    records: &Records,
    org: &str,
    n: &NewReservation,
    guest: Option<&Customer>,
    who: &Actor,
) -> ApiResult<RecordView> {
    let name = match (n.name.trim(), guest) {
        ("", Some(c)) => c.name.as_str(),
        (name, _) => name,
    };
    let phone = guest.map_or(n.phone.trim(), |c| c.phone.as_str());
    if name.is_empty() || name.chars().count() > 100 {
        return Err(invalid("name", "Enter the name of the guest."));
    }
    if phone.chars().filter(char::is_ascii_digit).count() < 7 {
        return Err(invalid("phone", "Enter a full phone number."));
    }
    if !n.email.is_empty() && !is_email(&n.email) {
        return Err(invalid("email", "Enter an email address."));
    }
    if n.note.chars().count() > 500 {
        return Err(invalid("note", "Use up to 500 letters."));
    }
    let rules = settings::load(records, org).await?;
    let most = if guest.is_some() {
        f64::from(rules.most_guests)
    } else {
        500.0
    };
    if !(1.0..=most).contains(&n.guests) || n.guests.fract() != 0.0 {
        return Err(invalid("guests", format!("Use 1 to {most}.")));
    }
    let Some(at) = local_ms(records, org, &n.starts_at).await else {
        return Err(invalid("startsAt", "Choose the day and time."));
    };
    if at < now_ms() - 5 * MINUTE || at > now_ms() + 366 * 24 * 60 * MINUTE {
        return Err(invalid("startsAt", "Choose a time in the next year."));
    }
    let made = locked(records, org, &format!("tables:{}", n.branch), async {
        let book = Book::of(records, org, &n.branch).await?;
        if !menu::open_at(&book.branch, &local_text(records, org, at).await) {
            return Err(invalid("startsAt", "The restaurant is closed then."));
        }
        let Some(table) = book.table(n.guests, at, &n.table) else {
            return Err(conflict("No table is free then. Choose another time."));
        };
        let v = vals(json!({
            "name": name, "phone": phone, "email": n.email.trim(), "branch": book.branch.id, "startsAt": stamp(at), "endsAt": stamp(at + book.span),
            "guests": n.guests, "table": table.id, "status": "booked", "origin": if guest.is_some() { "app" } else { "counter" },
            "customer": guest.map(|c| c.id.clone()), "note": n.note.trim(), "reminded": false,
        }));
        records.create(org, "reservations", &v, None, who).await
    })
    .await?;
    notify::reservation(records, org, &made, "reservation").await?;
    Ok(made)
}

/// The guests came, will not come, or did not come.
pub async fn step(
    records: &Records,
    org: &str,
    id: &str,
    status: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    let r = must(records, org, "reservations", id).await?;
    if r.s("status") != "booked" {
        return Err(conflict("This reservation was already answered."));
    }
    match status {
        "seated" => {
            floor::set(records, org, r.s("table"), "busy", who).await?;
        }
        "cancelled" => {}
        "no-show" if ms(r.s("startsAt")).unwrap_or(0) < now_ms() => {}
        "no-show" => return Err(conflict("Their time has not come yet.")),
        _ => return Err(invalid("status", "Choose seated, cancelled or no-show.")),
    }
    let v = vals(json!({ "status": status }));
    let after = patch(records, org, "reservations", id, &v, who).await?;
    if status == "cancelled" {
        notify::reservation(records, org, &after, "cancelled").await?;
    }
    Ok(after)
}

/// Every ten minutes: guests whose time comes are reminded, once.
pub async fn remind(records: &Records, org: &str, who: &Actor) -> ApiResult<()> {
    let hours = settings::load(records, org).await?.remind_hours;
    if hours == 0 {
        return Ok(());
    }
    let until = stamp(now_ms() + i64::from(hours) * 60 * MINUTE);
    let coming = json!({ "status": "booked", "reminded": { "$ne": true }, "startsAt": { "$gt": stamp(now_ms()), "$lt": until } });
    for r in find(records, org, "reservations", coming).await? {
        patch(
            records,
            org,
            "reservations",
            &r.id,
            &vals(json!({ "reminded": true })),
            who,
        )
        .await?;
        // Booked only just now: they know.
        let early = ms(&r.created_at).unwrap_or(0) + i64::from(hours) * 60 * MINUTE;
        if early < ms(r.s("startsAt")).unwrap_or(0) {
            notify::reservation(records, org, &r, "reminder").await?;
        }
    }
    Ok(())
}
