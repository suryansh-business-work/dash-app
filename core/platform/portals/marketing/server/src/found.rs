//! Contacts somebody found, before they are contacts: businesses of the connected searches and people who wrote under
//! the posts. Everything waits in a review list with an owner. A yes makes it a contact, or ties it to the one who is
//! there already; what was left out does not come back with the next search.

use crate::common::{conflict, every, fields, live, manager, refuse, tell, viewer};
use crate::competitors::{self, CONNECT};
use crate::first_message::{self, Outreach};
use crate::links::normalize_domain;
use crate::store::{self, Kept, Row};
use crate::util::{email_key, text};
use crate::{api_audiences, audiences, contacts, link_page, social};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::lookups::{PLACES, WEB};
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

pub const FOUND: &str = "_found_contacts";
/// Instagram profiles a web search knows.
const INSTAGRAM: &str = "instagram";
/// People of the social inbox as a source beside the searches.
const COMMENTS: &str = "comments";
const PAGE: u64 = 25;
const MOST: usize = 100;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Found {
    pub name: String,
    pub email: String,
    pub phone: String,
    pub company: String,
    pub city: String,
    pub handle: String,
    pub network: String,
    pub website: String,
    /// What they are, or what they wrote.
    pub about: String,
    /// Where it was found.
    pub url: String,
    /// places, web, instagram or comments.
    pub source: String,
    /// What was searched for.
    pub search: String,
    /// Who looks after it: an email address.
    pub owner: String,
    /// new, added or left.
    pub status: String,
    /// Why it was left out.
    pub note: String,
    /// The contact it became or was tied to.
    pub contact: String,
    /// How well it fits, and who wrote to it when.
    pub outreach: Outreach,
}

impl Kept for Found {
    const COLL: &'static str = FOUND;
    const GONE: &'static str = "This person is not on the list any more.";
}

impl Found {
    /// What makes it the same as another one.
    fn keys(&self) -> Vec<String> {
        let digits: String = self.phone.chars().filter(char::is_ascii_digit).collect();
        let tail = digits.len().saturating_sub(9);
        let handle = self.handle.trim_start_matches('@').to_lowercase();
        let mut keys = Vec::new();
        for (kind, is) in [
            ("email", email_key(&self.email)),
            ("phone", digits[tail..].to_owned()),
            ("site", normalize_domain(&self.website).unwrap_or_default()),
            ("handle", handle),
        ] {
            if !is.is_empty() {
                keys.push(format!("{kind}:{is}"));
            }
        }
        if keys.is_empty() {
            keys.push(format!("name:{}", self.name.to_lowercase()));
        }
        keys
    }
}

fn cut(s: &str, most: usize) -> String {
    s.trim().chars().take(most).collect()
}

/// A phone number with only the signs a contact takes.
fn dial(s: &str) -> String {
    let kept: String = s
        .chars()
        .map(|c| {
            if c == '+' || c.is_ascii_digit() {
                c
            } else {
                ' '
            }
        })
        .collect();
    cut(&kept.split_whitespace().collect::<Vec<_>>().join(" "), 20)
}

// ---- Finding ----

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
struct Search {
    /// places (businesses on the map), web (pages), instagram (profiles a web search knows), or comments (people who wrote under your posts and look
    /// interested).
    source: String,
    /// What to look for, e.g. "yoga studios"; not needed for comments.
    what: String,
    /// City or area.
    area: String,
    /// Who looks after what is found: an email address; whoever searches when empty.
    owner: String,
}

