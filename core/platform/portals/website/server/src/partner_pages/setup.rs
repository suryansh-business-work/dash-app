//! How an organization makes pages for its partners. One document per organization; the Client portal hears it in
//! [`SNAPSHOT`], so that it shows the form only where partners may ask.

use super::refuse;
use crate::gigs::partner::say;
use crate::rules::{self, Errors, text};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc, from_document, to_document};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const SETUP: &str = "_partner_page_setup";
pub const SNAPSHOT: &str = "website.partner-page-setup.snapshot";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Setup {
    pub version: i64,
    /// The site the pages stand on; blank for the only one there is.
    pub site: String,
    /// The path they stand below.
    pub path: String,
    /// How a page the team makes starts: `draft` or `published`.
    pub start: String,
    /// What a partner may do in the Client portal: `off`, `review` (a person looks first) or `publish`.
    pub partner_asks: String,
    /// Who hears by email about a page that waits; blank for nobody.
    pub alert_email: String,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            version: 0,
            site: String::new(),
            path: "/partners".into(),
            start: "draft".into(),
            partner_asks: "off".into(),
            alert_email: String::new(),
        }
    }
}

fn conflict() -> ApiError {
    let message = "Someone else changed the settings a moment ago. Load them again.";
    ApiError::new(StatusCode::CONFLICT, message)
}

impl Setup {
    /// The site the pages stand on.
    pub async fn home(&self, records: &Records, org: &str) -> ApiResult<RecordView> {
        let mut sites = records.all(org, "sites", &Map::new()).await?;
        if !self.site.is_empty() {
            let at = sites.iter().position(|s| s.id == self.site);
            return at.map(|n| sites.swap_remove(n)).ok_or_else(|| {
                refuse("The site of the partner pages is gone. Choose another one in the settings.")
            });
        }
        sites.retain(|s| s.values.get("active").and_then(Value::as_bool) != Some(false));
        match sites.len() {
            1 => Ok(sites.swap_remove(0)),
            0 => Err(refuse("Make a site first: the page needs one to stand on.")),
            _ => Err(refuse(
                "Choose in the settings which site the partner pages stand on.",
            )),
        }
    }

    fn settle(&mut self) -> Errors {
        let mut e = Errors::new();
        for value in [&mut self.site, &mut self.path, &mut self.alert_email] {
            *value = value.trim().to_lowercase();
        }
        if self.path.len() > 80 || self.path == "/" || !rules::is_site_path(&self.path) {
            let like = "A path looks like /partners: lowercase, no trailing slash";
            e.insert("path".into(), like.into());
        }
        if !["draft", "published"].contains(&self.start.as_str()) {
            e.insert("start".into(), "Choose one of the options".into());
        }
        if !["off", "review", "publish"].contains(&self.partner_asks.as_str()) {
            e.insert("partnerAsks".into(), "Choose one of the options".into());
        }
        if !self.alert_email.is_empty() && !is_email(&self.alert_email) {
            e.insert("alertEmail".into(), "Enter a valid email".into());
        }
        e
    }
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
    let mut next: Setup = crate::gigs::read(&whole)?;
    let mut errors = next.settle();
    if !next.site.is_empty() {
        let site = records.get(org, "sites", &next.site).await?;
        if site.is_none_or(|s| s.deleted_at.is_some()) {
            errors.insert("site".into(), "Choose a site".into());
        }
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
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

/// The sites to choose from.
pub async fn sites(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let all = records.all(org, "sites", &Map::new()).await?;
    let one = |s: &RecordView| json!({ "id": s.id, "name": text(&s.values, "name") });
    Ok(all.iter().map(one).collect())
}

async fn tell(records: &Records, org: &str, s: &Setup) -> ApiResult<()> {
    let values = json!({ "version": s.version, "partnerAsks": s.partner_asks });
    say(records, org, SNAPSHOT, "Partner page setup", values).await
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
