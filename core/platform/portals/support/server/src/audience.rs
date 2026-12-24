//! Who may watch a learning, where it belongs and its chapters. A learning is for everyone (the Learning console and
//! the help page), for staff only, for customers only (the help page), or for a chosen list of people and roles.
//! Its area (a choice of the organization's own list) says which part of the work it is about; a staff video of an
//! area that is a portal is only for the people who may open that portal. A learning saved before there was an
//! audience is for everyone.

use portal_engine::catalog::catalog;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::values::{FieldErrors, is_email};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const AUDIENCES: [&str; 4] = ["everyone", "staff", "customers", "chosen"];
/// The roles of the organization a video can be chosen for.
pub const ROLES: [&str; 3] = ["owner", "admin", "member"];
/// The most people one video is chosen for.
pub const MOST_PEOPLE: usize = 100;
/// The most chapters one video has.
pub const MOST_CHAPTERS: usize = 40;
const LONGEST_CHAPTER: usize = 80;

/// Who is looking at the Learning console: a person of the organization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub email: String,
    pub role: String,
    /// Owner, admin or platform admin.
    pub manager: bool,
    /// The portals the person may open in this organization.
    pub portals: Vec<String>,
}

impl Who {
    pub fn of(
        user: &portal_engine::auth::User,
        access: &portal_engine::tenancy::OrgAccess,
    ) -> Self {
        Self {
            email: user.email.to_lowercase(),
            role: access.role.clone(),
            manager: !portal_engine::http::limited(user, access),
            portals: access.portals.clone(),
        }
    }

    /// The operator of an MCP connection, who is no one's colleague: sees what a manager sees.
    pub fn operator(actor: &str) -> Self {
        Self {
            email: actor.to_lowercase(),
            role: "owner".into(),
            manager: true,
            portals: Vec::new(),
        }
    }
}

fn texts(values: &Map<String, Value>, key: &str) -> Vec<String> {
    values
        .get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn one(values: &Map<String, Value>, key: &str) -> String {
    values
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_owned()
}

/// The audience a learning has (`everyone` when it was saved before there was one).
pub fn audience_of(values: &Map<String, Value>) -> String {
    let a = one(values, "audience");
    if AUDIENCES.contains(&a.as_str()) {
        a
    } else {
        "everyone".into()
    }
}

/// Whether a visitor of the help page may watch a learning.
pub fn public_sees(values: &Map<String, Value>) -> bool {
    matches!(audience_of(values).as_str(), "everyone" | "customers")
}

/// Whether a person of the organization may watch a learning in the Learning console.
pub fn staff_sees(values: &Map<String, Value>, who: &Who) -> bool {
    match audience_of(values).as_str() {
        "everyone" => true,
        "staff" => in_area(&one(values, "area"), who),
        "chosen" => {
            texts(values, "audienceEmails").contains(&who.email)
                || texts(values, "audienceRoles").contains(&who.role)
        }
        _ => false,
    }
}

/// The staff of a portal watch its videos: an area that is not a portal, or none, is for all staff.
fn in_area(area: &str, who: &Who) -> bool {
    area.is_empty()
        || who.manager
        || !catalog().apps.iter().any(|a| a.id == area)
        || who.portals.iter().any(|p| p == area)
}

/// What an edit may say about the audience and the place of a learning; what it leaves out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", default)]
pub struct Placement {
    /// everyone, staff, customers or chosen.
    pub audience: Option<String>,
    /// For a chosen audience: the email addresses of the people.
    pub audience_emails: Option<Vec<String>>,
    /// For a chosen audience: owner, admin or member.
    pub audience_roles: Option<Vec<String>>,
    /// A value of the Learning areas list; empty for none.
    pub area: Option<String>,
    /// The id of a playlist; empty for none.
    pub playlist: Option<String>,
}

/// A learning's audience and place, whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub audience: String,
    pub emails: Vec<String>,
    pub roles: Vec<String>,
    pub area: String,
    pub playlist: String,
}