async fn search(records: &Records, org: &str, i: &Search, by: &str) -> ApiResult<Value> {
    let (what, area) = (i.what.trim(), i.area.trim());
    let owner = match i.owner.trim().to_lowercase() {
        o if o.is_empty() => by.to_owned(),
        o => o,
    };
    let mut bad = Vec::new();
    if ![PLACES, WEB, INSTAGRAM, COMMENTS].contains(&i.source.as_str()) {
        bad.push(("source", "Pick where to look"));
    }
    if i.source != COMMENTS && (what.is_empty() || what.chars().count() > 120) {
        bad.push(("what", "Say what to look for, in a few words"));
    }
    if area.chars().count() > 120 {
        bad.push(("area", "Keep it under 120 characters"));
    }
    if !i.owner.trim().is_empty() && !is_email(&owner) {
        bad.push(("owner", "Give an email address"));
    }
    if !bad.is_empty() {
        return Err(fields(&bad));
    }
    let query = format!("{what} {area}").trim().to_owned();
    let all = if i.source == COMMENTS {
        commenters(records, org).await?
    } else {
        let insta = i.source == INSTAGRAM;
        let kind = if insta { WEB } else { &i.source };
        if !records
            .lookups()
            .available(org)
            .await
            .iter()
            .any(|k| k == kind)
        {
            return Err(refuse(CONNECT));
        }
        let asked = if insta {
            format!("site:instagram.com {query}")
        } else {
            query.clone()
        };
        let got = competitors::search(records, org, kind, &asked, 20, by).await;
        let got = got.map_err(refuse)?;
        let mut all: Vec<Found> = got.iter().map(|p| business(p, kind, area)).collect();
        if insta {
            all.retain_mut(profile);
        }
        all
    };
    let mut seen = BTreeSet::new();
    for f in store::find::<Found>(records, org, doc! {}).await? {
        seen.extend(f.data.keys());
    }
    let (mut added, mut again) = (0, 0);
    for mut f in all {
        if f.name.is_empty() {
            continue;
        }
        let keys = f.keys();
        if keys.iter().any(|k| seen.contains(k)) {
            again += 1;
            continue;
        }
        seen.extend(keys);
        f.status = "new".into();
        f.search.clone_from(&query);
        if is_email(&owner) {
            f.owner.clone_from(&owner);
        }
        store::add(records, org, f, by).await?;
        added += 1;
    }
    Ok(json!({ "added": added, "again": again }))
}

/// A place on the map or a page of the web.
fn business(p: &Map<String, Value>, source: &str, area: &str) -> Found {
    let t = |k: &str| text(p, k).unwrap_or_default();
    let name = cut(&t("title"), 120);
    let mut f = Found {
        company: name.clone(),
        name,
        source: source.to_owned(),
        city: cut(area, 120),
        ..Found::default()
    };
    if source == PLACES {
        f.phone = dial(&t("phoneNumber"));
        f.website = t("website");
        f.url = t("url");
        let parts = [t("category"), t("address")];
        let there: Vec<&str> = parts
            .iter()
            .map(String::as_str)
            .filter(|x| !x.is_empty())
            .collect();
        f.about = cut(&there.join(" · "), 500);
    } else {
        f.website = t("link");
        f.url = t("link");
        f.about = cut(&t("snippet"), 500);
    }
    f
}

/// Turns a page about an Instagram profile into the profile; false for any other page.
fn profile(f: &mut Found) -> bool {
    let Some(handle) = first_message::instagram(&f.url) else {
        return false;
    };
    f.handle = handle;
    f.network = INSTAGRAM.into();
    f.source = INSTAGRAM.into();
    f.website.clear();
    f.company.clear();
    true
}

/// People AI or a colleague marked as interested in the social inbox.
async fn commenters(records: &Records, org: &str) -> ApiResult<Vec<Found>> {
    let items = every(records, org, "inbox").await?;
    Ok(items
        .iter()
        .filter(|i| i.values.get("lead") == Some(&json!(true)))
        // Somebody the network does not name cannot become a contact.
        .filter(|i| !social::comments::nameless(&text(&i.values, "author").unwrap_or_default()))
        .map(|i| {
            let t = |k: &str| text(&i.values, k).unwrap_or_default();
            let name = match t("author") {
                n if n.is_empty() => t("authorHandle"),
                n => n,
            };
            Found {
                name: cut(&name, 120),
                handle: t("authorHandle").trim_start_matches('@').to_owned(),
                network: t("network"),
                about: cut(&t("message"), 500),
                url: t("postUrl"),
                source: COMMENTS.into(),
                ..Found::default()
            }
        })
        .collect())
}

// ---- The list ----

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
struct Ask {
    /// new, added or left; new when left out.
    status: String,
    /// places, web, instagram or comments; empty for all.
    source: String,
    /// The email address of who looks after it, or "none".
    owner: String,
    /// A part of the name, email, phone or website.
    q: String,
    /// due: only the waiting ones whose reminder is due.
    view: String,
    /// fit: the ones that fit best first; the newest first when left out.
    sort: String,
    /// 25 a page, from 1.
    page: Option<u64>,
}

