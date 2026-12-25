//! Checks a screen before it is sent, so a typo in a signal name or an unknown component never reaches a client.

use crate::{Action, Condition, Node, Screen, nodes_of};
use serde_json::Value;
use std::collections::HashSet;

/// Component types every DashApp renderer draws.
pub const KNOWN_TYPES: &[&str] = &[
    "column",
    "row",
    "grid",
    "card",
    "section",
    "text",
    "badge",
    "image",
    "qr",
    "kpi",
    "progress",
    "keyValue",
    "chart",
    "funnel",
    "timeline",
    "list",
    "textField",
    "select",
    "capture",
    "button",
    "tabs",
    "chat",
    "banner",
    "empty",
    "divider",
    "link",
];

/// Where a node keeps other nodes besides `children`.
const NODE_LISTS: &[&str] = &["children", "actions"];

/// Properties that hold actions.
const ACTION_KEYS: &[&str] = &["onClick"];

/// Bytes of the longest text of a `qr` node: more makes a code too fine for a phone's camera.
pub const QR_MAX: usize = 300;

/// Problems with the screen, empty when it is fine: unknown types, repeated ids, signals read or bound but never
/// declared in `state`, requests outside `/api/`, empty routes, and pictures and QR codes nobody could see or hear.
pub fn check(screen: &Screen) -> Vec<String> {
    let mut c = Checker {
        declared: screen.state.keys().cloned().collect(),
        ids: HashSet::new(),
        problems: Vec::new(),
    };
    c.node(&screen.root, "root");
    if screen.refresh.is_some_and(|s| !(5..=300).contains(&s)) {
        c.problems.push("`refresh` is 5 to 300 seconds".into());
    }
    for (name, actions) in &screen.on {
        if name.is_empty() {
            c.problems.push("an `on` entry has no signal name".into());
        }
        c.actions(actions, &format!("on.{name}"));
    }
    c.problems
}

struct Checker {
    declared: HashSet<String>,
    ids: HashSet<String>,
    problems: Vec<String>,
}

impl Checker {
    fn node(&mut self, n: &Node, at: &str) {
        let kind = n.kind().to_owned();
        let here = format!("{at}({kind})");
        if !KNOWN_TYPES.contains(&kind.as_str()) {
            self.problems
                .push(format!("{here}: unknown component type"));
        }
        if let Some(id) = n.get("id").and_then(Value::as_str)
            && !self.ids.insert(id.to_owned())
        {
            self.problems
                .push(format!("{here}: the id `{id}` is used twice"));
        }
        for key in ["bind", "busy", "errors"] {
            if let Some(name) = n.get(key).and_then(Value::as_str) {
                self.signal(name, &format!("{here}.{key}"));
            }
        }
        for holder in ["search", "send"] {
            if let Some(name) = n
                .get(holder)
                .and_then(|v| v.get("bind"))
                .and_then(Value::as_str)
            {
                self.signal(name, &format!("{here}.{holder}.bind"));
            }
        }
        if let Some(name) = n
            .get("send")
            .and_then(|v| v.get("busy"))
            .and_then(Value::as_str)
        {
            self.signal(name, &format!("{here}.send.busy"));
        }
        if let Some(filters) = n.get("filters").and_then(Value::as_array) {
            for f in filters {
                if let Some(name) = f.get("bind").and_then(Value::as_str) {
                    self.signal(name, &format!("{here}.filters"));
                }
            }
        }
        if let Some(params) = n.get("source").and_then(|s| s.get("params")) {
            self.refs(params, &format!("{here}.source"));
        }
        match kind.as_str() {
            "image" => self.image(n, &here),
            "qr" => self.qr(n, &here),
            _ => {}
        }
        for url in [
            n.get("url").filter(|_| kind != "image"),
            n.get("source").and_then(|s| s.get("url")),
            n.get("send").and_then(|s| s.get("url")),
        ]
        .into_iter()
        .flatten()
        {
            self.url(url.as_str().unwrap_or(""), &here);
        }
        for key in ["visibleWhen", "enabledWhen"] {
            if let Some(v) = n.get(key) {
                match serde_json::from_value::<Condition>(v.clone()) {
                    Ok(c) => {
                        for s in c.signals() {
                            self.signal(&s, &format!("{here}.{key}"));
                        }
                    }
                    Err(e) => self.problems.push(format!("{here}.{key}: {e}")),
                }
            }
        }
        for key in ACTION_KEYS {
            if let Some(v) = n.get(key) {
                match serde_json::from_value::<Vec<Action>>(v.clone()) {
                    Ok(list) => self.actions(&list, &format!("{here}.{key}")),
                    Err(e) => self.problems.push(format!("{here}.{key}: {e}")),
                }
            }
        }
        for key in NODE_LISTS {
            for (i, child) in nodes_of(n.get(key)).iter().enumerate() {
                self.node(child, &format!("{here}.{key}[{i}]"));
            }
        }
    }

