//! What is kept of a parcel, how heavy and large it is, and how news changes it.

use super::NO_ANSWER;
use super::gift::To;
use crate::orders::Line;
use crate::orders::steps::Cancel;
use crate::own;
use crate::products::{self, Variant};
use crate::settings::Shipping;
use crate::tx::Stored;
use crate::util::{Values, bad_field, clean, conflict, millis, now_ms, s};
use mongodb::bson::{Bson, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

/// How long the couriers' prices count.
const PRICES_COUNT: i64 = 86_400_000;

/// A packed parcel: grams and whole centimetres.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Size {
    pub weight: i64,
    pub length: i64,
    pub width: i64,
    pub height: i64,
}

/// What is different for this one parcel; what is left out comes from the products and the settings.
#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Measure {
    /// Grams of the whole parcel.
    pub weight: Option<i64>,
    /// Whole centimetres.
    pub length: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

/// What one courier asks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rate {
    pub courier: String,
    pub name: String,
    pub price: f64,
    pub days: Option<f64>,
    /// Collects money at the door.
    pub cod: bool,
    pub recommended: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rates {
    pub at: i64,
    pub currency: String,
    pub rates: Vec<Rate>,
}

/// One place a parcel was seen at.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Place {
    pub at: String,
    pub text: String,
    pub place: String,
}

/// What was asked last and has no answer yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Waiting {
    pub id: String,
    pub kind: String,
    pub at: i64,
}

/// What happens by itself once the courier said yes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum After {
    /// The parcel was called back so that the order can be cancelled.
    Cancel(Cancel),
    /// The prices were asked for so that the recommended courier can be booked.
    Book,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Then {
    pub after: After,
    /// Who wanted it.
    pub by: String,
}

/// What the shop tells the courier about a parcel that could not be delivered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Tell {
    /// What helps the next try, such as a landmark; at most 300 characters.
    pub note: String,
    /// The day of the next try (YYYY-MM-DD); left out, the next working day.
    pub date: Option<String>,
}

impl Tell {
    pub fn checked(&self) -> ApiResult<Self> {
        let date = self
            .date
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty());
        let fine = |d: &str| d.len() == 10 && millis(&format!("{d}T00:00:00Z")).is_some();
        if date.is_some_and(|d| !fine(d)) {
            return Err(bad_field("date", "Choose a day."));
        }
        Ok(Self {
            note: clean(&self.note, 300, "note")?,
            date: date.map(str::to_owned),
        })
    }
}

/// How the shop dealt with a parcel that needed somebody: `retry`, `return` or `done`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Dealt {
    pub how: String,
    pub note: String,
    pub by: String,
    pub at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Parcel {
    /// The order's record id, with the parcel's place in it for all but the first (`…:2`).
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub order_id: String,
    /// Which of the order's parcels it is, from 1 on.
    pub n: usize,
    /// It brings a return to the shop; `order_id` is the return's id then.
    pub back: bool,
    /// It brings gift cards there; `order_id` is the number of their purchase then.
    pub to: Option<To>,
    /// The order's number as the courier knows it, `ORD-1001-2` for its second parcel.
    pub number: String,
    /// Empty before anything was booked, then asked, failed, cancelled or one of [`rank`]'s.
    pub status: String,
    pub text: String,
    pub courier: String,
    pub awb: String,
    pub tracking_url: String,
    pub label_url: String,
    pub pickup_at: String,
    pub eta: String,
    pub price: Option<f64>,
    pub currency: String,
    pub steps: Vec<Place>,
    /// What went wrong last.
    pub error: String,
    pub size: Size,
    /// The version of the order the size and the prices are for.
    pub version: i64,
    pub rates: Option<Rates>,
    pub waiting: Option<Waiting>,
    /// When the newest news was sent.
    pub news_at: i64,
    /// Tracking numbers of cancelled parcels: late news of them says nothing about this one.
    pub gone: Vec<String>,
    /// Since when the status is what it is.
    pub since: i64,
    pub then: Option<Then>,
    pub dealt: Option<Dealt>,
}

