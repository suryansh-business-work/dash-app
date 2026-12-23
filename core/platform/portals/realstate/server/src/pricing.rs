//! What a unit costs: the base price from its area and rate, floor rise and location charge, the project's price
//! list, discounts, GST, the charges asked for at possession, stamp duty and registration. The same sums make a unit's
//! base price, a cost sheet and a booking, so they never disagree.

use crate::kit::{Read, Values, paise_of, rupees, share};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::RecordView;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The area a project prices by, with the carpet area when the unit lacks that one.
pub fn area(project: &Values, unit: &Values) -> f64 {
    let key = match project.s("areaBasis") {
        "built-up" => "builtUpArea",
        "super" => "superArea",
        "plot" => "plotArea",
        _ => "carpetArea",
    };
    let a = unit.f(key);
    if a > 0.0 {
        a
    } else if unit.f("carpetArea") > 0.0 {
        unit.f("carpetArea")
    } else {
        unit.f("plotArea")
    }
}

/// Area, rate, base price, floor rise and location charge of a unit, in paise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Base {
    pub rate: i64,
    pub base: i64,
    pub floor_rise: i64,
    pub plc: i64,
}

impl Base {
    pub fn of(project: &Values, unit: &Values) -> Self {
        let a = area(project, unit);
        let rate = if unit.f("rate") > 0.0 {
            unit.f("rate")
        } else {
            project.f("baseRate")
        };
        let floors = unit.int("floor") - project.int("floorRiseFrom") + 1;
        let rise = if project.get("floorRiseFrom").is_none_or(Value::is_null) {
            unit.int("floor")
        } else {
            floors
        };
        Self {
            rate: paise_of(rate),
            base: paise_of(a * rate),
            floor_rise: paise_of(a * project.f("floorRise") * rise.max(0) as f64),
            plc: paise_of(a * unit.f("plc")),
        }
    }

    pub fn price(&self) -> i64 {
        self.base + self.floor_rise + self.plc
    }
}

/// One line of the price list as it applies to a unit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Line {
    pub charge: String,
    pub name: String,
    /// agreement or possession.
    pub part: String,
    pub amount: i64,
    pub gst: i64,
    pub optional: bool,
}

/// A whole cost sheet, in paise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Sheet {
    pub area: f64,
    pub rate: i64,
    pub base: i64,
    pub floor_rise: i64,
    pub plc: i64,
    pub lines: Vec<Line>,
    /// Charges that are part of the agreement value.
    pub charges: i64,
    pub plan_discount: i64,
    pub discount: i64,
    pub agreement_value: i64,
    pub gst: i64,
    pub possession: i64,
    pub stamp_duty: i64,
    pub registration: i64,
    pub total: i64,
}

/// What a person asks the sheet for.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Ask {
    pub unit: String,
    pub buyer: String,
    pub plan: String,
    /// Whole rupees off.
    pub discount: f64,
    pub discount_reason: String,
    /// Optional charges the buyer leaves out (their ids).
    pub leave_out: Vec<String>,
}

fn applies(charge: &Values, unit: &Values) -> bool {
    let fits = |list: &str, field: &str| {
        let only = charge.list(list);
        only.is_empty() || only.iter().any(|v| v == unit.s(field))
    };
    charge.on("active") && fits("kinds", "kind") && fits("configurations", "configuration")
}

