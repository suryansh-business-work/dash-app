//! Email and WhatsApp automation flows: the graph a flow is drawn as, the checks a flow must pass before it can be
//! switched on, and a test run that walks the graph against a sample message without sending anything or calling
//! a model.
//!
//! A graph is `{ "nodes": [{ "id", "kind", "x", "y", "config": {…} }], "edges": [{ "from", "exit", "to" }] }`: each
//! step has named exits (`next`, `yes`/`no`, `reply`/`timeout`, `label:0`…, `route:0`…, `other`) and each exit leads
//! to at most one step.

use crate::prompts::fill;
use crate::util::text_or as s;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// The most steps one run may take before it is stopped as a loop.
pub const MAX_STEPS: usize = 100;
pub const MAX_NODES: usize = 60;
pub const MAX_LABELS: usize = 10;
pub const MAX_ROUTES: usize = 10;
pub const MAX_WAIT_HOURS: f64 = 720.0;
pub const MAX_DELAY: f64 = 10_000.0;

/// The kinds of step a flow on each channel may use.
const COMMON: [&str; 8] = [
    "trigger",
    "ai_compose",
    "ai_classify",
    "condition",
    "delay",
    "set_variable",
    "http_request",
    "send_text",
];
const EMAIL_ONLY: [&str; 1] = ["send_email"];
const WHATSAPP_ONLY: [&str; 5] = [
    "keyword_router",
    "wait_for_reply",
    "handover",
    "send_whatsapp",
    "book_meeting",
];
/// The days and the times a "Book a meeting" step may offer.
pub const MAX_BOOK_DAYS: f64 = 30.0;
pub const MAX_BOOK_TIMES: f64 = 9.0;

pub const CONDITION_OPS: [&str; 6] = [
    "contains",
    "equals",
    "starts_with",
    "matches",
    "is_empty",
    "not_empty",
];
pub const DELAY_UNITS: [&str; 3] = ["minutes", "hours", "days"];
pub const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/// Whether `kind` may be used on a flow of `channel`. Email flows send email; they have no plain text message,
/// no keyword menu, no waiting for a chat reply and no hand-over to a chat agent.
pub fn kind_allowed(channel: &str, kind: &str) -> bool {
    match channel {
        "email" => (COMMON.contains(&kind) && kind != "send_text") || EMAIL_ONLY.contains(&kind),
        _ => COMMON.contains(&kind) || WHATSAPP_ONLY.contains(&kind),
    }
}

/// Every step kind a channel offers, in the order the palette shows them.
pub fn kinds_for(channel: &str) -> Vec<&'static str> {
    COMMON
        .iter()
        .chain(EMAIL_ONLY.iter())
        .chain(WHATSAPP_ONLY.iter())
        .copied()
        .filter(|k| kind_allowed(channel, k))
        .collect()
}

/// What starts a flow on each channel.
pub fn triggers_for(channel: &str) -> &'static [&'static str] {
    match channel {
        "email" => &["inbound-email", "manual"],
        _ => &["inbound-message", "manual"],
    }
}

/// One step of a flow. Every part may be missing in what is sent: the checks say so.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Node {
    pub id: String,
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub config: Map<String, Value>,
}

/// The line from one step's exit to another step.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Edge {
    pub from: String,
    pub exit: String,
    pub to: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

impl Graph {
    /// A graph from its stored JSON text; an empty graph for blank text.
    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim() {
            "" => Ok(Self::default()),
            json => serde_json::from_str(json)
                .map_err(|_| "The flow could not be read. Draw it again.".to_owned()),
        }
    }

    /// Where a run starts.
    pub fn start(&self) -> Option<&Node> {
        self.nodes.iter().find(|n| n.kind == "trigger")
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The steps the lines from `id` lead to.
    fn after<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Node> {
        let lines = self.edges.iter().filter(move |e| e.from == id);
        lines.filter_map(|e| self.node(&e.to))
    }

    pub fn next(&self, from: &str, exit: &str) -> Option<&Node> {
        let leads = |e: &&Edge| e.from == from && e.exit == exit;
        self.node(&self.edges.iter().find(leads)?.to)
    }

    /// The ids of every step a run that starts at `start` can come to, `start` included.
    fn reached_from<'a>(&'a self, start: &'a str) -> HashSet<&'a str> {
        let mut reached = HashSet::from([start]);
        let mut open = vec![start];
        while let Some(id) = open.pop() {
            let new = self.after(id).filter(|n| reached.insert(&n.id));
            open.extend(new.map(|n| n.id.as_str()));
        }
        reached
    }
}

fn n(config: &Map<String, Value>, key: &str) -> Option<f64> {
    match config.get(key) {
        Some(Value::Number(x)) => x.as_f64(),
        Some(Value::String(t)) => t.trim().parse().ok(),
        _ => None,
    }
}

