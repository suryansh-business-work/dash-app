//! Email APIs besides the mailboxes in `adapters.rs`: Postal (self-hosted), Mailgun, Brevo and Postmark.

use crate::adapters::{Options, Sent, is_html};
use crate::attachments::File;
use crate::http::{Ctx, json_or_error, truncate};
use crate::oauth::value_str;
use crate::store::Conn;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

pub fn supported(id: &str) -> bool {
    matches!(id, "postal" | "mailgun" | "brevo" | "postmark")
}

async fn call(req: crate::http::Req) -> Result<Value, String> {
    json_or_error(req.send().await.map_err(|e| e.to_string())?).await
}

/// Postal answers every request with HTTP 200 and `{ status: success | parameter-error | error, data }`.
async fn postal(
    ctx: &Ctx,
    conn: &Conn,
    path: &str,
    body: &Value,
) -> Result<Value, (String, String)> {
    let url = format!(
        "{}/api/v1/{path}",
        conn.cfg("base_url").trim_end_matches('/')
    );
    let v = call(
        ctx.http
            .post(ctx.url(&url))
            .header("X-Server-API-Key", conn.secret("api_key"))
            .json(body),
    )
    .await
    .map_err(|e| (String::new(), e))?;
    if v["status"] == "success" {
        Ok(v["data"].clone())
    } else {
        Err((
            value_str(&v["data"]["code"]),
            value_str(&v["data"]["message"]),
        ))
    }
}

fn mailgun_base(conn: &Conn) -> &'static str {
    if conn.cfg("region") == "eu" {
        "https://api.eu.mailgun.net"
    } else {
        "https://api.mailgun.net"
    }
}

/// `Name <address>` when the connection has a sender name.
fn from(conn: &Conn) -> String {
    let (name, email) = (conn.cfg("from_name"), conn.cfg("from_email"));
    if name.is_empty() {
        email
    } else {
        format!("{} <{email}>", name.replace(['<', '>', '"'], ""))
    }
}

pub async fn test(ctx: &Ctx, conn: &mut Conn) -> Result<String, String> {
    match conn.provider.id.as_str() {
        "postal" => {
            // Postal has no ping: looking up message 0 reads nothing and fails as MessageNotFound once the key is good.
            match postal(ctx, conn, "messages/message", &json!({ "id": 0 })).await {
                Ok(_) => Ok("The server API key works.".into()),
                Err((code, message)) => match code.as_str() {
                    "InvalidServerAPIKey" | "AccessDenied" | "" => Err(format!(
                        "Postal refused the server API key: {}",
                        if message.is_empty() { code } else { message }
                    )),
                    _ => Ok("The server API key works.".into()),
                },
            }
        }
        "mailgun" => {
            let domain = conn.cfg("domain");
            let v = call(
                ctx.http
                    .get(ctx.url(&format!("{}/v3/domains/{domain}", mailgun_base(conn))))
                    .basic_auth("api", Some(conn.secret("api_key"))),
            )
            .await
            .map_err(|e| format!("Mailgun: {e}"))?;
            Ok(format!(
                "Sending from {domain} ({}).",
                value_str(&v["domain"]["state"])
            ))
        }
        "brevo" => {
            let v = call(
                ctx.http
                    .get(ctx.url("https://api.brevo.com/v3/account"))
                    .header("api-key", conn.secret("api_key"))
                    .header("accept", "application/json"),
            )
            .await
            .map_err(|e| format!("Brevo: {e}"))?;
            conn.account.insert("name".into(), v["email"].clone());
            Ok(format!(
                "Connected to the Brevo account of {}.",
                value_str(&v["companyName"])
            ))
        }
        "postmark" => {
            let v = call(
                ctx.http
                    .get(ctx.url("https://api.postmarkapp.com/server"))
                    .header("X-Postmark-Server-Token", conn.secret("server_token"))
                    .header("accept", "application/json"),
            )
            .await
            .map_err(|e| format!("Postmark: {e}"))?;
            Ok(format!(
                "Sending through the server {}.",
                value_str(&v["Name"])
            ))
        }
        other => Err(format!("{other} is not an email API.")),
    }
}

