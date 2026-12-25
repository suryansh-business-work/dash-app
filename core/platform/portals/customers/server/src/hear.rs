//! What customers do in the other portals, heard as events: each order, sale, visit, booking or ticket is one entry of
//! their timeline, kept up to date, and counts as spent (and earns points) once it is really paid for or done.

use crate::kit::{Get, Values, find, must, patch, rupees, vals};
use crate::people::{self, Seen};
use crate::{points, settings};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::reactions::source_ref;
use portal_engine::records::{Actor, Records};
use serde_json::{Value, json};

/// How to read a module of another portal: `who` are its name, phone and email fields.
struct Source {
    on: &'static str,
    kind: &'static str,
    word: &'static str,
    who: [&'static str; 3],
    title: &'static str,
    amount: &'static str,
    status: &'static str,
    at: &'static str,
    /// The statuses in which its amount is really spent.
    counted: &'static [&'static str],
}

const JOINED: Source = Source {
    on: "",
    kind: "joined",
    word: "Joined",
    who: ["name", "phone", "email"],
    title: "",
    amount: "",
    status: "",
    at: "",
    counted: &[],
};

const SOURCES: [Source; 12] = [
    Source {
        on: "ecomm.orders",
        kind: "order",
        word: "Order",
        who: ["customerName", "phone", "email"],
        title: "number",
        amount: "total",
        status: "status",
        at: "",
        counted: &["paid", "packed", "shipped", "delivered"],
    },
    Source {
        on: "pos.sales",
        kind: "sale",
        word: "Sale",
        who: ["customerName", "customerPhone", "customerEmail"],
        title: "number",
        amount: "total",
        status: "status",
        at: "soldAt",
        counted: &["completed", "partly-refunded"],
    },
    Source {
        on: "laundry.orders",
        kind: "order",
        word: "Laundry",
        who: ["customerName", "phone", "email"],
        title: "number",
        amount: "total",
        status: "status",
        at: "",
        counted: &["delivered"],
    },
    Source {
        on: "salon.appointments",
        kind: "visit",
        word: "Salon",
        who: ["clientName", "phone", "email"],
        title: "what",
        amount: "total",
        status: "status",
        at: "startsAt",
        counted: &["done"],
    },
    Source {
        on: "bookings.bookings",
        kind: "booking",
        word: "Booking",
        who: ["name", "phone", "email"],
        title: "what",
        amount: "price",
        status: "status",
        at: "startsAt",
        counted: &["completed"],
    },
    Source {
        on: "dine.orders",
        kind: "order",
        word: "Food",
        who: ["guestName", "guestPhone", "guestEmail"],
        title: "number",
        amount: "total",
        status: "status",
        at: "",
        counted: &["completed"],
    },
    Source {
        on: "fleet.jobs",
        kind: "delivery",
        word: "Delivery",
        who: ["customerName", "phone", "email"],
        title: "number",
        amount: "",
        status: "status",
        at: "",
        counted: &[],
    },
    Source {
        on: "support.tickets",
        kind: "ticket",
        word: "Ticket",
        who: ["customer", "phone", "email"],
        title: "subject",
        amount: "",
        status: "status",
        at: "",
        counted: &[],
    },
    Source {
        on: "realstate.buyers",
        kind: "enquiry",
        word: "Property enquiry",
        who: ["name", "phone", "email"],
        title: "",
        amount: "",
        status: "stage",
        at: "",
        counted: &[],
    },
    Source {
        on: "laundry.customers",
        ..JOINED
    },
    Source {
        on: "salon.clients",
        ..JOINED
    },
    Source {
        on: "ecomm.customers",
        ..JOINED
    },
];

/// Ratings that other portals collect: the event, its name, phone, email, rating, words and what it is about.
const RATINGS: [(&str, [&str; 6]); 4] = [
    (
        "pos.orders",
        [
            "guestName",
            "guestPhone",
            "",
            "rating",
            "ratingNote",
            "number",
        ],
    ),
    (
        "dine.orders",
        [
            "guestName",
            "guestPhone",
            "guestEmail",
            "rating",
            "ratingNote",
            "number",
        ],
    ),
    (
        "support.tickets",
        [
            "customer", "phone", "email", "rating", "feedback", "subject",
        ],
    ),
    (
        "ecomm.reviews",
        ["reviewer", "", "email", "rating", "comment", ""],
    ),
];

/// The events of the portals there are; those of a portal that comes later are added with it.
pub fn bindings() -> Vec<String> {
    let all = SOURCES
        .iter()
        .map(|s| s.on)
        .chain(RATINGS.iter().map(|r| r.0));
    all.flat_map(|on| ["created", "updated"].map(|did| format!("{on}.{did}")))
        .chain(crate::deals::bindings())
        .collect()
}

pub async fn heard(records: &Records, ev: &Envelope) -> Result<(), String> {
    let v = vals(ev.data.get("values").cloned().unwrap_or(Value::Null));
    let by = Actor {
        email: "system@customers".into(),
        hops: ev.hops + 1,
    };
    if ev.kind.starts_with("crm.") {
        let done = crate::deals::heard(records, ev, &v, &by).await;
        return done.map_err(|e| e.message);
    }
    let Some((on, "created" | "updated")) = ev.kind.rsplit_once('.') else {
        return Ok(());
    };
    // An order made to try the shop is nobody's.
    if v.yes("test") {
        return Ok(());
    }
    let done = async {
        if let Some(s) = SOURCES.iter().find(|s| s.on == on) {
            entry(records, ev, s, &v, &by).await?;
        }
        if let Some((_, keys)) = RATINGS.iter().find(|r| r.0 == on) {
            rating(records, ev, *keys, &v, &by).await?;
        }
        ApiResult::Ok(())
    };
    done.await.map_err(|e| e.message)
}

