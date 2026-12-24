//! The "Profile" tab of every customer app of an organization (`GET /api/public/customers/{org}/me/screens/{route}`), as
//! server-driven UI: `profile`, `profile/edit`, `profile/feedback`, `profile/history` and `profile/delete` (`leaving.rs`). Their buttons use the customers'
//! API in `public.rs`. `inbox` and what is under it are in `inbox.rs`.

use crate::kit::{Get, find};
use crate::public::{Answer, LOOK, customer};
use crate::{leaving, points, settings};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use dashapp_sdui::ui::{
    badge, banner, button, card, column, empty, key_values, kpi, row, section, submit, text,
    text_field,
};
use dashapp_sdui::{Action, Node, Screen, signal, tone};
use portal_engine::calendar::day_label;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::money::money;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};

struct Page<'a> {
    records: &'a Records,
    org: &'a str,
    who: RecordView,
}

pub async fn screen(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, route)): Path<(String, String)>,
) -> Answer {
    let route = route.trim_matches('/').to_owned();
    if route.split('/').next() == Some("inbox") {
        let shown = crate::inbox::screen(&st, &h, &org, &route).await?;
        return sent(&shown);
    }
    let p = Page {
        who: customer(&st, &h, &org, LOOK).await?,
        records: &st.records,
        org: &org,
    };
    let shown = match route.as_str() {
        "profile" => p.profile().await?,
        "profile/edit" => p.edit(),
        "profile/feedback" => p.feedback().await?,
        "profile/history" => p.history().await?,
        "profile/delete" | "profile/delete/code" => {
            leaving::screen(p.records, &org, &p.who, &route).await?
        }
        _ => return Err(ApiError::not_found("No such screen.")),
    };
    sent(&shown)
}

fn sent(shown: &Screen) -> Answer {
    shown
        .checked()
        .map(Json)
        .map_err(|e| ApiError::internal(&e))
}

fn go(label: &str, route: &str) -> Node {
    button(label, "secondary", vec![Action::navigate(route)])
}

/// "Fri 25 Dec" of a day or a moment.
fn day(at: &str) -> String {
    at.get(..10).map(day_label).unwrap_or_default()
}