/// A list of texts: an array, or one text split on new lines.
pub fn items(config: &Map<String, Value>, key: &str) -> Vec<String> {
    match config.get(key) {
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| match v {
                Value::String(t) => t.trim().to_owned(),
                Value::Object(o) => s(o, "keywords"),
                _ => String::new(),
            })
            .collect(),
        Some(Value::String(t)) => t
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// A variable name: a letter or underscore, then up to 63 letters, digits or underscores.
pub fn valid_variable(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && name.len() <= 64
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The exits a step has, in the order the editor lists them.
pub fn exits_of(node: &Node) -> Vec<String> {
    match node.kind.as_str() {
        "condition" => vec!["yes".into(), "no".into()],
        "wait_for_reply" => vec!["reply".into(), "timeout".into()],
        "book_meeting" => vec!["booked".into(), "none".into(), "failed".into()],
        "ai_classify" => (0..items(&node.config, "labels").len())
            .map(|i| format!("label:{i}"))
            .chain(["other".to_owned()])
            .collect(),
        "keyword_router" => (0..items(&node.config, "routes").len())
            .map(|i| format!("route:{i}"))
            .chain(["other".to_owned()])
            .collect(),
        "handover" => Vec::new(),
        _ => vec!["next".into()],
    }
}

/// One thing wrong with a flow; `node` is the step it is about, None for the flow as a whole.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Issue {
    pub node: Option<String>,
    pub message: String,
}

fn issue(node: Option<&str>, message: &str) -> Issue {
    Issue {
        node: node.map(str::to_owned),
        message: message.to_owned(),
    }
}

fn is_https(url: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| {
        rest.split(['/', '?', '#'])
            .next()
            .is_some_and(|h| !h.is_empty() && !h.contains(' '))
    })
}

/// Whether an email step has its own subject and text instead of a template.
fn own_text(node: &Node) -> bool {
    !s(&node.config, "subject").is_empty() && !s(&node.config, "text").is_empty()
}

/// What keeps a flow that is fine as it is drawn from running for real: steps this portal cannot do yet.
pub fn live_issues(graph: &Graph) -> Vec<Issue> {
    let why = |node: &Node| match node.kind.as_str() {
        "send_email" if !own_text(node) => {
            Some("Write a subject and a text: email templates cannot be sent from a flow yet")
        }
        _ => None,
    };
    let found = graph.nodes.iter().filter_map(|n| Some((n, why(n)?)));
    found.map(|(n, why)| issue(Some(&n.id), why)).collect()
}

/// How long a delay step waits, in milliseconds.
pub fn wait_ms(config: &Map<String, Value>) -> i64 {
    let minutes = match s(config, "unit").as_str() {
        "days" => 24 * 60,
        "hours" => 60,
        _ => 1,
    };
    #[allow(clippy::cast_possible_truncation)]
    let amount = n(config, "amount").unwrap_or(1.0).clamp(1.0, MAX_DELAY) as i64;
    amount * minutes * 60_000
}

