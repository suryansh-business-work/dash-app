//! What Marketing asks to be done on a social account (`marketing.social-requests.created`): read it now, answer a
//! comment, hide or delete one, write a direct message, look up a hashtag. Each request is done once, however often
//! its event comes, and answered with `integrations.social-answers.created`.
//!
//! Nothing is tried twice: when it is not sure whether a network took a message, the answer says so and a person
//! decides.

use crate::http::{Ctx, truncate};
use crate::oauth::value_str;
use crate::pages::{author, company};
use crate::social::{MENTIONS, MESSAGES, SETTING, THREADS, form, linked, on, sent, thread, tweet};
use crate::social_read::{self as read, graph, insta};
use crate::store::{self, Conn, Status};
use crate::webhooks::expiry;
use crate::{Integrations, calls, dispatch, social_sync};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::reactions::source_ref;
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::time::Duration;

pub const REQUESTS: &str = "marketing.social-requests.created";
pub const ANSWER: &str = "integrations.social-answers.created";
/// Requests that were taken on; kept as long as what was told (`_social_seen` forgets them by itself).
const TAKEN: &str = "_social_seen";
/// Marketing tells the person after 15 minutes that nobody answered; what comes later is not sent any more.
const STALE_MS: i64 = 10 * 60_000;

struct Work {
    kind: String,
    /// The comment it is about.
    target: String,
    /// The post that comment is under.
    post: String,
    person: String,
    text: String,
    picture: String,
    tag: String,
    /// A person answers after the first day, for which Meta wants a tag and its permission.
    late: bool,
}

/// What came of it: the network's id of what was written, and what was found.
type Done = Result<(String, Value), String>;

fn allowed(conn: &Conn, kind: &str) -> Result<(), String> {
    let (setting, name) = match kind {
        "reply" if conn.provider.id == "x" => return Ok(()),
        "reply" | "hide" | "unhide" | "delete" => (SETTING, "Comment, reply and hide"),
        "message" | "private-reply" => (MESSAGES, "Direct messages"),
        "hashtag" => (MENTIONS, "Mentions and tags"),
        _ => return Ok(()),
    };
    if on(conn, setting) {
        return Ok(());
    }
    let member = conn.provider.id == "linkedin" && !company(conn);
    if member || conn.provider.field(setting).is_none() {
        return Err(format!(
            "{} does not allow this from outside: use its app.",
            conn.provider.name
        ));
    }
    Err(format!(
        "Switch on \"{name}\" in the {} connection in Integrations and press Authorize again.",
        conn.provider.name
    ))
}

async fn reply(ctx: &Ctx, conn: &mut Conn, token: &str, w: &Work) -> Done {
    let id = &w.target;
    let message = [("message", w.text.clone())];
    let v = match conn.provider.id.as_str() {
        "facebook" => form(ctx, &format!("{}/comments", graph(id)), token, &message).await?,
        "instagram" => {
            form(
                ctx,
                &format!("{}/replies", insta(conn, id)),
                token,
                &message,
            )
            .await?
        }
        "threads" => {
            let fields = [
                ("media_type", "TEXT".to_owned()),
                ("text", w.text.clone()),
                ("reply_to_id", id.clone()),
            ];
            return Ok((thread(ctx, conn, token, &fields, false).await?, Value::Null));
        }
        "youtube" => {
            let url = ctx.url("https://www.googleapis.com/youtube/v3/comments?part=snippet");
            let body = json!({ "snippet": { "parentId": id, "textOriginal": w.text } });
            sent(ctx.http.post(url).bearer_auth(token).json(&body)).await?
        }
        "linkedin" => {
            let at = crate::storage::encode(&w.post);
            let url = ctx.url(&format!(
                "https://api.linkedin.com/rest/socialActions/{at}/comments"
            ));
            let body = json!({ "actor": author(conn), "object": w.post,
                "parentComment": id, "message": { "text": w.text } });
            sent(linked(conn, ctx.http.post(url), token).json(&body)).await?
        }
        "x" => {
            let body = json!({ "text": w.text, "reply": { "in_reply_to_tweet_id": id } });
            return Ok((tweet(ctx, conn, &body).await?.reference, Value::Null));
        }
        _ => {
            return Err(format!(
                "{} takes no replies from here.",
                conn.provider.name
            ));
        }
    };
    Ok((value_str(&v["id"]), Value::Null))
}

