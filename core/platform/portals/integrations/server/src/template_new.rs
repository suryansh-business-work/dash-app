//! Writing a WhatsApp template at the provider, which hands it to WhatsApp for approval, and deleting one there. Each
//! provider wants it in a shape of its own; what one of them does not take is refused here, in words a person can act
//! on.

use crate::http::{Ctx, json_or_error, provider_message, truncate};
use crate::oauth::value_str;
use crate::store::Conn;
use crate::template_shape::{places, status};
use crate::{aisensy, templates, whatsapp};
use futures::StreamExt;
use serde_json::{Value, json};

/// The largest file this server carries to Meta as the sample of a header.
const SAMPLE: usize = 16 * 1024 * 1024;
const MEDIA: [&str; 4] = ["image/jpeg", "image/png", "video/mp4", "application/pdf"];

fn arg(args: &Value, key: &str) -> String {
    value_str(&args[key]).trim().to_owned()
}

fn is_meta(conn: &Conn) -> bool {
    matches!(conn.provider.id.as_str(), "meta-whatsapp" | "wapi")
}

/// What keeps templates from being written through this connection; empty when nothing does.
pub fn missing(conn: &Conn) -> String {
    if !is_meta(conn) && !matches!(conn.provider.id.as_str(), "aisensy" | "gupshup") {
        return format!(
            "Templates of {} are written in its own dashboard.",
            conn.provider.name
        );
    }
    let why = templates::readable(conn).err().unwrap_or_default();
    why.to_owned()
}

#[derive(Debug, Clone, PartialEq)]
struct Button {
    text: String,
    /// reply, url or phone.
    kind: String,
    value: String,
}

impl Button {
    fn json(&self) -> Value {
        match self.kind.as_str() {
            "url" => json!({ "type": "URL", "text": self.text, "url": self.value }),
            "phone" => {
                json!({ "type": "PHONE_NUMBER", "text": self.text, "phone_number": self.value })
            }
            _ => json!({ "type": "QUICK_REPLY", "text": self.text }),
        }
    }
}

/// A template as it was written in Communications.
#[derive(Debug, Clone)]
pub struct New {
    name: String,
    language: String,
    /// marketing, utility or authentication.
    category: String,
    /// none, text, image, video or document.
    header: String,
    title: String,
    media: String,
    body: String,
    samples: Vec<String>,
    footer: String,
    buttons: Vec<Button>,
}

