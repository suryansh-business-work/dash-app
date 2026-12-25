//! Help inside the customer apps of an organization (`/api/public/support/{org}/me/…`): the published questions and
//! answers, a customer's own tickets, and a call back. Every customer app shows it, whichever portal the app is for.
//!
//! The Customers portal signs people in (`portal_engine::customer`), and that proves one thing: their phone. So their
//! tickets and calls are those with that phone, never those with an email somebody typed. It opens with the public help
//! page in Settings and follows the same rules as that page: categories, reopening, rating, pictures and the AI check of
//! a call's reason.

use crate::help::{VISITOR, found, labels, running};
use crate::my_tickets::{NEW_PER_HOUR, conversation, line_of};
use crate::routes::{
    CallbackInput, acknowledge, add_reply, field_error, live, new_callback, open_ticket, rate,
    refuse, settings,
};
use crate::rules::{Settings, TicketInput, iso, now_ms, text as word};
use crate::uploads::{self, Purpose};
use axum::extract::multipart::MultipartError;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use dashapp_sdui::form::Form;
use dashapp_sdui::ui::{
    badge, banner, button, capture, card, column, empty, filter, key_values, list, row, search,
    section, submit, text, text_field, timeline,
};
use dashapp_sdui::{Action, ListItem, Node, Screen, entry, list_page, pairs, signal, tone};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::calendar::day_label;
use portal_engine::customer::{Customer, open, signed_in};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::kit::{local_text, locked, ms};
use portal_engine::ratelimit::Limit;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

const LOOK: (&str, Limit) = ("support.me", Limit::per_minute(120, 6000));
const WRITE: (&str, Limit) = ("support.me.write", Limit::per_minute(30, 1200));
/// The most tickets or calls shown.
const MOST: i64 = 50;
/// The hours a call can be asked for, on today and the next days.
const CALL_HOURS: [i64; 3] = [10, 14, 18];
const CALL_DAYS: i64 = 4;
const DAY_MS: i64 = 86_400_000;
const HOUR_MS: i64 = 3_600_000;

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;

fn at(path: &str) -> String {
    format!("/public/support/{{org}}/me{path}")
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(&at("/screens/{*route}"), get(screen))
        .route(&at("/questions"), get(questions))
        .route(&at("/tickets"), post(new_ticket))
        .route(&at("/tickets/{id}/replies"), post(reply))
        .route(&at("/tickets/{id}/rating"), post(rated))
        .route(&at("/calls"), post(call_me))
}

/// The route that takes a picture from the phone.
pub fn uploads_router() -> Router<AppState> {
    Router::new().route(&at("/photo"), post(photo))
}

/// The customer who asks, and what they may see.
struct Me<'a> {
    records: &'a Records,
    org: &'a str,
    who: Customer,
    settings: Settings,
}

impl<'a> Me<'a> {
    async fn of(
        st: &'a AppState,
        h: &HeaderMap,
        org: &'a str,
        limit: (&str, Limit),
    ) -> ApiResult<Self> {
        open(st, h, org, limit).await?;
        Ok(Self {
            who: signed_in(st, h, org).await?,
            settings: settings(&st.records, org).await?,
            records: &st.records,
            org,
        })
    }

    /// The same, once Settings opened the help page.
    async fn helped(
        st: &'a AppState,
        h: &HeaderMap,
        org: &'a str,
        limit: (&str, Limit),
    ) -> ApiResult<Self> {
        let me = Self::of(st, h, org, limit).await?;
        if me.settings.public_help {
            Ok(me)
        } else {
            Err(ApiError::not_found("Help is not open here."))
        }
    }

    fn url(&self, path: &str) -> String {
        format!("/api/public/support/{}/me{path}", self.org)
    }

    /// The records of `module` with their phone, however it was typed there.
    fn theirs(&self) -> ApiResult<Document> {
        let key = phone_key(&self.who.phone);
        if key.len() < 10 {
            return Err(ApiError::not_found("No such customer."));
        }
        let digits: Vec<String> = key.chars().map(String::from).collect();
        let like = format!("{}[^0-9]*$", digits.join("[^0-9]*"));
        Ok(doc! {
            "orgId": self.org, "deletedAt": Bson::Null, "values.phone": { "$type": "string", "$regex": like },
        })
    }

