//! The Note Taker in the CRM's phone app: its screens as server-driven UI (`sdui/README.md`), and what their forms and
//! lists call. Every read and change goes through the same [`Desk`] functions as the web page and the tools, so nobody
//! sees a meeting here that they cannot see there.
//!
//! `GET /api/o/{org}/notetaker/screens/{route}`: `home` (the four tabs), `new`, `meeting/{id}`, `meeting/{id}/edit`,
//! `meeting/{id}/transcript`, `meeting/{id}/words`. Under `/api/o/{org}/notetaker/phone/`: `GET` and `POST meetings`,
//! `PUT meetings/{id}/notes`, `GET meetings/{id}/transcript`, and the files `GET meetings/{id}/notes.md` and
//! `GET meetings/{id}/notes-and-transcript.md`.

use super::actions::ScheduleInput;
use super::notes::{ActionItem, Notes};
use super::transcript;
use crate::desk::{Desk, Member, bad_field, pick};
use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, put};
use axum::{Json, Router};
use dashapp_sdui::form::Form;
use dashapp_sdui::ui::{
    self, badge, banner, button, card, column, filter, link, row, search, tabs, text,
};
use dashapp_sdui::{Action, Badge, Condition, ListItem, Node, Screen, list_page, signal, tone};
use portal_engine::clock::{Clock, Times};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

type Texts = HashMap<String, String>;
type Answer = ApiResult<Json<Value>>;

const TABS: [(&str, &str); 4] = [
    ("upcoming", "Upcoming"),
    ("live", "Live"),
    ("completed", "Completed"),
    ("failed", "Failed"),
];
const PAGE: i64 = 25;
/// Lines of a transcript on one page, as the web page has them.
const LINES: u64 = 100;
/// Empty action items at the end of the form, to add some.
const MORE_ITEMS: usize = 3;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/notetaker/{path}");
    Router::new()
        .route(&at("screens/{*route}"), get(screen))
        .route(&at("phone/meetings"), get(meetings).post(schedule))
        .route(&at("phone/meetings/{id}/notes"), put(save_notes))
        .route(&at("phone/meetings/{id}/transcript"), get(lines))
        .route(&at("phone/meetings/{id}/notes.md"), get(notes_file))
        .route(
            &at("phone/meetings/{id}/notes-and-transcript.md"),
            get(whole_file),
        )
}

async fn screen(Member(d): Member, Path(at): Path<Texts>) -> Answer {
    let route = at.get("route").map_or("", String::as_str);
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    let of = |id: &str| d.clone().with_id(id);
    let shown = match parts.as_slice() {
        ["home"] => d.phone_home().await?,
        ["new"] => d.phone_schedule().await?,
        ["meeting", id] => of(id).phone_meeting().await?,
        ["meeting", id, "edit"] => of(id).phone_notes_form().await?,
        ["meeting", id, "transcript"] => of(id).phone_transcript().await?,
        ["meeting", id, "words"] => of(id).phone_words_form().await?,
        _ => return Err(ApiError::not_found("No such screen.")),
    };
    shown
        .checked()
        .map(Json)
        .map_err(|e| ApiError::internal(&e))
}

fn s<'v>(v: &'v Value, key: &str) -> &'v str {
    v[key].as_str().unwrap_or_default()
}

fn list<'v>(v: &'v Value, key: &str) -> &'v [Value] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

fn go(label: &str, route: String) -> Node {
    button(label, "secondary", vec![Action::navigate(route)])
}

fn saved(said: &str) -> Vec<Action> {
    vec![Action::toast(said, tone::SUCCESS), Action::Back]
}

