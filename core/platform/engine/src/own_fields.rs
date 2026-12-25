//! Fields an organization adds itself (README "An organization's own fields"), to the modules that allow it
//! (`"ownFields": true`): a customer number, a contract, a preferred language. They are part of that organization's
//! definition ([`Records::def_for`]), so forms, tables, filters, sheets, MCP and the change log treat them like any
//! other field. Their keys start with `own`, so a later release never brings a field of the same name.

use crate::def::{Field, FieldOption, FieldType, Module, OptionList, PortalDef};
use crate::error::{ApiError, ApiResult};
use crate::http::AppState;
use crate::records::{Actor, Records};
use crate::setup::{OptionInput, clean, field_usage, load, manager, now};
use crate::values::FieldErrors;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{self, Bson, Document, doc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

pub const FIELDS: &str = "_own_fields";
/// The most fields an organization adds to one module.
pub const FIELDS_MAX: usize = 20;
/// The most of them that show in the table: more would push the portal's own columns out.
const LISTED_MAX: usize = 4;
const LABEL_MAX: usize = 60;
const HELP_MAX: usize = 200;

/// The fields of the organizations, by organization and module.
pub type ByModule = HashMap<String, Vec<OwnField>>;

/// A field as an organization keeps it. `key` is given on the first save and never changes, nor does the type.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnField {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<FieldOption>,
    /// A select that shows every choice at once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub radio: bool,
    /// A file field that takes several files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multiple: bool,
    /// A column of the table.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub list: bool,
    /// No longer shown; records keep what they have.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

impl OwnField {
    fn filter(&self) -> bool {
        self.kind.is_choice() || self.kind == FieldType::Boolean
    }

    /// The field in the organization's definition.
    pub fn field(&self) -> Field {
        Field {
            key: self.key.clone(),
            label: self.label.clone(),
            kind: self.kind,
            help: self.help.clone(),
            required: false,
            options: self.options.clone(),
            option_list: None,
            own_options: 0,
            max_length: None,
            pattern: None,
            pattern_message: None,
            default_value: None,
            list: self.list && !self.hidden,
            search: self.kind.is_text() && !self.hidden,
            filter: self.filter() && !self.hidden,
            currency: (self.kind == FieldType::Currency)
                .then(|| crate::def::DEFAULT_CURRENCY.to_owned()),
            module: None,
            add_new: false,
            from_crm: false,
            accept: None,
            max_size_mb: None,
            multiple: self.multiple,
            private: false,
            own: Some(Arc::new(self.clone())),
            compiled: None,
        }
    }

    /// The field as the web app adds it to the module (`Field` of `ui/src/types.ts`).
    fn web(&self) -> Value {
        let f = self.field();
        let mut v = json!(self);
        v["list"] = json!(f.list);
        v["search"] = json!(f.search);
        v["filter"] = json!(f.filter);
        if let Some(c) = &f.currency {
            v["currency"] = json!(c);
        }
        v
    }
}

/// What the session tells the web app: the shown fields of each module.
pub fn for_session(def: &PortalDef) -> Value {
    let mut out = Map::new();
    for m in def.modules.iter().filter(|m| m.own_fields) {
        let own = m.fields.iter().filter_map(|f| f.own.as_deref());
        let shown: Vec<Value> = own.filter(|f| !f.hidden).map(OwnField::web).collect();
        out.insert(m.id.clone(), json!(shown));
    }
    Value::Object(out)
}

fn fields_of(d: &Document) -> Vec<OwnField> {
    d.get("fields")
        .and_then(|f| bson::from_bson(f.clone()).ok())
        .unwrap_or_default()
}

/// Every organization's fields, for the modules that still allow them.
pub(crate) async fn read(
    records: &Records,
) -> Result<HashMap<String, ByModule>, mongodb::error::Error> {
    let mut out: HashMap<String, ByModule> = HashMap::new();
    if !records.def.modules.iter().any(|m| m.own_fields) {
        return Ok(out);
    }
    let mut rows = records
        .db
        .collection::<Document>(FIELDS)
        .find(doc! {})
        .await?;
    while let Some(d) = rows.try_next().await? {
        if let (Ok(org), Ok(module)) = (d.get_str("org"), d.get_str("module"))
            && records.def.module(module).is_some_and(|m| m.own_fields)
        {
            out.entry(org.to_owned())
                .or_default()
                .insert(module.to_owned(), fields_of(&d));
        }
    }
    Ok(out)
}

/// One field as it is sent: a new one has no key.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FieldInput {
    #[serde(default)]
    pub key: Option<String>,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    #[serde(default)]
    pub help: Option<String>,
    #[serde(default)]
    pub options: Vec<OptionInput>,
    #[serde(default)]
    pub radio: bool,
    #[serde(default)]
    pub multiple: bool,
    #[serde(default)]
    pub list: bool,
    #[serde(default)]
    pub hidden: bool,
}

