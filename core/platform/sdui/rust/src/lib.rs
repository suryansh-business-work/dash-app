//! `dashapp-sdui`: the screens a DashApp server sends to its clients (the React web portal and the Kotlin
//! Multiplatform app), built with typed helpers and checked before they leave the server.
//!
//! A screen is a tree of [`Node`]s (a `type` plus properties), the initial values of its **state signals**
//! (`state`), and the actions that run when an **event signal** fires (`on`). The format is described in
//! `core/platform/sdui/README.md`; every renderer reads the same JSON.

mod check;
mod forms;
pub mod ui;

pub use check::{KNOWN_TYPES, check};
pub use forms::{entry, pairs};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The schema version these builders write. Clients render screens up to the version they know.
pub const SCHEMA_VERSION: u32 = 1;

/// Prefix of a value read from a state signal when an action runs.
pub fn signal(name: &str) -> Value {
    Value::String(format!("$signal:{name}"))
}

/// The payload of the event (or the request answer) that started the actions, or one key of it.
pub fn event(path: Option<&str>) -> Value {
    Value::String(path.map_or_else(|| "$event".to_owned(), |p| format!("$event.{p}")))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    pub schema: u32,
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub state: Map<String, Value>,
    pub root: Node,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub on: BTreeMap<String, Vec<Action>>,
}

impl Screen {
    pub fn new(id: &str, title: &str, root: Node) -> Self {
        Self {
            schema: SCHEMA_VERSION,
            id: id.into(),
            title: title.into(),
            state: Map::new(),
            root,
            on: BTreeMap::new(),
        }
    }

    /// Declares a state signal and its first value.
    #[must_use]
    pub fn state(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.state.insert(name.into(), value.into());
        self
    }

    /// Actions to run whenever the event signal `name` fires (`ticket.message`, `invoice.*`).
    #[must_use]
    pub fn on(mut self, name: &str, actions: Vec<Action>) -> Self {
        self.on.entry(name.into()).or_default().extend(actions);
        self
    }

    /// Declares a form named `name`: its fields with their first values, and the signals [`Action::send`] uses.
    #[must_use]
    pub fn form(self, name: &str, fields: &[(&str, Value)]) -> Self {
        let screen = self
            .state(&format!("{name}.busy"), false)
            .state(&format!("{name}.errors"), json!({}));
        fields.iter().fold(screen, |s, (key, first)| {
            s.state(&format!("{name}.{key}"), first.clone())
        })
    }

    pub fn json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// The screen as JSON, or what [`check`] found wrong with it.
    pub fn checked(&self) -> Result<Value, String> {
        let problems = check(self);
        if problems.is_empty() {
            Ok(self.json())
        } else {
            Err(format!(
                "screen {} is invalid: {}",
                self.id,
                problems.join("; ")
            ))
        }
    }
}

/// One component: `type` plus its properties (children included), as a JSON object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Node(pub Map<String, Value>);

impl Node {
    pub fn new(kind: &str) -> Self {
        let mut m = Map::new();
        m.insert("type".into(), Value::String(kind.into()));
        Self(m)
    }

    pub fn kind(&self) -> &str {
        self.0.get("type").and_then(Value::as_str).unwrap_or("")
    }

    /// Sets a property; `null` removes it.
    #[must_use]
    pub fn set(mut self, key: &str, value: impl Serialize) -> Self {
        match serde_json::to_value(value).unwrap_or(Value::Null) {
            Value::Null => {
                self.0.remove(key);
            }
            v => {
                self.0.insert(key.into(), v);
            }
        }
        self
    }

    /// Sets a property only when there is a value.
    #[must_use]
    pub fn maybe<T: Serialize>(self, key: &str, value: Option<T>) -> Self {
        match value {
            Some(v) => self.set(key, v),
            None => self,
        }
    }

    #[must_use]
    pub fn id(self, id: &str) -> Self {
        self.set("id", id)
    }

    #[must_use]
    pub fn child(mut self, node: Node) -> Self {
        let list = self
            .0
            .entry("children")
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(a) = list {
            a.push(Value::Object(node.0));
        }
        self
    }

    #[must_use]
    pub fn children(self, nodes: impl IntoIterator<Item = Node>) -> Self {
        nodes.into_iter().fold(self, Node::child)
    }

    /// Shows the node only while the condition holds (re-checked whenever its signals change).
    #[must_use]
    pub fn visible_when(self, c: Condition) -> Self {
        self.set("visibleWhen", c)
    }

    /// Actions for an interaction such as `onClick`.
    #[must_use]
    pub fn on(self, key: &str, actions: Vec<Action>) -> Self {
        self.set(key, actions)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// The child nodes (`children`) as nodes.
    pub fn child_nodes(&self) -> Vec<Node> {
        nodes_of(self.0.get("children"))
    }
}

pub(crate) fn nodes_of(v: Option<&Value>) -> Vec<Node> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|n| n.as_object().cloned().map(Node))
                .collect()
        })
        .unwrap_or_default()
}

/// What an interaction or an event signal does (see the README for each type).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Action {
    Navigate {
        route: String,
    },
    Back,
    Reload,
    Request {
        method: String,
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        busy: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        errors: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        into: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        on_success: Vec<Action>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        on_error: Vec<Action>,
    },
    Emit {
        signal: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Value>,
    },
    Set {
        signal: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Value>,
    },
    Toast {
        text: String,
        tone: String,
    },
    OpenUrl {
        url: String,
    },
    SwitchOrg {
        org: String,
    },
    Confirm {
        title: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
        confirm_label: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        then: Vec<Action>,
    },
}