impl Page<'_> {
    fn at(&self, path: &str) -> String {
        format!("/api/public/customers/{}/me{path}", self.org)
    }

    /// Their rows of a module, newest first.
    async fn own(&self, module: &str) -> ApiResult<Vec<RecordView>> {
        let mine = json!({ "customer": self.who.id });
        let mut rows = find(self.records, self.org, module, mine).await?;
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(rows)
    }

    async fn profile(&self) -> ApiResult<Screen> {
        let c = &self.who;
        let facts = [("Phone", "phone"), ("Email", "email"), ("City", "city")]
            .into_iter()
            .filter(|(_, key)| !c.s(key).is_empty())
            .map(|(label, key)| (label.to_owned(), c.s(key).to_owned()));
        let mut parts = vec![
            text(c.s("name"), "title"),
            key_values(facts),
            row([
                go("Change my details", "profile/edit"),
                go("My history", "profile/history"),
                go("Give feedback", "profile/feedback"),
            ])
            .set("wrap", true),
        ];
        if settings::load(self.records, self.org).await?.loyalty_on {
            parts.push(kpi("Your points", c.f("points").to_string(), None));
        }
        let mut ready = self.own("vouchers").await?;
        ready.retain(|v| v.s("status") == "ready");
        if !ready.is_empty() {
            let cards = ready.iter().map(|v| {
                card(
                    Some(v.s("what")),
                    [
                        text(v.s("code"), "mono"),
                        text(
                            format!("Show this code. Until {}.", day(v.s("until"))),
                            "caption",
                        ),
                    ],
                )
            });
            parts.push(section("Your vouchers", cards));
        }
        let rewards = points::offers(self.records, self.org, c.f("points")).await?;
        if !rewards.is_empty() {
            parts.push(section(
                "Rewards",
                rewards.iter().map(|r| self.reward(r, c.f("points"))),
            ));
        }
        parts.push(leaving::doorway(self.records, self.org, c).await?);
        Ok(Screen::new("customer-profile", "Profile", column(parts)).form("reward", &[]))
    }

    fn reward(&self, r: &Value, have: f64) -> Node {
        let word = |key: &str| r[key].as_str().unwrap_or_default();
        let cost = r["points"].as_f64().unwrap_or(0.0);
        let mut parts = vec![];
        if !word("description").is_empty() {
            parts.push(text(word("description"), "body"));
        }
        if r["enough"] == true {
            let take = Action::send(
                "POST",
                self.at(&format!("/rewards/{}", word("id"))),
                json!({}),
                "reward",
                vec![
                    Action::toast("Your voucher is ready", tone::SUCCESS),
                    Action::navigate("profile"),
                ],
            );
            let ask = Action::confirm(
                &format!("Use {cost} points?"),
                &format!("You get a voucher for {}.", word("name")),
                "Use them",
                vec![take],
            );
            parts.push(
                button(&format!("Get it for {cost} points"), "primary", vec![ask])
                    .set("busy", "reward.busy"),
            );
        } else {
            let short = cost - have;
            parts.push(text(
                format!("{cost} points. You need {short} more."),
                "caption",
            ));
        }
        card(Some(word("name")), parts)
    }

    fn edit(&self) -> Screen {
        let c = &self.who;
        let fields = [
            ("name", "Name"),
            ("email", "Email"),
            ("birthday", "Birthday"),
            ("address", "Address"),
            ("city", "City"),
        ];
        let state: Vec<(&str, Value)> = fields.iter().map(|(k, _)| (*k, json!(c.s(k)))).collect();
        let mut body = serde_json::Map::new();
        let mut parts = vec![];
        for (key, label) in fields {
            let bind = format!("me.{key}");
            body.insert(key.into(), signal(&bind));
            let input = text_field(&bind, label, "me.errors", key);
            parts.push(match key {
                "birthday" => input.set("inputType", "date"),
                "email" => input.set("inputType", "email"),
                _ => input,
            });
        }
        let saved = |body: Value| {
            let then = vec![
                Action::toast("Saved", tone::SUCCESS),
                Action::navigate("profile"),
            ];
            Action::send("PUT", self.at(""), body, "me", then)
        };
        parts.push(submit(
            "Save",
            "me.busy",
            None,
            vec![saved(Value::Object(body))],
        ));
        let choices = [("marketing", "Offers"), ("whatsapp", "WhatsApp messages")];
        let choices = choices.map(|(key, label)| {
            let on = c.values.get(key) != Some(&json!(false));
            let (word, colour, act) = if on {
                ("On", tone::SUCCESS, "Stop")
            } else {
                ("Off", tone::NEUTRAL, "Allow")
            };
            row([
                text(label, "body"),
                badge(word, colour),
                button(act, "text", vec![saved(json!({ (key): !on }))]).set("busy", "me.busy"),
            ])
        });
        parts.push(section("What we may send you", choices));
        Screen::new("customer-edit", "My details", column(parts)).form("me", &state)
    }

    async fn feedback(&self) -> ApiResult<Screen> {
        let marks = (1..=5).map(|n| {
            let send = Action::send(
                "POST",
                self.at("/feedback"),
                json!({ "rating": n, "comment": signal("say.comment") }),
                "say",
                vec![
                    Action::toast("Thank you!", tone::SUCCESS),
                    Action::navigate("profile"),
                ],
            );
            button(&format!("{n} ★"), "secondary", vec![send]).set("busy", "say.busy")
        });
        let mut parts = vec![
            text("How was it?", "title"),
            text_field("say.comment", "Tell us more", "say.errors", "comment")
                .set("multiline", true),
            text(
                "Tap 1 for bad up to 5 for very good. That sends it.",
                "caption",
            ),
            row(marks).set("wrap", true),
        ];
        let before = self.own("feedback").await?;
        if !before.is_empty() {
            let cards = before.iter().take(20).map(|f| {
                let mut said = vec![text(
                    format!("{} of 5 · {}", f.f("rating"), day(&f.created_at)),
                    "label",
                )];
                if !f.s("comment").is_empty() {
                    said.push(text(f.s("comment"), "body"));
                }
                if !f.s("reply").is_empty() {
                    said.push(banner(f.s("reply"), tone::INFO));
                }
                card(None, said)
            });
            parts.push(section("What you said before", cards));
        }
        Ok(Screen::new("customer-feedback", "Feedback", column(parts))
            .form("say", &[("comment", json!(""))]))
    }

    /// What they did with this business, and how their points came and went.
    async fn history(&self) -> ApiResult<Screen> {
        let mut done = self.own("activity").await?;
        done.retain(|a| a.s("kind") != "note");
        done.sort_by(|a, b| b.s("at").cmp(a.s("at")));
        let currency = self.records.currency(self.org);
        let done = done.iter().take(50).map(|a| {
            let paid = (a.f("amount") > 0.0).then(|| money(a.f("amount"), &currency));
            let line = [Some(day(a.s("at"))), paid]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            card(
                None,
                [
                    text(a.s("title"), "heading"),
                    text(line.join(" · "), "caption"),
                ],
            )
        });
        let done: Vec<Node> = done.collect();
        let moves = self.own("points").await?;
        let moves = moves.iter().take(50).map(|m| {
            let sign = if m.f("points") > 0.0 { "+" } else { "" };
            (
                format!("{} · {}", m.s("label"), day(&m.created_at)),
                format!("{sign}{}", m.f("points")),
            )
        });
        let moves: Vec<(String, String)> = moves.collect();
        let mut parts = vec![];
        if !moves.is_empty() {
            parts.push(section("Points", [key_values(moves)]));
        }
        parts.push(if done.is_empty() {
            empty("Nothing yet", "Your orders and visits show here.")
        } else {
            section("Orders and visits", done)
        });
        Ok(Screen::new("customer-history", "My history", column(parts)))
    }
}
