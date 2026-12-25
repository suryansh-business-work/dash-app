//! WhatsApp, SMS and calling providers. Phone numbers without a country code are taken as Indian (+91).

use crate::adapters::{Choice, Options, Outbound, Sent};
use crate::http::{Ctx, json_or_error, note_busy};
use crate::oauth::value_str;
use crate::store::Conn;
use serde_json::{Value, json};

#[cfg(test)]
pub fn supported(id: &str) -> bool {
    matches!(
        id,
        "meta-whatsapp"
            | "wapi"
            | "aisensy"
            | "wati"
            | "gupshup"
            | "interakt"
            | "twilio-sms"
            | "msg91"
            | "msg91-otp"
            | "fast2sms"
            | "vonage"
            | "plivo-sms"
            | "twilio-voice"
            | "vobiz"
            | "exotel"
            | "plivo-voice"
    )
}

/// MSG91's OTP widget: it sends the code and checks it, so the code never passes through here.
const MSG91_OTP_SEND: &str = "https://api.msg91.com/api/v5/widget/sendOtp";
const MSG91_OTP_REPORT: &str = "https://control.msg91.com/api/v5/report/analytics/p/widget";
/// The ways the widget can send its code again to a phone.
pub const CODE_WAYS: [&str; 3] = ["sms", "whatsapp", "voice"];

/// MSG91 answers a refusal with HTTP 200: `type: "error"`, `{ error }` or `status: "fail"`. The reason, if refused.
pub fn msg91_refusal(v: &Value) -> Option<String> {
    let refused = v["type"] == "error"
        || v["status"] == "fail"
        || v.get("error").is_some_and(|e| !e.is_null());
    refused.then(|| {
        [&v["message"], &v["error"], &v["errors"]]
            .into_iter()
            .map(value_str)
            .find(|s| !s.is_empty())
            .unwrap_or_else(|| "no reason given".into())
    })
}

/// Digits with the country code (no +): "9876543210" → "919876543210".
pub fn intl_digits(phone: &str) -> Result<String, String> {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_start_matches("00").to_owned();
    let d = if digits.len() == 10 && !phone.trim_start().starts_with('+') {
        format!("91{digits}")
    } else if digits.len() == 11 && digits.starts_with('0') {
        format!("91{}", &digits[1..])
    } else {
        digits
    };
    if (10..=15).contains(&d.len()) {
        Ok(d)
    } else {
        Err(format!("\"{phone}\" is not a phone number."))
    }
}

pub fn e164(phone: &str) -> Result<String, String> {
    intl_digits(phone).map(|d| format!("+{d}"))
}

/// The 10-digit Indian number (Fast2SMS, Interakt).
pub fn indian_local(phone: &str) -> Result<String, String> {
    let d = intl_digits(phone)?;
    d.strip_prefix("91")
        .filter(|l| l.len() == 10)
        .map(str::to_owned)
        .ok_or_else(|| format!("{phone} is not an Indian mobile number."))
}

/// A refusal inside a 200 answer, in the provider's words: a sentence, or a list of them.
fn refused(who: &str, v: &Value) -> String {
    let said = match &v["message"] {
        Value::Array(all) => all.iter().map(value_str).collect::<Vec<_>>().join(" "),
        one => value_str(one),
    };
    if said.is_empty() {
        format!("{who} did not accept it and gave no reason.")
    } else {
        format!("{who}: {said}")
    }
}

async fn send_json(req: crate::http::Req) -> Result<Value, String> {
    json_or_error(req.send().await.map_err(|e| e.to_string())?).await
}

pub fn exotel_host(conn: &Conn) -> &'static str {
    if conn.cfg("region") == "mumbai" {
        "https://api.in.exotel.com"
    } else {
        "https://api.exotel.com"
    }
}

