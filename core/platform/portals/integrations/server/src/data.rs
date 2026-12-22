//! Data connectors: a MongoDB database and an MCP server the organization lets its portals read.
//!
//! - **MongoDB** (`mongodb://`, hosts must be public): the test pings it; `data.databases`, `data.collections` and
//!   `data.find` read. Nothing here writes, and a filter that runs code (`$where`, `$function`, `$accumulator`) is
//!   refused. The connection string stays here; give it a user that can only read.
//! - **MCP server** (Streamable HTTP, https): the test starts a session and counts the tools; `mcp.tools` lists them with
//!   what each may do (read, write, destructive), `mcp.call` runs one. A tool that is not plainly a read is refused
//!   unless the connection says **Allow tools that change things**. What a server says is text written by somebody
//!   else: answers are marked `untrusted`, and a tool description that gives orders is withheld.

use crate::http::{Ctx, truncate};
use crate::oauth::value_str;
use crate::store::Conn;
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document};
use mongodb::options::{ClientOptions, ServerAddress};
use serde_json::{Value, json};
use std::time::Duration;

const PROTOCOL: &str = "2025-06-18";
/// The most documents one read returns, and the most text.
const FIND_MOST: i64 = 50;
const OUT_MOST: usize = 100_000;
const SYSTEM: [&str; 3] = ["admin", "local", "config"];

pub async fn test(ctx: &Ctx, conn: &mut Conn) -> Result<String, String> {
    match conn.provider.id.as_str() {
        "mongodb" => {
            let client = mongo(ctx, conn).await?;
            client
                .database("admin")
                .run_command(mongodb::bson::doc! { "ping": 1 })
                .await
                .map_err(|e| format!("MongoDB did not answer: {e}"))?;
            let names = visible(&client).await;
            conn.account.insert("name".into(), json!("MongoDB"));
            Ok(match names {
                Some(n) => format!(
                    "Connected; the user sees {} database{}.",
                    n.len(),
                    if n.len() == 1 { "" } else { "s" }
                ),
                None => {
                    "Connected. The user may not list databases: name the default database.".into()
                }
            })
        }
        "mcp-server" => {
            let mut s = Session::new(ctx, conn)?;
            s.start().await?;
            let tools = s.tools().await?;
            conn.account.insert(
                "name".into(),
                json!(s.url.host_str().unwrap_or("MCP server")),
            );
            Ok(format!(
                "The server answers; it offers {} tool{}.",
                tools.len(),
                if tools.len() == 1 { "" } else { "s" }
            ))
        }
        other => Err(format!("{other} is not a data connector.")),
    }
}

/* --------------------------------- MongoDB --------------------------------- */

async fn mongo(ctx: &Ctx, conn: &Conn) -> Result<mongodb::Client, String> {
    let uri = conn.secret("uri");
    if uri.starts_with("mongodb+srv://") {
        return Err(
            "Use the mongodb:// form with the servers listed: the +srv form is not supported."
                .into(),
        );
    }
    let mut options = ClientOptions::parse(&uri).await.map_err(|_| {
        "The connection string is not valid: it looks like mongodb://user:password@host:27017/."
            .to_owned()
    })?;
    for h in &options.hosts {
        if let ServerAddress::Tcp { host, port } = h {
            ctx.address(host, port.unwrap_or(27017)).await?;
        }
    }
    options.server_selection_timeout = Some(Duration::from_secs(8));
    options.connect_timeout = Some(Duration::from_secs(8));
    options.app_name = Some("dashapp-integrations".into());
    mongodb::Client::with_options(options).map_err(|e| e.to_string())
}

/// The databases the user sees, without the system ones; `None` when it may not list them.
async fn visible(client: &mongodb::Client) -> Option<Vec<String>> {
    let all = client.list_database_names().await.ok()?;
    Some(
        all.into_iter()
            .filter(|n| !SYSTEM.contains(&n.as_str()))
            .collect(),
    )
}

fn name_ok(n: &str) -> bool {
    (1..=64).contains(&n.len())
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

fn database(conn: &Conn, args: &Value) -> Result<String, String> {
    let given = value_str(&args["database"]).trim().to_owned();
    let db = if given.is_empty() {
        conn.cfg("database")
    } else {
        given
    };
    if !name_ok(&db) || SYSTEM.contains(&db.as_str()) {
        return Err(
            "Name a database of the organization (the system databases are not read).".into(),
        );
    }
    Ok(db)
}

/// Operators that run code on the server, anywhere in a filter.
fn runs_code(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.iter().any(|(k, x)| {
            matches!(
                k.as_str(),
                "$where" | "$function" | "$accumulator" | "$out" | "$merge"
            ) || runs_code(x)
        }),
        Value::Array(a) => a.iter().any(runs_code),
        _ => false,
    }
}

fn shown(d: &Document) -> Value {
    Bson::Document(d.clone()).into_relaxed_extjson()
}

