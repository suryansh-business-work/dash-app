//! The other sides of a lead, each a screen of its own: its quality with the reasons, the assistant, the WhatsApp chat,
//! pictures, surveys, social chats and forms, website pages, and the leads near it.

use super::{Form, Page, goto, joined, list, s, saved};
use crate::leads::{ai, media, nearby, service, social, surveys, website, whatsapp};
use crate::quality::engine;
use crate::rules::text as value;
use dashapp_sdui::ui::{
    self, badge, banner, button, card, column, empty, grid, image, key_values, kpi, progress, row,
    text,
};
use dashapp_sdui::{Action, Node, Screen, tone};
use portal_engine::error::{ApiError, ApiResult};
use serde_json::{Value, json};

/// The screens the lead's last tab opens: the end of the route, the name, and what is there.
const MORE: [(&str, &str, &str); 8] = [
    (
        "quality",
        "Lead quality",
        "The score and what it is made of",
    ),
    (
        "ask",
        "Ask AI",
        "Questions about this lead, email drafts and reminders",
    ),
    (
        "whatsapp",
        "WhatsApp chat",
        "Read and answer their messages",
    ),
    ("files", "Pictures", "Logos and photos, with the camera"),
    ("surveys", "Surveys", "Send a survey and read the answers"),
    (
        "social",
        "Social chats and forms",
        "What they wrote to your pages and website",
    ),
    ("website", "Website", "The pages read from their website"),
    ("nearby", "Nearby", "Other leads around this one"),
];
const RADII: [&str; 4] = ["2", "5", "10", "25"];
/// The most characters of a website page the phone shows.
const PAGE_SHOWN: usize = 6000;

pub fn clipped(t: &str, most: usize) -> String {
    if t.chars().count() <= most {
        return t.to_owned();
    }
    let mut out: String = t.chars().take(most).collect();
    out.push('…');
    out
}

/// A button that sends something and reads the screen again.
pub fn press(label: &str, look: &str, method: &str, url: String, body: Value, said: &str) -> Node {
    let then = vec![Action::toast(said, tone::SUCCESS), Action::Reload];
    button(
        label,
        look,
        vec![Action::send(method, url, body, "ask", then)],
    )
    .set("busy", "ask.busy")
}

fn evidence(status: &str) -> (&str, &str) {
    match status {
        "verified" => ("Proven", tone::SUCCESS),
        "failed" | "rejected" => ("Not met", tone::ERROR),
        _ => ("Not checked yet", tone::NEUTRAL),
    }
}

/// The answers and questions of a conversation with the assistant as cards, the newest on top.
pub fn talk(messages: &[Value], buttons: impl Fn(&Value, &Value) -> Vec<Node>) -> Vec<Node> {
    messages
        .iter()
        .rev()
        .map(|m| {
            let who = if s(m, "role") == "USER" {
                "You"
            } else {
                "Assistant"
            };
            let mut lines = vec![text(s(m, "content"), "body")];
            for a in list(m, "actions") {
                lines.extend(buttons(m, a));
            }
            card(Some(who), lines)
        })
        .collect()
}

