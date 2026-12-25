//! What works over the whole portal: one search, the dial pad, the assistant for all CRM data, many leads at once, an
//! import from pasted text, and the bulk sends.

use super::lead_more::{clipped, press, talk};
use super::{Form, Page, blank, count, goto, joined, list, s, signal};
use crate::leads::model::{Contact, contacts_of};
use crate::leads::table;
use crate::leads::{broadcasts, comms, desk, service};
use dashapp_sdui::ui::{
    self, badge, banner, button, card, column, empty, grid, kpi, progress, row, search, text,
};
use dashapp_sdui::{Action, Condition, ListItem, Node, Screen, list_page, tone};
use portal_engine::error::ApiResult;
use portal_engine::records::ListQuery;
use serde_json::{Map, Value, json};

/// The most leads one "Change many" page lists.
const MANY: usize = 25;
/// The pages the search finds besides records.
const PAGES: [(&str, &str); 9] = [
    ("Today", "home"),
    ("Leads", "leads"),
    ("Reminders", "reminders"),
    ("Calendar", "calendar"),
    ("Dashboard", "dashboard"),
    ("Dial pad", "dial"),
    ("Ask AI", "ask"),
    ("Bulk sends", "sends"),
    ("Import leads", "leads-import"),
];

fn contacts(values: &Value) -> Vec<Contact> {
    values.as_object().map(contacts_of).unwrap_or_default()
}

/// A send's state as people say it.
fn state_words(state: &str) -> (&str, &str) {
    match state {
        "draft" => ("Not sent yet", tone::NEUTRAL),
        "running" => ("Going out", tone::ACCENT),
        "paused" => ("Paused", tone::WARNING),
        "cancelled" => ("Cancelled", tone::NEUTRAL),
        _ => ("Sent", tone::SUCCESS),
    }
}

