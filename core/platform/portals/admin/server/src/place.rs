//! Staff limited to places. An owner may limit an admin to some of the organization's places (`locations`): they then
//! see and change only the people whose profile names one of those places, or a city one of them is in, and read the
//! waiting list, the identity documents and the figures of those places only. Owners and the DashApp team are never
//! limited. The limit is kept on the person's profile (`placeScope`) and told to the other portals
//! (`admin.member-places.snapshot`), which may use it for what they show.

use crate::access::Rank;
use crate::locations;
use crate::mails::new_id;
use crate::onboarding::say;
use crate::people::{self, Caller, Line, moved, note, strings};
use crate::routes::{one, save, str_of};
use crate::waitlist;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub const FIELD: &str = "placeScope";
const SNAPSHOT: &str = "admin.member-places.snapshot";
const MOST: usize = 50;

/// What a limited admin may reach: these places, and the people and waiting lists of their cities.
#[derive(Debug, Clone, Default)]
pub struct Place {
    ids: HashSet<String>,
    /// The cities of those places, as the waiting list writes them.
    cities: HashSet<String>,
}

impl Place {
    /// The limit of one person; none when they have none.
    pub async fn of(records: &Records, org: &str, email: &str) -> ApiResult<Option<Self>> {
        let profile = people::profile_of(records, org, email).await?;
        let ids = strings(profile.as_ref().and_then(|p| p.values.get(FIELD)));
        if ids.is_empty() {
            return Ok(None);
        }
        let mut cities = HashSet::new();
        for id in &ids {
            if let Some(l) = records
                .get(org, locations::MODULE, id)
                .await?
                .filter(|l| l.deleted_at.is_none())
            {
                cities.insert(waitlist::key(&city_of(&l)));
            }
        }
        Ok(Some(Self {
            ids: ids.into_iter().collect(),
            cities,
        }))
    }

    /// Is this person's profile in one of the places, by its place or by its city?
    pub fn holds(&self, profile: Option<&RecordView>) -> bool {
        let Some(p) = profile else { return false };
        let city = waitlist::key(str_of(&p.values, "city"));
        self.ids.contains(str_of(&p.values, "location"))
            || (!city.is_empty() && self.cities.contains(&city))
    }

    /// Is this place, or this city of the waiting list, one of theirs?
    pub fn holds_target(&self, place: &str, city: &str) -> bool {
        if place.trim().is_empty() {
            self.cities.contains(&waitlist::key(city))
        } else {
            self.ids.contains(place.trim())
        }
    }

    /// The addresses of the people in these places, and the limited admin themselves.
    pub async fn emails(&self, records: &Records, org: &str, own: &str) -> ApiResult<Vec<String>> {
        let all = records.all(org, people::PROFILES, &Map::new()).await?;
        let mut out: Vec<String> = all
            .iter()
            .filter(|p| self.holds(Some(p)))
            .map(|p| str_of(&p.values, "email").to_lowercase())
            .collect();
        out.push(own.to_owned());
        Ok(out)
    }

    pub fn has_city(&self, city: &str) -> bool {
        self.cities.contains(&waitlist::key(city))
    }
}

/// The city of a place, or its name.
fn city_of(l: &RecordView) -> String {
    Some(str_of(&l.values, "city"))
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| str_of(&l.values, "name"))
        .to_owned()
}

impl Caller {
    /// A limited admin looks at somebody: refused as if the person were not here unless they are in one of their places.
    pub async fn must_see(&self, records: &Records, org: &str, email: &str) -> ApiResult<()> {
        let Some(place) = &self.place else {
            return Ok(());
        };
        let email = email.trim().to_lowercase();
        let profile = people::profile_of(records, org, &email).await?;
        if email == self.email || place.holds(profile.as_ref()) {
            return Ok(());
        }
        Err(ApiError::not_found(
            "This person is not in the organization.",
        ))
    }

    /// A limited admin changes somebody.
    pub async fn must_change(&self, records: &Records, org: &str, email: &str) -> ApiResult<()> {
        self.must_see(records, org, email)
            .await
            .map_err(|_| ApiError::forbidden("You can only change people of your own places."))
    }

