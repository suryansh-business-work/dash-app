//! DNS records of a domain through the organization's Cloudflare, GoDaddy or DigitalOcean connection: the domains it
//! reaches, their records, and adding, changing and deleting one. Other portals reach it with the request kinds
//! `dns.domains`, `dns.records`, `dns.save` and `dns.delete` (`requests.rs`); people with the Domain control page.
//!
//! Only plain records: A, AAAA, CNAME, MX, TXT and NS. A record is `{ id, type, name, content, ttl, proxied,
//! priority }`; `name` is as the provider writes it (Cloudflare the whole name, the others relative with "@" for the
//! domain itself). Nothing is changed without a person's or a portal's explicit request, and nothing is deleted
//! twice: a record that is already gone is an error that says so.

use crate::http::{Ctx, Req, json_or_error};
use crate::oauth::value_str;
use crate::store::Conn;
use serde_json::{Map, Value, json};

pub const TYPES: [&str; 6] = ["A", "AAAA", "CNAME", "MX", "TXT", "NS"];
const CLOUDFLARE: &str = "https://api.cloudflare.com/client/v4";
const DIGITALOCEAN: &str = "https://api.digitalocean.com/v2";

/// A name of a domain as people write it: lower case, labels of letters, digits and hyphens.
pub fn domain_ok(d: &str) -> bool {
    d.len() <= 253
        && d.contains('.')
        && d.split('.').all(|l| {
            (1..=63).contains(&l.len())
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rec {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub content: String,
    /// Seconds; 1 is "automatic".
    pub ttl: i64,
    pub proxied: Option<bool>,
    pub priority: Option<i64>,
}

impl Rec {
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "type": self.kind, "name": self.name, "content": self.content, "ttl": self.ttl,
            "proxied": self.proxied, "priority": self.priority })
    }
}

fn int(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// What a person or portal sent, checked. The errors are by field, as the forms show them.
pub fn parse(v: &Value) -> Result<Rec, Map<String, Value>> {
    let mut e = Map::new();
    let kind = value_str(&v["type"]).trim().to_uppercase();
    if !TYPES.contains(&kind.as_str()) {
        e.insert("type".into(), json!("Use A, AAAA, CNAME, MX, TXT or NS."));
    }
    let name = value_str(&v["name"]).trim().to_owned();
    let name_ok = !name.is_empty()
        && name.len() <= 253
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.*@-".contains(c));
    if !name_ok {
        e.insert(
            "name".into(),
            json!("Write the name: @ for the domain itself, or like www or mail.example.com."),
        );
    }
    let content = value_str(&v["content"]).trim().to_owned();
    let long = if kind == "TXT" { 2048 } else { 255 };
    if content.is_empty() || content.chars().count() > long || content.contains('\n') {
        e.insert(
            "content".into(),
            json!(format!(
                "Write what it points to or says (up to {long} characters, one line)."
            )),
        );
    }
    let ttl = if v["ttl"].is_null() || v["ttl"] == "" {
        Some(1)
    } else {
        int(&v["ttl"])
    };
    let ttl = ttl.filter(|t| *t == 1 || (30..=86_400).contains(t));
    if ttl.is_none() {
        e.insert(
            "ttl".into(),
            json!("Use 1 for automatic, or 30 to 86400 seconds."),
        );
    }
    let priority = int(&v["priority"]).filter(|p| (0..=65_535).contains(p));
    if kind == "MX" && priority.is_none() {
        e.insert(
            "priority".into(),
            json!("Write the priority of the mail server, like 10."),
        );
    }
    if !e.is_empty() {
        return Err(e);
    }
    Ok(Rec {
        id: value_str(&v["id"]).trim().to_owned(),
        kind: kind.clone(),
        name,
        content,
        ttl: ttl.unwrap_or(1),
        proxied: v["proxied"].as_bool(),
        priority: (kind == "MX").then_some(priority).flatten(),
    })
}

fn godaddy_host(conn: &Conn) -> &'static str {
    if conn.cfg("environment") == "ote" {
        "https://api.ote-godaddy.com"
    } else {
        "https://api.godaddy.com"
    }
}

fn authed(req: Req, conn: &Conn) -> Req {
    match conn.provider.id.as_str() {
        "cloudflare" => req.bearer_auth(conn.secret("api_token")),
        "digitalocean" => req.bearer_auth(conn.secret("token")),
        _ => {
            let secret = conn.secret("api_secret");
            if secret.is_empty() {
                req.bearer_auth(conn.secret("api_key"))
            } else {
                req.header(
                    "Authorization",
                    format!("sso-key {}:{secret}", conn.secret("api_key")),
                )
            }
        }
    }
}

