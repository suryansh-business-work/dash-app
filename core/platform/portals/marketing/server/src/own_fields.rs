//! What an organization knows about its contacts beyond the usual fields: a list of its own fields (birthday, plan,
//! shirt size), one line per contact in `contacts.more`, and `{{birthday|soon}}` in a campaign.

use crate::campaigns::{self, VARIABLES};
use crate::common::{fields, keep_settings, manager, settings, viewer};
use crate::util::text;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use portal_engine::error::ApiResult;
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const KIND: &str = "contact-fields";
const MOST: usize = 20;
const LONGEST_KEY: usize = 40;
const LONGEST_VALUE: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct OwnField {
    /// Small letters, digits and _, as written in a message; empty to make it from the label.
    pub key: String,
    /// What people read.
    pub label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct OwnFields {
    pub items: Vec<OwnField>,
}

impl OwnFields {
    pub fn has(&self, key: &str) -> bool {
        self.items.iter().any(|f| f.key == key)
    }

    /// The field somebody means: by its key or its label, however it is written.
    fn meant(&self, name: &str) -> Option<&OwnField> {
        let name = name.trim();
        self.items
            .iter()
            .find(|f| f.key.eq_ignore_ascii_case(name) || f.label.eq_ignore_ascii_case(name))
    }

    fn tidy(mut self) -> Self {
        for f in &mut self.items {
            f.label = f.label.trim().to_owned();
            f.key = f.key.trim().to_lowercase();
            if f.key.is_empty() {
                f.key = key_of(&f.label);
            }
        }
        self
    }

    /// What is wrong, by field of the form.
    fn problems(&self) -> Vec<(String, &'static str)> {
        let mut out = Vec::new();
        if self.items.len() > MOST {
            out.push(("items".to_owned(), "Keep at most 20 own fields"));
        }
        for (i, f) in self.items.iter().enumerate() {
            let at = |part: &str| format!("items.{i}.{part}");
            if f.label.is_empty() || f.label.chars().count() > 60 || f.label.contains(':') {
                out.push((
                    at("label"),
                    "Give it a name of 1 to 60 characters, without :",
                ));
            }
            let good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
            if !f.key.starts_with(|c: char| c.is_ascii_lowercase())
                || !f.key.chars().all(good)
                || f.key.len() > LONGEST_KEY
            {
                out.push((
                    at("key"),
                    "Use small letters, digits and _, starting with a letter",
                ));
            } else if VARIABLES.iter().any(|(k, _)| *k == f.key) {
                out.push((at("key"), "Every contact has this field already"));
            } else if self.items[..i].iter().any(|o| o.key == f.key) {
                out.push((at("key"), "Two fields have this name"));
            }
        }
        out
    }
}

/// "Shirt size" as `shirt_size`.
fn key_of(label: &str) -> String {
    let words = label.to_lowercase();
    let words = words.split(|c: char| !c.is_ascii_alphanumeric());
    let key = words.filter(|w| !w.is_empty()).collect::<Vec<_>>();
    key.join("_").chars().take(LONGEST_KEY).collect()
}

pub async fn own(records: &Records, org: &str) -> ApiResult<OwnFields> {
    settings(records, org, KIND).await
}

/// The lines of `contacts.more` as names and values.
fn lines(more: &str) -> impl Iterator<Item = (&str, &str)> {
    more.lines()
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim(), v.trim()))
}

/// A contact's own values by key.
pub fn values(contact: &Map<String, Value>) -> Vec<(String, String)> {
    let more = text(contact, "more").unwrap_or_default();
    lines(&more)
        .map(|(k, v)| (k.to_lowercase(), v.to_owned()))
        .collect()
}

/// Writes the lines of a contact the same way always: each known field once, by its key. Lines of a field that was
/// taken off the list stay as they are.
pub async fn on_write(records: &Records, d: &mut Draft) -> ApiResult<()> {
    let writes = matches!(d.kind, WriteKind::Create | WriteKind::Update);
    if d.module != "contacts" || !writes || d.text("more") == d.was("more") {
        return Ok(());
    }
    let known = own(records, &d.org).await?;
    match neat(&known, d.text("more"), d.was("more")) {
        Ok(more) if more.is_empty() => d.values.insert("more".into(), Value::Null),
        Ok(more) => d.values.insert("more".into(), json!(more)),
        Err(why) => return Err(fields(&[("more", why)])),
    };
    Ok(())
}