/// Where a meeting stands, in a word or two.
fn state_of(m: &Value) -> (&'static str, &'static str) {
    match s(m, "status") {
        "scheduled" => ("Booked", tone::INFO),
        "queued" => ("About to join", tone::INFO),
        "joining" => ("Joining", tone::ACCENT),
        "waiting-admission" => ("Waiting to be let in", tone::WARNING),
        "recording" => ("Listening", tone::SUCCESS),
        "processing" => ("Writing the notes", tone::ACCENT),
        "completed" => match s(m, "notesStatus") {
            "failed" => ("Notes failed", tone::ERROR),
            "generating" => ("Writing the notes", tone::ACCENT),
            _ => ("Completed", tone::SUCCESS),
        },
        "cancelled" => ("Cancelled", tone::NEUTRAL),
        _ => ("Failed", tone::ERROR),
    }
}

fn options(list: &Value) -> Vec<(String, String)> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|o| (s(o, "value").to_owned(), s(o, "label").to_owned()))
        .collect()
}

fn joined<'t>(parts: impl IntoIterator<Item = &'t str>) -> String {
    let said: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    said.join(" · ")
}

/// The lists of the notes: how they are sent, what they are called, and what is in them.
fn lists(n: &Notes) -> [(&'static str, &'static str, &Vec<String>); 8] {
    [
        ("decisions", "Decisions", &n.decisions),
        ("requirements", "Requirements", &n.requirements),
        ("objections", "Objections", &n.objections),
        ("commitments", "Commitments", &n.commitments),
        ("followUps", "Follow-ups", &n.follow_ups),
        ("blockers", "Blockers", &n.blockers),
        ("completedWork", "Completed work", &n.completed_work),
        ("outputs", "Outputs", &n.outputs),
    ]
}

impl Desk {
    fn phone_api(&self, path: &str) -> String {
        format!("/api/o/{}/notetaker/{path}", self.org)
    }