impl Sheet {
    /// The sheet of `unit` in `project` with the project's `charges`, a plan's discount and the one a person gives.
    pub fn work_out(
        project: &Values,
        unit: &Values,
        charges: &[RecordView],
        plan_discount_percent: f64,
        ask: &Ask,
    ) -> ApiResult<Self> {
        let a = area(project, unit);
        if a <= 0.0 {
            return Err(ApiError::invalid(
                [(
                    "unit".to_owned(),
                    "This unit has no area to price by.".to_owned(),
                )]
                .into(),
            ));
        }
        let b = Base::of(project, unit);
        if b.base <= 0 {
            return Err(ApiError::invalid(
                [(
                    "unit".to_owned(),
                    "Give the unit or its project a rate per sq ft first.".to_owned(),
                )]
                .into(),
            ));
        }
        let mut sheet = Self {
            area: a,
            rate: b.rate,
            base: b.base,
            floor_rise: b.floor_rise,
            plc: b.plc,
            ..Self::default()
        };
        for c in charges.iter().filter(|c| applies(&c.values, unit)) {
            let v = &c.values;
            if v.on("optional") && ask.leave_out.contains(&c.id) {
                continue;
            }
            let amount = match v.s("basis") {
                "area" => paise_of(v.f("amount") * a),
                "percent" => share(b.base, v.f("amount")),
                _ => v.paise("amount"),
            };
            let line = Line {
                charge: c.id.clone(),
                name: v.s("name").to_owned(),
                part: if v.s("part") == "possession" {
                    "possession"
                } else {
                    "agreement"
                }
                .to_owned(),
                amount,
                gst: share(amount, v.f("gstPercent")),
                optional: v.on("optional"),
            };
            if line.part == "possession" {
                sheet.possession += line.amount + line.gst;
            } else {
                sheet.charges += line.amount;
            }
            sheet.lines.push(line);
        }
        sheet.plan_discount = share(b.base, plan_discount_percent);
        sheet.discount = paise_of(ask.discount);
        if sheet.discount < 0 {
            return Err(ApiError::invalid(
                [("discount".to_owned(), "Use an amount from 0.".to_owned())].into(),
            ));
        }
        if sheet.discount + sheet.plan_discount > b.base {
            return Err(ApiError::invalid(
                [(
                    "discount".to_owned(),
                    "The discount is more than the base price.".to_owned(),
                )]
                .into(),
            ));
        }
        let priced = b.price() - sheet.discount - sheet.plan_discount;
        sheet.agreement_value = priced + sheet.charges;
        let charge_gst: i64 = sheet
            .lines
            .iter()
            .filter(|l| l.part == "agreement")
            .map(|l| l.gst)
            .sum();
        sheet.gst = share(priced, project.f("gstPercent")) + charge_gst;
        sheet.stamp_duty = share(sheet.agreement_value, project.f("stampDutyPercent"));
        sheet.registration = share(sheet.agreement_value, project.f("registrationPercent"));
        sheet.total = sheet.agreement_value
            + sheet.gst
            + sheet.possession
            + sheet.stamp_duty
            + sheet.registration;
        Ok(sheet)
    }

    /// The discount as a percent of the base price.
    #[allow(clippy::cast_precision_loss)]
    pub fn discount_percent(&self) -> f64 {
        if self.base == 0 {
            0.0
        } else {
            self.discount as f64 * 100.0 / self.base as f64
        }
    }

    /// The sheet's figures as the fields of a cost sheet hold them.
    pub fn fields(&self) -> Values {
        crate::kit::values(json!({
            "area": self.area, "rate": rupees(self.rate), "basePrice": rupees(self.base), "floorRise": rupees(self.floor_rise),
            "plc": rupees(self.plc), "charges": rupees(self.charges), "discount": rupees(self.discount + self.plan_discount),
            "agreementValue": rupees(self.agreement_value), "gst": rupees(self.gst), "possessionCharges": rupees(self.possession),
            "stampDuty": rupees(self.stamp_duty), "registration": rupees(self.registration), "total": rupees(self.total),
        }))
    }

