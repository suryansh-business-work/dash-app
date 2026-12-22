//! Which configuration keys belong in the list of environment keys. Only what a platform needs to run counts: the
//! database, cache and queue addresses, the secrets file, the public address, session and signing secrets, ports. The
//! keys of outside services (Slack, mail, payments, AI, storage, calling, social networks, DNS, GitHub ...) are kept
//! in the Integrations portal now, so they are never added from a file or from the server's keys file and never
//! count as missing. An organization may still write such a name down by hand; it is then kept as "not required".

use portal_engine::error::ApiResult;
use portal_engine::extension::Draft;
use serde_json::json;

pub const MODULE: &str = "env-keys";

/// Words that name an outside service. A key is one of theirs when any word of its name (`SLACK_BOT_TOKEN`: SLACK,
/// BOT, TOKEN) is in this list.
const SERVICES: &[&str] = &[
    "SLACK",
    "DISCORD",
    "TELEGRAM",
    "TWILIO",
    "PLIVO",
    "EXOTEL",
    "VOBIZ",
    "AISENSY",
    "WHATSAPP",
    "GUPSHUP",
    "WATI",
    "INTERAKT",
    "SMTP",
    "IMAP",
    "MAIL",
    "EMAIL",
    "RESEND",
    "SENDGRID",
    "MAILGUN",
    "POSTMARK",
    "SES",
    "STRIPE",
    "RAZORPAY",
    "PAYPAL",
    "PAYONEER",
    "OPENAI",
    "ANTHROPIC",
    "GEMINI",
    "CLAUDE",
    "MISTRAL",
    "GROQ",
    "S3",
    "R2",
    "GCS",
    "AWS",
    "AZURE",
    "CLOUDFLARE",
    "GODADDY",
    "DIGITALOCEAN",
    "GITHUB",
    "GITLAB",
    "GOOGLE",
    "FACEBOOK",
    "INSTAGRAM",
    "LINKEDIN",
    "TWITTER",
    "YOUTUBE",
    "TIKTOK",
    "THREADS",
    "SERPER",
    "SERPAPI",
    "REACHER",
    "ZEROBOUNCE",
    "PEXELS",
    "SHIPROCKET",
    "FIREBASE",
    "FCM",
    "APNS",
    "SENTRY",
    "MIXPANEL",
    "POSTHOG",
    "AMPLITUDE",
    "OAUTH",
    "CLOUDINARY",
    "SUPABASE",
    "ALGOLIA",
    "TWITCH",
    "VERCEL",
    "NETLIFY",
];

/// Whether `name` is a key of an outside service, managed in Integrations.
pub fn managed(name: &str) -> bool {
    name.split('_').any(|word| SERVICES.contains(&word))
}

/// A key of an outside service written by hand is kept, but it is never required, so it is never missing.
pub fn before_write(draft: &mut Draft) -> ApiResult<()> {
    if managed(draft.text("name")) {
        draft.values.insert("required".into(), json!(false));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::managed;

    #[test]
    fn outside_services_are_told_from_what_a_platform_needs() {
        for name in [
            "SLACK_BOT_TOKEN",
            "SMTP_HOST",
            "RESEND_API_KEY",
            "OPENAI_API_KEY",
            "S3_BUCKET",
            "GITHUB_TOKEN",
            "CLOUDFLARE_API_TOKEN",
            "GOOGLE_CLIENT_ID",
            "RAZORPAY_KEY_SECRET",
            "MAIL_FROM",
        ] {
            assert!(managed(name), "{name}");
        }
        for name in [
            "DATABASE_URL",
            "MONGODB_URI",
            "REDIS_URL",
            "AMQP_URL",
            "TECH_SECRETS_FILE",
            "PUBLIC_URL",
            "SESSION_SECRET",
            "SSO_PRIVATE_KEY",
            "INTEGRATIONS_KEY",
            "PORT",
            "HR_SEAL_KEY",
            "EMAILS",
            "POSTGRES_PASSWORD",
        ] {
            assert!(!managed(name), "{name}");
        }
    }
}
