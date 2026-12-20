//! What an organization asks of its partners, and what the Client portal hears of it: the form with the kinds of
//! partner, and who may sign in for which partner. Both go without an organization on the event itself, so they are in
//! no audit log and start nothing: the change they follow did.

use super::{PAGES, SETTINGS, coll, say};
use crate::categories::slugify;
use crate::partners::{self, Contact};
use crate::people::{Caller, strings};
use crate::routes::{invalid, one, str_of};
use mongodb::bson::{DateTime, Document, doc, from_bson, to_bson};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::mcp::schemars;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

const FORM: &str = "admin.partner-forms.snapshot";
const ACCOUNT: &str = "admin.partner-accounts.snapshot";
const TYPES: [&str; 6] = ["text", "longtext", "number", "date", "url", "select"];

/// A question of the application form.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Question {
    /// Keep it as read; leave it out for a new question.
    pub key: String,
    pub label: String,
    /// text, longtext, number, date, url or select.
    #[serde(rename = "type")]
    pub kind: String,
    pub required: bool,
    /// The answers to choose from, for select.
    pub options: Vec<String>,
    pub help: String,
}

/// A document every partner gives, or a check before somebody is approved.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Item {
    /// Keep it as read; leave it out for a new one.
    pub key: String,
    pub label: String,
    pub required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// People outside can apply.
    pub open: bool,
    /// Approved partners may sign in and see their side.
    pub area: bool,
    /// What the organization calls one partner (Supplier, Host), and many.
    pub word: String,
    pub words: String,
    /// The heading of the public page, and the text under it.
    pub title: String,
    pub intro: String,
    /// What an applicant agrees to. Needed before applications open.
    pub consent: String,
    pub questions: Vec<Question>,
    /// What to attach; empty asks for no files.
    pub files_hint: String,
    /// Documents every partner gives once approved.
    pub papers: Vec<Item>,
    /// What the team checks before it approves an application.
    pub checklist: Vec<Item>,
    /// Days somebody waits after a no before applying again.
    pub reapply_days: i64,
    /// Days after which a request without an answer counts as late.
    pub answer_days: i64,
    /// Words in the name of the bookings that are meetings with partners; empty counts every booking.
    pub meetings: String,
    /// As read: saving fails when somebody else saved meanwhile.
    pub version: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            open: false,
            area: false,
            word: "Partner".into(),
            words: "Partners".into(),
            title: "Become a partner".into(),
            intro: String::new(),
            consent: String::new(),
            questions: Vec::new(),
            files_hint: String::new(),
            papers: Vec::new(),
            checklist: Vec::new(),
            reapply_days: 30,
            answer_days: 3,
            meetings: String::new(),
            version: 0,
        }
    }
}

pub async fn of(records: &Records, org: &str) -> ApiResult<Settings> {
    let row = coll(records, SETTINGS)
        .find_one(doc! { "_id": org })
        .await?;
    let kept = row.and_then(|r| r.get("settings").cloned());
    kept.map_or_else(
        || Ok(Settings::default()),
        |b| from_bson(b).map_err(|e| ApiError::internal(&e)),
    )
}

/// The settings with the kinds of partner the organization offers and the address of its page.
async fn shown(records: &Records, org: &str, s: &Settings) -> Value {
    let mut out = json!(s);
    out["kinds"] = kinds(records, org);
    out["page"] = json!(format!(
        "{}/apply/{org}",
        portal_engine::config::portal_url(PAGES)
    ));
    out
}

pub async fn read(records: &Records, org: &str, who: &Caller) -> ApiResult<Value> {
    who.must_manage()?;
    Ok(shown(records, org, &of(records, org).await?).await)
}

fn kinds(records: &Records, org: &str) -> Value {
    let offered = records.offered(org, partners::MODULE, "type");
    let one = |(value, label): (String, String)| json!({ "value": value, "label": label });
    offered.into_iter().map(one).collect()
}

