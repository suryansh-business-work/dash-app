//! What is due: the first page, the reminders with their form, and the month's calendar with the Note Taker's card.

use super::{Form, Page, count, go, goto, list, s, saved};
use crate::leads::insights::LeadFilter;
use crate::leads::{meetings, reminders, reports, service};
use crate::rules::text as value;
use dashapp_sdui::ui::{badge, button, card, column, empty, kpi, row, tabs, text, timeline};
use dashapp_sdui::{Action, Condition, Node, Screen, tone};
use portal_engine::calendar::{
    add_days, day_label, first_day_of, last_day_of, month_name, parse_month, shift_month,
};
use portal_engine::clock::{Times, hour};
use portal_engine::error::{ApiError, ApiResult};
use serde_json::{Value, json};

/// The most lines the first page lists of what is due.
const DUE_SHOWN: usize = 15;
/// The Note Taker's four tabs.
pub const BUCKETS: [(&str, &str); 4] = [
    ("upcoming", "Upcoming"),
    ("live", "Live"),
    ("completed", "Completed"),
    ("failed", "Failed"),
];

/// The day of a dated thing on the organization's clock.
fn day_of<'t>(at: &'t str, times: &'t Times) -> &'t str {
    if at.len() == 10 {
        at
    } else {
        times.local(at).get(..10).unwrap_or_default()
    }
}

