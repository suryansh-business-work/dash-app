//! The shop page: what anyone can see and do without signing in once an organization opened it (`pageOn`). The hosted
//! pages are at `/p/{org}`; an organization's own website or app may call the same addresses under
//! `/api/public/shop/{org}` (any origin). No staff session counts here: a shopper shows that an order is theirs (see
//! [`mine`]) or signs in to the shop's own account (see [`account`]).

mod account;
mod app;
mod catalogue;
pub mod checkout;
pub mod head;
mod mine;
mod pay;
pub mod sections;
mod sellers;
pub mod video;

use crate::notices::{SHOPPER, shop_name};
use crate::settings::Settings;
use crate::util::{now_iso, opt, s, yes};
use crate::{alerts, collections, giftcards, menus, money, pictures, products, questions};
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::AsyncReadExt;
use mongodb::bson::{Bson, Document, doc, from_bson};
use mongodb::gridfs::GridFsBucket;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::i18n::{LANGUAGES, Language, SOURCE};
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::tenancy::{self, ORGS};
use portal_engine::values::is_id;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

type Answer = ApiResult<Json<Value>>;

const READS: (&str, Limit) = ("shop.read", Limit::per_minute(120, 6000));
const IMAGES: (&str, Limit) = ("shop.image", Limit::per_minute(600, 30_000));
/// Whatever writes, and whatever asks who somebody is.
const FORMS: (&str, Limit) = ("shop.form", Limit::per_minute(10, 600));
/// Photos of what comes back.
const PHOTOS: (&str, Limit) = ("shop.photo", Limit::per_minute(20, 600));
const CLOSED: &str = "This shop is not open.";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/public/shop/{org}", get(facts))
        .route("/public/shop/{org}/logo", get(logo))
        .route("/public/shop/{org}/texts/{locale}", get(texts))
        .route("/public/shop/{org}/images/{id}", get(image))
        .route("/public/shop/{org}/videos/{file}", get(video::show))
        .route("/public/shop/{org}/pages/{slug}", get(page))
        .route("/public/shop/{org}/home", get(catalogue::home))
        .route("/public/shop/{org}/products", get(catalogue::list))
        .route("/public/shop/{org}/deals", get(catalogue::deals))
        .route("/public/shop/{org}/suggest", get(catalogue::suggest))
        .route(
            "/public/shop/{org}/products/{slug}",
            get(catalogue::product),
        )
        .route(
            "/public/shop/{org}/products/{slug}/reviews",
            get(catalogue::reviews),
        )
        .route("/public/shop/{org}/sellers/{slug}", get(sellers::page))
        .route("/public/shop/{org}/delivery", post(checkout::delivery))
        .route("/public/shop/{org}/cart", post(checkout::cart))
        .route("/public/shop/{org}/orders", post(checkout::place))
        .route("/public/shop/{org}/orders/find", post(mine::find))
        .route("/public/shop/{org}/orders/cancel", post(mine::cancel))
        .route("/public/shop/{org}/orders/pay", post(pay::start))
        .route("/public/shop/{org}/orders/pay/state", post(pay::state))
        .route("/public/shop/{org}/orders/pay/stop", post(pay::stop))
        .route("/public/shop/{org}/phone", post(pay::phone))
        .route("/public/shop/{org}/phone/state", post(pay::phone_state))
        .route("/public/shop/{org}/orders/invoice", post(mine::invoice))
        .route("/public/shop/{org}/orders/photo", post(mine::photo))
        .route("/public/shop/{org}/orders/return", post(mine::send_back))
        .route("/public/shop/{org}/orders/review", post(mine::review))
        .route("/public/shop/{org}/alerts", post(alert))
        .route("/public/shop/{org}/questions", post(question))
        .route("/public/shop/{org}/newsletter", post(newsletter))
        .route("/public/shop/{org}/account", get(account::me))
        .route("/public/shop/{org}/account/code", post(account::ask))
        .route("/public/shop/{org}/account/verify", post(account::verify))
        .route(
            "/public/shop/{org}/account/password",
            post(account::password),
        )
        .route(
            "/public/shop/{org}/account/sign-out",
            post(account::sign_out),
        )
        .route("/public/shop/{org}/account/profile", post(account::profile))
        .route(
            "/public/shop/{org}/account/addresses",
            post(account::save_address),
        )
        .route(
            "/public/shop/{org}/account/addresses/delete",
            post(account::delete_address),
        )
        .route("/public/shop/{org}/account/orders", get(account::my_orders))
        .route(
            "/public/shop/{org}/account/returns",
            get(account::my_returns),
        )
        .route(
            "/public/shop/{org}/account/bag",
            get(account::my_bag).post(account::keep_bag),
        )
        .route("/public/shop/{org}/account/credit", get(account::my_credit))
        .route(
            "/public/shop/{org}/account/subscriptions",
            get(account::my_subscriptions).post(account::subscribe),
        )
        .route(
            "/public/shop/{org}/account/subscriptions/change",
            post(account::change_subscription),
        )
        .route("/public/shop/{org}/account/redeem", post(account::redeem))
        .route(
            "/public/shop/{org}/gift-cards",
            get(account::gift_cards).post(account::buy_gift_cards),
        )
        .route(
            "/public/shop/{org}/gift-cards/pay",
            post(account::pay_gift_cards),
        )
        .route(
            "/public/shop/{org}/gift-cards/pay/state",
            post(account::gift_cards_paid),
        )
        .route("/public/shop/{org}/cart/keep", post(account::keep_cart))
        .route(
            "/public/shop/{org}/cart/restore",
            post(account::restore_cart),
        )
        .route(
            "/public/shop/{org}/cart/stop",
            post(account::stop_reminders),
        )
        .merge(app::router())
}

