//! What the API can do, in one place. [`ENDPOINTS`] is read by the router of the key API (`api.rs`), by the docs page,
//! by the endpoint tests and by the MCP tools, so a path, its scope and its description cannot drift apart. The events
//! and the data model come from what the portals say they are made of.

use crate::common::short;
use crate::records::Act;
use portal_engine::definitions::{Book, ModuleInfo};
use serde_json::{Value, json};

/// Where the key API sits.
pub const BASE: &str = "/api/v1";
/// The calls every portal answers for a signed-in person (the engine's own API).
const PORTAL_API: &str = include_str!("portal_api.json");
/// What can happen to a record.
pub const ACTIONS: [(&str, &str); 4] = [
    ("created", "created"),
    ("updated", "changed"),
    ("deleted", "deleted"),
    ("restored", "brought back"),
];
/// The longest event name a webhook can hold.
const EVENT_MAX: usize = 40;

/// The scopes a new key may carry, with what each one opens.
pub const SCOPES: [(&str, &str, &str); 4] = [
    (
        "read",
        "Read",
        "See the portals, their modules, fields and events.",
    ),
    (
        "write",
        "Send events",
        "Send events in from another app; workflows can start on them.",
    ),
    (
        "events",
        "Event feed",
        "Read what changed in the portals, record by record.",
    ),
    (
        "webhooks",
        "Webhooks",
        "List, make, change and test webhooks, and see their deliveries.",
    ),
];

/// What a key may do with the records of a portal, chosen portal by portal next to its scopes.
const RECORDS_READ: &str = "records:read";
const RECORDS_WRITE: &str = "records:write";
pub const RECORD_SCOPES: [(&str, &str, &str); 2] = [
    (
        RECORDS_READ,
        "Read",
        "List and read the records of a portal. Chosen for each portal.",
    ),
    (
        RECORDS_WRITE,
        "Read and change",
        "Also make and change records there. Nothing can be deleted.",
    ),
];

/// Every error the key API answers with.
pub const ERRORS: [(u16, &str, &str); 13] = [
    (
        400,
        "bad_request",
        "The body is not JSON, or a value has the wrong form.",
    ),
    (401, "missing_key", "No key was sent."),
    (
        401,
        "invalid_key",
        "The key is unknown, revoked or expired, or its organization is closed.",
    ),
    (
        403,
        "client_blocked",
        "The API client of the key is suspended or revoked.",
    ),
    (
        403,
        "insufficient_scope",
        "The key, or its client, does not have the scope this call needs.",
    ),
    (
        403,
        "not_allowed",
        "The portal does not allow this with its records: the module is closed to apps, or the person the key works for may not do it.",
    ),
    (404, "not_found", "There is nothing at this address."),
    (
        405,
        "method_not_allowed",
        "The address exists, but not with this method.",
    ),
    (
        409,
        "conflict",
        "It was changed a moment ago. Read it again and retry.",
    ),
    (
        422,
        "invalid",
        "Some values are wrong; \"fields\" names them.",
    ),
    (
        429,
        "rate_limited",
        "Too many calls in a minute. Wait for the seconds in the retry-after header.",
    ),
    (
        500,
        "internal",
        "Something went wrong here. Try again later.",
    ),
    (
        503,
        "unavailable",
        "The portal of the records cannot answer now. Try again in a minute.",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    Index,
    Whoami,
    Portals,
    Modules,
    EventTypes,
    Events,
    SendEvent,
    Webhooks,
    CreateWebhook,
    UpdateWebhook,
    DeleteWebhook,
    TestWebhook,
    Deliveries,
    RetryDelivery,
    Records(Act),
}

/// Where a parameter goes: path, query or body.
pub struct Param {
    pub name: &'static str,
    pub place: &'static str,
    pub required: bool,
    pub about: &'static str,
    pub example: &'static str,
}

pub struct Endpoint {
    pub run: Run,
    pub id: &'static str,
    pub group: &'static str,
    pub method: &'static str,
    /// Below [`BASE`], with `{name}` for a part that varies.
    pub path: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    /// The scope it needs; none: any working key. [`Run::Index`] needs no key at all.
    pub scope: Option<&'static str>,
    pub params: &'static [Param],
    pub sample: &'static str,
}

impl Endpoint {
    /// Changes nothing, so a test may run it at any time. Records need a key that was allowed them; a test has none.
    pub fn safe(&self) -> bool {
        self.method == "GET" && !matches!(self.run, Run::Records(_))
    }

    pub fn full_path(&self) -> String {
        format!("{BASE}{}", self.path)
    }
}

const fn path(name: &'static str, about: &'static str) -> Param {
    Param {
        name,
        place: "path",
        required: true,
        about,
        example: "",
    }
}

const fn query(name: &'static str, about: &'static str) -> Param {
    Param {
        name,
        place: "query",
        required: false,
        about,
        example: "",
    }
}

const fn body(
    name: &'static str,
    required: bool,
    about: &'static str,
    example: &'static str,
) -> Param {
    Param {
        name,
        place: "body",
        required,
        about,
        example,
    }
}

const PORTAL: Param = Param {
    name: "portal",
    place: "path",
    required: true,
    about: "The id of a portal.",
    example: "crm",
};
const MODULE: Param = Param {
    name: "module",
    place: "path",
    required: true,
    about: "The id of a module of that portal.",
    example: "deals",
};

const RECORD: &str = r#"{ "id": "77aa…", "values": { "name": "New office", "stage": "won" }, "version": 4, "createdAt": "2026-12-19T09:30:00Z", "updatedAt": "2026-12-20T08:00:00Z" }"#;

const HOOK: &str = r#"{
  "id": "4f1c…", "name": "Order sync", "url": "https://api.example.com/hooks", "events": ["crm.deals.*"],
  "status": "active", "failures": 0, "lastSuccessAt": "2026-12-19T09:30:00Z", "lastError": null, "secretHint": "•••• x7Qa"
}"#;

