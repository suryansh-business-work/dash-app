//! How an organization takes bookings: the settings of its page and its rules, and everything a booking is checked
//! against (places, people, rooms, hours, holidays, price rules, cancellation rules), read together.

use crate::cx::{Cx, HOUR, Read, Rec, bad, bson_of, read, text};
use crate::days;
use crate::hours::{self, Hours};
use crate::price::Tax;
use crate::upi;
use crate::zone::{Zone, zone};
use mongodb::bson::{Document, doc};
use portal_engine::calendar::{day_name, weekday};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::i18n::FORMATS;
use portal_engine::tenancy;
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

const COLL: &str = "_settings";
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    /// The booking page answers.
    pub page: bool,
    /// What the business is called there; empty: the organization's name.
    pub name: String,
    pub headline: String,
    pub about: String,
    /// Its colour, as `#1d4ed8`.
    pub colour: String,
    /// `auto` follows the visitor's device, or `light` or `dark`.
    pub look: String,
    /// `round` or `square` corners.
    pub shape: String,
    pub email: String,
    pub phone: String,
    pub website: String,
    /// What people accept besides the cancellation rules, and where the privacy notice is.
    pub terms: String,
    pub privacy_url: String,
    /// Empty: the organization's time zone.
    pub time_zone: String,
    /// How to pay, and a link where `{number}` and `{amount}` are filled in.
    pub pay_note: String,
    pub pay_link: String,
    /// Visitors may pay on a page of the payment gateway that is connected in Integrations.
    pub pay_online: bool,
    /// How long a place is kept for somebody who still has to pay.
    pub hold_minutes: i64,
    /// After how many minutes somebody who stopped before paying is asked once; 0: never.
    pub nudge_minutes: i64,
    /// How many hours after the end people are asked how it was; 0: never.
    pub rating_hours: i64,
    /// The UPI ID people may pay to, such as name@bank; empty: no payment by UPI here.
    pub upi_id: String,
    /// The tax on every price.
    pub tax: Tax,
    /// How long a freed place is offered to the first one waiting.
    pub offer_hours: i64,
    /// Hours before the start at which people are reminded.
    pub reminders: Vec<i64>,
    /// People who gave a phone number get the messages on WhatsApp too.
    pub whatsapp: bool,
    /// Who hears about new, moved and cancelled bookings besides the person booked.
    pub team_email: String,
    /// Other systems may book with an API key of the organization.
    pub partner_api: bool,
    /// How far ahead repeating events are added.
    pub series_days: i64,
    pub version: i64,
}

impl Default for Settings {
    fn default() -> Self {
        let none = String::new;
        Self {
            page: false,
            name: none(),
            headline: none(),
            about: none(),
            colour: "#1d4ed8".into(),
            look: "auto".into(),
            shape: "round".into(),
            email: none(),
            phone: none(),
            website: none(),
            terms: none(),
            privacy_url: none(),
            time_zone: none(),
            pay_note: none(),
            pay_link: none(),
            pay_online: true,
            hold_minutes: 60,
            nudge_minutes: 0,
            rating_hours: 0,
            upi_id: none(),
            tax: Tax::default(),
            offer_hours: 12,
            reminders: vec![24, 2],
            whatsapp: false,
            team_email: none(),
            partner_api: false,
            series_days: 60,
            version: 0,
        }
    }
}

fn web(field: &str, url: &str) -> ApiResult<()> {
    if url.is_empty() || url.starts_with("https://") {
        return Ok(());
    }
    Err(bad(field, "Enter a link starting with https://."))
}

fn within(field: &str, n: i64, least: i64, most: i64) -> ApiResult<()> {
    if (least..=most).contains(&n) {
        return Ok(());
    }
    Err(bad(
        field,
        format!("Use a whole number from {least} to {most}."),
    ))
}

impl Settings {
    pub async fn of(cx: Cx<'_>) -> ApiResult<Self> {
        let row = cx.coll(COLL).find_one(doc! { "_id": cx.org }).await?;
        let kept = row.as_ref().and_then(|r| r.get_document("settings").ok());
        kept.map_or_else(|| Ok(Self::default()), read)
    }