/// A search as plain words: its signs mean nothing.
pub fn literal(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().take(100) {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn short(c: &RecordView) -> Value {
    let v = |k: &str| c.values.get(k).cloned().unwrap_or_default();
    json!({ "id": c.id, "name": v("name"), "email": v("email"), "phone": v("phone"), "company": v("company") })
}

async fn same(records: &Records, org: &str, f: &Found) -> ApiResult<Option<RecordView>> {
    contacts::known(records, org, &f.email, &f.phone, &f.handle).await
}

/// One page of the list; `same` is the contact somebody is already.
async fn list(records: &Records, org: &str, q: &Ask) -> ApiResult<Value> {
    let status = if q.status.is_empty() {
        "new"
    } else {
        &q.status
    };
    let mut filter = if q.view == "due" {
        first_message::due()
    } else {
        doc! { "data.status": status }
    };
    if !q.source.is_empty() {
        filter.insert("data.source", &q.source);
    }
    match q.owner.as_str() {
        "" => {}
        "none" => {
            filter.insert("data.owner", "");
        }
        o => {
            filter.insert("data.owner", email_key(o));
        }
    }
    if !q.q.trim().is_empty() {
        let like = doc! { "$regex": literal(q.q.trim()), "$options": "i" };
        let any: Vec<Document> = ["name", "email", "phone", "website", "handle"]
            .iter()
            .map(|k| doc! { format!("data.{k}"): like.clone() })
            .collect();
        filter.insert("$or", any);
    }
    let page = q.page.unwrap_or(1).clamp(1, 10_000);
    let total = store::count::<Found>(records, org, filter.clone()).await?;
    let sort = if q.sort == "fit" {
        doc! { "data.outreach.fit": -1, "at": -1, "_id": 1 }
    } else {
        doc! { "at": -1, "_id": 1 }
    };
    let skip = (page - 1) * PAGE;
    let rows = store::some::<Found>(records, org, filter, sort, skip, 25).await?;
    let mut items = Vec::new();
    for r in rows {
        let mut v = r.json();
        if r.data.status == "new" {
            v["same"] = json!(same(records, org, &r.data).await?.as_ref().map(short));
        }
        items.push(v);
    }
    let mut counts = BTreeMap::new();
    for s in ["new", "added", "left"] {
        let n = store::count::<Found>(records, org, doc! { "data.status": s }).await?;
        counts.insert(s, n);
    }
    let late = store::count::<Found>(records, org, first_message::due()).await?;
    counts.insert("due", late);
    Ok(json!({ "items": items, "total": total, "page": page, "pageSize": PAGE, "counts": counts }))
}

// ---- Deciding ----

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    name: Option<String>,
    email: Option<String>,
    phone: Option<String>,
    company: Option<String>,
    city: Option<String>,
    website: Option<String>,
    /// Who looks after it: an email address, or empty.
    owner: Option<String>,
}

/// Fills in what a person found out.
async fn edit(records: &Records, org: &str, id: &str, c: Change) -> ApiResult<Value> {
    let mut row = waiting(records, org, id).await?;
    let f = &mut row.data;
    for (old, new, most) in [
        (&mut f.name, c.name, 120),
        (&mut f.email, c.email.map(|e| e.to_lowercase()), 200),
        (&mut f.phone, c.phone, 40),
        (&mut f.company, c.company, 120),
        (&mut f.city, c.city, 120),
        (&mut f.website, c.website, 500),
        (&mut f.owner, c.owner.map(|o| o.to_lowercase()), 200),
    ] {
        if let Some(new) = new {
            *old = cut(&new, most);
        }
    }
    let mut bad = Vec::new();
    if f.name.is_empty() {
        bad.push(("name", "Write a name"));
    }
    for (key, is) in [("email", &f.email), ("owner", &f.owner)] {
        if !is.is_empty() && !is_email(is) {
            bad.push((key, "Write an email address"));
        }
    }
    if !bad.is_empty() {
        return Err(fields(&bad));
    }
    Ok(store::put(records, &row).await?.json())
}

/// Somebody nobody decided on yet.
pub async fn waiting(records: &Records, org: &str, id: &str) -> ApiResult<Row<Found>> {
    let row = store::get::<Found>(records, org, id).await?;
    if row.data.status == "new" {
        Ok(row)
    } else {
        Err(conflict("Somebody decided on this person already."))
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Decide {
    /// 1 to 100 of them, from list_found_contacts.
    ids: Vec<String>,
    /// add (make them contacts), leave (leave them out), restore (back on the list), owner (give them to somebody).
    action: String,
    /// For add: an audience list they join, an `audiences` record's id.
    audience: String,
    /// For add.
    tags: Vec<String>,
    /// For add: also tells the CRM, which makes a lead of everybody with an email or phone.
    pass_on: bool,
    /// For leave: why.
    note: String,
    /// For owner: their email address, or empty for nobody.
    owner: String,
}

/// Decides on several at once; answers what became of each, so one problem does not stop the rest.
async fn decide(records: &Records, org: &str, d: &Decide, by: &str) -> ApiResult<Value> {
    if d.ids.is_empty() || d.ids.len() > MOST {
        return Err(refuse("Pick 1 to 100 of them."));
    }
    let owner = d.owner.trim().to_lowercase();
    if d.action == "owner" && !owner.is_empty() && !is_email(&owner) {
        return Err(fields(&[("owner", "Give an email address")]));
    }
    if d.action == "add" && !d.audience.is_empty() {
        let found = live(records, org, "audiences", &d.audience).await;
        found.map_err(|_| fields(&[("audience", "This list is not here any more")]))?;
    }
    let mut results = Vec::new();
    for id in &d.ids {
        let done = match d.action.as_str() {
            "add" => add(records, org, id, d, by).await,
            "leave" => leave(records, org, id, &d.note).await,
            "restore" => restore(records, org, id).await,
            "owner" => give(records, org, id, &owner).await,
            _ => return Err(refuse("Pick add, leave, restore or owner.")),
        };
        results.push(match done {
            Ok(said) => json!({ "id": id, "ok": true, "result": said }),
            Err(e) => json!({ "id": id, "ok": false, "error": e.message }),
        });
    }
    let ok = results.iter().filter(|r| r["ok"] == json!(true)).count();
    Ok(json!({ "done": ok, "failed": results.len() - ok, "results": results }))
}

async fn leave(records: &Records, org: &str, id: &str, note: &str) -> ApiResult<&'static str> {
    let mut row = waiting(records, org, id).await?;
    row.data.status = "left".into();
    row.data.note = cut(note, 500);
    store::put(records, &row).await?;
    Ok("left")
}

async fn restore(records: &Records, org: &str, id: &str) -> ApiResult<&'static str> {
    let mut row = store::get::<Found>(records, org, id).await?;
    if row.data.status != "left" {
        return Err(conflict("Only somebody who was left out comes back."));
    }
    row.data.status = "new".into();
    row.data.note.clear();
    store::put(records, &row).await?;
    Ok("restored")
}

async fn give(records: &Records, org: &str, id: &str, owner: &str) -> ApiResult<&'static str> {
    let mut row = waiting(records, org, id).await?;
    owner.clone_into(&mut row.data.owner);
    store::put(records, &row).await?;
    Ok("given")
}

