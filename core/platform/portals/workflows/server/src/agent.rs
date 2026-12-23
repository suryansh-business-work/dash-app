//! The "AI agent" step: AI works towards a goal in turns. Every turn it picks one of the tools the step allows, the
//! portal does it, and what came back is told to the next turn. Each turn and each action is its own pass of the
//! runner with the log saved in between, so a restart goes on where it was and an action is not done twice.

use crate::check::closed;
use crate::known;
use crate::net::Request;
use crate::prompts;
use crate::steps::{self, Ctx, Did, Made, Message, failed, json_in, next};
use crate::store::{AGAIN, Answer, Step, short, word};
use crate::trust;
use crate::values::text_of;
use portal_engine::ai::AiAsk;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const KIND: &str = "agent";
/// What one result may hold in the log, and what of it the AI is told again later.
const MAX_RESULT: usize = 12_000;
const MAX_TOLD: usize = 60_000;
/// The same action with the same arguments this often means it goes round in circles.
const MAX_SAME: usize = 3;
/// The mark a person's "Retry" leaves in the log: the turns are counted anew from it.
const RETRIED: &str = "retried";

/// One turn: what the AI wanted and why, and what came of it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Turn {
    pub why: String,
    pub tool: String,
    pub args: Value,
    pub result: Value,
    pub done: bool,
    /// The record it changed as `portal.module:id`, and what the record was before.
    pub changed: Option<String>,
    pub before: Value,
}

fn said(result: &Value) -> Value {
    let text = result.to_string();
    if text.len() <= MAX_RESULT {
        result.clone()
    } else {
        json!(short(&text, MAX_RESULT))
    }
}

/// Writes what came of the action a step waits for, and lets the AI go on with it.
pub fn answered(step: &mut Step, result: &Value) {
    if let Some(turn) = step.log.last_mut() {
        turn.result = said(result);
        turn.done = true;
    }
    step.status = AGAIN.into();
    step.allowed = false;
    step.wait = None;
    step.wake_at = None;
}

/// The other portal answered a change the agent asked for.
pub fn record_answered(step: &mut Step, from: &str, v: &Value) {
    let args = step.log.last().map(|t| t.args.clone()).unwrap_or_default();
    // Only the portal that was asked can answer.
    if word(&args, "portal") != from {
        return;
    }
    if v["status"] != json!("done") {
        let why = match text_of(&v["error"]) {
            e if e.is_empty() => "The portal refused it.".to_owned(),
            e => e,
        };
        return answered(step, &json!({ "error": why }));
    }
    let record = text_of(&v["record"]);
    if step.log.last().is_some_and(|t| t.tool == "read_records") {
        return answered(step, &v["after"]);
    }
    let name = format!("{from}.{}:{record}", word(&args, "module"));
    if let Some(turn) = step.log.last_mut() {
        turn.changed = Some(name.clone());
        turn.before = v["before"].clone();
    }
    step.touched.push(name);
    answered(step, &json!({ "record": record, "after": v["after"] }));
}

/// Which action of the step an id sent out belongs to: `<step>-<number of the turn>`.
pub fn action_id(step: &Step) -> String {
    format!("{}-{}", step.id, step.log.len())
}

/// The changes of an agent as steps of their own, for "Undo".
pub fn changes(step: &Step) -> Vec<Step> {
    step.log
        .iter()
        .filter(|t| t.changed.is_some())
        .map(|t| Step {
            changed: t.changed.clone(),
            before: t.before.clone(),
            input: t.args.clone(),
            output: t.result.clone(),
            ..step.clone()
        })
        .collect()
}

/// A person pressed "Retry" on a step that failed: it goes on with what it knows.
pub fn retried(log: &mut Vec<Turn>) {
    log.push(Turn {
        tool: RETRIED.into(),
        done: true,
        result: json!("A person asked you to try again."),
        ..Turn::default()
    });
}

struct Tool {
    name: &'static str,
    about: String,
}

