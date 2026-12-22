//! Emails made of blocks: a campaign keeps its blocks (`design`), the organization its look (logo, colours, letters,
//! closing lines), and the two become the HTML that is sent. It is written the way mail programs read it: tables and
//! styles on every element, nothing that has to be loaded except pictures.

use crate::campaigns::{self, Person, text_to_html};
use crate::common::{every, fields, keep_settings, manager, save, settings, viewer};
use crate::own_fields::{self, OwnFields};
use crate::util::text;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use portal_engine::error::ApiResult;
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::http::AppState;
use portal_engine::mail::escape;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The message format of a campaign made of blocks.
pub const MODE: &str = "blocks";
const KIND: &str = "email-theme";
const MOST_BLOCKS: usize = 30;
/// Room for the tracked addresses and the unsubscribe line ([`campaigns::MAX_MESSAGE`]).
const LONGEST: usize = 9_000;
const KINDS: [&str; 7] = [
    "title", "text", "button", "picture", "beside", "line", "space",
];
const FONTS: [(&str, &str); 5] = [
    ("arial", "Arial,Helvetica,sans-serif"),
    ("verdana", "Verdana,Geneva,sans-serif"),
    ("trebuchet", "'Trebuchet MS',Tahoma,sans-serif"),
    ("georgia", "Georgia,'Times New Roman',serif"),
    ("courier", "'Courier New',Courier,monospace"),
];

/// How every email made of blocks looks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Theme {
    /// The https:// address of the logo; empty for none.
    pub logo: String,
    /// What the logo says, for people who do not see it.
    pub logo_alt: String,
    /// Its width in pixels, 40 to 560.
    pub logo_width: i64,
    /// left or center.
    pub logo_align: String,
    /// Colours like #1565c0.
    pub background: String,
    pub paper: String,
    pub ink: String,
    pub accent: String,
    /// arial, verdana, trebuchet, georgia or courier.
    pub font: String,
    /// Round corners of buttons and the paper, 0 to 24 pixels.
    pub round: i64,
    /// The last lines of every email: who you are and where.
    pub footer: String,
    /// The profile links of the organization's social accounts, under the footer: name and address. Read from the
    /// accounts whenever the look is used; never saved with it.
    #[serde(skip)]
    pub profiles: Vec<(String, String)>,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            logo: String::new(),
            logo_alt: String::new(),
            logo_width: 140,
            logo_align: "left".into(),
            background: "#f3f4f6".into(),
            paper: "#ffffff".into(),
            ink: "#1f2937".into(),
            accent: "#1565c0".into(),
            font: "arial".into(),
            round: 6,
            footer: String::new(),
            profiles: Vec::new(),
        }
    }
}

/// One block; what it uses depends on its kind.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Block {
    /// title, text, button, picture, beside (a picture with words next to it), line or space.
    pub kind: String,
    /// The words of a title, and the heading of "beside".
    pub title: String,
    /// The words of "text" and "beside": empty lines make paragraphs, addresses become links.
    pub text: String,
    /// What a button says.
    pub label: String,
    /// Where a button or a picture leads.
    pub link: String,
    /// The https:// address of a picture.
    pub picture: String,
    /// What the picture shows, for people who do not see it.
    pub alt: String,
    /// left, center or right.
    pub align: String,
    /// small, medium or large: of a title, a space or a picture.
    pub size: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Design {
    /// Leaves out the logo of the theme.
    pub no_logo: bool,
    pub blocks: Vec<Block>,
}

fn colour(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit())
}

/// Black or white, whichever is read better on a colour.
fn on(c: &str) -> &'static str {
    let part = |at: usize| {
        let v = f64::from(u8::from_str_radix(&c[at..at + 2], 16).unwrap_or(0)) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let light = 0.2126 * part(1) + 0.7152 * part(3) + 0.0722 * part(5);
    // Where both have the same contrast.
    if light > 0.179 { "#000000" } else { "#ffffff" }
}

fn picture_at(url: &str) -> bool {
    url.starts_with("https://") && !url.contains(char::is_whitespace)
}

fn leads(url: &str) -> bool {
    let known = ["https://", "http://", "mailto:", "tel:"];
    known.iter().any(|p| url.starts_with(p)) && !url.contains(char::is_whitespace)
}

