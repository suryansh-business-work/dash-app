//! Where people work, as HR says it (`hr.people-details.updated`), and which holidays are kept there. A holiday for the
//! whole company is a free day everywhere, except in the countries it leaves out; one for some countries, regions or
//! cities is free only for the people who work there.

use crate::invoices::{moment, said};
use crate::store::{self, WORKPLACES, coll, key, text, texts};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use std::collections::HashMap;

pub const BINDING: &str = "hr.people-details.updated";
const MOST: i64 = 20_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Workplace {
    pub country: String,
    pub region: String,
    pub city: String,
}

/// A holiday and where it is kept; empty lists mean everywhere.
#[derive(Debug, Clone, Default)]
pub struct Holiday {
    pub name: String,
    countries: Vec<String>,
    regions: Vec<String>,
    cities: Vec<String>,
    except: Vec<String>,
}

fn names(list: &[String], mine: &str) -> bool {
    !mine.is_empty() && list.iter().any(|x| x.trim().eq_ignore_ascii_case(mine))
}

impl Holiday {
    pub fn of(values: &Document) -> Self {
        Self {
            name: text(values, "name"),
            countries: texts(values, "countries"),
            regions: texts(values, "regions"),
            cities: texts(values, "cities"),
            except: texts(values, "exceptCountries"),
        }
    }

    pub fn keeps(&self, at: &Workplace) -> bool {
        if names(&self.except, &at.country) {
            return false;
        }
        let country = self.countries.is_empty() || names(&self.countries, &at.country);
        let whole = self.regions.is_empty() && self.cities.is_empty();
        country && (whole || names(&self.regions, &at.region) || names(&self.cities, &at.city))
    }
}

/// Keeps where somebody works, unless something newer is there.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = &ev.data["values"];
    let email = said(&v["employee"]).trim().to_lowercase();
    if ev.source != "hr" || email.is_empty() {
        return Ok(());
    }
    let (id, at) = (key(&ev.org_id, &email, ""), moment(&ev.occurred_at));
    let rows = coll(&records.db, WORKPLACES);
    let newer = doc! { "_id": &id, "at": { "$gt": at } };
    if rows.find_one(newer).await?.is_none() {
        let [country, region, city] = ["country", "region", "city"].map(|k| said(&v[k]));
        let row = doc! { "org": &ev.org_id, "email": &email, "at": at, "country": country, "region": region, "city": city };
        rows.replace_one(doc! { "_id": &id }, row)
            .upsert(true)
            .await?;
    }
    Ok(())
}

pub async fn all(records: &Records, org: &str) -> ApiResult<HashMap<String, Workplace>> {
    let of_org = doc! { "org": org };
    let rows = store::all(&records.db, WORKPLACES, of_org, doc! { "_id": 1 }, MOST).await?;
    let place = |d: &Document| Workplace {
        country: text(d, "country"),
        region: text(d, "region"),
        city: text(d, "city"),
    };
    Ok(rows.iter().map(|d| (text(d, "email"), place(d))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(of: &[&str]) -> Vec<String> {
        of.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn a_holiday_is_kept_only_where_it_applies() {
        let dubai = Workplace {
            country: "ae".into(),
            region: String::new(),
            city: "Dubai".into(),
        };
        let nowhere = Workplace::default();
        let everywhere = Holiday::default();
        assert!(everywhere.keeps(&dubai) && everywhere.keeps(&nowhere));
        let india = Holiday {
            countries: list(&["in"]),
            ..Holiday::default()
        };
        assert!(!india.keeps(&dubai) && !india.keeps(&nowhere));
        let city = Holiday {
            countries: list(&["AE"]),
            cities: list(&["dubai "]),
            ..Holiday::default()
        };
        assert!(city.keeps(&dubai) && !city.keeps(&nowhere));
        let region = Holiday {
            regions: list(&["Goa"]),
            ..Holiday::default()
        };
        assert!(!region.keeps(&dubai));
        let but = Holiday {
            except: list(&["ae"]),
            ..Holiday::default()
        };
        assert!(!but.keeps(&dubai) && but.keeps(&nowhere));
    }
}