/// One email, with the options its provider takes.
pub struct Mail<'a> {
    pub to: &'a str,
    pub subject: &'a str,
    pub body: &'a str,
    pub options: &'a Options,
}

impl Mail<'_> {
    /// The headers that let a mail app show its own "Unsubscribe" button (RFC 2369 and 8058).
    pub fn headers(&self) -> Vec<(&'static str, String)> {
        let o = self.options;
        let ties = [
            ("In-Reply-To", &o.in_reply_to),
            ("References", &o.references),
        ];
        let mut out: Vec<_> = ties
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| (k, v.clone()))
            .collect();
        if o.unsubscribe.is_empty() {
            return out;
        }
        out.extend([
            (
                "List-Unsubscribe",
                format!("<{}>", self.options.unsubscribe),
            ),
            (
                "List-Unsubscribe-Post",
                "List-Unsubscribe=One-Click".to_owned(),
            ),
        ]);
        out
    }

    /// The files as objects with the names a provider wants for name, type and content.
    pub fn files(&self, name: &str, mime: &str, content: &str) -> Vec<Value> {
        self.options
            .files
            .iter()
            .map(|f| json!({ name: f.name, mime: f.mime, content: STANDARD.encode(&f.bytes) }))
            .collect()
    }
}

/// Adds `key: value` when there is something to say.
pub fn put(m: &mut Value, key: &str, value: Value) {
    let empty = match &value {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::String(s) => s.is_empty(),
        _ => false,
    };
    if !empty {
        m[key] = value;
    }
}

pub fn header_map(mail: &Mail) -> Value {
    Value::Object(
        mail.headers()
            .into_iter()
            .map(|(k, v)| (k.to_owned(), json!(v)))
            .collect(),
    )
}

/// A `multipart/form-data` body: Mailgun takes files only this way.
fn multipart(fields: &[(&str, String)], files: &[File], boundary: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for (k, v) in fields {
        out.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    for f in files {
        out.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"attachment\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n", f.name, f.mime)
                .as_bytes(),
        );
        out.extend_from_slice(&f.bytes);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    out
}

