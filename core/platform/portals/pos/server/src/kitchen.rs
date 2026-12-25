//! The kitchen screen: tickets by station. A ticket is bumped from new to being made, to ready, to done; a ticket bumped
//! too soon is recalled. When every ticket of an order is ready, the order is ready (and its guest hears of it).

use crate::desk::{Desk, now_iso, now_ms, refuse, text, values};
use crate::orders::{self, OrderLine};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::RecordView;
use serde_json::{Value, json};

pub const MODULE: &str = "tickets";
const NEXT: [(&str, &str, &str); 3] = [
    ("new", "preparing", "startedAt"),
    ("preparing", "ready", "readyAt"),
    ("ready", "done", "doneAt"),
];

/// How a line reads on a ticket: `2 × Tea (Large) + Honey — no sugar`.
pub fn line_text(l: &OrderLine) -> String {
    let mut s = format!("{} × {}", l.qty, l.name);
    if !l.note.is_empty() {
        s.push_str(" — ");
        s.push_str(&l.note);
    }
    s
}

/// A ticket for `station` with `lines` of an order; answers its id.
pub async fn make(
    d: &Desk<'_>,
    order: &RecordView,
    station: &str,
    lines: &[&OrderLine],
) -> ApiResult<String> {
    let items: Vec<String> = lines.iter().map(|l| line_text(l)).collect();
    let v = values(json!({
        "number": d.number("KOT").await?, "order": order.id, "table": text(&order.values, "table"), "station": station,
        "status": "new", "items": items.join("\n"), "note": text(&order.values, "note"), "recalled": false, "sentAt": now_iso(),
    }));
    Ok(d.make(MODULE, &v, None).await?.id)
}

/// Ends the tickets of a cancelled order.
pub async fn end_of(d: &Desk<'_>, order: &str) -> ApiResult<()> {
    for t in d
        .find(
            MODULE,
            doc! { "values.order": order, "values.status": { "$ne": "done" } },
        )
        .await?
    {
        d.change(
            MODULE,
            &t,
            values(json!({ "status": "done", "doneAt": now_iso() })),
        )
        .await?;
    }
    Ok(())
}

/// The tickets of an order that moved to another table.
pub async fn to_table(d: &Desk<'_>, order: &str, table: &str) -> ApiResult<()> {
    let open = doc! { "values.order": order, "values.status": { "$ne": "done" } };
    for t in d.find(MODULE, open).await? {
        d.change(MODULE, &t, values(json!({ "table": table })))
            .await?;
    }
    Ok(())
}

/// Writes on a ticket that a line is no longer wanted. A ticket with nothing left to make (`gone`) is done.
pub async fn take_off(d: &Desk<'_>, line: &OrderLine, gone: bool) -> ApiResult<()> {
    let Some(t) = d.maybe(MODULE, &line.ticket).await? else {
        return Ok(());
    };
    let items = format!(
        "{}\nNOT WANTED: {}",
        text(&t.values, "items"),
        line_text(line)
    );
    let mut set = values(json!({ "items": items }));
    let open = text(&t.values, "status") != "done";
    if gone && open {
        set.insert("status".into(), json!("done"));
        set.insert("doneAt".into(), json!(now_iso()));
    }
    let saved = d.change(MODULE, &t, set).await?;
    if gone && open {
        all_ready(d, text(&saved.values, "order")).await?;
    }
    Ok(())
}

fn minutes_since(at: &str) -> i64 {
    DateTime::parse_rfc3339_str(at).map_or(0, |t| (now_ms() - t.timestamp_millis()) / 60_000)
}

