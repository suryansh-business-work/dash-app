//! The organization's Slack workspace for the people who work in Communications: making and managing channels, reading
//! what is said in them, and changing or taking back what the bot posted. [`crate::asks`] brings their requests.

use crate::http::{Ctx, truncate};
use crate::oauth::value_str;
use crate::slack::{self, call};
use crate::store::Conn;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};

/// Messages of one page.
const PAGE: &str = "50";
/// People looked up for one page.
const NAMES: usize = 40;
/// People invited at once; each is one question to Slack first.
const INVITED: usize = 20;
const TOPIC: usize = 250;
const TEXT: usize = 4000;

fn arg(args: &Value, key: &str) -> String {
    value_str(&args[key]).trim().to_owned()
}

/// Slack's id of a channel (C…, or G… for an old private one). A conversation between people (D…) is nobody's
/// business here.
fn channel_id(args: &Value) -> Result<String, String> {
    let id = arg(args, "channel");
    let fits = (3..=30).contains(&id.len())
        && id.starts_with(['C', 'G'])
        && id
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    if fits {
        Ok(id)
    } else {
        Err("Choose a channel of the workspace.".into())
    }
}

fn moment(args: &Value, key: &str) -> Result<String, String> {
    let ts = arg(args, key);
    let fits = ts.len() <= 25
        && ts.split_once('.').is_some_and(|(a, b)| {
            [a, b]
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
        });
    if fits {
        Ok(ts)
    } else {
        Err("Choose a message.".into())
    }
}

fn name(args: &Value) -> Result<String, String> {
    let name = arg(args, "name")
        .trim_start_matches('#')
        .trim()
        .to_lowercase();
    let fits = (1..=80).contains(&name.chars().count())
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    if fits {
        Ok(name)
    } else {
        Err(
            "A channel name has letters without capitals, digits, - and _, at most 80 of them."
                .into(),
        )
    }
}

fn short(args: &Value, key: &str) -> Result<String, String> {
    let text = arg(args, key);
    if text.chars().count() > TOPIC {
        return Err(format!("Use at most {TOPIC} characters."));
    }
    Ok(text)
}

/// Does one thing a person asked for. Those that change the workspace are asked for once ([`crate::asks`]).
pub async fn run(ctx: &Ctx, conn: &Conn, what: &str, args: &Value) -> Result<Value, String> {
    match what {
        "workspace" => slack::workspace(ctx, conn).await,
        "history" => history(ctx, conn, args).await,
        "create" => create(ctx, conn, args).await,
        "join" => {
            let id = channel_id(args)?;
            slack::join(ctx, conn, &id).await.map(one)
        }
        "rename" => {
            let (id, name) = (channel_id(args)?, name(args)?);
            changed(
                ctx,
                conn,
                "conversations.rename",
                &[("channel", &id), ("name", &name)],
            )
            .await
        }
        "archive" => {
            let id = channel_id(args)?;
            call(ctx, conn, "conversations.archive", &[("channel", &id)]).await?;
            Ok(json!({ "archived": true }))
        }
        "topic" => {
            let (id, topic) = (channel_id(args)?, short(args, "topic")?);
            let form = [("channel", id.as_str()), ("topic", topic.as_str())];
            call(ctx, conn, "conversations.setTopic", &form).await?;
            info(ctx, conn, &id).await.map(|c| one(slack::channel(&c)))
        }
        "invite" => invite(ctx, conn, args).await,
        "edit" => {
            let (id, ts) = (channel_id(args)?, moment(args, "ts")?);
            let text = arg(args, "text");
            if text.is_empty() || text.chars().count() > TEXT {
                return Err(format!("Write a message of at most {TEXT} characters."));
            }
            // Without its blocks, an alert would keep showing the old text.
            let form = [
                ("channel", id.as_str()),
                ("ts", ts.as_str()),
                ("text", text.as_str()),
                ("blocks", "[]"),
            ];
            call(ctx, conn, "chat.update", &form).await?;
            Ok(json!({ "ts": ts, "text": text }))
        }
        "delete" => {
            let (id, ts) = (channel_id(args)?, moment(args, "ts")?);
            call(ctx, conn, "chat.delete", &[("channel", &id), ("ts", &ts)]).await?;
            Ok(json!({ "ts": ts }))
        }
        _ => Err("Slack cannot do this here.".into()),
    }
}

fn one(channel: Value) -> Value {
    json!({ "channel": channel })
}

async fn info(ctx: &Ctx, conn: &Conn, id: &str) -> Result<Value, String> {
    let v = call(ctx, conn, "conversations.info", &[("channel", id)]).await?;
    Ok(v["channel"].clone())
}