pub async fn send(ctx: &Ctx, conn: &Conn, mail: &Mail<'_>) -> Result<Sent, String> {
    let to = mail.to.trim();
    if to.is_empty() {
        return Err("Enter who to send it to.".into());
    }
    let subject = if mail.subject.is_empty() {
        "(no subject)"
    } else {
        mail.subject
    };
    let body = mail.body;
    let o = mail.options;
    let html = is_html(body);
    match conn.provider.id.as_str() {
        "postal" => {
            let mut m = json!({ "to": [to], "from": from(conn), "subject": subject });
            m[if html { "html_body" } else { "plain_body" }] = json!(body);
            put(&mut m, "cc", json!(o.cc));
            put(&mut m, "bcc", json!(o.bcc));
            put(&mut m, "reply_to", json!(o.reply_to));
            put(&mut m, "headers", header_map(mail));
            put(
                &mut m,
                "attachments",
                json!(mail.files("name", "content_type", "data")),
            );
            let data = postal(ctx, conn, "send/message", &m)
                .await
                .map_err(|(code, msg)| format!("Postal: {code} {msg}").trim().to_owned())?;
            Ok(Sent::new(value_str(&data["message_id"]), "sent"))
        }
        "mailgun" => {
            let domain = conn.cfg("domain");
            let mut form = vec![
                ("from", from(conn)),
                ("to", to.to_owned()),
                ("subject", subject.to_owned()),
                (if html { "html" } else { "text" }, body.to_owned()),
            ];
            let mut add = |k: &'static str, v: String| {
                if !v.is_empty() {
                    form.push((k, v));
                }
            };
            add("cc", o.cc.join(","));
            add("bcc", o.bcc.join(","));
            add("h:Reply-To", o.reply_to.clone());
            for (k, v) in mail.headers() {
                add(
                    match k {
                        "In-Reply-To" => "h:In-Reply-To",
                        "References" => "h:References",
                        "List-Unsubscribe" => "h:List-Unsubscribe",
                        _ => "h:List-Unsubscribe-Post",
                    },
                    v,
                );
            }
            let req = ctx
                .http
                .post(ctx.url(&format!("{}/v3/{domain}/messages", mailgun_base(conn))))
                .basic_auth("api", Some(conn.secret("api_key")));
            let req = if o.files.is_empty() {
                req.form(&form)
            } else {
                let boundary = format!("----{}", uuid::Uuid::new_v4().simple());
                req.header(
                    "Content-Type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(multipart(&form, &o.files, &boundary))
            };
            let v = call(req).await.map_err(|e| format!("Mailgun: {e}"))?;
            Ok(Sent::new(value_str(&v["id"]), "sent"))
        }
        "brevo" => {
            let mut sender = json!({ "email": conn.cfg("from_email") });
            if !conn.cfg("from_name").is_empty() {
                sender["name"] = json!(conn.cfg("from_name"));
            }
            let people = |list: &[String]| {
                json!(
                    list.iter()
                        .map(|e| json!({ "email": e }))
                        .collect::<Vec<_>>()
                )
            };
            let mut m = json!({ "sender": sender, "to": [{ "email": to }], "subject": subject });
            m[if html { "htmlContent" } else { "textContent" }] = json!(body);
            put(&mut m, "cc", people(&o.cc));
            put(&mut m, "bcc", people(&o.bcc));
            if !o.reply_to.is_empty() {
                m["replyTo"] = json!({ "email": o.reply_to });
            }
            put(&mut m, "headers", header_map(mail));
            let files: Vec<Value> = o
                .files
                .iter()
                .map(|f| json!({ "name": f.name, "content": STANDARD.encode(&f.bytes) }))
                .collect();
            put(&mut m, "attachment", json!(files));
            let v = call(
                ctx.http
                    .post(ctx.url("https://api.brevo.com/v3/smtp/email"))
                    .header("api-key", conn.secret("api_key"))
                    .header("accept", "application/json")
                    .json(&m),
            )
            .await
            .map_err(|e| format!("Brevo: {e}"))?;
            Ok(Sent::new(value_str(&v["messageId"]), "sent"))
        }
        "postmark" => {
            let mut m = json!({ "From": from(conn), "To": to, "Subject": subject, "MessageStream": conn.cfg("message_stream") });
            m[if html { "HtmlBody" } else { "TextBody" }] = json!(body);
            put(&mut m, "Cc", json!(o.cc.join(",")));
            put(&mut m, "Bcc", json!(o.bcc.join(",")));
            put(&mut m, "ReplyTo", json!(o.reply_to));
            let headers: Vec<Value> = mail
                .headers()
                .into_iter()
                .map(|(k, v)| json!({ "Name": k, "Value": v }))
                .collect();
            put(&mut m, "Headers", json!(headers));
            put(
                &mut m,
                "Attachments",
                json!(mail.files("Name", "ContentType", "Content")),
            );
            let res = ctx
                .http
                .post(ctx.url("https://api.postmarkapp.com/email"))
                .header("X-Postmark-Server-Token", conn.secret("server_token"))
                .header("accept", "application/json")
                .json(&m)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let ok = res.status().is_success();
            let v: Value = res.json().await.unwrap_or(Value::Null);
            // Postmark explains a refusal in `Message`, with `ErrorCode` other than 0.
            if ok && v["ErrorCode"].as_i64().unwrap_or(0) == 0 {
                Ok(Sent::new(value_str(&v["MessageID"]), "sent"))
            } else {
                Err(format!(
                    "Postmark: {}",
                    truncate(&value_str(&v["Message"]), 300)
                ))
            }
        }
        other => Err(format!("{other} is not an email API.")),
    }
}
