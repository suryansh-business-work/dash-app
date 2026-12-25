//! Ready-made templates and the general header and footer: install the missing ones, put a changed one back, wrap
//! many templates in one fragment at once. And two ways to work on a template: the AI writer, and a test message on
//! WhatsApp or SMS.

use crate::routes::{BODY_MAX, refuse, template};
use crate::rules::Fragment;
use crate::{outbox, rules, versions};
use portal_engine::ai::{AiAsk, PromptDef};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

/// The key of the fragment every ready-made email is wrapped in.
const GENERAL: &str = "general";
const SYSTEM_PROMPT: &str = "communications.email-writer.system";
const USER_PROMPT: &str = "communications.email-writer.user";
const ASK_MAX: usize = 2_000;

struct Starter {
    name: &'static str,
    channel: &'static str,
    category: &'static str,
    description: &'static str,
    subject: &'static str,
    body: &'static str,
    /// key, sample.
    vars: &'static [(&'static str, &'static str)],
}

const COMPANY: (&str, &str) = ("company", "Your company");
const NAME: (&str, &str) = ("name", "Asha");
const JOB: (&str, &str) = ("job", "Designer");
const ROLE: (&str, &str) = ("role", "admin");
const PORTALS: (&str, &str) = ("portals", "Finance, HR");

