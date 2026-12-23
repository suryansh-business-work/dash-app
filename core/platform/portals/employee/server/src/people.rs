//! How people work and what they show of themselves, as HR keeps it (`hr.people-details.updated`), and how far
//! someone's exit is (`hr.exits.updated`). It decides a person's own days off; everyone here sees the part of the
//! directory. A person changes their photo, bio and links here; HR checks them and answers with how they stand.

use crate::notices::{self, Notice, SYSTEM};
use crate::rules::{self, Problems, WorkRules, is_web_link, same_email, text};
use crate::store::{self, Me};
use crate::team;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use futures::TryStreamExt;
use mongodb::IndexModel;
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{Binary, Document, doc};
use portal_engine::calendar::weekday_numbers;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::files::sniff;
use portal_engine::records::{RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};

const PEOPLE: &str = "_people";
const EXITS: &str = "_exits";
const DETAILS: &str = "hr.people-details.updated";
pub const EXIT_MOVED: &str = "hr.exits.updated";
pub const EVENTS: [&str; 2] = [DETAILS, EXIT_MOVED];
const PHOTO_TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];
const PHOTO_MAX: usize = 100 * 1024;
const BIO_MAX: usize = 600;
const LINKS_MAX: usize = 8;
/// What everyone here sees of someone besides their job; the photo goes apart.
const SHOWN: [&str; 7] = [
    "team", "bio", "links", "workFrom", "country", "region", "city",
];

/// What HR said last about someone.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    #[serde(rename = "_id")]
    key: String,
    org_id: String,
    email: String,
    /// When HR said it: an older event that comes later is left out.
    at: String,
    values: Map<String, Value>,
}

impl Person {
    fn list(&self, key: &str) -> Vec<String> {
        let all = self.values.get(key).and_then(Value::as_array);
        let names = all.into_iter().flatten().filter_map(Value::as_str);
        names.map(str::to_owned).collect()
    }

    /// Leave types their country does not have.
    pub fn not_offered(&self) -> Vec<String> {
        self.list("leaveNotOffered")
    }

    fn says(&self, key: &str) -> String {
        text(&self.values, key).unwrap_or_default()
    }

    /// Which photo it is, for a browser that keeps the last one; null without a photo.
    fn photo(&self) -> Value {
        if self.says("photo").is_empty() {
            Value::Null
        } else {
            json!(self.at)
        }
    }

    fn shown(&self, keys: &[&str]) -> Map<String, Value> {
        let mut out: Map<String, Value> = keys
            .iter()
            .filter_map(|k| Some(((*k).to_owned(), self.values.get(*k)?.clone())))
            .collect();
        out.insert("photo".into(), self.photo());
        out
    }

    /// Is this holiday kept where they work? One for the whole company is, except in the countries it leaves out; one
    /// for some countries is kept there, or only in the regions and cities it names.
    fn keeps(&self, holiday: &Map<String, Value>) -> bool {
        let names = |key: &str, mine: &str| {
            let all = holiday.get(key).and_then(Value::as_array);
            let all = all.map(Vec::as_slice).unwrap_or_default();
            let hit = all.iter().filter_map(Value::as_str);
            let hit = hit
                .into_iter()
                .any(|x| !mine.is_empty() && same_email(x, mine));
            (all.is_empty(), hit)
        };
        let country = self.says("country");
        if names("exceptCountries", &country).1 {
            return false;
        }
        let (everywhere, here) = names("countries", &country);
        let (any_region, region) = names("regions", &self.says("region"));
        let (any_city, city) = names("cities", &self.says("city"));
        (everywhere || here) && ((any_region && any_city) || region || city)
    }
}

/// What a person sees about how they work.
const OWN: [&str; 15] = [
    "position",
    "team",
    "grade",
    "shift",
    "shiftStarts",
    "shiftEnds",
    "workTime",
    "workFrom",
    "workNote",
    "hoursPerDay",
    "workDays",
    "country",
    "region",
    "city",
    "bio",
];

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    for name in [PEOPLE, EXITS] {
        let by_person = IndexModel::builder()
            .keys(doc! { "orgId": 1, "email": 1 })
            .build();
        let all = records.db.collection::<Document>(name);
        all.create_index(by_person).await?;
    }
    Ok(())
}