impl Page<'_> {
    /// A reminder, a follow-up or a meeting as a line of a timeline.
    pub fn line(&self, e: &Value, times: &Times, today: &str, with_day: bool) -> Value {
        let at = s(e, "dueAt");
        let day = day_of(at, times);
        let time = times.local(at).get(11..).map(hour).unwrap_or_default();
        let done = s(e, "status") == reminders::DONE;
        let meeting = s(e, "kind") == "meeting";
        let mut under: Vec<String> = vec![];
        if with_day {
            under.push(if day < today && !done && !meeting {
                format!("Overdue since {}", day_label(day))
            } else {
                day_label(day)
            });
        }
        under.extend([time, s(e, "leadName").to_owned()]);
        under.retain(|x| !x.is_empty());
        let colour = match (done, meeting) {
            (true, _) => tone::SUCCESS,
            (_, true) => tone::ACCENT,
            _ if day < today => tone::ERROR,
            _ => tone::INFO,
        };
        let (label, action) = match s(e, "kind") {
            "meeting" => ("Open", Action::navigate(format!("meeting/{}", s(e, "id")))),
            "followup" => ("Open", Action::navigate(format!("lead/{}", s(e, "lead")))),
            _ if done => (
                "Change",
                Action::navigate(format!("reminder/{}", s(e, "id"))),
            ),
            _ => (
                "Done",
                Action::send(
                    "POST",
                    self.api(&format!("reminders/{}/toggle", s(e, "id"))),
                    json!({}),
                    "done",
                    vec![Action::Reload],
                ),
            ),
        };
        json!({
            "title": s(e, "title"), "subtitle": under.join(" · "), "done": done, "tone": colour,
            "actionLabel": label, "onClick": [action],
        })
    }

    pub async fn home(&self) -> ApiResult<Screen> {
        let now = self.clock.now().await?;
        let (today, time) = now.split_once(' ').unwrap_or((&now, ""));
        let until = reminders::Filter {
            to: Some(add_days(today, 1)),
            status: Some(reminders::PENDING.into()),
            ..Default::default()
        };
        let every = LeadFilter::default();
        let (due, all, meets) = futures::try_join!(
            reminders::calendar(self.records, self.org, &until),
            reports::dashboard(self.records, self.org, &every),
            meetings::gather(self.records, self.org, None),
        )?;
        let due = list(&due, "items");
        let next: Vec<&Value> = meets
            .iter()
            .filter(|m| matches!(s(m, "bucket"), "upcoming" | "live") && s(m, "kind") == "meeting")
            .collect();
        let times = self
            .clock
            .read(
                due.iter()
                    .map(|e| s(e, "dueAt"))
                    .chain(next.iter().map(|m| s(m, "scheduledAt"))),
            )
            .await?;
        // A reminder of somebody else is theirs to do.
        let mine: Vec<&Value> = due
            .iter()
            .filter(|e| {
                let to = s(e, "assignedTo");
                (to.is_empty() || to.eq_ignore_ascii_case(&self.who.email))
                    && day_of(s(e, "dueAt"), &times) <= today
            })
            .collect();
        let hello = match time.get(..2).and_then(|h| h.parse::<u32>().ok()) {
            Some(0..=11) => "Good morning",
            Some(12..=16) => "Good afternoon",
            _ => "Good evening",
        };
        let first = self.who.name.split_whitespace().next().unwrap_or_default();
        let hello = if first.is_empty() {
            hello.to_owned()
        } else {
            format!("{hello}, {first}")
        };
        let totals = &all["totals"];
        let mut parts = vec![
            text(hello, "title"),
            text(day_label(today), "caption"),
            row([
                button("New lead", "primary", vec![Action::navigate("lead-new")]),
                go("New reminder", "reminder-new".into()),
            ]),
            dashapp_sdui::ui::grid(
                140,
                [
                    kpi("Due today", mine.len().to_string(), None),
                    kpi("Open leads", count(&totals["open"]), None),
                    kpi("Late follow-ups", count(&totals["overdueFollowUps"]), None),
                    kpi("Meetings ahead", next.len().to_string(), None),
                ],
            ),
        ];
        parts.push(if mine.is_empty() {
            empty(
                "Nothing is due",
                "Reminders and follow-ups for today show here.",
            )
        } else {
            let shown = mine
                .iter()
                .take(DUE_SHOWN)
                .map(|e| self.line(e, &times, today, true));
            let mut due = card(Some("Due today"), [timeline(shown)]);
            if mine.len() > DUE_SHOWN {
                due = due.child(goto(
                    &format!("{} more in the calendar", mine.len() - DUE_SHOWN),
                    "calendar".into(),
                ));
            }
            due
        });
        if !next.is_empty() {
            let mut next = next;
            next.sort_by_key(|m| meetings::when(m));
            let lines = next.iter().take(3).map(|m| {
                let when = times.label(s(m, "scheduledAt"));
                let under = [when.as_str(), s(&m["lead"], "name")];
                json!({
                    "title": s(m, "title"), "subtitle": super::joined(under), "tone": tone::ACCENT,
                    "actionLabel": "Open", "onClick": [Action::navigate(format!("meeting/{}", s(m, "id")))],
                })
            });
            parts.push(card(Some("Next meetings"), [timeline(lines)]));
        }
        Ok(Screen::new("crm-home", "Today", column(parts)).form("done", &[]))
    }

    pub async fn reminders(&self) -> ApiResult<Screen> {
        let now = self.clock.now().await?;
        let today = &now[..10];
        let all = reminders::list(self.records, self.org, &reminders::Filter::default()).await?;
        let all = list(&all, "items");
        let times = self.clock.read(all.iter().map(|e| s(e, "dueAt"))).await?;
        let part = |id: &'static str, of: Vec<&Value>, nothing: &str| {
            let node = if of.is_empty() {
                empty(nothing, "Add one with New reminder.")
            } else {
                card(
                    None,
                    [timeline(
                        of.into_iter()
                            .take(100)
                            .map(|e| self.line(e, &times, today, true)),
                    )],
                )
            };
            node.visible_when(Condition::eq("tab", id))
        };
        let late = |e: &&Value| day_of(s(e, "dueAt"), &times) <= today;
        let (done, open): (Vec<&Value>, Vec<&Value>) =
            all.iter().partition(|e| s(e, "status") == reminders::DONE);
        let (due, later): (Vec<&Value>, Vec<&Value>) = open.into_iter().partition(late);
        let done = done.into_iter().rev().collect();
        let root = column([
            go("New reminder", "reminder-new".into()),
            tabs(
                "tab",
                &[("due", "Due"), ("later", "Later"), ("done", "Done")],
            ),
            part("due", due, "Nothing is due"),
            part("later", later, "Nothing is coming up"),
            part("done", done, "Nothing is done yet"),
        ]);
        Ok(Screen::new("crm-reminders", "Reminders", root)
            .state("tab", "due")
            .form("done", &[]))
    }

    pub async fn reminder_form(&self, id: Option<&str>, lead: Option<&str>) -> ApiResult<Screen> {
        let was = match id {
            Some(id) => Some(reminders::one(self.records, self.org, id).await?),
            None => None,
        };
        let of = |k: &str| {
            was.as_ref()
                .and_then(|r| value(&r.values, k))
                .unwrap_or_default()
        };
        let due = of("dueAt");
        let times = self.clock.read([due.as_str()]).await?;
        let now = self.clock.now().await?;
        let start = if was.is_some() {
            times.local(&due).to_owned()
        } else {
            format!("{} 10:00", add_days(&now[..10], 1))
        };
        let (day, time) = start.split_once(' ').unwrap_or_default();
        let lead = match lead {
            Some(l) => Some(l.to_owned()),
            None => Some(of("lead")).filter(|l| !l.is_empty()),
        };
        let mut parts = vec![];
        if let Some(lead) = &lead {
            let l = service::lead(self.records, self.org, lead).await?;
            parts.push(goto(
                &format!("For {}", value(&l.values, "name").unwrap_or_default()),
                format!("lead/{lead}"),
            ));
        }
        let mut f = Form::new("reminder");
        f.text("title", "What to do", &of("title"))
            .text_at("day", "dueAt", "Day", day)
            .typed("date")
            .text("time", "Time (like 15:30)", time)
            .pick(
                "assignedTo",
                "For",
                &self.team().await?,
                &if was.is_some() {
                    of("assignedTo")
                } else {
                    self.who.email.clone()
                },
            )
            .text("notes", "Notes", &of("notes"))
            .long();
        let send = match id {
            Some(id) => f.send(
                "PUT",
                self.api(&format!("phone/reminders/{id}")),
                saved("Reminder saved"),
            ),
            None => {
                f.fixed("lead", lead.unwrap_or_default());
                f.send("POST", self.api("phone/reminders"), saved("Reminder added"))
            }
        };
        parts.extend(f.with_button("Save", send));
        if let Some(id) = id {
            let gone = Action::send(
                "DELETE",
                self.api(&format!("reminders/{id}")),
                json!({}),
                "reminder",
                saved("Reminder deleted"),
            );
            parts.push(button(
                "Delete",
                "danger",
                vec![Action::confirm(
                    "Delete this reminder?",
                    "",
                    "Delete",
                    vec![gone],
                )],
            ));
        }
        let title = if was.is_some() {
            "Reminder"
        } else {
            "New reminder"
        };
        Ok(f.on(Screen::new("crm-reminder", title, column(parts))))
    }

    pub async fn calendar(&self, month: Option<&str>) -> ApiResult<Screen> {
        let now = self.clock.now().await?;
        let today = &now[..10];
        let month = month.unwrap_or(&now[..7]);
        if parse_month(month).is_none() {
            return Err(ApiError::not_found("No such month."));
        }
        let (first, last) = (first_day_of(month), last_day_of(month));
        // A day more on both sides: the days here are of the organization's clock, not of UTC's.
        let wide = reminders::Filter {
            from: Some(add_days(&first, -1)),
            to: Some(add_days(&last, 1)),
            ..Default::default()
        };
        let (events, meets) = futures::try_join!(
            reminders::calendar(self.records, self.org, &wide),
            meetings::gather(self.records, self.org, None),
        )?;
        let mut events: Vec<Value> = list(&events, "items").to_vec();
        events.extend(meets.iter().filter(|m| s(m, "kind") == "meeting").map(|m| {
            json!({
                "kind": "meeting", "id": m["id"], "title": m["title"], "dueAt": m["scheduledAt"],
                "leadName": m["lead"]["name"], "status": m["status"],
            })
        }));
        let times = self
            .clock
            .read(events.iter().map(|e| s(e, "dueAt")))
            .await?;
        events.retain(|e| {
            let day = day_of(s(e, "dueAt"), &times);
            day >= first.as_str() && day <= last.as_str()
        });
        events.sort_by_key(|e| {
            let at = s(e, "dueAt");
            let local = times.local(at);
            (if local.is_empty() { at } else { local }).to_owned()
        });
        let mut parts = vec![
            self.note_taker_card(&meets),
            row([
                go("‹", format!("calendar/{}", shift_month(month, -1))),
                text(month_name(month), "heading"),
                go("›", format!("calendar/{}", shift_month(month, 1))),
            ]),
            go("New reminder", "reminder-new".into()),
        ];
        if events.is_empty() {
            parts.push(empty(
                "Nothing this month",
                "Reminders, follow-ups and meetings show here.",
            ));
        }
        parts.extend(
            events
                .chunk_by(|a, b| day_of(s(a, "dueAt"), &times) == day_of(s(b, "dueAt"), &times))
                .map(|day| {
                    let key = day_of(s(&day[0], "dueAt"), &times);
                    let title = if key == today {
                        format!("Today, {}", day_label(key))
                    } else {
                        day_label(key)
                    };
                    let lines = day.iter().map(|e| self.line(e, &times, today, false));
                    card(Some(&title), [timeline(lines)])
                }),
        );
        Ok(Screen::new("crm-calendar", "Calendar", column(parts)).form("done", &[]))
    }

    /// The Note Taker on the calendar: how many meetings of leads are in each of its tabs, and the way there.
    fn note_taker_card(&self, meets: &[Value]) -> Node {
        let counts = BUCKETS.iter().map(|(id, label)| {
            let n = meets.iter().filter(|m| s(m, "bucket") == *id).count();
            let colour = match *id {
                "live" if n > 0 => tone::SUCCESS,
                "failed" if n > 0 => tone::ERROR,
                _ => tone::NEUTRAL,
            };
            badge(format!("{label} {n}"), colour)
        });
        let node = card(
            Some("Note taker"),
            [
                text(
                    "It joins your Google Meet calls and writes the notes and action items.",
                    "caption",
                ),
                row(counts).set("wrap", true),
            ],
        );
        node.child(if self.notetaker {
            row([
                button(
                    "Schedule",
                    "primary",
                    vec![Action::navigate("notetaker/new")],
                ),
                go("All meetings", "notetaker".into()),
            ])
        } else {
            text(
                "Open a lead and use Send note taker. To see every meeting, ask your admin for the AI portal.",
                "caption",
            )
        })
    }
}
