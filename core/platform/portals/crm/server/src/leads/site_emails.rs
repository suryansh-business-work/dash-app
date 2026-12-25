//! "Find emails": reads the home page and the contact pages of a lead's or a company's website and lists the email
//! addresses written there. A page the site's `robots.txt` closes to us is not read. Nothing is saved until somebody
//! picks addresses: on a lead they become its contacts, on a company its email addresses.

use crate::leads::model::{self, Contact, contacts_of};
use crate::leads::{service, web, website};
use crate::quality::providers::{Outside, maps_listing};
use crate::rules::{email_key, text};
use crate::sales;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use portal_engine::values::is_email;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

/// The most pages one search reads, and the most addresses it lists.
const PAGES: usize = 8;
const FOUND: usize = 30;
/// What a page with an address is called, in its link.
const ABOUT: [&str; 9] = [
    "contact",
    "about",
    "team",
    "support",
    "help",
    "impressum",
    "imprint",
    "reach",
    "legal",
];
const COMPANIES: &str = "companies";

static MAILTO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)mailto:([^"'?\s>]+)"#).expect("regex"));
static WRITTEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[a-z0-9._%+-]+@[a-z0-9-]+(?:\.[a-z0-9-]+)*\.[a-z]{2,24}").expect("regex")
});
/// `name [at] site [dot] com`.
static SPELLED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s*[\[(]\s*(at|dot)\s*[\])]\s*").expect("regex"));

/// What `robots.txt` says to us: the group that names us, else the one for everybody.
#[derive(Default)]
struct Robots(Vec<(bool, String)>);

impl Robots {
    fn read(file: &str) -> Self {
        let (mut ours, mut all) = (None::<Vec<_>>, Vec::new());
        let mut names: Vec<String> = Vec::new();
        let mut in_rules = false;
        for line in file.lines() {
            let line = line.split('#').next().unwrap_or_default();
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let (key, value) = (key.trim().to_lowercase(), value.trim());
            match key.as_str() {
                "user-agent" => {
                    if in_rules {
                        names.clear();
                        in_rules = false;
                    }
                    names.push(value.to_lowercase());
                    if value.eq_ignore_ascii_case("dashappcrm") {
                        ours.get_or_insert_default();
                    }
                }
                "allow" | "disallow" => {
                    in_rules = true;
                    let rule = (key == "allow", value.to_owned());
                    if value.is_empty() {
                        continue;
                    }
                    if names.iter().any(|n| n == "*") {
                        all.push(rule.clone());
                    }
                    if names.iter().any(|n| n == "dashappcrm") {
                        ours.get_or_insert_default().push(rule);
                    }
                }
                _ => {}
            }
        }
        Self(ours.unwrap_or(all))
    }

    /// The longest rule that fits decides; between two as long, the one that allows.
    fn allows(&self, u: &url::Url) -> bool {
        let path = u
            .query()
            .map_or_else(|| u.path().to_owned(), |q| format!("{}?{q}", u.path()));
        self.0
            .iter()
            .filter(|(_, rule)| fits(rule, &path))
            .max_by_key(|(allow, rule)| (rule.len(), *allow))
            .is_none_or(|(allow, _)| *allow)
    }
}

/// Whether a path starts as a rule says; `*` stands for anything and a last `$` for the end.
fn fits(rule: &str, path: &str) -> bool {
    let (rule, end) = rule.strip_suffix('$').map_or((rule, ""), |r| (r, "$"));
    let pattern = regex::escape(rule).replace(r"\*", ".*");
    Regex::new(&format!("^{pattern}{end}")).is_ok_and(|r| r.is_match(path))
}

/// The addresses written on a page, in lower case, each once.
pub fn addresses(html: &str) -> Vec<String> {
    let (_, words) = website::extract_content(html);
    let words = SPELLED.replace_all(&words, |c: &regex::Captures<'_>| {
        if c[1].eq_ignore_ascii_case("at") {
            "@"
        } else {
            "."
        }
    });
    let linked = MAILTO.captures_iter(html).map(|c| {
        website::decode_entities(&c[1])
            .replace("%40", "@")
            .replace("%20", "")
    });
    let written = WRITTEN.find_iter(&words).map(|m| m.as_str().to_owned());
    let mut out: Vec<String> = Vec::new();
    for found in linked.chain(written) {
        let email = found.trim_matches(['.', '-', '_']).to_lowercase();
        // `icon@2x.png` looks like an address too.
        let picture = [".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp"]
            .iter()
            .any(|e| email.ends_with(e));
        if is_email(&email) && !picture && !out.contains(&email) {
            out.push(email);
        }
    }
    out
}