/// What any business sends. WhatsApp and SMS variables are numbered, the way the providers want them.
const STARTERS: [Starter; 25] = [
    Starter {
        name: "welcome",
        channel: "email",
        category: "transactional",
        description: "Sent when someone joins.",
        subject: "Welcome to {{company}}, {{name}}",
        body: "<h2>Welcome, {{name}}</h2>\n<p>Your account at {{company}} is ready.</p>\n<p><a href=\"{{link}}\">Open your account</a></p>",
        vars: &[NAME, COMPANY, ("link", "https://example.com")],
    },
    Starter {
        name: "password_reset",
        channel: "email",
        category: "authentication",
        description: "The link to choose a new password.",
        subject: "Choose a new password",
        body: "<p>Hello {{name}},</p>\n<p>Someone asked for a new password for your account. The link works for {{minutes}} minutes.</p>\n<p><a href=\"{{link}}\">Choose a new password</a></p>\n<p>Was it not you? You can ignore this email.</p>",
        vars: &[
            NAME,
            ("minutes", "30"),
            ("link", "https://example.com/reset"),
        ],
    },
    Starter {
        name: "booking_confirmed",
        channel: "email",
        category: "transactional",
        description: "An order, visit or booking is confirmed.",
        subject: "Confirmed: {{item}} on {{date}}",
        body: "<p>Hello {{name}},</p>\n<p>{{item}} is confirmed for <strong>{{date}}</strong>.</p>\n<p>Reference: {{reference}}</p>",
        vars: &[
            NAME,
            ("item", "Your visit"),
            ("date", "12 January, 4 pm"),
            ("reference", "REF-1001"),
        ],
    },
    Starter {
        name: "payment_receipt",
        channel: "email",
        category: "billing",
        description: "A payment arrived.",
        subject: "Receipt for {{amount}}",
        body: "<p>Hello {{name}},</p>\n<p>We received your payment of <strong>{{amount}}</strong> on {{date}}.</p>\n<p>Receipt number: {{reference}}</p>",
        vars: &[
            NAME,
            ("amount", "1,200"),
            ("date", "12 January"),
            ("reference", "RCPT-1001"),
        ],
    },
    Starter {
        name: "reminder",
        channel: "email",
        category: "notification",
        description: "Something is coming up.",
        subject: "Reminder: {{item}} on {{date}}",
        body: "<p>Hello {{name}},</p>\n<p>This is a reminder about {{item}} on <strong>{{date}}</strong>.</p>",
        vars: &[NAME, ("item", "your visit"), ("date", "12 January, 4 pm")],
    },
    Starter {
        name: "newsletter",
        channel: "email",
        category: "marketing",
        description: "News and offers, with the unsubscribe link.",
        subject: "{{headline}}",
        body: "<h2>{{headline}}</h2>\n<p>Hello {{name}},</p>\n<p>{{message}}</p>\n<p><a href=\"{{link}}\">Read more</a></p>\n<p><small><a href=\"{{unsubscribe_url}}\">Unsubscribe</a></small></p>",
        vars: &[
            ("headline", "What is new this month"),
            NAME,
            ("message", "Here is what we have been working on."),
            ("link", "https://example.com/news"),
        ],
    },
    Starter {
        name: "feedback_request",
        channel: "email",
        category: "service",
        description: "Ask how it went.",
        subject: "How did we do, {{name}}?",
        body: "<p>Hello {{name}},</p>\n<p>Thank you for choosing {{company}}. Two minutes of your time help us improve.</p>\n<p><a href=\"{{link}}\">Give feedback</a></p>",
        vars: &[NAME, COMPANY, ("link", "https://example.com/feedback")],
    },
    Starter {
        name: "wa_reminder",
        channel: "whatsapp",
        category: "utility",
        description: "A reminder on WhatsApp.",
        subject: "",
        body: "Hello {{1}}, this is a reminder about {{2}} on {{3}}.",
        vars: &[
            ("1", "Asha"),
            ("2", "your visit"),
            ("3", "12 January, 4 pm"),
        ],
    },
    Starter {
        name: "wa_update",
        channel: "whatsapp",
        category: "utility",
        description: "The status of an order or request.",
        subject: "",
        body: "Hello {{1}}, your request {{2}} is now {{3}}.",
        vars: &[("1", "Asha"), ("2", "REF-1001"), ("3", "ready")],
    },
    Starter {
        name: "sms_reminder",
        channel: "sms",
        category: "utility",
        description: "A short reminder by SMS.",
        subject: "",
        body: "Reminder: {{1}} on {{2}}.",
        vars: &[("1", "your visit"), ("2", "12 January, 4 pm")],
    },
    // Notices of the other portals (`notices`); one of these names replaces the ready-made text of a notice.
    Starter {
        name: "employee_notice",
        channel: "email",
        category: "internal",
        description: "A notice to an employee: leave, salary, bank, target or expense.",
        subject: "{{subject}}",
        body: "<p>{{text}}</p>\n<p><a href=\"{{link}}\">Open it</a></p>",
        vars: &[
            ("subject", "Your leave was approved"),
            ("text", "Your leave from 12 to 14 January was approved."),
            ("link", "https://example.com"),
        ],
    },
    Starter {
        name: "employee_update",
        channel: "email",
        category: "notification",
        description: "Something an employee can read in the portal too: requests, goals, records, checklists, news.",
        subject: "{{subject}}",
        body: "<p>{{text}}</p>\n<p><a href=\"{{link}}\">Open it</a></p>\n<p style=\"font-size:12px;color:#6b7280\">You can read this in the Employee portal too. <a href=\"{{unsubscribe_url}}\">Choose which emails you get</a>.</p>",
        vars: &[
            ("subject", "Training: Fire safety"),
            (
                "text",
                "Your training \"Fire safety\" is due on 14 January.",
            ),
            ("link", "https://example.com"),
        ],
    },
    Starter {
        name: "applicant_interview",
        channel: "email",
        category: "transactional",
        description: "An applicant is invited to an interview.",
        subject: "{{job}} at {{company}}: your interview",
        body: "<p>Hello {{name}},</p>\n<p>We would like to talk with you about the job {{job}}. {{when}}</p>\n<p>If the day does not suit you, answer this email.</p>",
        vars: &[
            NAME,
            JOB,
            COMPANY,
            ("when", "The interview is on 2027-01-14."),
        ],
    },
    Starter {
        name: "applicant_offer",
        channel: "email",
        category: "transactional",
        description: "An applicant gets an offer.",
        subject: "{{job}} at {{company}}: we would like you to join",
        body: "<p>Hello {{name}},</p>\n<p>We would like you to join {{company}} as {{job}}. We will send you the details of our offer soon.</p>",
        vars: &[NAME, JOB, COMPANY],
    },
    Starter {
        name: "applicant_rejected",
        channel: "email",
        category: "transactional",
        description: "An applicant is not chosen.",
        subject: "{{job}} at {{company}}",
        body: "<p>Hello {{name}},</p>\n<p>Thank you for your time and your interest in the job {{job}}. We decided to go on with other applicants. We wish you all the best.</p>",
        vars: &[NAME, JOB, COMPANY],
    },
    Starter {
        name: "member_invited",
        channel: "email",
        category: "transactional",
        description: "Someone was added to the organization.",
        subject: "You were added to {{company}}",
        body: "<p>Hello {{name}},</p>\n<p>You can now sign in to {{company}} as {{role}}, with this email address. Your portals: {{portals}}.</p>\n<p><a href=\"{{link}}\">Sign in</a></p>",
        vars: &[
            NAME,
            COMPANY,
            ROLE,
            PORTALS,
            ("link", "https://example.com"),
        ],
    },
    Starter {
        name: "member_access",
        channel: "email",
        category: "transactional",
        description: "Someone has a new role or other portals.",
        subject: "Your access at {{company}} changed",
        body: "<p>Hello {{name}},</p>\n<p>You are now {{role}} at {{company}}. Your portals: {{portals}}.</p>\n<p><a href=\"{{link}}\">Sign in</a></p>",
        vars: &[
            NAME,
            COMPANY,
            ROLE,
            PORTALS,
            ("link", "https://example.com"),
        ],
    },
    Starter {
        name: "member_suspended",
        channel: "email",
        category: "transactional",
        description: "Someone's access is paused.",
        subject: "Your access at {{company}} is paused",
        body: "<p>Hello {{name}},</p>\n<p>Your access at {{company}} is paused for now. Ask an admin of {{company}} if you think this is a mistake.</p>",
        vars: &[NAME, COMPANY],
    },
    Starter {
        name: "member_restored",
        channel: "email",
        category: "transactional",
        description: "A pause ended.",
        subject: "Your access at {{company}} is back",
        body: "<p>Hello {{name}},</p>\n<p>You can sign in to {{company}} again.</p>\n<p><a href=\"{{link}}\">Sign in</a></p>",
        vars: &[NAME, COMPANY, ("link", "https://example.com")],
    },
    Starter {
        name: "member_removed",
        channel: "email",
        category: "transactional",
        description: "Someone no longer belongs to the organization.",
        subject: "You no longer have access at {{company}}",
        body: "<p>Hello {{name}},</p>\n<p>You were removed from {{company}} and can no longer open its portals. Ask an admin of {{company}} if you think this is a mistake.</p>",
        vars: &[NAME, COMPANY],
    },
    Starter {
        name: "approval_decided",
        channel: "email",
        category: "internal",
        description: "A request was approved or denied.",
        subject: "{{title}}: {{decision}}",
        body: "<p>Your request <strong>{{title}}</strong> was {{decision}} by {{by}}.</p>\n<p><a href=\"{{link}}\">Open it</a></p>",
        vars: &[
            ("title", "Refund for REF-1001"),
            ("decision", "approved"),
            ("by", "asha@example.com"),
            ("link", "https://example.com"),
        ],
    },
    Starter {
        name: "sign_in_exception",
        channel: "email",
        category: "internal",
        description: "An exception for a sign-in that failed was decided.",
        subject: "Your sign-in request was {{decision}}",
        body: "<p>Hello {{name}},</p>\n<p>{{outcome}}</p>\n<p>{{note}}</p>",
        vars: &[
            ("name", "Ravi Kumar"),
            ("decision", "approved"),
            ("outcome", "You can sign in until 2026-12-31 08:30 UTC."),
            ("note", "Use the office network next time."),
        ],
    },
    Starter {
        name: "account_deletion",
        channel: "email",
        category: "internal",
        description: "What happens with a request to delete an account.",
        subject: "{{subject}}",
        body: "<p>Hello {{name}},</p>\n<p>{{message}}</p>",
        vars: &[
            ("name", "Ravi Kumar"),
            ("subject", "Your account was deleted"),
            (
                "message",
                "Your account and what belonged to it were deleted.",
            ),
        ],
    },
    Starter {
        name: "connection_alert",
        channel: "email",
        category: "internal",
        description: "A provider connection needs a look, or works again.",
        subject: "{{title}}",
        body: "<p>{{message}}</p>\n<p>Connection: {{connection}}</p>\n<p><a href=\"{{link}}\">Open Integrations</a></p>",
        vars: &[
            ("title", "Email: Main stopped working"),
            ("message", "The provider refused the sign-in."),
            ("connection", "Main"),
            ("link", "https://example.com"),
        ],
    },
    Starter {
        name: "domain_alert",
        channel: "email",
        category: "internal",
        description: "The daily check of a domain email goes out from found less than before.",
        subject: "{{domain}} dropped from {{before}} to {{score}} out of 100",
        body: "<p>Mail from {{domain}} may land in spam. What to fix:</p>\n<p>{{fixes}}</p>\n<p><a href=\"{{link}}\">Open the email dashboard</a></p>",
        vars: &[
            ("domain", "example.com"),
            ("before", "100"),
            ("score", "75"),
            (
                "fixes",
                "DMARC is missing. Add a TXT record on _dmarc.example.com.",
            ),
            ("link", "https://example.com"),
        ],
    },
];

