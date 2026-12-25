//! What an organization made its own (README "An organization's own lists"): the choices of the lists a definition
//! opens up (`optionLists`: lead types, expense categories, …) and its currency. The records, the summaries and the
//! web app then work with that organization's definition ([`Records::def_for`]) instead of the shared one.
//!
//! The lists are kept in `_option_lists`, the currency in `_org_settings`, and the definitions made from them in
//! memory. Portals that declare the same list id share what an organization made of it through the event
//! `<portal>.option-lists.updated`; the currency comes from the Admin portal's app settings.

use crate::def::{DEFAULT_CURRENCY, FieldOption, OptionList, PortalDef};
use crate::error::{ApiError, ApiResult};
use crate::events::{Envelope, OUTBOX};
use crate::http::{AppState, limited};
use crate::records::{Actor, RecordView, Records};
use crate::values::stamp;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

pub const LISTS: &str = "_option_lists";
pub const SETTINGS: &str = "_org_settings";
/// The most options one list holds.
pub const OPTIONS_MAX: usize = 100;
const LABEL_MAX: usize = 60;
const VALUE_MAX: usize = 40;

/// The definitions of the organizations that changed something, by organization.
pub type OrgDefs = Arc<RwLock<HashMap<String, Arc<PortalDef>>>>;

/// A list as an organization keeps it.
#[derive(Debug, Clone, Default)]
struct Saved {
    options: Vec<FieldOption>,
    version: i64,
    saved_at: String,
    by: String,
}

fn saved(d: &Document) -> Saved {
    let options = d.get_array("options").map(|a| {
        a.iter()
            .filter_map(Bson::as_document)
            .filter_map(|o| {
                Some(FieldOption {
                    value: o.get_str("value").ok()?.to_owned(),
                    label: o.get_str("label").ok()?.to_owned(),
                    hidden: o.get_bool("hidden").unwrap_or(false),
                })
            })
            .collect()
    });
    Saved {
        options: options.unwrap_or_default(),
        version: d.get_i64("version").unwrap_or(0),
        saved_at: d.get_str("savedAt").unwrap_or_default().to_owned(),
        by: d.get_str("by").unwrap_or_default().to_owned(),
    }
}

/// An organization's options, then the ones that came with a later release and it has not seen yet.
fn merged(list: &OptionList, own: &[FieldOption]) -> Vec<FieldOption> {
    let mut out = own.to_vec();
    for o in &list.options {
        if !out.iter().any(|x| x.value == o.value) {
            out.push(o.clone());
        }
    }
    out
}

/// The value a label is stored under: "Walk in" → `walk-in` ("" when nothing of it fits, such as Hindi text).
fn slug(label: &str) -> String {
    let mut out = String::new();
    for c in label.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(VALUE_MAX);
    out.trim_end_matches('-').to_owned()
}

fn value_ok(v: &str) -> bool {
    (1..=VALUE_MAX).contains(&v.len())
        && v.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && v.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// One option as it is sent: a new one needs only its label.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionInput {
    #[serde(default)]
    pub value: Option<String>,
    pub label: String,
    #[serde(default)]
    pub hidden: bool,
}

