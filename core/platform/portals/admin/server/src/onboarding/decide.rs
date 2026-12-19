//! What the team does about a request: take it, tick its checks, note something for itself, ask, answer, and decide.
//! The person hears of it from the Client portal, which gets `admin.partner-answers.created`. Nobody acts on their own
//! request, or on one of a partner they work for.

use super::cases::{self, Case, DECIDED, Line, Step};
use super::{say, settings};
use crate::partners::{self, Contact};
use crate::people::{Caller, strings};
use crate::routes::{live, one, save, str_of, today};
use axum::http::StatusCode;
use mongodb::bson::DateTime;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::mcp::schemars;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::stamp;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const ANSWER: &str = "admin.partner-answers.created";
/// Somebody became a partner: for a portal that follows who was won (CRM).
const JOINED: &str = "admin.partner-joined.created";

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Act {
    /// take (look after it yourself), check, note (only the team reads it), ask (waits for the person's answer),
    /// reply, close (a question that is answered), approve or decline.
    pub action: String,
    /// The question, answer, note or reason.
    pub text: String,
    /// For check: the key of the check, and whether it is done.
    pub key: String,
    pub done: bool,
    /// For approve of an application: the id of a partner there is already, to add the person to; left out, a new one.
    pub partner: String,
    /// As read: it fails when the request changed meanwhile. 0 takes it as it is now.
    pub version: i64,
}

fn refuse(message: &str) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

fn words(text: &str, need: Option<&str>) -> ApiResult<String> {
    let text = text.trim();
    if let Some(m) = need.filter(|_| text.is_empty()) {
        return Err(one("text", m));
    }
    if text.chars().count() > 4000 {
        return Err(one("text", "Use at most 4000 characters."));
    }
    Ok(text.to_owned())
}

pub async fn act(
    records: &Records,
    org: &str,
    who: &Caller,
    id: &str,
    input: &Act,
) -> ApiResult<Value> {
    who.must_manage()?;
    let case = cases::find(records, org, id).await?;
    let mut case = case.ok_or_else(|| ApiError::not_found("That request does not exist."))?;
    if input.version != 0 && input.version != case.version {
        return Err(ApiError::conflict(json!({ "version": case.version })));
    }
    let partner = match case.partner.as_str() {
        "" => None,
        p => records.get(org, partners::MODULE, p).await?,
    };
    let works = |p: &RecordView| settings::emails(&p.values).contains(&who.email);
    if case.email == who.email || partner.as_ref().is_some_and(works) {
        return Err(ApiError::forbidden(
            "Someone else has to look after your own request.",
        ));
    }
    if DECIDED.contains(&case.status.as_str()) && input.action != "note" {
        return Err(refuse("This is decided already."));
    }
    let mut did = Step::new(&who.email, &input.action, "");
    // What the person hears: the state, and the words.
    let mut told = (String::new(), String::new());
    match input.action.as_str() {
        "take" => {
            case.owner.clone_from(&who.email);
            if case.status == "open" {
                told.0 = "in-review".into();
            }
        }
        "check" => {
            let all = settings::of(records, org).await?.checklist;
            let item = settings::item(&all, &input.key)?;
            if input.done {
                case.checks.insert(item.key.clone(), who.email.clone());
            } else {
                case.checks.remove(&item.key);
                did.did = "uncheck".into();
            }
            did.text.clone_from(&item.label);
        }
        "note" => case.note = words(&input.text, None)?,
        "ask" => {
            told = (
                "waiting".into(),
                words(&input.text, Some("Write your question."))?,
            )
        }
        "reply" => told.1 = words(&input.text, Some("Write your answer."))?,
        "close" if case.kind == "support" => told = ("closed".into(), words(&input.text, None)?),
        "decline" if case.kind != "support" => {
            told = (
                "declined".into(),
                words(&input.text, Some("Say why, the person reads it."))?,
            );
        }
        "approve" if case.kind != "support" => {
            checked(records, org, &case).await?;
            told = ("approved".into(), words(&input.text, None)?);
        }
        _ => return Err(one("action", "This cannot be done with this request.")),
    }
    let before = case.clone();
    if !told.0.is_empty() {
        case.status.clone_from(&told.0);
    }
    if DECIDED.contains(&told.0.as_str()) || told.0 == "closed" {
        case.decided_at = Some(DateTime::now());
        case.reason.clone_from(&told.1);
    }
    if !told.1.is_empty() {
        did.text.clone_from(&told.1);
        case.ours.push(Line {
            from: "team".into(),
            by: who.email.clone(),
            text: told.1.clone(),
            at: stamp(DateTime::now()),
        });
    }
    case.history.push(did);
    let late = || ApiError::conflict(json!({ "version": before.version }));
    if !cases::keep(records, &mut case).await? {
        return Err(late());
    }
    let mut events = Vec::new();
    if told.0 == "approved" {
        match join(records, org, who, &case, partner, &input.partner).await {
            Ok((partner, joined)) => {
                events.extend(joined);
                if case.partner != partner {
                    case.partner = partner;
                    cases::keep(records, &mut case).await?;
                }
            }
            Err(e) => {
                // As it was: nobody was told yet.
                let mut back = before;
                back.version = case.version;
                cases::keep(records, &mut back).await?;
                return Err(e);
            }
        }
    }
    if !told.0.is_empty() || !told.1.is_empty() {
        let values = json!({ "case": case.id, "status": told.0, "text": told.1, "partner": case.partner, "by": who.email });
        let data = json!({ "id": case.id, "title": case.sent("title"), "values": values });
        // The answer first: who joined may sign in once their request says so.
        events.insert(0, Envelope::new(ANSWER, "admin", org, &who.email, 0, data));
    }
    say(records, events).await?;
    cases::detail(records, org, who, id).await
}

