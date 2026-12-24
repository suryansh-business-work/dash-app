//! The terminal's ready-made commands. Each is a fixed list of arguments: the page picks one by its name and can add
//! nothing to it, so there is no line anybody could type something else into.

use crate::redact::clean;
use crate::work::{Asker, Tools};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(60);
/// Characters of output shown.
const SHOWN: usize = 100_000;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Ready {
    pub id: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    /// Where it runs: "" here, "docker" as the docker program, else inside this service.
    #[serde(skip)]
    place: &'static str,
    args: &'static [&'static str],
    /// It changes something, so it is confirmed first.
    pub changes: bool,
}

const fn ready(
    id: &'static str,
    label: &'static str,
    about: &'static str,
    place: &'static str,
    args: &'static [&'static str],
) -> Ready {
    Ready {
        id,
        label,
        about,
        place,
        args,
        changes: false,
    }
}

pub const READY: [Ready; 13] = [
    ready(
        "disk",
        "Disk room",
        "How full the disk with the backups is.",
        "",
        &["df", "-h", "/"],
    ),
    ready(
        "memory",
        "Memory",
        "Memory and swap in use.",
        "",
        &["free", "-h"],
    ),
    ready(
        "uptime",
        "Uptime and load",
        "How long the machine is up, and how busy it is.",
        "",
        &["uptime"],
    ),
    ready(
        "containers",
        "Containers",
        "Every container on the machine and how long it runs.",
        "docker",
        &[
            "ps",
            "-a",
            "--format",
            "table {{.Names}}\t{{.Status}}\t{{.Image}}",
        ],
    ),
    ready(
        "usage",
        "Use per container",
        "Processor and memory of each container now.",
        "docker",
        &[
            "stats",
            "--no-stream",
            "--format",
            "table {{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}\t{{.MemPerc}}",
        ],
    ),
    ready(
        "docker-disk",
        "Docker's disk use",
        "Images, containers, volumes and what could be freed.",
        "docker",
        &["system", "df"],
    ),
    ready(
        "images",
        "Images",
        "The images kept on the machine.",
        "docker",
        &[
            "images",
            "--format",
            "table {{.Repository}}\t{{.Tag}}\t{{.Size}}\t{{.CreatedSince}}",
        ],
    ),
    ready(
        "volumes",
        "Volumes",
        "Where the containers keep their data.",
        "docker",
        &["volume", "ls"],
    ),
    ready(
        "networks",
        "Networks",
        "The networks between the containers.",
        "docker",
        &["network", "ls"],
    ),
    ready(
        "docker-version",
        "Docker version",
        "The version of Docker.",
        "docker",
        &["version"],
    ),
    ready(
        "queues",
        "Message queues",
        "Messages waiting in RabbitMQ and who reads them.",
        "rabbitmq",
        &[
            "rabbitmqctl",
            "-q",
            "list_queues",
            "name",
            "messages",
            "consumers",
        ],
    ),
    ready(
        "queue-health",
        "RabbitMQ health",
        "Whether RabbitMQ is well.",
        "rabbitmq",
        &["rabbitmq-diagnostics", "-q", "check_running"],
    ),
    Ready {
        id: "old-images",
        label: "Remove old images",
        about: "Frees the disk from images no container has used for a week. Running apps are not touched.",
        place: "docker",
        args: &["image", "prune", "-af", "--filter", "until=168h"],
        changes: true,
    },
];

fn line(r: &Ready) -> String {
    let first = match r.place {
        "" => String::new(),
        "docker" => "docker ".to_owned(),
        service => format!("{service}: "),
    };
    format!("{first}{}", r.args.join(" "))
}

pub fn list() -> Vec<Value> {
    READY
        .iter()
        .map(|r| json!({ "id": r.id, "label": r.label, "about": r.about, "changes": r.changes, "line": line(r) }))
        .collect()
}

pub async fn run(t: &Tools, id: &str, who: &Asker) -> Result<Value, String> {
    let r = READY
        .iter()
        .find(|r| r.id == id)
        .ok_or("There is no such command.")?;
    t.audit(who, "command", r.id, "asked", json!(line(r)))?;
    let began = Instant::now();
    let result = match r.place {
        "" => {
            let program = crate::docker::Docker {
                program: r.args[0].to_owned(),
            };
            program.both(&r.args[1..], LIMIT).await
        }
        "docker" => t.docker.both(r.args, LIMIT).await,
        service => {
            let id = t.docker.running(&t.settings.project, service).await?;
            let mut args = vec!["exec", &id];
            args.extend(r.args);
            t.docker.both(&args, LIMIT).await
        }
    };
    let ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
    let (ok, text) = match result {
        Ok((out, err)) => (true, if out.trim().is_empty() { err } else { out }),
        Err(e) => (false, e),
    };
    t.audit(
        who,
        "command",
        r.id,
        if ok { "done" } else { "failed" },
        Value::Null,
    )?;
    let shown: String = clean(&text).chars().take(SHOWN).collect();
    Ok(json!({ "id": r.id, "line": line(r), "ok": ok, "output": shown, "ms": ms }))
}