fn neat(known: &OwnFields, next: &str, was: &str) -> Result<String, String> {
    let mut out: Vec<(String, &str)> = Vec::new();
    for line in next.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((name, value)) = line.split_once(':') else {
            return Err(format!(
                "Write each one as name: value. This is not: {line}"
            ));
        };
        let (name, value) = (name.trim(), value.trim());
        let key = match known.meant(name) {
            Some(f) => f.key.clone(),
            None if lines(was).any(|(k, _)| k.eq_ignore_ascii_case(name)) => name.to_lowercase(),
            None => {
                return Err(format!(
                    "There is no own field called {name}. Add it under Campaigns, Sending rules first."
                ));
            }
        };
        if value.chars().count() > LONGEST_VALUE {
            return Err(format!("Keep {name} under {LONGEST_VALUE} characters"));
        }
        if out.iter().any(|(k, _)| *k == key) {
            return Err(format!("{name} is there twice"));
        }
        if !value.is_empty() {
            out.push((key, value));
        }
    }
    let line = |(k, v): &(String, &str)| format!("{k}: {v}");
    Ok(out.iter().map(line).collect::<Vec<_>>().join("\n"))
}

/// Every field a message may use, with the name people see.
pub fn all(own: &OwnFields) -> Vec<Value> {
    let usual = VARIABLES.iter().map(|(k, l)| (*k, *l));
    let own = own.items.iter().map(|f| (f.key.as_str(), f.label.as_str()));
    usual
        .chain(own)
        .map(|(k, l)| json!({ "key": k, "label": l }))
        .collect()
}

/// What is wrong with a campaign before it can go out, by field.
pub async fn problems(
    records: &Records,
    org: &str,
    campaign: &Map<String, Value>,
    now: i64,
) -> ApiResult<Vec<(&'static str, String)>> {
    let own = own(records, org).await?;
    Ok(campaigns::problems(campaign, now, &own))
}

async fn keep(records: &Records, org: &str, f: OwnFields, by: &str) -> ApiResult<Value> {
    let f = f.tidy();
    let problems = f.problems();
    if !problems.is_empty() {
        let problems: Vec<_> = problems.iter().map(|(k, m)| (k.as_str(), *m)).collect();
        return Err(fields(&problems));
    }
    keep_settings(records, org, KIND, &f, by).await?;
    Ok(json!(f))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/contact-fields", get(fields_route).put(keep_route))
}

async fn fields_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<OwnFields>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(own(&st.records, &org).await?))
}