const HEADER: &str = "<!doctype html>\n<html>\n<body style=\"margin:0;background:#f4f5f7;font-family:Arial,Helvetica,sans-serif;color:#1f2937\">\n<div style=\"max-width:600px;margin:0 auto;padding:24px;background:#ffffff\">\n<p style=\"font-size:18px;font-weight:bold;margin:0 0 24px\">{{company}}</p>";
const FOOTER: &str = "<hr style=\"border:0;border-top:1px solid #e5e7eb;margin:24px 0\">\n<p style=\"font-size:12px;color:#6b7280\">{{footer_note}}</p>\n<p style=\"font-size:12px;color:#6b7280\">{{company}}</p>\n</div>\n</body>\n</html>";

/// Where the email goes in the brand's frame, and the sentence under it.
const EMAIL: &str = "<!--email-->";
const NOTE: &str = "<p style=\"font-size:12px;color:#4b5563;margin:24px 0 0\">{{footer_note}}</p>";

/// The texts a reset puts back.
const TEMPLATE_KEYS: [&str; 7] = [
    "category",
    "description",
    "subject",
    "body",
    "variables",
    "design",
    "mjml",
];
const FRAGMENT_KEYS: [&str; 2] = ["header", "footer"];

fn object(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

fn starter_values(s: &Starter) -> Map<String, Value> {
    let mut vars = s.vars.to_vec();
    if s.channel == "email" && !vars.contains(&COMPANY) {
        // The general header and footer name the company.
        vars.push(COMPANY);
    }
    let vars: Vec<Value> = vars
        .iter()
        .map(|(k, v)| json!({ "key": k, "sample": v }))
        .collect();
    object(json!({
        "name": s.name, "channel": s.channel, "category": s.category, "language": "en", "description": s.description,
        "subject": s.subject, "body": s.body, "variables": json!(vars).to_string(),
    }))
}

fn fragment_values() -> Map<String, Value> {
    object(json!({ "name": "General", "key": GENERAL, "header": HEADER, "footer": FOOTER }))
}

fn differs(now: &Map<String, Value>, original: &Map<String, Value>, keys: &[&str]) -> bool {
    keys.iter()
        .any(|k| rules::text(now, k).trim() != rules::text(original, k).trim())
}

/// The ready-made template a template came from, by its name, channel and language.
fn starter_of(t: &Map<String, Value>) -> Option<&'static Starter> {
    let is = |k: &str, v: &str| rules::text(t, k) == v;
    STARTERS.iter().find(|s| {
        is("name", s.name)
            && is("channel", s.channel)
            && (is("language", "en") || is("language", ""))
    })
}