/// The tickets of a station (all stations when empty) still to make, oldest first, and the last ten done (to recall).
pub async fn board(d: &Desk<'_>, station: &str) -> ApiResult<Value> {
    let mut want = doc! { "values.status": { "$in": ["new", "preparing", "ready"] } };
    let mut done = doc! { "values.status": "done" };
    if !station.is_empty() {
        want.insert("values.station", station);
        done.insert("values.station", station);
    }
    let tables: std::collections::HashMap<String, String> = d
        .find(crate::service::TABLES, doc! {})
        .await?
        .into_iter()
        .map(|t| (t.id, text(&t.values, "name").to_owned()))
        .collect();
    let shown = |t: &RecordView| {
        let v = &t.values;
        json!({
            "id": t.id, "number": text(v, "number"), "order": text(v, "order"), "station": text(v, "station"),
            "status": text(v, "status"), "items": text(v, "items").lines().collect::<Vec<_>>(), "note": text(v, "note"),
            "recalled": crate::desk::flag(v, "recalled"), "sentAt": text(v, "sentAt"), "minutes": minutes_since(text(v, "sentAt")),
            "table": tables.get(text(v, "table")).cloned().unwrap_or_default(),
        })
    };
    let mut open = d.find(MODULE, want).await?;
    open.reverse();
    let recent: Vec<Value> = d
        .find(MODULE, done)
        .await?
        .iter()
        .take(10)
        .map(shown)
        .collect();
    let stations: Vec<Value> =
        d.r.offered(d.org, MODULE, "station")
            .into_iter()
            .map(|(value, label)| json!({ "value": value, "label": label }))
            .collect();
    let paper = crate::rules::Rules::load(d).await?.paper;
    Ok(
        json!({ "tickets": open.iter().map(shown).collect::<Vec<_>>(), "done": recent, "stations": stations, "paper": paper }),
    )
}

/// Moves a ticket on: new to being made, to ready, to done.
pub async fn bump(d: &Desk<'_>, id: &str) -> ApiResult<RecordView> {
    let t = d.get(MODULE, id).await?;
    let Some((_, to, at)) = NEXT.iter().find(|n| n.0 == text(&t.values, "status")) else {
        return Err(refuse("This ticket is done."));
    };
    let mut set = values(json!({ "status": to }));
    set.insert((*at).to_owned(), json!(now_iso()));
    let done = d.change(MODULE, &t, set).await?;
    if *to == "ready" {
        all_ready(d, text(&done.values, "order")).await?;
    }
    Ok(done)
}

/// Takes a ready or done ticket back to being made; its order is no longer ready.
pub async fn recall(d: &Desk<'_>, id: &str) -> ApiResult<RecordView> {
    let t = d.get(MODULE, id).await?;
    if !matches!(text(&t.values, "status"), "ready" | "done") {
        return Err(refuse("Only a ready or done ticket can be recalled."));
    }
    let back = d
        .change(
            MODULE,
            &t,
            values(
                json!({ "status": "preparing", "recalled": true, "readyAt": null, "doneAt": null }),
            ),
        )
        .await?;
    let order = orders::load(d, text(&back.values, "order")).await?;
    if order.status() == "ready" {
        d.change(
            orders::MODULE,
            &order.rec,
            values(json!({ "status": "preparing", "readyAt": null })),
        )
        .await?;
    }
    Ok(back)
}

/// The order is ready when none of its tickets is still new or being made.
async fn all_ready(d: &Desk<'_>, order: &str) -> ApiResult<()> {
    let waiting = d
        .find(
            MODULE,
            doc! { "values.order": order, "values.status": { "$in": ["new", "preparing"] } },
        )
        .await?;
    let o = orders::load(d, order).await?;
    let made = o.detail.lines.iter().any(|l| l.voided.is_none());
    if made && waiting.is_empty() && o.status() == "preparing" {
        let rec = d
            .change(
                orders::MODULE,
                &o.rec,
                values(json!({ "status": "ready", "readyAt": now_iso() })),
            )
            .await?;
        crate::notify::guest(d, &rec, "ready").await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_line_for_the_kitchen() {
        let l = OrderLine {
            qty: 2.0,
            name: "Tea".into(),
            note: "no sugar".into(),
            ..OrderLine::default()
        };
        assert_eq!(line_text(&l), "2 × Tea — no sugar");
        assert_eq!(
            line_text(&OrderLine {
                note: String::new(),
                ..l
            }),
            "2 × Tea"
        );
        assert_eq!(minutes_since("not a time"), 0);
        assert!(minutes_since("2020-01-01T00:00:00Z") > 0);
    }
}
