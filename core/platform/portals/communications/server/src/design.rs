//! Emails made of blocks instead of HTML: a template's `design` is a list of headings, texts, buttons, pictures,
//! lines, spaces and columns, and its `body` is written from it on every save. Tables and inline styles only, so it
//! looks the same in every mail app and stacks on a phone. Whoever changes the HTML by hand gives the blocks up.

use crate::routes::{self, BODY_MAX, refuse};
use crate::rules::{self, text};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mail::escape;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::{Actor, Outcome, Records};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::fmt::Write as _;
use std::sync::OnceLock;

const BLOCKS_MAX: usize = 60;
const TEXT_MAX: usize = 5_000;
const URL_MAX: usize = 2_000;
const INK: &str = "#1f2933";
/// The width of an email on a computer.
const WIDTH: u32 = 600;

/// An email made of blocks, from top to bottom. Texts may use {{variables}}.
#[derive(Debug, Default, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Design {
    /// The colour of buttons and links, #rrggbb.
    pub color: String,
    /// The colour behind the email, #rrggbb; empty for none.
    pub background: String,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Block {
    Heading {
        text: String,
        #[serde(default)]
        align: Align,
    },
    /// An empty line starts a new paragraph, lines that begin with "- " become a list, **words** are bold and
    /// [words](https://…) a link.
    Text {
        text: String,
        #[serde(default)]
        align: Align,
    },
    Button {
        label: String,
        /// https, mailto or tel, or a {{variable}}.
        url: String,
        #[serde(default)]
        align: Align,
    },
    Image {
        /// The picture's public https address, or a {{variable}}.
        url: String,
        /// What it shows, for people who do not see it.
        #[serde(default)]
        alt: String,
        /// Where a click goes; empty for nowhere.
        #[serde(default)]
        link: String,
        /// Its width in pixels, 20 to 600; empty for the whole width.
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        align: Align,
    },
    Divider,
    Spacer {
        /// 4 to 120 pixels, 24 when left out.
        #[serde(default)]
        height: Option<u32>,
    },
    /// Two or three next to each other, under each other on a phone.
    Columns {
        columns: Vec<Column>,
    },
}

/// One column: any blocks but columns.
#[derive(Debug, Default, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Column {
    pub blocks: Vec<Block>,
}

impl Block {
    fn name(&self) -> &'static str {
        match self {
            Self::Heading { .. } => "Heading",
            Self::Text { .. } => "Text",
            Self::Button { .. } => "Button",
            Self::Image { .. } => "Picture",
            Self::Divider => "Line",
            Self::Spacer { .. } => "Space",
            Self::Columns { .. } => "Columns",
        }
    }
}

impl Align {
    fn css(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }
}

fn hex(v: &str) -> Option<[u32; 3]> {
    let digits = v.strip_prefix('#').filter(|d| d.len() == 6)?;
    let n = u32::from_str_radix(digits, 16).ok()?;
    Some([n >> 16, (n >> 8) & 255, n & 255])
}

/// The colour chosen, or `fallback` for none.
fn color(v: &str, fallback: &str, what: &str) -> Result<String, String> {
    match v.trim() {
        "" => Ok(fallback.to_owned()),
        v if hex(v).is_some() => Ok(v.to_owned()),
        _ => Err(format!("{what} must be a colour such as #1f2933")),
    }
}

/// White or dark, whichever is easier to read on `back`.
fn on(back: &str) -> &'static str {
    let [r, g, b] = hex(back).unwrap_or_default();
    if r * 299 + g * 587 + b * 114 > 150_000 {
        INK
    } else {
        "#ffffff"
    }
}

