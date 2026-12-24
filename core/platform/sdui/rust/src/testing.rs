//! For a portal's tests: presses the buttons of a screen as the app does, so that a test sends what the phone would.
//! Only with the `testing` feature.

use serde_json::{Value, json};
use std::collections::{BTreeSet, VecDeque};

/// Every object in the screen that holds `key`.
pub fn holding<'v>(v: &'v Value, key: &str, out: &mut Vec<&'v Value>) {
    match v {
        Value::Object(o) => {
            if o.contains_key(key) {
                out.push(v);
            }
            o.values().for_each(|x| holding(x, key, out));
        }
        Value::Array(a) => a.iter().for_each(|x| holding(x, key, out)),
        _ => {}
    }
}

/// What a button or line with this label does when it is pressed.
#[must_use]
pub fn pressed(screen: &Value, label: &str) -> Vec<Value> {
    let mut all = vec![];
    holding(screen, "onClick", &mut all);
    let found = all
        .iter()
        .find(|n| [&n["label"], &n["text"], &n["actionLabel"]].contains(&&json!(label)));
    let found = found.unwrap_or_else(|| panic!("no `{label}` in {screen}"));
    found["onClick"].as_array().unwrap().clone()
}

/// The first request among these actions.
fn request(actions: &[Value]) -> Value {
    let mut all = vec![];
    actions.iter().for_each(|a| holding(a, "method", &mut all));
    (*all.first().expect("a request")).clone()
}

/// The body with the signals in it read from the state, as the app does.
fn filled(v: &Value, state: &Value) -> Value {
    match v {
        Value::String(t) => match t.strip_prefix("$signal:") {
            Some(name) => state[name].clone(),
            None => v.clone(),
        },
        Value::Object(o) => o
            .iter()
            .map(|(k, x)| (k.clone(), filled(x, state)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        Value::Array(a) => a.iter().map(|x| filled(x, state)).collect(),
        _ => v.clone(),
    }
}

/// The words a screen shows, its state left out.
#[must_use]
pub fn words(screen: &Value) -> String {
    screen["root"].to_string()
}

/// Types into the screen's fields and presses the button: the method, address and body of what is then sent.
#[must_use]
pub fn submit(screen: &Value, label: &str, typed: &Value) -> (String, String, Value) {
    let mut state = screen["state"].clone();
    for (k, v) in typed.as_object().into_iter().flatten() {
        assert!(state.get(k).is_some(), "the screen has no field {k}");
        state[k] = v.clone();
    }
    let req = request(&pressed(screen, label));
    let said = |key: &str| req[key].as_str().unwrap_or_default().to_owned();
    (said("method"), said("url"), filled(&req["body"], &state))
}

/// Where a screen, or a page of a list, leads to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Link {
    /// The route of a screen.
    Screen(String),
    /// The address of a list, as the app first asks for it.
    List(String),
}

/// Every route a screen navigates to, also after a question or a request, and every list it reads. A route that comes with
/// an answer or from a signal (`$event…`, `$signal:…`) is left out.
#[must_use]
pub fn links(screen: &Value) -> BTreeSet<Link> {
    let mut found = vec![];
    holding(screen, "route", &mut found);
    let to = found.iter().filter(|a| a["type"] == "navigate");
    let to = to.filter_map(|a| a["route"].as_str());
    let to = to.filter(|r| !r.starts_with('$'));
    let mut out: BTreeSet<Link> = to.map(|r| Link::Screen(r.to_owned())).collect();
    let mut found = vec![];
    holding(screen, "source", &mut found);
    for list in found.iter().filter(|n| n["type"] == "list") {
        let mut url = format!(
            "{}?page=1&pageSize={}",
            list["source"]["url"].as_str().unwrap_or_default(),
            list["pageSize"]
        );
        let params = filled(&list["source"]["params"], &screen["state"]);
        for (key, value) in params.as_object().into_iter().flatten() {
            let value = value.as_str().map_or(value.to_string(), str::to_owned);
            url += &format!("&{key}={value}");
        }
        out.insert(Link::List(url));
    }
    out
}

/// Opens these tabs and everything they lead to, once each, until nothing is new: `open` gets the screen or the page of a
/// list, and fails the test when it does not come. What `skip` names is not opened. Answers what was opened.
pub async fn follow(
    tabs: &[&str],
    skip: impl Fn(&str) -> bool,
    mut open: impl AsyncFnMut(&Link) -> Value,
) -> BTreeSet<Link> {
    let mut seen: BTreeSet<Link> = tabs.iter().map(|t| Link::Screen((*t).into())).collect();
    let mut todo: VecDeque<Link> = seen.iter().cloned().collect();
    while let Some(next) = todo.pop_front() {
        for link in links(&open(&next).await) {
            let left_out = matches!(&link, Link::Screen(route) if skip(route));
            if !left_out && seen.insert(link.clone()) {
                todo.push_back(link);
            }
        }
    }
    seen
}
