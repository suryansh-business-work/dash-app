//! Tells every portal how the organization looks (`admin.brand.snapshot`, read by the engine's `brand.rs`): after each
//! save of the branding, and to a portal that starts. The pictures travel inside, so no portal has to ask Admin.

use crate::routes::settings_record;
use crate::settings::text;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::brand::{self, EVENT, PICTURE_MAX, PICTURES, fits};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{RecordView, Records};
use portal_engine::values::stamp;
use serde_json::{Map, Value, json};

const MODULE: &str = "branding";
/// What the portals call it, and the field it comes from.
const FIELDS: [(&str, &str); 13] = [
    ("name", "appName"),
    ("tagline", "tagline"),
    ("primary", "primaryColor"),
    ("accent", "accentColor"),
    ("primaryDark", "primaryColorDark"),
    ("accentDark", "accentColorDark"),
    ("colorMode", "colorMode"),
    ("supportEmail", "supportEmail"),
    ("supportPhone", "supportPhone"),
    ("website", "website"),
    ("termsUrl", "termsUrl"),
    ("privacyUrl", "privacyUrl"),
    ("emailFooter", "emailFooter"),
];

/// The pictures that are too large for the portals, in words.
pub fn too_large(values: &Map<String, Value>) -> Vec<String> {
    let names = [
        "The logo",
        "The logo on dark",
        "The favicon",
        "The email logo",
    ];
    PICTURES
        .iter()
        .zip(names)
        .filter(|(kind, _)| values.get(**kind).is_some_and(|f| f.is_object() && !fits(f)))
        .map(|(_, name)| {
            format!("{name} is not shown in portals and emails: use a PNG, JPEG, WebP or GIF of at most {} KB.", PICTURE_MAX / 1024)
        })
        .collect()
}

async fn values(records: &Records, org: &str, record: &RecordView) -> ApiResult<Value> {
    let mut out = json!({});
    for (name, field) in FIELDS {
        out[name] = json!(text(&record.values, field));
    }
    out["tokens"] = serde_json::from_str(text(&record.values, "tokens")).unwrap_or(Value::Null);
    let mut pictures = Map::new();
    for kind in PICTURES {
        let file = record.values.get(kind).unwrap_or(&Value::Null);
        if let Some(data) = brand::travelling(&records.db, org, file).await? {
            pictures.insert(kind.to_owned(), json!(data));
        }
    }
    out["pictures"] = json!(pictures);
    Ok(out)
}

/// Takes the brand over here and tells the other portals. A version always travels under the same event id.
pub async fn tell(records: &Records, org: &str) -> ApiResult<()> {
    let Some(record) = settings_record(records, org, MODULE, "key", "default").await? else {
        return Ok(());
    };
    let data = json!({ "title": "Brand", "values": values(records, org, &record).await? });
    let mut ev = Envelope::new(EVENT, &records.def.id, org, "", 0, data);
    ev.id = format!("brand-{}-{}", record.id, record.version);
    let row = records
        .coll(MODULE)
        .find_one(doc! { "_id": &record.id })
        .projection(doc! { "updatedAt": 1 })
        .await?;
    if let Some(at) = row.and_then(|r| r.get_datetime("updatedAt").copied().ok()) {
        ev.occurred_at = stamp(at);
    }
    let taken = brand::apply(records, org, &ev.occurred_at, &ev.data["values"]).await;
    taken.map_err(|e| ApiError::internal(&e))?;
    if records.events {
        let outbox = records.db.collection::<Document>(OUTBOX);
        // The same version may still wait there.
        outbox
            .replace_one(doc! { "_id": &ev.id }, ev.outbox_doc())
            .upsert(true)
            .await?;
        records.outbox_ready.notify_one();
    }
    Ok(())
}

/// [`tell`] for every organization that chose a brand.
pub async fn tell_all(records: &Records) -> ApiResult<()> {
    let chosen = doc! { "deletedAt": Bson::Null, "values.key": "default" };
    for org in records.coll(MODULE).distinct("orgId", chosen).await? {
        tell(records, org.as_str().unwrap_or_default()).await?;
    }
    Ok(())
}
