//! What other portals told about single records, as far as the department dashboards need it: a few named fields of a
//! few modules, the newest telling of each. Daily counters (activity.rs) cannot say how long a reply took, who
//! answered or how often a payment was retried; these can. A field its portal calls private is never kept, and where a
//! person only has to be told apart from another, a hash is kept instead of their address.

use crate::period::{DAY_MS, parse_instant};
use crate::store::{self, ms};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;

pub const FACTS: &str = "_facts";
/// Things that happen once (a payment, a ticket) are kept this long after they last changed.
const KEEP_DAYS: i64 = 1095;

pub const PAYMENTS: &str = "finance.payments";
pub const RETRIES: &str = "finance.failed-payments";
pub const PAYOUTS: &str = "finance.payouts";
pub const WITHDRAWALS: &str = "finance.withdrawals";
pub const TICKETS: &str = "support.tickets";
pub const EMPLOYEES: &str = "hr.employees";
pub const STAFF_TARGETS: &str = "hr.targets";
pub const POLICIES: &str = "legal.policies";
pub const ACCEPTANCES: &str = "legal.acceptances";
pub const FORMS: &str = "website.submissions";
pub const LINKS: &str = "marketing.links";
pub const COUPONS: &str = "marketing.coupons";
pub const ORDERS: &str = "ecomm.orders";
pub const CUSTOMERS: &str = "ecomm.customers";
pub const REFUNDS: &str = "finance.refunds";
pub const MESSAGES: &str = "communications.messages";
pub const CAMPAIGNS: &str = "marketing.campaigns";
pub const RECIPIENTS: &str = "marketing.campaign-recipients";
pub const CONTENT: &str = "marketing.content";
pub const POSTS: &str = "marketing.posts";
pub const MANUAL_RUNS: &str = "tests.manual-runs";
pub const TEST_RUNS: &str = "tests.test-runs";
pub const TEST_PROJECTS: &str = "tests.projects";
pub const STRESS_RUNS: &str = "tests.stress-runs";
pub const ACCOUNTS: &str = "marketing.channels";
pub const ERRORS: &str = "tech.error-groups";
pub const LOGIN_CHECKS: &str = "tech.login-verifications";
pub const DELETIONS: &str = "tech.deletion-requests";
/// Files of every portal; not a module, so it is told by [`dept_files`](crate::dept_files).
pub const FILES: &str = "uploads.files";

struct Kind {
    of: &'static str,
    /// With a `+` before its name only whether a field is filled in is kept, under that name.
    fields: &'static [&'static str],
    /// Whose record it is, kept as a hash.
    person: Option<&'static str>,
    /// Its portal shows it to dashapp's platform team only, and so does Analytics (technical.rs). Without this a record
    /// of that sort is not kept.
    team: bool,
    /// It happens once, so it goes when it is old. An employee or a policy stays until its portal deletes it.
    happens: bool,
}