/// Trims every text and gives new lines a key of their own, which stays when the label changes.
fn tidy(mut s: Settings) -> Settings {
    for text in [
        &mut s.word,
        &mut s.words,
        &mut s.title,
        &mut s.intro,
        &mut s.consent,
        &mut s.files_hint,
        &mut s.meetings,
    ] {
        *text = text.trim().to_owned();
    }
    for q in &mut s.questions {
        q.label = q.label.trim().to_owned();
        q.help = q.help.trim().to_owned();
        q.options = q
            .options
            .iter()
            .map(|o| o.trim().to_owned())
            .filter(|o| !o.is_empty())
            .collect();
        if q.kind != "select" {
            q.options.clear();
        }
    }
    for i in s.papers.iter_mut().chain(&mut s.checklist) {
        i.label = i.label.trim().to_owned();
    }
    keyed(
        s.questions
            .iter_mut()
            .map(|q| (&mut q.key, q.label.as_str())),
    );
    keyed(s.papers.iter_mut().map(|p| (&mut p.key, p.label.as_str())));
    keyed(
        s.checklist
            .iter_mut()
            .map(|c| (&mut c.key, c.label.as_str())),
    );
    s
}

/// Gives every line a short key of its own: those that have one keep it.
pub fn keyed<'a>(all: impl Iterator<Item = (&'a mut String, &'a str)>) {
    let mut taken = HashSet::new();
    let all: Vec<_> = all.collect();
    // Those kept come first, so that a new one never takes the key of an old one.
    let (kept, new): (Vec<_>, Vec<_>) = all.into_iter().partition(|(k, _)| !k.is_empty());
    for (key, label) in kept.into_iter().chain(new) {
        let wanted = slugify(if key.is_empty() { label } else { key });
        let wanted: String = wanted.chars().take(40).collect();
        let base = if wanted.is_empty() {
            "item".to_owned()
        } else {
            wanted
        };
        let mut free = base.clone();
        let mut n = 2;
        while !taken.insert(free.clone()) {
            free = format!("{base}-{n}");
            n += 1;
        }
        *key = free;
    }
}

fn check(s: &Settings) -> FieldErrors {
    let mut wrong = FieldErrors::new();
    let mut say = |key: String, message: String| {
        wrong.entry(key).or_insert(message);
    };
    let long = |text: &str, max: usize| text.chars().count() > max;
    for (key, text, max) in [
        ("word", &s.word, 40),
        ("words", &s.words, 40),
        ("title", &s.title, 120),
    ] {
        if text.is_empty() || long(text, max) {
            say(key.into(), format!("Use from 1 to {max} characters."));
        }
    }
    for (key, text, max) in [
        ("intro", &s.intro, 2000),
        ("consent", &s.consent, 1000),
        ("filesHint", &s.files_hint, 300),
        ("meetings", &s.meetings, 100),
    ] {
        if long(text, max) {
            say(key.into(), format!("Use at most {max} characters."));
        }
    }
    if s.open && s.consent.is_empty() {
        say(
            "consent".into(),
            "Say what applicants agree to before you open applications.".into(),
        );
    }
    for (i, q) in s.questions.iter().enumerate() {
        if !TYPES.contains(&q.kind.as_str()) {
            say(
                format!("questions.{i}.type"),
                "Choose how it is answered.".into(),
            );
        }
        if long(&q.help, 300) {
            say(
                format!("questions.{i}.help"),
                "Use at most 300 characters.".into(),
            );
        }
        let fits = (2..=30).contains(&q.options.len()) && q.options.iter().all(|o| !long(o, 100));
        if q.kind == "select" && !fits {
            let m = "Give from 2 to 30 answers of at most 100 characters.";
            say(format!("questions.{i}.options"), m.into());
        }
    }
    let labels: [(&str, Vec<&str>); 3] = [
        (
            "questions",
            s.questions.iter().map(|q| q.label.as_str()).collect(),
        ),
        (
            "papers",
            s.papers.iter().map(|p| p.label.as_str()).collect(),
        ),
        (
            "checklist",
            s.checklist.iter().map(|c| c.label.as_str()).collect(),
        ),
    ];
    for (key, all) in labels {
        if all.len() > 20 {
            say(key.into(), "Use at most 20.".into());
        }
        for (i, label) in all.iter().enumerate() {
            if label.is_empty() || long(label, 200) {
                say(
                    format!("{key}.{i}.label"),
                    "Use from 1 to 200 characters.".into(),
                );
            }
        }
    }
    if !(0..=365).contains(&s.reapply_days) {
        say(
            "reapplyDays".into(),
            "Enter a whole number from 0 to 365.".into(),
        );
    }
    if !(1..=60).contains(&s.answer_days) {
        say(
            "answerDays".into(),
            "Enter a whole number from 1 to 60.".into(),
        );
    }
    wrong
}

