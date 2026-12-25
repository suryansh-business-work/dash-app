//! A customer's own page about their data (`profile/privacy`): what it is used for, and a copy of all of it, as a PDF to
//! read and a JSON file for another service. What the team wrote down for itself is not in the copy.

use crate::kit::{Get, find, now_ms, stamp};
use crate::public::{SEND, customer};
use crate::screens::{Page, go, switch};
use crate::wishes::on;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use dashapp_sdui::ui::{button, column, section, text};
use dashapp_sdui::{Action, Screen};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::pdf::{Block, Kind, Pdf, Printed, Run};
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};

/// What the copy holds of each module: its name in the file and on paper, and the fields.
const COPIED: [(&str, &str, &str, &[&str]); 8] = [
    (
        "activity",
        "orders and visits",
        "customer",
        &["title", "kind", "portal", "status", "amount", "at"],
    ),
    (
        "points",
        "points",
        "customer",
        &["label", "kind", "points", "balance", "expiresOn"],
    ),
    (
        "vouchers",
        "vouchers",
        "customer",
        &["code", "what", "points", "status", "until", "usedAt"],
    ),
    (
        "feedback",
        "feedback",
        "customer",
        &["rating", "comment", "about", "portal", "reply", "repliedAt"],
    ),
    (
        "complaints",
        "complaints",
        "customer",
        &["text", "rating", "name", "phone", "email", "status"],
    ),
    (
        "sign-ins",
        "devices",
        "customer",
        &["app", "device", "phone", "status", "until"],
    ),
    (
        "notices",
        "messages",
        "customer",
        &[
            "subject", "channel", "phone", "email", "kind", "status", "sentAt",
        ],
    ),
    (
        "referrals",
        "friends sent",
        "customer",
        &["status", "points", "joinedAt"],
    ),
];

/// What a customer is, without the team's own notes and tags.
const PERSON: [&str; 26] = [
    "name",
    "phone",
    "email",
    "emailKey",
    "birthday",
    "city",
    "address",
    "kind",
    "contactPerson",
    "marketing",
    "tracking",
    "whatsapp",
    "emails",
    "sms",
    "muted",
    "optOut",
    "portals",
    "visits",
    "spent",
    "points",
    "rating",
    "firstSeen",
    "lastSeen",
    "referralCode",
    "photo",
    "phoneKey",
];

pub fn router() -> Router<AppState> {
    Router::new().route("/public/customers/{org}/me/copy/{file}", get(copy))
}

/// `profile/privacy`.
pub fn screen(p: &Page<'_>) -> Screen {
    let c = &p.who.values;
    let file = |label: &str, name: &str| {
        let url = p.at(&format!("/copy/{name}"));
        button(label, "secondary", vec![Action::OpenUrl { url }])
    };
    let uses = [
        switch(
            p,
            "Send me offers",
            on(c, "marketing"),
            &json!({ "marketing": !on(c, "marketing") }),
        ),
        switch(
            p,
            "Choose offers by what I buy",
            on(c, "tracking"),
            &json!({ "tracking": !on(c, "tracking") }),
        ),
        text(
            "When this is off, you are in no group made from your orders and visits.",
            "caption",
        ),
        go("What we may write to you", "profile/messages"),
    ];
    let mine = [
        text(
            "Who you are, your orders and visits, points, vouchers, feedback, devices and messages.",
            "body",
        ),
        file("Copy to read (PDF)", "my-data.pdf"),
        file("Copy for another service (JSON)", "my-data.json"),
        text(
            "What the team wrote down for itself is not in it. Ask us for that.",
            "caption",
        ),
        go("Where I am signed in", "profile/devices"),
    ];
    let parts = [
        section("What we use your data for", uses),
        section("A copy of my data", mine),
    ];
    Screen::new("customer-privacy", "Privacy", column(parts)).form("me", &[])
}

fn picked(r: &RecordView, keys: &[&str]) -> Value {
    let there = keys
        .iter()
        .filter_map(|k| Some(((*k).to_owned(), r.values.get(*k)?.clone())));
    let there = there.filter(|(_, v)| !v.is_null() && *v != json!(""));
    Value::Object(there.collect::<Map<_, _>>())
}

