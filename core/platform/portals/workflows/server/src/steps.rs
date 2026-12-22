//! What every kind of step does. A step either leaves by an exit at once, or says what it waits for and what has to be
//! sent for it; the runner saves that first and sends after, so an answer never arrives before the question.

use crate::check::{closed, rules_of};
use crate::drawing::Node;
use crate::kinds::option_rows;
use crate::known;
use crate::net::{Net, Request};
use crate::prompts;
use crate::store::{Answer, Approval, Run, Settings, Step, later, new_id, now, short, word};
use crate::values::{self, rule_text, rules_hold, text_of};
use crate::{agent, trust};
use mongodb::bson::DateTime;
use portal_engine::ai::AiAsk;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

/// How long a step waits for another portal, or for a message to be sent.
pub const ANSWER_SECONDS: i64 = 30 * 60;
const MAX_ITEMS: usize = 200;

/// What has to go out once the step is saved as waiting.
#[derive(Debug, Clone)]
pub enum Send {
    Message(Message),
    Event(Box<Envelope>),
    Run { workflow: String, inputs: Value },
    Ask(Box<Approval>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Message {
    pub channel: String,
    pub to: String,
    pub subject: String,
    pub body: String,
    pub template: String,
}

/// How a step went.
#[derive(Debug, Clone)]
pub enum Did {
    Left {
        exit: String,
        output: Value,
    },
    Wait {
        on: &'static str,
        until: DateTime,
        output: Value,
        send: Option<Send>,
    },
    Items(Vec<Value>),
    /// An agent did something and goes on.
    Go,
    /// The run ends here.
    End(Value),
    /// `again`: trying once more may help.
    Failed {
        why: String,
        again: bool,
    },
}

#[derive(Debug, Clone)]
pub struct Made {
    pub did: Did,
    pub tokens: i64,
    /// The record an update is about to change (so its own event does not start the workflow again).
    pub changed: Option<String>,
    /// What an agent did so far, when that changed.
    pub log: Option<Vec<agent::Turn>>,
}

impl From<Did> for Made {
    fn from(did: Did) -> Self {
        Self {
            did,
            tokens: 0,
            changed: None,
            log: None,
        }
    }
}

pub struct Ctx<'a> {
    pub records: &'a Records,
    pub net: &'a Net,
    pub settings: &'a Settings,
    pub run: &'a Run,
    pub node: &'a Node,
    /// As drawn, with defaults.
    pub config: &'a Map<String, Value>,
    /// The same with its references filled in.
    pub input: &'a Value,
    pub scope: &'a Value,
    pub step: &'a Step,
}

pub fn next(output: Value) -> Did {
    Did::Left {
        exit: "next".into(),
        output,
    }
}

pub fn failed(why: impl Into<String>) -> Did {
    Did::Failed {
        why: why.into(),
        again: false,
    }
}

pub fn try_again(why: impl Into<String>) -> Did {
    Did::Failed {
        why: why.into(),
        again: true,
    }
}

/// Kinds that may take long, so the runner starts them with a fresh time limit.
pub fn slow(kind: &str) -> bool {
    ["ai_write", "ai_decide", "agent", "http"].contains(&kind)
}

/// `[{ key, value }]` rows as an object.
pub fn pairs(v: &Value) -> Map<String, Value> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|r| (word(r, "key"), r["value"].clone()))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

/// What a step works with: its fields with the references filled in. Rules stay as drawn (they are compared, and a
/// list's rules read every item).
pub fn rendered(node: &Node, config: &Map<String, Value>, scope: &Value) -> Value {
    let Some(kind) = crate::kinds::kind(&node.kind) else {
        return Value::Null;
    };
    let mut out = Map::new();
    for f in kind.all_fields() {
        let raw = &config[&f.key];
        let v = match f.kind.as_str() {
            "pairs" if f.template => Value::Object(pairs(&values::render_deep(raw, scope))),
            "pairs" => Value::Object(pairs(raw)),
            "rules" => raw.clone(),
            _ if f.template => values::render_deep(raw, scope),
            _ => raw.clone(),
        };
        if !v.is_null() {
            out.insert(f.key.clone(), v);
        }
    }
    Value::Object(out)
}

