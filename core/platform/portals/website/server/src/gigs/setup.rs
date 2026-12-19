//! How an organization runs its gigs: whether the public board is open, whether partners may post, who may look at a
//! contact, and the kinds of work with the roles of each. One document per organization. The Client portal hears it in
//! [`SNAPSHOT`], so that a partner fills in the same form.

use super::{has_contact, partner, people, posts, refuse, words};
use crate::rules::{Errors, slugify};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc, from_document, to_document};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars;
use portal_engine::records::Records;
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

const SETUP: &str = "_gig_setup";
pub const SNAPSHOT: &str = "website.gig-setup.snapshot";
const CATEGORIES_MAX: usize = 60;
const ROLES_MAX: usize = 30;
/// A role is also a tag of a gig, and those take no more.
const ROLE_LENGTH: usize = 40;
const CONSENT: &str = "I agree that my profile is kept to find work for me, and that my phone number and email are shown to the person who may hire me. I can take my profile down at any time.";

/// A kind of work and the roles in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase")]
pub struct Category {
    /// Stays when the name changes; leave it out for a new one.
    pub id: String,
    pub name: String,
    pub description: String,
    pub roles: Vec<String>,
    /// Off: no new gig or profile takes it.
    pub active: bool,
}

impl Default for Category {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            description: String::new(),
            roles: Vec::new(),
            active: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Setup {
    pub version: i64,
    /// The public board and the freelancer sign-up answer.
    pub open: bool,
    /// `off`, `review` (a person looks first) or `publish`.
    pub partner_posts: String,
    /// Who may look at a contact: `managers` or `members`.
    pub reveal_by: String,
    /// Who hears by email about interest and posts to review; blank for nobody.
    pub alert_email: String,
    /// A few words above the board.
    pub intro: String,
    /// What a freelancer agrees to; blank for the standard text.
    pub consent: String,
    pub categories: Vec<Category>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            version: 0,
            open: false,
            partner_posts: "review".into(),
            reveal_by: "managers".into(),
            alert_email: String::new(),
            intro: String::new(),
            consent: String::new(),
            categories: Vec::new(),
        }
    }
}

fn conflict() -> ApiError {
    let message = "Someone else changed the settings a moment ago. Load them again.";
    ApiError::new(StatusCode::CONFLICT, message)
}

impl Setup {
    pub fn category(&self, id: &str) -> Option<&Category> {
        self.categories.iter().find(|c| c.id == id)
    }

    pub fn name_of(&self, id: &str) -> String {
        self.category(id)
            .map_or_else(|| id.to_owned(), |c| c.name.clone())
    }

    pub fn may_reveal(&self, manages: bool) -> bool {
        manages || self.reveal_by == "members"
    }

    /// What people outside pick from.
    pub fn offered(&self) -> Vec<Value> {
        self.categories
            .iter()
            .filter(|c| c.active)
            .map(|c| json!({ "id": c.id, "name": c.name, "description": c.description, "roles": c.roles }))
            .collect()
    }

    pub fn consent_text(&self) -> &str {
        if self.consent.is_empty() {
            CONSENT
        } else {
            &self.consent
        }
    }

    pub fn json(&self) -> Value {
        let mut out = json!(self);
        out["standardConsent"] = json!(CONSENT);
        out
    }

    /// Trims, gives new categories their id and checks everything.
    fn settle(&mut self) -> Result<(), Errors> {
        let mut e = Errors::new();
        for text in [&mut self.alert_email, &mut self.intro, &mut self.consent] {
            *text = text.trim().to_owned();
        }
        self.alert_email = self.alert_email.to_lowercase();
        if !self.alert_email.is_empty() && !is_email(&self.alert_email) {
            e.insert("alertEmail".into(), "Enter a valid email".into());
        }
        for (key, text) in [("intro", &self.intro), ("consent", &self.consent)] {
            if text.chars().count() > 1000 {
                e.insert(key.into(), "Use 1000 characters or fewer".into());
            }
        }
        if has_contact(&self.intro) {
            e.insert("intro".into(), super::NO_CONTACT.into());
        }
        for (key, value, known) in [
            (
                "partnerPosts",
                &self.partner_posts,
                &["off", "review", "publish"][..],
            ),
            ("revealBy", &self.reveal_by, &["managers", "members"][..]),
        ] {
            if !known.contains(&value.as_str()) {
                e.insert(key.into(), "Choose one of the options".into());
            }
        }
        if self.categories.len() > CATEGORIES_MAX {
            let most = format!("Use at most {CATEGORIES_MAX} categories");
            e.insert("categories".into(), most);
        }
        let mut names = HashSet::new();
        let mut ids: HashSet<String> = self.categories.iter().map(|c| c.id.clone()).collect();
        for (n, c) in self.categories.iter_mut().enumerate() {
            c.name = c.name.trim().to_owned();
            c.description = c.description.trim().to_owned();
            c.roles = words(&c.roles);
            let mut say = |field: &str, message: &str| {
                e.insert(format!("categories.{n}.{field}"), message.to_owned());
            };
            if !(2..=80).contains(&c.name.chars().count()) {
                say("name", "Name it, in 2 to 80 characters");
            } else if !names.insert(c.name.to_lowercase()) {
                say("name", "This category is in the list already");
            }
            if c.description.chars().count() > 300 {
                say("description", "Use 300 characters or fewer");
            }
            if c.roles.len() > ROLES_MAX {
                say("roles", "Use at most 30 roles");
            } else if c.roles.iter().any(|r| r.chars().count() > ROLE_LENGTH) {
                say("roles", "Use 40 characters or fewer for a role");
            }
            if c.id.is_empty() {
                c.id = free_id(&c.name, &ids);
                ids.insert(c.id.clone());
            }
        }
        if e.is_empty() { Ok(()) } else { Err(e) }
    }
}

