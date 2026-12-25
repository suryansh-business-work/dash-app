//! The list sources the screens' `list` components read: `GET /api/o/<org>/client/lists/<name>`.

use crate::fmt::{day, instant, label, number, pct, text, today};
use crate::store::{page, viewer};
use crate::work::{
    ALL_PAYMENT_METHODS, INVOICE_STATUSES, PAYMENT_STATUSES, PROJECT_STATUSES, TICKET_CATEGORIES,
    TICKET_PRIORITIES, TICKET_STATUSES,
};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use dashapp_sdui::{Action, Badge, ListItem, list_page, tone};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::money::money;
use portal_engine::records::RecordView;
use serde_json::Value;
use std::collections::HashMap;

pub fn project_tone(status: &str) -> &'static str {
    match status {
        "in-progress" => tone::INFO,
        "completed" => tone::SUCCESS,
        "on-hold" => tone::WARNING,
        "cancelled" => tone::NEUTRAL,
        _ => tone::ACCENT,
    }
}

pub fn ticket_tone(status: &str) -> &'static str {
    match status {
        "open" => tone::INFO,
        "awaiting-client" => tone::WARNING,
        "resolved" => tone::SUCCESS,
        _ => tone::NEUTRAL,
    }
}

pub fn payment_tone(status: &str) -> &'static str {
    match status {
        "confirmed" => tone::SUCCESS,
        "rejected" => tone::ERROR,
        _ => tone::WARNING,
    }
}

/// An invoice's status as the client sees it: an issued invoice past its due day is overdue.
pub fn invoice_state(v: &serde_json::Map<String, Value>) -> (&'static str, String, &'static str) {
    let status = text(v, "status").unwrap_or_default();
    let overdue = status == "issued"
        && text(v, "dueDate")
            .and_then(|d| crate::fmt::parse_day(&d))
            .is_some_and(|d| d < today());
    if overdue {
        return ("overdue", "Overdue".into(), tone::ERROR);
    }
    let t = match status.as_str() {
        "paid" => tone::SUCCESS,
        "payment-submitted" => tone::INFO,
        "cancelled" => tone::NEUTRAL,
        _ => tone::WARNING,
    };
    let key = INVOICE_STATUSES
        .iter()
        .find(|(k, _)| *k == status)
        .map_or("issued", |(k, _)| k);
    (key, label(&INVOICE_STATUSES, &status).to_owned(), t)
}

fn short(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        format!(
            "{}…",
            s.chars().take(max - 1).collect::<String>().trim_end()
        )
    }
}

fn badge(
    options: &[(&str, &str)],
    v: &serde_json::Map<String, Value>,
    key: &str,
    tone_of: fn(&str) -> &'static str,
) -> Option<Badge> {
    let s = text(v, key)?;
    Some(Badge::new(label(options, &s), tone_of(&s)))
}

pub fn project_item(r: &RecordView) -> ListItem {
    let v = &r.values;
    let mut meta = Vec::new();
    if let Some(m) = text(v, "manager") {
        meta.push(format!("Manager: {m}"));
    }
    if let Some(d) = text(v, "dueDate") {
        meta.push(format!("Due {}", day(&d)));
    }
    ListItem {
        id: r.id.clone(),
        title: text(v, "name").unwrap_or_default(),
        subtitle: text(v, "summary").map(|s| short(&s, 140)),
        meta,
        badge: badge(&PROJECT_STATUSES, v, "status", project_tone),
        progress: Some((number(v, "progress").unwrap_or(0.0) / 100.0).clamp(0.0, 1.0)),
        trailing: None,
        on_click: vec![Action::navigate(format!("project/{}", r.id))],
        image: None,
    }
}

pub fn invoice_item(r: &RecordView, cur: &str) -> ListItem {
    let v = &r.values;
    let (_, word, t) = invoice_state(v);
    let number_part = text(v, "number")
        .map(|n| format!("{n} · "))
        .unwrap_or_default();
    let subtitle = match (
        text(v, "status").as_deref(),
        text(v, "paidOn"),
        text(v, "dueDate"),
    ) {
        (Some("paid"), Some(p), _) => Some(format!("Paid {}", day(&p))),
        (_, _, Some(d)) => Some(format!("Due {}", day(&d))),
        _ => text(v, "issueDate").map(|d| format!("Issued {}", day(&d))),
    };
    ListItem {
        id: r.id.clone(),
        title: format!("{number_part}{}", text(v, "title").unwrap_or_default()),
        subtitle,
        meta: Vec::new(),
        badge: Some(Badge::new(word, t)),
        progress: None,
        trailing: Some(money(number(v, "amount").unwrap_or(0.0), cur)),
        on_click: vec![Action::navigate(format!("invoice/{}", r.id))],
        image: None,
    }
}

