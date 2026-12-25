//! Writing a message by hand: an email, an SMS or a WhatsApp message to up to 200 people, from a template or typed,
//! now or at a set time. `check` says who would get it, what is wrong and what it looks like; `send` writes one
//! message per person, so nobody sees who else got it and every opt-out, pause and limit holds for each alone.

use crate::catalogue::{self, Button};
use crate::rules::{self, text};
use crate::{envelope, library, outbox, own_mailboxes, routes, secrets};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mail::escape;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::FieldErrors;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

/// Most people one message goes to at once.
pub const PEOPLE_MAX: usize = 200;
const SCHEDULE_DAYS: i64 = 365;

#[derive(
    Debug, Default, Clone, Serialize, Deserialize, portal_engine::mcp::schemars::JsonSchema,
)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct Compose {
    /// email, sms or whatsapp.
    pub channel: String,
    /// Addresses or numbers with their country code, separated by commas or lines; each gets a message of its own.
    pub to: String,
    /// The id of one of the organization's templates of this channel; empty for a text typed here.
    pub template: String,
    /// WhatsApp: the id of a template of the provider (list_provider_templates); it must be approved.
    pub approved: String,
    /// What fills the template's variables, by name.
    pub vars: BTreeMap<String, String>,
    /// transactional (default), marketing, service, notification, support, billing, legal or internal. A template's
    /// own category wins.
    pub category: String,
    /// Email without a template: the subject.
    pub subject: String,
    /// Without a template: the text. An email may hold HTML; plain lines become paragraphs.
    pub body: String,
    /// Email without a template: the id of the fragment that adds a header and footer.
    pub fragment: String,
    /// Email to one person: who else gets a copy.
    pub cc: String,
    /// Email to one person: who gets a copy nobody sees.
    pub bcc: String,
    /// Email: the address answers go to.
    pub reply_to: String,
    /// Email: uploaded files, as the files API answers them ({id, name, mime, size}).
    pub files: Vec<FileRef>,
    /// Email: public file addresses of this platform, one per line.
    pub attachments: String,
    /// WhatsApp: the https address of the picture, video or document of the template's header.
    pub media_url: String,
    /// The id of the connection it goes out through (list_channel_connections); empty for the default one, `mine` for
    /// an email from the sender's own mailbox (list_my_mailboxes). A template of the provider goes out through the
    /// connection it belongs to.
    pub connection: String,
    /// When to send it (RFC 3339); empty for now.
    pub send_at: String,
}

#[derive(
    Debug, Default, Clone, Serialize, Deserialize, portal_engine::mcp::schemars::JsonSchema,
)]
#[serde(default)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct FileRef {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

impl FileRef {
    fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "mime": self.mime, "size": self.size })
    }
}

/// Who the message goes to, as typed.
#[derive(Debug, Default, PartialEq)]
struct People {
    good: Vec<String>,
    wrong: Vec<String>,
    /// Written more than once; they still get it once.
    twice: usize,
}

/// What tells one person of a channel from another: the bare address or the digits of the number. None when nothing
/// can be sent there.
pub fn person_key(channel: &str, one: &str) -> Option<String> {
    if channel == "email" {
        return rules::single_email(&rules::bare_address(one));
    }
    if one.chars().any(char::is_alphabetic) {
        return None;
    }
    Some(rules::phone_digits(one)).filter(|digits| digits.len() >= 8)
}

fn people(channel: &str, raw: &str) -> People {
    let mut out = People::default();
    let mut seen = HashSet::new();
    for one in outbox::people(raw) {
        match person_key(channel, &one) {
            None => out.wrong.push(one),
            Some(key) if seen.insert(key.clone()) => out.good.push(one),
            Some(_) => out.twice += 1,
        }
    }
    out
}