/// The public routes that take files.
pub fn uploads() -> Router<AppState> {
    app::uploads()
}

/// The settings of an active organization that opened its shop page.
async fn opened(
    st: &AppState,
    headers: &HeaderMap,
    org: &str,
    limit: (&str, Limit),
) -> ApiResult<Settings> {
    let ip = client_ip(headers);
    st.limiter.check(limit.0, ip.as_deref(), org, limit.1)?;
    let active = doc! { "_id": org, "status": { "$nin": ["suspended", "deleted", "disabled"] } };
    let known = st
        .records
        .db
        .collection::<Document>(ORGS)
        .count_documents(active)
        .await?;
    let settings = Settings::of(&st.records, org).await?;
    if known == 1 && settings.page.on {
        Ok(settings)
    } else {
        Err(ApiError::not_found(CLOSED))
    }
}

fn read<T: DeserializeOwned>(body: Value) -> ApiResult<T> {
    serde_json::from_value(body).map_err(|_| {
        ApiError::bad_request("This could not be read. Reload the page and try again.")
    })
}

pub fn shopper() -> Actor {
    Actor::person(SHOPPER)
}

fn today() -> String {
    now_iso()[..10].to_owned()
}

/// The active records of a list, by position and then name.
async fn active(records: &Records, org: &str, module: &str) -> ApiResult<Vec<RecordView>> {
    let mut on = Map::new();
    on.insert("active".into(), json!(true));
    let mut all = records.all(org, module, &on).await?;
    all.sort_by_key(|r| {
        (
            crate::util::int(&r.values, "position"),
            s(&r.values, "name").to_lowercase(),
        )
    });
    Ok(all)
}

/// The id of a field's first file.
fn picture<'a>(v: &'a Map<String, Value>, key: &str) -> &'a Value {
    let file = &v.get(key).unwrap_or(&Value::Null);
    if file.is_array() {
        &file[0]["id"]
    } else {
        &file["id"]
    }
}

/// The collections shoppers see today.
async fn shown_collections(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let mut all = active(records, org, collections::MODULE).await?;
    let today = today();
    all.retain(|c| collections::is_on(&c.values, &today));
    Ok(all)
}

