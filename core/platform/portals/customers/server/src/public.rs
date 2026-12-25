//! What customers use from the organization's apps (`/api/public/customers/{org}/…`), without a DashApp account: sign-in
//! with a code sent to their phone, who they are, their timeline, points, rewards and feedback. The key the app gets works
//! in every portal of the organization that serves customers (`portal_engine::customer`).

use crate::feedback::{self, Said};
use crate::kit::{Get, find, invalid, must, now_ms, patch, stamp, vals};
use crate::people::{self, Seen};
use crate::{notify, points, settings};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::customer::{
    HEADER, check_code, contact, fingerprint, new_code, new_key, open, remember, signed_in,
    use_code,
};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

pub const CODES: &str = "_customers_codes";
pub const LOOK: (&str, Limit) = ("customers.look", Limit::per_minute(120, 6000));
pub const SEND: (&str, Limit) = ("customers.code", Limit::per_minute(5, 300));
pub const WRITE: (&str, Limit) = ("customers.write", Limit::per_minute(30, 1200));
const SIGN_IN_MS: i64 = 90 * 86_400_000;

pub type Answer = ApiResult<Json<Value>>;
pub type St = State<AppState>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/customers/{{org}}{path}");
    Router::new()
        .route(&at(""), get(business))
        .route(&at("/code"), post(send_code))
        .route(&at("/verify"), post(verify))
        .route(&at("/me"), get(me).put(edit))
        .route(&at("/me/screens/{*route}"), get(crate::screens::screen))
        .route(&at("/me/rewards/{id}"), post(redeem))
        .route(&at("/me/feedback"), post(say))
        .route(&at("/me/logout"), post(logout))
        .merge(crate::leaving::router())
}

pub fn app() -> Actor {
    Actor::person("app@customers")
}

async fn business(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    open(&st, &h, &org, LOOK).await?;
    let name = portal_engine::tenancy::org_name(&st.records.db, &org).await?;
    let rules = settings::load(&st.records, &org).await?;
    Ok(Json(
        json!({ "name": name, "loyalty": rules.loyalty_on, "rewards": points::offers(&st.records, &org, 0.0).await? }),
    ))
}

#[derive(Deserialize)]
struct Ask {
    phone: String,
}

fn phone(raw: &str) -> ApiResult<String> {
    match contact(raw) {
        Ok(("phone", p)) => Ok(p),
        _ => Err(invalid("phone", "Enter your phone number.")),
    }
}

async fn send_code(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<Ask>,
) -> Answer {
    open(&st, &h, &org, SEND).await?;
    let phone = phone(&a.phone)?;
    let code = new_code(&st.records, CODES, &org, &phone).await?;
    notify::code(&st.records, &org, &phone, &code).await?;
    Ok(Json(json!({ "sent": true })))
}

#[derive(Deserialize)]
struct Verify {
    phone: String,
    code: String,
    /// For a customer seen for the first time.
    #[serde(default)]
    name: String,
    /// Which app and device, as the team sees it.
    #[serde(default)]
    app: String,
    #[serde(default)]
    device: String,
}

fn short(text: &str) -> String {
    text.trim().chars().take(80).collect()
}

async fn verify(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(v): Json<Verify>,
) -> Answer {
    open(&st, &h, &org, WRITE).await?;
    let records = &st.records;
    let phone = phone(&v.phone)?;
    let code = check_code(records, CODES, &org, &phone, &v.code).await?;
    let key = people::phone_key(&phone).unwrap_or_default();
    let known = people::by_key(records, &org, &key).await?;
    if known.is_none() && v.name.trim().is_empty() {
        return Err(invalid("name", "Tell us your name."));
    }
    if !use_code(records, CODES, code).await? {
        return Err(invalid(
            "code",
            "This code was used already. Ask for a new one.",
        ));
    }
    let customer = if let Some(c) = known {
        c
    } else {
        let seen = Seen {
            name: short(&v.name),
            phone: phone.clone(),
            email: String::new(),
        };
        let c = people::know(records, &org, &seen, &app()).await?;
        welcome(
            records,
            &org,
            c.ok_or_else(|| ApiError::not_found("No such customer."))?,
        )
        .await?
    };
    let session = new_key();
    let until = stamp(now_ms() + SIGN_IN_MS);
    let row = vals(json!({
        "name": customer.s("name"), "customer": customer.id, "phone": phone, "app": short(&v.app), "device": short(&v.device),
        "status": "active", "until": until, "keyHash": fingerprint(&session),
    }));
    records.create(&org, "sign-ins", &row, None, &app()).await?;
    remember(records, &org, &row).await?;
    Ok(Json(
        json!({ "session": session, "until": until, "customer": mine(&customer) }),
    ))
}