impl Placed {
    /// What a learning holds now.
    pub fn of(values: &Map<String, Value>) -> Self {
        Self {
            audience: audience_of(values),
            emails: texts(values, "audienceEmails"),
            roles: texts(values, "audienceRoles"),
            area: one(values, "area"),
            playlist: one(values, "playlist"),
        }
    }

    /// With the changes an edit asks for.
    pub fn with(mut self, p: &Placement) -> Self {
        if let Some(a) = &p.audience {
            self.audience = a.trim().to_lowercase();
        }
        if let Some(e) = &p.audience_emails {
            let mut seen = Vec::new();
            for mail in e
                .iter()
                .map(|m| m.trim().to_lowercase())
                .filter(|m| !m.is_empty())
            {
                if !seen.contains(&mail) {
                    seen.push(mail);
                }
            }
            self.emails = seen;
        }
        if let Some(r) = &p.audience_roles {
            self.roles = r.iter().map(|r| r.trim().to_lowercase()).collect();
        }
        if let Some(a) = &p.area {
            self.area = a.trim().to_owned();
        }
        if let Some(l) = &p.playlist {
            self.playlist = l.trim().to_owned();
        }
        self
    }

    /// The fixed checks; `areas` are the values of the organization's list.
    pub fn check(&self, areas: &[String]) -> FieldErrors {
        let mut e = FieldErrors::new();
        if !AUDIENCES.contains(&self.audience.as_str()) {
            e.insert("audience".into(), "Choose who may watch".into());
            return e;
        }
        if self.audience == "chosen" {
            if self.emails.len() > MOST_PEOPLE {
                e.insert(
                    "audienceEmails".into(),
                    format!("Choose at most {MOST_PEOPLE} people"),
                );
            } else if self.emails.iter().any(|m| !is_email(m)) {
                e.insert("audienceEmails".into(), "Use email addresses".into());
            }
            if self.roles.iter().any(|r| !ROLES.contains(&r.as_str())) {
                e.insert(
                    "audienceRoles".into(),
                    "Choose owner, admin or member".into(),
                );
            }
            if self.emails.is_empty() && self.roles.is_empty() && e.is_empty() {
                e.insert(
                    "audience".into(),
                    "Choose at least one person or role".into(),
                );
            }
        }
        if !self.area.is_empty() && !areas.contains(&self.area) {
            e.insert("area".into(), "Pick an area from the list".into());
        }
        e
    }

    /// The values a learning keeps. People and roles are kept only for a chosen audience.
    pub fn values(&self) -> Map<String, Value> {
        let chosen = self.audience == "chosen";
        let list = |on: bool, items: &[String]| {
            if on && !items.is_empty() {
                json!(items)
            } else {
                Value::Null
            }
        };
        let some = |s: &str| if s.is_empty() { Value::Null } else { json!(s) };
        let mut v = Map::new();
        v.insert("audience".into(), json!(self.audience));
        v.insert("audienceEmails".into(), list(chosen, &self.emails));
        v.insert("audienceRoles".into(), list(chosen, &self.roles));
        v.insert("area".into(), some(&self.area));
        v.insert("playlist".into(), some(&self.playlist));
        v
    }
}

/// A jump point inside a video.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", default)]
pub struct Chapter {
    /// Where it starts, in whole seconds from the beginning.
    pub start_sec: f64,
    /// What it is about, at most 80 characters.
    pub title: String,
}

/// The chapters a learning keeps, in time order.
pub fn chapters_of(values: &Map<String, Value>) -> Vec<Chapter> {
    let mut list: Vec<Chapter> = values
        .get("chapters")
        .and_then(Value::as_str)
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    list.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec));
    list
}

