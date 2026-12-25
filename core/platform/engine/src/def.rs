//! A portal's definition (`portals/<id>/portal.json`, see the README): modules, fields, KPIs, charts, sections and
//! reactions. `scripts/check-portals.mjs` checks the files in CI; `PortalDef::parse` repeats the checks the server
//! relies on, so a broken definition stops the service at start instead of failing requests later.

use crate::files;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Text,
    Longtext,
    Email,
    Phone,
    Url,
    Number,
    Currency,
    Date,
    Datetime,
    Select,
    Multiselect,
    Tags,
    Boolean,
    /// A link to a record of another (or the same) module of this portal: the record's id.
    Ref,
    /// Uploaded files: `{ id, name, mime, size }`, or a list of them with `multiple`.
    File,
}

impl FieldType {
    pub fn is_choice(self) -> bool {
        matches!(self, Self::Select | Self::Multiselect)
    }
    pub fn is_list(self) -> bool {
        matches!(self, Self::Multiselect | Self::Tags)
    }
    pub fn is_numeric(self) -> bool {
        matches!(self, Self::Number | Self::Currency)
    }
    pub fn is_text(self) -> bool {
        matches!(
            self,
            Self::Text | Self::Longtext | Self::Email | Self::Phone | Self::Url
        )
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FieldOption {
    pub value: String,
    pub label: String,
    /// Hidden by the organization (`setup`): records keep it, forms no longer offer it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// Choices an organization may make its own (`"optionLists"`, README "An organization's own lists"): the options
/// here are the ones it starts with. Portals that declare the same list id share what an organization made of it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionList {
    pub id: String,
    pub name: String,
    pub description: String,
    pub options: Vec<FieldOption>,
}

/// The longest `longtext` a definition can ask for.
pub const MAX_LENGTH: usize = 200_000;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Field {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    pub help: Option<String>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub options: Vec<FieldOption>,
    /// The list of the portal (`optionLists`) the choices come from. The field's own `options` are extra ones that
    /// only this field has, before the list's (`any` in a filter); `parse` puts both in `options`.
    pub option_list: Option<String>,
    /// How many of `options` are the field's own.
    #[serde(skip)]
    pub own_options: usize,
    /// `longtext`: the most characters it takes (default 10 000, up to `MAX_LENGTH`), for articles and the like.
    pub max_length: Option<usize>,
    pub pattern: Option<String>,
    pub pattern_message: Option<String>,
    pub default_value: Option<Value>,
    #[serde(default)]
    pub list: bool,
    #[serde(default)]
    pub search: bool,
    #[serde(default)]
    pub filter: bool,
    pub currency: Option<String>,
    /// `ref`: the module of this portal whose records the field links to.
    pub module: Option<String>,
    /// `ref`: the picker offers to make the record that is missing, from its title alone (the module may ask for
    /// nothing else).
    #[serde(default)]
    pub add_new: bool,
    /// `url`: the module's forms offer to pick a person from the CRM, which fills their name, email and phone and keeps
    /// here the address of the CRM record.
    #[serde(default)]
    pub from_crm: bool,
    /// `file`: accepted types (`image/*`, `application/pdf`, …); by default every type in `files::KNOWN_TYPES`.
    pub accept: Option<Vec<String>>,
    /// `file`: the largest file in MB (1–25, default 10).
    pub max_size_mb: Option<u32>,
    /// `file`: a list of up to `files::MAX_FILES` files instead of one.
    #[serde(default)]
    pub multiple: bool,
    /// Pay, tax numbers, reasons for leave: shown on the portal's own pages only. The engine's MCP tools, workflows
    /// and file events leave it out.
    #[serde(default)]
    pub private: bool,
    /// Added by the organization itself (`own_fields`), never by a definition.
    #[serde(skip)]
    pub own: Option<std::sync::Arc<crate::own_fields::OwnField>>,
    #[serde(skip)]
    pub compiled: Option<Regex>,
}

impl Field {
    /// Does this `file` field take files of type `mime`?
    pub fn accepts(&self, mime: &str) -> bool {
        match &self.accept {
            Some(list) => list.iter().any(|a| files::mime_matches(a, mime)),
            None => files::KNOWN_TYPES.contains(&mime),
        }
    }
    /// The largest file this `file` field takes, in bytes.
    pub fn max_bytes(&self) -> u64 {
        u64::from(
            self.max_size_mb
                .unwrap_or(files::DEFAULT_SIZE_MB)
                .min(files::MAX_SIZE_MB),
        ) * 1024
            * 1024
    }
    pub fn has_option(&self, value: &str) -> bool {
        self.options.iter().any(|o| o.value == value)
    }
    pub fn option_label<'a>(&'a self, value: &'a str) -> &'a str {
        self.options
            .iter()
            .find(|o| o.value == value)
            .map_or(value, |o| o.label.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Sort {
    pub field: String,
    pub dir: Dir,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Module {
    pub id: String,
    pub name: String,
    pub singular: String,
    pub description: String,
    pub title_field: String,
    pub board_field: Option<String>,
    #[serde(default)]
    pub unique: Vec<Vec<String>>,
    pub default_sort: Sort,
    pub fields: Vec<Field>,
    /// An `email` field naming whose record it is. Organization members (not owners, admins or platform admins)
    /// see and change only their own records; creating one as a member puts their own email in it.
    pub owner: Option<String>,
    /// Who may write the module's records. `extension`: only the portal's own extension routes and reactions
    /// (they call `Records` directly); the generic module API and the MCP write tools answer 403.
    #[serde(default)]
    pub writes: Writes,
    /// Organizations may add fields of their own (`own_fields`).
    #[serde(default)]
    pub own_fields: bool,
}

/// Who writes a module's records (`"writes"` in the definition; default `api`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Writes {
    /// The generic module API, MCP, the extension and reactions.
    #[default]
    Api,
    /// Only the extension and reactions: the records follow rules the generic API does not know.
    Extension,
}

impl PortalDef {
    /// Is `module` only for platform admins? So when it has sections and every one of them is `admin`.
    pub fn admin_only(&self, module: &str) -> bool {
        let mut shown = self
            .sections
            .iter()
            .filter(|s| s.module.as_deref() == Some(module))
            .peekable();
        shown.peek().is_some() && shown.all(|s| s.admin)
    }
}

impl Module {
    /// May the generic module API and MCP create, change, delete or restore records of this module?
    pub fn generic_writes(&self) -> bool {
        self.writes == Writes::Api
    }
    pub fn field(&self, key: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.key == key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Eq,
    Ne,
    In,
    Nin,
    Lte,
    Gte,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Filter {
    pub field: String,
    pub op: Op,
    pub value: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Number,
    Currency,
    Percent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KpiKind {
    Count,
    Sum,
    Ratio,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kpi {
    pub id: String,
    pub label: String,
    pub module: String,
    pub kind: KpiKind,
    pub field: Option<String>,
    #[serde(default, rename = "where")]
    pub filters: Vec<Filter>,
    #[serde(default)]
    pub of: Vec<Filter>,
    pub format: Format,
    pub hint: String,
    #[serde(default)]
    pub featured: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WidgetKind {
    Group,
    Trend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartType {
    Bar,
    Line,
    Doughnut,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Widget {
    pub id: String,
    pub title: String,
    pub module: String,
    pub kind: WidgetKind,
    pub field: String,
    pub sum_field: Option<String>,
    pub chart: ChartType,
    pub description: String,
    #[serde(default)]
    pub featured: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SectionKind {
    Overview,
    Module,
    Members,
    Events,
    Activity,
    /// The organization's own lists (`optionLists`), for its owners and admins.
    Lists,
    /// A page the portal's web app supplies itself (`PortalApp` `custom` prop).
    Custom,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub id: String,
    pub label: String,
    pub kind: SectionKind,
    /// `module` sections: the module listed. `custom` sections: the module the page works on, if any.
    pub module: Option<String>,
    /// A heading the navigation puts this section under (sections of one group sit together).
    pub group: Option<String>,
    /// Shown only to platform admins (the DashApp team): records the organization's own people never need to browse.
    /// A module all of whose sections are `admin` is refused to everyone else by the API too ([`PortalDef::admin_only`]).
    #[serde(default)]
    pub admin: bool,
    /// `custom` sections: the portal's own routes the page needs, without the organization (`error-groups`); `POST …`
    /// for one that only asks. With them (`[]` when the records of `module` are enough) an owner can give a member this
    /// page alone (`access`).
    pub paths: Option<Vec<String>>,
    /// The `count` KPI of what waits on this page (tickets to answer); the menu shows it beside the section.
    pub waiting: Option<String>,
}

/// A guided tour through the portal (`tours`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tour {
    pub id: String,
    pub title: String,
    pub steps: Vec<TourStep>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TourStep {
    /// The page to open for this step.
    pub section: Option<String>,
    /// The part of the screen it is about: an element with this `data-tour`.
    pub target: Option<String>,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Store {
    Audit,
    Stats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CondOp {
    Eq,
    Ne,
    In,
    Changed,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Condition {
    pub field: String,
    pub op: CondOp,
    #[serde(default)]
    pub value: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Create,
    Update,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reaction {
    pub on: String,
    #[serde(default)]
    pub when: Vec<Condition>,
    pub action: Action,
    pub module: String,
    pub set: Map<String, Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub modules: Vec<Module>,
    #[serde(default, rename = "optionLists")]
    pub option_lists: Vec<OptionList>,
    #[serde(default)]
    pub kpis: Vec<Kpi>,
    #[serde(default)]
    pub widgets: Vec<Widget>,
    pub sections: Vec<Section>,
    #[serde(default)]
    pub subscribe: Vec<String>,
    pub store: Option<Store>,
    #[serde(default)]
    pub reactions: Vec<Reaction>,
    #[serde(default)]
    pub tours: Vec<Tour>,
    /// A member whose role from Admin gives Manage here runs this portal like an owner or admin (`access.rs`).
    #[serde(default, rename = "roleManagers")]
    pub role_managers: bool,
    /// The organization's currency, in the definition made for it ([`PortalDef::for_org`]).
    #[serde(skip)]
    pub currency: Option<String>,
}

/// The currency of an organization that chose none. A money field of this currency follows the organization's; one
/// of any other currency (a provider's price list in USD) keeps its own.
pub const DEFAULT_CURRENCY: &str = "INR";

/// Names a record keeps outside its `values`; field keys may not use them.
pub const RESERVED: &[&str] = &[
    "id",
    "orgId",
    "createdAt",
    "updatedAt",
    "createdBy",
    "updatedBy",
    "version",
    "deletedAt",
    "values",
    "source",
];

fn slug_ok(s: &str) -> bool {
    let b = s.as_bytes();
    (2..=31).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

fn key_ok(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=31).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter().all(u8::is_ascii_alphanumeric)
        && !RESERVED.contains(&s)
}

impl PortalDef {
    /// Parses and checks a definition. The error lists every problem found.
    pub fn parse(json: &str) -> Result<Self, String> {
        let mut def: PortalDef =
            serde_json::from_str(json).map_err(|e| format!("portal.json: {e}"))?;
        let mut problems = Vec::new();
        def.fill_options(&mut problems);
        def.check(&mut problems);
        if problems.is_empty() {
            Ok(def)
        } else {
            Err(format!("portal.json ({}): {}", def.id, problems.join("; ")))
        }
    }

    pub fn module(&self, id: &str) -> Option<&Module> {
        self.modules.iter().find(|m| m.id == id)
    }

    pub fn option_list(&self, id: &str) -> Option<&OptionList> {
        self.option_lists.iter().find(|l| l.id == id)
    }

    /// Checks the lists and gives the fields that use one its options.
    fn fill_options(&mut self, p: &mut Vec<String>) {
        for (i, l) in self.option_lists.iter().enumerate() {
            if !slug_ok(&l.id) || l.name.trim().is_empty() || l.options.len() < 2 {
                p.push(format!(
                    "option list {}: use a lowercase-kebab id, a name and at least 2 options",
                    l.id
                ));
            }
            if self.option_lists[..i].iter().any(|o| o.id == l.id) {
                p.push(format!("duplicate option list {}", l.id));
            }
            let used = self
                .modules
                .iter()
                .flat_map(|m| &m.fields)
                .any(|f| f.option_list.as_deref() == Some(&l.id));
            if !used {
                p.push(format!("option list {}: no field uses it", l.id));
            }
        }
        let shown = self.sections.iter().any(|s| s.kind == SectionKind::Lists);
        if shown == self.option_lists.is_empty() {
            p.push("a lists section goes with optionLists".into());
        }
        let lists = std::mem::take(&mut self.option_lists);
        for m in &mut self.modules {
            for f in &mut m.fields {
                let Some(id) = &f.option_list else { continue };
                f.own_options = f.options.len();
                match lists.iter().find(|l| l.id == *id) {
                    Some(l) => f.options.extend(l.options.iter().cloned()),
                    None => p.push(format!("{}.{}: unknown option list {id}", m.id, f.key)),
                }
            }
        }
        self.option_lists = lists;
    }

    /// The definition as one organization made it: its own lists (by id, the rest as defined), the fields it added
    /// and its currency.
    pub fn for_org(
        &self,
        lists: &std::collections::HashMap<String, Vec<FieldOption>>,
        fields: &crate::own_fields::ByModule,
        currency: Option<&str>,
    ) -> Self {
        let mut def = self.clone();
        for m in &mut def.modules {
            let own = fields.get(&m.id).into_iter().flatten();
            m.fields.extend(own.map(crate::own_fields::OwnField::field));
        }
        for f in def.modules.iter_mut().flat_map(|m| &mut m.fields) {
            if let Some(own) = f.option_list.as_ref().and_then(|id| lists.get(id)) {
                f.options.truncate(f.own_options);
                f.options.extend(own.iter().cloned());
            }
            if let (Some(code), Some(c)) = (&mut f.currency, currency)
                && code == DEFAULT_CURRENCY
            {
                c.clone_into(code);
            }
        }
        def.currency = currency.map(str::to_owned);
        def
    }

    fn check(&mut self, p: &mut Vec<String>) {
        if !slug_ok(&self.id) {
            p.push("id must be lowercase-kebab".into());
        }
        if self.modules.is_empty() || self.modules.len() > MAX_MODULES {
            p.push(format!("use 1 to {MAX_MODULES} modules"));
        }
        for m in &mut self.modules {
            check_module(m, p);
        }
        let ids: Vec<&str> = self.modules.iter().map(|m| m.id.as_str()).collect();
        for (i, id) in ids.iter().enumerate() {
            if ids[..i].contains(id) {
                p.push(format!("duplicate module {id}"));
            }
        }
        for m in &self.modules {
            for f in m.fields.iter().filter(|f| f.kind == FieldType::Ref) {
                let Some(target) = f.module.as_deref() else {
                    continue; // reported by check_module
                };
                if !ids.contains(&target) {
                    p.push(format!("{}.{}: unknown module {target}", m.id, f.key));
                } else if target == m.id && f.required {
                    p.push(format!(
                        "{}.{}: a link to its own module cannot be required",
                        m.id, f.key
                    ));
                }
            }
        }
        for k in &self.kpis {
            let Some(m) = self.module(&k.module) else {
                p.push(format!("kpi {}: unknown module {}", k.id, k.module));
                continue;
            };
            if k.kind == KpiKind::Sum
                && !k
                    .field
                    .as_deref()
                    .and_then(|f| m.field(f))
                    .is_some_and(|f| f.kind.is_numeric())
            {
                p.push(format!("kpi {}: sum needs a number field", k.id));
            }
            for f in k.filters.iter().chain(&k.of) {
                if m.field(&f.field).is_none() {
                    p.push(format!("kpi {}: unknown filter field {}", k.id, f.field));
                }
            }
        }
        for w in &self.widgets {
            let Some(m) = self.module(&w.module) else {
                p.push(format!("widget {}: unknown module {}", w.id, w.module));
                continue;
            };
            let field = m.field(&w.field);
            let ok = match w.kind {
                WidgetKind::Group => field.is_some_and(|f| {
                    f.kind.is_choice()
                        || matches!(
                            f.kind,
                            FieldType::Tags | FieldType::Boolean | FieldType::Ref
                        )
                }),
                WidgetKind::Trend => {
                    w.field == "createdAt"
                        || field.is_some_and(|f| {
                            matches!(f.kind, FieldType::Date | FieldType::Datetime)
                        })
                }
            };
            if !ok {
                p.push(format!("widget {}: field {} does not fit", w.id, w.field));
            }
            if let Some(s) = &w.sum_field
                && !m.field(s).is_some_and(|f| f.kind.is_numeric())
            {
                p.push(format!("widget {}: sumField must be numeric", w.id));
            }
        }
        if self.sections.first().map(|s| s.kind) != Some(SectionKind::Overview) {
            p.push("the first section must be the overview".into());
        }
        for s in &self.sections {
            let points_nowhere = s
                .module
                .as_deref()
                .is_some_and(|m| self.module(m).is_none());
            if (s.kind == SectionKind::Module && s.module.is_none())
                || (matches!(s.kind, SectionKind::Module | SectionKind::Custom) && points_nowhere)
            {
                p.push(format!("section {}: unknown module", s.id));
            }
            if s.paths.is_some() && s.kind != SectionKind::Custom {
                p.push(format!("section {}: only custom sections have paths", s.id));
            }
            if let Some(id) = &s.waiting
                && !self.kpis.iter().any(|k| {
                    k.id == *id && k.kind == KpiKind::Count && s.module.as_ref() == Some(&k.module)
                })
            {
                p.push(format!(
                    "section {}: waiting is a count KPI of its module",
                    s.id
                ));
            }
        }
        for (i, t) in self.tours.iter().enumerate() {
            let place = |s: &TourStep| {
                s.section
                    .as_ref()
                    .is_none_or(|id| self.sections.iter().any(|s| s.id == *id))
            };
            let said = |s: &TourStep| !s.title.trim().is_empty() && !s.text.trim().is_empty();
            if !slug_ok(&t.id)
                || t.id == crate::tours::START
                || self.tours[..i].iter().any(|o| o.id == t.id)
                || t.title.trim().is_empty()
                || t.steps.is_empty()
                || !t.steps.iter().all(|s| place(s) && said(s))
            {
                p.push(format!(
                    "tour {}: a kebab id of its own (not \"start\"), a title, and steps with a title, a text and known sections",
                    t.id
                ));
            }
        }
        for r in &self.reactions {
            let parts: Vec<&str> = r.on.split('.').collect();
            if parts.len() != 3 || !matches!(parts[2], "created" | "updated" | "deleted") {
                p.push(format!("reaction on {}: bad event name", r.on));
            }
            if parts.first() == Some(&self.id.as_str()) {
                p.push(format!("reaction on {}: own event", r.on));
            }
            let Some(m) = self.module(&r.module) else {
                p.push(format!("reaction on {}: unknown module {}", r.on, r.module));
                continue;
            };
            for key in r.set.keys() {
                match m.field(key).map(|f| f.kind) {
                    None => p.push(format!("reaction on {}: unknown field {key}", r.on)),
                    // Ids from another portal's event never name this portal's records or files.
                    Some(FieldType::Ref | FieldType::File) => p.push(format!(
                        "reaction on {}: cannot set the ref or file field {key}",
                        r.on
                    )),
                    Some(_) => {}
                }
            }
        }
    }
}

/// The most modules one portal holds.
pub const MAX_MODULES: usize = 32;
/// The most fields one module holds.
pub const MAX_FIELDS: usize = 40;

fn check_module(m: &mut Module, p: &mut Vec<String>) {
    if !slug_ok(&m.id) {
        p.push(format!("module {}: id must be lowercase-kebab", m.id));
    }
    if m.fields.len() < 2 || m.fields.len() > MAX_FIELDS {
        p.push(format!("{}: use 2 to {MAX_FIELDS} fields", m.id));
    }
    if let Some(o) = &m.owner
        && !m
            .field(o)
            .is_some_and(|f| f.kind == FieldType::Email && f.required)
    {
        p.push(format!("{}: owner must be a required email field", m.id));
    }
    for f in &mut m.fields {
        if !key_ok(&f.key) {
            p.push(format!("{}.{}: bad field key", m.id, f.key));
        }
        if f.kind.is_choice() != !f.options.is_empty() {
            p.push(format!("{}.{}: options go with select fields", m.id, f.key));
        }
        if let Some(src) = &f.pattern {
            match Regex::new(src) {
                Ok(re) => f.compiled = Some(re),
                Err(_) => p.push(format!("{}.{}: bad pattern", m.id, f.key)),
            }
        }
        check_link_field(&m.id, f, p);
    }
    let keys: Vec<&str> = m.fields.iter().map(|f| f.key.as_str()).collect();
    for (i, k) in keys.iter().enumerate() {
        if keys[..i].contains(k) {
            p.push(format!("{}: duplicate field {k}", m.id));
        }
    }
    if !m
        .field(&m.title_field)
        .is_some_and(|f| f.required && matches!(f.kind, FieldType::Text | FieldType::Email))
    {
        p.push(format!(
            "{}: titleField must be a required text field",
            m.id
        ));
    }
    for f in m.fields.iter().filter(|f| f.private) {
        if f.filter || f.key == m.title_field {
            p.push(format!(
                "{}.{}: a private field cannot be a filter or the title",
                m.id, f.key
            ));
        }
    }
    if let Some(b) = &m.board_field
        && m.field(b).map(|f| f.kind) != Some(FieldType::Select)
    {
        p.push(format!("{}: boardField must be a select field", m.id));
    }
    let sort = &m.default_sort.field;
    if m.field(sort).is_none() && sort != "createdAt" && sort != "updatedAt" {
        p.push(format!("{}: unknown sort field {sort}", m.id));
    }
    for set in &m.unique {
        for k in set {
            match m.field(k).map(|f| f.kind) {
                None => p.push(format!("{}: unknown unique field {k}", m.id)),
                Some(FieldType::File) => {
                    p.push(format!("{}: file field {k} cannot be unique", m.id));
                }
                Some(_) => {}
            }
        }
    }
}

/// The properties of `ref` and `file` fields, and the ones they may not have.
fn check_link_field(module: &str, f: &Field, p: &mut Vec<String>) {
    let at = format!("{module}.{}", f.key);
    let is_ref = f.kind == FieldType::Ref;
    let is_file = f.kind == FieldType::File;
    if f.module.is_some() != is_ref {
        p.push(format!(
            "{at}: module goes with ref fields (and they need one)"
        ));
    }
    if let Some(n) = f.max_length
        && (f.kind != FieldType::Longtext || !(1..=MAX_LENGTH).contains(&n))
    {
        p.push(format!(
            "{at}: maxLength goes with longtext fields and is 1 to {MAX_LENGTH}"
        ));
    }
    if !is_file && (f.accept.is_some() || f.max_size_mb.is_some() || f.multiple) {
        p.push(format!(
            "{at}: accept, maxSizeMb and multiple go with file fields"
        ));
    }
    if !(is_ref || is_file) {
        return;
    }
    if f.search {
        p.push(format!("{at}: ref and file fields cannot be searched"));
    }
    if f.default_value.is_some() {
        p.push(format!("{at}: ref and file fields have no defaultValue"));
    }
    if is_file && f.filter {
        p.push(format!("{at}: file fields cannot be filters"));
    }
    if let Some(mb) = f.max_size_mb
        && !(1..=files::MAX_SIZE_MB).contains(&mb)
    {
        p.push(format!(
            "{at}: maxSizeMb must be 1 to {}",
            files::MAX_SIZE_MB
        ));
    }
    if let Some(list) = &f.accept {
        if list.is_empty() {
            p.push(format!("{at}: accept needs at least one type"));
        }
        for a in list {
            let mut all = files::KNOWN_TYPES.iter().chain(files::VIDEO_TYPES);
            if !all.any(|t| files::mime_matches(a, t)) {
                p.push(format!("{at}: accept {a} is not a supported file type"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdata::SAMPLE;

    #[test]
    fn parses_a_valid_definition() {
        let def = PortalDef::parse(SAMPLE).unwrap();
        let m = def.module("deals").unwrap();
        assert_eq!(m.field("stage").unwrap().option_label("won"), "Won");
        assert_eq!(m.field("stage").unwrap().option_label("odd"), "odd");
        assert!(m.field("code").unwrap().compiled.is_some());
        assert!(def.module("nope").is_none());
        assert!(
            FieldType::Tags.is_list() && FieldType::Url.is_text() && !FieldType::Date.is_numeric()
        );
    }

    #[test]
    fn reports_broken_references() {
        let broken = SAMPLE
            .replace(r#""titleField": "name""#, r#""titleField": "value""#)
            .replace(r#""boardField": "stage""#, r#""boardField": "name""#)
            .replace(r#""field": "value","#, r#""field": "name","#)
            .replace(r#""pattern": "^[A-Z]{3}$""#, r#""pattern": "(""#)
            .replace(r#""kind": "overview""#, r#""kind": "members""#);
        let err = PortalDef::parse(&broken).unwrap_err();
        for part in [
            "titleField",
            "boardField",
            "sum needs",
            "bad pattern",
            "first section",
        ] {
            assert!(err.contains(part), "{part} missing in {err}");
        }
    }

    #[test]
    fn rejects_unknown_properties_and_reserved_keys() {
        assert!(
            PortalDef::parse(&SAMPLE.replace(
                r#""description": "Sales.""#,
                r#""description": "x", "icon": "y""#
            ))
            .is_err()
        );
        let err = PortalDef::parse(&SAMPLE.replace(r#""key": "code""#, r#""key": "version""#))
            .unwrap_err();
        assert!(err.contains("bad field key"));
    }

    #[test]
    fn checks_owners_groups_and_limits() {
        let def = PortalDef::parse(crate::testdata::OWNED).unwrap();
        assert_eq!(def.modules[0].owner.as_deref(), Some("employee"));
        assert_eq!(def.sections[1].group.as_deref(), Some("Money"));
        let err = PortalDef::parse(
            &crate::testdata::OWNED.replace(r#""owner": "employee""#, r#""owner": "title""#),
        )
        .unwrap_err();
        assert!(
            err.contains("owner must be a required email field"),
            "{err}"
        );
        let err = PortalDef::parse(&crate::testdata::OWNED.replace(
            r#""kind": "module", "module": "claims""#,
            r#""kind": "custom", "module": "nope""#,
        ))
        .unwrap_err();
        assert!(err.contains("unknown module"), "{err}");
        let one = r#"{ "key": "f", "label": "F", "type": "text" }"#;
        let many = vec![one; MAX_FIELDS]
            .join(",")
            .replace(r#""key": "f""#, r#""key": "fx""#);
        let err = PortalDef::parse(&SAMPLE.replace(
            r#"{ "key": "value", "label": "Value", "type": "currency", "currency": "INR" },"#,
            &format!("{many},"),
        ))
        .unwrap_err();
        assert!(
            err.contains(&format!("use 2 to {MAX_FIELDS} fields")),
            "{err}"
        );
    }

    #[test]
    fn reads_who_writes_a_module() {
        let def = PortalDef::parse(SAMPLE).unwrap();
        assert!(def.module("deals").unwrap().generic_writes());
        let locked = SAMPLE.replacen(
            r#""titleField": "name""#,
            r#""titleField": "name", "writes": "extension""#,
            1,
        );
        let def = PortalDef::parse(&locked).unwrap();
        assert_eq!(def.modules[0].writes, Writes::Extension);
        assert!(!def.modules[0].generic_writes());
        assert!(
            PortalDef::parse(&SAMPLE.replacen(
                r#""titleField": "name""#,
                r#""titleField": "name", "writes": "nobody""#,
                1
            ))
            .is_err()
        );
    }

    #[test]
    fn parses_ref_and_file_fields() {
        let def = PortalDef::parse(crate::testdata::LINKED).unwrap();
        let m = def.module("employees").unwrap();
        let team = m.field("team").unwrap();
        assert_eq!(
            (team.kind, team.module.as_deref()),
            (FieldType::Ref, Some("teams"))
        );
        let docs = m.field("documents").unwrap();
        assert!(docs.multiple && docs.accepts("application/pdf") && docs.accepts("image/png"));
        assert!(!docs.accepts("text/csv"));
        assert_eq!(docs.max_bytes(), 10 * 1024 * 1024);
        let logo = def.module("teams").unwrap().field("logo").unwrap();
        assert_eq!(logo.max_bytes(), 1024 * 1024);
        assert!(!logo.accepts("application/pdf"));
    }

    #[test]
    fn what_waits_on_a_page_is_a_count_of_its_records() {
        let teams = r#""kind": "module", "module": "teams""#;
        let employees = r#""kind": "module", "module": "employees""#;
        let with = |page: &str| {
            let waits = format!(r#"{page}, "waiting": "people""#);
            PortalDef::parse(&crate::testdata::LINKED.replace(page, &waits))
        };
        assert!(with(employees).is_ok());
        let err = with(teams).unwrap_err();
        assert!(err.contains("section teams: waiting is a count"), "{err}");
    }

    #[test]
    fn checks_ref_and_file_fields() {
        let broken = crate::testdata::LINKED
            .replace(
                r#""module": "teams", "required""#,
                r#""module": "ghosts", "required""#,
            )
            .replace(
                r#""module": "employees", "filter""#,
                r#""module": "employees", "required": true, "search": true, "filter""#,
            )
            .replace(r#""maxSizeMb": 1"#, r#""maxSizeMb": 26, "filter": true"#)
            .replace(r#""application/pdf", "image/*""#, r#""audio/mpeg""#)
            .replace(
                r#""type": "email", "required": true"#,
                r#""type": "email", "required": true, "module": "teams", "multiple": true, "maxLength": 20"#,
            );
        let err = PortalDef::parse(&broken).unwrap_err();
        for part in [
            "employees.team: unknown module ghosts",
            "employees.manager: a link to its own module cannot be required",
            "employees.manager: ref and file fields cannot be searched",
            "teams.logo: maxSizeMb must be 1 to 25",
            "teams.logo: file fields cannot be filters",
            "employees.documents: accept audio/mpeg is not a supported file type",
            "employees.email: module goes with ref fields",
            "employees.email: accept, maxSizeMb and multiple go with file fields",
            "employees.email: maxLength goes with longtext fields and is 1 to 200000",
        ] {
            assert!(err.contains(part), "{part} missing in {err}");
        }
        let no_module = crate::testdata::LINKED.replace(r#", "module": "teams""#, "");
        assert!(
            PortalDef::parse(&no_module)
                .unwrap_err()
                .contains("employees.team: module goes with ref fields")
        );
        let unique_file = crate::testdata::LINKED.replace(r#"[["name"]]"#, r#"[["logo"]]"#);
        assert!(
            PortalDef::parse(&unique_file)
                .unwrap_err()
                .contains("file field logo cannot be unique")
        );
        let reaction = crate::testdata::LINKED.replace(
            r#""sections":"#,
            r#""reactions": [{ "on": "crm.deals.created", "action": "create", "module": "employees", "set": { "team": "$id" } }], "sections":"#,
        );
        assert!(
            PortalDef::parse(&reaction)
                .unwrap_err()
                .contains("cannot set the ref or file field team")
        );
    }

    #[test]
    fn checks_reactions() {
        let with = SAMPLE.replace(
            r#""sections":"#,
            r#""reactions": [
               { "on": "crm.deals.created", "action": "create", "module": "deals", "set": { "name": "$title" } },
               { "on": "web.forms", "action": "create", "module": "deals", "set": {} },
               { "on": "web.forms.created", "action": "update", "module": "ghost", "set": {} },
               { "on": "web.forms.created", "action": "create", "module": "deals", "set": { "nope": 1 } }
             ], "sections":"#,
        );
        let err = PortalDef::parse(&with).unwrap_err();
        for part in [
            "own event",
            "bad event name",
            "unknown module ghost",
            "unknown field nope",
        ] {
            assert!(err.contains(part), "{part} missing in {err}");
        }
    }
}