/// A typed email as HTML: HTML stays as it is, plain lines become paragraphs.
fn as_html(typed: &str) -> String {
    static TAG: OnceLock<Regex> = OnceLock::new();
    let tag = TAG.get_or_init(|| {
        Regex::new(r"(?i)</?(p|br|a|b|i|u|em|strong|span|div|h[1-6]|ul|ol|li|table|tr|t[dh]|hr|img|small|center|html|body|blockquote)(\s[^<>]*)?/?>")
            .expect("valid pattern")
    });
    let typed = typed.replace("\r\n", "\n");
    if tag.is_match(&typed) {
        return typed;
    }
    typed
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| format!("<p>{}</p>", escape(p).replace('\n', "<br>")))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What a list says about one person, by the name of its column.
pub type Columns = BTreeMap<String, String>;

/// The message without its recipient, and what a person sees of it.
#[derive(Debug, Default)]
pub struct Written {
    pub values: Map<String, Value>,
    pub preview: Value,
    pub errors: FieldErrors,
    pub warnings: Vec<String>,
    /// Written for one person of a list: the variables nobody gave a value.
    pub open: Vec<String>,
}

impl Written {
    /// Keeps the variables that are still written in a text for one person.
    fn leftover(&mut self, text: &str) {
        for name in rules::detect_variables(text) {
            if name != "unsubscribe_url" && !self.open.contains(&name) {
                self.open.push(name);
            }
        }
    }

    fn wrong(&mut self, field: &str, why: impl Into<String>) {
        self.errors
            .entry(field.to_owned())
            .or_insert_with(|| why.into());
    }

    fn set(&mut self, key: &str, v: impl Into<Value>) {
        self.values.insert(key.to_owned(), v.into());
    }
}

/// The values of the message's variables. For one person of a list, a value may name a column (`{{city}}`), and a
/// variable without a value takes the column of the same name.
fn filled(
    given: &BTreeMap<String, String>,
    columns: Option<&Columns>,
    as_text: fn(&str) -> String,
) -> HashMap<String, String> {
    let Some(columns) = columns else {
        return given.clone().into_iter().collect();
    };
    let mut out: HashMap<String, String> = columns
        .iter()
        .map(|(k, v)| (k.clone(), as_text(v)))
        .collect();
    let own = out.clone();
    for (k, v) in given.iter().filter(|(_, v)| !v.trim().is_empty()) {
        out.insert(k.clone(), rules::apply_vars(v, &own));
    }
    out
}

/// Every variable with its value on one line, the way the providers want parameters; a missing one is an error.
fn parameters(
    w: &mut Written,
    keys: &[String],
    given: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut missing = Vec::new();
    for k in keys {
        let v = given
            .get(k)
            .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        if v.is_empty() {
            missing.push(k.as_str());
        }
        out.insert(k.clone(), v);
    }
    if !missing.is_empty() {
        w.wrong(
            "vars",
            format!("Fill in the value of {}", missing.join(", ")),
        );
    }
    let sorted: BTreeMap<_, _> = out.iter().collect();
    if !sorted.is_empty() {
        let text = json!(sorted).to_string();
        w.set("variables", text);
    }
    out
}

async fn own_template(records: &Records, org: &str, b: &Compose) -> ApiResult<Option<RecordView>> {
    if b.template.trim().is_empty() {
        return Ok(None);
    }
    let t = routes::template(records, org, b.template.trim()).await?;
    if text(&t.values, "channel") != b.channel {
        return Err(routes::invalid(&[(
            "template",
            "This template is for another channel".to_owned(),
        )]));
    }
    Ok(Some(t))
}

fn off(values: &Map<String, Value>) -> bool {
    values.get("active").and_then(Value::as_bool) == Some(false)
}