/// The checks of the chapters, keyed `chapters.<n>.<field>`; `length` is the video's, 0 when not known.
pub fn check_chapters(list: &[Chapter], length: f64) -> FieldErrors {
    let mut e = FieldErrors::new();
    if list.len() > MOST_CHAPTERS {
        e.insert(
            "chapters".into(),
            format!("Add at most {MOST_CHAPTERS} chapters"),
        );
        return e;
    }
    for (i, c) in list.iter().enumerate() {
        let at = |f: &str| format!("chapters.{i}.{f}");
        if c.start_sec.fract() != 0.0 || c.start_sec < 0.0 || c.start_sec > 86_400.0 {
            e.insert(at("startSec"), "Use a whole number of seconds".into());
        } else if length > 0.0 && c.start_sec >= length {
            e.insert(
                at("startSec"),
                "The chapter starts after the video ends".into(),
            );
        } else if list[..i].iter().any(|o| o.start_sec == c.start_sec) {
            e.insert(at("startSec"), "Another chapter starts at this time".into());
        }
        let title = c.title.trim();
        if title.is_empty() {
            e.insert(at("title"), "Name the chapter".into());
        } else if title.chars().count() > LONGEST_CHAPTER {
            e.insert(
                at("title"),
                format!("Use at most {LONGEST_CHAPTER} characters"),
            );
        }
    }
    e
}

/// What a learning keeps: the chapters in time order as JSON, or nothing for none.
pub fn chapters_stored(list: &[Chapter]) -> Value {
    if list.is_empty() {
        return Value::Null;
    }
    let mut rows: Vec<Chapter> = list
        .iter()
        .map(|c| Chapter {
            start_sec: c.start_sec,
            title: c.title.trim().to_owned(),
        })
        .collect();
    rows.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec));
    json!(serde_json::to_string(&rows).unwrap_or_default())
}

