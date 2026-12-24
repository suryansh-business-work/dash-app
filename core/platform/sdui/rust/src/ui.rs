//! One helper per component type. Every renderer (React web, Compose app) supports each of these; the
//! properties are documented in `core/platform/sdui/README.md`.

use crate::{Action, Condition, Node};
use serde_json::{Value, json};

pub fn column(children: impl IntoIterator<Item = Node>) -> Node {
    Node::new("column").set("gap", 16).children(children)
}

pub fn row(children: impl IntoIterator<Item = Node>) -> Node {
    Node::new("row").set("gap", 8).children(children)
}

/// Responsive columns: as many as fit at `min` pixels each.
pub fn grid(min: u32, children: impl IntoIterator<Item = Node>) -> Node {
    Node::new("grid")
        .set("min", min)
        .set("gap", 12)
        .children(children)
}

pub fn card(title: Option<&str>, children: impl IntoIterator<Item = Node>) -> Node {
    Node::new("card").maybe("title", title).children(children)
}

/// A titled block of a page, with optional buttons on its right (`actions`).
pub fn section(title: &str, children: impl IntoIterator<Item = Node>) -> Node {
    Node::new("section").set("title", title).children(children)
}

/// `style`: title, heading, body (default), caption, label or mono.
pub fn text(text: impl Into<String>, style: &str) -> Node {
    Node::new("text")
        .set("text", text.into())
        .set("style", style)
}

pub fn badge(text: impl Into<String>, tone: &str) -> Node {
    Node::new("badge")
        .set("text", text.into())
        .set("tone", tone)
}

/// A picture: `url` is https, or a path of the portal's API (`/api/…`), which is fetched with the sign-in. `alt` says what
/// it shows. It is 4:3 and fills its frame; `.set("ratio", 1.0)` (width divided by height) and `.set("fit", "contain")`
/// change that.
pub fn image(url: impl Into<String>, alt: &str) -> Node {
    Node::new("image").set("url", url.into()).set("alt", alt)
}

/// A QR code of `text` (at most [`crate::QR_MAX`] bytes) with `label` under it, which a screen reader says.
pub fn qr(text: impl Into<String>, label: &str) -> Node {
    Node::new("qr").set("text", text.into()).set("label", label)
}

/// A key figure; `value` is already formatted.
pub fn kpi(label: &str, value: impl Into<String>, hint: Option<String>) -> Node {
    Node::new("kpi")
        .set("label", label)
        .set("value", value.into())
        .maybe("hint", hint)
}

/// `value` from 0 to 1.
pub fn progress(value: f64, label: Option<String>) -> Node {
    Node::new("progress")
        .set("value", value.clamp(0.0, 1.0))
        .maybe("label", label)
}

/// Label and value pairs.
pub fn key_values(items: impl IntoIterator<Item = (String, String)>) -> Node {
    let items: Vec<Value> = items
        .into_iter()
        .map(|(l, v)| json!({ "label": l, "value": v }))
        .collect();
    Node::new("keyValue").set("items", items)
}

/// `kind`: bar or line. `format`: number, currency (with `currency`) or percent (values are fractions).
pub fn chart(
    kind: &str,
    labels: Vec<String>,
    series: Vec<(String, Vec<f64>)>,
    format: &str,
) -> Node {
    let series: Vec<Value> = series
        .into_iter()
        .map(|(label, data)| json!({ "label": label, "data": data }))
        .collect();
    Node::new("chart")
        .set("kind", kind)
        .set("labels", labels)
        .set("series", series)
        .set("format", format)
}

/// Steps of a funnel, widest first; `note` is shown beside the bar (a conversion rate).
pub fn funnel(steps: impl IntoIterator<Item = (String, f64, Option<String>)>) -> Node {
    let steps: Vec<Value> = steps
        .into_iter()
        .map(|(label, value, note)| json!({ "label": label, "value": value, "note": note }))
        .collect();
    Node::new("funnel").set("steps", steps)
}

/// Milestones and other ordered steps.
pub fn timeline(items: impl IntoIterator<Item = Value>) -> Node {
    Node::new("timeline").set("items", items.into_iter().collect::<Vec<_>>())
}

