//! Finds everything wrong with a drawing: missing values, connections from exits that are gone, steps that read
//! something that cannot have happened yet, circles, and portals the organization keeps closed to workflows.

use crate::drawing::{Drawing, Issue, Node, Shape, issue};
use crate::kinds::{self, FieldDef};
use crate::values::{self, OPERATORS, Rule};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

pub const MAX_NODES: usize = 100;
pub const MAX_BYTES: usize = 300_000;
pub const INPUT_KINDS: [&str; 7] = [
    "text", "longtext", "number", "boolean", "date", "email", "select",
];
/// Exits every kind may have, so a choice cannot take their names.
const TAKEN: [&str; 7] = [
    "next", "error", "unsure", "expired", "other", "done", "each",
];
/// What a reference may start with.
const ROOTS: [&str; 11] = [
    "input", "event", "steps", "vars", "item", "index", "loops", "now", "today", "run", "workflow",
];

fn warning(node: &str, message: impl Into<String>) -> Issue {
    Issue {
        level: "warning",
        ..issue(node, message)
    }
}

fn good_key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 60
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn text(v: &Value) -> String {
    values::text_of(v).trim().to_owned()
}

/// What cannot be saved at all: the rest may wait until it goes live.
pub fn malformed(d: &Drawing) -> Option<String> {
    if d.nodes.len() > MAX_NODES {
        return Some(format!("A workflow has at most {MAX_NODES} steps."));
    }
    if serde_json::to_string(d).map_or(0, |t| t.len()) > MAX_BYTES {
        return Some("This workflow holds too much text.".into());
    }
    let mut ids = BTreeSet::new();
    for n in &d.nodes {
        if !good_key(&n.id) {
            return Some(format!(
                "The step id \"{}\" may hold only letters, numbers, - and _.",
                n.id
            ));
        }
        if !ids.insert(&n.id) {
            return Some(format!("Two steps have the id \"{}\".", n.id));
        }
        if kinds::kind(&n.kind).is_none() {
            return Some(format!("There is no step of the kind \"{}\".", n.kind));
        }
    }
    (d.nodes.iter().filter(|n| n.kind == "start").count() != 1)
        .then(|| "A workflow has exactly one Start.".into())
}

fn rule_problem(r: &Rule) -> Option<String> {
    if r.left.trim().is_empty() {
        return Some("A rule does not say what to compare.".into());
    }
    (!OPERATORS.contains(&r.op.as_str())).then(|| format!("\"{}\" is not a way to compare.", r.op))
}

/// The rules written in a config value.
pub fn rules_of(v: &Value) -> Vec<Rule> {
    serde_json::from_value(v.clone()).unwrap_or_default()
}

fn options_problem(f: &FieldDef, rows: &[Value]) -> Option<String> {
    let label = &f.label;
    let least = f.min.unwrap_or(0.0);
    if f64::from(u32::try_from(rows.len()).unwrap_or(u32::MAX)) < least {
        return Some(format!("\"{label}\" needs at least {least}."));
    }
    let mut seen = BTreeSet::new();
    rows.iter().find_map(|r| {
        let key = text(&r["key"]);
        if !good_key(&key) {
            Some(format!(
                "\"{label}\": \"{key}\" may hold only letters, numbers, - and _."
            ))
        } else if TAKEN.contains(&key.as_str()) {
            Some(format!("\"{label}\": \"{key}\" is taken. Use another key."))
        } else {
            (!seen.insert(key.clone())).then(|| format!("\"{label}\" has \"{key}\" twice."))
        }
    })
}

