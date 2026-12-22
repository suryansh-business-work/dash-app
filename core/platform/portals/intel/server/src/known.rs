//! What Intel knows about the other portals: what each of them said it is made of (`Records::definitions`). An event
//! carries every field of a record, private ones too, and does not say whose record it is. So a record enters the
//! index only when its module is known here, only with the fields that are not private, and with its owner. A portal
//! that did not say what it is made of yet, an unknown module or a newer field is left out until it did.

use crate::rules;
use portal_engine::catalog::catalog;
use portal_engine::definitions::{FieldInfo, ModuleInfo, PortalInfo};
use portal_engine::records::Records;
use std::collections::HashMap;
use std::sync::Arc;

/// The portal and module id of the library's notes in the index.
pub const INTEL: &str = "intel";
pub const NOTES: &str = "notes";
/// The policy of a note: it has no definition that could change.
pub const NOTE_POLICY: &str = "notes-1";
/// The files people gave with a question, and their policy.
pub const FILES: &str = "files";
pub const FILE_POLICY: &str = "files-1";
/// What Intel read from outside sources (mail, chat, code, tools), and its policy.
pub const OUTSIDE: &str = "outside";
pub const OUTSIDE_POLICY: &str = "outside-1";
/// Raise it when `rules::scrub` or `rules::sensitive` learns something: the index is then written again.
const RULES: u32 = 1;

/// Portals whose records are the platform's own working, not the business.
const SKIP_PORTALS: &[&str] = &["integrations", "localization", "logs", "mcp", "uploads"];

/// Modules that hold secrets, pay, bank accounts, message traffic or copies of other records.
const SKIP_MODULES: &[&str] = &[
    "admin/app-settings",
    "admin/email-validations",
    "admin/upload-settings",
    "agents/messages",
    "agents/numbers",
    "ai/assistant-handovers",
    "ai/checks",
    "ai/flow-runs",
    "ai/limit-alerts",
    "ai/prompts",
    "ai/usage",
    "analytics/deliveries",
    "analytics/mail-subscribers",
    "analytics/test-runs",
    "communications/call-events",
    "communications/fragments",
    "communications/messages",
    "communications/otp-logs",
    "communications/preference-changes",
    "communications/slack-messages",
    "crm/broadcast-messages",
    "crm/email-assets",
    "crm/email-checks",
    "crm/lead-research",
    "crm/option-list-values",
    "crm/option-lists",
    "developers/api-clients",
    "developers/api-keys",
    "developers/api-requests",
    "developers/integration-logs",
    "developers/webhooks",
    "employee/bank-changes",
    "employee/payslips",
    "finance/alert-messages",
    "finance/payroll",
    "finance/settings",
    "finance/transfers",
    "finance/withdrawals",
    "hr/bank-requests",
    "hr/compensation",
    "hr/employee-history",
    "hr/payroll-lines",
    "hr/payroll-runs",
    "hr/settings",
    "marketing/campaign-recipients",
    "marketing/customer-notifications",
    "marketing/enrollments",
    "marketing/push-devices",
    "support/learning-activity",
    "support/mailboxes",
    "support/outbox",
    "support/settings",
    "tech/deletion-requests",
    "tech/login-verifications",
    "tech/runtime-errors",
    "tests/case-results",
    "website/career-settings",
    "website/subscribers",
    "workflows/messages",
];

/// Pages that open one record from the address: the section, then `/<id>` or `?<name>=<id>`. A record of any other
/// module opens the page its module is listed on.
const OPENS: &[(&str, &str)] = &[
    ("crm/leads", "leads/"),
    ("hr/employees", "people?employee="),
    ("marketing/campaigns", "campaigns?campaign="),
    ("support/callbacks", "callbacks?callback="),
    ("support/chats", "live-chat?chat="),
    ("support/problems", "problems?problem="),
    ("support/tickets", "tickets?ticket="),
    ("website/applications", "applications?application="),
    ("website/jobs", "careers?job="),
    ("website/sites", "sites?site="),
    ("website/submissions", "submissions?submission="),
];