pub async fn test(ctx: &Ctx, conn: &mut Conn) -> Result<String, String> {
    let c = &*conn;
    match c.provider.id.as_str() {
        // Wapi sends through the organization's own WhatsApp Business account on Meta's Cloud API.
        "meta-whatsapp" | "wapi" => {
            let v = send_json(
                ctx.http
                    .get(ctx.url(&format!(
                        "https://graph.facebook.com/{}/{}",
                        c.cfg("api_version"),
                        c.cfg("phone_number_id")
                    )))
                    .bearer_auth(c.secret("access_token")),
            )
            .await?;
            let said = format!(
                "{} ({}), quality {}.",
                value_str(&v["verified_name"]),
                value_str(&v["display_phone_number"]),
                value_str(&v["quality_rating"])
            );
            for key in ["verified_name", "display_phone_number"] {
                conn.account.insert(key.into(), json!(value_str(&v[key])));
            }
            Ok(said)
        }
        "wati" => {
            let v = send_json(
                ctx.http
                    .get(ctx.url(&format!(
                        "{}/api/ext/v3/messageTemplates?page_number=1&page_size=1",
                        c.cfg("api_host").trim_end_matches('/')
                    )))
                    .bearer_auth(c.secret("api_token")),
            )
            .await?;
            Ok(format!("Connected; {} templates.", value_str(&v["total"])))
        }
        "gupshup" => {
            let v = send_json(
                ctx.http
                    .get(ctx.url(&format!(
                        "https://api.gupshup.io/wa/app/{}/template",
                        c.cfg("app_id")
                    )))
                    .header("apikey", c.secret("api_key")),
            )
            .await?;
            Ok(format!(
                "Connected; {} templates.",
                v["templates"].as_array().map_or(0, Vec::len)
            ))
        }
        "aisensy" if !c.cfg("project_id").is_empty() && !c.secret("project_key").is_empty() => {
            let v = crate::whatsapp::aisensy_project(ctx, c).await?;
            Ok(format!(
                "Project {} ({}), {}.",
                value_str(&v["wa_display_name"]),
                value_str(&v["wa_number"]),
                value_str(&v["status"]).to_lowercase()
            ))
        }
        "aisensy" | "interakt" => Ok(format!(
            "Saved. {} has no test call: send a test message to check it.",
            c.provider.name
        )),
        "twilio-sms" | "twilio-voice" => {
            let sid = c.cfg("account_sid");
            let v = send_json(
                ctx.http
                    .get(ctx.url(&format!(
                        "https://api.twilio.com/2010-04-01/Accounts/{sid}.json"
                    )))
                    .basic_auth(&sid, Some(c.secret("auth_token"))),
            )
            .await?;
            Ok(format!(
                "Account {} is {}.",
                value_str(&v["friendly_name"]),
                value_str(&v["status"])
            ))
        }
        "msg91" => {
            send_json(
                ctx.http
                    .get(ctx.url("https://control.msg91.com/api/v5/flows"))
                    .header("authkey", c.secret("authkey")),
            )
            .await?;
            Ok("The auth key works.".into())
        }
        "msg91-otp" => {
            // The widget report of today: refused (in a 200 body) unless the auth key is the widget's.
            let today: String = mongodb::bson::DateTime::now()
                .try_to_rfc3339_string()
                .unwrap_or_default()
                .chars()
                .take(10)
                .collect();
            let v = send_json(
                ctx.http
                    .get(ctx.url(MSG91_OTP_REPORT))
                    .query(&[("startDate", today.as_str()), ("endDate", today.as_str())])
                    .header("authkey", c.secret("authkey")),
            )
            .await?;
            match msg91_refusal(&v) {
                Some(reason) => Err(format!("MSG91 refused the auth key: {reason}")),
                None => Ok("The auth key can read the OTP widget's reports.".into()),
            }
        }
        "fast2sms" => {
            let v = send_json(
                ctx.http
                    .post(ctx.url("https://www.fast2sms.com/dev/wallet"))
                    .header("authorization", c.secret("api_key")),
            )
            .await?;
            if v["return"] == json!(true) {
                Ok(format!("Wallet balance ₹{}.", value_str(&v["wallet"])))
            } else {
                Err(refused("Fast2SMS", &v))
            }
        }
        "vonage" => {
            let v = send_json(
                ctx.http
                    .get(ctx.url("https://rest.nexmo.com/account/get-balance"))
                    .basic_auth(c.cfg("api_key"), Some(c.secret("api_secret"))),
            )
            .await?;
            Ok(format!("Balance €{}.", value_str(&v["value"])))
        }
        "plivo-sms" | "plivo-voice" => {
            let id = c.cfg("auth_id");
            let v = send_json(
                ctx.http
                    .get(ctx.url(&format!("https://api.plivo.com/v1/Account/{id}/")))
                    .basic_auth(&id, Some(c.secret("auth_token"))),
            )
            .await?;
            Ok(format!("Credits ${}.", value_str(&v["cash_credits"])))
        }
        "vapi" => crate::voice_agent::test(ctx, c).await,
        "vobiz" => {
            let v = send_json(
                ctx.http
                    .get(ctx.url("https://api.vobiz.ai/api/v1/auth/me"))
                    .header("X-Auth-ID", c.cfg("auth_id"))
                    .header("X-Auth-Token", c.secret("auth_token")),
            )
            .await?;
            Ok(format!(
                "Account {} is active: {}.",
                value_str(&v["name"]),
                value_str(&v["is_active"])
            ))
        }
        "exotel" => {
            let sid = c.cfg("account_sid");
            send_json(
                ctx.http
                    .get(ctx.url(&format!(
                        "{}/v1/Accounts/{sid}/Balance.json",
                        exotel_host(c)
                    )))
                    .basic_auth(c.cfg("api_key"), Some(c.secret("api_token"))),
            )
            .await?;
            Ok("The API key works.".into())
        }
        other => Err(format!("No test for {other}.")),
    }
}