async fn call(req: Req) -> Result<Value, String> {
    json_or_error(req.send().await.map_err(|e| e.to_string())?).await
}

/// "403 ..." from the provider, with what usually causes it.
fn refused(conn: &Conn, e: String) -> String {
    let hint = match (
        conn.provider.id.as_str(),
        e.starts_with("403") || e.starts_with("401"),
    ) {
        ("cloudflare", true) => " The token needs Zone: Read and DNS: Edit.",
        ("godaddy", true) => {
            " The key needs the domains.dns scopes, and the account has to hold a domain."
        }
        ("digitalocean", true) => " The token needs the domain read and write scopes.",
        _ => "",
    };
    format!("{}: {e}.{hint}", conn.provider.name)
}

fn wrong(conn: &Conn) -> String {
    format!(
        "{} is not a DNS provider that can be changed from here.",
        conn.provider.name
    )
}

/// The domains the connection reaches: `[{ id, name }]`.
pub async fn domains(ctx: &Ctx, conn: &Conn) -> Result<Vec<Value>, String> {
    let list = match conn.provider.id.as_str() {
        "cloudflare" => {
            let mut req = ctx
                .http
                .get(ctx.url(&format!("{CLOUDFLARE}/zones")))
                .query(&[("per_page", "50")]);
            let account = conn.cfg("account_id");
            if !account.is_empty() {
                req = req.query(&[("account.id", account.as_str())]);
            }
            let body = call(authed(req, conn))
                .await
                .map_err(|e| refused(conn, e))?;
            body["result"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|z| json!({ "id": value_str(&z["id"]), "name": value_str(&z["name"]) }))
                .collect()
        }
        "godaddy" => {
            let url = ctx.url(&format!(
                "{}/v1/domains?limit=100&statuses=ACTIVE",
                godaddy_host(conn)
            ));
            let body = call(authed(ctx.http.get(url), conn))
                .await
                .map_err(|e| refused(conn, e))?;
            body.as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|d| json!({ "id": value_str(&d["domain"]), "name": value_str(&d["domain"]) }))
                .collect()
        }
        "digitalocean" => {
            let url = ctx.url(&format!("{DIGITALOCEAN}/domains?per_page=200"));
            let body = call(authed(ctx.http.get(url), conn))
                .await
                .map_err(|e| refused(conn, e))?;
            body["domains"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|d| json!({ "id": value_str(&d["name"]), "name": value_str(&d["name"]) }))
                .collect()
        }
        _ => return Err(wrong(conn)),
    };
    Ok(list)
}

