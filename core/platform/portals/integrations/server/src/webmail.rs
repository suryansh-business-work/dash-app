//! A mailbox read by another portal's page as its owner reads it: which mailboxes there are (`webmail.accounts`), the
//! conversations of a folder or a search (`webmail.threads`), one conversation (`webmail.thread`), a file of it
//! (`webmail.file`), and what is done with a conversation: read, star, archive, bin (`webmail.change`). Nothing is
//! kept here. Gmail and Microsoft 365 only; changing needs "yes, and sort it" on the connection and its permission.

use crate::dispatch;
use crate::http::{Ctx, json_or_error};
use crate::mailbox::{self, GMAIL, GRAPH, Mail};
use crate::oauth::{access_token, value_str};
use crate::ops::text;
use crate::store::{self, Conn};
use futures::StreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::records::Records;
use reqwest::Method;
use serde_json::{Value, json};

pub const ACCOUNTS: &str = "webmail.accounts";
pub const SENDERS: &str = "webmail.senders";
pub const KINDS: [&str; 6] = [
    ACCOUNTS,
    SENDERS,
    "webmail.threads",
    "webmail.thread",
    "webmail.file",
    "webmail.change",
];
const GMAIL_THREADS: &str = "https://gmail.googleapis.com/gmail/v1/users/me/threads";
const PER_PAGE: usize = 20;
const MAX_FILE: i64 = 7 * 1024 * 1024;
const MOST_MAILS: usize = 50;
const AT_ONCE: usize = 5;

/// The mailboxes a portal may read, who connected each, and why one cannot be read now.
pub async fn accounts(records: &Records, org: &str, portal: &str) -> Result<Value, String> {
    let all: Vec<Document> = store::oldest_first(
        &records.db,
        doc! { "org": org, "provider": { "$in": ["gmail", "microsoft365"] } },
    )
    .await?;
    let shown: Vec<Value> = all
        .iter()
        .map(|d| {
            let s = |k: &str| d.get_str(k).unwrap_or_default();
            let at = |k: &str, f: &str| {
                let sub = d.get_document(k).ok();
                sub.and_then(|a| a.get_str(f).ok()).unwrap_or_default().to_owned()
            };
            let reads = at("config", mailbox::SETTING);
            let problem = if matches!(reads.as_str(), "yes" | mailbox::SORT) {
                dispatch::usable(d, portal, portal, "email").err()
            } else {
                Some("Reading incoming email is switched off for it in Integrations.".into())
            };
            json!({
                "id": s("_id"), "name": s("name"), "account": at("account", "name"), "by": s("createdBy"),
                "changes": reads == mailbox::SORT, "problem": problem,
            })
        })
        .collect();
    Ok(json!({ "accounts": shown }))
}

/// The email connections a person may send one email through: the ones that work and are shared with the asking portal
/// and with Communications, which sends it. `by` is who connected a mailbox of a person; other connections have none.
pub async fn senders(records: &Records, org: &str, portal: &str) -> Result<Value, String> {
    let all = store::oldest_first(&records.db, doc! { "org": org, "slot": "email" }).await?;
    let works = |d: &&Document| {
        [portal, "communications"]
            .iter()
            .all(|p| dispatch::usable(d, p, p, "email").is_ok())
    };
    let shown: Vec<Value> = all
        .iter()
        .filter(works)
        .map(|d| {
            let s = |k: &str| d.get_str(k).unwrap_or_default();
            let account = d.get_document("account").ok();
            let account = account.and_then(|a| a.get_str("name").ok());
            let personal = ["gmail", "microsoft365"].contains(&s("provider"));
            json!({
                "id": s("_id"), "name": s("name"), "account": account.unwrap_or_default(),
                "by": personal.then(|| s("createdBy")), "isDefault": d.get_bool("isDefault").unwrap_or(false),
            })
        })
        .collect();
    Ok(json!({ "senders": shown }))
}

struct Post<'a> {
    ctx: &'a Ctx,
    token: String,
    google: bool,
}

fn clean_id(id: &str) -> Result<&str, String> {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '=');
    if (1..=400).contains(&id.len()) && id.chars().all(ok) {
        Ok(id)
    } else {
        Err("This is not a mail of the mailbox.".into())
    }
}