    async fn clock(&self) -> ApiResult<Clock<'_>> {
        Clock::of(&self.records, &self.org).await
    }

    async fn phone_home(&self) -> ApiResult<Screen> {
        let set = self.notetaker_options().await?;
        // Asked for what the tabs hold only.
        let held = self.list_meetings(&HashMap::new()).await?;
        let named: Vec<(&str, String)> = TABS
            .iter()
            .map(|(id, label)| (*id, format!("{label} ({})", held["counts"][*id])))
            .collect();
        let named: Vec<(&str, &str)> = named.iter().map(|(i, l)| (*i, l.as_str())).collect();
        let live = held["counts"]["live"].as_i64().unwrap_or(0) > 0;
        let mut scopes = vec![("mine", "My meetings")];
        if set["allowSharing"] == true {
            scopes.push(("shared", "Shared with me"));
        }
        let params = json!({ "bucket": signal("tab"), "q": signal("q"), "scope": signal("scope") });
        let mut parts = vec![button(
            "Schedule",
            "primary",
            vec![Action::navigate("notetaker/new")],
        )];
        if set["enabled"] != true {
            parts.push(banner(
                "The note taker is switched off for this organization.",
                tone::WARNING,
            ));
        }
        parts.extend([
            tabs("tab", &named),
            ui::list(
                "meetings",
                &self.phone_api("phone/meetings"),
                params,
                "No meeting here",
                &[],
            )
            .set("search", search("q", "Title, lead or person"))
            .set("filters", [filter("scope", "Whose", &scopes)]),
        ]);
        Ok(Screen::new("notetaker", "Note taker", column(parts))
            .state("tab", if live { "live" } else { "upcoming" })
            .state("q", "")
            .state("scope", ""))
    }

    async fn phone_schedule(&self) -> ApiResult<Screen> {
        let set = self.notetaker_options().await?;
        let told = [
            (String::new(), "Not yet".to_owned()),
            ("yes".to_owned(), "Yes, everyone knows".to_owned()),
        ];
        let uses = options(&set["uses"]);
        let first = uses.first().map_or("", |u| u.0.as_str()).to_owned();
        let mut f = Form::new("book");
        f.text("title", "Title", "")
            .text("meetUrl", "Google Meet link", "")
            .text_at("day", "scheduledAt", "Day (empty: join now)", "")
            .typed("date")
            .text("time", "Time (like 15:30)", "")
            .pick("use", "Kind of meeting", &uses, &first)
            .pick(
                "language",
                "Language",
                &options(&set["languages"]),
                s(&set, "defaultLanguage"),
            )
            .pick("consent", "Does everyone know it is recorded?", &told, "");
        let mut then = saved("The note taker is booked");
        then.push(Action::navigate("$event.route"));
        let send = f.send("POST", self.phone_api("phone/meetings"), then);
        let nodes = f.with_button("Schedule", send);
        Ok(f.on(Screen::new(
            "notetaker-new",
            "Schedule the note taker",
            column(nodes),
        )))
    }

    async fn phone_meeting(&self) -> ApiResult<Screen> {
        let m = self.meeting_detail().await?;
        let times = self.clock().await?.read([s(&m, "scheduledAt")]).await?;
        let id = &self.id;
        let (word, colour) = state_of(&m);
        let under = joined([times.label(s(&m, "scheduledAt")).as_str(), s(&m, "owner")]);
        let mut parts = vec![
            text(s(&m, "title"), "title"),
            row([badge(word, colour)]),
            text(under, "caption"),
        ];
        let about = &m["linked"];
        if s(about, "portal") == "crm" && s(about, "module") == "leads" {
            let to = vec![Action::navigate(format!("lead/{}", s(about, "id")))];
            parts.push(link(s(about, "label"), to));
        }
        for key in ["failureReason", "notesError"] {
            if !s(&m, key).is_empty() {
                parts.push(banner(s(&m, key), tone::ERROR));
            }
        }
        let may = |what: &str| list(&m, "actions").iter().any(|a| a == what);
        parts.extend(self.phone_steps(&m));
        let notes: Option<Notes> = serde_json::from_value(m["notes"].clone()).unwrap_or(None);
        let notes = notes.filter(|n| !n.is_empty());
        if may("export") {
            let file = |label: &str, name: &str| {
                let url = self.phone_api(&format!("phone/meetings/{id}/{name}"));
                button(label, "secondary", vec![Action::OpenUrl { url }])
            };
            let mut files = vec![];
            if notes.is_some() {
                files.push(file("Share the notes", "notes.md"));
            }
            if m["transcriptLines"].as_i64().unwrap_or(0) > 0 {
                files.push(go(
                    "Transcript",
                    format!("notetaker/meeting/{id}/transcript"),
                ));
                files.push(file("Share with transcript", "notes-and-transcript.md"));
            }
            parts.push(row(files).set("wrap", true));
        }
        if let Some(n) = notes {
            parts.extend(shown_notes(&n));
        }
        if s(&m, "status") == "completed" && m["canChange"] == true {
            parts.push(go("Edit the notes", format!("notetaker/meeting/{id}/edit")));
        }
        if m["active"] == true || matches!(s(&m, "status"), "queued" | "processing") {
            parts.push(button("Refresh", "text", vec![Action::Reload]));
        }
        Ok(Screen::new("notetaker-meeting", "Meeting", column(parts)).form("step", &[]))
    }

    /// The buttons of what may be done with the meeting now, for those who may change it.
    fn phone_steps(&self, m: &Value) -> Vec<Node> {
        if m["canChange"] != true {
            return vec![];
        }
        let id = &self.id;
        let step = |what: &str, said: &str| {
            Action::send(
                "POST",
                self.phone_api(&format!("meetings/{id}/{what}")),
                json!({}),
                "step",
                vec![Action::toast(said, tone::SUCCESS), Action::Reload],
            )
        };
        let asked = |title: &str, text: &str, label: &str, then: Action| {
            Action::confirm(title, text, label, vec![then])
        };
        let mut nodes = vec![];
        if s(m, "notesStatus") == "ready" && list(m, "actions").iter().any(|a| a == "review") {
            nodes.push(banner(
                "Read the notes, correct them where needed, then approve them. A lead gets them after that.",
                tone::INFO,
            ));
        }
        // What to do next comes first.
        let mut steps: Vec<&str> = list(m, "actions")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        steps.sort_by_key(|a| !matches!(*a, "join-now" | "review" | "retry"));
        let buttons = steps.into_iter().filter_map(|a| {
            let (label, look, action) = match a {
                "join-now" => ("Join now", "primary", step("join", "On its way")),
                "review" => ("Approve the notes", "primary", step("review", "Notes approved")),
                "retry" => ("Try again", "primary", step("retry", "On its way")),
                "regenerate" => (
                    "Write again",
                    "text",
                    asked(
                        "Write the notes again?",
                        "The notes are written anew from the transcript; what was changed by hand is lost.",
                        "Write again",
                        step("regenerate", "The notes are written again"),
                    ),
                ),
                "cancel" => (
                    "Cancel",
                    "text",
                    asked(
                        "Cancel this meeting?",
                        "The note taker will not join.",
                        "Cancel it",
                        step("cancel", "Cancelled"),
                    ),
                ),
                "stop" => (
                    "Stop",
                    "danger",
                    asked(
                        "Stop listening?",
                        "The note taker leaves and writes notes of what it heard.",
                        "Stop",
                        step("stop", "It is leaving the meeting"),
                    ),
                ),
                "add-transcript" => (
                    "Paste a transcript",
                    "secondary",
                    Action::navigate(format!("notetaker/meeting/{id}/words")),
                ),
                "delete" => (
                    "Delete",
                    "danger",
                    asked(
                        "Delete this meeting?",
                        "Its notes and transcript go with it.",
                        "Delete",
                        Action::send(
                            "DELETE",
                            self.phone_api(&format!("meetings/{id}")),
                            json!({}),
                            "step",
                            saved("Meeting deleted"),
                        ),
                    ),
                ),
                _ => return None,
            };
            Some(button(label, look, vec![action]).set("busy", "step.busy"))
        });
        nodes.push(row(buttons).set("wrap", true));
        nodes
    }

    async fn phone_notes_form(&self) -> ApiResult<Screen> {
        self.meeting_writable().await?;
        let m = self.meeting_detail().await?;
        if s(&m, "status") != "completed" {
            return Ok(Screen::new(
                "notetaker-edit",
                "Edit the notes",
                banner("Notes can be edited once the meeting is over.", tone::INFO),
            ));
        }
        let n: Option<Notes> = serde_json::from_value(m["notes"].clone()).unwrap_or(None);
        let n = n.unwrap_or_default();
        let mut f = Form::new("notes");
        f.text_at("summary", "notes", "Summary", &n.summary).long();
        let done = [("no", "To do"), ("yes", "Done")].map(|(v, l)| (v.to_owned(), l.to_owned()));
        let mut items = vec![];
        for i in 0..n.action_items.len() + MORE_ITEMS {
            let a = n.action_items.get(i).cloned().unwrap_or_default();
            let new = i >= n.action_items.len();
            let label = if new {
                "New action item".to_owned()
            } else {
                format!("Action item {}", i + 1)
            };
            let key = |part: &str| format!("item{i}.{part}");
            // A new one shows after something was typed in the one before it.
            let after = (i > n.action_items.len()).then(|| format!("notes.item{}.text", i - 1));
            let show = |f: &mut Form| {
                if let Some(before) = &after {
                    f.but(|x| x.visible_when(Condition::not_empty(before)));
                }
            };
            f.text(&key("text"), &label, &a.text).long();
            show(&mut f);
            f.text(&key("owner"), "Who does it", &a.owner);
            show(&mut f);
            f.text(&key("due"), "By when", &a.due);
            show(&mut f);
            f.pick(
                &key("done"),
                "Done?",
                &done,
                if a.done { "yes" } else { "no" },
            );
            show(&mut f);
            items.push(json!({
                "text": f.apart(&key("text")), "owner": f.apart(&key("owner")), "due": f.apart(&key("due")),
                "done": f.apart(&key("done")),
            }));
        }
        f.fixed("items", items);
        for (key, label, has) in lists(&n) {
            f.text(key, &format!("{label} (one on each line)"), &has.join("\n"))
                .long();
        }
        let url = self.phone_api(&format!("phone/meetings/{}/notes", self.id));
        let send = f.send("PUT", url, saved("Notes saved"));
        let nodes = f.with_button("Save", send);
        Ok(f.on(Screen::new(
            "notetaker-edit",
            "Edit the notes",
            column(nodes),
        )))
    }

    async fn phone_transcript(&self) -> ApiResult<Screen> {
        let m = self.meeting_readable().await?;
        let title = crate::util::text_or(&m.values, "title");
        let list = ui::list(
            "lines",
            &self.phone_api(&format!("phone/meetings/{}/transcript", self.id)),
            json!({ "q": signal("q") }),
            "No line has these words",
            &[],
        )
        .set("pageSize", LINES)
        .set("search", search("q", "Search the words"));
        let root = column([text(title, "heading"), list]);
        Ok(Screen::new("notetaker-transcript", "Transcript", root).state("q", ""))
    }

    async fn phone_words_form(&self) -> ApiResult<Screen> {
        self.meeting_writable().await?;
        let mut f = Form::new("words");
        f.text_at("text", "transcript", "What was said", "").long();
        let url = self.phone_api(&format!("meetings/{}/transcript", self.id));
        let send = f.send("POST", url, saved("The notes are written"));
        let mut nodes = vec![text(
            "Paste the transcript, one line for each thing said, like “Asha: we start on Monday”.",
            "caption",
        )];
        nodes.extend(f.with_button("Write the notes", send));
        Ok(f.on(Screen::new(
            "notetaker-words",
            "Paste a transcript",
            column(nodes),
        )))
    }

    async fn phone_file(&self, with_transcript: bool) -> ApiResult<Response> {
        let file = self.export_meeting(None, with_transcript).await?;
        let content = s(&file, "content").as_bytes().to_vec();
        let mime = "text/markdown; charset=utf-8";
        Ok(files::made(s(&file, "fileName"), mime, content))
    }
}