pub const ENDPOINTS: &[Endpoint] = &[
    Endpoint {
        run: Run::Index,
        id: "index",
        group: "Start",
        method: "GET",
        path: "",
        title: "Index",
        about: "Everything the API answers, with the scope each call needs. Open: no key needed.",
        scope: None,
        params: &[],
        sample: r#"{ "name": "DashApp API", "version": "v1", "endpoints": [{ "method": "GET", "path": "/api/v1/whoami", "title": "Check a key", "scope": null }] }"#,
    },
    Endpoint {
        run: Run::Whoami,
        id: "whoami",
        group: "Start",
        method: "GET",
        path: "/whoami",
        title: "Check a key",
        about: "The organization of the key, its name and what it may do. Any working key may call it.",
        scope: None,
        params: &[],
        sample: r#"{
  "organization": { "slug": "acme", "name": "Acme Corp" },
  "key": { "id": "9b2e…", "name": "CI key", "prefix": "dk_live_3f", "scopes": ["read"], "expiresOn": null, "client": "Billing sync" }
}"#,
    },
    Endpoint {
        run: Run::Portals,
        id: "portals",
        group: "Data model",
        method: "GET",
        path: "/portals",
        title: "List the portals",
        about: "The portals and how many modules each one has.",
        scope: Some("read"),
        params: &[],
        sample: r#"{ "items": [{ "id": "crm", "name": "CRM", "modules": 12 }] }"#,
    },
    Endpoint {
        run: Run::Modules,
        id: "modules",
        group: "Data model",
        method: "GET",
        path: "/portals/{portal}/modules",
        title: "Modules and fields of a portal",
        about: "Every module with its fields and their types: what the values of an event look like. Private fields are left out, and never sent.",
        scope: Some("read"),
        params: &[PORTAL],
        sample: r#"{ "portal": "crm", "items": [{ "id": "deals", "name": "Deals", "titleField": "title", "fields": [{ "key": "title", "label": "Title", "type": "text" }] }] }"#,
    },
    Endpoint {
        run: Run::Records(Act::List),
        id: "list-records",
        group: "Records with a key",
        method: "GET",
        path: "/records/{portal}/{module}",
        title: "List records",
        about: "Records of a module, page by page. The key must be allowed to read this portal. It sees what the person who allowed it sees there, without private fields. Add f.stage=won to the address for only those with that value, in a field that can be filtered. Deleted records are left out.",
        scope: Some(RECORDS_READ),
        params: &[
            PORTAL,
            MODULE,
            query("q", "Words to search for."),
            query("page", "From 1."),
            query("pageSize", "10, 25, 50 or 100; 25 when left out."),
            query("sort", "A field, createdAt or updatedAt."),
            query("dir", "asc or desc."),
        ],
        sample: r#"{
  "items": [{ "id": "77aa…", "values": { "name": "New office", "stage": "new" }, "version": 3, "createdAt": "2026-12-19T09:30:00Z", "updatedAt": "2026-12-20T08:00:00Z" }],
  "total": 1, "page": 1, "pageSize": 25
}"#,
    },
    Endpoint {
        run: Run::Records(Act::Read),
        id: "read-record",
        group: "Records with a key",
        method: "GET",
        path: "/records/{portal}/{module}/{id}",
        title: "Read a record",
        about: "One record with its version, which a change needs.",
        scope: Some(RECORDS_READ),
        params: &[PORTAL, MODULE, path("id", "The id of the record.")],
        sample: RECORD,
    },
    Endpoint {
        run: Run::Records(Act::Create),
        id: "create-record",
        group: "Records with a key",
        method: "POST",
        path: "/records/{portal}/{module}",
        title: "Make a record",
        about: "The portal checks it as it checks its own form, and it counts as made by the person who allowed the key. With a reference, sending it again makes no second record: the answer is the one that is there, with \"repeated\": true. Send the next try after the last one was answered.",
        scope: Some(RECORDS_WRITE),
        params: &[
            PORTAL,
            MODULE,
            body(
                "values",
                true,
                "The fields of the module, as a JSON object.",
                r#"{ "name": "New office", "company": "Acme", "value": 120000 }"#,
            ),
            body("reference", false, "Your own id of it.", "order-1042"),
        ],
        sample: r#"{ "id": "77aa…", "values": { "name": "New office", "stage": "new" }, "version": 1, "createdAt": "2026-12-19T09:30:00Z", "updatedAt": "2026-12-19T09:30:00Z", "repeated": false }"#,
    },
    Endpoint {
        run: Run::Records(Act::Update),
        id: "update-record",
        group: "Records with a key",
        method: "POST",
        path: "/records/{portal}/{module}/{id}",
        title: "Change a record",
        about: "Send only the fields that change; null empties one. When somebody changed the record since you read it, the answer is 409: read it again.",
        scope: Some(RECORDS_WRITE),
        params: &[
            PORTAL,
            MODULE,
            path("id", "The id of the record."),
            body(
                "values",
                true,
                "The fields that change, as a JSON object.",
                r#"{ "stage": "won" }"#,
            ),
            body("version", true, "The version you read.", "3"),
        ],
        sample: RECORD,
    },
    Endpoint {
        run: Run::EventTypes,
        id: "event-types",
        group: "Events",
        method: "GET",
        path: "/event-types",
        title: "List the events",
        about: "Every event a webhook or the feed can carry.",
        scope: Some("read"),
        params: &[query("portal", "Only those of one portal, such as crm.")],
        sample: r#"{ "items": [{ "type": "crm.deals.created", "label": "Deal created", "portal": "crm", "module": "deals" }] }"#,
    },
    Endpoint {
        run: Run::Events,
        id: "events",
        group: "Events",
        method: "GET",
        path: "/events",
        title: "Read what changed",
        about: "What happened in the portals, oldest first, for the last 7 days. Keep \"next\" and send it as \"after\" to go on from there. Events are kept from the day the organization has a key with this scope.",
        scope: Some("events"),
        params: &[
            query(
                "after",
                "The \"next\" of the last answer. Empty: from the oldest.",
            ),
            query(
                "type",
                "Only these, such as crm.deals.created or crm.deals.*",
            ),
            query("limit", "1 to 100 events; 50 when left out."),
        ],
        sample: r#"{
  "items": [{
    "id": "5f0c…", "type": "crm.deals.created", "organization": "acme", "occurredAt": "2026-12-19T09:30:00Z",
    "actor": "asha@acme.com", "data": { "id": "77aa…", "title": "New office", "values": { "stage": "new" }, "changed": ["stage"] }
  }],
  "next": "1797672600000-5f0c", "more": false
}"#,
    },
    Endpoint {
        run: Run::SendEvent,
        id: "send-event",
        group: "Events",
        method: "POST",
        path: "/incoming-events",
        title: "Send an event in",
        about: "Keeps an event of your app under Incoming events, where a workflow can start on it. The same type and reference from one client is kept once, so sending again is safe.",
        scope: Some("write"),
        params: &[
            body("type", true, "What happened, in your words.", "order.paid"),
            body(
                "title",
                false,
                "A line people can read; the type when left out.",
                "Order 1042 was paid",
            ),
            body("reference", false, "Your own id of what happened.", "1042"),
            body(
                "data",
                false,
                "Anything else, as JSON (at most 10,000 characters).",
                r#"{ "total": 1200 }"#,
            ),
        ],
        sample: r#"{ "id": "c1d2…", "type": "order.paid", "reference": "1042", "repeated": false }"#,
    },
    Endpoint {
        run: Run::Webhooks,
        id: "webhooks",
        group: "Webhooks",
        method: "GET",
        path: "/webhooks",
        title: "List webhooks",
        about: "The webhooks of the organization and how they do. The secret is never shown.",
        scope: Some("webhooks"),
        params: &[],
        sample: r#"{ "items": [{ "id": "4f1c…", "name": "Order sync", "url": "https://api.example.com/hooks", "events": ["crm.deals.*"], "status": "active" }] }"#,
    },
    Endpoint {
        run: Run::CreateWebhook,
        id: "create-webhook",
        group: "Webhooks",
        method: "POST",
        path: "/webhooks",
        title: "Make a webhook",
        about: "Answers the signing secret once. Keep it: every delivery is signed with it.",
        scope: Some("webhooks"),
        params: &[
            body("name", true, "What the webhook is for.", "Order sync"),
            body(
                "url",
                true,
                "A public https address.",
                "https://api.example.com/hooks",
            ),
            body(
                "events",
                true,
                "Names from the event list, as a JSON list.",
                r#"["crm.deals.*"]"#,
            ),
        ],
        sample: r#"{ "webhook": { "id": "4f1c…", "name": "Order sync", "status": "active" }, "secret": "whsec_…" }"#,
    },
    Endpoint {
        run: Run::UpdateWebhook,
        id: "update-webhook",
        group: "Webhooks",
        method: "POST",
        path: "/webhooks/{id}",
        title: "Change a webhook",
        about: "Send only what changes. The status paused stops it, active starts it again.",
        scope: Some("webhooks"),
        params: &[
            path("id", "The id of the webhook."),
            body("name", false, "A new name.", ""),
            body("url", false, "A new https address.", ""),
            body("events", false, "The whole new list of events.", ""),
            body("status", false, "active or paused.", "paused"),
        ],
        sample: HOOK,
    },
    Endpoint {
        run: Run::DeleteWebhook,
        id: "delete-webhook",
        group: "Webhooks",
        method: "DELETE",
        path: "/webhooks/{id}",
        title: "Delete a webhook",
        about: "It gets nothing any more, and its secret is gone. Call it from a server: browsers on other sites may only read and post.",
        scope: Some("webhooks"),
        params: &[path("id", "The id of the webhook.")],
        sample: r#"{ "deleted": "4f1c…" }"#,
    },
    Endpoint {
        run: Run::TestWebhook,
        id: "test-webhook",
        group: "Webhooks",
        method: "POST",
        path: "/webhooks/{id}/test",
        title: "Send a test",
        about: "Sends one signed sample event now and answers what the address said. A test is not tried again.",
        scope: Some("webhooks"),
        params: &[path("id", "The id of the webhook.")],
        sample: r#"{ "ok": true, "delivery": "wd_91…", "statusCode": 200, "durationMs": 84, "error": null, "response": "ok" }"#,
    },
    Endpoint {
        run: Run::Deliveries,
        id: "deliveries",
        group: "Webhooks",
        method: "GET",
        path: "/webhook-deliveries",
        title: "List deliveries",
        about: "What was sent, newest first, 25 to a page.",
        scope: Some("webhooks"),
        params: &[
            query("webhook", "Only those of one webhook, by its id."),
            query("status", "pending, retrying, delivered or dead."),
            query("page", "From 1."),
        ],
        sample: r#"{ "items": [{ "id": "wd_91…", "event": "crm.deals.created", "status": "delivered", "attempts": 1, "statusCode": 200 }], "total": 1, "page": 1 }"#,
    },
    Endpoint {
        run: Run::RetryDelivery,
        id: "retry-delivery",
        group: "Webhooks",
        method: "POST",
        path: "/webhook-deliveries/{id}/retry",
        title: "Send a delivery again",
        about: "Only for one that was given up. It goes out again within seconds, with the same event id.",
        scope: Some("webhooks"),
        params: &[path("id", "The id of the delivery.")],
        sample: r#"{ "id": "wd_91…", "status": "pending" }"#,
    },
];

