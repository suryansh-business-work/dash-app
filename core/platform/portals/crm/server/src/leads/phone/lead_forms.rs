//! The forms of a lead: the lead itself, a call that was made, an email, and a note.

use super::{Form, Page, blank, choices, list, one_of, s, saved};
use crate::leads::{detail, notes, service};
use crate::rules::{CustomField, text as value};
use dashapp_sdui::ui::{banner, button, column, text};
use dashapp_sdui::{Action, Node, Screen, tone};
use portal_engine::error::{ApiError, ApiResult};
use serde_json::{Value, json};

pub const OUTCOMES: [(&str, &str); 4] = [
    ("COMPLETED", "We talked"),
    ("NO_ANSWER", "No answer"),
    ("BUSY", "Busy"),
    ("FAILED", "Did not connect"),
];

fn owned(of: &[(&str, &str)]) -> Vec<(String, String)> {
    of.iter()
        .map(|(v, l)| ((*v).to_owned(), (*l).to_owned()))
        .collect()
}

/// The choices, with what the lead already has when it is no longer one of them.
fn with(mut options: Vec<(String, String)>, has: &str) -> Vec<(String, String)> {
    if !has.is_empty() && !options.iter().any(|(v, _)| v == has) {
        options.push((has.to_owned(), has.to_owned()));
    }
    options
}

fn named(names: &Value) -> Vec<(String, String)> {
    names
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|n| (n.to_owned(), n.to_owned()))
        .collect()
}

/// A value as a field of a form starts with it, where everything is text.
pub fn said(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(x) => x.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        // 120000, not 120000.0.
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), |n| n.to_string()),
        other => other.to_string(),
    }
}

