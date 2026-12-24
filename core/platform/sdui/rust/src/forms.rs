//! What the screens of every mobile app do alike: a form with its busy and errors signals, a request that uses them,
//! rows of records, and the last check before a screen is sent.

use crate::{Action, Screen, check, tone};
use serde_json::{Map, Value, json};

impl Screen {
    /// Declares a form: `{name}.busy`, `{name}.errors` and `{name}.{field}` for each field with its first value.
    #[must_use]
    pub fn form(self, name: &str, fields: &[(&str, Value)]) -> Self {
        let s = self
            .state(&format!("{name}.busy"), false)
            .state(&format!("{name}.errors"), json!({}));
        fields
            .iter()
            .fold(s, |s, (k, v)| s.state(&format!("{name}.{k}"), v.clone()))
    }

    /// The screen as it is sent, or what is wrong with it.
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

impl Action {
    /// A request of the form `form` (see [`Screen::form`]): it shows progress and field errors, and runs `then` when it
    /// worked.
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
}

/// One row of a [`crate::ui::timeline`]; `open` is the label and the actions of its button.
pub fn entry(
    title: impl Into<String>,
    subtitle: impl Into<String>,
    colour: &str,
    open: Option<(&str, Vec<Action>)>,
) -> Value {
    let mut row = Map::new();
    row.insert("title".into(), json!(title.into()));
    row.insert("subtitle".into(), json!(subtitle.into()));
    row.insert("done".into(), json!(colour == tone::SUCCESS));
    row.insert("tone".into(), json!(colour));
    if let Some((label, actions)) = open {
        row.insert("actionLabel".into(), json!(label));
        row.insert("onClick".into(), json!(actions));
    }
    Value::Object(row)
}

/// The choices of a field as [`crate::ui::select`] takes them.
pub fn pairs(all: &[(String, String)]) -> Vec<(&str, &str)> {
    all.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{column, select, submit, text, timeline};

    #[test]
    fn a_form_declares_what_its_request_uses() {
        let choices = [("a".to_owned(), "A".to_owned())];
        let go = Action::send("POST", "/api/x", json!({}), "f", vec![Action::Reload]);
        let root = column([
            select("f.kind", "Kind", &pairs(&choices), "f.errors", "kind"),
            submit("Go", "f.busy", None, vec![go]),
            timeline([
                entry(
                    "One",
                    "first",
                    tone::SUCCESS,
                    Some(("Open", vec![Action::Back])),
                ),
                entry("Two", "", tone::INFO, None),
            ]),
        ]);
        let sent = Screen::new("s", "S", root)
            .form("f", &[("kind", json!("a"))])
            .checked()
            .unwrap();
        assert_eq!(sent["state"]["f.kind"], "a");
        let rows = &sent["root"]["children"][2]["items"];
        assert_eq!(rows[0]["done"], true);
        assert_eq!(rows[0]["onClick"][0]["type"], "back");
        assert!(rows[1].get("onClick").is_none());
        let twice = column([text("a", "body").id("x"), text("b", "body").id("x")]);
        let wrong = Screen::new("s", "S", twice).checked().unwrap_err();
        assert!(wrong.contains("used twice"), "{wrong}");
    }
}
