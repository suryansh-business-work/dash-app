//! The salon team's phone app as server-driven UI: `GET /api/o/{org}/salon/screens/{route}` with `home` (the day), `visit/{id}`
//! (what happens next, and the bill with its tip and packages), `walk-in` (who, what, with whom), `clients`, `client/{id}`,
//! `client/{id}/sell` and `earnings`. Somebody on the team sees their own day; somebody who is not on it, such as the desk,
//! sees everybody's.

use crate::desk::history;
use crate::diary::{self, Book, NewClient, OPEN, Wish};
use crate::kit::{Desk, Get, find, invalid, local_text, ms, must, now_ms, rupees};
use crate::mine::{sent, state, when};
use crate::pick::{self, ANYONE, Pick, Where, choice, wrapped};
use crate::plans::{self, MEMBERSHIP, PACKAGE};
use crate::shop::Shop;
use crate::till::{self, Bill};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use dashapp_sdui::ui::{
    banner, button, card, column, empty, key_values, kpi, list, row, search, section, select, text,
    text_field,
};
use dashapp_sdui::{Action, ListItem, Node, Screen, list_page, signal, tone};
use mongodb::bson::doc;
use portal_engine::calendar::{add_days, day_label};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::money::money;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/salon/screens/{*route}", get(screen))
        .route("/o/{org}/salon/app/clients", get(clients))
        .route("/o/{org}/salon/app/walk-in", post(walk_in))
        .route("/o/{org}/salon/app/visit/{id}/tip", post(tip))
}

struct Page<'a> {
    records: &'a Records,
    org: &'a str,
    /// Who they are on the team, if they are on it.
    me: Option<RecordView>,
    shop: Shop,
}