/// What is wrong with one step's settings.
fn check_node(channel: &str, trigger: &str, node: &Node) -> Vec<&'static str> {
    let c = &node.config;
    let mut out = Vec::new();
    let variable = |key: &str, out: &mut Vec<&'static str>| {
        if !valid_variable(&s(c, key)) {
            out.push("Name the output variable (letters, numbers, underscores)");
        }
    };
    match node.kind.as_str() {
        "trigger" => {
            if !triggers_for(channel).contains(&trigger) {
                out.push("Pick what starts the flow");
            } else if trigger == "inbound-email" && s(c, "mailbox").is_empty() {
                out.push("Pick the mailbox the flow listens on");
            }
        }
        "send_text" => {
            if s(c, "text").is_empty() {
                out.push("Write the message");
            }
        }
        "send_email" => {
            if !own_text(node) && s(c, "template").is_empty() {
                out.push("Write a subject and a text, or name an email template");
            }
        }
        "send_whatsapp" => {
            if s(c, "template").is_empty() {
                out.push("Pick a WhatsApp template");
            }
        }
        "ai_compose" => {
            if s(c, "instruction").is_empty() {
                out.push("Tell the model what to do");
            }
            variable("output", &mut out);
        }
        "ai_classify" => {
            let labels = items(c, "labels");
            if labels.iter().filter(|l| !l.is_empty()).count() < 2 || labels.len() > MAX_LABELS {
                out.push("Add at least two labels");
            }
            variable("output", &mut out);
        }
        "keyword_router" => {
            let routes = items(c, "routes");
            if routes.is_empty() || routes.len() > MAX_ROUTES {
                out.push("Add 1 to 10 keyword routes");
            } else if routes.iter().any(String::is_empty) {
                out.push("Give every route its keywords");
            }
        }
        "condition" => {
            if s(c, "variable").is_empty() {
                out.push("Name the variable to check");
            }
            if !CONDITION_OPS.contains(&s(c, "operator").as_str()) {
                out.push("Pick an operator");
            }
        }
        "wait_for_reply" => {
            if !n(c, "timeoutHours").is_some_and(|h| (1.0..=MAX_WAIT_HOURS).contains(&h)) {
                out.push("Give up after 1 to 720 hours");
            }
        }
        "book_meeting" => {
            let within = |key: &str, default: f64, most: f64| {
                n(c, key)
                    .or(c.get(key).is_none().then_some(default))
                    .is_some_and(|x| x.fract() == 0.0 && (1.0..=most).contains(&x))
            };
            if s(c, "service").is_empty() {
                out.push("Name the service as it is called in Bookings");
            }
            if !within("days", 7.0, MAX_BOOK_DAYS) {
                out.push("Offer times of the next 1 to 30 days");
            }
            if !within("count", 5.0, MAX_BOOK_TIMES) {
                out.push("Offer 1 to 9 times");
            }
            if !within("timeoutHours", 24.0, MAX_WAIT_HOURS) {
                out.push("Give up after 1 to 720 hours");
            }
        }
        "delay" => {
            if !n(c, "amount").is_some_and(|a| a.fract() == 0.0 && (1.0..=MAX_DELAY).contains(&a)) {
                out.push("Wait for a whole number from 1 to 10000");
            }
            if !DELAY_UNITS.contains(&s(c, "unit").as_str()) {
                out.push("Pick a unit");
            }
        }
        "set_variable" => {
            if !valid_variable(&s(c, "name")) {
                out.push("Name the variable (letters, numbers, underscores)");
            }
        }
        "http_request" => {
            if !is_https(&s(c, "url")) {
                out.push("Enter an https:// URL");
            }
            if !METHODS.contains(&s(c, "method").as_str()) {
                out.push("Pick a method");
            }
        }
        _ => {}
    }
    out
}

/// Everything that keeps a flow from being switched on; empty when it may run.
pub fn validate(channel: &str, trigger: &str, graph: &Graph) -> Vec<Issue> {
    let mut out = Vec::new();
    if graph.nodes.len() > MAX_NODES {
        out.push(issue(None, "A flow has at most 60 steps"));
    }
    let triggers: Vec<&Node> = graph.nodes.iter().filter(|n| n.kind == "trigger").collect();
    if triggers.len() != 1 {
        out.push(issue(None, "A flow has exactly one trigger"));
    }
    let mut seen = HashSet::new();
    for node in &graph.nodes {
        if node.id.is_empty() || !seen.insert(node.id.as_str()) {
            out.push(issue(None, "Every step needs its own id"));
            continue;
        }
        if !kind_allowed(channel, &node.kind) {
            let message = if channel == "email" {
                "This step is not available on an email flow"
            } else {
                "This step is not available on a WhatsApp flow"
            };
            out.push(issue(Some(&node.id), message));
            continue;
        }
        for m in check_node(channel, trigger, node) {
            out.push(issue(Some(&node.id), m));
        }
    }
    let mut taken: HashSet<(&str, &str)> = HashSet::new();
    for e in &graph.edges {
        let Some(from) = graph.node(&e.from) else {
            out.push(issue(
                None,
                "An arrow points at a step that no longer exists",
            ));
            continue;
        };
        if graph.node(&e.to).is_none() {
            out.push(issue(
                Some(&e.from),
                "An arrow points at a step that no longer exists",
            ));
            continue;
        }
        if !exits_of(from).contains(&e.exit) {
            out.push(issue(
                Some(&e.from),
                "An arrow leaves from an exit this step does not have",
            ));
        }
        if !taken.insert((e.from.as_str(), e.exit.as_str())) {
            out.push(issue(Some(&e.from), "One exit leads to two steps"));
        }
    }
    if let [start] = triggers.as_slice() {
        if graph.after(&start.id).next().is_none() {
            out.push(issue(
                Some(&start.id),
                "Connect the trigger to a first step",
            ));
        }
        let reached = graph.reached_from(&start.id);
        for node in &graph.nodes {
            if !reached.contains(node.id.as_str()) && !node.id.is_empty() {
                out.push(issue(
                    Some(&node.id),
                    "This step is not connected to the flow",
                ));
            }
        }
    }
    out
}

/// `{{ name }}` and `{{ contact.name }}` filled in from `vars`; a placeholder with no value is left as written, so a
/// typo shows up in the test run instead of disappearing.
pub fn render_vars(template: &str, vars: &HashMap<String, String>) -> String {
    fill(template, ".", |name| vars.get(name))
}

