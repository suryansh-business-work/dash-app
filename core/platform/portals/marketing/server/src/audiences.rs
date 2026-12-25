//! Audience lists: the filter groups a segment is defined by, how a contact is matched, and who is in a list given
//! its mode (live, fixed, live add-only) and the people added or removed by hand.

use crate::util::{DAY_MS, day_key, email_key, list, num, parse_instant, text};
use portal_engine::calendar::day_number;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;

pub const MAX_GROUPS: usize = 10;
pub const MAX_RULES: usize = 20;
pub const MAX_VALUES: usize = 200;
pub const MAX_VALUE_LEN: usize = 200;
pub const MAX_SEARCH: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub op: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub values: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    #[serde(default = "all")]
    pub r#match: String,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

fn all() -> String {
    "all".into()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Definition {
    #[serde(default)]
    pub search: String,
    #[serde(default = "all")]
    pub r#match: String,
    #[serde(default)]
    pub groups: Vec<Group>,
}

/// What a filter compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Choice,
    List,
    Number,
    Date,
    Activity,
    FollowUp,
    Flag,
}

/// The contact fields a segment can filter on (`hasEmail` and `hasPhone` are worked out).
pub const FIELDS: &[(&str, Kind)] = &[
    ("name", Kind::Text),
    ("email", Kind::Text),
    ("phone", Kind::Text),
    ("company", Kind::Text),
    ("city", Kind::Text),
    ("handle", Kind::Text),
    ("origin", Kind::Choice),
    ("stage", Kind::Choice),
    ("tags", Kind::List),
    ("optedOut", Kind::List),
    ("score", Kind::Number),
    ("createdAt", Kind::Date),
    ("lastActivity", Kind::Activity),
    ("followUp", Kind::FollowUp),
    ("whatsappOptedOut", Kind::Flag),
    ("hasEmail", Kind::Flag),
    ("hasPhone", Kind::Flag),
    ("customer", Kind::Flag),
    ("customerSeen", Kind::Activity),
    ("visits", Kind::Number),
    ("spent", Kind::Number),
    ("campaignSent", Kind::Activity),
    ("campaignOpened", Kind::Activity),
    ("campaignClicked", Kind::Activity),
    ("campaignReplied", Kind::Activity),
];

/// The fields that are worked out from other records; `crate::facts` puts them with the contact.
pub const FACTS: [&str; 8] = [
    "customer",
    "customerSeen",
    "visits",
    "spent",
    "campaignSent",
    "campaignOpened",
    "campaignClicked",
    "campaignReplied",
];
/// What the key of one of the organization's own contact fields starts with here.
pub const OWN: &str = "own:";

pub fn kind_of(field: &str) -> Option<Kind> {
    if field.strip_prefix(OWN).is_some_and(|k| !k.is_empty()) {
        return Some(Kind::Text);
    }
    FIELDS.iter().find(|(f, _)| *f == field).map(|(_, k)| *k)
}

pub fn ops(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Text => &["contains", "not_contains", "set", "not_set"],
        Kind::Choice | Kind::List => &["in", "not_in"],
        Kind::Number => &["between", "gte", "lte", "set", "not_set"],
        Kind::Date => &["between", "last_days", "not_last_days", "set", "not_set"],
        Kind::Activity => &["last_days", "not_last_days", "ever", "never"],
        Kind::FollowUp => &["overdue", "today", "next_days", "between", "set", "not_set"],
        Kind::Flag => &["is_true", "is_false"],
    }
}

fn is_number(s: &str) -> bool {
    s.trim().parse::<f64>().is_ok_and(f64::is_finite)
}

