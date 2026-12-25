//! Google Business Profile for the Customers portal: the places (locations) the signed-in person manages, the reviews
//! of one, and the business's answer to a review.
//!
//! Three APIs of Google take part: Account Management lists the accounts, Business Information the locations, and the
//! older My Business API (v4) still holds the reviews. Google opens them to a Cloud project only when it is asked to.

use crate::http::{Ctx, Req, json_or_error};
use crate::oauth::{access_token, value_str};
use crate::ops::text;
use crate::store::Conn;
use serde_json::{Value, json};

pub const KINDS: [&str; 3] = [
    "googlebusiness.locations",
    "googlebusiness.reviews",
    "googlebusiness.reply",
];
const ACCOUNTS: &str = "https://mybusinessaccountmanagement.googleapis.com/v1/accounts";
const INFORMATION: &str = "https://mybusinessbusinessinformation.googleapis.com/v1";
const REVIEWS: &str = "https://mybusiness.googleapis.com/v4";
/// Google's longest answer to a review, in bytes.
const REPLY_MAX: usize = 4096;
/// Accounts and pages of locations that are read at most.
const PAGES: usize = 10;

async fn call(req: Req) -> Result<Value, String> {
    let said = |e: String| format!("Google Business Profile: {e}");
    let res = req.send().await.map_err(|e| said(e.to_string()))?;
    json_or_error(res).await.map_err(said)
}

fn rows<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v[key].as_array().into_iter().flatten()
}

async fn accounts(ctx: &Ctx, token: &str) -> Result<Value, String> {
    call(ctx.http.get(ctx.url(ACCOUNTS)).bearer_auth(token)).await
}

/// The id and name of the account the connection is signed in to.
pub async fn account(ctx: &Ctx, token: &str) -> Result<(String, String), String> {
    let all = accounts(ctx, token).await?;
    let first = rows(&all, "accounts")
        .next()
        .ok_or("This Google account manages no Business Profile.")?;
    Ok((value_str(&first["name"]), value_str(&first["accountName"])))
}

/// A name made of pairs, such as `accounts/1/locations/2`: these words, each with an id of plain letters.
fn name_ok(name: &str, words: &[&str]) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    let id = |p: &str| {
        !p.is_empty()
            && p.len() <= 300
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '='))
    };
    parts.len() == words.len() * 2
        && parts
            .chunks(2)
            .zip(words)
            .all(|(pair, word)| pair[0] == *word && id(pair[1]))
}

fn location(account: &str, l: &Value) -> Value {
    let a = &l["storefrontAddress"];
    let mut lines: Vec<String> = rows(a, "addressLines").map(value_str).collect();
    lines.push(value_str(&a["locality"]));
    lines.retain(|p| !p.is_empty());
    json!({
        "location": format!("{account}/{}", value_str(&l["name"])), "name": l["title"], "address": lines.join(", "),
        "city": a["locality"], "placeId": l["metadata"]["placeId"], "reviewLink": l["metadata"]["newReviewUri"],
    })
}

/// Every place of every account of the signed-in person.
async fn locations(ctx: &Ctx, token: &str) -> Result<Value, String> {
    let mut out = vec![];
    for a in rows(&accounts(ctx, token).await?, "accounts").take(PAGES) {
        let account = value_str(&a["name"]);
        if !name_ok(&account, &["accounts"]) {
            continue;
        }
        let mut page = String::new();
        for _ in 0..PAGES {
            let mut ask = vec![
                ("readMask", "name,title,storefrontAddress,metadata"),
                ("pageSize", "100"),
            ];
            if !page.is_empty() {
                ask.push(("pageToken", &page));
            }
            let url = ctx.url(&format!("{INFORMATION}/{account}/locations"));
            let v = call(ctx.http.get(url).bearer_auth(token).query(&ask)).await?;
            out.extend(rows(&v, "locations").map(|l| location(&account, l)));
            page = value_str(&v["nextPageToken"]);
            if page.is_empty() {
                break;
            }
        }
    }
    Ok(json!({ "locations": out }))
}

fn review(r: &Value) -> Value {
    let words = ["ONE", "TWO", "THREE", "FOUR", "FIVE"];
    let stars = words
        .iter()
        .position(|w| r["starRating"] == *w)
        .map(|n| n + 1);
    let reply = &r["reviewReply"];
    json!({
        "review": r["name"], "author": r["reviewer"]["displayName"], "stars": stars, "text": r["comment"],
        "at": r["createTime"], "changedAt": r["updateTime"],
        "reply": if reply.is_object() { json!({ "text": reply["comment"], "at": reply["updateTime"] }) } else { Value::Null },
    })
}

/// A page of the reviews of a place, the ones that changed last first.
async fn reviews(ctx: &Ctx, token: &str, args: &Value) -> Result<Value, String> {
    let place = text(args, "location");
    if !name_ok(&place, &["accounts", "locations"]) {
        return Err("Name the place like accounts/1/locations/2.".into());
    }
    let page = text(args, "pageToken");
    let mut ask = vec![("pageSize", "50"), ("orderBy", "updateTime desc")];
    if !page.is_empty() {
        ask.push(("pageToken", &page));
    }
    let url = ctx.url(&format!("{REVIEWS}/{place}/reviews"));
    let v = call(ctx.http.get(url).bearer_auth(token).query(&ask)).await?;
    Ok(json!({
        "reviews": rows(&v, "reviews").map(review).collect::<Vec<_>>(), "nextPageToken": value_str(&v["nextPageToken"]),
        "average": v["averageRating"], "total": v["totalReviewCount"],
    }))
}

/// Answers a review; an answer that was there is replaced.
async fn reply(ctx: &Ctx, token: &str, args: &Value) -> Result<Value, String> {
    let name = text(args, "review");
    if !name_ok(&name, &["accounts", "locations", "reviews"]) {
        return Err("Name the review like accounts/1/locations/2/reviews/3.".into());
    }
    let words = text(args, "text");
    if words.is_empty() || words.len() > REPLY_MAX {
        return Err("Write an answer of at most 4096 bytes.".into());
    }
    let url = ctx.url(&format!("{REVIEWS}/{name}/reply"));
    let put = ctx.http.put(url).bearer_auth(token);
    let v = call(put.json(&json!({ "comment": words }))).await?;
    Ok(json!({ "review": name, "text": v["comment"], "at": v["updateTime"] }))
}

pub async fn work(ctx: &Ctx, conn: &mut Conn, kind: &str, args: &Value) -> Result<Value, String> {
    let (token, _) = access_token(ctx, conn).await?;
    match kind {
        "googlebusiness.locations" => locations(ctx, &token).await,
        "googlebusiness.reviews" => reviews(ctx, &token, args).await,
        _ => reply(ctx, &token, args).await,
    }
}
