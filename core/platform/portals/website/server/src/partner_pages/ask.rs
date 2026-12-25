//! What a partner asks about their own page in the Client portal. They sign in there; the Client portal sends
//! [`REQUEST`] with the address of the signed-in person, and this portal answers with [`STATE`]: whether it was done,
//! and after every change of the page how it stands now. Both sides only send events, like for own gigs
//! (`gigs/partner.rs`).

use super::design::Words;
use super::{
    NO_PAGE, PAGES, Row, Told, address, create, delete, find, hide, made, page_of, setup, standing,
    write,
};
use super::{known, refuse};
use crate::gigs::partner::say;
use crate::mail::Letter;
use crate::routes::{live, merge, portal_page};
use crate::rules::text;
use crate::store;
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const REQUEST: &str = "client.partner-page-requests.created";
pub const STATE: &str = "website.partner-pages.snapshot";
/// This portal's own pages: whoever changes one, its partner hears how it stands.
pub const PAGE_EVENTS: &str = "website.pages.*";
/// Who a page's history names for what a partner did.
const PARTNER: &str = "partner@website";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Asked {
    request: String,
    /// `save`, `hide` or `delete`.
    action: String,
    email: String,
    name: String,
    page: Map<String, Value>,
}

/// Does what a partner asks, and answers the Client portal either way.
pub async fn hear(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let org = &ev.org_id;
    let mut asked: Asked = match ev.data["values"].as_object().map(crate::gigs::read) {
        Some(Ok(asked)) => asked,
        _ => return Ok(()),
    };
    asked.email = asked.email.trim().to_lowercase();
    if !is_email(&asked.email) {
        return Ok(());
    }
    let mut answer =
        json!({ "email": asked.email, "request": asked.request, "action": asked.action });
    match act(records, org, &asked).await {
        Ok(()) => answer["ok"] = json!(true),
        // Ours to mend: the event comes again.
        Err(e) if e.status.is_server_error() => return Err(e),
        Err(e) => {
            answer["ok"] = json!(false);
            answer["problem"] = json!(e.message);
            answer["fields"] = e.extra.map_or(Value::Null, |(_, fields)| fields);
        }
    }
    say(records, org, STATE, "Partner page request", answer).await
}

async fn act(records: &Records, org: &str, a: &Asked) -> ApiResult<()> {
    let known = known::by_email(records, org, &a.email).await?;
    let key = known
        .as_ref()
        .map_or_else(|| format!("email-{}", a.email), known::Partner::key);
    let row = find(records, org, &key, &a.email).await?;
    if a.action == "save" {
        return save(records, org, a, known.as_ref(), &key, row).await;
    }
    let gone = || ApiError::not_found("You have no page here.");
    let mut row = row.ok_or_else(gone)?;
    let page = page_of(records, &row).await?.ok_or_else(gone)?;
    match a.action.as_str() {
        "hide" if standing(&page) != "published" => {
            return Err(refuse("Your page is not public."));
        }
        "hide" => {
            hide(records, org, &page.id, "The partner took it down", PARTNER).await?;
        }
        "delete" => delete(records, org, &page.id, PARTNER).await?,
        _ => return Err(refuse("This cannot be done with a page.")),
    }
    // Only a page the partner took down themselves goes live again without a person looking.
    row.rested = standing(&page) == "published" || row.rested;
    let one = doc! { "_id": &row.id };
    let set = doc! { "$set": { "rested": row.rested } };
    made(records).update_one(one, set).await?;
    Ok(())
}