fn list(c: &Ctx<'_>, key: &str) -> Vec<String> {
    c.input[key]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| text_of(v).trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

/// The tools of this step, as the AI reads them.
fn tools(c: &Ctx<'_>) -> Vec<Tool> {
    let mut out = Vec::new();
    let records = list(c, "records");
    if !records.is_empty() {
        let names: Vec<String> = records
            .iter()
            .map(|r| {
                let (portal, module) = r.split_once('.').unwrap_or((r, ""));
                let fields: Vec<String> = known::module(portal, module)
                    .into_iter()
                    .flat_map(|k| &k.fields)
                    .map(|f| match f.options.is_empty() {
                        true => f.key.clone(),
                        false => format!("{} ({})", f.key, f.options.join("|")),
                    })
                    .collect();
                format!("  - {r}: {}", fields.join(", "))
            })
            .collect();
        out.push(Tool {
            name: "change_record",
            about: format!(
                "creates, updates or deletes a record in another portal. args: {{\"portal\", \"module\", \"action\": \
                 \"create\", \"update\" or \"delete\", \"record\": the id for an update or delete, \"values\": \
                 {{field: value}} (not for a delete)}}. Records it may change and their fields:\n{}",
                names.join("\n")
            ),
        });
    }
    let reads = list(c, "reads");
    if !reads.is_empty() {
        out.push(Tool {
            name: "read_records",
            about: format!(
                "looks at records in other portals. args: {{\"portal\", \"module\", \"record\": an id to read one, or \
                 \"search\": words to look for, \"filters\": {{field: value}} to narrow it down}}. A search brings back \
                 at most 10 records. Records it may read: {}.",
                reads.join(", ")
            ),
        });
    }
    let sites = list(c, "sites");
    if !sites.is_empty() {
        out.push(Tool {
            name: "read_web",
            about: format!(
                "reads an https address. args: {{\"url\"}}. Only on: {}.",
                sites.join(", ")
            ),
        });
    }
    if c.is("tell") {
        out.push(Tool {
            name: "tell_team",
            about: "emails a colleague. args: {\"to\": an email address, or empty for the workflow's owner, \
                    \"subject\", \"message\"}."
                .into(),
        });
    }
    if c.is("message") {
        out.push(Tool {
            name: "send_message",
            about: "sends a message to anyone outside. args: {\"channel\": \"email\", \"sms\" or \"whatsapp\", \
                    \"to\", \"subject\", \"message\"}."
                .into(),
        });
    }
    if c.is("ask") {
        out.push(Tool {
            name: "ask_person",
            about: "asks a person and waits for the answer, which may take hours. args: {\"question\", \"details\", \
                    \"answers\": two to six short answers to pick from}."
                .into(),
        });
    }
    out
}

/// What happened so far, newest last. Long results of early turns are cut first.
fn told(log: &[Turn]) -> String {
    let mut left = MAX_TOLD;
    let mut lines: Vec<String> = log
        .iter()
        .enumerate()
        .rev()
        .map(|(n, t)| {
            let room = if left == 0 { 300 } else { MAX_RESULT };
            let result = short(&t.result.to_string(), room);
            left = left.saturating_sub(result.len());
            format!(
                "Turn {}: {} You used {} with {}. It answered: {result}",
                n + 1,
                t.why,
                t.tool,
                short(&t.args.to_string(), 2000)
            )
        })
        .collect();
    lines.reverse();
    lines.join("\n")
}

fn made(did: Did, log: Vec<Turn>) -> Made {
    Made {
        log: Some(log),
        ..did.into()
    }
}

/// One pass: does the action the AI picked last, or asks the AI for the next one.
pub async fn execute(c: &Ctx<'_>) -> Made {
    let mut log = c.step.log.clone();
    match log.last_mut().filter(|t| !t.done) {
        Some(turn) => {
            let did = act(c, turn).await;
            made(did, log)
        }
        None => think(c, log).await,
    }
}

async fn think(c: &Ctx<'_>, mut log: Vec<Turn>) -> Made {
    let most = usize::try_from(c.number("maxTurns", 10)).unwrap_or(10);
    let used = log.iter().rev().take_while(|t| t.tool != RETRIED).count();
    if used >= most {
        let why = format!("It was not done after {most} turns. Give it more, or a smaller goal.");
        return made(failed(why), log);
    }
    let last = used + 1 == most;
    let shape = c.input["shape"].as_object().cloned().unwrap_or_default();
    let mut tools = if last { Vec::new() } else { tools(c) };
    let fields: Vec<String> = shape
        .iter()
        .map(|(k, v)| format!("\"{k}\": {}", text_of(v)))
        .collect();
    tools.push(Tool {
        name: "finish",
        about: if fields.is_empty() {
            "ends your work. args: {\"answer\": the result as text}.".into()
        } else {
            format!(
                "ends your work. args: {{\"answer\": {{{}}}}}.",
                fields.join(", ")
            )
        },
    });
    let names: Vec<&str> = tools.iter().map(|t| t.name).collect();
    let about: Vec<String> = tools
        .iter()
        .map(|t| format!("- {}: {}", t.name, t.about))
        .collect();
    let turns = match most - used {
        1 => "This is your last turn: finish now with what you know.".to_owned(),
        n => format!("You have {n} turns left."),
    };
    let ask = AiAsk::new(prompts::AGENT)
        .system(prompts::AGENT_RULES)
        .var("goal", c.text("goal"))
        .var("context", c.text("context"))
        .var("rules", c.text("rules"))
        .var("lessons", steps::lessons(c).await)
        .var("tools", about.join("\n"))
        .var("done", told(&log))
        .var("turns", turns)
        .by(&c.run.person)
        .schema(
            json!({ "type": "object", "required": ["why", "tool", "args"], "properties": {
            "why": { "type": "string", "description": "one sentence" }, "tool": { "enum": names },
            "args": { "type": "object" } } }),
        );
    let (text, tokens) = match steps::ask_ai(c, ask).await {
        Ok(a) => a,
        Err(why) => return made(steps::try_again(why), log),
    };
    let answer = json_in(&text).unwrap_or(Value::Null);
    let mut turn = Turn {
        why: short(&word(&answer, "why"), 1000),
        tool: word(&answer, "tool"),
        args: answer["args"].clone(),
        ..Turn::default()
    };
    for key in ["portal", "module"] {
        if let Some(name) = turn.args[key].as_str().map(str::to_lowercase) {
            turn.args[key] = json!(name.trim());
        }
    }
    let same = log
        .iter()
        .filter(|t| t.tool == turn.tool && t.args == turn.args)
        .count();
    let wrong = if !names.contains(&turn.tool.as_str()) {
        turn.tool = short(&turn.tool, 60);
        Some(format!("Use one of your tools: {}.", names.join(", ")))
    } else if turn.tool == "finish" {
        missing(&turn.args["answer"], &shape)
    } else {
        None
    };
    let did = if let Some(why) = wrong {
        turn.result = json!({ "error": why });
        turn.done = true;
        Did::Go
    } else if turn.tool == "finish" {
        let answer = turn.args["answer"].clone();
        let turns = log.len() + 1;
        turn.done = true;
        next(if shape.is_empty() {
            json!({ "text": text_of(&answer).trim(), "turns": turns })
        } else {
            json!({ "data": answer, "turns": turns })
        })
    } else if same + 1 >= MAX_SAME {
        failed(format!(
            "It went round in circles: the same {} {MAX_SAME} times.",
            turn.tool
        ))
    } else {
        Did::Go
    };
    log.push(turn);
    Made {
        tokens,
        ..made(did, log)
    }
}

/// What an answer lacks of the fields that were asked for.
fn missing(answer: &Value, shape: &Map<String, Value>) -> Option<String> {
    if shape.is_empty() {
        return text_of(answer)
            .trim()
            .is_empty()
            .then(|| "The answer is empty.".into());
    }
    let gone: Vec<&str> = shape
        .keys()
        .filter(|k| answer.get(k.as_str()).is_none())
        .map(String::as_str)
        .collect();
    (!gone.is_empty()).then(|| format!("The answer lacks: {}.", gone.join(", ")))
}

async fn act(c: &Ctx<'_>, turn: &mut Turn) -> Did {
    let did = match turn.tool.as_str() {
        "change_record" => change(c, turn).await,
        "read_records" => read_records(c, turn).await,
        "read_web" => read_web(c, turn).await,
        "tell_team" => tell_team(c, turn).await,
        "send_message" => message(c, turn).await,
        "ask_person" => Ok(ask_person(c, turn)),
        other => Err(format!("There is no tool \"{other}\".")),
    };
    // What went wrong is told to the AI, which may find another way.
    let result = match did {
        Ok(Doing::Wait(did)) => return did,
        Ok(Doing::Done(result)) => result,
        Err(why) => json!({ "error": why }),
    };
    turn.result = said(&result);
    turn.done = true;
    Did::Go
}

enum Doing {
    Done(Value),
    Wait(Did),
}

fn yes_or_no(c: &Ctx<'_>, title: String, message: String) -> Doing {
    let mut asked = c.ask("allow", title, message, steps::allow_or_refuse());
    // The people the step names answer the AI's questions; only owners and admins allow a change.
    asked.approvers.clear();
    Doing::Wait(steps::wait_for(asked, "allow", Value::Null))
}

fn why(turn: &Turn) -> String {
    format!("The AI's reason: {}", turn.why)
}

async fn change(c: &Ctx<'_>, turn: &Turn) -> Result<Doing, String> {
    let a = &turn.args;
    let (portal, module) = (word(a, "portal"), word(a, "module"));
    let (action, record) = (word(a, "action"), word(a, "record"));
    let target = format!("{portal}.{module}");
    if !list(c, "records").contains(&target)
        || portal == "workflows"
        || closed(&c.settings.blocked, &portal, &module)
    {
        return Err(format!("You may not change {target}."));
    }
    if !["create", "update", "delete"].contains(&action.as_str()) {
        return Err("The action is create, update or delete.".into());
    }
    if action != "create" && record.is_empty() {
        return Err(format!("To {action} a record, give its id."));
    }
    let values: Map<String, Value> = a["values"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), known::fit(&portal, &module, k, v.clone())))
        .collect();
    if values.is_empty() && action != "delete" {
        return Err("Say which values to set.".into());
    }
    let record = (action != "create").then_some(record);
    let change = steps::Change {
        portal,
        module,
        action,
        record,
        search: String::new(),
        values,
    };
    if c.run.test {
        return Ok(Doing::Done(
            json!({ "test": true, "record": change.record, "after": change.values }),
        ));
    }
    if c.settings.ask_first.contains(&change.portal) && !c.step.allowed && !trust::trusted(c).await
    {
        let message = format!("{}\n\n{}", change.lines(), why(turn));
        return Ok(yes_or_no(c, change.question(), message));
    }
    let title = format!("{}: {}", c.run.name, c.step.title);
    let id = action_id(c.step);
    let event = format!("{id}-{}", c.step.attempt);
    Ok(Doing::Wait(steps::send_change(
        c, &change, &title, &id, &event,
    )))
}