/// The pages of a site where an address is likely: its home page, then what that links to under a telling name.
fn likely(home: &str, site: &url::Url) -> Vec<url::Url> {
    let mut out = vec![site.clone()];
    for link in website::page_links(home, site) {
        let Ok(u) = url::Url::parse(&link) else {
            continue;
        };
        let path = u.path().to_lowercase();
        if ABOUT.iter().any(|word| path.contains(word)) && !out.contains(&u) {
            out.push(u);
        }
    }
    if out.len() == 1 {
        out.extend(
            ["/contact", "/contact-us", "/about"]
                .iter()
                .filter_map(|p| site.join(p).ok()),
        );
    }
    out.truncate(PAGES);
    out
}

async fn page(http: &reqwest::Client, u: &url::Url) -> Option<String> {
    let got = web::fetch(http, u.as_str()).await.ok()?;
    (got.status < 400).then(|| String::from_utf8_lossy(&got.body).into_owned())
}

/// The addresses on a website, each with the page it was first seen on, and how many pages were read.
async fn search(website: &str) -> ApiResult<Value> {
    let site = web::normalise_site(website)
        .filter(web::allowed)
        .ok_or_else(|| ApiError::bad_request("This is not the address of a public website."))?;
    let http = web::client();
    let robots = match site.join("/robots.txt") {
        Ok(u) => page(&http, &u)
            .await
            .map(|t| Robots::read(&t))
            .unwrap_or_default(),
        Err(_) => Robots::default(),
    };
    if !robots.allows(&site) {
        return Err(ApiError::bad_request(
            "This website asks programs not to read it, so we do not.",
        ));
    }
    let Some(home) = page(&http, &site).await else {
        return Err(ApiError::bad_request("This website could not be opened."));
    };
    let (mut read, mut closed) = (0, 0);
    let mut emails: Vec<Value> = Vec::new();
    for u in likely(&home, &site) {
        if !robots.allows(&u) {
            closed += 1;
            continue;
        }
        let html = if u == site {
            Some(home.clone())
        } else {
            page(&http, &u).await
        };
        let Some(html) = html else {
            continue;
        };
        read += 1;
        for email in addresses(&html) {
            if emails.len() < FOUND && !emails.iter().any(|e| e["email"] == json!(email)) {
                emails.push(json!({ "email": email, "page": u.as_str() }));
            }
        }
    }
    Ok(json!({ "website": website, "pages": read, "closed": closed, "emails": emails }))
}

/// The record's website and the addresses it already has.
async fn known(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
) -> ApiResult<(String, Vec<String>)> {
    let values = if module == COMPANIES {
        let found = records.get(org, COMPANIES, id).await?;
        found
            .ok_or_else(|| ApiError::not_found("Company not found."))?
            .values
    } else {
        service::lead(records, org, id).await?.values
    };
    let has: Vec<String> = if module == COMPANIES {
        let more = values
            .get("moreEmails")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let first = values.get("email").cloned();
        let all = first.into_iter().chain(more);
        all.filter_map(|v| v.as_str().map(str::to_lowercase))
            .collect()
    } else {
        contacts_of(&values)
            .iter()
            .filter_map(|c| email_key(&c.email))
            .collect()
    };
    Ok((text(&values, "website").unwrap_or_default(), has))
}

/// Looks for addresses on the website of a lead or a company; those it has already say so.
pub async fn find(records: &Records, org: &str, module: &str, id: &str) -> ApiResult<Value> {
    let (website, has) = known(records, org, module, id).await?;
    if website.is_empty() {
        return Err(ApiError::bad_request(
            "There is no website on record. Add one first.",
        ));
    }
    let mut out = search(&website).await?;
    for e in out["emails"].as_array_mut().into_iter().flatten() {
        e["known"] = json!(has.iter().any(|h| e["email"] == json!(h)));
    }
    Ok(out)
}