impl Ctx<'_> {
    pub fn text(&self, key: &str) -> String {
        word(self.input, key)
    }

    pub fn number(&self, key: &str, default: i64) -> i64 {
        #[allow(clippy::cast_possible_truncation)]
        self.input[key].as_f64().map_or(default, |n| n as i64)
    }

    pub fn is(&self, key: &str) -> bool {
        self.input[key] == json!(true)
    }

    fn any(&self) -> bool {
        self.text("match") == "any"
    }

    fn actor(&self) -> Actor {
        actor(self.run)
    }

    /// A question to a person about this step.
    pub fn ask(
        &self,
        kind: &str,
        title: String,
        message: String,
        options: Vec<Answer>,
    ) -> Approval {
        let hours = self.number("expiresHours", self.settings.approval_hours);
        Approval {
            id: new_id(),
            org_id: self.run.org_id.clone(),
            run: self.run.id.clone(),
            step: self.step.id.clone(),
            workflow: self.run.workflow.clone(),
            workflow_name: self.run.name.clone(),
            kind: kind.to_owned(),
            title: short(&title, 300),
            message: short(&message, 10_000),
            options,
            approvers: self.input["approvers"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|v| text_of(v).trim().to_lowercase())
                .filter(|e| !e.is_empty())
                .collect(),
            started_by: self.run.started_by.clone(),
            status: "open".into(),
            choice: String::new(),
            comment: String::new(),
            by: String::new(),
            created_at: now(),
            expires_at: later(hours.max(1) * 3600),
            answered_at: None,
        }
    }
}

pub fn actor(run: &Run) -> Actor {
    Actor {
        email: run.person.clone(),
        hops: u32::try_from(run.hops).unwrap_or(0),
    }
}

pub fn wait_for(approval: Approval, on: &'static str, output: Value) -> Did {
    Did::Wait {
        on,
        until: approval.expires_at,
        output,
        send: Some(Send::Ask(Box::new(approval))),
    }
}

fn answers(config: &Map<String, Value>) -> Vec<Answer> {
    option_rows(config)
        .into_iter()
        .map(|(key, label, _)| Answer {
            label: if label.is_empty() { key.clone() } else { label },
            key,
        })
        .collect()
}

pub async fn execute(c: &Ctx<'_>) -> Made {
    match c.node.kind.as_str() {
        "start" | "merge" => next(Value::Null).into(),
        "set_values" => next(c.input["values"].clone()).into(),
        "condition" => condition(c).into(),
        "switch" => switch(c).into(),
        "loop" => items(c).into(),
        "delay" => delay(c).into(),
        "change_data" => change_data(c).into(),
        "http" => http(c).await.into(),
        "ai_write" => ai_write(c).await,
        "ai_decide" => ai_decide(c).await,
        agent::KIND => agent::execute(c).await,
        "approval" => approval(c).into(),
        "notify" => notify(c).await.into(),
        "send_message" => send_message(c).await.into(),
        "change_record" => change_record(c).await,
        "run_workflow" => run_workflow(c).into(),
        "finish" => Did::End(
            json!({ "status": c.text("status"), "output": c.input["output"],
            "message": c.text("message") }),
        )
        .into(),
        other => failed(format!("There is no step of the kind \"{other}\".")).into(),
    }
}

fn condition(c: &Ctx<'_>) -> Did {
    let rules = rules_of(&c.config["rules"]);
    let yes = rules_hold(&rules, c.any(), c.scope);
    let compared: Vec<String> = rules.iter().map(|r| rule_text(r, c.scope)).collect();
    Did::Left {
        exit: if yes { "yes" } else { "no" }.into(),
        output: json!({ "result": yes, "compared": compared }),
    }
}