    /// Checks and keeps them, unless somebody else did since they were read.
    pub async fn save(mut self, cx: Cx<'_>) -> ApiResult<Self> {
        for (field, t, max) in [
            ("name", &mut self.name, 120),
            ("headline", &mut self.headline, 160),
            ("about", &mut self.about, 4000),
            ("phone", &mut self.phone, 40),
            ("terms", &mut self.terms, 8000),
            ("payNote", &mut self.pay_note, 1000),
        ] {
            *t = text(field, t, max)?;
        }
        for (field, mail) in [("email", &self.email), ("teamEmail", &self.team_email)] {
            if !mail.is_empty() && !is_email(mail) {
                return Err(bad(field, "Enter an email address like name@example.com."));
            }
        }
        web("website", &self.website)?;
        web("privacyUrl", &self.privacy_url)?;
        web("payLink", &self.pay_link)?;
        let hex = self.colour.strip_prefix('#').unwrap_or_default();
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad("colour", "Use a colour like #1d4ed8."));
        }
        if !["auto", "light", "dark"].contains(&self.look.as_str()) {
            return Err(bad("look", "Choose one of the options."));
        }
        if !["round", "square"].contains(&self.shape.as_str()) {
            return Err(bad("shape", "Choose one of the options."));
        }
        within("holdMinutes", self.hold_minutes, 5, 10_080)?;
        let most = self.hold_minutes - 1;
        within("nudgeMinutes", self.nudge_minutes, 0, most)?;
        within("ratingHours", self.rating_hours, 0, 168)?;
        self.upi_id = self.upi_id.trim().to_owned();
        if !(self.upi_id.is_empty() || upi::is_id(&self.upi_id)) {
            return Err(bad("upiId", "Enter a UPI ID like name@bank."));
        }
        self.tax.check()?;
        within("offerHours", self.offer_hours, 1, 168)?;
        within("seriesDays", self.series_days, 7, 365)?;
        self.reminders.sort_unstable_by(|a, b| b.cmp(a));
        self.reminders.dedup();
        if self.reminders.len() > 4 || self.reminders.iter().any(|h| !(1..=336).contains(h)) {
            return Err(bad(
                "reminders",
                "Use at most 4 reminders, each 1 to 336 hours before.",
            ));
        }
        if !self.time_zone.is_empty() {
            zone(&cx.r.db, &self.time_zone).await?;
        }
        let was = self.version;
        self.version += 1;
        let filter = doc! { "_id": cx.org, "settings.version": was };
        let set = doc! { "$set": { "settings": bson_of(&self)? } };
        let saved = cx.coll(COLL).update_one(filter, set).upsert(was == 0).await;
        match saved {
            Ok(r) if r.matched_count > 0 || r.upserted_id.is_some() => Ok(self),
            // Nothing matched, or the first version was made by somebody else a moment ago.
            Ok(_) => Err(stale(&Self::of(cx).await?)),
            Err(e) if e.to_string().contains("E11000") => Err(stale(&Self::of(cx).await?)),
            Err(e) => Err(e.into()),
        }
    }
}

fn stale(now: &Settings) -> ApiError {
    ApiError::conflict(serde_json::to_value(now).unwrap_or(Value::Null))
}

/// What a booking is checked against, as it is now.
pub struct Setup {
    pub settings: Settings,
    /// What the business is called.
    pub name: String,
    pub currency: String,
    pub zone: Arc<Zone>,
    pub places: HashMap<String, Rec>,
    pub resources: HashMap<String, Rec>,
    pub hours: HashMap<String, Hours>,
    /// Times that are closed for visitors.
    blocks: days::Blocks,
    pub rules: Vec<Rec>,
    holidays: Vec<Rec>,
    policies: Vec<Rec>,
    zones: HashMap<String, Arc<Zone>>,
}

/// What people get back, as it was agreed when they booked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Policy {
    pub name: String,
    pub full_hours: i64,
    pub part_hours: i64,
    pub part_percent: i64,
    pub change_hours: i64,
    pub moves: i64,
    pub text: String,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            name: "Standard".into(),
            full_hours: 24,
            part_hours: 0,
            part_percent: 0,
            change_hours: 2,
            moves: 2,
            text: String::new(),
        }
    }
}

