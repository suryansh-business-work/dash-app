//! The bill of a visit. A package pays for the services it covers while it has sessions left, a membership takes its
//! percentage off the others, an owner or admin may give a further discount, and tips go to the people who did the work.
//! Finishing the bill finishes the visit: sessions are used up, everyone's commission is worked out from what was really
//! paid, and the client's history grows.

use crate::diary::{self, LOCK, page, still_open};
use crate::kit::{
    Get, conflict, invalid, local_text, locked, ms, must, now_ms, patch, rupees, stamp, vals,
};
use crate::notify;
use crate::plans::{self, MEMBERSHIP, PACKAGE};
use crate::shop::Shop;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const METHODS: [&str; 5] = ["cash", "upi", "card", "online", "other"];

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Paid {
    pub amount: f64,
    /// cash, upi, card, online or other.
    pub method: String,
}

impl Paid {
    fn check(&self) -> ApiResult<()> {
        if !METHODS.contains(&self.method.as_str()) {
            return Err(invalid("method", "Choose how it was paid."));
        }
        if !self.amount.is_finite() || self.amount <= 0.0 {
            return Err(invalid("amount", "Enter an amount."));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Bill {
    /// Taken off the bill after packages and memberships (owners and admins).
    pub discount: f64,
    pub tip: f64,
    /// Let the client's packages pay for what they cover.
    pub use_packages: bool,
    pub payments: Vec<Paid>,
}

impl Default for Bill {
    fn default() -> Self {
        Self {
            discount: 0.0,
            tip: 0.0,
            use_packages: true,
            payments: vec![],
        }
    }
}

/// A service on the bill.
#[derive(Debug, Clone)]
struct Row {
    line: RecordView,
    net: f64,
    covered: &'static str,
    package: String,
    /// What the commission is worked out from.
    worth: f64,
}

struct Worked {
    rows: Vec<Row>,
    subtotal: f64,
    total: f64,
    /// Sessions used of each package.
    used: BTreeMap<String, u32>,
}

/// Works a bill out.
async fn work(
    records: &Records,
    org: &str,
    shop: &Shop,
    a: &RecordView,
    b: &Bill,
) -> ApiResult<Worked> {
    for (field, x) in [("discount", b.discount), ("tip", b.tip)] {
        if !x.is_finite() || x < 0.0 {
            return Err(invalid(field, "Use 0 or more."));
        }
    }
    let today = records.today(org).await;
    let client = a.s("client");
    let packs = if b.use_packages {
        plans::active(records, org, PACKAGE, client, &today).await?
    } else {
        vec![]
    };
    let members = plans::active(records, org, MEMBERSHIP, client, &today).await?;
    let mut offers = vec![];
    for p in &packs {
        offers.push((p, records.get(org, "packages", p.s("package")).await?));
    }
    let mut used: BTreeMap<String, u32> = BTreeMap::new();
    let mut rows = vec![];
    for line in diary::lines(records, org, &a.id).await? {
        let service = shop.services.get(line.s("service"));
        let category = service.map_or("", |s| s.s("category"));
        let price = line.f("price");
        let pack = offers.iter().find(|(p, offer)| {
            let left = p.f("left") - f64::from(used.get(&p.id).copied().unwrap_or(0));
            let covers = offer.as_ref().is_some_and(|o| {
                o.s("service") == line.s("service")
                    || (o.s("service").is_empty() && ["", category].contains(&o.s("category")))
            });
            left >= 1.0 && covers
        });
        if let Some((p, _)) = pack {
            *used.entry(p.id.clone()).or_default() += 1;
            rows.push(Row {
                net: 0.0,
                covered: "package",
                package: p.id.clone(),
                worth: p.f("sessionValue"),
                line,
            });
            continue;
        }
        let off = members
            .iter()
            .filter(|m| m.s("category").is_empty() || m.s("category") == category)
            .map(|m| m.f("discountPercent"))
            .fold(0.0, f64::max);
        let net = rupees(price * (1.0 - off / 100.0));
        rows.push(Row {
            net,
            covered: if off > 0.0 { "membership" } else { "client" },
            package: String::new(),
            worth: net,
            line,
        });
    }
    let before: f64 = rows.iter().map(|r| r.net).sum();
    if b.discount > before + 0.005 {
        return Err(invalid("discount", "This is more than the bill."));
    }
    // The discount is shared by price; the last row takes what rounding left.
    let mut left = rupees(b.discount);
    let last = rows.iter().rposition(|r| r.net > 0.0);
    for (i, r) in rows.iter_mut().enumerate().filter(|_| before > 0.0) {
        let part = if Some(i) == last {
            left
        } else {
            rupees(b.discount * r.net / before).min(left)
        };
        if r.net > 0.0 {
            r.net = rupees(r.net - part);
            r.worth = r.net;
            left = rupees(left - part);
        }
    }
    Ok(Worked {
        subtotal: rupees(rows.iter().map(|r| r.line.f("price")).sum()),
        total: rupees(rows.iter().map(|r| r.net).sum::<f64>() + b.tip),
        rows,
        used,
    })
}

/// What a bill would be, before it is finished.
pub async fn quote(records: &Records, org: &str, id: &str, b: &Bill) -> ApiResult<Value> {
    let a = must(records, org, "appointments", id).await?;
    still_open(&a)?;
    let shop = Shop::load(records, org).await?;
    let w = work(records, org, &shop, &a, b).await?;
    let rows: Vec<Value> = w
        .rows
        .iter()
        .map(|r| json!({ "id": r.line.id, "what": r.line.s("what"), "price": r.line.f("price"), "net": r.net, "covered": r.covered }))
        .collect();
    let off = rupees(w.subtotal + b.tip - w.total);
    Ok(
        json!({ "lines": rows, "subtotal": w.subtotal, "discount": off, "tip": b.tip, "total": w.total }),
    )
}

fn state(total: f64, paid: f64, by_package: bool) -> &'static str {
    match () {
        () if total <= 0.0 && by_package => "package",
        () if paid + 0.005 >= total => "paid",
        () if paid > 0.0 => "partly",
        () => "unpaid",
    }
}

/// Finishes a visit with its bill.
pub async fn checkout(
    records: &Records,
    org: &str,
    id: &str,
    b: &Bill,
    who: &Actor,
) -> ApiResult<Value> {
    for p in &b.payments {
        p.check()?;
    }
    let done = locked(records, org, LOCK, async {
        let a = must(records, org, "appointments", id).await?;
        still_open(&a)?;
        let today = records.today(org).await;
        let day = local_text(records, org, ms(a.s("startsAt")).unwrap_or(0)).await;
        if day[..10] > *today {
            return Err(conflict("This appointment is on a later day. Move it to today first."));
        }
        let shop = Shop::load(records, org).await?;
        let w = work(records, org, &shop, &a, b).await?;
        let paid = rupees(b.payments.iter().map(|p| p.amount).sum());
        if paid > w.total + 0.005 {
            return Err(invalid("amount", "This is more than the bill."));
        }
        for (pack, n) in &w.used {
            let p = must(records, org, "client-packages", pack).await?;
            let left = p.f("left") - f64::from(*n);
            let v = vals(json!({ "left": left, "status": if left < 1.0 { "used-up" } else { "active" } }));
            patch(records, org, "client-packages", pack, &v, who).await?;
        }
        let n = w.rows.len().max(1);
        let mut tips = rupees(b.tip);
        for (i, r) in w.rows.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let tip = if i + 1 == n { tips } else { rupees(b.tip / n as f64) };
            tips = rupees(tips - tip);
            let earned = shop
                .services
                .get(r.line.s("service"))
                .zip(shop.person(r.line.s("staff")))
                .map_or(0.0, |(s, p)| shop.commission(s, p, r.worth));
            let v = vals(json!({
                "status": "done", "doneOn": today, "net": r.net, "covered": r.covered, "clientPackage": r.package,
                "commission": earned, "tip": tip,
            }));
            patch(records, org, "visits", &r.line.id, &v, who).await?;
        }
        let v = vals(json!({
            "status": "done", "doneOn": today, "subtotal": w.subtotal, "discount": rupees(w.subtotal + b.tip - w.total),
            "tip": b.tip, "total": w.total, "paid": paid, "due": rupees(w.total - paid),
            "payment": state(w.total, paid, !w.used.is_empty()),
        }));
        let after = patch(records, org, "appointments", id, &v, who).await?;
        let client = must(records, org, "clients", a.s("client")).await?;
        for p in &b.payments {
            receive(records, org, &client, "visit", id, a.s("number"), p.amount, &p.method, who).await?;
        }
        let grown = vals(json!({ "visits": client.f("visits") + 1.0, "spent": rupees(client.f("spent") + w.total), "lastVisit": today }));
        patch(records, org, "clients", &client.id, &grown, who).await?;
        Ok(after)
    })
    .await?;
    notify::appointment(records, org, &done, "bill").await?;
    page(records, org, id).await
}

/// Takes money for a finished visit that was not fully paid.
pub async fn pay(
    records: &Records,
    org: &str,
    id: &str,
    p: &Paid,
    who: &Actor,
) -> ApiResult<Value> {
    p.check()?;
    locked(records, org, LOCK, async {
        let a = must(records, org, "appointments", id).await?;
        if a.s("status") != "done" {
            return Err(conflict("Finish the bill first."));
        }
        if p.amount > a.f("due") + 0.005 {
            return Err(invalid("amount", "This is more than what is due."));
        }
        let paid = rupees(a.f("paid") + p.amount);
        let v = vals(json!({ "paid": paid, "due": rupees(a.f("total") - paid), "payment": state(a.f("total"), paid, false) }));
        patch(records, org, "appointments", id, &v, who).await?;
        let client = must(records, org, "clients", a.s("client")).await?;
        receive(records, org, &client, "visit", id, a.s("number"), p.amount, &p.method, who).await
    })
    .await?;
    page(records, org, id).await
}

/// Writes a payment down; nothing for nothing.
#[allow(clippy::too_many_arguments)]
pub async fn receive(
    records: &Records,
    org: &str,
    client: &RecordView,
    kind: &str,
    appointment: &str,
    label: &str,
    amount: f64,
    method: &str,
    who: &Actor,
) -> ApiResult<()> {
    if amount <= 0.0 {
        return Ok(());
    }
    let v = vals(json!({
        "label": label, "kind": kind, "client": client.id, "clientName": client.s("name"), "email": client.s("email"),
        "phone": client.s("phone"), "appointment": appointment, "amount": rupees(amount), "method": method, "paidAt": stamp(now_ms()),
    }));
    records.create(org, "payments", &v, None, who).await?;
    Ok(())
}
