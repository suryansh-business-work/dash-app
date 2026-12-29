//! Which Page a social connection posts as. One sign-in at Facebook or LinkedIn may reach several Pages: the
//! connection keeps the one named in it (`page_id`), else the first it may post to, and a person picks another
//! without signing in again.
//!
//! A LinkedIn connection posts as the member who signed in, or as a company Page (`post_as`). LinkedIn gives the
//! Page's permissions only to an app with its Community Management API, and that app cannot sign members in with
//! OpenID Connect, so the two ask for different permissions.

use crate::Integrations;
use crate::adapters::linkedin_page;
use crate::http::{Ctx, json_or_error};
use crate::oauth::{META, access_token, value_str};
use crate::ops::text;
use crate::routes::slot_of;
use crate::social::linked;
use crate::social_insights;
use crate::store::{self, Conn};
use mongodb::bson::doc;
use portal_engine::records::Records;
use serde_json::{Value, json};

pub const LIST: &str = "social.pages";
pub const CHOOSE: &str = "social.choose-page";
const LINKEDIN: &str = "https://api.linkedin.com/rest";
const ORGANIZATION: &str = "urn:li:organization:";
/// What a Page at LinkedIn needs, in place of the permissions of a member.
const PAGE_SCOPES: [&str; 2] = ["rw_organization_admin", "w_organization_social"];
/// The roles at a LinkedIn Page that may post on it.
const POSTERS: [&str; 3] = ["ADMINISTRATOR", "CONTENT_ADMINISTRATOR", "CONTENT_ADMIN"];
/// Pages of one sign-in that are looked at.
const MOST: usize = 50;

/// A Page the sign-in may post to. `token` is its own key, at the networks where a Page has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub id: String,
    pub name: String,
    token: String,
}

/// Does the connection post as a company Page at LinkedIn?
pub fn company(conn: &Conn) -> bool {
    conn.provider.id == "linkedin" && conn.cfg("post_as") == "page"
}

/// The permissions the consent page asks for in place of the provider's own.
pub fn scopes(conn: &Conn) -> Option<Vec<String>> {
    company(conn).then(|| PAGE_SCOPES.iter().map(|s| (*s).to_owned()).collect())
}

/// Who writes at LinkedIn: the Page the sign-in was made for, or the member.
pub fn author(conn: &Conn) -> String {
    let id = conn.account("id");
    if conn.account("kind") == "page" {
        format!("{ORGANIZATION}{id}")
    } else {
        format!("urn:li:person:{id}")
    }
}

async fn facebook(ctx: &Ctx, conn: &Conn) -> Result<Vec<Page>, String> {
    let url = ctx.url(&format!("https://graph.facebook.com/{META}/me/accounts"));
    let query = [("fields", "id,name,access_token,tasks"), ("limit", "100")];
    let ask = ctx
        .http
        .get(url)
        .query(&query)
        .bearer_auth(conn.secret("access_token"));
    let v = json_or_error(ask.send().await.map_err(|e| e.to_string())?).await?;
    let posts = |p: &&Value| {
        p["tasks"]
            .as_array()
            .is_none_or(|t| t.iter().any(|x| x == "CREATE_CONTENT"))
    };
    let all = v["data"].as_array().into_iter().flatten().filter(posts);
    Ok(all
        .map(|p| Page {
            id: value_str(&p["id"]),
            name: value_str(&p["name"]),
            token: value_str(&p["access_token"]),
        })
        .collect())
}

async fn linkedin(ctx: &Ctx, conn: &mut Conn) -> Result<Vec<Page>, String> {
    let (token, _) = access_token(ctx, conn).await?;
    let url = ctx.url(&format!("{LINKEDIN}/organizationAcls"));
    let query = [
        ("q", "roleAssignee"),
        ("state", "APPROVED"),
        ("count", "100"),
    ];
    let ask = linked(conn, ctx.http.get(url).query(&query), &token);
    let v = json_or_error(ask.send().await.map_err(|e| e.to_string())?).await?;
    let mut ids: Vec<String> = Vec::new();
    for a in v["elements"].as_array().into_iter().flatten() {
        let id = value_str(&a["organization"])
            .trim_start_matches(ORGANIZATION)
            .to_owned();
        let may = POSTERS.iter().any(|r| a["role"] == *r);
        if may && !id.is_empty() && !ids.contains(&id) && ids.len() < MOST {
            ids.push(id);
        }
    }
    let mut all = Vec::new();
    for id in ids {
        let name = value_str(&linkedin_page(ctx, conn, &token, &id).await?["localizedName"]);
        all.push(Page {
            id,
            name,
            token: String::new(),
        });
    }
    Ok(all)
}