    async fn own(&self, module: &str) -> ApiResult<Vec<RecordView>> {
        let mut found = self
            .records
            .coll(module)
            .find(self.theirs()?)
            .sort(doc! { "createdAt": -1 })
            .limit(MOST)
            .await?;
        let mut out = vec![];
        while found.advance().await? {
            out.push(RecordView::from_doc(&found.deserialize_current()?));
        }
        Ok(out)
    }

    async fn ticket(&self, id: &str) -> ApiResult<RecordView> {
        let gone = || ApiError::not_found("Ticket not found");
        let t = live(self.records, self.org, "tickets", id)
            .await
            .map_err(|_| gone())?;
        let phone = word(&t.values, "phone").unwrap_or_default();
        let key = phone_key(&self.who.phone);
        (key.len() == 10 && phone_key(&phone) == key)
            .then_some(t)
            .ok_or_else(gone)
    }

    async fn when(&self, at: &str) -> String {
        let local = local_text(self.records, self.org, ms(at).unwrap_or(0)).await;
        let (day, time) = local.split_at(local.len().min(10));
        format!("{}{time}", day_label(day))
    }

    /// The picture a form sends, as a ticket keeps it.
    async fn picture(&self, sent: &Value) -> ApiResult<Vec<Value>> {
        match sent["id"].as_str() {
            Some(key) => {
                let keys = [key.to_owned()];
                uploads::claim(self.records, self.org, Purpose::Problem, &keys, 1).await
            }
            None => Ok(vec![]),
        }
    }
}

/// A phone is told by its last ten digits, as in the Customers portal.
fn phone_key(phone: &str) -> String {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    digits[digits.len().saturating_sub(10)..].to_owned()
}

// ---------- what the buttons do ----------

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Asked {
    q: String,
    category: String,
    page: usize,
    page_size: usize,
}

impl Default for Asked {
    fn default() -> Self {
        Self {
            q: String::new(),
            category: String::new(),
            page: 1,
            page_size: 25,
        }
    }
}

fn shown() -> Document {
    doc! { "values.active": { "$ne": false } }
}

async fn questions(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Asked>,
) -> Answer {
    let me = Me::helped(&st, &h, &org, LOOK).await?;
    let mut fits = shown();
    if !q.category.is_empty() {
        fits.insert("values.category", &q.category);
    }
    let all = found(me.records, me.org, "faqs", q.q.trim(), fits).await?;
    let names = labels(me.records, me.org, "faqs", "category");
    let size = q.page_size.clamp(1, 100);
    let from = (q.page.clamp(1, 1000) - 1) * size;
    let items = all.iter().skip(from).take(size).map(|f| {
        let category = word(&f.values, "category").unwrap_or_default();
        let name = names.iter().find(|(value, _)| *value == category);
        ListItem {
            id: f.id.clone(),
            title: word(&f.values, "question").unwrap_or_default(),
            meta: name.map(|(_, label)| label.clone()).into_iter().collect(),
            on_click: vec![Action::navigate(format!("help/question/{}", f.id))],
            ..ListItem::default()
        }
    });
    Ok(Json(list_page(
        items.collect(),
        all.len() as u64,
        q.page.clamp(1, 1000) as u64,
        size as u64,
    )))
}

#[derive(Deserialize)]
struct NewTicket {
    #[serde(default)]
    category: String,
    subject: String,
    message: String,
    #[serde(default)]
    photo: Value,
}

