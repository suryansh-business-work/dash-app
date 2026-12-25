//! Notices the other portals publish, sent as emails: what happened to a person's leave, salary or expense, changes
//! of who has access, what was decided on an approval, a sign-in exception or an account deletion, and a provider
//! connection that needs a look. One email per
//! person and event, however often the event is delivered. The organization switches each kind off or on, and an
//! email template of its own with the kind's name replaces the ready-made text. Reasons and remarks that were
//! written for the people who decide are never sent.

use crate::rules::{self, text};
use crate::{domains, library, outbox, preferences, routes};
use mongodb::bson::doc;
use portal_engine::catalog::catalog;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, MAX_HOPS};
use portal_engine::mail::escape;
use portal_engine::reactions::source_ref;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::tenancy;
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};

const MODULE: &str = "notice-rules";
/// The events that become emails.
pub const EVENTS: [&str; 9] = [
    "employee.notices.created",
    "hr.candidates.updated",
    "admin.member-changes.created",
    "admin.member-changes.updated",
    "admin.approvals.updated",
    "integrations.alerts.created",
    "tech.login-verifications.updated",
    "tech.deletion-requests.created",
    "tech.deletion-requests.updated",
];

#[derive(Debug, PartialEq)]
struct Kind {
    id: &'static str,
    group: &'static str,
    label: &'static str,
    about: &'static str,
    template: &'static str,
    /// Sent until the organization switches it off; the others only once it switches them on.
    usual: bool,
}

const fn kind(
    id: &'static str,
    group: &'static str,
    label: &'static str,
    about: &'static str,
    template: &'static str,
) -> Kind {
    Kind {
        id,
        group,
        label,
        about,
        template,
        usual: true,
    }
}

/// A kind that goes to people outside the organization, so nobody sends it without deciding to.
const fn asked_for(
    id: &'static str,
    group: &'static str,
    label: &'static str,
    about: &'static str,
    template: &'static str,
) -> Kind {
    Kind {
        usual: false,
        ..kind(id, group, label, about, template)
    }
}

const STAFF: &str = "To employees";
const APPLICANTS: &str = "To applicants";
const ACCESS: &str = "To people whose access changes";
const ASKED: &str = "To people who asked";
const OWNERS: &str = "To owners and admins";