/// Why a filter is not finished, or None when it is.
pub fn rule_problem(rule: &Rule) -> Option<&'static str> {
    let Some(kind) = kind_of(&rule.field) else {
        return Some("Pick a filter");
    };
    if !ops(kind).contains(&rule.op.as_str()) {
        return Some("Pick how to compare it");
    }
    let v = rule.value.as_deref().unwrap_or("").trim();
    let pair = |i: usize| rule.values.get(i).map_or("", |s| s.trim());
    match rule.op.as_str() {
        "in" | "not_in" if rule.values.is_empty() => Some("Pick at least one value"),
        "contains" | "not_contains" if v.is_empty() => Some("Type what to look for"),
        "gte" | "lte" if !is_number(v) => Some("Enter a number"),
        "between" if kind == Kind::Number => {
            let ok = is_number(pair(0))
                && is_number(pair(1))
                && pair(0).parse::<f64>().unwrap_or(0.0) <= pair(1).parse::<f64>().unwrap_or(0.0);
            (!ok).then_some("Enter both numbers, smallest first")
        }
        "between" => {
            let ok =
                matches!((day_number(pair(0)), day_number(pair(1))), (Some(a), Some(b)) if a <= b);
            (!ok).then_some("Pick both dates, earliest first")
        }
        "last_days" | "not_last_days" | "next_days" => {
            let ok = v.parse::<i64>().is_ok_and(|n| (1..=3650).contains(&n));
            (!ok).then_some("Enter a whole number of days from 1 to 3650")
        }
        _ => None,
    }
}

/// Checks a whole definition: "Group 1, filter 2: Enter a number".
pub fn check(def: &Definition) -> Result<(), String> {
    if def.search.trim().chars().count() > MAX_SEARCH {
        return Err("Keep the search under 200 characters".into());
    }
    if def.groups.len() > MAX_GROUPS {
        return Err("Use at most 10 groups".into());
    }
    for (g, group) in def.groups.iter().enumerate() {
        if group.rules.len() > MAX_RULES {
            return Err("Use at most 20 filters in a group".into());
        }
        for (r, rule) in group.rules.iter().enumerate() {
            let at = format!("Group {}, filter {}", g + 1, r + 1);
            if rule.values.len() > MAX_VALUES
                || rule
                    .values
                    .iter()
                    .any(|v| v.chars().count() > MAX_VALUE_LEN)
            {
                return Err(format!(
                    "{at}: use at most 200 values of 200 characters each"
                ));
            }
            if let Some(p) = rule_problem(rule) {
                return Err(format!("{at}: {p}"));
            }
        }
    }
    Ok(())
}

/// A contact as filters see it.
pub struct Subject<'a> {
    pub values: &'a Map<String, Value>,
    pub created_at: &'a str,
}

/// The day a filter calls "today", and now, for the date filters.
#[derive(Clone, Copy)]
pub struct Clock {
    pub now: i64,
    pub offset_minutes: i64,
}

impl Clock {
    fn today(self) -> i64 {
        day_number(&day_key(self.now, self.offset_minutes)).unwrap_or(0)
    }
}

fn field_text(s: &Subject, field: &str) -> Option<String> {
    match field {
        "createdAt" => Some(s.created_at.to_owned()).filter(|v| !v.is_empty()),
        _ => text(s.values, field),
    }
}

fn instant_of(value: &str) -> Option<i64> {
    parse_instant(value).or_else(|| day_number(value).map(|d| d * DAY_MS))
}