const fn once(of: &'static str, fields: &'static [&'static str]) -> Kind {
    Kind {
        of,
        fields,
        person: None,
        team: false,
        happens: true,
    }
}

const fn for_team(of: &'static str, fields: &'static [&'static str]) -> Kind {
    Kind {
        team: true,
        ..once(of, fields)
    }
}

const fn stays(
    of: &'static str,
    fields: &'static [&'static str],
    person: Option<&'static str>,
) -> Kind {
    Kind {
        of,
        fields,
        person,
        team: false,
        happens: false,
    }
}

const KINDS: [Kind; 28] = [
    once(
        PAYMENTS,
        &[
            "method",
            "gateway",
            "total",
            "status",
            "attempts",
            "error",
            "tax",
            "fee",
            "gatewayFee",
            "gatewayTax",
            "paidAt",
        ],
    ),
    once(REFUNDS, &["amount", "kind", "mode", "status", "refundedAt"]),
    once(
        MESSAGES,
        &["channel", "category", "status", "origin", "cost"],
    ),
    once(CAMPAIGNS, &["channel", "status", "spend"]),
    once(
        RECIPIENTS,
        &[
            "campaignName",
            "channel",
            "status",
            "openedAt",
            "clickedAt",
            "unsubscribedAt",
            "revenue",
        ],
    ),
    once(CONTENT, &["channel", "status"]),
    once(
        POSTS,
        &[
            "network", "format", "status", "likes", "comments", "shares", "views",
        ],
    ),
    stays(ACCOUNTS, &["network", "status"], None),
    stays(
        CUSTOMERS,
        &[
            "city",
            "orders",
            "spent",
            "account",
            "marketing",
            "lastOrderAt",
            "+email",
            "+phone",
            "+line1",
        ],
        None,
    ),
    once(RETRIES, &["amount", "status"]),
    once(
        PAYOUTS,
        &[
            "payee",
            "kind",
            "amountRequested",
            "approvedAmount",
            "status",
            "paidAt",
            "dueOn",
        ],
    ),
    once(
        WITHDRAWALS,
        &[
            "payee",
            "amountRequested",
            "approvedAmount",
            "status",
            "paidAt",
            "dueOn",
        ],
    ),
    once(
        TICKETS,
        &[
            "assignee",
            "status",
            "firstResponseDue",
            "firstResponseAt",
            "resolvedAt",
            "reopenCount",
            "rating",
        ],
    ),
    stays(
        EMPLOYEES,
        &["department", "status", "joinDate", "exitDate", "exitType"],
        Some("email"),
    ),
    stays(
        STAFF_TARGETS,
        &["month", "status", "completionPercent"],
        Some("employee"),
    ),
    stays(
        POLICIES,
        &[
            "title",
            "status",
            "requiresAcceptance",
            "contentHash",
            "lastNotifiedCount",
            "lastNotifiedHash",
        ],
        None,
    ),
    stays(
        ACCEPTANCES,
        &["policy", "contentHash", "acceptedAt"],
        Some("email"),
    ),
    once(FORMS, &["formType", "status", "pageUrl"]),
    stays(
        LINKS,
        &[
            "label",
            "code",
            "channel",
            "utmSource",
            "utmMedium",
            "utmCampaign",
            "active",
        ],
        None,
    ),
    stays(COUPONS, &["code", "usedCount", "maxUses", "active"], None),
    once(
        ORDERS,
        &["discountCode", "discount", "total", "status", "test"],
    ),
    once(
        MANUAL_RUNS,
        &[
            "status",
            "environment",
            "total",
            "passed",
            "failed",
            "blocked",
            "skipped",
            "left",
        ],
    ),
    once(
        TEST_RUNS,
        &[
            "project",
            "kind",
            "status",
            "passed",
            "failed",
            "flaky",
            "durationMs",
            "lineCoverage",
            "branchCoverage",
            "functionCoverage",
        ],
    ),
    stays(TEST_PROJECTS, &["name"], None),
    for_team(
        STRESS_RUNS,
        &[
            "scenario",
            "status",
            "requests",
            "errors",
            "rps",
            "p95Ms",
            "p99Ms",
            "peakUsers",
        ],
    ),
    once(
        ERRORS,
        &[
            "status",
            "count",
            "app",
            "platform",
            "firstRelease",
            "regressions",
        ],
    ),
    once(
        LOGIN_CHECKS,
        &["app", "method", "outcome", "exceptionStatus"],
    ),
    once(DELETIONS, &["status", "channel"]),
];

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, FACTS)
        .create_indexes([
            store::index(doc! { "orgId": 1, "of": 1, "createdAt": 1 }, false),
            store::gone_after("endsAt", Duration::ZERO),
        ])
        .await
        .map(|_| ())
}

/// One record as it was told last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fact {
    /// The record's id in its own portal.
    pub id: String,
    /// Whose it is, as a hash; empty when nobody's.
    pub person: String,
    pub values: Map<String, Value>,
    /// When it was made; None for one made before Analytics listened.
    pub created: Option<i64>,
    /// When it first reached each status.
    pub reached: HashMap<String, i64>,
}