/// Makes somebody a contact, or ties them to the one they are already.
async fn add(
    records: &Records,
    org: &str,
    id: &str,
    d: &Decide,
    by: &str,
) -> ApiResult<&'static str> {
    let mut row = waiting(records, org, id).await?;
    let f = &row.data;
    if d.pass_on && f.email.is_empty() && f.phone.is_empty() {
        return Err(refuse(
            "The CRM needs an email or a phone number. Add one first.",
        ));
    }
    let there = same(records, org, f).await?;
    let said = if there.is_some() { "tied" } else { "added" };
    let contact = match there {
        Some(c) => c,
        None => create(records, org, f, &d.tags, by).await?,
    };
    if !d.audience.is_empty() {
        let mark = audiences::Mark::Manual;
        api_audiences::set_mark(records, org, &d.audience, &contact.id, mark).await?;
    }
    if d.pass_on {
        let v = |k: &str| contact.values.get(k).cloned().unwrap_or_default();
        let values = json!({
            "name": v("name"), "email": v("email"), "phone": v("phone"), "company": v("company"), "city": v("city"),
            "contact": contact.id, "network": f.network, "handle": f.handle, "need": f.about, "score": null,
            "lead": "", "assignee": f.owner,
        });
        let data = json!({ "id": row.id, "title": v("name"), "values": values, "changed": [], "source": null });
        tell(records, org, social::LEAD, by, data).await?;
    }
    row.data.status = "added".into();
    row.data.contact = contact.id;
    store::put(records, &row).await?;
    Ok(said)
}