    /// The figures and lists of the whole organization are not for a limited admin.
    pub fn must_see_all(&self) -> ApiResult<()> {
        match self.place {
            None => Ok(()),
            Some(_) => Err(ApiError::forbidden(
                "These figures cover the whole organization. Ask an owner.",
            )),
        }
    }

    /// Is this person in the places of the caller, or is the caller not limited?
    pub fn sees(&self, profile: Option<&RecordView>, email: &str) -> bool {
        self.place
            .as_ref()
            .is_none_or(|p| email == self.email || p.holds(profile))
    }
}

/// Limits an admin to these places (their ids), or lifts the limit with none. Only an owner does it, and only for an admin.
pub async fn save_scope(
    records: &Records,
    org: &str,
    who: &Caller,
    email: &str,
    places: &[String],
    reason: &str,
) -> ApiResult<RecordView> {
    if !matches!(who.rank, Rank::Owner | Rank::Platform) {
        return Err(ApiError::forbidden(
            "Only an owner limits an admin to places.",
        ));
    }
    let email = email.trim().to_lowercase();
    let members = tenancy::members(&records.db, org).await?;
    match members.iter().find(|m| m.email == email) {
        None => return Err(ApiError::not_found("This person is not a member.")),
        Some(m) if m.role != "admin" && !places.is_empty() => {
            return Err(one("places", "Only an admin can be limited to places."));
        }
        Some(_) => {}
    }
    let reason = crate::access::reason(reason).map_err(crate::routes::invalid)?;
    let mut keys: Vec<String> = places
        .iter()
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect();
    keys.sort();
    keys.dedup();
    if keys.len() > MOST {
        return Err(one("places", &format!("Choose at most {MOST} places.")));
    }
    for key in &keys {
        if records
            .get(org, locations::MODULE, key)
            .await?
            .is_none_or(|l| l.deleted_at.is_some())
        {
            return Err(one("places", "Choose places of the list."));
        }
    }
    let current = people::profile_of(records, org, &email).await?;
    let before = strings(current.as_ref().and_then(|c| c.values.get(FIELD)));
    if before == keys {
        return current.ok_or_else(|| one("places", "Choose at least one place."));
    }
    let set = Map::from_iter([(FIELD.to_owned(), json!(keys))]);
    let saved = match &current {
        Some(c) => {
            save(
                records,
                org,
                people::PROFILES,
                c,
                set,
                c.version,
                &who.email,
            )
            .await?
        }
        None => {
            let mut values = set;
            values.insert("email".into(), json!(email));
            records
                .create(
                    org,
                    people::PROFILES,
                    &values,
                    None,
                    &portal_engine::records::Actor::person(&who.email),
                )
                .await?
        }
    };
    let text = |k: &[String]| {
        if k.is_empty() {
            Value::Null
        } else {
            json!(k.join(", "))
        }
    };
    let line = Line {
        email: &email,
        action: "places",
        step: "saved",
        changes: moved("places", text(&before), text(&keys))
            .into_iter()
            .collect(),
        reason: &reason,
        by: &who.email,
    };
    note(records, org, line, None).await?;
    tell(records, org, &email, &keys, &who.email).await?;
    Ok(saved)
}

/// Tells the other portals which places an admin is limited to (none: not limited).
async fn tell(
    records: &Records,
    org: &str,
    email: &str,
    places: &[String],
    by: &str,
) -> ApiResult<()> {
    let limit = Place::of(records, org, email).await?;
    let mut cities: Vec<String> = limit
        .map(|p| p.cities.into_iter().collect())
        .unwrap_or_default();
    cities.sort();
    let values = json!({ "email": email, "places": places, "cities": cities });
    let data =
        json!({ "id": new_id(), "title": email, "source": null, "changed": [], "values": values });
    say(
        records,
        vec![Envelope::new(SNAPSHOT, "admin", org, by, 0, data)],
    )
    .await
}
