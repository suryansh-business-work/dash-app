//! MCP tools for AI assistants: the same rules and the same answers as the pages of the team. A plain member's app may
//! do what the member may; giving money back, calling an event off and the settings are for owners and admins.

use crate::bookings::{Booking, Edit, MODULE};
use crate::cx::{Cx, Read};
use crate::days::{self, DayHours};
use crate::events::{self, Plan};
use crate::hours::{self, Hours};
use crate::setup::{Settings, Setup};
use crate::slots::Crew;
use crate::staff::{self, NewBooking, NewSeries, Span, Step};
use crate::visits::{self, Asked};
use crate::{bookings, door, meetings, public, series};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Met {
    /// Only the meetings of this booking (id).
    #[serde(default)]
    booking: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SendNotes {
    /// Id of the booking.
    booking: String,
    how: meetings::Send,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TickItem {
    /// Id of the meeting.
    id: String,
    /// Which action item: 0 for the first one.
    index: usize,
    /// What the action item says, word for word.
    text: String,
    /// False takes the tick back.
    done: bool,
}

/// No arguments besides the organization.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct One {
    /// The record's id.
    id: String,
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(default, deny_unknown_fields)]
struct Find {
    /// Words in the name, email, phone or number.
    q: String,
    /// pending, confirmed, completed, no-show or cancelled.
    status: String,
    /// Only bookings of this event (id).
    event: String,
    /// Only bookings of this service (id).
    service: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FreeTimes {
    /// Id of the service.
    service: String,
    /// First day, such as 2027-03-01; leave it out for today.
    #[serde(default)]
    from: String,
    /// How many days, 1 to 42.
    #[serde(default = "seven")]
    days: i64,
    /// For how many people.
    #[serde(default = "one")]
    guests: i64,
    /// Id of the person they want.
    #[serde(default)]
    with: String,
    /// How long in minutes, for a service whose visitors choose.
    #[serde(default)]
    minutes: i64,
}

fn seven() -> i64 {
    7
}
fn one() -> i64 {
    1
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Cancel {
    /// The booking's or event's id.
    id: String,
    /// A value of the organization's cancellation reasons, such as plans-changed.
    #[serde(default)]
    why: String,
    /// What the visitor is told.
    #[serde(default)]
    note: String,
    /// Give back this amount instead of all that was paid (owners and admins).
    #[serde(default)]
    refund: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Move {
    /// The booking's id.
    id: String,
    /// The new start, such as 2027-03-28T17:30:00Z, for a service.
    #[serde(default)]
    start: String,
    /// Id of the person, if they want somebody.
    #[serde(default)]
    with: String,
    /// Id of the other event, for a booking of an event.
    #[serde(default)]
    event: String,
    /// Id of the ticket type there; leave it out for the same one.
    #[serde(default)]
    ticket_type: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Pay {
    /// The booking's id.
    id: String,
    amount: f64,
    /// A value of the organization's payment methods, such as cash.
    #[serde(default)]
    method: String,
    /// The bank's or gateway's number.
    #[serde(default)]
    reference: String,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct No {
    /// The booking's id.
    id: String,
    /// What the visitor is told.
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FoundUpi {
    /// The booking's id.
    id: String,
    /// What arrived; leave it out when it is what was to be paid.
    #[serde(default)]
    amount: f64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AskBack {
    /// The booking's id.
    id: String,
    amount: f64,
    /// Why they should get it back; whoever decides reads it.
    why: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Decide {
    /// The booking's id.
    id: String,
    /// approved or denied.
    result: String,
    /// Needed for denied.
    #[serde(default)]
    why: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Say {
    /// The booking's id.
    id: String,
    /// What to tell the visitor.
    text: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SayAll {
    /// The event's id.
    id: String,
    /// What to tell everybody who booked.
    text: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Change {
    /// The booking's id.
    id: String,
    changes: Edit,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Finish {
    /// The booking's id.
    id: String,
    /// They came (true) or did not (false).
    came: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Ticket {
    /// The 16 letters and digits of the ticket.
    code: String,
    /// Id of the event at this door.
    #[serde(default)]
    event: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EventEdit {
    /// The event's id.
    id: String,
    /// The version you read.
    version: i64,
    plan: Plan,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SeriesEdit {
    /// The id of the repeating event.
    id: String,
    plan: Plan,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Switch {
    /// The id of the event.
    id: String,
    /// Take bookings again; false closes it for now.
    open: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Copy {
    /// The id of the event to copy.
    id: String,
    /// When the new one starts there, such as 2027-03-28T18:30.
    start: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Owner {
    /// Id of a place, person or room, or "common" for the hours of everybody else.
    owner: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewHours {
    /// Id of a place, person or room, or "common".
    owner: String,
    /// Leave it out to take its own hours away.
    #[serde(default)]
    hours: Option<Hours>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OneDay {
    /// Id of a place, person or room that has its own hours, or "common".
    owner: String,
    /// The day, such as 2027-03-28.
    day: String,
    hours: DayHours,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewCrew {
    /// Id of the service.
    service: String,
    crew: Crew,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewSettings {
    /// Only the settings to change, named as get_booking_settings shows them.
    changes: Map<String, Value>,
}

fn cx(call: &ToolCall) -> Cx<'_> {
    Cx {
        r: &call.state.records,
        org: &call.org,
        who: &call.actor,
    }
}

fn boss(call: &ToolCall) -> bool {
    call.person.as_ref().is_none_or(|p| p.manages())
}

async fn step(call: &ToolCall, id: &str, what: &str, s: Step) -> ApiResult<Value> {
    let cx = cx(call);
    let b = staff::act(cx, boss(call), id, what, &s).await?;
    staff::full(cx, &Setup::load(cx).await?, &b).await
}

async fn event_step(call: &ToolCall, id: &str, what: &str, s: Step) -> ApiResult<Value> {
    let cx = cx(call);
    let e = staff::event_act(cx, boss(call), id, what, &s).await?;
    staff::event_full(cx, &Setup::load(cx).await?, &e).await
}

async fn find(call: &ToolCall, f: &Find) -> ApiResult<Value> {
    let cx = cx(call);
    let mut of = Document::new();
    for (key, v) in [
        ("status", &f.status),
        ("event", &f.event),
        ("service", &f.service),
    ] {
        if !v.is_empty() {
            of.insert(format!("values.{key}"), v);
        }
    }
    let all = cx.find(MODULE, of, doc! { "values.startsAt": -1 }).await?;
    let words = f.q.trim().to_lowercase();
    let says = |b: &&crate::cx::Rec| {
        let said = ["name", "email", "phone", "number", "what"].map(|k| b.v.s(k).to_lowercase());
        said.iter().any(|t| t.contains(&words))
    };
    let setup = Setup::load(cx).await?;
    let found: Vec<_> = all.iter().filter(says).collect();
    let shown: Vec<Value> = found
        .iter()
        .take(50)
        .map(|b| staff::row(&setup, b))
        .collect();
    Ok(json!({ "total": found.len(), "bookings": shown }))
}

async fn settings(call: &ToolCall, changes: Map<String, Value>) -> ApiResult<Value> {
    let cx = cx(call);
    let mut now = staff::json_of(&Settings::of(cx).await?)?;
    for (key, v) in changes {
        if key == "version" || now.get(&key).is_none() {
            return Err(ApiError::bad_request(format!(
                "There is no setting \"{key}\"."
            )));
        }
        now[key] = v;
    }
    let new: Settings =
        serde_json::from_value(now).map_err(|e| ApiError::bad_request(e.to_string()))?;
    staff::json_of(&new.save(cx).await?)
}

pub fn tools() -> Vec<McpTool> {
    let members = vec![
        McpTool::read("bookings_today", "Who comes today, what waits for the team, refunds due, events with too few people and how full everyone is this week.", |c: ToolCall, _: Nothing| async move {
            let cx = cx(&c);
            staff::today(cx, &Setup::load(cx).await?).await
        }),
        McpTool::read("bookings_calendar", "Appointments, events, days off and closed times between two days, for everybody or for one person, room or place; with a service also its free times.", |c: ToolCall, a: Span| async move {
            let cx = cx(&c);
            staff::calendar(cx, &Setup::load(cx).await?, &a).await
        }),
        McpTool::read("find_bookings", "Find bookings by words, status, event or service; the 50 latest that fit.", |c: ToolCall, a: Find| async move { find(&c, &a).await }),
        McpTool::read("get_booking", "Everything about one booking: people, rules, payments, conversation and history.", |c: ToolCall, a: One| async move {
            let cx = cx(&c);
            staff::full(cx, &Setup::load(cx).await?, &Booking::of(cx, &a.id).await?).await
        }),
        McpTool::read("free_times", "Free times of a service with places left and prices. Use a start from here to book or move.", |c: ToolCall, a: FreeTimes| async move {
            let cx = cx(&c);
            let asked = public::Days { service: a.service, from: a.from, days: a.days, guests: a.guests, with: a.with, minutes: a.minutes };
            public::free(cx, &Setup::load(cx).await?, &asked).await
        }),
        McpTool::read("quote_booking", "What a booking would cost, with price rules and a coupon. Books nothing.", |c: ToolCall, a: NewBooking| async move {
            let cx = cx(&c);
            Ok(bookings::quote(cx, &Setup::load(cx).await?, &a.ask("ai")).await?.json())
        }),
        McpTool::write("book_for", "Book a service or an event for somebody. It is confirmed at once and they get a message.", |c: ToolCall, a: NewBooking| async move {
            let cx = cx(&c);
            let setup = Setup::load(cx).await?;
            let (b, _) = bookings::make(cx, &setup, &a.ask("ai")).await?;
            staff::full(cx, &setup, &b).await
        }),
        McpTool::write("move_booking", "Move a booking to another start, person or event. The visitor gets a message.", |c: ToolCall, a: Move| async move {
            step(&c, &a.id, "move", Step { start: a.start, with: a.with, event: a.event, ticket_type: a.ticket_type, ..Step::default() }).await
        }),
        McpTool::write("cancel_booking", "Cancel a booking. The visitor is told and all money they paid is marked to give back, unless refund says less.", |c: ToolCall, a: Cancel| async move {
            step(&c, &a.id, "cancel", Step { reason: a.why, note: a.note, refund: a.refund, ..Step::default() }).await
        })
        .confirmed(),
        McpTool::write("confirm_booking", "Confirm a booking that waits for the team, or one that waits for money without it.", |c: ToolCall, a: One| async move { step(&c, &a.id, "confirm", Step::default()).await }),
        McpTool::write("decline_booking", "Say no to somebody who asked for a place at an event or service that the team accepts people for. They are told, their place is free again and what they paid goes back.", |c: ToolCall, a: No| async move {
            step(&c, &a.id, "decline", Step { note: a.note, ..Step::default() }).await
        })
        .confirmed(),
        McpTool::write("confirm_upi_payment", "The UPI payment a guest gave a reference for is in the bank account: count it. Only after somebody looked there; the reference alone proves nothing.", |c: ToolCall, a: FoundUpi| async move {
            step(&c, &a.id, "upi-confirm", Step { amount: a.amount, ..Step::default() }).await
        })
        .confirmed(),
        McpTool::write("reject_upi_payment", "The UPI payment a guest gave a reference for is not in the bank account. They are told and can pay again.", |c: ToolCall, a: No| async move {
            step(&c, &a.id, "upi-reject", Step { note: a.note, ..Step::default() }).await
        })
        .confirmed(),
        McpTool::read("booking_insights", "How often the pages of events and services were opened and how many booked there, for each day and page, with the average rating.", |c: ToolCall, a: Asked| async move {
            let cx = cx(&c);
            visits::report(cx, &Setup::load(cx).await?, &a).await
        }),
        McpTool::write("record_booking_payment", "Write down money received for a booking. Finance hears of it.", |c: ToolCall, a: Pay| async move { pay(&c, "pay", a).await }),
        McpTool::write("record_booking_refund", "Write down money given back for a booking (owners and admins, others after a yes to ask_booking_refund).", |c: ToolCall, a: Pay| async move { pay(&c, "refund", a).await }).confirmed(),
        McpTool::write("ask_booking_refund", "Ask owners and admins whether money may be given back for a booking. The request waits in the approvals of the Admin portal.", |c: ToolCall, a: AskBack| async move {
            step(&c, &a.id, "ask-refund", Step { amount: a.amount, note: a.why, ..Step::default() }).await
        }),
        McpTool::write("withdraw_refund_request", "Take back a request to give money back that has no answer yet.", |c: ToolCall, a: One| async move { step(&c, &a.id, "unask", Step::default()).await }),
        McpTool::write("decide_booking_result", "Say what came out of a visit: approved or denied. Other portals hear of it. For owners, admins and the person the booking was with.", |c: ToolCall, a: Decide| async move {
            step(&c, &a.id, "decide", Step { reason: a.result, note: a.why, ..Step::default() }).await
        })
        .confirmed(),
        McpTool::write("message_visitor", "Write to the visitor of a booking.", |c: ToolCall, a: Say| async move { step(&c, &a.id, "say", Step { text: a.text, ..Step::default() }).await }),
        McpTool::write("edit_booking", "Change the name, phone, link to join, names of the people, who else gets the invite, or the team's note of a booking.", |c: ToolCall, a: Change| async move {
            let cx = cx(&c);
            let setup = Setup::load(cx).await?;
            let b = bookings::edit(cx, &setup, &a.id, &a.changes).await?;
            staff::full(cx, &setup, &b).await
        }),
        McpTool::write("finish_booking", "Mark a visit as done or as not come.", |c: ToolCall, a: Finish| async move { step(&c, &a.id, "finish", Step { came: Some(a.came), ..Step::default() }).await }),
        McpTool::write("resend_booking", "Send the visitor their booking again with a new private link.", |c: ToolCall, a: One| async move { step(&c, &a.id, "resend", Step::default()).await }),
        McpTool::write("check_in_ticket", "Let in whoever shows this ticket code. Says why when it does not work.", |c: ToolCall, a: Ticket| async move {
            let cx = cx(&c);
            door::check_in(cx, &Setup::load(cx).await?, &a.code, &a.event).await
        }),
        McpTool::read("booking_meetings", "The online meetings the note taker was sent to, newest first, of one booking or of all.", |c: ToolCall, a: Met| async move {
            let cx = cx(&c);
            let of = match a.booking.as_str() {
                "" => None,
                id => Some(Booking::of(cx, id).await?),
            };
            meetings::list(cx, of.as_ref()).await
        }),
        McpTool::read("get_booking_meeting", "One meeting with its notes: summary, decisions, action items, follow-ups and blockers.", |c: ToolCall, a: One| async move { meetings::page(cx(&c), &a.id).await }),
        McpTool::write("send_booking_note_taker", "Send the note taker to the Google Meet of a booking. It joins as a guest, listens and writes notes. Ask the person first, and never say for them that everyone was told.", |c: ToolCall, a: SendNotes| async move {
            let cx = cx(&c);
            let b = Booking::of(cx, &a.booking).await?;
            meetings::send(cx, &b, &a.how).await?;
            meetings::list(cx, Some(&b)).await
        })
        .confirmed(),
        McpTool::write("tick_booking_meeting_action", "Tick an action item of a meeting, or take the tick back.", |c: ToolCall, a: TickItem| async move {
            meetings::tick(cx(&c), &a.id, a.index, &a.text, a.done).await
        }),
        McpTool::read("get_event", "Everything about one event: places, who booked, who waits, who came.", |c: ToolCall, a: One| async move {
            let cx = cx(&c);
            staff::event_full(cx, &Setup::load(cx).await?, &cx.get(events::MODULE, &a.id).await?).await
        }),
        McpTool::write("create_event", "Write a new event as a draft. Open it with publish_event.", |c: ToolCall, a: Plan| async move {
            let cx = cx(&c);
            let setup = Setup::load(cx).await?;
            staff::event_full(cx, &setup, &events::create(cx, &setup, &a, "").await?).await
        }),
        McpTool::write("change_event", "Change an event. A new time or place moves everybody who booked and tells them.", |c: ToolCall, a: EventEdit| async move {
            let cx = cx(&c);
            let setup = Setup::load(cx).await?;
            staff::event_full(cx, &setup, &events::update(cx, &setup, &a.id, a.version, &a.plan).await?).await
        })
        .confirmed(),
        McpTool::write("publish_event", "Open a draft or cancelled event for booking and tell the people who follow events like it.", |c: ToolCall, a: One| async move { event_step(&c, &a.id, "publish", Step::default()).await }),
        McpTool::write("close_event_booking", "Stop new bookings of an event for now, or take them again with open true. Its page and its bookings stay.", |c: ToolCall, a: Switch| async move {
            event_step(&c, &a.id, if a.open { "open-booking" } else { "close-booking" }, Step::default()).await
        }),
        McpTool::write("cancel_event", "Call an event off: every booking is cancelled with all money back and everybody is told (owners and admins).", |c: ToolCall, a: Cancel| async move {
            event_step(&c, &a.id, "cancel", Step { reason: a.why, note: a.note, ..Step::default() }).await
        })
        .confirmed(),
        McpTool::write("complete_event", "Close an event that has taken place; people who did not check in count as not come.", |c: ToolCall, a: One| async move { event_step(&c, &a.id, "complete", Step::default()).await }),
        McpTool::write("copy_event", "The same event again on another date, as a draft.", |c: ToolCall, a: Copy| async move { event_step(&c, &a.id, "copy", Step { start: a.start, ..Step::default() }).await }),
        McpTool::write("message_event", "Write one message to everybody who booked an event. Each one gets it by email (and WhatsApp when that is on).", |c: ToolCall, a: SayAll| async move {
            event_step(&c, &a.id, "say", Step { text: a.text, ..Step::default() }).await
        })
        .confirmed(),
        McpTool::read("get_repeating_event", "A repeating event: its plan, its rule, the dates to come and the ones that were left out.", |c: ToolCall, a: One| async move { staff::series_full(cx(&c), &a.id).await }),
        McpTool::write("repeat_event", "Make an event that repeats daily, weekly or monthly; its dates are added some weeks ahead.", |c: ToolCall, a: NewSeries| async move {
            let cx = cx(&c);
            staff::series_json(&series::create(cx, &Setup::load(cx).await?, &a.plan, &a.rule, a.publish).await?)
        }),
        McpTool::write("change_repeating_event", "Change every event of a series that is still to come. People who booked are told about a new time.", |c: ToolCall, a: SeriesEdit| async move {
            let cx = cx(&c);
            let n = series::update(cx, &Setup::load(cx).await?, &a.id, &a.plan).await?;
            Ok(json!({ "changed": n }))
        })
        .confirmed(),
        McpTool::write("stop_repeating_event", "Add no more dates. The events that are there stay.", |c: ToolCall, a: One| async move { staff::series_json(&series::stop(cx(&c), &a.id).await?) }),
        McpTool::write("leave_waitlist", "Take somebody off the waiting list of an event (id of the waitlist record).", |c: ToolCall, a: One| async move {
            let cx = cx(&c);
            events::unwait(cx, &Setup::load(cx).await?, &a.id).await?;
            Ok(json!({ "ok": true }))
        }),
        McpTool::read("get_opening_hours", "The week and special days of a place, person or room.", |c: ToolCall, a: Owner| async move { staff::hours_of(cx(&c), &a.owner).await }),
        McpTool::write("set_opening_hours", "Set the week (Sunday first) and special days of a place, person or room.", |c: ToolCall, a: NewHours| async move {
            let cx = cx(&c);
            staff::hours_of(cx, &a.owner).await?;
            hours::keep(cx, &a.owner, a.hours).await?;
            staff::hours_of(cx, &a.owner).await
        }),
        McpTool::read("service_day", "One day of a service: its free times, the times that are closed for visitors, and whose hours count that day.", |c: ToolCall, a: days::Asked| async move {
            let cx = cx(&c);
            days::day(cx, &Setup::load(cx).await?, &a).await
        }),
        McpTool::write("close_time", "Close a time of a service's people and rooms for visitors. Bookings that were made stay, and the team can still book it.", |c: ToolCall, a: days::NewBlock| async move {
            let cx = cx(&c);
            days::close(cx, &Setup::load(cx).await?, &a).await?;
            Ok(json!({ "closed": true }))
        }),
        McpTool::write("open_closed_time", "Open a time again that was closed for visitors (id from service_day or bookings_calendar).", |c: ToolCall, a: One| async move {
            days::open(cx(&c), &a.id).await?;
            Ok(json!({ "open": true }))
        }),
        McpTool::write("set_hours_of_day", "Set the hours of one day for a place, person or room with its own hours, or for everybody.", |c: ToolCall, a: OneDay| async move { days::change(cx(&c), &a.owner, &a.day, a.hours).await }),
        McpTool::read("get_service_crew", "Which people, rooms and equipment a service may take (id of the service).", |c: ToolCall, a: One| async move { staff::json_of(&Crew::of(cx(&c), &a.id).await?) }),
        McpTool::write("set_service_crew", "Set which people, rooms and equipment a service may take; it needs one of each list that is not empty.", |c: ToolCall, a: NewCrew| async move {
            let cx = cx(&c);
            a.crew.keep(cx, &cx.get("services", &a.service).await?).await?;
            staff::json_of(&a.crew)
        }),
        McpTool::read("get_booking_settings", "The booking page and its rules: look, time zone, payment, reminders, holds.", |c: ToolCall, _: Nothing| async move { staff::json_of(&Settings::of(cx(&c)).await?) }),
    ];
    let mut all: Vec<McpTool> = members.into_iter().map(McpTool::for_members).collect();
    all.push(
        McpTool::write(
            "save_booking_settings",
            "Change the booking page and its rules.",
            |c: ToolCall, a: NewSettings| async move { settings(&c, a.changes).await },
        )
        .confirmed(),
    );
    all
}

async fn pay(call: &ToolCall, what: &str, a: Pay) -> ApiResult<Value> {
    let s = Step {
        amount: a.amount,
        method: a.method,
        reference: a.reference,
        note: a.note,
        ..Step::default()
    };
    step(call, &a.id, what, s).await
}