fn switch(c: &Ctx<'_>) -> Did {
    let value = &c.input["value"];
    let found = option_rows(c.config).into_iter().find(|(key, _, when)| {
        values::compare(
            value,
            "equals",
            &json!(if when.is_empty() { key } else { when }),
        )
    });
    let exit = found.map_or("other".to_owned(), |(key, _, _)| key);
    Did::Left {
        output: json!({ "value": value, "case": exit }),
        exit,
    }
}

/// A list from whatever a step gave: a list, JSON text, lines of text, or one thing.
fn list_of(v: &Value) -> Vec<Value> {
    match v {
        Value::Null => Vec::new(),
        Value::Array(a) => a.clone(),
        Value::String(s) => match serde_json::from_str(s) {
            Ok(Value::Array(a)) => a,
            _ => s
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(|l| json!(l))
                .collect(),
        },
        other => vec![other.clone()],
    }
}

fn items(c: &Ctx<'_>) -> Did {
    let mut list = list_of(&c.input["items"]);
    list.truncate(usize::try_from(c.number("maxItems", 50)).map_or(50, |n| n.min(MAX_ITEMS)));
    if list.is_empty() {
        return Did::Left {
            exit: "done".into(),
            output: json!({ "items": [], "count": 0, "failed": 0 }),
        };
    }
    Did::Items(list)
}

/// A moment written as a date, or a date and time (UTC when it does not say).
pub fn moment(text: &str) -> Option<DateTime> {
    let t = text.trim();
    portal_engine::values::parse_date(t.get(..10)?)?;
    let full = match t.len() {
        10 => format!("{t}T00:00:00Z"),
        16 => format!("{t}:00Z"),
        19 => format!("{t}Z"),
        _ => t.to_owned(),
    };
    DateTime::parse_rfc3339_str(full).ok()
}

fn delay(c: &Ctx<'_>) -> Did {
    let until = if c.text("mode") == "until" {
        match moment(&c.text("until")) {
            Some(t) => t,
            None => return failed(format!("\"{}\" is not a date.", c.text("until"))),
        }
    } else {
        let unit = match c.text("unit").as_str() {
            "minutes" => 60,
            "days" => 86_400,
            _ => 3600,
        };
        later(c.number("amount", 1) * unit)
    };
    let output = json!({ "until": crate::store::iso(until) });
    if c.run.test || until <= now() {
        return next(output);
    }
    Did::Wait {
        on: "time",
        until,
        output,
        send: None,
    }
}

fn change_data(c: &Ctx<'_>) -> Did {
    let mut list = list_of(&c.input["list"]);
    let field = c.text("field");
    let of = |v: &Value| values::at(v, &field).cloned().unwrap_or(Value::Null);
    match c.text("operation").as_str() {
        "sort" => values::sort_by_field(&mut list, &field, c.text("direction") == "desc"),
        "limit" => list.truncate(usize::try_from(c.number("limit", 10)).unwrap_or(10)),
        "unique" => {
            let mut seen = HashSet::new();
            list.retain(|v| seen.insert(of(v).to_string()));
        }
        "pick" => list = list.iter().map(of).collect(),
        "count" => {}
        _ => {
            let rules = rules_of(&c.config["rules"]);
            let mut scope = c.scope.clone();
            list.retain(|v| {
                scope["item"] = v.clone();
                rules_hold(&rules, c.any(), &scope)
            });
        }
    }
    next(json!({ "count": list.len(), "items": list }))
}