async fn screen(State(st): St, h: HeaderMap, Path((org, route)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let shop = Shop::load(&st.records, &org).await?;
    let mut team = shop.staff.iter();
    let me = team.find(|p| p.s("email").eq_ignore_ascii_case(&d.email));
    let page = Page {
        records: &st.records,
        org: &org,
        me: me.cloned(),
        shop,
    };
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    sent(&match parts[..] {
        ["home"] => page.day(None).await?,
        ["day", day] => page.day(Some(day)).await?,
        ["visit", id] => page.visit(id, &Bill::default()).await?,
        ["visit", id, "tip", tip] => page.visit(id, &tipped(tip, true)?).await?,
        ["visit", id, "tip", tip, "no-packages"] => page.visit(id, &tipped(tip, false)?).await?,
        ["walk-in"] => page.who(),
        ["walk-in", client] => page.what(client, None, &[]).await?,
        ["walk-in", client, branch] => page.what(client, Some(branch), &[]).await?,
        ["walk-in", client, branch, services] => {
            page.start(client, branch, services, ANYONE).await?
        }
        ["walk-in", client, branch, services, staff] => {
            page.start(client, branch, services, staff).await?
        }
        ["walk-in", client, branch, "add", services, staff] => {
            let chosen = pick::wishes(services, staff);
            page.what(client, Some(branch), &chosen).await?
        }
        ["clients"] => page.clients(),
        ["client", id] => page.client(id).await?,
        ["client", id, "sell"] => page.sell(id).await?,
        ["earnings"] => page.earnings().await?,
        _ => return Err(ApiError::not_found("No such screen.")),
    })
}

/// Who a walk-in is for, in the route, before they are a client.
const NEW: &str = "new";
/// Tips offered as buttons.
const TIPS: [f64; 4] = [0.0, 20.0, 50.0, 100.0];
const HOW: [(&str, &str); 5] = [
    ("upi", "UPI"),
    ("cash", "Cash"),
    ("card", "Card"),
    ("online", "Online"),
    ("other", "Other"),
];

/// The page of a visit with this tip on its bill, and whether packages pay for what they cover.
fn bill_page(id: &str, tip: f64, use_packages: bool) -> String {
    let own = if use_packages { "" } else { "/no-packages" };
    format!("visit/{id}/tip/{tip}{own}")
}

fn how() -> Node {
    select("visit.method", "Paid with", &HOW, "visit.errors", "method")
}

/// What the team does next with an appointment: the status and the button that sets it.
fn next(status: &str) -> Option<(&'static str, &'static str)> {
    match status {
        "booked" => Some(("confirmed", "Confirm")),
        "confirmed" => Some(("arrived", "The client is here")),
        "arrived" => Some(("in-service", "Start")),
        _ => None,
    }
}

/// A bill with the tip of a route; the payment is added when the money is there.
fn tipped(tip: &str, use_packages: bool) -> ApiResult<Bill> {
    let wrong = || ApiError::not_found("No such screen.");
    Ok(Bill {
        tip: tip.parse().map_err(|_| wrong())?,
        use_packages,
        ..Bill::default()
    })
}

impl Page<'_> {
    fn money(&self, amount: f64) -> String {
        money(amount, &self.records.currency(self.org))
    }

    fn at(&self, path: &str) -> String {
        format!("/api/o/{}/salon/{path}", self.org)
    }

    fn steps(&self, a: &RecordView) -> Option<Node> {
        let (status, label) = next(a.s("status"))?;
        let go = Action::send(
            "POST",
            self.at(&format!("appointments/{}/status", a.id)),
            json!({ "status": status }),
            "visit",
            vec![Action::Reload],
        );
        Some(button(label, "primary", vec![go]).set("busy", "visit.busy"))
    }

    async fn day(&self, day: Option<&str>) -> ApiResult<Screen> {
        let today = self.records.today(self.org).await;
        let day = day.unwrap_or(&today);
        let branch = self.me.as_ref().map_or("", |m| m.s("branch"));
        let found = diary::day(self.records, self.org, branch, day).await?;
        let all = found["appointments"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut cards = vec![];
        let mut open = 0;
        for a in &all {
            let lines = a["lines"].as_array().cloned().unwrap_or_default();
            let mine = |l: &Value| self.me.as_ref().is_none_or(|m| l["staff"] == m.id.as_str());
            if !lines.iter().any(mine) {
                continue;
            }
            let a = must(
                self.records,
                self.org,
                "appointments",
                a["id"].as_str().unwrap_or(""),
            )
            .await?;
            if OPEN.contains(&a.s("status")) {
                open += 1;
            }
            let at = when(self.records, self.org, a.s("startsAt")).await;
            let time = at.rsplit(' ').next().unwrap_or("").to_owned();
            let to = vec![Action::navigate(format!("visit/{}", a.id))];
            let mut buttons: Vec<Node> = self.steps(&a).into_iter().collect();
            buttons.push(button("Open", "text", to));
            cards.push(card(
                None,
                [
                    row([
                        text(format!("{time} {}", a.s("clientName")), "heading"),
                        state(&a),
                    ]),
                    text(a.s("what"), "body"),
                    row(buttons),
                ],
            ));
        }
        let days = [("Before", -1), ("Today", 0), ("After", 1)].map(|(label, n)| {
            let to = if n == 0 {
                "home".to_owned()
            } else {
                format!("day/{}", add_days(day, n))
            };
            button(label, "secondary", vec![Action::navigate(to)])
        });
        let mut parts = vec![
            text(day_label(day), "title"),
            row(days),
            button("Walk-in", "primary", vec![Action::navigate("walk-in")]),
            row([
                kpi("Appointments", cards.len().to_string(), None),
                kpi("Still to do", open.to_string(), None),
            ]),
        ];
        if cards.is_empty() {
            parts.push(empty(
                "Nothing planned",
                "Appointments of this day show here.",
            ));
        }
        parts.extend(cards);
        let title = if day == today { "Today" } else { "Diary" };
        Ok(Screen::new("team-day", title, column(parts)).form("visit", &[]))
    }

    async fn visit(&self, id: &str, b: &Bill) -> ApiResult<Screen> {
        let a = must(self.records, self.org, "appointments", id).await?;
        let mut facts = vec![(
            "When".to_owned(),
            when(self.records, self.org, a.s("startsAt")).await,
        )];
        for l in diary::lines(self.records, self.org, id).await? {
            let by = self.shop.person(l.s("staff")).map_or("", |p| p.s("name"));
            facts.push((format!("{} · {by}", l.s("what")), self.money(l.f("price"))));
        }
        let mut parts = vec![
            row([text(a.s("clientName"), "title"), state(&a)]),
            key_values(facts),
            row([
                button(
                    "Client",
                    "secondary",
                    vec![Action::navigate(format!("client/{}", a.s("client")))],
                ),
                call(a.s("phone")),
            ]),
        ];
        if !a.s("notes").is_empty() {
            parts.push(banner(a.s("notes"), tone::INFO));
        }
        parts.extend(self.steps(&a));
        if OPEN.contains(&a.s("status")) {
            // The till takes no money before the day, and nobody is missed before their time.
            let start = ms(a.s("startsAt")).unwrap_or(0);
            let day = local_text(self.records, self.org, start).await;
            if day[..10] <= *self.records.today(self.org).await {
                parts.push(self.bill(&a, b).await?);
            }
            let over = [("no-show", "Did not come"), ("cancelled", "Cancel")]
                .into_iter()
                .filter(|(status, _)| *status == "cancelled" || start <= now_ms())
                .map(|(status, label)| {
                    let go = Action::send(
                        "POST",
                        self.at(&format!("appointments/{id}/status")),
                        json!({ "status": status }),
                        "visit",
                        vec![Action::navigate("home")],
                    );
                    let sure = Action::confirm(label, "The time is free again.", label, vec![go]);
                    button(label, "text", vec![sure]).set("busy", "visit.busy")
                });
            parts.push(row(over));
        } else if a.f("due") > 0.0 {
            let got = json!({ "amount": a.f("due"), "method": signal("visit.method") });
            let to = format!("appointments/{id}/pay");
            parts.push(card(
                Some("Still to pay"),
                [how(), self.pay(&self.got(a.f("due")), "primary", &to, got)],
            ));
        }
        Ok(Screen::new("team-visit", a.s("number"), column(parts))
            .form("visit", &[("method", json!("upi")), ("tip", json!(""))]))
    }

    /// The bill as it stands: what the client's packages and membership take off, the tip, and taking the money.
    async fn bill(&self, a: &RecordView, b: &Bill) -> ApiResult<Node> {
        let q = till::quote(self.records, self.org, &a.id, b).await?;
        let n = |v: &Value| v.as_f64().unwrap_or(0.0);
        let total = n(&q["total"]);
        let rows = q["lines"].as_array().cloned().unwrap_or_default();
        let packed = rows.iter().any(|l| l["covered"] == "package");
        let line = |l: &Value| {
            let what = l["what"].as_str().unwrap_or("");
            let label = match l["covered"].as_str() {
                Some(by @ ("package" | "membership")) => format!("{what} · {by}"),
                _ => what.to_owned(),
            };
            (label, self.money(n(&l["net"])))
        };
        let mut sums: Vec<(String, String)> = rows.iter().map(line).collect();
        if b.tip > 0.0 {
            sums.push(("Tip".into(), self.money(b.tip)));
        }
        sums.push(("Total".into(), self.money(total)));
        let tips = TIPS.map(|t| {
            let label = if t > 0.0 {
                self.money(t)
            } else {
                "No tip".into()
            };
            choice(
                &label,
                (t - b.tip).abs() < 0.005,
                bill_page(&a.id, t, b.use_packages),
            )
        });
        let other = Action::send(
            "POST",
            self.at(&format!("app/visit/{}/tip", a.id)),
            json!({ "tip": signal("visit.tip"), "usePackages": b.use_packages }),
            "visit",
            vec![Action::navigate("$event.route")],
        );
        let mut parts = vec![
            key_values(sums),
            wrapped(tips),
            row([
                text_field("visit.tip", "Another tip", "visit.errors", "tip")
                    .set("inputType", "number"),
                button("Add it", "text", vec![other]).set("busy", "visit.busy"),
            ]),
        ];
        if packed || !b.use_packages {
            let (label, to) = if packed {
                ("Do not use the package", false)
            } else {
                ("Use the packages", true)
            };
            let to = vec![Action::navigate(bill_page(&a.id, b.tip, to))];
            parts.push(button(label, "text", to));
        }
        let to = format!("appointments/{}/checkout", a.id);
        let body = |payments: Value| json!({ "tip": b.tip, "usePackages": b.use_packages, "payments": payments });
        if total > 0.0 {
            let got = json!([{ "amount": total, "method": signal("visit.method") }]);
            parts.push(how());
            parts.push(row([
                self.pay(&self.got(total), "primary", &to, body(got)),
                self.pay("Pay later", "text", &to, body(json!([]))),
            ]));
        } else {
            parts.push(self.pay("Finish the visit", "primary", &to, body(json!([]))));
        }
        Ok(card(Some("Finish and take payment"), parts))
    }

    fn got(&self, amount: f64) -> String {
        format!("Got {}", self.money(amount))
    }

    /// A button that closes a bill or takes what was still due.
    fn pay(&self, label: &str, variant: &str, to: &str, body: Value) -> Node {
        let go = Action::send(
            "POST",
            self.at(to),
            body,
            "visit",
            vec![Action::toast("Saved", tone::SUCCESS), Action::Reload],
        );
        let sure = Action::confirm(label, "This closes the bill.", "Yes", vec![go]);
        button(label, variant, vec![sure]).set("busy", "visit.busy")
    }

    /// Who walked in: somebody new, or a client found by name or phone.
    fn who(&self) -> Screen {
        let new = vec![Action::navigate(format!("walk-in/{NEW}"))];
        let root = column([
            button("Somebody new", "primary", new),
            self.found("walk-in"),
        ]);
        Screen::new("team-walk-in", "Walk-in", root).state("clients.q", "")
    }

    fn pick(&self) -> Pick<'_> {
        Pick {
            records: self.records,
            org: self.org,
            shop: &self.shop,
        }
    }

    /// What they came for; `chosen` is what one more service comes on top of.
    async fn what(&self, client: &str, branch: Option<&str>, chosen: &[Wish]) -> ApiResult<Screen> {
        let name = self.name(client).await?;
        // Somebody on the team works at one branch.
        let own = self.me.as_ref().map(|m| m.s("branch"));
        let own = own.filter(|b| diary::branch_open(&self.shop, b).is_ok());
        let pick = self.pick();
        let base = format!("walk-in/{client}");
        let root = match pick.branch(branch.or(own), &base)? {
            Where::Ask(which) => which,
            Where::Here(b) => pick.services(&b, chosen, "Choose", |all| to_start(client, &b, all)),
        };
        Ok(Screen::new("team-walk-in-what", &name, root))
    }

    async fn name(&self, client: &str) -> ApiResult<String> {
        if client == NEW {
            return Ok("Somebody new".into());
        }
        let c = must(self.records, self.org, "clients", client).await?;
        Ok(c.s("name").to_owned())
    }

    /// With whom, who the client is when they are new, and the start.
    async fn start(
        &self,
        client: &str,
        branch: &str,
        services: &str,
        staff: &str,
    ) -> ApiResult<Screen> {
        let name = self.name(client).await?;
        diary::branch_open(&self.shop, branch)?;
        let wishes = pick::wishes(services, staff);
        let people = |all: &[Wish]| to_start(client, branch, all);
        let mut parts = self.pick().people(branch, &wishes, people)?;
        let (services, staff) = pick::parts(&wishes);
        let more = format!("walk-in/{client}/{branch}/add/{services}/{staff}");
        parts.push(button(
            "Add another service",
            "text",
            vec![Action::navigate(more)],
        ));
        let mut body =
            json!({ "client": client, "branch": branch, "services": services, "staff": staff });
        if client == NEW {
            for (key, label) in [("name", "Name"), ("phone", "Phone")] {
                let bind = format!("walk.{key}");
                body[key] = signal(&bind);
                parts.push(text_field(&bind, label, "walk.errors", key));
            }
        }
        let go = Action::send(
            "POST",
            self.at("app/walk-in"),
            body,
            "walk",
            vec![Action::navigate("$event.route")],
        );
        parts.push(button("They are here now", "primary", vec![go]).set("busy", "walk.busy"));
        let first = [("name", json!("")), ("phone", json!(""))];
        Ok(Screen::new("team-walk-in-start", &name, column(parts)).form("walk", &first))
    }

    /// Clients to search; each leads to `{to}/{id}`.
    fn found(&self, to: &str) -> Node {
        let params = json!({ "q": signal("clients.q"), "to": to });
        list(
            "clients",
            &self.at("app/clients"),
            params,
            "No client found.",
            &[],
        )
        .set("search", search("clients.q", "Name or phone"))
    }

    fn clients(&self) -> Screen {
        Screen::new("team-clients", "Clients", self.found("client")).state("clients.q", "")
    }

    /// Selling a client a package or membership.
    async fn sell(&self, id: &str) -> ApiResult<Screen> {
        let c = must(self.records, self.org, "clients", id).await?;
        let pick = self.pick();
        let mut parts = vec![text(c.s("name"), "title")];
        for (title, kind) in [("Packages", PACKAGE), ("Memberships", MEMBERSHIP)] {
            let all = plans::on_sale(self.records, self.org, kind).await?;
            if all.is_empty() {
                continue;
            }
            let cards = all.iter().map(|p| {
                let label = self.got(p.f("price"));
                let sold = Action::send(
                    "POST",
                    self.at(&format!("{}s", kind.0)),
                    json!({ "client": id, "plan": p.id, "method": signal("visit.method") }),
                    "visit",
                    vec![
                        Action::toast("Sold", tone::SUCCESS),
                        Action::navigate(format!("client/{id}")),
                    ],
                );
                let sure = Action::confirm(p.s("name"), "It starts today.", &label, vec![sold]);
                card(
                    Some(p.s("name")),
                    [
                        text(pick.offer(p), "body"),
                        button(&label, "primary", vec![sure]).set("busy", "visit.busy"),
                    ],
                )
            });
            parts.push(section(title, cards));
        }
        if parts.len() == 1 {
            parts.push(empty(
                "Nothing on sale",
                "Owners add packages and memberships on the web.",
            ));
        } else {
            parts.insert(1, how());
        }
        Ok(Screen::new("team-sell", "Sell a package", column(parts))
            .form("visit", &[("method", json!("upi"))]))
    }

    async fn client(&self, id: &str) -> ApiResult<Screen> {
        let page = history(self.records, self.org, id).await?;
        let c = must(self.records, self.org, "clients", id).await?;
        let mut parts = vec![text(c.s("name"), "title"), call(c.s("phone"))];
        parts.push(row([
            button(
                "Walk-in",
                "primary",
                vec![Action::navigate(format!("walk-in/{id}"))],
            ),
            button(
                "Sell a package",
                "secondary",
                vec![Action::navigate(format!("client/{id}/sell"))],
            ),
        ]));
        if !c.s("allergies").is_empty() {
            parts.push(banner(
                format!("Allergies: {}", c.s("allergies")),
                tone::WARNING,
            ));
        }
        if !c.s("preferences").is_empty() {
            parts.push(card(Some("Likes"), [text(c.s("preferences"), "body")]));
        }
        let rows = |key: &str| page[key].as_array().cloned().unwrap_or_default();
        let plans = rows("packages").into_iter().chain(rows("memberships"));
        let plans: Vec<(String, String)> = plans
            .filter(|p| p["values"]["status"] == "active")
            .map(|p| {
                let v = &p["values"];
                let left = match v["left"].as_f64() {
                    Some(n) => format!("{n} left"),
                    None => format!("{} % off", v["discountPercent"].as_f64().unwrap_or(0.0)),
                };
                (v["label"].as_str().unwrap_or("").to_owned(), left)
            })
            .collect();
        if !plans.is_empty() {
            parts.push(section("Packages and memberships", [key_values(plans)]));
        }
        let mut past = vec![];
        for a in rows("appointments").iter().take(10) {
            let v = &a["values"];
            let at = when(self.records, self.org, v["startsAt"].as_str().unwrap_or("")).await;
            past.push((at, v["what"].as_str().unwrap_or("").to_owned()));
        }
        if !past.is_empty() {
            parts.push(section("Appointments", [key_values(past)]));
        }
        Ok(Screen::new("team-client", "Client", column(parts)))
    }

    async fn earnings(&self) -> ApiResult<Screen> {
        let Some(me) = &self.me else {
            let root = empty(
                "You are not on the team list",
                "Ask your manager to add you to the team with this email address.",
            );
            return Ok(Screen::new("team-earnings", "Earnings", root));
        };
        let today = self.records.today(self.org).await;
        let month = format!("{}-01", &today[..7]);
        let done = doc! { "values.staff": &me.id, "values.status": "done", "values.doneOn": { "$gte": &month } };
        let mut done = diary::query(self.records, self.org, "visits", done).await?;
        done.sort_by(|a, b| b.s("doneOn").cmp(a.s("doneOn")));
        let earned = |l: &RecordView| l.f("commission") + l.f("tip");
        let sum = |day: Option<&str>| -> f64 {
            let some = done
                .iter()
                .filter(|l| day.is_none_or(|d| l.s("doneOn") == d));
            some.map(earned).sum()
        };
        let mut parts = vec![row([
            kpi("Today", self.money(sum(Some(&today))), None),
            kpi(
                "This month",
                self.money(sum(None)),
                Some("Commission and tips".into()),
            ),
            kpi(
                "Services",
                done.len().to_string(),
                Some("This month".into()),
            ),
        ])];
        if !done.is_empty() {
            let lines = done.iter().take(30).map(|l| {
                (
                    format!("{} · {}", day_label(l.s("doneOn")), l.s("what")),
                    self.money(earned(l)),
                )
            });
            parts.push(section("Last services", [key_values(lines)]));
        }
        let mut sheets = find(
            self.records,
            self.org,
            "commissions",
            json!({ "staff": me.id }),
        )
        .await?;
        sheets.retain(|s| s.s("status") != "draft");
        sheets.sort_by(|a, b| b.s("until").cmp(a.s("until")));
        if !sheets.is_empty() {
            let lines = sheets.iter().take(12).map(|s| {
                let state = if s.s("status") == "paid" {
                    "paid"
                } else {
                    "on its way"
                };
                let days = format!("{} to {}", day_label(s.s("from")), day_label(s.s("until")));
                (
                    format!("{days} · {state}"),
                    self.money(s.f("amount") + s.f("tips")),
                )
            });
            parts.push(section("Paid out", [key_values(lines)]));
        }
        Ok(Screen::new("team-earnings", "Earnings", column(parts)))
    }
}