async fn every(records: &Records, org: &str, module: &str) -> ApiResult<Vec<RecordView>> {
    records.all(org, module, &Map::new()).await
}

async fn general(records: &Records, org: &str) -> ApiResult<Option<RecordView>> {
    Ok(every(records, org, "fragments")
        .await?
        .into_iter()
        .find(|f| rules::text(&f.values, "key") == GENERAL))
}

/// A fragment as emails use it. The general one, as long as nobody wrote their own, gives way to the organization's
/// brand: the engine's frame ([`Brand::dress`](portal_engine::brand::Brand::dress)), which other emails get from
/// Integrations, around the email and its footer sentence.
pub async fn as_sent(
    records: &Records,
    org: &str,
    values: &Map<String, Value>,
) -> ApiResult<Fragment> {
    let text = |k: &str| rules::text(values, k);
    let mut fragment = Fragment {
        name: text("name"),
        header: text("header"),
        footer: text("footer"),
        active: values.get("active").and_then(Value::as_bool) != Some(false),
    };
    let ready_made = text("key") == GENERAL && !differs(values, &fragment_values(), &FRAGMENT_KEYS);
    if ready_made && let Some(brand) = records.brand(org).await? {
        let framed = brand.dress(EMAIL, &portal_url("communications"));
        if let Some((above, below)) = framed.split_once(EMAIL) {
            above.clone_into(&mut fragment.header);
            fragment.footer = format!("{NOTE}{below}");
        }
    }
    Ok(fragment)
}