/// One kind of record Intel may keep.
#[derive(Debug, Clone)]
pub struct Kind {
    pub portal: String,
    pub portal_name: String,
    pub module: String,
    /// "Deals" and "Deal".
    pub name: String,
    pub singular: String,
    pub title_field: String,
    /// The email field that says whose record it is.
    pub owner: Option<String>,
    /// The portal's section that lists them ("" when none does).
    pub section: String,
    /// The fields that may be read, in the order of the definition.
    pub fields: Vec<FieldInfo>,
    /// Changes when the fields, the owner or the rules change: passages of an older policy are not shown.
    pub policy: String,
}

impl Kind {
    /// What a passage is searchable as besides its own words: "CRM Deals Deal".
    pub fn where_text(&self) -> String {
        format!("{} {} {}", self.portal_name, self.name, self.singular)
    }
}

/// A portal as a source of answers.
#[derive(Debug, Clone)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub kinds: Vec<Kind>,
    /// Modules Intel never reads, by name.
    pub left_out: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Known {
    pub sources: Vec<Source>,
    by_id: HashMap<String, (usize, usize)>,
}

/// FNV-1a: the same on every machine and version.
fn hash(text: &str) -> String {
    let h = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{h:016x}")
}

fn kind_of(def: &PortalInfo, module: &ModuleInfo) -> Kind {
    let fields: Vec<FieldInfo> = module
        .fields
        .iter()
        .filter(|f| !f.private && !rules::sensitive(&f.key, &f.label))
        .cloned()
        .collect();
    let keys: Vec<&str> = fields.iter().map(|f| f.key.as_str()).collect();
    let policy = hash(&format!(
        "{RULES}|{}|{}|{}|{}|{}",
        def.id,
        module.id,
        module.owner.as_deref().unwrap_or("-"),
        module.title_field,
        keys.join(",")
    ));
    Kind {
        portal: def.id.clone(),
        portal_name: def.name.clone(),
        module: module.id.clone(),
        name: module.name.clone(),
        singular: module.singular.clone(),
        title_field: module.title_field.clone(),
        owner: module.owner.clone(),
        section: module.section.clone().unwrap_or_default(),
        fields,
        policy,
    }
}

impl Known {
    /// Every portal of `portals` that can be a source.
    pub fn read(portals: &[PortalInfo]) -> Self {
        let mut known = Self::default();
        for def in portals {
            if SKIP_PORTALS.contains(&def.id.as_str()) {
                continue;
            }
            let mut source = Source {
                id: def.id.clone(),
                name: def.name.clone(),
                kinds: Vec::new(),
                left_out: Vec::new(),
            };
            for m in &def.modules {
                let path = format!("{}/{}", def.id, m.id);
                if m.admin_only || SKIP_MODULES.contains(&path.as_str()) {
                    source.left_out.push(m.name.clone());
                    continue;
                }
                known
                    .by_id
                    .insert(path, (known.sources.len(), source.kinds.len()));
                source.kinds.push(kind_of(def, m));
            }
            known.sources.push(source);
        }
        known
    }

    pub fn kind(&self, portal: &str, module: &str) -> Option<&Kind> {
        let (s, k) = self.by_id.get(&format!("{portal}/{module}"))?;
        self.sources.get(*s)?.kinds.get(*k)
    }

    pub fn source(&self, portal: &str) -> Option<&Source> {
        self.sources.iter().find(|s| s.id == portal)
    }

    /// A source that did not say yet what it is made of. Nothing of it enters the index or is shown, and what the
    /// index already has of it waits.
    pub fn unheard(&self, portal: &str) -> bool {
        portal != INTEL && is_source(portal) && self.source(portal).is_none()
    }

