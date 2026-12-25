//! A customer moves to another phone number, or confirms their email, with a code sent to it (`profile/phone`,
//! `profile/email`); and their photo (`profile/photo`). A confirmed email signs the same customer in, next to the phone.

use crate::kit::{Get, find, invalid, locked, patch, vals};
use crate::notify;
use crate::people::{self, phone_key};
use crate::public::{Answer, CODES, LOOK, SEND, WRITE, app, customer};
use crate::screens::Page;
use axum::extract::{Multipart, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use dashapp_sdui::ui::{button, capture, column, image, submit, text, text_field};
use dashapp_sdui::{Action, Condition, Screen, signal, tone};
use portal_engine::customer::{check_code, contact, new_code, remember, signed_in, use_code};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

const PHOTO_BYTES: usize = 5 * 1024 * 1024;
type St = State<AppState>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/public/customers/{org}/me/contact/code", post(code))
        .route("/public/customers/{org}/me/contact", post(change))
        .route(
            "/public/customers/{org}/me/photo",
            get(photo).delete(no_photo),
        )
}

/// A photo is larger than other requests.
pub fn uploads() -> Router<AppState> {
    Router::new().route("/public/customers/{org}/me/new-photo", post(new_photo))
}

#[derive(Deserialize)]
struct Change {
    /// The new phone number, or the email.
    contact: String,
    #[serde(default)]
    code: String,
}

/// Codes to change something are not codes to sign in.
fn meant(to: &str) -> String {
    format!("change:{to}")
}

async fn code(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<Change>,
) -> Answer {
    let c = customer(&st, &h, &org, SEND).await?;
    let (kind, to) = contact(&a.contact)?;
    if kind == "phone" && phone_key(&to).as_deref() == Some(c.s("phoneKey")) {
        return Err(invalid("contact", "This is your number already."));
    }
    let code = new_code(&st.records, CODES, &org, &meant(&to)).await?;
    let channel = if kind == "phone" { "whatsapp" } else { "email" };
    notify::code(&st.records, &org, (channel, &to), &code).await?;
    Ok(Json(json!({ "sent": true })))
}

async fn change(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<Change>,
) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    let records = &st.records;
    let (kind, to) = contact(&a.contact)?;
    let code = check_code(records, CODES, &org, &meant(&to), &a.code).await?;
    // What a session proves is its own phone. After the team gave this customer another one, it proves nothing about that.
    let proven = signed_in(&st, &h, &org).await?.phone;
    if kind == "email" && phone_key(&proven).as_deref() != Some(c.s("phoneKey")) {
        return Err(invalid("contact", "Sign in again with your phone first."));
    }
    let after = locked(records, &org, "people", async {
        if let Some(other) = holder(records, &org, kind, &to).await?
            && other.id != c.id
        {
            let what = if kind == "phone" { "number" } else { "email" };
            return Err(invalid(
                "contact",
                format!("Another customer has this {what}. Sign out and sign in with it."),
            ));
        }
        if !use_code(records, CODES, code).await? {
            return Err(invalid(
                "code",
                "This code was used already. Ask for a new one.",
            ));
        }
        let v = if kind == "phone" {
            json!({ "phone": to, "phoneKey": phone_key(&to) })
        } else {
            json!({ "email": to, "emailKey": to })
        };
        patch(records, &org, "customers", &c.id, &vals(v), &app()).await
    })
    .await?;
    if kind == "phone" {
        moved(records, &org, &c, &to).await?;
    }
    Ok(Json(
        json!({ "phone": after.s("phone"), "email": after.s("email") }),
    ))
}

/// The customer who proved that a phone or an email is theirs.
pub async fn holder(
    records: &Records,
    org: &str,
    kind: &str,
    to: &str,
) -> ApiResult<Option<RecordView>> {
    if kind == "phone" {
        return people::by_key(records, org, &phone_key(to).unwrap_or_default()).await;
    }
    let same = find(records, org, "customers", json!({ "emailKey": to })).await?;
    Ok(same.into_iter().next())
}

/// Every device signed in with the old number goes on with the new one, in the other portals too.
async fn moved(records: &Records, org: &str, was: &RecordView, phone: &str) -> ApiResult<()> {
    let open = json!({ "customer": was.id, "status": "active" });
    for s in find(records, org, "sign-ins", open).await? {
        if phone_key(s.s("phone")).as_deref() == Some(was.s("phoneKey")) {
            let v = vals(json!({ "phone": phone }));
            let after = patch(records, org, "sign-ins", &s.id, &v, &app()).await?;
            remember(records, org, &after.values).await?;
        }
    }
    Ok(())
}

