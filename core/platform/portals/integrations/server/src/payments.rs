//! Money through a gateway. Finance asks with a `finance.payment-requests.created` event for a refund, a payout or the
//! check of a bank account; what becomes of it, and what the gateway posts about payments, goes out as
//! `integrations.payments.updated`, `.refunds.updated`, `.payouts.updated`, `.account-checks.updated` and
//! `.settlements.created`. Any portal may ask what one payment is now (`kind: status`), open a page of the gateway to be
//! paid on (`checkout`, told as `integrations.checkouts.updated`), close it again (`checkout-end`), and refund what was
//! paid on a page of its own. Who paid is told with the request of that page as the source, so nobody has to believe
//! what the payer's browser says.
//!
//! A request is sent once, however often it is asked for: its claim is turned from "new" to "sent" before the gateway
//! is called, and only that turn calls it. When the answer gets lost the gateway is asked what it knows, by our own
//! number; nothing is sent a second time. News never goes back: a later state stays when older news comes in.
//!
//! The account a payout goes to comes sealed with a key Finance and this portal share ([`TRANSIT`]). It is opened for
//! the call, never stored open, logged or told.

use crate::calls::logged;
use crate::dispatch::{self, now_iso, pick, pick_named};
use crate::gateway::{self, Account, At, Fail, Kind, News, Order, Page, Sent, Settlement};
use crate::http::truncate;
use crate::inbound::queue;
use crate::oauth::value_str;
use crate::store::{self, Conn, Status};
use crate::webhooks::{expires, expiry};
use crate::{Integrations, codes, providers};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::reactions::source_ref;
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

pub const REQUESTS: &str = "*.payment-requests.created";
pub const ANSWER: &str = "integrations.payment-answers.created";
pub const SETTLED: &str = "integrations.settlements.created";
/// The key Finance seals an account with and this portal opens it with.
pub const TRANSIT: &str = "PAYOUT_TRANSIT_KEY";
/// The portal that moves the organization's money; another one may only give back what was paid on its own page.
const MONEY_PORTAL: &str = "finance";

/// One document per request: what was asked, and how far it is.
const CLAIMS: &str = "_money_requests";
/// The last state of each payment, refund, payout and check.
const STATES: &str = "_money_states";
/// The events gateways posted, so that each is told once.
const HEARD: &str = "_money_events";
/// The settlements told, and when a connection's are read next.
const TOLD: &str = "_money_settlements";
const READS: &str = "_money_settlement_reads";

const HEARD_DAYS: u64 = 30;
const MINUTE: i64 = 60_000;
/// A request that waited longer is not sent any more: the person has moved on.
const STALE: i64 = 30 * MINUTE;
/// After this a gateway that does not know a request never got it.
const LOST: i64 = 15 * MINUTE;
/// Requests asked about in one run of the schedule.
const BATCH: usize = 40;
/// Payments in one event of a settlement.
const PART: usize = 1000;

type Values = Map<String, Value>;

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    expires(db, HEARD).await?;
    let due = IndexModel::builder().keys(doc! { "nextAt": 1 }).build();
    claims(db).create_index(due).await?;
    Ok(())
}

fn claims(db: &Database) -> Collection<Document> {
    db.collection(CLAIMS)
}