impl Action {
    pub fn navigate(route: impl Into<String>) -> Self {
        Self::Navigate {
            route: route.into(),
        }
    }

    pub fn toast(text: impl Into<String>, tone: &str) -> Self {
        Self::Toast {
            text: text.into(),
            tone: tone.into(),
        }
    }

    pub fn emit(signal: &str, value: Option<Value>) -> Self {
        Self::Emit {
            signal: signal.into(),
            value,
        }
    }

    pub fn set(signal: &str, value: impl Into<Value>) -> Self {
        Self::Set {
            signal: signal.into(),
            value: Some(value.into()),
        }
    }

    /// A request with no extras; chain [`Action::with`] to add them.
    pub fn request(method: &str, url: impl Into<String>, body: Option<Value>) -> Self {
        Self::Request {
            method: method.into(),
            url: url.into(),
            body,
            busy: None,
            errors: None,
            into: None,
            on_success: Vec::new(),
            on_error: Vec::new(),
        }
    }

    /// A request of the form `form` (see [`Screen::form`]): it shows progress and field errors, and runs `then` when it worked.
    pub fn send(
        method: &str,
        url: impl Into<String>,
        body: Value,
        form: &str,
        then: Vec<Action>,
    ) -> Self {
        Self::request(method, url, Some(body)).with(
            &format!("{form}.busy"),
            Some(&format!("{form}.errors")),
            then,
        )
    }

    /// For a request: the busy and errors signals and what runs on success. Other actions are returned as they are.
    #[must_use]
    pub fn with(self, busy: &str, errors: Option<&str>, success: Vec<Action>) -> Self {
        match self {
            Self::Request {
                method,
                url,
                body,
                into,
                on_error,
                ..
            } => Self::Request {
                method,
                url,
                body,
                busy: Some(busy.into()),
                errors: errors.map(Into::into),
                into,
                on_success: success,
                on_error,
            },
            other => other,
        }
    }

    pub fn confirm(title: &str, text: &str, label: &str, then: Vec<Action>) -> Self {
        Self::Confirm {
            title: title.into(),
            text: text.into(),
            confirm_label: label.into(),
            then,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Navigate { .. } => "navigate",
            Self::Back => "back",
            Self::Reload => "reload",
            Self::Request { .. } => "request",
            Self::Emit { .. } => "emit",
            Self::Set { .. } => "set",
            Self::Toast { .. } => "toast",
            Self::OpenUrl { .. } => "openUrl",
            Self::SwitchOrg { .. } => "switchOrg",
            Self::Confirm { .. } => "confirm",
        }
    }
}

/// When a node shows or a button is enabled.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<String>,
    #[serde(default = "truthy", skip_serializing_if = "is_truthy")]
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all: Option<Vec<Condition>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub any: Option<Vec<Condition>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not: Option<Box<Condition>>,
}

fn truthy() -> String {
    "truthy".into()
}

fn is_truthy(op: &str) -> bool {
    op == "truthy"
}

impl Condition {
    fn on(signal: &str, op: &str, value: Option<Value>) -> Self {
        Self {
            signal: Some(signal.into()),
            op: op.into(),
            value,
            ..Self::default()
        }
    }

    pub fn eq(signal: &str, value: impl Into<Value>) -> Self {
        Self::on(signal, "eq", Some(value.into()))
    }

    pub fn ne(signal: &str, value: impl Into<Value>) -> Self {
        Self::on(signal, "ne", Some(value.into()))
    }

    pub fn truthy(signal: &str) -> Self {
        Self::on(signal, "truthy", None)
    }

    pub fn falsy(signal: &str) -> Self {
        Self::on(signal, "falsy", None)
    }

    pub fn not_empty(signal: &str) -> Self {
        Self::on(signal, "notEmpty", None)
    }

    pub fn all(list: Vec<Condition>) -> Self {
        Self {
            all: Some(list),
            ..Self::default()
        }
    }

    /// Every signal name the condition reads.
    pub fn signals(&self) -> Vec<String> {
        let mut out: Vec<String> = self.signal.iter().cloned().collect();
        for c in self.all.iter().chain(self.any.iter()).flatten() {
            out.extend(c.signals());
        }
        if let Some(n) = &self.not {
            out.extend(n.signals());
        }
        out
    }
}

/// One row of a list source's answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListItem {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meta: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<Badge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailing: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_click: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Badge {
    pub text: String,
    pub tone: String,
}

impl Badge {
    pub fn new(text: impl Into<String>, tone: &str) -> Self {
        Self {
            text: text.into(),
            tone: tone.into(),
        }
    }
}

/// A page of a list source: `{ items, total, page, pageSize }`.
pub fn list_page(items: Vec<ListItem>, total: u64, page: u64, page_size: u64) -> Value {
    json!({ "items": items, "total": total, "page": page, "pageSize": page_size })
}

/// Colour intents.
pub mod tone {
    pub const NEUTRAL: &str = "neutral";
    pub const ACCENT: &str = "accent";
    pub const INFO: &str = "info";
    pub const SUCCESS: &str = "success";
    pub const WARNING: &str = "warning";
    pub const ERROR: &str = "error";
}

#[cfg(test)]
mod tests;