async fn new_ticket(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(said): Json<NewTicket>,
) -> Answer {
    let me = Me::helped(&st, &h, &org, WRITE).await?;
    let mut lately = me.theirs()?;
    let hour_ago = DateTime::from_millis(now_ms() - HOUR_MS);
    lately.insert("createdAt", doc! { "$gt": hour_ago });
    if me.records.coll("tickets").count_documents(lately).await? >= NEW_PER_HOUR {
        return Err(refuse(
            "You opened many tickets in the last hour. Please answer in one of them.",
        ));
    }
    let mut input = TicketInput {
        subject: said.subject,
        customer: me.who.name.clone(),
        phone: me.who.phone.clone(),
        channel: Some("app".into()),
        category: Some(said.category).filter(|c| !c.is_empty()),
        description: said.message,
        ..TicketInput::default()
    };
    input.attachments = me.picture(&said.photo).await?;
    let made = open_ticket(me.records, me.org, &input, VISITOR).await?;
    acknowledge(me.records, me.org, &made, VISITOR).await?;
    Ok(Json(
        json!({ "id": made.id, "route": format!("help/ticket/{}", made.id) }),
    ))
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    body: String,
    #[serde(default)]
    photo: Value,
}

async fn reply(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(said): Json<Reply>,
) -> Answer {
    let me = Me::helped(&st, &h, &org, WRITE).await?;
    let t = me.ticket(&id).await?;
    let files = me.picture(&said.photo).await?;
    let name = me.who.name.as_str();
    let words = said.body.as_str().into();
    add_reply(
        me.records,
        me.org,
        &t,
        "customer",
        name.into(),
        &words,
        &files,
        VISITOR,
    )
    .await?;
    Ok(Json(json!({ "sent": true })))
}

#[derive(Deserialize)]
struct Rated {
    rating: f64,
    #[serde(default)]
    comment: String,
}

async fn rated(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(said): Json<Rated>,
) -> Answer {
    let me = Me::helped(&st, &h, &org, WRITE).await?;
    let t = me.ticket(&id).await?;
    rate(
        me.records,
        me.org,
        &t.id,
        said.rating,
        &said.comment,
        VISITOR,
    )
    .await?;
    Ok(Json(json!({ "thanks": true })))
}

#[derive(Deserialize)]
struct Call {
    #[serde(default)]
    reason: String,
    #[serde(default)]
    when: String,
}

async fn call_me(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(said): Json<Call>,
) -> Answer {
    let me = Me::helped(&st, &h, &org, WRITE).await?;
    let times = call_times(now_ms(), me.settings.utc_offset_minutes);
    if !said.when.is_empty() && !times.iter().any(|(at, _)| *at == said.when) {
        return Err(field_error("when", "This time has passed. Choose another."));
    }
    let lock = format!("call:{}", phone_key(&me.who.phone));
    let made = locked(me.records, me.org, &lock, async {
        if me.own("callbacks").await?.iter().any(waits) {
            return Err(refuse("You asked for a call already. We will call you."));
        }
        let input = CallbackInput {
            name: me.who.name.clone(),
            phone: me.who.phone.clone(),
            reason: said.reason.clone(),
            preferred_time: Some(said.when.clone()),
            ..CallbackInput::default()
        };
        new_callback(me.records, me.org, input, true, VISITOR).await
    })
    .await?;
    Ok(Json(
        json!({ "reference": word(&made.values, "requestNo") }),
    ))
}

fn waits(call: &RecordView) -> bool {
    word(&call.values, "status").as_deref() == Some("pending")
}

/// The times a call can be asked for, as they are kept and as they are read. `offset` is the clock of the team.
pub fn call_times(now: i64, offset: i64) -> Vec<(String, String)> {
    let local = now + offset * 60_000;
    let today = local - local.rem_euclid(DAY_MS);
    let mut out = vec![];
    for day in 0..CALL_DAYS {
        for hour in CALL_HOURS {
            let start = today + day * DAY_MS + hour * HOUR_MS;
            if start > local {
                let label = format!("{}, {hour}:00", day_label(&iso(start)[..10]));
                out.push((iso(start - offset * 60_000), label));
            }
        }
    }
    out
}