/// Does one filter match the contact? Unknown fields match nobody.
pub fn rule_matches(rule: &Rule, s: &Subject, clock: Clock) -> bool {
    let Some(kind) = kind_of(&rule.field) else {
        return false;
    };
    let v = rule.value.as_deref().unwrap_or("").trim();
    let days = v.parse::<i64>().unwrap_or(0);
    let current = field_text(s, &rule.field);
    match kind {
        Kind::Flag => {
            let on = match rule.field.as_str() {
                "hasEmail" => text(s.values, "email").is_some(),
                "hasPhone" => text(s.values, "phone").is_some(),
                f => s.values.get(f).and_then(Value::as_bool) == Some(true),
            };
            if rule.op == "is_true" { on } else { !on }
        }
        Kind::Text => {
            let have = current.unwrap_or_default().to_lowercase();
            match rule.op.as_str() {
                "contains" => have.contains(&v.to_lowercase()),
                "not_contains" => !have.contains(&v.to_lowercase()),
                "set" => !have.is_empty(),
                _ => have.is_empty(),
            }
        }
        Kind::Choice => {
            // "__none__" stands for an empty value.
            let have = current.unwrap_or_else(|| "__none__".into());
            let hit = rule.values.contains(&have);
            if rule.op == "in" { hit } else { !hit }
        }
        Kind::List => {
            let have = list(s.values, &rule.field);
            let hit = rule
                .values
                .iter()
                .any(|x| have.iter().any(|h| h.eq_ignore_ascii_case(x)));
            if rule.op == "in" { hit } else { !hit }
        }
        Kind::Number => {
            let have = num(s.values, &rule.field);
            let n = |x: &str| x.trim().parse::<f64>().unwrap_or(f64::NAN);
            match (rule.op.as_str(), have) {
                ("set", h) => h.is_some(),
                ("not_set", h) => h.is_none(),
                ("gte", Some(h)) => h >= n(v),
                ("lte", Some(h)) => h <= n(v),
                ("between", Some(h)) => {
                    h >= n(rule.values.first().map_or("", String::as_str))
                        && h <= n(rule.values.get(1).map_or("", String::as_str))
                }
                _ => false,
            }
        }
        Kind::Date | Kind::Activity | Kind::FollowUp => {
            let at = current.as_deref().and_then(instant_of);
            let day = at.map(|ms| day_number(&day_key(ms, clock.offset_minutes)).unwrap_or(0));
            let bound = |i: usize| rule.values.get(i).and_then(|x| day_number(x.trim()));
            let today = clock.today();
            match (rule.op.as_str(), at, day) {
                ("set" | "ever", a, _) => a.is_some(),
                ("not_set" | "never", a, _) => a.is_none(),
                ("last_days", Some(a), _) => a >= clock.now - days * DAY_MS,
                ("not_last_days", a, _) => a.is_none_or(|a| a < clock.now - days * DAY_MS),
                ("between", _, Some(d)) => {
                    bound(0).is_some_and(|b| d >= b) && bound(1).is_some_and(|b| d <= b)
                }
                ("overdue", _, Some(d)) => d < today,
                ("today", _, Some(d)) => d == today,
                ("next_days", _, Some(d)) => d >= today && d < today + days + 1,
                _ => false,
            }
        }
    }
}

/// The search: a case-insensitive literal match on name, company, city or handle.
pub fn search_matches(search: &str, s: &Subject) -> bool {
    let q = search.trim().to_lowercase();
    q.is_empty()
        || ["name", "company", "city", "handle"]
            .iter()
            .any(|f| text(s.values, f).is_some_and(|v| v.to_lowercase().contains(&q)))
}

/// Does a contact match the definition? Inside a group, filters join by the group's match; groups join by the
/// definition's match; the search always applies. Empty groups are dropped; no groups match everyone.
pub fn matches(def: &Definition, s: &Subject, clock: Clock) -> bool {
    if !search_matches(&def.search, s) {
        return false;
    }
    let groups: Vec<bool> = def
        .groups
        .iter()
        .filter(|g| !g.rules.is_empty())
        .map(|g| {
            let mut hits = g.rules.iter().map(|r| rule_matches(r, s, clock));
            if g.r#match == "any" {
                hits.any(|h| h)
            } else {
                hits.all(|h| h)
            }
        })
        .collect();
    if groups.is_empty() {
        return true;
    }
    if def.r#match == "any" {
        groups.iter().any(|g| *g)
    } else {
        groups.iter().all(|g| *g)
    }
}

/// How a person stands in a list besides its filters: added by hand, removed by hand, or kept by a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Manual,
    Excluded,
    Stored,
}

impl Mark {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "manual" => Some(Self::Manual),
            "excluded" => Some(Self::Excluded),
            "stored" => Some(Self::Stored),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Excluded => "excluded",
            Self::Stored => "stored",
        }
    }
}

/// Is a person in the list?
/// - live: (matches the filters, or added by hand) and not removed by hand; a hand-picked list has no filters.
/// - fixed: only who was saved.
/// - growing: who was saved or added by hand, not removed; new matches are saved by the refresh.
///
/// `crm` lists only take contacts that came from the CRM.
pub fn is_member(kind: &str, mode: &str, matched: bool, mark: Option<Mark>) -> bool {
    let by_filter = kind != "list" && matched;
    match mode {
        "fixed" => mark == Some(Mark::Stored),
        "growing" => matches!(mark, Some(Mark::Stored | Mark::Manual)),
        _ => match mark {
            Some(Mark::Excluded) => false,
            Some(Mark::Manual) => true,
            _ => by_filter,
        },
    }
}

