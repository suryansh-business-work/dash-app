//! What other portals have of a client: support tickets, website chats, invoices, payments, refunds, projects, contracts
//! and papers sent to sign. Each belongs to its own portal; the CRM keeps one line of it from that portal's events,
//! found again by the person's email address or, where a record only names the client, by the company's name.

use super::page::EACH;
use crate::leads::comms::s;
use crate::rules::{email_key, text};
use crate::store;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::auth::User;
use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use portal_engine::tenancy;
use serde_json::{Map, Value, json};

pub const TOUCHES: &str = "crm_touches";
pub const EVENTS: [&str; 8] = [
    "support.tickets.*",
    "support.chats.*",
    "finance.invoices.*",
    "finance.payments.*",
    "finance.refunds.*",
    "tracker.projects.*",
    "legal.contracts.*",
    "legal.signature-requests.*",
];

/// How a record of another portal is kept: its fields, by what the CRM calls them (empty: it has none).
struct Kind {
    /// `{portal}.{module}`, as in its events.
    of: &'static str,
    kind: &'static str,
    /// The section of its portal that lists it.
    section: &'static str,
    /// Put before the title.
    word: &'static str,
    title: [&'static str; 2],
    email: &'static str,
    name: &'static str,
    detail: &'static str,
    amount: &'static str,
    owed: &'static str,
    due: &'static str,
}

const NONE: Kind = Kind {
    of: "",
    kind: "",
    section: "",
    word: "",
    title: ["", ""],
    email: "",
    name: "",
    detail: "",
    amount: "",
    owed: "",
    due: "",
};

const KINDS: [Kind; 8] = [
    Kind {
        of: "support.tickets",
        kind: "ticket",
        section: "tickets",
        title: ["ticketNo", "subject"],
        email: "email",
        detail: "description",
        ..NONE
    },
    Kind {
        of: "support.chats",
        kind: "chat",
        section: "live-chat",
        word: "Website chat",
        title: ["chatNo", ""],
        email: "email",
        detail: "lastMessage",
        ..NONE
    },
    Kind {
        of: "finance.invoices",
        kind: "invoice",
        section: "invoices",
        word: "Invoice",
        title: ["number", ""],
        email: "customerEmail",
        name: "customer",
        detail: "reference",
        amount: "amount",
        owed: "balanceDue",
        due: "dueDate",
    },
    Kind {
        of: "finance.payments",
        kind: "payment",
        section: "payments",
        word: "Payment",
        title: ["reference", ""],
        email: "customerEmail",
        name: "customer",
        detail: "description",
        amount: "total",
        ..NONE
    },
    Kind {
        of: "finance.refunds",
        kind: "refund",
        section: "refunds",
        word: "Refund",
        title: ["reference", ""],
        email: "customerEmail",
        name: "customer",
        detail: "reason",
        amount: "amount",
        ..NONE
    },
    Kind {
        of: "tracker.projects",
        kind: "project",
        section: "projects",
        title: ["name", ""],
        name: "client",
        detail: "notes",
        due: "endDate",
        ..NONE
    },
    Kind {
        of: "legal.contracts",
        kind: "contract",
        section: "contracts",
        title: ["contractNo", "title"],
        name: "counterparty",
        detail: "description",
        amount: "value",
        due: "endDate",
        ..NONE
    },
    Kind {
        of: "legal.signature-requests",
        kind: "paper",
        section: "signature-requests",
        title: ["title", ""],
        email: "signerEmail",
        detail: "message",
        due: "expiresAt",
        ..NONE
    },
];

/// A name as it is compared.
pub fn name_key(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Keeps a line of a record of another portal that is about a person or company we could know.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some((of, what)) = ev.kind.rsplit_once('.') else {
        return Ok(());
    };
    let Some(k) = KINDS.iter().find(|k| k.of == of) else {
        return Ok(());
    };
    let (Some(id), Some(v)) = (ev.data["id"].as_str(), ev.data["values"].as_object()) else {
        return Ok(());
    };
    keep(records, ev, k, what, id, v)
        .await
        .map_err(|e| e.to_string())
}

async fn keep(
    records: &Records,
    ev: &Envelope,
    k: &Kind,
    what: &str,
    id: &str,
    v: &Map<String, Value>,
) -> Result<(), mongodb::error::Error> {
    let coll = store::coll(&records.db, TOUCHES);
    let key = doc! { "_id": format!("{}:{}:{id}", ev.org_id, k.kind) };
    let get = |field: &str| text(v, field).unwrap_or_default();
    let email = email_key(&get(k.email));
    let name = Some(name_key(&get(k.name))).filter(|n| !n.is_empty());
    let nobody = email.is_none() && name.is_none();
    // A draft is nobody's yet.
    if what == "deleted" || get("status") == "draft" || nobody {
        coll.delete_one(key).await?;
        return Ok(());
    }
    let title = [k.word, &get(k.title[0]), &get(k.title[1])]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let number = |field: &str| v.get(field).and_then(Value::as_f64);
    let set = doc! {
        "org": &ev.org_id, "kind": k.kind, "source": id, "email": email, "name": name, "title": title,
        "detail": get(k.detail), "status": get("status"), "amount": number(k.amount), "owed": number(k.owed),
        "due": get(k.due),
    };
    let first = doc! { "at": if ev.occurred_at.is_empty() { store::now_iso() } else { ev.occurred_at.clone() } };
    coll.update_one(key, doc! { "$set": set, "$setOnInsert": first })
        .upsert(true)
        .await?;
    Ok(())
}

/// The kinds `user` may read about here: tickets and chats always, the rest only with its own portal open to them.
pub async fn allowed(
    records: &Records,
    user: &User,
    org: &str,
    portals: &[String],
) -> ApiResult<Vec<&'static str>> {
    let mut out = Vec::new();
    for k in &KINDS {
        let portal = k.of.split('.').next().unwrap_or_default();
        let open = portal == "support"
            || tenancy::access(&records.db, user, portal, org, portals)
                .await?
                .is_some();
        if open {
            out.push(k.kind);
        }
    }
    Ok(out)
}