pub fn payment_item(r: &RecordView, cur: &str) -> ListItem {
    let v = &r.values;
    let method = text(v, "method").unwrap_or_default();
    let mut subtitle = label(&ALL_PAYMENT_METHODS, &method).to_owned();
    if let Some(d) = text(v, "paidOn") {
        subtitle.push_str(&format!(" · {}", day(&d)));
    }
    ListItem {
        id: r.id.clone(),
        title: text(v, "reference").unwrap_or_default(),
        subtitle: Some(subtitle),
        meta: text(v, "decisionNote").into_iter().collect(),
        badge: badge(&PAYMENT_STATUSES, v, "status", payment_tone),
        progress: None,
        trailing: Some(money(number(v, "amount").unwrap_or(0.0), cur)),
        on_click: vec![Action::navigate(format!("payment/{}", r.id))],
        image: None,
    }
}

pub fn ticket_item(r: &RecordView) -> ListItem {
    let v = &r.values;
    let category = text(v, "category").unwrap_or_default();
    let priority = text(v, "priority").unwrap_or_default();
    let mut meta = Vec::new();
    if let Some(at) = text(v, "lastMessageAt") {
        meta.push(format!("Last message {}", instant(&at)));
    }
    #[allow(clippy::cast_possible_truncation)]
    let count = number(v, "messageCount").unwrap_or(0.0) as i64;
    meta.push(format!(
        "{count} message{}",
        if count == 1 { "" } else { "s" }
    ));
    if text(v, "lastFrom").as_deref() == Some("team")
        && text(v, "status").as_deref() == Some("awaiting-client")
    {
        meta.push("The team replied".into());
    }
    let number_part = text(v, "number")
        .map(|n| format!("{n} · "))
        .unwrap_or_default();
    ListItem {
        id: r.id.clone(),
        title: format!("{number_part}{}", text(v, "subject").unwrap_or_default()),
        subtitle: Some(format!(
            "{} · {} priority",
            label(&TICKET_CATEGORIES, &category),
            label(&TICKET_PRIORITIES, &priority)
        )),
        meta,
        badge: badge(&TICKET_STATUSES, v, "status", ticket_tone),
        progress: None,
        trailing: None,
        on_click: vec![Action::navigate(format!("ticket/{}", r.id))],
        image: None,
    }
}

pub fn update_item(r: &RecordView) -> ListItem {
    let v = &r.values;
    let mut meta = vec![instant(&r.created_at)];
    if let Some(a) = text(v, "author") {
        meta.insert(0, a);
    }
    ListItem {
        id: r.id.clone(),
        title: text(v, "title").unwrap_or_default(),
        subtitle: text(v, "body").map(|b| short(&b, 600)),
        meta,
        ..ListItem::default()
    }
}

pub fn campaign_item(r: &RecordView, cur: &str) -> ListItem {
    let v = &r.values;
    let spend = number(v, "spend").unwrap_or(0.0);
    let leads = number(v, "leads").unwrap_or(0.0);
    let recipients = number(v, "recipients").unwrap_or(0.0);
    let mut meta = vec![
        format!("Spend {}", money(spend, cur)),
        format!("{leads:.0} leads"),
    ];
    if leads > 0.0 {
        meta.push(format!("{} per lead", money(spend / leads, cur)));
    }
    if recipients > 0.0 {
        meta.push(format!(
            "{} click-through",
            pct(number(v, "clicks").unwrap_or(0.0) / recipients)
        ));
    }
    let status = text(v, "status").unwrap_or_default();
    ListItem {
        id: r.id.clone(),
        title: text(v, "name").unwrap_or_default(),
        subtitle: text(v, "channel").map(|c| c.replace('-', " ")),
        meta,
        badge: (!status.is_empty()).then(|| {
            let t = match status.as_str() {
                "active" => tone::INFO,
                "completed" => tone::SUCCESS,
                "failed" => tone::ERROR,
                "paused" => tone::WARNING,
                _ => tone::NEUTRAL,
            };
            let mut word = status.replace('-', " ");
            word[..1].make_ascii_uppercase();
            Badge::new(word, t)
        }),
        progress: None,
        trailing: None,
        on_click: Vec::new(),
        image: None,
    }
}