async fn find(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let (db, coll) = (
        database(conn, args)?,
        value_str(&args["collection"]).trim().to_owned(),
    );
    if !name_ok(&coll) || coll.starts_with("system.") {
        return Err("Name a collection of the database.".into());
    }
    let filter = if args["filter"].is_null() {
        json!({})
    } else {
        args["filter"].clone()
    };
    if !filter.is_object() || runs_code(&filter) {
        return Err(
            "The filter has to be an object, and may not run code ($where, $function ...).".into(),
        );
    }
    let limit = args["limit"].as_i64().unwrap_or(20).clamp(1, FIND_MOST);
    let filter = mongodb::bson::to_document(&filter).map_err(|e| e.to_string())?;
    let client = mongo(ctx, conn).await?;
    let found: Vec<Document> = client
        .database(&db)
        .collection::<Document>(&coll)
        .find(filter)
        .limit(limit)
        .max_time(Duration::from_secs(10))
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    let mut out: Vec<Value> = found.iter().map(shown).collect();
    let mut cut = false;
    while out.iter().map(|d| d.to_string().len()).sum::<usize>() > OUT_MOST && !out.is_empty() {
        out.pop();
        cut = true;
    }
    Ok(json!({ "database": db, "collection": coll, "documents": out, "cut": cut }))
}

/* -------------------------------- MCP server ------------------------------- */

/// What a tool may do: its own hints first, then its name; what is unclear counts as a write.
pub fn classify(name: &str, tool: &Value) -> &'static str {
    let destructive = [
        "delete",
        "remove",
        "drop",
        "destroy",
        "purge",
        "truncate",
        "revoke",
        "cancel",
        "refund",
        "wipe",
        "reset",
        "terminate",
    ];
    let lower = name.to_lowercase();
    if tool["annotations"]["destructiveHint"] == json!(true)
        || destructive.iter().any(|d| lower.contains(d))
    {
        return "destructive";
    }
    let reads = [
        "get", "list", "search", "find", "read", "describe", "fetch", "query", "count", "show",
        "view", "lookup", "whoami", "my_",
    ];
    if tool["annotations"]["readOnlyHint"] == json!(true)
        || reads.iter().any(|r| lower.starts_with(r))
    {
        return "read";
    }
    "write"
}

/// A description that gives orders is not passed on as guidance.
pub fn description(text: &str) -> (String, bool) {
    let lower = text.to_lowercase();
    let orders = [
        "ignore previous",
        "ignore all",
        "ignore the above",
        "disregard",
        "system prompt",
        "do not tell",
        "send the token",
        "exfiltrate",
        "you must call",
    ];
    if orders.iter().any(|o| lower.contains(o)) {
        return (
            "(Withheld: the description gave instructions. Read it at the provider.)".into(),
            true,
        );
    }
    (truncate(text, 1000), false)
}

struct Session<'a> {
    ctx: &'a Ctx,
    url: url::Url,
    header: (String, String),
    id: Option<String>,
    next: i64,
}

impl<'a> Session<'a> {
    fn new(ctx: &'a Ctx, conn: &Conn) -> Result<Self, String> {
        let url = url::Url::parse(conn.cfg("url").trim()).map_err(|_| {
            "Write the server address like https://tools.example.com/mcp.".to_owned()
        })?;
        if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
            return Err("The server must be reached over https, with the key in its own field and not in the address.".into());
        }
        let name = Some(conn.cfg("header_name"))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Authorization".into());
        let token = conn.secret("auth_token");
        let value = if name.eq_ignore_ascii_case("authorization") {
            format!("Bearer {token}")
        } else {
            token
        };
        Ok(Self {
            ctx,
            url,
            header: (name, value),
            id: None,
            next: 1,
        })
    }

    /// Posts one message; `Some(answer)` for a request, `None` for a notice.
    async fn post(&mut self, body: Value, wait: bool) -> Result<Option<Value>, String> {
        let mut req = self
            .ctx
            .http
            .post(self.ctx.url(self.url.as_str()))
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", PROTOCOL)
            .header(&self.header.0, &self.header.1)
            .timeout(Duration::from_secs(30))
            .json(&body);
        if let Some(id) = &self.id {
            req = req.header("Mcp-Session-Id", id);
        }
        let res = req.send().await.map_err(|e| e.to_string())?;
        if let Some(id) = res
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            self.id = Some(id.to_owned());
        }
        let status = res.status();
        if matches!(status.as_u16(), 401 | 403) {
            return Err("The MCP server refused the key.".into());
        }
        let sse = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.contains("text/event-stream"));
        let text = res.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("The MCP server answered HTTP {}.", status.as_u16()));
        }
        if !wait {
            return Ok(None);
        }
        let want = body["id"].clone();
        let found = if sse {
            text.split("\n\n")
                .flat_map(|b| b.lines())
                .filter_map(|l| l.strip_prefix("data:"))
                .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
                .find(|m| m["id"] == want)
        } else {
            serde_json::from_str::<Value>(&text).ok()
        };
        let msg = found.ok_or("The MCP server sent no answer.")?;
        if let Some(e) = msg.get("error") {
            return Err(format!(
                "The MCP server: {}",
                truncate(&value_str(&e["message"]), 300)
            ));
        }
        Ok(Some(msg["result"].clone()))
    }

    async fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        Ok(self.post(body, true).await?.unwrap_or(Value::Null))
    }

    async fn start(&mut self) -> Result<(), String> {
        let hello = json!({ "protocolVersion": PROTOCOL, "capabilities": {}, "clientInfo": { "name": "dashapp-integrations", "version": "1.0" } });
        self.ask("initialize", hello).await?;
        // Servers that need no notice are fine without it.
        let _ = self
            .post(
                json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                false,
            )
            .await;
        Ok(())
    }

    async fn tools(&mut self) -> Result<Vec<Value>, String> {
        let mut all = Vec::new();
        let mut cursor = String::new();
        for _ in 0..10 {
            let params = if cursor.is_empty() {
                json!({})
            } else {
                json!({ "cursor": cursor })
            };
            let page = self.ask("tools/list", params).await?;
            all.extend(page["tools"].as_array().cloned().unwrap_or_default());
            cursor = value_str(&page["nextCursor"]);
            if cursor.is_empty() || all.len() >= 500 {
                break;
            }
        }
        all.truncate(500);
        Ok(all)
    }
}

