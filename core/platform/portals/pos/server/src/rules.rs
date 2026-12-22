//! The shop's rules at the counter, kept as the one record of the `settings` module: the name on the bill, the tax of
//! items with none, the discount a cashier may give alone, whether a shift must be open, and the poster's link.

use crate::desk::{Desk, Values, bad, flag, num, text};
use portal_engine::error::ApiResult;
use serde_json::{Value, json};

const MODULE: &str = "settings";
const SOURCE: &str = "pos.settings";

#[derive(Debug, Clone, PartialEq)]
pub struct Rules {
    pub shop: String,
    pub address: String,
    pub phone: String,
    pub tax_number: String,
    pub default_tax: String,
    pub discount_limit: f64,
    pub require_shift: bool,
    pub footer: String,
    pub order_link: String,
    pub version: i64,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            shop: String::new(),
            address: String::new(),
            phone: String::new(),
            tax_number: String::new(),
            default_tax: String::new(),
            discount_limit: 10.0,
            require_shift: true,
            footer: String::new(),
            order_link: String::new(),
            version: 0,
        }
    }
}

impl Rules {
    pub async fn load(d: &Desk<'_>) -> ApiResult<Self> {
        let Some(rec) = d.r.find_by_source(d.org, MODULE, SOURCE).await? else {
            return Ok(Self::default());
        };
        let v = &rec.values;
        Ok(Self {
            shop: text(v, "shopName").to_owned(),
            address: text(v, "address").to_owned(),
            phone: text(v, "phone").to_owned(),
            tax_number: text(v, "taxNumber").to_owned(),
            default_tax: text(v, "defaultTax").to_owned(),
            discount_limit: if v.contains_key("discountLimit") {
                num(v, "discountLimit")
            } else {
                10.0
            },
            require_shift: !v.contains_key("requireShift") || flag(v, "requireShift"),
            footer: text(v, "receiptFooter").to_owned(),
            order_link: text(v, "orderLink").to_owned(),
            version: rec.version,
        })
    }

    /// What the settings page and the tools show.
    pub fn json(&self) -> Value {
        json!({
            "shopName": self.shop, "address": self.address, "phone": self.phone, "taxNumber": self.tax_number,
            "defaultTax": self.default_tax, "discountLimit": self.discount_limit, "requireShift": self.require_shift,
            "receiptFooter": self.footer, "orderLink": self.order_link, "version": self.version,
        })
    }

    /// Saves what owners and admins changed; 409 when somebody saved in between.
    pub async fn save(d: &Desk<'_>, mut next: Values) -> ApiResult<Self> {
        d.boss_only("change the settings")?;
        let was = next.remove("version").and_then(|v| v.as_i64()).unwrap_or(0);
        if text(&next, "shopName").trim().is_empty() {
            return Err(bad("shopName", "Write the name that goes on the bill."));
        }
        let limit = num(&next, "discountLimit");
        if !(0.0..=100.0).contains(&limit) {
            return Err(bad("discountLimit", "Use a percent from 0 to 100."));
        }
        let link = text(&next, "orderLink");
        if !link.is_empty() && !(link.starts_with("https://") || link.starts_with("http://")) {
            return Err(bad(
                "orderLink",
                "Use an address that starts with https://.",
            ));
        }
        match d.r.find_by_source(d.org, MODULE, SOURCE).await? {
            Some(rec) => {
                if rec.version != was {
                    return Err(crate::desk::refuse(
                        "Someone else changed the settings. Reload them and try again.",
                    ));
                }
                d.change(MODULE, &rec, next).await?;
            }
            None => {
                d.make(MODULE, &next, Some(SOURCE.to_owned())).await?;
            }
        }
        Self::load(d).await
    }
}