impl Page<'_> {
    pub fn lead_more(id: &str) -> Vec<Node> {
        MORE.iter()
            .map(|(to, name, about)| {
                column([
                    goto(name, format!("lead/{id}/{to}")),
                    text(*about, "caption"),
                ])
                .set("gap", 2)
            })
            .collect()
    }

    /// The name of a live lead, on top of each of these screens.
    async fn named_lead(&self, id: &str) -> ApiResult<(String, Vec<Node>)> {
        let l = service::lead(self.records, self.org, id).await?;
        let name = value(&l.values, "name").unwrap_or_default();
        Ok((
            name.clone(),
            vec![goto(&format!("‹ {name}"), format!("lead/{id}"))],
        ))
    }

    fn asking(id: &str, title: &str, parts: Vec<Node>) -> Screen {
        Screen::new(id, title, column(parts)).form("ask", &[])
    }

    pub async fn lead_quality(&self, id: &str) -> ApiResult<Screen> {
        let (_, mut parts) = self.named_lead(id).await?;
        let lead = engine::lead(self.records, self.org, id).await?;
        let v = engine::details(self.records, self.org, &lead).await?;
        let r = if v["result"].is_object() {
            &v["result"]
        } else {
            &v["current"]
        };
        let of = |k: &str| r[k].as_f64().unwrap_or(0.0);
        parts.push(grid(
            140,
            [
                kpi(
                    "Score",
                    format!("{:.0} of {:.0}", of("score"), of("maxScore")),
                    Some(s(r, "classificationLabel").to_owned()).filter(|t| !t.is_empty()),
                ),
                kpi(
                    "Could become",
                    format!("{:.0}", of("potentialScore")),
                    Some("when all is proven".into()),
                ),
                kpi("Proven", format!("{:.0}", of("verifiedItems")), None),
                kpi(
                    "Not checked yet",
                    format!("{:.0}", of("pendingItems")),
                    None,
                ),
            ],
        ));
        if v["stale"] == true {
            parts.push(banner(
                "The rules changed after this score. Recalculate it.",
                tone::WARNING,
            ));
        }
        let url = self.api(&format!("leads/{id}/quality/recalculate"));
        parts.push(
            row([
                press(
                    "Recalculate",
                    "primary",
                    "POST",
                    url.clone(),
                    json!({}),
                    "Score is up to date",
                ),
                press(
                    "Check online too",
                    "secondary",
                    "POST",
                    url,
                    json!({ "external": true }),
                    "Checked",
                ),
            ])
            .set("wrap", true),
        );
        let rows = list(&v, "items");
        for c in list(r, "criteria") {
            let (max, earned) = (
                c["max"].as_f64().unwrap_or(0.0),
                c["earned"].as_f64().unwrap_or(0.0),
            );
            let part = if max > 0.0 { earned / max } else { 0.0 };
            let mut lines = vec![progress(
                part,
                Some(format!("{earned:.0} of {max:.0} points")),
            )];
            for i in list(c, "items") {
                let (word, colour) = evidence(s(i, "status"));
                let why = rows
                    .iter()
                    .find(|x| s(x, "key") == s(i, "key"))
                    .map_or("", |x| s(&x["evidence"], "note"));
                let why = if why.is_empty() {
                    s(i, "guidance")
                } else {
                    why
                };
                lines.push(
                    row([text(s(i, "name"), "label"), badge(word, colour)]).set("wrap", true),
                );
                if !why.is_empty() {
                    lines.push(text(why, "caption"));
                }
            }
            parts.push(card(Some(s(c, "name")), lines));
        }
        Ok(Self::asking("crm-lead-quality", "Lead quality", parts))
    }

    pub async fn lead_ask(&self, id: &str) -> ApiResult<Screen> {
        let (name, mut parts) = self.named_lead(id).await?;
        let v = ai::thread(self.records, self.org, id, &self.who.email).await?;
        let messages = list(&v, "messages");
        let mut f = Form::new("ask");
        f.text("message", &format!("Ask about {name}"), "").long();
        let send = f.send(
            "POST",
            self.api(&format!("leads/{id}/ai")),
            vec![Action::Reload],
        );
        parts.extend(f.with_button("Ask", send));
        if messages.is_empty() {
            parts.push(empty(
                "Nothing asked yet",
                "It answers from the notes, emails, calls, reminders and website pages of this lead.",
            ));
        } else {
            parts.extend(talk(messages, |m, a| self.proposal(id, m, a)));
            parts.push(self.clear_button(&format!("leads/{id}/ai")));
        }
        Ok(f.on(Screen::new("crm-lead-ask", "Ask AI", column(parts))))
    }

    /// Starts the conversation over.
    pub fn clear_button(&self, path: &str) -> Node {
        let then = vec![Action::Reload];
        let gone = Action::send("DELETE", self.api(path), json!({}), "ask", then);
        let ask = Action::confirm(
            "Start over?",
            "The questions and answers go.",
            "Start over",
            vec![gone],
        );
        button("Start over", "text", vec![ask])
    }

    /// What the assistant proposes: a reminder can be added at once, an email is read first.
    fn proposal(&self, id: &str, m: &Value, a: &Value) -> Vec<Node> {
        let p = &a["payload"];
        let what = match s(a, "type") {
            ai::EMAIL_DRAFT => format!("Email draft: {}\n{}", s(p, "subject"), s(p, "body")),
            ai::CREATE_REMINDER => format!("New reminder: {}", s(p, "title")),
            _ => joined(["Change a reminder", s(p, "title"), s(p, "status")]),
        };
        let mut nodes = vec![text(what, "body")];
        match s(a, "status") {
            ai::PROPOSED => {
                let url = self.api(&format!(
                    "phone/leads/{id}/ai/{}/{}",
                    s(m, "id"),
                    s(a, "id")
                ));
                let yes = if s(a, "type") == ai::EMAIL_DRAFT {
                    "Send it"
                } else {
                    "Do it"
                };
                let mut buttons = vec![];
                if s(a, "type") != ai::EMAIL_DRAFT || !s(p, "to").is_empty() {
                    let then = vec![Action::toast("Done", tone::SUCCESS), Action::Reload];
                    let send =
                        Action::send("POST", url.clone(), json!({ "do": true }), "ask", then);
                    let act = if s(a, "type") == ai::EMAIL_DRAFT {
                        Action::confirm(&format!("Send to {}?", s(p, "to")), "", "Send", vec![send])
                    } else {
                        send
                    };
                    buttons.push(button(yes, "primary", vec![act]));
                }
                buttons.push(press(
                    "No thanks",
                    "text",
                    "POST",
                    url,
                    json!({ "do": false }),
                    "Left out",
                ));
                nodes.push(row(buttons));
            }
            ai::DONE => nodes.push(badge("Done", tone::SUCCESS)),
            _ => nodes.push(badge("Left out", tone::NEUTRAL)),
        }
        nodes
    }

    pub async fn lead_whatsapp(&self, id: &str) -> ApiResult<Screen> {
        let (_, mut parts) = self.named_lead(id).await?;
        let v = whatsapp::thread(self.records, self.org, id).await?;
        let numbers = list(&v, "numbers");
        let title = "WhatsApp chat";
        if numbers.is_empty() {
            parts.push(banner(
                "This lead has no WhatsApp number yet.",
                tone::WARNING,
            ));
            return Ok(Screen::new("crm-lead-whatsapp", title, column(parts)));
        }
        let open = numbers
            .iter()
            .any(|n| n["windowOpen"] == true && n["optedOut"] != true);
        let barred = v["doNotContact"] == true;
        let url = self.api(&format!("phone/leads/{id}/whatsapp"));
        parts.push(ui::chat(
            &url,
            (open && !barred).then_some((url.as_str(), "chat.body")),
            &[],
        ));
        if barred {
            parts.push(banner(
                "This lead asked not to be contacted.",
                tone::WARNING,
            ));
        } else {
            if !open {
                parts.push(banner(
                    "They have not written in the last 24 hours, so WhatsApp takes only an approved template.",
                    tone::INFO,
                ));
            }
            let ready = list(&v, "templates")
                .iter()
                .filter(|t| s(t, "status") == "approved");
            let lines: Vec<Node> = ready
                .map(|t| {
                    let to = format!("lead/{id}/whatsapp/{}/{}", s(t, "name"), s(t, "language"));
                    column([goto(s(t, "name"), to), text(s(t, "body"), "caption")]).set("gap", 2)
                })
                .collect();
            if !lines.is_empty() {
                parts.push(card(Some("Send a template"), lines));
            }
        }
        Ok(Screen::new("crm-lead-whatsapp", title, column(parts))
            .state("chat.body", "")
            .state("chat.body.busy", false))
    }

    pub async fn whatsapp_template(
        &self,
        id: &str,
        name: &str,
        language: &str,
    ) -> ApiResult<Screen> {
        let (_, mut parts) = self.named_lead(id).await?;
        let v = whatsapp::thread(self.records, self.org, id).await?;
        let known = list(&v, "templates").iter().find(|t| {
            s(t, "name") == name && s(t, "language") == language && s(t, "status") == "approved"
        });
        let t = known.ok_or_else(|| ApiError::not_found("This template is not there any more."))?;
        let numbers: Vec<(String, String)> = list(&v, "numbers")
            .iter()
            .filter(|n| n["optedOut"] != true)
            .map(|n| {
                (
                    s(n, "number").to_owned(),
                    joined([s(n, "name"), s(n, "number")]),
                )
            })
            .collect();
        let Some((first, _)) = numbers.first().cloned() else {
            parts.push(banner("They asked for no more messages.", tone::WARNING));
            return Ok(Screen::new("crm-whatsapp-template", name, column(parts)));
        };
        parts.push(card(None, [text(s(t, "body"), "body")]));
        let mut f = Form::new("template");
        f.pick("to", "To", &numbers, &first);
        let count = t["variables"].as_u64().unwrap_or(0);
        let mut variables = vec![];
        for n in 0..usize::try_from(count).unwrap_or(0) {
            let key = format!("v{n}");
            let label = match t["variableNames"][n].as_str() {
                Some(word) => word.to_owned(),
                None => format!("In place of {{{{{}}}}}", n + 1),
            };
            f.text_at(&key, "variables", &label, "");
            variables.push(f.apart(&key));
        }
        f.fixed("variables", variables)
            .fixed("mode", "template")
            .fixed("template", name)
            .fixed("language", language);
        let send = f.send(
            "POST",
            self.api(&format!("leads/{id}/whatsapp")),
            saved("Message is on its way"),
        );
        parts.extend(f.with_button("Send", send));
        Ok(f.on(Screen::new("crm-whatsapp-template", name, column(parts))))
    }

    pub async fn lead_files(&self, id: &str) -> ApiResult<Screen> {
        let (_, mut parts) = self.named_lead(id).await?;
        let v = media::list(self.records, self.org, id).await?;
        let groups = list(&v, "groups");
        let mut f = Form::new("picture");
        let url = format!("/api/o/{}/files?module=leads&field=photo", self.org);
        f.text("photo", "Take a picture", "").but(|_| {
            ui::capture(
                "photo",
                "picture.photo",
                "Take a picture",
                &url,
                "picture.errors",
                "fileId",
            )
        });
        let kinds: Vec<(String, String)> = groups
            .iter()
            .map(|g| (s(g, "id").to_owned(), s(g, "label").to_owned()))
            .collect();
        f.pick("group", "Put it with", &kinds, media::IMAGE).text(
            "name",
            "Name (you may leave it out)",
            "",
        );
        let then = vec![
            Action::toast("Picture added", tone::SUCCESS),
            Action::Reload,
        ];
        let send = f.send(
            "POST",
            self.api(&format!("phone/leads/{id}/pictures")),
            then,
        );
        parts.push(card(Some("New picture"), f.with_button("Add", send)));
        let mut none = true;
        for g in groups {
            let items = list(g, "items");
            if items.is_empty() {
                continue;
            }
            none = false;
            let shown = items.iter().map(|m| {
                let gone = Action::send(
                    "DELETE",
                    self.api(&format!("leads/{id}/media/{}", s(m, "id"))),
                    json!({}),
                    "picture",
                    vec![Action::Reload],
                );
                let ask = Action::confirm("Delete this picture?", "", "Delete", vec![gone]);
                column([
                    image(s(m, "url"), s(m, "name")),
                    text(s(m, "name"), "caption"),
                    button("Delete", "text", vec![ask]),
                ])
                .set("gap", 4)
            });
            parts.push(card(Some(s(g, "label")), [grid(140, shown)]));
        }
        if none {
            parts.push(empty(
                "No picture yet",
                "Take one of the place, or of a card.",
            ));
        }
        Ok(f.on(Screen::new("crm-lead-files", "Pictures", column(parts))))
    }

    pub async fn lead_surveys(&self, id: &str) -> ApiResult<Screen> {
        let (_, mut parts) = self.named_lead(id).await?;
        let v = surveys::lead_surveys(self.records, self.org, id).await?;
        let (all, entries) = (list(&v, "surveys"), list(&v, "entries"));
        let times = self
            .clock
            .read(
                entries
                    .iter()
                    .flat_map(|e| [s(e, "generatedAt"), s(e, "submittedAt")]),
            )
            .await?;
        if all.is_empty() {
            parts.push(empty(
                "No survey for this lead type",
                "Surveys are made on the web, under Surveys.",
            ));
        }
        for x in all {
            let url = self.api(&format!("phone/leads/{id}/survey-links"));
            let link = |label: &str, look: &str, event: &str| {
                let then = vec![Action::OpenUrl { url: event.into() }, Action::Reload];
                let body = json!({ "survey": x["id"] });
                button(
                    label,
                    look,
                    vec![Action::send("POST", url.clone(), body, "ask", then)],
                )
            };
            let mut lines = vec![];
            if v["suggested"] == x["id"] {
                lines.push(row([badge("Fits this lead", tone::ACCENT)]));
            }
            lines.push(
                row([
                    link("Send on WhatsApp", "primary", "$event.whatsapp"),
                    link("Fill it in now", "secondary", "$event.url"),
                ])
                .set("wrap", true),
            );
            parts.push(card(Some(s(x, "title")), lines));
        }
        for e in entries {
            let done = !s(e, "submittedAt").is_empty();
            let (word, colour) = match s(e, "status") {
                _ if done => ("Answered", tone::SUCCESS),
                "revoked" => ("Taken back", tone::NEUTRAL),
                _ => ("Waiting for the answer", tone::WARNING),
            };
            let at = if done {
                s(e, "submittedAt")
            } else {
                s(e, "generatedAt")
            };
            let mut lines = vec![row([badge(word, colour)]), text(times.label(at), "caption")];
            let questions = all
                .iter()
                .find(|x| x["id"] == e["survey"])
                .map_or(&[][..], |x| list(x, "questions"));
            let facts = e["answers"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, a)| {
                    let asked = questions.iter().find(|q| s(q, "qid") == k);
                    let label = asked.map_or("", |q| s(q, "label"));
                    (
                        if label.is_empty() { k } else { label }.to_owned(),
                        super::lead_forms::said(a),
                    )
                });
            let facts: Vec<(String, String)> = facts.filter(|(_, a)| !a.is_empty()).collect();
            if !facts.is_empty() {
                lines.push(key_values(facts));
            }
            if !done && s(e, "status") != "revoked" {
                let url = self.api(&format!("survey-entries/{}/revoke", s(e, "id")));
                lines.push(press(
                    "Take the link back",
                    "text",
                    "POST",
                    url,
                    json!({}),
                    "The link is closed",
                ));
            }
            parts.push(card(Some(s(e, "surveyTitle")), lines));
        }
        Ok(Self::asking("crm-lead-surveys", "Surveys", parts))
    }

    pub async fn lead_social(&self, id: &str) -> ApiResult<Screen> {
        let (_, mut parts) = self.named_lead(id).await?;
        let (chats, forms) = futures::try_join!(
            social::threads(self.records, self.org, id),
            social::form_responses(self.records, self.org, id),
        )?;
        let (chats, forms) = (list(&chats, "threads"), list(&forms, "responses"));
        let times = self
            .clock
            .read(
                chats
                    .iter()
                    .map(|c| s(c, "lastAt"))
                    .chain(forms.iter().map(|f| s(f, "receivedAt"))),
            )
            .await?;
        if chats.is_empty() && forms.is_empty() {
            parts.push(empty(
                "Nothing from them yet",
                "Messages to your pages and filled in website forms show here when the email, phone or handle matches.",
            ));
        }
        for c in chats {
            let on = joined([s(c, "network"), &times.label(s(c, "lastAt"))]);
            parts.push(card(
                Some(s(c, "participant")),
                [
                    text(clipped(s(c, "lastMessage"), 200), "body"),
                    text(on, "caption"),
                    goto("Read the chat", format!("lead/{id}/social/{}", s(c, "id"))),
                ],
            ));
        }
        for f in forms {
            let title = joined([s(f, "formType"), s(f, "subject")]);
            let title = if title.is_empty() {
                "Form".into()
            } else {
                title
            };
            let by = joined([
                s(f, "name"),
                s(f, "email"),
                &times.label(s(f, "receivedAt")),
            ]);
            parts.push(card(
                Some(&title),
                [text(s(f, "message"), "body"), text(by, "caption")],
            ));
        }
        Ok(Screen::new(
            "crm-lead-social",
            "Social chats and forms",
            column(parts),
        ))
    }

    pub async fn lead_social_chat(&self, id: &str, chat: &str) -> ApiResult<Screen> {
        let v = social::thread(self.records, self.org, id, chat).await?;
        let messages = list(&v, "messages");
        let times = self.clock.read(messages.iter().map(|m| s(m, "at"))).await?;
        let mut parts = vec![text(
            joined([s(&v, "participant"), s(&v, "network")]),
            "heading",
        )];
        parts.extend(messages.iter().map(|m| {
            let who = if m["fromUs"] == true {
                "You"
            } else {
                s(&v, "participant")
            };
            let at = times.label(s(m, "at"));
            card(Some(who), [text(s(m, "text"), "body"), text(at, "caption")])
        }));
        Ok(Screen::new("crm-social-chat", "Chat", column(parts)))
    }

    pub async fn lead_website(&self, id: &str) -> ApiResult<Screen> {
        let (_, mut parts) = self.named_lead(id).await?;
        let v = website::list(self.records, self.org, id).await?;
        let site = s(&v, "website");
        if site.is_empty() {
            parts.push(empty("No website", "Add it under Edit lead."));
            return Ok(Self::asking("crm-lead-website", "Website", parts));
        }
        let whole = if site.contains("://") {
            site.to_owned()
        } else {
            format!("https://{site}")
        };
        let url = self.api(&format!("leads/{id}/website-pages"));
        parts.push(row([
            press(
                "Find its pages",
                "primary",
                "POST",
                url,
                json!({}),
                "Pages found",
            ),
            super::lead::open_url("Open it", whole),
        ]));
        for p in list(&v, "pages") {
            let title = if s(p, "title").is_empty() {
                s(p, "url")
            } else {
                s(p, "title")
            };
            let page = s(p, "id");
            let mut lines = vec![text(s(p, "url"), "caption")];
            if s(p, "status") == "FETCHED" {
                lines.push(goto("Read", format!("lead/{id}/website/{page}")));
            } else {
                if !s(p, "error").is_empty() {
                    lines.push(text(s(p, "error"), "caption"));
                }
                let url = self.api(&format!("website-pages/{page}/fetch"));
                lines.push(press(
                    "Get the text",
                    "secondary",
                    "POST",
                    url,
                    json!({}),
                    "Page read",
                ));
            }
            parts.push(card(Some(title), lines));
        }
        Ok(Self::asking("crm-lead-website", "Website", parts))
    }

    pub async fn lead_website_page(&self, id: &str, page: &str) -> ApiResult<Screen> {
        let v = website::list(self.records, self.org, id).await?;
        let p = list(&v, "pages").iter().find(|p| s(p, "id") == page);
        let p = p.ok_or_else(|| ApiError::not_found("This page is not there any more."))?;
        let said = clipped(s(p, "contentText"), PAGE_SHOWN);
        let parts = [text(s(p, "url"), "caption"), text(said, "body")];
        let title = if s(p, "title").is_empty() {
            "Page"
        } else {
            s(p, "title")
        };
        Ok(Screen::new("crm-website-page", title, column(parts)))
    }

    pub async fn lead_nearby(&self, id: &str, km: &str) -> ApiResult<Screen> {
        if !RADII.contains(&km) {
            return Err(ApiError::not_found("No such distance."));
        }
        let (_, mut parts) = self.named_lead(id).await?;
        let ask = nearby::Ask {
            radius_km: km.parse().ok(),
            ..Default::default()
        };
        let v = nearby::around(self.records, self.org, id, &ask).await?;
        let radii = RADII.iter().map(|r| {
            let look = if *r == km { "primary" } else { "text" };
            let to = vec![Action::navigate(format!("lead/{id}/nearby/{r}"))];
            button(&format!("{r} km"), look, to)
        });
        parts.push(row(radii).set("wrap", true));
        if !s(&v, "why").is_empty() {
            parts.push(banner(s(&v, "why"), tone::INFO));
        }
        let items = list(&v, "items");
        if items.is_empty() {
            parts.push(empty("Nobody is near", "Try a longer distance."));
        }
        for i in items.iter().take(50) {
            let far = i["distanceKm"].as_f64().unwrap_or(0.0);
            let about = if i["approximate"] == true {
                "about "
            } else {
                ""
            };
            let place = joined([s(i, "area"), s(i, "city")]);
            let under = joined([
                &format!("{about}{far:.1} km"),
                s(i, "leadTypeLabel"),
                &place,
            ]);
            let kept = i["shortlisted"] == true;
            let (label, said) = if kept {
                ("Take off the shortlist", "Taken off")
            } else {
                ("Shortlist", "On the shortlist")
            };
            let url = self.api(&format!("leads/{id}/nearby/{}", s(i, "id")));
            let mut buttons = vec![super::go("Open", format!("lead/{}", s(i, "id")))];
            if !s(i, "phone").is_empty() {
                buttons.push(super::lead::call_button(s(i, "id"), s(i, "phone")));
            }
            buttons.push(press(
                label,
                "text",
                "PUT",
                url,
                json!({ "shortlisted": !kept }),
                said,
            ));
            parts.push(card(
                Some(s(i, "name")),
                [text(under, "caption"), row(buttons).set("wrap", true)],
            ));
        }
        Ok(Self::asking("crm-lead-nearby", "Nearby", parts))
    }
}