    fn image(&mut self, n: &Node, at: &str) {
        self.words(n, "alt", at);
        let url = n.get("url").and_then(Value::as_str).unwrap_or("");
        if !url.starts_with("https://") && !url.starts_with("/api/") {
            self.problems.push(format!(
                "{at}: `{url}` is neither https nor a path of this portal's API (/api/…)"
            ));
        }
        if n.get("ratio")
            .is_some_and(|r| r.as_f64().is_none_or(|r| r <= 0.0))
        {
            self.problems
                .push(format!("{at}: `ratio` is width divided by height"));
        }
        if n.get("fit")
            .is_some_and(|f| !matches!(f.as_str(), Some("cover" | "contain")))
        {
            self.problems
                .push(format!("{at}: `fit` is cover or contain"));
        }
    }

    fn qr(&mut self, n: &Node, at: &str) {
        self.words(n, "text", at);
        self.words(n, "label", at);
        let size = n.get("text").and_then(Value::as_str).map_or(0, str::len);
        if size > QR_MAX {
            self.problems.push(format!(
                "{at}: a QR code takes {QR_MAX} bytes of text, not {size}"
            ));
        }
    }

    /// A text the node cannot do without.
    fn words(&mut self, n: &Node, key: &str, at: &str) {
        let text = n.get(key).and_then(Value::as_str).unwrap_or("");
        if text.trim().is_empty() {
            self.problems.push(format!("{at}: `{key}` is missing"));
        }
    }

    fn actions(&mut self, list: &[Action], at: &str) {
        for (i, a) in list.iter().enumerate() {
            let here = format!("{at}[{i}]({})", a.kind());
            match a {
                Action::Navigate { route } if route.trim().is_empty() => {
                    self.problems.push(format!("{here}: empty route"));
                }
                Action::Request {
                    method,
                    url,
                    body,
                    busy,
                    errors,
                    into,
                    on_success,
                    on_error,
                } => {
                    if !["GET", "POST", "PUT", "DELETE"].contains(&method.as_str()) {
                        self.problems.push(format!(
                            "{here}: method `{method}` is not GET, POST, PUT or DELETE"
                        ));
                    }
                    self.url(url, &here);
                    if let Some(b) = body {
                        self.refs(b, &here);
                    }
                    for name in [busy, errors, into].into_iter().flatten() {
                        self.signal(name, &here);
                    }
                    self.actions(on_success, &format!("{here}.onSuccess"));
                    self.actions(on_error, &format!("{here}.onError"));
                }
                Action::Set { signal, value } => {
                    self.signal(signal, &here);
                    if let Some(v) = value {
                        self.refs(v, &here);
                    }
                }
                Action::Emit { signal, value } => {
                    if signal.trim().is_empty() {
                        self.problems.push(format!("{here}: empty signal name"));
                    }
                    if let Some(v) = value {
                        self.refs(v, &here);
                    }
                }
                Action::Share { text, url } => self.share(text, url, &here),
                Action::Confirm { then, .. } => self.actions(then, &format!("{here}.then")),
                _ => {}
            }
        }
    }

    /// What is shared has words, and an address that opens outside the app too: never one of the API.
    fn share(&mut self, text: &str, url: &str, at: &str) {
        if text.trim().is_empty() {
            self.problems.push(format!("{at}: `text` is missing"));
        }
        for v in [text, url] {
            self.refs(&Value::from(v), at);
        }
        let read = url.starts_with("$signal:") || url.starts_with("$event.");
        let page = url.starts_with('/') && !url.starts_with("//") && !url.starts_with("/api/");
        if !read && !page && !url.starts_with("https://") {
            self.problems.push(format!(
                "{at}: `{url}` is no page to share (a path of the website, or https://…)"
            ));
        }
    }

    fn refs(&mut self, v: &Value, at: &str) {
        match v {
            Value::String(s) => {
                if let Some(name) = s.strip_prefix("$signal:") {
                    self.signal(name, at);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| self.refs(x, at)),
            Value::Object(o) => o.values().for_each(|x| self.refs(x, at)),
            _ => {}
        }
    }

    fn signal(&mut self, name: &str, at: &str) {
        if !self.declared.contains(name) {
            self.problems.push(format!(
                "{at}: the signal `{name}` is not declared in the screen's state"
            ));
        }
    }

    fn url(&mut self, url: &str, at: &str) {
        if !url.starts_with("/api/") {
            self.problems.push(format!(
                "{at}: `{url}` is not a path of this portal's API (/api/…)"
            ));
        }
    }
}