    /// [`Known::unheard`], all of them.
    pub fn all_unheard(&self) -> Vec<String> {
        let mut ids = catalog().ids();
        ids.retain(|id| self.unheard(id));
        ids
    }

    /// The policies of today's definitions, the library's included.
    pub fn policies(&self) -> Vec<String> {
        self.sources
            .iter()
            .flat_map(|s| &s.kinds)
            .map(|k| k.policy.clone())
            .chain([
                NOTE_POLICY.to_owned(),
                FILE_POLICY.to_owned(),
                OUTSIDE_POLICY.to_owned(),
            ])
            .collect()
    }

    /// "Deal" for a record of `crm/deals`.
    pub fn singular(&self, portal: &str, module: &str) -> String {
        if portal == INTEL {
            return if module == FILES { "File" } else { "Note" }.into();
        }
        if portal == OUTSIDE {
            return match module {
                "gmail" => "Mail",
                "slack" => "Chat message",
                "github" => "Code page",
                _ => "Tool answer",
            }
            .into();
        }
        self.kind(portal, module)
            .map_or_else(|| module.to_owned(), |k| k.singular.clone())
    }

    /// Where a record opens, under its portal's address: "/o/acme/leads/<id>". None when no page of the portal lists
    /// it.
    pub fn opens(&self, org: &str, portal: &str, module: &str, record: &str) -> Option<String> {
        let path = format!("{portal}/{module}");
        if let Some((_, page)) = OPENS.iter().find(|(m, _)| *m == path) {
            let record: String = record
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .collect();
            return Some(format!("/o/{org}/{page}{record}"));
        }
        let section = &self.kind(portal, module)?.section;
        (!section.is_empty()).then(|| format!("/o/{org}/{section}"))
    }
}

/// What the portals said so far.
pub fn known(records: &Records) -> Arc<Known> {
    records.definitions().made(Known::read)
}

/// May this portal be a source of answers, the library included?
pub fn is_source(portal: &str) -> bool {
    catalog().app(portal).is_some() && !SKIP_PORTALS.contains(&portal)
}

/// "CRM" for `crm`; the library for `intel`.
pub fn portal_name(id: &str) -> String {
    if id == INTEL {
        return "Library".into();
    }
    if id == OUTSIDE {
        return "Outside sources".into();
    }
    let app = catalog().app(id);
    app.map_or_else(|| id.to_owned(), |a| a.name.clone())
}