impl Fact {
    pub fn text(&self, key: &str) -> &str {
        self.values
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn num(&self, key: &str) -> Option<f64> {
        self.values.get(key).and_then(Value::as_f64)
    }

    pub fn yes(&self, key: &str) -> bool {
        self.values.get(key) == Some(&Value::Bool(true))
    }

    /// The instant in a date and time field.
    pub fn instant(&self, key: &str) -> Option<i64> {
        parse_instant(self.text(key))
    }

    /// When the first of these statuses was reached.
    pub fn first(&self, statuses: &[&str]) -> Option<i64> {
        statuses
            .iter()
            .filter_map(|s| self.reached.get(*s))
            .min()
            .copied()
    }

    fn of_doc(d: &Document) -> Self {
        let values = match d.get("v").cloned().map(Bson::into_relaxed_extjson) {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        let reached = d.get_document("reached").map(|r| {
            r.iter()
                .filter_map(|(k, t)| Some((k.clone(), t.as_datetime()?.timestamp_millis())))
                .collect()
        });
        Self {
            id: store::s(d, "record"),
            person: store::s(d, "person"),
            values,
            created: d
                .get_datetime("createdAt")
                .ok()
                .map(|t| t.timestamp_millis()),
            reached: reached.unwrap_or_default(),
        }
    }
}

fn hashed(org: &str, email: &str) -> String {
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        return String::new();
    }
    hex::encode(&Sha256::digest(format!("{org}|{email}"))[..16])
}

/// A value kept as it was told: text that fits a line, a number, yes or no, or a file's or record's id.
fn plain(v: &Value) -> Option<Bson> {
    match v {
        Value::String(t) if !t.trim().is_empty() => {
            Some(Bson::String(t.trim().chars().take(300).collect()))
        }
        Value::Bool(b) => Some(Bson::Boolean(*b)),
        Value::Number(n) => n.as_f64().map(Bson::Double),
        _ => None,
    }
}

/// A status as a name inside a document: portals write them in lowercase words joined by a dash.
fn is_status(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn lit(v: impl Into<Bson>) -> Document {
    doc! { "$literal": v.into() }
}

/// Keeps what a portal told about one record. Events may arrive twice or out of order: the newest telling stays, and
/// the first time of every status.
pub async fn hear(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some((of, what)) = ev.kind.rsplit_once('.') else {
        return Ok(());
    };
    let Some(kind) = KINDS.iter().find(|k| k.of == of) else {
        return Ok(());
    };
    let (portal, module) = of.split_once('.').unwrap_or_default();
    let Some(id) = ev.data["id"].as_str().filter(|_| ev.source == portal) else {
        return Ok(());
    };
    if ev.org_id.is_empty() || !matches!(what, "created" | "updated" | "restored" | "deleted") {
        return Ok(());
    }
    let book = records.definitions();
    let Some(m) = book
        .module(portal, module)
        .filter(|m| kind.team || !m.admin_only)
    else {
        return Ok(());
    };
    let org = &ev.org_id;
    let open = |key: &str| m.fields.iter().any(|f| f.key == key && !f.private);
    let told = &ev.data["values"];
    let mut values = Document::new();
    if what != "deleted" {
        for key in kind.fields {
            let field = key.trim_start_matches('+');
            match plain(&told[field]).filter(|_| open(field)) {
                Some(_) if field != *key => values.insert(*key, true),
                Some(v) => values.insert(*key, v),
                None => None,
            };
        }
    }
    let person = kind.person.filter(|k| what != "deleted" && open(k));
    let person = person.map(|k| hashed(org, told[k].as_str().unwrap_or_default()));
    let telling = Telling {
        of,
        id,
        what,
        values,
        person: person.unwrap_or_default(),
        happens: kind.happens,
    };
    telling.keep(&records.db, ev).await
}

/// What one event says of one record, as it is kept.
pub struct Telling<'a> {
    pub of: &'a str,
    pub id: &'a str,
    /// `created`, `updated`, `restored` or `deleted`.
    pub what: &'a str,
    pub values: Document,
    pub person: String,
    pub happens: bool,
}

impl Telling<'_> {
    pub async fn keep(self, db: &Database, ev: &Envelope) -> Result<(), String> {
        let Self {
            of,
            id,
            what,
            values,
            person,
            happens,
        } = self;
        let org = &ev.org_id;
        let at = parse_instant(&ev.occurred_at).unwrap_or_else(store::now);
        let when = DateTime::from_millis(at);
        let newer = doc! { "$gte": [when, { "$ifNull": ["$at", DateTime::from_millis(0)] }] };
        let newest = |v: Bson, field: &str| doc! { "$cond": [newer.clone(), { "$literal": v }, format!("${field}")] };
        let first =
            |field: &str| doc! { "$min": [{ "$ifNull": [format!("${field}"), when] }, when] };
        let mut set = doc! {
            "orgId": lit(org.as_str()), "of": lit(of), "record": lit(id),
            "v": newest(values.clone().into(), "v"),
            "person": newest(person.into(), "person"),
            "gone": newest((what == "deleted").into(), "gone"),
            "heardAt": first("heardAt"),
        };
        if happens {
            let ends = DateTime::from_millis(at + KEEP_DAYS * DAY_MS);
            set.insert("endsAt", newest(ends.into(), "endsAt"));
        }
        if what == "created" {
            set.insert("createdAt", lit(when));
        }
        if let Ok(status) = values.get_str("status")
            && is_status(status)
        {
            let field = format!("reached.{status}");
            set.insert(&field, first(&field));
        }
        // The time goes in last: what is above still compares with the one that was there.
        let time = doc! { "$set": { "at": { "$max": ["$at", when] } } };
        let key = doc! { "_id": format!("{org}|{of}|{id}") };
        let coll = store::coll(db, FACTS);
        let fold = || {
            coll.update_one(
                key.clone(),
                vec![doc! { "$set": set.clone() }, time.clone()],
            )
            .upsert(true)
        };
        match fold().await {
            // Another server made it in this moment: the second try adds to it.
            Err(e) if store::is_duplicate(&e) => fold().await.map(|_| ()),
            other => other.map(|_| ()),
        }
        .map_err(|e| e.to_string())
    }
}