async fn save(
    records: &Records,
    org: &str,
    a: &Asked,
    known: Option<&known::Partner>,
    key: &str,
    row: Option<Row>,
) -> ApiResult<()> {
    let s = setup::load(records, org).await?;
    if s.partner_asks == "off" {
        return Err(refuse("Partners cannot make a page here."));
    }
    let told = crate::gigs::read::<Told>(&a.page)?
        .settle()
        .map_err(ApiError::invalid)?;
    let name: String = a.name.trim().chars().take(80).collect();
    let name = known.map_or(name, |p| p.name.clone());
    if name.is_empty() {
        return Err(refuse("Your page needs a name. Add one to your profile."));
    }
    let first = row.is_none();
    let mut row = Row {
        partner: known.map(|p| p.id.clone()).unwrap_or_default(),
        email: a.email.clone(),
        name,
        told,
        asked: true,
        ..row.unwrap_or_else(|| Row {
            id: format!("{org}:{key}"),
            org: org.to_owned(),
            ..Row::default()
        })
    };
    let page = page_of(records, &row).await?;
    let was = page.as_ref().map(standing);
    let may = first || row.rested || was == Some("published");
    let on_air = s.partner_asks == "publish" && may;
    let words = Words::of(records, org, &row, known).await?;
    let mut waited = false;
    let id = if let Some(page) = page {
        let d = store::load_or_new(&records.db, org, PAGES, &page.id).await?;
        if d.draft.html != row.html {
            return Err(refuse(
                "The team has worked on your page. Ask them to change it.",
            ));
        }
        let public = was == Some("published");
        waited = was == Some("draft") || (public && d.draft.html != d.published.html);
        write(records, &mut row, &words, on_air, PARTNER).await?;
        // The title and description of a public page are public at once: they wait like its text.
        if on_air || !public {
            let head = super::head(&words);
            merge(records, org, PAGES, &page.id, head, PARTNER).await?;
        }
        page.id
    } else {
        create(records, row, &words, on_air, PARTNER).await?.page
    };
    // One email for a page that waits, however often its words change.
    if !on_air && !waited {
        let page = live(records, org, PAGES, &id, NO_PAGE).await?;
        alert(records, org, &s, &words.name, &page).await?;
    }
    Ok(())
}

async fn alert(
    records: &Records,
    org: &str,
    s: &setup::Setup,
    name: &str,
    page: &RecordView,
) -> ApiResult<()> {
    if s.alert_email.is_empty() {
        return Ok(());
    }
    let site = text(&page.values, "site").unwrap_or_default();
    let to = format!("sites?site={site}&tab=pages&doc={}", page.id);
    Letter {
        kind: "partner-page",
        category: "internal",
        subject: format!("A partner's page to look at: {name}"),
        lines: vec![format!(
            "{name} wrote the text of their public page. Visitors see it when you publish it."
        )],
        button: Some(("Look at it", portal_page(org, &to))),
        ..Letter::default()
    }
    .send_sparingly(records, org, &s.alert_email, 20)
    .await
}

/// A page changed: when it is a partner's, the Client portal hears how it stands.
pub async fn changed(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !ev.kind.starts_with("website.pages.") {
        return Ok(());
    }
    let org = &ev.org_id;
    let Some(id) = ev.data["id"].as_str().filter(|i| !i.is_empty()) else {
        return Ok(());
    };
    let of_page = doc! { "org": org, "page": id };
    match made(records).find_one(of_page).await? {
        Some(row) if !row.email.is_empty() => tell(records, &row).await,
        _ => Ok(()),
    }
}

async fn tell(records: &Records, row: &Row) -> ApiResult<()> {
    let org = &row.org;
    let mut values = json!({ "email": row.email, "ok": true, "status": "deleted", "page": row.told, "name": row.name });
    if let Some(page) = page_of(records, row).await? {
        let site = text(&page.values, "site").unwrap_or_default();
        let site: Option<RecordView> = records.get(org, "sites", &site).await?;
        let path = text(&page.values, "path").unwrap_or_default();
        let d = store::load_or_new(&records.db, org, PAGES, &page.id).await?;
        let status = standing(&page);
        values["status"] = json!(status);
        values["url"] = json!(
            site.filter(|_| status == "published")
                .map(|s| address(org, &s, &path))
        );
        values["changes"] = json!(status == "published" && d.draft.html != d.published.html);
        values["note"] = json!(text(&page.values, "hiddenReason"));
        values["canChange"] = json!(d.draft.html == row.html);
    }
    say(records, org, STATE, &row.name, values).await
}