/// What a path and method lead to.
#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    /// The endpoint (its place in [`ENDPOINTS`]) and the varying parts of its path, by name.
    To(usize, Vec<(String, String)>),
    WrongMethod,
    Nowhere,
}

fn fits(pattern: &str, given: &str) -> Option<Vec<(String, String)>> {
    let (want, have): (Vec<&str>, Vec<&str>) =
        (pattern.split('/').collect(), given.split('/').collect());
    if want.len() != have.len() {
        return None;
    }
    let mut found = Vec::new();
    for (w, h) in want.iter().zip(&have) {
        if let Some(name) = w.strip_prefix('{').and_then(|w| w.strip_suffix('}')) {
            if h.is_empty() {
                return None;
            }
            found.push((name.to_owned(), (*h).to_owned()));
        } else if w != h {
            return None;
        }
    }
    Some(found)
}

/// Finds the endpoint of a path below [`BASE`].
pub fn route(method: &str, given: &str) -> Route {
    let given = given.trim_end_matches('/');
    let mut seen = false;
    for (i, e) in ENDPOINTS.iter().enumerate() {
        if let Some(parts) = fits(e.path, given) {
            if e.method == method {
                return Route::To(i, parts);
            }
            seen = true;
        }
    }
    if seen {
        Route::WrongMethod
    } else {
        Route::Nowhere
    }
}

