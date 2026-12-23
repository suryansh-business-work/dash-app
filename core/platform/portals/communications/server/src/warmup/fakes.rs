//! Test doubles for the providers and the name system, and the place a test puts them so that the code under test finds
//! them in the place of the real ones. A fake provider keeps every mail it is asked to send and finds it again for the
//! receiver, with the labels the test chose, so that a whole round can be played.

use super::Stack;
use super::domain::Dns;
use super::pool::Mailbox;
use super::provider::{Accounts, Answer, Done, Found, Original, Outgoing, Provider, Refused};
use portal_engine::error::ApiResult;
use portal_engine::extension::BoxFuture;
use portal_engine::records::{Actor, Records};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

type Registry = Mutex<HashMap<String, (Arc<Fake>, Arc<FakeDns>)>>;

fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(Mutex::default)
}

/// Puts a fake provider and a fake name system in the place of the real ones for this test's database.
pub fn install(records: &Records) -> (Arc<Fake>, Arc<FakeDns>) {
    let pair = (Arc::new(Fake::default()), Arc::new(FakeDns::default()));
    registry()
        .lock()
        .unwrap()
        .insert(records.db.name().to_owned(), pair.clone());
    pair
}

pub fn installed(records: &Records) -> Option<Stack> {
    let found = registry().lock().unwrap().get(records.db.name()).cloned()?;
    Some(Stack {
        provider: found.0,
        dns: found.1,
    })
}

/// A mail the fake provider holds.
#[derive(Debug, Clone)]
pub struct Stored {
    pub id: String,
    pub from: String,
    pub to: String,
    pub subject: String,
    pub text: String,
    pub reply: bool,
}

#[derive(Default)]
pub struct Fake {
    pub accounts: Mutex<Accounts>,
    pub mail: Mutex<Vec<Stored>>,
    /// Labels the mail of a receiver (by address) gets; INBOX when nothing is set.
    pub labels: Mutex<HashMap<String, Vec<String>>>,
    /// Receivers (by address) that never get anything.
    pub lost: Mutex<HashSet<String>>,
    /// What is filed: (mailbox address, mail id, label).
    pub filed: Mutex<Vec<(String, String, String)>>,
    /// The sign-in pages asked for: (connection or `like`, name; empty for an existing connection).
    pub signed_in: Mutex<Vec<(String, String)>>,
    pub send_fails: Mutex<Option<String>>,
    pub find_fails: Mutex<Option<String>>,
    pub rescue_fails: Mutex<Option<String>>,
    pub read_fails: Mutex<Option<String>>,
    pub reply_fails: Mutex<Option<String>>,
}

impl Fake {
    pub fn set_accounts(&self, gmail: &[(&str, &str)], senders: &[(&str, &str)]) {
        let list = |l: &[(&str, &str)]| {
            l.iter()
                .map(|(id, address)| super::provider::Account {
                    id: (*id).to_owned(),
                    name: (*address).to_owned(),
                    address: (*address).to_owned(),
                    warmup: None,
                })
                .collect::<Vec<_>>()
        };
        let mut gmail = list(gmail);
        for a in &mut gmail {
            a.warmup = Some("ready".to_owned());
        }
        *self.accounts.lock().unwrap() = Accounts {
            gmail,
            senders: list(senders),
            note: String::new(),
        };
    }

    /// What a Gmail mailbox may do for the warm-up: off, ready or reauthorize.
    pub fn set_warmup(&self, id: &str, state: &str) {
        for a in &mut self.accounts.lock().unwrap().gmail {
            if a.id == id {
                a.warmup = Some(state.to_owned());
            }
        }
    }

    pub fn label(&self, address: &str, labels: &[&str]) {
        let labels = labels.iter().map(|l| (*l).to_owned()).collect();
        self.labels
            .lock()
            .unwrap()
            .insert(address.to_owned(), labels);
    }

    pub fn mails(&self) -> Vec<Stored> {
        self.mail.lock().unwrap().clone()
    }

    fn broken(slot: &Mutex<Option<String>>) -> Done<()> {
        match slot.lock().unwrap().clone() {
            Some(why) => Err(Refused::new(why)),
            None => Ok(()),
        }
    }

    fn keep(&self, from: &str, to: &str, subject: &str, text: &str, reply: bool) -> String {
        let mut mail = self.mail.lock().unwrap();
        let id = format!("m{}", mail.len() + 1);
        mail.push(Stored {
            id: id.clone(),
            from: from.to_owned(),
            to: to.to_owned(),
            subject: subject.to_owned(),
            text: text.to_owned(),
            reply,
        });
        id
    }
}