/// `GET lists/<name>?page=&pageSize=&q=&status=&project=&invoice=`
pub async fn list(
    State(s): State<AppState>,
    Path((org, name)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    viewer(&s, &headers, &org).await?;
    let get = |k: &str| {
        q.get(k)
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    let page_no: u64 = get("page").and_then(|p| p.parse().ok()).unwrap_or(1);
    let size: usize = get("pageSize")
        .and_then(|p| p.parse().ok())
        .unwrap_or(25_usize)
        .clamp(1, 25);
    let mut filters: Vec<(String, String)> = Vec::new();
    for key in ["project", "invoice", "ticket"] {
        if let Some(v) = get(key) {
            filters.push((key.into(), v));
        }
    }
    let status = get("status");
    let overdue_only = status.as_deref() == Some("overdue");
    if let Some(st) = &status {
        filters.push((
            "status".into(),
            if overdue_only {
                "issued".into()
            } else {
                st.clone()
            },
        ));
    }
    let cur = s.records.currency(&org);
    let (module, item): (&str, fn(&RecordView, &str) -> ListItem) = match name.as_str() {
        "projects" => ("projects", |r, _| project_item(r)),
        "invoices" => ("invoices", invoice_item),
        "payments" => ("payments", payment_item),
        "tickets" => ("tickets", |r, _| ticket_item(r)),
        "updates" => ("project-updates", |r, _| update_item(r)),
        "campaigns" => ("campaigns", campaign_item),
        _ => return Err(ApiError::not_found("No such list.")),
    };
    let (records, total) = page(&s.records, &org, module, get("q"), filters, page_no).await?;
    let mut items: Vec<ListItem> = records
        .iter()
        .filter(|r| !overdue_only || invoice_state(&r.values).0 == "overdue")
        .map(|r| item(r, &cur))
        .collect();
    items.truncate(size);
    let total = if overdue_only {
        items.len() as u64
    } else {
        total
    };
    Ok(Json(list_page(items, total, page_no, size as u64)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(id: &str, values: Value) -> RecordView {
        RecordView {
            id: id.into(),
            values: values.as_object().unwrap().clone(),
            created_at: "2026-12-01T10:00:00Z".into(),
            updated_at: String::new(),
            created_by: String::new(),
            updated_by: String::new(),
            version: 1,
            deleted_at: None,
            source: None,
            refs: serde_json::Map::new(),
        }
    }

    #[test]
    fn projects_show_progress_status_and_open_their_page() {
        let i = project_item(&record(
            "p1",
            json!({ "name": "Website", "summary": "x".repeat(300), "status": "in-progress", "progress": 40, "manager": "Ravi", "dueDate": "2027-01-31" }),
        ));
        assert_eq!(i.title, "Website");
        assert_eq!(i.subtitle.as_ref().unwrap().chars().count(), 140);
        assert_eq!(i.progress, Some(0.4));
        assert_eq!(i.badge, Some(Badge::new("In progress", tone::INFO)));
        assert_eq!(i.meta, vec!["Manager: Ravi", "Due 31 Jan 2027"]);
        assert_eq!(i.on_click, vec![Action::navigate("project/p1")]);
        let bare = project_item(&record("p2", json!({ "name": "App", "progress": 250 })));
        assert_eq!(bare.progress, Some(1.0));
        assert_eq!(bare.badge, None);
    }

    #[test]
    fn invoices_become_overdue_after_their_due_day() {
        let past = record(
            "i1",
            json!({ "title": "Build", "number": "INV-1", "amount": 150000, "status": "issued", "dueDate": "2020-01-01" }),
        );
        let i = invoice_item(&past, "INR");
        assert_eq!(i.title, "INV-1 · Build");
        assert_eq!(i.badge, Some(Badge::new("Overdue", tone::ERROR)));
        assert_eq!(i.trailing.as_deref(), Some("₹1,50,000"));
        assert_eq!(i.subtitle.as_deref(), Some("Due 1 Jan 2020"));
        let paid = record(
            "i2",
            json!({ "title": "Run", "amount": 10, "status": "paid", "paidOn": "2026-12-01", "dueDate": "2020-01-01" }),
        );
        assert_eq!(
            invoice_item(&paid, "INR").badge,
            Some(Badge::new("Paid", tone::SUCCESS))
        );
        assert_eq!(
            invoice_item(&paid, "INR").subtitle.as_deref(),
            Some("Paid 1 Dec 2026")
        );
        let fresh = record(
            "i3",
            json!({ "title": "Run", "amount": 10, "status": "issued", "issueDate": "2026-12-01" }),
        );
        assert_eq!(invoice_state(&fresh.values).0, "issued");
        assert_eq!(
            invoice_item(&fresh, "INR").subtitle.as_deref(),
            Some("Issued 1 Dec 2026")
        );
        let submitted = record("i4", json!({ "status": "payment-submitted" }));
        assert_eq!(invoice_state(&submitted.values).2, tone::INFO);
        assert_eq!(
            invoice_state(&record("i5", json!({ "status": "cancelled" })).values).2,
            tone::NEUTRAL
        );
    }

    #[test]
    fn tickets_payments_updates_and_campaigns() {
        let t = ticket_item(&record(
            "t1",
            json!({ "number": "T-0007", "subject": "Login", "category": "technical", "priority": "high", "status": "awaiting-client", "lastFrom": "team", "messageCount": 1, "lastMessageAt": "2026-12-13T10:00:00Z" }),
        ));
        assert_eq!(t.title, "T-0007 · Login");
        assert_eq!(t.subtitle.as_deref(), Some("Technical · High priority"));
        assert_eq!(
            t.meta,
            vec![
                "Last message 13 Dec 2026, 10:00 UTC",
                "1 message",
                "The team replied"
            ]
        );
        assert_eq!(
            t.badge,
            Some(Badge::new("Awaiting your reply", tone::WARNING))
        );
        let p = payment_item(
            &record(
                "y1",
                json!({ "reference": "UTR1", "method": "upi", "paidOn": "2026-12-02", "amount": 500, "status": "rejected", "decisionNote": "Not received" }),
            ),
            "INR",
        );
        assert_eq!(p.subtitle.as_deref(), Some("UPI · 2 Dec 2026"));
        assert_eq!(p.badge, Some(Badge::new("Rejected", tone::ERROR)));
        assert_eq!(p.meta, vec!["Not received"]);
        let u = update_item(&record(
            "u1",
            json!({ "title": "Sprint 1", "body": "Done", "author": "Ravi" }),
        ));
        assert_eq!(u.meta, vec!["Ravi", "1 Dec 2026, 10:00 UTC"]);
        let c = campaign_item(
            &record(
                "c1",
                json!({ "name": "Diwali", "channel": "search-ads", "status": "active", "spend": 1000, "leads": 4, "recipients": 100, "clicks": 3 }),
            ),
            "INR",
        );
        assert_eq!(c.subtitle.as_deref(), Some("search ads"));
        assert_eq!(
            c.meta,
            vec![
                "Spend ₹1,000",
                "4 leads",
                "₹250 per lead",
                "3% click-through"
            ]
        );
        assert_eq!(c.badge, Some(Badge::new("Active", tone::INFO)));
        assert_eq!(
            campaign_item(&record("c2", json!({ "name": "x" })), "INR").badge,
            None
        );
        for (s, t) in [
            ("completed", tone::SUCCESS),
            ("failed", tone::ERROR),
            ("paused", tone::WARNING),
            ("planned", tone::NEUTRAL),
        ] {
            assert_eq!(
                campaign_item(&record("c", json!({ "name": "x", "status": s })), "INR")
                    .badge
                    .unwrap()
                    .tone,
                t
            );
        }
    }

    #[test]
    fn tones_and_shortening() {
        assert_eq!(project_tone("completed"), tone::SUCCESS);
        assert_eq!(project_tone("on-hold"), tone::WARNING);
        assert_eq!(project_tone("cancelled"), tone::NEUTRAL);
        assert_eq!(project_tone("planning"), tone::ACCENT);
        assert_eq!(ticket_tone("open"), tone::INFO);
        assert_eq!(ticket_tone("resolved"), tone::SUCCESS);
        assert_eq!(ticket_tone("closed"), tone::NEUTRAL);
        assert_eq!(payment_tone("confirmed"), tone::SUCCESS);
        assert_eq!(payment_tone("submitted"), tone::WARNING);
        assert_eq!(short("  abc  ", 5), "abc");
        assert_eq!(short("abcdef", 4), "abc…");
    }
}
