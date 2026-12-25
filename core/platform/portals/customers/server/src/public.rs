//! What customers use from the organization's apps (`/api/public/customers/{org}/…`), without a DashApp account: sign-in
//! with a code sent to their phone, who they are, their timeline, points, rewards and feedback. The key the app gets works
//! in every portal of the organization that serves customers (`portal_engine::customer`).

use crate::feedback::{self, Said};
use crate::kit::{Get, find, invalid, must, now_ms, patch, stamp, vals};
use crate::people::{self, Seen};
use crate::wishes::on;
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
/// A guest looking around opens a few businesses in a minute, no program a hundred.
const HOP: (&str, Limit) = ("customers.hop", Limit::per_minute(10, 600));
const SIGN_IN_MS: i64 = 90 * 86_400_000;

pub type Answer = ApiResult<Json<Value>>;
pub type St = State<AppState>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/customers/{{org}}{path}");
    Router::new()
        .route(&at(""), get(business))
        .route(&at("/code"), post(send_code))
        .route(&at("/verify"), post(verify))
        .route(&at("/hop"), post(hop))
        .route(&at("/me"), get(me).put(edit))
        .route(&at("/me/screens/{*route}"), get(crate::screens::screen))
        .route(&at("/me/rewards/{id}"), post(redeem))
        .route(&at("/me/feedback"), post(say))
        .route(&at("/me/logout"), post(logout))
        .merge(crate::leaving::router())
        .merge(crate::devices::router())
        .merge(crate::contact::router())
        .merge(crate::referrals::router())
        .merge(crate::privacy::router())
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
    #[serde(default)]
    phone: String,
    /// Instead of the phone, for a customer who confirmed one.
    #[serde(default)]
    email: String,
}

fn phone(raw: &str) -> ApiResult<String> {
    match contact(raw) {
        Ok(("phone", p)) => Ok(p),
        _ => Err(invalid("phone", "Enter your phone number.")),
    }
}

/// Who signs in, `(phone or email, which one)`: by the email when there is one.
fn who(phone_typed: &str, email: &str) -> ApiResult<(&'static str, String)> {
    if email.trim().is_empty() {
        return Ok(("phone", phone(phone_typed)?));
    }
    match contact(email) {
        Ok(("email", e)) => Ok(("email", e)),
        _ => Err(invalid("email", "Enter your email.")),
    }
}

async fn send_code(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<Ask>,
) -> Answer {
    open(&st, &h, &org, SEND).await?;
    let (kind, to) = who(&a.phone, &a.email)?;
    let code = new_code(&st.records, CODES, &org, &to).await?;
    let channel = if kind == "phone" { "whatsapp" } else { kind };
    notify::code(&st.records, &org, (channel, &to), &code).await?;
    Ok(Json(json!({ "sent": true })))
}

#[derive(Deserialize)]
struct Verify {
    #[serde(default)]
    phone: String,
    #[serde(default)]
    email: String,
    code: String,
    /// For a customer seen for the first time.
    #[serde(default)]
    name: String,
    /// Which app and device, as the team sees it.
    #[serde(default)]
    app: String,
    #[serde(default)]
    device: String,
    /// The code of the friend who sent a new customer.
    #[serde(default)]
    referral: String,
}

pub fn short(text: &str) -> String {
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
    let (kind, to) = who(&v.phone, &v.email)?;
    let code = check_code(records, CODES, &org, &to, &v.code).await?;
    let known = crate::contact::holder(records, &org, kind, &to).await?;
    // An email is only a second way in: it was confirmed by someone who is here with their phone.
    let phone = match &known {
        _ if kind == "phone" => to,
        Some(c) => c.s("phone").to_owned(),
        None => {
            return Err(invalid(
                "email",
                "Nobody confirmed this email here. Sign in with your phone, then confirm it under My email.",
            ));
        }
    };
    if known.is_none() && v.name.trim().is_empty() {
        return Err(invalid("name", "Tell us your name."));
    }
    if !use_code(records, CODES, code).await? {
        return Err(invalid(
            "code",
            "This code was used already. Ask for a new one.",
        ));
    }
    let new = known.is_none();
    if let Some(c) = &known {
        end_hopped(records, &org, &c.id).await?;
    }
    let comer = Comer {
        name: &v.name,
        app: &v.app,
        device: &v.device,
        hopped: false,
    };
    let entered = enter(records, &org, known, phone, &comer).await?;
    if new && !v.referral.trim().is_empty() {
        let id = entered.0["customer"]["id"].as_str().unwrap_or_default();
        let c = must(records, &org, "customers", id).await?;
        // A code that is wrong does not keep anybody out; it can be given again on the page of friends.
        if let Err(e) = crate::referrals::join(records, &org, &c, &v.referral).await {
            tracing::info!(org, error = %e.message, "a friend's code was not taken");
        }
    }
    Ok(entered)
}