/// Keeps a picture for the ticket or reply it is sent with next.
async fn photo(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    mut form: Multipart,
) -> Answer {
    let me = Me::helped(&st, &h, &org, WRITE).await?;
    let bad = |e: MultipartError| ApiError::bad_request(e.body_text());
    while let Some(part) = form.next_field().await.map_err(bad)? {
        if part.name() == Some("file") {
            let name = part.file_name().unwrap_or("photo.jpg").to_owned();
            let bytes = part.bytes().await.map_err(bad)?;
            let whose = phone_key(&me.who.phone);
            let kept = uploads::keep_photo(&st, &h, me.org, &me.settings, &whose, &name, &bytes);
            return Ok(Json(kept.await?));
        }
    }
    Err(ApiError::bad_request(
        "Send the photo in a part named file.",
    ))
}

// ---------- the screens ----------

async fn screen(State(st): St, h: HeaderMap, Path((org, route)): Path<(String, String)>) -> Answer {
    let me = Me::of(&st, &h, &org, LOOK).await?;
    let gone = || ApiError::not_found("No such screen.");
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    let shown = match (me.settings.public_help, parts.as_slice()) {
        (false, ["help"]) => closed(&me).await?,
        (true, ["help"]) => me.home().await?,
        (true, ["help", "question", id]) => me.question(id).await?,
        (true, ["help", "new"]) => me.write(),
        (true, ["help", "call"]) => me.call().await?,
        (true, ["help", "ticket", id]) => me.conversation(id).await?,
        _ => return Err(gone()),
    };
    let sent = shown.checked().map_err(|e| ApiError::internal(&e))?;
    Ok(Json(sent))
}

/// What the app shows while the business has not opened its help page.
async fn closed(me: &Me<'_>) -> ApiResult<Screen> {
    let name = running(me.records, me.org).await?.unwrap_or_default();
    let root = column([empty(
        "Help is not open here yet",
        &format!("Please ask {name} directly."),
    )]);
    Ok(Screen::new("help", "Help", root))
}

fn go(label: &str, route: &str, variant: &str) -> Node {
    button(label, variant, vec![Action::navigate(route)])
}

/// How a customer reads the state of a ticket, and its colour.
fn state(status: &str) -> (&'static str, &'static str) {
    match status {
        "waiting-on-customer" => ("Answered", tone::ACCENT),
        "resolved" => ("Solved", tone::SUCCESS),
        "closed" => ("Closed", tone::NEUTRAL),
        _ => ("We are on it", tone::INFO),
    }
}