/// The page before the start, with these services and people.
fn to_start(client: &str, branch: &str, wishes: &[Wish]) -> String {
    let (services, staff) = pick::parts(wishes);
    format!("walk-in/{client}/{branch}/{services}/{staff}")
}

fn call(phone: &str) -> Node {
    let to = Action::OpenUrl {
        url: format!("tel:{}", phone.replace(' ', "")),
    };
    button(&format!("Call {phone}"), "secondary", vec![to])
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Find {
    q: String,
    /// Where a client leads, before their id; their page when empty.
    to: String,
    page: u64,
    page_size: u64,
}

async fn clients(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(f): Query<Find>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    let size = if f.page_size == 0 {
        25
    } else {
        f.page_size.min(50)
    };
    let page = f.page.clamp(1, 10_000);
    let mut all = find(&st.records, &org, "clients", json!({})).await?;
    let q = f.q.trim().to_lowercase();
    let digits: String = q.chars().filter(char::is_ascii_digit).collect();
    all.retain(|c| {
        let phone: String = c.s("phone").chars().filter(char::is_ascii_digit).collect();
        q.is_empty()
            || c.s("name").to_lowercase().contains(&q)
            || (digits.len() > 2 && phone.contains(&digits))
    });
    all.sort_by_key(|c| {
        (
            std::cmp::Reverse(c.s("lastVisit").to_owned()),
            c.s("name").to_lowercase(),
        )
    });
    let to = if f.to.is_empty() { "client" } else { &f.to };
    let total = all.len() as u64;
    let shown = all
        .iter()
        .skip(usize::try_from((page - 1) * size).unwrap_or(usize::MAX))
        .take(usize::try_from(size).unwrap_or(50));
    let shown = shown.map(|c| ListItem {
        image: None,
        id: c.id.clone(),
        title: c.s("name").to_owned(),
        subtitle: Some(c.s("phone").to_owned()),
        meta: vec![],
        badge: None,
        progress: None,
        trailing: match c.f("visits") {
            n if n <= 0.0 => None,
            n if n < 2.0 => Some("1 visit".into()),
            n => Some(format!("{n} visits")),
        },
        on_click: vec![Action::navigate(format!("{to}/{}", c.id))],
    });
    Ok(Json(list_page(shown.collect(), total, page, size)))
}

/// A walk-in as the app sends it: the services and people as they stand in its route.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WalkIn {
    client: String,
    branch: String,
    services: String,
    staff: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    phone: String,
}

