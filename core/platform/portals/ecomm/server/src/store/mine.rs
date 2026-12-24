//! A shopper's own order. Its number with the email or phone number it was placed with shows where it stands, with the
//! address and contact details covered. What changes something (cancelling, sending back, reviewing) needs the key the
//! browser got at the checkout, both the email and the phone number, or the account the order belongs to.

use super::{Answer, FORMS, PHOTOS, opened, read, robot, shopper};
use crate::accounts;
use crate::money;
use crate::notices::SHOPPER;
use crate::orders::{self, Detail, steps};
use crate::parcels;
use crate::products;
use crate::returns;
use crate::reviews;
use crate::settings::Settings;
use crate::tx::Stored;
use crate::util::{bad_field, conflict, iso, opt, s, yes};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files::{self, FileMeta};
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::media::IMAGE_TYPES;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const NOT_FOUND: &str = "We cannot find an order with these details.";

/// What a shopper shows for an order.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Proof {
    /// The order's number.
    order: String,
    key: String,
    email: String,
    phone: String,
}

impl Proof {
    /// The order of this number, for whoever it belongs to.
    pub(super) fn of(number: &str) -> Self {
        Self {
            order: number.to_owned(),
            ..Self::default()
        }
    }
}

fn same_phone(a: &str, b: &str) -> bool {
    let digits = |t: &str| -> String {
        let all: String = t.chars().filter(char::is_ascii_digit).collect();
        all.trim_start_matches('0').to_owned()
    };
    let (a, b) = (digits(a), digits(b));
    // With and without the country code.
    a.len().min(b.len()) >= 7 && (a.ends_with(&b) || b.ends_with(&a))
}

/// The order, and whether everything about it may be shown and changed.
async fn proven(
    records: &Records,
    org: &str,
    p: &Proof,
    who: Option<&Stored>,
) -> ApiResult<(Stored, Detail, bool)> {
    let missing = || ApiError::not_found(NOT_FOUND);
    let number = p.order.trim().to_uppercase();
    let filter = doc! { "orgId": org, "deletedAt": Bson::Null, "values.number": number };
    let found = records.coll(orders::MODULE).find_one(filter).await?;
    let o = found.map(Stored::new).ok_or_else(missing)?;
    let d: Detail = o.detail()?;
    let key = !p.key.is_empty() && d.key.as_deref() == Some(token_hash(&p.key).as_str());
    let email = opt(o.values(), "email").is_some_and(|e| p.email.trim().eq_ignore_ascii_case(e));
    let phone = opt(o.values(), "phone").is_some_and(|t| same_phone(&p.phone, t));
    let own = who.is_some_and(|c| opt(o.values(), "customer") == Some(c.id()));
    if key || email || phone || own {
        Ok((o, d, own || key || (email && phone)))
    } else {
        Err(missing())
    }
}

/// [`proven`] for a change.
pub(super) async fn owned(
    records: &Records,
    org: &str,
    p: &Proof,
    who: Option<&Stored>,
) -> ApiResult<(Stored, Detail)> {
    let (o, d, full) = proven(records, org, p, who).await?;
    if full {
        Ok((o, d))
    } else {
        Err(ApiError::forbidden(
            "Enter both the email and the phone number of the order to change something.",
        ))
    }
}

/// `asha@example.com` → `a***@example.com`.
fn covered(email: &str) -> String {
    match email.split_once('@') {
        Some((name, at)) => format!("{}***@{at}", name.chars().next().unwrap_or('*')),
        None => String::new(),
    }
}