/// The records of one kind, the newest first; deleted ones are left out.
pub async fn all(
    db: &Database,
    org: &str,
    of: &str,
    extra: Document,
) -> Result<Vec<Fact>, mongodb::error::Error> {
    let mut f = doc! { "orgId": org, "of": of, "gone": { "$ne": true } };
    f.extend(extra);
    let rows: Vec<Document> = store::coll(db, FACTS)
        .find(f)
        .sort(doc! { "createdAt": -1 })
        .limit(store::MAX_ROWS)
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().map(Fact::of_doc).collect())
}

/// Those made in `[from, to)`.
pub async fn made_between(
    db: &Database,
    org: &str,
    of: &str,
    (from, to): (i64, i64),
) -> Result<Vec<Fact>, mongodb::error::Error> {
    let span = doc! { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) };
    all(db, org, of, doc! { "createdAt": span }).await
}

/// When Analytics first kept this field of a kind: it did not keep every field from the beginning.
pub async fn since_field(
    db: &Database,
    org: &str,
    of: &str,
    field: &str,
) -> Result<Option<i64>, mongodb::error::Error> {
    let first = store::coll(db, FACTS)
        .find_one(doc! { "orgId": org, "of": of, format!("v.{field}"): { "$exists": true } })
        .sort(doc! { "at": 1 })
        .await?;
    Ok(first.map(|d| ms(&d, "at")))
}

/// When Analytics first heard of any of these kinds; None when it never did. Figures from before it are not known,
/// which is not zero.
pub async fn since(
    db: &Database,
    org: &str,
    kinds: &[&str],
) -> Result<Option<i64>, mongodb::error::Error> {
    let first = store::coll(db, FACTS)
        .find_one(doc! { "orgId": org, "of": { "$in": kinds } })
        .sort(doc! { "heardAt": 1 })
        .await?;
    Ok(first.map(|d| ms(&d, "heardAt")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_plain_values_and_hides_addresses() {
        assert_eq!(plain(&json!(" a ")), Some(Bson::String("a".into())));
        assert_eq!(plain(&json!(3)), Some(Bson::Double(3.0)));
        assert_eq!(plain(&json!(false)), Some(Bson::Boolean(false)));
        assert_eq!(plain(&json!({ "file": "x" })), None);
        assert_eq!(plain(&json!("")), None);
        assert_eq!(
            hashed("acme", " Asha@Acme.com"),
            hashed("acme", "asha@acme.com")
        );
        assert_ne!(
            hashed("acme", "asha@acme.com"),
            hashed("globex", "asha@acme.com")
        );
        assert_eq!(hashed("acme", " "), "");
        assert!(is_status("waiting-on-customer"));
        assert!(!is_status("a.b") && !is_status("$x") && !is_status(""));
    }
}