/// The Pages of the sign-in that may be posted to.
async fn all(ctx: &Ctx, conn: &mut Conn) -> Result<Vec<Page>, String> {
    match conn.provider.id.as_str() {
        "facebook" => facebook(ctx, conn).await,
        _ if company(conn) => linkedin(ctx, conn).await,
        _ => Err(format!(
            "{} has no Pages to choose from.",
            conn.provider.name
        )),
    }
}

fn keep(conn: &mut Conn, page: &Page) {
    // What was known of another Page (its address, its picture) is not true of this one.
    conn.account.clear();
    conn.account.insert("id".into(), json!(page.id));
    conn.account.insert("name".into(), json!(page.name));
    if page.token.is_empty() {
        conn.account.insert("kind".into(), json!("page"));
    } else {
        conn.secrets.insert("page_token".into(), json!(page.token));
    }
}

/// After signing in: the Page named in the connection, else the first.
pub async fn settle(ctx: &Ctx, conn: &mut Conn) -> Result<(), String> {
    let wanted = conn.cfg("page_id");
    let found = all(ctx, conn).await?;
    let page = found.iter().find(|p| wanted.is_empty() || p.id == wanted);
    let page = page.ok_or_else(|| {
        format!(
            "No {} Page you can post to was shared with the app.",
            network(conn)
        )
    })?;
    keep(conn, page);
    Ok(())
}

fn network(conn: &Conn) -> &'static str {
    if conn.provider.id == "facebook" {
        "Facebook"
    } else {
        "LinkedIn"
    }
}

/// `{ pages: [{ id, name, chosen }] }`
async fn list(ctx: &Ctx, conn: &mut Conn) -> Result<Value, String> {
    let chosen = conn.account("id");
    let pages: Vec<Value> = all(ctx, conn)
        .await?
        .iter()
        .map(|p| json!({ "id": p.id, "name": p.name, "chosen": p.id == chosen }))
        .collect();
    Ok(json!({ "pages": pages }))
}

/// Posts as another Page from now on. Reading the account starts from nothing, as it is another account.
async fn choose(
    ext: &Integrations,
    records: &Records,
    conn: &mut Conn,
    id: &str,
) -> Result<Value, String> {
    let found = all(&ext.ctx, conn).await?;
    let page = found.iter().find(|p| p.id == id);
    let page = page.ok_or("That Page is not shared with the app, or you may not post on it.")?;
    let other = conn.account("id") != page.id;
    keep(conn, page);
    let failed = |e: mongodb::error::Error| e.to_string();
    store::save_secrets(&records.db, &ext.vault, conn)
        .await
        .map_err(failed)?;
    let mut change = doc! { "$set": { "config.page_id": &page.id } };
    if other {
        change.insert(
            "$unset",
            doc! { "social.since": "", "social.hash": "", "social.nextAt": "" },
        );
    }
    store::coll(&records.db)
        .update_one(doc! { "_id": &conn.id }, change)
        .await
        .map_err(failed)?;
    Ok(json!({ "id": page.id, "name": page.name }))
}

/// What Marketing asks: the Pages of a connection, or to post as another one.
pub async fn work(
    ext: &Integrations,
    records: &Records,
    conn: &mut Conn,
    kind: &str,
    args: &Value,
) -> Result<Value, String> {
    if kind == CHOOSE {
        choose(ext, records, conn, &text(args, "page")).await
    } else {
        list(&ext.ctx, conn).await
    }
}

/// The slot of a social connection that can do this kind of work, by the id a portal names.
pub async fn slot(records: &Records, org: &str, id: &str, kind: &str) -> Result<String, String> {
    let named = doc! { "_id": id, "org": org };
    let found = store::coll(&records.db)
        .find_one(named)
        .await
        .map_err(|e| e.to_string())?;
    let slot = found.map(|d| slot_of(&d)).unwrap_or_default();
    if does(&slot, kind) {
        Ok(slot)
    } else if kind == social_insights::KIND {
        Err("Name a YouTube, Instagram, Facebook or LinkedIn connection.".into())
    } else {
        Err("Name a Facebook or LinkedIn connection.".into())
    }
}

/// Can a connection of this slot do this `social.*` work?
pub fn does(slot: &str, kind: &str) -> bool {
    if kind == social_insights::KIND {
        social_insights::fits(slot)
    } else {
        fits(slot)
    }
}

pub fn fits(slot: &str) -> bool {
    matches!(slot, "facebook" | "linkedin")
}