pub async fn of(records: &Records, org: &str, email: &str) -> ApiResult<Person> {
    let key = format!("{org}|{}", email.trim().to_lowercase());
    let all = records.db.collection::<Person>(PEOPLE);
    Ok(all.find_one(doc! { "_id": key }).await?.unwrap_or_default())
}

/// The work week and holidays that count for this person.
pub async fn days_of(
    me: &Me<'_>,
    from: &str,
    to: &str,
) -> ApiResult<(WorkRules, Vec<(String, String, bool)>)> {
    let person = of(me.records, me.org, me.email).await?;
    let mut rules = store::work_rules(me.records, me.org).await?;
    let works = weekday_numbers(&person.list("workDays"));
    if !works.is_empty() {
        rules.weekly_offs = (0..7).filter(|d| !works.contains(d)).collect();
    }
    let mut holidays = store::holiday_values(me.records, me.org).await?;
    holidays.retain(|h| person.keeps(h));
    Ok((rules, rules::holidays_between(&holidays, from, to)))
}

pub async fn on_event(records: &Records, ev: &Envelope, hops: u32) -> ApiResult<()> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let email = text(v, "employee").unwrap_or_default().to_lowercase();
    if email.is_empty() {
        return Ok(());
    }
    let exit = ev.kind == EXIT_MOVED;
    let id = ev.data["id"].as_str().unwrap_or_default();
    let key = format!("{}|{}", ev.org_id, if exit { id } else { &email });
    let all = records
        .db
        .collection::<Person>(if exit { EXITS } else { PEOPLE });
    let before = all.find_one(doc! { "_id": &key }).await?;
    if before.is_some_and(|b| b.at > ev.occurred_at) {
        return Ok(());
    }
    let person = Person {
        key,
        org_id: ev.org_id.clone(),
        email: email.clone(),
        at: ev.occurred_at.clone(),
        values: v.clone(),
    };
    all.replace_one(doc! { "_id": &person.key }, &person)
        .upsert(true)
        .await?;
    if exit && person.says("stage") == "approved" {
        let last = rules::day_name(&person.says("lastDay"));
        let n = Notice {
            kind: "record",
            subject: "Your exit is approved".into(),
            text: format!(
                "Your last working day is {last}. What is left to do is on Joining and leaving."
            ),
            link: notices::link("employee", &ev.org_id, "checklists"),
        };
        let key = format!("exit-approved:{id}");
        notices::tell(records, &ev.org_id, &key, &[email], &n, hops).await?;
    }
    Ok(())
}

/// How far the person's exit is; null when they do not leave.
pub async fn exit_of(me: &Me<'_>) -> ApiResult<Value> {
    let all = me.records.db.collection::<Person>(EXITS);
    let find = doc! { "orgId": me.org, "email": me.email.to_lowercase() };
    let last = all.find_one(find).sort(doc! { "at": -1 }).await?;
    let open = last.filter(|e| e.says("stage") != "withdrawn");
    Ok(open.map_or(Value::Null, |e| {
        json!({ "stage": e.says("stage"), "resignedOn": text(&e.values, "resignedOn"), "lastDay": text(&e.values, "lastDay") })
    }))
}

/// How the signed-in person works and what they show of themselves.
pub async fn own(me: &Me<'_>) -> ApiResult<Value> {
    let p = of(me.records, me.org, me.email).await?;
    let mut out = p.shown(&OWN);
    out.insert(
        "links".into(),
        p.values.get("links").cloned().unwrap_or(json!([])),
    );
    Ok(Value::Object(out))
}

/// Everyone who works here, with their job, manager and what they show of themselves; no contact details but the work
/// email.
pub async fn directory(me: &Me<'_>) -> ApiResult<Value> {
    let profiles = store::every(me.records, me.org, "profiles").await?;
    let people = me.records.db.collection::<Person>(PEOPLE);
    let known = people.find(doc! { "orgId": me.org }).await?;
    let known: Vec<Person> = known.try_collect().await?;
    let known: HashMap<&str, &Person> = known.iter().map(|p| (p.email.as_str(), p)).collect();
    let nobody = Person::default();
    let mut here: Vec<&RecordView> = profiles.iter().filter(|p| !store::exited(p)).collect();
    here.sort_by_key(|p| text(&p.values, "name").unwrap_or_default().to_lowercase());
    let row = |p: &&RecordView| {
        let v = &p.values;
        let email = text(v, "email").unwrap_or_default().to_lowercase();
        let more = known.get(email.as_str()).copied().unwrap_or(&nobody);
        let mut out = more.shown(&SHOWN);
        for key in ["name", "jobTitle", "department", "location"] {
            out.insert(key.into(), json!(text(v, key)));
        }
        let manager = notices::manager_of(&profiles, p);
        out.insert(
            "manager".into(),
            json!(manager.and_then(|m| text(&m.values, "name"))),
        );
        out.insert("email".into(), json!(email));
        Value::Object(out)
    };
    let items: Vec<Value> = here.iter().map(row).collect();
    let names = |key: &str| -> BTreeSet<String> {
        let all = items.iter().filter_map(|i| i[key].as_str());
        all.filter(|n| !n.is_empty()).map(str::to_owned).collect()
    };
    Ok(json!({ "departments": names("department"), "teams": names("team"), "items": items }))
}