/// Everything the portal keeps about a customer, by name.
async fn all(records: &Records, org: &str, c: &RecordView) -> ApiResult<Value> {
    let mut out = json!({
        "business": portal_engine::tenancy::org_name(&records.db, org).await?, "madeAt": stamp(now_ms()), "you": picked(c, &PERSON),
    });
    for (module, name, by, keys) in COPIED {
        let mut rows = find(records, org, module, json!({ by: c.id })).await?;
        rows.retain(|r| r.s("kind") != "note");
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        let one = |r: &RecordView| {
            let mut v = picked(r, keys);
            v["createdAt"] = json!(r.created_at);
            v
        };
        out[name] = rows.iter().map(one).collect();
    }
    Ok(out)
}

async fn copy(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, file)): Path<(String, String)>,
) -> ApiResult<Response> {
    let c = customer(&st, &h, &org, SEND).await?;
    let (mime, bytes) = match file.as_str() {
        "my-data.json" => {
            let v = all(&st.records, &org, &c).await?;
            (
                "application/json",
                serde_json::to_vec_pretty(&v).map_err(|e| ApiError::internal(&e))?,
            )
        }
        "my-data.pdf" => {
            let v = all(&st.records, &org, &c).await?;
            let bytes = paper(&v).map_err(|c| ApiError::internal(&format!("no letter {c}")))?;
            ("application/pdf", bytes)
        }
        _ => return Err(ApiError::not_found("There is no such copy.")),
    };
    Ok(files::made(&file, mime, bytes))
}

/// `expiresOn` as people read it: "Expires on".
fn label(key: &str) -> String {
    let mut out = String::new();
    for (i, c) in key.chars().enumerate() {
        if i == 0 {
            out.extend(c.to_uppercase());
        } else if c.is_uppercase() {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn said(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => (if *b { "yes" } else { "no" }).to_owned(),
        Value::Array(a) => a.iter().map(said).collect::<Vec<_>>().join(", "),
        Value::Object(o) => o.get("name").map(said).unwrap_or_default(),
        other => other.to_string(),
    }
}

/// The text with `?` for each letter the PDF does not have, and whether there was one.
fn plain(text: &str, lost: &mut bool) -> String {
    let fits = |c: char| Pdf::new().line(&c.to_string(), false, 9.0).is_ok();
    let one = |c: char| {
        if c.is_ascii() || fits(c) {
            return c;
        }
        *lost = true;
        '?'
    };
    text.chars().map(one).collect()
}

fn paper(v: &Value) -> Printed<Vec<u8>> {
    let mut lost = false;
    let mut lines: Vec<(bool, String)> = vec![];
    let facts = |o: &Value| -> Vec<String> {
        let all = o.as_object().into_iter().flatten();
        all.map(|(k, v)| format!("{}: {}", label(k), said(v)))
            .collect()
    };
    lines.push((true, "You".to_owned()));
    lines.extend(facts(&v["you"]).into_iter().map(|f| (false, f)));
    for (_, name, _, _) in COPIED {
        lines.push((true, label(name)));
        let rows = v[name].as_array().into_iter().flatten();
        let rows: Vec<(bool, String)> = rows.map(|r| (false, facts(r).join(" · "))).collect();
        if rows.is_empty() {
            lines.push((false, "Nothing".to_owned()));
        }
        lines.extend(rows);
    }
    let mut pdf = Pdf::new();
    let title = format!("Your data at {}", said(&v["business"]));
    pdf.line(&plain(&title, &mut lost), true, 16.0)?;
    pdf.line(&format!("Made {}", said(&v["madeAt"])), false, 9.0)?;
    for (heading, text) in lines {
        let kind = if heading { Kind::Heading } else { Kind::Text };
        let text = plain(&text, &mut lost);
        pdf.block(&Block {
            kind,
            runs: vec![Run {
                text,
                bold: heading,
            }],
        })?;
    }
    if lost {
        pdf.line(
            "A ? stands for a letter this PDF cannot show. The JSON file has them all.",
            false,
            9.0,
        )?;
    }
    pdf.finish("Your data", "")
}

#[cfg(test)]
mod tests {
    use super::{label, plain};

    #[test]
    fn a_copy_is_readable() {
        assert_eq!(label("expiresOn"), "Expires on");
        let mut lost = false;
        assert_eq!(plain("Ida – ₹5 é", &mut lost), "Ida – ₹5 é");
        assert!(!lost);
        assert_eq!(plain("इda", &mut lost), "?da");
        assert!(lost);
    }
}
