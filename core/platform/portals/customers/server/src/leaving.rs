//! "Delete my account" in every customer app (App Store and Google Play ask for it): the customer asks on a screen,
//! proves it with a code sent to the phone they signed in with, sees the day, and can keep the account until then.
//!
//! This portal only knows the wish (`account-deletions`). The Tech portal has the rules: it hears the wish
//! (`customers.account-deletions.*`), lets it wait the organization's days, and closes it. Its answers
//! (`tech.deletion-requests.*`, whose `source` names the wish) bring the day and the end back. This portal erases no
//! records by itself: like every portal, its team removes the customer when the day comes.

use crate::kit::{Get, conflict, find, invalid, locked, notice, patch, vals};
use crate::people::{by_key, phone_key};
use crate::public::{Answer, SEND, St, WRITE, app, customer, end};
use axum::extract::Path;
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use dashapp_sdui::ui::{banner, button, column, submit, text, text_field};
use dashapp_sdui::{Action, Node, Screen, signal, tone};
use portal_engine::calendar::day_label;
use portal_engine::customer::{check_code, new_code, signed_in, use_code};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

pub const MODULE: &str = "account-deletions";
/// Codes of their own, so that a sign-in code never deletes an account.
pub const CODES: &str = "_customers_leaving_codes";
pub const HEARD: [&str; 2] = [
    "tech.deletion-requests.created",
    "tech.deletion-requests.updated",
];
const REASON_MAX: usize = 1000;
/// How often to look for the day while the customer waits for the answer, a tenth of a second apart.
const LOOKS: usize = if cfg!(test) { 2 } else { 50 };

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/customers/{{org}}/me/deletion{path}");
    Router::new()
        .route(&at(""), post(confirm))
        .route(&at("/code"), post(send_code))
        .route(&at("/withdraw"), post(withdraw))
}

/// The wish of this customer that still waits.
async fn waiting(records: &Records, org: &str, customer: &str) -> ApiResult<Option<RecordView>> {
    let mine = json!({ "customer": customer, "status": "waiting" });
    Ok(find(records, org, MODULE, mine).await?.into_iter().next())
}

fn lock(customer: &str) -> String {
    format!("leaving:{customer}")
}

/// The customer who asks, and the phone they proved when they signed in. A record that has another number by now is not
/// theirs to delete with this one.
async fn asker(
    st: &AppState,
    h: &HeaderMap,
    org: &str,
    limit: (&str, portal_engine::ratelimit::Limit),
) -> ApiResult<(RecordView, String)> {
    let c = customer(st, h, org, limit).await?;
    let phone = signed_in(st, h, org).await?.phone;
    if phone_key(&phone).is_none_or(|key| key != c.s("phoneKey")) {
        return Err(conflict(
            "Your number changed. Sign out, sign in with your new number and ask again.",
        ));
    }
    Ok((c, phone))
}

async fn send_code(st: St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let (_, phone) = asker(&st, &h, &org, SEND).await?;
    let records = &st.records;
    let code = new_code(records, CODES, &org, &phone).await?;
    let body = format!(
        "{code} is your code to delete your account. It works for 10 minutes. If you did not ask for this, do nothing and tell nobody the code."
    );
    let text = ("Your code to delete your account", body.as_str());
    let to = ("whatsapp", phone.as_str());
    notice(records, &org, to, "code", text, json!({})).await?;
    Ok(Json(json!({ "sent": true })))
}

#[derive(Deserialize)]
struct Confirm {
    code: String,
    #[serde(default)]
    reason: String,
}

async fn confirm(
    st: St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(said): Json<Confirm>,
) -> Answer {
    let (c, phone) = asker(&st, &h, &org, WRITE).await?;
    let records = &st.records;
    let reason = said.reason.trim();
    if reason.chars().count() > REASON_MAX {
        let long = format!("Use at most {REASON_MAX} characters.");
        return Err(invalid("reason", long));
    }
    let made = locked(records, &org, &lock(&c.id), async {
        if let Some(there) = waiting(records, &org, &c.id).await? {
            return Ok(there);
        }
        let code = check_code(records, CODES, &org, &phone, &said.code).await?;
        if !use_code(records, CODES, code).await? {
            let used = "This code was used already. Ask for a new one.";
            return Err(invalid("code", used));
        }
        let wish = vals(json!({
            "name": c.s("name"), "customer": c.id, "phone": phone, "reason": reason, "status": "waiting",
        }));
        records.create(&org, MODULE, &wish, None, &app()).await
    })
    .await?;
    let day = day_of(records, &org, &made.id).await?;
    Ok(Json(json!({ "state": "waiting", "day": day })))
}

