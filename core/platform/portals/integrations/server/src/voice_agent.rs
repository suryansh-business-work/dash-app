//! AI voice agents: a provider whose AI calls a person and talks with them (Vapi). A portal asks for a call
//! (`voice-agent.call`: the number, the agent's instructions, its first sentence, a reference of the asker and the steps it may run at the asker's address while it talks) and
//! later how it went (`voice-agent.result`: status, length, cost, recording link and transcript). The key stays
//! here; only what the provider says of the call goes back.
//!
//! The agent can also pick up: `voice-agent.answer` puts an assistant on the connection's number (or takes it off), and
//! `voice-agent.answered` lists the calls it took since a time.

use crate::http::{Ctx, json_or_error};
use crate::oauth::value_str;
use crate::ops::text;
use crate::store::Conn;
use mongodb::bson::DateTime;
use serde_json::{Value, json};

const API: &str = "https://api.vapi.ai";
const MAX_INSTRUCTIONS: usize = 30_000;

fn req(ctx: &Ctx, conn: &Conn, method: reqwest::Method, path: &str) -> crate::http::Req {
    ctx.http
        .request(method, ctx.url(&format!("{API}{path}")))
        .bearer_auth(conn.secret("api_key"))
}

async fn send(r: crate::http::Req) -> Result<Value, String> {
    json_or_error(r.send().await.map_err(|e| e.to_string())?)
        .await
        .map_err(|e| format!("Vapi: {e}"))
}

/// The number in E.164 (`+` and 8 to 15 digits).
fn e164(raw: &str) -> Result<String, String> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if (8..=15).contains(&digits.len()) {
        Ok(format!("+{digits}"))
    } else {
        Err("Write the number with its country code, like +919876543210.".into())
    }
}

/// The status a portal reads, in the words of the click-to-call carriers.
pub fn status_of(call: &Value) -> &'static str {
    let reason = value_str(&call["endedReason"]).to_lowercase();
    match value_str(&call["status"]).as_str() {
        "queued" | "scheduled" => "queued",
        "ringing" => "ringing",
        "in-progress" | "forwarding" => "in-progress",
        "ended"
            if reason.contains("did-not-answer")
                || reason.contains("no-answer")
                || reason.contains("voicemail") =>
        {
            "no-answer"
        }
        "ended" if reason.contains("busy") => "busy",
        "ended" if reason.contains("error") || reason.contains("failed") => "failed",
        "ended" => "completed",
        _ => "queued",
    }
}

fn ms(v: &Value) -> Option<i64> {
    DateTime::parse_rfc3339_str(value_str(v))
        .ok()
        .map(|t| t.timestamp_millis())
}

/// What a portal is told of a call.
pub fn result_of(call: &Value) -> Value {
    let status = status_of(call);
    let seconds = match (ms(&call["startedAt"]), ms(&call["endedAt"])) {
        (Some(a), Some(b)) if b > a => Some((b - a) / 1000),
        _ => None,
    };
    let artifact = &call["artifact"];
    let pick = |k: &str| {
        let a = value_str(&artifact[k]);
        if a.is_empty() { value_str(&call[k]) } else { a }
    };
    json!({
        "id": value_str(&call["id"]), "status": status, "seconds": seconds, "cost": call["cost"].as_f64(),
        "currency": call["cost"].as_f64().map(|_| "USD"), "recordingUrl": pick("recordingUrl"), "transcript": pick("transcript"),
        "error": if status == "failed" { value_str(&call["endedReason"]) } else { String::new() },
    })
}

/// What the agent may ask of the portal while it talks: functions the provider posts to the portal's own address.
fn tools(steps: &Value) -> Result<Vec<Value>, String> {
    if steps.is_null() {
        return Ok(Vec::new());
    }
    let own = url::Url::parse(&text(steps, "url"))
        .ok()
        .filter(|u| u.scheme() == "https" && u.host_str().is_some())
        .ok_or("The address for the agent's steps must be an https address.")?;
    let list = steps["tools"].as_array().filter(|l| l.len() <= 10);
    let list = list.ok_or("Name up to 10 steps the agent may run.")?;
    Ok(list
        .iter()
        .map(|t| {
            json!({
                "type": "function", "server": { "url": own.as_str(), "timeoutSeconds": 20 },
                "function": { "name": t["name"], "description": t["description"], "parameters": t["parameters"] },
            })
        })
        .collect())
}