impl Theme {
    fn tidy(mut self) -> Self {
        for s in [&mut self.logo, &mut self.logo_alt, &mut self.footer] {
            *s = s.trim().to_owned();
        }
        for c in [
            &mut self.background,
            &mut self.paper,
            &mut self.ink,
            &mut self.accent,
        ] {
            *c = c.trim().to_lowercase();
        }
        self
    }

    fn problems(&self) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        if !self.logo.is_empty() && !picture_at(&self.logo) {
            out.push(("logo", "Use an address that starts with https://"));
        }
        if !self.logo.is_empty() && self.logo_alt.is_empty() {
            out.push(("logoAlt", "Say what the logo says"));
        }
        if self.logo_alt.chars().count() > 120 {
            out.push(("logoAlt", "Keep it under 120 characters"));
        }
        if !(40..=560).contains(&self.logo_width) {
            out.push(("logoWidth", "Pick a width from 40 to 560"));
        }
        if !["left", "center"].contains(&self.logo_align.as_str()) {
            out.push(("logoAlign", "Pick left or center"));
        }
        for (k, c) in [
            ("background", &self.background),
            ("paper", &self.paper),
            ("ink", &self.ink),
            ("accent", &self.accent),
        ] {
            if !colour(c) {
                out.push((k, "Pick a colour, like #1565c0"));
            }
        }
        if !FONTS.iter().any(|(k, _)| *k == self.font) {
            out.push(("font", "Pick one of the fonts"));
        }
        if !(0..=24).contains(&self.round) {
            out.push(("round", "Pick 0 to 24"));
        }
        if self.footer.chars().count() > 600 {
            out.push(("footer", "Keep it under 600 characters"));
        }
        out
    }
}

impl Block {
    /// What is missing, if anything.
    fn problem(&self) -> Option<&'static str> {
        let none = |s: &str| s.trim().is_empty();
        let seen = matches!(self.kind.as_str(), "picture" | "beside");
        match self.kind.as_str() {
            k if !KINDS.contains(&k) => Some("Pick what it is"),
            "title" if none(&self.title) => Some("Write the title"),
            "text" | "beside" if none(&self.text) => Some("Write the text"),
            "button" if none(&self.label) => Some("Say what the button does"),
            "button" if none(&self.link) => Some("Say where the button leads"),
            _ if seen && !picture_at(self.picture.trim()) => {
                Some("Give the picture's address, starting with https://")
            }
            _ if seen && none(&self.alt) => Some("Say what the picture shows"),
            _ if !none(&self.link) && !leads(self.link.trim()) => {
                Some("Use a link that starts with https://, mailto: or tel:")
            }
            _ => None,
        }
    }
}

impl Design {
    pub fn problem(&self) -> Option<String> {
        if self.blocks.is_empty() {
            return Some("Add at least one block".into());
        }
        if self.blocks.len() > MOST_BLOCKS {
            return Some(format!("Use at most {MOST_BLOCKS} blocks"));
        }
        let wrong = |(i, b): (usize, &Block)| Some(format!("Block {}: {}", i + 1, b.problem()?));
        self.blocks.iter().enumerate().find_map(wrong)
    }
}

/// One size of three.
fn size(of: &str, small: i64, medium: i64, large: i64) -> i64 {
    match of {
        "small" => small,
        "large" => large,
        _ => medium,
    }
}

fn align(of: &str) -> &str {
    match of {
        "center" | "right" => of,
        _ => "left",
    }
}

/// Paragraphs whose space below does not depend on the mail program.
fn words(text: &str, accent: &str) -> String {
    text_to_html(text)
        .replace("<p>", "<p style=\"margin:0 0 12px\">")
        .replace("<a ", &format!("<a style=\"color:{accent}\" "))
}

fn image(b: &Block, width: i64) -> String {
    let img = format!(
        "<img src=\"{}\" alt=\"{}\" width=\"{width}\" style=\"max-width:100%;height:auto;border:0\">",
        escape(b.picture.trim()),
        escape(b.alt.trim())
    );
    if b.link.trim().is_empty() {
        img
    } else {
        format!("<a href=\"{}\">{img}</a>", escape(b.link.trim()))
    }
}

