//! What an order costs. A service is priced per piece, per kg, or per piece times the fabric's factor; a rate for one
//! garment (at one branch or at all) overrides the service's base price. Express adds the service's percentage. A
//! monthly package pays for the pieces or kilos of its services until its quota is used, and pieces over the quota
//! cost the package's extra price when it has one. The same numbers are shown at the counter, in the apps and to MCP.

use crate::kit::{Get, Values, find, invalid, rupees};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;

/// The stages a piece goes through, in this order. Services choose which of the processing ones they use.
pub const FLOW: [&str; 10] = [
    "received",
    "sorting",
    "stain",
    "washing",
    "dry-cleaning",
    "drying",
    "ironing",
    "quality",
    "packing",
    "ready",
];

#[derive(Debug, Clone, Default)]
pub struct Service {
    pub id: String,
    pub name: String,
    pub code: String,
    pub pricing: String,
    pub base: f64,
    pub min_kg: f64,
    pub stages: Vec<String>,
    pub hours: f64,
    pub express_pct: f64,
    pub express_hours: f64,
}

impl Service {
    fn of(r: &RecordView) -> Self {
        Self {
            id: r.id.clone(),
            name: r.s("name").to_owned(),
            code: r.s("code").to_owned(),
            pricing: r.s("pricing").to_owned(),
            base: r.f("basePrice"),
            min_kg: r.f("minKg"),
            stages: r.list("stages"),
            hours: r.f("hours"),
            express_pct: r.f("expressPercent"),
            express_hours: r.f("expressHours"),
        }
    }