/// `name=value` lines become named variables; other lines are positional.
fn named(params: &[String]) -> Vec<(String, String)> {
    params
        .iter()
        .enumerate()
        .map(|(i, p)| match p.split_once('=') {
            Some((k, v)) if !k.trim().is_empty() && !k.contains(' ') => {
                (k.trim().to_owned(), v.trim().to_owned())
            }
            _ => (format!("VAR{}", i + 1), p.clone()),
        })
        .collect()
}

/// The sort of file an address ends in, as WhatsApp names it.
fn media_type(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    match path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" | "png" | "webp" | "gif" => "image",
        "mp4" | "3gp" => "video",
        "mp3" | "ogg" | "m4a" | "aac" | "amr" => "audio",
        _ => "document",
    }
}

fn file_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    path.rsplit('/')
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or("file")
        .to_owned()
}

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max - 1).collect();
    format!("{}…", kept.trim_end())
}

/// A message with buttons, a list or a file, where the provider has them.
async fn send_rich(ctx: &Ctx, conn: &mut Conn, out: &Outbound) -> Result<Sent, String> {
    let Outbound::Rich {
        to,
        body,
        buttons,
        list_button,
        rows,
        media_url,
    } = out
    else {
        return Err("Not a message with choices.".into());
    };
    let c = &*conn;
    match c.provider.id.as_str() {
        "meta-whatsapp" | "wapi" => {
            let mut payload = json!({ "messaging_product": "whatsapp", "recipient_type": "individual", "to": e164(to)? });
            if buttons.is_empty() && rows.is_empty() {
                let url = media_url.as_deref().unwrap_or_default();
                let kind = media_type(url);
                let mut file = json!({ "link": url });
                if !body.is_empty() && kind != "audio" {
                    file["caption"] = json!(cut(body, 1024));
                }
                if kind == "document" {
                    file["filename"] = json!(file_name(url));
                }
                payload["type"] = json!(kind);
                payload[kind] = file;
            } else {
                // A list takes no picture on top; buttons do.
                let mut i = if rows.is_empty() {
                    json!({ "type": "button", "action": { "buttons": buttons.iter().map(|b|
                        json!({ "type": "reply", "reply": { "id": cut(&b.id, 256), "title": cut(&b.title, 20) } })).collect::<Vec<_>>() } })
                } else {
                    json!({ "type": "list", "action": { "button": cut(list_button, 20), "sections": [{ "title": cut(list_button, 24), "rows": rows.iter().map(|r| {
                        let mut row = json!({ "id": cut(&r.id, 200), "title": cut(&r.title, 24) });
                        if !r.description.is_empty() {
                            row["description"] = json!(cut(&r.description, 72));
                        }
                        row
                    }).collect::<Vec<_>>() }] } })
                };
                i["body"] = json!({ "text": if body.is_empty() { list_button.clone() } else { cut(body, 1024) } });
                if let Some(url) = media_url.as_deref().filter(|_| rows.is_empty()) {
                    let kind = media_type(url);
                    if kind != "audio" {
                        let mut header = json!({ "type": kind });
                        header[kind] = json!({ "link": url });
                        i["header"] = header;
                    }
                }
                payload["type"] = json!("interactive");
                payload["interactive"] = i;
            }
            let v = send_json(
                ctx.http
                    .post(ctx.url(&format!(
                        "https://graph.facebook.com/{}/{}/messages",
                        c.cfg("api_version"),
                        c.cfg("phone_number_id")
                    )))
                    .bearer_auth(c.secret("access_token"))
                    .json(&payload),
            )
            .await?;
            Ok(Sent::new(value_str(&v["messages"][0]["id"]), "sent"))
        }
        "gupshup" => {
            let message = if !rows.is_empty() {
                json!({ "type": "list", "title": cut(list_button, 60), "body": cut(body, 1024),
                    "globalButtons": [{ "type": "text", "title": cut(list_button, 20) }],
                    "items": [{ "title": cut(list_button, 24), "options": rows.iter().map(|r| json!({ "type": "text",
                        "title": cut(&r.title, 24), "description": cut(&r.description, 72), "postbackText": r.id })).collect::<Vec<_>>() }] })
            } else if !buttons.is_empty() {
                json!({ "type": "quick_reply", "content": { "type": "text", "text": cut(body, 1024) },
                    "options": buttons.iter().map(|b| json!({ "type": "text", "title": cut(&b.title, 20), "postbackText": b.id })).collect::<Vec<_>>() })
            } else {
                let url = media_url.as_deref().unwrap_or_default();
                match media_type(url) {
                    "image" => {
                        json!({ "type": "image", "originalUrl": url, "previewUrl": url, "caption": body })
                    }
                    "document" => {
                        json!({ "type": "file", "url": url, "filename": file_name(url), "caption": body })
                    }
                    kind => json!({ "type": kind, "url": url, "caption": body }),
                }
            };
            let v = send_json(
                ctx.http
                    .post(ctx.url("https://api.gupshup.io/wa/api/v1/msg"))
                    .header("apikey", c.secret("api_key"))
                    .form(&[
                        ("channel", "whatsapp".to_owned()),
                        ("source", c.cfg("source_number")),
                        ("destination", intl_digits(to)?),
                        ("src.name", c.cfg("app_name")),
                        ("message", message.to_string()),
                    ]),
            )
            .await?;
            Ok(Sent::new(value_str(&v["messageId"]), "sent"))
        }
        _ => {
            let plain = Outbound::Message {
                to: to.clone(),
                subject: String::new(),
                body: numbered(body, buttons, rows, media_url.as_deref()),
                template: None,
                params: Vec::new(),
                options: Box::default(),
            };
            Box::pin(send(ctx, conn, &plain)).await
        }
    }
}

