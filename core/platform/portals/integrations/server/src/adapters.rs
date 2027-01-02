//! What each provider does: test the connection, identify the account, send. Messaging providers (WhatsApp, SMS,
//! calls) live in `messaging.rs`.

use crate::attachments::File;
use crate::email::{Mail, header_map, put};
use crate::http::{Call, Ctx, json_or_error, note, truncate};
use crate::oauth::{self, META, value_str};
use crate::providers::Category;
#[cfg(test)]
use crate::providers::Provider;
use crate::store::Conn;
use crate::{
    ai, analytics, chat, code, domains, email, gateway, lookups, maps, messaging, push, services,
    shiprocket, slack, social, storage, stores,
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use lettre::message::header::{ContentType, HeaderName, HeaderValue};
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// What a message may say beyond its text. Each provider takes what it knows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    /// WhatsApp: the template's language; empty for the connection's.
    pub language: String,
    /// WhatsApp: the picture, video or document on top of a template.
    pub media_url: Option<String>,
    /// WhatsApp: the values of a template with named places, in the order of its text.
    pub named: Vec<(String, String)>,
    /// WhatsApp: a sign-in template, whose button copies the code.
    pub code_button: bool,
    /// WhatsApp: the kind the template is billed as; empty when the template is not known here.
    pub category: String,
    /// Email
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub reply_to: String,
    /// The message this one answers and those before it (`<id@host>`), so that mail apps show one conversation.
    pub in_reply_to: String,
    pub references: String,
    /// Addresses of the files to attach, read into `files` right before sending.
    pub links: Vec<String>,
    pub files: Vec<File>,
    /// Where one click stops these emails (https).
    pub unsubscribe: String,
    /// Team chat: what the message is about, opened with a button.
    pub link: String,
    /// Slack: the moment of the message this one answers in its thread.
    pub thread: String,
    /// Slack: the name it is posted under, and its picture (`:bell:` or an https address); empty for the app's own.
    pub sender: String,
    pub icon: String,
    /// Slack: a layout of its own (Block Kit) in place of the title and text.
    pub layout: Option<serde_json::Value>,
}

/// A message for team chat as one text: its title, what it says and its link, nothing twice.
pub fn plain(title: &str, text: &str, link: &str) -> String {
    let (title, text, link) = (title.trim(), text.trim(), link.trim());
    let mut parts = Vec::new();
    if !title.is_empty() && !text.starts_with(title) {
        parts.push(title);
    }
    if !text.is_empty() {
        parts.push(text);
    }
    if !link.is_empty() && !text.contains(link) {
        parts.push(link);
    }
    parts.join("\n")
}

/// What a post may be beyond a text with a picture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PostExtra {
    /// post | carousel | reel | story; empty for a post.
    pub format: String,
    /// Every picture and video, in order.
    pub media: Vec<String>,
    /// Written under the post once it is out.
    pub first_comment: String,
    /// What the first picture shows, for people who cannot see it.
    pub alt_text: String,
    /// Instagram accounts the post is shared with.
    pub collaborators: Vec<String>,
    pub settings: PostSettings,
}

/// What a post is set to at its network; each network reads what it has.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PostSettings {
    pub ai_generated: bool,
    /// "everyone", "following" or "mentioned"; empty for the network's own.
    pub who_can_reply: String,
    pub topic: String,
    pub spoiler: bool,
    pub paid_partnership: bool,
    pub reels_tab_only: bool,
    /// "public" or "connections".
    pub linkedin_visibility: String,
    pub no_reshare: bool,
    /// "public", "unlisted" or "private"; empty for what the connection says.
    pub youtube_visibility: String,
    pub made_for_kids: bool,
    pub video_tags: Vec<String>,
    pub quiet_upload: bool,
}