/// Keeps the picked addresses on the record.
pub async fn keep(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    picked: &[String],
    who: &str,
) -> ApiResult<Value> {
    let (_, has) = known(records, org, module, id).await?;
    let new: Vec<String> = model::clean_tags(picked)
        .into_iter()
        .filter(|e| is_email(e) && !has.contains(e))
        .take(FOUND)
        .collect();
    if new.is_empty() {
        return Err(ApiError::bad_request(
            "Pick at least one new email address.",
        ));
    }
    if module == COMPANIES {
        let now = records.get(org, COMPANIES, id).await?;
        let values = now
            .ok_or_else(|| ApiError::not_found("Company not found."))?
            .values;
        let mut left = new.clone().into_iter();
        let mut set = Map::new();
        if text(&values, "email").is_none() {
            set.insert("email".into(), json!(left.next()));
        }
        let mut more = values
            .get("moreEmails")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        more.extend(left.map(Value::String));
        set.insert("moreEmails".into(), json!(more));
        sales::patch(records, org, COMPANIES, id, &set, &Actor::person(who)).await?;
    } else {
        let lead = service::lead(records, org, id).await?;
        let mut contacts = contacts_of(&lead.values);
        for email in &new {
            // An address of the business is not that of a person we know by name, so it is a contact of its own.
            contacts.retain(|c| *c != Contact::default());
            contacts.push(Contact {
                email: email.clone(),
                ..Default::default()
            });
        }
        let patch = json!({ "contacts": contacts });
        service::update(
            records,
            org,
            id,
            patch.as_object().expect("object"),
            Some(lead.version),
            who,
        )
        .await?;
    }
    Ok(json!({ "added": new }))
}

/// Looks a company up on Google (through the organization's search connection) and keeps its rating, how many reviews
/// it has and the link of its profile.
pub async fn rate(
    records: &Records,
    outside: &Outside<'_>,
    org: &str,
    id: &str,
    by: &str,
) -> ApiResult<Value> {
    let r = records
        .get(org, COMPANIES, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("Not found. It may have been deleted."))?;
    let of = |k: &str| text(&r.values, k).unwrap_or_default();
    let found = maps_listing(outside, &of("name"), &of("city"))
        .await
        .map_err(|e| ApiError::bad_request(e.message))?
        .ok_or_else(|| {
            ApiError::not_found(
                "Google shows no business with this name. Check the name and the city.",
            )
        })?;
    let mut set = Map::new();
    set.insert("rating".into(), json!(found.rating));
    set.insert("reviews".into(), json!(found.reviews));
    if found.url.starts_with("https://") {
        set.insert("mapsUrl".into(), json!(found.url));
    }
    sales::patch(records, org, COMPANIES, id, &set, &Actor::person(by)).await?;
    Ok(json!(found))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn a_page_gives_its_addresses_and_robots_are_heard() {
        let html = r#"<a href="mailto:Sales%40green.test?subject=Hi">Write</a> <p>HR: hr [at] green [dot] test,
            info@green.test. info@green.test</p><img src="icon@2x.png"> <span>icon@2x.png</span><script>x@y.test</script>"#;
        assert_eq!(
            addresses(html),
            ["sales@green.test", "hr@green.test", "info@green.test"]
        );
        let at = |r: &Robots, path: &str| {
            r.allows(&url::Url::parse(&format!("https://green.test{path}")).unwrap())
        };
        let all = Robots::read(
            "User-agent: *\nDisallow: /private # not this\nAllow: /private/contact\nDisallow: /*.pdf$\nnonsense\n\nUser-agent: other\nDisallow: /",
        );
        assert!(at(&all, "/") && at(&all, "/private/contact"));
        assert!(!at(&all, "/private/x") && !at(&all, "/a/b.pdf") && at(&all, "/a/b.pdf?x=1"));
        let ours = Robots::read("User-agent: *\nDisallow: /\nUser-agent: DashAppCRM\nDisallow:\n");
        assert!(at(&ours, "/anything"));
        assert!(!at(&Robots::read("User-agent: *\nDisallow: /"), "/"));
        let site = url::Url::parse("https://green.test/").unwrap();
        let pages = likely(
            r##"<a href="/Contact-us#form">C</a><a href="/menu">M</a><a href="https://else.test/contact">E</a>"##,
            &site,
        );
        assert_eq!(pages.len(), 2);
        assert_eq!(likely("", &site).len(), 4);
    }
}