fn photo_bytes(photo: &str) -> Option<(&'static str, Vec<u8>)> {
    let (_, data) = photo.split_once(";base64,")?;
    let bytes = Binary::from_base64(data, BinarySubtype::Generic)
        .ok()?
        .bytes;
    let kind = sniff(&bytes, "").filter(|m| PHOTO_TYPES.contains(m))?;
    Some((kind, bytes))
}

/// The photo of someone who works here.
pub async fn photo(me: &Me<'_>, email: &str) -> ApiResult<Response> {
    let person = of(me.records, me.org, email).await?;
    let (kind, bytes) = photo_bytes(&person.says("photo"))
        .ok_or_else(|| ApiError::not_found("There is no photo."))?;
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "private, max-age=3600"),
    ];
    Ok((headers, bytes).into_response())
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Shown {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Default, Clone, Deserialize)]
/// What is left out stays as it is.
#[serde(default)]
pub struct AboutInput {
    pub bio: Option<String>,
    pub links: Option<Vec<Shown>>,
    /// A picture as a data URL; "" takes it away.
    pub photo: Option<String>,
}

fn check_about(i: &AboutInput) -> ApiResult<Map<String, Value>> {
    let mut p = Problems::default();
    let bio = p.longest("bio", i.bio.as_ref(), BIO_MAX);
    let given = i.links.as_deref().unwrap_or_default();
    if given.len() > LINKS_MAX {
        p.fail("links", format!("Keep at most {LINKS_MAX} links"));
    }
    let mut links = Vec::new();
    for (n, l) in given.iter().enumerate() {
        let at = format!("links.{n}.label");
        let label = p.longest(&at, Some(&l.label), 40);
        if label.is_none() {
            p.fail(&at, "Enter a name");
        }
        let url = l.url.trim();
        if !(url.starts_with("https://") && is_web_link(url)) {
            p.fail(
                &format!("links.{n}.url"),
                "Enter a link starting with https://",
            );
        }
        links.push(json!({ "label": label, "url": url }));
    }
    if let Some(photo) = i.photo.as_deref().filter(|p| !p.is_empty()) {
        match photo_bytes(photo) {
            Some((_, bytes)) if bytes.len() <= PHOTO_MAX => {}
            Some(_) => p.fail("photo", "This photo is too large. Use a smaller one"),
            None => p.fail("photo", "Use a PNG, JPEG or WebP picture"),
        }
    }
    p.done()?;
    let mut out = store::set([
        ("bio", json!(bio.unwrap_or_default())),
        ("links", json!(links)),
        ("photo", json!(i.photo)),
    ]);
    out.retain(|key, _| match key.as_str() {
        "bio" => i.bio.is_some(),
        "links" => i.links.is_some(),
        _ => i.photo.is_some(),
    });
    Ok(out)
}

/// Changes what the signed-in person shows of themselves, here and at HR.
pub async fn save_about(me: &Me<'_>, i: &AboutInput) -> ApiResult<Value> {
    let profile = me
        .working("Your employment has ended, so your record is read-only")
        .await?;
    let set = check_about(i)?;
    let mut person = of(me.records, me.org, me.email).await?;
    person.key = format!("{}|{}", me.org, me.email.to_lowercase());
    person.org_id = me.org.to_owned();
    person.email = me.email.to_lowercase();
    person.values.extend(set.clone());
    let mut said = set;
    said.insert("employee".into(), json!(person.email));
    let changed: Vec<&String> = said.keys().filter(|k| *k != "employee").collect();
    let data = json!({
        "id": profile.id, "title": text(&profile.values, "name"), "source": null, "changed": changed, "values": said,
    });
    person.at = store::announce(me, "employee.about-me.updated", data).await?;
    let people = me.records.db.collection::<Person>(PEOPLE);
    people
        .replace_one(doc! { "_id": &person.key }, &person)
        .upsert(true)
        .await?;
    own(me).await
}