/// How Gmail finds a folder.
fn gmail_folder(folder: &str) -> Option<&'static str> {
    Some(match folder {
        "inbox" => "in:inbox",
        "sent" => "in:sent",
        "starred" => "is:starred -in:trash",
        "archive" => "-in:inbox -in:sent -in:drafts -in:trash -in:spam",
        "bin" => "in:trash",
        "all" => "-in:drafts -in:spam",
        _ => return None,
    })
}

/// Where Graph keeps a folder's mails.
fn graph_folder(folder: &str) -> Option<&'static str> {
    Some(match folder {
        "inbox" => "/mailFolders/inbox/messages",
        "sent" => "/mailFolders/sentitems/messages",
        "archive" => "/mailFolders/archive/messages",
        "bin" => "/mailFolders/deleteditems/messages",
        "all" | "starred" => "/messages",
        _ => return None,
    })
}

fn labelled(v: &Value, label: &str) -> bool {
    v["labelIds"]
        .as_array()
        .is_some_and(|l| l.contains(&json!(label)))
}

impl Post<'_> {
    async fn call(
        &self,
        method: Method,
        url: &str,
        query: &[(&str, String)],
        body: Option<Value>,
    ) -> Result<Value, String> {
        let mut r = self
            .ctx
            .http
            .request(method, self.ctx.url(url))
            .bearer_auth(&self.token)
            .header("Prefer", "outlook.body-content-type=\"text\"")
            .header("Prefer", "IdType=\"ImmutableId\"")
            .query(query);
        if let Some(b) = body {
            r = r.json(&b);
        }
        json_or_error(r.send().await.map_err(|e| e.to_string())?)
            .await
            .map_err(|e| match e.split(' ').next() {
                Some("401" | "403") => format!(
                    "The mailbox did not allow it. Press Authorize again in Integrations. ({e})"
                ),
                _ => e,
            })
    }

    async fn get(&self, url: &str, query: &[(&str, String)]) -> Result<Value, String> {
        self.call(Method::GET, url, query, None).await
    }

    /* ------------------------------- the lists ------------------------------- */

    async fn threads(&self, folder: &str, search: &str, next: &str) -> Result<Value, String> {
        if self.google {
            let within = gmail_folder(folder).ok_or("There is no such folder.")?;
            let mut query = vec![
                ("q", format!("{within} {search}").trim().to_owned()),
                ("maxResults", PER_PAGE.to_string()),
                ("includeSpamTrash", (folder == "bin").to_string()),
            ];
            if !next.is_empty() {
                query.push(("pageToken", next.to_owned()));
            }
            let v = self.get(GMAIL_THREADS, &query).await?;
            let ids = v["threads"].as_array().cloned().unwrap_or_default();
            let ids: Vec<String> = ids.iter().map(|t| value_str(&t["id"])).collect();
            let rows: Vec<Result<Value, String>> = futures::stream::iter(ids)
                .map(|id| async move {
                    let mut query = vec![("format", "metadata".to_owned())];
                    query.extend(
                        ["From", "To", "Subject"].map(|h| ("metadataHeaders", h.to_owned())),
                    );
                    let v = self.get(&format!("{GMAIL_THREADS}/{id}"), &query).await?;
                    Ok(gmail_row(&v))
                })
                .buffered(AT_ONCE)
                .collect()
                .await;
            let items = rows.into_iter().collect::<Result<Vec<Value>, String>>()?;
            return Ok(json!({ "items": items, "next": value_str(&v["nextPageToken"]) }));
        }
        let path = graph_folder(folder).ok_or("There is no such folder.")?;
        let skip: usize = next.parse().unwrap_or(0);
        let most = PER_PAGE * 2;
        let mut query = vec![
            ("$select", "id,conversationId,subject,bodyPreview,from,toRecipients,receivedDateTime,isRead,isDraft,flag,hasAttachments".to_owned()),
            ("$top", most.to_string()),
        ];
        // Graph sorts neither a search nor a filter on the flag, and cannot search and filter together.
        if !search.is_empty() {
            query.push((
                "$search",
                format!("\"{}\"", search.replace(['"', '\\'], " ")),
            ));
        } else if folder == "starred" {
            query.push(("$filter", "flag/flagStatus eq 'flagged'".to_owned()));
        } else {
            query.push(("$orderby", "receivedDateTime desc".to_owned()));
        }
        if skip > 0 {
            query.push(("$skip", skip.to_string()));
        }
        let v = self.get(&format!("{GRAPH}{path}"), &query).await?;
        let mails = v["value"].as_array().cloned().unwrap_or_default();
        let more = !value_str(&v["@odata.nextLink"]).is_empty();
        let next = if more {
            (skip + mails.len()).to_string()
        } else {
            String::new()
        };
        let starred = folder == "starred";
        Ok(json!({ "items": graph_rows(&mails, starred), "next": next }))
    }

    /// The mails of one conversation as the provider gives them, oldest first.
    async fn mails(&self, id: &str) -> Result<Vec<Value>, String> {
        let id = clean_id(id)?;
        if self.google {
            let v = self
                .get(
                    &format!("{GMAIL_THREADS}/{id}"),
                    &[("format", "full".into())],
                )
                .await?;
            let all = v["messages"].as_array().cloned().unwrap_or_default();
            return Ok(all.into_iter().filter(|m| !labelled(m, "DRAFT")).collect());
        }
        let query = [
            ("$filter", format!("conversationId eq '{id}'")),
            ("$top", MOST_MAILS.to_string()),
            ("$select", "id,conversationId,subject,body,from,toRecipients,ccRecipients,replyTo,receivedDateTime,isRead,isDraft,flag,hasAttachments,internetMessageId,parentFolderId".to_owned()),
        ];
        let v = self.get(&format!("{GRAPH}/messages"), &query).await?;
        let mut all = v["value"].as_array().cloned().unwrap_or_default();
        all.retain(|m| m["isDraft"] != true);
        all.sort_by_key(|m| value_str(&m["receivedDateTime"]));
        Ok(all)
    }

    async fn thread(&self, id: &str) -> Result<Value, String> {
        let mails = self.mails(id).await?;
        let first = mails
            .first()
            .ok_or("This conversation is no longer in the mailbox.")?;
        let subject = if self.google {
            mailbox::header(&first["payload"]["headers"], "Subject")
        } else {
            value_str(&first["subject"])
        };
        let mut shown = Vec::new();
        for m in mails.iter().rev().take(MOST_MAILS).rev() {
            let mid = value_str(&m["id"]);
            let (mail, files, unread, starred) = if self.google {
                let mut parts = Vec::new();
                mailbox::parts(&m["payload"], &mut parts);
                let files = parts
                    .iter()
                    .filter(|p| !value_str(&p["filename"]).is_empty());
                let files = files.map(|p| {
                    file(
                        &value_str(&p["body"]["attachmentId"]),
                        &p["filename"],
                        &p["mimeType"],
                        &p["body"]["size"],
                    )
                });
                (
                    mailbox::gmail_mail(m),
                    files.collect(),
                    labelled(m, "UNREAD"),
                    labelled(m, "STARRED"),
                )
            } else {
                let files: Vec<Value> = if m["hasAttachments"] == true {
                    let url = format!("{GRAPH}/messages/{mid}/attachments");
                    let v = self
                        .get(&url, &[("$select", "id,name,contentType,size".into())])
                        .await?;
                    let list = v["value"].as_array().cloned().unwrap_or_default();
                    list.iter()
                        .map(|f| {
                            file(
                                &value_str(&f["id"]),
                                &f["name"],
                                &f["contentType"],
                                &f["size"],
                            )
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                (
                    mailbox::from_graph(m, &Value::Null),
                    files,
                    m["isRead"] == false,
                    m["flag"]["flagStatus"] == "flagged",
                )
            };
            // A mail nobody is named on (a note, a broken one) has nothing to show.
            if let Some(mail) = mail {
                shown.push(view(&mid, &mail, files, unread, starred));
            }
        }
        Ok(json!({ "id": id, "subject": subject, "messages": shown }))
    }

    async fn file(&self, mail: &str, id: &str) -> Result<Value, String> {
        let (mail, id) = (clean_id(mail)?, clean_id(id)?);
        let data = if self.google {
            let v = self
                .get(&format!("{GMAIL}/{mail}/attachments/{id}"), &[])
                .await?;
            if v["size"].as_i64().unwrap_or(0) > MAX_FILE {
                return Err(TOO_LARGE.into());
            }
            // Gmail writes base64 for addresses.
            value_str(&v["data"]).replace('-', "+").replace('_', "/")
        } else {
            let url = format!("{GRAPH}/messages/{mail}/attachments/{id}");
            let about = self.get(&url, &[("$select", "size".into())]).await?;
            if about["size"].as_i64().unwrap_or(0) > MAX_FILE {
                return Err(TOO_LARGE.into());
            }
            value_str(&self.get(&url, &[]).await?["contentBytes"])
        };
        if data.is_empty() {
            return Err("This file cannot be opened here.".into());
        }
        Ok(json!({ "data": data }))
    }

    /* ------------------------------- the changes ------------------------------ */

    async fn change(&self, id: &str, what: &str) -> Result<Value, String> {
        let id = clean_id(id)?;
        if self.google {
            if what == "bin" || what == "restore" {
                let act = if what == "bin" { "trash" } else { "untrash" };
                self.call(
                    Method::POST,
                    &format!("{GMAIL_THREADS}/{id}/{act}"),
                    &[],
                    Some(json!({})),
                )
                .await?;
                if what == "bin" {
                    return Ok(json!({ "ok": true }));
                }
            }
            let (add, remove): (&[&str], &[&str]) = match what {
                "read" => (&[], &["UNREAD"]),
                "unread" => (&["UNREAD"], &[]),
                "unstar" => (&[], &["STARRED"]),
                "archive" => (&[], &["INBOX"]),
                "inbox" | "restore" => (&["INBOX"], &[]),
                "star" => {
                    // A star is on a mail: the newest one, as Gmail does it.
                    let mails = self.mails(id).await?;
                    let last = mails
                        .last()
                        .map(|m| value_str(&m["id"]))
                        .unwrap_or_default();
                    let body = json!({ "addLabelIds": ["STARRED"] });
                    self.call(
                        Method::POST,
                        &format!("{GMAIL}/{}/modify", clean_id(&last)?),
                        &[],
                        Some(body),
                    )
                    .await?;
                    return Ok(json!({ "ok": true }));
                }
                _ => return Err(NO_CHANGE.into()),
            };
            let body = json!({ "addLabelIds": add, "removeLabelIds": remove });
            self.call(
                Method::POST,
                &format!("{GMAIL_THREADS}/{id}/modify"),
                &[],
                Some(body),
            )
            .await?;
            return Ok(json!({ "ok": true }));
        }
        let mails = self.mails(id).await?;
        let own = self
            .get(
                &format!("{GRAPH}/mailFolders/sentitems"),
                &[("$select", "id".into())],
            )
            .await?;
        for (i, m) in mails.iter().enumerate() {
            let url = format!("{GRAPH}/messages/{}", value_str(&m["id"]));
            let (path, method, body) = match what {
                "read" | "unread" => ("", Method::PATCH, json!({ "isRead": what == "read" })),
                "star" if i + 1 < mails.len() => continue,
                "star" => (
                    "",
                    Method::PATCH,
                    json!({ "flag": { "flagStatus": "flagged" } }),
                ),
                "unstar" => (
                    "",
                    Method::PATCH,
                    json!({ "flag": { "flagStatus": "notFlagged" } }),
                ),
                // What was sent stays with the sent mails, unless it is thrown away.
                "archive" | "inbox" | "restore" if m["parentFolderId"] == own["id"] => continue,
                "archive" => ("/move", Method::POST, json!({ "destinationId": "archive" })),
                "inbox" | "restore" => ("/move", Method::POST, json!({ "destinationId": "inbox" })),
                "bin" => (
                    "/move",
                    Method::POST,
                    json!({ "destinationId": "deleteditems" }),
                ),
                _ => return Err(NO_CHANGE.into()),
            };
            self.call(method, &format!("{url}{path}"), &[], Some(body))
                .await?;
        }
        Ok(json!({ "ok": true }))
    }
}

const TOO_LARGE: &str = "This file is larger than 7 MB: open it in the mailbox.";
const NO_CHANGE: &str = "There is no such change.";

fn file(id: &str, name: &Value, kind: &Value, size: &Value) -> Value {
    json!({ "id": id, "name": value_str(name), "type": value_str(kind), "size": size.as_i64().unwrap_or(0) })
}

fn view(id: &str, m: &Mail, files: Vec<Value>, unread: bool, starred: bool) -> Value {
    json!({
        "id": id, "from": { "name": m.from.0, "address": m.from.1 }, "to": m.to, "cc": m.cc, "at": m.at,
        "text": crate::http::truncate(&m.text, 50_000), "unread": unread, "starred": starred, "files": files,
    })
}

/// One line of the list from a Gmail conversation's headers.
fn gmail_row(v: &Value) -> Value {
    let mails = v["messages"].as_array().cloned().unwrap_or_default();
    let of = |m: &Value, h: &str| mailbox::header(&m["payload"]["headers"], h);
    let last = mails.last().cloned().unwrap_or_default();
    let mut people: Vec<String> = Vec::new();
    for m in &mails {
        let who = if labelled(m, "SENT") {
            of(m, "To")
        } else {
            of(m, "From")
        };
        for (name, address) in mailbox::people(&who) {
            let word = if name.is_empty() { address } else { name };
            if !people.contains(&word) {
                people.push(word);
            }
        }
    }
    json!({
        "id": v["id"], "subject": mails.first().map(|m| of(m, "Subject")), "people": people, "count": mails.len(),
        "snippet": mailbox::words(&value_str(&last["snippet"])), "at": value_str(&last["internalDate"]).parse::<i64>().ok(),
        "unread": mails.iter().any(|m| labelled(m, "UNREAD")), "starred": mails.iter().any(|m| labelled(m, "STARRED")),
    })
}

/// Lines from Graph's mails, one for each conversation, newest first as they came.
fn graph_rows(mails: &[Value], newest_first: bool) -> Vec<Value> {
    let mut rows: Vec<Value> = Vec::new();
    for m in mails.iter().filter(|m| m["isDraft"] != true) {
        let person = &m["from"]["emailAddress"];
        let word = Some(value_str(&person["name"])).filter(|n| !n.is_empty());
        let word = word.unwrap_or_else(|| value_str(&person["address"]));
        let (unread, starred) = (m["isRead"] == false, m["flag"]["flagStatus"] == "flagged");
        if let Some(r) = rows.iter_mut().find(|r| r["id"] == m["conversationId"]) {
            r["count"] = json!(r["count"].as_i64().unwrap_or(0) + 1);
            r["unread"] = json!(unread || r["unread"] == true);
            r["starred"] = json!(starred || r["starred"] == true);
            if let Some(p) = r["people"]
                .as_array_mut()
                .filter(|p| !p.contains(&json!(word)))
            {
                p.push(json!(word));
            }
            continue;
        }
        let at = mongodb::bson::DateTime::parse_rfc3339_str(value_str(&m["receivedDateTime"]));
        rows.push(json!({
            "id": m["conversationId"], "subject": m["subject"], "people": [word], "count": 1, "snippet": m["bodyPreview"],
            "at": at.ok().map(mongodb::bson::DateTime::timestamp_millis), "unread": unread, "starred": starred,
        }));
    }
    if newest_first {
        rows.sort_by_key(|r| std::cmp::Reverse(r["at"].as_i64()));
    }
    rows
}

/// One question about a mailbox that was found already.
pub async fn work(ctx: &Ctx, conn: &mut Conn, kind: &str, args: &Value) -> Result<Value, String> {
    let google = match conn.provider.id.as_str() {
        "gmail" => true,
        "microsoft365" => false,
        _ => {
            return Err(format!(
                "{} cannot be read as a mailbox here.",
                conn.provider.name
            ));
        }
    };
    if !mailbox::on(conn) {
        return Err("Switch on reading incoming email for this mailbox in Integrations.".into());
    }
    if kind == "webmail.change" && conn.cfg(mailbox::SETTING) != mailbox::SORT {
        return Err("This mailbox may only be read. Choose \"yes, and sort it\" for it in Integrations and press Authorize again.".into());
    }
    let (token, _) = access_token(ctx, conn).await?;
    let b = Post { ctx, token, google };
    match kind {
        "webmail.threads" => {
            let search: String = text(args, "search").chars().take(200).collect();
            b.threads(&text(args, "folder"), &search, &text(args, "next"))
                .await
        }
        "webmail.thread" => b.thread(&text(args, "id")).await,
        "webmail.file" => b.file(&text(args, "mail"), &text(args, "file")).await,
        "webmail.change" => b.change(&text(args, "id"), &text(args, "what")).await,
        _ => Err("Integrations does not know this request.".into()),
    }
}
