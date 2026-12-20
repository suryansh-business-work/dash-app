//! Back-in-stock requests: a shopper leaves an email for a variant that ran out and gets one email when it can be
//! bought again.

use crate::in_tx;
use crate::notices::{Letter, page_url};
use crate::own;
use crate::products;
use crate::settings::Settings;
use crate::stock::called;
use crate::tx::{Save, Tx};
use crate::util::{bad_field, conflict, now_iso, s, yes};
use mongodb::bson::{Bson, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, Records};
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const MODULE: &str = "stock-alerts";
/// Who sends what nobody started.
const SWEEP: &str = "shop@ecomm";
/// The most emails of one run.
const BATCH: i64 = 500;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Detail {
    /// The variant's id; its SKU may change.
    variant: String,
}

/// Can this variant be bought now?
fn back(p: &crate::util::Values, v: &products::Variant) -> bool {
    s(p, "status") == "active"
        && v.active
        && (v.stock > 0 || !yes(p, "trackStock") || yes(p, "allowBackorder"))
}

/// Keeps a shopper's request. Asking again while one waits changes nothing.
pub async fn ask(
    records: &Records,
    org: &str,
    variant: &str,
    email: &str,
    actor: &Actor,
) -> ApiResult<()> {
    let email = email.trim().to_lowercase();
    if !is_email(&email) {
        return Err(bad_field("email", "Enter a full email address."));
    }
    in_tx!(records, org, actor, |tx| {
        let Some((p, v)) = products::by_variant(tx, variant).await? else {
            return Err(bad_field("variant", "This product is no longer there."));
        };
        if s(p.values(), "status") != "active" || !v.active {
            return Err(bad_field("variant", "This product is no longer there."));
        }
        if back(p.values(), &v) {
            return Err(conflict(format!(
                "{} can be bought now.",
                called(p.values(), &v)
            )));
        }
        let same =
            doc! { "values.email": &email, "values.status": "waiting", "detail.variant": &v.id };
        if !tx.all(MODULE, same).await?.is_empty() {
            return Ok(());
        }
        let mut r = Map::new();
        for (k, x) in [
            ("email", json!(email)),
            ("product", json!(p.id())),
            ("variant", json!(v.label())),
            ("sku", json!(v.sku)),
            ("status", json!("waiting")),
        ] {
            r.insert(k.into(), x);
        }
        let d = Detail { variant: v.id };
        tx.create(MODULE, &r, Some(&d), true).await?;
        Ok(())
    })
}

/// Writes the email of one request when its variant is back. False when it is not.
async fn answer(tx: &mut Tx<'_>, settings: &Settings, id: &str) -> ApiResult<bool> {
    let Some(r) = tx.maybe(MODULE, id).await? else {
        return Ok(false);
    };
    if s(r.values(), "status") != "waiting" {
        return Ok(false);
    }
    let variant = r.detail::<Detail>()?.variant;
    let Some((p, v)) = products::by_variant(tx, &variant).await? else {
        return Ok(false);
    };
    if !back(p.values(), &v) {
        return Ok(false);
    }
    let what = called(p.values(), &v);
    let letter = Letter {
        kind: "stock",
        subject: format!("{what} is back"),
        lines: vec![
            format!("{what} can be bought again."),
            "You asked us to tell you. We will not write about it again.".into(),
        ],
        button: settings.page.on.then(|| {
            let path = format!("/item/{}", s(p.values(), "slug"));
            ("See it in the shop", page_url(tx.org, &path))
        }),
        ..Letter::default()
    };
    letter.send(tx, settings, s(r.values(), "email")).await?;
    let mut values = r.values().clone();
    values.insert("status".into(), json!("sent"));
    values.insert("sentAt".into(), json!(now_iso()));
    tx.save::<Value>(MODULE, &r, &values, None, Save::Change)
        .await?;
    Ok(true)
}

/// Emails everybody who waits for something that is back, or only those who wait for `product`. Answers how many.
pub async fn send(
    records: &Records,
    org: &str,
    product: Option<&str>,
    actor: &Actor,
) -> ApiResult<i64> {
    let settings = Settings::of(records, org).await?;
    let mut waiting = doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": "waiting" };
    if let Some(p) = product {
        waiting.insert("values.product", p);
    }
    let coll = records.coll(MODULE);
    let products = coll.distinct("values.product", waiting.clone()).await?;
    // Only those whose product has something to sell, so that a long list of others is not read again and again.
    let mut ready = doc! { "orgId": org, "deletedAt": Bson::Null, "_id": { "$in": products }, "values.status": "active" };
    ready.extend(crate::collections::in_stock());
    let ready = records
        .coll(products::MODULE)
        .distinct("_id", ready)
        .await?;
    waiting.insert("values.product", doc! { "$in": ready });
    let mut sent = 0;
    for id in coll.distinct("_id", waiting).await? {
        let Some(id) = id.as_str().filter(|_| sent < BATCH) else {
            continue;
        };
        let done: ApiResult<bool> =
            in_tx!(records, org, actor, |tx| answer(tx, &settings, id).await);
        sent += i64::from(done?);
    }
    Ok(sent)
}

/// The same for every organization, on a clock.
pub async fn sweep(records: Records) -> Result<(), String> {
    own::every_shop(&records, |r, org| {
        Box::pin(async move {
            let by = Actor::person(SWEEP);
            send(r, org, None, &by).await.map(drop)
        })
    })
    .await
}
