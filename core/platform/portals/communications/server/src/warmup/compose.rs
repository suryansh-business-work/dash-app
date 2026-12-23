//! The AI writer of the pool. Every mail and every answer is written fresh, so no two warm-up mails share a body:
//! identical text across many mailboxes is what spam filters learn to catch. The prompts are the organization's to
//! edit in the AI library; they ask for short, plain, personal mail between colleagues, with no links, no pictures and
//! no sales words. The tag the pool finds the mail by is added by the sender, never by the model, so a model that
//! forgets it cannot lose a mail.

use super::provider::Original;
use super::settings::MODULE;
use portal_engine::ai::{AiAsk, PromptDef};
use portal_engine::mcp::schemars;
use portal_engine::records::Records;
use serde::Deserialize;

const MAIL_SYSTEM: &str = "communications.warmup-mail.system";
const MAIL_USER: &str = "communications.warmup-mail.user";
const REPLY_SYSTEM: &str = "communications.warmup-reply.system";
const REPLY_USER: &str = "communications.warmup-reply.user";
const BY: &str = "warmup@communications";
const SUBJECT_MAX: usize = 120;
const BODY_MAX: usize = 1500;

const RULES: &str = "You write short, natural emails between two colleagues at the same company.\nTopics: everyday work, a meeting, a plan for the week, a question about a document, thanks for help, a weekend plan, food, the weather.\nNever include links, email addresses, phone numbers, prices, discounts, offers or words like free, urgent, guarantee, click, buy or winner.\nBody: 2 to 5 short sentences and a one-word sign-off with a first name. Subject: 2 to 7 words, no emoji, no ALL CAPS.\nAnswer with a subject and a body.";

pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::system(MAIL_SYSTEM, "Email warm-up: new mail", RULES)
            .describe("How the warm-up pool writes a new mail from one of its mailboxes to another, different every time."),
        PromptDef::user(
            MAIL_USER,
            "Email warm-up: new mail, who to whom",
            "{{language}} Write a new email from {{from_name}} to {{to_name}}. Pick a topic at random so it does not read like the last one.",
        )
        .describe("The language and the first names of the sender and the receiver.")
        .require(&["language", "from_name", "to_name"]),
        PromptDef::system(REPLY_SYSTEM, "Email warm-up: reply", RULES)
            .describe("How a mailbox of the pool answers a warm-up mail it received."),
        PromptDef::user(
            REPLY_USER,
            "Email warm-up: reply, the mail received",
            "{{language}}\nYou are {{replier_name}}. Reply to this email briefly and warmly; keep the same subject.\nSubject: {{subject}}\nEmail: {{body}}",
        )
        .describe("The language, who answers, and the subject and text of the mail being answered.")
        .require(&["language", "replier_name", "subject", "body"]),
    ]
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Written {
    subject: String,
    body: String,
}

/// A mail the AI wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct Mail {
    pub subject: String,
    pub body: String,
}

/// The first word of an address's name part, capitalised: ravi.k@x.com is Ravi.
pub fn first_name(email: &str) -> String {
    let local = email.split('@').next().unwrap_or_default();
    let word = local.split(['.', '_', '-']).next().unwrap_or_default();
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// What the model wrote, trimmed to a one-line subject and a body of a sensible length; nothing without both.
fn clean(w: Written) -> Result<Mail, String> {
    let subject: String = w
        .subject
        .split(['\r', '\n'])
        .filter(|p| !p.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let (subject, body) = (subject.trim(), w.body.trim());
    if subject.is_empty() || body.is_empty() {
        return Err("The AI answer had no subject or body.".to_owned());
    }
    Ok(Mail {
        subject: subject.chars().take(SUBJECT_MAX).collect(),
        body: body.chars().take(BODY_MAX).collect(),
    })
}

/// The instruction for a language: the three that ship are told in full, one the organization added by its name.
pub fn language_note(records: &Records, org: &str, code: &str) -> String {
    match code {
        "english" => "Write in plain, simple English.".to_owned(),
        "hinglish" => "Write in Hinglish: Hindi in Latin script mixed with English, the way colleagues text each other.".to_owned(),
        "hindi" => "Write in Hindi, in the Devanagari script.".to_owned(),
        other => {
            let name = records
                .choices(org, MODULE, "languages")
                .into_iter()
                .find(|(v, _)| v == other)
                .map_or_else(|| other.to_owned(), |(_, label)| label);
            format!("Write in {name}.")
        }
    }
}

/// A new mail from one pool mailbox to another.
pub async fn new_mail(
    records: &Records,
    org: &str,
    from: &str,
    to: &str,
    language: &str,
) -> Result<Mail, String> {
    let ask = AiAsk::new(MAIL_USER)
        .system(MAIL_SYSTEM)
        .var("language", language)
        .var("from_name", name_or_colleague(from))
        .var("to_name", name_or_colleague(to))
        .by(BY);
    let written: Written = records
        .ai()
        .ask_json(org, ask)
        .await
        .map_err(|e| e.message)?;
    clean(written)
}

/// An answer in the same thread to a mail the mailbox received.
pub async fn reply(
    records: &Records,
    org: &str,
    replier: &str,
    original: &Original,
    language: &str,
) -> Result<Mail, String> {
    let ask = AiAsk::new(REPLY_USER)
        .system(REPLY_SYSTEM)
        .var("language", language)
        .var("replier_name", name_or_colleague(replier))
        .var(
            "subject",
            original
                .subject
                .chars()
                .take(SUBJECT_MAX)
                .collect::<String>(),
        )
        .var(
            "body",
            original.text.chars().take(BODY_MAX).collect::<String>(),
        )
        .by(BY);
    let written: Written = records
        .ai()
        .ask_json(org, ask)
        .await
        .map_err(|e| e.message)?;
    clean(written)
}

fn name_or_colleague(email: &str) -> String {
    Some(first_name(email))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "a colleague".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_comes_from_the_start_of_the_address() {
        assert_eq!(first_name("ravi.k@x.com"), "Ravi");
        assert_eq!(first_name("asha_rao@x.com"), "Asha");
        assert_eq!(first_name("meera@x.com"), "Meera");
        assert_eq!(first_name("@x.com"), "");
        assert_eq!(name_or_colleague("@x.com"), "a colleague");
        assert_eq!(name_or_colleague("asha@x.com"), "Asha");
    }

    #[test]
    fn what_the_model_wrote_is_cut_to_size_and_never_empty() {
        let got = clean(Written {
            subject: " Lunch\r\non Friday ".into(),
            body: " Hi Ravi. ".into(),
        })
        .unwrap();
        assert_eq!(
            got,
            Mail {
                subject: "Lunch on Friday".into(),
                body: "Hi Ravi.".into()
            }
        );
        let long = clean(Written {
            subject: "s".repeat(500),
            body: "b".repeat(5000),
        })
        .unwrap();
        assert_eq!(
            (long.subject.len(), long.body.len()),
            (SUBJECT_MAX, BODY_MAX)
        );
        for (s, b) in [("", "x"), ("x", "  "), ("\n", "x")] {
            let w = Written {
                subject: s.into(),
                body: b.into(),
            };
            assert_eq!(
                clean(w).unwrap_err(),
                "The AI answer had no subject or body."
            );
        }
    }

    #[test]
    fn four_prompts_are_declared_for_the_ai_library() {
        assert_eq!(prompts().len(), 4);
    }
}
