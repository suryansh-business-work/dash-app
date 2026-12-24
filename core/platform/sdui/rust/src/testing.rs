//! For a portal's tests: presses the buttons of a screen as the app does, so that a test sends what the phone would.
//! Only with the `testing` feature.

use serde_json::{Value, json};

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