/// A web address, or a variable that brings one; links may also open a mail or a call.
fn address(raw: &str, picture: bool) -> Result<String, String> {
    static VAR: OnceLock<Regex> = OnceLock::new();
    let url = raw.trim();
    let var = VAR
        .get_or_init(|| Regex::new(r"^\{\{\s*[A-Za-z0-9_]+\s*\}\}[^\s]*$").expect("valid pattern"));
    let starts = |s: &str| url.len() > s.len() && url.to_lowercase().starts_with(s);
    let known = starts("https://") || (!picture && (starts("mailto:") || starts("tel:")));
    if url.is_empty() {
        return Err("needs an address".into());
    }
    if url.len() > URL_MAX || !(var.is_match(url) || (known && !url.contains(char::is_whitespace)))
    {
        return Err(if picture {
            "its address must start with https:// or be a {{variable}}".into()
        } else {
            "its link must start with https://, mailto: or tel:, or be a {{variable}}".into()
        });
    }
    Ok(escape(url))
}

fn words(raw: &str, what: &str) -> Result<String, String> {
    let t = raw.trim();
    match t.chars().count() {
        0 => Err(format!("needs {what}")),
        n if n > TEXT_MAX => Err(format!("is longer than {TEXT_MAX} characters")),
        _ => Ok(t.to_owned()),
    }
}

/// One line of text as HTML: escaped, with its links and bold words.
fn inline(line: &str, accent: &str) -> Result<String, String> {
    static LINK: OnceLock<Regex> = OnceLock::new();
    static BOLD: OnceLock<Regex> = OnceLock::new();
    let link = LINK.get_or_init(|| Regex::new(r"\[([^\]]+)\]\(([^()]+)\)").expect("valid pattern"));
    let bold = BOLD.get_or_init(|| Regex::new(r"\*\*([^*]+)\*\*").expect("valid pattern"));
    let mut out = String::new();
    let mut at = 0;
    for c in link.captures_iter(line) {
        let (whole, label) = (c.get(0).expect("the match"), &c[1]);
        out.push_str(&escape(&line[at..whole.start()]));
        let url = address(&c[2], false)?;
        let _ = write!(
            out,
            "<a href=\"{url}\" style=\"color:{accent}\">{}</a>",
            escape(label)
        );
        at = whole.end();
    }
    out.push_str(&escape(&line[at..]));
    Ok(bold.replace_all(&out, "<strong>$1</strong>").into_owned())
}

fn paragraphs(raw: &str, accent: &str) -> Result<String, String> {
    let mut out = String::new();
    for part in raw.replace("\r\n", "\n").split("\n\n") {
        let lines: Vec<&str> = part
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if lines.is_empty() {
            continue;
        }
        let items: Option<Vec<&str>> = lines.iter().map(|l| l.strip_prefix("- ")).collect();
        let list = items.is_some();
        let done = items
            .unwrap_or(lines)
            .into_iter()
            .map(|l| inline(l, accent))
            .collect::<Result<Vec<_>, _>>()?;
        if list {
            let _ = write!(
                out,
                "<ul style=\"margin:0 0 12px;padding-left:20px\"><li>{}</li></ul>",
                done.join("</li><li>")
            );
        } else {
            let _ = write!(
                out,
                "<p style=\"margin:0 0 12px\">{}</p>",
                done.join("<br>")
            );
        }
    }
    Ok(out)
}

fn cell(align: Align, style: &str, inside: &str) -> String {
    format!(
        "<tr><td style=\"padding:8px 16px;text-align:{};{style}\">{inside}</td></tr>\n",
        align.css()
    )
}