/// `profile/phone` and `profile/email`: where to, then the code.
pub fn screen(p: &Page<'_>, kind: &str) -> Screen {
    let c = &p.who;
    let phone = kind == "phone";
    let (id, title, label, now, first) = if phone {
        let now = format!("Your number is {}.", c.s("phone"));
        (
            "customer-phone",
            "Change my number",
            "New phone number",
            now,
            "",
        )
    } else {
        let now = if !c.s("emailKey").is_empty() {
            "This email is confirmed. You can sign in with it, too."
        } else {
            "Confirm your email. Then you can also sign in with it, without your phone."
        };
        (
            "customer-email",
            "My email",
            "Email",
            now.to_owned(),
            c.s("email"),
        )
    };
    let body = |more: bool| {
        let mut b = json!({ "contact": signal("change.contact") });
        if more {
            b["code"] = signal("change.code");
        }
        b
    };
    let ask = Action::send(
        "POST",
        p.at("/contact/code"),
        body(false),
        "change",
        vec![
            Action::set("change.sent", true),
            Action::toast("We sent you a code", tone::SUCCESS),
        ],
    );
    let done = Action::send(
        "POST",
        p.at("/contact"),
        body(true),
        "change",
        vec![
            Action::toast("Saved", tone::SUCCESS),
            Action::navigate("profile"),
        ],
    );
    let field = text_field("change.contact", label, "change.errors", "contact");
    let parts = [
        text(now, "body"),
        if phone {
            field
        } else {
            field.set("inputType", "email")
        },
        submit(
            "Send me a code",
            "change.busy",
            Some(Condition::not_empty("change.contact")),
            vec![ask],
        ),
        text_field(
            "change.code",
            "The code we sent there",
            "change.errors",
            "code",
        )
        .visible_when(Condition::truthy("change.sent")),
        submit(
            "Confirm",
            "change.busy",
            Some(Condition::not_empty("change.code")),
            vec![done],
        )
        .visible_when(Condition::truthy("change.sent")),
    ];
    let state = [
        ("contact", json!(first)),
        ("code", json!("")),
        ("sent", json!(false)),
    ];
    Screen::new(id, title, column(parts)).form("change", &state)
}

async fn new_photo(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    mut parts: Multipart,
) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    let bad = |e: axum::extract::multipart::MultipartError| ApiError::bad_request(e.body_text());
    let (mut name, mut bytes) = (String::new(), vec![]);
    while let Some(part) = parts.next_field().await.map_err(bad)? {
        if part.name() == Some("file") {
            name = files::clean_name(part.file_name().unwrap_or("photo"));
            bytes = part.bytes().await.map_err(bad)?.to_vec();
        }
    }
    if bytes.len() > PHOTO_BYTES {
        return Err(invalid("photo", "This photo is larger than 5 MB."));
    }
    let mime = files::sniff(&bytes, &name)
        .filter(|m| ["image/png", "image/jpeg", "image/webp"].contains(m));
    let mime = mime.ok_or_else(|| invalid("photo", "This is no photo. Take another one."))?;
    let by = format!("customer:{}", c.id);
    let kept = files::save(&st.records, &org, &by, &name, mime, &bytes).await?;
    set_photo(&st.records, &org, &c.id, kept.json()).await?;
    Ok(Json(kept.json()))
}

async fn set_photo(records: &Records, org: &str, id: &str, photo: Value) -> ApiResult<()> {
    let v = vals(json!({ "photo": photo }));
    patch(records, org, "customers", id, &v, &app()).await?;
    Ok(())
}

async fn no_photo(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    set_photo(&st.records, &org, &c.id, Value::Null).await?;
    Ok(Json(json!({ "removed": true })))
}

/// Their photo, to themselves only.
async fn photo(State(st): St, h: HeaderMap, Path(org): Path<String>) -> ApiResult<Response> {
    let c = customer(&st, &h, &org, LOOK).await?;
    let found = files::bytes(&st.records.db, &org, photo_id(&c)).await?;
    let (meta, bytes) = found.ok_or_else(|| ApiError::not_found("There is no photo."))?;
    Ok(files::made(&meta.name, &meta.mime, bytes))
}

fn photo_id(c: &RecordView) -> &str {
    let id = c.values.get("photo").and_then(|p| p["id"].as_str());
    id.unwrap_or_default()
}

/// The address of their photo, another one after each change so that an app does not show the old one.
pub fn photo_url(p: &Page<'_>) -> Option<String> {
    let id = photo_id(&p.who);
    (!id.is_empty()).then(|| p.at(&format!("/photo?v={id}")))
}

/// `profile/photo`.
pub fn photo_screen(p: &Page<'_>) -> Screen {
    let mut parts = vec![];
    if let Some(url) = photo_url(p) {
        parts.push(image(url, "Your photo").set("ratio", 1));
        let then = vec![Action::toast("Removed", tone::SUCCESS), Action::Reload];
        let gone = Action::send("DELETE", p.at("/photo"), json!({}), "photo", then);
        let ask = Action::confirm(
            "Remove your photo?",
            "You can take another one any time.",
            "Remove",
            vec![gone],
        );
        parts.push(button("Remove the photo", "text", vec![ask]).set("busy", "photo.busy"));
    }
    let take = if parts.is_empty() {
        "Take a photo"
    } else {
        "Take another photo"
    };
    parts.push(capture(
        "photo",
        "photo.new",
        take,
        &p.at("/new-photo"),
        "photo.errors",
        "photo",
    ));
    parts.push(text(
        "It is saved as soon as it is taken. The team can see it, too.",
        "caption",
    ));
    let done = vec![Action::navigate("profile")];
    parts.push(submit(
        "Done",
        "photo.busy",
        Some(Condition::not_empty("photo.new")),
        done,
    ));
    Screen::new("customer-photo", "My photo", column(parts)).form("photo", &[("new", Value::Null)])
}