const KINDS: [Kind; 26] = [
    kind(
        "employee-leave",
        STAFF,
        "Leave decisions",
        "A leave request was approved, rejected or changed.",
        "employee_notice",
    ),
    kind(
        "employee-salary",
        STAFF,
        "Salary notices",
        "A payslip is ready or a salary was paid.",
        "employee_notice",
    ),
    kind(
        "employee-bank",
        STAFF,
        "Bank detail notices",
        "Bank details were changed or checked.",
        "employee_notice",
    ),
    kind(
        "employee-target",
        STAFF,
        "Target notices",
        "A target was set or changed.",
        "employee_notice",
    ),
    kind(
        "employee-expense",
        STAFF,
        "Expense decisions",
        "An expense claim was approved, rejected or paid.",
        "employee_notice",
    ),
    kind(
        "employee-request",
        STAFF,
        "Requests to HR",
        "A request was answered, or someone asks for a decision.",
        "employee_update",
    ),
    kind(
        "employee-growth",
        STAFF,
        "Goals, reviews and trainings",
        "Something to do for a goal, a review or a training, and when it is due.",
        "employee_update",
    ),
    kind(
        "employee-record",
        STAFF,
        "Records and documents",
        "A document, a benefit or a probation ends soon, or something was added.",
        "employee_update",
    ),
    kind(
        "employee-checklist",
        STAFF,
        "Checklist steps",
        "A step of a joining or leaving checklist is due.",
        "employee_update",
    ),
    kind(
        "employee-news",
        STAFF,
        "Announcements",
        "The organization has news for its people.",
        "employee_update",
    ),
    asked_for(
        "applicant-interview",
        APPLICANTS,
        "Interview",
        "HR moved a candidate to the interview, or set another day.",
        "applicant_interview",
    ),
    asked_for(
        "applicant-offer",
        APPLICANTS,
        "Offer",
        "HR is making a candidate an offer.",
        "applicant_offer",
    ),
    asked_for(
        "applicant-rejected",
        APPLICANTS,
        "Not this time",
        "HR decided against a candidate. The note on why is never sent.",
        "applicant_rejected",
    ),
    kind(
        "member-invited",
        ACCESS,
        "Invitations",
        "Someone was added to the organization.",
        "member_invited",
    ),
    kind(
        "member-access",
        ACCESS,
        "Access changes",
        "Someone's role or portals changed.",
        "member_access",
    ),
    kind(
        "member-suspended",
        ACCESS,
        "Suspensions",
        "Someone's access is paused.",
        "member_suspended",
    ),
    kind(
        "member-restored",
        ACCESS,
        "Access given back",
        "A pause ended.",
        "member_restored",
    ),
    kind(
        "member-removed",
        ACCESS,
        "Removals",
        "Someone no longer belongs to the organization.",
        "member_removed",
    ),
    kind(
        "approval-decided",
        ASKED,
        "Approval decisions",
        "A request was approved or denied.",
        "approval_decided",
    ),
    kind(
        "sign-in-exception",
        ASKED,
        "Sign-in exceptions",
        "Someone who could not sign in may do so for a while, or not.",
        "sign_in_exception",
    ),
    kind(
        "account-deletion",
        ASKED,
        "Account deletions",
        "A request to delete an account came in, was done, refused or taken back.",
        "account_deletion",
    ),
    kind(
        "connection-failed",
        OWNERS,
        "Connection stopped working",
        "A provider refuses the connection, so messages may not go out.",
        "connection_alert",
    ),
    kind(
        "connection-recovered",
        OWNERS,
        "Connection works again",
        "A connection that had stopped answers again.",
        "connection_alert",
    ),
    kind(
        "connection-low-balance",
        OWNERS,
        "Provider balance is low",
        "A provider account is about to run out.",
        "connection_alert",
    ),
    kind(
        "connection-expiring",
        OWNERS,
        "Connection is about to expire",
        "A key or sign-in has to be renewed soon.",
        "connection_alert",
    ),
    kind(
        "domain-score",
        OWNERS,
        "A sending domain got worse",
        "The daily check of a domain email goes out from found less than before.",
        "domain_alert",
    ),
];

fn find(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.id == id)
}

/// Who a notice goes to.
#[derive(Debug, PartialEq)]
enum To {
    Person(String),
    /// Everyone who runs the organization.
    Managers,
}

#[derive(Debug, PartialEq)]
struct Notice {
    kind: &'static Kind,
    to: To,
    /// What it is about, so that it is sent once: `<portal>.<module>:<id>` and the step.
    source: String,
    vars: HashMap<String, String>,
}