impl Provider for Fake {
    fn accounts<'a>(&'a self, _: &'a str, _: &'a Actor) -> BoxFuture<'a, ApiResult<Accounts>> {
        Box::pin(async move { Ok(self.accounts.lock().unwrap().clone()) })
    }

    fn sign_in<'a>(
        &'a self,
        _: &'a str,
        connection: &'a str,
        _: &'a Actor,
    ) -> BoxFuture<'a, ApiResult<serde_json::Value>> {
        Box::pin(async move {
            let mut seen = self.signed_in.lock().unwrap();
            seen.push((connection.to_owned(), String::new()));
            Ok(
                serde_json::json!({ "id": connection, "url": "https://accounts.google.com/authorize" }),
            )
        })
    }

    fn sign_in_new<'a>(
        &'a self,
        _: &'a str,
        like: &'a str,
        name: &'a str,
        _: &'a Actor,
    ) -> BoxFuture<'a, ApiResult<serde_json::Value>> {
        Box::pin(async move {
            let mut seen = self.signed_in.lock().unwrap();
            seen.push((like.to_owned(), name.to_owned()));
            Ok(serde_json::json!({ "id": "new-1", "url": "https://accounts.google.com/authorize" }))
        })
    }

    fn send<'a>(
        &'a self,
        _: &'a str,
        _: &'a Mailbox,
        mail: &'a Outgoing,
    ) -> BoxFuture<'a, Done<String>> {
        Box::pin(async move {
            Self::broken(&self.send_fails)?;
            Ok(self.keep(&mail.from, &mail.to, &mail.subject, &mail.text, false))
        })
    }

    fn find<'a>(
        &'a self,
        _: &'a str,
        at: &'a Mailbox,
        query: &'a str,
    ) -> BoxFuture<'a, Done<Option<Found>>> {
        Box::pin(async move {
            Self::broken(&self.find_fails)?;
            if self.lost.lock().unwrap().contains(&at.email) {
                return Ok(None);
            }
            let phrase = query.trim_matches('"').to_owned();
            let labels = self
                .labels
                .lock()
                .unwrap()
                .get(&at.email)
                .cloned()
                .unwrap_or_else(|| vec!["INBOX".to_owned()]);
            let found = self
                .mail
                .lock()
                .unwrap()
                .iter()
                .find(|m| m.to == at.email && m.text.contains(&phrase))
                .map(|m| Found {
                    id: m.id.clone(),
                    thread: format!("t-{}", m.id),
                    labels,
                    message_id: format!("<{}@fake>", m.id),
                    references: String::new(),
                });
            Ok(found)
        })
    }

    fn rescue<'a>(
        &'a self,
        _: &'a str,
        at: &'a Mailbox,
        id: &'a str,
        label: &'a str,
    ) -> BoxFuture<'a, Done<()>> {
        Box::pin(async move {
            Self::broken(&self.rescue_fails)?;
            self.filed
                .lock()
                .unwrap()
                .push((at.email.clone(), id.to_owned(), label.to_owned()));
            Ok(())
        })
    }

    fn read<'a>(
        &'a self,
        _: &'a str,
        _: &'a Mailbox,
        id: &'a str,
    ) -> BoxFuture<'a, Done<Original>> {
        Box::pin(async move {
            Self::broken(&self.read_fails)?;
            let mail = self
                .mail
                .lock()
                .unwrap()
                .iter()
                .find(|m| m.id == id)
                .cloned();
            mail.map(|m| Original {
                subject: m.subject,
                text: m.text,
            })
            .ok_or_else(|| Refused::new("No such mail."))
        })
    }

    fn reply<'a>(
        &'a self,
        _: &'a str,
        _: &'a Mailbox,
        mail: &'a Answer,
    ) -> BoxFuture<'a, Done<String>> {
        Box::pin(async move {
            Self::broken(&self.reply_fails)?;
            Ok(self.keep(&mail.from, &mail.to, &mail.subject, &mail.text, true))
        })
    }
}

/// A name system that answers from tables.
#[derive(Default)]
pub struct FakeDns {
    pub txt: Mutex<HashMap<String, Vec<String>>>,
    pub mx: Mutex<HashMap<String, Vec<String>>>,
    pub a: Mutex<HashMap<String, Vec<String>>>,
    /// Names whose lookups break.
    pub broken: Mutex<HashSet<String>>,
}

impl FakeDns {
    pub fn set_txt(&self, name: &str, value: &str) {
        self.txt
            .lock()
            .unwrap()
            .entry(name.to_owned())
            .or_default()
            .push(value.to_owned());
    }

    pub fn set_mx(&self, name: &str, host: &str) {
        self.mx
            .lock()
            .unwrap()
            .entry(name.to_owned())
            .or_default()
            .push(host.to_owned());
    }

    pub fn set_a(&self, name: &str, address: &str) {
        self.a
            .lock()
            .unwrap()
            .entry(name.to_owned())
            .or_default()
            .push(address.to_owned());
    }

    /// A domain with SPF, DKIM, DMARC and a mail server.
    pub fn healthy(&self, domain: &str) {
        self.set_txt(domain, "v=spf1 include:_spf.google.com ~all");
        self.set_txt(
            &format!("google._domainkey.{domain}"),
            "v=DKIM1; k=rsa; p=MIIB",
        );
        self.set_txt(&format!("_dmarc.{domain}"), "v=DMARC1; p=reject");
        self.set_mx(domain, "aspmx.l.google.com");
    }

    fn table(
        &self,
        table: &Mutex<HashMap<String, Vec<String>>>,
        name: &str,
    ) -> Result<Vec<String>, String> {
        if self.broken.lock().unwrap().contains(name) {
            return Err("lookup failed".to_owned());
        }
        Ok(table.lock().unwrap().get(name).cloned().unwrap_or_default())
    }
}

impl Dns for FakeDns {
    fn txt<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Vec<String>, String>> {
        Box::pin(async move { self.table(&self.txt, name) })
    }

    fn mx<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Vec<String>, String>> {
        Box::pin(async move { self.table(&self.mx, name) })
    }

    fn a<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Vec<String>, String>> {
        Box::pin(async move { self.table(&self.a, name) })
    }
}