/// A block as one table row; Err says what is wrong with it.
fn row(block: &Block, accent: &str) -> Result<String, String> {
    Ok(match block {
        Block::Heading { text, align } => cell(
            *align,
            "font-size:22px;line-height:1.3;font-weight:bold",
            &inline(&words(text, "a text")?, accent)?,
        ),
        Block::Text { text, align } => cell(
            *align,
            "font-size:15px;line-height:1.5",
            &paragraphs(&words(text, "a text")?, accent)?,
        ),
        Block::Button { label, url, align } => cell(
            *align,
            "",
            &format!(
                "<a href=\"{}\" style=\"display:inline-block;padding:12px 20px;background:{accent};color:{};\
text-decoration:none;border-radius:6px;font-size:15px\">{}</a>",
                address(url, false)?,
                on(accent),
                escape(&words(label, "a text on it")?)
            ),
        ),
        Block::Image {
            url,
            alt,
            link,
            width,
            align,
        } => {
            let wide = width.unwrap_or(WIDTH);
            if !(20..=WIDTH).contains(&wide) {
                return Err("its width is 20 to 600 pixels".into());
            }
            let img = format!(
                "<img src=\"{}\" alt=\"{}\" width=\"{wide}\" style=\"width:100%;max-width:{wide}px;height:auto;border:0\">",
                address(url, true)?,
                escape(alt.trim())
            );
            let inside = if link.trim().is_empty() {
                img
            } else {
                format!("<a href=\"{}\">{img}</a>", address(link, false)?)
            };
            cell(*align, "", &inside)
        }
        Block::Divider => cell(
            Align::Left,
            "",
            "<hr style=\"border:0;border-top:1px solid #d9dee4;margin:0\">",
        ),
        Block::Spacer { height } => {
            let h = height.unwrap_or(24);
            if !(4..=120).contains(&h) {
                return Err("its height is 4 to 120 pixels".into());
            }
            format!(
                "<tr><td style=\"height:{h}px;line-height:{h}px;font-size:0\">&nbsp;</td></tr>\n"
            )
        }
        Block::Columns { columns } => {
            if !(2..=3).contains(&columns.len()) {
                return Err("needs two or three columns".into());
            }
            let each = WIDTH / u32::try_from(columns.len()).unwrap_or(2);
            let mut out = String::new();
            for (i, c) in columns.iter().enumerate() {
                let inside = rows(&c.blocks, accent, false)
                    .map_err(|why| format!("in column {}, {why}", i + 1))?;
                let _ = write!(
                    out,
                    "<div style=\"display:inline-block;width:100%;max-width:{each}px;vertical-align:top\">\
<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\">\n{inside}</table></div>"
                );
            }
            format!("<tr><td style=\"font-size:0;text-align:center\">{out}</td></tr>\n")
        }
    })
}

fn rows(blocks: &[Block], accent: &str, outer: bool) -> Result<String, String> {
    let mut out = String::new();
    for (i, b) in blocks.iter().enumerate() {
        let done = if !outer && matches!(b, Block::Columns { .. }) {
            Err("columns cannot stand in a column".to_owned())
        } else {
            row(b, accent)
        };
        out.push_str(&done.map_err(|why| format!("block {} ({}): {why}", i + 1, b.name()))?);
    }
    Ok(out)
}

fn count(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|b| match b {
            Block::Columns { columns } => {
                1 + columns.iter().map(|c| count(&c.blocks)).sum::<usize>()
            }
            _ => 1,
        })
        .sum()
}

/// The email's HTML; Err says in words which block is wrong.
pub fn html(d: &Design) -> Result<String, String> {
    let accent = color(&d.color, INK, "The colour of buttons and links")?;
    let back = color(&d.background, "", "The colour behind the email")?;
    if d.blocks.is_empty() {
        return Err("Add at least one block".into());
    }
    if count(&d.blocks) > BLOCKS_MAX {
        return Err(format!("An email has at most {BLOCKS_MAX} blocks"));
    }
    let inside = rows(&d.blocks, &accent, true).map_err(|why| {
        let mut c = why.chars();
        c.next()
            .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
    })?;
    let behind = if back.is_empty() {
        String::new()
    } else {
        format!(" style=\"background:{back}\"")
    };
    let out = format!(
        "<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\"{behind}><tr><td align=\"center\">\n\
<table role=\"presentation\" width=\"{WIDTH}\" cellpadding=\"0\" cellspacing=\"0\" style=\"width:100%;max-width:{WIDTH}px;\
background:#ffffff;color:{INK};font-family:Arial,Helvetica,sans-serif\">\n{inside}</table>\n</td></tr></table>"
    );
    if out.chars().count() > BODY_MAX {
        return Err(format!(
            "The email is {} characters as HTML; at most {BODY_MAX} fit. Shorten it or take out blocks",
            out.chars().count()
        ));
    }
    Ok(out)
}