fn field_problem(f: &FieldDef, v: &Value) -> Option<String> {
    let label = &f.label;
    if values::is_empty(v) {
        return f.required.then(|| format!("\"{label}\" is missing."));
    }
    let rows = || v.as_array().map(Vec::as_slice);
    let not_a_list = || format!("\"{label}\" must be a list.");
    match f.kind.as_str() {
        "number" => match v.as_f64() {
            None => Some(format!("\"{label}\" must be a number.")),
            Some(n) => (f.min.is_some_and(|m| n < m) || f.max.is_some_and(|m| n > m)).then(|| {
                format!(
                    "\"{label}\" must be between {} and {}.",
                    f.min.unwrap_or(0.0),
                    f.max.unwrap_or(f64::MAX)
                )
            }),
        },
        "boolean" => (!v.is_boolean()).then(|| format!("\"{label}\" must be yes or no.")),
        "select" => (!f
            .options
            .iter()
            .any(|o| Some(o.value.as_str()) == v.as_str()))
        .then(|| format!("\"{label}\" is not one of its choices.")),
        "list" => rows().is_none().then(not_a_list),
        "rules" => rules_of(v).iter().find_map(rule_problem),
        "pairs" => rows().map_or_else(
            || Some(not_a_list()),
            |rows| {
                rows.iter()
                    .any(|r| text(&r["key"]).is_empty())
                    .then(|| format!("\"{label}\" has a row without a name."))
            },
        ),
        "options" => rows().map_or_else(|| Some(not_a_list()), |rows| options_problem(f, rows)),
        _ => None,
    }
}

/// Every text inside a value.
fn texts(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| texts(x, out)),
        Value::Object(o) => o.values().for_each(|x| texts(x, out)),
        _ => {}
    }
}

/// Every step that can run before `id`.
fn before(d: &Drawing, id: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut todo = vec![id.to_owned()];
    while let Some(next) = todo.pop() {
        for e in d.entering(&next) {
            if seen.insert(e.from.clone()) {
                todo.push(e.from.clone());
            }
        }
    }
    seen
}

/// The references of a step to things that do not exist, or that cannot have happened yet.
fn reference_problems(d: &Drawing, n: &Node) -> BTreeSet<String> {
    let mut all = Vec::new();
    texts(&Value::Object(n.config.clone()), &mut all);
    let earlier = before(d, &n.id);
    all.iter()
        .flat_map(|t| values::references(t))
        .filter_map(|r| {
            let path = r.split('|').next().unwrap_or_default();
            let mut parts = path
                .split(['.', '[', ']'])
                .map(str::trim)
                .filter(|p| !p.is_empty());
            let root = parts.next().unwrap_or_default();
            let name = parts.next().unwrap_or_default();
            if !ROOTS.contains(&root) {
                Some(format!("\"{{{{{r}}}}}\" starts with nothing known."))
            } else if root == "input" && !name.is_empty() && !d.inputs.iter().any(|i| i.key == name)
            {
                Some(format!(
                    "It reads the input \"{name}\", which the workflow does not ask for."
                ))
            } else if root == "steps" && d.node(name).is_none() {
                Some(format!(
                    "It reads the step \"{name}\", which does not exist."
                ))
            } else if root == "steps" && !earlier.contains(name) {
                Some(format!(
                    "It reads the step \"{name}\", which does not run before it."
                ))
            } else {
                None
            }
        })
        .collect()
}

/// Is the portal, or this module of it, closed to workflows?
pub fn closed(blocked: &[String], portal: &str, module: &str) -> bool {
    blocked
        .iter()
        .any(|b| b == portal || *b == format!("{portal}.{module}"))
}

fn record_problems(config: &Map<String, Value>, blocked: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let of = |key: &str| text(config.get(key).unwrap_or(&Value::Null));
    let (portal, module) = (of("portal"), of("module"));
    if portal == "workflows" {
        out.push("A workflow cannot change the Workflows portal.".to_owned());
    }
    if closed(blocked, &portal, &module) {
        out.push(format!(
            "Settings do not let workflows change {portal} {module}."
        ));
    }
    let action = of("action");
    if action != "create" && of("record").is_empty() {
        out.push(format!(
            "A step that does \"{action}\" needs the record's id."
        ));
    }
    if action != "delete" && values::is_empty(config.get("values").unwrap_or(&Value::Null)) {
        out.push("\"Values\" is missing.".to_owned());
    }
    out
}