/// Looks at one record or a few of a portal the step may read. The portal answers for the person the run acts for, so
/// they see what that person sees.
async fn read_records(c: &Ctx<'_>, turn: &Turn) -> Result<Doing, String> {
    let a = &turn.args;
    let (portal, module, record) = (word(a, "portal"), word(a, "module"), word(a, "record"));
    let target = format!("{portal}.{module}");
    if !list(c, "reads").contains(&target)
        || portal == "workflows"
        || closed(&c.settings.blocked, &portal, &module)
    {
        return Err(format!("You may not read {target}."));
    }
    let (action, search) = if record.is_empty() {
        ("find", word(a, "search"))
    } else {
        ("get", String::new())
    };
    let values: Map<String, Value> = a["filters"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let look = steps::Change {
        portal,
        module,
        action: action.into(),
        record: (!record.is_empty()).then_some(record),
        search,
        values,
    };
    if c.run.test {
        return Ok(Doing::Done(json!({ "test": true, "action": look.action })));
    }
    let title = format!("{}: {}", c.run.name, c.step.title);
    let id = action_id(c.step);
    let event = format!("{id}-{}", c.step.attempt);
    Ok(Doing::Wait(steps::send_change(
        c, &look, &title, &id, &event,
    )))
}

async fn read_web(c: &Ctx<'_>, turn: &Turn) -> Result<Doing, String> {
    let url = word(&turn.args, "url");
    let sites = list(c, "sites");
    crate::net::address(&url, &sites)
        .map_err(|_| format!("You may only read: {}.", sites.join(", ")))?;
    let request = Request {
        method: "GET".into(),
        url,
        timeout: 20,
        ..Request::default()
    };
    let answer = c.net.call(&request, &c.settings.allowed_hosts).await?;
    Ok(Doing::Done(json!({ "body": answer["body"] })))
}

async fn tell_team(c: &Ctx<'_>, turn: &Turn) -> Result<Doing, String> {
    let a = &turn.args;
    let to = match word(a, "to").to_lowercase() {
        t if t.is_empty() => steps::owner(c).await,
        t => t,
    };
    steps::colleague(c, &to).await.map_err(|(why, _)| why)?;
    let m = Message {
        channel: "email".into(),
        to: to.clone(),
        subject: word(a, "subject"),
        body: word(a, "message"),
        template: String::new(),
    };
    if m.subject.is_empty() || m.body.is_empty() {
        return Err("Write a subject and a message.".into());
    }
    send(c, &m).await
}

/// Sends a message without waiting for it; a pass that was cut off does not send it twice.
async fn send(c: &Ctx<'_>, m: &Message) -> Result<Doing, String> {
    if !c.run.test {
        let source = format!("workflows.steps:{}", action_id(c.step));
        steps::queue(c.records, c.run, &source, m)
            .await
            .map_err(|e| e.message)?;
    }
    Ok(Doing::Done(
        json!({ "to": m.to, "status": if c.run.test { "not sent: a test" } else { "queued" } }),
    ))
}

async fn message(c: &Ctx<'_>, turn: &Turn) -> Result<Doing, String> {
    let a = &turn.args;
    let m = Message {
        channel: word(a, "channel"),
        to: word(a, "to"),
        subject: word(a, "subject"),
        body: word(a, "message"),
        template: String::new(),
    };
    if !["email", "sms", "whatsapp"].contains(&m.channel.as_str()) {
        return Err("The channel is email, sms or whatsapp.".into());
    }
    if let Some(why) = steps::bad_address(&m) {
        return Err(why);
    }
    if m.body.is_empty() {
        return Err("Write a message.".into());
    }
    // What AI writes to people outside is read by a person first, unless this step is trusted.
    if !c.run.test && !c.step.allowed && !trust::trusted(c).await {
        let title = format!("Send this {} to {}?", m.channel, m.to);
        let text = [m.subject.as_str(), m.body.as_str(), &why(turn)]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        return Ok(yes_or_no(c, title, text));
    }
    send(c, &m).await
}

fn ask_person(c: &Ctx<'_>, turn: &Turn) -> Doing {
    let a = &turn.args;
    let question = word(a, "question");
    let mut options: Vec<Answer> = a["answers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| short(text_of(v).trim(), 80))
        .filter(|l| !l.is_empty())
        .take(6)
        .enumerate()
        .map(|(n, label)| Answer {
            key: format!("answer_{}", n + 1),
            label,
        })
        .collect();
    if options.is_empty() {
        options = [("yes", "Yes"), ("no", "No")]
            .map(|(key, label)| Answer {
                key: key.into(),
                label: label.into(),
            })
            .to_vec();
    }
    if c.run.test {
        return Doing::Done(json!({ "test": true, "answer": options[0].label }));
    }
    let message = format!("{}\n\n{}", word(a, "details"), why(turn));
    let asked = c.ask("approval", question, message.trim().to_owned(), options);
    Doing::Wait(steps::wait_for(asked, "approval", Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(tool: &str, result: Value) -> Turn {
        Turn {
            tool: tool.into(),
            result,
            done: true,
            ..Turn::default()
        }
    }

    #[test]
    fn tells_the_newest_results_in_full() {
        let long = json!("x".repeat(MAX_RESULT - 2));
        let log: Vec<Turn> = (0..8).map(|_| turn("read_web", long.clone())).collect();
        let text = told(&log);
        assert!(text.len() < MAX_TOLD + 2 * MAX_RESULT, "{}", text.len());
        assert!(text.starts_with("Turn 1:") && text.ends_with(&long.to_string()));
        assert!(said(&json!("y".repeat(MAX_RESULT * 2))).to_string().len() < MAX_RESULT + 10);
    }

    #[test]
    fn misses_what_was_asked_for() {
        let shape = Map::from_iter([("city".to_owned(), json!("where"))]);
        assert_eq!(missing(&json!({ "city": null }), &shape), None);
        assert!(missing(&json!("Pune"), &shape).unwrap().contains("city"));
        assert!(missing(&json!(" "), &Map::new()).is_some());
        assert_eq!(missing(&json!("Pune"), &Map::new()), None);
    }

    #[test]
    fn only_the_portal_that_was_asked_answers() {
        let mut step = Step {
            log: vec![Turn {
                tool: "change_record".into(),
                args: json!({ "portal": "crm", "module": "leads" }),
                ..Turn::default()
            }],
            ..Step::default()
        };
        record_answered(&mut step, "hr", &json!({ "status": "done" }));
        assert!(!step.log[0].done && step.status.is_empty());
        record_answered(&mut step, "crm", &json!({ "status": "failed" }));
        assert_eq!(step.log[0].result["error"], "The portal refused it.");
        assert!(step.touched.is_empty() && changes(&step).is_empty());
    }
}