/// What a portal asked to send.
#[derive(Debug, Clone)]
pub enum Outbound {
    /// Email, SMS or WhatsApp. `template` and `params` for providers that need approved templates.
    Message {
        to: String,
        subject: String,
        body: String,
        template: Option<String>,
        params: Vec<String>,
        options: Box<Options>,
    },
    /// A WhatsApp message people answer with a tap: up to three buttons or a list, with or without a file. Providers
    /// without them get the choices as numbered lines.
    Rich {
        to: String,
        body: String,
        buttons: Vec<Choice>,
        /// What opens the list.
        list_button: String,
        rows: Vec<Choice>,
        media_url: Option<String>,
    },
    /// Ring `agent` first, then connect `to`.
    Call { to: String, agent: String },
    /// A social post. Instagram needs an image URL, YouTube a video URL.
    Post {
        text: String,
        title: String,
        media_url: Option<String>,
        link: Option<String>,
        extra: Box<PostExtra>,
    },
    /// A question to a language model; the answer comes back in [`Sent::detail`].
    Prompt { prompt: String },
}

/// A button or a list row: `id` comes back when it is tapped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub title: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    /// The provider's id for what was sent.
    pub reference: String,
    /// sent | initiated | published | completed
    pub status: &'static str,
    pub link: Option<String>,
    /// What came back worth showing: a model's answer.
    pub detail: Option<String>,
}

impl Sent {
    pub fn new(reference: impl Into<String>, status: &'static str) -> Self {
        Self {
            reference: reference.into(),
            status,
            link: None,
            detail: None,
        }
    }
}

#[cfg(test)]
pub fn supported(p: &Provider) -> bool {
    matches!(
        p.id.as_str(),
        "gmail"
            | "microsoft365"
            | "smtp"
            | "mailflare"
            | "sendgrid"
            | "resend"
            | "facebook"
            | "instagram"
            | "threads"
            | "linkedin"
            | "x"
            | "youtube"
            | "google-maps"
            | "google-business"
            | "leaflet"
            | "mapbox"
            | "slack"
            | "shiprocket"
    ) || messaging::supported(&p.id)
        || chat::supported(&p.id)
        || email::supported(&p.id)
        || maps::supported(&p.id)
        || storage::supported(&p.id)
        || ai::supported(&p.id)
        || stores::supported(&p.id)
        || code::supported(&p.id)
        || domains::supported(&p.id)
        || analytics::supported(&p.id)
        || lookups::supported(&p.id)
        || push::supported(&p.id)
        || gateway::of(&p.id).is_some()
}

