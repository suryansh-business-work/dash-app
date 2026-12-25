//! A form of a screen in one place: its fields with their signals, what they start with, and what is sent.
//!
//! ```
//! use dashapp_sdui::form::Form;
//! use dashapp_sdui::ui::column;
//! use dashapp_sdui::{Action, Screen};
//!
//! let mut f = Form::new("note");
//! f.text("body", "Note", "").long().fixed("pinned", false);
//! let send = f.send("POST", "/api/notes".into(), vec![Action::Back]);
//! let fields = f.with_button("Save", send);
//! let screen = f.on(Screen::new("note", "New note", column(fields)));
//! assert!(screen.checked().is_ok());
//! ```

use crate::ui::{select, submit, text_field};
use crate::{Action, Node, Screen, signal};
use serde_json::{Map, Value};

/// A form being put together: its fields, what they start with, and what is sent.
pub struct Form {
    name: &'static str,
    first: Vec<(String, Value)>,
    body: Map<String, Value>,
    nodes: Vec<Node>,
}

impl Form {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            first: vec![],
            body: Map::new(),
            nodes: vec![],
        }
    }

    fn errors(&self) -> String {
        format!("{}.errors", self.name)
    }

    fn busy(&self) -> String {
        format!("{}.busy", self.name)
    }

    fn bind(&mut self, key: &str, first: &str) -> String {
        let bind = format!("{}.{key}", self.name);
        self.body.insert(key.to_owned(), signal(&bind));
        self.first.push((key.to_owned(), first.into()));
        bind
    }

    /// A text field; `field` is the name the server's refusal has for it.
    pub fn text_at(&mut self, key: &str, field: &str, label: &str, first: &str) -> &mut Self {
        let bind = self.bind(key, first);
        self.nodes
            .push(text_field(&bind, label, &self.errors(), field));
        self
    }

    /// A text field that the server names as the form does.
    pub fn text(&mut self, key: &str, label: &str, first: &str) -> &mut Self {
        self.text_at(key, key, label, first)
    }

    /// A choice of `(value, label)`.
    pub fn pick(
        &mut self,
        key: &str,
        label: &str,
        options: &[(String, String)],
        first: &str,
    ) -> &mut Self {
        let bind = self.bind(key, first);
        let options: Vec<(&str, &str)> = options
            .iter()
            .map(|(v, l)| (v.as_str(), l.as_str()))
            .collect();
        self.nodes
            .push(select(&bind, label, &options, &self.errors(), key));
        self
    }

    /// Changes the field added last.
    pub fn but(&mut self, change: impl FnOnce(Node) -> Node) -> &mut Self {
        if let Some(last) = self.nodes.pop() {
            self.nodes.push(change(last));
        }
        self
    }

    /// What the field added last takes: number, date or email.
    pub fn typed(&mut self, kind: &str) -> &mut Self {
        self.but(|n| n.set("inputType", kind))
    }

    /// Makes the field added last one of several lines.
    pub fn long(&mut self) -> &mut Self {
        self.but(|n| n.set("multiline", true))
    }

    /// Something sent as it is, that nobody types.
    pub fn fixed(&mut self, key: &str, value: impl Into<Value>) -> &mut Self {
        self.body.insert(key.to_owned(), value.into());
        self
    }

    /// Takes a field out of what is sent by itself and answers its signal, to be sent inside something else.
    pub fn apart(&mut self, key: &str) -> Value {
        self.body.remove(key).unwrap_or(Value::Null)
    }

    /// Everything sent so far goes inside `name`, over what `with` holds already.
    pub fn nest(&mut self, name: &str, mut with: Map<String, Value>) -> &mut Self {
        with.append(&mut self.body);
        self.fixed(name, with)
    }

    /// The request with everything in the form; `then` runs when it worked.
    pub fn send(&self, method: &str, url: String, then: Vec<Action>) -> Action {
        Action::send(
            method,
            url,
            Value::Object(self.body.clone()),
            self.name,
            then,
        )
    }

    /// The fields with their button, for a screen that ends with [`Form::on`].
    pub fn with_button(&mut self, label: &str, send: Action) -> Vec<Node> {
        let mut nodes = std::mem::take(&mut self.nodes);
        nodes.push(submit(label, &self.busy(), None, vec![send]));
        nodes
    }

    /// Declares the form's signals on the screen.
    pub fn on(self, screen: Screen) -> Screen {
        let first: Vec<(&str, Value)> = self
            .first
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        screen.form(self.name, &first)
    }
}