async fn email(
    records: &Records,
    org: &str,
    b: &Compose,
    columns: Option<&Columns>,
    w: &mut Written,
) -> ApiResult<()> {
    // What a list says is text: inside the HTML it cannot become markup, in the subject it stays as it is.
    let vars = filled(&b.vars, columns, escape);
    let plain = filled(&b.vars, columns, str::to_owned);
    let (template, wrap) = if let Some(t) = own_template(records, org, b).await? {
        if off(&t.values) {
            w.wrong("template", "This template is switched off");
        }
        let wrap = text(&t.values, "fragment");
        w.set("template", text(&t.values, "name"));
        let category = text(&t.values, "category");
        w.set("category", rules::message_category(&category));
        (t.values, wrap)
    } else {
        let mut typed = Map::new();
        typed.insert("subject".into(), json!(b.subject.trim()));
        typed.insert("body".into(), json!(as_html(&b.body)));
        if b.subject.trim().is_empty() {
            w.wrong("subject", "Write a subject");
        }
        if b.body.trim().is_empty() {
            w.wrong("body", "Write a message");
        }
        (typed, b.fragment.trim().to_owned())
    };
    let fragment = routes::fragment(records, org, Some(&wrap)).await?;
    let mut r = routes::rendered(&template, fragment, &vars);
    if columns.is_some() {
        r.subject = rules::apply_vars(&text(&template, "subject"), &plain);
        w.leftover(&r.subject);
        w.leftover(&r.html);
    }
    if let Some(why) = r.errors.first().cloned().or_else(|| routes::too_long(&r)) {
        w.wrong("body", why);
    }
    w.warnings.extend(r.warnings.iter().cloned());
    w.set("subject", r.subject.clone());
    w.set("body", r.html.clone());
    if !plain.is_empty() {
        let sorted: BTreeMap<_, _> = plain.iter().collect();
        w.set("variables", json!(sorted).to_string());
    }
    w.preview = json!({ "subject": r.subject, "html": r.html });
    for (key, v) in [
        ("cc", &b.cc),
        ("bcc", &b.bcc),
        ("replyTo", &b.reply_to),
        ("attachments", &b.attachments),
    ] {
        w.set(key, v.trim());
    }
    let files: Vec<Value> = b.files.iter().map(FileRef::json).collect();
    w.set("files", files);
    Ok(())
}

/// What a chat message looks like: its header, text, footer and buttons.
fn bubble(
    values: &Map<String, Value>,
    body: &str,
    footer: &str,
    buttons: &[Button],
    media: &str,
) -> Value {
    json!({
        "text": body, "header": text(values, "header"), "headerText": text(values, "headerText"),
        "footer": footer, "buttons": buttons, "mediaUrl": media,
    })
}

fn typed_text(b: &Compose, columns: Option<&Columns>, w: &mut Written) {
    let mut body = b.body.trim().to_owned();
    if columns.is_some() {
        body = rules::apply_vars(&body, &filled(&b.vars, columns, str::to_owned));
        w.leftover(&body);
    }
    let media = b.media_url.trim();
    if body.is_empty() {
        w.wrong("body", "Write a message");
    }
    if b.channel == "whatsapp" {
        w.warnings.push(
            "WhatsApp delivers a typed text only to people who wrote to you in the last 24 hours. Use an approved template for everyone else."
                .to_owned(),
        );
    }
    w.set("body", body.as_str());
    w.set("mediaUrl", media);
    w.preview = bubble(&Map::new(), &body, "", &[], media);
}