fn assistant(conn: &Conn, args: &Value) -> Result<Value, String> {
    let instructions = text(args, "instructions");
    if instructions.is_empty() {
        return Err("Say what the agent should do on the call.".into());
    }
    if instructions.chars().count() > MAX_INSTRUCTIONS {
        return Err("The agent's instructions are too long.".into());
    }
    let language = text(args, "language");
    let system = if language.is_empty() || language == "auto" {
        instructions
    } else {
        format!("{instructions}\n\nSpeak {language}.")
    };
    let model = Some(conn.cfg("model"))
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "gpt-4o-mini".into());
    let mut a = json!({
        "model": { "provider": "openai", "model": model, "messages": [{ "role": "system", "content": system }] },
        "endCallFunctionEnabled": true,
    });
    let tools = tools(&args["steps"])?;
    if !tools.is_empty() {
        a["model"]["tools"] = json!(tools);
    }
    let first = text(args, "firstMessage");
    if !first.is_empty() {
        a["firstMessage"] = json!(first);
    }
    // One call may speak with another voice than the connection's.
    let voice = Some(text(args, "voice"))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| conn.cfg("voice_id"));
    if !voice.is_empty() {
        let provider = Some(conn.cfg("voice_provider"))
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| "vapi".into());
        a["voice"] = json!({ "provider": provider, "voiceId": voice });
    }
    Ok(a)
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Whether the agent picks up calls to the connection's number, and what it does then: the assistant is made (or the
/// one named changed) and put on the number. Answers its id and the number that rings it.
async fn answer(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let number = format!("/phone-number/{}", conn.cfg("phone_number_id"));
    let put = async |assistant: Value| {
        let body = json!({ "assistantId": assistant });
        send(req(ctx, conn, reqwest::Method::PATCH, &number).json(&body)).await
    };
    if args["on"] != json!(true) {
        put(Value::Null).await?;
        return Ok(json!({ "assistant": "", "number": "" }));
    }
    let mut body = assistant(conn, args)?;
    body["name"] = json!("DashApp incoming calls");
    let known = text(args, "assistant");
    let changed = if is_id(&known) {
        let path = format!("/assistant/{known}");
        // Somebody may have deleted it at the provider: then a new one is made.
        send(req(ctx, conn, reqwest::Method::PATCH, &path).json(&body))
            .await
            .ok()
    } else {
        None
    };
    let made = match changed {
        Some(v) => v,
        None => send(req(ctx, conn, reqwest::Method::POST, "/assistant").json(&body)).await?,
    };
    let id = value_str(&made["id"]);
    if id.is_empty() {
        return Err("Vapi did not make the assistant.".into());
    }
    let on = put(json!(id)).await?;
    let number = e164(&value_str(&on["number"]))
        .map_err(|_| "This Vapi number has no phone number that can be called. Choose another one in Integrations.")?;
    Ok(json!({ "assistant": id, "number": number }))
}

/// The calls the agent picked up since a time (RFC 3339) that are over: who called, when, and how each went.
async fn answered(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let since = text(args, "since");
    if ms(&json!(since)).is_none() {
        return Err("Say since when.".into());
    }
    let ask = req(ctx, conn, reqwest::Method::GET, "/call").query(&[
        ("phoneNumberId", conn.cfg("phone_number_id").as_str()),
        ("createdAtGt", since.as_str()),
        ("limit", "100"),
    ]);
    let all = send(ask).await?;
    let over = |c: &&Value| c["type"] == "inboundPhoneCall" && c["status"] == "ended";
    let calls: Vec<Value> = all
        .as_array()
        .into_iter()
        .flatten()
        .filter(over)
        .map(|c| {
            let mut v = result_of(c);
            v["from"] = json!(value_str(&c["customer"]["number"]));
            v["at"] = json!(value_str(&c["createdAt"]));
            v["endedAt"] = json!(value_str(&c["endedAt"]));
            v
        })
        .collect();
    Ok(json!({ "calls": calls }))
}

