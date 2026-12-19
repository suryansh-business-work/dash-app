//! The sections of the shop's first page and of its deals page: what stands there, in which order, and from when to
//! when. Owners and admins save a page as a whole, so two people cannot mix up its order. `store::sections` finds what
//! each section shows.

use crate::in_tx;
use crate::own::{self, read, write};
use crate::pictures;
use crate::tx::Stored;
use crate::util::{bad_field, clean, iso, millis, new_id, now_iso, now_ms};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use portal_engine::values::FieldErrors;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub const COLL: &str = "_shop_sections";
const PAGES: [&str; 2] = ["home", "deals"];
/// The most sections of a page, and what one can hold.
const MOST: usize = 30;
const ITEMS: usize = 12;
const CHOSEN: usize = 50;

/// What a section shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Large pictures with words over them, one after another.
    Slider,
    /// Pictures side by side, each with a link.
    Banners,
    /// Products: chosen ones, of a collection or category, or bestsellers and the like.
    Products,
    /// Reduced products by how much is off, with the time that is left.
    Sale,
    Categories,
    Brands,
    /// Short reasons to buy here, each with a small drawing.
    Points,
    #[default]
    Text,
    /// From which amount on the delivery is free; the shipping rates say it.
    Delivery,
}

/// Where the products of a section come from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Chosen,
    Collection,
    Category,
    #[default]
    Bestsellers,
    New,
    Reduced,
    Featured,
}

/// How categories and pictures stand: in a grid, or small and round in a row.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    #[default]
    Grid,
    Row,
}

/// One slide, banner or point.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Item {
    /// A few words over the title.
    pub eyebrow: String,
    pub title: String,
    pub text: String,
    /// The id of an uploaded picture.
    pub picture: Option<String>,
    /// Another one for phones.
    pub phone_picture: Option<String>,
    /// What a point is drawn with: truck, shield, return, star, chat, gift, leaf, clock, card or lock.
    pub icon: String,
    /// The words on the button.
    pub button: String,
    /// A page of the shop (`/shop?category=shirts`) or a whole address with https.
    pub link: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Section {
    /// Left empty for a new one.
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub text: String,
    /// The words on the button under or beside the title.
    pub button: String,
    pub link: String,
    pub look: Look,
    pub items: Vec<Item>,
    pub source: Source,
    /// Record ids.
    pub collection: String,
    pub category: String,
    /// Chosen categories or brands; none is all at the top.
    pub groups: Vec<String>,
    pub products: Vec<String>,
    /// How many products, 1 to 24.
    pub most: i64,
    pub active: bool,
    /// Shown from and until (ISO times); left out, always.
    pub from: Option<String>,
    pub until: Option<String>,
}

impl Section {
    /// Why shoppers do not see it at `at`: `off`, `later` or `over`.
    pub fn hidden(&self, at: i64) -> Option<&'static str> {
        let when = |t: &Option<String>| t.as_deref().and_then(millis);
        if !self.active {
            Some("off")
        } else if when(&self.from).is_some_and(|t| t > at) {
            Some("later")
        } else if when(&self.until).is_some_and(|t| t <= at) {
            Some("over")
        } else {
            None
        }
    }

    fn pictures(&self) -> impl Iterator<Item = &String> {
        self.items
            .iter()
            .flat_map(|i| [i.picture.as_ref(), i.phone_picture.as_ref()])
            .flatten()
    }
}

/// A page with its sections from the top.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Page {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    version: i64,
    sections: Vec<Section>,
    by: String,
    at: String,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Input {
    /// The version that was read before changing it; 0 for a page that has none yet.
    pub version: i64,
    /// All sections of the page from the top; what is left out is deleted.
    pub sections: Vec<Section>,
}

/* ---------------------------------- checks --------------------------------- */