/// The sample values of a ready-made template.
pub fn samples(name: &str) -> HashMap<String, String> {
    STARTERS
        .iter()
        .filter(|s| s.name == name)
        .flat_map(|s| s.vars)
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

/// A ready-made email as it is sent when the organization has no template of that name: in the organization's
/// general fragment, or else in the ready-made one.
pub async fn ready_made(
    records: &Records,
    org: &str,
    name: &str,
) -> ApiResult<(Map<String, Value>, Option<Result<Fragment, String>>)> {
    let starter = STARTERS
        .iter()
        .find(|s| s.name == name)
        .ok_or_else(|| ApiError::not_found("There is no ready-made template of this name."))?;
    let wrap = general(records, org)
        .await?
        .map_or_else(fragment_values, |f| f.values);
    let fragment = as_sent(records, org, &wrap).await?;
    Ok((starter_values(starter), Some(Ok(fragment))))
}

fn made_from<'a>(mine: &'a [RecordView], s: &Starter) -> Option<&'a RecordView> {
    mine.iter()
        .find(|t| starter_of(&t.values).is_some_and(|x| x.name == s.name))
}

/// Every ready-made template, whether the organization has it, and whether it changed it.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let mine = every(records, org, "templates").await?;
    let items: Vec<Value> = STARTERS
        .iter()
        .map(|s| {
            let has = made_from(&mine, s);
            json!({
                "name": s.name, "channel": s.channel, "category": s.category, "description": s.description,
                "id": has.map(|t| t.id.clone()),
                "changed": has.is_some_and(|t| differs(&t.values, &starter_values(s), &TEMPLATE_KEYS)),
            })
        })
        .collect();
    let fragment = general(records, org).await?;
    Ok(json!({
        "items": items,
        "fragment": {
            "key": GENERAL, "id": fragment.as_ref().map(|f| f.id.clone()),
            "changed": fragment.is_some_and(|f| differs(&f.values, &fragment_values(), &FRAGMENT_KEYS)),
        },
    }))
}