async fn create(
    records: &Records,
    org: &str,
    f: &Found,
    tags: &[String],
    by: &str,
) -> ApiResult<RecordView> {
    let notes = [&f.about, &f.website, &f.url];
    let mut notes: Vec<&str> = notes
        .iter()
        .map(|n| n.as_str())
        .filter(|n| !n.is_empty())
        .collect();
    notes.dedup();
    let notes = notes.join("\n");
    let mut v = Map::new();
    for (k, x) in [
        ("name", f.name.as_str()),
        ("email", &f.email),
        ("phone", &f.phone),
        ("company", &f.company),
        ("city", &f.city),
        ("handle", &f.handle),
        ("owner", &f.owner),
        ("notes", &notes),
    ] {
        if !x.is_empty() {
            v.insert(k.into(), json!(x));
        }
    }
    let from = if f.source == COMMENTS {
        "social"
    } else {
        "outreach"
    };
    v.insert("origin".into(), json!(from));
    v.insert("stage".into(), json!("new"));
    if !tags.is_empty() {
        v.insert("tags".into(), json!(tags));
    }
    let by = Actor::person(by);
    records.create(org, "contacts", &v, None, &by).await
}

// ---- Their website ----

/// The first email address, phone number and page about getting in touch of a website.
fn ways(html: &str, at: &Url) -> (String, String, Option<Url>) {
    let (mut email, mut phone, mut more) = (String::new(), String::new(), None);
    for link in html.split("href=").skip(1) {
        let quote = link.chars().next().filter(|c| "\"'".contains(*c));
        let link = match quote {
            Some(q) => link[1..].split(q).next(),
            None => link.split(|c: char| c == '>' || c.is_whitespace()).next(),
        };
        let link = link.unwrap_or_default().trim();
        if let Some(to) = link.strip_prefix("mailto:") {
            let to = email_key(to.split('?').next().unwrap_or_default());
            if email.is_empty() && is_email(&to) {
                email = to;
            }
        } else if let Some(to) = link.strip_prefix("tel:") {
            if phone.is_empty() {
                phone = dial(&to.replace("%20", " "));
            }
        } else if more.is_none() && link.to_lowercase().contains("contact") {
            more = at
                .join(link)
                .ok()
                .filter(|u| u.host_str() == at.host_str() && u != at);
        }
    }
    (email, phone, more)
}

/// Looks for an email address and a phone number on somebody's own website: its first page, then the one about
/// getting in touch.
async fn read(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let row = waiting(records, org, id).await?;
    let site = row.data.website.trim();
    if site.is_empty() {
        return Err(refuse("No website is known. Write it down first."));
    }
    // Most sites answer the safe address too.
    let site = match site.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => site.to_owned(),
    };
    let (html, at) = link_page::fetch(&site).await?;
    let (mut email, mut phone, more) = ways(&html, &at);
    if let Some(next) = more.filter(|_| email.is_empty() || phone.is_empty())
        && let Ok((html, at)) = link_page::fetch(next.as_str()).await
    {
        let (e, p, _) = ways(&html, &at);
        email = if email.is_empty() { e } else { email };
        phone = if phone.is_empty() { p } else { phone };
    }
    learn(records, org, id, &email, &phone).await
}

/// Keeps what a website says, never over what a person wrote.
async fn learn(
    records: &Records,
    org: &str,
    id: &str,
    email: &str,
    phone: &str,
) -> ApiResult<Value> {
    let mut row = waiting(records, org, id).await?;
    let mut said = Vec::new();
    for (key, old, new) in [
        ("email", &mut row.data.email, email),
        ("phone", &mut row.data.phone, phone),
    ] {
        if old.is_empty() && !new.is_empty() {
            new.clone_into(old);
            said.push(key);
        }
    }
    if !said.is_empty() {
        row = store::put(records, &row).await?;
    }
    let mut v = row.json();
    v["learned"] = json!(said);
    Ok(v)
}