/// Everything the frame of the shop needs: who it is, what it has, how one pays.
async fn facts(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let settings = opened(&st, &h, &org, READS).await?;
    let records = &st.records;
    let logo = tenancy::logo(&records.db, &org).await?.is_some();
    let categories: Vec<Value> = active(records, &org, "categories")
        .await?
        .iter()
        .map(|c| {
            let v = &c.values;
            json!({
                "id": c.id, "slug": v["slug"], "name": v["name"], "parent": v["parent"], "description": v["description"],
                "image": picture(v, "image"), "menu": yes(v, "showInMenu"),
            })
        })
        .collect();
    let named = |list: Vec<RecordView>, picture_of: &str| -> Vec<Value> {
        list.iter()
            .map(|r| json!({ "slug": r.values["slug"], "name": r.values["name"], "description": r.values["description"], "image": picture(&r.values, picture_of) }))
            .collect()
    };
    let brands = named(active(records, &org, "brands").await?, "logo");
    let collections = named(shown_collections(records, &org).await?, "image");
    let mut cheaper = catalogue::on_sale(&org);
    cheaper.extend(collections::cheaper_by(0));
    let cheaper = records.coll(products::MODULE).find_one(cheaper).await?;
    let pages: Vec<Value> = active(records, &org, "pages")
        .await?
        .iter()
        .map(|p| json!({ "slug": p.values["slug"], "title": p.values["title"], "footer": yes(&p.values, "showInFooter") }))
        .collect();
    let options = |module: &str, field: &str| -> Vec<Value> {
        records
            .offered(&org, module, field)
            .iter()
            .map(|(value, label)| json!({ "value": value, "label": label }))
            .collect()
    };
    let p = &settings.page;
    let mut out = json!({
        "name": shop_name(records, &org, &settings).await?,
        "logo": logo.then(|| format!("/api/public/shop/{org}/logo")),
        "open": settings.open, "currency": records.currency(&org),
        "tagline": p.tagline, "announcement": p.announcement,
        "email": settings.email, "phone": settings.phone, "address": settings.address,
        "legalName": settings.legal_name, "taxNumber": settings.tax_number,
        "whatsapp": p.whatsapp, "socialLinks": p.social_links,
        "categories": categories, "brands": brands, "collections": collections, "pages": pages,
        "productTypes": options("products", "productType"), "returnReasons": options("returns", "reason"),
        "pricesIncludeTax": settings.prices_include_tax, "minOrder": money::major(settings.min_order),
        "maxPerLine": settings.max_per_line,
        "returnsOn": settings.returns_on, "returnDays": settings.return_days,
        "codOn": p.cod, "payLaterOn": p.pay_later, "payNote": p.pay_note,
        "reviewsOn": p.reviews, "alertsOn": p.alerts,
        "accountsOn": settings.accounts.on, "guestCheckout": settings.accounts.guests,
        "creditOn": settings.credit.on, "giftCardsOn": settings.gifts.on && !p.test,
        "cartsOn": settings.carts.on && !p.test,
        "nudge": settings.carts.nudge.then(|| json!({ "minutes": settings.carts.nudge_minutes, "seconds": settings.carts.nudge_seconds })),
        "referralsOn": settings.referrals.on,
        "subscriptionsOn": settings.subscriptions.on && !p.test,
        "testOn": p.test, "dealsOn": cheaper.is_some(), "links": menus::shown(records, &org).await?, "occasion": occasion(records, &org).await?,
    });
    for (key, value) in [
        ("seoTitle", &p.seo_title),
        ("seoDescription", &p.seo_description),
        ("sharePicture", &p.share_picture),
    ] {
        out[key] = json!(value);
    }
    out["onlineOn"] = json!(settings.online.on && !p.test);
    out["onlinePercent"] = json!(settings.online.percent);
    let topics = questions::TOPICS.map(|(value, label)| json!({ "value": value, "label": label }));
    out["topics"] = json!(topics);
    out["codCode"] = json!(!settings.online.code.is_empty());
    let (languages, language) = languages(records, &org).await?;
    out["languages"] = json!(languages);
    out["language"] = json!(language);
    Ok(Json(out))
}

/// The languages the page can be read in, and the one it starts with. None where the organization chose none in the
/// Localization portal: then everything is in English.
async fn languages(records: &Records, org: &str) -> ApiResult<(Vec<Language>, String)> {
    let found = records
        .db
        .collection::<Document>(LANGUAGES)
        .find_one(doc! { "_id": org })
        .await?
        .unwrap_or_default();
    let all: Vec<Language> = found
        .get("languages")
        .and_then(|l| from_bson(l.clone()).ok())
        .unwrap_or_default();
    let first = found.get_str("default").unwrap_or(SOURCE).to_owned();
    Ok((all, first))
}