/// How far along a parcel is; 0 is not with a courier, 9 is over.
pub fn rank(status: &str) -> u8 {
    match status {
        "booked" => 1,
        "picked-up" => 2,
        "in-transit" | "out-for-delivery" | "failed-delivery" => 3,
        "returning" => 4,
        "delivered" | "returned" | "lost" => 9,
        _ => 0,
    }
}

/// What the order's timeline says about a status.
pub fn title(status: &str) -> &'static str {
    match status {
        "booked" => "Parcel booked",
        "picked-up" => "Fetched by the courier",
        "in-transit" => "On its way",
        "out-for-delivery" => "Out for delivery",
        "failed-delivery" => "Could not be delivered",
        "returning" => "Coming back to the shop",
        "returned" => "Came back to the shop",
        "lost" => "Lost by the courier",
        "delivered" => "Delivered by the courier",
        "cancelled" => "Parcel cancelled",
        _ => "The courier could not be booked",
    }
}

/// An address other pages may link to, or nothing.
fn link(text: &str) -> &str {
    if text.starts_with("https://") && text.len() <= 1000 {
        text
    } else {
        ""
    }
}

impl Parcel {
    /// Gives the parcel another status: whatever was said about the old one is over.
    pub fn turn(&mut self, status: &str, at: i64) {
        if self.status != status {
            status.clone_into(&mut self.status);
            (self.since, self.dealt) = (at, None);
        }
    }

    /// What has no answer yet, unless it waited longer than `ms`.
    pub fn waits(&self, ms: i64) -> Option<&str> {
        let w = self.waiting.as_ref()?;
        (now_ms() - w.at < ms).then_some(w.kind.as_str())
    }

    /// The prices, as long as they are for the order as it is.
    pub fn prices(&self, version: i64) -> Option<&Rates> {
        let fits = self.version == version;
        self.rates
            .as_ref()
            .filter(|r| fits && now_ms() - r.at < PRICES_COUNT)
    }

    /// Forgets the parcel that was booked before: the order can have another one.
    pub fn forget(&mut self, status: &str) {
        let old = std::mem::take(&mut self.awb);
        if !old.is_empty() {
            self.gone.push(old);
        }
        for t in [
            &mut self.text,
            &mut self.courier,
            &mut self.tracking_url,
            &mut self.label_url,
            &mut self.pickup_at,
            &mut self.eta,
            &mut self.currency,
        ] {
            t.clear();
        }
        (self.price, self.news_at) = (None, 0);
        self.steps.clear();
        self.turn(status, now_ms());
    }

    /// Takes what Integrations knows of the parcel. Old news and news of a cancelled parcel change nothing.
    pub fn take(&mut self, v: &Values, at: i64) {
        let (status, awb) = (s(v, "status"), s(v, "awb"));
        let (was, is) = (rank(&self.status), rank(status));
        let other = !awb.is_empty() && awb != self.awb;
        if was == 9 || (was > 0 && other) || self.gone.iter().any(|g| g == awb) {
            return;
        }
        if status == "cancelled" {
            if was > 0 {
                self.forget(status);
            }
            return;
        }
        if is == 0 || is < was || (is == was && at < self.news_at) {
            return;
        }
        self.turn(status, at);
        self.news_at = at;
        for (to, from) in [
            (&mut self.text, s(v, "statusText")),
            (&mut self.courier, s(v, "courier")),
            (&mut self.awb, awb),
            (&mut self.tracking_url, link(s(v, "trackingUrl"))),
            (&mut self.label_url, link(s(v, "labelUrl"))),
            (&mut self.pickup_at, s(v, "pickupAt")),
            (&mut self.eta, s(v, "eta")),
        ] {
            if !from.is_empty() {
                *to = from.chars().take(1000).collect();
            }
        }
        if is == 9 {
            self.eta.clear();
        }
        s(v, "error").clone_into(&mut self.error);
        if let Some(steps) = v.get("steps").and_then(|x| Vec::deserialize(x).ok()) {
            self.steps = steps;
            self.steps.truncate(30);
        }
    }