fn s(v: &Values, key: &str) -> String {
    v.get(key)
        .map(value_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn text(d: &Document, key: &str) -> String {
    d.get_str(key).unwrap_or_default().to_owned()
}

fn hash(of: &str) -> String {
    hex::encode(&Sha256::digest(of)[..16])
}

fn in_ms(ms: i64) -> DateTime {
    DateTime::from_millis(gateway::now() + ms)
}

/// What a sealed account is bound to on its way here.
pub fn place(org: &str, request: &str) -> String {
    format!("{org}|payout|{request}")
}

/* ---------------------------------- telling ---------------------------------- */

/// Takes news in unless something later is known already: true when it is the newest.
async fn newest(db: &Database, key: &str, org: &str, n: &News) -> Result<bool, String> {
    let rank = n.kind.rank(n.status);
    let older = doc! { "_id": key, "$or": [{ "rank": { "$lt": rank } }, { "rank": rank, "at": { "$lte": n.at } }] };
    let set = doc! { "$set": { "org": org, "rank": rank, "at": n.at, "status": n.status, "updatedAt": store::now() } };
    let coll: Collection<Document> = db.collection(STATES);
    match coll.update_one(older, set).upsert(true).await {
        Ok(_) => Ok(true),
        // There is one that is further or later: it could not be found, and not be added either.
        Err(e) if store::duplicate(&e) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

async fn tell(
    records: &Records,
    org: &str,
    provider: &str,
    key: &str,
    source: Option<&str>,
    n: &News,
) -> Result<(), String> {
    let title = if n.reference.is_empty() {
        &n.id
    } else {
        &n.reference
    };
    let mut ev = Envelope::new(
        n.kind.event(),
        "integrations",
        org,
        "integrations@events",
        0,
        json!({ "id": key, "title": title, "changed": ["status"], "source": source, "values": n.values(provider) }),
    );
    ev.id = format!("money-{key}");
    queue(records, &ev).await.map_err(|e| e.message)
}

/// The claim news belongs to, and how it ended there.
async fn claim_of(db: &Database, org: &str, n: &News) -> Result<Option<Document>, String> {
    if n.kind == Kind::Payment {
        return Ok(None);
    }
    let by = doc! { "org": org, "kind": n.kind.id(), "$or": [{ "_id": &n.request }, { "providerId": &n.id }] };
    claims(db).find_one(by).await.map_err(|e| e.to_string())
}

/// The page a payment was made on: by our number in its notes, by the gateway's order, or known from before.
async fn page_of(db: &Database, org: &str, n: &News) -> Result<Option<Document>, String> {
    let mut ways = vec![doc! { "payment": &n.id }];
    if !n.request.is_empty() {
        ways.push(doc! { "_id": &n.request });
    }
    if !n.order.is_empty() {
        ways.push(doc! { "providerOrder": &n.order });
    }
    let by = doc! { "org": org, "kind": Kind::Checkout.id(), "$or": ways };
    claims(db).find_one(by).await.map_err(|e| e.to_string())
}

/// How long until the gateway is asked again: often at first, once a day after a week. Somebody who pays waits for it.
fn again(claim: &Document) -> DateTime {
    let since = claim
        .get_datetime("triedAt")
        .map_or(0, |t| gateway::now() - t.timestamp_millis());
    let waits = text(claim, "kind") == Kind::Checkout.id();
    in_ms(match since / MINUTE {
        ..60 if waits => MINUTE,
        ..60 => 5 * MINUTE,
        60..1440 => 60 * MINUTE,
        1440..10_080 => 360 * MINUTE,
        _ => 1440 * MINUTE,
    })
}

/// Writes news down at the request it belongs to, and at that request's delivery.
async fn mark(records: &Records, claim: &Document, n: &News) -> Result<(), String> {
    let id = text(claim, "_id");
    let mut set = doc! { "status": n.status, "error": truncate(&n.error, 400), "unsent": n.unsent };
    for (key, value) in [
        ("providerId", &n.id),
        ("bankReference", &n.bank_reference),
        ("registeredName", &n.name),
        ("providerOrder", &n.order),
        ("url", &n.url),
        ("payment", &n.payment),
    ] {
        if !value.is_empty() {
            set.insert(key, value);
        }
    }
    if n.until > 0 {
        set.insert("until", n.until);
    }
    let change = if n.kind.ended(n.status) {
        doc! { "$set": set, "$unset": { "nextAt": "", "account": "", "page": "" } }
    } else {
        set.insert("nextAt", again(claim));
        doc! { "$set": set }
    };
    claims(&records.db)
        .update_one(doc! { "_id": &id }, change)
        .await
        .map_err(|e| e.to_string())?;
    delivery(records, claim, n).await
}

/// The request in the delivery log: who asked, through what and how it stands. Never an account.
async fn delivery(records: &Records, claim: &Document, n: &News) -> Result<(), String> {
    let (org, source) = (text(claim, "org"), text(claim, "source"));
    let status = if !n.kind.ended(n.status) {
        "processing"
    } else if matches!(n.status, "failed" | "reversed") {
        "failed"
    } else {
        "completed"
    };
    let by = Actor::person("integrations@events");
    let wrong = |e: ApiError| format!("{}: {:?}", e.message, e.extra);
    let old = records
        .find_by_source(&org, dispatch::MODULE, &source)
        .await
        .map_err(wrong)?;
    let mut v = old.as_ref().map(|r| r.values.clone()).unwrap_or_default();
    let what = match n.kind {
        Kind::Payment => "Payment",
        Kind::Checkout => "Checkout page",
        Kind::Refund => "Refund",
        Kind::Payout => "Payout",
        Kind::Check => "Account check",
    };
    for (k, x) in [
        ("summary", json!(format!("{what} {}", n.reference).trim())),
        ("channel", json!("payment")),
        ("recipient", json!(n.payment)),
        ("requestedBy", json!(text(claim, "name"))),
        ("provider", json!(text(claim, "providerName"))),
        ("connection", json!(text(claim, "connectionName"))),
        ("connectionId", json!(text(claim, "connection"))),
        ("reference", json!(n.id)),
        ("status", json!(status)),
        ("error", json!(truncate(&n.error, 400))),
    ] {
        v.insert(k.into(), x);
    }
    let Some(r) = old else {
        v.insert("sentAt".into(), json!(now_iso()));
        let made = records.create(&org, dispatch::MODULE, &v, Some(source), &by);
        return made.await.map(|_| ()).map_err(wrong);
    };
    if crate::templates::differs(&r.values, &v) {
        records
            .update(&org, dispatch::MODULE, &r.id, &v, r.version, &by)
            .await
            .map_err(wrong)?;
    }
    Ok(())
}

/// News in: checked against what is known, written at its request, and told. `key` is the same for the same news.
async fn take(
    records: &Records,
    org: &str,
    provider: &str,
    mut n: News,
    key: &str,
    claim: Option<&Document>,
) -> Result<bool, String> {
    let db = &records.db;
    let found;
    let claim = if let Some(c) = claim {
        Some(c)
    } else {
        found = claim_of(db, org, &n).await?;
        found.as_ref()
    };
    let state = match claim {
        Some(c) => text(c, "_id"),
        None => hash(&format!("{org}|{provider}|{}|{}", n.kind.id(), n.id)),
    };
    if let Some(c) = claim {
        n.reference = text(c, "reference");
        n.last4 = text(c, "last4");
        if n.payment.is_empty() {
            n.payment = text(c, "payment");
        }
        if n.currency.is_empty() {
            n.currency = text(c, "currency");
            n.amount = c.get_i64("amount").unwrap_or(0);
        }
    }
    if !newest(db, &state, org, &n).await? {
        return Ok(false);
    }
    let page = if n.kind == Kind::Payment {
        page_of(db, org, &n).await?
    } else {
        None
    };
    if let Some(p) = &page {
        n.reference = text(p, "reference");
    }
    let source = claim.or(page.as_ref()).map(|c| text(c, "source"));
    tell(records, org, provider, key, source.as_deref(), &n).await?;
    if let Some(c) = claim {
        mark(records, c, &n).await?;
    }
    if let Some(p) = page.filter(|_| n.status == "captured") {
        mark(records, &p, &paid_on(&p, &n.id)).await?;
    }
    Ok(true)
}

/// A page that was paid; the news of its payment tells the portals.
fn paid_on(page: &Document, payment: &str) -> News {
    News {
        id: text(page, "providerId"),
        payment: payment.to_owned(),
        ..base(page, Kind::Checkout, "paid")
    }
}

/* -------------------------------- what is posted ------------------------------ */

/// What a post of a gateway was about, for the log of posts.
pub struct Heard {
    pub reference: String,
    pub state: String,
}

/// Handles a post of a gateway whose signature was right. Posted again, it changes nothing.
pub async fn hear(records: &Records, conn: &Conn, v: &Value) -> ApiResult<Option<Heard>> {
    let Some(g) = gateway::of(&conn.provider.id) else {
        return Ok(None);
    };
    let wrong = |e: String| ApiError::internal(&e);
    let db = &records.db;
    let posted = g.posted(v);
    if posted.settled {
        let soon = doc! { "$set": { "org": &conn.org, "nextAt": DateTime::now() } };
        db.collection::<Document>(READS)
            .update_one(doc! { "_id": &conn.id }, soon)
            .upsert(true)
            .await?;
        return Ok(Some(Heard {
            reference: String::new(),
            state: "settled".into(),
        }));
    }
    let Some(n) = posted.news else {
        return Ok(None);
    };
    let about = Heard {
        reference: n.id.clone(),
        state: n.status.into(),
    };
    let event = if posted.id.is_empty() {
        format!("{}|{}|{}", n.id, n.status, n.at)
    } else {
        posted.id
    };
    let key = hash(&format!("{}|{event}", conn.id));
    let heard: Collection<Document> = db.collection(HEARD);
    if heard.find_one(doc! { "_id": &key }).await?.is_some() {
        return Ok(Some(about));
    }
    if n.kind == Kind::Payment {
        through(db, conn, &n.id).await?;
    }
    take(records, &conn.org, &conn.provider.id, n, &key, None)
        .await
        .map_err(wrong)?;
    // Last, so that news whose handling broke off is handled when the gateway posts it again.
    let row = doc! { "_id": &key, "org": &conn.org, "expireAt": expiry(Duration::from_secs(HEARD_DAYS * 86_400)) };
    match heard.insert_one(row).await {
        Err(e) if !store::duplicate(&e) => Err(e.into()),
        _ => Ok(Some(about)),
    }
}

/// Remembers which connection a payment came through: its refund goes back the same way.
async fn through(db: &Database, conn: &Conn, payment: &str) -> ApiResult<()> {
    db.collection::<Document>(STATES)
        .update_one(
            doc! { "_id": format!("via-{}", hash(&format!("{}|{payment}", conn.org))) },
            doc! { "$set": { "org": &conn.org, "connection": &conn.id } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// The connection for a request: the one a payment came through, else the default of the slot.
async fn connection(
    ext: &Integrations,
    records: &Records,
    (org, portal, name): (&str, &str, &str),
    kind: Kind,
    payment: &str,
) -> Result<Conn, String> {
    let slot = match kind {
        Kind::Payment | Kind::Checkout | Kind::Refund => "payments",
        Kind::Payout | Kind::Check => "payouts",
    };
    let via = if payment.is_empty() {
        None
    } else {
        let id = format!("via-{}", hash(&format!("{org}|{payment}")));
        let coll: Collection<Document> = records.db.collection(STATES);
        let d = coll.find_one(doc! { "_id": id }).await;
        d.map_err(|e| e.to_string())?
            .map(|d| text(&d, "connection"))
    };
    let d = match via {
        Some(id) => pick_named(records, org, portal, name, slot, &id).await?,
        None => pick(records, org, portal, name, slot).await?,
    };
    store::open(&ext.vault, &d)
}

/* --------------------------------- a request ---------------------------------- */

pub fn is_request(ev: &Envelope) -> bool {
    ev.kind == format!("{}.payment-requests.created", ev.source)
}

fn portal_name(id: &str) -> String {
    catalog()
        .apps
        .iter()
        .find(|a| a.id == id)
        .map_or_else(|| id.to_owned(), |a| a.name.clone())
}

/// Reads what is asked for into a claim, or says what is wrong with it.
fn claim(ev: &Envelope, kind: Kind, v: &Values, source: &str) -> Result<Document, String> {
    let request = s(v, "requestId");
    if request.is_empty() || request.len() > 100 {
        return Err("the request has no id of its own".into());
    }
    let org = ev.org_id.as_str();
    let mut d = doc! {
        "_id": hash(&format!("{org}|{}|{}|{request}", ev.source, kind.id())), "org": org, "portal": &ev.source,
        "name": portal_name(&ev.source), "kind": kind.id(), "requestId": &request, "reference": s(v, "reference"),
        "payment": s(v, "paymentId"), "amount": v.get("amount").map_or(0, gateway::int),
        "currency": s(v, "currency").to_uppercase(), "purpose": s(v, "purpose"), "last4": s(v, "last4").chars().take(4).collect::<String>(), "source": source,
        "state": "new", "createdAt": store::now(), "nextAt": in_ms(2 * MINUTE),
    };
    match kind {
        Kind::Payout | Kind::Check => drop(d.insert("account", s(v, "account"))),
        Kind::Checkout => {
            let until = DateTime::parse_rfc3339_str(s(v, "expiresAt"));
            let page = Page {
                title: truncate(&s(v, "title"), 200),
                name: truncate(&s(v, "name"), 100),
                email: s(v, "email"),
                phone: s(v, "phone"),
                back: s(v, "returnUrl"),
                until: until.map_or(0, DateTime::timestamp_millis),
            };
            d.insert("page", serde_json::to_string(&page).unwrap_or_default());
        }
        Kind::Payment | Kind::Refund => {}
    }
    Ok(d)
}

/// May this portal ask for that? Finance for all of it, another one for pages to be paid on, and for refunds of what was
/// paid there.
async fn may(db: &Database, ev: &Envelope, kind: Kind, payment: &str) -> Result<bool, String> {
    if ev.source == MONEY_PORTAL || kind == Kind::Checkout {
        return Ok(true);
    }
    if kind != Kind::Refund || payment.is_empty() {
        return Ok(false);
    }
    let own = doc! { "org": &ev.org_id, "kind": Kind::Checkout.id(), "portal": &ev.source, "payment": payment };
    let found = claims(db).find_one(own).await;
    Ok(found.map_err(|e| e.to_string())?.is_some())
}

/// A request for money. The same one again is answered with what is known of it.
async fn on_money(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
    kind: Kind,
    v: &Values,
    source: &str,
) -> Result<(), String> {
    if !may(&records.db, ev, kind, &s(v, "paymentId")).await? {
        return Err(format!("{} may not move money", ev.source));
    }
    let fresh = claim(ev, kind, v, source)?;
    let id = text(&fresh, "_id");
    match claims(&records.db).insert_one(&fresh).await {
        Ok(_) => run(ext, records, &fresh, dispatch::age_ms(ev)).await,
        Err(e) if store::duplicate(&e) => {
            let d = known(records, &id).await?.ok_or("the request is gone")?;
            if kind == Kind::Checkout && open(&d) {
                // Somebody came back from the page: the gateway says whether they paid.
                if let Err(e) = follow(ext, records, &d, 0).await {
                    tracing::warn!(org = %text(&d, "org"), error = %e, "asking about a page failed");
                }
            }
            let d = known(records, &id).await?.ok_or("the request is gone")?;
            repeat(records, &d).await
        }
        Err(e) => Err(e.to_string()),
    }
}

async fn known(records: &Records, id: &str) -> Result<Option<Document>, String> {
    let d = claims(&records.db).find_one(doc! { "_id": id }).await;
    d.map_err(|e| e.to_string())
}

/// Was it sent, and may still change?
fn open(d: &Document) -> bool {
    matches!(text(d, "status").as_str(), "open" | "processing")
}

/// Closes a page nobody should pay on any more. The wish is kept with the request: a page that is being opened right now
/// is closed as soon as it is there, and one the gateway could not close is tried again.
async fn on_close(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
    v: &Values,
    source: &str,
) -> Result<(), String> {
    let id = text(&claim(ev, Kind::Checkout, v, source)?, "_id");
    let all = claims(&records.db);
    let wish = doc! { "$set": { "closeAt": DateTime::from_millis(0) } };
    let first = doc! { "_id": &id, "closeAt": { "$exists": false } };
    let put = all.update_one(first, wish).await;
    put.map_err(|e| e.to_string())?;
    // Not sent yet: it never is.
    let never = doc! { "$set": { "state": "sent", "status": "ended" }, "$unset": { "nextAt": "", "page": "" } };
    let new = all.find_one_and_update(doc! { "_id": &id, "state": "new" }, never);
    if let Some(d) = new.await.map_err(|e| e.to_string())? {
        return lost(
            records,
            &d,
            &own(&d, Kind::Checkout, "ended", String::new()),
        )
        .await;
    }
    close_wanted(ext, records, &id).await
}

/// Closes a page that is there and that somebody wants closed. Only the one who takes the wish asks the gateway.
async fn close_wanted(ext: &Integrations, records: &Records, id: &str) -> Result<(), String> {
    let open = doc! { "_id": id, "status": { "$in": ["open", "processing"] }, "closeAt": { "$lte": DateTime::now() } };
    let taken = claims(&records.db)
        .find_one_and_update(open, doc! { "$set": { "closeAt": in_ms(MINUTE) } })
        .await
        .map_err(|e| e.to_string())?;
    match taken {
        Some(d) => shut(ext, records, &d, 0).await,
        None => Ok(()),
    }
}

/// Asks the gateway to close a page. One that was paid in this moment is told as paid.
async fn shut(ext: &Integrations, records: &Records, d: &Document, age: i64) -> Result<(), String> {
    let (conn, g) = its_gateway(ext, records, d).await?;
    let page = text(d, "providerId");
    if !page.is_empty() {
        let at = At {
            ctx: &ext.ctx,
            conn: &conn,
        };
        if let Ok(n) = logged(records, &conn, "close", g.close(at, &page)).await
            && n.status != "paid"
        {
            return settle(records, d, n).await;
        }
    }
    follow(ext, records, d, age).await
}

/// Tells once more how a request stands.
async fn repeat(records: &Records, d: &Document) -> Result<(), String> {
    let status = text(d, "status");
    let Some(kind) = Kind::read(&text(d, "kind")).filter(|_| !status.is_empty()) else {
        return Ok(()); // It is being sent right now.
    };
    let states: Collection<Document> = records.db.collection(STATES);
    let at = states
        .find_one(doc! { "_id": text(d, "_id") })
        .await
        .map_err(|e| e.to_string())?
        .and_then(|x| x.get_i64("at").ok());
    let n = News {
        id: text(d, "providerId"),
        error: text(d, "error"),
        bank_reference: text(d, "bankReference"),
        name: text(d, "registeredName"),
        url: text(d, "url"),
        until: d.get_i64("until").unwrap_or(0),
        unsent: d.get_bool("unsent").unwrap_or(false),
        at: at.unwrap_or_else(gateway::now),
        ..base(d, kind, word(&status))
    };
    let key = hash(&uuid::Uuid::new_v4().to_string());
    let source = text(d, "source");
    tell(
        records,
        &text(d, "org"),
        &text(d, "provider"),
        &key,
        Some(&source),
        &n,
    )
    .await
}

/// A status read back from a claim.
fn word(status: &str) -> &'static str {
    [
        "refunded", "paid", "verified", "failed", "reversed", "captured", "open", "expired",
        "ended",
    ]
    .into_iter()
    .find(|w| *w == status)
    .unwrap_or("processing")
}

/// News about a claim that no gateway said.
fn base(d: &Document, kind: Kind, status: &'static str) -> News {
    News {
        kind,
        payment: text(d, "payment"),
        reference: text(d, "reference"),
        status,
        amount: d.get_i64("amount").unwrap_or(0),
        currency: text(d, "currency"),
        last4: text(d, "last4"),
        at: gateway::now(),
        ..News::default()
    }
}

/// What the claim asks for, with its account opened.
fn order(ext: &Integrations, d: &Document, open: bool) -> Result<Order, String> {
    let sealed = text(d, "account");
    let account = if !open || sealed.is_empty() {
        Account::default()
    } else {
        let key = ext.transit.as_ref().ok_or(
            "This server has no key to read bank accounts with, so nothing was sent. Pay by hand until it is set up.",
        )?;
        let plain = key.open_text(&sealed, &place(&text(d, "org"), &text(d, "requestId")));
        let plain = plain.map_err(|_| "The bank account could not be read. Nothing was sent.")?;
        serde_json::from_str(&plain).map_err(|_| "The bank account could not be read.")?
    };
    Ok(Order {
        id: text(d, "_id"),
        reference: text(d, "reference"),
        payment: text(d, "payment"),
        amount: d.get_i64("amount").unwrap_or(0),
        currency: text(d, "currency"),
        purpose: text(d, "purpose"),
        account,
        page: serde_json::from_str(&text(d, "page")).unwrap_or_default(),
    })
}

/// What is missing before a gateway can be asked.
fn complete(kind: Kind, o: &Order) -> Result<(), String> {
    let why = match kind {
        Kind::Checkout | Kind::Refund | Kind::Payout if o.amount <= 0 || o.currency.len() != 3 => {
            "The amount or its currency is missing."
        }
        Kind::Checkout if o.page.back.is_empty() => "The page to go back to is missing.",
        Kind::Refund if o.payment.is_empty() => "The gateway's id of the payment is missing.",
        Kind::Payout | Kind::Check if o.account.number.is_empty() && o.account.upi.is_empty() => {
            "The bank account to send to is missing."
        }
        _ => return Ok(()),
    };
    Err(format!("{why} Nothing was sent."))
}

/// Sends a new request. Only the one who turns its claim from "new" to "sent" calls the gateway.
async fn run(ext: &Integrations, records: &Records, d: &Document, age: i64) -> Result<(), String> {
    let (org, id) = (text(d, "org"), text(d, "_id"));
    let kind = Kind::read(&text(d, "kind")).ok_or("an unknown kind of request")?;
    let ready = async {
        if age > STALE {
            return Err("The request waited too long. Nothing was sent: ask again.".to_owned());
        }
        let o = order(ext, d, true)?;
        complete(kind, &o)?;
        codes::way_back(&o.page.back)?;
        let who = (text(d, "portal"), text(d, "name"));
        let conn = connection(ext, records, (&org, &who.0, &who.1), kind, &o.payment).await?;
        let g = gateway::of(&conn.provider.id).ok_or("This provider moves no money.")?;
        Ok((o, conn, g))
    };
    let ready = ready.await;
    let mut set = doc! { "state": "sent", "triedAt": DateTime::now(), "nextAt": in_ms(5 * MINUTE) };
    if let Ok((o, conn, _)) = &ready {
        if matches!(kind, Kind::Payout | Kind::Check) {
            set.insert("last4", o.account.last4());
        }
        set.extend(doc! { "connection": &conn.id, "connectionName": &conn.name, "provider": &conn.provider.id,
            "providerName": &conn.provider.name });
    }
    let mine = claims(&records.db)
        .find_one_and_update(
            doc! { "_id": &id, "state": "new" },
            doc! { "$set": set, "$unset": { "account": "", "page": "" } },
        )
        .return_document(ReturnDocument::After)
        .await
        .map_err(|e| e.to_string())?;
    let Some(now) = mine else {
        return Ok(());
    };
    let out = match ready {
        Err(why) => Err(Fail::Unsent(why)),
        Ok((o, conn, g)) => {
            let at = At {
                ctx: &ext.ctx,
                conn: &conn,
            };
            let todo = match kind {
                Kind::Payout => g.payout(at, &o),
                Kind::Check => g.check(at, &o),
                Kind::Checkout => g.checkout(at, &o),
                Kind::Payment | Kind::Refund => g.refund(at, &o),
            };
            let done = logged(records, &conn, kind.id(), todo).await;
            done.map_err(|e| hide(e, &o.account))
        }
    };
    let n = match out {
        Ok(n) => n,
        Err(Fail::Unsent(e)) => News {
            unsent: true,
            ..own(&now, kind, "failed", e)
        },
        Err(Fail::Refused(e)) => own(&now, kind, "failed", e),
        Err(Fail::Unsure(e)) => own(
            &now,
            kind,
            "processing",
            format!(
                "The gateway gave no clear answer ({e}). It is asked again; nothing is sent twice."
            ),
        ),
    };
    settle(records, &now, n).await?;
    close_wanted(ext, records, &id).await
}

/// An account number a gateway repeats in its error is not told on.
fn hide(e: Fail, a: &Account) -> Fail {
    let clean = |t: String| {
        [&a.number, &a.upi]
            .into_iter()
            .filter(|x| x.len() > 3)
            .fold(t, |t, x| t.replace(x.as_str(), "•••"))
    };
    match e {
        Fail::Unsent(t) => Fail::Unsent(clean(t)),
        Fail::Refused(t) => Fail::Refused(clean(t)),
        Fail::Unsure(t) => Fail::Unsure(clean(t)),
    }
}

/// What we say ourselves of a request.
fn own(d: &Document, kind: Kind, status: &'static str, error: String) -> News {
    News {
        error,
        ..base(d, kind, status)
    }
}

/// News that is the answer to a request or to a question about it.
async fn settle(records: &Records, d: &Document, n: News) -> Result<(), String> {
    let key = hash(&uuid::Uuid::new_v4().to_string());
    let (org, provider) = (text(d, "org"), text(d, "provider"));
    take(records, &org, &provider, n, &key, Some(d))
        .await
        .map(|_| ())
}

/// What one payment is now, for any portal: `integrations.payment-answers.created` with the question as its source.
async fn on_question(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
    v: &Values,
    source: &str,
) -> Result<(), String> {
    let id = s(v, "paymentId");
    let org = ev.org_id.as_str();
    let outcome = async {
        if id.is_empty() {
            return Err("The gateway's id of the payment is missing.".to_owned());
        }
        let name = portal_name(&ev.source);
        let who = (org, ev.source.as_str(), name.as_str());
        let conn = connection(ext, records, who, Kind::Payment, &id).await?;
        look_at(ext, records, &conn, &id).await
    }
    .await;
    let mut back = json!({ "kind": "status", "requestId": s(v, "requestId"), "reference": s(v, "reference"),
        "paymentId": id, "status": if outcome.is_ok() { "completed" } else { "failed" } });
    match outcome {
        Ok(found) => back["payment"] = found,
        Err(e) => back["error"] = json!(truncate(&e, 400)),
    }
    dispatch::reply(records, ev, ANSWER, source, "status", back).await
}

/// Asks the gateway about one payment. What is new is told to every portal too; null when there is no such payment.
pub async fn look_at(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    id: &str,
) -> Result<Value, String> {
    let g = gateway::of(&conn.provider.id).ok_or("This is not a payment gateway.")?;
    let at = At {
        ctx: &ext.ctx,
        conn,
    };
    let found = logged(records, conn, "payment", g.payment(at, id)).await;
    let Some(n) = found.map_err(|e| e.text().to_owned())? else {
        return Ok(Value::Null);
    };
    let values = n.values(&conn.provider.id);
    if n.status != "pending" {
        let states: Collection<Document> = records.db.collection(STATES);
        let key = hash(&format!(
            "{}|{}|payment|{}",
            conn.org, conn.provider.id, n.id
        ));
        let known = states.find_one(doc! { "_id": key }).await;
        let known = known.map_err(|e| e.to_string())?;
        if known.is_none_or(|d| text(&d, "status") != n.status) {
            let key = hash(&uuid::Uuid::new_v4().to_string());
            take(records, &conn.org, &conn.provider.id, n, &key, None).await?;
        }
    }
    Ok(values)
}

/// Handles one request of a portal.
pub async fn on_request(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
) -> Result<(), String> {
    let Some(values) = dispatch::queued(ev) else {
        return Ok(());
    };
    let source = source_ref(ev).ok_or("the event has no record id")?;
    let kind = s(&values, "kind");
    let _turn = ext.asking.clone().acquire_owned().await;
    if kind == "status" {
        return on_question(ext, records, ev, &values, &source).await;
    }
    if kind == "checkout-end" {
        return on_close(ext, records, ev, &values, &source).await;
    }
    let kind = Kind::read(&kind).ok_or_else(|| format!("unknown kind of request \"{kind}\""))?;
    on_money(ext, records, ev, kind, &values, &source).await
}

/* ---------------------------------- schedules --------------------------------- */

/// Asks about the requests without an end, and sends those that were kept but never got to their gateway.
pub async fn sweep(ext: &Integrations, records: &Records) -> Result<(), String> {
    for _ in 0..BATCH {
        // Taking it moves it on, so that nobody else asks about the same one.
        let due = claims(&records.db)
            .find_one_and_update(
                doc! { "nextAt": { "$lte": DateTime::now() } },
                doc! { "$set": { "nextAt": in_ms(5 * MINUTE) } },
            )
            .sort(doc! { "nextAt": 1 })
            .await
            .map_err(|e| e.to_string())?;
        let Some(d) = due else { break };
        let since = |key: &str| {
            let at = d.get_datetime(key).map_or(0, |t| t.timestamp_millis());
            gateway::now() - at
        };
        let done = if text(&d, "state") == "new" {
            run(ext, records, &d, since("createdAt")).await
        } else if d.contains_key("closeAt") {
            shut(ext, records, &d, since("triedAt")).await
        } else {
            follow(ext, records, &d, since("triedAt")).await
        };
        if let Err(e) = done {
            tracing::warn!(org = %text(&d, "org"), error = %e, "asking about a payment request failed");
            let later = doc! { "$set": { "nextAt": again(&d) } };
            let all = claims(&records.db);
            let put = all.update_one(doc! { "_id": text(&d, "_id") }, later);
            put.await.map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// The connection a request went through, opened, and its gateway.
async fn its_gateway(
    ext: &Integrations,
    records: &Records,
    d: &Document,
) -> Result<(Conn, &'static dyn gateway::Gateway), String> {
    let c = store::coll(&records.db)
        .find_one(doc! { "_id": text(d, "connection"), "org": text(d, "org") })
        .await
        .map_err(|e| e.to_string())?
        .ok_or("its connection was removed")?;
    let conn = store::open(&ext.vault, &c)?;
    let g = gateway::of(&conn.provider.id).ok_or("its provider moves no money")?;
    Ok((conn, g))
}

/// Somebody paid on a page: asks for that payment and tells it, with the page's request as its source. Told before from
/// a post without our number, it is told again.
async fn paid(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    page: &Document,
    payment: &str,
) -> Result<(), String> {
    let g = gateway::of(&conn.provider.id).ok_or("its provider moves no money")?;
    let at = At {
        ctx: &ext.ctx,
        conn,
    };
    let found = logged(records, conn, "payment", g.payment(at, payment)).await;
    let n = found.map_err(|e| e.text().to_owned())?;
    let n = n.filter(|n| n.status != "pending");
    let n = n.ok_or("the gateway does not know its own payment yet")?;
    through(&records.db, conn, payment)
        .await
        .map_err(|e| e.message)?;
    let set = doc! { "$set": { "payment": payment } };
    let one = doc! { "_id": text(page, "_id") };
    let put = claims(&records.db).update_one(one, set).await;
    put.map_err(|e| e.to_string())?;
    let key = hash(&uuid::Uuid::new_v4().to_string());
    take(records, &conn.org, &conn.provider.id, n, &key, None).await?;
    Ok(())
}

/// Asks the gateway what became of one request.
async fn follow(
    ext: &Integrations,
    records: &Records,
    d: &Document,
    age: i64,
) -> Result<(), String> {
    let kind = Kind::read(&text(d, "kind")).ok_or("an unknown kind of request")?;
    let (conn, g) = its_gateway(ext, records, d).await?;
    let (o, id) = (order(ext, d, false)?, text(d, "providerId"));
    let at = At {
        ctx: &ext.ctx,
        conn: &conn,
    };
    let sent = Sent {
        kind,
        order: &o,
        id: &id,
    };
    let said = logged(records, &conn, "status", g.ask(at, sent)).await;
    match said.map_err(|e| e.text().to_owned())? {
        Some(n) if kind == Kind::Checkout && !n.payment.is_empty() => {
            paid(ext, records, &conn, d, &n.payment).await
        }
        Some(n) if n.status != text(d, "status") || id.is_empty() => settle(records, d, n).await,
        None if id.is_empty() && age > LOST => {
            let why =
                "The gateway never got this request. Look at its dashboard, then send it again.";
            lost(records, d, &own(d, kind, "failed", why.into())).await
        }
        _ => {
            let later = doc! { "$set": { "nextAt": again(d) } };
            let all = claims(&records.db);
            let put = all.update_one(doc! { "_id": text(d, "_id") }, later);
            put.await.map(|_| ()).map_err(|e| e.to_string())
        }
    }
}

/// A request given up. Our own word is not kept as the last state: should the gateway know better later, that is told.
async fn lost(records: &Records, d: &Document, n: &News) -> Result<(), String> {
    let (org, provider, source) = (text(d, "org"), text(d, "provider"), text(d, "source"));
    let key = hash(&uuid::Uuid::new_v4().to_string());
    tell(records, &org, &provider, &key, Some(&source), n).await?;
    mark(records, d, n).await
}

/// Reads what a gateway settled in the last days and tells what is new. How many were new.
pub async fn read_settlements(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    days: i64,
) -> Result<usize, String> {
    let g = gateway::of(&conn.provider.id).ok_or("This is not a payment gateway.")?;
    let told: Collection<Document> = records.db.collection(TOLD);
    let since = gateway::now() / 1000 - days * 86_400;
    let known: Vec<Document> = told
        .find(doc! { "connection": &conn.id, "at": { "$gte": (since - 7 * 86_400) * 1000 } })
        .projection(doc! { "settlement": 1 })
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    let known: Vec<String> = known.iter().map(|d| text(d, "settlement")).collect();
    let at = At {
        ctx: &ext.ctx,
        conn,
    };
    let found = logged(
        records,
        conn,
        "settlements",
        g.settlements(at, since, &known),
    )
    .await
    .map_err(|e| e.text().to_owned())?;
    for one in &found {
        tell_settlement(records, conn, one).await?;
        let row = doc! { "_id": hash(&format!("{}|{}", conn.id, one.id)), "org": &conn.org, "connection": &conn.id,
        "settlement": &one.id, "at": one.at, "total": one.total, "currency": &one.currency };
        match told.insert_one(row).await {
            Err(e) if !store::duplicate(&e) => return Err(e.to_string()),
            _ => {}
        }
    }
    Ok(found.len())
}

async fn tell_settlement(records: &Records, conn: &Conn, one: &Settlement) -> Result<(), String> {
    let parts = one.payments.len().div_ceil(PART).max(1);
    for part in 0..parts {
        let some: Vec<_> = one.payments.iter().skip(part * PART).take(PART).collect();
        let key = hash(&format!("{}|{}|{part}", conn.id, one.id));
        let at = DateTime::from_millis(one.at)
            .try_to_rfc3339_string()
            .unwrap_or_default();
        let mut ev = Envelope::new(
            SETTLED,
            "integrations",
            &conn.org,
            "integrations@events",
            0,
            json!({ "id": key, "title": one.id, "changed": [], "source": null, "values": {
                "provider": conn.provider.id, "settlementId": one.id, "payments": some, "refunds": one.refunds,
                "total": one.total, "currency": one.currency, "settledAt": at,
                "bankReference": (!one.bank_reference.is_empty()).then_some(&one.bank_reference),
                "part": part + 1, "parts": parts } }),
        );
        ev.id = format!("settled-{key}");
        queue(records, &ev).await.map_err(|e| e.message)?;
    }
    Ok(())
}

/// The gateways whose settlements are to be read: once a day, and soon after a gateway said that it paid out.
pub async fn sweep_settlements(ext: &Integrations, records: &Records) -> Result<(), String> {
    let wrong = |e: mongodb::error::Error| e.to_string();
    let names: Vec<&str> = providers::registry()
        .providers
        .iter()
        .filter(|p| p.slot() == "payments")
        .map(|p| p.id.as_str())
        .collect();
    let all: Vec<Document> = store::coll(&records.db)
        .find(doc! { "provider": { "$in": names }, "active": { "$ne": false }, "status": Status::Connected.as_str() })
        .await
        .map_err(wrong)?
        .try_collect()
        .await
        .map_err(wrong)?;
    let reads: Collection<Document> = records.db.collection(READS);
    for c in &all {
        let id = text(c, "_id");
        let last = reads.find_one(doc! { "_id": &id }).await.map_err(wrong)?;
        let waits = last
            .as_ref()
            .and_then(|d| d.get_datetime("nextAt").ok())
            .is_some_and(|at| *at > DateTime::now());
        if waits {
            continue;
        }
        // The first time further back, so that a new connection starts with a month.
        let first = last
            .as_ref()
            .is_none_or(|d| d.get_datetime("readAt").is_err());
        let days = if first { 30 } else { 7 };
        let read = match store::open(&ext.vault, c) {
            Ok(conn) => read_settlements(ext, records, &conn, days).await,
            Err(e) => Err(e),
        };
        let mut set = doc! { "org": text(c, "org"), "nextAt": in_ms(if read.is_ok() { 24 * 60 * MINUTE } else { 60 * MINUTE }) };
        match read {
            Ok(_) => _ = set.insert("readAt", DateTime::now()),
            Err(e) => {
                tracing::warn!(org = %text(c, "org"), error = %e, "reading settlements failed")
            }
        }
        reads
            .update_one(doc! { "_id": &id }, doc! { "$set": set })
            .upsert(true)
            .await
            .map_err(wrong)?;
    }
    Ok(())
}