async fn zone(ctx: &Ctx, conn: &Conn, domain: &str) -> Result<String, String> {
    let req = ctx
        .http
        .get(ctx.url(&format!("{CLOUDFLARE}/zones")))
        .query(&[("name", domain)]);
    let body = call(authed(req, conn))
        .await
        .map_err(|e| refused(conn, e))?;
    body["result"][0]["id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("Cloudflare does not manage {domain} for this token."))
}

fn from_cloudflare(r: &Value) -> Rec {
    Rec {
        id: value_str(&r["id"]),
        kind: value_str(&r["type"]),
        name: value_str(&r["name"]),
        content: value_str(&r["content"]),
        ttl: r["ttl"].as_i64().unwrap_or(1),
        proxied: r["proxied"].as_bool(),
        priority: r["priority"].as_i64(),
    }
}

fn from_godaddy(r: &Value) -> Rec {
    let (kind, name, content) = (
        value_str(&r["type"]),
        value_str(&r["name"]),
        value_str(&r["data"]),
    );
    Rec {
        id: format!("{kind}|{name}|{content}"),
        ttl: r["ttl"].as_i64().unwrap_or(3600),
        proxied: None,
        priority: r["priority"].as_i64(),
        kind,
        name,
        content,
    }
}

fn from_ocean(r: &Value) -> Rec {
    Rec {
        id: value_str(&r["id"]),
        kind: value_str(&r["type"]),
        name: value_str(&r["name"]),
        content: value_str(&r["data"]),
        ttl: r["ttl"].as_i64().unwrap_or(1800),
        proxied: None,
        priority: r["priority"].as_i64(),
    }
}

/// Every record of the types handled here.
pub async fn list(ctx: &Ctx, conn: &Conn, domain: &str) -> Result<Vec<Rec>, String> {
    let all: Vec<Rec> = match conn.provider.id.as_str() {
        "cloudflare" => {
            let id = zone(ctx, conn, domain).await?;
            let url = ctx.url(&format!("{CLOUDFLARE}/zones/{id}/dns_records"));
            let body = call(authed(
                ctx.http.get(url).query(&[("per_page", "500")]),
                conn,
            ))
            .await
            .map_err(|e| refused(conn, e))?;
            body["result"]
                .as_array()
                .into_iter()
                .flatten()
                .map(from_cloudflare)
                .collect()
        }
        "godaddy" => {
            let url = ctx.url(&format!(
                "{}/v1/domains/{domain}/records",
                godaddy_host(conn)
            ));
            let body = call(authed(ctx.http.get(url), conn))
                .await
                .map_err(|e| refused(conn, e))?;
            body.as_array()
                .into_iter()
                .flatten()
                .map(from_godaddy)
                .collect()
        }
        "digitalocean" => {
            let url = ctx.url(&format!(
                "{DIGITALOCEAN}/domains/{domain}/records?per_page=200"
            ));
            let body = call(authed(ctx.http.get(url), conn))
                .await
                .map_err(|e| refused(conn, e))?;
            body["domain_records"]
                .as_array()
                .into_iter()
                .flatten()
                .map(from_ocean)
                .collect()
        }
        _ => return Err(wrong(conn)),
    };
    Ok(all
        .into_iter()
        .filter(|r| TYPES.contains(&r.kind.as_str()))
        .collect())
}

fn cloudflare_body(r: &Rec) -> Value {
    let mut b = json!({ "type": r.kind, "name": r.name, "content": r.content, "ttl": r.ttl });
    if let Some(p) = r
        .proxied
        .filter(|_| matches!(r.kind.as_str(), "A" | "AAAA" | "CNAME"))
    {
        b["proxied"] = json!(p);
    }
    if let Some(p) = r.priority {
        b["priority"] = json!(p);
    }
    b
}

fn godaddy_body(r: &Rec) -> Value {
    let ttl = if r.ttl == 1 { 3600 } else { r.ttl.max(600) };
    let mut b = json!({ "type": r.kind, "name": r.name, "data": r.content, "ttl": ttl });
    if let Some(p) = r.priority {
        b["priority"] = json!(p);
    }
    b
}

fn ocean_body(r: &Rec) -> Value {
    let ttl = if r.ttl == 1 { 1800 } else { r.ttl };
    let mut b = json!({ "type": r.kind, "name": r.name, "data": r.content, "ttl": ttl });
    if let Some(p) = r.priority {
        b["priority"] = json!(p);
    }
    b
}

/// The records of one type and name at GoDaddy, which replaces them as a set.
async fn godaddy_set(
    ctx: &Ctx,
    conn: &Conn,
    domain: &str,
    kind: &str,
    name: &str,
) -> Result<Vec<Value>, String> {
    let url = ctx.url(&format!(
        "{}/v1/domains/{domain}/records/{kind}/{name}",
        godaddy_host(conn)
    ));
    let body = call(authed(ctx.http.get(url), conn))
        .await
        .map_err(|e| refused(conn, e))?;
    Ok(body.as_array().cloned().unwrap_or_default())
}

async fn godaddy_drop(ctx: &Ctx, conn: &Conn, domain: &str, id: &str) -> Result<(), String> {
    let mut parts = id.splitn(3, '|');
    let (kind, name, data) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    let all = godaddy_set(ctx, conn, domain, kind, name).await?;
    let keep: Vec<Value> = all
        .iter()
        .filter(|r| value_str(&r["data"]) != data)
        .cloned()
        .collect();
    if keep.len() == all.len() {
        return Err("That record is already gone. Read the records again.".into());
    }
    let url = ctx.url(&format!(
        "{}/v1/domains/{domain}/records/{kind}/{name}",
        godaddy_host(conn)
    ));
    let req = if keep.is_empty() {
        ctx.http.delete(url)
    } else {
        ctx.http.put(url).json(&keep)
    };
    call(authed(req, conn))
        .await
        .map_err(|e| refused(conn, e))?;
    Ok(())
}

/// Adds a record, or changes the one named by `rec.id`.
pub async fn save(ctx: &Ctx, conn: &Conn, domain: &str, rec: &Rec) -> Result<Rec, String> {
    let editing = !rec.id.is_empty();
    match conn.provider.id.as_str() {
        "cloudflare" => {
            let zone = zone(ctx, conn, domain).await?;
            let base = format!("{CLOUDFLARE}/zones/{zone}/dns_records");
            let req = if editing {
                ctx.http.put(ctx.url(&format!("{base}/{}", rec.id)))
            } else {
                ctx.http.post(ctx.url(&base))
            };
            let body = call(authed(req.json(&cloudflare_body(rec)), conn))
                .await
                .map_err(|e| refused(conn, e))?;
            Ok(from_cloudflare(&body["result"]))
        }
        "godaddy" => {
            let url = ctx.url(&format!(
                "{}/v1/domains/{domain}/records",
                godaddy_host(conn)
            ));
            call(authed(ctx.http.patch(url).json(&[godaddy_body(rec)]), conn))
                .await
                .map_err(|e| refused(conn, e))?;
            if editing && rec.id != from_godaddy(&godaddy_body(rec)).id {
                godaddy_drop(ctx, conn, domain, &rec.id).await?;
            }
            Ok(from_godaddy(&godaddy_body(rec)))
        }
        "digitalocean" => {
            let base = format!("{DIGITALOCEAN}/domains/{domain}/records");
            let req = if editing {
                ctx.http.put(ctx.url(&format!("{base}/{}", rec.id)))
            } else {
                ctx.http.post(ctx.url(&base))
            };
            let body = call(authed(req.json(&ocean_body(rec)), conn))
                .await
                .map_err(|e| refused(conn, e))?;
            Ok(from_ocean(&body["domain_record"]))
        }
        _ => Err(wrong(conn)),
    }
}

pub async fn remove(ctx: &Ctx, conn: &Conn, domain: &str, id: &str) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err("Say which record to delete.".into());
    }
    match conn.provider.id.as_str() {
        "cloudflare" => {
            let zone = zone(ctx, conn, domain).await?;
            let url = ctx.url(&format!("{CLOUDFLARE}/zones/{zone}/dns_records/{id}"));
            call(authed(ctx.http.delete(url), conn))
                .await
                .map_err(|e| refused(conn, e))?;
        }
        "godaddy" => godaddy_drop(ctx, conn, domain, id).await?,
        "digitalocean" => {
            let url = ctx.url(&format!("{DIGITALOCEAN}/domains/{domain}/records/{id}"));
            call(authed(ctx.http.delete(url), conn))
                .await
                .map_err(|e| refused(conn, e))?;
        }
        _ => return Err(wrong(conn)),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_and_records_are_checked_by_field() {
        assert!(
            domain_ok("shop.example.com")
                && !domain_ok("Example.com")
                && !domain_ok("-a.com")
                && !domain_ok("localhost")
        );
        assert!(!domain_ok(&format!("{}.com", "a".repeat(64))));
        let ok = parse(
            &json!({ "type": "mx", "name": "@", "content": "mail.example.com", "priority": "10" }),
        )
        .unwrap();
        assert_eq!((ok.kind.as_str(), ok.ttl, ok.priority), ("MX", 1, Some(10)));
        let e =
            parse(&json!({ "type": "SRV", "name": "a b", "content": "", "ttl": 5 })).unwrap_err();
        for f in ["type", "name", "content", "ttl"] {
            assert!(e.contains_key(f), "{f}");
        }
        let e =
            parse(&json!({ "type": "MX", "name": "@", "content": "m.example.com" })).unwrap_err();
        assert!(e.contains_key("priority") && e.len() == 1);
        let txt = parse(
            &json!({ "type": "TXT", "name": "_dmarc", "content": "v=DMARC1; p=none", "ttl": 300 }),
        )
        .unwrap();
        assert_eq!((txt.priority, txt.ttl), (None, 300));
        assert!(parse(&json!({ "type": "TXT", "name": "x", "content": "a\nb" })).is_err());
    }

    #[test]
    fn each_provider_gets_its_own_shape() {
        let r = Rec {
            id: String::new(),
            kind: "A".into(),
            name: "www".into(),
            content: "1.2.3.4".into(),
            ttl: 1,
            proxied: Some(true),
            priority: None,
        };
        assert_eq!(cloudflare_body(&r)["proxied"], true);
        assert_eq!(godaddy_body(&r)["ttl"], 3600);
        assert_eq!(ocean_body(&r)["ttl"], 1800);
        let txt = Rec {
            kind: "TXT".into(),
            ..r.clone()
        };
        assert!(cloudflare_body(&txt).get("proxied").is_none());
        assert_eq!(from_godaddy(&godaddy_body(&r)).id, "A|www|1.2.3.4");
        assert_eq!(r.json()["type"], "A");
    }
}