pub fn by_id(id: &str) -> Option<&'static Endpoint> {
    ENDPOINTS.iter().find(|e| e.id == id)
}

fn listed(scopes: &[(&str, &str, &str)]) -> Value {
    let one = |(id, label, about): &(&str, &str, &str)| json!({ "id": id, "label": label, "about": about });
    json!(scopes.iter().map(one).collect::<Vec<_>>())
}

/// The scopes as the docs and forms show them.
pub fn scopes() -> Value {
    listed(&SCOPES)
}

pub fn record_scopes() -> Value {
    listed(&RECORD_SCOPES)
}

pub fn errors() -> Value {
    let one = |(status, code, about): &(u16, &str, &str)| json!({ "status": status, "code": code, "about": about });
    json!(ERRORS.iter().map(one).collect::<Vec<_>>())
}

/// The short list the index answers.
pub fn index() -> Value {
    let one = |e: &Endpoint| json!({ "method": e.method, "path": e.full_path(), "title": e.title, "scope": e.scope });
    json!({
        "name": "DashApp API", "version": "v1",
        "endpoints": ENDPOINTS.iter().map(one).collect::<Vec<_>>(), "errors": errors(), "scopes": scopes(),
        "recordScopes": record_scopes(),
    })
}

/// Every endpoint in full: the key API's, then those of every portal.
pub fn reference() -> Vec<Value> {
    let param = |p: &Param| json!({ "name": p.name, "where": p.place, "required": p.required, "description": p.about, "example": p.example });
    let mut all: Vec<Value> = ENDPOINTS
        .iter()
        .map(|e| {
            json!({
                "id": e.id, "group": e.group, "method": e.method, "path": e.full_path(), "title": e.title,
                "description": e.about, "auth": if e.run == Run::Index { "none" } else { "key" }, "scope": e.scope,
                "params": e.params.iter().map(param).collect::<Vec<_>>(), "sampleResponse": e.sample,
                "tryable": true, "safe": e.safe(),
            })
        })
        .collect();
    let portal: Vec<Value> = serde_json::from_str(PORTAL_API).unwrap_or_default();
    all.extend(portal);
    all
}