/// One line of another portal's record, with the address of its section there.
pub struct Touch {
    pub kind: &'static str,
    pub link: String,
    pub doc: Document,
}

impl Touch {
    pub fn text(&self, key: &str) -> String {
        s(&self.doc, key)
    }

    pub fn json(&self) -> Value {
        json!({
            "kind": self.kind, "id": self.text("source"), "at": self.text("at"), "title": self.text("title"),
            "status": self.text("status"), "amount": self.doc.get_f64("amount").ok(), "owed": self.doc.get_f64("owed").ok(),
            "due": self.text("due"), "link": self.link,
        })
    }
}

/// What there is of the people with these addresses and the companies with these names, the latest first.
pub async fn of(
    records: &Records,
    org: &str,
    kinds: &[&'static str],
    people: &[String],
    names: &[String],
) -> ApiResult<Vec<Touch>> {
    let by = doc! {
        "org": org, "kind": { "$in": kinds },
        "$or": [{ "email": { "$in": people } }, { "name": { "$in": names } }],
    };
    let list: Vec<Document> = store::coll(&records.db, TOUCHES)
        .find(by)
        .sort(doc! { "at": -1 })
        .limit(EACH)
        .await?
        .try_collect()
        .await?;
    let line = |doc: Document| {
        let k = KINDS.iter().find(|k| k.kind == s(&doc, "kind"))?;
        let portal = k.of.split('.').next().unwrap_or_default();
        let link = format!("{}/o/{org}/{}", portal_url(portal), k.section);
        Some(Touch {
            kind: k.kind,
            link,
            doc,
        })
    };
    Ok(list.into_iter().filter_map(line).collect())
}
