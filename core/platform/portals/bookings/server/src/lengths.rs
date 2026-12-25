//! Services whose visitors choose how long: a hall, a court, a studio, a room. The price is for one hour, and a booking
//! has the place to itself from its start to its end. A service with a fixed length has no choice, and nothing here
//! changes it.

use crate::cx::{Read, Values, bad};
use portal_engine::error::ApiResult;
use serde_json::json;

const SHORTEST: i64 = 15;
/// Nothing is booked for longer than a day.
pub const LONGEST: i64 = 1440;

pub fn chosen(service: &Values) -> bool {
    service.on("hourly")
}

/// Minutes somebody may choose from, the shortest first; none for a service with a fixed length.
pub fn all(service: &Values) -> Vec<i64> {
    if !chosen(service) {
        return Vec::new();
    }
    let least = service.n("leastMinutes").max(SHORTEST);
    let most = service.n("mostMinutes").clamp(least, LONGEST.max(least));
    let step = service.n("stepMinutes").max(SHORTEST);
    (0..)
        .map(|i| least + i * step)
        .take_while(|m| *m <= most)
        .collect()
}

/// The length somebody asked for; 0 leaves the choice to the service.
pub fn asked(service: &Values, minutes: i64) -> ApiResult<()> {
    if minutes == 0 || all(service).contains(&minutes) {
        return Ok(());
    }
    if !chosen(service) && minutes == service.n("duration") {
        return Ok(());
    }
    Err(bad("minutes", "Choose one of the lengths."))
}

/// The price of one hour as the price of a length, in whole hundredths.
pub fn price(service: &Values, hour: i64, minutes: i64) -> i64 {
    if chosen(service) {
        (hour * minutes + 30) / 60
    } else {
        hour
    }
}

/// `1 h 30 min`
pub fn words(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// Checks the lengths of a service before it is saved. Its duration is then the shortest one.
pub fn check(service: &mut Values) -> ApiResult<()> {
    if !chosen(service) {
        return Ok(());
    }
    for (field, least) in [
        ("leastMinutes", SHORTEST),
        ("mostMinutes", service.n("leastMinutes")),
        ("stepMinutes", SHORTEST),
    ] {
        let n = service.get(field).and_then(serde_json::Value::as_f64);
        let whole = n.is_some_and(|n| n.fract() == 0.0);
        if !whole || !(least..=LONGEST).contains(&service.n(field)) {
            let why = format!("Use a whole number from {least} to {LONGEST}.");
            return Err(bad(field, why));
        }
    }
    let least = service.n("leastMinutes");
    service.insert("duration".into(), json!(least));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cx::values;

    #[test]
    fn a_visitor_chooses_between_least_and_most() {
        let mut hall = values(
            json!({ "hourly": true, "duration": 60, "leastMinutes": 90, "mostMinutes": 200, "stepMinutes": 30 }),
        );
        check(&mut hall).unwrap();
        assert_eq!(hall.n("duration"), 90);
        assert_eq!(all(&hall), [90, 120, 150, 180]);
        assert!(asked(&hall, 0).is_ok() && asked(&hall, 120).is_ok());
        assert!(asked(&hall, 200).is_err() && asked(&hall, 60).is_err());
        assert_eq!(price(&hall, 10_000, 90), 15_000);
        assert_eq!(price(&hall, 1, 90), 2, "rounded");
        hall.insert("mostMinutes".into(), json!(60));
        assert!(check(&mut hall).is_err());
        hall.insert("mostMinutes".into(), json!(120.5));
        assert!(check(&mut hall).is_err());
    }

    #[test]
    fn a_fixed_length_stays_as_it_is() {
        let mut cut = values(json!({ "duration": 45 }));
        check(&mut cut).unwrap();
        assert!(all(&cut).is_empty());
        assert!(asked(&cut, 0).is_ok() && asked(&cut, 45).is_ok() && asked(&cut, 60).is_err());
        assert_eq!(price(&cut, 4000, 45), 4000);
        assert_eq!([30, 60, 90].map(words), ["30 min", "1 h", "1 h 30 min"]);
    }
}