/// A template on its way to be saved: the HTML follows the blocks, and HTML changed by hand ends them.
pub fn prepare(was: Option<&Map<String, Value>>, values: &mut Map<String, Value>) -> ApiResult<()> {
    let design = text(values, "design");
    if design.is_empty() {
        return Ok(());
    }
    if text(values, "channel") != "email" {
        return Err(refuse("Only an email can be made of blocks."));
    }
    if let Some(was) = was
        && text(was, "design") == design
        && text(was, "body") != text(values, "body")
    {
        values.insert("design".into(), Value::Null);
        return Ok(());
    }
    let d: Design = serde_json::from_str(&design)
        .map_err(|e| refuse(format!("The blocks could not be read: {e}")))?;
    values.insert("body".into(), json!(html(&d).map_err(refuse)?));
    Ok(())
}

/// Gives a template this design (and subject), for AI apps. Variables that are new are added without a sample.
pub async fn save(
    records: &Records,
    org: &str,
    id: &str,
    design: &Design,
    subject: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    let now = routes::template(records, org, id).await?;
    let mut values = now.values.clone();
    let mut design = design.clone();
    if design.color.trim().is_empty() {
        INK.clone_into(&mut design.color);
    }
    let raw = serde_json::to_string(&design).map_err(|e| ApiError::internal(&e))?;
    values.insert("design".into(), json!(raw));
    values.insert("mjml".into(), Value::Null);
    if !subject.trim().is_empty() {
        values.insert("subject".into(), json!(subject.trim()));
    }
    prepare(None, &mut values)?;
    let mut known = rules::template_variables(&text(&values, "variables"));
    let used = format!("{}\n{}", text(&values, "subject"), text(&values, "body"));
    for key in rules::detect_variables(&used) {
        if known.iter().all(|v| v.key != key) {
            known.push(rules::Variable {
                key,
                description: String::new(),
                sample: String::new(),
            });
        }
    }
    let known = serde_json::to_string(&known).map_err(|e| ApiError::internal(&e))?;
    values.insert("variables".into(), json!(known));
    match records
        .update(org, "templates", id, &values, now.version, actor)
        .await?
    {
        Outcome::Done(r) => Ok(json!({ "template": r })),
        Outcome::Conflict(r) => Err(ApiError::conflict(r.json())),
        Outcome::NotFound => Err(ApiError::not_found("This template no longer exists.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(v: Value) -> Result<String, String> {
        html(&serde_json::from_value(v).unwrap())
    }

    fn one(block: Value) -> Result<String, String> {
        made(json!({ "blocks": [block] }))
    }

    #[test]
    fn writes_every_block() {
        let out = made(json!({ "color": "#ffcc00", "background": "#f4f5f7", "blocks": [
            { "type": "heading", "text": "Hi {{name}}", "align": "center" },
            { "type": "text", "text": "Your **order** is <here> & [on its way](https://acme.com/t?a=1&b=2).\r\nThanks\n\n\n\n- one\n- two" },
            { "type": "button", "label": "Track it", "url": "{{link}}", "align": "right" },
            { "type": "image", "url": "https://acme.com/a.png", "alt": "A \"box\"", "link": "https://acme.com", "width": 200 },
            { "type": "divider" },
            { "type": "spacer" },
            { "type": "columns", "columns": [{ "blocks": [{ "type": "text", "text": "Left" }] }, { "blocks": [{ "type": "image", "url": "{{photo}}" }] }] },
        ] }))
        .unwrap();
        for part in [
            "style=\"background:#f4f5f7\"",
            "text-align:center;font-size:22px",
            "Hi {{name}}",
            "<p style=\"margin:0 0 12px\">Your <strong>order</strong> is &lt;here&gt; &amp; <a href=\"https://acme.com/t?a=1&amp;b=2\" style=\"color:#ffcc00\">on its way</a>.<br>Thanks</p>",
            "<li>one</li><li>two</li>",
            // Dark letters on a light button.
            "<a href=\"{{link}}\" style=\"display:inline-block;padding:12px 20px;background:#ffcc00;color:#1f2933",
            "<a href=\"https://acme.com\"><img src=\"https://acme.com/a.png\" alt=\"A &quot;box&quot;\" width=\"200\"",
            "<hr ",
            "height:24px",
            "max-width:300px",
            "<img src=\"{{photo}}\" alt=\"\" width=\"600\"",
        ] {
            assert!(out.contains(part), "{part}\n{out}");
        }
        assert_eq!(
            out.matches("<table").count(),
            out.matches("</table>").count()
        );
    }

    #[test]
    fn names_the_block_that_is_wrong() {
        for (block, why) in [
            (
                json!({ "type": "heading", "text": " " }),
                "Block 1 (Heading): needs a text",
            ),
            (
                json!({ "type": "text", "text": "x".repeat(5_001) }),
                "Block 1 (Text): is longer than 5000 characters",
            ),
            (
                json!({ "type": "text", "text": "[x](javascript:alert)" }),
                "Block 1 (Text): its link must start with",
            ),
            (
                json!({ "type": "button", "label": "Go", "url": "" }),
                "Block 1 (Button): needs an address",
            ),
            (
                json!({ "type": "button", "label": "Go", "url": "javascript:alert(1)" }),
                "its link must start with",
            ),
            (
                json!({ "type": "button", "label": "Go", "url": "https://a b" }),
                "its link must start with",
            ),
            (
                json!({ "type": "button", "label": "", "url": "tel:+91" }),
                "needs a text on it",
            ),
            (
                json!({ "type": "image", "url": "http://acme.com/a.png" }),
                "Block 1 (Picture): its address must start with https://",
            ),
            (
                json!({ "type": "image", "url": "https://acme.com/a.png", "width": 900 }),
                "20 to 600",
            ),
            (json!({ "type": "spacer", "height": 500 }), "4 to 120"),
            (
                json!({ "type": "columns", "columns": [] }),
                "two or three columns",
            ),
            (
                json!({ "type": "columns", "columns": [{ "blocks": [] }, { "blocks": [{ "type": "button", "label": "x", "url": "x" }] }] }),
                "Block 1 (Columns): in column 2, block 1 (Button): its link",
            ),
            (
                json!({ "type": "columns", "columns": [{ "blocks": [{ "type": "columns", "columns": [] }] }, { "blocks": [] }] }),
                "columns cannot stand in a column",
            ),
        ] {
            let got = one(block).unwrap_err();
            assert!(got.contains(why), "{got} / {why}");
        }
        for (design, why) in [
            (json!({}), "at least one block"),
            (
                json!({ "color": "red", "blocks": [{ "type": "divider" }] }),
                "buttons and links must be a colour",
            ),
            (
                json!({ "background": "#12", "blocks": [{ "type": "divider" }] }),
                "behind the email must be a colour",
            ),
            (
                json!({ "blocks": vec![json!({ "type": "divider" }); 61] }),
                "at most 60 blocks",
            ),
            (
                json!({ "blocks": vec![json!({ "type": "text", "text": "x".repeat(4_000) }); 3] }),
                "at most 10000 fit",
            ),
        ] {
            let got = made(design).unwrap_err();
            assert!(got.contains(why), "{got} / {why}");
        }
    }

    #[test]
    fn white_letters_on_a_dark_button() {
        let out =
            one(json!({ "type": "button", "label": "Go", "url": "mailto:a@acme.com" })).unwrap();
        assert!(out.contains("background:#1f2933;color:#ffffff"), "{out}");
    }
}