/// Adds the ready-made templates named (none named: all of them) that are not there yet, emails inside the general
/// fragment, which is created when it is missing. What exists is never touched.
pub async fn install(
    records: &Records,
    org: &str,
    names: &[String],
    actor: &Actor,
) -> ApiResult<Value> {
    if let Some(unknown) = names
        .iter()
        .find(|n| !STARTERS.iter().any(|s| s.name == **n))
    {
        return Err(ApiError::bad_request(format!(
            "There is no ready-made template called {unknown}."
        )));
    }
    let mine = every(records, org, "templates").await?;
    let wanted: Vec<&Starter> = STARTERS
        .iter()
        .filter(|s| names.is_empty() || names.iter().any(|n| n == s.name))
        .filter(|s| made_from(&mine, s).is_none())
        .collect();
    let mut wrap = general(records, org).await?.map(|f| f.id);
    if wrap.is_none() && wanted.iter().any(|s| s.channel == "email") {
        let mut values = fragment_values();
        values.insert("active".into(), json!(true));
        values.insert(
            "description".into(),
            json!("The header and footer of every email."),
        );
        let made = records
            .create(org, "fragments", &values, None, actor)
            .await?;
        wrap = Some(made.id);
    }
    let mut added = Vec::new();
    for s in wanted {
        let mut values = starter_values(s);
        values.insert("active".into(), json!(true));
        // A WhatsApp template still has to be approved by the provider.
        let status = if s.channel == "whatsapp" {
            "draft"
        } else {
            "approved"
        };
        values.insert("status".into(), json!(status));
        if s.channel == "email" {
            values.insert("fragment".into(), json!(wrap));
        }
        records
            .create(org, "templates", &values, None, actor)
            .await?;
        added.push(s.name);
    }
    Ok(json!({ "added": added }))
}

async fn put_back(
    records: &Records,
    org: &str,
    module: &str,
    now: RecordView,
    original: &Map<String, Value>,
    keys: &[&str],
    actor: &Actor,
) -> ApiResult<RecordView> {
    if !differs(&now.values, original, keys) {
        return Ok(now);
    }
    let mut values = now.values.clone();
    for k in keys {
        values.insert(
            (*k).to_owned(),
            original.get(*k).cloned().unwrap_or(Value::Null),
        );
    }
    match records
        .update(org, module, &now.id, &values, now.version, actor)
        .await?
    {
        Outcome::Done(r) => Ok(r),
        Outcome::Conflict(r) => Err(ApiError::conflict(r.json())),
        Outcome::NotFound => Err(ApiError::not_found("This no longer exists.")),
    }
}

/// Puts the texts of a ready-made template back; its fragment, switch and status stay.
pub async fn reset_template(
    records: &Records,
    org: &str,
    id: &str,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let t = template(records, org, id).await?;
    let Some(s) = starter_of(&t.values) else {
        return Err(refuse(
            "This template is your own, so there is no original to go back to.",
        ));
    };
    let original = starter_values(s);
    versions::keep(records, org, &t, &actor.email).await?;
    put_back(
        records,
        org,
        "templates",
        t,
        &original,
        &TEMPLATE_KEYS,
        actor,
    )
    .await
}

async fn fragment(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, "fragments", id)
        .await?
        .filter(|f| f.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("This fragment no longer exists."))
}

pub async fn reset_fragment(
    records: &Records,
    org: &str,
    id: &str,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let f = fragment(records, org, id).await?;
    if rules::text(&f.values, "key") != GENERAL {
        return Err(refuse(
            "This fragment is your own, so there is no original to go back to.",
        ));
    }
    let original = fragment_values();
    put_back(
        records,
        org,
        "fragments",
        f,
        &original,
        &FRAGMENT_KEYS,
        actor,
    )
    .await
}