fn is_name(name: &str) -> bool {
    (1..=512).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl New {
    pub fn read(args: &Value) -> Result<Self, String> {
        let list = |k: &str| args[k].as_array().cloned().unwrap_or_default();
        let header = arg(args, "header");
        let new = Self {
            name: arg(args, "name"),
            language: arg(args, "language"),
            category: arg(args, "category"),
            title: if header == "text" {
                arg(args, "headerText")
            } else {
                String::new()
            },
            header,
            media: arg(args, "mediaUrl"),
            body: arg(args, "body"),
            samples: list("samples")
                .iter()
                .map(|s| value_str(s).trim().to_owned())
                .collect(),
            footer: arg(args, "footer"),
            buttons: list("buttons")
                .iter()
                .map(|b| Button {
                    text: arg(b, "text"),
                    kind: arg(b, "kind"),
                    value: arg(b, "value"),
                })
                .collect(),
        };
        let wrong = if !is_name(&new.name) {
            "A template name has small letters, digits and _ only."
        } else if new.language.is_empty() || new.language.len() > 20 {
            "Choose the language of the template."
        } else if !whatsapp::CATEGORIES[..3].contains(&new.category.as_str()) {
            "Choose marketing, utility or authentication."
        } else if new.body.is_empty() {
            "Write the message of the template."
        } else if places(&new.body).0 != new.samples.len()
            || new.samples.iter().any(String::is_empty)
        {
            "Give a sample for every variable of the message."
        } else {
            return Ok(new);
        };
        Err(wrong.into())
    }

    /// The kind of file above the message; empty when there is none.
    fn file(&self) -> String {
        match self.header.as_str() {
            "image" | "video" | "document" => self.header.to_uppercase(),
            _ => String::new(),
        }
    }

    /// The message with its samples in brackets, as AiSensy and Gupshup want it.
    fn bracketed(&self) -> String {
        self.samples
            .iter()
            .enumerate()
            .fold(self.body.clone(), |text, (n, s)| {
                text.replace(&format!("{{{{{}}}}}", n + 1), &format!("[{s}]"))
            })
    }

    /// Meta's parts of a template. `sample` is the file of its header, once it was uploaded.
    fn components(&self, sample: &str) -> Value {
        if self.category == "authentication" {
            // WhatsApp writes the text of a code itself, and wants a button that copies it.
            let copy = self.buttons.first().map_or("Copy code", |b| &b.text);
            return json!([
                { "type": "BODY", "add_security_recommendation": true },
                { "type": "BUTTONS", "buttons": [{ "type": "OTP", "otp_type": "COPY_CODE", "text": copy }] },
            ]);
        }
        let mut out = Vec::new();
        if !sample.is_empty() {
            out.push(json!({ "type": "HEADER", "format": self.file(), "example": { "header_handle": [sample] } }));
        } else if !self.title.is_empty() {
            out.push(json!({ "type": "HEADER", "format": "TEXT", "text": self.title }));
        }
        let mut body = json!({ "type": "BODY", "text": self.body });
        if !self.samples.is_empty() {
            body["example"] = json!({ "body_text": [self.samples] });
        }
        out.push(body);
        if !self.footer.is_empty() {
            out.push(json!({ "type": "FOOTER", "text": self.footer }));
        }
        if !self.buttons.is_empty() {
            // WhatsApp wants the answers together, not between the others.
            let (replies, others): (Vec<&Button>, Vec<&Button>) =
                self.buttons.iter().partition(|b| b.kind == "reply");
            let all: Vec<Value> = replies
                .into_iter()
                .chain(others)
                .map(Button::json)
                .collect();
            out.push(json!({ "type": "BUTTONS", "buttons": all }));
        }
        json!(out)
    }
}

async fn send(req: crate::http::Req) -> Result<Value, String> {
    let v = json_or_error(req.send().await.map_err(|e| e.to_string())?).await?;
    // Some say no with a 200.
    if v["success"] == false || v["status"] == "error" {
        let why = provider_message(&v);
        return Err(why.unwrap_or_else(|| "The provider refused this.".into()));
    }
    Ok(v)
}

fn graph(ctx: &Ctx, conn: &Conn, path: &str) -> String {
    let version = conn.cfg("api_version");
    ctx.url(&format!("https://graph.facebook.com/{version}/{path}"))
}

/// The file of a header: its kind and what is in it.
async fn file(ctx: &Ctx, address: &str) -> Result<(String, Vec<u8>), String> {
    if !address.starts_with("https://") {
        return Err("The address of the header's file must start with https://.".into());
    }
    let got = ctx.http.get(ctx.url(address)).send().await;
    let res = got.map_err(|e| format!("The file of the header could not be read: {e}"))?;
    if !res.status().is_success() {
        let status = res.status();
        return Err(format!(
            "The file of the header could not be read ({status})."
        ));
    }
    let mime = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if !MEDIA.contains(&mime.as_str()) {
        let takes = "WhatsApp takes a JPEG or PNG picture, an MP4 video or a PDF in a header.";
        return Err(takes.into());
    }
    let mut bytes = Vec::new();
    let mut body = res.bytes_stream();
    while let Some(chunk) = body.next().await {
        bytes.extend_from_slice(&chunk.map_err(|_| "The file broke off while it was read.")?);
        if bytes.len() > SAMPLE {
            return Err("The file of the header is larger than 16 MB.".into());
        }
    }
    Ok((mime, bytes))
}

/// Hands Meta the file of a header, which it looks at before it approves the template: its handle there.
async fn upload(ctx: &Ctx, conn: &Conn, address: &str) -> Result<String, String> {
    let (mime, bytes) = file(ctx, address).await?;
    let token = conn.secret("access_token");
    let who = send(ctx.http.get(graph(ctx, conn, "app")).bearer_auth(&token)).await?;
    let app = value_str(&who["id"]);
    if app.is_empty() || !app.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Meta did not say which app the access token belongs to.".into());
    }
    let open = ctx
        .http
        .post(graph(ctx, conn, &format!("{app}/uploads")))
        .bearer_auth(&token)
        .query(&[
            ("file_length", bytes.len().to_string()),
            ("file_type", mime),
        ]);
    let session = value_str(&send(open).await?["id"]);
    if !session.starts_with("upload:") {
        return Err("Meta did not open an upload for the file of the header.".into());
    }
    let put = ctx
        .http
        .post(graph(ctx, conn, &session))
        .header("Authorization", format!("OAuth {token}"))
        .header("file_offset", "0")
        .body(bytes);
    let handle = value_str(&send(put).await?["h"]);
    if handle.is_empty() {
        return Err("Meta did not keep the file of the header.".into());
    }
    Ok(handle)
}

async fn at_meta(ctx: &Ctx, conn: &Conn, new: &New) -> Result<Value, String> {
    let sample = if new.file().is_empty() {
        String::new()
    } else {
        upload(ctx, conn, &new.media).await?
    };
    let body = json!({ "name": new.name, "language": new.language, "category": new.category.to_uppercase(),
        "components": new.components(&sample) });
    let path = format!("{}/message_templates", conn.cfg("business_account_id"));
    let req = ctx.http.post(graph(ctx, conn, &path)).json(&body);
    send(req.bearer_auth(conn.secret("access_token"))).await
}