impl Policy {
    /// What comes back of `paid` when a visitor cancels at `now` something that starts at `start`.
    pub fn back(&self, paid: i64, start: i64, now: i64) -> i64 {
        let ahead = start - now;
        if ahead >= self.full_hours * HOUR {
            paid
        } else if self.part_percent > 0 && ahead >= self.part_hours * HOUR {
            paid * self.part_percent / 100
        } else {
            0
        }
    }

    /// May the visitor still cancel or move it?
    pub fn open(&self, start: i64, now: i64) -> bool {
        start - now >= self.change_hours * HOUR && start > now
    }

    /// The rule in plain words.
    pub fn lines(&self) -> Vec<String> {
        let hours = |n: i64| match n {
            0 => "the start".to_owned(),
            1 => "1 hour before the start".to_owned(),
            n if n % 24 == 0 && n > 24 => format!("{} days before the start", n / 24),
            n => format!("{n} hours before the start"),
        };
        let mut out = vec![format!("All money back until {}.", hours(self.full_hours))];
        if self.part_percent > 0 && self.part_hours < self.full_hours {
            out.push(format!(
                "{}% back until {}.",
                self.part_percent,
                hours(self.part_hours)
            ));
        }
        out.push(format!(
            "You can cancel or move until {}.",
            hours(self.change_hours)
        ));
        out
    }
}

impl Setup {
    pub async fn load(cx: Cx<'_>) -> ApiResult<Self> {
        let settings = Settings::of(cx).await?;
        let map = |v: Vec<Rec>| -> HashMap<String, Rec> {
            v.into_iter().map(|r| (r.id.clone(), r)).collect()
        };
        let places = map(cx.find("places", doc! {}, doc! {}).await?);
        let resources = map(cx.find("resources", doc! {}, doc! {}).await?);
        let order = doc! { "values.position": 1, "createdAt": 1 };
        let rules = cx
            .find("price-rules", doc! { "values.active": true }, order)
            .await?;
        let holidays = cx
            .find("holidays", doc! { "values.open": { "$ne": true } }, doc! {})
            .await?;
        let policies = cx
            .find("policies", doc! {}, doc! { "createdAt": 1 })
            .await?;
        let hours = hours::all(cx).await?;
        let blocks = days::blocks(cx).await?;
        let mut own = settings.time_zone.clone();
        if own.is_empty() {
            let formats = cx.r.db.collection::<Document>(FORMATS);
            let row = formats.find_one(doc! { "_id": cx.org }).await?;
            own = row
                .and_then(|r| r.get_str("timeZone").ok().map(str::to_owned))
                .unwrap_or_default();
        }
        let common = zone(&cx.r.db, if own.is_empty() { "UTC" } else { &own }).await?;
        let mut zones = HashMap::new();
        for p in places.values().filter(|p| !p.v.s("timeZone").is_empty()) {
            zones.insert(p.id.clone(), zone(&cx.r.db, p.v.s("timeZone")).await?);
        }
        let name = match settings.name.as_str() {
            "" => tenancy::org_name(&cx.r.db, cx.org).await?,
            own => own.to_owned(),
        };
        Ok(Self {
            name,
            currency: cx.r.currency(cx.org),
            zone: common,
            settings,
            places,
            resources,
            hours,
            blocks,
            rules,
            holidays,
            policies,
            zones,
        })
    }

    /// The time zone of a place, else the common one.
    pub fn zone_of(&self, place: &str) -> Arc<Zone> {
        self.zones.get(place).unwrap_or(&self.zone).clone()
    }

    pub fn place(&self, id: &str) -> Option<&Rec> {
        self.places.get(id)
    }

    /// Is `day` a holiday for this place and this person or room?
    pub fn closed(&self, day: &str, place: &str, resource: &str) -> bool {
        self.holidays.iter().any(|h| {
            let (from, until) = (h.v.s("from"), h.v.s("until"));
            let here = |key: &str, id: &str| h.v.s(key).is_empty() || h.v.s(key) == id;
            let days = from <= day && day <= if until.is_empty() { from } else { until };
            days && here("place", place) && here("resource", resource)
        })
    }