fn block(b: &Block, t: &Theme) -> String {
    let cell = |style: &str, inner: &str| {
        format!(
            "<tr><td align=\"{}\" style=\"padding:8px 24px;{style}\">{inner}</td></tr>",
            align(&b.align)
        )
    };
    match b.kind.as_str() {
        "title" => cell(
            "",
            &format!(
                "<h{n} style=\"margin:0;font-size:{}px;line-height:1.25\">{}</h{n}>",
                size(&b.size, 18, 24, 32),
                escape(b.title.trim()),
                n = if b.size == "small" { 2 } else { 1 }
            ),
        ),
        "text" => cell("", &words(&b.text, &t.accent)),
        "button" => cell(
            "",
            &format!(
                "<a href=\"{}\" style=\"display:inline-block;padding:13px 22px;background:{};color:{};border-radius:{}px;text-decoration:none;font-weight:bold\">{}</a>",
                escape(b.link.trim()),
                t.accent,
                on(&t.accent),
                t.round,
                escape(b.label.trim())
            ),
        ),
        "picture" => cell("", &image(b, size(&b.size, 200, 360, 552))),
        "beside" => {
            let head = if b.title.trim().is_empty() {
                String::new()
            } else {
                format!(
                    "<h2 style=\"margin:0 0 6px;font-size:18px\">{}</h2>",
                    escape(b.title.trim())
                )
            };
            let width = size(&b.size, 120, 180, 240);
            let picture = format!(
                "<td width=\"{width}\" valign=\"top\">{}</td>",
                image(b, width)
            );
            let said = format!(
                "<td valign=\"top\" align=\"left\" style=\"padding:0 12px\">{head}{}</td>",
                words(&b.text, &t.accent)
            );
            let both = if b.align == "right" {
                said + &picture
            } else {
                picture + &said
            };
            cell(
                "",
                &format!(
                    "<table width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" role=\"presentation\"><tr>{both}</tr></table>"
                ),
            )
        }
        "line" => cell("", "<hr style=\"border:0;border-top:1px solid #d1d5db\">"),
        _ => format!(
            "<tr><td style=\"height:{}px;line-height:1px\">&nbsp;</td></tr>",
            size(&b.size, 12, 24, 48)
        ),
    }
}

/// The email as a page, its personal fields still in place.
pub fn html(d: &Design, t: &Theme) -> String {
    let font = FONTS
        .iter()
        .find(|(k, _)| *k == t.font)
        .unwrap_or(&FONTS[0])
        .1;
    let mut rows = String::new();
    if !t.logo.is_empty() && !d.no_logo {
        rows.push_str(&format!(
            "<tr><td align=\"{}\" style=\"padding:20px 24px 8px\"><img src=\"{}\" alt=\"{}\" width=\"{}\" style=\"max-width:100%;height:auto;border:0\"></td></tr>",
            align(&t.logo_align), escape(&t.logo), escape(&t.logo_alt), t.logo_width
        ));
    }
    rows.extend(d.blocks.iter().map(|b| block(b, t)));
    if !t.footer.is_empty() {
        rows.push_str(&format!(
            "<tr><td style=\"padding:16px 24px;font-size:12px\">{}</td></tr>",
            words(&t.footer, &t.accent)
        ));
    }
    if !t.profiles.is_empty() {
        let links: Vec<String> = t
            .profiles
            .iter()
            .map(|(name, url)| {
                format!(
                    "<a style=\"color:{}\" href=\"{}\">{}</a>",
                    t.accent,
                    escape(url),
                    escape(name)
                )
            })
            .collect();
        rows.push_str(&format!(
            "<tr><td style=\"padding:8px 24px 16px;font-size:12px\">{}</td></tr>",
            links.join(" &middot; ")
        ));
    }
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"></head>\
         <body style=\"margin:0;padding:16px 0;background:{};font-family:{font};font-size:15px;line-height:1.5;color:{}\">\
         <table role=\"presentation\" align=\"center\" width=\"600\" cellpadding=\"0\" cellspacing=\"0\" \
         style=\"max-width:100%;margin:0 auto;background:{};border-radius:{}px\">{rows}</table></body></html>",
        t.background, t.ink, t.paper, t.round
    )
}

