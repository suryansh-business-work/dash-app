//! The docker program, asked with fixed lists of arguments: nothing a person typed is ever put into a shell line.

use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

pub const SHORT: Duration = Duration::from_secs(30);
const PROJECT: &str = "com.docker.compose.project";
const SERVICE: &str = "com.docker.compose.service";

/// The signed-in start of every MongoDB tool, with the user the container itself knows.
pub const SIGN_IN: &str = r#"-u "$MONGO_INITDB_ROOT_USERNAME" -p "$MONGO_INITDB_ROOT_PASSWORD" --authenticationDatabase admin"#;

#[derive(Debug, Clone)]
pub struct Docker {
    pub program: String,
}

/// The last lines a program wrote about its failure, without passwords.
pub fn why(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let last = lines[lines.len().saturating_sub(3)..].join(" ");
    let text: String = crate::redact::clean(&last).chars().take(500).collect();
    if text.is_empty() {
        "It ended without saying why.".into()
    } else {
        text
    }
}

impl Docker {
    pub fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.program);
        c.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        c
    }

    /// What it printed, both streams, when it worked.
    pub async fn both(&self, args: &[&str], limit: Duration) -> Result<(String, String), String> {
        let run = self.command(args).output();
        let out = tokio::time::timeout(limit, run)
            .await
            .map_err(|_| "Docker took too long to answer.".to_owned())?
            .map_err(|e| format!("Docker cannot be started: {e}"))?;
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        if out.status.success() {
            Ok((text(&out.stdout), text(&out.stderr)))
        } else {
            Err(why(&text(&out.stderr)))
        }
    }

    pub async fn ask(&self, args: &[&str]) -> Result<String, String> {
        Ok(self.both(args, SHORT).await?.0)
    }

    /// The container of a compose service, running or not.
    pub async fn find(&self, project: &str, service: &str) -> Result<Option<String>, String> {
        let (p, s) = (
            format!("label={PROJECT}={project}"),
            format!("label={SERVICE}={service}"),
        );
        let ids = self
            .ask(&["ps", "-aq", "--no-trunc", "--filter", &p, "--filter", &s])
            .await?;
        Ok(ids.lines().next().map(|l| l.trim().to_owned()))
    }

    /// The container of a service that must be running.
    pub async fn running(&self, project: &str, service: &str) -> Result<String, String> {
        let gone = || format!("{service} is not running.");
        let id = self.find(project, service).await?.ok_or_else(gone)?;
        let state = self
            .ask(&["inspect", "--format", "{{.State.Running}}", &id])
            .await?;
        if state.trim() == "true" {
            Ok(id)
        } else {
            Err(gone())
        }
    }

    /// Whether the container carries this label (`name=value`).
    pub async fn has_label(&self, id: &str, label: &str) -> Result<bool, String> {
        let found = self
            .ask(&[
                "ps",
                "-aq",
                "--no-trunc",
                "--filter",
                &format!("id={id}"),
                "--filter",
                &format!("label={label}"),
            ])
            .await?;
        Ok(!found.trim().is_empty())
    }

    /// Runs a script in a MongoDB container's shell. `script` is this program's own text; what comes from outside goes
    /// into `args`, which the script reads as `"$1"`, `"$2"` …
    pub fn inside(&self, id: &str, script: &str, args: &[&str]) -> Command {
        let mut all = vec!["exec", "-i", id, "sh", "-c", script, "sh"];
        all.extend(args);
        self.command(&all)
    }

    /// The containers of the project, as the page shows them. Never their environment: it holds passwords.
    pub async fn containers(&self, project: &str) -> Result<Vec<Value>, String> {
        let of = format!("label={PROJECT}={project}");
        let ids = self
            .ask(&["ps", "-aq", "--no-trunc", "--filter", &of])
            .await?;
        let ids: Vec<&str> = ids
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec!["inspect"];
        args.extend(&ids);
        let text = self.ask(&args).await?;
        let all: Vec<Value> = serde_json::from_str(&text)
            .map_err(|_| "Docker's answer cannot be read.".to_owned())?;
        let mut rows: Vec<Value> = all.iter().map(shown).collect();
        rows.sort_by(|a, b| a["service"].as_str().cmp(&b["service"].as_str()));
        Ok(rows)
    }

    /// How much processor and memory each running container of the list uses, by its full id.
    pub async fn usage(&self, ids: &[&str]) -> Result<Vec<Value>, String> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec![
            "stats",
            "--no-stream",
            "--no-trunc",
            "--format",
            "{{json .}}",
        ];
        args.extend(ids);
        Ok(self
            .ask(&args)
            .await?
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .map(|v| {
                json!({ "id": v["ID"], "cpu": percent(&v["CPUPerc"]), "memory": percent(&v["MemPerc"]),
                    "memoryText": v["MemUsage"], "network": v["NetIO"], "processes": v["PIDs"] })
            })
            .collect())
    }
}

fn percent(v: &Value) -> Option<f64> {
    v.as_str()?.trim_end_matches('%').trim().parse().ok()
}

fn shown(c: &Value) -> Value {
    let (state, config) = (&c["State"], &c["Config"]);
    let running = state["Running"] == true;
    json!({
        "id": c["Id"], "service": config["Labels"][SERVICE], "image": config["Image"],
        "state": state["Status"], "running": running, "health": state["Health"]["Status"],
        "startedAt": state["StartedAt"], "finishedAt": if running { Value::Null } else { state["FinishedAt"].clone() },
        "exitCode": if running { Value::Null } else { state["ExitCode"].clone() },
        "outOfMemory": state["OOMKilled"], "restarts": c["RestartCount"], "memoryLimit": c["HostConfig"]["Memory"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_of_a_container_is_never_shown() {
        let c = json!({ "Id": "abc", "RestartCount": 2, "HostConfig": { "Memory": 5 },
            "Config": { "Image": "mongo:8", "Env": ["MONGO_PASSWORD=hunter2"], "Labels": { SERVICE: "mongo" } },
            "State": { "Status": "exited", "Running": false, "ExitCode": 137, "FinishedAt": "t", "StartedAt": "s", "OOMKilled": true } });
        let v = shown(&c);
        assert!(!v.to_string().contains("hunter2"));
        assert_eq!(
            (&v["service"], &v["exitCode"], &v["outOfMemory"]),
            (&json!("mongo"), &json!(137), &json!(true))
        );
        let mut up = c;
        up["State"]["Running"] = json!(true);
        assert_eq!(shown(&up)["exitCode"], Value::Null);
    }

    #[test]
    fn numbers_and_reasons_are_read() {
        assert_eq!(percent(&json!("12.5%")), Some(12.5));
        assert_eq!(percent(&json!("--")), None);
        assert_eq!(why("a\n\nb\nc\nd\n"), "b c d");
        assert_eq!(why("  "), "It ended without saying why.");
    }
}