/// A key for a new field: "Contract no." → `ownContractNo`; another script gives `ownField`. A number follows when
/// it is taken.
fn new_key(label: &str, taken: impl Fn(&str) -> bool) -> String {
    let words = label.split(|c: char| !c.is_ascii_alphanumeric());
    let mut name: String = words
        .filter(|w| !w.is_empty())
        .map(|w| w[..1].to_ascii_uppercase() + &w[1..].to_ascii_lowercase())
        .collect();
    name.truncate(24);
    let base = format!("own{}", if name.is_empty() { "Field" } else { &name });
    (1..)
        .map(|n| match n {
            1 => base.clone(),
            n => format!("{base}{n}"),
        })
        .find(|k| !taken(k))
        .unwrap_or(base)
}

/// The choices of a field, checked like a list's (`setup::clean`); problems go under `fields.<index>.options`.
fn choices(at: usize, input: &FieldInput, errors: &mut FieldErrors) -> Vec<FieldOption> {
    let none = OptionList {
        id: String::new(),
        name: String::new(),
        description: String::new(),
        options: vec![],
    };
    if input.options.len() < 2 {
        errors.insert(
            format!("fields.{at}.options"),
            "Give at least 2 choices.".into(),
        );
        return vec![];
    }
    clean(&none, &input.options).unwrap_or_else(|wrong| {
        let first = wrong.into_values().next().unwrap_or_default();
        errors.insert(format!("fields.{at}.options"), first);
        vec![]
    })
}

