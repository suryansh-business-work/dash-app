//! A lead's meeting with its reviewed notes, what of them is kept on the lead, and sending a note taker.

use super::{Form, Page, choices, go, goto, joined, list, s, saved};
use crate::leads::{meetings, service};
use crate::rules::text as value;
use dashapp_sdui::ui::{badge, banner, button, card, column, row, text, text_field};
use dashapp_sdui::{Action, Node, Screen, signal, tone};
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use portal_engine::values::is_date;
use serde_json::{Value, json};

/// Where a meeting is.
pub fn state_badge(m: &Value) -> Node {
    let (word, colour) = match (s(m, "bucket"), s(m, "status")) {
        ("live", _) => ("Live", tone::SUCCESS),
        ("completed", _) if m["reviewed"] == true => ("Notes reviewed", tone::SUCCESS),
        ("completed", _) => ("Notes to review", tone::WARNING),
        ("failed", _) => ("Failed", tone::ERROR),
        (_, "waiting") => ("Asking the note taker", tone::NEUTRAL),
        _ => ("Upcoming", tone::INFO),
    };
    badge(word, colour)
}

impl Page<'_> {
    pub async fn meeting(&self, id: &str) -> ApiResult<Screen> {
        let m = meetings::get(self.records, self.org, id).await?;
        let times = self.clock.read([s(&m, "scheduledAt")]).await?;
        let lead = s(&m["lead"], "id");
        let mut parts = vec![
            text(s(&m, "title"), "title"),
            row([state_badge(&m)]),
            text(
                joined([times.label(s(&m, "scheduledAt")).as_str(), s(&m, "askedBy")]),
                "caption",
            ),
            goto(s(&m["lead"], "name"), format!("lead/{lead}")),
        ];
        if !s(&m, "error").is_empty() {
            parts.push(banner(s(&m, "error"), tone::ERROR));
        }
        if self.notetaker {
            parts.push(go(
                "Open in the note taker",
                format!("notetaker/meeting/{id}"),
            ));
        }
        let mut shown = Screen::new("crm-meeting", "Meeting", column([]));
        if m["hasNotes"] == true {
            parts.extend(self.kept_notes(&m));
            let now = self.clock.now().await?;
            shown = shown.form("keep", &[("day", add_days(&now[..10], 1).into())]);
        } else if s(&m, "bucket") == "completed" {
            parts.push(banner(
                "The notes show here once somebody has reviewed them in the note taker.",
                tone::INFO,
            ));
        }
        shown.root = column(parts);
        Ok(shown)
    }

    fn kept_notes(&self, m: &Value) -> Vec<Node> {
        let (n, kept) = (&m["notes"], &m["kept"]);
        let keep = |label: &str, body: Value, said: &str| {
            let to = format!("leads/{}/meetings/{}/keep", s(&m["lead"], "id"), s(m, "id"));
            let send = Action::send(
                "POST",
                self.api(&to),
                body,
                "keep",
                vec![Action::toast(said, tone::SUCCESS), Action::Reload],
            );
            button(label, "secondary", vec![send]).set("busy", "keep.busy")
        };
        let mut parts = vec![];
        if !s(n, "summary").is_empty() {
            parts.push(card(Some("Summary"), [text(s(n, "summary"), "body")]));
        }
        let items = list(n, "actionItems");
        if !items.is_empty() {
            let is_kept = |text: &str| {
                let same: Vec<&str> = text.split_whitespace().collect();
                let same = same.join(" ").to_lowercase();
                let same: String = same.chars().take(120).collect();
                list(kept, "tasks").iter().any(|k| s(k, "key") == same)
            };
            let mut open = false;
            let mut nodes = vec![];
            for i in items {
                let mut lines = vec![text(s(i, "text"), "body")];
                let under = joined([s(i, "owner"), s(i, "due")]);
                if !under.is_empty() {
                    lines.push(text(under, "caption"));
                }
                if is_kept(s(i, "text")) {
                    lines.push(row([badge("In the reminders", tone::SUCCESS)]));
                } else {
                    let due = s(i, "due").trim();
                    let due = if is_date(due) {
                        json!(due)
                    } else {
                        open = true;
                        signal("keep.day")
                    };
                    lines.push(keep(
                        "Make it a reminder",
                        json!({ "note": false, "tasks": [{ "text": s(i, "text"), "dueAt": due }] }),
                        "Reminder added",
                    ));
                }
                nodes.push(column(lines).set("gap", 4));
            }
            if open {
                nodes.push(
                    text_field(
                        "keep.day",
                        "Day for those with none",
                        "keep.errors",
                        "tasks",
                    )
                    .set("inputType", "date"),
                );
            }
            parts.push(card(Some("Action items"), nodes));
        }
        for (key, title) in [
            ("decisions", "Decisions"),
            ("requirements", "What they need"),
            ("objections", "Objections"),
            ("commitments", "What was promised"),
            ("followUps", "Follow-ups"),
            ("blockers", "Blockers"),
        ] {
            let lines: Vec<Node> = list(n, key)
                .iter()
                .filter_map(Value::as_str)
                .map(|l| text(format!("• {l}"), "body"))
                .collect();
            if !lines.is_empty() {
                parts.push(card(Some(title), lines));
            }
        }
        parts.push(if kept["note"] == true {
            badge("Saved on the lead", tone::SUCCESS)
        } else {
            keep(
                "Save the notes on the lead",
                json!({ "note": true, "tasks": [] }),
                "Notes saved on the lead",
            )
        });
        parts
    }

    pub async fn meeting_form(&self, lead: &str) -> ApiResult<Screen> {
        let l = service::lead(self.records, self.org, lead).await?;
        let name = value(&l.values, "name").unwrap_or_default();
        let uses = json!([
            { "value": "sales", "label": "Sales call" }, { "value": "general", "label": "General" },
            { "value": "support", "label": "Support" }, { "value": "interview", "label": "Interview" },
            { "value": "standup", "label": "Team stand-up" },
        ]);
        let languages = json!([
            { "value": "auto", "label": "Find out by itself" }, { "value": "mixed", "label": "Hindi and English" },
            { "value": "hi", "label": "Hindi" }, { "value": "en", "label": "English" },
        ]);
        let agreed = [
            (String::new(), "Not yet".to_owned()),
            ("yes".to_owned(), "Yes, everyone knows".to_owned()),
        ];
        let mut f = Form::new("ask");
        f.text("meetUrl", "Google Meet link", "")
            .text("title", "Title", &format!("Call with {name}"))
            .text_at("day", "scheduledAt", "Day (empty: join now)", "")
            .typed("date")
            .text("time", "Time (like 15:30)", "")
            .pick("use", "Kind of meeting", &choices(&uses), "sales")
            .pick("language", "Language", &choices(&languages), "auto")
            .pick("consent", "Does everyone know it is recorded?", &agreed, "");
        let send = f.send(
            "POST",
            self.api(&format!("phone/leads/{lead}/note-taker")),
            saved("The note taker is asked"),
        );
        let mut nodes = vec![text(name, "heading")];
        nodes.extend(f.with_button("Send note taker", send));
        Ok(f.on(Screen::new(
            "crm-meeting-new",
            "Send note taker",
            column(nodes),
        )))
    }
}