/// WATI names each place: by its name, or by its number.
fn wati_params(params: &[String], o: &Options) -> Vec<Value> {
    if o.named.is_empty() {
        params
            .iter()
            .enumerate()
            .map(|(i, p)| json!({ "name": (i + 1).to_string(), "value": p }))
            .collect()
    } else {
        o.named
            .iter()
            .map(|(k, v)| json!({ "name": k, "value": v }))
            .collect()
    }
}

/// The choices as lines people answer by number, for a provider without buttons.
fn numbered(body: &str, buttons: &[Choice], rows: &[Choice], media_url: Option<&str>) -> String {
    let mut lines: Vec<String> = vec![body.to_owned()];
    lines.extend(media_url.map(str::to_owned));
    lines.extend(buttons.iter().chain(rows).enumerate().map(|(i, c)| {
        if c.description.is_empty() {
            format!("{}. {}", i + 1, c.title)
        } else {
            format!("{}. {} - {}", i + 1, c.title, c.description)
        }
    }));
    lines.retain(|l| !l.is_empty());
    lines.join("\n")
}

/// A template as Meta takes it: its language, the file or values on top, the values of the text and, for a sign-in
/// template, the code on the button.
fn meta_template(c: &Conn, name: &str, params: &[String], o: &Options) -> Value {
    let text = |p: &String| json!({ "type": "text", "text": p });
    let mut components = Vec::new();
    if let Some(url) = &o.media_url {
        let kind = match media_type(url) {
            "audio" => "document",
            kind => kind,
        };
        let mut file = json!({ "link": url });
        if kind == "document" {
            file["filename"] = json!(file_name(url));
        }
        components
            .push(json!({ "type": "header", "parameters": [{ "type": kind, (kind): file }] }));
    }
    if !o.named.is_empty() {
        let values: Vec<Value> = o
            .named
            .iter()
            .map(|(k, v)| json!({ "type": "text", "parameter_name": k, "text": v }))
            .collect();
        components.push(json!({ "type": "body", "parameters": values }));
    } else if !params.is_empty() {
        let values: Vec<Value> = params.iter().map(text).collect();
        components.push(json!({ "type": "body", "parameters": values }));
    }
    if let Some(code) = params.first().filter(|_| o.code_button) {
        components.push(
            json!({ "type": "button", "sub_type": "url", "index": "0", "parameters": [text(code)] }),
        );
    }
    let language = if o.language.is_empty() {
        c.cfg("language")
    } else {
        o.language.clone()
    };
    json!({ "name": name, "language": { "code": language }, "components": components })
}

