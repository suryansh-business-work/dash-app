//! Money back that needs a yes. Owners and admins give money back themselves. A member asks for it: the request waits in
//! the approvals inbox of Admin, and the answer comes back as an event. After a yes the member may write the refund
//! down, up to what was approved.

use crate::bookings::{Booking, MODULE};
use crate::change;
use crate::cx::{Cx, Read, Tx, amount, bad, iso, new_id, now, taken, text};
use crate::notices::note;
use crate::setup::Setup;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const ANSWERED: &str = "admin.approvals.updated";

/// The latest request of a booking. `status` is what Admin calls it: pending, approved, denied or withdrawn.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Request {
    pub id: String,
    /// In hundredths. After a yes: what may still be given back of it.
    pub cents: i64,
    pub why: String,
    pub by: String,
    pub at: String,
    pub status: String,
    pub decided_by: String,
    pub answer: String,
}

impl Request {
    pub fn waits(&self) -> bool {
        self.status == "pending"
    }
    /// Whether this much was approved and is not given back yet.
    pub fn allows(&self, cents: i64) -> bool {
        self.status == "approved" && cents <= self.cents
    }
    pub fn json(&self) -> Value {
        if self.id.is_empty() {
            return Value::Null;
        }
        json!({
            "amount": amount(self.cents), "why": self.why, "by": self.by, "at": self.at, "status": self.status,
            "decidedBy": self.decided_by, "answer": self.answer,
        })
    }
    /// The question is settled in another way: nobody has to answer it any more.
    pub async fn close(&mut self, tx: &mut Tx<'_>) -> ApiResult<()> {
        if !self.waits() {
            return Ok(());
        }
        self.status = "withdrawn".into();
        tx.say("approval-requests.closed", json!({ "ref": self.id }))
            .await
    }
}

/// Asks owners and admins whether `cents` may be given back.
pub async fn ask(cx: Cx<'_>, setup: &Setup, id: &str, cents: i64, why: &str) -> ApiResult<Booking> {
    let why = text("note", why, 1000)?;
    if cents <= 0 {
        return Err(bad("amount", "Enter an amount above 0."));
    }
    if why.is_empty() {
        return Err(bad("note", "Say why they should get it back."));
    }
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        if cents > b.kept() {
            let most = setup.money(b.kept());
            return Err(bad("amount", format!("At most {most} can be given back.")));
        }
        if b.detail.ask.waits() {
            return Err(taken("This booking already waits for an answer."));
        }
        let by = cx.who.email.clone();
        b.detail.ask = Request {
            id: new_id(),
            cents,
            why: why.clone(),
            by: by.clone(),
            at: iso(now()),
            status: "pending".into(),
            ..Request::default()
        };
        let sum = setup.money(cents);
        note(&mut b.detail, &by, format!("Asked to give back {sum}"));
        b.save(tx).await?;
        let v = &b.rec.v;
        let when = Setup::when(&setup.zone_of(v.s("place")), v.at("startsAt"));
        let details = [
            ("Booking", v.s("number")),
            ("What", v.s("what")),
            ("When", &when),
            ("Paid", &setup.money(b.kept())),
            ("To give back", &sum),
        ]
        .map(|(k, v)| format!("{k}: {v}"));
        let data = json!({
            "ref": b.detail.ask.id, "type": "refund", "title": format!("Give {sum} back for {}", v.s("number")), "requestedBy": by,
            "summary": why, "details": details.join("\n"), "subjectName": v.s("name"), "subjectEmail": v.s("email"),
            "link": format!("/o/{}/bookings/{id}", cx.org),
        });
        tx.say("approval-requests.asked", data).await?;
        Ok(b)
    })
}

/// Whoever asked needs no answer any more.
pub async fn take_back(cx: Cx<'_>, id: &str) -> ApiResult<Booking> {
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        if !b.detail.ask.waits() {
            return Err(taken("Nothing waits for an answer here."));
        }
        b.detail.ask.close(tx).await?;
        note(&mut b.detail, &cx.who.email, "Took the request back");
        b.save(tx).await?;
        Ok(b)
    })
}

/// What was decided in Admin. Answers to other portals, and second answers, change nothing.
pub async fn answered(cx: Cx<'_>, ev: &Envelope) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let v = crate::cx::values(ev.data["values"].clone());
    let status = v.s("status");
    let Some(key) = source.strip_prefix("bookings:") else {
        return Ok(());
    };
    if !matches!(status, "approved" | "denied" | "withdrawn") {
        return Ok(());
    }
    let found = cx
        .find(MODULE, doc! { "detail.ask.id": key }, doc! {})
        .await?;
    let Some(id) = found.first().map(|b| &b.id) else {
        return Ok(());
    };
    let setup = Setup::load(cx).await?;
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        if !b.detail.ask.waits() || b.detail.ask.id != key {
            return Ok(());
        }
        let kept = b.kept();
        let ask = &mut b.detail.ask;
        ask.status = status.to_owned();
        ask.decided_by = v.s("reviewedBy").to_owned();
        ask.answer = v.s("reviewNotes").to_owned();
        ask.cents = ask.cents.min(kept);
        let cents = ask.cents;
        let word = match status {
            "approved" => "Yes to giving back",
            "denied" => "No to giving back",
            _ => "Request taken back:",
        };
        let by = v.s("reviewedBy");
        let by = if by.is_empty() { "Admin" } else { by };
        note(&mut b.detail, by, format!("{word} {}", setup.money(cents)));
        if status == "approved" {
            b.set("refundDue", amount(cents.max(b.rec.v.cents("refundDue"))));
        }
        b.save(tx).await
    })
}