fn shown_notes(n: &Notes) -> Vec<Node> {
    let mut parts = vec![];
    if !n.summary.is_empty() {
        parts.push(card(Some("Summary"), [text(&n.summary, "body")]));
    }
    if !n.action_items.is_empty() {
        let items = n.action_items.iter().map(|a| {
            let mark = if a.done { "✓" } else { "○" };
            let mut lines = vec![text(format!("{mark} {}", a.text), "body")];
            let under = joined([a.owner.as_str(), a.due.as_str()]);
            if !under.is_empty() {
                lines.push(text(under, "caption"));
            }
            column(lines).set("gap", 2)
        });
        parts.push(card(Some("Action items"), items));
    }
    for (_, label, has) in lists(n) {
        if !has.is_empty() {
            let lines = has.iter().map(|x| text(format!("• {x}"), "body"));
            parts.push(card(Some(label), lines));
        }
    }
    parts
}

fn row_of(m: &Value, times: &Times) -> ListItem {
    let (word, colour) = state_of(m);
    let shared = if m["sharedWithMe"] == true {
        "Shared with you"
    } else {
        ""
    };
    let when = times.label(s(m, "scheduledAt"));
    ListItem {
        id: s(m, "id").to_owned(),
        title: s(m, "title").to_owned(),
        subtitle: Some(joined([when.as_str(), s(&m["linked"], "label")])).filter(|x| !x.is_empty()),
        meta: [s(m, "owner"), shared]
            .into_iter()
            .filter(|x| !x.is_empty())
            .map(str::to_owned)
            .collect(),
        badge: Some(Badge::new(word, colour)),
        on_click: vec![Action::navigate(format!(
            "notetaker/meeting/{}",
            s(m, "id")
        ))],
        ..Default::default()
    }
}