/// An SMS or WhatsApp message.
async fn short(
    records: &Records,
    org: &str,
    b: &Compose,
    columns: Option<&Columns>,
    w: &mut Written,
) -> ApiResult<()> {
    let whatsapp = b.channel == "whatsapp";
    let listed = whatsapp && !b.approved.trim().is_empty();
    let t = if listed {
        catalogue::get(records, org, b.approved.trim())
            .await?
            .values
    } else if let Some(t) = own_template(records, org, b).await? {
        t.values
    } else {
        typed_text(b, columns, w);
        return Ok(());
    };
    let approved = text(&t, "status") == "approved";
    if listed && !approved {
        w.wrong("approved", "The provider has not approved this template");
    }
    if off(&t) {
        w.wrong("template", "This template is switched off");
    }
    let category = text(&t, "category");
    let category = match rules::message_category(&category) {
        "other" => "transactional",
        known => known,
    };
    w.set("category", category);
    w.set("template", text(&t, "name"));
    if whatsapp {
        if listed {
            // Another number does not have this template.
            w.set("connection", text(&t, "connection"));
        }
        let language = text(&t, "language");
        if !matches!(language.as_str(), "" | "other") {
            w.set("templateLanguage", language);
        }
        if !listed && !approved {
            w.warnings.push(
                "This template is not marked as approved, so the provider may refuse it."
                    .to_owned(),
            );
        }
    }
    let keys = catalogue::variables(&t);
    let vars = parameters(w, &keys, &filled(&b.vars, columns, str::to_owned));
    let body = rules::apply_vars(&text(&t, "body"), &vars);
    if columns.is_some() {
        for k in &keys {
            // Without a value the name of the variable is what is missing.
            let v = vars.get(k).filter(|v| !v.is_empty());
            w.leftover(v.map_or(&format!("{{{{{k}}}}}"), |v| v));
        }
    }
    w.set("body", body.clone());
    let header = text(&t, "header");
    let mut media = b.media_url.trim().to_owned();
    if media.is_empty() {
        media = text(&t, "mediaUrl");
    }
    let shows = matches!(header.as_str(), "image" | "video" | "document");
    if whatsapp && shows && media.is_empty() {
        w.wrong(
            "mediaUrl",
            format!("This template shows a {header}: give its address"),
        );
    }
    w.set("mediaUrl", media.as_str());
    let footer = text(&t, if listed { "footer" } else { "footerNote" });
    let buttons = catalogue::buttons(&text(&t, "buttons"));
    w.preview = bubble(&t, &body, &footer, &buttons, &media);
    Ok(())
}

/// Writes the message, for one person of a list when `columns` is given.
pub async fn write(
    records: &Records,
    org: &str,
    b: &Compose,
    columns: Option<&Columns>,
) -> ApiResult<Written> {
    if !outbox::CHANNELS.contains(&b.channel.as_str()) {
        return Err(routes::invalid(&[(
            "channel",
            "Choose email, SMS or WhatsApp".to_owned(),
        )]));
    }
    let mut w = Written::default();
    w.set("channel", b.channel.as_str());
    let asked = b.category.trim();
    let category = if asked.is_empty() {
        "transactional"
    } else {
        asked
    };
    if !rules::EMAIL_CATEGORIES.contains(&category) {
        w.wrong("category", "Choose a category from the list");
    }
    w.set("category", category);
    let through = b.connection.trim();
    if through == own_mailboxes::MINE {
        w.wrong(
            "connection",
            "Only an email written by hand goes from your own mailbox",
        );
    }
    w.set("connection", through);
    if b.channel == "email" {
        email(records, org, b, columns, &mut w).await?;
    } else {
        short(records, org, b, columns, &mut w).await?;
    }
    for (field, why) in envelope::check(&mut w.values) {
        w.wrong(&field, why);
    }
    if let Some(why) = envelope::check_files(records, org, &w.values).await? {
        w.wrong("files", why);
    }
    let origin = if text(&w.values, "template").is_empty() {
        "manual"
    } else {
        "template"
    };
    w.set("origin", origin);
    Ok(w)
}

/// The moment to send at (None for now), or what is wrong with it.
pub fn moment(raw: &str, now: i64) -> Result<Option<String>, String> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let at = rules::millis(raw.trim()).ok_or("Choose a date and time")?;
    if at <= now {
        return Err("Choose a moment in the future".into());
    }
    if at > now + SCHEDULE_DAYS * rules::DAY_MS {
        return Err("Choose a moment in the next year".into());
    }
    Ok(Some(rules::iso(at)))
}

struct Ready {
    /// It goes from the mailbox of the person who writes it.
    own: bool,
    written: Written,
    to: People,
    send_at: Option<String>,
}