impl Page<'_> {
    /* ---------------------------------------------- search and dial pad ---------------------------------------------- */

    pub fn search(&self) -> Screen {
        let found = ui::list(
            "found",
            &self.api("phone/lists/search"),
            json!({ "q": signal("q") }),
            "Nothing found",
            &[],
        )
        .set("search", search("q", "Name, phone, email or a page"));
        Screen::new("crm-search", "Search", column([found])).state("q", "")
    }

    /// What the words are found in: the portal's pages, the leads, and the records of the pages this person may see.
    pub async fn found(&self, q: &str, page: u64) -> ApiResult<Value> {
        let q = q.trim();
        if q.is_empty() || page > 0 {
            return Ok(list_page(vec![], 0, page, 100));
        }
        let low = q.to_lowercase();
        let mut items: Vec<ListItem> = PAGES
            .iter()
            .filter(|(name, _)| name.to_lowercase().contains(&low))
            .map(|(name, to)| ListItem {
                id: format!("page-{to}"),
                title: (*name).to_owned(),
                subtitle: Some("Page".into()),
                on_click: vec![Action::navigate(*to)],
                ..Default::default()
            })
            .collect();
        items.extend(self.leads_like(q, 25).await?);
        let def = self.records.def_for(self.org);
        for m in &def.modules {
            let Ok((m, owner)) = self.module(&m.id).await else {
                continue;
            };
            if m.name.to_lowercase().contains(&low) {
                items.push(ListItem {
                    id: format!("page-{}", m.id),
                    title: m.name.clone(),
                    subtitle: Some("Page".into()),
                    on_click: vec![Action::navigate(format!("records/{}", m.id))],
                    ..Default::default()
                });
            }
            let ask = ListQuery {
                q: Some(q.to_owned()),
                page: 0,
                page_size: 10,
                sort: None,
                dir: None,
                filters: vec![],
                deleted: false,
                owner,
                shareable: false,
            };
            let (rows, _) = self.records.list(self.org, &m.id, &ask).await?;
            items.extend(rows.iter().take(5).map(|r| ListItem {
                id: r.id.clone(),
                title: Self::title_of(&m, r),
                subtitle: Some(m.singular.clone()),
                on_click: vec![Action::navigate(format!("record/{}/{}", m.id, r.id))],
                ..Default::default()
            }));
        }
        let total = items.len() as u64;
        Ok(list_page(items, total, 0, 100))
    }

    async fn leads_like(&self, q: &str, most: usize) -> ApiResult<Vec<ListItem>> {
        let ask = table::Query {
            q: q.to_owned(),
            page: 1,
            page_size: most,
            ..Default::default()
        };
        let v = service::table(self.records, self.org, &ask, None).await?;
        Ok(list(&v, "items")
            .iter()
            .map(|r| {
                let v = &r["values"];
                let phone = contacts(v)
                    .into_iter()
                    .next()
                    .map_or_else(String::new, |c| c.phone);
                let under = joined(["Lead", s(v, "company"), s(v, "city"), &phone]);
                ListItem {
                    id: s(r, "id").to_owned(),
                    title: s(v, "name").to_owned(),
                    subtitle: Some(under),
                    on_click: vec![Action::navigate(format!("lead/{}", s(r, "id")))],
                    ..Default::default()
                }
            })
            .collect())
    }

    pub fn dial(&self) -> Screen {
        let list = ui::list(
            "dial",
            &self.api("phone/lists/dial"),
            json!({ "q": signal("number") }),
            "No call yet",
            &[],
        )
        .set("search", search("number", "Type a number or a name"));
        Screen::new("crm-dial", "Dial pad", column([list])).state("number", "")
    }

    /// The number typed as a line that calls it, the leads it belongs to, and the last calls while nothing is typed.
    pub async fn dialled(&self, q: &str, page: u64) -> ApiResult<Value> {
        if page > 0 {
            return Ok(list_page(vec![], 0, page, 50));
        }
        let q = q.trim();
        let mut items = vec![];
        if q.is_empty() {
            let ask = comms::Filter {
                kind: "CALL".into(),
                ..Default::default()
            };
            let v = comms::list(self.records, self.org, &ask).await?;
            let calls = list(&v, "items");
            let times = self
                .clock
                .read(calls.iter().map(|c| s(c, "createdAt")))
                .await?;
            for c in calls.iter().take(25) {
                let lead = s(c, "lead");
                let number = s(c, "contactValue");
                let name = if s(c, "contactName").is_empty() {
                    number
                } else {
                    s(c, "contactName")
                };
                let way = if s(c, "direction") == "INBOUND" {
                    "They called"
                } else {
                    "You called"
                };
                let when = times.label(s(c, "createdAt"));
                items.push(ListItem {
                    id: s(c, "id").to_owned(),
                    title: name.to_owned(),
                    subtitle: Some(joined([way, number, &when])),
                    trailing: Some("Call".into()),
                    on_click: super::lead::call_steps(lead, number),
                    ..Default::default()
                });
            }
        } else {
            let digits = q.chars().filter(char::is_ascii_digit).count();
            let words = q.chars().any(char::is_alphabetic);
            let known = self.leads_with_numbers(q).await?;
            if digits >= 3 && !words {
                items.push(ListItem {
                    id: "typed".into(),
                    title: format!("Call {q}"),
                    subtitle: known
                        .is_empty()
                        .then(|| "No lead has this number".to_owned()),
                    on_click: super::lead::call_steps("", q),
                    ..Default::default()
                });
                if known.is_empty() && digits >= 10 {
                    let tidy: String = q.chars().filter(char::is_ascii_digit).collect();
                    items.push(ListItem {
                        id: "new".into(),
                        title: "New lead with this number".into(),
                        on_click: vec![Action::navigate(format!("lead-new/{tidy}"))],
                        ..Default::default()
                    });
                }
            }
            items.extend(known);
        }
        let total = items.len() as u64;
        Ok(list_page(items, total, 0, 50))
    }

    async fn leads_with_numbers(&self, q: &str) -> ApiResult<Vec<ListItem>> {
        let ask = table::Query {
            q: q.to_owned(),
            page: 1,
            page_size: 25,
            ..Default::default()
        };
        let v = service::table(self.records, self.org, &ask, None).await?;
        let mut items = vec![];
        for r in list(&v, "items") {
            for c in contacts(&r["values"]) {
                let number = c.phone.as_str();
                if number.is_empty() || r["values"]["doNotContact"] == true {
                    continue;
                }
                items.push(ListItem {
                    id: format!("{}-{number}", s(r, "id")),
                    title: s(&r["values"], "name").to_owned(),
                    subtitle: Some(joined([c.name.as_str(), number])),
                    trailing: Some("Call".into()),
                    on_click: super::lead::call_steps(s(r, "id"), number),
                    ..Default::default()
                });
            }
        }
        Ok(items)
    }

    /* ---------------------------------------------- the assistant ---------------------------------------------- */

    pub async fn ask_all(&self) -> ApiResult<Screen> {
        let v = desk::thread(self.records, self.org, &self.who.email).await?;
        let messages = list(&v, "messages");
        let mut f = Form::new("ask");
        f.text("message", "Ask about your CRM", "").long();
        let send = f.send("POST", self.api("ask"), vec![Action::Reload]);
        let mut parts = f.with_button("Ask", send);
        if messages.is_empty() {
            parts.push(empty(
                "Nothing asked yet",
                "Try: which leads need a call today? How did we do this month? Who in Lucknow runs a cafe?",
            ));
        } else {
            parts.extend(talk(messages, |_, _| vec![]));
            parts.push(self.clear_button("ask"));
        }
        Ok(f.on(Screen::new("crm-ask", "Ask AI", column(parts))))
    }

    /* ---------------------------------------------- many leads ---------------------------------------------- */

    /// Leads to tick, and what happens to the ticked ones. `words` narrows them as the list's search does.
    pub async fn many(&self, words: &str) -> ApiResult<Screen> {
        let ask = table::Query {
            q: words.to_owned(),
            page: 1,
            page_size: MANY,
            sort: Some("createdAt".into()),
            dir: Some("desc".into()),
            ..Default::default()
        };
        let v = service::table(self.records, self.org, &ask, None).await?;
        let rows = list(&v, "items");
        let mut find = Form::new("find");
        find.text("q", "Find leads", words);
        let send = find.send(
            "POST",
            self.api("phone/leads-many/find"),
            vec![Action::navigate("$event.route")],
        );
        let mut parts = find.with_button("Find", send);
        let mut screen_state = vec![];
        let mut ids = Map::new();
        let mut lines = vec![];
        for r in rows {
            let id = s(r, "id");
            let tick = format!("tick.{id}");
            let v = &r["values"];
            let under = joined([s(v, "company"), s(v, "city"), s(r, "assigneeName")]);
            let set = |label: &str, look: &str, to: bool| {
                let act = Action::Set {
                    signal: tick.clone(),
                    value: Some(json!(to)),
                };
                button(label, look, vec![act]).visible_when(Condition::eq(&tick, !to))
            };
            lines.push(
                row([
                    set("☐", "text", true),
                    set("☑", "primary", false),
                    column([text(s(v, "name"), "label"), text(under, "caption")]).set("gap", 2),
                ])
                .set("wrap", false),
            );
            ids.insert(id.to_owned(), json!(signal(&tick)));
            screen_state.push(tick);
        }
        if rows.is_empty() {
            parts.push(empty("No lead matches", "Try other words."));
            return Ok(find.on(Screen::new(
                "crm-leads-many",
                "Change many leads",
                column(parts),
            )));
        }
        parts.push(card(Some("Tick the leads"), lines));
        if v["total"].as_u64().unwrap_or(0) > MANY as u64 {
            parts.push(text(
                format!("The newest {MANY} are shown. Use Find for others."),
                "caption",
            ));
        }
        let mut f = Form::new("many");
        let same = || blank("Leave as it is");
        let people = same()
            .into_iter()
            .chain(self.team().await?.into_iter().skip(1))
            .collect::<Vec<_>>();
        let priorities = same()
            .into_iter()
            .chain(self.records.choices(self.org, "leads", "priority"))
            .collect::<Vec<_>>();
        f.pick("assignee", "Assign to", &people, "")
            .pick("priority", "Priority", &priorities, "")
            .text("addTags", "Add tags (with commas between)", "")
            .text("removeTags", "Take off tags", "")
            .pick(
                "score",
                "Quality score",
                &[
                    (String::new(), "Leave as it is".to_owned()),
                    ("yes".to_owned(), "Recalculate".to_owned()),
                ],
                "",
            )
            .fixed("ids", ids);
        let then = vec![Action::toast("$event.said", tone::SUCCESS), Action::Reload];
        let send = f.send("POST", self.api("phone/leads-many"), then);
        parts.push(card(
            Some("Change the ticked ones"),
            f.with_button("Change", send),
        ));
        let all = Action::send(
            "POST",
            self.api("leads/rescore"),
            json!({}),
            "many",
            vec![Action::toast(
                "Scores are being recalculated",
                tone::SUCCESS,
            )],
        );
        parts.push(button(
            "Recalculate every lead's score",
            "secondary",
            vec![Action::confirm(
                "Recalculate every score?",
                "It runs in the background.",
                "Recalculate",
                vec![all],
            )],
        ));
        let mut screen = f.on(find.on(Screen::new(
            "crm-leads-many",
            "Change many leads",
            column(parts),
        )));
        for tick in screen_state {
            screen = screen.state(&tick, false);
        }
        Ok(screen)
    }

    pub fn import_form(&self) -> Screen {
        let mut f = Form::new("import");
        f.text_at("text", "text", "Paste the leads", "").long();
        let then = vec![
            Action::toast("$event.said", tone::SUCCESS),
            Action::navigate("leads"),
        ];
        let send = f.send("POST", self.api("phone/leads-import"), then);
        let mut parts = vec![text(
            "Copy rows from a sheet with their headings (Name, Phone, Email, City), or any text with names and numbers in it: AI finds the leads there. Leads you already have are filled in, not doubled.",
            "body",
        )];
        parts.extend(f.with_button("Import", send));
        f.on(Screen::new(
            "crm-leads-import",
            "Import leads",
            column(parts),
        ))
    }

    /* ---------------------------------------------- bulk sends ---------------------------------------------- */

    pub async fn sends(&self) -> ApiResult<Screen> {
        self.module("broadcasts").await?;
        let safety = broadcasts::safety(self.records, self.org).await?;
        let paused = safety["policy"]["paused"] == true;
        let (all, _) = self
            .records
            .list(
                self.org,
                "broadcasts",
                &ListQuery {
                    q: None,
                    page: 0,
                    page_size: 50,
                    sort: Some("createdAt".into()),
                    dir: Some(portal_engine::def::Dir::Desc),
                    filters: vec![],
                    deleted: false,
                    owner: None,
                    shareable: false,
                },
            )
            .await?;
        let mut parts = vec![];
        if paused {
            parts.push(banner("All bulk sends are paused.", tone::WARNING));
        }
        let url = self.api("broadcast-safety/pause-all");
        parts.push(if paused {
            press(
                "Let them go on",
                "primary",
                "POST",
                url,
                json!({ "on": false }),
                "Sends go on",
            )
        } else {
            press(
                "Pause everything",
                "secondary",
                "POST",
                url,
                json!({ "on": true }),
                "All sends are paused",
            )
        });
        if all.is_empty() {
            parts.push(empty(
                "No bulk send yet",
                "They are written on the web, under Broadcasts.",
            ));
        }
        let times = self
            .clock
            .read(all.iter().map(|b| b.created_at.as_str()))
            .await?;
        for b in &all {
            let v = Value::Object(b.values.clone());
            let state = broadcasts::state_of(&b.values);
            let (word, colour) = state_words(&state);
            let under = joined([s(&v, "channel"), &times.label(&b.created_at)]);
            parts.push(card(
                Some(s(&v, "name")),
                [
                    row([badge(word, colour)]),
                    text(under, "caption"),
                    goto("Follow it", format!("send/{}", b.id)),
                ],
            ));
        }
        Ok(Screen::new("crm-sends", "Bulk sends", column(parts)).form("ask", &[]))
    }

    pub async fn send_page(&self, id: &str) -> ApiResult<Screen> {
        self.module("broadcasts").await?;
        let d = broadcasts::detail(self.records, self.org, id).await?;
        let v = &d["broadcast"]["values"];
        let n = &d["counters"];
        let (word, colour) = state_words(s(&d, "state"));
        let mut parts = vec![
            text(s(v, "name"), "title"),
            row([badge(word, colour), badge(s(v, "channel"), tone::NEUTRAL)]),
        ];
        if d["allPaused"] == true {
            parts.push(banner(
                "All bulk sends are paused, this one too.",
                tone::WARNING,
            ));
        }
        let total = n["total"].as_f64().unwrap_or(0.0);
        if total > 0.0 {
            let left: f64 = ["pending", "paused", "sending"]
                .iter()
                .filter_map(|k| n[*k].as_f64())
                .sum();
            parts.push(progress(
                (total - left) / total,
                Some(format!("{:.0} of {total:.0} done", total - left)),
            ));
            if left > 0.0 {
                let days = d["daysLeft"].as_u64().unwrap_or(0);
                let unit = if days == 1 { "day" } else { "days" };
                parts.push(text(
                    format!(
                        "About {days} {unit} to go, at most {} a day.",
                        count(&d["perDay"])
                    ),
                    "caption",
                ));
            }
        }
        let shown = [
            ("Sent", "sent"),
            ("Delivered", "delivered"),
            ("Replied", "replied"),
            ("Failed", "failed"),
            ("Skipped", "skipped"),
            ("Asked to stop", "optedOut"),
        ];
        parts.push(grid(
            140,
            shown.map(|(label, k)| kpi(label, count(&n[k]), None)),
        ));
        let url = self.api(&format!("broadcasts/{id}/status"));
        let buttons: Vec<Node> = list(&d, "actions")
            .iter()
            .filter_map(Value::as_str)
            .map(|a| {
                let then = vec![Action::Reload];
                let send = Action::send(
                    "POST",
                    url.clone(),
                    json!({ "action": a, "agree": true }),
                    "ask",
                    then,
                );
                match a {
                    "start" => button(
                        "Start sending",
                        "primary",
                        vec![Action::confirm(
                            "Start sending?",
                            "Everyone in it may be written to, and the message was read through.",
                            "Start",
                            vec![send],
                        )],
                    ),
                    "pause" => button("Pause", "primary", vec![send]),
                    "resume" => button("Go on", "primary", vec![send]),
                    _ => button(
                        "Cancel it",
                        "danger",
                        vec![Action::confirm(
                            "Cancel this send?",
                            "Who has not got it yet will not get it.",
                            "Cancel it",
                            vec![send],
                        )],
                    ),
                }
            })
            .collect();
        parts.push(row(buttons).set("wrap", true));
        parts.push(button("Read again", "text", vec![Action::Reload]));
        if !s(v, "message").is_empty() {
            parts.push(card(
                Some("Message"),
                [text(clipped(s(v, "message"), 1500), "body")],
            ));
        }
        Ok(Screen::new("crm-send", "Bulk send", column(parts)).form("ask", &[]))
    }
}