/// Is this a module whose events may leave its portal? Only ones the portal itself described, and no others' eyes.
fn open(portal: &str, module: &ModuleInfo) -> bool {
    portal != "developers" && !module.admin_only
}

/// A module of a portal that others may know of.
pub fn open_module<'a>(book: &'a Book, portal: &str, module: &str) -> Option<&'a ModuleInfo> {
    book.module(portal, module).filter(|m| open(portal, m))
}

/// The module an event name (`crm.deals.created`) belongs to, when that event may leave its portal.
pub fn event_module<'a>(book: &'a Book, kind: &str) -> Option<&'a ModuleInfo> {
    let parts: Vec<&str> = kind.split('.').collect();
    let [portal, module, action] = parts[..] else {
        return None;
    };
    ACTIONS.iter().find(|(a, _)| *a == action)?;
    open_module(book, portal, module)
}

/// Portals with their modules and the events of each.
pub fn events(book: &Book) -> Vec<Value> {
    let mut out = Vec::new();
    for p in &book.portals {
        let modules: Vec<Value> = p
            .modules
            .iter()
            .filter(|m| open(&p.id, m))
            .map(|m| {
                let events: Vec<Value> = ACTIONS
                    .iter()
                    .map(|(a, said)| (format!("{}.{}.{a}", p.id, m.id), said))
                    .filter(|(kind, _)| kind.len() <= EVENT_MAX)
                    .map(|(kind, said)| json!({ "type": kind, "label": format!("{} {said}", m.singular) }))
                    .collect();
                json!({ "id": m.id, "name": m.name, "all": format!("{}.{}.*", p.id, m.id), "events": events })
            })
            .collect();
        if !modules.is_empty() {
            out.push(json!({ "id": p.id, "name": p.name, "modules": modules }));
        }
    }
    out
}