/// The first of `keys` that holds something.
fn first(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .filter_map(|k| v.pointer(k))
        .map(value_str)
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

pub async fn send(ctx: &Ctx, conn: &mut Conn, out: &Outbound) -> Result<Sent, String> {
    let c = &*conn;
    match out {
        Outbound::Rich { .. } => Box::pin(send_rich(ctx, conn, out)).await,
        Outbound::Message {
            to,
            body,
            template,
            params,
            options,
            ..
        } => {
            let template = template.as_deref().filter(|t| !t.trim().is_empty());
            match c.provider.id.as_str() {
                "meta-whatsapp" | "wapi" => {
                    let payload = match template {
                        Some(name) => {
                            json!({ "messaging_product": "whatsapp", "recipient_type": "individual", "to": e164(to)?, "type": "template",
                                "template": meta_template(c, name, params, options) })
                        }
                        None => {
                            json!({ "messaging_product": "whatsapp", "recipient_type": "individual", "to": e164(to)?, "type": "text", "text": { "body": body } })
                        }
                    };
                    let v = send_json(
                        ctx.http
                            .post(ctx.url(&format!(
                                "https://graph.facebook.com/{}/{}/messages",
                                c.cfg("api_version"),
                                c.cfg("phone_number_id")
                            )))
                            .bearer_auth(c.secret("access_token"))
                            .json(&payload),
                    )
                    .await?;
                    Ok(Sent::new(value_str(&v["messages"][0]["id"]), "sent"))
                }
                "aisensy" => {
                    let campaign = template.map_or_else(|| c.cfg("campaign_name"), str::to_owned);
                    let mut m = json!({ "apiKey": c.secret("api_key"), "campaignName": campaign, "destination": e164(to)?,
                        "userName": "Customer", "templateParams": params });
                    if let Some(url) = &options.media_url {
                        m["media"] = json!({ "url": url, "filename": file_name(url) });
                    }
                    let v = send_json(
                        ctx.http
                            .post(ctx.url("https://backend.aisensy.com/campaign/t1/api/v2"))
                            .json(&m),
                    )
                    .await?;
                    if value_str(&v["success"]) == "true" {
                        Ok(Sent::new(value_str(&v["submitted_message_id"]), "sent"))
                    } else {
                        Err(format!("AiSensy did not accept the message: {v}"))
                    }
                }
                "wati" => {
                    let host = c.cfg("api_host");
                    let host = host.trim_end_matches('/');
                    let v = match template {
                        Some(name) => {
                            let mut req = json!({ "template_name": name, "broadcast_name": format!("dashapp-{name}"), "recipients": [{ "phone_number": intl_digits(to)?, "custom_params": wati_params(params, options) }] });
                            if !c.cfg("channel").is_empty() {
                                req["channel"] = json!(c.cfg("channel"));
                            }
                            let v =
                                send_json(
                                    ctx.http
                                        .post(ctx.url(&format!(
                                            "{host}/api/ext/v3/messageTemplates/send"
                                        )))
                                        .bearer_auth(c.secret("api_token"))
                                        .json(&req),
                                )
                                .await?;
                            if let Some(e) = v["recipients"][0]["errors"]
                                .as_array()
                                .and_then(|e| e.first())
                            {
                                return Err(format!(
                                    "WATI: {}",
                                    value_str(e.get("message").unwrap_or(e))
                                ));
                            }
                            v
                        }
                        None => {
                            send_json(
                                ctx.http
                                    .post(ctx.url(&format!(
                                        "{host}/api/ext/v3/conversations/messages/text"
                                    )))
                                    .bearer_auth(c.secret("api_token"))
                                    .json(&json!({ "target": intl_digits(to)?, "text": body })),
                            )
                            .await?
                        }
                    };
                    if v["result"] == json!(false) {
                        let why = first(&v, &["/info", "/message"]);
                        return Err(refused("WATI", &json!({ "message": why })));
                    }
                    // Reports name the message, not the broadcast it went out in.
                    Ok(Sent::new(
                        first(
                            &v,
                            &[
                                "/receivers/0/localMessageId",
                                "/recipients/0/local_message_id",
                                "/recipients/0/localMessageId",
                                "/message/whatsappMessageId",
                                "/message/localMessageId",
                                "/localMessageId",
                                "/broadcast_id",
                                "/id",
                            ],
                        ),
                        "sent",
                    ))
                }
                "gupshup" => {
                    let mut form = vec![
                        ("channel", "whatsapp".to_owned()),
                        ("source", c.cfg("source_number")),
                        ("destination", intl_digits(to)?),
                        ("src.name", c.cfg("app_name")),
                    ];
                    let url = match template {
                        Some(id) => {
                            form.push((
                                "template",
                                json!({ "id": id, "params": params }).to_string(),
                            ));
                            if let Some(url) = &options.media_url {
                                let kind = match media_type(url) {
                                    "audio" => "document",
                                    kind => kind,
                                };
                                let mut file = json!({ "link": url });
                                if kind == "document" {
                                    file["filename"] = json!(file_name(url));
                                }
                                form.push((
                                    "message",
                                    json!({ "type": kind, (kind): file }).to_string(),
                                ));
                            }
                            "https://api.gupshup.io/wa/api/v1/template/msg"
                        }
                        None => {
                            form.push((
                                "message",
                                json!({ "type": "text", "text": body }).to_string(),
                            ));
                            "https://api.gupshup.io/wa/api/v1/msg"
                        }
                    };
                    let v = send_json(
                        ctx.http
                            .post(ctx.url(url))
                            .header("apikey", c.secret("api_key"))
                            .form(&form),
                    )
                    .await?;
                    Ok(Sent::new(value_str(&v["messageId"]), "sent"))
                }
                "interakt" => {
                    let name = template.ok_or("Interakt sends only templates: set the message's Template to the template code name.")?;
                    let language = if options.language.is_empty() {
                        c.cfg("language")
                    } else {
                        options.language.clone()
                    };
                    let mut t =
                        json!({ "name": name, "languageCode": language, "bodyValues": params });
                    if let Some(url) = &options.media_url {
                        t["headerValues"] = json!([url]);
                        if media_type(url) == "document" {
                            t["fileName"] = json!(file_name(url));
                        }
                    }
                    let v = send_json(ctx.http.post(ctx.url("https://api.interakt.ai/v1/public/message/")).header("Authorization", format!("Basic {}", c.secret("api_key"))).json(&json!({
                        "countryCode": "+91", "phoneNumber": indian_local(to)?, "type": "Template", "template": t
                    }))).await?;
                    if v["result"] == json!(true) {
                        Ok(Sent::new(value_str(&v["id"]), "sent"))
                    } else {
                        Err(refused("Interakt", &v))
                    }
                }
                "twilio-sms" => {
                    let sid = c.cfg("account_sid");
                    let from = c.cfg("from");
                    let sender = if from.starts_with("MG") {
                        ("MessagingServiceSid", from)
                    } else {
                        ("From", from)
                    };
                    let mut form = vec![
                        ("To", e164(to)?),
                        (sender.0, sender.1),
                        ("Body", body.clone()),
                    ];
                    if !c.report_to.is_empty() {
                        form.push(("StatusCallback", c.report_to.clone()));
                    }
                    let v = send_json(
                        ctx.http
                            .post(ctx.url(&format!(
                                "https://api.twilio.com/2010-04-01/Accounts/{sid}/Messages.json"
                            )))
                            .basic_auth(&sid, Some(c.secret("auth_token")))
                            .form(&form),
                    )
                    .await?;
                    Ok(Sent::new(value_str(&v["sid"]), "sent"))
                }
                "msg91" => {
                    let mut recipient = serde_json::Map::new();
                    recipient.insert("mobiles".into(), json!(intl_digits(to)?));
                    for (k, v) in named(params) {
                        recipient.insert(k, json!(v));
                    }
                    let v = send_json(ctx.http.post(ctx.url("https://control.msg91.com/api/v5/flow")).header("authkey", c.secret("authkey")).json(&json!({
                        "template_id": template.map_or_else(|| c.cfg("template_id"), str::to_owned), "short_url": "0", "recipients": [recipient]
                    }))).await?;
                    if v["type"] == "success" {
                        Ok(Sent::new(value_str(&v["message"]), "sent"))
                    } else {
                        Err(refused("MSG91", &v))
                    }
                }
                "msg91-otp" => {
                    // MSG91 makes the code and checks it; what comes back is the request id the check is asked about.
                    let v = send_json(
                        ctx.http
                            .post(ctx.url(MSG91_OTP_SEND))
                            .header("authkey", c.secret("authkey"))
                            .json(&json!({ "widgetId": c.cfg("widget_id"), "identifier": intl_digits(to)? })),
                    )
                    .await?;
                    if v["type"] == "success" {
                        Ok(Sent::new(value_str(&v["message"]), "sent"))
                    } else {
                        Err(format!(
                            "MSG91 did not send the code: {}",
                            msg91_refusal(&v).unwrap_or_else(|| "no reason given".into())
                        ))
                    }
                }
                "fast2sms" => {
                    let v = send_json(ctx.http.post(ctx.url("https://www.fast2sms.com/dev/bulkV2")).header("authorization", c.secret("api_key")).json(&json!({
                        "route": "dlt", "sender_id": c.cfg("sender_id"), "message": template.map_or_else(|| c.cfg("message_id"), str::to_owned), "variables_values": params.join("|"), "numbers": indian_local(to)?
                    }))).await?;
                    if v["return"] == json!(true) {
                        Ok(Sent::new(value_str(&v["request_id"]), "sent"))
                    } else {
                        Err(refused("Fast2SMS", &v))
                    }
                }
                "vonage" => {
                    let mut form = vec![
                        ("from", c.cfg("from")),
                        ("to", intl_digits(to)?),
                        ("text", body.clone()),
                    ];
                    if !c.report_to.is_empty() {
                        form.push(("callback", c.report_to.clone()));
                    }
                    let v = send_json(
                        ctx.http
                            .post(ctx.url("https://rest.nexmo.com/sms/json"))
                            .basic_auth(c.cfg("api_key"), Some(c.secret("api_secret")))
                            .form(&form),
                    )
                    .await?;
                    let m = &v["messages"][0];
                    if m["status"] == "0" {
                        Ok(Sent::new(value_str(&m["message-id"]), "sent"))
                    } else {
                        if m["status"] == "1" {
                            note_busy(); // sent too fast
                        }
                        Err(format!("Vonage: {}", value_str(&m["error-text"])))
                    }
                }
                "plivo-sms" => {
                    let id = c.cfg("auth_id");
                    let mut m = json!({ "src": c.cfg("src"), "dst": e164(to)?, "text": body });
                    if !c.report_to.is_empty() {
                        m["url"] = json!(c.report_to);
                        m["method"] = json!("POST");
                    }
                    let v = send_json(
                        ctx.http
                            .post(
                                ctx.url(&format!("https://api.plivo.com/v1/Account/{id}/Message/")),
                            )
                            .basic_auth(&id, Some(c.secret("auth_token")))
                            .json(&m),
                    )
                    .await?;
                    Ok(Sent::new(value_str(&v["message_uuid"][0]), "sent"))
                }
                other => Err(format!("{other} cannot send messages.")),
            }
        }
        Outbound::Call { to, agent } => {
            let (to, agent) = (e164(to)?, e164(agent)?);
            let record = c.cfg("record_calls") == "yes";
            match c.provider.id.as_str() {
                "twilio-voice" => {
                    let sid = c.cfg("account_sid");
                    // The customer's leg reports for itself: only it knows that the customer's phone rings.
                    let mut about = String::new();
                    if !c.report_to.is_empty() {
                        about = format!(
                            " statusCallback=\"{}\" statusCallbackEvent=\"ringing answered completed\"",
                            xml_escape(&c.report_to)
                        );
                    }
                    let notice = crate::voice::notice_url(c);
                    if !notice.is_empty() {
                        about.push_str(&format!(" url=\"{}\"", xml_escape(&notice)));
                    }
                    let number = format!("<Number{about}>{to}</Number>");
                    let twiml = format!(
                        "<Response><Dial callerId=\"{}\"{}>{number}</Dial></Response>",
                        xml_escape(&c.cfg("from")),
                        if record {
                            " record=\"record-from-answer\""
                        } else {
                            ""
                        }
                    );
                    let mut form = vec![("To", agent), ("From", c.cfg("from")), ("Twiml", twiml)];
                    if !c.report_to.is_empty() {
                        form.push(("StatusCallback", c.report_to.clone()));
                        for event in ["ringing", "answered", "completed"] {
                            form.push(("StatusCallbackEvent", event.into()));
                        }
                    }
                    let v = send_json(
                        ctx.http
                            .post(ctx.url(&format!(
                                "https://api.twilio.com/2010-04-01/Accounts/{sid}/Calls.json"
                            )))
                            .basic_auth(&sid, Some(c.secret("auth_token")))
                            .form(&form),
                    )
                    .await?;
                    Ok(Sent::new(value_str(&v["sid"]), "initiated"))
                }
                "exotel" => {
                    let sid = c.cfg("account_sid");
                    let mut form = vec![
                        ("From", agent),
                        ("To", to),
                        ("CallerId", c.cfg("caller_id")),
                    ];
                    if record {
                        form.push(("Record", "true".into()));
                    }
                    if !c.report_to.is_empty() {
                        form.push(("StatusCallback", c.report_to.clone()));
                        form.push(("StatusCallbackEvents[0]", "terminal".into()));
                        form.push(("StatusCallbackContentType", "application/json".into()));
                    }
                    let v = send_json(
                        ctx.http
                            .post(ctx.url(&format!(
                                "{}/v1/Accounts/{sid}/Calls/connect.json",
                                exotel_host(c)
                            )))
                            .basic_auth(c.cfg("api_key"), Some(c.secret("api_token")))
                            .form(&form),
                    )
                    .await?;
                    Ok(Sent::new(value_str(&v["Call"]["Sid"]), "initiated"))
                }
                "vobiz" | "plivo-voice" => {
                    let answer = crate::voice::answer_url(&crate::voice::Dial {
                        from: c.cfg("from"),
                        to,
                        record,
                        notice: crate::voice::notice_url(c),
                        report_to: c.report_to.clone(),
                    })
                    .ok_or("Calling is not set up on this server (PUBLIC_ORIGIN).")?;
                    let req = if c.provider.id == "vobiz" {
                        let id = c.cfg("auth_id");
                        ctx.http
                            .post(
                                ctx.url(&format!("https://api.vobiz.ai/api/v1/Account/{id}/Call/")),
                            )
                            .header("X-Auth-ID", id)
                            .header("X-Auth-Token", c.secret("auth_token"))
                    } else {
                        let id = c.cfg("auth_id");
                        ctx.http
                            .post(ctx.url(&format!("https://api.plivo.com/v1/Account/{id}/Call/")))
                            .basic_auth(&id, Some(c.secret("auth_token")))
                    };
                    let mut m = json!({ "from": c.cfg("from").trim_start_matches('+'), "to": agent.trim_start_matches('+'), "answer_url": answer, "answer_method": "GET" });
                    if !c.report_to.is_empty() {
                        m["hangup_url"] = json!(c.report_to);
                        m["hangup_method"] = json!("POST");
                        m["ring_url"] = json!(c.report_to);
                        m["ring_method"] = json!("POST");
                    }
                    let v = send_json(req.json(&m)).await?;
                    Ok(Sent::new(value_str(&v["request_uuid"]), "initiated"))
                }
                other => Err(format!("{other} cannot place calls.")),
            }
        }
        Outbound::Post { .. } => Err("Messaging connections do not publish posts.".into()),
        Outbound::Prompt { .. } => Err("Messaging connections do not answer prompts.".into()),
    }
}

pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_numbers() {
        assert_eq!(intl_digits("98765 43210").unwrap(), "919876543210");
        assert_eq!(intl_digits("+44 7700 900000").unwrap(), "447700900000");
        assert_eq!(intl_digits("09876543210").unwrap(), "919876543210");
        assert_eq!(e164("919876543210").unwrap(), "+919876543210");
        assert_eq!(indian_local("+91 98765 43210").unwrap(), "9876543210");
        assert!(indian_local("+44 7700 900000").is_err());
        assert!(intl_digits("call me").is_err());
    }

    #[test]
    fn variables() {
        let p = vec![
            "Asha".to_owned(),
            "otp=1234".to_owned(),
            "two words=x".to_owned(),
        ];
        assert_eq!(
            named(&p),
            vec![
                ("VAR1".into(), "Asha".into()),
                ("otp".into(), "1234".into()),
                ("VAR3".into(), "two words=x".into())
            ]
        );
        assert_eq!(xml_escape("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&apos;");
    }
}