/// The fragments an email can be wrapped in, by name.
pub async fn active_fragments(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    Ok(every(records, org, "fragments")
        .await?
        .iter()
        .filter(|f| f.values.get("active").and_then(Value::as_bool) != Some(false))
        .map(|f| {
            let general = rules::text(&f.values, "key") == GENERAL;
            json!({ "id": f.id, "name": rules::text(&f.values, "name"), "general": general })
        })
        .collect())
}

/// How many templates use a fragment.
pub async fn users_of(records: &Records, org: &str, id: &str) -> ApiResult<usize> {
    let matching = object(json!({ "fragment": id }));
    Ok(records.all(org, "templates", &matching).await?.len())
}

/// Which email templates one fragment wraps from now on.
#[derive(Debug, Default, Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct ConnectInput {
    /// Exactly these email templates use it (their ids); the ones left out stop using it.
    pub templates: Vec<String>,
    /// Instead of naming them: also every email template that has no fragment yet.
    pub all_without: bool,
    /// Only say what would change.
    pub dry_run: bool,
}

/// Connects many templates to a fragment at once.
pub async fn connect(
    records: &Records,
    org: &str,
    id: &str,
    b: &ConnectInput,
    actor: &Actor,
) -> ApiResult<Value> {
    fragment(records, org, id).await?;
    let emails = records
        .all(org, "templates", &object(json!({ "channel": "email" })))
        .await?;
    if let Some(unknown) = b
        .templates
        .iter()
        .find(|t| !emails.iter().any(|e| e.id == **t))
    {
        return Err(ApiError::bad_request(format!(
            "{unknown} is not an email template of this organization."
        )));
    }
    let (mut added, mut removed, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for t in &emails {
        let now = rules::text(&t.values, "fragment");
        let wants = if b.all_without {
            now.is_empty() || now == id
        } else {
            b.templates.contains(&t.id)
        };
        if wants == (now == id) {
            continue;
        }
        let name = rules::text(&t.values, "name");
        if !b.dry_run {
            let mut values = t.values.clone();
            let to = if wants { json!(id) } else { Value::Null };
            values.insert("fragment".into(), to);
            let saved = records
                .update(org, "templates", &t.id, &values, t.version, actor)
                .await?;
            if !matches!(saved, Outcome::Done(_)) {
                failed.push(name);
                continue;
            }
        }
        if wants { &mut added } else { &mut removed }.push(name);
    }
    Ok(json!({ "added": added, "removed": removed, "failed": failed, "dryRun": b.dry_run }))
}

// ---- A test message on WhatsApp or SMS ----

/// Sends a WhatsApp or SMS template to one number with the values typed (or the samples). Each line of the body is
/// one parameter of the template, in order.
pub async fn test_message(
    records: &Records,
    org: &str,
    id: &str,
    to: &str,
    vars: &HashMap<String, String>,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let t = template(records, org, id).await?;
    let text = |k: &str| rules::text(&t.values, k);
    if text("channel") == "email" {
        return Err(refuse("Email templates have their own test."));
    }
    let mut errors = FieldErrors::new();
    if !(8..=15).contains(&rules::phone_digits(to).len()) {
        errors.insert(
            "to".into(),
            "Enter one number with its country code, for example +91 98765 43210".into(),
        );
    }
    let samples: HashMap<String, String> = rules::template_variables(&text("variables"))
        .into_iter()
        .map(|v| (v.key, v.sample))
        .collect();
    let mut keys = rules::detect_variables(&text("body"));
    keys.sort_by_key(|k| k.parse::<u32>().unwrap_or(u32::MAX));
    let mut values = BTreeMap::new();
    let mut lines = Vec::new();
    for k in &keys {
        let v = vars.get(k).or_else(|| samples.get(k));
        // A parameter is one line.
        let v = v
            .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        if v.is_empty() {
            errors.insert("vars".into(), format!("Fill in the value of {k}"));
        }
        lines.push(v.clone());
        values.insert(k, v);
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let message = object(json!({
        "recipient": to.trim(), "channel": text("channel"), "category": rules::message_category(&text("category")),
        "template": text("name"), "body": lines.join("\n"), "variables": json!(values).to_string(),
        "status": "queued", "origin": "test",
    }));
    outbox::create(records, org, message, actor).await
}

// ---- The AI writer ----

pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::system(
            SYSTEM_PROMPT,
            "Email template writer",
            "You write emails for a business. Answer with a subject and an HTML body.\nRules: plain, friendly, short sentences. Inline styles only, no scripts, no external style sheets, no images unless asked. Do not write html, head or body tags: a header and footer are added around your text. Put every value that changes per person in double braces with a lower_case name, and list each one with a sample value. Never invent facts, prices or links: use a placeholder instead. A marketing email ends with a link to the placeholder unsubscribe_url in double braces.",
        )
        .describe("How the AI writes and reworks email templates."),
        PromptDef::user(
            USER_PROMPT,
            "Email template writer: request",
            "What is wanted: {{instruction}}\nKind of email: {{category}}\nSubject now: {{subject}}\nBody now (empty for a new email):\n{{body}}",
        )
        .describe("Carries the request and the template being edited.")
        .require(&["instruction"]),
    ]
}