/// A condition step's test, without regard to letter case.
pub fn condition(op: &str, value: &str, target: &str) -> bool {
    let [value, target] = [value, target].map(|t| t.trim().to_lowercase());
    let one_of = |list: &str| list.split(['|', ',']).any(|x| x.trim() == value);
    match op {
        "is_empty" => value.is_empty(),
        "not_empty" => !value.is_empty(),
        "equals" => value == target,
        "contains" => value.contains(&target),
        "starts_with" => value.starts_with(&target),
        "matches" => !value.is_empty() && one_of(&target),
        _ => false,
    }
}

/// The words of a message, lower case, without punctuation.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The first keyword route whose keywords (comma separated) appear in the message, as a whole word or phrase.
pub fn keyword_route(routes: &[String], message: &str) -> Option<usize> {
    let said = format!(" {} ", words(message).join(" "));
    routes.iter().position(|r| {
        r.split(',')
            .map(|k| words(k).join(" "))
            .filter(|k| !k.is_empty())
            .any(|k| said.contains(&format!(" {k} ")))
    })
}

/// What a test run starts from.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestInput {
    pub contact_name: String,
    pub contact_email: String,
    pub contact_phone: String,
    pub text: String,
    pub subject: String,
    /// Replies the contact gives, in order, when the flow waits for one.
    pub replies: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub node: String,
    pub kind: String,
    pub exit: Option<String>,
    pub note: String,
    /// When a live run took it; empty in a test run.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub at: String,
    /// In a test run: the message this step would send, or the reply it took.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<Said>,
}

/// One message of a test run, as the contact would see it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Said {
    /// The contact wrote it; otherwise the flow did.
    pub contact: bool,
    pub subject: String,
    pub text: String,
}