async fn http(c: &Ctx<'_>) -> Did {
    let body = &c.input["body"];
    let request = Request {
        method: c.text("method"),
        url: c.text("url"),
        headers: c.input["headers"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), text_of(v)))
            .collect(),
        body: text_of(body),
        timeout: u64::try_from(c.number("timeout", 20)).unwrap_or(20),
    };
    if c.run.test && request.method != "GET" {
        return match crate::net::address(&request.url, &c.settings.allowed_hosts) {
            Ok(_) => next(json!({ "test": true, "status": 0, "body": null })),
            Err(why) => failed(why),
        };
    }
    match c.net.call(&request, &c.settings.allowed_hosts).await {
        Ok(answer) => next(answer),
        Err(why) => try_again(why),
    }
}

/// The JSON in a model's answer, which may stand between other words.
pub fn json_in(text: &str) -> Option<Value> {
    let from = text.find(['{', '['])?;
    let to = text.rfind(['}', ']'])?;
    serde_json::from_str(text.get(from..=to)?).ok()
}

/// AI's answer with the tokens it took, or why there is none.
pub async fn ask_ai(c: &Ctx<'_>, ask: AiAsk) -> Result<(String, i64), String> {
    let wait = u64::try_from(c.number("timeout", 60))
        .unwrap_or(60)
        .clamp(5, 90);
    // The step's own model, else the one of the settings, else what AI settings say.
    let model = match c.text("model") {
        m if m.is_empty() => c.settings.ai_model.clone(),
        m => m,
    };
    let ai = c.records.ai();
    let asked = ai.ask_text(&c.run.org_id, ask.model(&model));
    match tokio::time::timeout(std::time::Duration::from_secs(wait), asked).await {
        Err(_) => Err("AI did not answer in time.".into()),
        Ok(Err(e)) => Err(e.message),
        Ok(Ok(a)) => Ok((a.text, i64::try_from(a.tokens).unwrap_or(0))),
    }
}

async fn ai_write(c: &Ctx<'_>) -> Made {
    let mut ask = AiAsk::new(prompts::WRITE)
        .system(prompts::STEP)
        .var("task", c.text("prompt"))
        .var("rules", c.text("rules"))
        .by(&c.run.person);
    let data = c.text("format") == "json";
    if data {
        let fields: Map<String, Value> = c.input["shape"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), json!({ "description": text_of(v) })))
            .collect();
        let names: Vec<&String> = fields.keys().collect();
        ask = ask.schema(json!({ "type": "object", "properties": fields, "required": names }));
    }
    let (text, tokens) = match ask_ai(c, ask).await {
        Ok(a) => a,
        Err(why) => return try_again(why).into(),
    };
    let did = if !data {
        next(json!({ "text": text.trim() }))
    } else if let Some(v) = json_in(&text) {
        next(json!({ "data": v }))
    } else {
        try_again("AI did not answer with the fields that were asked for.")
    };
    Made {
        tokens,
        ..did.into()
    }
}