    /// The lines people read, top to bottom, as (what, paise).
    pub fn rows(&self) -> Vec<(String, i64)> {
        let mut rows = vec![(format!("Base price ({} sq ft)", self.area), self.base)];
        for (what, n) in [
            ("Floor rise", self.floor_rise),
            ("Location charge", self.plc),
        ] {
            if n != 0 {
                rows.push((what.to_owned(), n));
            }
        }
        for l in self.lines.iter().filter(|l| l.part == "agreement") {
            rows.push((l.name.clone(), l.amount));
        }
        if self.plan_discount != 0 {
            rows.push(("Payment plan discount".to_owned(), -self.plan_discount));
        }
        if self.discount != 0 {
            rows.push(("Discount".to_owned(), -self.discount));
        }
        rows.push(("Agreement value".to_owned(), self.agreement_value));
        rows.push(("GST".to_owned(), self.gst));
        for l in self.lines.iter().filter(|l| l.part == "possession") {
            rows.push((
                format!("{} (at possession, with GST)", l.name),
                l.amount + l.gst,
            ));
        }
        rows.push(("Stamp duty".to_owned(), self.stamp_duty));
        rows.push(("Registration fee".to_owned(), self.registration));
        rows.push(("All in".to_owned(), self.total));
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::values;

    fn project() -> Values {
        values(
            json!({ "areaBasis": "carpet", "baseRate": 5000, "floorRise": 50, "floorRiseFrom": 5, "gstPercent": 5, "stampDutyPercent": 6, "registrationPercent": 1 }),
        )
    }

    fn charge(id: &str, v: Value) -> RecordView {
        let mut r = RecordView::from_doc(&mongodb::bson::doc! { "_id": id });
        r.values = values(v);
        r
    }

    #[test]
    fn prices_a_flat_line_by_line() {
        let unit = values(
            json!({ "carpetArea": 1000, "floor": 7, "plc": 100, "kind": "apartment", "configuration": "2bhk" }),
        );
        let charges = [
            charge(
                "park",
                json!({ "name": "Car park", "basis": "fixed", "amount": 300000, "part": "agreement", "gstPercent": 18, "active": true }),
            ),
            charge(
                "club",
                json!({ "name": "Club", "basis": "fixed", "amount": 100000, "part": "possession", "gstPercent": 18, "active": true, "optional": true }),
            ),
            charge(
                "ifms",
                json!({ "name": "IFMS", "basis": "area", "amount": 50, "part": "possession", "gstPercent": 0, "active": true }),
            ),
            charge(
                "villa",
                json!({ "name": "Garden", "basis": "fixed", "amount": 1, "kinds": ["villa"], "active": true }),
            ),
            charge(
                "off",
                json!({ "name": "Old", "basis": "percent", "amount": 1, "active": false }),
            ),
        ];
        let ask = Ask {
            discount: 100_000.0,
            ..Ask::default()
        };
        let s = Sheet::work_out(&project(), &unit, &charges, 2.0, &ask).unwrap();
        // 1000 sq ft at 5000; three floors of rise at 50; location charge 100.
        assert_eq!(
            (s.base, s.floor_rise, s.plc),
            (5_000_000_00, 150_000_00, 100_000_00)
        );
        assert_eq!(s.plan_discount, 100_000_00);
        assert_eq!(
            s.agreement_value,
            5_000_000_00 + 150_000_00 + 100_000_00 - 200_000_00 + 300_000_00
        );
        assert_eq!(s.gst, share(5_050_000_00, 5.0) + 54_000_00);
        assert_eq!(s.possession, 118_000_00 + 50_000_00);
        assert_eq!(
            s.total,
            s.agreement_value + s.gst + s.possession + s.stamp_duty + s.registration
        );
        assert_eq!(s.lines.len(), 3);
        assert!((s.discount_percent() - 2.0).abs() < 1e-9);
        assert_eq!(s.rows().last().unwrap().1, s.total);
        assert_eq!(s.fields()["agreementValue"], rupees(s.agreement_value));

        let left = Ask {
            leave_out: vec!["club".into()],
            ..Ask::default()
        };
        let s2 = Sheet::work_out(&project(), &unit, &charges, 0.0, &left).unwrap();
        assert_eq!(s2.possession, 50_000_00);
    }

    #[test]
    fn refuses_what_cannot_be_priced() {
        let p = project();
        let none = values(json!({ "floor": 1 }));
        assert_eq!(
            Sheet::work_out(&p, &none, &[], 0.0, &Ask::default())
                .unwrap_err()
                .status,
            422
        );
        let free = values(json!({ "carpetArea": 10 }));
        let mut p0 = p.clone();
        p0.insert("baseRate".into(), json!(0));
        assert_eq!(
            Sheet::work_out(&p0, &free, &[], 0.0, &Ask::default())
                .unwrap_err()
                .status,
            422
        );
        let too_much = Ask {
            discount: 1e9,
            ..Ask::default()
        };
        assert_eq!(
            Sheet::work_out(&p, &free, &[], 0.0, &too_much)
                .unwrap_err()
                .status,
            422
        );
        let negative = Ask {
            discount: -1.0,
            ..Ask::default()
        };
        assert_eq!(
            Sheet::work_out(&p, &free, &[], 0.0, &negative)
                .unwrap_err()
                .status,
            422
        );
    }

    #[test]
    fn prices_by_the_area_the_project_says() {
        let unit =
            values(json!({ "carpetArea": 800, "superArea": 1100, "plotArea": 2000, "floor": 0 }));
        let mut p = project();
        assert!((area(&p, &unit) - 800.0).abs() < 1e-9);
        for (basis, want) in [("super", 1100.0), ("plot", 2000.0), ("built-up", 800.0)] {
            p.insert("areaBasis".into(), json!(basis));
            assert!((area(&p, &unit) - want).abs() < 1e-9, "{basis}");
        }
        // Below the first floor with rise, nothing is added.
        assert_eq!(Base::of(&project(), &unit).floor_rise, 0);
        let mut rise_everywhere = project();
        rise_everywhere.remove("floorRiseFrom");
        let up = values(json!({ "carpetArea": 100, "floor": 3 }));
        assert_eq!(
            Base::of(&rise_everywhere, &up).floor_rise,
            paise_of(100.0 * 50.0 * 3.0)
        );
    }
}
