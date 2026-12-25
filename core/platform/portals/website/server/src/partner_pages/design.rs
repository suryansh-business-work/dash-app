//! A partner's page as blocks and the HTML they make. The HTML is what the design screen's own blocks give
//! (`web/src/sites/blocks.ts`), so opening the page there changes nothing.

use super::Row;
use super::Told;
use super::known::Partner;
use crate::mail::org_name;
use crate::rules;
use portal_engine::error::ApiResult;
use portal_engine::mail::escape;
use portal_engine::records::Records;
use serde_json::{Value, json};

/// Everything a page says.
#[derive(Debug, Clone, Default)]
pub struct Words {
    pub org_name: String,
    pub name: String,
    /// "Reseller", "Technology".
    pub kinds: Vec<String>,
    /// `2024-03-01`, or blank.
    pub since: String,
    pub told: Told,
}

/// "in-store" → "In store".
fn named(slug: &str) -> String {
    let words = slug.replace('-', " ");
    let mut letters = words.chars();
    letters
        .next()
        .map(|c| c.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

impl Words {
    pub async fn of(
        records: &Records,
        org: &str,
        row: &Row,
        known: Option<&Partner>,
    ) -> ApiResult<Self> {
        let mut told = row.told.clone();
        let mut words = Self {
            org_name: org_name(records, org).await?,
            name: row.name.clone(),
            ..Self::default()
        };
        if let Some(p) = known {
            words.name.clone_from(&p.name);
            words.since.clone_from(&p.since);
            words.kinds = p
                .kinds
                .iter()
                .filter(|k| *k != "other")
                .map(|k| named(k))
                .collect();
            if told.website.is_empty() && rules::is_web_link(&p.website) {
                told.website.clone_from(&p.website);
            }
        }
        words.told = told;
        Ok(words)
    }

    /// "Reseller and technology partner of Acme since 1 Mar 2024."
    fn standing(&self) -> String {
        let kinds: Vec<String> = self
            .kinds
            .iter()
            .enumerate()
            .map(|(n, k)| if n == 0 { k.clone() } else { k.to_lowercase() })
            .collect();
        let mut out = match kinds.split_last() {
            None => "Partner".to_owned(),
            Some((last, [])) => format!("{last} partner"),
            Some((last, more)) => format!("{} and {last} partner", more.join(", ")),
        };
        out += &format!(" of {}", self.org_name);
        if !self.since.is_empty() {
            out += &format!(" since {}", rules::long_day(&self.since));
        }
        out + "."
    }

    /// One line about the partner.
    pub fn summary(&self) -> String {
        let first = self.told.about.lines().next().unwrap_or_default();
        [self.told.headline.as_str(), first]
            .into_iter()
            .map(str::trim)
            .find(|s| !s.is_empty())
            .map_or_else(|| self.standing(), str::to_owned)
    }

    /// The blocks, as the design screen keeps them, and their HTML.
    pub fn design(&self) -> (String, String) {
        let t = &self.told;
        let mut parts = Parts::default();
        if !t.picture_url.is_empty() {
            parts.image(&t.picture_url, &self.name);
        }
        parts.heading(1, &self.name);
        if !t.headline.is_empty() {
            parts.text(&t.headline);
        }
        parts.text(&self.standing());
        let about = t.about.replace("\r\n", "\n");
        let about = about.split("\n\n").map(str::trim).filter(|p| !p.is_empty());
        for (n, p) in about.enumerate() {
            if n == 0 {
                parts.heading(2, "About");
            }
            parts.text(p);
        }
        if !t.services.is_empty() {
            parts.heading(2, "What we offer");
            parts.list(&t.services);
        }
        let reach = [&t.city, &t.website, &t.email, &t.phone];
        if reach.iter().any(|v| !v.is_empty()) {
            parts.heading(2, "Contact");
        }
        if !t.city.is_empty() {
            parts.text(&t.city);
        }
        for (label, href) in [
            ("Visit the website", t.website.clone()),
            ("Send an email", with("mailto:", &t.email)),
            ("Call", with("tel:", &t.phone)),
        ] {
            if !href.is_empty() {
                parts.button(label, &href);
            }
        }
        parts.page()
    }
}

/// `mailto:asha@x.co`; blank stays blank.
fn with(scheme: &str, value: &str) -> String {
    if value.is_empty() {
        String::new()
    } else {
        format!("{scheme}{value}")
    }
}

#[derive(Default)]
struct Parts {
    blocks: Vec<Value>,
    html: Vec<String>,
}

impl Parts {
    fn add(&mut self, mut block: Value, html: String) {
        block["id"] = json!(format!("p{}", self.blocks.len() + 1));
        self.blocks.push(block);
        self.html.push(html);
    }

    fn heading(&mut self, level: u8, text: &str) {
        let html = format!("<h{level}>{}</h{level}>", escape(text));
        self.add(
            json!({ "type": "heading", "text": text, "level": level }),
            html,
        );
    }

    fn text(&mut self, text: &str) {
        let html = format!("<p>{}</p>", escape(text).replace('\n', "<br>"));
        self.add(json!({ "type": "text", "text": text }), html);
    }

    fn image(&mut self, src: &str, alt: &str) {
        let html = format!(
            "<img src=\"{}\" alt=\"{}\" loading=\"lazy\">",
            escape(src),
            escape(alt)
        );
        self.add(json!({ "type": "image", "src": src, "alt": alt }), html);
    }

    fn list(&mut self, items: &[String]) {
        let lines: String = items
            .iter()
            .map(|i| format!("<li>{}</li>", escape(i)))
            .collect();
        self.add(
            json!({ "type": "list", "text": items.join("\n") }),
            format!("<ul>{lines}</ul>"),
        );
    }

    fn button(&mut self, label: &str, href: &str) {
        let html = format!("<a class=\"button\" href=\"{}\">{label}</a>", escape(href));
        self.add(
            json!({ "type": "button", "text": label, "href": href }),
            html,
        );
    }

    /// All of it in one narrow section.
    fn page(self) -> (String, String) {
        let html = format!(
            "<section class=\"cms-section\"><div class=\"cms-inner cms-narrow\">{}</div></section>",
            self.html.join("\n")
        );
        let section =
            json!([{ "id": "p0", "type": "section", "wide": "narrow", "children": self.blocks }]);
        (section.to_string(), html)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_says_what_is_known_and_escapes_it() {
        let mut w = Words {
            org_name: "Acme".into(),
            name: "Kiran & Sons".into(),
            ..Words::default()
        };
        assert_eq!(w.summary(), "Partner of Acme.");
        let (blocks, html) = w.design();
        assert_eq!(
            html,
            "<section class=\"cms-section\"><div class=\"cms-inner cms-narrow\"><h1>Kiran &amp; Sons</h1>\n<p>Partner of Acme.</p></div></section>"
        );
        let blocks: Value = serde_json::from_str(&blocks).unwrap();
        assert_eq!(blocks[0]["children"][0]["text"], "Kiran & Sons");

        w.kinds = vec!["Reseller".into()];
        w.since = "2024-03-01".into();
        assert_eq!(w.standing(), "Reseller partner of Acme since 1 Mar 2024.");
        w.kinds = vec![
            "Reseller".into(),
            named("in-store"),
            "Agency".into(),
            named(""),
        ];
        w.kinds.pop();
        assert_eq!(
            w.standing(),
            "Reseller, in store and agency partner of Acme since 1 Mar 2024."
        );
        w.told = Told {
            about: "We <b>bake</b>.\nEvery day.\n\n\n\nSince 1990.".into(),
            services: vec!["Bread".into(), "Cakes".into()],
            city: "Pune".into(),
            website: "https://kiran.in/?a=1&b=2".into(),
            email: "hello@kiran.in".into(),
            phone: "+919876543210".into(),
            picture_url: "https://kiran.in/shop.png".into(),
            headline: String::new(),
        };
        assert_eq!(w.summary(), "We <b>bake</b>.");
        let (_, html) = w.design();
        for part in [
            "<img src=\"https://kiran.in/shop.png\" alt=\"Kiran &amp; Sons\" loading=\"lazy\">",
            "<p>We &lt;b&gt;bake&lt;/b&gt;.<br>Every day.</p>\n<p>Since 1990.</p>",
            "<ul><li>Bread</li><li>Cakes</li></ul>",
            "href=\"https://kiran.in/?a=1&amp;b=2\">Visit the website</a>",
            "href=\"mailto:hello@kiran.in\"",
            "href=\"tel:+919876543210\"",
        ] {
            assert!(html.contains(part), "{part}\n{html}");
        }
        assert!(!rules::is_active_html(&html));
    }
}