/// Checks what an organization wants to add to `module`, over what it has.
fn checked(
    module: &Module,
    has: &[OwnField],
    input: &[FieldInput],
) -> Result<Vec<OwnField>, FieldErrors> {
    let mut errors = FieldErrors::new();
    if input.len() > FIELDS_MAX {
        errors.insert(
            "fields".into(),
            format!("Add at most {FIELDS_MAX} fields to one list."),
        );
        return Err(errors);
    }
    let mut out: Vec<OwnField> = Vec::new();
    for (i, f) in input.iter().enumerate() {
        let mut wrong = |what: &str, why: String| {
            errors.entry(format!("fields.{i}.{what}")).or_insert(why);
        };
        let label = f.label.split_whitespace().collect::<Vec<_>>().join(" ");
        let same = |other: &str| other.to_lowercase() == label.to_lowercase();
        if label.is_empty() {
            wrong("label", "Give it a name.".into());
        } else if label.chars().count() > LABEL_MAX {
            wrong("label", format!("Use at most {LABEL_MAX} characters."));
        } else if module.fields.iter().any(|x| same(&x.label)) || out.iter().any(|x| same(&x.label))
        {
            wrong("label", "Another field already has this name.".into());
        }
        let help = f.help.as_deref().map(str::trim).filter(|h| !h.is_empty());
        if help.is_some_and(|h| h.chars().count() > HELP_MAX) {
            wrong("help", format!("Use at most {HELP_MAX} characters."));
        }
        if f.kind == FieldType::Ref {
            wrong("type", "Choose another kind of field.".into());
        }
        let before = match f.key.as_deref().filter(|k| !k.is_empty()) {
            None => None,
            Some(k) => {
                let found = has.iter().find(|x| x.key == k);
                if found.is_none() || out.iter().any(|x| x.key == k) {
                    wrong(
                        "label",
                        "This field is gone. Close this and open it again.".into(),
                    );
                }
                found
            }
        };
        if before.is_some_and(|b| b.kind != f.kind) {
            wrong(
                "type",
                "The kind of a field stays. Add a new one instead.".into(),
            );
        }
        let options = if f.kind.is_choice() {
            choices(i, f, &mut errors)
        } else {
            vec![]
        };
        let key = before.map_or_else(
            || {
                new_key(&label, |k| {
                    module.field(k).is_some()
                        || has.iter().any(|x| x.key == k)
                        || out.iter().any(|x| x.key == k)
                })
            },
            |b| b.key.clone(),
        );
        out.push(OwnField {
            key,
            label,
            kind: f.kind,
            help: help.map(str::to_owned),
            options,
            radio: f.radio && f.kind == FieldType::Select,
            multiple: f.multiple && f.kind == FieldType::File,
            list: f.list && f.kind != FieldType::Longtext,
            hidden: f.hidden,
        });
    }
    if out.iter().filter(|f| f.list && !f.hidden).count() > LISTED_MAX {
        errors.insert(
            "fields".into(),
            format!("Show at most {LISTED_MAX} of them in the table."),
        );
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

fn row_id(org: &str, module: &str) -> String {
    format!("{org}|{module}")
}

async fn stored(records: &Records, org: &str, module: &str) -> ApiResult<Document> {
    let rows = records.db.collection::<Document>(FIELDS);
    let row = rows.find_one(doc! { "_id": row_id(org, module) }).await?;
    Ok(row.unwrap_or_default())
}

fn version_of(d: &Document) -> i64 {
    d.get_i64("version").unwrap_or(0)
}

/// Records of `org` with something in a field, deleted ones included.
async fn used(records: &Records, org: &str, module: &str, f: &OwnField) -> ApiResult<u64> {
    let path = format!("values.{}", f.key);
    let nothing = vec![Bson::Null, Bson::from(""), Bson::Boolean(false)];
    Ok(records
        .coll(module)
        .count_documents(doc! { "orgId": org, &path: { "$exists": true, "$nin": nothing } })
        .await?)
}

/// The fields of one module for their editor, each with how many records use it.
async fn view(records: &Records, org: &str, module: &Module) -> ApiResult<Value> {
    let row = stored(records, org, &module.id).await?;
    let mut fields = Vec::new();
    for f in fields_of(&row) {
        let mut v = json!(f);
        v["used"] = json!(used(records, org, &module.id, &f).await?);
        fields.push(v);
    }
    Ok(
        json!({ "module": module.id, "name": module.name, "fields": fields, "version": version_of(&row),
        "updatedAt": row.get_str("savedAt").ok(), "updatedBy": row.get_str("by").ok() }),
    )
}

/// Every module of the portal that takes an organization's own fields, with those of `org`.
pub async fn all(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let mut out = Vec::new();
    for m in records.def.modules.iter().filter(|m| m.own_fields) {
        out.push(view(records, org, m).await?);
    }
    Ok(out)
}

fn in_use(n: u64, name: &str) -> ApiError {
    let records = if n == 1 { "record uses" } else { "records use" };
    let text = format!("{n} {records} \"{name}\": hide it instead of removing it.");
    ApiError::new(StatusCode::CONFLICT, text)
}

/// Refuses to let go of a field or a choice that records use, and gives back the fields that go.
async fn leaving<'a>(
    records: &Records,
    org: &str,
    module: &str,
    has: &'a [OwnField],
    next: &[OwnField],
) -> ApiResult<Vec<&'a OwnField>> {
    let mut gone = Vec::new();
    for f in has {
        let Some(new) = next.iter().find(|x| x.key == f.key) else {
            let n = used(records, org, module, f).await?;
            if n > 0 {
                return Err(in_use(n, &f.label));
            }
            gone.push(f);
            continue;
        };
        let dropped = |o: &&FieldOption| !new.options.iter().any(|x| x.value == o.value);
        if f.options.iter().any(|o| dropped(&o)) {
            let used = field_usage(records, org, module, &f.key, f.kind.is_list()).await?;
            for o in f.options.iter().filter(dropped) {
                if let Some(n) = used.get(&o.value).filter(|n| **n > 0) {
                    return Err(in_use(n.unsigned_abs(), &o.label));
                }
            }
        }
    }
    Ok(gone)
}