impl Step {
    pub fn new(node: &Node, exit: Option<String>, note: impl Into<String>) -> Self {
        Self {
            node: node.id.clone(),
            kind: node.kind.clone(),
            exit,
            note: note.into(),
            at: String::new(),
            said: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TestRun {
    /// completed, waiting-reply or failed.
    pub status: String,
    pub steps: Vec<Step>,
    pub vars: HashMap<String, String>,
    pub error: Option<String>,
}

pub fn vars_of(input: &TestInput) -> HashMap<String, String> {
    HashMap::from([
        ("message".to_owned(), input.text.clone()),
        ("subject".to_owned(), input.subject.clone()),
        ("contact.name".to_owned(), input.contact_name.clone()),
        ("contact.email".to_owned(), input.contact_email.clone()),
        ("contact.phone".to_owned(), input.contact_phone.clone()),
    ])
}

/// What a step does that only looks at the values of the run: its exit and what to write down. None for a step that
/// reaches outside.
pub fn plain_step(
    node: &Node,
    vars: &mut HashMap<String, String>,
) -> Option<(Option<String>, String)> {
    let c = &node.config;
    let r = |key: &str, vars: &HashMap<String, String>| render_vars(&s(c, key), vars);
    Some(match node.kind.as_str() {
        "keyword_router" => {
            let message = vars.get("message").cloned().unwrap_or_default();
            let hit = keyword_route(&items(c, "routes"), &message);
            (
                Some(hit.map_or_else(|| "other".into(), |i| format!("route:{i}"))),
                hit.map_or_else(
                    || "No keyword matched".into(),
                    |i| format!("Matched route {}", i + 1),
                ),
            )
        }
        "condition" => {
            let value = vars.get(&s(c, "variable")).cloned().unwrap_or_default();
            let yes = condition(&s(c, "operator"), &value, &r("value", vars));
            (
                Some(if yes { "yes" } else { "no" }.into()),
                format!(
                    "{} {}",
                    s(c, "variable"),
                    if yes { "passed" } else { "did not pass" }
                ),
            )
        }
        "set_variable" => {
            let value = r("value", vars);
            vars.insert(s(c, "name"), value.clone());
            (Some("next".into()), format!("{} = {value}", s(c, "name")))
        }
        "handover" => (None, "Handed over to a person".into()),
        _ => return None,
    })
}

/// Walk a flow in test mode. Nothing is sent and no model is called: a send step records what it would send, an AI
/// step writes a marked placeholder (a classifier picks the first label the message names), a delay is skipped,
/// an HTTP step records what it would call, and a wait for a reply takes the next sample reply or parks the run.
pub fn simulate(graph: &Graph, input: &TestInput) -> TestRun {
    let mut vars = vars_of(input);
    let mut replies = input.replies.iter();
    let mut steps = Vec::new();
    let finish = |status: &str, steps, vars, error: Option<&str>| TestRun {
        status: status.to_owned(),
        steps,
        vars,
        error: error.map(str::to_owned),
    };
    let Some(mut node) = graph.start() else {
        return finish(
            "failed",
            steps,
            vars,
            Some("A flow has exactly one trigger"),
        );
    };
    for _ in 0..MAX_STEPS {
        let c = &node.config;
        let r = |key: &str, vars: &HashMap<String, String>| render_vars(&s(c, key), vars);
        let plain = plain_step(node, &mut vars);
        let mut said = None;
        let (exit, note): (Option<String>, String) = match node.kind.as_str() {
            _ if plain.is_some() => plain.unwrap_or_default(),
            "trigger" => (Some("next".into()), "Started by a test message".into()),
            "send_text" => {
                let text = r("text", &vars);
                let note = format!("Would send: {text}");
                said = Some(Said {
                    text,
                    ..Said::default()
                });
                (Some("next".into()), note)
            }
            "send_email" => (
                Some("next".into()),
                if own_text(node) {
                    let (subject, text) = (r("subject", &vars), r("text", &vars));
                    let note = format!("Would send “{subject}”: {text}");
                    said = Some(Said {
                        contact: false,
                        subject,
                        text,
                    });
                    note
                } else {
                    format!("Would send the email template {}", s(c, "template"))
                },
            ),
            "send_whatsapp" => (
                Some("next".into()),
                format!("Would send the WhatsApp template {}", s(c, "template")),
            ),
            "ai_compose" => {
                let text = format!("[AI draft: {}]", r("instruction", &vars));
                vars.insert(s(c, "output"), text.clone());
                (
                    Some("next".into()),
                    format!("Test runs do not call a model; wrote {text}"),
                )
            }
            "ai_classify" => {
                let labels = items(c, "labels");
                let message = vars.get("message").cloned().unwrap_or_default();
                let hit = keyword_route(&labels, &message);
                let label = hit.map_or_else(|| "other".to_owned(), |i| labels[i].clone());
                vars.insert(s(c, "output"), label.clone());
                (
                    Some(hit.map_or_else(|| "other".into(), |i| format!("label:{i}"))),
                    format!("Labelled {label}"),
                )
            }
            "wait_for_reply" => match replies.next() {
                Some(reply) => {
                    vars.insert("reply".into(), reply.clone());
                    vars.insert("message".into(), reply.clone());
                    said = Some(Said {
                        contact: true,
                        text: reply.clone(),
                        ..Said::default()
                    });
                    (Some("reply".into()), format!("Reply: {reply}"))
                }
                None => {
                    steps.push(Step::new(node, None, "Waiting for a reply"));
                    return finish("waiting-reply", steps, vars, None);
                }
            },
            "book_meeting" => {
                vars.insert("booking.when".into(), "[test time]".into());
                (
                    Some("booked".into()),
                    format!(
                        "Would offer up to {} free times of {} and book the one picked (test run)",
                        n(c, "count").unwrap_or(5.0),
                        r("service", &vars)
                    ),
                )
            }
            "delay" => (
                Some("next".into()),
                format!(
                    "Skipped a wait of {} {} (test run)",
                    n(c, "amount").unwrap_or(0.0),
                    s(c, "unit")
                ),
            ),
            "http_request" => {
                let output = s(c, "output");
                if valid_variable(&output) {
                    vars.insert(output, String::new());
                }
                (
                    Some("next".into()),
                    format!(
                        "Would call {} {} (test run)",
                        s(c, "method"),
                        r("url", &vars)
                    ),
                )
            }
            _ => {
                steps.push(Step::new(node, None, ""));
                return finish(
                    "failed",
                    steps,
                    vars,
                    Some("This step is not available on this flow"),
                );
            }
        };
        steps.push(Step {
            said,
            ..Step::new(node, exit.clone(), note)
        });
        match exit.and_then(|e| graph.next(&node.id, &e)) {
            Some(next) => node = next,
            None => return finish("completed", steps, vars, None),
        }
    }
    finish(
        "failed",
        steps,
        vars,
        Some("The flow ran more than 100 steps. Check it for a loop."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn graph(v: Value) -> Graph {
        serde_json::from_value(v).unwrap()
    }

    fn whatsapp() -> Graph {
        graph(json!({
            "nodes": [
                { "id": "t", "kind": "trigger" },
                { "id": "k", "kind": "keyword_router", "config": { "routes": ["price, cost", "hours"] } },
                { "id": "p", "kind": "send_text", "config": { "text": "Hi {{ contact.name }}, prices are on the site." } },
                { "id": "w", "kind": "wait_for_reply", "config": { "timeoutHours": 24 } },
                { "id": "h", "kind": "handover" },
                { "id": "c", "kind": "condition", "config": { "variable": "reply", "operator": "contains", "value": "thanks" } },
                { "id": "x", "kind": "send_text", "config": { "text": "Glad to help" } }
            ],
            "edges": [
                { "from": "t", "exit": "next", "to": "k" },
                { "from": "k", "exit": "route:0", "to": "p" },
                { "from": "k", "exit": "other", "to": "h" },
                { "from": "p", "exit": "next", "to": "w" },
                { "from": "w", "exit": "reply", "to": "c" },
                { "from": "c", "exit": "yes", "to": "x" }
            ]
        }))
    }

    #[test]
    fn passes_a_whole_flow_and_offers_the_steps_of_its_channel() {
        assert_eq!(validate("whatsapp", "inbound-message", &whatsapp()), vec![]);
        assert!(kinds_for("email").contains(&"send_email"));
        assert!(!kinds_for("email").contains(&"wait_for_reply"));
        assert!(!kinds_for("email").contains(&"send_text"));
        assert!(kinds_for("whatsapp").contains(&"handover"));
        assert!(!kinds_for("whatsapp").contains(&"send_email"));
    }

    fn messages(channel: &str, trigger: &str, g: &Graph) -> Vec<String> {
        validate(channel, trigger, g)
            .into_iter()
            .map(|i| i.message)
            .collect()
    }

    #[test]
    fn finds_every_missing_setting() {
        let g = graph(json!({
            "nodes": [
                { "id": "t", "kind": "trigger" },
                { "id": "a", "kind": "send_text" },
                { "id": "b", "kind": "ai_compose", "config": { "output": "1bad" } },
                { "id": "c", "kind": "ai_classify", "config": { "labels": ["one"], "output": "label" } },
                { "id": "d", "kind": "condition" },
                { "id": "e", "kind": "delay", "config": { "amount": 1.5 } },
                { "id": "f", "kind": "wait_for_reply", "config": { "timeoutHours": 0 } },
                { "id": "g", "kind": "http_request", "config": { "url": "http://example.com" } },
                { "id": "h", "kind": "keyword_router", "config": { "routes": [] } },
                { "id": "i", "kind": "set_variable", "config": { "name": "" } }
            ],
            "edges": [
                { "from": "t", "exit": "next", "to": "a" }, { "from": "a", "exit": "next", "to": "b" },
                { "from": "b", "exit": "next", "to": "c" }, { "from": "c", "exit": "label:0", "to": "d" },
                { "from": "d", "exit": "yes", "to": "e" }, { "from": "e", "exit": "next", "to": "f" },
                { "from": "f", "exit": "reply", "to": "g" }, { "from": "g", "exit": "next", "to": "h" },
                { "from": "h", "exit": "other", "to": "i" }
            ]
        }));
        assert_eq!(
            messages("whatsapp", "", &g),
            vec![
                "Pick what starts the flow",
                "Write the message",
                "Tell the model what to do",
                "Name the output variable (letters, numbers, underscores)",
                "Add at least two labels",
                "Name the variable to check",
                "Pick an operator",
                "Wait for a whole number from 1 to 10000",
                "Pick a unit",
                "Give up after 1 to 720 hours",
                "Enter an https:// URL",
                "Pick a method",
                "Add 1 to 10 keyword routes",
                "Name the variable (letters, numbers, underscores)",
            ]
        );
    }

    #[test]
    fn needs_a_mailbox_and_email_steps_on_an_email_flow() {
        let g = graph(json!({
            "nodes": [{ "id": "t", "kind": "trigger" }, { "id": "s", "kind": "send_email" }, { "id": "w", "kind": "wait_for_reply", "config": { "timeoutHours": 2 } }],
            "edges": [{ "from": "t", "exit": "next", "to": "s" }, { "from": "s", "exit": "next", "to": "w" }]
        }));
        assert_eq!(
            messages("email", "inbound-email", &g),
            vec![
                "Pick the mailbox the flow listens on",
                "Write a subject and a text, or name an email template",
                "This step is not available on an email flow"
            ]
        );
        assert_eq!(
            messages("email", "inbound-message", &g)[0],
            "Pick what starts the flow"
        );
    }

    #[test]
    fn checks_the_arrows() {
        let g = graph(json!({
            "nodes": [{ "id": "t", "kind": "trigger" }, { "id": "a", "kind": "handover" }, { "id": "b", "kind": "handover" }, { "id": "z", "kind": "handover" }],
            "edges": [
                { "from": "t", "exit": "next", "to": "a" },
                { "from": "t", "exit": "next", "to": "b" },
                { "from": "a", "exit": "next", "to": "gone" },
                { "from": "a", "exit": "yes", "to": "b" }
            ]
        }));
        assert_eq!(
            messages("whatsapp", "manual", &g),
            vec![
                "One exit leads to two steps",
                "An arrow points at a step that no longer exists",
                "An arrow leaves from an exit this step does not have",
                "This step is not connected to the flow",
            ]
        );
        let lonely = graph(json!({ "nodes": [{ "id": "t", "kind": "trigger" }], "edges": [] }));
        assert_eq!(
            messages("whatsapp", "manual", &lonely),
            vec!["Connect the trigger to a first step"]
        );
        let two = graph(
            json!({ "nodes": [{ "id": "t", "kind": "trigger" }, { "id": "u", "kind": "trigger" }], "edges": [] }),
        );
        assert_eq!(
            messages("whatsapp", "manual", &two),
            vec!["A flow has exactly one trigger"]
        );
        assert_eq!(
            messages("whatsapp", "manual", &Graph::default()),
            vec!["A flow has exactly one trigger"]
        );
    }

    #[test]
    fn names_the_exits_of_each_step() {
        let node = |kind: &str, config: Value| Node {
            id: "n".into(),
            kind: kind.into(),
            config: config.as_object().unwrap().clone(),
            ..Node::default()
        };
        assert_eq!(exits_of(&node("condition", json!({}))), vec!["yes", "no"]);
        assert_eq!(
            exits_of(&node("ai_classify", json!({ "labels": ["a", "b"] }))),
            vec!["label:0", "label:1", "other"]
        );
        assert_eq!(
            exits_of(&node("keyword_router", json!({ "routes": "a\nb" }))),
            vec!["route:0", "route:1", "other"]
        );
        assert!(exits_of(&node("handover", json!({}))).is_empty());
        assert_eq!(exits_of(&node("send_text", json!({}))), vec!["next"]);
    }

    #[test]
    fn fills_in_known_placeholders_and_leaves_the_rest() {
        let vars = HashMap::from([
            ("contact.name".to_owned(), "Asha".to_owned()),
            ("x".to_owned(), "1".to_owned()),
        ]);
        assert_eq!(
            render_vars("Hi {{contact.name}} {{ x }} {{ y }} {{", &vars),
            "Hi Asha 1 {{ y }} {{"
        );
        assert!(valid_variable("reply_1"));
        assert!(!valid_variable("1reply"));
        assert!(!valid_variable(&"a".repeat(65)));
    }

    #[test]
    fn tests_conditions_without_regard_to_case() {
        assert!(condition("contains", "Thanks a lot", "THANKS"));
        assert!(condition("equals", " Yes ", "yes"));
        assert!(condition("starts_with", "Order 12", "order"));
        assert!(condition("matches", "no", "yes|no"));
        assert!(condition("is_empty", "  ", ""));
        assert!(condition("not_empty", "a", ""));
        assert!(!condition("bogus", "a", "a"));
    }

    #[test]
    fn routes_on_whole_keywords() {
        let routes = vec!["price, cost".to_owned(), "opening hours".to_owned()];
        assert_eq!(keyword_route(&routes, "What's the COST?"), Some(0));
        assert_eq!(keyword_route(&routes, "your opening hours please"), Some(1));
        assert_eq!(keyword_route(&routes, "priceless"), None);
    }

    #[test]
    fn walks_a_test_run_without_sending_and_parks_on_a_wait() {
        let input = TestInput {
            contact_name: "Asha".into(),
            text: "What is the price?".into(),
            ..TestInput::default()
        };
        let run = simulate(&whatsapp(), &input);
        assert_eq!(run.status, "waiting-reply");
        assert_eq!(
            run.steps
                .iter()
                .map(|s| s.node.as_str())
                .collect::<Vec<_>>(),
            vec!["t", "k", "p", "w"]
        );
        assert_eq!(
            run.steps[2].note,
            "Would send: Hi Asha, prices are on the site."
        );

        let replied = simulate(
            &whatsapp(),
            &TestInput {
                replies: vec!["thanks!".into()],
                ..input.clone()
            },
        );
        assert_eq!(replied.status, "completed");
        assert_eq!(replied.steps.last().unwrap().node, "x");
        let said: Vec<_> = replied
            .steps
            .iter()
            .filter_map(|s| s.said.as_ref())
            .collect();
        assert_eq!(said.len(), 3);
        assert_eq!((said[1].contact, said[1].text.as_str()), (true, "thanks!"));
        assert_eq!(
            (said[2].contact, said[2].text.as_str()),
            (false, "Glad to help")
        );
        assert_eq!(replied.vars["reply"], "thanks!");

        let other = simulate(
            &whatsapp(),
            &TestInput {
                text: "hello".into(),
                ..input
            },
        );
        assert_eq!(
            (
                other.status.as_str(),
                other.steps.last().unwrap().node.as_str()
            ),
            ("completed", "h")
        );
    }

    #[test]
    fn writes_placeholders_for_ai_steps_and_stops_a_loop() {
        let g = graph(json!({
            "nodes": [
                { "id": "t", "kind": "trigger" },
                { "id": "c", "kind": "ai_classify", "config": { "labels": ["refund", "question"], "output": "intent" } },
                { "id": "a", "kind": "ai_compose", "config": { "instruction": "Answer {{ message }}", "output": "draft" } }
            ],
            "edges": [{ "from": "t", "exit": "next", "to": "c" }, { "from": "c", "exit": "label:0", "to": "a" }]
        }));
        let run = simulate(
            &g,
            &TestInput {
                text: "I want a refund".into(),
                ..TestInput::default()
            },
        );
        assert_eq!(run.vars["intent"], "refund");
        assert_eq!(run.vars["draft"], "[AI draft: Answer I want a refund]");
        let looped = graph(json!({
            "nodes": [{ "id": "t", "kind": "trigger" }, { "id": "d", "kind": "delay", "config": { "amount": 1, "unit": "hours" } }],
            "edges": [{ "from": "t", "exit": "next", "to": "d" }, { "from": "d", "exit": "next", "to": "d" }]
        }));
        let run = simulate(&looped, &TestInput::default());
        assert_eq!(
            (run.status.as_str(), run.steps.len()),
            ("failed", MAX_STEPS)
        );
        assert_eq!(
            simulate(&Graph::default(), &TestInput::default()).status,
            "failed"
        );
        assert!(Graph::parse("not json").is_err());
        assert_eq!(Graph::parse(" ").unwrap(), Graph::default());
    }

    #[test]
    fn names_the_steps_that_cannot_run_for_real_and_times_a_wait() {
        let g = graph(json!({
            "nodes": [
                { "id": "t", "kind": "trigger" },
                { "id": "own", "kind": "send_email", "config": { "subject": "Hi {{ contact.name }}", "text": "Welcome" } },
                { "id": "tpl", "kind": "send_email", "config": { "template": "welcome" } },
                { "id": "web", "kind": "http_request", "config": { "method": "GET", "url": "https://x.test" } }
            ],
            "edges": [{ "from": "t", "exit": "next", "to": "own" }]
        }));
        let stuck: Vec<_> = live_issues(&g).into_iter().filter_map(|i| i.node).collect();
        assert_eq!(stuck, ["tpl"]);
        let input = TestInput {
            contact_name: "Ravi".into(),
            ..TestInput::default()
        };
        assert!(simulate(&g, &input).steps[1].note.contains("Hi Ravi"));
        let wait = |v: Value| wait_ms(v.as_object().unwrap());
        assert_eq!(
            wait(json!({ "amount": "2", "unit": "days" })),
            2 * 86_400_000
        );
        assert_eq!(wait(json!({ "amount": 3, "unit": "hours" })), 3 * 3_600_000);
        assert_eq!(wait(json!({ "unit": "minutes" })), 60_000);
    }

    #[test]
    fn a_booking_step_checks_its_settings_and_is_whatsapp_only() {
        let g = |config: Value| {
            graph(json!({
                "nodes": [{ "id": "t", "kind": "trigger" }, { "id": "b", "kind": "book_meeting", "config": config }],
                "edges": [{ "from": "t", "exit": "next", "to": "b" }]
            }))
        };
        assert_eq!(
            messages(
                "whatsapp",
                "inbound-message",
                &g(json!({ "service": "Intro call" }))
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            messages(
                "whatsapp",
                "inbound-message",
                &g(json!({ "days": 31, "count": "0", "timeoutHours": 0.5 }))
            ),
            [
                "Name the service as it is called in Bookings",
                "Offer times of the next 1 to 30 days",
                "Offer 1 to 9 times",
                "Give up after 1 to 720 hours"
            ]
        );
        assert_eq!(
            messages("email", "manual", &g(json!({ "service": "x" })))[0],
            "This step is not available on an email flow"
        );
        let node = &g(json!({})).nodes[1];
        assert_eq!(exits_of(node), ["booked", "none", "failed"]);
        let run = simulate(
            &g(json!({ "service": "Intro {{ contact.name }}", "count": 3 })),
            &TestInput {
                contact_name: "Ravi".into(),
                ..TestInput::default()
            },
        );
        assert_eq!(run.steps[1].exit.as_deref(), Some("booked"));
        assert_eq!(
            run.steps[1].note,
            "Would offer up to 3 free times of Intro Ravi and book the one picked (test run)"
        );
        assert_eq!(run.vars["booking.when"], "[test time]");
    }
}