/// What is wrong with the records an agent may change.
fn scope_problems(lines: &Value, blocked: &[String]) -> Vec<String> {
    let portals = portal_engine::catalog::catalog().ids();
    let problem = |line: &str| {
        let (portal, module) = line.split_once('.').unwrap_or((line, ""));
        if portal == "workflows" {
            Some("A workflow cannot change the Workflows portal.".to_owned())
        } else if !good_key(module) || !portals.iter().any(|p| p == portal) {
            Some(format!(
                "\"{line}\" is not a portal.module such as crm.leads."
            ))
        } else {
            closed(blocked, portal, module)
                .then(|| format!("Settings do not let workflows change {portal} {module}."))
        }
    };
    lines
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| text(v).to_lowercase())
        .filter(|l| !l.is_empty())
        .filter_map(|l| problem(&l))
        .collect()
}

fn node_problems(d: &Drawing, n: &Node, blocked: &[String]) -> Vec<String> {
    let config = kinds::filled(&n.kind, &n.config);
    let mut out: Vec<String> = kinds::kind(&n.kind)
        .into_iter()
        .flat_map(kinds::KindDef::all_fields)
        .filter_map(|f| field_problem(f, &config[&f.key]))
        .collect();
    let exits = kinds::exits(&n.kind, &n.config);
    for e in d.out_of(&n.id) {
        if !exits.iter().any(|(key, _)| *key == e.exit) {
            out.push(format!(
                "A connection leaves by \"{}\", an exit it no longer has.",
                e.exit
            ));
        }
    }
    out.extend(reference_problems(d, n));
    match n.kind.as_str() {
        "loop" if !d.out_of(&n.id).any(|e| e.exit == "each") => {
            out.push("Connect a step to \"each item\".".into());
        }
        "change_record" => out.extend(record_problems(&config, blocked)),
        "agent" => {
            out.extend(scope_problems(&config["records"], blocked));
            out.extend(scope_problems(&config["reads"], blocked));
        }
        "ai_decide" if config["onError"] == "continue" => {
            out.push("Without a choice there is no way on. Use the error exit instead.".into());
        }
        "http" => {
            let url = text(&config["url"]);
            if !url.is_empty() && !url.starts_with("https://") && !url.starts_with("{{") {
                out.push("The address must start with https://.".into());
            }
        }
        _ => {}
    }
    out
}

/// Everything wrong with a drawing. `blocked` names portals or `portal.module`s the organization's workflows may not
/// change.
pub fn check(d: &Drawing, blocked: &[String]) -> Vec<Issue> {
    if let Some(m) = malformed(d) {
        return vec![issue("", m)];
    }
    let mut out = Vec::new();
    let shape = d.shape().unwrap_or_else(|problems| {
        out.extend(problems);
        Shape::default()
    });
    let known = !shape.order.is_empty();
    if shape.order.len() == 1 {
        out.push(issue("", "Nothing follows the start. Add a step."));
    }
    for n in &d.nodes {
        if known && !shape.owner.contains_key(&n.id) {
            out.push(warning(&n.id, "Nothing leads to it, so it never runs."));
        } else {
            out.extend(
                node_problems(d, n, blocked)
                    .into_iter()
                    .map(|p| issue(&n.id, p)),
            );
        }
    }
    out.extend(around(d).into_iter().map(|p| issue("", p)));
    out
}

/// The inputs, the starts and the limits.
fn around(d: &Drawing) -> Vec<String> {
    let mut out = Vec::new();
    let mut keys = BTreeSet::new();
    for i in &d.inputs {
        let key = &i.key;
        if !good_key(key) {
            out.push(format!(
                "The input key \"{key}\" may hold only letters, numbers, - and _."
            ));
        } else if !keys.insert(key) {
            out.push(format!("Two inputs have the key \"{key}\"."));
        }
        if !INPUT_KINDS.contains(&i.kind.as_str()) {
            out.push(format!("The input \"{key}\" has an unknown type."));
        }
        if i.kind == "select" && i.options.is_empty() {
            out.push(format!("The input \"{key}\" has no choices."));
        }
    }
    for e in &d.starts.events {
        if e.event.split('.').count() != 3 || e.event.split('.').any(str::is_empty) {
            out.push(format!(
                "\"{}\" is not an event (portal.module.action).",
                e.event
            ));
        } else if e.event.starts_with("workflows.") {
            out.push("A workflow cannot start on an event of the Workflows portal. Use \"Run a workflow\".".into());
        }
        if let Some(p) = e.rules.iter().find_map(rule_problem) {
            out.push(format!("{}: {p}", e.event));
        }
    }
    let l = &d.limits;
    if [l.max_steps, l.max_tokens, l.runs_per_day, l.at_once]
        .iter()
        .any(|n| *n < 0)
    {
        out.push("A limit cannot be below 0.".into());
    }
    out
}