async fn ready(records: &Records, org: &str, b: &Compose) -> ApiResult<Ready> {
    let own = b.channel == "email" && b.connection.trim() == own_mailboxes::MINE;
    let mut w = if own {
        let mut b = b.clone();
        b.connection.clear();
        write(records, org, &b, None).await?
    } else {
        write(records, org, b, None).await?
    };
    let to = people(&b.channel, &b.to);
    if !to.wrong.is_empty() {
        let some: Vec<&str> = to.wrong.iter().take(5).map(String::as_str).collect();
        w.wrong("to", format!("Not usable: {}", some.join(", ")));
    } else if to.good.is_empty() {
        w.wrong("to", "Say who gets it");
    } else if to.good.len() > PEOPLE_MAX {
        w.wrong("to", format!("At most {PEOPLE_MAX} people at once"));
    }
    let copied = ["cc", "bcc"]
        .into_iter()
        .find(|k| !text(&w.values, k).is_empty());
    if let Some(key) = copied.filter(|_| to.good.len() > 1) {
        w.wrong(key, "Copies go with an email to one person");
    }
    let send_at = match moment(&b.send_at, routes::now_ms()) {
        Ok(at) => at,
        Err(why) => {
            w.wrong("sendAt", why);
            None
        }
    };
    Ok(Ready {
        own,
        written: w,
        to,
        send_at,
    })
}

/// What the sending rules make of `reach` messages.
pub struct Outlook {
    /// How many fit in the daily limit now (None: no limit).
    pub room: Option<i64>,
    pub cost: Option<f64>,
    /// Over how many days the daily limit spreads them.
    pub days: i64,
}

pub async fn outlook(
    records: &Records,
    org: &str,
    channel: &str,
    category: &str,
    reach: i64,
    warnings: &mut Vec<String>,
) -> ApiResult<Outlook> {
    let set = outbox::rules_of(records, org, channel).await?;
    let name = outbox::channel_name(channel);
    if set.paused {
        warnings.push(format!(
            "{name} sending is paused, so it waits until it is switched on again."
        ));
    }
    let (mut room, mut days) = (None, 1);
    if set.daily_cap > 0 {
        let used = outbox::sent_today(records, org, channel).await?;
        let left = (set.daily_cap - i64::try_from(used).unwrap_or(i64::MAX)).max(0);
        if left < reach {
            warnings.push(format!(
                "Only {left} more {name} messages fit in the daily limit now; the rest waits for room."
            ));
            days += (reach - left + set.daily_cap - 1) / set.daily_cap;
        }
        room = Some(left);
    }
    #[allow(clippy::cast_precision_loss)]
    let cost = set
        .rate(category)
        .map(|rate| (rate * reach as f64 * 100.0).round() / 100.0);
    Ok(Outlook { room, cost, days })
}

/// What would happen: nothing is saved or sent.
pub async fn check(records: &Records, org: &str, b: &Compose) -> ApiResult<Value> {
    let r = ready(records, org, b).await?;
    let mut warnings = r.written.warnings;
    let category = text(&r.written.values, "category");
    let changes = routes::changes(records, org).await?;
    let opted_out: Vec<&String> =
        r.to.good
            .iter()
            .filter(|p| rules::blocked(&changes, &b.channel, p, &category))
            .collect();
    let reach = i64::try_from(r.to.good.len() - opted_out.len()).unwrap_or(i64::MAX);
    let Outlook { room, cost, .. } =
        outlook(records, org, &b.channel, &category, reach, &mut warnings).await?;
    Ok(json!({
        "ready": r.written.errors.is_empty(), "errors": r.written.errors, "warnings": warnings,
        "people": r.to.good.len(), "reach": reach, "duplicates": r.to.twice, "wrong": r.to.wrong,
        "optedOut": opted_out, "category": category, "cost": cost, "room": room, "sendAt": r.send_at,
        "preview": r.written.preview,
    }))
}

