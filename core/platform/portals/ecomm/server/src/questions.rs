//! What a shopper writes on the contact page of the shop, and the newsletter sign-up at its foot. Nothing is kept here:
//! Support hears of a question (`ecomm.questions.created`) and opens a ticket, and Website adds a sign-up
//! (`ecomm.newsletter-signups.created`) to its subscribers. An order number is taken as typed; the ticket says when the
//! email is not the one the order was placed with.

use crate::in_tx;
use crate::util::{bad_field, clean, new_id, s};
use mongodb::bson::{Bson, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::json;

/// What a question can be about.
pub const TOPICS: [(&str, &str); 6] = [
    ("order", "Where is my order"),
    ("delivery", "Delivery"),
    ("return", "Return or refund"),
    ("payment", "Payment"),
    ("product", "A product"),
    ("other", "Something else"),
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Asked {
    name: String,
    email: String,
    #[serde(default)]
    phone: String,
    topic: String,
    #[serde(default)]
    order_number: String,
    message: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignUp {
    email: String,
}

fn address(typed: &str) -> ApiResult<String> {
    let email = typed.trim().to_lowercase();
    if is_email(&email) {
        return Ok(email);
    }
    Err(bad_field("email", "Enter a full email address."))
}

/// The id of the order with this number that was placed with `email`.
async fn order_of(
    records: &Records,
    org: &str,
    number: &str,
    email: &str,
) -> ApiResult<Option<String>> {
    let filter = doc! { "orgId": org, "deletedAt": Bson::Null, "values.number": number };
    let found = records.coll("orders").find_one(filter).await?;
    let order = found.as_ref().map(RecordView::from_doc);
    Ok(order
        .filter(|o| s(&o.values, "email").eq_ignore_ascii_case(email))
        .map(|o| o.id))
}

/// Passes on what a shopper asked.
pub async fn ask(records: &Records, org: &str, asked: &Asked, actor: &Actor) -> ApiResult<()> {
    let needed = |text: &str, max: usize, field: &str, missing: &str| match clean(text, max, field)?
    {
        t if t.is_empty() => Err(bad_field(field, missing)),
        t => Ok(t),
    };
    let name = needed(&asked.name, 120, "name", "Enter your name.")?;
    let email = address(&asked.email)?;
    let message = needed(&asked.message, 5000, "message", "Write your question.")?;
    let Some((topic, about)) = TOPICS.into_iter().find(|(value, _)| *value == asked.topic) else {
        return Err(bad_field("topic", "Choose what it is about."));
    };
    let number = clean(&asked.order_number, 40, "orderNumber")?.to_uppercase();
    let phone = clean(&asked.phone, 40, "phone")?;
    let order = match number.as_str() {
        "" => None,
        n => order_of(records, org, n, &email).await?,
    };
    let subject = match (number.as_str(), &order) {
        ("", _) => about.to_owned(),
        (n, Some(_)) => format!("{about}: order {n}"),
        (n, None) => format!("{about}: order {n} (not with this email)"),
    };
    let values = json!({
        "subject": subject, "name": name, "email": email, "phone": phone, "topic": topic, "orderNumber": number,
        "order": order, "message": message,
    });
    in_tx!(records, org, actor, |tx| {
        tx.ask("questions", &new_id(), &values).await
    })
}

/// Passes on who wants the newsletter.
pub async fn sign_up(records: &Records, org: &str, asked: &SignUp, actor: &Actor) -> ApiResult<()> {
    let values = json!({ "email": address(&asked.email)? });
    in_tx!(records, org, actor, |tx| {
        tx.ask("newsletter-signups", &new_id(), &values).await
    })
}