/// The lessons told to the AI: the organization's and this workflow's own.
pub async fn lessons(c: &Ctx<'_>) -> String {
    let on = Map::from_iter([("active".to_owned(), json!(true))]);
    let all = c.records.all(&c.run.org_id, "lessons", &on).await;
    all.unwrap_or_default()
        .iter()
        .filter(|l| {
            let of = l.values.get("workflow").map(text_of).unwrap_or_default();
            of.is_empty() || of == c.run.workflow
        })
        .filter_map(|l| l.values.get("text").map(|t| format!("- {}", text_of(t))))
        .take(50)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The source of the decision an attempt of a step made.
pub fn decision_source(step: &Step) -> String {
    format!("workflows.steps:{}-{}", step.id, step.attempt)
}

async fn ai_decide(c: &Ctx<'_>) -> Made {
    let options = option_rows(c.config);
    let choices: Vec<String> = options
        .iter()
        .map(|(key, label, when)| format!("- {key}: {label}. {when}"))
        .collect();
    let keys: Vec<&String> = options.iter().map(|(k, _, _)| k).collect();
    let ask = AiAsk::new(prompts::DECIDE)
        .system(prompts::STEP)
        .var("question", c.text("question"))
        .var("context", c.text("context"))
        .var("choices", choices.join("\n"))
        .var("lessons", lessons(c).await)
        .var("rules", "")
        .by(&c.run.person)
        .schema(json!({ "type": "object", "required": ["choice", "confidence", "reason"], "properties": {
            "choice": { "enum": keys }, "confidence": { "type": "number", "minimum": 0, "maximum": 100 },
            "reason": { "type": "string" } } }));
    let (text, tokens) = match ask_ai(c, ask).await {
        Ok(a) => a,
        Err(why) => return try_again(why).into(),
    };
    let answer = json_in(&text).unwrap_or(Value::Null);
    let choice = word(&answer, "choice");
    let did = if keys.contains(&&choice) {
        decided(c, &choice, &answer).await
    } else {
        try_again("AI did not pick one of the choices.")
    };
    Made {
        tokens,
        ..did.into()
    }
}

async fn decided(c: &Ctx<'_>, choice: &str, answer: &Value) -> Did {
    let sure = answer["confidence"]
        .as_f64()
        .unwrap_or(0.0)
        .clamp(0.0, 100.0)
        .round();
    let reason = short(&word(answer, "reason"), 2000);
    let output = json!({ "choice": choice, "confidence": sure, "reason": reason, "madeBy": "ai" });
    if !c.run.test
        && let Err(e) = note_decision(c, choice, sure, &reason).await
    {
        tracing::warn!(error = %e.message, run = %c.run.id, "a decision was not kept");
    }
    let enough = c.input["minConfidence"].as_f64().unwrap_or(60.0);
    let exit = |exit: &str| Did::Left {
        exit: exit.to_owned(),
        output: output.clone(),
    };
    if sure >= enough || c.run.test {
        return exit(choice);
    }
    match c.text("whenUnsure").as_str() {
        "branch" => exit("unsure"),
        "stop" => failed(format!("AI is only {sure}% sure of \"{choice}\": {reason}")),
        _ => {
            let question = format!("{}\n\n{}", c.text("question"), c.text("context"));
            let message = format!("AI would pick \"{choice}\" ({sure}% sure): {reason}");
            let asked = c.ask("unsure", question, message, answers(c.config));
            wait_for(asked, "unsure", output)
        }
    }
}

async fn note_decision(c: &Ctx<'_>, choice: &str, sure: f64, reason: &str) -> ApiResult<()> {
    let names: Vec<String> = answers(c.config).into_iter().map(|a| a.key).collect();
    let row = json!({ "question": short(&c.text("question"), 300), "workflow": c.run.name,
        "workflowId": c.run.workflow, "run": c.run.id, "step": c.step.title, "options": names.join("\n"),
        "choice": choice, "reason": reason, "confidence": sure, "madeBy": "ai", "verdict": "pending",
        "person": c.run.person });
    let values = row.as_object().cloned().unwrap_or_default();
    c.records
        .create(
            &c.run.org_id,
            "decisions",
            &values,
            Some(decision_source(c.step)),
            &c.actor(),
        )
        .await
        .map(|_| ())
}

fn approval(c: &Ctx<'_>) -> Did {
    let options = answers(c.config);
    if c.run.test {
        let first = options.first().map(|o| o.key.clone()).unwrap_or_default();
        return Did::Left {
            output: json!({ "choice": first, "test": true }),
            exit: first,
        };
    }
    let asked = c.ask("approval", c.text("title"), c.text("message"), options);
    wait_for(asked, "approval", Value::Null)
}

/// Writes one message for Integrations to send. The same step asked twice writes one.
pub async fn queue(records: &Records, run: &Run, source: &str, m: &Message) -> ApiResult<String> {
    let org = &run.org_id;
    if let Some(done) = records.find_by_source(org, "messages", source).await? {
        return Ok(done.id);
    }
    let row = json!({ "recipient": m.to, "channel": m.channel, "subject": short(&m.subject, 300), "body": m.body,
        "template": m.template, "status": "queued", "workflow": run.name, "run": run.id, "person": run.person });
    let values: Map<String, Value> = row
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, v)| **v != json!(""))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let made = records
        .create(
            org,
            "messages",
            &values,
            Some(source.to_owned()),
            &actor(run),
        )
        .await?;
    Ok(made.id)
}