/// Where a record is, for a person: its portal, or the chat a file was given in.
pub fn place(portal: &str, module: &str) -> String {
    if portal == INTEL && module == FILES {
        return "this chat".into();
    }
    if portal == OUTSIDE {
        return match module {
            "gmail" => "Gmail",
            "slack" => "Slack",
            "github" => "GitHub",
            _ => "an outside MCP server",
        }
        .into();
    }
    portal_name(portal)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use portal_engine::testing::definition_events;

    /// What every portal of this repository says of itself.
    pub fn everything() -> Vec<PortalInfo> {
        definition_events()
            .into_iter()
            .filter(|ev| ev.source != INTEL)
            .map(|ev| serde_json::from_value(ev.data).expect("a definition"))
            .collect()
    }

    #[test]
    fn reads_every_portal() {
        let known = Known::read(&everything());
        let have: Vec<&str> = known.sources.iter().map(|s| s.id.as_str()).collect();
        for id in catalog().ids() {
            assert_eq!(is_source(&id), id == INTEL || have.contains(&id.as_str()));
            assert!(!known.unheard(&id), "{id}");
        }
        for s in &known.sources {
            assert_eq!(portal_name(&s.id), s.name);
        }
    }

    #[test]
    fn keeps_private_fields_and_secret_modules_out() {
        let known = Known::read(&everything());
        for k in known.sources.iter().flat_map(|s| &s.kinds) {
            assert!(
                k.fields
                    .iter()
                    .all(|f| !f.private && !rules::sensitive(&f.key, &f.label)),
                "{}/{}",
                k.portal,
                k.module
            );
        }
        for (p, m) in [
            ("hr", "compensation"),
            ("developers", "api-keys"),
            ("communications", "otp-logs"),
            ("logs", "telemetry"),
            ("integrations", "deliveries"),
            ("tech", "env-keys"),
            ("crm", "nothing"),
        ] {
            assert!(known.kind(p, m).is_none(), "{p}/{m}");
        }
        let hr = known.kind("hr", "employees").expect("employees");
        assert!(
            hr.fields
                .iter()
                .all(|f| f.key != "pan" && f.key != "address")
        );
        let claims = known.kind("employee", "expense-claims").expect("claims");
        assert_eq!(claims.owner.as_deref(), Some("employee"));
        assert_eq!(known.singular("crm", "deals"), "Deal");
        assert_eq!(known.singular("crm", "nope"), "nope");
        assert_eq!(known.singular("intel", "notes"), "Note");
        // Every module kept out on purpose still exists, so none of them was renamed back in.
        for path in SKIP_MODULES {
            let (portal, module) = path.split_once('/').unwrap();
            let all = everything();
            let p = all.iter().find(|p| p.id == portal).unwrap();
            assert!(p.module(module).is_some(), "{path}");
        }
    }

    #[test]
    fn opens_the_page_of_a_record() {
        let all = everything();
        let known = Known::read(&all);
        let open = |p: &str, m: &str| known.opens("acme", p, m, "r1&x=1");
        assert_eq!(open("crm", "leads").unwrap(), "/o/acme/leads/r1x1");
        assert_eq!(
            open("support", "tickets").unwrap(),
            "/o/acme/tickets?ticket=r1x1"
        );
        assert_eq!(open("crm", "deals").unwrap(), "/o/acme/deals");
        assert_eq!(open("crm", "nothing"), None);
        assert_eq!(open("intel", "notes"), None);
        // Every record page named above is still one of its portal.
        for (path, page) in OPENS {
            let (portal, module) = path.split_once('/').unwrap();
            let file = format!("{}/../../{portal}/portal.json", env!("CARGO_MANIFEST_DIR"));
            let def = portal_engine::def::PortalDef::parse(&std::fs::read_to_string(file).unwrap());
            let def = def.unwrap();
            let section = page.split(['/', '?']).next().unwrap();
            assert!(def.sections.iter().any(|s| s.id == section), "{page}");
            assert!(def.modules.iter().any(|m| m.id == module), "{path}");
        }
    }

    #[test]
    fn a_portal_that_did_not_say_what_it_is_made_of_is_no_source() {
        let mut all = everything();
        all.retain(|p| p.id == "hr" || p.id == "logs");
        let known = Known::read(&all);
        assert_eq!(known.sources.len(), 1);
        assert!(known.kind("crm", "deals").is_none());
        assert!(known.unheard("crm") && !known.unheard("hr"));
        assert!(!known.unheard("logs") && !known.unheard("intel") && !known.unheard("nobody"));
        assert!(is_source("crm") && !is_source("logs") && !is_source("nobody"));
        assert_eq!(portal_name("intel"), "Library");
        assert_eq!(portal_name("crm"), "CRM");
        assert_eq!(portal_name("nobody"), "nobody");
    }

    #[test]
    fn a_changed_definition_is_another_policy() {
        let mut all = everything();
        let policy = |all: &[PortalInfo]| {
            let known = Known::read(all);
            known.kind("crm", "deals").unwrap().policy.clone()
        };
        let before = policy(&all);
        assert_eq!(before, policy(&all));
        let crm = all.iter_mut().find(|p| p.id == "crm").unwrap();
        let deals = crm.modules.iter_mut().find(|m| m.id == "deals").unwrap();
        deals
            .fields
            .iter_mut()
            .find(|f| f.key == "notes")
            .unwrap()
            .private = true;
        assert_ne!(before, policy(&all));
    }
}