/// HR sent a notice: everyone it names who works here is told.
pub async fn hr_notice(records: &Records, ev: &Envelope, hops: u32) -> ApiResult<()> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let profiles = store::every(records, &ev.org_id, "profiles").await?;
    let here = profiles.iter().filter(|p| !store::exited(p));
    let here = team::emails(&here.cloned().collect::<Vec<_>>());
    let asked = v.get("to").and_then(Value::as_array);
    let to: Vec<String> = asked
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|e| here.iter().any(|h| same_email(h, e)))
        .map(str::to_owned)
        .collect();
    let own_page = notices::link("employee", &ev.org_id, "notices");
    let title = text(v, "title").unwrap_or_default();
    let n = Notice {
        kind: "hr",
        subject: if text(v, "kind").as_deref() == Some("urgent") {
            format!("Urgent: {title}")
        } else {
            title.clone()
        },
        text: text(v, "text").unwrap_or(title),
        link: text(v, "link").unwrap_or(own_page),
    };
    notices::tell(
        records,
        &ev.org_id,
        &format!("event:{}", ev.id),
        &to,
        &n,
        hops,
    )
    .await
}

/// A workflow told a colleague in the app: they get it as a notice, once per event.
pub async fn workflow_notice(records: &Records, ev: &Envelope, hops: u32) -> ApiResult<()> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let profiles = store::every(records, &ev.org_id, "profiles").await?;
    let here = profiles.iter().filter(|p| !store::exited(p));
    let here = team::emails(&here.cloned().collect::<Vec<_>>());
    let to: Vec<String> = text(v, "recipient")
        .into_iter()
        .filter(|e| here.iter().any(|h| same_email(h, e)))
        .collect();
    let title = text(v, "title").unwrap_or_default();
    let n = Notice {
        kind: "workflow",
        subject: title.clone(),
        text: text(v, "text").unwrap_or(title),
        link: text(v, "link").unwrap_or_else(|| notices::link("employee", &ev.org_id, "notices")),
    };
    notices::tell(
        records,
        &ev.org_id,
        &format!("event:{}", ev.id),
        &to,
        &n,
        hops,
    )
    .await
}

/// Every step of a checklist is done: whoever runs HR hears it once.
pub async fn checklist_done(records: &Records, ev: &Envelope, hops: u32) -> ApiResult<()> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    if text(v, "status").as_deref() != Some("done") {
        return Ok(());
    }
    let who = notices::name_of(v, "employeeName", "employee");
    let title = text(v, "title").unwrap_or_default();
    let n = Notice {
        kind: "checklist",
        subject: format!("Checklist finished for {who}: {title}"),
        text: format!("Every step of \"{title}\" for {who} is done."),
        link: notices::link("hr", &ev.org_id, "checklists"),
    };
    let id = ev.data["id"].as_str().unwrap_or_default();
    let to = notices::admins(records, &ev.org_id, SYSTEM).await?;
    notices::tell(
        records,
        &ev.org_id,
        &format!("checklist-done:{id}"),
        &to,
        &n,
        hops,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(country: &str, region: &str, city: &str) -> Person {
        let values = json!({ "country": country, "region": region, "city": city });
        Person {
            values: values.as_object().unwrap().clone(),
            ..Person::default()
        }
    }

    #[test]
    fn a_holiday_is_kept_where_it_says() {
        let holiday = |v: Value| v.as_object().unwrap().clone();
        let all = holiday(json!({}));
        let not_in = holiday(json!({ "exceptCountries": ["gb"] }));
        let country = holiday(json!({ "countries": ["in"] }));
        let local = holiday(json!({ "countries": ["in"], "regions": ["Goa"], "cities": ["Pune"] }));
        let goa = at("in", "goa ", "Panaji");
        for h in [&all, &not_in, &country, &local] {
            assert!(goa.keeps(h), "{h:?}");
        }
        assert!(at("in", "", "pune").keeps(&local));
        assert!(!at("in", "Kerala", "Kochi").keeps(&local));
        assert!(!at("gb", "", "").keeps(&not_in));
        assert!(!at("", "", "").keeps(&country));
        assert!(at("", "", "").keeps(&all));
    }
}