/// The profile links of the active social accounts that have one: the network's name and the address.
pub async fn profile_links(records: &Records, org: &str) -> ApiResult<Vec<(String, String)>> {
    let mut found: Vec<(String, String)> = every(records, org, "channels")
        .await?
        .iter()
        .filter(|a| a.values.get("active").and_then(Value::as_bool) != Some(false))
        .filter_map(|a| {
            let url = text(&a.values, "profileUrl").filter(|u| picture_at(u))?;
            let network = text(&a.values, "network").unwrap_or_default();
            let name = if network.is_empty() {
                text(&a.values, "name").unwrap_or_else(|| "Profile".into())
            } else {
                crate::api_insights::network_name(&network)
            };
            Some((name, url))
        })
        .collect();
    found.sort();
    found.dedup();
    Ok(found)
}

pub async fn theme(records: &Records, org: &str) -> ApiResult<Theme> {
    let mut t: Theme = settings(records, org, KIND).await?;
    t.profiles = profile_links(records, org).await?;
    Ok(t)
}

/// Reads a campaign's blocks, or says what is wrong with them.
fn read(design: &str) -> Result<Design, String> {
    let d: Design = serde_json::from_str(design)
        .map_err(|e| format!("This is not a design: {}", e.to_string().replace('"', "'")))?;
    d.problem().map_or(Ok(d), Err)
}

/// Writes the message of a campaign made of blocks; false when it is made in another way.
fn write(values: &mut Map<String, Value>, t: &Theme) -> Result<bool, String> {
    if text(values, "bodyMode").as_deref() != Some(MODE) {
        values.remove("design");
        return Ok(false);
    }
    let d = read(&text(values, "design").unwrap_or_default())?;
    let page = html(&d, t);
    let long = page.chars().count();
    if long > LONGEST {
        return Err(format!(
            "With its look this email has {long} characters, and {LONGEST} fit. Take something out."
        ));
    }
    values.insert("body".into(), json!(page));
    Ok(true)
}

pub async fn on_write(records: &Records, d: &mut Draft) -> ApiResult<()> {
    let writes = matches!(d.kind, WriteKind::Create | WriteKind::Update);
    // What was launched or waits for approval stays as it is (the guard let only other fields change).
    let set = !d.was("launchedAt").is_empty() || d.was("status") == "pending-approval";
    if d.module != "campaigns" || !writes || set {
        return Ok(());
    }
    let t = theme(records, &d.org).await?;
    write(&mut d.values, &t).map_err(|why| fields(&[("design", why)]))?;
    Ok(())
}

/// Keeps the look, and writes the campaigns again that did not go out yet.
async fn keep(records: &Records, org: &str, t: Theme, by: &str) -> ApiResult<Value> {
    let mut t = t.tidy();
    let problems = t.problems();
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    t.profiles = profile_links(records, org).await?;
    keep_settings(records, org, KIND, &t, by).await?;
    let mut changed = 0;
    for c in every(records, org, "campaigns").await? {
        let open = text(&c.values, "status").as_deref() == Some("planned")
            && text(&c.values, "launchedAt").is_none();
        let mut next = c.values.clone();
        // One that became too long keeps the look it had.
        if open && write(&mut next, &t) == Ok(true) && next != c.values {
            save(records, org, "campaigns", &c, next, by).await?;
            changed += 1;
        }
    }
    Ok(json!({ "theme": t, "changed": changed }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
struct Look {
    design: Design,
    /// Another look than the organization's, to try it.
    theme: Option<Theme>,
}

/// The email with the names of its personal fields where their values will be, its length, and what is missing.
async fn preview(records: &Records, org: &str, l: Look) -> ApiResult<Value> {
    let t = match l.theme {
        Some(t) => {
            let mut t = t.tidy();
            let problems = t.problems();
            if !problems.is_empty() {
                return Err(fields(&problems));
            }
            t.profiles = profile_links(records, org).await?;
            t
        }
        None => theme(records, org).await?,
    };
    let own: OwnFields = own_fields::own(records, org).await?;
    let page = html(&l.design, &t);
    let named: Person = own_fields::all(&own)
        .iter()
        .map(|f| {
            let of = |k: &str| f[k].as_str().unwrap_or_default().to_owned();
            (of("key"), format!("[{}]", of("label")))
        })
        .collect();
    Ok(json!({
        "html": campaigns::fill(&page, &named, true), "size": page.chars().count(), "most": LONGEST, "problem": l.design.problem(),
    }))
}

// ---- Routes ----

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/email-theme", get(theme_route).put(keep_route))
        .route("/o/{org}/email-design/preview", post(preview_route))
}

async fn theme_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(json!(theme(&st.records, &org).await?)))
}