/// Is there an error (not only warnings)?
pub fn blocks(issues: &[Issue]) -> bool {
    issues.iter().any(|i| i.level == "error")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::tests::draw;
    use serde_json::json;

    fn messages(d: &Drawing) -> String {
        check(d, &["hr".into(), "finance.payments".into()])
            .iter()
            .map(|i| format!("{}:{}", i.node, i.message))
            .collect::<Vec<_>>()
            .join("|")
    }

    fn set() -> Value {
        json!({ "values": [{ "key": "a", "value": "1" }] })
    }

    /// The problems of one step with this config, right after the start.
    fn one(kind: &str, config: Value) -> String {
        messages(&draw(&[("a", kind, config)], &["start>a"]))
    }

    #[test]
    fn a_sound_drawing_passes() {
        let d = draw(
            &[
                ("list", "set_values", set()),
                ("loop", "loop", json!({ "items": "{{vars.a}}" })),
                (
                    "body",
                    "notify",
                    json!({ "subject": "{{item.x}}", "message": "{{ steps.list.a }}" }),
                ),
                ("after", "set_values", set()),
            ],
            &[
                "start>list",
                "list>loop",
                "loop.each>body",
                "loop.done>after",
            ],
        );
        assert_eq!(messages(&d), "");
        assert!(!blocks(&check(&d, &[])));
    }

    #[test]
    fn finds_what_is_wrong_with_a_step() {
        let record = |portal: &str, module: &str, action: &str| json!({ "portal": portal, "module": module, "action": action, "values": [{ "key": "a", "value": "1" }] });
        let options = |keys: &[&str]| json!({ "value": "v", "options": keys.iter().map(|k| json!({ "key": k })).collect::<Vec<_>>() });
        for (kind, config, want) in [
            (
                "loop",
                json!({ "items": "x" }),
                "Connect a step to \"each item\"",
            ),
            ("set_values", json!({}), "\"Values\" is missing"),
            (
                "set_values",
                json!({ "values": [{ "value": "x" }] }),
                "row without a name",
            ),
            ("set_values", json!({ "values": "x" }), "must be a list"),
            ("merge", json!({ "wait": "zzz" }), "not one of its choices"),
            ("delay", json!({ "amount": 0 }), "between 1 and 1000"),
            ("delay", json!({ "amount": "x" }), "must be a number"),
            (
                "condition",
                json!({ "rules": [{ "left": "", "op": "equals" }] }),
                "what to compare",
            ),
            (
                "condition",
                json!({ "rules": [{ "left": "x", "op": "like" }] }),
                "not a way to compare",
            ),
            (
                "ai_decide",
                json!({ "question": "?", "options": [{ "key": "x" }] }),
                "at least 2",
            ),
            (
                "ai_decide",
                json!({ "question": "?", "options": [{ "key": "x" }, { "key": "y" }], "onError": "continue" }),
                "Use the error exit",
            ),
            (
                "switch",
                json!({ "value": "v", "options": "x" }),
                "must be a list",
            ),
            ("switch", options(&["x y"]), "may hold only"),
            ("switch", options(&["other"]), "is taken"),
            ("switch", options(&["x", "x"]), "twice"),
            (
                "notify",
                json!({ "to": "x", "subject": "s", "message": "m" }),
                "must be a list",
            ),
            (
                "loop",
                json!({ "items": "x", "keepGoing": "maybe" }),
                "yes or no",
            ),
            ("http", json!({ "url": "http://x.com" }), "https://"),
            (
                "change_record",
                record("hr", "leave", "create"),
                "do not let workflows change hr leave",
            ),
            (
                "change_record",
                record("finance", "payments", "create"),
                "change finance payments",
            ),
            (
                "change_record",
                record("crm", "leads", "update"),
                "needs the record's id",
            ),
            (
                "change_record",
                json!({ "portal": "crm", "module": "leads", "action": "delete" }),
                "\"delete\" needs the record's id",
            ),
            (
                "change_record",
                json!({ "portal": "crm", "module": "leads", "action": "create" }),
                "\"Values\" is missing",
            ),
            (
                "agent",
                json!({ "goal": "g", "reads": ["workflows.runs"] }),
                "cannot change the Workflows portal",
            ),
            (
                "change_record",
                record("workflows", "x", "create"),
                "cannot change the Workflows portal",
            ),
            (
                "notify",
                json!({ "subject": "{{input.q}}", "message": "m" }),
                "does not ask for",
            ),
            (
                "notify",
                json!({ "subject": "{{foo}}", "message": "m" }),
                "nothing known",
            ),
            (
                "notify",
                json!({ "subject": "{{steps.zz.x}}", "message": "m" }),
                "does not exist",
            ),
        ] {
            let got = one(kind, config);
            assert!(got.contains(want), "wanted {want:?}, got {got:?}");
        }
    }

    #[test]
    fn finds_what_is_wrong_with_the_connections() {
        let m = || json!({});
        for (d, want) in [
            (Drawing::default(), "exactly one Start"),
            (Drawing::blank(), "Nothing follows"),
            (
                draw(
                    &[("a", "merge", m()), ("b", "merge", m())],
                    &["start>a", "a>b", "b>a"],
                ),
                "circle",
            ),
            (
                draw(
                    &[
                        ("l", "loop", json!({ "items": "x" })),
                        ("b", "merge", m()),
                        ("c", "merge", m()),
                    ],
                    &["start>l", "l.each>b", "l.done>c", "b>c"],
                ),
                "inside and from outside",
            ),
            (
                draw(
                    &[("a", "merge", m()), ("b", "merge", m())],
                    &["start>a", "a.gone>b"],
                ),
                "no longer has",
            ),
            (
                draw(&[("a", "merge", m()), ("b", "merge", m())], &["start>a"]),
                "never runs",
            ),
            (
                draw(
                    &[
                        (
                            "a",
                            "notify",
                            json!({ "subject": "{{steps.b.x}}", "message": "m" }),
                        ),
                        ("b", "merge", m()),
                    ],
                    &["start>a", "a>b"],
                ),
                "does not run before it",
            ),
        ] {
            let got = messages(&d);
            assert!(got.contains(want), "wanted {want:?}, got {got:?}");
        }
    }

    #[test]
    fn checks_what_is_around_the_steps() {
        let mut d = draw(&[("a", "set_values", set())], &["start>a"]);
        d.inputs = serde_json::from_value(
            json!([{ "key": "a b", "kind": "text" }, { "key": "x", "kind": "colour" },
            { "key": "x", "kind": "select" }]),
        )
        .unwrap();
        d.starts.events = serde_json::from_value(
            json!([{ "event": "crm.leads" }, { "event": "workflows.runs.updated" },
            { "event": "crm.leads.created", "rules": [{ "left": "a", "op": "?" }] }]),
        )
        .unwrap();
        d.limits.at_once = -1;
        let got = messages(&d);
        for want in [
            "a b",
            "unknown type",
            "Two inputs",
            "no choices",
            "not an event",
            "cannot start on an event",
            "way to compare",
            "below 0",
        ] {
            assert!(got.contains(want), "{want}: {got}");
        }
    }

    #[test]
    fn refuses_what_cannot_be_saved() {
        let good = draw(&[("a", "merge", json!({}))], &["start>a"]);
        assert_eq!(malformed(&good), None);
        let with = |change: &dyn Fn(&mut Drawing)| {
            let mut d = good.clone();
            change(&mut d);
            malformed(&d).unwrap()
        };
        assert!(with(&|d| d.nodes[1].id = "a b".into()).contains("may hold only"));
        assert!(with(&|d| d.nodes[1].id = "start".into()).contains("Two steps"));
        assert!(with(&|d| d.nodes[1].kind = "magic".into()).contains("no step of the kind"));
        assert!(with(&|d| d.nodes[1].title = "y".repeat(MAX_BYTES)).contains("too much text"));
        assert!(with(&|d| d.nodes = vec![d.nodes[0].clone(); MAX_NODES + 1]).contains("at most"));
    }
}