/// Starts a walk-in and says which page shows it.
async fn walk_in(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(w): Json<WalkIn>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let new = (w.client == NEW).then(|| NewClient {
        name: w.name,
        phone: w.phone,
        email: String::new(),
    });
    let b = Book {
        client: if new.is_some() {
            String::new()
        } else {
            w.client
        },
        new_client: new,
        branch: w.branch,
        services: pick::wishes(&w.services, &w.staff),
        walk_in: true,
        ..Book::default()
    };
    let made = diary::book(&st.records, &org, &b, &d.who).await?;
    let id = made["appointment"]["id"].as_str().unwrap_or("");
    Ok(Json(json!({ "route": format!("visit/{id}") })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Tip {
    /// As it was typed.
    tip: String,
    use_packages: bool,
}

/// The page of the bill with a tip somebody typed.
async fn tip(State(st): St, h: HeaderMap, Path((org, id)): One, Json(t): Json<Tip>) -> Answer {
    Desk::of(&st, &h, &org).await?;
    let amount = t.tip.trim().parse::<f64>().map(rupees);
    let amount = amount.map_err(|_| invalid("tip", "Enter an amount."))?;
    let b = Bill {
        tip: amount,
        use_packages: t.use_packages,
        ..Bill::default()
    };
    till::quote(&st.records, &org, &id, &b).await?;
    Ok(Json(
        json!({ "route": bill_page(&id, amount, t.use_packages) }),
    ))
}