// ---- Routes ----

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/found-contacts", get(list_route))
        .route("/o/{org}/found-contacts/search", post(search_route))
        .route("/o/{org}/found-contacts/decide", post(decide_route))
        .route("/o/{org}/found-contacts/{id}", put(edit_route))
        .route("/o/{org}/found-contacts/{id}/read", post(read_route))
}

async fn list_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Ask>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let mut v = list(&st.records, &org, &q).await?;
    v["connected"] = json!(st.records.lookups().available(&org).await);
    v["manager"] = json!(who.manager);
    Ok(Json(v))
}

/// Searches cost money, so a manager starts them.
async fn search_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Search>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(search(&st.records, &org, &i, &who.email).await?))
}

async fn decide_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(d): Json<Decide>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(decide(&st.records, &org, &d, &who.email).await?))
}

async fn edit_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(c): Json<Change>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(edit(&st.records, &org, &id, c).await?))
}

async fn read_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    viewer(&st, &h, &org).await?;
    // Each call fetches up to two pages from sites of other people.
    st.limiter.check(
        "marketing-found-read",
        crate::api_public::client_ip(&h).as_deref(),
        &org,
        portal_engine::ratelimit::Limit::per_minute(30, 120),
    )?;
    Ok(Json(read(&st.records, &org, &id).await?))
}

// ---- MCP ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct EditArgs {
    /// From list_found_contacts.
    found_id: String,
    change: Change,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct One {
    /// From list_found_contacts.
    found_id: String,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_found_contacts",
            "People and businesses that were found but are no contacts yet (or were added or left out). `same` is the contact somebody is already.",
            |c: ToolCall, q: Ask| async move { list(&c.state.records, &c.org, &q).await },
        ),
        McpTool::write(
            "search_for_contacts",
            "Looks for businesses on the map or the web, or for interested people in the social inbox, and puts the new ones on the review list.",
            |c: ToolCall, i: Search| async move {
                search(&c.state.records, &c.org, &i, &c.actor.email).await
            },
        ),
        McpTool::write(
            "read_found_contact_website",
            "Looks for the email address and phone number of a found contact on its own website.",
            |c: ToolCall, a: One| async move { read(&c.state.records, &c.org, &a.found_id).await },
        ),
        McpTool::write(
            "update_found_contact",
            "Fills in what is known of a found contact, or who looks after it.",
            |c: ToolCall, a: EditArgs| async move {
                edit(&c.state.records, &c.org, &a.found_id, a.change).await
            },
        ),
        McpTool::write(
            "decide_found_contacts",
            "Makes found people contacts (with a list, tags and the CRM), leaves them out, brings them back or gives them to somebody. Somebody who is a contact already is tied to that one.",
            |c: ToolCall, d: Decide| async move {
                decide(&c.state.records, &c.org, &d, &c.actor.email).await
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_website_says_how_to_reach_its_people() {
        let at = Url::parse("https://shop.example/").unwrap();
        let html = r#"<a href="/">Home</a><a href='/Contact-us'>Write</a><a href="mailto:nobody">x</a>
            <a href="mailto:Hello@Shop.example?subject=Hi">Mail</a><a href=tel:+49%2030>Call</a><a href="tel:1">2</a>"#;
        let (email, phone, more) = ways(html, &at);
        assert_eq!(
            (email.as_str(), phone.as_str()),
            ("hello@shop.example", "+49 30")
        );
        assert_eq!(more.unwrap().path(), "/Contact-us");
        let away = r#"<a href="https://other.example/contact">x</a>"#;
        assert_eq!(ways(away, &at), (String::new(), String::new(), None));
    }

    #[test]
    fn the_same_person_is_known_by_any_address() {
        let f = |phone: &str, website: &str| Found {
            name: "Blue Yoga".into(),
            phone: phone.into(),
            website: website.into(),
            ..Found::default()
        };
        let one = f("+49 30 123 456 78", "").keys();
        assert_eq!(one, f("030 12345678", "").keys());
        assert_eq!(
            f("", "https://www.blue.example/a").keys(),
            ["site:blue.example"]
        );
        assert_eq!(f("", "").keys(), ["name:blue yoga"]);
    }
}