    /// Takes the answer to a request. What became of the parcel counts whoever asked; the rest only when it is what was
    /// asked last.
    pub fn answered(&mut self, request: &str, v: &Values, at: i64) {
        let mine = self.waiting.as_ref().is_some_and(|w| w.id == request);
        if mine {
            self.waiting = None;
        }
        let (kind, data) = (s(v, "kind"), v.get("data").and_then(Value::as_object));
        match data.filter(|_| s(v, "status") == "completed") {
            Some(data) if kind != "rates" => self.take(data, at),
            Some(data) if mine => {
                let rates = data.get("rates").and_then(|r| Vec::deserialize(r).ok());
                self.rates = Some(Rates {
                    at: now_ms(),
                    currency: s(data, "currency").to_owned(),
                    rates: rates.unwrap_or_default(),
                });
            }
            None if mine => {
                let why = s(v, "error");
                self.error = if why.is_empty() { NO_ANSWER } else { why }.to_owned();
                if self.status == "asked" {
                    self.turn("failed", now_ms());
                }
                if self.dealt.as_ref().is_some_and(|d| d.how == kind) {
                    self.dealt = None;
                }
            }
            _ => {}
        }
    }

    /// `Delhivery, AWB1: Reached the hub`, or why it went wrong.
    pub fn words(&self) -> String {
        if self.status == "failed" {
            return self.error.clone();
        }
        let filled = |all: [&str; 2], between: &str| {
            let all: Vec<&str> = all.into_iter().filter(|t| !t.is_empty()).collect();
            all.join(between)
        };
        filled(
            [&filled([&self.courier, &self.awb], ", "), &self.text],
            ": ",
        )
    }
}

/// How heavy and large the packed `lines` are: pieces lie on top of each other. The settings fill in what the products
/// do not say.
fn measured(lines: &[Line], known: &HashMap<String, Variant>, usual: &Shipping) -> Size {
    let mut all = Size::default();
    let mut sized = true;
    for l in lines {
        let v = known.get(&l.variant);
        let given = |n: Option<i64>| n.filter(|n| *n > 0);
        let weight = given(v.and_then(|v| v.weight)).or(given(Some(l.weight)));
        all.weight += weight.unwrap_or(usual.weight) * l.quantity;
        let side = |of: fn(&Variant) -> Option<i64>| given(v.and_then(of));
        match (side(|v| v.length), side(|v| v.width), side(|v| v.height)) {
            (Some(length), Some(width), Some(height)) => {
                all.length = all.length.max(length);
                all.width = all.width.max(width);
                all.height += height * l.quantity;
            }
            _ => sized = false,
        }
    }
    if !sized {
        all.length = all.length.max(usual.length);
        all.width = all.width.max(usual.width);
        all.height = all.height.max(usual.height);
    }
    Size {
        weight: all.weight.clamp(1, 1_000_000),
        length: all.length.clamp(1, 300),
        width: all.width.clamp(1, 300),
        height: all.height.clamp(1, 300),
    }
}

/// [`measured`] with the products as they are now.
pub async fn size_of(
    records: &Records,
    org: &str,
    lines: &[Line],
    usual: &Shipping,
) -> ApiResult<Size> {
    let ids: Vec<&str> = lines.iter().map(|l| l.variant.as_str()).collect();
    let filter =
        doc! { "orgId": org, "deletedAt": Bson::Null, "detail.variants.id": { "$in": ids } };
    let mut known = HashMap::new();
    for p in own::some(records, products::MODULE, filter, 500).await? {
        let all = Stored::new(p).detail::<products::Detail>()?.variants;
        known.extend(all.into_iter().map(|v| (v.id.clone(), v)));
    }
    Ok(measured(lines, &known, usual))
}