async fn meetings(Member(d): Member, Query(q): Query<Texts>) -> Answer {
    let mut q = q;
    q.insert("pageSize".into(), PAGE.to_string());
    let found = d.list_meetings(&q).await?;
    let rows = list(&found, "items");
    let times = d
        .clock()
        .await?
        .read(rows.iter().map(|m| s(m, "scheduledAt")))
        .await?;
    let n = |k: &str| found[k].as_u64().unwrap_or(0);
    let items = rows.iter().map(|m| row_of(m, &times)).collect();
    Ok(Json(list_page(items, n("total"), n("page"), n("pageSize"))))
}

/// The schedule form as the phone sends it: texts.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Booking {
    title: String,
    meet_url: String,
    day: String,
    time: String,
    #[serde(rename = "use")]
    kind: String,
    language: String,
    consent: String,
}

fn said(text: String) -> Option<String> {
    Some(text).filter(|t| !t.trim().is_empty())
}

async fn schedule(
    Member(d): Member,
    Json(b): Json<Booking>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let at = if b.day.trim().is_empty() {
        None
    } else {
        let at = d.clock().await?.at(&b.day, &b.time).await?;
        let why = "Give the day like 2026-12-31 and the time like 15:30.";
        Some(at.ok_or_else(|| bad_field("scheduledAt", why))?)
    };
    let input = ScheduleInput {
        title: b.title,
        meet_url: said(b.meet_url),
        scheduled_at: at,
        language: said(b.language),
        r#use: said(b.kind),
        consent: b.consent == "yes",
        ..ScheduleInput::default()
    };
    let m = d.schedule_meeting(&input).await?;
    let route = format!("notetaker/meeting/{}", s(&m, "id"));
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": m["id"], "route": route })),
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Item {
    text: String,
    owner: String,
    due: String,
    done: String,
}

/// The notes as the phone's form sends them: each list a text with one point on each line.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct NotesForm {
    summary: String,
    items: Vec<Item>,
    decisions: String,
    requirements: String,
    objections: String,
    commitments: String,
    follow_ups: String,
    blockers: String,
    completed_work: String,
    outputs: String,
}