async fn hide(ctx: &Ctx, conn: &Conn, token: &str, id: &str, hide: bool) -> Result<(), String> {
    let yes = hide.to_string();
    match conn.provider.id.as_str() {
        "facebook" => form(ctx, &graph(id), token, &[("is_hidden", yes)]).await?,
        "instagram" => form(ctx, &insta(conn, id), token, &[("hide", yes)]).await?,
        "threads" => {
            form(
                ctx,
                &format!("{THREADS}/{id}/manage_reply"),
                token,
                &[("hide", yes)],
            )
            .await?
        }
        "youtube" => {
            moderate(
                ctx,
                token,
                id,
                if hide { "heldForReview" } else { "published" },
            )
            .await?
        }
        "x" => {
            let url = ctx.url(&format!("https://api.x.com/2/tweets/{id}/hidden"));
            sent(
                ctx.http
                    .put(url)
                    .bearer_auth(token)
                    .json(&json!({ "hidden": hide })),
            )
            .await?
        }
        _ => {
            return Err(format!(
                "{} hides no comments from here.",
                conn.provider.name
            ));
        }
    };
    Ok(())
}

async fn moderate(ctx: &Ctx, token: &str, id: &str, status: &str) -> Result<Value, String> {
    let url = ctx.url("https://www.googleapis.com/youtube/v3/comments/setModerationStatus");
    let q = [("id", id), ("moderationStatus", status)];
    sent(
        ctx.http
            .post(url)
            .query(&q)
            .bearer_auth(token)
            .header("Content-Length", "0"),
    )
    .await
}

async fn remove(ctx: &Ctx, conn: &Conn, token: &str, w: &Work) -> Result<(), String> {
    let id = w.target.as_str();
    let at = match conn.provider.id.as_str() {
        "facebook" => graph(id),
        "instagram" => insta(conn, id),
        // Only who wrote a comment can delete it there; refused, nobody sees it any more.
        "youtube" => return moderate(ctx, token, id, "rejected").await.map(|_| ()),
        "linkedin" => {
            // Its comments are named "urn:li:comment:(<post>,<number>)".
            let number = id
                .trim_end_matches(')')
                .rsplit(',')
                .next()
                .unwrap_or_default();
            let at = crate::storage::encode(&w.post);
            let url = format!("https://api.linkedin.com/rest/socialActions/{at}/comments/{number}");
            let ask = ctx
                .http
                .delete(ctx.url(&url))
                .query(&[("actor", author(conn))]);
            return gone(sent(linked(conn, ask, token)).await);
        }
        _ => {
            return Err(format!(
                "{} deletes no comments from outside: hide it instead, or use its app.",
                conn.provider.name
            ));
        }
    };
    gone(sent(ctx.http.delete(ctx.url(&at)).bearer_auth(token)).await)
}

/// A comment that is not there any more counts as deleted.
fn gone(said: Result<Value, String>) -> Result<(), String> {
    match said {
        Err(e) if !e.starts_with("404 ") => Err(e),
        _ => Ok(()),
    }
}

/// A direct message: the picture first, then the words, as Meta takes one of them at a time.
async fn write(ctx: &Ctx, conn: &Conn, token: &str, w: &Work) -> Done {
    let to = if w.kind == "private-reply" {
        json!({ "comment_id": w.target })
    } else {
        json!({ "id": w.person })
    };
    let at = if conn.provider.id == "instagram" {
        insta(conn, "me")
    } else {
        graph(&conn.account("id"))
    };
    let url = ctx.url(&format!("{at}/messages"));
    let mut parts = Vec::new();
    if !w.picture.is_empty() {
        parts.push(json!({ "attachment": { "type": "image", "payload": { "url": w.picture } } }));
    }
    if !w.text.is_empty() {
        parts.push(json!({ "text": w.text }));
    }
    let mut ids = Vec::new();
    for message in parts {
        let mut body = json!({ "recipient": to, "message": message });
        if w.kind == "message" {
            body["messaging_type"] = json!(if w.late { "MESSAGE_TAG" } else { "RESPONSE" });
            if w.late {
                body["tag"] = json!("HUMAN_AGENT");
            }
        }
        match sent(ctx.http.post(&url).bearer_auth(token).json(&body)).await {
            Ok(v) => ids.push(value_str(&v["message_id"])),
            Err(e) if ids.is_empty() => return Err(e),
            Err(e) => return Err(format!("The picture went out, the text did not: {e}")),
        }
    }
    Ok((
        ids.last().cloned().unwrap_or_default(),
        json!({ "ids": ids }),
    ))
}

