//! What the warm-up needs from the mail providers, behind a trait so that tests play the providers. Nothing here holds
//! a key: every call is a question to Integrations ([`crate::asks`]), which owns the connections, signs in and talks
//! to Gmail or to the organization's own sender. The questions, all asked as `mailbox.<name>`:
//!
//! | Question | Arguments | Answer |
//! | --- | --- | --- |
//! | `accounts` | none | the connected mailboxes (as Mail automation reads them); a Gmail one has `warmup`: `off`, `ready` or `reauthorize` |
//! | `connect` | `connection`, `warmup: true` | `{ id, url }`: the provider's sign-in page, asking for the warm-up permission at once |
//! | `add` | `like`, `name`, `warmup: true` | `{ id, url }`: the same for another Gmail mailbox |
//! | `warmup-senders` | none | `{ items: [{ id, name, address }] }`, the organization's email senders that may join |
//! | `warmup-send` | `connection`, `kind`, `from`, `to`, `subject`, `text` | `{ id }` |
//! | `warmup-find` | `connection`, `query` (Gmail search, spam and bin included) | `{ found: null or { id, threadId, labels, subject, messageId, references } }` |
//! | `warmup-rescue` | `connection`, `id`, `label` | `{}`: adds INBOX, IMPORTANT and `label` and removes SPAM, UNREAD and the four category tabs (promotions, social, updates, forums) |
//! | `warmup-read` | `connection`, `id` | `{ subject, text }` |
//! | `warmup-reply` | `connection`, `from`, `to`, `subject`, `text`, `threadId`, `inReplyTo`, `references` | `{ id }` |
//!
//! Only a Gmail mailbox whose `warmup` is `ready` may join the pool; one that is `off` or `reauthorize` is signed in
//! again from the warm-up screens (`connect`, `add`), which ask for the permission at once. An email sender has no state.
//!
//! A refusal that says the sign-in is over ("Sign in again", "authorize", `invalid_grant`) stops the mailbox with a
//! note to connect it again; any other refusal is only that mail's problem.

use super::pool::{Kind, Mailbox};
use crate::asks;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::BoxFuture;
use portal_engine::records::{Actor, Records};
use serde_json::{Value, json};
use std::collections::HashMap;

/// An account of Integrations a mailbox can be made from.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub address: String,
    /// What a Gmail mailbox may do for the warm-up: `off`, `ready` or `reauthorize`. None for an email sender.
    pub warmup: Option<String>,
}

/// Who may join the pool.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Accounts {
    pub gmail: Vec<Account>,
    pub senders: Vec<Account>,
    /// Why a list is empty when it is not for lack of connections.
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub text: String,
}

/// A mail found in a Gmail mailbox, where it was filed and how to answer it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub id: String,
    pub thread: String,
    /// The labels Gmail gave it (`INBOX`, `SPAM`, `CATEGORY_PROMOTIONS` …).
    pub labels: Vec<String>,
    pub message_id: String,
    pub references: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Original {
    pub subject: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub text: String,
    pub thread: String,
    pub in_reply_to: String,
    pub references: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Refused {
    pub message: String,
    /// The mailbox has to be signed in to again.
    pub sign_in: bool,
}

impl Refused {
    pub fn new(message: impl Into<String>) -> Self {
        let message = message.into();
        let low = message.to_lowercase();
        let sign_in = ["sign in again", "authoriz", "authoris", "invalid_grant"]
            .iter()
            .any(|w| low.contains(w));
        Refused { message, sign_in }
    }
}

pub type Done<T> = Result<T, Refused>;

pub trait Provider: Send + Sync {
    /// The mailboxes and senders of Integrations.
    fn accounts<'a>(&'a self, org: &'a str, actor: &'a Actor)
    -> BoxFuture<'a, ApiResult<Accounts>>;
    /// Sends a new mail as the mailbox; the provider's id of it.
    fn send<'a>(
        &'a self,
        org: &'a str,
        from: &'a Mailbox,
        mail: &'a Outgoing,
    ) -> BoxFuture<'a, Done<String>>;
    /// The warm-up state of each connection of Integrations (`off`, `ready`, `reauthorize`), by id; a mailbox that is
    /// not there (or is not Gmail) has none.
    fn states<'a>(
        &'a self,
        org: &'a str,
        actor: &'a Actor,
    ) -> BoxFuture<'a, ApiResult<HashMap<String, String>>> {
        Box::pin(async move {
            let all = self.accounts(org, actor).await?;
            Ok(all
                .gmail
                .iter()
                .filter_map(|a| Some((a.id.clone(), a.warmup.clone()?)))
                .collect())
        })
    }
    /// The provider's sign-in page for a connection, asking for the warm-up permission at once.
    fn sign_in<'a>(
        &'a self,
        org: &'a str,
        connection: &'a str,
        actor: &'a Actor,
    ) -> BoxFuture<'a, ApiResult<Value>>;
    /// The sign-in page of another Gmail mailbox, signed in through the app of `like`, with the warm-up permission.
    fn sign_in_new<'a>(
        &'a self,
        org: &'a str,
        like: &'a str,
        name: &'a str,
        actor: &'a Actor,
    ) -> BoxFuture<'a, ApiResult<Value>>;
    /// Looks for a mail wherever the mailbox filed it, spam included.
    fn find<'a>(
        &'a self,
        org: &'a str,
        at: &'a Mailbox,
        query: &'a str,
    ) -> BoxFuture<'a, Done<Option<Found>>>;
    /// What a person who wanted the mail does: opens it, files it under the label, marks it important.
    fn rescue<'a>(
        &'a self,
        org: &'a str,
        at: &'a Mailbox,
        id: &'a str,
        label: &'a str,
    ) -> BoxFuture<'a, Done<()>>;
    fn read<'a>(
        &'a self,
        org: &'a str,
        at: &'a Mailbox,
        id: &'a str,
    ) -> BoxFuture<'a, Done<Original>>;
    /// Answers a mail in its thread, as the mailbox.
    fn reply<'a>(
        &'a self,
        org: &'a str,
        from: &'a Mailbox,
        mail: &'a Answer,
    ) -> BoxFuture<'a, Done<String>>;
}