    /// Every stage a piece of this service passes, from received to ready: its own processing stages in the
    /// order of [`FLOW`], then quality check and packing.
    pub fn path(&self) -> Vec<&'static str> {
        FLOW.iter()
            .copied()
            .filter(|s| {
                matches!(*s, "received" | "quality" | "packing" | "ready")
                    || self.stages.iter().any(|t| t == s)
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Garment {
    pub name: String,
    pub fabric: String,
    pub weight: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Fabric {
    pub name: String,
    pub factor: f64,
}

#[derive(Debug, Clone)]
pub struct Rate {
    pub service: String,
    pub garment: String,
    pub branch: String,
    pub price: f64,
}

/// The organization's price list, read once per quote.
#[derive(Debug, Clone, Default)]
pub struct Catalogue {
    pub services: HashMap<String, Service>,
    pub garments: HashMap<String, Garment>,
    pub fabrics: HashMap<String, Fabric>,
    pub rates: Vec<Rate>,
}

impl Catalogue {
    pub async fn load(records: &Records, org: &str) -> ApiResult<Self> {
        let services = find(records, org, "services", json!({})).await?;
        let garments = find(records, org, "garments", json!({})).await?;
        let fabrics = find(records, org, "fabrics", json!({})).await?;
        let rates = find(records, org, "rates", json!({})).await?;
        Ok(Self {
            services: services
                .iter()
                .map(|r| (r.id.clone(), Service::of(r)))
                .collect(),
            garments: garments
                .iter()
                .map(|r| {
                    let g = Garment {
                        name: r.s("name").into(),
                        fabric: r.s("fabric").into(),
                        weight: r.f("weightKg"),
                    };
                    (r.id.clone(), g)
                })
                .collect(),
            fabrics: fabrics
                .iter()
                .map(|r| {
                    (
                        r.id.clone(),
                        Fabric {
                            name: r.s("name").into(),
                            factor: r.f("multiplier"),
                        },
                    )
                })
                .collect(),
            rates: rates
                .iter()
                .map(|r| Rate {
                    service: r.s("service").into(),
                    garment: r.s("garment").into(),
                    branch: r.s("branch").into(),
                    price: r.f("price"),
                })
                .collect(),
        })
    }

    /// The price of one piece before express: the rate of this branch, else the rate of every branch, else the
    /// service's base price; times the fabric's factor when the service is priced by fabric.
    fn unit(&self, s: &Service, garment: &str, fabric: &str, branch: &str) -> f64 {
        let rate = |b: &str| {
            self.rates
                .iter()
                .find(|r| r.service == s.id && r.garment == garment && r.branch == b)
                .map(|r| r.price)
        };
        let base = rate(branch).or_else(|| rate("")).unwrap_or(s.base);
        if s.pricing == "fabric" {
            let factor = self.fabrics.get(fabric).map_or(1.0, |f| f.factor);
            base * if factor > 0.0 { factor } else { 1.0 }
        } else {
            base
        }
    }
}

/// A line at the counter: some pieces of one garment for one service.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Line {
    /// Id of the garment in the catalogue.
    pub garment: String,
    /// Id of the service.
    pub service: String,
    /// Id of the fabric, when it is not the garment's usual one.
    #[serde(default)]
    pub fabric: String,
    /// How many pieces (1 to 100).
    #[serde(default = "one")]
    pub qty: u32,
    /// Weight of all the pieces of the line in kg (needed for services priced per kg).
    #[serde(default)]
    pub weight_kg: f64,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub brand: String,
    /// stain, tear, missing-button, faded, shrunk, zip, pocket-item.
    #[serde(default)]
    pub remarks: Vec<String>,
}

const fn one() -> u32 {
    1
}

/// What is left of a customer's package this month.
#[derive(Debug, Clone, Default)]
pub struct Quota {
    pub subscription: String,
    pub codes: Vec<String>,
    pub pieces_left: f64,
    pub kg_left: f64,
    pub counts_kg: bool,
    pub extra_piece: f64,
}

/// One piece as it will be tagged.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Piece {
    pub line: usize,
    pub garment: String,
    pub service: String,
    pub fabric: String,
    pub price: f64,
    pub weight_kg: f64,
    pub covered: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    pub pieces: Vec<Piece>,
    pub weight_kg: f64,
    pub subtotal: f64,
    pub quota_value: f64,
    pub discount: f64,
    pub total: f64,
    pub hours: f64,
    pub quota_pieces: f64,
    pub quota_kg: f64,
}

const MAX_PIECES: u32 = 300;

/// Prices the lines of one order.
pub fn quote(
    cat: &Catalogue,
    lines: &[Line],
    branch: &str,
    express: bool,
    discount: f64,
    quota: Option<&Quota>,
) -> ApiResult<Quote> {
    if lines.is_empty() {
        return Err(invalid("items", "Add at least one garment."));
    }
    if lines.iter().map(|l| l.qty).sum::<u32>() > MAX_PIECES {
        return Err(invalid(
            "items",
            format!("One order holds at most {MAX_PIECES} pieces."),
        ));
    }
    let mut q = Quote::default();
    let mut pieces_left = quota.map_or(0.0, |k| if k.counts_kg { 0.0 } else { k.pieces_left });
    let mut kg_left = quota.map_or(0.0, |k| if k.counts_kg { k.kg_left } else { 0.0 });
    // Services priced per kg are billed on the weight of all their lines, at least their least weight.
    let mut kg_weight: HashMap<&str, f64> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        let field = format!("items.{i}");
        let s = cat
            .services
            .get(&l.service)
            .ok_or_else(|| invalid(&field, "Choose a service."))?;
        let g = cat
            .garments
            .get(&l.garment)
            .ok_or_else(|| invalid(&field, "Choose a garment."))?;
        if !(1..=100).contains(&l.qty) {
            return Err(invalid(&field, "Use 1 to 100 pieces."));
        }
        if !l.fabric.is_empty() && !cat.fabrics.contains_key(&l.fabric) {
            return Err(invalid(&field, "Choose a fabric from the list."));
        }
        if !(0.0..=500.0).contains(&l.weight_kg) {
            return Err(invalid(&field, "Use 0 to 500 kg."));
        }
        let by_kg = s.pricing == "kg";
        if by_kg && l.weight_kg <= 0.0 {
            return Err(invalid(
                &field,
                format!("Weigh the {} for {}: it is priced per kg.", g.name, s.name),
            ));
        }
        let fabric = if l.fabric.is_empty() {
            g.fabric.clone()
        } else {
            l.fabric.clone()
        };
        let each_kg = if l.weight_kg > 0.0 {
            l.weight_kg / f64::from(l.qty)
        } else {
            g.weight
        };
        if by_kg {
            *kg_weight.entry(s.id.as_str()).or_default() += l.weight_kg;
        }
        let rise = if express {
            1.0 + s.express_pct.max(0.0) / 100.0
        } else {
            1.0
        };
        let hours = if express && s.express_hours > 0.0 {
            s.express_hours
        } else {
            s.hours
        };
        q.hours = q.hours.max(hours);
        let in_plan = quota.is_some_and(|k| k.codes.contains(&s.code));
        for _ in 0..l.qty {
            let price = if by_kg {
                s.base * each_kg * rise
            } else {
                cat.unit(s, &l.garment, &fabric, branch) * rise
            };
            let mut covered = false;
            let mut price = rupees(price);
            if in_plan {
                if pieces_left >= 1.0 {
                    pieces_left -= 1.0;
                    q.quota_pieces += 1.0;
                    covered = true;
                } else if kg_left >= each_kg && each_kg > 0.0 {
                    kg_left -= each_kg;
                    q.quota_kg += each_kg;
                    covered = true;
                } else if let Some(k) = quota.filter(|k| k.extra_piece > 0.0 && !k.counts_kg) {
                    price = k.extra_piece;
                }
            }
            q.pieces.push(Piece {
                line: i,
                garment: l.garment.clone(),
                service: l.service.clone(),
                fabric: fabric.clone(),
                price,
                weight_kg: each_kg,
                covered,
            });
            q.weight_kg += each_kg;
        }
    }
    // A service under its least weight is billed at that weight: the difference goes on its first piece.
    for (service, weight) in kg_weight {
        let s = &cat.services[service];
        if s.min_kg > weight {
            let rise = if express {
                1.0 + s.express_pct.max(0.0) / 100.0
            } else {
                1.0
            };
            if let Some(p) = q.pieces.iter_mut().find(|p| p.service == service) {
                p.price = rupees(p.price + (s.min_kg - weight) * s.base * rise);
            }
        }
    }
    q.weight_kg = rupees(q.weight_kg);
    q.subtotal = rupees(q.pieces.iter().map(|p| p.price).sum());
    q.quota_value = rupees(q.pieces.iter().filter(|p| p.covered).map(|p| p.price).sum());
    if !(0.0..=q.subtotal - q.quota_value + 0.001).contains(&discount) {
        return Err(invalid(
            "discount",
            "The discount is at most what is left to pay.",
        ));
    }
    q.discount = rupees(discount);
    q.total = rupees(q.subtotal - q.quota_value - q.discount).max(0.0);
    Ok(q)
}

/// The quota of a customer's active package that covers today, if any.
pub async fn quota_of(
    records: &Records,
    org: &str,
    customer: &str,
    today: &str,
) -> ApiResult<Option<Quota>> {
    let subs = find(
        records,
        org,
        "subscriptions",
        json!({ "customer": customer, "status": "active" }),
    )
    .await?;
    let Some(sub) = subs
        .into_iter()
        .find(|s| s.s("start") <= today && today <= s.s("end"))
    else {
        return Ok(None);
    };
    let Some(plan) = records.get(org, "plans", sub.s("plan")).await? else {
        return Ok(None);
    };
    Ok(Some(Quota {
        subscription: sub.id.clone(),
        codes: plan.list("services"),
        pieces_left: sub.f("piecesLeft").max(0.0),
        kg_left: sub.f("kgLeft").max(0.0),
        counts_kg: plan.f("pieces") <= 0.0 && plan.f("kg") > 0.0,
        extra_piece: plan.f("extraPiece"),
    }))
}

/// Points earned for a total.
pub fn points(total: f64, per_100: f64) -> f64 {
    (total / 100.0 * per_100).floor().max(0.0)
}

/// The fields of a price list a quote needs, for answers.
pub fn names(cat: &Catalogue, pieces: &[Piece]) -> Vec<Values> {
    pieces
        .iter()
        .map(|p| {
            let s = cat.services.get(&p.service).cloned().unwrap_or_default();
            let g = cat.garments.get(&p.garment).cloned().unwrap_or_default();
            let mut v = crate::kit::vals(serde_json::to_value(p).unwrap_or_default());
            v.insert("garmentName".into(), json!(g.name));
            v.insert("serviceName".into(), json!(s.name));
            v.insert(
                "fabricName".into(),
                json!(cat.fabrics.get(&p.fabric).map_or("", |f| f.name.as_str())),
            );
            v
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample() -> Catalogue {
        let svc = |id: &str, code: &str, pricing: &str, base: f64, stages: &[&str]| Service {
            id: id.into(),
            name: id.into(),
            code: code.into(),
            pricing: pricing.into(),
            base,
            min_kg: if pricing == "kg" { 3.0 } else { 0.0 },
            stages: stages.iter().map(|s| (*s).to_owned()).collect(),
            hours: 48.0,
            express_pct: 50.0,
            express_hours: 24.0,
        };
        let mut c = Catalogue::default();
        for s in [
            svc("iron", "i", "piece", 10.0, &["ironing"]),
            svc("dc", "dc", "fabric", 100.0, &["stain", "dry-cleaning"]),
            svc("wf", "wf", "kg", 60.0, &["washing", "drying"]),
        ] {
            c.services.insert(s.id.clone(), s);
        }
        c.garments.insert(
            "shirt".into(),
            Garment {
                name: "Shirt".into(),
                fabric: "cotton".into(),
                weight: 0.25,
            },
        );
        c.garments.insert(
            "saree".into(),
            Garment {
                name: "Saree".into(),
                fabric: "silk".into(),
                weight: 0.6,
            },
        );
        c.fabrics.insert(
            "cotton".into(),
            Fabric {
                name: "Cotton".into(),
                factor: 1.0,
            },
        );
        c.fabrics.insert(
            "silk".into(),
            Fabric {
                name: "Silk".into(),
                factor: 2.0,
            },
        );
        c.rates.push(Rate {
            service: "iron".into(),
            garment: "saree".into(),
            branch: String::new(),
            price: 40.0,
        });
        c.rates.push(Rate {
            service: "iron".into(),
            garment: "saree".into(),
            branch: "b2".into(),
            price: 35.0,
        });
        c
    }

    fn line(garment: &str, service: &str, qty: u32, kg: f64) -> Line {
        Line {
            garment: garment.into(),
            service: service.into(),
            fabric: String::new(),
            qty,
            weight_kg: kg,
            color: String::new(),
            brand: String::new(),
            remarks: vec![],
        }
    }

    #[test]
    fn prices_by_piece_rate_fabric_and_kg() {
        let c = sample();
        let q = quote(
            &c,
            &[line("shirt", "iron", 3, 0.0), line("saree", "iron", 1, 0.0)],
            "b1",
            false,
            0.0,
            None,
        )
        .unwrap();
        assert_eq!(q.pieces.len(), 4);
        assert!((q.subtotal - 70.0).abs() < 1e-9, "{}", q.subtotal);
        let q = quote(&c, &[line("saree", "iron", 1, 0.0)], "b2", false, 0.0, None).unwrap();
        assert!((q.total - 35.0).abs() < 1e-9, "branch rate wins");
        let q = quote(&c, &[line("saree", "dc", 1, 0.0)], "b1", true, 0.0, None).unwrap();
        assert!(
            (q.total - 300.0).abs() < 1e-9,
            "silk factor 2 and express 50%: {}",
            q.total
        );
        assert!((q.hours - 24.0).abs() < 1e-9);
        let q = quote(&c, &[line("shirt", "wf", 8, 2.0)], "b1", false, 0.0, None).unwrap();
        assert!(
            (q.subtotal - 180.0).abs() < 1e-6,
            "least 3 kg billed: {}",
            q.subtotal
        );
        let q = quote(&c, &[line("shirt", "wf", 10, 5.0)], "b1", false, 20.0, None).unwrap();
        assert!((q.total - 280.0).abs() < 1e-6 && (q.weight_kg - 5.0).abs() < 1e-9);
    }

    #[test]
    fn package_quota_pays_until_used() {
        let c = sample();
        let k = Quota {
            codes: vec!["i".into()],
            pieces_left: 2.0,
            extra_piece: 8.0,
            ..Quota::default()
        };
        let q = quote(
            &c,
            &[line("shirt", "iron", 3, 0.0), line("saree", "dc", 1, 0.0)],
            "b1",
            false,
            0.0,
            Some(&k),
        )
        .unwrap();
        assert!((q.quota_pieces - 2.0).abs() < 1e-9);
        assert!((q.quota_value - 20.0).abs() < 1e-9);
        assert!(
            (q.total - 208.0).abs() < 1e-9,
            "third shirt at the extra price, saree not in plan: {}",
            q.total
        );
        let kg = Quota {
            codes: vec!["wf".into()],
            kg_left: 1.0,
            counts_kg: true,
            ..Quota::default()
        };
        let q = quote(
            &c,
            &[line("shirt", "wf", 4, 4.0)],
            "b1",
            false,
            0.0,
            Some(&kg),
        )
        .unwrap();
        assert!((q.quota_kg - 1.0).abs() < 1e-9 && (q.total - 180.0).abs() < 1e-6);
    }

    #[test]
    fn refuses_what_cannot_be_priced() {
        let c = sample();
        assert!(quote(&c, &[], "b", false, 0.0, None).is_err());
        assert!(quote(&c, &[line("shirt", "nope", 1, 0.0)], "b", false, 0.0, None).is_err());
        assert!(quote(&c, &[line("nope", "iron", 1, 0.0)], "b", false, 0.0, None).is_err());
        assert!(quote(&c, &[line("shirt", "iron", 0, 0.0)], "b", false, 0.0, None).is_err());
        assert!(quote(&c, &[line("shirt", "wf", 2, 0.0)], "b", false, 0.0, None).is_err());
        assert!(
            quote(
                &c,
                &[line("shirt", "iron", 1, 900.0)],
                "b",
                false,
                0.0,
                None
            )
            .is_err()
        );
        let mut l = line("shirt", "iron", 1, 0.0);
        l.fabric = "denim".into();
        assert!(quote(&c, &[l], "b", false, 0.0, None).is_err());
        assert!(quote(&c, &[line("shirt", "iron", 1, 0.0)], "b", false, 11.0, None).is_err());
        let many: Vec<Line> = (0..4).map(|_| line("shirt", "iron", 100, 0.0)).collect();
        assert!(quote(&c, &many, "b", false, 0.0, None).is_err());
    }

    #[test]
    fn paths_follow_the_flow() {
        let c = sample();
        assert_eq!(
            c.services["dc"].path(),
            vec![
                "received",
                "stain",
                "dry-cleaning",
                "quality",
                "packing",
                "ready"
            ]
        );
        assert_eq!(
            c.services["iron"].path(),
            vec!["received", "ironing", "quality", "packing", "ready"]
        );
        assert!((points(1_250.0, 2.0) - 25.0).abs() < 1e-9);
        let named = names(
            &c,
            &quote(&c, &[line("shirt", "iron", 1, 0.0)], "b", false, 0.0, None)
                .unwrap()
                .pieces,
        );
        assert_eq!(named[0].s("garmentName"), "Shirt");
    }
}