/// What the AI writer is asked.
#[derive(Debug, Default, Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct DraftInput {
    /// What the email should say, or what to change in it.
    pub instruction: String,
    pub category: String,
    /// The subject to rework.
    pub subject: String,
    /// The HTML to rework.
    pub body: String,
}

#[derive(Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct DraftVariable {
    key: String,
    sample: String,
}

#[derive(Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct DraftAnswer {
    subject: String,
    html: String,
    variables: Vec<DraftVariable>,
}

/// Writes or reworks an email. Nothing is saved: the person reads it first.
pub async fn draft(records: &Records, org: &str, b: &DraftInput, by: &str) -> ApiResult<Value> {
    let instruction = b.instruction.trim();
    let n = instruction.chars().count();
    if n == 0 || n > ASK_MAX {
        return Err(ApiError::invalid(FieldErrors::from([(
            "instruction".to_owned(),
            format!("Say what the email is for, in at most {ASK_MAX} characters"),
        )])));
    }
    let ask = AiAsk::new(USER_PROMPT)
        .system(SYSTEM_PROMPT)
        .var("instruction", instruction)
        .var("category", b.category.as_str())
        .var("subject", b.subject.as_str())
        .var("body", b.body.as_str())
        .by(by);
    let a: DraftAnswer = records.ai().ask_json(org, ask).await?;
    let html = a.html.trim();
    if html.is_empty() || html.chars().count() > BODY_MAX {
        return Err(ApiError::new(
            axum::http::StatusCode::BAD_GATEWAY,
            "The AI did not answer with a usable email. Try again, or say it differently.",
        ));
    }
    let variables: Vec<Value> = rules::detect_variables(&format!("{} {html}", a.subject))
        .iter()
        .filter(|k| *k != "unsubscribe_url")
        .map(|k| {
            let sample = a.variables.iter().find(|v| v.key == *k);
            json!({ "key": k, "sample": sample.map_or("", |v| v.sample.trim()) })
        })
        .collect();
    let subject: String = a.subject.trim().chars().take(200).collect();
    Ok(json!({ "subject": subject, "body": html, "variables": variables }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_starter_names_its_variables() {
        for s in &STARTERS {
            let used = rules::detect_variables(&format!("{} {}", s.subject, s.body));
            for k in used.iter().filter(|k| *k != "unsubscribe_url") {
                assert!(s.vars.iter().any(|(key, _)| key == k), "{}: {k}", s.name);
            }
            assert_eq!(starter_of(&starter_values(s)).map(|x| x.name), Some(s.name));
        }
        let hindi = object(json!({ "name": "welcome", "channel": "email", "language": "hi" }));
        assert!(starter_of(&hindi).is_none());
    }
}
