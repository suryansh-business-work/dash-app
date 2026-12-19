//! The shop's own links: in the row under its name, and in columns at the foot of every page. They stand beside what the
//! shop shows by itself (categories with "Show in menu", pages with "Show in footer").

use crate::in_tx;
use crate::own::{self, read, write};
use crate::sections::{LINK, link};
use crate::util::now_iso;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use portal_engine::values::FieldErrors;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const COLL: &str = "_shop_menus";
const HEADER: usize = 8;
const COLUMNS: usize = 4;
const LINKS: usize = 12;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Link {
    pub label: String,
    /// A page of the shop (`/shop?category=shirts`) or a whole address with https.
    pub link: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Column {
    pub title: String,
    /// 1 to 12.
    pub links: Vec<Link>,
}

/// The links of a shop.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Input {
    /// The version that was read before changing it; 0 when there is none yet.
    pub version: i64,
    /// Under the shop's name, up to 8.
    pub header: Vec<Link>,
    /// At the foot of every page, up to 4 columns.
    pub footer: Vec<Column>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Menus {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    version: i64,
    header: Vec<Link>,
    footer: Vec<Column>,
    by: String,
    at: String,
}

fn label(text: &str, key: String, errors: &mut FieldErrors) -> String {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 40 {
        errors.insert(key, "Enter 1 to 40 characters.".into());
    }
    t.to_owned()
}

fn links(all: &[Link], key: &str, errors: &mut FieldErrors) -> Vec<Link> {
    let one = |(i, l): (usize, &Link)| {
        let at = |k: &str| format!("{key}.{i}.{k}");
        let to = link(&l.link).filter(|t| !t.is_empty());
        if to.is_none() {
            errors.insert(at("link"), LINK.into());
        }
        Link {
            label: label(&l.label, at("label"), errors),
            link: to.unwrap_or_default(),
        }
    };
    all.iter().enumerate().map(one).collect()
}

fn checked(i: &Input) -> ApiResult<(Vec<Link>, Vec<Column>)> {
    let mut errors = FieldErrors::new();
    if i.header.len() > HEADER {
        errors.insert("header".into(), format!("Use at most {HEADER} links."));
    }
    if i.footer.len() > COLUMNS {
        errors.insert("footer".into(), format!("Use at most {COLUMNS} columns."));
    }
    let header = links(&i.header, "header", &mut errors);
    let mut footer = Vec::new();
    for (n, c) in i.footer.iter().enumerate() {
        let key = format!("footer.{n}.links");
        if !(1..=LINKS).contains(&c.links.len()) {
            errors.insert(key.clone(), format!("Add 1 to {LINKS} links."));
        }
        footer.push(Column {
            title: label(&c.title, format!("footer.{n}.title"), &mut errors),
            links: links(&c.links, &key, &mut errors),
        });
    }
    if errors.is_empty() {
        Ok((header, footer))
    } else {
        Err(ApiError::invalid(errors))
    }
}

async fn load(records: &Records, org: &str) -> ApiResult<Menus> {
    let coll = records.db.collection::<Document>(COLL);
    let found = coll.find_one(doc! { "_id": org, "orgId": org }).await?;
    found.map_or_else(|| Ok(Menus::default()), read)
}

/// The links as whoever changes them sees them.
pub async fn view(records: &Records, org: &str) -> ApiResult<Value> {
    let m = load(records, org).await?;
    Ok(
        json!({ "version": m.version, "header": m.header, "footer": m.footer, "by": m.by, "at": m.at }),
    )
}

/// The links as shoppers see them.
pub async fn shown(records: &Records, org: &str) -> ApiResult<Value> {
    let m = load(records, org).await?;
    Ok(json!({ "header": m.header, "footer": m.footer }))
}

pub async fn save(records: &Records, org: &str, input: &Input, actor: &Actor) -> ApiResult<Value> {
    let (header, footer) = checked(input)?;
    let next = write(&Menus {
        id: org.to_owned(),
        org_id: org.to_owned(),
        version: input.version + 1,
        header,
        footer,
        by: actor.email.clone(),
        at: now_iso(),
    })?;
    in_tx!(records, org, actor, |tx| {
        own::replace(tx, COLL, input.version, next.clone()).await
    })?;
    view(records, org).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_which_link_is_wrong() {
        let to = |label: &str, link: &str| Link {
            label: label.into(),
            link: link.into(),
        };
        let column = |links: Vec<Link>| Column {
            title: "Help".into(),
            links,
        };
        let fine = Input {
            header: vec![to(" Sale ", "/deals")],
            footer: vec![column(vec![to("Blog", "https://blog.example")])],
            ..Input::default()
        };
        assert_eq!(checked(&fine).unwrap().0[0].label, "Sale");
        let wrong = Input {
            header: vec![to("", ""), to("Odd", "javascript:x")],
            footer: vec![column(vec![]), Column::default()],
            ..Input::default()
        };
        let wrong = checked(&wrong).unwrap_err().extra.unwrap().1;
        let keys: Vec<&String> = wrong.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "footer.0.links",
                "footer.1.links",
                "footer.1.title",
                "header.0.label",
                "header.0.link",
                "header.1.link"
            ]
        );
        let many = Input {
            header: vec![to("A", "/deals"); 9],
            footer: vec![column(vec![to("A", "/deals")]); 5],
            ..Input::default()
        };
        assert!(checked(&many).is_err());
    }
}