/// A paged list read from `url` (answering [`crate::list_page`]); `params` may hold signal references, and the
/// list refetches whenever one of them changes or an event signal in `refresh_on` fires.
pub fn list(id: &str, url: &str, params: Value, empty: &str, refresh_on: &[&str]) -> Node {
    Node::new("list")
        .id(id)
        .set("source", json!({ "url": url, "params": params }))
        .set("pageSize", 25)
        .set("empty", empty)
        .set("refreshOn", refresh_on)
}

/// A search box bound to `bind` (for a list's `search`).
pub fn search(bind: &str, placeholder: &str) -> Value {
    json!({ "bind": bind, "placeholder": placeholder })
}

/// A filter of a list: options are (value, label); the empty value means "All".
pub fn filter(bind: &str, label: &str, options: &[(&str, &str)]) -> Value {
    json!({ "bind": bind, "label": label, "options": options_json(options) })
}

pub fn options_json(options: &[(&str, &str)]) -> Vec<Value> {
    options
        .iter()
        .map(|(v, l)| json!({ "value": v, "label": l }))
        .collect()
}

/// A text input bound to the state signal `bind`; field errors are read from the `errors` signal at `field`.
pub fn text_field(bind: &str, label: &str, errors: &str, field: &str) -> Node {
    Node::new("textField")
        .set("bind", bind)
        .set("label", label)
        .set("errors", errors)
        .set("field", field)
}

pub fn select(
    bind: &str,
    label: &str,
    options: &[(&str, &str)],
    errors: &str,
    field: &str,
) -> Node {
    Node::new("select")
        .set("bind", bind)
        .set("label", label)
        .set("options", options_json(options))
        .set("errors", errors)
        .set("field", field)
}

/// A picture taken here: `mode` is photo or signature. It is sent to `url` as the form part `file`, and the answer
/// (`{ id, name, mime, size }`) goes to `bind`.
pub fn capture(mode: &str, bind: &str, label: &str, url: &str, errors: &str, field: &str) -> Node {
    Node::new("capture")
        .set("mode", mode)
        .set("bind", bind)
        .set("label", label)
        .set("url", url)
        .set("errors", errors)
        .set("field", field)
}

/// `variant`: primary, secondary, danger or text.
pub fn button(label: &str, variant: &str, on_click: Vec<Action>) -> Node {
    Node::new("button")
        .set("label", label)
        .set("variant", variant)
        .set("onClick", on_click)
}

/// A button that is disabled unless `when` holds and shows progress while the `busy` signal is true.
pub fn submit(label: &str, busy: &str, when: Option<Condition>, on_click: Vec<Action>) -> Node {
    button(label, "primary", on_click)
        .set("busy", busy)
        .maybe("enabledWhen", when)
}

/// Tabs write the chosen id to `bind`; panels show with `visible_when(Condition::eq(bind, id))`.
pub fn tabs(bind: &str, tabs: &[(&str, &str)]) -> Node {
    let tabs: Vec<Value> = tabs
        .iter()
        .map(|(id, label)| json!({ "id": id, "label": label }))
        .collect();
    Node::new("tabs").set("bind", bind).set("tabs", tabs)
}

/// A conversation read from `url` and refreshed when an event in `refresh_on` fires; with `send` the composer
/// posts `{ body }` (bound to `bind`).
pub fn chat(url: &str, send: Option<(&str, &str)>, refresh_on: &[String]) -> Node {
    let node = Node::new("chat")
        .set("source", json!({ "url": url }))
        .set("refreshOn", refresh_on)
        .set("placeholder", "Write a message");
    match send {
        Some((send_url, bind)) => node.set(
            "send",
            json!({ "url": send_url, "bind": bind, "busy": format!("{bind}.busy") }),
        ),
        None => node,
    }
}

pub fn banner(text: impl Into<String>, tone: &str) -> Node {
    Node::new("banner")
        .set("text", text.into())
        .set("tone", tone)
}

pub fn empty(title: &str, text: &str) -> Node {
    Node::new("empty").set("title", title).set("text", text)
}

pub fn divider() -> Node {
    Node::new("divider")
}

pub fn link(text: &str, on_click: Vec<Action>) -> Node {
    Node::new("link").set("text", text).set("onClick", on_click)
}