impl Me<'_> {
    async fn home(&self) -> ApiResult<Screen> {
        let mut parts = vec![
            text("How can we help?", "title"),
            row([
                go("Tell us about a problem", "help/new", "primary"),
                go("Call me back", "help/call", "secondary"),
            ])
            .set("wrap", true),
        ];
        let tickets = self.own("tickets").await?;
        let mut lines = vec![];
        for t in &tickets {
            let l = line_of(t);
            let word = |key: &str| l[key].as_str().unwrap_or_default();
            let (said, colour) = state(word("status"));
            let below = format!(
                "{} · {said} · {}",
                word("ticketNo"),
                self.when(word("openedAt")).await
            );
            let to = Action::navigate(format!("help/ticket/{}", t.id));
            lines.push(entry(
                word("subject"),
                below,
                colour,
                Some(("Open", vec![to])),
            ));
        }
        if !lines.is_empty() {
            parts.push(section("My tickets", [timeline(lines)]));
        }
        let calls = self.own("callbacks").await?;
        if let Some(call) = calls.iter().find(|c| waits(c)) {
            parts.push(banner(self.promise(call).await, tone::INFO));
        }
        let mut choices = vec![(String::new(), "All".to_owned())];
        choices.extend(labels(self.records, self.org, "faqs", "category"));
        let url = self.url("/questions");
        let params = json!({ "q": signal("faq.q"), "category": signal("faq.category") });
        let faqs = list("questions", &url, params, "No question like this.", &[])
            .set("search", search("faq.q", "Search the questions"))
            .set(
                "filters",
                [filter("faq.category", "About", &pairs(&choices))],
            );
        parts.push(section("Questions and answers", [faqs]));
        Ok(Screen::new("help", "Help", column(parts))
            .state("faq.q", "")
            .state("faq.category", ""))
    }

    /// When the team calls.
    async fn promise(&self, call: &RecordView) -> String {
        let phone = &self.who.phone;
        match word(&call.values, "preferredTime") {
            Some(at) => format!("We will call you on {phone}, {}.", self.when(&at).await),
            None => format!("We will call you on {phone} as soon as we can."),
        }
    }

    async fn question(&self, id: &str) -> ApiResult<Screen> {
        let gone = || ApiError::not_found("This answer is not here any more.");
        let f = self.records.get(self.org, "faqs", id).await?;
        let f = f
            .filter(|f| f.deleted_at.is_none() && f.values.get("active") != Some(&json!(false)))
            .ok_or_else(gone)?;
        let mut parts = vec![text(
            word(&f.values, "question").unwrap_or_default(),
            "title",
        )];
        let answer = word(&f.values, "answer").unwrap_or_default();
        parts.extend(
            answer
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| text(l, "body")),
        );
        parts.push(text("Does this not help you?", "caption"));
        parts.push(go("Tell us about a problem", "help/new", "secondary"));
        Ok(Screen::new("help-question", "Answer", column(parts)))
    }

    /// The field that takes a picture, when Settings takes pictures with a problem.
    fn camera(&self, form: &str) -> Option<Node> {
        let errors = format!("{form}.errors");
        self.settings.problem.screenshots.then(|| {
            capture(
                "photo",
                &format!("{form}.photo"),
                "Add a picture (optional)",
                &self.url("/photo"),
                &errors,
                "files",
            )
        })
    }

    fn write(&self) -> Screen {
        let mut f = Form::new("ticket");
        let categories = labels(self.records, self.org, "tickets", "category");
        let first = categories.iter().find(|(value, _)| value == "question");
        let first = first
            .or(categories.first())
            .map_or("", |(value, _)| value.as_str());
        f.pick("category", "What is it about?", &categories, first)
            .text("subject", "In a few words", "")
            .text_at("message", "description", "What happened?", "")
            .long()
            .fixed("photo", signal("ticket.photo"));
        let send = f.send(
            "POST",
            self.url("/tickets"),
            vec![
                Action::toast("We got it. We answer here.", tone::SUCCESS),
                Action::navigate("$event.route"),
            ],
        );
        let mut parts = vec![text("Tell us about a problem", "title")];
        let mut fields = f.with_button("Send", send);
        let last = fields.pop();
        parts.extend(fields);
        parts.extend(self.camera("ticket"));
        parts.extend(last);
        f.on(Screen::new("help-new", "New ticket", column(parts)))
            .state("ticket.photo", "")
    }

    async fn call(&self) -> ApiResult<Screen> {
        let calls = self.own("callbacks").await?;
        if let Some(call) = calls.iter().find(|c| waits(c)) {
            let root = column([
                text("Call me back", "title"),
                banner(self.promise(call).await, tone::SUCCESS),
                go("Back to help", "help", "text"),
            ]);
            return Ok(Screen::new("help-call", "Call me back", root));
        }
        let mut times = vec![(String::new(), "As soon as you can".to_owned())];
        times.extend(call_times(now_ms(), self.settings.utc_offset_minutes));
        let mut f = Form::new("call");
        f.text("reason", "What is it about?", "")
            .long()
            .pick("when", "When?", &times, "");
        let done = vec![
            Action::toast("We will call you", tone::SUCCESS),
            Action::navigate("help"),
        ];
        let send = f.send("POST", self.url("/calls"), done);
        let mut parts = vec![
            text("Call me back", "title"),
            text(format!("We call you on {}.", self.who.phone), "body"),
        ];
        parts.extend(f.with_button("Ask for a call", send));
        let mut before = vec![];
        for c in calls.iter().take(5) {
            let no = word(&c.values, "requestNo").unwrap_or_default();
            before.push((no, self.when(&c.created_at).await));
        }
        if !before.is_empty() {
            parts.push(section("Calls before", [key_values(before)]));
        }
        Ok(f.on(Screen::new("help-call", "Call me back", column(parts))))
    }

    async fn conversation(&self, id: &str) -> ApiResult<Screen> {
        let t = self.ticket(id).await?;
        let c = conversation(self.records, self.org, t).await?;
        let word = |key: &str| c[key].as_str().unwrap_or_default();
        let (said, colour) = state(word("status"));
        let mut parts = vec![
            text(word("subject"), "title"),
            row([text(word("ticketNo"), "mono"), badge(said, colour)]),
        ];
        for m in c["messages"].as_array().into_iter().flatten() {
            parts.push(self.message(m).await);
        }
        if c["done"] == true {
            parts.push(self.rating(id, &c["rating"]));
        }
        if c["mayReply"] == true {
            parts.extend(self.answer(id));
        } else {
            parts.push(text(
                "This ticket is closed. Open a new one when you need more help.",
                "caption",
            ));
            parts.push(go("Tell us about a problem", "help/new", "secondary"));
        }
        Ok(Screen::new("help-ticket", "Ticket", column(parts))
            .form(
                "say",
                &[
                    ("body", json!("")),
                    ("photo", json!("")),
                    ("comment", json!("")),
                ],
            )
            .every(20))
    }

    async fn message(&self, m: &Value) -> Node {
        let word = |key: &str| m[key].as_str().unwrap_or_default();
        let name = if word("who") == "you" {
            "You"
        } else {
            word("name")
        };
        let head = format!("{name} · {}", self.when(word("at")).await);
        let mut parts = vec![text(head, "caption")];
        let lines = word("body").lines().filter(|l| !l.trim().is_empty());
        parts.extend(lines.map(|l| text(l, "body")));
        match m["files"].as_u64() {
            None | Some(0) => {}
            Some(1) => parts.push(text("1 picture or file", "caption")),
            Some(n) => parts.push(text(format!("{n} pictures or files"), "caption")),
        }
        card(None, parts)
    }

    fn rating(&self, id: &str, now: &Value) -> Node {
        if let Some(n) = now.as_f64() {
            return text(format!("You rated our help {n} of 5."), "caption");
        }
        let marks = (1..=5).map(|n| {
            let body = json!({ "rating": n, "comment": signal("say.comment") });
            let done = vec![Action::toast("Thank you!", tone::SUCCESS), Action::Reload];
            let url = self.url(&format!("/tickets/{id}/rating"));
            let send = Action::send("POST", url, body, "say", done);
            button(&format!("{n} ★"), "secondary", vec![send]).set("busy", "say.busy")
        });
        let comment = text_field(
            "say.comment",
            "Tell us more (optional)",
            "say.errors",
            "rating",
        );
        section(
            "How was our help?",
            [
                comment,
                text(
                    "Tap 1 for bad up to 5 for very good. That sends it.",
                    "caption",
                ),
                row(marks).set("wrap", true),
            ],
        )
    }

    fn answer(&self, id: &str) -> Vec<Node> {
        let body = json!({ "body": signal("say.body"), "photo": signal("say.photo") });
        let done = vec![
            Action::set("say.body", ""),
            Action::set("say.photo", ""),
            Action::Reload,
        ];
        let url = self.url(&format!("/tickets/{id}/replies"));
        let send = Action::send("POST", url, body, "say", done);
        let field =
            text_field("say.body", "Write an answer", "say.errors", "body").set("multiline", true);
        let mut parts = vec![field];
        parts.extend(self.camera("say"));
        parts.push(submit("Send", "say.busy", None, vec![send]));
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_offered_in_the_clock_of_the_team_and_never_in_the_past() {
        // 24 Dec 2026, 09:30 in UTC is 15:00 in India.
        let now = ms("2026-12-24T09:30:00.000Z").unwrap();
        let all = call_times(now, 330);
        assert_eq!(all.len(), 10);
        assert_eq!(all[0].1, "Thu 24 Dec, 18:00");
        assert_eq!(ms(&all[0].0), ms("2026-12-24T12:30:00.000Z"));
        assert_eq!(all[1].1, "Fri 25 Dec, 10:00");
        assert_eq!(phone_key("+91 98765-43210"), "9876543210");
        assert_eq!(phone_key("12"), "12");
    }
}