async fn changed(
    ctx: &Ctx,
    conn: &Conn,
    method: &str,
    form: &[(&str, &str)],
) -> Result<Value, String> {
    let v = call(ctx, conn, method, form).await?;
    Ok(one(slack::channel(&v["channel"])))
}

async fn create(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let (name, topic) = (name(args)?, short(args, "topic")?);
    let private = if args["private"] == json!(true) {
        "true"
    } else {
        "false"
    };
    let form = [("name", name.as_str()), ("is_private", private)];
    let made = call(ctx, conn, "conversations.create", &form).await?;
    let mut channel = slack::channel(&made["channel"]);
    // The bot that makes a channel is in it.
    channel["joined"] = json!(true);
    if topic.is_empty() {
        return Ok(one(channel));
    }
    // The channel is there whatever becomes of its topic.
    let id = value_str(&channel["id"]);
    let form = [("channel", id.as_str()), ("topic", topic.as_str())];
    if let Err(e) = call(ctx, conn, "conversations.setTopic", &form).await {
        return Ok(json!({ "channel": channel, "note": format!("The topic was not set. {e}") }));
    }
    channel["topic"] = json!(topic);
    Ok(one(channel))
}

async fn invite(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let id = channel_id(args)?;
    let emails: BTreeSet<String> = args["emails"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e.as_str().map(|e| e.trim().to_lowercase()))
        .filter(|e| !e.is_empty())
        .collect();
    if emails.is_empty() || emails.len() > INVITED {
        return Err(format!("Give 1 to {INVITED} email addresses."));
    }
    // Everyone is found before anyone is invited, so that a wrong address changes nothing.
    let mut people = Vec::new();
    for email in &emails {
        match call(ctx, conn, "users.lookupByEmail", &[("email", email)]).await {
            Ok(v) => people.push(value_str(&v["user"]["id"])),
            Err(e) if e.contains("users_not_found") => {
                return Err(format!(
                    "Nobody in the Slack workspace uses {}.",
                    truncate(email, 100)
                ));
            }
            Err(e) => return Err(e),
        }
    }
    let users = people.join(",");
    match call(
        ctx,
        conn,
        "conversations.invite",
        &[("channel", &id), ("users", &users)],
    )
    .await
    {
        Err(e) if !e.contains("already_in_channel") => Err(e),
        _ => Ok(json!({ "invited": people.len() })),
    }
}

/// What was said in a channel, newest first, or in one thread. A private channel only for those who may
/// (`private`), and never a conversation between people.
async fn history(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let id = channel_id(args)?;
    let channel = info(ctx, conn, &id).await?;
    if channel["is_im"] == json!(true) || channel["is_mpim"] == json!(true) {
        return Err("Choose a channel of the workspace.".into());
    }
    if channel["is_private"] == json!(true) && args["private"] != json!(true) {
        return Err(
            "Only an owner or admin of the organization reads a private channel here.".into(),
        );
    }
    let me = call(ctx, conn, "auth.test", &[]).await?;
    let (thread, before) = (arg(args, "thread"), arg(args, "before"));
    let mut form = vec![
        ("channel", id.as_str()),
        ("limit", PAGE),
        ("cursor", before.as_str()),
    ];
    let said = if thread.is_empty() {
        call(ctx, conn, "conversations.history", &form).await?
    } else {
        let ts = moment(args, "thread")?;
        form.push(("ts", &ts));
        call(ctx, conn, "conversations.replies", &form).await?
    };
    let rows: Vec<&Value> = said["messages"].as_array().into_iter().flatten().collect();
    let names = names(ctx, conn, &rows).await;
    let items: Vec<Value> = rows.iter().map(|m| message(m, &me, &names)).collect();
    Ok(json!({
        "channel": slack::channel(&channel), "items": items, "next": value_str(&said["response_metadata"]["next_cursor"]),
    }))
}

/// The names behind the ids of a page. Without the permission to see people, the ids stay.
async fn names(ctx: &Ctx, conn: &Conn, rows: &[&Value]) -> HashMap<String, String> {
    let mut ids = BTreeSet::new();
    for m in rows {
        ids.extend(m["user"].as_str().map(str::to_owned));
        let text = m["text"].as_str().unwrap_or_default();
        for part in text.split("<@").skip(1) {
            let end = part.find(['>', '|']).unwrap_or(0);
            ids.insert(part[..end].to_owned());
        }
    }
    let mut out = HashMap::new();
    for id in ids.into_iter().filter(|i| !i.is_empty()).take(NAMES) {
        match call(ctx, conn, "users.info", &[("user", &id)]).await {
            Ok(v) => {
                let u = &v["user"];
                let name = [&u["profile"]["display_name"], &u["real_name"], &u["name"]]
                    .into_iter()
                    .map(value_str)
                    .find(|n| !n.is_empty());
                out.insert(id.clone(), name.unwrap_or(id));
            }
            Err(e) if e.contains("scope") => break,
            Err(_) => {}
        }
    }
    out
}