/// The workflow's owner, else whoever the run acts for.
pub async fn owner(c: &Ctx<'_>) -> String {
    let record = c
        .records
        .get(&c.run.org_id, "workflows", &c.run.workflow)
        .await;
    record
        .ok()
        .flatten()
        .and_then(|r| r.values.get("owner").map(text_of))
        .filter(|o| !o.is_empty())
        .unwrap_or_else(|| c.run.person.clone())
}

/// May this person be told as a colleague? Else why not, and whether asking again may help.
pub async fn colleague(c: &Ctx<'_>, person: &str) -> Result<(), (String, bool)> {
    match c.records.staff().is_staff(&c.run.org_id, person).await {
        Ok(false) if *person != c.run.person => Err((
            format!("{person} is not a colleague here. Use \"Send a message\" for others."),
            false,
        )),
        Ok(_) => Ok(()),
        Err(e) => Err((e.message, true)),
    }
}

async fn notify(c: &Ctx<'_>) -> Did {
    let mut to: Vec<String> = list_of(&c.input["to"])
        .iter()
        .flat_map(|v| {
            text_of(v)
                .split([',', ';'])
                .map(|e| e.trim().to_lowercase())
                .collect::<Vec<_>>()
        })
        .filter(|e| !e.is_empty())
        .collect();
    if to.is_empty() {
        to.push(owner(c).await);
    }
    to.sort();
    to.dedup();
    for person in &to {
        if let Err((why, again)) = colleague(c, person).await {
            return Did::Failed { why, again };
        }
    }
    let (email, slack, app) = (c.input["email"] != json!(false), c.is("slack"), c.is("app"));
    let channel = c.text("slackChannel");
    if !email && !slack && !app {
        return failed("Choose where to tell them: email, Slack or the app.");
    }
    if slack && channel.is_empty() {
        return failed("Name the Slack channel.");
    }
    let said = |channel: &str, to: &str| Message {
        channel: channel.into(),
        to: to.into(),
        subject: c.text("subject"),
        body: c.text("message"),
        template: String::new(),
    };
    if !c.run.test {
        let step = format!("workflows.steps:{}-{}", c.step.id, c.step.attempt);
        let mut written = Vec::new();
        if email {
            written.extend(to.iter().map(|p| (format!("{step}:{p}"), said("email", p))));
        }
        if slack {
            written.push((format!("{step}:slack"), said("slack", &channel)));
        }
        for (source, m) in &written {
            if let Err(e) = queue(c.records, c.run, source, m).await {
                return try_again(e.message);
            }
        }
        if app {
            for person in &to {
                let source = format!("{step}:app:{person}");
                if let Err(e) =
                    app_notice(c.records, c.run, &source, person, &said("app", person)).await
                {
                    return try_again(e.message);
                }
            }
        }
    }
    let ways: Vec<&str> = [(email, "email"), (slack, "slack"), (app, "app")]
        .into_iter()
        .filter_map(|(on, way)| on.then_some(way))
        .collect();
    next(json!({ "to": to, "test": c.run.test, "ways": ways }))
}

