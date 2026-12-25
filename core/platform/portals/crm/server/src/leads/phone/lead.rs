//! The leads and one lead's page: its numbers and buttons, its details, notes, reminders, calls and emails, and
//! meetings.

use super::meeting::state_badge;
use super::{Form, Page, choices, go, goto, joined, list, s, stage_tone};
use crate::leads::{comms, detail, meetings, notes, reminders};
use crate::store;
use dashapp_sdui::ui::{
    self, badge, banner, button, card, column, empty, filter, key_values, row, search, tabs, text,
    timeline,
};
use dashapp_sdui::{Action, Condition, Node, Screen, signal, tone};
use portal_engine::clock::Times;
use portal_engine::error::ApiResult;
use portal_engine::money::money;
use serde_json::{Value, json};

/// What the leads page can be narrowed to besides a stage and a priority.
const SHOWN: [(&str, &str); 3] = [
    ("mine", "Assigned to me"),
    ("late", "Follow-up is due"),
    ("free", "Assigned to nobody"),
];

/// The signals the list of leads is read with.
const LISTED: [&str; 9] = [
    "q", "stage", "priority", "show", "type", "source", "owner", "score", "added",
];
pub const QUALITY: [(&str, &str); 4] = [
    ("70", "70 and more"),
    ("49", "49 and more"),
    ("low", "Less than 49"),
    ("none", "No score yet"),
];
pub const ADDED: [(&str, &str); 3] = [("1", "Today"), ("7", "In 7 days"), ("30", "In 30 days")];

const TABS: [(&str, &str); 6] = [
    ("details", "Details"),
    ("notes", "Notes"),
    ("reminders", "Reminders"),
    ("calls", "Calls"),
    ("meetings", "Meetings"),
    ("more", "More"),
];

fn pairs(of: &[(String, String)]) -> Vec<(&str, &str)> {
    of.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect()
}

/// The digits a WhatsApp link takes: a ten-digit number is an Indian one, as everywhere in the CRM.
pub fn whatsapp_number(raw: &str) -> String {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    match digits.len() {
        10 => format!("91{digits}"),
        11 if digits.starts_with('0') => format!("91{}", &digits[1..]),
        _ => digits,
    }
}

/// Calls the number and opens the form that asks how it went, which is there when the person comes back to the app.
pub fn call_steps(lead: &str, number: &str) -> Vec<Action> {
    let mut steps = vec![Action::OpenUrl {
        url: format!("tel:{}", dialled(number)),
    }];
    if !lead.is_empty() {
        steps.push(Action::navigate(format!("lead/{lead}/call")));
    }
    steps
}

pub fn call_button(lead: &str, number: &str) -> Node {
    button("Call", "secondary", call_steps(lead, number))
}

fn dialled(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_digit() || *c == '+')
        .collect()
}

pub fn open_url(label: &str, url: String) -> Node {
    button(label, "secondary", vec![Action::OpenUrl { url }])
}