/// Where Gmail put a mail, by its labels.
pub fn placement_of(labels: &[String]) -> &'static str {
    let has = |l: &str| labels.iter().any(|x| x == l);
    if has("SPAM") {
        "spam"
    } else if has("CATEGORY_PROMOTIONS") {
        "promotions"
    } else if ["CATEGORY_SOCIAL", "CATEGORY_UPDATES", "CATEGORY_FORUMS"]
        .iter()
        .any(|l| has(l))
    {
        "other-tab"
    } else {
        "inbox"
    }
}

/// The real thing: questions to Integrations.
pub struct Via {
    pub records: Records,
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().trim().to_owned()
}

fn refused(e: &ApiError) -> Refused {
    Refused::new(e.message.clone())
}

/// The accounts of one list of an answer.
fn accounts_of(answer: &Value, only: &dyn Fn(&Value) -> bool) -> Vec<Account> {
    answer["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| only(a))
        .map(|a| Account {
            id: text(a, "id"),
            name: text(a, "name"),
            address: text(a, "address").to_lowercase(),
            warmup: Some(text(a, "warmup")).filter(|s| !s.is_empty()),
        })
        .filter(|a| !a.id.is_empty() && a.address.contains('@'))
        .collect()
}

impl Via {
    async fn ask(&self, org: &str, what: &str, args: Value, by: &str) -> Done<Value> {
        let actor = Actor::person(by);
        asks::ask(&self.records, org, &format!("mailbox.{what}"), args, &actor)
            .await
            .map_err(|e| refused(&e))
    }

    fn kind(m: &Mailbox) -> &'static str {
        match m.kind {
            Kind::Gmail => "gmail",
            Kind::Smtp => "smtp",
        }
    }
}

const BY: &str = "warmup@communications";