/// An address a shopper may be sent to: a page of the shop, or another website.
pub fn link(text: &str) -> Option<String> {
    let t = text.trim();
    let inside = t.starts_with('/') && !t.starts_with("//") && !t.contains('\\');
    let fits = t.len() <= 500 && !t.chars().any(|c| c.is_whitespace() || c.is_control());
    (t.is_empty() || (fits && (inside || (t.starts_with("https://") && t.len() > 10))))
        .then(|| t.to_owned())
}
pub const LINK: &str = "Use a page of the shop such as /deals, or a whole address with https://.";

const ICONS: [&str; 10] = [
    "truck", "shield", "return", "star", "chat", "gift", "leaf", "clock", "card", "lock",
];

/// The section as it is kept, or what is wrong with it; `at` is its place in the page.
fn checked(x: &Section, at: usize) -> ApiResult<Section> {
    let key = |k: &str| format!("sections.{at}.{k}");
    let mut errors = FieldErrors::new();
    let mut out = x.clone();
    let text = |to: &mut String, most: usize, k: String, errors: &mut FieldErrors| match clean(
        to, most, "x",
    ) {
        Ok(t) => *to = t,
        Err(_) => {
            errors.insert(k, format!("Use at most {most} characters."));
        }
    };
    text(&mut out.title, 120, key("title"), &mut errors);
    let long = if x.kind == Kind::Text { 5000 } else { 400 };
    text(&mut out.text, long, key("text"), &mut errors);
    text(&mut out.button, 40, key("button"), &mut errors);
    let address = |to: &mut String, k: String, errors: &mut FieldErrors| match link(to) {
        Some(t) => *to = t,
        None => {
            errors.insert(k, LINK.into());
        }
    };
    address(&mut out.link, key("link"), &mut errors);
    for (i, item) in out.items.iter_mut().enumerate() {
        let key = |k: &str| key(&format!("items.{i}.{k}"));
        text(&mut item.eyebrow, 40, key("eyebrow"), &mut errors);
        text(&mut item.title, 120, key("title"), &mut errors);
        text(&mut item.text, 240, key("text"), &mut errors);
        text(&mut item.button, 40, key("button"), &mut errors);
        address(&mut item.link, key("link"), &mut errors);
        if !item.icon.is_empty() && !ICONS.contains(&item.icon.as_str()) {
            errors.insert(key("icon"), "Choose one of the drawings.".into());
        }
        let shown = item.picture.is_some() || !item.title.is_empty();
        if !shown {
            errors.insert(key("title"), "Enter a title or choose a picture.".into());
        }
    }
    let wants = matches!(x.kind, Kind::Slider | Kind::Banners | Kind::Points);
    if !wants {
        out.items.clear();
    } else if x.items.is_empty() || x.items.len() > ITEMS {
        errors.insert(key("items"), format!("Add 1 to {ITEMS}."));
    }
    if x.kind == Kind::Text && out.title.is_empty() && out.text.is_empty() {
        errors.insert(key("text"), "Write something.".into());
    }
    if x.kind == Kind::Products {
        let (k, none) = match x.source {
            Source::Chosen => ("products", x.products.is_empty()),
            Source::Collection => ("collection", x.collection.is_empty()),
            Source::Category => ("category", x.category.is_empty()),
            _ => ("", false),
        };
        if none {
            errors.insert(key(k), "Choose what it shows.".into());
        }
    }
    if x.products.len() > CHOSEN || x.groups.len() > CHOSEN {
        errors.insert(key("products"), format!("Choose at most {CHOSEN}."));
    }
    if matches!(x.kind, Kind::Products | Kind::Sale) && !(1..=24).contains(&x.most) {
        errors.insert(key("most"), "Enter a whole number from 1 to 24.".into());
    }
    for (k, t) in [("from", &mut out.from), ("until", &mut out.until)] {
        let given = t.as_deref().map(str::trim).filter(|t| !t.is_empty());
        let Some(given) = given else {
            *t = None;
            continue;
        };
        match millis(given) {
            Some(ms) => *t = Some(iso(DateTime::from_millis(ms))),
            None => {
                errors.insert(key(k), "Choose a day and time.".into());
            }
        }
    }
    if matches!((&out.from, &out.until), (Some(a), Some(b)) if millis(a) >= millis(b)) {
        errors.insert(key("until"), "It has to end after it starts.".into());
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    if out.id.is_empty() || out.id.len() > 40 {
        out.id = new_id();
    }
    Ok(out)
}

/// All sections of a page, checked.
pub fn all_checked(sections: &[Section]) -> ApiResult<Vec<Section>> {
    if sections.len() > MOST {
        let why = format!("A page has at most {MOST} sections.");
        return Err(bad_field("sections", why));
    }
    let all = sections.iter().enumerate().map(|(i, x)| checked(x, i));
    let mut all: Vec<Section> = all.collect::<ApiResult<_>>()?;
    let mut seen = HashSet::new();
    for x in &mut all {
        if !seen.insert(x.id.clone()) {
            x.id = new_id();
        }
    }
    Ok(all)
}

/* --------------------------------- what is kept ---------------------------- */

fn known(page: &str) -> ApiResult<()> {
    if PAGES.contains(&page) {
        Ok(())
    } else {
        Err(ApiError::not_found("The shop has no such page to arrange."))
    }
}

fn id_of(org: &str, page: &str) -> String {
    format!("{org}:{page}")
}

async fn load(records: &Records, org: &str, page: &str) -> ApiResult<Page> {
    let filter = doc! { "_id": id_of(org, page), "orgId": org };
    let coll = records.db.collection::<Document>(COLL);
    let found = coll.find_one(filter).await?;
    found.map_or_else(|| Ok(Page::default()), read)
}

/// The sections shoppers see on a page now.
pub async fn live(records: &Records, org: &str, page: &str) -> ApiResult<Vec<Section>> {
    let mut all = load(records, org, page).await?.sections;
    all.retain(|x| x.hidden(now_ms()).is_none());
    Ok(all)
}

/// A page as its owner arranges it.
pub async fn view(records: &Records, org: &str, page: &str) -> ApiResult<Value> {
    known(page)?;
    let p = load(records, org, page).await?;
    let now = now_ms();
    let hidden: Vec<_> = p.sections.iter().map(|x| x.hidden(now)).collect();
    Ok(json!({
        "page": page, "version": p.version, "sections": p.sections, "hidden": hidden, "by": p.by, "at": p.at,
        "names": names(records, org, &p.sections).await?,
    }))
}

/// What the records that sections name are called, by id.
async fn names(records: &Records, org: &str, all: &[Section]) -> ApiResult<Map<String, Value>> {
    let mut ids: Vec<&String> = Vec::new();
    for x in all {
        ids.extend([&x.collection, &x.category]);
        ids.extend(x.groups.iter().chain(&x.products));
    }
    let mut out = Map::new();
    for module in ["products", "collections", "categories", "brands"] {
        let filter = doc! { "orgId": org, "_id": { "$in": &ids } };
        for r in records
            .coll(module)
            .find(filter)
            .await?
            .try_collect::<Vec<_>>()
            .await?
        {
            let r = Stored::new(r);
            out.insert(r.id().to_owned(), r.values()["name"].clone());
        }
    }
    Ok(out)
}

/// Puts `input` in the place of everything on the page.
pub async fn save(
    records: &Records,
    org: &str,
    page: &str,
    input: &Input,
    actor: &Actor,
) -> ApiResult<Value> {
    known(page)?;
    let sections = all_checked(&input.sections)?;
    for (i, x) in sections.iter().enumerate() {
        for (j, item) in x.items.iter().enumerate() {
            for (k, id) in [
                ("picture", &item.picture),
                ("phonePicture", &item.phone_picture),
            ] {
                if let Some(id) = id {
                    let field = format!("sections.{i}.items.{j}.{k}");
                    pictures::keep(records, org, id, &field).await?;
                }
            }
        }
    }
    let next = write(&Page {
        id: id_of(org, page),
        org_id: org.to_owned(),
        version: input.version + 1,
        sections,
        by: actor.email.clone(),
        at: now_iso(),
    })?;
    let before = in_tx!(records, org, actor, |tx| {
        own::replace(tx, COLL, input.version, next.clone()).await
    })?;
    let before: Page = before.map_or_else(|| Ok(Page::default()), read)?;
    // Pictures no section of either page has any more.
    let mut used = HashSet::new();
    for d in own::some(records, COLL, doc! { "orgId": org }, 10).await? {
        for x in read::<Page>(d)?.sections {
            used.extend(x.pictures().cloned().collect::<Vec<_>>());
        }
    }
    let gone: HashSet<String> = before
        .sections
        .iter()
        .flat_map(Section::pictures)
        .cloned()
        .collect();
    let gone: Vec<String> = gone.difference(&used).cloned().collect();
    pictures::forget(records, org, &gone).await?;
    view(records, org, page).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(x: &Section) -> Vec<String> {
        let wrong = checked(x, 0).unwrap_err().extra.unwrap().1;
        let mut keys: Vec<String> = wrong.as_object().unwrap().keys().cloned().collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn checks_a_section() {
        let text = Section {
            text: " Hello ".into(),
            ..Section::default()
        };
        let kept = checked(&text, 0).unwrap();
        assert_eq!((kept.text.as_str(), kept.id.len()), ("Hello", 32));
        assert_eq!(problem(&Section::default()), ["sections.0.text"]);
        let odd = Section {
            title: "x".repeat(121),
            link: "javascript:alert(1)".into(),
            from: Some("2026-12-24T00:00:00Z".into()),
            until: Some("2026-12-23T00:00:00Z".into()),
            ..text.clone()
        };
        assert_eq!(
            problem(&odd),
            ["sections.0.link", "sections.0.title", "sections.0.until"]
        );
        let empty = Section {
            kind: Kind::Points,
            items: vec![Item {
                icon: "rocket".into(),
                ..Item::default()
            }],
            ..Section::default()
        };
        assert_eq!(
            problem(&empty),
            ["sections.0.items.0.icon", "sections.0.items.0.title"]
        );
        let chosen = Section {
            kind: Kind::Products,
            source: Source::Chosen,
            ..Section::default()
        };
        assert_eq!(problem(&chosen), ["sections.0.most", "sections.0.products"]);
        assert!(all_checked(&vec![text.clone(); 31]).is_err());
        let twins = Section {
            id: "a".into(),
            ..text
        };
        let all = all_checked(&[twins.clone(), twins]).unwrap();
        assert_ne!(all[0].id, all[1].id);
    }

    #[test]
    fn links_lead_to_the_shop_or_a_safe_website() {
        for fine in [
            "",
            "/deals",
            "/shop?category=a%20b",
            "https://example.com/x",
        ] {
            assert!(link(fine).is_some(), "{fine}");
        }
        for odd in [
            "//evil.example",
            "deals",
            "http://x.example",
            "/a b",
            "/\\x",
            "https://",
        ] {
            assert!(link(odd).is_none(), "{odd}");
        }
    }

    #[test]
    fn shows_only_in_its_time() {
        let at = |t: &str| millis(t).unwrap();
        let mut x = Section {
            active: true,
            from: Some("2026-12-24T00:00:00Z".into()),
            until: Some("2026-12-26T00:00:00Z".into()),
            ..Section::default()
        };
        assert_eq!(x.hidden(at("2026-12-23T00:00:00Z")), Some("later"));
        assert_eq!(x.hidden(at("2026-12-25T00:00:00Z")), None);
        assert_eq!(x.hidden(at("2026-12-26T00:00:00Z")), Some("over"));
        x.active = false;
        assert_eq!(x.hidden(at("2026-12-25T00:00:00Z")), Some("off"));
    }
}