pub async fn save(records: &Records, org: &str, who: &Caller, input: Settings) -> ApiResult<Value> {
    who.must_manage()?;
    let mut next = tidy(input);
    let wrong = check(&next);
    if !wrong.is_empty() {
        return Err(invalid(wrong));
    }
    let read = next.version;
    let current = of(records, org).await?;
    let late = |now: &Settings| ApiError::conflict(json!({ "version": now.version }));
    if current.version != read {
        return Err(late(&current));
    }
    next.version += 1;
    let kept = to_bson(&next).map_err(|e| ApiError::internal(&e))?;
    let set = doc! { "settings": kept, "by": &who.email, "at": DateTime::now() };
    if !keep(records, SETTINGS, org, read, set).await? {
        return Err(late(&of(records, org).await?));
    }
    tell(records, org).await?;
    Ok(shown(records, org, &next).await)
}

/// Keeps the settings of an organization, unless somebody saved after version `read`. Says whether it did.
pub async fn keep(
    records: &Records,
    name: &str,
    org: &str,
    read: i64,
    set: Document,
) -> ApiResult<bool> {
    let rows = coll(records, name);
    if read == 0 {
        let first = rows.update_one(doc! { "_id": org }, doc! { "$setOnInsert": set });
        return Ok(first.upsert(true).await?.upserted_id.is_some());
    }
    let mine = doc! { "_id": org, "settings.version": read };
    let done = rows.update_one(mine, doc! { "$set": set }).await?;
    Ok(done.matched_count == 1)
}

/// Tells the Client portal the form of one organization, once it has one.
pub async fn tell(records: &Records, org: &str) -> ApiResult<()> {
    let s = of(records, org).await?;
    if s.version == 0 {
        return Ok(());
    }
    let mut values = json!(s);
    values["kinds"] = kinds(records, org);
    // How the team works is nobody else's business.
    for own in ["checklist", "answerDays", "version"] {
        values.as_object_mut().map(|o| o.remove(own));
    }
    let data = json!({ "org": org, "values": values });
    say(records, vec![Envelope::new(FORM, "admin", "", "", 0, data)]).await
}

/// Everyone who works for a partner, by their address.
pub fn emails(partner: &Map<String, Value>) -> Vec<String> {
    let people: Vec<Contact> = serde_json::from_str(str_of(partner, "people")).unwrap_or_default();
    let mut all = vec![str_of(partner, "email").trim().to_lowercase()];
    all.extend(people.into_iter().map(|p| p.email));
    all.retain(|e| !e.is_empty());
    all.sort();
    all.dedup();
    all
}

fn account(org: &str, id: &str, partner: Option<&RecordView>) -> Envelope {
    let active =
        |p: &&RecordView| p.deleted_at.is_none() && str_of(&p.values, "status") == "active";
    let values = match partner.filter(active) {
        Some(p) => {
            json!({ "partner": id, "name": str_of(&p.values, "name"), "kinds": strings(p.values.get("type")),
            "active": true, "emails": emails(&p.values) })
        }
        None => json!({ "partner": id, "name": "", "kinds": [], "active": false, "emails": [] }),
    };
    let data = json!({ "org": org, "values": values });
    Envelope::new(ACCOUNT, "admin", "", "", 0, data)
}

/// Tells who may sign in for a partner, as it is now.
pub async fn tell_account(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    let partner = records.get(org, partners::MODULE, id).await?;
    say(records, vec![account(org, id, partner.as_ref())]).await
}

/// Tells everything, when the Client portal starts.
pub async fn tell_all(records: &Records) -> ApiResult<()> {
    for org in coll(records, SETTINGS)
        .distinct("_id", Document::new())
        .await?
    {
        let org = org.as_str().unwrap_or_default();
        tell(records, org).await?;
        let all = records.all(org, partners::MODULE, &Map::new()).await?;
        let lines = all.iter().map(|p| account(org, &p.id, Some(p))).collect();
        say(records, lines).await?;
    }
    Ok(())
}

/// The check with this key, for the review.
pub fn item<'a>(all: &'a [Item], key: &str) -> ApiResult<&'a Item> {
    let found = all.iter().find(|i| i.key == key);
    found.ok_or_else(|| one("key", "This check is not on the list."))
}