impl Provider for Via {
    fn accounts<'a>(
        &'a self,
        org: &'a str,
        actor: &'a Actor,
    ) -> BoxFuture<'a, ApiResult<Accounts>> {
        Box::pin(async move {
            let all = asks::look(&self.records, org, "mailbox.accounts", actor).await?;
            let gmail = accounts_of(&all, &|a| a["kind"] == "gmail" && a["state"] == "connected");
            let senders = asks::look(&self.records, org, "mailbox.warmup-senders", actor).await;
            Ok(match senders {
                Ok(v) => Accounts {
                    gmail,
                    senders: accounts_of(&v, &|_| true),
                    note: String::new(),
                },
                Err(e) => Accounts {
                    gmail,
                    senders: vec![],
                    note: format!("The email senders could not be read: {}", e.message),
                },
            })
        })
    }

    fn states<'a>(
        &'a self,
        org: &'a str,
        actor: &'a Actor,
    ) -> BoxFuture<'a, ApiResult<HashMap<String, String>>> {
        Box::pin(async move {
            let all = asks::look(&self.records, org, "mailbox.accounts", actor).await?;
            let gmail = accounts_of(&all, &|a| a["kind"] == "gmail" && a["state"] == "connected");
            Ok(gmail
                .into_iter()
                .filter_map(|a| Some((a.id, a.warmup?)))
                .collect())
        })
    }

    fn sign_in<'a>(
        &'a self,
        org: &'a str,
        connection: &'a str,
        actor: &'a Actor,
    ) -> BoxFuture<'a, ApiResult<Value>> {
        Box::pin(async move {
            let args = json!({ "connection": connection, "warmup": true });
            asks::ask(&self.records, org, "mailbox.connect", args, actor).await
        })
    }

    fn sign_in_new<'a>(
        &'a self,
        org: &'a str,
        like: &'a str,
        name: &'a str,
        actor: &'a Actor,
    ) -> BoxFuture<'a, ApiResult<Value>> {
        Box::pin(async move {
            let args = json!({ "like": like, "name": name, "warmup": true });
            asks::ask(&self.records, org, "mailbox.add", args, actor).await
        })
    }

    fn send<'a>(
        &'a self,
        org: &'a str,
        from: &'a Mailbox,
        mail: &'a Outgoing,
    ) -> BoxFuture<'a, Done<String>> {
        Box::pin(async move {
            let args = json!({ "connection": from.connection, "kind": Self::kind(from), "from": mail.from, "to": mail.to,
                "subject": mail.subject, "text": mail.text });
            Ok(text(&self.ask(org, "warmup-send", args, BY).await?, "id"))
        })
    }

    fn find<'a>(
        &'a self,
        org: &'a str,
        at: &'a Mailbox,
        query: &'a str,
    ) -> BoxFuture<'a, Done<Option<Found>>> {
        Box::pin(async move {
            let args = json!({ "connection": at.connection, "query": query });
            let answer = self.ask(org, "warmup-find", args, BY).await?;
            let f = &answer["found"];
            if !f.is_object() {
                return Ok(None);
            }
            Ok(Some(Found {
                id: text(f, "id"),
                thread: text(f, "threadId"),
                labels: f["labels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|l| l.as_str().map(str::to_owned))
                    .collect(),
                message_id: text(f, "messageId"),
                references: text(f, "references"),
            }))
        })
    }

    fn rescue<'a>(
        &'a self,
        org: &'a str,
        at: &'a Mailbox,
        id: &'a str,
        label: &'a str,
    ) -> BoxFuture<'a, Done<()>> {
        Box::pin(async move {
            let args = json!({ "connection": at.connection, "id": id, "label": label });
            self.ask(org, "warmup-rescue", args, BY).await.map(|_| ())
        })
    }

    fn read<'a>(
        &'a self,
        org: &'a str,
        at: &'a Mailbox,
        id: &'a str,
    ) -> BoxFuture<'a, Done<Original>> {
        Box::pin(async move {
            let args = json!({ "connection": at.connection, "id": id });
            let a = self.ask(org, "warmup-read", args, BY).await?;
            Ok(Original {
                subject: text(&a, "subject"),
                text: text(&a, "text"),
            })
        })
    }

    fn reply<'a>(
        &'a self,
        org: &'a str,
        from: &'a Mailbox,
        mail: &'a Answer,
    ) -> BoxFuture<'a, Done<String>> {
        Box::pin(async move {
            let args = json!({ "connection": from.connection, "from": mail.from, "to": mail.to, "subject": mail.subject,
                "text": mail.text, "threadId": mail.thread, "inReplyTo": mail.in_reply_to, "references": mail.references });
            Ok(text(&self.ask(org, "warmup-reply", args, BY).await?, "id"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn gmail_labels_tell_where_a_mail_landed() {
        assert_eq!(placement_of(&labels(&["INBOX", "UNREAD"])), "inbox");
        assert_eq!(placement_of(&labels(&[])), "inbox");
        assert_eq!(placement_of(&labels(&["SPAM"])), "spam");
        assert_eq!(placement_of(&labels(&["INBOX", "SPAM"])), "spam");
        assert_eq!(
            placement_of(&labels(&["CATEGORY_PROMOTIONS", "INBOX"])),
            "promotions"
        );
        for tab in ["CATEGORY_SOCIAL", "CATEGORY_UPDATES", "CATEGORY_FORUMS"] {
            assert_eq!(placement_of(&labels(&[tab])), "other-tab");
        }
    }

    #[test]
    fn a_refusal_about_the_sign_in_stops_the_mailbox() {
        for why in [
            "Sign in again to use it.",
            "Press Authorize",
            "400 invalid_grant",
            "needs AUTHORISATION",
        ] {
            assert!(Refused::new(why).sign_in, "{why}");
        }
        assert!(!Refused::new("Gmail is busy").sign_in);
    }

    #[test]
    fn accounts_without_an_address_or_id_are_left_out() {
        let v = json!({ "items": [
            { "id": "a", "name": "A", "address": "Asha@X.com", "kind": "gmail", "state": "connected" },
            { "id": "b", "name": "B", "address": "", "kind": "gmail", "state": "connected" },
            { "id": "", "name": "C", "address": "c@x.com", "kind": "gmail", "state": "connected" },
            { "id": "d", "name": "D", "address": "d@x.com", "kind": "microsoft365", "state": "connected" },
            { "id": "e", "name": "E", "address": "e@x.com", "kind": "gmail", "state": "error" },
        ] });
        let got = accounts_of(&v, &|a| a["kind"] == "gmail" && a["state"] == "connected");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].address, "asha@x.com");
        assert!(accounts_of(&json!({}), &|_| true).is_empty());
    }
}