/// A crm list looks only at contacts mirrored from the CRM.
pub fn in_scope(kind: &str, values: &Map<String, Value>) -> bool {
    kind != "crm" || text(values, "origin").as_deref() == Some("crm")
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub total: usize,
    pub with_email: usize,
    pub with_phone: usize,
    pub unique_emails: usize,
    pub opted_out: usize,
}

/// The counts shown beside a list: people, with an email, with a phone, distinct emails, opted out of marketing.
pub fn counts<'a>(members: impl Iterator<Item = &'a Map<String, Value>>) -> Counts {
    let mut c = Counts::default();
    let mut emails = HashSet::new();
    for v in members {
        c.total += 1;
        if let Some(e) = text(v, "email") {
            c.with_email += 1;
            emails.insert(email_key(&e));
        }
        if text(v, "phone").is_some() {
            c.with_phone += 1;
        }
        if list(v, "optedOut").iter().any(|x| x == "marketing") {
            c.opted_out += 1;
        }
    }
    c.unique_emails = emails.len();
    c
}

pub fn parse(rules: Option<&str>, search: Option<&str>, r#match: Option<&str>) -> Definition {
    let groups: Vec<Group> = rules
        .and_then(|r| serde_json::from_str(r).ok())
        .unwrap_or_default();
    Definition {
        search: search.unwrap_or_default().to_owned(),
        r#match: r#match.unwrap_or("all").to_owned(),
        groups,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn v(x: Value) -> Map<String, Value> {
        x.as_object().unwrap().clone()
    }

    fn rule(field: &str, op: &str, value: Option<&str>, values: &[&str]) -> Rule {
        Rule {
            field: field.into(),
            op: op.into(),
            value: value.map(str::to_owned),
            values: values.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn clock() -> Clock {
        Clock {
            now: parse_instant("2026-12-12T06:00:00Z").unwrap(),
            offset_minutes: 330,
        }
    }

    #[test]
    fn rule_problems_match_the_form() {
        assert_eq!(
            rule_problem(&rule("", "in", None, &[])),
            Some("Pick a filter")
        );
        assert_eq!(
            rule_problem(&rule("stage", "contains", None, &[])),
            Some("Pick how to compare it")
        );
        assert_eq!(
            rule_problem(&rule("stage", "in", None, &[])),
            Some("Pick at least one value")
        );
        assert_eq!(
            rule_problem(&rule("city", "contains", Some(" "), &[])),
            Some("Type what to look for")
        );
        assert_eq!(
            rule_problem(&rule("score", "gte", Some("x"), &[])),
            Some("Enter a number")
        );
        assert_eq!(
            rule_problem(&rule("score", "between", None, &["9", "3"])),
            Some("Enter both numbers, smallest first")
        );
        assert_eq!(
            rule_problem(&rule(
                "createdAt",
                "between",
                None,
                &["2026-02-01", "2026-01-01"]
            )),
            Some("Pick both dates, earliest first")
        );
        assert_eq!(
            rule_problem(&rule("lastActivity", "last_days", Some("0"), &[])),
            Some("Enter a whole number of days from 1 to 3650")
        );
        assert_eq!(
            rule_problem(&rule("score", "between", None, &["3", "9"])),
            None
        );
        let def = Definition {
            groups: vec![Group {
                r#match: "all".into(),
                rules: vec![
                    rule("city", "contains", Some("Pune"), &[]),
                    rule("score", "gte", Some("x"), &[]),
                ],
            }],
            ..Definition::default()
        };
        assert_eq!(
            check(&def).unwrap_err(),
            "Group 1, filter 2: Enter a number"
        );
        let many = Definition {
            groups: vec![Group::default(); 11],
            ..Definition::default()
        };
        assert_eq!(check(&many).unwrap_err(), "Use at most 10 groups");
    }

    #[test]
    fn groups_join_by_their_match() {
        let pune_new = v(json!({ "name": "A", "city": "Pune", "stage": "new", "score": 10 }));
        let delhi_big =
            v(json!({ "name": "B", "city": "Delhi", "stage": "contacted", "score": 80 }));
        let created = "2026-12-01T00:00:00Z";
        let a = Subject {
            values: &pune_new,
            created_at: created,
        };
        let b = Subject {
            values: &delhi_big,
            created_at: created,
        };
        let any_group = Group {
            r#match: "any".into(),
            rules: vec![
                rule("stage", "in", None, &["new"]),
                rule("city", "contains", Some("pune"), &[]),
            ],
        };
        let big = Group {
            r#match: "all".into(),
            rules: vec![rule("score", "gte", Some("50"), &[])],
        };
        let all = Definition {
            groups: vec![any_group.clone(), big.clone()],
            ..Definition::default()
        };
        assert!(!matches(&all, &a, clock()) && !matches(&all, &b, clock()));
        let any = Definition {
            r#match: "any".into(),
            groups: vec![any_group, big],
            ..Definition::default()
        };
        assert!(matches(&any, &a, clock()) && matches(&any, &b, clock()));
        let none = Definition::default();
        assert!(matches(&none, &a, clock()));
        let search = Definition {
            search: "del".into(),
            ..Definition::default()
        };
        assert!(!matches(&search, &a, clock()) && matches(&search, &b, clock()));
    }

    #[test]
    fn date_filters_count_whole_days_on_the_clock() {
        let c = v(
            json!({ "name": "A", "lastActivity": "2026-12-10T06:00:00Z", "followUp": "2026-12-11" }),
        );
        let s = Subject {
            values: &c,
            created_at: "2026-11-01T00:00:00Z",
        };
        assert!(rule_matches(
            &rule("lastActivity", "last_days", Some("3"), &[]),
            &s,
            clock()
        ));
        assert!(!rule_matches(
            &rule("lastActivity", "last_days", Some("1"), &[]),
            &s,
            clock()
        ));
        assert!(rule_matches(
            &rule("lastActivity", "not_last_days", Some("1"), &[]),
            &s,
            clock()
        ));
        assert!(rule_matches(
            &rule("followUp", "overdue", None, &[]),
            &s,
            clock()
        ));
        assert!(!rule_matches(
            &rule("followUp", "today", None, &[]),
            &s,
            clock()
        ));
        assert!(rule_matches(
            &rule("createdAt", "between", None, &["2026-11-01", "2026-11-30"]),
            &s,
            clock()
        ));
        assert!(rule_matches(
            &rule("hasEmail", "is_false", None, &[]),
            &s,
            clock()
        ));
        assert!(rule_matches(
            &rule("stage", "in", None, &["__none__"]),
            &s,
            clock()
        ));
        assert!(!rule_matches(
            &rule("gone", "in", None, &["x"]),
            &s,
            clock()
        ));
    }

    #[test]
    fn membership_by_mode() {
        use Mark::{Excluded, Manual, Stored};
        assert!(is_member("segment", "live", true, None));
        assert!(!is_member("segment", "live", true, Some(Excluded)));
        assert!(is_member("segment", "live", false, Some(Manual)));
        assert!(!is_member("list", "live", true, None));
        assert!(is_member("list", "live", false, Some(Manual)));
        assert!(!is_member("segment", "fixed", true, None));
        assert!(is_member("segment", "fixed", false, Some(Stored)));
        assert!(is_member("segment", "growing", false, Some(Stored)));
        assert!(!is_member("segment", "growing", true, Some(Excluded)));
        assert!(in_scope("crm", &v(json!({ "origin": "crm" }))));
        assert!(!in_scope("crm", &v(json!({ "origin": "website" }))));
    }

    #[test]
    fn counts_people_emails_and_phones() {
        let rows = [
            v(json!({ "name": "V1", "email": "one@x.com" })),
            v(json!({ "name": "V2", "phone": "+91 98765 43210" })),
            v(
                json!({ "name": "H1", "email": "ONE@x.com", "phone": "+91 98765 43211", "optedOut": ["marketing"] }),
            ),
            v(json!({ "name": "C1" })),
        ];
        let c = counts(rows.iter());
        assert_eq!(
            c,
            Counts {
                total: 4,
                with_email: 2,
                with_phone: 2,
                unique_emails: 1,
                opted_out: 1
            }
        );
    }
}