async fn get(ctx: &Ctx, url: &str, token: &str) -> Result<Value, String> {
    json_or_error(
        ctx.http
            .get(ctx.url(url))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
}

/// A company Page at LinkedIn: its names and address there.
pub async fn linkedin_page(ctx: &Ctx, conn: &Conn, token: &str, id: &str) -> Result<Value, String> {
    let url = ctx.url(&format!("https://api.linkedin.com/rest/organizations/{id}"));
    let ask = crate::social::linked(conn, ctx.http.get(url), token);
    json_or_error(ask.send().await.map_err(|e| e.to_string())?).await
}

/// Who the OAuth connection belongs to.
pub async fn identify(ctx: &Ctx, conn: &mut Conn) -> Result<(), String> {
    let (token, _) = oauth::access_token(ctx, conn).await?;
    let (id, name) = match conn.provider.id.as_str() {
        "gmail" | "google-calendar" => {
            let me = get(
                ctx,
                "https://openidconnect.googleapis.com/v1/userinfo",
                &token,
            )
            .await?;
            (value_str(&me["sub"]), value_str(&me["email"]))
        }
        "microsoft365" => {
            let me = get(
                ctx,
                "https://graph.microsoft.com/v1.0/me?$select=mail,userPrincipalName,displayName",
                &token,
            )
            .await?;
            let mail = if me["mail"].is_string() {
                value_str(&me["mail"])
            } else {
                value_str(&me["userPrincipalName"])
            };
            (mail.clone(), mail)
        }
        "google-drive" => {
            let url =
                "https://www.googleapis.com/drive/v3/about?fields=user(displayName,emailAddress)";
            let me = get(ctx, url, &token).await?;
            let mail = value_str(&me["user"]["emailAddress"]);
            (mail.clone(), mail)
        }
        "linkedin" if conn.account("kind") == "page" => {
            let id = conn.account("id");
            let page = linkedin_page(ctx, conn, &token, &id).await?;
            (id, value_str(&page["localizedName"]))
        }
        "google-business" => crate::google_business::account(ctx, &token).await?,
        "linkedin" => {
            let me = get(ctx, "https://api.linkedin.com/v2/userinfo", &token).await?;
            (value_str(&me["sub"]), value_str(&me["name"]))
        }
        "x" => {
            let me = get(ctx, "https://api.x.com/2/users/me", &token).await?;
            (
                value_str(&me["data"]["id"]),
                format!("@{}", value_str(&me["data"]["username"])),
            )
        }
        "youtube" => {
            let me = get(
                ctx,
                "https://youtube.googleapis.com/youtube/v3/channels?part=id,snippet&mine=true",
                &token,
            )
            .await?;
            let ch = me["items"]
                .get(0)
                .ok_or("This Google account has no YouTube channel.")?;
            (value_str(&ch["id"]), value_str(&ch["snippet"]["title"]))
        }
        _ => return Ok(()),
    };
    conn.account.insert("id".into(), json!(id));
    conn.account.insert("name".into(), json!(name));
    Ok(())
}

/// A harmless call that proves the credentials work. Returns a line for the person.
pub async fn test(ctx: &Ctx, conn: &mut Conn) -> Result<String, String> {
    match conn.provider.category {
        Category::Whatsapp | Category::Sms | Category::Voice => {
            return messaging::test(ctx, conn).await;
        }
        Category::Storage => return storage::test(ctx, conn).await,
        Category::Ai => return ai::test(ctx, conn).await,
        Category::Push => return push::test(ctx, conn).await,
        Category::Shipping => return shiprocket::test(ctx, conn).await,
        Category::Payments => return gateway::test(ctx, conn).await,
        Category::Store => return stores::test(ctx, conn).await,
        Category::Code => return code::test(ctx, conn).await,
        Category::Domains => return domains::test(ctx, conn).await,
        Category::Analytics => return analytics::test(ctx, conn).await,
        Category::Data => return crate::data::test(ctx, conn).await,
        Category::Calendar => return crate::calendar::test(ctx, conn).await,
        Category::Search | Category::Verify => return lookups::test(ctx, conn).await,
        Category::Login | Category::Speech | Category::Stock | Category::Kyc => {
            return services::test(ctx, conn).await;
        }
        Category::Chat if chat::supported(&conn.provider.id) => {
            return chat::test(ctx, conn).await;
        }
        Category::Email if email::supported(&conn.provider.id) => {
            return email::test(ctx, conn).await;
        }
        Category::Maps if maps::supported(&conn.provider.id) => {
            return maps::test(ctx, conn).await;
        }
        _ => {}
    }
    match conn.provider.id.as_str() {
        "slack" => slack::test(ctx, conn).await,
        "gmail" | "microsoft365" | "linkedin" | "x" | "youtube" | "google-business" => {
            identify(ctx, conn).await?;
            Ok(format!("Connected as {}.", conn.account("name")))
        }
        "facebook" => {
            let page = conn.account("id");
            let me = get(
                ctx,
                &format!("https://graph.facebook.com/{META}/{page}?fields=id,name"),
                &conn.secret("page_token"),
            )
            .await?;
            Ok(format!("Posting to the Page {}.", value_str(&me["name"])))
        }
        "instagram" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            let me = get(
                ctx,
                &format!("https://graph.instagram.com/{META}/me?fields=user_id,username"),
                &token,
            )
            .await?;
            Ok(format!("Connected as @{}.", value_str(&me["username"])))
        }
        "threads" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            let me = get(
                ctx,
                "https://graph.threads.com/v1.0/me?fields=id,username",
                &token,
            )
            .await?;
            Ok(format!("Connected as @{}.", value_str(&me["username"])))
        }
        "smtp" => {
            let ok = smtp_transport(ctx, conn)
                .await?
                .test_connection()
                .await
                .map_err(|e| e.to_string())?;
            if !ok {
                return Err("The SMTP server did not accept the connection.".into());
            }
            if crate::mailbox::on(conn) {
                crate::imap::Inbox::open(ctx, conn).await?.close().await;
            }
            Ok(format!("Signed in to {}.", conn.cfg("host")))
        }
        "mailflare" => {
            // No ping endpoint: an empty send is rejected for its body (400) only after the key and scope pass (401).
            let url = format!("{}/api/v1/send", conn.cfg("base_url").trim_end_matches('/'));
            let res = ctx
                .http
                .post(ctx.url(&url))
                .bearer_auth(conn.secret("api_key"))
                .json(&json!({}))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            match res.status().as_u16() {
                400 | 422 => Ok("The API key can send.".into()),
                401 | 403 => {
                    Err("Mailflare refused the API key (it needs the \"send\" scope).".into())
                }
                s => Err(format!("Mailflare answered {s}.")),
            }
        }
        "sendgrid" => {
            let host = if conn.cfg("region") == "eu" {
                "https://api.eu.sendgrid.com"
            } else {
                "https://api.sendgrid.com"
            };
            let scopes = get(ctx, &format!("{host}/v3/scopes"), &conn.secret("api_key")).await?;
            if scopes["scopes"]
                .as_array()
                .is_some_and(|s| s.iter().any(|x| x == "mail.send"))
            {
                Ok("The API key can send mail.".into())
            } else {
                Err("The API key works but lacks the Mail Send permission.".into())
            }
        }
        "resend" => {
            let res = ctx
                .http
                .get(ctx.url("https://api.resend.com/domains?limit=1"))
                .bearer_auth(conn.secret("api_key"))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let status = res.status().as_u16();
            let body: Value = res.json().await.unwrap_or(Value::Null);
            match (status, body["name"].as_str()) {
                (200, _) => Ok("The API key works.".into()),
                (401, Some("restricted_api_key")) => Ok("The sending-only API key works.".into()),
                _ => Err(format!("Resend refused the API key ({status}).")),
            }
        }
        "google-maps" => {
            let key = conn.secret("server_api_key");
            if key.is_empty() {
                return Ok("Saved. Add a server key to test it here; the browser key is checked by the map preview.".into());
            }
            let res = json_or_error(
                ctx.http
                    .get(ctx.url("https://maps.googleapis.com/maps/api/geocode/json"))
                    .query(&[("address", "India Gate, New Delhi"), ("key", key.as_str())])
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await?;
            match res["status"].as_str() {
                Some("OK" | "ZERO_RESULTS") => Ok("The Geocoding API answered.".into()),
                Some(s) => Err(format!("{s}: {}", value_str(&res["error_message"]))),
                None => Err("Unexpected answer from Google.".into()),
            }
        }
        "leaflet" => {
            let base = conn.cfg("geocoder_url");
            let res = json_or_error(
                ctx.http
                    .get(ctx.url(&format!("{}/search", base.trim_end_matches('/'))))
                    .query(&[("q", "New Delhi"), ("format", "jsonv2"), ("limit", "1")])
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await?;
            if res.as_array().is_some_and(|a| !a.is_empty()) {
                Ok("Address search answered.".into())
            } else {
                Err("The geocoder returned nothing.".into())
            }
        }
        "mapbox" => {
            let res = ctx
                .http
                .get(ctx.url("https://api.mapbox.com/search/geocode/v6/forward"))
                .query(&[
                    ("q", "New Delhi"),
                    ("limit", "1"),
                    ("access_token", conn.cfg("public_token").as_str()),
                ])
                .header("Referer", "https://integrations.dashapp.cloud/")
                .send()
                .await
                .map_err(|e| e.to_string())?;
            match res.status().as_u16() {
                200 => Ok("The token works.".into()),
                401 => Err("Mapbox: invalid token.".into()),
                403 => Err("Mapbox refused the token: check its URL restrictions include https://*.dashapp.cloud.".into()),
                s => Err(format!("Mapbox answered {s}.")),
            }
        }
        other => Err(format!("No test for {other}.")),
    }
}

pub(crate) fn mailbox(conn: &Conn, address: &str) -> Result<Mailbox, String> {
    let name = conn.cfg("from_name");
    if address.contains('<') || name.is_empty() {
        return address
            .parse::<Mailbox>()
            .map_err(|e| format!("From address: {e}"));
    }
    Ok(Mailbox::new(
        Some(name),
        address.parse().map_err(|e| format!("From address: {e}"))?,
    ))
}

/// A body written as HTML (a rendered email template) goes out as HTML; anything else as plain text.
pub fn is_html(body: &str) -> bool {
    let t = body.trim_start();
    t.starts_with('<') && body.contains("</")
}

fn content_type(body: &str) -> ContentType {
    if is_html(body) {
        ContentType::TEXT_HTML
    } else {
        ContentType::TEXT_PLAIN
    }
}

/// The message as a mail server takes it. `keep_bcc`: Gmail reads the hidden recipients from the header and takes
/// them out itself.
fn mime(
    conn: &Conn,
    from: &str,
    mail: &Mail,
    subject: &str,
    keep_bcc: bool,
) -> Result<lettre::Message, String> {
    let address = |what: &str, a: &str| {
        a.parse::<Mailbox>()
            .map_err(|e| format!("{what} address: {e}"))
    };
    let o = mail.options;
    let mut b = lettre::Message::builder()
        .from(mailbox(conn, from)?)
        .to(address("To", mail.to)?)
        .subject(subject);
    for a in &o.cc {
        b = b.cc(address("CC", a)?);
    }
    for a in &o.bcc {
        b = b.bcc(address("BCC", a)?);
    }
    if !o.reply_to.is_empty() {
        b = b.reply_to(address("Reply-to", &o.reply_to)?);
    }
    if keep_bcc {
        b = b.keep_bcc();
    }
    let text = SinglePart::builder()
        .header(content_type(mail.body))
        .body(mail.body.to_owned());
    let mut msg = if o.files.is_empty() {
        b.singlepart(text)
    } else {
        let mut parts = MultiPart::mixed().singlepart(text);
        for f in &o.files {
            let kind = ContentType::parse(&f.mime).unwrap_or(ContentType::TEXT_PLAIN);
            parts = parts.singlepart(Attachment::new(f.name.clone()).body(f.bytes.clone(), kind));
        }
        b.multipart(parts)
    }
    .map_err(|e| e.to_string())?;
    for (name, value) in mail.headers() {
        msg.headers_mut().insert_raw(HeaderValue::new(
            HeaderName::new_from_ascii_str(name),
            value,
        ));
    }
    Ok(msg)
}

pub type Smtp = AsyncSmtpTransport<Tokio1Executor>;

/// The connection's mail server, reached exactly where its name was checked and proving that name with its
/// certificate.
async fn smtp_transport(ctx: &Ctx, conn: &Conn) -> Result<Smtp, String> {
    let host = conn.cfg("host");
    let port: u16 = conn
        .cfg("port")
        .parse()
        .map_err(|_| "Port must be a number.")?;
    let at = ctx.address(&host, port).await?;
    let proof = TlsParameters::new(host).map_err(|e| e.to_string())?;
    let builder = Smtp::builder_dangerous(at.ip().to_string())
        .port(port)
        .tls(if conn.cfg("security") == "tls" {
            Tls::Wrapper(proof)
        } else {
            Tls::Required(proof)
        })
        .timeout(Some(Duration::from_secs(20)));
    let user = conn.cfg("username");
    Ok(if user.is_empty() {
        builder
    } else {
        builder.credentials(Credentials::new(user, conn.secret("password")))
    }
    .build())
}

pub async fn send_smtp(server: &Smtp, host: String, msg: lettre::Message) -> Result<Sent, String> {
    let started = Instant::now();
    let sent = server.send(msg).await;
    // A mail server that was never reached, or that said "not now", has not taken the email.
    let unreached = |e: &lettre::transport::smtp::Error| {
        e.is_tls() || e.to_string().starts_with("Connection error")
    };
    note(Call {
        method: "SMTP".into(),
        host,
        status: match &sent {
            Ok(_) => Some(250),
            Err(e) => e.status().map(u16::from),
        },
        millis: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        error: sent.as_ref().err().map(ToString::to_string),
        unreached: sent.as_ref().is_err_and(unreached),
        busy: sent
            .as_ref()
            .is_err_and(lettre::transport::smtp::Error::is_transient),
        ..Call::default()
    });
    let res = sent.map_err(|e| e.to_string())?;
    Ok(Sent::new(
        truncate(&res.message().collect::<Vec<_>>().join(" "), 120),
        "sent",
    ))
}

pub async fn send(ctx: &Ctx, conn: &mut Conn, out: &Outbound) -> Result<Sent, String> {
    match conn.provider.category {
        Category::Whatsapp | Category::Sms | Category::Voice => {
            messaging::send(ctx, conn, out).await
        }
        Category::Email => match out {
            Outbound::Message {
                to,
                subject,
                body,
                options,
                ..
            } => {
                // Answers go where the message says, else where the connection does.
                let mut options = options.clone();
                if options.reply_to.is_empty() {
                    options.reply_to = conn.cfg("reply_to");
                }
                let mail = Mail {
                    to,
                    subject,
                    body,
                    options: &options,
                };
                if email::supported(&conn.provider.id) {
                    email::send(ctx, conn, &mail).await
                } else {
                    send_email(ctx, conn, &mail).await
                }
            }
            _ => Err("Email connections only send messages.".into()),
        },
        Category::Social => social::publish(ctx, conn, out).await,
        Category::Push => match out {
            Outbound::Message {
                to, subject, body, ..
            } => push::send(ctx, conn, to, subject, body).await,
            _ => Err("Push connections only send notifications.".into()),
        },
        Category::Maps => Err("Maps connections do not send anything.".into()),
        Category::Chat => match out {
            Outbound::Message {
                to,
                subject,
                body,
                options,
                ..
            } => {
                if chat::supported(&conn.provider.id) {
                    chat::send(ctx, conn, to, &plain(subject, body, &options.link)).await
                } else {
                    slack::send(ctx, conn, to, subject, body, options).await
                }
            }
            _ => Err("Team chat connections only post messages.".into()),
        },
        Category::Ai => match out {
            Outbound::Prompt { prompt } => ai::prompt(ctx, conn, prompt).await,
            _ => Err("AI connections only answer prompts.".into()),
        },
        Category::Storage => Err("Storage connections take uploads, not messages.".into()),
        Category::Search
        | Category::Verify
        | Category::Login
        | Category::Speech
        | Category::Stock
        | Category::Kyc => {
            Err("Search and checking connections answer questions, they send nothing.".into())
        }
        Category::Store
        | Category::Code
        | Category::Domains
        | Category::Analytics
        | Category::Data
        | Category::Calendar
        | Category::Shipping
        | Category::Payments => Err(format!(
            "{} connections are tested, not sent through.",
            conn.provider.name
        )),
    }
}

async fn send_email(ctx: &Ctx, conn: &mut Conn, mail: &Mail<'_>) -> Result<Sent, String> {
    let (to, body, o) = (mail.to, mail.body, mail.options);
    let subject = if mail.subject.is_empty() {
        "(no subject)"
    } else {
        mail.subject
    };
    match conn.provider.id.as_str() {
        "gmail" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            let raw = mime(conn, &conn.account("name"), mail, subject, true)?.formatted();
            let res = json_or_error(
                ctx.http
                    .post(ctx.url("https://gmail.googleapis.com/gmail/v1/users/me/messages/send"))
                    .bearer_auth(token)
                    .json(&json!({ "raw": URL_SAFE_NO_PAD.encode(raw) }))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await?;
            Ok(Sent::new(value_str(&res["id"]), "sent"))
        }
        "microsoft365" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            let people = |list: &[String]| {
                json!(
                    list.iter()
                        .map(|a| json!({ "emailAddress": { "address": a } }))
                        .collect::<Vec<_>>()
                )
            };
            let mut m = json!({ "subject": subject,
                "body": { "contentType": if is_html(body) { "HTML" } else { "Text" }, "content": body },
                "toRecipients": people(&[to.to_owned()]) });
            put(&mut m, "ccRecipients", people(&o.cc));
            put(&mut m, "bccRecipients", people(&o.bcc));
            if !o.reply_to.is_empty() {
                m["replyTo"] = people(std::slice::from_ref(&o.reply_to));
            }
            // Microsoft lets an app set only headers that start with "x-", so no List-Unsubscribe here.
            let mut files = mail.files("name", "contentType", "contentBytes");
            for f in &mut files {
                f["@odata.type"] = json!("#microsoft.graph.fileAttachment");
            }
            put(&mut m, "attachments", json!(files));
            json_or_error(
                ctx.http
                    .post(ctx.url("https://graph.microsoft.com/v1.0/me/sendMail"))
                    .bearer_auth(token)
                    .json(&json!({ "message": m, "saveToSentItems": true }))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await?;
            Ok(Sent::new("", "sent"))
        }
        "smtp" => {
            let msg = mime(conn, &conn.cfg("from_email"), mail, subject, false)?;
            send_smtp(&smtp_transport(ctx, conn).await?, conn.cfg("host"), msg).await
        }
        "mailflare" => {
            if !(o.cc.is_empty() && o.bcc.is_empty() && o.files.is_empty()) {
                return Err("Mailflare takes no CC, BCC or attachments.".into());
            }
            let url = format!("{}/api/v1/send", conn.cfg("base_url").trim_end_matches('/'));
            let res = json_or_error(ctx.http.post(ctx.url(&url)).bearer_auth(conn.secret("api_key")).json(&json!({
                "mailboxId": conn.cfg("mailbox_id"), "from": conn.cfg("from_email"), "to": [to], "subject": subject, "text": body
            })).send().await.map_err(|e| e.to_string())?).await?;
            Ok(Sent::new(
                value_str(
                    res.get("id")
                        .or_else(|| res.get("messageId"))
                        .unwrap_or(&Value::Null),
                ),
                "sent",
            ))
        }
        "sendgrid" => {
            let host = if conn.cfg("region") == "eu" {
                "https://api.eu.sendgrid.com"
            } else {
                "https://api.sendgrid.com"
            };
            let mut from = json!({ "email": conn.cfg("from_email") });
            if !conn.cfg("from_name").is_empty() {
                from["name"] = json!(conn.cfg("from_name"));
            }
            let people = |list: &[String]| {
                json!(
                    list.iter()
                        .map(|a| json!({ "email": a }))
                        .collect::<Vec<_>>()
                )
            };
            let mut who = json!({ "to": [{ "email": to }] });
            put(&mut who, "cc", people(&o.cc));
            put(&mut who, "bcc", people(&o.bcc));
            let mut m = json!({ "personalizations": [who], "from": from, "subject": subject,
                "content": [{ "type": if is_html(body) { "text/html" } else { "text/plain" }, "value": body }] });
            if !o.reply_to.is_empty() {
                m["reply_to"] = json!({ "email": o.reply_to });
            }
            put(&mut m, "headers", header_map(mail));
            put(
                &mut m,
                "attachments",
                json!(mail.files("filename", "type", "content")),
            );
            let res = ctx
                .http
                .post(ctx.url(&format!("{host}/v3/mail/send")))
                .bearer_auth(conn.secret("api_key"))
                .json(&m)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let id = res
                .headers()
                .get("x-message-id")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            json_or_error(res).await?;
            Ok(Sent::new(id, "sent"))
        }
        "resend" => {
            let mut m = json!({ "from": conn.cfg("from_email"), "to": [to], "subject": subject,
                (if is_html(body) { "html" } else { "text" }): body });
            put(&mut m, "cc", json!(o.cc));
            put(&mut m, "bcc", json!(o.bcc));
            put(&mut m, "reply_to", json!(o.reply_to));
            put(&mut m, "headers", header_map(mail));
            put(
                &mut m,
                "attachments",
                json!(mail.files("filename", "content_type", "content")),
            );
            let mut req = ctx
                .http
                .post(ctx.url("https://api.resend.com/emails"))
                .bearer_auth(conn.secret("api_key"))
                .json(&m);
            // Resend sends an email with the same key only once, however often it is asked.
            if !conn.key.is_empty() {
                req = req.header("Idempotency-Key", &conn.key);
            }
            let res = json_or_error(req.send().await.map_err(|e| e.to_string())?).await?;
            Ok(Sent::new(value_str(&res["id"]), "sent"))
        }
        other => Err(format!("{other} cannot send email.")),
    }
}

/// What the browser needs to draw a map (nothing secret).
pub fn browser_config(conn: &Conn) -> Option<Value> {
    Some(match conn.provider.id.as_str() {
        "google-maps" => {
            json!({ "kind": "google", "key": conn.cfg("browser_api_key"), "mapId": conn.cfg("map_id") })
        }
        "leaflet" => {
            json!({ "kind": "leaflet", "tileUrl": conn.cfg("tile_url"), "attribution": conn.cfg("attribution") })
        }
        "mapbox" => {
            json!({ "kind": "mapbox", "token": conn.cfg("public_token"), "style": conn.cfg("style") })
        }
        _ => return maps::browser_config(conn),
    })
}