async fn keep_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(t): Json<Theme>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(keep(&st.records, &org, t, &who.email).await?))
}

async fn preview_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(l): Json<Look>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(preview(&st.records, &org, l).await?))
}

// ---- MCP ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_email_theme",
            "The logo, colours, font and closing lines of every campaign email made of blocks.",
            |c: ToolCall, _: Nothing| async move { Ok(json!(theme(&c.state.records, &c.org).await?)) },
        ),
        McpTool::read(
            "preview_email_design",
            "The HTML of an email made of blocks, with its length and what is missing. To use it, save the campaign with bodyMode \"blocks\" and the same design as JSON text in its `design`.",
            |c: ToolCall, l: Look| async move { preview(&c.state.records, &c.org, l).await },
        ),
        McpTool::write(
            "update_email_theme",
            "Changes the look of every email made of blocks, also of campaigns that were not launched yet. Read it first: it is replaced as a whole.",
            |c: ToolCall, t: Theme| async move {
                keep(&c.state.records, &c.org, t, &c.actor.email).await
            },
        )
        .confirmed(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ORG, world};
    use axum::http::{Method, StatusCode};

    const THEME: &str = "/email-theme";
    const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

    fn b(kind: &str, more: Value) -> Block {
        let mut v = json!({ "kind": kind });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        serde_json::from_value(v).unwrap()
    }

    fn all_kinds() -> Design {
        let picture = json!({ "picture": "https://cdn.example/a.png?x=1&y=2", "alt": "A \"cake\"", "link": "https://shop.example/cake" });
        let mut beside = picture.clone();
        beside["title"] = json!("Fresh");
        beside["text"] = json!("Baked at 5");
        let mut right = beside.clone();
        right["align"] = json!("right");
        right["title"] = json!("");
        Design {
            no_logo: false,
            blocks: vec![
                b(
                    "title",
                    json!({ "title": "Hi {{first_name|there}} <3", "size": "large", "align": "center" }),
                ),
                b(
                    "text",
                    json!({ "text": "One\n\nSee https://shop.example/menu" }),
                ),
                b(
                    "button",
                    json!({ "label": "Order", "link": "https://shop.example/order", "align": "javascript" }),
                ),
                b("picture", picture),
                b("beside", beside),
                b("beside", right),
                b("line", json!({})),
                b("space", json!({ "size": "small" })),
            ],
        }
    }

    #[test]
    fn blocks_become_an_email_every_program_reads() {
        let d = all_kinds();
        assert_eq!(d.problem(), None);
        let t = Theme {
            logo: "https://cdn.example/logo.png".into(),
            logo_alt: "Acme".into(),
            accent: "#f9a825".into(),
            footer: "Acme, 1 Lake Road".into(),
            font: "georgia".into(),
            ..Theme::default()
        };
        let page = html(&d, &t);
        for part in [
            "alt=\"Acme\" width=\"140\"",
            "<h1 style=\"margin:0;font-size:32px;line-height:1.25\">Hi {{first_name|there}} &lt;3</h1>",
            "<a style=\"color:#f9a825\" href=\"https://shop.example/menu\">",
            "background:#f9a825;color:#000000",
            "<td align=\"left\" style=\"padding:8px 24px;\"><a href=\"https://shop.example/order\"",
            "<a href=\"https://shop.example/cake\"><img src=\"https://cdn.example/a.png?x=1&amp;y=2\" alt=\"A &quot;cake&quot;\" width=\"360\"",
            "<h2 style=\"margin:0 0 6px;font-size:18px\">Fresh</h2>",
            "height:12px",
            "Acme, 1 Lake Road",
            "font-family:Georgia",
        ] {
            assert!(page.contains(part), "{part}\n{page}");
        }
        assert!(
            !html(
                &Design {
                    no_logo: true,
                    ..d.clone()
                },
                &t
            )
            .contains("logo.png")
        );
        assert!(!page.contains("Instagram"));
        let social = Theme {
            profiles: vec![
                (
                    "Instagram".into(),
                    "https://instagram.com/acme?a=1&b=2".into(),
                ),
                ("Acme <fan>".into(), "https://fans.example/acme".into()),
            ],
            ..t.clone()
        };
        let with = html(&d, &social);
        assert!(with.contains("<a style=\"color:#f9a825\" href=\"https://instagram.com/acme?a=1&amp;b=2\">Instagram</a> &middot; <a style=\"color:#f9a825\" href=\"https://fans.example/acme\">Acme &lt;fan&gt;</a>"), "{with}");
        // Every link is a link of the campaign, so clicks are counted.
        assert_eq!(campaigns::links_of(&page).len(), 3);
        assert_eq!((on("#1565c0"), on("#ffffff")), ("#ffffff", "#000000"));
    }

    #[test]
    fn says_what_a_block_needs() {
        for (kind, more, why) in [
            ("video", json!({}), "Pick what it is"),
            ("title", json!({ "title": " " }), "title"),
            ("beside", json!({}), "text"),
            ("button", json!({}), "does"),
            ("button", json!({ "label": "Go" }), "leads"),
            (
                "button",
                json!({ "label": "Go", "link": "javascript:alert(1)" }),
                "https://",
            ),
            (
                "picture",
                json!({ "picture": "http://a.example/a.png" }),
                "https://",
            ),
            (
                "picture",
                json!({ "picture": "https://a.example/a.png" }),
                "shows",
            ),
        ] {
            let d = Design {
                no_logo: false,
                blocks: vec![b("line", json!({})), b(kind, more)],
            };
            let said = d.problem().unwrap();
            assert!(
                said.starts_with("Block 2: ") && said.contains(why),
                "{said}"
            );
        }
        assert!(Design::default().problem().is_some());
        let many = Design {
            no_logo: false,
            blocks: vec![Block::default(); 31],
        };
        assert!(many.problem().unwrap().contains("30"));
        assert!(read("{\"x\":1}").unwrap_err().contains("not a design"));
    }

    #[tokio::test]
    async fn campaigns_made_of_blocks_follow_the_look() {
        let w = world().await;
        let look = json!({ "accent": "#0B3D2E", "footer": "Acme", "logo": "https://cdn.example/l.png", "logoAlt": "Acme" });
        w.refused(
            &w.member,
            Method::PUT,
            THEME,
            Some(look.clone()),
            StatusCode::FORBIDDEN,
        )
        .await;
        let bad = json!({ "accent": "red", "logo": "http://x", "logoWidth": 9, "logoAlign": "top", "font": "comic", "round": 99, "footer": "x".repeat(601) });
        let e = w
            .refused(&w.owner, Method::PUT, THEME, Some(bad), BAD)
            .await;
        for k in [
            "accent",
            "logo",
            "logoAlt",
            "logoWidth",
            "logoAlign",
            "font",
            "round",
            "footer",
        ] {
            assert!(e["fields"][k].is_string(), "{k}: {e}");
        }
        w.ok(&w.owner, Method::PUT, THEME, Some(look.clone())).await;
        assert_eq!(
            w.ok(&w.member, Method::GET, THEME, None).await["accent"],
            "#0b3d2e"
        );

        // The composer sees it before it is saved.
        let path = "/email-design/preview";
        let body = json!({ "design": all_kinds() });
        let p = w.ok(&w.member, Method::POST, path, Some(body)).await;
        let page = p["html"].as_str().unwrap();
        assert!(
            page.contains("Hi [First name]") && page.contains("#0b3d2e"),
            "{p}"
        );
        assert!(p["problem"].is_null() && p["size"].as_u64().unwrap() > 1000);
        let body = json!({ "design": {}, "theme": { "accent": "#ff0000" } });
        let p = w.ok(&w.member, Method::POST, path, Some(body)).await;
        assert_eq!(p["problem"], "Add at least one block");
        let body = json!({ "theme": { "accent": "red" } });
        w.refused(&w.member, Method::POST, path, Some(body), BAD)
            .await;

        // Saved through the campaign's own form.
        let m = "/m/campaigns";
        let values = |design: &str| json!({ "values": { "name": "Cake", "channel": "email", "status": "planned", "subject": "Cake", "bodyMode": "blocks", "design": design, "body": "ignored" } });
        for (design, why) in [("", "not a design"), ("{\"blocks\":[]}", "at least one")] {
            let e = w
                .refused(&w.member, Method::POST, m, Some(values(design)), BAD)
                .await;
            assert!(e["fields"]["design"].as_str().unwrap().contains(why), "{e}");
        }
        let long = Design {
            no_logo: false,
            blocks: vec![b("text", json!({ "text": "word ".repeat(1800) }))],
        };
        let long = serde_json::to_string(&long).unwrap();
        let e = w
            .refused(&w.member, Method::POST, m, Some(values(&long)), BAD)
            .await;
        assert!(
            e["fields"]["design"].as_str().unwrap().contains("9000 fit"),
            "{e}"
        );
        let design = serde_json::to_string(&all_kinds()).unwrap();
        let c = w
            .refused(
                &w.member,
                Method::POST,
                m,
                Some(values(&design)),
                StatusCode::CREATED,
            )
            .await;
        assert!(c["values"]["body"].as_str().unwrap().contains("#0b3d2e"));
        let id = c["id"].as_str().unwrap();
        let p = w
            .ok(
                &w.member,
                Method::GET,
                &format!("/campaigns/{id}/preview"),
                None,
            )
            .await;
        assert!(
            p["body"].as_str().unwrap().contains("Hi there &lt;3"),
            "{p}"
        );
        assert!(p["problems"]["body"].is_null(), "{p}");

        // Another look reaches what did not go out yet, and only that.
        let sent = json!({ "name": "Old", "channel": "email", "status": "completed", "launchedAt": "2026-12-01T10:00:00Z", "bodyMode": "blocks", "design": design, "body": "as it was" });
        let sent = w.seed("campaigns", sent).await;
        let mut mcp = w.h.mcp().await;
        let args = json!({ "org": ORG, "reason": "asked by the owner", "confirm": true, "accent": "#aa0000" });
        let r = mcp.call("update_email_theme", args).await.unwrap();
        assert_eq!(r["changed"], 1);
        assert!(
            w.values("campaigns", id).await["body"]
                .as_str()
                .unwrap()
                .contains("#aa0000")
        );
        assert_eq!(w.values("campaigns", &sent).await["body"], "as it was");
        let r = mcp
            .call("get_email_theme", json!({ "org": ORG }))
            .await
            .unwrap();
        assert_eq!(r["accent"], "#aa0000");
        let args = json!({ "org": ORG, "design": all_kinds() });
        assert!(mcp.call("preview_email_design", args).await.unwrap()["problem"].is_null());

        // Written in another way, the blocks go.
        let plain = json!({ "version": w.ok(&w.owner, Method::GET, &format!("{m}/{id}"), None).await["version"],
            "values": { "name": "Cake", "channel": "email", "status": "planned", "bodyMode": "text", "design": design, "body": "Hi" } });
        let c = w
            .ok(&w.member, Method::PUT, &format!("{m}/{id}"), Some(plain))
            .await;
        assert!(c["values"]["design"].is_null(), "{c}");
        assert_eq!(c["values"]["body"], "Hi");

        // Another organization has its own look.
        let eve = w.eve().await;
        let there = format!("/api/o/other{THEME}");
        let (_, v) = w.h.call(Method::GET, &there, None, Some(&eve)).await;
        assert_eq!(v["accent"], "#1565c0");
        let here = format!("/api/o/{ORG}{path}");
        let (s, _) =
            w.h.call(Method::POST, &here, Some(json!({})), Some(&eve))
                .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        w.h.drop().await;
    }
}
