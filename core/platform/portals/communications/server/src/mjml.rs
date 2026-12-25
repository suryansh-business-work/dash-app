//! Emails written in MJML (<https://mjml.io>): a template keeps its source in `mjml`, and its HTML body is made from it
//! on every save, so that all that sends templates knows HTML only. The result is a whole document; the fragment's
//! header and footer go inside its `<body>`.

use crate::routes::{BODY_MAX, refuse};
use crate::rules::text;
use portal_engine::error::ApiResult;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::OnceLock;

/// The HTML of a source, and what is odd in it without stopping it, such as an attribute given twice.
#[derive(Debug, Default, PartialEq)]
pub struct Made {
    pub html: String,
    pub warnings: Vec<String>,
}

/// Err says why nothing can be made of it.
pub fn html(source: &str) -> Result<Made, String> {
    let parsed = mrml::parse(source).map_err(|e| format!("The MJML could not be read: {e}"))?;
    let warnings = parsed.warnings.iter();
    let warnings = warnings.map(|w| format!("MJML: {} at {}", w.kind, w.span));
    let options = mrml::prelude::render::RenderOptions {
        disable_comments: true,
        ..Default::default()
    };
    let made = parsed.element.render(&options);
    let made = made.map_err(|e| format!("The MJML could not be made into an email: {e}"))?;
    Ok(Made {
        html: fit(made)?,
        warnings: warnings.collect(),
    })
}

/// MJML writes much around little: spaces between tags go when it is too long, then what only Outlook on Windows
/// reads (which draws the email narrower without it).
fn fit(html: String) -> Result<String, String> {
    static GAP: OnceLock<Regex> = OnceLock::new();
    static OUTLOOK: OnceLock<Regex> = OnceLock::new();
    let fits = |html: &str| html.chars().count() <= BODY_MAX;
    if fits(&html) {
        return Ok(html);
    }
    let gap = GAP.get_or_init(|| Regex::new(r">\s+<").expect("gap"));
    let outlook = OUTLOOK.get_or_init(|| {
        Regex::new(r"(?s)<!--\[if (?:mso|lte mso 11|mso \| IE)\]>.*?<!\[endif\]-->")
            .expect("outlook")
    });
    let tight = gap.replace_all(&html, "><").into_owned();
    if fits(&tight) {
        return Ok(tight);
    }
    let lean = outlook.replace_all(&tight, "").into_owned();
    if fits(&lean) {
        return Ok(lean);
    }
    Err(format!(
        "The email is {} characters as HTML; at most {BODY_MAX} fit. Shorten it",
        lean.chars().count()
    ))
}

/// A template on its way to be saved: the HTML follows the MJML, and HTML changed by hand ends it.
pub fn prepare(was: Option<&Map<String, Value>>, values: &mut Map<String, Value>) -> ApiResult<()> {
    let source = text(values, "mjml");
    if source.is_empty() {
        return Ok(());
    }
    if text(values, "channel") != "email" {
        return Err(refuse("Only an email can be written in MJML."));
    }
    if let Some(was) = was
        && text(was, "mjml") == source
        && (text(was, "body") != text(values, "body")
            || text(was, "design") != text(values, "design"))
    {
        values.insert("mjml".into(), Value::Null);
        return Ok(());
    }
    values.insert("design".into(), Value::Null);
    values.insert("body".into(), json!(html(&source).map_err(refuse)?.html));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(inside: &str) -> String {
        format!(
            "<mjml><mj-body><mj-section><mj-column>{inside}</mj-column></mj-section></mj-body></mjml>"
        )
    }

    #[test]
    fn makes_a_whole_document_and_names_what_is_odd() {
        let made = html(&mail(
            "<mj-text>Hi {{name}}</mj-text><mj-button href=\"{{link}}\">Go</mj-button>",
        ))
        .unwrap();
        assert!(made.html.contains("Hi {{name}}") && made.html.contains("href=\"{{link}}\""));
        assert!(made.html.contains("<body") && made.html.contains("</body>"));
        assert!(made.warnings.is_empty(), "{:?}", made.warnings);
        let odd = html(&mail("<mj-text color=\"red\" color=\"blue\">Hi</mj-text>")).unwrap();
        assert_eq!(odd.warnings.len(), 1, "{:?}", odd.warnings);
        let why = html("<mjml><mj-body>").unwrap_err();
        assert!(why.starts_with("The MJML could not be read"), "{why}");
    }

    #[test]
    fn a_long_one_is_made_to_fit_or_refused() {
        let many = |n: usize| mail(&"<mj-text>A line of the email.</mj-text>".repeat(n));
        assert!(html(&many(20)).unwrap().html.chars().count() <= BODY_MAX);
        let why = html(&many(400)).unwrap_err();
        assert!(why.contains("Shorten it"), "{why}");
    }

    #[test]
    fn the_body_follows_until_somebody_changes_it() {
        let map = |v: Value| v.as_object().unwrap().clone();
        let source = mail("<mj-text>One</mj-text>");
        let mut first =
            map(json!({ "channel": "email", "mjml": source, "design": "{}", "body": "x" }));
        prepare(None, &mut first).unwrap();
        assert!(text(&first, "body").contains("One"));
        assert_eq!(first["design"], Value::Null);
        let mut same = first.clone();
        prepare(Some(&first), &mut same).unwrap();
        assert_eq!(same, first);
        for (key, new) in [("body", "<p>By hand</p>"), ("design", "{\"blocks\":[]}")] {
            let mut changed = first.clone();
            changed.insert(key.into(), json!(new));
            prepare(Some(&first), &mut changed).unwrap();
            assert_eq!(
                (&changed["mjml"], &changed[key]),
                (&Value::Null, &json!(new))
            );
        }
        let mut plain = map(json!({ "channel": "email", "body": "x" }));
        prepare(None, &mut plain).unwrap();
        assert_eq!(plain["body"], "x");
        let mut sms = map(json!({ "channel": "sms", "mjml": source }));
        assert!(prepare(None, &mut sms).is_err());
    }
}