fn vars<const N: usize>(pairs: [(&str, String); N]) -> HashMap<String, String> {
    pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// The address of an event when it is one, else the portal it is about.
fn link_or(link: &str, portal: &str) -> String {
    if link.starts_with("https://") || link.starts_with("http://") {
        link.to_owned()
    } else {
        portal_url(portal)
    }
}

fn portal_names(values: &Map<String, Value>) -> String {
    values
        .get("portals")
        .and_then(Value::as_array)
        .map(|all| {
            all.iter()
                .filter_map(Value::as_str)
                .map(|id| catalog().app(id).map_or(id, |a| a.name.as_str()))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|names| !names.is_empty())
        .unwrap_or_else(|| "none yet".to_owned())
}

/// The notices of the Employee portal that only tell: they stay in that portal unless the person wants them by email too
/// (the category "notification" of the mail preferences). The others are decisions, and go out whenever it asks.
const TOLD: [&str; 5] = ["request", "growth", "record", "checklist", "news"];

/// What a candidate hears when HR moves them on.
fn applicant(ev: &Envelope, id: &str, values: &Map<String, Value>) -> Option<Notice> {
    let t = |k: &str| text(values, k);
    let created = ev.kind.ends_with(".created");
    let changed = |k: &str| {
        let all = ev.data["changed"].as_array();
        all.is_some_and(|all| all.iter().any(|c| c == k))
    };
    let (stage, day) = (t("stage"), t("interviewDate"));
    if created || !(changed("stage") || stage == "interview" && changed("interviewDate")) {
        return None;
    }
    let when = if day.is_empty() {
        "We will tell you the day soon.".to_owned()
    } else {
        format!("The interview is on {day}.")
    };
    Some(Notice {
        kind: find(&format!("applicant-{stage}"))?,
        to: To::Person(t("email")),
        source: match stage.as_str() {
            "interview" => format!("hr.candidates:{id}:interview:{day}"),
            _ => format!("hr.candidates:{id}:{stage}"),
        },
        vars: vars([("name", t("name")), ("job", t("role")), ("when", when)]),
    })
}

/// What an event says, or None when it is nothing to write about.
fn read(ev: &Envelope) -> Option<Notice> {
    let values = ev.data["values"].as_object()?;
    let id = ev.data["id"].as_str()?;
    let t = |k: &str| text(values, k);
    let or = |v: String, other: &str| if v.is_empty() { other.to_owned() } else { v };
    match ev.kind.as_str() {
        "employee.notices.created"
            if t("channel") == "email" || TOLD.contains(&t("kind").as_str()) =>
        {
            Some(Notice {
                kind: find(&format!("employee-{}", t("kind")))?,
                to: To::Person(t("to")),
                source: format!("employee.notices:{id}"),
                vars: vars([
                    ("subject", t("subject")),
                    ("text", or(t("text"), &t("body"))),
                    ("link", link_or(&t("link"), "employee")),
                ]),
            })
        }
        "hr.candidates.updated" => applicant(ev, id, values),
        "admin.member-changes.created" | "admin.member-changes.updated"
            if t("status") == "done" =>
        {
            let kind = match t("action").as_str() {
                "invite" => "member-invited",
                "access" => "member-access",
                "suspend" => "member-suspended",
                "restore" => "member-restored",
                "remove" => "member-removed",
                _ => return None,
            };
            Some(Notice {
                kind: find(kind)?,
                source: format!("admin.member-changes:{id}:done"),
                vars: vars([
                    ("name", or(t("name"), &t("email"))),
                    ("role", or(t("role"), "member")),
                    ("portals", portal_names(values)),
                    ("link", format!("https://{}", catalog().domain)),
                ]),
                to: To::Person(t("email")),
            })
        }
        "admin.approvals.updated" => {
            let decision = t("status");
            let (asked, decided) = (t("requestedBy"), t("reviewedBy"));
            // Nobody needs an email about their own decision.
            if !matches!(decision.as_str(), "approved" | "denied")
                || asked.eq_ignore_ascii_case(&decided)
            {
                return None;
            }
            Some(Notice {
                kind: find("approval-decided")?,
                source: format!("admin.approvals:{id}:{decision}"),
                vars: vars([
                    ("title", or(t("title"), "Your request")),
                    ("decision", decision),
                    ("by", or(decided, "an admin")),
                    ("link", portal_url("admin")),
                ]),
                to: To::Person(asked),
            })
        }
        "integrations.alerts.created" => Some(Notice {
            kind: find(&format!("connection-{}", t("kind")))?,
            to: To::Managers,
            source: format!("integrations.alerts:{id}"),
            vars: vars([
                ("title", t("title")),
                ("message", t("message")),
                ("connection", t("connectionName")),
                ("link", link_or(&t("link"), "integrations")),
            ]),
        }),
        "tech.login-verifications.updated" => {
            let decision = t("exceptionStatus");
            if !matches!(decision.as_str(), "approved" | "rejected") {
                return None;
            }
            let outcome = if decision == "approved" {
                format!("You can sign in until {}.", moment(&t("validUntil")))
            } else {
                "You cannot sign in this way.".to_owned()
            };
            Some(Notice {
                kind: find("sign-in-exception")?,
                source: format!("tech.login-verifications:{id}:{decision}"),
                vars: vars([
                    ("name", or(t("name"), &t("email"))),
                    ("decision", decision),
                    ("outcome", outcome),
                    ("note", t("decisionNote")),
                ]),
                to: To::Person(t("email")),
            })
        }
        "tech.deletion-requests.created" | "tech.deletion-requests.updated" => {
            let status = t("status");
            let (subject, message) = deletion(&status, &t("scheduledDeleteAt"))?;
            Some(Notice {
                kind: find("account-deletion")?,
                source: format!("tech.deletion-requests:{id}:{status}"),
                vars: vars([
                    ("name", or(t("name"), &t("email"))),
                    ("subject", subject.to_owned()),
                    ("message", message),
                ]),
                to: To::Person(t("email")),
            })
        }
        _ => None,
    }
}

/// A moment as everyone reads it: `2026-12-31T08:30:00Z` is 2026-12-31 08:30 UTC.
fn moment(at: &str) -> String {
    match at.split_once('T') {
        Some((day, time)) => format!("{day} {} UTC", time.chars().take(5).collect::<String>()),
        None => at.to_owned(),
    }
}

/// What the person hears about the request to delete their account. Why it was refused stays with the team.
fn deletion(status: &str, day: &str) -> Option<(&'static str, String)> {
    Some(match status {
        "pending" => (
            "We will delete your account",
            if day.is_empty() {
                "We received the request to delete your account.".to_owned()
            } else {
                format!(
                    "We received the request to delete your account. It will be deleted on {day}."
                )
            } + " If you did not ask for this, please tell us right away.",
        ),
        "completed" => (
            "Your account was deleted",
            "Your account and what belonged to it were deleted.".to_owned(),
        ),
        "rejected" => (
            "Your account was not deleted",
            "We could not delete your account. Please contact us to hear more.".to_owned(),
        ),
        "cancelled" => (
            "Your account stays",
            "The request to delete your account was taken back. Nothing was deleted.".to_owned(),
        ),
        _ => return None,
    })
}

/// A value inside HTML: its signs as signs, its lines as lines, and no placeholder of its own.
fn in_html(value: &str) -> String {
    escape(value.trim())
        .replace("{{", "&#123;&#123;")
        .replace("\r\n", "\n")
        .replace('\n', "<br>")
}

/// The email of a kind, from the organization's own template or the ready-made one.
struct Composed {
    template: Map<String, Value>,
    rendered: rules::Rendered,
    own: bool,
    /// Why it is not sent: the organization switched its template off, or the text does not fit.
    stopped: Option<(&'static str, String)>,
}

async fn compose(
    records: &Records,
    org: &str,
    kind: &Kind,
    given: &HashMap<String, String>,
) -> ApiResult<Composed> {
    let mut plain = given.clone();
    plain.insert("company".into(), preferences::org_name(records, org).await?);
    let safe: HashMap<String, String> =
        plain.iter().map(|(k, v)| (k.clone(), in_html(v))).collect();
    let mine = routes::email_template(records, org, kind.template, "en").await?;
    let own = mine.is_some();
    let (template, fragment) = match mine {
        Some(t) => {
            let wrap = text(&t.values, "fragment");
            let fragment = routes::fragment(records, org, Some(&wrap)).await?;
            (t.values, fragment)
        }
        None => library::ready_made(records, org, kind.template).await?,
    };
    let mut rendered = routes::rendered(&template, fragment, &safe);
    rendered.subject = rules::apply_vars(&text(&template, "subject"), &plain)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect();
    let off = template.get("active").and_then(Value::as_bool) == Some(false);
    let stopped = if off {
        let name = kind.template;
        Some(("skipped", format!("Template \"{name}\" is not active")))
    } else {
        rendered
            .errors
            .first()
            .cloned()
            .or_else(|| routes::too_long(&rendered))
            .map(|why| ("failed", why))
    };
    Ok(Composed {
        template,
        rendered,
        own,
        stopped,
    })
}

async fn rule(records: &Records, org: &str, kind: &str) -> ApiResult<Option<RecordView>> {
    let matching = json!({ "kind": kind });
    Ok(records
        .all(org, MODULE, matching.as_object().expect("object"))
        .await?
        .into_iter()
        .next())
}

fn on(kind: &Kind, rule: Option<&RecordView>) -> bool {
    let said = rule.and_then(|r| r.values.get("enabled")?.as_bool());
    said.unwrap_or(kind.usual)
}

/// Letters other portals wrote themselves, by the portal that may send them. HR: payslips, letters, messages, codes and
/// help to sign in. Tech: codes, addresses to confirm, incidents and release notes. Client: codes for people who apply as a
/// partner, and what became of it. Marketing: codes for contests and news to winners. None keeps records of them, so no reaction of `portal.json` can name them.
pub const LETTERS: [(&str, &str); 5] = [
    ("admin", "admin.mails.created"),
    ("hr", "hr.mails.created"),
    ("tech", "tech.mails.created"),
    ("client", "client.mails.created"),
    ("marketing", "marketing.mails.created"),
];

pub fn is_letter(ev: &Envelope) -> bool {
    LETTERS.contains(&(ev.source.as_str(), ev.kind.as_str()))
}

/// Turns such a letter into its message, once: hidden from everyone here, with its file.
pub async fn letter(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = &ev.data["values"];
    let Some(source) = source_ref(ev).filter(|_| v["status"] == "queued" && ev.hops < MAX_HOPS)
    else {
        return Ok(());
    };
    if written(records, &ev.org_id, &source).await? {
        return Ok(());
    }
    let values = json!({
        "recipient": v["email"], "channel": "email", "category": v["category"], "subject": v["subject"], "body": v["body"],
        "attachments": v["attachments"], "secret": true, "status": "queued", "origin": "automation",
    });
    let mut values = values.as_object().cloned().unwrap_or_default();
    outbox::prepare(records, &ev.org_id, None, &mut values).await?;
    let actor = Actor {
        email: ev.actor.clone(),
        hops: ev.hops + 1,
    };
    records
        .create(&ev.org_id, "messages", &values, Some(source), &actor)
        .await?;
    Ok(())
}

/// Was this written already? A row someone deleted from the log counts too.
async fn written(records: &Records, org: &str, source: &str) -> ApiResult<bool> {
    Ok(records
        .coll("messages")
        .find_one(doc! { "orgId": org, "source": source })
        .projection(doc! { "_id": 1 })
        .await?
        .is_some())
}

/// Turns an event into its email, or into nothing when the organization does not want that kind.
pub async fn handle(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if ev.hops >= MAX_HOPS {
        return Ok(());
    }
    match read(ev) {
        Some(notice) => deliver(records, &ev.org_id, &notice, ev.hops + 1).await,
        None => Ok(()),
    }
}

/// The score of a domain email goes out from went down: whoever runs the organization is told.
pub async fn domain_dropped(
    records: &Records,
    org: &str,
    result: &Value,
    was: i64,
) -> ApiResult<()> {
    let Some(kind) = find("domain-score") else {
        return Ok(());
    };
    let (domain, fixes) = domains::told(result);
    let now = result["score"].as_i64().unwrap_or(0);
    let at = result["checkedAt"].as_str().unwrap_or_default();
    let notice = Notice {
        kind,
        to: To::Managers,
        source: format!("communications.domains:{domain}:{at}"),
        vars: vars([
            ("domain", domain),
            ("score", now.to_string()),
            ("before", was.to_string()),
            ("fixes", fixes),
            (
                "link",
                format!("{}/o/{org}/email-dashboard", portal_url("communications")),
            ),
        ]),
    };
    deliver(records, org, &notice, 1).await
}

async fn deliver(records: &Records, org: &str, notice: &Notice, hops: u32) -> ApiResult<()> {
    if !on(
        notice.kind,
        rule(records, org, notice.kind.id).await?.as_ref(),
    ) {
        return Ok(());
    }
    let to: BTreeSet<String> = match &notice.to {
        To::Person(one) => rules::single_email(one).into_iter().collect(),
        To::Managers => tenancy::members(&records.db, org)
            .await?
            .into_iter()
            .filter(|m| m.role != "member")
            .filter_map(|m| rules::single_email(&m.email))
            .collect(),
    };
    let mut email: Option<Composed> = None;
    let actor = Actor {
        email: "notices@communications".into(),
        hops,
    };
    for address in to {
        let source = match notice.to {
            To::Person(_) => notice.source.clone(),
            To::Managers => format!("{}:{}", notice.source, address.to_lowercase()),
        };
        if written(records, org, &source).await? {
            continue;
        }
        let c = match email.take() {
            Some(c) => c,
            None => compose(records, org, notice.kind, &notice.vars).await?,
        };
        let (status, error) = c
            .stopped
            .as_ref()
            .map_or(("queued", ""), |(s, e)| (*s, e.as_str()));
        let mut values = routes::message(
            &address,
            &c.template,
            &c.rendered,
            &notice.vars,
            status,
            error,
            "automation",
        );
        outbox::prepare(records, org, None, &mut values).await?;
        records
            .create(org, "messages", &values, Some(source), &actor)
            .await?;
        email = Some(c);
    }
    Ok(())
}

// ---- The organization's choices ----

/// Every kind of notice, whether it is sent, and which template writes it.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let rules_now = records.all(org, MODULE, &Map::new()).await?;
    let templates = routes::email_templates(records, org).await?;
    let items: Vec<Value> = KINDS
        .iter()
        .map(|k| {
            let r = rules_now.iter().find(|r| text(&r.values, "kind") == k.id);
            let mine = routes::pick_template(&templates, k.template, "en");
            json!({
                "kind": k.id, "group": k.group, "label": k.label, "about": k.about, "enabled": on(k, r),
                "version": r.map_or(0, |r| r.version), "updatedBy": r.map(|r| r.updated_by.clone()),
                "updatedAt": r.map(|r| r.updated_at.clone()),
                "template": k.template, "templateId": mine.map(|t| t.id.clone()),
                "templateActive": mine.is_none_or(|t| t.values.get("active").and_then(Value::as_bool) != Some(false)),
            })
        })
        .collect();
    Ok(json!({ "items": items }))
}

fn known(id: &str) -> ApiResult<&'static Kind> {
    find(id).ok_or_else(|| ApiError::not_found("No such notice."))
}

/// What one kind of notice looks like, with sample values.
pub async fn preview(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let k = known(id)?;
    let c = compose(records, org, k, &library::samples(k.template)).await?;
    Ok(json!({
        "kind": k.id, "label": k.label, "template": k.template, "own": c.own, "subject": c.rendered.subject,
        "html": c.rendered.html, "stopped": c.stopped.map(|(_, why)| why),
    }))
}

/// Switches a kind on or off. `version` is the one that was read (0: none saved yet); None takes the current one.
pub async fn save(
    records: &Records,
    org: &str,
    id: &str,
    enabled: bool,
    version: Option<i64>,
    actor: &Actor,
) -> ApiResult<Value> {
    let k = known(id)?;
    let values = json!({ "name": k.label, "kind": k.id, "enabled": enabled });
    let values = values.as_object().expect("object");
    match rule(records, org, k.id).await? {
        None => {
            records.create(org, MODULE, values, None, actor).await?;
        }
        Some(r) => {
            let version = version.unwrap_or(r.version);
            if let Outcome::Conflict(now) = records
                .update(org, MODULE, &r.id, values, version, actor)
                .await?
            {
                return Err(ApiError::conflict(now.json()));
            }
        }
    }
    list(records, org).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, values: Value) -> Envelope {
        let source = kind.split('.').next().unwrap().to_owned();
        let data =
            json!({ "id": "r1", "title": "x", "values": values, "changed": [], "source": null });
        Envelope::new(kind, &source, "acme", "", 0, data)
    }

    #[test]
    fn only_what_stays_inside_goes_out_by_itself() {
        let inside = kind("leave", STAFF, "Leave", "Their leave was decided", "staff");
        assert!(inside.usual);
        let outside = asked_for("offer", APPLICANTS, "Offer", "They get an offer", "hr");
        assert!(!outside.usual);
        assert_eq!((outside.id, outside.template), ("offer", "hr"));
        for k in &KINDS {
            assert!(k.group != APPLICANTS || !k.usual, "{}", k.id);
        }
    }

    #[test]
    fn every_kind_has_a_ready_made_text() {
        for k in &KINDS {
            assert!(!library::samples(k.template).is_empty(), "{}", k.template);
        }
    }

    #[test]
    fn reads_what_is_worth_an_email() {
        let n = read(&ev(
            "admin.member-changes.updated",
            json!({ "email": "ravi@acme.com", "action": "invite", "status": "done", "role": "admin", "portals": ["crm", "odd"], "reason": "secret" }),
        ))
        .unwrap();
        assert_eq!(n.kind.id, "member-invited");
        assert_eq!(n.to, To::Person("ravi@acme.com".into()));
        assert_eq!(n.vars["name"], "ravi@acme.com");
        assert!(n.vars["portals"].ends_with(", odd"), "{:?}", n.vars);
        assert!(!n.vars.values().any(|v| v.contains("secret")));
        let n = read(&ev(
            "integrations.alerts.created",
            json!({ "kind": "low-balance", "title": "SMS: Main", "message": "Low", "link": "javascript:x" }),
        ))
        .unwrap();
        assert_eq!(
            (n.kind.id, &n.to),
            ("connection-low-balance", &To::Managers)
        );
        assert_eq!(n.vars["link"], portal_url("integrations"));
        for (kind, values) in [
            (
                "admin.member-changes.created",
                json!({ "action": "suspend", "status": "waiting", "email": "a@x.com" }),
            ),
            (
                "admin.member-changes.created",
                json!({ "action": "dance", "status": "done", "email": "a@x.com" }),
            ),
            (
                "admin.approvals.updated",
                json!({ "status": "pending", "requestedBy": "a@x.com" }),
            ),
            (
                "admin.approvals.updated",
                json!({ "status": "approved", "requestedBy": "a@x.com", "reviewedBy": "A@x.com" }),
            ),
            (
                "employee.notices.created",
                json!({ "channel": "none", "kind": "leave", "to": "a@x.com" }),
            ),
            (
                "employee.notices.created",
                json!({ "channel": "email", "kind": "lottery", "to": "a@x.com" }),
            ),
            ("integrations.alerts.created", json!({ "kind": "new" })),
            (
                "tech.login-verifications.updated",
                json!({ "exceptionStatus": "pending", "email": "a@x.com" }),
            ),
            (
                "tech.deletion-requests.updated",
                json!({ "status": "odd", "email": "a@x.com" }),
            ),
            ("crm.leads.created", json!({})),
        ] {
            assert_eq!(read(&ev(kind, values)), None, "{kind}");
        }
    }

    #[test]
    fn tells_people_about_sign_ins_and_deletions() {
        let sent = |kind: &str, values: Value| read(&ev(kind, values)).unwrap();
        let n = sent(
            "tech.login-verifications.updated",
            json!({ "exceptionStatus": "approved", "email": "a@x.com", "validUntil": "2026-12-31T08:30:00Z", "decisionNote": "Ok" }),
        );
        assert_eq!(n.source, "tech.login-verifications:r1:approved");
        assert_eq!(
            (n.vars["outcome"].as_str(), n.vars["note"].as_str()),
            ("You can sign in until 2026-12-31 08:30 UTC.", "Ok")
        );
        let n = sent(
            "tech.login-verifications.updated",
            json!({ "exceptionStatus": "rejected", "email": "a@x.com", "name": "Asha" }),
        );
        assert_eq!(n.vars["outcome"], "You cannot sign in this way.");
        assert_eq!(n.vars["name"], "Asha");
        for (status, day, says) in [
            ("pending", "2027-01-02", "deleted on 2027-01-02. If you did"),
            ("pending", "", "your account. If you did"),
            ("completed", "", "were deleted"),
            ("rejected", "", "could not delete"),
            ("cancelled", "", "Nothing was deleted"),
        ] {
            let n = sent(
                "tech.deletion-requests.created",
                json!({ "status": status, "email": "a@x.com", "scheduledDeleteAt": day, "note": "secret" }),
            );
            assert_eq!(n.to, To::Person("a@x.com".into()));
            assert!(n.vars["message"].contains(says), "{status}: {:?}", n.vars);
            assert!(!n.vars.values().any(|v| v.contains("secret")));
        }
        assert_eq!(moment("soon"), "soon");
    }

    #[test]
    fn values_stay_text() {
        assert_eq!(in_html(" a<b\n{{x}} "), "a&lt;b<br>&#123;&#123;x}}");
    }
}