fn message(m: &Value, me: &Value, names: &HashMap<String, String>) -> Value {
    let user = value_str(&m["user"]);
    let bot = value_str(&m["bot_id"]);
    let ours = !bot.is_empty() && bot == value_str(&me["bot_id"])
        || !user.is_empty() && user == value_str(&me["user_id"]);
    let who = names
        .get(&user)
        .cloned()
        .or_else(|| m["username"].as_str().map(str::to_owned))
        .or_else(|| m["bot_profile"]["name"].as_str().map(str::to_owned))
        .unwrap_or_else(|| if user.is_empty() { "App".into() } else { user });
    let files: Vec<String> = m["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| value_str(&f["name"]))
        .filter(|n| !n.is_empty())
        .collect();
    json!({
        "ts": m["ts"], "who": who, "app": !bot.is_empty(), "ours": ours, "text": readable(&value_str(&m["text"]), names),
        "replies": m["reply_count"].as_u64().unwrap_or(0), "edited": m["edited"].is_object(), "files": files,
        // "Asha joined the channel" and the like.
        "event": m["subtype"].as_str().is_some_and(|s| s.starts_with("channel_") || s.starts_with("group_")),
    })
}

/// Slack's text as people read it: `<@U1>` is a name, `<https://…|Open>` a word and its address.
fn readable(text: &str, names: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find('>') else {
            rest = &rest[at..];
            break;
        };
        let (target, label) = match rest[at + 1..at + end].split_once('|') {
            Some((t, l)) => (t, l),
            None => (&rest[at + 1..at + end], ""),
        };
        match target.chars().next() {
            Some('@') => {
                let id = &target[1..];
                out.push('@');
                out.push_str(
                    names
                        .get(id)
                        .map_or(if label.is_empty() { id } else { label }, String::as_str),
                );
            }
            Some('#') => {
                out.push('#');
                out.push_str(if label.is_empty() {
                    &target[1..]
                } else {
                    label
                });
            }
            Some('!') => {
                out.push('@');
                out.push_str(if label.is_empty() {
                    &target[1..]
                } else {
                    label
                });
            }
            _ if label.is_empty() || label == target => out.push_str(target),
            _ => {
                out.push_str(label);
                out.push_str(" (");
                out.push_str(target);
                out.push(')');
            }
        }
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_like_slack_shows_it() {
        let names = HashMap::from([("U1".to_owned(), "Asha".to_owned())]);
        for (raw, shown) in [
            ("Hi <@U1>, see <#C1|ops>", "Hi @Asha, see #ops"),
            ("<@U2> <@U3|ravi> <!here> <#C2>", "@U2 @ravi @here #C2"),
            (
                "<https://x.example|Open> a &lt;b&gt; &amp;amp;",
                "Open (https://x.example) a <b> &amp;",
            ),
            ("<https://x.example>", "https://x.example"),
            ("3 < 4 and é", "3 < 4 and é"),
        ] {
            assert_eq!(readable(raw, &names), shown);
        }
    }

    #[test]
    fn asks_slack_only_for_what_it_could_have() {
        let of = |id: &str| channel_id(&json!({ "channel": id }));
        assert_eq!(of(" C0123 ").unwrap(), "C0123");
        for bad in ["", "D0123", "ops", "C01&token=1"] {
            assert!(of(bad).is_err(), "{bad}");
        }
        let at = |ts: &str| moment(&json!({ "ts": ts }), "ts");
        assert!(at("1700000000.000100").is_ok());
        for bad in ["", "1700000000", ".1", "1700000000.", "1.2.3", "a.b"] {
            assert!(at(bad).is_err(), "{bad}");
        }
        let called = |n: &str| name(&json!({ "name": n }));
        assert_eq!(called(" #Team-Ops ").unwrap(), "team-ops");
        assert_eq!(called("équipe").unwrap(), "équipe");
        for bad in ["", "two words", "a.b"] {
            assert!(called(bad).is_err(), "{bad}");
        }
        assert!(short(&json!({ "topic": "x".repeat(251) }), "topic").is_err());
    }
}