/// Every check that has to be done is.
async fn checked(records: &Records, org: &str, case: &Case) -> ApiResult<()> {
    if case.kind != "application" {
        return Ok(());
    }
    let all = settings::of(records, org).await?.checklist;
    let open = all
        .iter()
        .filter(|c| c.required && !case.checks.contains_key(&c.key));
    let open: Vec<&str> = open.map(|c| c.label.as_str()).collect();
    if open.is_empty() {
        Ok(())
    } else {
        Err(refuse(&format!("Not checked yet: {}.", open.join(", "))))
    }
}

/// What an approval changes about the partner: a new one or one more person for an application, one more kind for
/// another service. Answers with the partner and, for an application, the news for other portals.
async fn join(
    records: &Records,
    org: &str,
    who: &Caller,
    case: &Case,
    partner: Option<RecordView>,
    chosen: &str,
) -> ApiResult<(String, Option<Envelope>)> {
    let about = case.sent("about");
    match case.kind.as_str() {
        "application" => {}
        "service" => {
            let p = partner.ok_or_else(|| refuse("This partner is no longer there."))?;
            let mut kinds = strings(p.values.get("type"));
            if !kinds.iter().any(|k| k == about) {
                kinds.push(about.to_owned());
                let set = Map::from_iter([("type".to_owned(), json!(kinds))]);
                save(
                    records,
                    org,
                    partners::MODULE,
                    &p,
                    set,
                    p.version,
                    &who.email,
                )
                .await?;
            }
            return Ok((p.id, None));
        }
        _ => return Ok((case.partner.clone(), None)),
    }
    let name = [case.sent("company"), case.sent("name")]
        .into_iter()
        .find(|n| !n.is_empty());
    let name = name.unwrap_or(&case.email).to_owned();
    let person = Contact {
        name: if case.sent("name").is_empty() {
            case.email.clone()
        } else {
            case.sent("name").to_owned()
        },
        email: case.email.clone(),
        phone: case.sent("phone").to_owned(),
        role: String::new(),
    };
    let saved = if chosen.is_empty() {
        create(records, org, who, case, &name, &person).await?
    } else {
        link(records, org, who, case, chosen, person.clone()).await?
    };
    let values = json!({
        "partner": saved.id, "name": str_of(&saved.values, "name"), "contactName": person.name, "email": person.email, "phone": person.phone,
        "kind": about, "application": case.sent("number"), "joinedAt": stamp(DateTime::now()),
    });
    let data = json!({ "id": saved.id, "title": str_of(&saved.values, "name"), "values": values });
    let joined = Envelope::new(JOINED, "admin", org, &who.email, 0, data);
    Ok((saved.id, Some(joined)))
}

async fn create(
    records: &Records,
    org: &str,
    who: &Caller,
    case: &Case,
    name: &str,
    person: &Contact,
) -> ApiResult<RecordView> {
    let all = records.all(org, partners::MODULE, &Map::new()).await?;
    let taken =
        |p: &RecordView| str_of(&p.values, "name").trim().to_lowercase() == name.to_lowercase();
    if all.iter().any(taken) {
        let m = format!(
            "There is a partner called {name} already. Choose it here to add this person to it."
        );
        return Err(one("partner", &m));
    }
    let offered = records.choices(org, partners::MODULE, "type");
    let about = case.sent("about");
    let kind = offered.iter().find(|(v, _)| v == about).or(offered.first());
    let values = Map::from_iter([
        ("name".to_owned(), json!(name)),
        (
            "type".to_owned(),
            json!(kind.map(|(v, _)| vec![v]).unwrap_or_default()),
        ),
        ("status".to_owned(), json!("active")),
        ("contactName".to_owned(), json!(person.name)),
        ("email".to_owned(), json!(person.email)),
        ("since".to_owned(), json!(today())),
        (
            "people".to_owned(),
            json!(serde_json::to_string(&[person]).unwrap_or_default()),
        ),
        (
            "notes".to_owned(),
            json!(format!(
                "Joined with the application {}.",
                case.sent("number")
            )),
        ),
    ]);
    records
        .create(
            org,
            partners::MODULE,
            &values,
            None,
            &Actor::person(&who.email),
        )
        .await
}

/// Adds the person to a partner that is there, and makes it active.
async fn link(
    records: &Records,
    org: &str,
    who: &Caller,
    case: &Case,
    chosen: &str,
    person: Contact,
) -> ApiResult<RecordView> {
    let p = live(records, org, partners::MODULE, chosen).await;
    let p = p.map_err(|_| one("partner", "This partner is no longer there."))?;
    let mut set = Map::from_iter([("status".to_owned(), json!("active"))]);
    if !settings::emails(&p.values).contains(&person.email) {
        let mut people: Vec<Contact> =
            serde_json::from_str(str_of(&p.values, "people")).unwrap_or_default();
        people.push(person);
        let people = partners::clean(&people).map_err(|_| {
            one(
                "partner",
                "This partner has too many people. Remove one first.",
            )
        })?;
        set.insert(
            "people".into(),
            json!(serde_json::to_string(&people).unwrap_or_default()),
        );
    }
    let mut kinds = strings(p.values.get("type"));
    let about = case.sent("about");
    let known = records
        .choices(org, partners::MODULE, "type")
        .iter()
        .any(|(v, _)| v == about);
    if known && !kinds.iter().any(|k| k == about) {
        kinds.push(about.to_owned());
        set.insert("type".into(), json!(kinds));
    }
    save(
        records,
        org,
        partners::MODULE,
        &p,
        set,
        p.version,
        &who.email,
    )
    .await
}