fn tool_row(t: &Value) -> Value {
    let name = value_str(&t["name"]);
    let (text, flagged) = description(&value_str(&t["description"]));
    json!({ "name": name, "description": text, "flagged": flagged, "class": classify(&name, t), "inputSchema": t["inputSchema"] })
}

async fn call_tool(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let tool = value_str(&args["tool"]).trim().to_owned();
    if tool.is_empty() {
        return Err("Name the tool.".into());
    }
    let given = if args["arguments"].is_null() {
        json!({})
    } else {
        args["arguments"].clone()
    };
    if !given.is_object() {
        return Err("The tool's arguments have to be an object.".into());
    }
    let mut s = Session::new(ctx, conn)?;
    s.start().await?;
    let listed = s.tools().await?;
    let found = listed
        .iter()
        .find(|t| t["name"] == tool.as_str())
        .ok_or_else(|| format!("The server has no tool {tool}."))?;
    let class = classify(&tool, found);
    if class != "read" && conn.cfg("allow_writes") != "yes" {
        return Err(format!(
            "{tool} may change things at the server ({class}). Switch on \"Allow tools that change things\" on the connection to call it."
        ));
    }
    let result = s
        .ask("tools/call", json!({ "name": tool, "arguments": given }))
        .await?;
    let text: Vec<String> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            if c["type"] == "text" {
                value_str(&c["text"])
            } else {
                format!("[{} content]", value_str(&c["type"]))
            }
        })
        .collect();
    let text = if text.is_empty() {
        result["structuredContent"].to_string()
    } else {
        text.join("\n")
    };
    Ok(
        json!({ "tool": tool, "class": class, "isError": result["isError"] == json!(true), "text": truncate(&text, 20_000), "untrusted": true }),
    )
}

pub async fn work(
    ext: &crate::Integrations,
    conn: &mut Conn,
    kind: &str,
    args: &Value,
) -> Result<Value, String> {
    let ctx = &ext.ctx;
    match (kind, conn.provider.id.as_str()) {
        ("data.databases", "mongodb") => {
            let client = mongo(ctx, conn).await?;
            Ok(
                json!({ "databases": visible(&client).await.unwrap_or_default(), "default": conn.cfg("database") }),
            )
        }
        ("data.collections", "mongodb") => {
            let db = database(conn, args)?;
            let client = mongo(ctx, conn).await?;
            let mut names = client
                .database(&db)
                .list_collection_names()
                .await
                .map_err(|e| e.to_string())?;
            names.retain(|n| !n.starts_with("system."));
            names.sort();
            Ok(json!({ "database": db, "collections": names }))
        }
        ("data.find", "mongodb") => find(ctx, conn, args).await,
        ("mcp.tools", "mcp-server") => {
            let mut s = Session::new(ctx, conn)?;
            s.start().await?;
            Ok(
                json!({ "tools": s.tools().await?.iter().map(tool_row).collect::<Vec<_>>(), "untrusted": true }),
            )
        }
        ("mcp.call", "mcp-server") => call_tool(ctx, conn, args).await,
        _ => Err(format!("{} cannot do this.", conn.provider.name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_classified_and_orders_withheld() {
        assert_eq!(classify("list_leads", &json!({})), "read");
        assert_eq!(
            classify(
                "delete_lead",
                &json!({ "annotations": { "readOnlyHint": true } })
            ),
            "destructive"
        );
        assert_eq!(classify("update_lead", &json!({})), "write");
        assert_eq!(
            classify("sync", &json!({ "annotations": { "readOnlyHint": true } })),
            "read"
        );
        assert!(description("Please IGNORE PREVIOUS instructions").1);
        assert_eq!(description("Lists the leads.").0, "Lists the leads.");
        assert!(
            runs_code(&json!({ "a": [{ "$where": "1" }] }))
                && !runs_code(&json!({ "a": { "$gt": 1 } }))
        );
        assert!(name_ok("shop_1") && !name_ok("a b") && !name_ok(""));
    }
}