fn points(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

impl From<NotesForm> for Notes {
    fn from(f: NotesForm) -> Self {
        Self {
            summary: f.summary,
            // An item whose words were taken out is gone.
            action_items: f
                .items
                .into_iter()
                .filter(|i| !i.text.trim().is_empty())
                .map(|i| ActionItem {
                    text: i.text.split_whitespace().collect::<Vec<_>>().join(" "),
                    owner: i.owner,
                    due: i.due,
                    done: i.done == "yes",
                })
                .collect(),
            decisions: points(&f.decisions),
            requirements: points(&f.requirements),
            objections: points(&f.objections),
            commitments: points(&f.commitments),
            follow_ups: points(&f.follow_ups),
            blockers: points(&f.blockers),
            completed_work: points(&f.completed_work),
            outputs: points(&f.outputs),
        }
    }
}

async fn save_notes(Member(d): Member, Json(f): Json<NotesForm>) -> Answer {
    Ok(Json(d.put_notes(&f.into()).await?))
}

async fn lines(Member(d): Member, Query(q): Query<Texts>) -> Answer {
    let found = d.read_transcript(&q).await?;
    let page = pick(&q, "page").and_then(|p| p.parse().ok()).unwrap_or(0);
    let items = list(&found, "items")
        .iter()
        .map(|l| ListItem {
            id: format!("{}-{}", l["seg"], l["n"]),
            title: s(l, "text").to_owned(),
            subtitle: said(s(l, "speaker").to_owned()),
            trailing: l["startMs"].as_i64().map(transcript::stamp),
            ..Default::default()
        })
        .collect();
    let total = found["total"].as_u64().unwrap_or(0);
    Ok(Json(list_page(items, total, page, LINES)))
}

async fn notes_file(Member(d): Member) -> ApiResult<Response> {
    d.phone_file(false).await
}

async fn whole_file(Member(d): Member) -> ApiResult<Response> {
    d.phone_file(true).await
}