/// Saves the fields `org` adds to `module`. `version`: the one that was read (0 when it never added any).
pub async fn save(
    records: &Records,
    org: &str,
    module: &str,
    input: &[FieldInput],
    version: i64,
    actor: &Actor,
) -> ApiResult<Value> {
    let module = records.def.module(module).filter(|m| m.own_fields);
    let module =
        module.ok_or_else(|| ApiError::not_found("This list does not take fields of your own."))?;
    let row = stored(records, org, &module.id).await?;
    if version_of(&row) != version {
        return Err(ApiError::conflict(view(records, org, module).await?));
    }
    let has = fields_of(&row);
    let next = checked(module, &has, input).map_err(ApiError::invalid)?;
    let gone = leaving(records, org, &module.id, &has, &next).await?;
    let set = doc! {
        "org": org, "module": &module.id, "savedAt": now(), "by": &actor.email, "version": version + 1,
        "fields": bson::to_bson(&next).map_err(|e| ApiError::internal(&e))?,
    };
    let rows = records.db.collection::<Document>(FIELDS);
    let id = row_id(org, &module.id);
    let done = if version == 0 {
        let mut first = doc! { "_id": &id };
        first.extend(set);
        match rows.insert_one(first).await {
            Ok(_) => true,
            Err(e) if crate::tenancy::is_duplicate(&e) => false,
            Err(e) => return Err(e.into()),
        }
    } else {
        let found = doc! { "_id": &id, "version": version };
        let res = rows.update_one(found, doc! { "$set": set }).await?;
        res.matched_count == 1
    };
    if !done {
        return Err(ApiError::conflict(view(records, org, module).await?));
    }
    load(records).await?;
    // Records saved since the field came hold an empty one, which no definition knows any more.
    if !gone.is_empty() {
        let keys: Document = gone
            .iter()
            .map(|f| (format!("values.{}", f.key), Bson::from("")))
            .collect();
        records
            .coll(&module.id)
            .update_many(doc! { "orgId": org }, doc! { "$unset": keys })
            .await?;
    }
    view(records, org, module).await
}

/// An update that does not name an own field keeps it: another portal, an app or an open page may not know it yet.
pub(crate) fn keep(module: &Module, input: &mut Map<String, Value>, current: &Map<String, Value>) {
    for f in module.fields.iter().filter(|f| f.own.is_some()) {
        if let Some(v) = current.get(&f.key)
            && !input.contains_key(&f.key)
        {
            input.insert(f.key.clone(), v.clone());
        }
    }
}

// MCP tools

#[derive(serde::Deserialize, crate::mcp::schemars::JsonSchema)]
#[schemars(crate = "crate::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(serde::Deserialize, crate::mcp::schemars::JsonSchema)]
#[schemars(crate = "crate::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    /// Module id (see get_own_fields).
    module: String,
    /// The version from get_own_fields.
    version: i64,
    /// Every field of the module in order: {key (leave out for a new one), label, type, help, options, radio,
    /// multiple, list, hidden}. A field left out is removed.
    fields: Vec<Map<String, Value>>,
}

/// For portals where an organization may add fields of its own.
pub(crate) fn mcp_tools() -> Vec<crate::mcp::McpTool> {
    use crate::mcp::{McpTool, ToolCall};
    vec![
        McpTool::read(
            "get_own_fields",
            "The fields this organization added to lists, per module, with each one's key, type, options, how many records use it and the version.",
            |call: ToolCall, _: NoArgs| async move {
                Ok(json!({ "items": all(&call.state.records, &call.org).await? }))
            },
        ),
        McpTool::write(
            "save_own_fields",
            "Set the fields this organization adds to one module. Read get_own_fields first and send all of them: removing one erases its values. Ask the user first.",
            |call: ToolCall, a: SaveArgs| async move {
                let fields = a
                    .fields
                    .into_iter()
                    .map(|f| serde_json::from_value::<FieldInput>(Value::Object(f)))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| ApiError::bad_request(format!("Check the fields: {e}")))?;
                save(&call.state.records, &call.org, &a.module, &fields, a.version, &call.actor).await
            },
        )
        .confirmed(),
    ]
}

// HTTP routes

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/own-fields", get(list))
        .route("/o/{org}/own-fields/{module}", put(update))
}

/// `GET /api/o/:org/own-fields`
async fn list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&s, &headers, &org).await?;
    Ok(Json(json!({ "items": all(&s.records, &org).await? })))
}

#[derive(Deserialize)]
struct Body {
    fields: Vec<FieldInput>,
    #[serde(default)]
    version: i64,
}

/// `PUT /api/o/:org/own-fields/:module` `{ fields: [{ key?, label, type, … }], version }`
async fn update(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Json(body): Json<Body>,
) -> ApiResult<Json<Value>> {
    let actor = Actor::person(&manager(&s, &headers, &org).await?);
    let saved = save(
        &s.records,
        &org,
        &module,
        &body.fields,
        body.version,
        &actor,
    );
    Ok(Json(saved.await?))
}