/// Checks what an organization wants a list to be. The options that come with the portal may be renamed, moved and
/// hidden but not left out: other portals' events and the portal's own rules name them.
pub fn clean(
    list: &OptionList,
    input: &[OptionInput],
) -> Result<Vec<FieldOption>, crate::values::FieldErrors> {
    let mut errors = crate::values::FieldErrors::new();
    if input.len() > OPTIONS_MAX {
        errors.insert(
            "options".into(),
            format!("Use at most {OPTIONS_MAX} options."),
        );
        return Err(errors);
    }
    let mut out: Vec<FieldOption> = Vec::new();
    for (i, o) in input.iter().enumerate() {
        let label = o.label.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut problem = None;
        if label.is_empty() {
            problem = Some("Give it a name.".to_owned());
        } else if label.chars().count() > LABEL_MAX {
            problem = Some(format!("Use at most {LABEL_MAX} characters."));
        } else if out
            .iter()
            .any(|x| x.label.to_lowercase() == label.to_lowercase())
        {
            problem = Some("Another option already has this name.".to_owned());
        }
        let given = o.value.as_deref().map(str::trim).filter(|v| !v.is_empty());
        let value = match given {
            Some(v) if !value_ok(v) => {
                problem = Some("Use a code of a-z, 0-9 and -.".to_owned());
                v.to_owned()
            }
            Some(v) => v.to_owned(),
            None => free_value(&label, input, &out, list),
        };
        if out.iter().any(|x| x.value == value) {
            problem.get_or_insert_with(|| "This option is in the list twice.".to_owned());
        }
        if let Some(p) = problem {
            errors.insert(format!("options.{i}"), p);
        }
        out.push(FieldOption {
            value,
            label,
            hidden: o.hidden,
        });
    }
    if let Some(missing) = list
        .options
        .iter()
        .find(|o| !out.iter().any(|x| x.value == o.value))
    {
        errors.insert(
            "options".into(),
            format!(
                "\"{}\" comes with the portal: hide it instead of removing it.",
                missing.label
            ),
        );
    } else if out.iter().all(|o| o.hidden) {
        errors.insert("options".into(), "Show at least one option.".into());
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

/// A code for a new option that no other option has.
fn free_value(
    label: &str,
    input: &[OptionInput],
    out: &[FieldOption],
    list: &OptionList,
) -> String {
    let taken = |v: &str| {
        out.iter().any(|o| o.value == v)
            || input.iter().any(|o| o.value.as_deref() == Some(v))
            || list.options.iter().any(|o| o.value == v)
    };
    let base = match slug(label) {
        s if s.is_empty() => "option".to_owned(),
        s => s,
    };
    if !taken(&base) && base != "option" {
        return base;
    }
    let stem: String = base.chars().take(VALUE_MAX - 4).collect();
    (2..)
        .map(|n| format!("{}-{n}", stem.trim_end_matches('-')))
        .find(|v| !taken(v))
        .unwrap_or(base)
}

impl Records {
    /// The portal's definition as `org` uses it: with its own lists and currency.
    pub fn def_for(&self, org: &str) -> Arc<PortalDef> {
        self.org_defs
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(org)
            .unwrap_or(&self.def)
            .clone()
    }

    /// The choices of a field as `org` uses them, `(value, label)`, hidden ones included: for the names of stored
    /// values and for checks. [`Records::offered`] leaves out the hidden ones.
    pub fn choices(&self, org: &str, module: &str, field: &str) -> Vec<(String, String)> {
        self.pick(org, module, field, true)
    }

    /// The choices of a field that `org` offers for new records, `(value, label)`.
    pub fn offered(&self, org: &str, module: &str, field: &str) -> Vec<(String, String)> {
        self.pick(org, module, field, false)
    }

    fn pick(&self, org: &str, module: &str, field: &str, hidden: bool) -> Vec<(String, String)> {
        self.def_for(org)
            .module(module)
            .and_then(|m| m.field(field))
            .map(|f| {
                f.options
                    .iter()
                    .filter(|o| hidden || !o.hidden)
                    .map(|o| (o.value.clone(), o.label.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The organization's currency: what its money fields use.
    pub fn currency(&self, org: &str) -> String {
        self.def_for(org)
            .currency
            .clone()
            .unwrap_or_else(|| DEFAULT_CURRENCY.to_owned())
    }
}

/// Reads what every organization changed. The service calls it at start and every minute, so that a second replica
/// sees what the first one saved.
pub async fn load(records: &Records) -> Result<(), mongodb::error::Error> {
    let mut lists: HashMap<String, HashMap<String, Vec<FieldOption>>> = HashMap::new();
    let rows: Vec<Document> = records
        .db
        .collection::<Document>(LISTS)
        .find(doc! {})
        .await?
        .try_collect()
        .await?;
    for d in &rows {
        let (Ok(org), Ok(id)) = (d.get_str("org"), d.get_str("list")) else {
            continue;
        };
        if let Some(list) = records.def.option_list(id) {
            let own = merged(list, &saved(d).options);
            lists
                .entry(org.to_owned())
                .or_default()
                .insert(id.to_owned(), own);
        }
    }
    let mut money: HashMap<String, String> = HashMap::new();
    let rows: Vec<Document> = records
        .db
        .collection::<Document>(SETTINGS)
        .find(doc! {})
        .await?
        .try_collect()
        .await?;
    for d in &rows {
        if let (Ok(org), Ok(code)) = (d.get_str("_id"), d.get_str("currency")) {
            lists.entry(org.to_owned()).or_default();
            money.insert(org.to_owned(), code.to_owned());
        }
    }
    let mut fields = crate::own_fields::read(records).await?;
    for org in fields.keys() {
        lists.entry(org.clone()).or_default();
    }
    let defs = lists
        .into_iter()
        .map(|(org, own)| {
            let fields = fields.remove(&org).unwrap_or_default();
            let def = records
                .def
                .for_org(&own, &fields, money.get(&org).map(String::as_str));
            (org, Arc::new(def))
        })
        .collect();
    *records
        .org_defs
        .write()
        .unwrap_or_else(PoisonError::into_inner) = defs;
    Ok(())
}

/// [`load`] every minute, and the other portals' definitions with it.
pub(crate) async fn watch(records: Records) {
    let mut every = tokio::time::interval(Duration::from_secs(60));
    loop {
        every.tick().await;
        if let Err(e) = load(&records).await {
            tracing::warn!(error = %e, "reading the organizations' lists failed");
        }
        if let Err(e) = crate::definitions::load(&records).await {
            tracing::warn!(error = %e, "reading the other portals' definitions failed");
        }
    }
}

/// What the session tells the web app about an organization: the lists it changed and its currency; null when it
/// uses everything as defined.
pub fn for_session(records: &Records, org: &str) -> Value {
    let def = records.def_for(org);
    if Arc::ptr_eq(&def, &records.def) {
        return Value::Null;
    }
    let mut lists = Map::new();
    for f in def.modules.iter().flat_map(|m| &m.fields) {
        if let Some(id) = &f.option_list
            && !lists.contains_key(id)
        {
            lists.insert(id.clone(), json!(f.options[f.own_options..]));
        }
    }
    json!({ "lists": lists, "currency": records.currency(org), "fields": crate::own_fields::for_session(&def) })
}

/// Records of `org` per value of one field (per item when it is a list), deleted ones included.
pub(crate) async fn field_usage(
    records: &Records,
    org: &str,
    module: &str,
    field: &str,
    is_list: bool,
) -> ApiResult<HashMap<String, i64>> {
    let path = format!("$values.{field}");
    let mut p = vec![doc! { "$match": { "orgId": org, &path[1..]: { "$nin": [Bson::Null, ""] } } }];
    if is_list {
        p.push(doc! { "$unwind": &path });
    }
    p.push(doc! { "$group": { "_id": &path, "n": { "$sum": 1_i64 } } });
    let rows: Vec<Document> = records
        .coll(module)
        .aggregate(p)
        .await?
        .try_collect()
        .await?;
    let count = |r: &Document| Some((r.get_str("_id").ok()?.to_owned(), r.get_i64("n").ok()?));
    Ok(rows.iter().filter_map(count).collect())
}

/// Records of `org` per option of `list`, deleted ones included (they can be restored).
async fn usage(records: &Records, org: &str, list: &str) -> ApiResult<HashMap<String, i64>> {
    let mut out: HashMap<String, i64> = HashMap::new();
    for m in &records.def.modules {
        for f in m
            .fields
            .iter()
            .filter(|f| f.option_list.as_deref() == Some(list))
        {
            for (v, n) in field_usage(records, org, &m.id, &f.key, f.kind.is_list()).await? {
                *out.entry(v).or_default() += n;
            }
        }
    }
    Ok(out)
}

async fn stored(records: &Records, org: &str, list: &str) -> ApiResult<Option<Saved>> {
    Ok(records
        .db
        .collection::<Document>(LISTS)
        .find_one(doc! { "_id": key(org, list) })
        .await?
        .as_ref()
        .map(saved))
}

fn key(org: &str, list: &str) -> String {
    format!("{org}|{list}")
}

/// One list for its editor: every option with how many records use it and whether it comes with the portal.
async fn view(records: &Records, org: &str, list: &OptionList) -> ApiResult<Value> {
    let own = stored(records, org, &list.id).await?.unwrap_or_default();
    let used = usage(records, org, &list.id).await?;
    let options: Vec<Value> = merged(list, &own.options)
        .iter()
        .map(|o| {
            json!({ "value": o.value, "label": o.label, "hidden": o.hidden,
                "builtIn": list.options.iter().any(|x| x.value == o.value),
                "used": used.get(&o.value).copied().unwrap_or(0) })
        })
        .collect();
    let fields: Vec<Value> = records
        .def
        .modules
        .iter()
        .flat_map(|m| m.fields.iter().map(move |f| (m, f)))
        .filter(|(_, f)| f.option_list.as_deref() == Some(&list.id))
        .map(|(m, f)| json!({ "module": m.name, "field": f.label }))
        .collect();
    Ok(
        json!({ "id": list.id, "name": list.name, "description": list.description, "options": options, "fields": fields,
        "version": own.version, "updatedAt": (!own.saved_at.is_empty()).then_some(own.saved_at), "updatedBy": (!own.by.is_empty()).then_some(own.by) }),
    )
}

/// Every list of the portal as `org` has it.
pub async fn all(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let mut out = Vec::new();
    for l in &records.def.option_lists {
        out.push(view(records, org, l).await?);
    }
    Ok(out)
}

/// One save of a list: what it becomes, over which version, and whether the other portals are told.
struct Change<'a> {
    list: &'a str,
    options: &'a [FieldOption],
    version: i64,
    at: &'a str,
    share: bool,
}

async fn write(
    records: &Records,
    org: &str,
    change: &Change<'_>,
    actor: &Actor,
) -> ApiResult<bool> {
    let &Change {
        list,
        options,
        version,
        at,
        share,
    } = change;
    let set = doc! {
        "org": org, "list": list, "options": bson::to_bson(options).map_err(|e| ApiError::internal(&e))?,
        "version": version + 1, "savedAt": at, "by": &actor.email,
    };
    let coll = records.db.collection::<Document>(LISTS);
    let id = key(org, list);
    let mut tx = records.begin().await?;
    let done = if version == 0 {
        let row = {
            let mut d = doc! { "_id": &id };
            d.extend(set);
            d
        };
        let res = match tx.as_mut() {
            Some(s) => coll.insert_one(row).session(s).await,
            None => coll.insert_one(row).await,
        };
        match res {
            Ok(_) => true,
            Err(e) if crate::tenancy::is_duplicate(&e) => false,
            Err(e) => return Err(e.into()),
        }
    } else {
        let update = coll.update_one(
            doc! { "_id": &id, "version": version },
            doc! { "$set": set },
        );
        match tx.as_mut() {
            Some(s) => update.session(s).await?,
            None => update.await?,
        }
        .matched_count
            == 1
    };
    if !done {
        return Ok(false); // dropping the session aborts the transaction
    }
    if share && records.events {
        let name = records
            .def
            .option_list(list)
            .map_or(list, |l| l.name.as_str());
        let ev = Envelope::new(
            &format!("{}.option-lists.updated", records.def.id),
            &records.def.id,
            org,
            &actor.email,
            actor.hops,
            json!({ "title": name, "list": list, "options": options, "savedAt": at }),
        )
        .outbox_doc();
        let outbox = records.db.collection::<Document>(OUTBOX);
        match tx.as_mut() {
            Some(s) => outbox.insert_one(ev).session(s).await?,
            None => outbox.insert_one(ev).await?,
        };
    }
    records.commit(tx).await?;
    load(records).await?;
    Ok(true)
}

pub(crate) fn now() -> String {
    stamp(DateTime::now())
}

/// Saves a list of `org`. `version`: the one that was read (0 when the organization never changed it).
pub async fn save(
    records: &Records,
    org: &str,
    list_id: &str,
    input: &[OptionInput],
    version: i64,
    actor: &Actor,
) -> ApiResult<Value> {
    let list = records
        .def
        .option_list(list_id)
        .ok_or_else(|| ApiError::not_found("No such list."))?;
    let options = clean(list, input).map_err(ApiError::invalid)?;
    let before = stored(records, org, list_id).await?.unwrap_or_default();
    if before.version == version {
        let gone: Vec<&FieldOption> = before
            .options
            .iter()
            .filter(|o| !options.iter().any(|x| x.value == o.value))
            .collect();
        if !gone.is_empty() {
            let used = usage(records, org, list_id).await?;
            if let Some((o, n)) = gone.iter().find_map(|o| used.get(&o.value).map(|n| (o, n))) {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    format!(
                        "{n} {} \"{}\": hide it instead of removing it.",
                        if *n == 1 {
                            "record uses"
                        } else {
                            "records use"
                        },
                        o.label
                    ),
                ));
            }
        }
    }
    let saved = before.version == version
        && write(
            records,
            org,
            &Change {
                list: list_id,
                options: &options,
                version,
                at: &now(),
                share: true,
            },
            actor,
        )
        .await?;
    let current = view(records, org, list).await?;
    if saved {
        Ok(current)
    } else {
        Err(ApiError::conflict(current))
    }
}

/// `<portal>.option-lists.updated` of another portal: this portal's list of the same id becomes the same one. An
/// option that went there but is used here stays, hidden.
pub(crate) async fn apply_list(records: &Records, ev: &Envelope) -> Result<(), String> {
    let text = |k: &str| ev.data.get(k).and_then(Value::as_str).unwrap_or_default();
    let Some(list) = records.def.option_list(text("list")) else {
        return Ok(());
    };
    let input: Vec<OptionInput> =
        serde_json::from_value(ev.data.get("options").cloned().unwrap_or_default())
            .map_err(|e| format!("bad options: {e}"))?;
    let fail = |e: ApiError| e.message;
    let at = text("savedAt");
    for _ in 0..3 {
        let before = stored(records, &ev.org_id, &list.id)
            .await
            .map_err(fail)?
            .unwrap_or_default();
        if before.saved_at.as_str() >= at {
            return Ok(());
        }
        let mut options = input.clone();
        for o in &list.options {
            if !options.iter().any(|x| x.value.as_ref() == Some(&o.value)) {
                options.push(OptionInput {
                    value: Some(o.value.clone()),
                    label: o.label.clone(),
                    hidden: false,
                });
            }
        }
        let used = usage(records, &ev.org_id, &list.id).await.map_err(fail)?;
        for o in &before.options {
            if used.contains_key(&o.value)
                && !options.iter().any(|x| x.value.as_ref() == Some(&o.value))
            {
                options.push(OptionInput {
                    value: Some(o.value.clone()),
                    label: o.label.clone(),
                    hidden: true,
                });
            }
        }
        let options = match clean(list, &options) {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!(list = %list.id, from = %ev.source, errors = ?e, "another portal's list does not fit");
                return Ok(());
            }
        };
        let actor = Actor::person(&ev.actor);
        if write(
            records,
            &ev.org_id,
            &Change {
                list: &list.id,
                options: &options,
                version: before.version,
                at,
                share: false,
            },
            &actor,
        )
        .await
        .map_err(fail)?
        {
            return Ok(());
        }
    }
    Err(format!("the list {} keeps changing", list.id))
}

/// `admin.app-settings.*`: the organization's currency, for every money field of this portal.
pub(crate) async fn apply_settings(records: &Records, ev: &Envelope) -> Result<(), String> {
    let code = ev
        .data
        .pointer("/values/currency")
        .and_then(Value::as_str)
        .filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()));
    let Some(code) = code.filter(|_| !ev.org_id.is_empty()) else {
        return Ok(());
    };
    records
        .db
        .collection::<Document>(SETTINGS)
        .update_one(
            doc! { "_id": &ev.org_id, "$or": [{ "at": { "$lt": &ev.occurred_at } }, { "at": Bson::Null }] },
            doc! { "$set": { "currency": code, "at": &ev.occurred_at } },
        )
        .upsert(true)
        .await
        .map(|_| ())
        .or_else(|e| if crate::tenancy::is_duplicate(&e) { Ok(()) } else { Err(e.to_string()) })?;
    load(records).await.map_err(|e| e.to_string())
}

/// What a portal sends when it starts and wants to know what it missed.
pub const SNAPSHOT_REQUEST: &str = "platform.snapshot.requested";

/// The Admin portal's answer to [`SNAPSHOT_REQUEST`]: the app settings of every organization with a currency of its
/// own. A version of the settings always travels under the same event id, so a portal that has seen it skips it.
pub async fn send_settings(records: &Records) -> Result<(), String> {
    let fail = |e: mongodb::error::Error| e.to_string();
    let mut rows = records
        .coll("app-settings")
        .find(doc! { "deletedAt": Bson::Null, "values.key": "default", "values.currency": { "$nin": [Bson::Null, DEFAULT_CURRENCY] } })
        .await
        .map_err(fail)?;
    let outbox = records.db.collection::<Document>(OUTBOX);
    while let Some(row) = rows.try_next().await.map_err(fail)? {
        let view = RecordView::from_doc(&row);
        let mut ev = Envelope::new(
            "admin.app-settings.snapshot",
            &records.def.id,
            row.get_str("orgId").unwrap_or_default(),
            "",
            0,
            json!({ "id": view.id, "title": "App settings", "values": { "currency": view.values.get("currency") } }),
        );
        ev.id = format!("app-settings-{}-{}", view.id, view.version);
        if let Ok(at) = row.get_datetime("updatedAt") {
            ev.occurred_at = stamp(*at);
        }
        match outbox.insert_one(ev.outbox_doc()).await {
            Err(e) if !crate::tenancy::is_duplicate(&e) => return Err(fail(e)),
            _ => {}
        }
    }
    Ok(())
}

// HTTP routes

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/lists", get(list))
        .route("/o/{org}/lists/{list}", put(update))
}