/// Writes one notice for the Employee portal, which shows it in the colleague's notices. The same step asked twice
/// writes one.
async fn app_notice(
    records: &Records,
    run: &Run,
    source: &str,
    person: &str,
    m: &Message,
) -> ApiResult<()> {
    let org = &run.org_id;
    if records
        .find_by_source(org, "notices", source)
        .await?
        .is_some()
    {
        return Ok(());
    }
    let title = short(&m.subject, 300);
    let mut values = Map::new();
    for (key, value) in [
        ("recipient", person),
        ("title", title.as_str()),
        ("text", m.body.as_str()),
        ("workflow", run.name.as_str()),
        ("run", run.id.as_str()),
        ("person", run.person.as_str()),
    ] {
        if !value.is_empty() {
            values.insert(key.into(), json!(value));
        }
    }
    records
        .create(
            org,
            "notices",
            &values,
            Some(source.to_owned()),
            &actor(run),
        )
        .await?;
    Ok(())
}

/// Why a message cannot go to its address.
pub fn bad_address(m: &Message) -> Option<String> {
    let (good, kind) = if m.channel == "email" {
        (portal_engine::values::is_email(&m.to), "an email address")
    } else {
        let digits = m.to.chars().filter(char::is_ascii_digit).count();
        (digits >= 7, "a phone number")
    };
    (!good).then(|| format!("\"{}\" is not {kind}.", m.to))
}

async fn send_message(c: &Ctx<'_>) -> Did {
    let m = Message {
        channel: c.text("channel"),
        to: c.text("to"),
        subject: c.text("subject"),
        body: c.text("body"),
        template: c.text("template"),
    };
    if let Some(why) = bad_address(&m) {
        return failed(why);
    }
    if c.run.test {
        return next(json!({ "test": true, "to": m.to, "status": "not sent" }));
    }
    if c.is("wait") {
        return Did::Wait {
            on: "message",
            until: later(ANSWER_SECONDS),
            output: json!({ "to": m.to, "status": "queued" }),
            send: Some(Send::Message(m)),
        };
    }
    match queue(c.records, c.run, &decision_source(c.step), &m).await {
        Ok(id) => next(json!({ "to": m.to, "status": "queued", "message": id })),
        Err(e) => try_again(e.message),
    }
}

/// What a step asks of a record in another portal: `create`, `update`, `delete`, `restore`, or (for an agent that
/// looks things up) `get` and `find`.
#[derive(Debug, Clone)]
pub struct Change {
    pub portal: String,
    pub module: String,
    pub action: String,
    /// The record an update, delete, restore or get is about.
    pub record: Option<String>,
    /// A `find`: words to search for. The `values` are fields it must have.
    pub search: String,
    pub values: Map<String, Value>,
}

impl Change {
    fn target(&self) -> String {
        format!("{}.{}", self.portal, self.module)
    }

    /// What a person is asked to allow.
    pub fn question(&self) -> String {
        let id = self.record.as_deref().unwrap_or_default();
        match self.action.as_str() {
            "create" => format!("Create a record in {}?", self.target()),
            "delete" => format!("Delete {} {id}?", self.target()),
            "restore" => format!("Bring back {} {id}?", self.target()),
            _ => format!("Change {} {id}?", self.target()),
        }
    }