/// The day Tech gave a wish. It comes by an event a moment later, so the customer waits for it a little.
async fn day_of(records: &Records, org: &str, id: &str) -> ApiResult<Option<String>> {
    for _ in 0..LOOKS {
        let wish = records.get(org, MODULE, id).await?;
        let day = wish.map(|w| w.s("goesOn").to_owned()).unwrap_or_default();
        if !day.is_empty() {
            return Ok(Some(day));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(None)
}

async fn withdraw(st: St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let c = customer(&st, &h, &org, WRITE).await?;
    let records = &st.records;
    locked(records, &org, &lock(&c.id), async {
        let wish = waiting(records, &org, &c.id).await?;
        let wish = wish.ok_or_else(|| conflict("Nothing waits to be deleted."))?;
        let kept = vals(json!({ "status": "kept" }));
        patch(records, &org, MODULE, &wish.id, &kept, &app()).await
    })
    .await?;
    Ok(Json(json!({ "state": "kept" })))
}

// ---- What Tech says ----

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !HEARD.contains(&ev.kind.as_str()) || ev.source != "tech" {
        return Ok(());
    }
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(id) = source.strip_prefix("customers.account-deletions:") else {
        return Ok(());
    };
    let org = &ev.org_id;
    let by = Actor {
        email: "system@customers".into(),
        hops: ev.hops + 1,
    };
    let Some(first) = records.get(org, MODULE, id).await? else {
        return Ok(());
    };
    locked(records, org, &lock(first.s("customer")), async {
        // A wish that is over stays over: what the customer took back is never deleted by a late word.
        let wish = records.get(org, MODULE, id).await?;
        match wish.filter(|w| w.s("status") == "waiting") {
            Some(wish) => answered(records, ev, &wish, &by).await,
            None => Ok(()),
        }
    })
    .await
}

async fn answered(
    records: &Records,
    ev: &Envelope,
    wish: &RecordView,
    by: &Actor,
) -> ApiResult<()> {
    let org = &ev.org_id;
    let said = |k: &str| ev.data["values"][k].as_str().unwrap_or_default();
    let (day, was) = (said("scheduledDeleteAt"), wish.s("goesOn"));
    // The first word may come after a later one that moved the day.
    let first = ev.kind.ends_with(".created");
    let (change, words) = match said("status") {
        "pending" if day.is_empty() || day == was || (first && !was.is_empty()) => return Ok(()),
        "pending" => (
            json!({ "goesOn": day }),
            format!(
                "We will delete your account on {}. Until then you can keep it: open your profile in the app.",
                day_label(day)
            ),
        ),
        "completed" => (json!({ "status": "done" }), String::new()),
        "rejected" => (
            json!({ "status": "refused" }),
            "We cannot delete your account now. Please write to us.".to_owned(),
        ),
        "cancelled" => (
            json!({ "status": "kept" }),
            "Your account stays. Nothing was deleted.".to_owned(),
        ),
        _ => return Ok(()),
    };
    let after = patch(records, org, MODULE, &wish.id, &vals(change), by).await?;
    if after.s("status") == "done" {
        return gone(records, org, wish, by).await;
    }
    let about = json!({ "customer": wish.s("customer") });
    let to = ("whatsapp", wish.s("phone"));
    notice(records, org, to, "account", ("Your account", &words), about).await
}

/// The team removed the person everywhere and closed the request in Tech. Every sign-in ends, here and in every other
/// portal, and the app's inbox goes, which no page of the team shows. A number that is somebody else's by now keeps its
/// inbox.
async fn gone(records: &Records, org: &str, wish: &RecordView, by: &Actor) -> ApiResult<()> {
    let customer = wish.s("customer");
    let open = json!({ "customer": customer, "status": "active" });
    for s in find(records, org, "sign-ins", open).await? {
        end(records, org, &s.id, by).await?;
    }
    let phone = wish.s("phone");
    let key = phone_key(phone).unwrap_or_default();
    match by_key(records, org, &key).await? {
        Some(other) if other.id != customer => Ok(()),
        _ => crate::inbox::forget(records, org, phone).await,
    }
}

// ---- The screens ----

/// What the profile shows of it: the way in, or the day that waits.
pub async fn doorway(records: &Records, org: &str, c: &RecordView) -> ApiResult<Node> {
    let open = |label: &str| button(label, "text", vec![Action::navigate("profile/delete")]);
    Ok(match waiting(records, org, &c.id).await? {
        Some(wish) => column([banner(when(&wish), tone::WARNING), open("Keep my account")]),
        None => open("Delete my account"),
    })
}

fn when(wish: &RecordView) -> String {
    match wish.s("goesOn") {
        "" => "You asked us to delete your account. We are working out the day.".to_owned(),
        day => format!("Your account will be deleted on {}.", day_label(day)),
    }
}

/// `profile/delete` and `profile/delete/code`.
pub async fn screen(
    records: &Records,
    org: &str,
    c: &RecordView,
    route: &str,
) -> ApiResult<Screen> {
    if let Some(wish) = waiting(records, org, &c.id).await? {
        return Ok(waits(org, &wish));
    }
    Ok(if route.trim_matches('/').ends_with("/code") {
        with_code(org)
    } else {
        about(org)
    })
}

fn at(org: &str, path: &str) -> String {
    format!("/api/public/customers/{org}/me/deletion{path}")
}

fn about(org: &str) -> Screen {
    let send = Action::send(
        "POST",
        at(org, "/code"),
        json!({}),
        "leave",
        vec![Action::navigate("profile/delete/code")],
    );
    let parts = column([
        text("Delete my account", "title"),
        text(
            "Your profile, points, vouchers and sign-ins with this business go. This cannot be undone once the day has come.",
            "body",
        ),
        text(
            "We keep what the law and our accounts need, such as bills and payments. Backups go when newer ones replace them.",
            "body",
        ),
        text(
            "First you see the day. Until that day you can change your mind here. To begin, we send a code to the phone you signed in with.",
            "body",
        ),
        button("Send me a code", "danger", vec![send]).set("busy", "leave.busy"),
        button(
            "Keep my account",
            "secondary",
            vec![Action::navigate("profile")],
        ),
    ]);
    Screen::new("customer-delete", "Delete my account", parts).form("leave", &[])
}

fn with_code(org: &str) -> Screen {
    let send = Action::send(
        "POST",
        at(org, ""),
        json!({ "code": signal("leave.code"), "reason": signal("leave.reason") }),
        "leave",
        vec![
            Action::toast("We got your request", tone::SUCCESS),
            Action::navigate("profile/delete"),
        ],
    );
    let ask = Action::confirm(
        "Delete your account?",
        "You see the day next, and can keep the account until then.",
        "Delete my account",
        vec![send],
    );
    let parts = column([
        text("Enter the code", "title"),
        text("We sent a code of 6 digits to your phone.", "body"),
        text_field("leave.code", "Code", "leave.errors", "code").set("inputType", "number"),
        text_field(
            "leave.reason",
            "Why do you leave? (optional)",
            "leave.errors",
            "reason",
        )
        .set("multiline", true),
        submit("Delete my account", "leave.busy", None, vec![ask]).set("variant", "danger"),
        button(
            "Keep my account",
            "secondary",
            vec![Action::navigate("profile")],
        ),
    ]);
    let empty = json!("");
    let first = [("code", empty.clone()), ("reason", empty)];
    Screen::new("customer-delete-code", "Delete my account", parts).form("leave", &first)
}

fn waits(org: &str, wish: &RecordView) -> Screen {
    let keep = Action::send(
        "POST",
        at(org, "/withdraw"),
        json!({}),
        "leave",
        vec![
            Action::toast("Your account stays", tone::SUCCESS),
            Action::navigate("profile"),
        ],
    );
    let parts = column([
        text("Delete my account", "title"),
        banner(when(wish), tone::WARNING),
        text(
            "Until then everything works as before, and you can keep your account with one tap.",
            "body",
        ),
        button("Keep my account", "primary", vec![keep]).set("busy", "leave.busy"),
    ]);
    Screen::new("customer-delete-waits", "Delete my account", parts).form("leave", &[])
}