fn portal(ev: &Envelope) -> &str {
    ev.kind.split('.').next().unwrap_or_default()
}

async fn entry(
    records: &Records,
    ev: &Envelope,
    s: &Source,
    v: &Values,
    by: &Actor,
) -> ApiResult<()> {
    let org = &ev.org_id;
    let Some(source) = source_ref(ev) else {
        return Ok(());
    };
    let known = records.find_by_source(org, "activity", &source).await?;
    let [name, phone, email] = s.who.map(|key| v.s(key).to_owned());
    let who = Seen { name, phone, email };
    let customer = match &known {
        Some(e) => e.s("customer").to_owned(),
        None => match people::know(records, org, &who, by).await? {
            Some(c) => c.id,
            None => return Ok(()),
        },
    };
    let title = match v.s(s.title) {
        "" => s.word.to_owned(),
        t => format!("{}: {t}", s.word),
    };
    let when = [
        v.s(s.at),
        known.as_ref().map_or("", |e| e.s("at")),
        &ev.occurred_at,
    ]
    .into_iter()
    .find(|t| !t.is_empty())
    .unwrap_or_default();
    let amount = (!s.amount.is_empty()).then(|| rupees((v.f(s.amount) - v.f("refunded")).max(0.0)));
    let values = vals(json!({
        "title": title.chars().take(200).collect::<String>(), "customer": customer, "kind": s.kind, "portal": portal(ev), "status": v.s(s.status),
        "amount": amount, "counted": s.counted.contains(&v.s(s.status)), "at": when,
    }));
    let entry = match known {
        Some(e) => patch(records, org, "activity", &e.id, &values, by).await?,
        None => {
            records
                .create(org, "activity", &values, Some(source), by)
                .await?
        }
    };
    people::count(records, org, &customer, by).await?;
    let rules = settings::load(records, org).await?;
    points::earn(records, org, &rules, &entry, by).await?;
    crate::referrals::heard(records, org, &rules, &entry, by).await
}

async fn rating(
    records: &Records,
    ev: &Envelope,
    keys: [&str; 6],
    v: &Values,
    by: &Actor,
) -> ApiResult<()> {
    let org = &ev.org_id;
    // A choice of stars is a text in some portals.
    let stars = v.s(keys[3]).parse().unwrap_or(v.f(keys[3]));
    let (Some(source), true) = (source_ref(ev), (1.0..=5.0).contains(&stars)) else {
        return Ok(());
    };
    let who = Seen {
        name: v.s(keys[0]).into(),
        phone: v.s(keys[1]).into(),
        email: v.s(keys[2]).into(),
    };
    let customer = people::know(records, org, &who, by).await?;
    let name = customer.as_ref().map_or(who.name.as_str(), |c| c.s("name"));
    let mut values = vals(json!({
        "name": if name.is_empty() { "A customer" } else { name }, "customer": customer.as_ref().map(|c| &c.id), "rating": stars,
        "comment": v.s(keys[4]), "about": v.s(keys[5]), "portal": portal(ev),
    }));
    match records.find_by_source(org, "feedback", &source).await? {
        Some(f) => patch(records, org, "feedback", &f.id, &values, by).await?,
        None => {
            values.insert("status".into(), json!("new"));
            records
                .create(org, "feedback", &values, Some(source), by)
                .await?
        }
    };
    if let Some(c) = customer {
        people::count(records, org, &c.id, by).await?;
    }
    Ok(())
}

/// What the team writes down about a customer.
pub async fn note(
    records: &Records,
    org: &str,
    id: &str,
    words: &str,
    who: &Actor,
) -> ApiResult<Value> {
    let words = words.trim();
    if words.is_empty() || words.chars().count() > 200 {
        return Err(crate::kit::invalid("text", "Write up to 200 letters."));
    }
    must(records, org, "customers", id).await?;
    let v = vals(
        json!({ "title": words, "customer": id, "kind": "note", "portal": "customers", "counted": false, "at": crate::kit::stamp(crate::kit::now_ms()) }),
    );
    Ok(records.create(org, "activity", &v, None, who).await?.json())
}

/// Once a day: points on birthdays.
pub async fn birthdays(records: &Records, org: &str, who: &Actor) -> ApiResult<()> {
    let rules = settings::load(records, org).await?;
    if rules.birthday_points == 0 {
        return Ok(());
    }
    let today = records.today(org).await;
    let born = mongodb::bson::doc! { "orgId": org, "deletedAt": null, "values.birthday": { "$regex": format!("{}$", &today[4..]) } };
    let mut rows = records
        .db
        .collection::<mongodb::bson::Document>("customers")
        .find(born)
        .await?;
    while rows.advance().await? {
        let c = portal_engine::records::RecordView::from_doc(&rows.deserialize_current()?);
        let about = format!("birthday-{}", &today[..4]);
        if !find(
            records,
            org,
            "points",
            json!({ "customer": c.id, "about": about }),
        )
        .await?
        .is_empty()
        {
            continue;
        }
        let why = points::Why {
            kind: "given",
            label: "Birthday",
            about: &about,
        };
        points::change(
            records,
            org,
            &c.id,
            f64::from(rules.birthday_points),
            &why,
            rules.expire_days,
            who,
        )
        .await?;
        crate::notify::birthday(records, org, &c, rules.birthday_points).await?;
    }
    Ok(())
}