    /// When `thing` is closed for visitors, from now on.
    pub fn shut(&self, thing: &str) -> &[(i64, i64)] {
        self.blocks.get(thing).map_or(&[], Vec::as_slice)
    }

    /// The hours that count for `owner` at `place`: its own, the place's, or the common ones.
    pub fn hours_of(&self, owner: &str, place: &str) -> Hours {
        let own = self.hours.get(owner).or_else(|| self.hours.get(place));
        own.or_else(|| self.hours.get(hours::COMMON))
            .cloned()
            .unwrap_or_default()
    }

    /// When `resource` (or the service itself, without one) can be booked at `place` between two days.
    pub fn open(&self, resource: &str, place: &str, from: &str, until: &str) -> Vec<(i64, i64)> {
        let home = self
            .resources
            .get(resource)
            .map_or(place, |r| match r.v.s("place") {
                "" => place,
                own => own,
            });
        let closed = |day: &str| self.closed(day, home, resource);
        let own = self.hours_of(resource, home);
        let open = hours::open(&own, &self.zone_of(home), from, until, &closed);
        if !self.hours.contains_key(resource) || !self.hours.contains_key(place) {
            return open;
        }
        let there = |day: &str| self.closed(day, place, "");
        let place_open = hours::open(
            &self.hours_of(place, place),
            &self.zone_of(place),
            from,
            until,
            &there,
        );
        hours::both(&open, &place_open)
    }

    /// The cancellation rules of a service or event.
    pub fn policy(&self, id: &str) -> Policy {
        let chosen = self.policies.iter().find(|p| p.id == id);
        let found = chosen.or_else(|| self.policies.iter().find(|p| p.v.on("standard")));
        found.map_or_else(Policy::default, |p| Policy {
            name: p.v.s("name").to_owned(),
            full_hours: p.v.n("fullHours"),
            part_hours: p.v.n("partHours"),
            part_percent: p.v.n("partPercent"),
            change_hours: p.v.n("changeHours"),
            moves: p.v.n("moves"),
            text: p.v.s("text").to_owned(),
        })
    }

    /// `cents` as people write money here.
    #[allow(clippy::cast_precision_loss)]
    pub fn money(&self, cents: i64) -> String {
        portal_engine::money::money(cents as f64 / 100.0, &self.currency)
    }

    /// A moment in words: `Monday, 28 March 2027, 18:30 (Europe/Lisbon)`.
    pub fn when(zone: &Zone, at: i64) -> String {
        let day = zone.day(at);
        let name = weekday(&day).map_or("", |d| WEEKDAYS[d as usize]);
        let time = crate::zone::clock(zone.minute(at));
        let there = zone.name.replace('_', " ");
        format!("{name}, {}, {time} ({there})", day_name(&day))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_back_what_was_agreed() {
        let p = Policy {
            part_hours: 6,
            part_percent: 50,
            ..Policy::default()
        };
        let start = 100 * HOUR;
        assert_eq!(p.back(1001, start, 76 * HOUR), 1001, "exactly a day before");
        assert_eq!(p.back(1001, start, 76 * HOUR + 1), 500);
        assert_eq!(p.back(1001, start, 94 * HOUR + 1), 0);
        assert!(p.open(start, 98 * HOUR) && !p.open(start, 98 * HOUR + 1));
        let late = Policy {
            change_hours: 0,
            ..p.clone()
        };
        assert!(!late.open(start, start), "it has started");
        assert_eq!(
            p.lines()[0],
            "All money back until 24 hours before the start."
        );
        assert!(p.lines()[1].starts_with("50% back until 6 hours"));
        let days = Policy {
            full_hours: 48,
            change_hours: 1,
            ..Policy::default()
        };
        assert_eq!(
            days.lines(),
            [
                "All money back until 2 days before the start.",
                "You can cancel or move until 1 hour before the start."
            ]
        );
    }
}