impl Page<'_> {
    /// `phone` is what a new lead starts with, typed on the dial pad.
    pub async fn lead_form(&self, id: Option<&str>, phone: &str) -> ApiResult<Screen> {
        let meta = service::form_meta(self.records, self.org, id).await?;
        let (lead, options) = (&meta["lead"], &meta["options"]);
        let (values, custom, contact) = match id {
            Some(id) => {
                let v = detail::view(self.records, self.org, id).await?;
                (
                    lead["values"].clone(),
                    v["customValues"].clone(),
                    v["contacts"][0].clone(),
                )
            }
            None => (json!({}), json!({}), json!({ "phone": phone })),
        };
        let of = |k: &str| s(&values, k);
        let kinds = choices(&options["leadTypes"]);
        let kind = if id.is_some() {
            of("leadType").to_owned()
        } else {
            crate::data::default_lead_type(self.records, self.org)
        };
        let maybe = |label: &str, list: Vec<(String, String)>, has: &str| {
            with(blank(label).into_iter().chain(list).collect(), has)
        };
        let mut f = Form::new("lead");
        f.text("name", "Name", of("name"))
            .text("company", "Company", of("company"))
            .pick("leadType", "Lead type", &with(kinds, &kind), &kind);
        let categories = named(&meta["categories"]);
        if categories.is_empty() {
            f.text("category", "Category", of("category"));
        } else {
            let categories = maybe("Pick one", categories, of("category"));
            f.pick("category", "Category", &categories, of("category"));
        }
        f.text_at(
            "contactName",
            "contacts.0.name",
            "Contact person",
            s(&contact, "name"),
        )
        .text_at("phone", "contacts.0.phone", "Phone", s(&contact, "phone"))
        .text_at(
            "whatsapp",
            "contacts.0.whatsapp",
            "WhatsApp",
            s(&contact, "whatsapp"),
        )
        .text_at("email", "contacts.0.email", "Email", s(&contact, "email"))
        .typed("email")
        .text("website", "Website", of("website"));
        let cities = named(&meta["cities"]);
        if cities.is_empty() {
            f.text("city", "City", of("city"));
        } else {
            f.pick(
                "city",
                "City",
                &maybe("No city", cities, of("city")),
                of("city"),
            );
        }
        f.text("area", "Area", of("area"));
        let priority = if id.is_some() {
            of("priority")
        } else {
            "medium"
        };
        f.pick(
            "priority",
            "Priority",
            &with(choices(&options["priorities"]), priority),
            priority,
        )
        .pick(
            "leadSource",
            "Source",
            &maybe("Not known", choices(&options["sources"]), of("leadSource")),
            of("leadSource"),
        );
        let has = if id.is_some() {
            of("assignee")
        } else {
            &self.who.email
        };
        f.pick(
            "assignee",
            "Assigned to",
            &with(self.team().await?, has),
            has,
        )
        .text("nextFollowUp", "Next follow-up", of("nextFollowUp"))
        .typed("date")
        .text("value", "Expected value (₹)", &said(&values["value"]))
        .typed("number")
        .text("notes", "About this lead", of("notes"))
        .long();
        if id.is_some() {
            let asked = if values["doNotContact"] == true {
                "yes"
            } else {
                "no"
            };
            f.pick(
                "doNotContact",
                "Asked not to be contacted",
                &owned(&[("no", "No"), ("yes", "Yes")]),
                asked,
            );
        }
        let fields: Vec<CustomField> =
            serde_json::from_value(meta["fields"].clone()).unwrap_or_default();
        let mut own = serde_json::Map::new();
        for x in &fields {
            own.insert(x.key.clone(), Self::own_field(&mut f, x, &custom));
        }
        f.fixed("custom", own);
        let (title, send) = match id {
            Some(id) => {
                f.fixed("version", lead["version"].clone());
                let url = self.api(&format!("phone/leads/{id}"));
                ("Edit lead", f.send("PUT", url, saved("Lead saved")))
            }
            None => {
                let mut then = saved("Lead added");
                then.push(Action::navigate("$event.route"));
                ("New lead", f.send("POST", self.api("phone/leads"), then))
            }
        };
        let nodes = f.with_button("Save", send);
        Ok(f.on(Screen::new("crm-lead-form", title, column(nodes))))
    }

    /// One of the organization's own fields; it shows on the lead types it is for. Answers how it is sent.
    fn own_field(f: &mut Form, x: &CustomField, has: &Value) -> Value {
        let key = format!("own.{}", x.key);
        let first = match said(&has[x.key.as_str()]) {
            t if t.is_empty() => x.default_value.clone(),
            t => t,
        };
        let options: Vec<(String, String)> = x
            .options
            .iter()
            .map(|o| (o.value.clone(), o.label.clone()))
            .collect();
        match x.kind.as_str() {
            "select" if !x.multi => {
                let all = with(
                    blank("Pick one").into_iter().chain(options).collect(),
                    &first,
                );
                f.pick(&key, &x.label, &all, &first);
            }
            "boolean" => {
                f.pick(
                    &key,
                    &x.label,
                    &owned(&[("", "Not said"), ("true", "Yes"), ("false", "No")]),
                    &first,
                );
            }
            "select" => {
                f.text(&key, &format!("{} (with commas between)", x.label), &first);
            }
            kind => {
                f.text(&key, &x.label, &first);
                match kind {
                    "textarea" => f.long(),
                    "number" | "date" => f.typed(kind),
                    _ => f,
                };
            }
        }
        f.but(|n| n.set("field", format!("custom.{}", x.key)));
        if !x.lead_types.is_empty() {
            let types: Vec<&str> = x.lead_types.iter().map(String::as_str).collect();
            f.but(|n| n.visible_when(one_of("lead.leadType", &types)));
        }
        f.apart(&key)
    }

    pub async fn call_form(&self, id: &str) -> ApiResult<Screen> {
        let v = detail::view(self.records, self.org, id).await?;
        let numbers: Vec<(String, String)> = list(&v, "contacts")
            .iter()
            .filter(|c| !s(c, "phone").is_empty())
            .map(|c| {
                let label = super::joined([s(c, "name"), s(c, "phone")]);
                (s(c, "phone").to_owned(), label)
            })
            .collect();
        let Some((first, _)) = numbers.first().cloned() else {
            return Ok(Self::told(
                "crm-call",
                "Log a call",
                "This lead has no phone number yet.",
            ));
        };
        let at = s(&v["lead"]["values"], "pipelineStage");
        let next = list(&v, "stages")
            .iter()
            .filter(|x| x["allowed"] == true && s(x, "key") != at && s(x, "outcome") != "lost")
            .map(|x| (s(x, "key").to_owned(), s(x, "name").to_owned()));
        let stages: Vec<_> = blank("Leave it where it is")
            .into_iter()
            .chain(next)
            .collect();
        let tomorrow = portal_engine::calendar::add_days(&self.clock.now().await?[..10], 1);
        let mut f = Form::new("call");
        f.pick("number", "Number", &numbers, &first)
            .pick(
                "direction",
                "Who called",
                &owned(&[("OUTBOUND", "I called"), ("INBOUND", "They called")]),
                "OUTBOUND",
            )
            .pick("outcome", "How it went", &owned(&OUTCOMES), "COMPLETED")
            .text_at("minutes", "durationSeconds", "Minutes you talked", "")
            .typed("number")
            .but(|n| n.visible_when(one_of("call.outcome", &["COMPLETED"])))
            .text("note", "What you talked about", "")
            .long()
            .pick("stage", "Move the lead to", &stages, "")
            .but(|n| n.set("field", "pipelineStage"))
            .text_at("todo", "title", "Remind me to (you may leave it out)", "")
            .text_at("day", "dueAt", "On the day", &tomorrow)
            .typed("date")
            .text("time", "At the time (like 15:30)", "10:00")
            // The same form sent twice is one call.
            .fixed("clientCallId", uuid::Uuid::new_v4().simple().to_string());
        let send = f.send(
            "POST",
            self.api(&format!("phone/leads/{id}/calls")),
            saved("Call saved"),
        );
        let mut nodes = vec![text(s(&v["lead"]["values"], "name"), "heading")];
        nodes.extend(f.with_button("Save", send));
        Ok(f.on(Screen::new("crm-call", "Log a call", column(nodes))))
    }

    fn told(id: &str, title: &str, why: &str) -> Screen {
        Screen::new(id, title, banner(why, tone::WARNING))
    }

    pub async fn email_form(&self, id: &str) -> ApiResult<Screen> {
        let v = detail::view(self.records, self.org, id).await?;
        let to: Vec<(String, String)> = list(&v, "contacts")
            .iter()
            .filter(|c| !s(c, "email").is_empty())
            .map(|c| {
                let label = super::joined([s(c, "name"), s(c, "email")]);
                (s(c, "email").to_owned(), label)
            })
            .collect();
        if v["lead"]["values"]["doNotContact"] == true {
            let why = "This lead asked not to be contacted.";
            return Ok(Self::told("crm-email", "Email", why));
        }
        let Some((first, _)) = to.first().cloned() else {
            return Ok(Self::told(
                "crm-email",
                "Email",
                "This lead has no email address yet.",
            ));
        };
        let mut f = Form::new("email");
        f.pick("to", "To", &to, &first)
            .text("subject", "Subject", "")
            .text("body", "Message", "")
            .long()
            .fixed("mode", "text");
        let send = f.send(
            "POST",
            self.api(&format!("leads/{id}/email")),
            saved("Email is on its way"),
        );
        let nodes = f.with_button("Send", send);
        Ok(f.on(Screen::new("crm-email", "Email", column(nodes))))
    }

    pub async fn note_form(&self, id: &str, note: Option<&str>) -> ApiResult<Screen> {
        let was = match note {
            None => json!({}),
            Some(note) => {
                let all = notes::list(self.records, self.org, id, &self.who).await?;
                list(&all, "logs")
                    .iter()
                    .find(|n| s(n, "id") == note && n["canChange"] == true)
                    .cloned()
                    .ok_or_else(|| ApiError::not_found("This note is not yours to change."))?
            }
        };
        let lead = service::lead(self.records, self.org, id).await?;
        let mut nodes: Vec<Node> = vec![text(
            value(&lead.values, "name").unwrap_or_default(),
            "heading",
        )];
        // Written on the web with headings, lists or tagged teammates: the phone's plain text would drop those.
        let html = s(&was, "bodyHtml");
        if html
            .replace("<p>", "")
            .replace("</p>", "")
            .replace("<br>", "")
            .contains('<')
        {
            nodes.push(banner(
                "This note has formatting from the web. Saving it here keeps only the text.",
                tone::WARNING,
            ));
        }
        let mut f = Form::new("note");
        f.text(
            "summary",
            "Title (you may leave it out)",
            s(&was, "summary"),
        )
        .text_at("body", "bodyHtml", "Note", s(&was, "bodyText"))
        .long();
        let path = format!("phone/leads/{id}/notes");
        let send = match note {
            Some(note) => f.send(
                "PUT",
                self.api(&format!("{path}/{note}")),
                saved("Note saved"),
            ),
            None => f.send("POST", self.api(&path), saved("Note added")),
        };
        nodes.extend(f.with_button("Save", send));
        if let Some(note) = note {
            let gone = Action::send(
                "DELETE",
                self.api(&format!("leads/{id}/notes/{note}")),
                json!({}),
                "note",
                saved("Note deleted"),
            );
            let ask = Action::confirm("Delete this note?", "", "Delete", vec![gone]);
            nodes.push(button("Delete", "danger", vec![ask]));
        }
        let title = if note.is_some() { "Note" } else { "New note" };
        Ok(f.on(Screen::new("crm-note", title, column(nodes))))
    }
}