/// The chapters as the player reads them.
pub fn chapters_public(values: &Map<String, Value>) -> Vec<Value> {
    chapters_of(values)
        .into_iter()
        .map(|c| json!({ "startSec": c.start_sec, "title": c.title }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    fn who(role: &str, manager: bool, portals: &[&str]) -> Who {
        Who {
            email: "asha@acme.com".into(),
            role: role.into(),
            manager,
            portals: portals.iter().map(|p| (*p).to_owned()).collect(),
        }
    }

    #[test]
    fn a_learning_without_an_audience_is_for_everyone() {
        let v = map(json!({ "title": "Old" }));
        assert_eq!(audience_of(&v), "everyone");
        assert!(public_sees(&v));
        assert!(staff_sees(&v, &who("member", false, &["support"])));
        assert_eq!(
            audience_of(&map(json!({ "audience": "nonsense" }))),
            "everyone"
        );
    }

    #[test]
    fn each_audience_sees_what_it_should() {
        let staff = map(json!({ "audience": "staff" }));
        let customers = map(json!({ "audience": "customers" }));
        let chosen = map(
            json!({ "audience": "chosen", "audienceEmails": ["asha@acme.com"], "audienceRoles": ["admin"] }),
        );
        let member = who("member", false, &["support"]);
        assert!(!public_sees(&staff) && public_sees(&customers) && !public_sees(&chosen));
        assert!(staff_sees(&staff, &member));
        assert!(!staff_sees(&customers, &member));
        assert!(staff_sees(&chosen, &member), "chosen by email");
        let other = Who {
            email: "ben@acme.com".into(),
            ..member.clone()
        };
        assert!(!staff_sees(&chosen, &other));
        let admin = Who {
            role: "admin".into(),
            ..other
        };
        assert!(staff_sees(&chosen, &admin), "chosen by role");
    }

    #[test]
    fn staff_videos_of_a_portal_are_for_its_staff() {
        let finance = map(json!({ "audience": "staff", "area": "finance" }));
        let general = map(json!({ "audience": "staff", "area": "general" }));
        assert!(!staff_sees(&finance, &who("member", false, &["support"])));
        assert!(staff_sees(
            &finance,
            &who("member", false, &["support", "finance"])
        ));
        assert!(staff_sees(&finance, &who("admin", true, &[])));
        assert!(
            staff_sees(&general, &who("member", false, &["support"])),
            "an area that is no portal"
        );
    }

    #[test]
    fn placement_merges_and_checks() {
        let areas = vec!["general".to_owned(), "finance".to_owned()];
        let now = Placed::of(&map(
            json!({ "audience": "staff", "area": "finance", "playlist": "p1" }),
        ));
        assert_eq!(now.audience, "staff");
        let kept = now.clone().with(&Placement::default());
        assert_eq!(kept, now);
        let chosen = now.clone().with(&Placement {
            audience: Some(" Chosen ".into()),
            audience_emails: Some(vec![
                " Ben@Acme.com ".into(),
                "ben@acme.com".into(),
                String::new(),
            ]),
            audience_roles: Some(vec!["Admin".into()]),
            area: Some(" general ".into()),
            playlist: Some(String::new()),
        });
        assert_eq!(chosen.emails, vec!["ben@acme.com".to_owned()]);
        assert!(chosen.check(&areas).is_empty());
        let v = chosen.values();
        assert_eq!(v["audienceEmails"], json!(["ben@acme.com"]));
        assert_eq!(v["playlist"], Value::Null);
        let plain = chosen.clone().with(&Placement {
            audience: Some("staff".into()),
            ..Placement::default()
        });
        assert_eq!(
            plain.values()["audienceEmails"],
            Value::Null,
            "people go with the chosen audience"
        );

        let bad = |p: Placement| now.clone().with(&p).check(&areas);
        assert!(
            bad(Placement {
                audience: Some("all".into()),
                ..Placement::default()
            })
            .contains_key("audience")
        );
        assert!(
            bad(Placement {
                area: Some("nowhere".into()),
                ..Placement::default()
            })
            .contains_key("area")
        );
        let empty = bad(Placement {
            audience: Some("chosen".into()),
            ..Placement::default()
        });
        assert_eq!(empty["audience"], "Choose at least one person or role");
        let mails = bad(Placement {
            audience: Some("chosen".into()),
            audience_emails: Some(vec!["not-an-email".into()]),
            audience_roles: Some(vec!["boss".into()]),
            ..Placement::default()
        });
        assert!(mails.contains_key("audienceEmails") && mails.contains_key("audienceRoles"));
        let many = bad(Placement {
            audience: Some("chosen".into()),
            audience_emails: Some(
                (0..=MOST_PEOPLE)
                    .map(|i| format!("p{i}@acme.com"))
                    .collect(),
            ),
            ..Placement::default()
        });
        assert!(many["audienceEmails"].contains("at most"));
    }

    #[test]
    fn chapters_are_checked_sorted_and_kept() {
        let c = |s: f64, t: &str| Chapter {
            start_sec: s,
            title: t.into(),
        };
        assert!(check_chapters(&[c(0.0, "Start"), c(30.0, "Next")], 60.0).is_empty());
        assert!(
            check_chapters(&[c(0.0, "Start")], 0.0).is_empty(),
            "length unknown"
        );
        let e = check_chapters(
            &[
                c(1.5, "A"),
                c(-1.0, "B"),
                c(70.0, "C"),
                c(10.0, ""),
                c(10.0, "D"),
                c(20.0, &"x".repeat(81)),
            ],
            60.0,
        );
        assert!(e["chapters.0.startSec"].contains("whole"));
        assert!(e["chapters.1.startSec"].contains("whole"));
        assert!(e["chapters.2.startSec"].contains("ends"));
        assert_eq!(e["chapters.3.title"], "Name the chapter");
        assert!(e["chapters.4.startSec"].contains("Another"));
        assert!(e["chapters.5.title"].contains("at most 80"));
        let many: Vec<Chapter> = (0..=MOST_CHAPTERS)
            .map(|i| c(f64::from(u32::try_from(i).unwrap()), "x"))
            .collect();
        assert!(check_chapters(&many, 0.0).contains_key("chapters"));

        assert_eq!(chapters_stored(&[]), Value::Null);
        let kept =
            map(json!({ "chapters": chapters_stored(&[c(30.0, " Next "), c(0.0, "Start")]) }));
        let list = chapters_of(&kept);
        assert_eq!(list[0].title, "Start");
        assert_eq!(list[1].title, "Next");
        assert_eq!(
            chapters_public(&kept)[1],
            json!({ "startSec": 30.0, "title": "Next" })
        );
        assert!(chapters_of(&map(json!({ "chapters": "not json" }))).is_empty());
    }

    #[test]
    fn who_comes_from_the_person_or_the_operator() {
        let op = Who::operator("MCP@support");
        assert!(op.manager);
        assert_eq!(op.email, "mcp@support");
    }
}
