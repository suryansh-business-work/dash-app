//! Choosing where, what and with whom, one tap after the other, the same in both phone apps. What is chosen so far stands
//! in the route: ids of services, and of the person for each of them, with commas between.

use crate::diary::{self, Wish};
use crate::kit::Get;
use crate::shop::{Shop, on};
use dashapp_sdui::ui::{button, card, column, empty, row, section, text};
use dashapp_sdui::{Action, Node};
use portal_engine::error::ApiResult;
use portal_engine::money::money;
use portal_engine::records::{RecordView, Records};
use std::collections::BTreeMap;

pub const ANYONE: &str = "anyone";

/// The branch to go on with, or the question which one.
pub enum Where {
    Here(String),
    Ask(Node),
}

/// The services of a route with the person for each; whoever is not named is anyone.
pub fn wishes(services: &str, staff: &str) -> Vec<Wish> {
    let mut staff = staff.split(',');
    let wish = |service: &str| Wish {
        service: service.to_owned(),
        staff: staff
            .next()
            .filter(|s| *s != ANYONE)
            .unwrap_or_default()
            .to_owned(),
        together: false,
    };
    services.split(',').map(wish).collect()
}

/// The two parts of a route that name these services and people.
pub fn parts(wishes: &[Wish]) -> (String, String) {
    let person = |w: &Wish| if w.staff.is_empty() { ANYONE } else { &w.staff }.to_owned();
    let services: Vec<&str> = wishes.iter().map(|w| w.service.as_str()).collect();
    let staff: Vec<String> = wishes.iter().map(person).collect();
    (services.join(","), staff.join(","))
}

/// A button that is filled when it is the one chosen.
pub fn choice(label: &str, chosen: bool, to: String) -> Node {
    button(
        label,
        if chosen { "primary" } else { "secondary" },
        vec![Action::navigate(to)],
    )
}

pub fn wrapped(all: impl IntoIterator<Item = Node>) -> Node {
    row(all).set("wrap", true)
}

pub struct Pick<'a> {
    pub records: &'a Records,
    pub org: &'a str,
    pub shop: &'a Shop,
}

impl Pick<'_> {
    fn money(&self, amount: f64) -> String {
        money(amount, &self.records.currency(self.org))
    }

    /// The branch asked for, or the only one that is open; else the branches, each leading to `{base}/{branch}`.
    pub fn branch(&self, asked: Option<&str>, base: &str) -> ApiResult<Where> {
        let open: Vec<&RecordView> = self.shop.branches.iter().filter(|b| on(b)).collect();
        Ok(match (asked, &open[..]) {
            (Some(id), _) => {
                diary::branch_open(self.shop, id)?;
                Where::Here(id.to_owned())
            }
            (None, [only]) => Where::Here(only.id.clone()),
            (None, []) => Where::Ask(empty(
                "Not open yet",
                "This salon takes no bookings in the app yet.",
            )),
            (None, all) => Where::Ask(section(
                "Where?",
                all.iter().map(|b| {
                    let to = vec![Action::navigate(format!("{base}/{}", b.id))];
                    let address = text(b.s("address"), "caption");
                    card(
                        Some(b.s("name")),
                        [address, button("Choose", "primary", to)],
                    )
                }),
            )),
        })
    }

    /// The services of a branch that are not chosen yet, under the names of their categories; `to` is the route once one is
    /// added.
    pub fn services(
        &self,
        branch: &str,
        chosen: &[Wish],
        label: &str,
        to: impl Fn(&[Wish]) -> String,
    ) -> Node {
        // What it costs with whoever asks the least; none when nobody here does it.
        let least = |s: &RecordView| {
            let able = self.shop.staff.iter();
            let able = able.filter(|p| self.shop.does(p, s, branch));
            able.map(|p| self.shop.price(s, p).0).min_by(f64::total_cmp)
        };
        let mut by_kind: BTreeMap<&str, Vec<(&RecordView, f64)>> = BTreeMap::new();
        for s in self.shop.services.values().filter(|s| on(s)) {
            if let Some(price) = least(s).filter(|_| chosen.iter().all(|w| w.service != s.id)) {
                by_kind.entry(s.s("category")).or_default().push((s, price));
            }
        }
        let sections = by_kind.into_iter().map(|(kind, mut all)| {
            all.sort_by(|(a, _), (b, _)| a.s("name").cmp(b.s("name")));
            let cards = all.into_iter().map(|(s, price)| {
                let mut next = chosen.to_vec();
                next.push(Wish {
                    service: s.id.clone(),
                    ..Wish::default()
                });
                let about = format!("{} min · from {}", s.f("minutes"), self.money(price));
                let mut parts = vec![text(about, "body")];
                if !s.s("description").is_empty() {
                    parts.push(text(s.s("description"), "caption"));
                }
                let to = vec![Action::navigate(to(&next))];
                parts.push(button(label, "secondary", to));
                card(Some(s.s("name")), parts)
            });
            section(&self.category(kind), cards)
        });
        let sections: Vec<Node> = sections.collect();
        if sections.is_empty() {
            empty(
                "Nothing to book here yet",
                "Every service of this branch is chosen, or nobody does one yet.",
            )
        } else {
            column(sections)
        }
    }

    /// Who does each service; `to` is the route with other people, or with a service taken off.
    pub fn people(
        &self,
        branch: &str,
        wishes: &[Wish],
        to: impl Fn(&[Wish]) -> String,
    ) -> ApiResult<Vec<Node>> {
        let mut out = vec![];
        for (i, w) in wishes.iter().enumerate() {
            let s = self.shop.service(&w.service)?;
            let with = |staff: &str| {
                let mut other = wishes.to_vec();
                staff.clone_into(&mut other[i].staff);
                to(&other)
            };
            let mut who = vec![choice("Anyone", w.staff.is_empty(), with(""))];
            let able = self.shop.staff.iter();
            for p in able.filter(|p| self.shop.does(p, s, branch)) {
                let (price, _) = self.shop.price(s, p);
                let label = format!("{} · {}", p.s("name"), self.money(price));
                who.push(choice(&label, w.staff == p.id, with(&p.id)));
            }
            let mut parts = vec![wrapped(who)];
            if wishes.len() > 1 {
                let mut fewer = wishes.to_vec();
                fewer.remove(i);
                let off = vec![Action::navigate(to(&fewer))];
                parts.push(button("Take it off", "text", off));
            }
            out.push(section(&format!("{} with", s.s("name")), parts));
        }
        Ok(out)
    }

    /// A category by the name the organization gave it.
    pub fn category(&self, kind: &str) -> String {
        let def = self.records.def_for(self.org);
        let field = def.module("services").and_then(|m| m.field("category"));
        field.map_or(kind, |f| f.option_label(kind)).to_owned()
    }

    /// What a package or membership gives and costs, in words.
    pub fn offer(&self, plan: &RecordView) -> String {
        let service = self.shop.services.get(plan.s("service"));
        let what = match (service, plan.s("category")) {
            (Some(s), _) => s.s("name").to_owned(),
            (None, "") => "every service".to_owned(),
            (None, kind) => self.category(kind),
        };
        let gives = match plan.f("sessions") {
            n if n > 0.0 => format!("{n} sessions of {what}"),
            _ => format!("{} % off {what}", plan.f("discountPercent")),
        };
        let price = self.money(plan.f("price"));
        format!("{gives} · {price} · {} days", plan.f("days"))
    }
}