/// One flat list, for the API and MCP.
pub fn event_types(book: &Book, only: Option<&str>) -> Vec<Value> {
    let mut out = Vec::new();
    for p in events(book) {
        if only.is_some_and(|o| p["id"] != o) {
            continue;
        }
        for m in p["modules"].as_array().into_iter().flatten() {
            for e in m["events"].as_array().into_iter().flatten() {
                out.push(json!({ "type": e["type"], "label": e["label"], "portal": p["id"], "module": m["id"] }));
            }
        }
    }
    out
}

/// The modules of a portal with the fields that may leave it.
pub fn modules(book: &Book, portal: &str) -> Option<Vec<Value>> {
    let p = book.portal(portal).filter(|p| p.id != "developers")?;
    let shown = p.modules.iter().filter(|m| !m.admin_only).map(|m| {
        let fields: Vec<Value> = m
            .fields
            .iter()
            .filter(|f| !f.private)
            .map(|f| {
                let options: Vec<&str> = f.options.iter().map(|o| o.value.as_str()).collect();
                let mut v = json!({ "key": f.key, "label": f.label, "type": f.kind });
                if !options.is_empty() {
                    v["options"] = json!(options);
                }
                v
            })
            .collect();
        json!({ "id": m.id, "name": m.name, "titleField": m.title_field, "fields": fields })
    });
    Some(shown.collect())
}

