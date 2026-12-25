//! What a booking costs: the price of the service or event, the first price rule that fits the day and hour, the number
//! of people, a coupon and the cleaning fee. All sums are whole hundredths.

use crate::cx::{Read, Rec, Values, amount, bad, now};
use crate::lengths;
use crate::setup::Setup;
use crate::slots::weekday_key;
use crate::zone::{Zone, minutes};
use portal_engine::error::ApiResult;
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Quote {
    /// For one person, or for the booking.
    pub each: i64,
    pub people: i64,
    /// The price rule that was used.
    pub rule: String,
    pub discount: i64,
    pub coupon: String,
    /// The cleaning fee, once for the booking. No coupon takes it off.
    pub fee: i64,
    /// Everything together, the fee too.
    pub total: i64,
    /// What has to be paid before the place is sure.
    pub now: i64,
}

impl Quote {
    /// As the pages and tools see it.
    pub fn json(&self) -> Value {
        json!({
            "each": amount(self.each), "people": self.people, "rule": self.rule, "discount": amount(self.discount),
            "coupon": self.coupon, "fee": amount(self.fee), "total": amount(self.total), "now": amount(self.now),
        })
    }
}

fn fits(rule: &Values, service: &str, day: &str, minute: i64) -> bool {
    let only = |key: &str, is: &str| rule.s(key).is_empty() || rule.s(key) == is;
    let weekdays = rule.get("weekdays").and_then(Value::as_array);
    let on_day = weekdays.is_none_or(|w| w.iter().any(|d| d == weekday_key(day)));
    let (from, until) = (rule.s("from"), rule.s("until"));
    let hour = |key: &str, none: i64| minutes(rule.s(key)).unwrap_or(none);
    only("service", service)
        && on_day
        && from <= day
        && (until.is_empty() || day <= until)
        && (hour("fromTime", 0)..hour("untilTime", 1440)).contains(&minute)
}

/// The price of `minutes` from one start of a service before people and coupons, and the rule behind it.
pub fn of_start(
    setup: &Setup,
    service: &Rec,
    zone: &Zone,
    start: i64,
    minutes: i64,
) -> (i64, String) {
    let (price, rule) = usual(setup, service, zone, start);
    (lengths::price(&service.v, price, minutes), rule)
}

/// The price at a start: for the whole visit, or for one hour where visitors choose how long.
fn usual(setup: &Setup, service: &Rec, zone: &Zone, start: i64) -> (i64, String) {
    let base = service.v.cents("price");
    let (day, minute) = (zone.day(start), zone.minute(start));
    let Some(rule) = setup
        .rules
        .iter()
        .find(|r| fits(&r.v, &service.id, &day, minute))
    else {
        return (base, String::new());
    };
    let n = rule.v.cents("amount");
    let price = match rule.v.s("change") {
        "more" => base + base * n / 10_000,
        "less" => base - base * n.min(10_000) / 10_000,
        _ => n,
    };
    (price, rule.v.s("name").to_owned())
}

/// What a coupon takes off `sum`, or why it does not count.
pub fn coupon(
    setup: &Setup,
    c: &Rec,
    sum: i64,
    service: &str,
    event: &str,
    uses: i64,
) -> ApiResult<i64> {
    let v = &c.v;
    let no = |why: &str| Err(bad("coupon", why));
    let today = setup.zone.day(now());
    let only = |key: &str, is: &str| !v.s(key).is_empty() && v.s(key) != is;
    if !v.on("active") || v.s("validFrom") > today.as_str() {
        return no("This code does not work.");
    }
    if !v.s("validUntil").is_empty() && v.s("validUntil") < today.as_str() {
        return no("This code has run out.");
    }
    if only("service", service) || only("event", event) {
        return no("This code is for something else.");
    }
    if v.n("maxUses") > 0 && v.n("used") >= v.n("maxUses") {
        return no("This code has been used up.");
    }
    if v.n("perUserLimit") > 0 && uses >= v.n("perUserLimit") {
        return no("You have used this code already.");
    }
    if sum < v.cents("minOrder") {
        return Err(bad(
            "coupon",
            format!("This code works from {}.", setup.money(v.cents("minOrder"))),
        ));
    }
    let off = match v.cents("discountPct") {
        0 => v.cents("amountOff"),
        percent => sum * percent.min(10_000) / 10_000,
    };
    Ok(off.min(sum))
}

/// Puts the parts together. `of` is the service or event.
pub fn quote(of: &Values, each: i64, rule: String, people: i64, off: Option<(i64, &str)>) -> Quote {
    let fee = of.cents("fee").max(0);
    let total = sum(of, each, people) - off.map_or(0, |o| o.0) + fee;
    let ask = match (of.s("payment"), of.cents("deposit")) {
        ("before", 0) => total,
        ("before", part) => part.min(total),
        _ => 0,
    };
    Quote {
        each,
        people,
        rule,
        discount: off.map_or(0, |o| o.0),
        coupon: off.map_or_else(String::new, |o| o.1.to_owned()),
        fee,
        total,
        now: ask,
    }
}

/// The price before a coupon and the fee. Events are always paid per person.
pub fn sum(of: &Values, each: i64, people: i64) -> i64 {
    let alone = of.get("perPerson") == Some(&Value::Bool(false));
    each * if alone { 1 } else { people }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cx::values;

    #[test]
    fn a_rule_fits_its_days_and_hours() {
        let rule = |v: Value| values(v);
        let evening = rule(
            json!({ "weekdays": ["mon"], "fromTime": "18:00", "untilTime": "24:00", "from": "2027-01-01", "until": "2027-01-31" }),
        );
        assert!(fits(&evening, "s", "2027-01-04", 1080));
        assert!(!fits(&evening, "s", "2027-01-04", 1079), "too early");
        assert!(!fits(&evening, "s", "2027-01-05", 1080), "a Tuesday");
        assert!(!fits(&evening, "s", "2027-02-01", 1080), "after the season");
        assert!(!fits(
            &rule(json!({ "service": "other" })),
            "s",
            "2027-01-04",
            0
        ));
        assert!(fits(&rule(json!({})), "s", "2027-01-04", 0));
    }

    #[test]
    fn the_fee_is_added_once_and_no_coupon_takes_it_off() {
        let class = values(json!({ "perPerson": true, "payment": "before", "fee": 12.5 }));
        let q = quote(&class, 2000, String::new(), 3, Some((6000, "ALL")));
        assert_eq!((q.fee, q.total, q.now), (1250, 1250, 1250));
        let part = values(json!({ "payment": "before", "deposit": 10, "fee": 5 }));
        let q = quote(&part, 2000, String::new(), 1, None);
        assert_eq!((q.total, q.now), (2500, 1000));
        assert_eq!(q.json()["fee"], json!(5.0));
    }

    #[test]
    fn adds_up_people_discount_and_deposit() {
        let each = values(json!({ "perPerson": true, "payment": "before", "deposit": 50 }));
        let q = quote(&each, 4000, "Evening".into(), 3, Some((2000, "TEN")));
        assert_eq!((q.total, q.now, q.discount), (10_000, 5000, 2000));
        let whole = values(json!({ "perPerson": false, "payment": "before" }));
        let q = quote(&whole, 4000, String::new(), 3, None);
        assert_eq!((q.total, q.now), (4000, 4000));
        let later = values(json!({ "payment": "at-visit" }));
        assert_eq!(quote(&later, 4000, String::new(), 2, None).now, 0);
        assert_eq!(q.json()["total"], json!(40.0));
    }
}