/// Who comes in, and on what.
struct Comer<'a> {
    name: &'a str,
    app: &'a str,
    device: &'a str,
    /// On the word of another business, without a code of this one.
    hopped: bool,
}

/// Gives someone a session at `org`; who is not `known` there becomes its customer.
async fn enter(
    records: &Records,
    org: &str,
    known: Option<RecordView>,
    phone: String,
    by: &Comer<'_>,
) -> Answer {
    let customer = if let Some(c) = known {
        c
    } else {
        let seen = Seen {
            name: short(by.name),
            phone: phone.clone(),
            email: String::new(),
        };
        let c = people::know(records, org, &seen, &app()).await?;
        let c = c.ok_or_else(|| ApiError::not_found("No such customer."))?;
        welcome(records, org, c).await?
    };
    let session = new_key();
    let until = stamp(now_ms() + SIGN_IN_MS);
    let row = vals(json!({
        "name": customer.s("name"), "customer": customer.id, "phone": phone, "app": short(by.app), "device": short(by.device),
        "status": "active", "hopped": by.hopped, "until": until, "keyHash": fingerprint(&session),
    }));
    records.create(org, "sign-ins", &row, None, &app()).await?;
    remember(records, org, &row).await?;
    Ok(Json(
        json!({ "session": session, "until": until, "customer": mine(&customer) }),
    ))
}

#[derive(Deserialize)]
struct Hop {
    /// The organization the session of the header is for.
    from: String,
    #[serde(default)]
    app: String,
    #[serde(default)]
    device: String,
}

/// From one business to another in an app that has many: who is new here comes in without another code, as the phone was
/// proven at `from`, and the session there goes on. That proof is only the word of `from`, whose team can read the codes
/// it sends, so it never opens what this business has of a customer already: that takes a code of its own.
async fn hop(State(st): St, h: HeaderMap, Path(org): Path<String>, Json(v): Json<Hop>) -> Answer {
    open(&st, &h, &org, HOP).await?;
    let there = customer(&st, &h, &v.from, LOOK).await?;
    let phone = signed_in(&st, &h, &v.from).await?.phone;
    let key = people::phone_key(&phone).unwrap_or_default();
    let known = people::by_key(&st.records, &org, &key).await?;
    if known.is_some() {
        return Err(invalid(
            "code",
            "You are a customer here already. Enter the code we send you.",
        ));
    }
    let comer = Comer {
        name: there.s("name"),
        app: &v.app,
        device: &v.device,
        hopped: true,
    };
    enter(&st.records, &org, None, phone, &comer).await
}

/// Whoever comes with a code of this business is the customer; a session on another's word ends.
async fn end_hopped(records: &Records, org: &str, customer: &str) -> ApiResult<()> {
    let on_a_word = json!({ "customer": customer, "status": "active", "hopped": true });
    for s in find(records, org, "sign-ins", on_a_word).await? {
        end(records, org, &s.id, &app()).await?;
    }
    Ok(())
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
        "address": c.s("address"), "points": c.f("points"), "marketing": on(&c.values, "marketing"),
        "whatsapp": on(&c.values, "whatsapp"), "emails": on(&c.values, "emails"), "sms": on(&c.values, "sms"), "muted": c.list("muted"),
        "tracking": on(&c.values, "tracking"), "emailConfirmed": !c.s("emailKey").is_empty(), "photo": c.values.get("photo"),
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

const OWN: [&str; 12] = [
    "name",
    "email",
    "birthday",
    "city",
    "address",
    "marketing",
    "whatsapp",
    "emails",
    "sms",
    "muted",
    "optOut",
    "tracking",
];

async fn edit(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Value>,
) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    let mut changes = vals(body);
    if let Some(k) = changes.keys().find(|k| !OWN.contains(&k.as_str())) {
        return Err(invalid(k, "This cannot be changed here."));
    }
    // Another email is not confirmed yet.
    if changes.contains_key("email") && changes.s("email").trim().to_lowercase() != c.s("emailKey")
    {
        changes.insert("emailKey".into(), json!(null));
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
    let this = json!({ "keyHash": key_hash(&h) });
    for s in find(&st.records, &org, "sign-ins", this).await? {
        end(&st.records, &org, &s.id, &app()).await?;
    }
    Ok(Json(json!({ "signedOut": true })))
}

/// The fingerprint of the key that came with the request: which sign-in it is.
pub fn key_hash(h: &HeaderMap) -> String {
    let key = h.get(HEADER).and_then(|v| v.to_str().ok());
    fingerprint(key.unwrap_or_default())
}

/// Ends a sign-in here and, by its event, in every other portal. Its phone gets no push any more.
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
    crate::phones::forget(records, org, after.s("keyHash")).await?;
    Ok(after)
}
