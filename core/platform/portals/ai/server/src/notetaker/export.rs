//! The notes of a meeting as a file a person can keep or send: Markdown or plain text, with the transcript when they
//! ask for it. The answer carries the file's name, its type and its text; the screen or the AI client saves it.

use super::notes::Notes;
use super::store;
use super::transcript;
use crate::desk::{Desk, bad_field, refuse};
use crate::util::{text, text_or};
use portal_engine::error::ApiResult;
use serde_json::{Value, json};

/// A file name from a title: lowercase words joined by dashes.
pub fn file_stem(title: &str) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out: String = out.trim_end_matches('-').chars().take(60).collect();
    if out.is_empty() {
        "meeting-notes".into()
    } else {
        out
    }
}

fn sections(n: &Notes) -> Vec<(&'static str, &Vec<String>)> {
    vec![
        ("Decisions", &n.decisions),
        ("Requirements", &n.requirements),
        ("Objections", &n.objections),
        ("Commitments", &n.commitments),
        ("Completed work", &n.completed_work),
        ("Outputs", &n.outputs),
        ("Blockers", &n.blockers),
        ("Follow-ups", &n.follow_ups),
    ]
}

/// The notes as Markdown (`markdown`) or plain text.
pub fn render(
    title: &str,
    facts: &[(String, String)],
    notes: &Notes,
    lines: &[transcript::Line],
    markdown: bool,
) -> String {
    let mut out = String::new();
    let head = |out: &mut String, text: &str| {
        if markdown {
            out.push_str(&format!("\n## {text}\n\n"));
        } else {
            out.push_str(&format!("\n{}\n", text.to_uppercase()));
        }
    };
    if markdown {
        out.push_str(&format!("# {title}\n\n"));
    } else {
        out.push_str(&format!(
            "{title}\n{}\n\n",
            "=".repeat(title.chars().count().min(80))
        ));
    }
    for (k, v) in facts {
        out.push_str(&if markdown {
            format!("- **{k}:** {v}\n")
        } else {
            format!("{k}: {v}\n")
        });
    }
    if !notes.summary.is_empty() {
        head(&mut out, "Summary");
        out.push_str(&notes.summary);
        out.push('\n');
    }
    if !notes.action_items.is_empty() {
        head(&mut out, "Action items");
        for a in &notes.action_items {
            let who = [("owner", &a.owner), ("due", &a.due)]
                .iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join(", ");
            let who = if who.is_empty() {
                String::new()
            } else {
                format!(" ({who})")
            };
            let mark = match (markdown, a.done) {
                (true, true) => "- [x] ",
                (true, false) => "- [ ] ",
                (false, true) => "- (done) ",
                (false, false) => "- ",
            };
            out.push_str(&format!("{mark}{}{who}\n", a.text));
        }
    }
    for (name, items) in sections(notes) {
        if items.is_empty() {
            continue;
        }
        head(&mut out, name);
        for i in items {
            out.push_str(&format!("- {i}\n"));
        }
    }
    if !lines.is_empty() {
        head(&mut out, "Transcript");
        out.push_str(&transcript::as_text(lines));
        out.push('\n');
    }
    out
}

impl Desk {
    /// The meeting's notes as a file. `format` is `markdown` (the default) or `text`.
    pub async fn export_meeting(
        &self,
        format: Option<&str>,
        with_transcript: bool,
    ) -> ApiResult<Value> {
        let m = self.meeting_readable().await?;
        let markdown = match format.unwrap_or("markdown") {
            "markdown" | "md" => true,
            "text" | "txt" => false,
            _ => return Err(bad_field("format", "Use markdown or text.")),
        };
        let notes = store::read_notes(&self.records, &self.org, &m.id)
            .await?
            .unwrap_or_default();
        let lines = if with_transcript {
            store::all_lines(&self.records, &self.org, &m.id).await?
        } else {
            Vec::new()
        };
        if notes.is_empty() && lines.is_empty() {
            return Err(refuse("There are no notes to export yet."));
        }
        let v = &m.values;
        let mut facts = vec![("Owner".to_owned(), text_or(v, "owner"))];
        if let Some(at) = text(v, "scheduledAt") {
            facts.insert(0, ("When".into(), at));
        }
        if let Some(label) = text(v, "linkedLabel") {
            facts.push((
                "About".into(),
                format!("{label} ({})", text_or(v, "linkedPortal")),
            ));
        }
        let title = text_or(v, "title");
        let content = render(&title, &facts, &notes, &lines, markdown);
        let day: String = text(v, "scheduledAt")
            .unwrap_or_else(|| m.created_at.clone())
            .chars()
            .take(10)
            .collect();
        let ext = if markdown { "md" } else { "txt" };
        store::log(
            &self.records,
            &self.org,
            &m.id,
            &self.email,
            "exported",
            ext,
        )
        .await;
        Ok(json!({
            "fileName": format!("{}-{day}.{ext}", file_stem(&title)),
            "mime": if markdown { "text/markdown" } else { "text/plain" },
            "content": content,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::notes::ActionItem;
    use super::*;

    #[test]
    fn names_the_file_from_the_title() {
        assert_eq!(file_stem("Weekly sync: Q4 plan!"), "weekly-sync-q4-plan");
        assert_eq!(file_stem("  ---  "), "meeting-notes");
        assert_eq!(file_stem(&"a".repeat(100)).len(), 60);
    }

    #[test]
    fn writes_markdown_and_plain_text() {
        let notes = Notes {
            summary: "We agreed on the plan.".into(),
            decisions: vec!["Ship on Friday".into()],
            action_items: vec![
                ActionItem {
                    text: "Send the deck".into(),
                    owner: "Asha".into(),
                    due: "Monday".into(),
                    done: false,
                },
                ActionItem {
                    text: "Book the room".into(),
                    owner: String::new(),
                    due: String::new(),
                    done: true,
                },
            ],
            ..Notes::default()
        };
        let line = transcript::Line {
            seg: 0,
            n: 0,
            start_ms: Some(65_000),
            end_ms: None,
            speaker: "Asha".into(),
            text: "Hello".into(),
        };
        let facts = [("Owner".to_owned(), "a@x.com".to_owned())];
        let md = render("Sync", &facts, &notes, std::slice::from_ref(&line), true);
        assert!(
            md.starts_with("# Sync\n")
                && md.contains("- **Owner:** a@x.com")
                && md.contains("## Summary\n\nWe agreed")
        );
        assert!(
            md.contains("- [ ] Send the deck (owner: Asha, due: Monday)")
                && md.contains("- [x] Book the room\n")
        );
        assert!(
            md.contains("## Decisions\n\n- Ship on Friday")
                && md.contains("[00:01:05] Asha: Hello")
        );
        let txt = render("Sync", &facts, &notes, &[], false);
        assert!(
            txt.starts_with("Sync\n====\n")
                && txt.contains("\nSUMMARY\n")
                && txt.contains("- (done) Book the room")
                && !txt.contains("TRANSCRIPT")
        );
    }
}
