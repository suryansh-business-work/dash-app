//! The "Call a web address" step of a live flow: public https addresses only. The host is looked up first and every
//! address it has must be public; the connection then goes to exactly those addresses, so a name that changes its mind
//! cannot lead inside. No redirects, no proxy, no custom headers (keys belong in Integrations), a time limit and at most
//! 256 KB of answer.

use portal_engine::net::public_addresses;
use reqwest::Url;
use serde_json::Value;
use std::time::Duration;

/// How much of an answer a flow keeps as a variable.
pub const KEPT: usize = 20_000;
const READ_MAX: usize = 256 * 1024;
const WAIT: Duration = Duration::from_secs(20);

/// Tests send every call to a local server instead.
#[cfg(test)]
pub static BASE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub struct Answer {
    pub status: u16,
    pub body: String,
}

/// The address of a call, when it may be called at all; the host is the second part.
pub fn address(text: &str) -> Result<(Url, String), String> {
    let url = Url::parse(text.trim()).map_err(|_| format!("\"{text}\" is not an address."))?;
    if url.scheme() != "https" || url.port().is_some() {
        return Err("Only https:// addresses on the usual port can be called.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Leave names and passwords out of the address.".into());
    }
    let host = url
        .host_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_lowercase();
    let numeric = host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[');
    if numeric || host.is_empty() {
        return Err("Use a name such as api.example.com, not a number.".into());
    }
    let inside = [".local", ".internal", ".localhost", ".lan", ".home.arpa"];
    if !host.contains('.') || inside.iter().any(|end| host.ends_with(end)) {
        return Err(format!("{host} is not a public address."));
    }
    Ok((url, host))
}

/// Calls the address. An answer of 400 or more is an error with the start of what it said.
pub async fn call(method: &str, address_text: &str, body: &str) -> Result<Answer, String> {
    let (mut url, host) = address(address_text)?;
    let method = reqwest::Method::from_bytes(method.as_bytes())
        .map_err(|_| format!("\"{method}\" is not a method."))?;
    let mut client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(WAIT)
        .user_agent("DashApp-Flows/1");
    #[cfg(test)]
    let local = BASE.lock().ok().and_then(|b| b.clone());
    #[cfg(not(test))]
    let local: Option<String> = None;
    if let Some(base) = local {
        let query = url.query().map_or_else(String::new, |q| format!("?{q}"));
        url = Url::parse(&format!("{base}{}{query}", url.path())).map_err(|e| e.to_string())?;
    } else {
        client = client.resolve_to_addrs(&host, &public_addresses(&host).await?);
    }
    let client = client.build().map_err(|e| e.to_string())?;
    let mut sent = client.request(method, url);
    if !body.trim().is_empty() {
        if serde_json::from_str::<Value>(body).is_ok() {
            sent = sent.header("content-type", "application/json");
        }
        sent = sent.body(body.to_owned());
    }
    let mut answer = sent.send().await.map_err(|e| {
        if e.is_timeout() {
            format!("{host} did not answer in time.")
        } else {
            format!("{host} could not be reached.")
        }
    })?;
    let status = answer.status().as_u16();
    let mut bytes = Vec::new();
    while let Some(chunk) = answer
        .chunk()
        .await
        .map_err(|_| format!("{host} stopped answering."))?
    {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > READ_MAX {
            return Err(format!("{host} answered more than 256 KB."));
        }
    }
    let body = String::from_utf8_lossy(&bytes).trim().to_owned();
    if status >= 400 {
        let start: String = body.chars().take(200).collect();
        return Err(format!("{host} answered {status}: {start}"));
    }
    Ok(Answer { status, body })
}

/// What a flow keeps of an answer: the text itself, its status and, for a JSON object, each plain value of it, as
/// `<name>`, `<name>.status` and `<name>.<key>`.
pub fn kept_as(name: &str, answer: &Answer) -> Vec<(String, String)> {
    let text: String = answer.body.chars().take(KEPT).collect();
    let mut all = vec![
        (name.to_owned(), text),
        (format!("{name}.status"), answer.status.to_string()),
    ];
    if let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(&answer.body) {
        for (key, value) in fields {
            let shown = match value {
                Value::String(s) => s,
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => continue,
            };
            all.push((format!("{name}.{key}"), shown.chars().take(1000).collect()));
        }
    }
    all
}