async fn at_aisensy(ctx: &Ctx, conn: &Conn, new: &New) -> Result<Value, String> {
    if !new.buttons.is_empty() {
        return Err("AiSensy takes templates without buttons from here. Remove them, or write the template in its dashboard.".into());
    }
    let kind = match new.file().as_str() {
        "" => "TEXT".to_owned(),
        "DOCUMENT" => "FILE".to_owned(),
        file => file.to_owned(),
    };
    let mut body = json!({ "label": new.name, "name": new.name, "category": new.category.to_uppercase(),
        "language": new.language, "type": kind, "text": new.body, "sample_text": new.bracketed() });
    if !new.title.is_empty() {
        body["header_text"] = json!(new.title);
        body["header_type"] = json!("TEXT");
    } else if kind != "TEXT" {
        body["header_type"] = json!(kind);
    }
    if !new.footer.is_empty() {
        body["footer_text"] = json!(new.footer);
    }
    let req = aisensy::project(ctx, conn, reqwest::Method::POST, "wa_template/");
    send(req.json(&body)).await
}

async fn at_gupshup(ctx: &Ctx, conn: &Conn, new: &New) -> Result<Value, String> {
    if !new.file().is_empty() {
        return Err("Gupshup takes a header with a file only in its own dashboard. Choose a text header, or write the template there.".into());
    }
    let mut form = vec![
        ("elementName", new.name.clone()),
        ("languageCode", new.language.clone()),
        ("category", new.category.to_uppercase()),
        ("templateType", "TEXT".to_owned()),
        ("vertical", new.name.clone()),
        ("content", new.body.clone()),
        ("example", new.bracketed()),
        ("enableSample", "true".to_owned()),
        ("allowTemplateCategoryChange", "false".to_owned()),
    ];
    if !new.title.is_empty() {
        form.push(("header", new.title.clone()));
        form.push(("exampleHeader", new.title.clone()));
    }
    if !new.footer.is_empty() {
        form.push(("footer", new.footer.clone()));
    }
    if !new.buttons.is_empty() {
        let all: Vec<Value> = new.buttons.iter().map(Button::json).collect();
        form.push(("buttons", json!(all).to_string()));
    }
    let req = ctx.http.post(gupshup(ctx, conn, "")).form(&form);
    let v = send(req.header("apikey", conn.secret("api_key"))).await?;
    Ok(v["template"].clone())
}

fn gupshup(ctx: &Ctx, conn: &Conn, tail: &str) -> String {
    let app = conn.cfg("app_id");
    ctx.url(&format!(
        "https://api.gupshup.io/wa/app/{app}/template{tail}"
    ))
}

/// Writes the template at the provider: its id there, its state and why, as far as the answer says.
pub async fn create(ctx: &Ctx, conn: &Conn, new: &New) -> Result<Value, String> {
    let v = if is_meta(conn) {
        at_meta(ctx, conn, new).await?
    } else if new.category == "authentication" {
        return Err(format!(
            "A template for codes has a shape of its own: write it in the dashboard of {}.",
            conn.provider.name
        ));
    } else if conn.provider.id == "aisensy" {
        at_aisensy(ctx, conn, new).await?
    } else {
        at_gupshup(ctx, conn, new).await?
    };
    let of = |keys: &[&str]| {
        keys.iter()
            .map(|k| value_str(&v[*k]))
            .find(|s| !s.is_empty())
            .unwrap_or_default()
    };
    let said = of(&["status"]);
    let reason = of(&["rejected_reason", "rejectedReason", "reason"]);
    Ok(json!({
        "templateId": of(&["id", "_id"]), "reason": truncate(reason.trim_start_matches("NONE"), 400),
        "status": if said.is_empty() { "pending" } else { status(&said) },
    }))
}

/// Deletes a template by its name and the provider's id.
pub async fn delete(ctx: &Ctx, conn: &Conn, name: &str, id: &str) -> Result<(), String> {
    let plain = (1..=120).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !is_name(name) || !plain {
        return Err("Choose a template of the provider.".into());
    }
    let req = if is_meta(conn) {
        let path = format!("{}/message_templates", conn.cfg("business_account_id"));
        // With the id only this language goes.
        ctx.http
            .delete(graph(ctx, conn, &path))
            .bearer_auth(conn.secret("access_token"))
            .query(&[("hsm_id", id), ("name", name)])
    } else if conn.provider.id == "aisensy" {
        let path = format!("wa_template/{id}");
        aisensy::project(ctx, conn, reqwest::Method::DELETE, &path)
    } else {
        ctx.http
            .delete(gupshup(ctx, conn, &format!("/{name}")))
            .header("apikey", conn.secret("api_key"))
    };
    send(req).await?;
    Ok(())
}