pub fn portals(book: &Book) -> Vec<Value> {
    let count = |p: &portal_engine::definitions::PortalInfo| {
        p.modules.iter().filter(|m| open(&p.id, m)).count()
    };
    book.portals
        .iter()
        .filter(|p| count(p) > 0)
        .map(|p| json!({ "id": p.id, "name": p.name, "modules": count(p) }))
        .collect()
}

/// Why a list of events cannot be chosen, if it cannot: each is a known event, or `<portal>.<module>.*`.
pub fn check_events(book: &Book, picked: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for e in picked.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        let known = match e.strip_suffix(".*") {
            Some(start) => event_module(book, &format!("{start}.created")).is_some(),
            None => event_module(book, e).is_some(),
        };
        if !known || e.len() > EVENT_MAX {
            return Err(format!("\"{}\" is not in the event list.", short(e, 60)));
        }
        if !out.iter().any(|o| o == e) {
            out.push(e.to_owned());
        }
    }
    // "All of a module" already holds its single events.
    let whole: Vec<String> = out
        .iter()
        .filter_map(|e| e.strip_suffix('*').map(str::to_owned))
        .collect();
    out.retain(|e| e.ends_with('*') || !whole.iter().any(|w| e.starts_with(w.as_str())));
    match out.len() {
        0 => Err("Choose at least one event.".into()),
        1..=30 => Ok(out),
        _ => Err("Choose at most 30 events, or all events of a module.".into()),
    }
}

/// Does `kind` fit one of the chosen events?
pub fn wanted(chosen: &[String], kind: &str) -> bool {
    chosen.iter().any(|c| match c.strip_suffix('*') {
        Some(start) => start.matches('.').count() == 2 && kind.starts_with(start),
        None => c == kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_endpoint_is_found_by_its_own_path_and_documented() {
        let mut ids = HashSet::new();
        for (i, e) in ENDPOINTS.iter().enumerate() {
            assert!(ids.insert(e.id), "{} twice", e.id);
            let given = e
                .path
                .replace("{portal}", "crm")
                .replace("{module}", "deals")
                .replace("{id}", "abc");
            match route(e.method, &given) {
                Route::To(found, parts) => {
                    assert_eq!(found, i, "{}", e.id);
                    let named = e.params.iter().filter(|p| p.place == "path").count();
                    assert_eq!(parts.len(), named, "{}", e.id);
                }
                other => panic!("{}: {other:?}", e.id),
            }
            assert!(serde_json::from_str::<Value>(e.sample).is_ok(), "{}", e.id);
            if let Some(s) = e.scope {
                let mut all = SCOPES.iter().chain(&RECORD_SCOPES);
                assert!(all.any(|(id, ..)| *id == s), "{}", e.id);
            }
        }
        assert_eq!(route("PUT", "/whoami"), Route::WrongMethod);
        assert_eq!(route("GET", "/nope"), Route::Nowhere);
        assert_eq!(route("GET", "/portals//modules"), Route::Nowhere);
        assert!(matches!(route("GET", "/"), Route::To(0, _)));
    }

    #[test]
    fn the_reference_holds_both_apis() {
        let all = reference();
        assert!(all.len() > ENDPOINTS.len() + 5);
        assert!(all.iter().any(|e| e["auth"] == "session"));
        for e in &all {
            for k in ["id", "group", "method", "path", "title", "description"] {
                assert!(e[k].as_str().is_some_and(|s| !s.is_empty()), "{e}");
            }
        }
    }

    #[test]
    fn chosen_events_match_whole_modules_or_one_name() {
        let chosen = [
            "crm.deals.*".to_owned(),
            "hr.people.created".into(),
            "*".into(),
        ];
        assert!(wanted(&chosen, "crm.deals.updated"));
        assert!(wanted(&chosen, "hr.people.created"));
        assert!(!wanted(&chosen, "hr.people.deleted"));
        assert!(!wanted(&chosen, "crm.deals-archive.created"));
    }
}