/// Writes the messages: one per person, queued now or scheduled. Who opted out is logged as skipped.
pub async fn send(records: &Records, org: &str, b: &Compose, actor: &Actor) -> ApiResult<Value> {
    let r = ready(records, org, b).await?;
    if !r.written.errors.is_empty() {
        return Err(ApiError::invalid(r.written.errors));
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut ids = Vec::new();
    for person in &r.to.good {
        let mut values = r.written.values.clone();
        if r.own {
            values.insert(own_mailboxes::FIELD.into(), json!(actor.email));
        }
        values.insert("recipient".into(), json!(person));
        let status = if r.send_at.is_some() {
            "scheduled"
        } else {
            "queued"
        };
        values.insert("status".into(), json!(status));
        values.insert("sendAt".into(), json!(r.send_at));
        let made = outbox::create(records, org, values, actor).await?;
        let status = secrets::told(&text(&made.values, "status")).to_owned();
        *counts.entry(status).or_default() += 1;
        ids.push(made.id);
    }
    Ok(json!({ "ids": ids, "counts": counts, "sendAt": r.send_at }))
}

/// One template as the composer offers it.
fn offer(t: &RecordView) -> Value {
    let v = |k: &str| text(&t.values, k);
    let known = rules::template_variables(&v("variables"));
    let keys = if v("channel") == "email" {
        rules::detect_variables(&format!("{} {}", v("subject"), v("body")))
    } else {
        catalogue::variables(&t.values)
    };
    let vars: Vec<Value> = keys
        .iter()
        .filter(|k| *k != "unsubscribe_url")
        .map(|k| {
            let about = known.iter().find(|x| x.key == *k);
            json!({
                "key": k, "sample": about.map_or("", |x| x.sample.as_str()),
                "description": about.map_or("", |x| x.description.as_str()),
            })
        })
        .collect();
    json!({
        "id": t.id, "name": v("name"), "channel": v("channel"), "language": v("language"),
        "category": v("category"), "header": v("header"), "variables": vars,
    })
}

/// What the composer starts from: the organization's templates in use and the fragments.
pub async fn options(records: &Records, org: &str) -> ApiResult<Value> {
    let templates: Vec<Value> = records
        .all(org, "templates", &Map::new())
        .await?
        .iter()
        .filter(|t| !off(&t.values))
        .map(offer)
        .collect();
    let fragments = library::active_fragments(records, org).await?;
    Ok(json!({ "templates": templates, "fragments": fragments }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_people_by_whether_they_can_be_reached() {
        let p = people("email", "a@x.com, Asha <A@x.com>; nobody\nb@x.com");
        assert_eq!(p.good, ["a@x.com", "b@x.com"]);
        assert_eq!((p.wrong, p.twice), (vec!["nobody".to_owned()], 1));
        let p = people("sms", "+91 98765 43210, 919876543210, 12345, call me");
        assert_eq!(p.good, ["+91 98765 43210"]);
        assert_eq!((p.wrong.len(), p.twice), (2, 1));
    }

    #[test]
    fn plain_lines_become_paragraphs() {
        assert_eq!(
            as_html("Hi <3\r\nyou\n\n\nBye"),
            "<p>Hi &lt;3<br>you</p>\n<p>Bye</p>"
        );
        assert_eq!(as_html("<b>Hi</b>\n\nyou"), "<b>Hi</b>\n\nyou");
    }

    #[test]
    fn a_moment_is_in_the_next_year() {
        let now = rules::millis("2026-12-19T10:00:00Z").unwrap();
        assert_eq!(moment(" ", now), Ok(None));
        assert_eq!(
            moment("2026-12-19T12:00:00Z", now),
            Ok(Some("2026-12-19T12:00:00Z".to_owned()))
        );
        for bad in ["soon", "2026-12-19T09:00:00Z", "2028-01-01T00:00:00Z"] {
            assert!(moment(bad, now).is_err(), "{bad}");
        }
    }
}