/// One piece of work of an AI voice agent connection.
pub async fn work(ctx: &Ctx, conn: &Conn, kind: &str, args: &Value) -> Result<Value, String> {
    if conn.provider.id != "vapi" {
        return Err(format!("{} is not an AI voice agent.", conn.provider.name));
    }
    match kind {
        "voice-agent.call" => {
            let to = e164(&text(args, "to"))?;
            let body = json!({
                "phoneNumberId": conn.cfg("phone_number_id"), "customer": { "number": to },
                "assistant": assistant(conn, args)?, "metadata": { "reference": text(args, "reference") },
            });
            let v = send(req(ctx, conn, reqwest::Method::POST, "/call").json(&body)).await?;
            let id = value_str(&v["id"]);
            if id.is_empty() {
                return Err("Vapi did not start the call.".into());
            }
            Ok(json!({ "id": id, "status": status_of(&v) }))
        }
        "voice-agent.result" => {
            let id = text(args, "id");
            if !is_id(&id) {
                return Err("Give the call's id.".into());
            }
            let v = send(req(ctx, conn, reqwest::Method::GET, &format!("/call/{id}"))).await?;
            Ok(result_of(&v))
        }
        "voice-agent.answer" => answer(ctx, conn, args).await,
        "voice-agent.answered" => answered(ctx, conn, args).await,
        _ => Err("An AI voice agent cannot do this.".into()),
    }
}

/// A harmless call that proves the key: reads the connection's phone number.
pub async fn test(ctx: &Ctx, conn: &Conn) -> Result<String, String> {
    let id = conn.cfg("phone_number_id");
    let v = send(req(
        ctx,
        conn,
        reqwest::Method::GET,
        &format!("/phone-number/{id}"),
    ))
    .await?;
    let number = value_str(&v["number"]);
    Ok(if number.is_empty() {
        "The key works.".into()
    } else {
        format!("The key works; the agent calls from {number}.")
    })
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn a_call_reads_like_a_carrier_call() {
        let ended = |r: &str| json!({ "status": "ended", "endedReason": r });
        assert_eq!(status_of(&json!({ "status": "queued" })), "queued");
        assert_eq!(status_of(&json!({ "status": "ringing" })), "ringing");
        assert_eq!(status_of(&json!({ "status": "forwarding" })), "in-progress");
        assert_eq!(status_of(&ended("customer-did-not-answer")), "no-answer");
        assert_eq!(status_of(&ended("customer-busy")), "busy");
        assert_eq!(status_of(&ended("pipeline-error-openai")), "failed");
        assert_eq!(status_of(&ended("customer-ended-call")), "completed");
        assert_eq!(status_of(&json!({})), "queued");
        let r = result_of(
            &json!({ "id": "c1", "status": "ended", "endedReason": "assistant-ended-call", "cost": 0.3,
            "startedAt": "2026-01-01T10:00:00Z", "endedAt": "2026-01-01T10:01:30Z",
            "artifact": { "transcript": "AI: Hi", "recordingUrl": "https://r.example/1.wav" } }),
        );
        assert_eq!(
            (
                &r["status"],
                &r["seconds"],
                &r["currency"],
                &r["transcript"],
                &r["recordingUrl"]
            ),
            (
                &json!("completed"),
                &json!(90),
                &json!("USD"),
                &json!("AI: Hi"),
                &json!("https://r.example/1.wav")
            )
        );
        let r = result_of(
            &json!({ "status": "ended", "endedReason": "call.failed", "transcript": "x" }),
        );
        assert_eq!(
            (&r["error"], &r["seconds"], &r["transcript"]),
            (&json!("call.failed"), &Value::Null, &json!("x"))
        );
        assert!(e164("12").is_err());
        assert_eq!(e164("+91 98765 43210").unwrap(), "+919876543210");
    }
}