impl Measure {
    /// `size` with what is different, or what is wrong with it.
    pub fn over(&self, mut size: Size) -> ApiResult<Size> {
        let mut errors = FieldErrors::new();
        for (key, to, from, most) in [
            ("weight", &mut size.weight, self.weight, 1_000_000),
            ("length", &mut size.length, self.length, 300),
            ("width", &mut size.width, self.width, 300),
            ("height", &mut size.height, self.height, 300),
        ] {
            let Some(n) = from else { continue };
            if !(1..=most).contains(&n) {
                let why = format!("Enter a whole number from 1 to {most}.");
                errors.insert(key.into(), why);
            }
            *to = n;
        }
        if errors.is_empty() {
            Ok(size)
        } else {
            Err(ApiError::invalid(errors))
        }
    }
}

impl Size {
    /// As Integrations wants it.
    #[allow(clippy::cast_precision_loss)]
    pub fn asked(self) -> Value {
        json!({
            "weightKg": self.weight as f64 / 1000.0, "lengthCm": self.length, "widthCm": self.width, "heightCm": self.height,
        })
    }
}

/// The price `courier` stands for, else the recommended one that can do it.
pub fn chosen<'a>(rates: &'a Rates, courier: Option<&str>, collects: bool) -> ApiResult<&'a Rate> {
    let can = |r: &&Rate| r.cod || !collects;
    let Some(id) = courier.filter(|c| !c.is_empty()) else {
        let mut fit = rates.rates.iter().filter(can);
        let best = fit.clone().find(|r| r.recommended).or(fit.next());
        return best.ok_or_else(|| conflict("No courier takes this parcel there."));
    };
    let Some(rate) = rates.rates.iter().find(|r| r.courier == id) else {
        return Err(bad_field("courier", "Choose one of the couriers."));
    };
    if can(&rate) {
        Ok(rate)
    } else {
        let why = "This courier does not collect money at the door.";
        Err(bad_field("courier", why))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(v: Value) -> Values {
        v.as_object().unwrap().clone()
    }
    fn news(p: &mut Parcel, status: &str, awb: &str, at: i64) {
        p.take(&values(json!({ "status": status, "awb": awb })), at);
    }

    #[test]
    fn news_only_goes_forward() {
        let mut p = Parcel {
            status: "asked".into(),
            ..Parcel::default()
        };
        news(&mut p, "created", "", 1);
        assert_eq!(p.status, "asked");
        news(&mut p, "booked", "A1", 2);
        news(&mut p, "in-transit", "A1", 5);
        for (status, awb, at) in [
            ("booked", "A1", 9),
            ("out-for-delivery", "A1", 4),
            ("delivered", "B7", 9),
            ("odd", "A1", 9),
        ] {
            news(&mut p, status, awb, at);
            assert_eq!(p.status, "in-transit", "{status}");
        }
        news(&mut p, "failed-delivery", "A1", 6);
        news(&mut p, "out-for-delivery", "A1", 7);
        news(&mut p, "delivered", "A1", 8);
        news(&mut p, "cancelled", "A1", 9);
        assert_eq!(p.status, "delivered");
    }

    #[test]
    fn a_cancelled_parcel_is_forgotten() {
        let mut p = Parcel::default();
        news(&mut p, "cancelled", "A1", 1);
        assert_eq!(p.status, "");
        news(&mut p, "booked", "A1", 2);
        news(&mut p, "cancelled", "A1", 3);
        assert_eq!((p.status.as_str(), p.awb.as_str()), ("cancelled", ""));
        news(&mut p, "booked", "A1", 4);
        assert_eq!(p.status, "cancelled", "late news of the old one");
        news(&mut p, "booked", "A2", 5);
        assert_eq!((p.status.as_str(), p.awb.as_str()), ("booked", "A2"));
    }

    #[test]
    fn keeps_only_safe_links_and_says_what_it_knows() {
        let mut p = Parcel::default();
        let v = json!({
            "status": "booked", "awb": "A1", "courier": "Fast", "statusText": "Booked",
            "trackingUrl": "javascript:alert(1)", "labelUrl": "https://x.example/l.pdf",
            "steps": [{ "at": "2026-12-19", "text": "Booked", "place": "Pune" }],
        });
        p.take(&values(v), 1);
        assert_eq!(p.tracking_url, "");
        assert_eq!(p.label_url, "https://x.example/l.pdf");
        assert_eq!(p.steps[0].place, "Pune");
        assert_eq!(p.words(), "Fast, A1: Booked");
        p.text.clear();
        assert_eq!(p.words(), "Fast, A1");
    }

    #[test]
    fn answers_count_for_who_asked() {
        let at = now_ms();
        let asked = |status: &str| Parcel {
            status: status.into(),
            waiting: Some(Waiting {
                id: "r1".into(),
                kind: "x".into(),
                at,
            }),
            ..Parcel::default()
        };
        let no = values(json!({ "kind": "book", "status": "failed", "error": "No money left." }));
        let mut p = asked("asked");
        p.answered("r0", &no, 1);
        assert_eq!(p, asked("asked"), "somebody else's refusal");
        p.answered("r1", &no, 1);
        assert_eq!(
            (p.status.as_str(), p.error.as_str()),
            ("failed", "No money left.")
        );
        assert_eq!(p.words(), "No money left.");
        let mut p = asked("booked");
        p.answered(
            "r1",
            &values(json!({ "kind": "label", "status": "failed" })),
            1,
        );
        assert_eq!((p.status.as_str(), p.error.as_str()), ("booked", NO_ANSWER));
        assert!(p.waits(1000).is_none());
        let prices = values(
            json!({ "kind": "rates", "status": "completed", "data": { "currency": "INR" } }),
        );
        let mut p = asked("");
        p.answered("r0", &prices, 1);
        assert!(p.rates.is_none());
        p.answered("r1", &prices, 1);
        assert_eq!(p.prices(0).unwrap().currency, "INR");
        assert!(p.prices(1).is_none(), "the order changed");
    }

    #[test]
    fn measures_what_is_packed() {
        let line = |variant: &str, quantity: i64, weight: i64| Line {
            variant: variant.into(),
            quantity,
            weight,
            ..Line::default()
        };
        let sized = Variant {
            weight: Some(300),
            length: Some(25),
            width: Some(10),
            height: Some(4),
            ..Variant::default()
        };
        let known = HashMap::from([("a".to_owned(), sized)]);
        let usual = Shipping::default();
        let size = |weight, length, width, height| Size {
            weight,
            length,
            width,
            height,
        };
        let of = |lines: &[Line]| measured(lines, &known, &usual);
        assert_eq!(of(&[line("a", 3, 0)]), size(900, 25, 10, 12));
        // One weighs what it did when it was ordered, the other what the settings say; neither has a size.
        assert_eq!(
            of(&[line("a", 1, 0), line("b", 1, 70), line("c", 2, 0)]),
            size(1370, 25, 15, 10)
        );
        assert_eq!(of(&[line("a", 5000, 0)]), size(1_000_000, 25, 10, 300));
    }

    #[test]
    fn chooses_a_courier_that_can() {
        let rate = |courier: &str, cod: bool, recommended: bool| Rate {
            courier: courier.into(),
            cod,
            recommended,
            ..Rate::default()
        };
        let all = Rates {
            rates: vec![rate("1", true, false), rate("2", false, true)],
            ..Rates::default()
        };
        let who = |c: Option<&str>, cod| chosen(&all, c, cod).map(|r| r.courier.clone());
        assert_eq!(who(None, false).unwrap(), "2");
        assert_eq!(who(None, true).unwrap(), "1");
        assert_eq!(who(Some("1"), true).unwrap(), "1");
        assert!(who(Some("2"), true).is_err() && who(Some("3"), false).is_err());
        assert!(chosen(&Rates::default(), None, false).is_err());
    }
}