/// A customer who signed up by themselves: the start of their timeline, and the welcome points.
async fn welcome(records: &Records, org: &str, c: RecordView) -> ApiResult<RecordView> {
    let entry = vals(
        json!({ "title": "Joined in the app", "customer": c.id, "kind": "joined", "portal": "customers", "counted": false, "at": stamp(now_ms()) }),
    );
    records
        .create(org, "activity", &entry, None, &app())
        .await?;
    people::count(records, org, &c.id, &app()).await?;
    let rules = settings::load(records, org).await?;
    if rules.loyalty_on && rules.welcome_points > 0 {
        let why = points::Why {
            kind: "given",
            label: "Welcome",
            about: "welcome",
        };
        points::change(
            records,
            org,
            &c.id,
            f64::from(rules.welcome_points),
            &why,
            rules.expire_days,
            &app(),
        )
        .await?;
    }
    must(records, org, "customers", &c.id).await
}

/// What a customer sees of themselves: nothing the team noted.
fn mine(c: &RecordView) -> Value {
    json!({
        "id": c.id, "name": c.s("name"), "phone": c.s("phone"), "email": c.s("email"), "birthday": c.s("birthday"), "city": c.s("city"),
        "address": c.s("address"), "points": c.f("points"), "marketing": c.values.get("marketing") != Some(&json!(false)),
        "whatsapp": c.values.get("whatsapp") != Some(&json!(false)),
    })
}

pub async fn customer(
    st: &AppState,
    h: &HeaderMap,
    org: &str,
    limit: (&str, Limit),
) -> ApiResult<RecordView> {
    open(st, h, org, limit).await?;
    let who = signed_in(st, h, org).await?;
    must(&st.records, org, "customers", &who.id).await
}

async fn me(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let c = customer(&st, &h, &org, LOOK).await?;
    let page = people::page(&st.records, &org, &c.id).await?;
    let pick = |list: &str, keys: &[&str]| -> Vec<Value> {
        let rows = page[list].as_array().into_iter().flatten();
        let one = |r: &Value| {
            let mut out: serde_json::Map<String, Value> = keys
                .iter()
                .map(|k| ((*k).to_owned(), r["values"][k].clone()))
                .collect();
            out.insert("id".into(), r["id"].clone());
            out.insert("createdAt".into(), r["createdAt"].clone());
            Value::Object(out)
        };
        rows.filter(|r| r["values"]["kind"] != "note")
            .map(one)
            .collect()
    };
    Ok(Json(json!({
        "customer": mine(&c), "activity": pick("activity", &["title", "kind", "portal", "status", "amount", "at"]),
        "points": pick("points", &["label", "kind", "points", "balance", "expiresOn"]), "vouchers": pick("vouchers", &["code", "what", "status", "until"]),
        "feedback": pick("feedback", &["rating", "comment", "about", "reply"]), "rewards": points::offers(&st.records, &org, c.f("points")).await?,
    })))
}

const OWN: [&str; 7] = [
    "name",
    "email",
    "birthday",
    "city",
    "address",
    "marketing",
    "whatsapp",
];

async fn edit(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Value>,
) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    let changes = vals(body);
    if let Some(k) = changes.keys().find(|k| !OWN.contains(&k.as_str())) {
        return Err(invalid(k, "This cannot be changed here."));
    }
    let after = patch(&st.records, &org, "customers", &c.id, &changes, &app()).await?;
    Ok(Json(mine(&after)))
}

async fn redeem(State(st): St, h: HeaderMap, Path((org, id)): Path<(String, String)>) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    let v = points::redeem(&st.records, &org, &c.id, &id, &app()).await?;
    Ok(Json(
        json!({ "code": v.s("code"), "what": v.s("what"), "until": v.s("until") }),
    ))
}

async fn say(State(st): St, h: HeaderMap, Path(org): Path<String>, Json(s): Json<Said>) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    feedback::take(&st.records, &org, &c, &s, &app()).await?;
    Ok(Json(json!({ "thanks": true })))
}

async fn logout(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    customer(&st, &h, &org, WRITE).await?;
    let key = h
        .get(HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    for s in find(
        &st.records,
        &org,
        "sign-ins",
        json!({ "keyHash": fingerprint(key) }),
    )
    .await?
    {
        end(&st.records, &org, &s.id, &app()).await?;
    }
    Ok(Json(json!({ "signedOut": true })))
}

/// Ends a sign-in here and, by its event, in every other portal.
pub async fn end(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let after = patch(
        records,
        org,
        "sign-ins",
        id,
        &vals(json!({ "status": "ended" })),
        who,
    )
    .await?;
    remember(records, org, &after.values).await?;
    Ok(after)
}