async fn live(
    records: &Records,
    org: &str,
    module: &str,
    filter: Document,
) -> ApiResult<Vec<Stored>> {
    let mut all = doc! { "orgId": org, "deletedAt": Bson::Null };
    all.extend(filter);
    let docs: Vec<Document> = records
        .coll(module)
        .find(all)
        .sort(doc! { "createdAt": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(docs.into_iter().map(Stored::new).collect())
}

/// The order as its page shows it: without staff's names and notes.
pub(super) async fn view(
    records: &Records,
    org: &str,
    settings: &Settings,
    p: &Proof,
    who: Option<&Stored>,
) -> ApiResult<Value> {
    let (o, d, full) = proven(records, org, p, who).await?;
    let v = o.values();
    let status = s(v, "status");
    let sent = live(
        records,
        org,
        returns::MODULE,
        doc! { "values.order": o.id() },
    )
    .await?;
    let mut gone: HashMap<String, i64> = HashMap::new();
    for r in sent
        .iter()
        .filter(|r| s(r.values(), "status") != "rejected")
    {
        for l in r.detail::<returns::Detail>()?.lines {
            *gone.entry(l.variant).or_default() += l.quantity;
        }
    }
    let ids: Vec<&str> = d.lines.iter().map(|l| l.product.as_str()).collect();
    let there = doc! { "_id": { "$in": ids }, "values.status": "active" };
    let slugs: HashMap<String, Value> = live(records, org, products::MODULE, there)
        .await?
        .iter()
        .map(|p| (p.id().to_owned(), p.values()["slug"].clone()))
        .collect();
    let email = s(v, "email");
    let theirs = doc! { "orgId": org, "deletedAt": Bson::Null, "values.email": email };
    let reviewed = records
        .coll(reviews::MODULE)
        .distinct("values.product", theirs)
        .await?;
    let delivered = status == "delivered";
    let back = settings.returns_on && delivered && !returns::too_late(v, settings);
    let lines: Vec<Value> = d
        .lines
        .iter()
        .map(|l| {
            let left = l.quantity - gone.get(&l.variant).copied().unwrap_or(0);
            let done = reviewed.iter().any(|r| r.as_str() == Some(&l.product));
            let slug = slugs.get(&l.product);
            json!({
                "product": l.product, "variant": l.variant, "title": l.title(), "slug": slug, "image": l.image,
                "quantity": l.quantity, "price": money::major(l.price), "total": money::major(l.gross),
                "returnable": if back && l.returnable { left.max(0) } else { 0 },
                "review": full && settings.page.reviews && delivered && slug.is_some() && !done,
            })
        })
        .collect();
    let events: Vec<Value> = d
        .events
        .iter()
        .filter(|e| !matches!(e.kind.as_str(), "note" | "changed" | "parcel"))
        .map(|e| json!({ "at": e.at, "kind": e.kind, "text": e.text }))
        .collect();
    let couriers = records.choices(org, orders::MODULE, "courier");
    let courier = couriers.iter().find(|(k, _)| k == s(v, "courier"));
    let sending = parcels::for_shopper(records, org, &o).await?;
    let free = sending.free;
    let due = d.due(status == "cancelled");
    let cod = yes(v, "payOnDelivery");
    let pays = full && due > 0 && !cod && !d.test && settings.online.on;
    let note =
        (due > 0 && !cod && !d.quiet && settings.page.pay_later).then_some(&settings.page.pay_note);
    let mut returns = Vec::new();
    for r in &sent {
        let fetched = parcels::back::for_shopper(records, org, r.id()).await?;
        let r = r.values();
        returns.push(json!({
            "number": r["number"], "status": r["status"], "items": r["items"], "refundAmount": r["refundAmount"], "parcel": fetched,
        }));
    }
    let mut out = json!({
        "number": v["number"], "status": status, "paymentStatus": v["paymentStatus"], "placedAt": o.view.created_at,
        "lines": lines, "events": events, "full": full,
        "subtotal": money::major(d.subtotal), "discount": money::major(d.discount + d.points_worth), "onlineOff": money::major(d.online_off), "code": v["discountCode"],
        "shipping": money::major(d.shipping), "shippingName": d.shipping_name, "fee": money::major(d.fee),
        "tax": money::major(d.tax), "pricesIncludeTax": d.inclusive, "total": money::major(d.total),
        "due": money::major(due), "creditUsed": money::major(d.credit_used), "payOnDelivery": cod, "payNote": note,
        "payNow": pays, "refunding": money::major(d.refunding),
        "waitsUntil": d.pay_until.filter(|_| d.quiet && due > 0).map(|at| iso(DateTime::from_millis(at))),
        // Money can become store credit when there is a customer to have it.
        "toCredit": full && opt(v, "customer").is_some(), "test": d.test,
        "courier": courier.map(|(_, label)| label), "parcel": sending.first, "parcels": sending.all,
        "trackingNumber": v["trackingNumber"], "trackingUrl": v["trackingUrl"],
        "email": covered(email), "city": d.delivery.city,
        "canCancel": full && free && settings.page.may_cancel, "canReturn": full && back,
        "returns": returns,
    });
    if full {
        out["email"] = json!(email);
        out["name"] = v["customerName"].clone();
        out["phone"] = v["phone"].clone();
        out["delivery"] = json!(d.delivery);
    }
    Ok(out)
}

pub async fn find(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, FORMS).await?;
    let proof: Proof = read(body)?;
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    Ok(Json(
        view(&st.records, &org, &settings, &proof, who.as_ref()).await?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    proof: Proof,
}

/// The invoice of an order, to print or keep.
pub async fn invoice(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, FORMS).await?;
    let f: Asked = read(body)?;
    let records = &st.records;
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    let (o, _) = owned(records, &org, &f.proof, who.as_ref()).await?;
    if s(o.values(), "status") == "cancelled" {
        return Err(conflict("A cancelled order has no invoice."));
    }
    Ok(Json(orders::invoice(&o, &settings)?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CancelForm {
    proof: Proof,
    #[serde(default)]
    note: String,
}

pub async fn cancel(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, FORMS).await?;
    let f: CancelForm = read(body)?;
    let records = &st.records;
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    let (o, _) = owned(records, &org, &f.proof, who.as_ref()).await?;
    let sending = parcels::for_shopper(records, &org, &o).await?;
    if !sending.free || !settings.page.may_cancel {
        return Err(conflict(
            "This order can no longer be cancelled here. Please write to the shop.",
        ));
    }
    let why = "customer-asked";
    let offered = records.offered(&org, orders::MODULE, "cancelReason");
    let input = steps::Cancel {
        // Packed in this very moment: the shopper sees that instead.
        version: Some(o.view.version),
        why: offered
            .iter()
            .any(|(v, _)| v == why)
            .then(|| why.to_owned()),
        note: f.note,
        ..steps::Cancel::default()
    };
    steps::cancel(records, &org, o.id(), &input, &shopper()).await?;
    Ok(Json(
        view(records, &org, &settings, &f.proof, who.as_ref()).await?,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReturnForm {
    proof: Proof,
    lines: Vec<returns::LineInput>,
    why: Option<String>,
    #[serde(default)]
    comments: String,
    /// Store credit instead of the money.
    #[serde(default)]
    to_credit: bool,
    /// Ids that `photo` answered.
    #[serde(default)]
    photos: Vec<Shot>,
}

/// A photo of a return: its id, or the whole answer of the upload, as the app sends it. Null when none was taken.
#[derive(Deserialize)]
#[serde(untagged)]
enum Shot {
    Id(String),
    File { id: String },
    Nothing(()),
}

impl Shot {
    fn id(self) -> Option<String> {
        match self {
            Self::Id(id) | Self::File { id } => Some(id),
            Self::Nothing(()) => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhotoForm {
    proof: Proof,
    /// The picture in base64.
    photo: String,
}

/// The bytes that `text` says in base64.
fn decoded(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut bits, mut count) = (Vec::new(), 0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6 | u32::from(value)) & 0xff_ffff;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count & 0xff) as u8);
        }
    }
    Some(out)
}

/// Keeps a photo for a return that is asked for next; one that no return takes is gone after a day.
pub async fn photo(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, PHOTOS).await?;
    let f: PhotoForm = read(body)?;
    let records = &st.records;
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    let (o, _) = owned(records, &org, &f.proof, who.as_ref()).await?;
    let picture = decoded(&f.photo).unwrap_or_default();
    let kept = keep_photo(records, &org, &o, &picture).await?;
    Ok(Json(json!({ "id": kept.id })))
}

/// Keeps a photo of what comes back of an order.
pub(super) async fn keep_photo(
    records: &Records,
    org: &str,
    o: &Stored,
    picture: &[u8],
) -> ApiResult<FileMeta> {
    let mime = files::sniff(picture, "").filter(|m| IMAGE_TYPES.contains(m));
    let mime = mime.ok_or_else(|| bad_field("photos", "Choose a picture."))?;
    let name = photo_name(o);
    Ok(files::save(records, org, SHOPPER, &name, mime, picture).await?)
}

/// What a photo is called: it says the order, so that no return takes one of another order.
fn photo_name(o: &Stored) -> String {
    format!("Return of {}", s(o.values(), "number"))
}

pub async fn send_back(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, FORMS).await?;
    let f: ReturnForm = read(body)?;
    let records = &st.records;
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    let (o, _) = owned(records, &org, &f.proof, who.as_ref()).await?;
    let photos: Vec<String> = f.photos.into_iter().filter_map(Shot::id).collect();
    let theirs = files::lookup(&records.db, &org, &photos).await?;
    if theirs.values().any(|p| p.name != photo_name(&o)) {
        return Err(bad_field("photos", "Choose the photos once more."));
    }
    let input = returns::Input {
        order: o.id().to_owned(),
        lines: f.lines,
        why: f.why,
        comments: f.comments,
        late: false,
        to_credit: f.to_credit && opt(o.values(), "customer").is_some(),
        photos,
    };
    returns::open(records, &org, &input, false, &shopper()).await?;
    Ok(Json(
        view(records, &org, &settings, &f.proof, who.as_ref()).await?,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviewForm {
    proof: Proof,
    product: String,
    rating: i64,
    #[serde(default)]
    comment: String,
}

/// A review of something that was delivered; the shop looks at it before it is shown.
pub async fn review(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(mut body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, FORMS).await?;
    if robot(&mut body) {
        return Ok(Json(json!({ "ok": true })));
    }
    let f: ReviewForm = read(body)?;
    let records = &st.records;
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    let (o, d) = owned(records, &org, &f.proof, who.as_ref()).await?;
    if !settings.page.reviews {
        return Err(ApiError::not_found("The shop does not take reviews."));
    }
    let v = o.values();
    if s(v, "status") != "delivered" || !d.lines.iter().any(|l| l.product == f.product) {
        return Err(bad_field(
            "product",
            "Only what was delivered to you can be reviewed.",
        ));
    }
    let mut mine = Map::new();
    mine.insert("product".into(), json!(f.product));
    mine.insert("email".into(), v["email"].clone());
    if !records.all(&org, reviews::MODULE, &mine).await?.is_empty() {
        return Err(conflict("You already reviewed this product. Thank you."));
    }
    let input = reviews::Input {
        product: f.product,
        reviewer: s(v, "customerName").to_owned(),
        email: s(v, "email").to_owned(),
        rating: f.rating,
        comment: f.comment,
        show: false,
    };
    reviews::add(records, &org, &input, &shopper()).await?;
    Ok(Json(
        view(records, &org, &settings, &f.proof, who.as_ref()).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_and_covers() {
        assert!(same_phone("+91 98765 43210", "9876543210"));
        assert!(same_phone("098765-43210", "98765 43210"));
        assert!(!same_phone("3210", "9876543210"));
        assert!(!same_phone("", ""));
        assert_eq!(covered("asha@example.com"), "a***@example.com");
        assert_eq!(covered(""), "");
    }

    #[test]
    fn reads_base64() {
        for (text, said) in [
            ("", ""),
            ("Zg==", "f"),
            ("Zm8=", "fo"),
            ("Zm9vYmFy", "foobar"),
        ] {
            assert_eq!(decoded(text).unwrap(), said.as_bytes());
        }
        assert_eq!(decoded("+/+/").unwrap(), [0xfb, 0xff, 0xbf]);
        assert!(decoded("data:image/png").is_none());
    }
}
