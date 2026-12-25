//! The diary: which times are free for a list of services, booking them, moving and cancelling. An appointment is a chain
//! of services, one after the other (or `together` with the one before, when two people work on a client at once), each
//! with one person who is at work, does that kind of service and is not busy. Everything that takes a time runs under one
//! lock per organization, so an hour is never given twice.

use crate::kit::{
    Get, Values, by_phone, conflict, find, invalid, local_ms, local_text, locked, missing, ms,
    must, next_in, now_ms, patch, rupees, stamp, vals,
};
use crate::shop::{Shop, on, whole};
use crate::{notify, settings};
use mongodb::bson::{Document, doc};
use portal_engine::calendar::{add_days, weekday, weekday_numbers};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_date;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// The lock of everything that takes a time, a session or money.
pub const LOCK: &str = "diary";
const MINUTE: i64 = 60_000;
/// An appointment that may still change.
pub const OPEN: [&str; 4] = ["booked", "confirmed", "arrived", "in-service"];

/// The most appointments somebody has ahead of them by booking in the app.
const MOST_AHEAD: usize = 5;

/// One service a client wants.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Wish {
    /// Id of the service.
    pub service: String,
    /// Id of the team member; empty for anyone who does it and is free.
    #[serde(default)]
    pub staff: String,
    /// At the same time as the service before it, by someone else.
    #[serde(default)]
    pub together: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ask {
    /// Id of the branch.
    pub branch: String,
    /// The day, YYYY-MM-DD.
    pub day: String,
    /// The services, in order.
    pub services: Vec<Wish>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewClient {
    pub name: String,
    pub phone: String,
    #[serde(default)]
    pub email: String,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Book {
    /// Id of a client; or give `newClient` (someone with the same phone is found again).
    #[serde(default)]
    pub client: String,
    #[serde(default)]
    pub new_client: Option<NewClient>,
    /// Id of the branch.
    pub branch: String,
    /// When it starts (RFC 3339, or YYYY-MM-DD HH:MM in the organization's time zone). Left out with `walkIn`: now.
    #[serde(default)]
    pub starts_at: String,
    /// The services, in order.
    pub services: Vec<Wish>,
    /// The client is here now: their appointment starts as arrived, also outside working hours.
    #[serde(default)]
    pub walk_in: bool,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Move {
    /// The new start (RFC 3339, or YYYY-MM-DD HH:MM in the organization's time zone).
    pub starts_at: String,
    /// Another team member for some of the services: id of the service done (a line of the appointment) to id of the person.
    #[serde(default)]
    pub staff: BTreeMap<String, String>,
}

/// When one person can work on a day.
#[derive(Debug, Clone, Default)]
pub struct Duty {
    /// Start and end of their hours; none on a day off.
    pub hours: Option<(i64, i64)>,
    pub busy: Vec<(i64, i64)>,
}

impl Duty {
    fn free(&self, from: i64, until: i64, any_hour: bool) -> bool {
        let at_work = any_hour || self.hours.is_some_and(|(a, b)| a <= from && until <= b);
        at_work && self.busy.iter().all(|(a, b)| until <= *a || *b <= from)
    }

    fn load(&self) -> i64 {
        self.busy.iter().map(|(a, b)| b - a).sum()
    }
}

/// A service with its person and time.
#[derive(Debug, Clone)]
pub struct Placed {
    pub service: String,
    pub staff: String,
    pub from: i64,
    pub until: i64,
    pub busy_until: i64,
    pub price: f64,
}

/// Everyone's hours and what they are busy with on a day; `except` leaves one appointment out.
pub async fn duties(
    records: &Records,
    org: &str,
    shop: &Shop,
    day: &str,
    except: &str,
) -> ApiResult<HashMap<String, Duty>> {
    let weekday = weekday(day).ok_or_else(|| invalid("day", "Choose a day."))?;
    let mut clock: HashMap<String, i64> = HashMap::new();
    let mut out: HashMap<String, Duty> = HashMap::new();
    for p in &shop.staff {
        let mut duty = Duty::default();
        let branch = shop.branches.iter().find(|b| b.id == p.s("branch"));
        let off = |r: &RecordView| weekday_numbers(&r.list("daysOff")).contains(&weekday);
        if let Some(b) = branch.filter(|b| on(b) && !off(b) && !off(p)) {
            let own = |key: &str, shared: &str| match p.s(key) {
                "" => b.s(shared).to_owned(),
                t => t.to_owned(),
            };
            // Nobody works while the branch is closed.
            let from = own("starts", "opens").max(b.s("opens").to_owned());
            let until = own("ends", "closes").min(b.s("closes").to_owned());
            let mut at = [0; 2];
            for (i, time) in [from, until].into_iter().enumerate() {
                at[i] = match clock.get(&time) {
                    Some(t) => *t,
                    None => {
                        let t = local_ms(records, org, &format!("{day} {time}"))
                            .await
                            .unwrap_or(0);
                        clock.insert(time, t);
                        t
                    }
                };
            }
            duty.hours = (at[0] < at[1]).then_some((at[0], at[1]));
        }
        out.insert(p.id.clone(), duty);
    }
    // A day is at most 25 hours; what began the evening before may still run.
    let from = local_ms(records, org, &format!("{day} 00:00"))
        .await
        .unwrap_or(0);
    let near = |start: &str, end: &str| {
        doc! { start: { "$lt": stamp(from + 49 * 60 * MINUTE) }, end: { "$gt": stamp(from - 24 * 60 * MINUTE) } }
    };
    let mut lines = near("values.startsAt", "values.busyUntil");
    // Someone whose client has paid and left is free, however long the visit was planned.
    lines.insert("values.status", "open");
    lines.insert("values.appointment", doc! { "$ne": except });
    for v in query(records, org, "visits", lines).await? {
        take(&mut out, &v, "startsAt", "busyUntil");
    }
    let away = near("values.from", "values.until");
    for t in query(records, org, "time-off", away).await? {
        take(&mut out, &t, "from", "until");
    }
    Ok(out)
}

fn take(duties: &mut HashMap<String, Duty>, r: &RecordView, from: &str, until: &str) {
    if let (Some(d), Some(a), Some(b)) =
        (duties.get_mut(r.s("staff")), ms(r.s(from)), ms(r.s(until)))
    {
        d.busy.push((a, b));
    }
}

/// Records of a module by a filter on their values.
pub async fn query(
    records: &Records,
    org: &str,
    module: &str,
    mut filter: Document,
) -> ApiResult<Vec<RecordView>> {
    filter.insert("orgId", org);
    filter.insert("deletedAt", mongodb::bson::Bson::Null);
    let mut rows = records
        .db
        .collection::<Document>(module)
        .find(filter)
        .sort(doc! { "values.startsAt": 1, "createdAt": 1 })
        .limit(5000)
        .await?;
    let mut out = vec![];
    while rows.advance().await? {
        out.push(RecordView::from_doc(&rows.deserialize_current()?));
    }
    Ok(out)
}

/// Puts the services one after the other from `start`; the message says which one does not fit.
pub fn place(
    shop: &Shop,
    duties: &HashMap<String, Duty>,
    branch: &str,
    start: i64,
    wishes: &[Wish],
    any_hour: bool,
) -> ApiResult<Vec<Placed>> {
    let mut out: Vec<Placed> = vec![];
    let (mut from, mut end) = (start, start);
    for w in wishes {
        let service = shop.service(&w.service)?;
        if !w.together {
            from = end;
        }
        let mut able: Vec<&RecordView> = shop
            .staff
            .iter()
            .filter(|p| w.staff.is_empty() || p.id == w.staff)
            .filter(|p| shop.does(p, service, branch))
            .collect();
        if able.is_empty() {
            let name = service.s("name");
            return Err(invalid(
                "services",
                format!("Nobody chosen here does {name}."),
            ));
        }
        // Who has the least to do gets the work.
        able.sort_by_key(|p| {
            (
                duties.get(&p.id).map_or(0, Duty::load),
                p.s("name").to_owned(),
            )
        });
        let fits = able.into_iter().find_map(|p| {
            let (price, minutes) = shop.price(service, p);
            let until = from + minutes * MINUTE;
            let busy_until = until + whole(service.f("after")).max(0) * MINUTE;
            let mine = out.iter().filter(|x| x.staff == p.id);
            let clear = mine
                .into_iter()
                .all(|x| busy_until <= x.from || x.until <= from);
            // Cleaning up may run past closing time.
            let duty = duties.get(&p.id)?;
            (clear && duty.free(from, until, any_hour) && duty.free(from, busy_until, true)).then(
                || Placed {
                    service: service.id.clone(),
                    staff: p.id.clone(),
                    from,
                    until,
                    busy_until,
                    price,
                },
            )
        });
        let Some(p) = fits else {
            let name = service.s("name");
            return Err(conflict(format!("Nobody is free for {name} at this time.")));
        };
        end = end.max(p.until);
        out.push(p);
    }
    Ok(out)
}

fn wanted(wishes: &[Wish]) -> ApiResult<()> {
    if wishes.is_empty() || wishes.len() > 12 {
        return Err(invalid("services", "Choose 1 to 12 services."));
    }
    Ok(())
}

/// The free times of a day for a list of services: `{ day, times: [{ startsAt, endsAt, total, staff }] }`.
pub async fn slots(records: &Records, org: &str, a: &Ask) -> ApiResult<Value> {
    slots_without(records, org, a, "").await
}

/// The free times as if one appointment were not there, for moving it.
pub async fn slots_without(
    records: &Records,
    org: &str,
    a: &Ask,
    except: &str,
) -> ApiResult<Value> {
    wanted(&a.services)?;
    if !is_date(&a.day) {
        return Err(invalid("day", "Choose a day."));
    }
    let shop = Shop::load(records, org).await?;
    let duties = duties(records, org, &shop, &a.day, except).await?;
    let step = i64::from(settings::load(records, org).await?.slot_minutes) * MINUTE;
    let here = shop.staff.iter().filter(|p| p.s("branch") == a.branch);
    let hours: Vec<(i64, i64)> = here
        .filter_map(|p| duties.get(&p.id).and_then(|d| d.hours))
        .collect();
    let open = hours.iter().map(|h| h.0).min().unwrap_or(0);
    let close = hours.iter().map(|h| h.1).max().unwrap_or(0);
    let mut times = vec![];
    let mut at = open;
    while at < close {
        if at >= now_ms() {
            match place(&shop, &duties, &a.branch, at, &a.services, false) {
                Ok(p) => times.push(json!({
                    "startsAt": stamp(at),
                    "endsAt": stamp(p.iter().map(|x| x.until).max().unwrap_or(at)),
                    "total": rupees(p.iter().map(|x| x.price).sum()),
                    "staff": p.iter().map(|x| shop.person(&x.staff).map_or("", |s| s.s("name"))).collect::<Vec<_>>(),
                })),
                Err(e) if e.status == axum::http::StatusCode::CONFLICT => {}
                Err(e) => return Err(e),
            }
        }
        at += step;
    }
    Ok(json!({ "day": a.day, "times": times }))
}

/// The client of a booking: the one chosen, the one with this phone, or a new one.
pub async fn client_of(
    records: &Records,
    org: &str,
    id: &str,
    new: Option<&NewClient>,
    who: &Actor,
) -> ApiResult<RecordView> {
    if !id.is_empty() {
        return must(records, org, "clients", id).await;
    }
    let n = new.ok_or_else(|| invalid("client", "Choose the client."))?;
    if let Some(c) = by_phone(records, org, "clients", &n.phone).await? {
        return Ok(c);
    }
    let v = vals(
        json!({ "name": n.name.trim(), "phone": n.phone.trim(), "email": n.email.trim(), "whatsapp": true }),
    );
    records.create(org, "clients", &v, None, who).await
}

/// Where a new appointment comes from.
pub struct From<'a> {
    pub booked_by: &'a str,
    pub booking: &'a str,
}

pub async fn book(records: &Records, org: &str, b: &Book, who: &Actor) -> ApiResult<Value> {
    let by = if b.walk_in { "walk-in" } else { "phone" };
    book_by(records, org, b, by, who).await
}

/// Books an appointment made at the desk, by phone or in the app (`by`: walk-in, phone or online).
pub async fn book_by(
    records: &Records,
    org: &str,
    b: &Book,
    by: &str,
    who: &Actor,
) -> ApiResult<Value> {
    wanted(&b.services)?;
    let start = if b.walk_in && b.starts_at.is_empty() {
        now_ms()
    } else {
        let at = local_ms(records, org, &b.starts_at).await;
        at.ok_or_else(|| invalid("startsAt", "Choose a time."))?
    };
    if start < now_ms() - 10 * MINUTE {
        return Err(invalid("startsAt", "This time has passed."));
    }
    // Whole minutes, so that a walk-in ends on a minute too.
    let start = start.div_euclid(MINUTE) * MINUTE;
    let made = locked(records, org, LOCK, async {
        let shop = Shop::load(records, org).await?;
        branch_open(&shop, &b.branch)?;
        let day = local_text(records, org, start).await[..10].to_owned();
        let duties = duties(records, org, &shop, &day, "").await?;
        let placed = place(&shop, &duties, &b.branch, start, &b.services, b.walk_in)?;
        let client = client_of(records, org, &b.client, b.new_client.as_ref(), who).await?;
        if by == "online" {
            room(records, org, &client.id).await?;
        }
        let from = From {
            booked_by: by,
            booking: "",
        };
        write(
            records, org, &shop, &client, &b.branch, &placed, &b.notes, &from, who,
        )
        .await
    })
    .await?;
    if !b.walk_in {
        notify::appointment(records, org, &made, "booked").await?;
    }
    page(records, org, &made.id).await
}

/// Is it still to come, so that the client may change it themselves?
pub fn changeable(a: &RecordView) -> bool {
    matches!(a.s("status"), "booked" | "confirmed")
        && ms(a.s("startsAt")).is_some_and(|t| t > now_ms())
}

/// Whether a client may book one more in the app. Run it under [`LOCK`], so that two at once are counted.
async fn room(records: &Records, org: &str, client: &str) -> ApiResult<()> {
    let all = find(records, org, "appointments", json!({ "client": client })).await?;
    if all.iter().filter(|a| changeable(a)).count() < MOST_AHEAD {
        return Ok(());
    }
    Err(conflict(
        "You have five appointments ahead. Call the salon for more.",
    ))
}

pub fn branch_open(shop: &Shop, id: &str) -> ApiResult<()> {
    let open = shop.branches.iter().any(|b| b.id == id && on(b));
    if open {
        Ok(())
    } else {
        Err(missing("The branch"))
    }
}

/// Saves an appointment and its services. Run it under [`LOCK`].
#[allow(clippy::too_many_arguments)]
pub async fn write(
    records: &Records,
    org: &str,
    shop: &Shop,
    client: &RecordView,
    branch: &str,
    placed: &[Placed],
    notes: &str,
    from: &From<'_>,
    who: &Actor,
) -> ApiResult<RecordView> {
    let number = format!("S{}", 1000 + next_in(records, org, "appointments").await?);
    let mut v = times(shop, placed);
    v.extend(vals(json!({
        "number": number, "client": client.id, "clientName": client.s("name"), "phone": client.s("phone"),
        "email": client.s("email"), "branch": branch, "bookedBy": from.booked_by,
        "status": if from.booked_by == "walk-in" { "arrived" } else { "booked" },
        "discount": 0, "tip": 0, "paid": 0, "payment": "unpaid", "notes": notes.trim(), "bookingId": from.booking,
    })));
    let a = records.create(org, "appointments", &v, None, who).await?;
    for (i, p) in placed.iter().enumerate() {
        let mut line = line_of(shop, p);
        line.extend(vals(json!({
            "appointment": a.id, "client": client.id, "status": "open", "covered": "client", "position": i,
            "online": !from.booking.is_empty(),
        })));
        records.create(org, "visits", &line, None, who).await?;
    }
    Ok(a)
}

/// What an appointment says about its services.
fn times(shop: &Shop, placed: &[Placed]) -> Values {
    let names: Vec<&str> = placed
        .iter()
        .filter_map(|p| shop.services.get(&p.service).map(|s| s.s("name")))
        .collect();
    let total = rupees(placed.iter().map(|p| p.price).sum());
    vals(json!({
        "what": names.join(", "),
        "startsAt": stamp(placed.iter().map(|p| p.from).min().unwrap_or(0)),
        "endsAt": stamp(placed.iter().map(|p| p.until).max().unwrap_or(0)),
        "subtotal": total, "total": total, "due": total,
    }))
}

fn line_of(shop: &Shop, p: &Placed) -> Values {
    let name = shop.services.get(&p.service).map_or("", |s| s.s("name"));
    let person = shop.person(&p.staff).map_or("", |s| s.s("email"));
    vals(json!({
        "what": name, "service": p.service, "staff": p.staff, "person": person, "startsAt": stamp(p.from),
        "endsAt": stamp(p.until), "busyUntil": stamp(p.busy_until), "price": p.price, "net": p.price,
    }))
}

/// The services of an appointment, in order.
pub async fn lines(records: &Records, org: &str, id: &str) -> ApiResult<Vec<RecordView>> {
    let mut all = find(records, org, "visits", json!({ "appointment": id })).await?;
    all.sort_by_key(|l| whole(l.f("position")));
    Ok(all)
}

/// `{ appointment, lines, payments }`, with names filled in.
pub async fn page(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let a = must(records, org, "appointments", id).await?;
    let shop = Shop::load(records, org).await?;
    let lines = lines(records, org, id).await?;
    let paid = find(records, org, "payments", json!({ "appointment": id })).await?;
    let lines: Vec<Value> = lines.iter().map(|l| shown(&shop, l)).collect();
    let paid: Vec<Value> = paid
        .iter()
        .map(|p| json!({ "id": p.id, "amount": p.f("amount"), "method": p.s("method"), "at": p.created_at, "by": p.created_by }))
        .collect();
    Ok(json!({ "appointment": a.json(), "lines": lines, "payments": paid }))
}

/// A service of an appointment as the screens show it. What it earns the person is on the commission sheets only.
fn shown(shop: &Shop, l: &RecordView) -> Value {
    json!({
        "id": l.id, "appointment": l.s("appointment"), "service": l.s("service"), "what": l.s("what"), "staff": l.s("staff"),
        "staffName": shop.person(l.s("staff")).map_or("", |p| p.s("name")), "startsAt": l.s("startsAt"), "endsAt": l.s("endsAt"),
        "status": l.s("status"), "price": l.f("price"), "net": l.f("net"), "covered": l.s("covered"),
    })
}

/// The services of an appointment as they were asked for; `staff` names other people for some lines.
pub fn wishes(lines: &[RecordView], staff: &BTreeMap<String, String>) -> Vec<Wish> {
    let wish = |(i, l): (usize, &RecordView)| Wish {
        service: l.s("service").to_owned(),
        staff: staff
            .get(&l.id)
            .map_or(l.s("staff"), String::as_str)
            .to_owned(),
        together: i > 0 && lines[i - 1].s("startsAt") == l.s("startsAt"),
    };
    lines.iter().enumerate().map(wish).collect()
}

pub fn still_open(a: &RecordView) -> ApiResult<()> {
    if OPEN.contains(&a.s("status")) {
        Ok(())
    } else {
        Err(conflict("This appointment is over."))
    }
}

pub async fn shift(
    records: &Records,
    org: &str,
    id: &str,
    m: &Move,
    who: &Actor,
) -> ApiResult<Value> {
    let start = local_ms(records, org, &m.starts_at).await;
    let start = start.ok_or_else(|| invalid("startsAt", "Choose a time."))?;
    if start < now_ms() - 10 * MINUTE {
        return Err(invalid("startsAt", "This time has passed."));
    }
    let (after, moved) = locked(records, org, LOCK, async {
        let a = must(records, org, "appointments", id).await?;
        still_open(&a)?;
        let shop = Shop::load(records, org).await?;
        let now = lines(records, org, id).await?;
        let wishes = wishes(&now, &m.staff);
        let day = local_text(records, org, start).await[..10].to_owned();
        let duties = duties(records, org, &shop, &day, id).await?;
        let placed = place(
            &shop,
            &duties,
            a.s("branch"),
            start,
            &wishes,
            a.s("status") == "in-service",
        )?;
        for (l, p) in now.iter().zip(&placed) {
            patch(records, org, "visits", &l.id, &line_of(&shop, p), who).await?;
        }
        let mut v = times(&shop, &placed);
        let moved = ms(v.s("startsAt")) != ms(a.s("startsAt"));
        if moved {
            v.insert("reminded".into(), json!(false));
        }
        Ok((
            patch(records, org, "appointments", id, &v, who).await?,
            moved,
        ))
    })
    .await?;
    if moved {
        notify::appointment(records, org, &after, "moved").await?;
    }
    page(records, org, id).await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Status {
    /// confirmed, arrived, in-service, cancelled or no-show. A visit is finished by its bill.
    pub status: String,
    /// Why it is cancelled.
    #[serde(default)]
    pub reason: String,
}

pub async fn status(
    records: &Records,
    org: &str,
    id: &str,
    s: &Status,
    who: &Actor,
) -> ApiResult<Value> {
    let after = locked(records, org, LOCK, async {
        let a = must(records, org, "appointments", id).await?;
        still_open(&a)?;
        let rank = |x: &str| OPEN.iter().position(|o| *o == x);
        let over = matches!(s.status.as_str(), "cancelled" | "no-show");
        if !over && rank(&s.status) <= rank(a.s("status")) {
            return Err(invalid("status", "Choose what happens next."));
        }
        if s.status == "no-show" && ms(a.s("startsAt")).is_some_and(|t| t > now_ms()) {
            return Err(conflict("The appointment has not started yet."));
        }
        if over {
            for l in lines(records, org, id).await? {
                let gone = vals(json!({ "status": "cancelled" }));
                patch(records, org, "visits", &l.id, &gone, who).await?;
            }
        }
        let v = vals(json!({ "status": s.status, "cancelReason": s.reason.trim(), "due": if over { 0.0 } else { a.f("due") } }));
        patch(records, org, "appointments", id, &v, who).await
    })
    .await?;
    if s.status == "cancelled" {
        notify::appointment(records, org, &after, "cancelled").await?;
    }
    page(records, org, id).await
}

/// A day of a branch for the diary: `{ day, staff: [{ id, name, level, hours, away }], appointments: [{ …, lines }] }`.
pub async fn day(records: &Records, org: &str, branch: &str, day: &str) -> ApiResult<Value> {
    let day = if day.is_empty() {
        records.today(org).await
    } else {
        day.to_owned()
    };
    if !is_date(&day) {
        return Err(invalid("day", "Choose a day."));
    }
    let shop = Shop::load(records, org).await?;
    let duties = duties(records, org, &shop, &day, "").await?;
    let at = async |d: &str| {
        let t = local_ms(records, org, &format!("{d} 00:00")).await;
        stamp(t.unwrap_or(0))
    };
    let (from, until) = (at(&day).await, at(&add_days(&day, 1)).await);
    let mut filter = doc! { "values.startsAt": { "$gte": from, "$lt": until } };
    if !branch.is_empty() {
        filter.insert("values.branch", branch);
    }
    let appointments = query(records, org, "appointments", filter).await?;
    let ids: Vec<&str> = appointments.iter().map(|a| a.id.as_str()).collect();
    let all = query(
        records,
        org,
        "visits",
        doc! { "values.appointment": { "$in": ids } },
    )
    .await?;
    let shown: Vec<Value> = appointments
        .iter()
        .map(|a| {
            let mine = all.iter().filter(|l| l.s("appointment") == a.id);
            let lines: Vec<Value> = mine.map(|l| self::shown(&shop, l)).collect();
            json!({
                "id": a.id, "number": a.s("number"), "client": a.s("client"), "clientName": a.s("clientName"), "phone": a.s("phone"),
                "what": a.s("what"), "status": a.s("status"), "startsAt": a.s("startsAt"), "endsAt": a.s("endsAt"),
                "total": a.f("total"), "due": a.f("due"), "branch": a.s("branch"), "bookedBy": a.s("bookedBy"), "lines": lines,
            })
        })
        .collect();
    let staff: Vec<Value> = shop
        .staff
        .iter()
        .filter(|p| on(p) && (branch.is_empty() || p.s("branch") == branch))
        .map(|p| {
            let hours = duties.get(&p.id).and_then(|d| d.hours);
            let level = shop.levels.get(p.s("level")).map_or("", |l| l.s("name"));
            json!({ "id": p.id, "name": p.s("name"), "level": level, "hours": hours.map(|(a, b)| [stamp(a), stamp(b)]) })
        })
        .collect();
    Ok(json!({ "day": day, "staff": staff, "appointments": shown }))
}

/// Reminds clients of appointments that start soon, once each.
pub async fn remind(records: &Records, org: &str) -> ApiResult<usize> {
    let s = settings::load(records, org).await?;
    if s.reminder_hours == 0 || !s.notify_clients {
        return Ok(0);
    }
    let soon = stamp(now_ms() + i64::from(s.reminder_hours) * 60 * MINUTE);
    // What was booked for within that time heard about it when it was booked.
    let due = doc! {
        "values.status": { "$in": ["booked", "confirmed"] }, "values.reminded": { "$ne": true },
        "values.startsAt": { "$gt": stamp(now_ms()), "$lte": &soon },
    };
    let who = Actor::person("system@salon");
    let mut sent = 0;
    for a in query(records, org, "appointments", due).await? {
        let early = ms(&a.created_at).zip(ms(a.s("startsAt")));
        let told = vals(json!({ "reminded": true }));
        let a = patch(records, org, "appointments", &a.id, &told, &who).await?;
        if early.is_some_and(|(made, at)| at - made > i64::from(s.reminder_hours) * 60 * MINUTE) {
            notify::appointment(records, org, &a, "reminder").await?;
            sent += 1;
        }
    }
    Ok(sent)
}
