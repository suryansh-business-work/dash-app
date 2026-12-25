//! The provider registry, `../providers.json`: the same file drives the web app's connect forms.

use serde::{Deserialize, Serialize};

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// What a provider does, which decides the adapter code that runs. Where it is used is its slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Whatsapp,
    Sms,
    Voice,
    Email,
    Social,
    Maps,
    /// Team chat: posting to Slack, Discord or Telegram channels.
    Chat,
    /// File storage: uploads.
    Storage,
    /// App stores and app builds.
    Store,
    /// Code hosting.
    Code,
    /// DNS control.
    Domains,
    Analytics,
    /// Language models.
    Ai,
    /// Web and places search: portals look up facts about a business.
    Search,
    /// Email address checks.
    Verify,
    /// Notifications to phones and browsers.
    Push,
    /// Couriers: rates, bookings, labels and where a parcel is.
    Shipping,
    /// Visitors signing in with an account they have.
    Login,
    /// Recordings to text.
    Speech,
    /// Photos, videos and music free to use.
    Stock,
    /// Checks of tax numbers and who they belong to.
    Kyc,
    /// Calendars that are read.
    Calendar,
    /// Payment gateways and bank payouts: payments, refunds, payouts and settlements.
    Payments,
    /// Databases and MCP servers that are read from.
    Data,
}

impl Category {
    /// The id in providers.json, and the slot of a provider that names none.
    pub fn id(self) -> &'static str {
        match self {
            Self::Whatsapp => "whatsapp",
            Self::Sms => "sms",
            Self::Voice => "voice",
            Self::Email => "email",
            Self::Social => "social",
            Self::Maps => "maps",
            Self::Chat => "chat",
            Self::Storage => "storage",
            Self::Store => "store",
            Self::Code => "code",
            Self::Domains => "domains",
            Self::Analytics => "analytics",
            Self::Ai => "ai",
            Self::Search => "search",
            Self::Verify => "verify",
            Self::Push => "push",
            Self::Shipping => "shipping",
            Self::Login => "login",
            Self::Speech => "speech",
            Self::Stock => "stock",
            Self::Kyc => "kyc",
            Self::Calendar => "calendar",
            Self::Payments => "payments",
            Self::Data => "data",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthKind {
    Key,
    Oauth,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TokenAuth {
    /// client_id and client_secret in the form body.
    Post,
    /// HTTP Basic client_id:client_secret.
    Basic,
    /// Facebook: a GET with the parameters in the query.
    Get,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OAuth {
    pub authorize: String,
    pub token: String,
    pub scopes: Vec<String>,
    pub params: BTreeMap<String, String>,
    pub pkce: bool,
    pub token_auth: TokenAuth,
    pub scope_separator: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
// Every field is parsed so a typo in providers.json fails the tests; the web app is what reads the display ones.
#[allow(dead_code)]
pub struct Field {
    pub key: String,
    pub label: String,
    pub secret: bool,
    pub required: bool,
    #[serde(default)]
    pub help: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub default: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub pattern: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub category: Category,
    pub color: String,
    pub icon: Option<String>,
    #[serde(default)]
    pub monogram: Option<String>,
    /// Where the provider is used; of an organization's connections in one slot only the default, when active, is
    /// used. Defaults to the category id.
    #[serde(default)]
    slot: Option<String>,
    pub auth: AuthKind,
    pub summary: String,
    pub docs: String,
    #[serde(default)]
    pub oauth: Option<OAuth>,
    pub fields: Vec<Field>,
    pub setup: Vec<String>,
}

impl Provider {
    pub fn field(&self, key: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.key == key)
    }

    pub fn slot(&self) -> &str {
        self.slot.as_deref().unwrap_or(self.category.id())
    }
}

/// A vertical tab of the Connections page.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub slots: Vec<String>,
}

/// One job connections do for the organization ("WhatsApp", "File storage"). Of its connections only the one that
/// is both default and active is used, so two providers of the same service are never both in use.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub struct Slot {
    pub id: String,
    pub name: String,
    pub summary: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[allow(dead_code)]
pub struct Registry {
    pub redirect_path: String,
    pub groups: Vec<Group>,
    pub slots: Vec<Slot>,
    pub providers: Vec<Provider>,
}

pub const SOURCE: &str = include_str!("../../providers.json");

pub fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(|| {
        serde_json::from_str(SOURCE).expect("providers.json is valid (checked by tests)")
    })
}

pub fn provider(id: &str) -> Option<&'static Provider> {
    registry().providers.iter().find(|p| p.id == id)
}

/// The slot's display name ("WhatsApp"), or its id.
pub fn slot_name(id: &str) -> String {
    registry()
        .slots
        .iter()
        .find(|s| s.id == id)
        .map_or_else(|| id.to_owned(), |s| s.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn groups_cover_every_slot_once() {
        let r: Registry = serde_json::from_str(SOURCE).unwrap();
        let slots: Vec<&str> = r.slots.iter().map(|s| s.id.as_str()).collect();
        let mut seen = HashSet::new();
        for g in &r.groups {
            assert!(!g.slots.is_empty(), "group {} has no slot", g.id);
            for s in &g.slots {
                assert!(
                    slots.contains(&s.as_str()),
                    "group {} names unknown slot {s}",
                    g.id
                );
                assert!(seen.insert(s.clone()), "slot {s} is in two groups");
            }
        }
        assert_eq!(seen.len(), slots.len(), "every slot is in a group");
        for s in &r.slots {
            assert!(
                r.providers.iter().any(|p| p.slot() == s.id),
                "slot {} has no provider",
                s.id
            );
        }
        assert_eq!(slot_name("whatsapp"), "WhatsApp");
        assert_eq!(slot_name("nope"), "nope");
        assert_eq!(provider("facebook").unwrap().slot(), "facebook");
        assert_eq!(provider("msg91-otp").unwrap().slot(), "otp");
        assert_eq!(provider("smtp").unwrap().slot(), "email");
    }

    #[test]
    fn registry_is_consistent() {
        let r: Registry = serde_json::from_str(SOURCE).unwrap();
        let mut ids = HashSet::new();
        for p in &r.providers {
            assert!(
                r.slots.iter().any(|s| s.id == p.slot()),
                "{} has unknown slot {}",
                p.id,
                p.slot()
            );
            assert!(ids.insert(p.id.as_str()), "duplicate provider {}", p.id);
            assert!(p.docs.starts_with("https://"), "{} docs", p.id);
            assert_eq!(
                p.oauth.is_some(),
                p.auth == AuthKind::Oauth,
                "{} oauth block",
                p.id
            );
            if p.auth == AuthKind::Oauth {
                assert!(
                    p.field("client_id").is_some_and(|f| !f.secret),
                    "{} client_id",
                    p.id
                );
                assert!(
                    p.field("client_secret").is_some_and(|f| f.secret),
                    "{} client_secret",
                    p.id
                );
            }
            if p.auth == AuthKind::None {
                assert!(
                    p.fields.iter().all(|f| !f.required),
                    "{} needs nothing",
                    p.id
                );
            }
            let mut keys = HashSet::new();
            for f in &p.fields {
                assert!(
                    keys.insert(f.key.as_str()),
                    "{} duplicate field {}",
                    p.id,
                    f.key
                );
                assert_eq!(
                    f.kind.as_deref() == Some("select"),
                    !f.options.is_empty(),
                    "{}.{}",
                    p.id,
                    f.key
                );
            }
            assert!(crate::adapters::supported(p), "{} has no adapter", p.id);
        }
    }
}