async fn keep_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(f): Json<OwnFields>,
) -> ApiResult<Json<Value>> {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(keep(&st.records, &org, f, &who.email).await?))
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_personal_fields",
            "The personal fields a campaign message may use as {{key|text when empty}}, the organization's own ones included.",
            |c: ToolCall, _: Nothing| async move {
                let own = own(&c.state.records, &c.org).await?;
                Ok(json!({ "fields": all(&own), "own": own.items }))
            },
        ),
        McpTool::write(
            "update_contact_fields",
            "Replaces the organization's list of own contact fields, at most 20. Values go into `more` of a contact, one per line as name: value.",
            |c: ToolCall, f: OwnFields| async move {
                keep(&c.state.records, &c.org, f, &c.actor.email).await
            },
        )
        .confirmed(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ORG, world};
    use axum::http::{Method, StatusCode};

    const PATH: &str = "/contact-fields";
    const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

    fn two() -> OwnFields {
        let f = |key: &str, label: &str| OwnField {
            key: key.into(),
            label: label.into(),
        };
        OwnFields {
            items: vec![f("", " Shirt size "), f("birthday", "Birthday")],
        }
        .tidy()
    }

    #[test]
    fn lines_are_written_the_same_way_always() {
        let own = two();
        assert_eq!(own.items[0].key, "shirt_size");
        let write = |next: &str| neat(&own, next, "old: 1");
        assert_eq!(
            write(" Shirt Size :  L \n\nBIRTHDAY: 4: May\nOld: 2").unwrap(),
            "shirt_size: L\nbirthday: 4: May\nold: 2"
        );
        assert_eq!(write("birthday:").unwrap(), "");
        for (next, why) in [
            ("birthday 4 May", "name: value"),
            ("age: 3", "no own field called age"),
            ("birthday: 1\nBirthday: 2", "twice"),
        ] {
            let e = write(next).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        assert!(write(&format!("birthday: {}", "x".repeat(501))).is_err());
    }

    #[tokio::test]
    async fn own_fields_are_kept_filled_in_and_checked() {
        let w = world().await;
        let list =
            json!({ "items": [{ "label": "Birthday" }, { "key": "plan", "label": "Plan" }] });
        w.refused(
            &w.member,
            Method::PUT,
            PATH,
            Some(list.clone()),
            StatusCode::FORBIDDEN,
        )
        .await;
        let bad = json!({ "items": [
            { "key": "1x", "label": "" }, { "key": "city", "label": "Town" }, { "label": "Plan" }, { "label": "plan" },
        ] });
        let e = w.refused(&w.owner, Method::PUT, PATH, Some(bad), BAD).await;
        for k in ["items.0.label", "items.0.key", "items.1.key", "items.3.key"] {
            assert!(e["fields"][k].is_string(), "{k}: {e}");
        }
        let kept = w.ok(&w.owner, Method::PUT, PATH, Some(list)).await;
        assert_eq!(kept["items"][0]["key"], "birthday");
        assert_eq!(w.ok(&w.member, Method::GET, PATH, None).await, kept);

        // Values of a contact, through the module's own form.
        let m = "/m/contacts";
        let body = |more: &str| json!({ "values": { "name": "Asha Rao", "email": "asha@example.com", "stage": "new", "more": more } });
        let e = w
            .refused(&w.member, Method::POST, m, Some(body("Age: 4")), BAD)
            .await;
        assert!(e["fields"]["more"].as_str().unwrap().contains("Age"), "{e}");
        let c = w
            .refused(
                &w.member,
                Method::POST,
                m,
                Some(body("BIRTHDAY: 4 <May>")),
                StatusCode::CREATED,
            )
            .await;
        assert_eq!(c["values"]["more"], "birthday: 4 <May>");

        let list = json!({ "name": "All", "kind": "segment", "mode": "fixed" });
        let list = w.seed("audiences", list).await;
        let campaign = json!({ "name": "Cake", "channel": "email", "status": "planned", "audience": list, "subject": "{{birthday|Soon}}",
            "bodyMode": "text", "body": "On {{birthday}} with {{plan|no plan}}" });
        let campaign = w.seed("campaigns", campaign).await;
        let contact = c["id"].as_str().unwrap();
        let path = format!("/campaigns/{campaign}/preview?contact={contact}");
        let p = w.ok(&w.member, Method::GET, &path, None).await;
        assert_eq!(p["subject"], "4 <May>");
        let text = p["body"].as_str().unwrap();
        assert!(text.contains("On 4 &lt;May&gt; with no plan"), "{text}");
        assert!(p["problems"]["body"].is_null(), "{p}");
        assert_eq!(p["fields"].as_array().unwrap().len(), 11);

        // A field taken off the list is unknown in a message, and the contact can still change.
        let mut mcp = w.h.mcp().await;
        let args =
            json!({ "org": ORG, "reason": "asked by the owner", "items": [{ "label": "Plan" }] });
        assert!(
            mcp.call("update_contact_fields", args.clone())
                .await
                .is_err()
        );
        let mut args = args;
        args["confirm"] = json!(true);
        mcp.call("update_contact_fields", args).await.unwrap();
        let r = mcp
            .call("list_personal_fields", json!({ "org": ORG }))
            .await;
        assert_eq!(r.unwrap()["own"][0]["key"], "plan");
        let p = w.ok(&w.member, Method::GET, &path, None).await;
        assert!(
            p["problems"]["body"].as_str().unwrap().contains("birthday"),
            "{p}"
        );
        let next = json!({ "version": c["version"], "values": { "name": "Asha", "email": "asha@example.com", "stage": "new", "more": "birthday: 4 <May>\nplan: Gold" } });
        let path = format!("{m}/{contact}");
        let c = w.ok(&w.member, Method::PUT, &path, Some(next)).await;
        assert_eq!(c["values"]["more"], "birthday: 4 <May>\nplan: Gold");

        // Another organization has its own list.
        let eve = w.eve().await;
        let there = format!("/api/o/other{PATH}");
        let (_, v) = w.h.call(Method::GET, &there, None, Some(&eve)).await;
        assert_eq!(v["items"], json!([]));
        let here = format!("/api/o/{ORG}{PATH}");
        let (s, _) = w.h.call(Method::GET, &here, None, Some(&eve)).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        w.h.drop().await;
    }
}