/// The page's texts in one of its languages. The words that differ in a list of the staff are not for shoppers.
async fn texts(
    State(st): State<AppState>,
    Path((org, locale)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    opened(&st, &h, &org, READS).await?;
    let (all, _) = languages(&st.records, &org).await?;
    if !all.iter().any(|l| l.code == locale) {
        return Err(ApiError::not_found("The shop has no such language."));
    }
    let bundle = st.records.texts(&org, &locale).await?;
    Ok(Json(json!({ "texts": bundle.texts })))
}

/// How the shop dresses up today: the first occasion whose days it is.
async fn occasion(records: &Records, org: &str) -> ApiResult<Value> {
    let today = today();
    let all = active(records, org, "occasions").await?;
    let now = all.iter().find(|o| {
        let from = opt(&o.values, "from").is_none_or(|d| *d <= *today);
        from && opt(&o.values, "until").is_none_or(|d| *d >= *today)
    });
    Ok(now.map_or(Value::Null, |o| {
        let v = &o.values;
        json!({
            "name": v["name"], "greeting": v["greeting"], "announcement": v["announcement"], "colour": v["colour"],
            "effect": v["effect"], "background": picture(v, "background"), "logo": picture(v, "logo"),
        })
    }))
}

/// Headers of something a browser may keep and must not run.
fn kept(mime: &str, seconds: u32) -> [(header::HeaderName, HeaderValue); 4] {
    let value = |t: &str| HeaderValue::from_str(t).unwrap_or(HeaderValue::from_static("image/png"));
    [
        (header::CONTENT_TYPE, value(mime)),
        (
            header::CACHE_CONTROL,
            value(&format!("public, max-age={seconds}")),
        ),
        (
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; sandbox"),
        ),
        (
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ),
    ]
}

async fn logo(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> ApiResult<Response> {
    opened(&st, &h, &org, IMAGES).await?;
    let (mime, bytes) = tenancy::logo(&st.records.db, &org)
        .await?
        .ok_or_else(|| ApiError::not_found("No logo."))?;
    Ok((kept(&mime, 3600), bytes).into_response())
}

/// A photo, as long as something shoppers see uses it.
async fn image(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> ApiResult<Response> {
    opened(&st, &h, &org, IMAGES).await?;
    let missing = || ApiError::not_found("No such image.");
    if !is_id(&id) {
        return Err(missing());
    }
    let records = &st.records;
    // What a section of the page shows is kept apart from the files of records.
    if let Some(mime) = pictures::kind(records, &org, &id).await? {
        return Ok(sent(pictures::bucket(records), id, &mime).await?);
    }
    let mut used = false;
    for (module, field, on) in [
        ("products", "images", ("status", json!("active"))),
        ("categories", "image", ("active", json!(true))),
        ("brands", "logo", ("active", json!(true))),
        (collections::MODULE, "image", ("active", json!(true))),
        (giftcards::DESIGNS, "image", ("active", json!(true))),
        ("occasions", "background", ("active", json!(true))),
        ("occasions", "logo", ("active", json!(true))),
    ] {
        let shown = mongodb::bson::to_bson(&on.1).unwrap_or(Bson::Null);
        let filter = doc! { "orgId": &org, "deletedAt": Bson::Null, format!("values.{}", on.0): shown, format!("values.{field}.id"): &id };
        used = used || records.coll(module).count_documents(filter).await? > 0;
    }
    let ids = [id.clone()];
    let meta = files::lookup(&records.db, &org, &ids).await?.remove(&id);
    let Some(meta) = meta.filter(|m| used && m.mime.starts_with("image/")) else {
        return Err(missing());
    };
    Ok(sent(files::bucket(&records.db), id, &meta.mime).await?)
}

/// A stored picture, part by part.
pub async fn sent(
    from: GridFsBucket,
    id: String,
    mime: &str,
) -> Result<Response, mongodb::error::Error> {
    let reader = from.open_download_stream(Bson::String(id)).await?;
    let stream = futures::stream::try_unfold(reader, |mut r| async move {
        let mut part = vec![0_u8; 64 * 1024];
        let n = r.read(&mut part).await?;
        part.truncate(n);
        Ok::<_, std::io::Error>((n > 0).then(|| (Bytes::from(part), r)))
    });
    // A file never changes under its id.
    Ok((kept(mime, 604_800), Body::from_stream(stream)).into_response())
}

/// A page of the shop, such as About us.
async fn page(
    State(st): State<AppState>,
    Path((org, slug)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    opened(&st, &h, &org, READS).await?;
    let all = active(&st.records, &org, "pages").await?;
    let p = all
        .iter()
        .find(|p| opt(&p.values, "slug") == Some(&slug))
        .ok_or_else(|| ApiError::not_found("There is no such page."))?;
    Ok(Json(json!({
        "title": p.values["title"], "content": p.values["content"], "updatedAt": p.updated_at,
    })))
}

/// `website` is a field people never see: whatever fills it in is a robot, which gets a thank-you and nothing else.
fn robot(body: &mut Value) -> bool {
    body.as_object_mut()
        .and_then(|b| b.remove("website"))
        .is_some_and(|w| w.as_str().is_some_and(|t| !t.is_empty()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AlertForm {
    variant: String,
    email: String,
}

async fn alert(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(mut body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, FORMS).await?;
    if !settings.page.alerts {
        return Err(ApiError::not_found("The shop does not send these emails."));
    }
    if !robot(&mut body) {
        let f: AlertForm = read(body)?;
        alerts::ask(&st.records, &org, &f.variant, &f.email, &shopper()).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

/// A question from the contact page.
async fn question(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(mut body): Json<Value>,
) -> Answer {
    opened(&st, &h, &org, FORMS).await?;
    if !robot(&mut body) {
        questions::ask(&st.records, &org, &read(body)?, &shopper()).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

async fn newsletter(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(mut body): Json<Value>,
) -> Answer {
    opened(&st, &h, &org, FORMS).await?;
    if !robot(&mut body) {
        questions::sign_up(&st.records, &org, &read(body)?, &shopper()).await?;
    }
    Ok(Json(json!({ "ok": true })))
}
