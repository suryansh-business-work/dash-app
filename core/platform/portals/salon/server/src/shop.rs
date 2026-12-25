//! The salon's setup, read once per request: who works, what they do, what a service costs with each of them and what
//! they earn for it.

use crate::kit::{Get, find, missing, rupees};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::json;
use std::collections::HashMap;

pub struct Shop {
    pub branches: Vec<RecordView>,
    pub staff: Vec<RecordView>,
    pub services: HashMap<String, RecordView>,
    pub levels: HashMap<String, RecordView>,
    rates: Vec<RecordView>,
    rules: Vec<RecordView>,
}

/// Setup records say whether they are in use; one that never said is.
pub fn on(r: &RecordView) -> bool {
    !r.values.contains_key("active") || r.yes("active")
}

impl Shop {
    pub async fn load(records: &Records, org: &str) -> ApiResult<Self> {
        let all = async |module: &str| find(records, org, module, json!({})).await;
        let by_id = |rows: Vec<RecordView>| rows.into_iter().map(|r| (r.id.clone(), r)).collect();
        Ok(Self {
            branches: all("branches").await?,
            staff: all("staff").await?,
            services: by_id(all("services").await?),
            levels: by_id(all("levels").await?),
            rates: all("rates").await?,
            rules: all("commission-rules").await?,
        })
    }

    pub fn service(&self, id: &str) -> ApiResult<&RecordView> {
        let s = self.services.get(id).filter(|s| on(s));
        s.ok_or_else(|| missing("The service"))
    }

    pub fn person(&self, id: &str) -> Option<&RecordView> {
        self.staff.iter().find(|s| s.id == id)
    }

    /// Does this person do this service at this branch?
    pub fn does(&self, person: &RecordView, service: &RecordView, branch: &str) -> bool {
        let skills = person.list("skills");
        on(person)
            && person.s("branch") == branch
            && (skills.is_empty() || skills.iter().any(|c| c == service.s("category")))
    }

    /// The price and minutes of a service with this person: the level's own price, else the service's changed by the
    /// level's percentage.
    pub fn price(&self, service: &RecordView, person: &RecordView) -> (f64, i64) {
        let level = person.s("level");
        let own = self
            .rates
            .iter()
            .find(|r| r.s("service") == service.id && !level.is_empty() && r.s("level") == level);
        let minutes = own.map_or(0.0, |r| r.f("minutes"));
        let minutes = if minutes > 0.0 {
            minutes
        } else {
            service.f("minutes")
        };
        let price = own.map_or_else(
            || {
                let more = self.levels.get(level).map_or(0.0, |l| l.f("pricePercent"));
                service.f("price") * (1.0 + more / 100.0)
            },
            |r| r.f("price"),
        );
        (rupees(price), whole(minutes).max(5))
    }

    /// What a person earns for a service that brought `net`: by the rule that says most about it, else their level's
    /// percentage.
    pub fn commission(&self, service: &RecordView, person: &RecordView, net: f64) -> f64 {
        let score = |r: &RecordView| -> Option<u32> {
            let asks = [
                ("staff", person.id.as_str(), 8),
                ("service", service.id.as_str(), 4),
                ("category", service.s("category"), 2),
                ("level", person.s("level"), 1),
            ];
            let mut sum = 0;
            for (key, is, weight) in asks {
                match r.s(key) {
                    "" => {}
                    want if want == is => sum += weight,
                    _ => return None,
                }
            }
            Some(sum)
        };
        let best = self
            .rules
            .iter()
            .filter(|r| on(r))
            .filter_map(|r| score(r).map(|s| (s, r)))
            .max_by_key(|(s, _)| *s);
        rupees(match best {
            Some((_, r)) if r.s("kind") == "amount" => r.f("value"),
            Some((_, r)) => net * r.f("value") / 100.0,
            None => {
                let level = self.levels.get(person.s("level"));
                net * level.map_or(0.0, |l| l.f("commissionPercent")) / 100.0
            }
        })
    }
}

#[allow(clippy::cast_possible_truncation)]
pub fn whole(x: f64) -> i64 {
    x.round() as i64
}