async fn act(ext: &Integrations, records: &Records, conn: &mut Conn, w: &Work) -> Done {
    allowed(conn, &w.kind)?;
    let token = social_sync::token(ext, records, conn).await?;
    let ctx = &ext.ctx;
    match w.kind.as_str() {
        "reply" => reply(ctx, conn, &token, w).await,
        "hide" | "unhide" => hide(ctx, conn, &token, &w.target, w.kind == "hide")
            .await
            .map(|()| (w.target.clone(), Value::Null)),
        "delete" => remove(ctx, conn, &token, w)
            .await
            .map(|()| (w.target.clone(), Value::Null)),
        "message" | "private-reply" => write(ctx, conn, &token, w).await,
        "hashtag" => {
            let posts = read::hashtag(ctx, conn, &token, &w.tag).await?;
            Ok((w.tag.clone(), json!({ "posts": posts })))
        }
        other => Err(format!("Unknown work \"{other}\".")),
    }
}

async fn run(ext: &Integrations, records: &Records, ev: &Envelope, w: &Work) -> Done {
    if dispatch::age_ms(ev) > STALE_MS {
        return Err("It waited too long and was not sent.".into());
    }
    let id = value_str(&ev.data["values"]["connection"]);
    let d: Document = store::coll(&records.db)
        .find_one(doc! { "_id": &id, "org": &ev.org_id })
        .await
        .map_err(|e| e.to_string())?
        .ok_or("This account is no longer in Integrations.")?;
    if !d.get_bool("active").unwrap_or(true)
        || d.get_str("status") != Ok(Status::Connected.as_str())
    {
        return Err("The connection of this account is switched off or not working.".into());
    }
    if w.kind == "sync" {
        let told = social_sync::one(ext, records, &ev.org_id, &id).await?;
        return Ok((String::new(), json!({ "told": told })));
    }
    let mut conn = store::open(&ext.vault, &d)?;
    let shadow = conn.clone();
    calls::logged(records, &shadow, &w.kind, act(ext, records, &mut conn, w)).await
}

pub async fn on_request(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
) -> Result<(), String> {
    let v = &ev.data["values"];
    if v["status"] != "queued" {
        return Ok(());
    }
    let source = source_ref(ev).ok_or("the event has no record id")?;
    let s = |k: &str| value_str(&v[k]).trim().to_owned();
    let taken = doc! { "_id": format!("{}|{source}", ev.org_id), "org": &ev.org_id,
    "expireAt": expiry(Duration::from_secs(30 * 86_400)) };
    match records
        .db
        .collection::<Document>(TAKEN)
        .insert_one(taken)
        .await
    {
        Err(e) if store::duplicate(&e) => return Ok(()),
        r => r.map_err(|e| e.to_string())?,
    };
    let w = Work {
        kind: s("kind"),
        target: s("target"),
        post: s("post"),
        person: s("person"),
        text: s("text"),
        picture: s("picture"),
        tag: s("tag"),
        late: v["late"] == true,
    };
    let done = run(ext, records, ev, &w).await;
    let status = if done.is_ok() { "completed" } else { "failed" };
    let (reference, more, error) = match done {
        Ok((r, m)) => (r, m, String::new()),
        Err(e) => (String::new(), Value::Null, truncate(&e, 400)),
    };
    let back = json!({ "status": status, "kind": w.kind, "connection": v["connection"], "reference": reference,
        "found": more, "error": error });
    dispatch::reply(records, ev, ANSWER, &source, &w.kind, back).await
}