impl Page<'_> {
    pub async fn leads(&self) -> ApiResult<Screen> {
        let stages: Vec<(String, String)> = store::pipelines_of(&self.records.db, self.org)
            .await?
            .merged()
            .into_iter()
            .map(|s| (s.key, s.name))
            .collect();
        let priorities = self.records.choices(self.org, "leads", "priority");
        let types = self.records.choices(self.org, "leads", "leadType");
        let sources = self.records.choices(self.org, "leads", "leadSource");
        let team: Vec<(String, String)> = self.team().await?.into_iter().skip(1).collect();
        let params: serde_json::Map<String, Value> = LISTED
            .iter()
            .map(|k| ((*k).to_owned(), json!(signal(k))))
            .collect();
        let filters = [
            filter("show", "Show", &SHOWN),
            filter("stage", "Stage", &pairs(&stages)),
            filter("priority", "Priority", &pairs(&priorities)),
            filter("type", "Lead type", &pairs(&types)),
            filter("source", "Source", &pairs(&sources)),
            filter("owner", "Assigned to", &pairs(&team)),
            filter("score", "Quality", &QUALITY),
            filter("added", "Added", &ADDED),
        ];
        let list = ui::list(
            "leads",
            &self.api("phone/lists/leads"),
            params.into(),
            "No lead matches",
            &[],
        )
        .set("search", search("q", "Name, phone, email or city"))
        .set("filters", filters);
        let root = column([
            row([
                button("New lead", "primary", vec![Action::navigate("lead-new")]),
                go("Change many", "leads-many".into()),
                go("Import", "leads-import".into()),
            ])
            .set("wrap", true),
            list,
        ]);
        let screen = Screen::new("crm-leads", "Leads", root);
        Ok(LISTED.iter().fold(screen, |at, k| at.state(k, "")))
    }

    pub async fn lead(&self, id: &str) -> ApiResult<Screen> {
        let of_lead = reminders::Filter {
            lead: Some(id.to_owned()),
            ..Default::default()
        };
        let of_comms = comms::Filter {
            lead: id.to_owned(),
            ..Default::default()
        };
        let v = detail::view(self.records, self.org, id).await?;
        let (logs, todo, calls, meets) = futures::try_join!(
            notes::list(self.records, self.org, id, &self.who),
            reminders::list(self.records, self.org, &of_lead),
            comms::list(self.records, self.org, &of_comms),
            meetings::of_lead(self.records, self.org, id),
        )?;
        let logs: Vec<&Value> = list(&logs, "logs")
            .iter()
            .filter(|n| n["deleted"] != true)
            .collect();
        let (todo, calls, meets) = (
            list(&todo, "items"),
            list(&calls, "items"),
            list(&meets, "items"),
        );
        let times = self
            .clock
            .read(
                logs.iter()
                    .map(|n| s(n, "createdAt"))
                    .chain(todo.iter().map(|r| s(r, "dueAt")))
                    .chain(calls.iter().map(|c| s(c, "createdAt")))
                    .chain(meets.iter().map(|m| s(m, "scheduledAt"))),
            )
            .await?;
        let now = self.clock.now().await?;
        let values = &v["lead"]["values"];
        let mut stage = Form::new("stage");
        let mut parts = self.lead_head(id, &v);
        if let Some(move_on) = self.stage_card(id, &v, &mut stage) {
            parts.push(move_on);
        }
        parts.push(tabs("tab", &TABS));
        let tab =
            |name: &str, nodes: Vec<Node>| column(nodes).visible_when(Condition::eq("tab", name));
        parts.push(tab("details", self.details(&v, &now[..10])));
        parts.push(tab("notes", self.lead_notes(id, &logs, &times)));
        let mut due = vec![go("New reminder", format!("reminder-new/{id}"))];
        due.push(if todo.is_empty() {
            empty("No reminder", "Add one for your next step.")
        } else {
            let lines = todo.iter().map(|r| self.line(r, &times, &now[..10], true));
            card(None, [timeline(lines)])
        });
        parts.push(tab("reminders", due));
        parts.push(tab("calls", Self::lead_calls(id, calls, &times)));
        parts.push(tab("meetings", self.lead_meetings(id, meets, &times)));
        parts.push(tab("more", Self::lead_more(id)));
        Ok(stage
            .on(Screen::new("crm-lead", s(values, "name"), column(parts)))
            .state("tab", "details")
            .form("done", &[])
            .form("ask", &[]))
    }

    /// Who it is, where they are in the pipeline, and the buttons to reach them.
    fn lead_head(&self, id: &str, v: &Value) -> Vec<Node> {
        let values = &v["lead"]["values"];
        let at = list(v, "stages")
            .iter()
            .find(|x| s(x, "key") == s(values, "pipelineStage"));
        let mut badges = vec![];
        if let Some(x) = at {
            badges.push(badge(s(x, "name"), stage_tone(s(x, "tone"))));
        }
        let priority = s(values, "priority");
        if !priority.is_empty() {
            let colour = if priority == "high" {
                tone::WARNING
            } else {
                tone::NEUTRAL
            };
            badges.push(badge(
                format!("{} priority", s(&v["labels"], "priority")),
                colour,
            ));
        }
        if let Some(score) = v["quality"]["score"].as_f64() {
            badges.push(badge(format!("Score {score:.0}"), tone::NEUTRAL));
        }
        let under = joined([s(values, "company"), s(values, "city")]);
        let mut parts = vec![text(s(values, "name"), "title")];
        if !under.is_empty() {
            parts.push(text(under, "caption"));
        }
        parts.push(row(badges).set("wrap", true));
        if values["doNotContact"] == true {
            parts.push(banner(
                "This lead asked not to be contacted.",
                tone::WARNING,
            ));
        } else {
            let first = &v["contacts"][0];
            let phone = s(first, "phone");
            let whatsapp = if s(first, "whatsapp").is_empty() {
                phone
            } else {
                s(first, "whatsapp")
            };
            let mut reach = vec![];
            if !phone.is_empty() {
                reach.push(call_button(id, phone));
            }
            if !whatsapp.is_empty() {
                let to = whatsapp_number(whatsapp);
                reach.push(open_url("WhatsApp", format!("https://wa.me/{to}")));
            }
            if list(v, "contacts")
                .iter()
                .any(|c| !s(c, "email").is_empty())
            {
                reach.push(go("Email", format!("lead/{id}/email")));
            }
            if !phone.is_empty() {
                reach.push(go("Log a call", format!("lead/{id}/call")));
            }
            if !reach.is_empty() {
                parts.push(row(reach).set("wrap", true));
            }
        }
        parts.push(go("Edit lead", format!("lead/{id}/edit")));
        parts
    }

    /// Moving the lead on; None at the end of its pipeline.
    fn stage_card(&self, id: &str, v: &Value, f: &mut Form) -> Option<Node> {
        let now = s(&v["lead"]["values"], "pipelineStage");
        let next: Vec<&Value> = list(v, "stages")
            .iter()
            .filter(|x| x["allowed"] == true && s(x, "key") != now)
            .collect();
        let first = next.first()?;
        let options: Vec<(String, String)> = next
            .iter()
            .map(|x| (s(x, "key").to_owned(), s(x, "name").to_owned()))
            .collect();
        let lost: Vec<&str> = next
            .iter()
            .filter(|x| s(x, "outcome") == "lost")
            .map(|x| s(x, "key"))
            .collect();
        f.pick("stage", "Move to", &options, s(first, "key"))
            .but(|n| n.set("field", "pipelineStage"));
        let reasons = self.records.choices(self.org, "leads", "lostReason");
        if !lost.is_empty() && !reasons.is_empty() {
            let reasons: Vec<(String, String)> = super::blank("No reason")
                .into_iter()
                .chain(reasons)
                .collect();
            f.pick("lostReason", "Why it was lost", &reasons, "")
                .but(|n| n.visible_when(super::one_of("stage.stage", &lost)));
        }
        f.fixed("version", v["lead"]["version"].clone());
        let send = f.send(
            "POST",
            self.api(&format!("leads/{id}/status")),
            vec![Action::toast("Lead moved", tone::SUCCESS), Action::Reload],
        );
        Some(card(Some("Pipeline"), f.with_button("Move", send)))
    }

    fn details(&self, v: &Value, today: &str) -> Vec<Node> {
        let (values, labels) = (&v["lead"]["values"], &v["labels"]);
        let mut facts: Vec<(&str, String)> = vec![
            ("Lead type", s(labels, "leadType").into()),
            ("Category", s(values, "category").into()),
            ("Assigned to", s(&v["assignee"], "name").into()),
        ];
        let next = s(values, "nextFollowUp");
        if !next.is_empty() {
            let day = portal_engine::calendar::day_label(next);
            facts.push((
                "Next follow-up",
                if next < today {
                    format!("{day} (late)")
                } else {
                    day
                },
            ));
        }
        if let Some(n) = values["value"].as_f64() {
            facts.push(("Expected value", money(n, "INR")));
        }
        let tags: Vec<&str> = list(values, "tags")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        facts.extend([
            ("Source", s(labels, "leadSource").into()),
            ("Area", joined([s(values, "area"), s(values, "city")])),
            ("Website", s(values, "website").into()),
            ("Tags", tags.join(", ")),
            ("Lost because", s(labels, "lostReason").into()),
        ]);
        let mut facts: Vec<(String, String)> =
            facts.into_iter().map(|(l, x)| (l.to_owned(), x)).collect();
        facts.extend(list(v, "fields").iter().map(|f| {
            let said = match &v["customValues"][s(f, "key")] {
                Value::Null => String::new(),
                Value::Bool(b) => if *b { "Yes" } else { "No" }.to_owned(),
                Value::String(x) => label_of(f, x),
                Value::Array(a) => a
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|x| label_of(f, x))
                    .collect::<Vec<_>>()
                    .join(", "),
                other => other.to_string(),
            };
            (s(f, "label").to_owned(), said)
        }));
        facts.retain(|(_, x)| !x.is_empty());
        let mut parts = vec![key_values(facts)];
        if !s(values, "notes").is_empty() {
            parts.push(card(Some("About"), [text(s(values, "notes"), "body")]));
        }
        let contacts = list(v, "contacts").iter().filter_map(|c| {
            let who = joined([s(c, "name"), s(c, "role")]);
            let how = joined([s(c, "phone"), s(c, "email")]);
            (!who.is_empty() || !how.is_empty())
                .then(|| column([text(who, "label"), text(how, "caption")]).set("gap", 2))
        });
        let contacts: Vec<Node> = contacts.collect();
        if !contacts.is_empty() {
            parts.push(card(Some("Contacts"), contacts));
        }
        parts
    }

    fn lead_notes(&self, id: &str, logs: &[&Value], times: &Times) -> Vec<Node> {
        let mut parts = vec![go("New note", format!("lead/{id}/note"))];
        if logs.is_empty() {
            parts.push(empty("No note yet", "Write down what you talked about."));
        }
        parts.extend(logs.iter().map(|n| {
            let title = Some(s(n, "summary")).filter(|t| !t.is_empty());
            let by = joined([s(n, "createdBy"), &times.label(s(n, "createdAt"))]);
            let mut lines = vec![text(s(n, "bodyText"), "body"), text(by, "caption")];
            if n["canChange"] == true {
                lines.push(goto("Change", format!("lead/{id}/note/{}", s(n, "id"))));
            }
            card(title, lines)
        }));
        parts
    }

    fn lead_calls(id: &str, calls: &[Value], times: &Times) -> Vec<Node> {
        let mut parts = vec![go("Log a call", format!("lead/{id}/call"))];
        if calls.is_empty() {
            parts.push(empty(
                "No call or email yet",
                "Calls and emails to this lead show here.",
            ));
            return parts;
        }
        let lines = calls.iter().map(|c| {
            let call = s(c, "type") == "CALL";
            let way = match (call, s(c, "direction")) {
                (true, "INBOUND") => "Call from",
                (true, _) => "Call to",
                (false, "INBOUND") => "Email from",
                (false, _) => "Email to",
            };
            let who = if s(c, "contactName").is_empty() {
                s(c, "contactValue")
            } else {
                s(c, "contactName")
            };
            let status = s(c, "status").replace('_', " ").to_lowercase();
            let about = if call { s(c, "body") } else { s(c, "subject") };
            let colour = match s(c, "status") {
                "FAILED" | "NO_ANSWER" | "BUSY" => tone::ERROR,
                "QUEUED" => tone::NEUTRAL,
                _ => tone::SUCCESS,
            };
            json!({
                "title": format!("{way} {who}"), "tone": colour,
                "subtitle": joined([times.label(s(c, "createdAt")).as_str(), &status, about]),
            })
        });
        parts.push(card(None, [timeline(lines)]));
        parts
    }

    fn lead_meetings(&self, id: &str, meets: &[Value], times: &Times) -> Vec<Node> {
        let mut parts = vec![go("Send note taker", format!("meeting-new/{id}"))];
        if meets.is_empty() {
            parts.push(empty(
                "No meeting yet",
                "Send the note taker to a Google Meet call with this lead.",
            ));
        }
        parts.extend(meets.iter().map(|m| {
            let mut lines = vec![row([state_badge(m)])];
            let when = times.label(s(m, "scheduledAt"));
            if !when.is_empty() {
                lines.push(text(when, "caption"));
            }
            if !s(m, "error").is_empty() {
                lines.push(text(s(m, "error"), "caption"));
            }
            if s(m, "kind") == "meeting" {
                lines.push(go("Open", format!("meeting/{}", s(m, "id"))));
            } else if s(m, "status") == "failed" || m["stale"] == true {
                let gone = Action::send(
                    "DELETE",
                    self.api(&format!("meeting-requests/{}", s(m, "id"))),
                    json!({}),
                    "ask",
                    vec![Action::Reload],
                );
                lines.push(button("Dismiss", "text", vec![gone]));
            }
            card(Some(s(m, "title")), lines)
        }));
        parts
    }
}

/// The name a dynamic field's choice goes by.
fn label_of(field: &Value, picked: &str) -> String {
    choices(&field["options"])
        .into_iter()
        .find(|(v, _)| v == picked)
        .map_or_else(|| picked.to_owned(), |(_, l)| l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_fit_the_links_that_open_with_them() {
        for (raw, wa) in [
            ("98765 43210", "919876543210"),
            ("098765 43210", "919876543210"),
            ("+91 98765-43210", "919876543210"),
            ("+1 415 555 0100", "14155550100"),
        ] {
            assert_eq!(whatsapp_number(raw), wa);
        }
        assert_eq!(dialled("+91 98765-43210"), "+919876543210");
    }
}