/// The signed-in owner or admin of the organization.
pub(crate) async fn manager(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, access) = s.org(headers, org).await?;
    if limited(&user, &access) {
        return Err(ApiError::forbidden(
            "Only owners and admins of the organization change its lists and fields.",
        ));
    }
    Ok(user.email)
}

/// `GET /api/o/:org/lists`
async fn list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&s, &headers, &org).await?;
    Ok(Json(json!({ "items": all(&s.records, &org).await? })))
}

#[derive(Deserialize)]
struct ListBody {
    options: Vec<OptionInput>,
    #[serde(default)]
    version: i64,
}

/// `PUT /api/o/:org/lists/:list` `{ options: [{ value?, label, hidden? }], version }`
async fn update(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, list)): Path<(String, String)>,
    Json(body): Json<ListBody>,
) -> ApiResult<Json<Value>> {
    let email = manager(&s, &headers, &org).await?;
    let actor = Actor::person(&email);
    Ok(Json(
        save(&s.records, &org, &list, &body.options, body.version, &actor).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> OptionList {
        serde_json::from_value(json!({ "id": "sources", "name": "Sources", "description": "d",
            "options": [{ "value": "website", "label": "Website" }, { "value": "other", "label": "Other" }] }))
        .unwrap()
    }

    fn input(v: Value) -> Vec<OptionInput> {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn gives_new_options_a_code_of_their_own() {
        let out = clean(
            &list(),
            &input(json!([
                { "label": "  Trade   fair " }, { "label": "Other", "value": "other" },
                { "label": "Website visit", "value": "website", "hidden": true },
                { "label": "वेबसाइट" }, { "label": "Trade, fair" }, { "label": "Option" }, { "label": "Website" },
            ])),
        )
        .unwrap();
        let codes: Vec<&str> = out.iter().map(|o| o.value.as_str()).collect();
        assert_eq!(
            codes,
            [
                "trade-fair",
                "other",
                "website",
                "option-2",
                "trade-fair-2",
                "option-3",
                "website-2"
            ]
        );
        assert_eq!(out[0].label, "Trade fair");
        assert!(out[2].hidden);
        let long = "a very long name of an option that goes on and on";
        assert!(value_ok(&slug(long)) && slug(long).len() <= VALUE_MAX);
    }

    #[test]
    fn refuses_broken_lists() {
        let base = json!([{ "label": "Website", "value": "website" }, { "label": "Other", "value": "other" }]);
        let with = |extra: Value| {
            let mut v = base.clone();
            v.as_array_mut().unwrap().push(extra);
            clean(&list(), &input(v)).unwrap_err()
        };
        assert_eq!(
            with(json!({ "label": " " }))["options.2"],
            "Give it a name."
        );
        assert!(with(json!({ "label": "x".repeat(61) }))["options.2"].contains("60"));
        assert!(with(json!({ "label": "OTHER" }))["options.2"].contains("already"));
        assert!(with(json!({ "label": "B", "value": "B b" }))["options.2"].contains("a-z"));
        assert!(with(json!({ "label": "B", "value": "other" }))["options.2"].contains("twice"));
        let one = clean(
            &list(),
            &input(json!([{ "label": "Other", "value": "other" }])),
        );
        assert!(one.unwrap_err()["options"].contains("\"Website\" comes with the portal"));
        let none = clean(
            &list(),
            &input(
                json!([{ "label": "W", "value": "website", "hidden": true }, { "label": "O", "value": "other", "hidden": true }]),
            ),
        );
        assert_eq!(none.unwrap_err()["options"], "Show at least one option.");
        let many: Vec<Value> = (0..=OPTIONS_MAX)
            .map(|i| json!({ "label": format!("n{i}") }))
            .collect();
        assert!(clean(&list(), &input(json!(many))).unwrap_err()["options"].contains("100"));
    }

    #[test]
    fn adds_options_of_a_later_release() {
        let own = [FieldOption {
            value: "other".into(),
            label: "Else".into(),
            hidden: false,
        }];
        let out = merged(&list(), &own);
        assert_eq!(
            (out[0].label.as_str(), out[1].value.as_str(), out.len()),
            ("Else", "website", 2)
        );
    }
}