/// "Photo & video" → "photo-video", or "photo-video-2" when that one is taken.
fn free_id(name: &str, taken: &HashSet<String>) -> String {
    let mut base = slugify(name);
    if base.is_empty() {
        base = "category".into();
    }
    let others = (2..).map(|n| format!("{base}-{n}"));
    std::iter::once(base.clone())
        .chain(others)
        .find(|id| !taken.contains(id))
        .unwrap_or_default()
}

pub async fn load(records: &Records, org: &str) -> ApiResult<Setup> {
    let table = records.db.collection::<Setup>(SETUP);
    Ok(table
        .find_one(doc! { "_id": org })
        .await?
        .unwrap_or_default())
}

/// Saves what `set` names over the setup as it is. `version` (of the last read) refuses a save over someone else's.
pub async fn save(
    records: &Records,
    org: &str,
    set: &Map<String, Value>,
    version: Option<i64>,
) -> ApiResult<Setup> {
    let before = load(records, org).await?;
    if version.is_some_and(|v| v != before.version) {
        return Err(conflict());
    }
    let mut whole = json!(before).as_object().cloned().unwrap_or_default();
    whole.extend(set.clone());
    let mut next: Setup = super::read(&whole)?;
    next.settle().map_err(ApiError::invalid)?;
    for gone in before
        .categories
        .iter()
        .filter(|c| next.category(&c.id).is_none())
    {
        if in_use(records, org, &gone.id).await? {
            return Err(refuse(format!(
                "“{}” is used by a gig or a freelancer. Switch it off instead of deleting it.",
                gone.name
            )));
        }
    }
    next.version = before.version + 1;
    let mut row = to_document(&next).map_err(|e| ApiError::internal(&e))?;
    let table = records.db.collection::<Document>(SETUP);
    let kept = if before.version == 0 {
        row.insert("_id", org);
        match table.insert_one(row).await {
            Err(e) if e.to_string().contains("E11000") => false,
            done => done.map(|_| true)?,
        }
    } else {
        let mine = doc! { "_id": org, "version": before.version };
        table.replace_one(mine, row).await?.matched_count == 1
    };
    if !kept {
        return Err(conflict());
    }
    tell(records, org, &next).await?;
    Ok(next)
}

async fn in_use(records: &Records, org: &str, category: &str) -> ApiResult<bool> {
    let of_it = doc! { "orgId": org, "values.category": category, "deletedAt": Bson::Null };
    let gigs = records.coll(posts::GIGS).count_documents(of_it).await?;
    Ok(gigs > 0 || people::takes(records, org, category).await?)
}

/// What the Client portal needs for a partner's form.
async fn tell(records: &Records, org: &str, s: &Setup) -> ApiResult<()> {
    let values = json!({
        "version": s.version, "partnerPosts": s.partner_posts, "categories": s.offered(), "currency": records.currency(org),
    });
    partner::say(records, org, SNAPSHOT, "Gig setup", values).await
}

/// The setup of every organization again, for a Client portal that starts.
pub async fn tell_all(records: &Records) -> ApiResult<()> {
    let table = records.db.collection::<Document>(SETUP);
    let all: Vec<Document> = table.find(doc! {}).await?.try_collect().await?;
    for row in all {
        let org = row.get_str("_id").unwrap_or_default().to_owned();
        let s: Setup = from_document(row).map_err(|e| ApiError::internal(&e))?;
        tell(records, &org, &s).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Category {
        Category {
            name: name.into(),
            ..Category::default()
        }
    }

    #[test]
    fn new_categories_get_an_id_and_wrong_ones_say_why() {
        let mut s = Setup {
            categories: vec![named(" Photo & video "), named("写真"), named("动画")],
            alert_email: " Asha@Acme.com ".into(),
            ..Setup::default()
        };
        s.settle().unwrap();
        let ids: Vec<&str> = s.categories.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["photo-video", "category", "category-2"]);
        assert_eq!(s.alert_email, "asha@acme.com");
        assert_eq!(s.name_of("photo-video"), "Photo & video");
        assert_eq!(s.name_of("gone"), "gone");
        assert!(s.consent_text().contains("at any time"));
        s.consent = "Yes".into();
        assert_eq!(s.consent_text(), "Yes");

        let long = Category {
            description: "x".repeat(301),
            roles: vec!["x".repeat(41)],
            ..named("Same")
        };
        let full = Category {
            roles: (0..31).map(|n| format!("Role {n}")).collect(),
            ..named("")
        };
        let mut bad = Setup {
            categories: vec![long, named("same"), full],
            alert_email: "nope".into(),
            intro: "Call +91 98765 43210".into(),
            consent: "x".repeat(1001),
            partner_posts: "maybe".into(),
            reveal_by: "anyone".into(),
            ..Setup::default()
        };
        let e = bad.settle().unwrap_err();
        for key in [
            "categories.0.description",
            "categories.0.roles",
            "categories.1.name",
            "categories.2.name",
            "categories.2.roles",
            "alertEmail",
            "intro",
            "consent",
            "partnerPosts",
            "revealBy",
        ] {
            assert!(e.contains_key(key), "{key}: {e:?}");
        }
        bad.categories = vec![named("One"); 61];
        assert!(bad.settle().unwrap_err().contains_key("categories"));
    }
}