    /// The values, one per line.
    pub fn lines(&self) -> String {
        self.values
            .iter()
            .map(|(k, v)| format!("{k}: {}", text_of(v)))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn allow_or_refuse() -> Vec<Answer> {
    [("allow", "Allow"), ("refuse", "Refuse")]
        .map(|(key, label)| Answer {
            key: key.into(),
            label: label.into(),
        })
        .to_vec()
}

/// Asks the portal for the change and waits for its answer. `id` names the change: the same one is done once.
/// `event` names this try of it.
pub fn send_change(c: &Ctx<'_>, change: &Change, title: &str, id: &str, event: &str) -> Did {
    let mut ev = Envelope::new(
        "workflows.record-actions.created",
        "workflows",
        &c.run.org_id,
        &c.run.person,
        c.actor().hops,
        json!({ "id": id, "title": short(title, 200), "changed": [], "source": null, "values": {
            "status": "queued", "portal": change.portal, "module": change.module, "action": change.action,
            "record": change.record, "search": change.search, "values": change.values, "person": c.run.person,
            "platformAdmin": c.run.platform_admin, "run": c.run.id } }),
    );
    event.clone_into(&mut ev.id);
    Did::Wait {
        on: "record",
        until: later(ANSWER_SECONDS),
        output: Value::Null,
        send: Some(Send::Event(Box::new(ev))),
    }
}

async fn change_record(c: &Ctx<'_>) -> Made {
    let (portal, module) = (c.text("portal"), c.text("module"));
    let record = c.text("record");
    let action = c.text("action");
    if closed(&c.settings.blocked, &portal, &module) {
        let why = format!("Settings do not let workflows change {portal}.{module}.");
        return failed(why).into();
    }
    if action != "create" && record.is_empty() {
        return failed("The record's id is empty.").into();
    }
    let values = c.input["values"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), known::fit(&portal, &module, k, v.clone())))
        .collect();
    let change = Change {
        portal,
        module,
        record: (action != "create").then_some(record),
        action,
        search: String::new(),
        values,
    };
    if c.run.test {
        let output = json!({ "test": true, "record": change.record, "action": change.action, "after": change.values });
        return next(output).into();
    }
    if c.settings.ask_first.contains(&change.portal) && !c.step.allowed && !trust::trusted(c).await
    {
        let asked = c.ask(
            "allow",
            change.question(),
            change.lines(),
            allow_or_refuse(),
        );
        return wait_for(asked, "allow", Value::Null).into();
    }
    let title = match c.text("title") {
        t if t.is_empty() => format!("{}: {}", c.run.name, c.step.title),
        t => t,
    };
    // The same attempt sent twice is one event.
    let event = format!("{}-{}", c.step.id, c.step.attempt);
    Made {
        changed: change
            .record
            .as_ref()
            .map(|id| format!("{}:{id}", change.target())),
        ..send_change(c, &change, &title, &c.step.id, &event).into()
    }
}

fn run_workflow(c: &Ctx<'_>) -> Did {
    Did::Wait {
        on: "run",
        // The other run has its own limits; this only frees a step whose answer was lost.
        until: later(31 * 86_400),
        output: Value::Null,
        send: Some(Send::Run {
            workflow: c.text("workflow"),
            inputs: c.input["inputs"].clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lists_and_moments() {
        assert_eq!(list_of(&json!("a\n\n b ")), vec![json!("a"), json!("b")]);
        assert_eq!(list_of(&json!("[1,2]")), vec![json!(1), json!(2)]);
        assert_eq!(list_of(&json!({ "a": 1 })), vec![json!({ "a": 1 })]);
        assert!(list_of(&Value::Null).is_empty());
        for good in [
            "2026-12-18",
            "2026-12-18T10:30",
            "2026-12-18T10:30:00",
            "2026-12-18T10:30:00Z",
            "2026-12-18T10:30:00+05:30",
        ] {
            assert!(moment(good).is_some(), "{good}");
        }
        assert!(moment("soon").is_none() && moment("2026-13-40").is_none());
        assert!(moment("ab–cdefghijk").is_none());
    }

    #[test]
    fn finds_json_in_an_answer() {
        assert_eq!(
            json_in("Here:\n```json\n{\"a\":1}\n```"),
            Some(json!({ "a": 1 }))
        );
        assert_eq!(json_in("no"), None);
        assert_eq!(json_in("} {"), None);
    }

    #[test]
    fn rows_become_an_object() {
        let rows = json!([{ "key": "a", "value": 1 }, { "key": "", "value": 2 }]);
        assert_eq!(Value::Object(pairs(&rows)), json!({ "a": 1 }));
        let node = Node {
            kind: "nope".into(),
            ..Node::default()
        };
        assert_eq!(rendered(&node, &Map::new(), &Value::Null), Value::Null);
    }
}
