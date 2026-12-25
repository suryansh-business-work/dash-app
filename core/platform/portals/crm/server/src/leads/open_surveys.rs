//! One link to a survey that anybody may answer (`/s/<token>`, engine page `open-survey`), and what came in through it.
//!
//! - A survey is shared by an owner or admin, with answers taken without a name (`anonymous`) or only from an email
//!   address that was proven with a code (`verified`). Stopping the link ends it; a new share makes a new address.
//!   The address is meant to be posted anywhere, so it is kept and can be copied again.
//! - Each visit is one row: seen, started (its answers are kept as they come, so it shows where people stop), waiting
//!   (for the code) and done. The visit's key is known to the visitor's browser only; its hash is kept.
//! - A code has six digits, works for ten minutes and five tries; a new one after a minute, five an hour for an
//!   address. The code itself is only in the event for Communications (`secret: true`), never in a record.
//! - A proven address gets a copy of the answers, and is matched with the lead that has it: the answers then show on
//!   that lead too. An address nobody proved is never matched.

use crate::leads::comms::{iso, s};
use crate::leads::inbound;
use crate::leads::service;
use crate::leads::surveys::{self, ANSWER_MAX, ENTRIES, Question, SURVEYS};
use crate::{rules, store};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::clock::Clock;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::links::{NewLink, PageCtx, PublicPage, token_hash};
use portal_engine::mail::escape;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::fmt::Write as _;
use std::time::Duration;

pub const PAGE: &str = "open-survey";
pub const VISITS: &str = "crm_survey_visits";
const CODES: &str = "crm_survey_codes";
/// The emails this portal asks Communications to send about surveys.
pub const MAILS: &str = "survey-mails";
const KEPT: &str = "This message holds a code or somebody's answers, so its text is not kept here.";
pub const MODES: [&str; 2] = ["anonymous", "verified"];
const DEVICES: [&str; 3] = ["phone", "tablet", "computer"];
const THANKS_MAX: usize = 1000;
const SOURCE_MAX: usize = 60;
const PAGE_SIZE: i64 = 25;
const TRIES: i32 = 5;
const CODES_AN_HOUR: u64 = 5;
const MINUTE: i64 = 60_000;

fn coll(records: &Records, name: &str) -> Collection<Document> {
    store::coll(&records.db, name)
}

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    let by = |keys: Document| IndexModel::builder().keys(keys).build();
    let visits = store::coll(db, VISITS);
    visits
        .create_index(by(doc! { "org": 1, "survey": 1, "seenAt": -1 }))
        .await?;
    visits
        .create_index(by(doc! { "org": 1, "seenAt": -1 }))
        .await?;
    visits
        .create_index(by(doc! { "org": 1, "lead": 1 }))
        .await?;
    let gone = IndexOptions::builder()
        .expire_after(Duration::from_secs(86_400))
        .build();
    let codes = store::coll(db, CODES);
    codes
        .create_index(by(doc! { "org": 1, "email": 1, "at": 1 }))
        .await?;
    codes
        .create_index(
            IndexModel::builder()
                .keys(doc! { "at": 1 })
                .options(gone)
                .build(),
        )
        .await?;
    Ok(())
}

// ---- Sharing ----

/// How a survey is shared.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareInput {
    /// `anonymous` (nobody is asked who they are) or `verified` (an email address proven with a code).
    pub mode: String,
    /// What people read after sending (a short thank-you when empty).
    pub thanks: String,
    /// The last day people can answer (YYYY-MM-DD, on the organization's clock), or empty.
    pub closes_on: String,
    /// The link closes after this many answers.
    pub max_answers: Option<i64>,
}

/// The state of a survey's open link: `none` (never shared), `live` or `closed`.
pub fn share_view(d: &Document) -> Value {
    let Ok(x) = d.get_document("share") else {
        return json!({ "state": "none", "mode": "anonymous", "thanks": "", "closesOn": "", "maxAnswers": null, "url": null, "sharedAt": null, "closedAt": null });
    };
    let live = s(x, "state") == "live";
    json!({
        "state": s(x, "state"), "mode": s(x, "mode"), "thanks": s(x, "thanks"),
        "closesOn": s(x, "closesOn"), "maxAnswers": x.get_i64("maxAnswers").ok(),
        "url": live.then(|| s(x, "url")), "sharedAt": iso(x, "sharedAt"), "closedAt": iso(x, "closedAt"),
    })
}

/// Opens the survey for everybody with the link, or changes how a live link asks.
pub async fn share(
    records: &Records,
    org: &str,
    survey: &str,
    input: &ShareInput,
    by: &str,
) -> ApiResult<Value> {
    let d = surveys::survey_doc(records, org, survey).await?;
    if !MODES.contains(&input.mode.as_str()) {
        return Err(ApiError::bad_request("Pick anonymous or verified answers."));
    }
    let thanks = input.thanks.trim();
    if thanks.chars().count() > THANKS_MAX {
        return Err(ApiError::bad_request(format!(
            "Keep the thank-you text under {THANKS_MAX} characters."
        )));
    }
    let closes = input.closes_on.trim();
    if !closes.is_empty() {
        let clock = Clock::of(records, org).await?;
        let day = clock.at(closes, "12:00").await?.is_some();
        if !day || clock.now().await?.as_str() > last_minute(closes).as_str() {
            return Err(wrong(
                "closesOn",
                "Pick today or a later day, or leave it empty.",
            ));
        }
    }
    if input
        .max_answers
        .is_some_and(|n| !(1..=1_000_000).contains(&n))
    {
        return Err(wrong("maxAnswers", "Enter 1 or more, or leave it empty."));
    }
    if !d.get_bool("active").unwrap_or(true) {
        return Err(ApiError::bad_request(
            "This survey is off. Switch it on before you share it.",
        ));
    }
    let set = if live(&d) {
        doc! { "share.mode": &input.mode, "share.thanks": thanks, "share.closesOn": closes, "share.maxAnswers": input.max_answers }
    } else {
        let link = records
            .links()
            .create(
                org,
                NewLink::new(PAGE, survey, by).data(json!({ "survey": survey })),
            )
            .await?;
        doc! { "share": {
            "state": "live", "mode": &input.mode, "thanks": thanks, "closesOn": closes,
            "maxAnswers": input.max_answers, "link": link.id, "url": link.url,
            "sharedAt": DateTime::now(), "sharedBy": by,
        } }
    };
    coll(records, SURVEYS)
        .update_one(doc! { "_id": survey, "org": org }, doc! { "$set": set })
        .await?;
    Ok(surveys::survey_view(
        &surveys::survey_doc(records, org, survey).await?,
    ))
}

fn wrong(field: &str, why: &str) -> ApiError {
    service::invalid([(field.to_owned(), why.to_owned())].into())
}

/// The end of a day as `Clock::now` writes the time.
fn last_minute(day: &str) -> String {
    format!("{day} 23:59")
}

/// Ends a link whose last day is over or that has all the answers it was made for. Says whether it did.
async fn ended(records: &Records, org: &str, survey: &Document) -> ApiResult<bool> {
    let Ok(share) = survey.get_document("share") else {
        return Ok(false);
    };
    let closes = s(share, "closesOn");
    let mut over = false;
    if !closes.is_empty() {
        over = Clock::of(records, org).await?.now().await? > last_minute(&closes);
    }
    if let (false, Ok(most)) = (over, share.get_i64("maxAnswers")) {
        let since = share.get_datetime("sharedAt").copied();
        let since = since.unwrap_or(DateTime::from_millis(0));
        let came = doc! { "org": org, "survey": s(survey, "_id"), "stage": "done", "doneAt": { "$gte": since } };
        let came = coll(records, VISITS).count_documents(came).await?;
        over = i64::try_from(came).unwrap_or(i64::MAX) >= most;
    }
    if over {
        close(records, org, &s(survey, "_id")).await?;
    }
    Ok(over)
}

fn live(survey: &Document) -> bool {
    survey
        .get_document("share")
        .is_ok_and(|x| s(x, "state") == "live")
}

/// Ends the link: nobody can open it any more. What came in stays.
pub async fn close(records: &Records, org: &str, survey: &str) -> ApiResult<Value> {
    let d = surveys::survey_doc(records, org, survey).await?;
    if !live(&d) {
        return Err(ApiError::bad_request("This survey has no open link."));
    }
    stop(records, org, &d).await?;
    coll(records, SURVEYS)
        .update_one(
            doc! { "_id": survey, "org": org },
            doc! { "$set": { "share.state": "closed", "share.closedAt": DateTime::now() }, "$unset": { "share.url": "" } },
        )
        .await?;
    Ok(surveys::survey_view(
        &surveys::survey_doc(records, org, survey).await?,
    ))
}

async fn stop(records: &Records, org: &str, survey: &Document) -> ApiResult<()> {
    if let Some(link) = survey.get_document("share").ok().map(|x| s(x, "link")) {
        records.links().revoke(org, &link).await?;
    }
    Ok(())
}

/// A survey that is deleted takes its link and everything that came in through it along.
pub async fn forget_survey(records: &Records, org: &str, survey: &Document) -> ApiResult<()> {
    if live(survey) {
        stop(records, org, survey).await?;
    }
    coll(records, VISITS)
        .delete_many(doc! { "org": org, "survey": s(survey, "_id") })
        .await?;
    Ok(())
}

/// A deleted lead is taken off the answers that were matched with it.
pub async fn forget_lead(records: &Records, org: &str, lead: &str) -> ApiResult<()> {
    coll(records, VISITS)
        .update_many(
            doc! { "org": org, "lead": lead },
            doc! { "$unset": { "lead": "", "leadName": "" } },
        )
        .await?;
    Ok(())
}

// ---- Responses ----

/// Which responses of a survey.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ResponseFilter {
    /// `done`, `waiting` (for the email code) or `started` (not finished); empty for all of them.
    pub state: String,
    /// Part of an email address.
    pub email: String,
    /// From 1, 25 a page.
    pub page: i64,
}

/// The label of the last question with an answer: where somebody stopped.
pub fn last_answered<'a>(
    questions: &'a [Question],
    answers: &Map<String, Value>,
) -> Option<&'a Question> {
    questions
        .iter()
        .rev()
        .find(|q| answers.contains_key(&q.qid))
}

pub fn answers_of(d: &Document) -> Map<String, Value> {
    d.get_document("answers")
        .ok()
        .and_then(|a| mongodb::bson::from_document(a.clone()).ok())
        .unwrap_or_default()
}

fn seconds(d: &Document) -> Option<i64> {
    let at = |k: &str| d.get_datetime(k).ok().map(|t| t.timestamp_millis());
    Some((at("submittedAt")? - at("startedAt")?).max(0) / 1000)
}

fn response_view(d: &Document, questions: &[Question]) -> Value {
    let answers = answers_of(d);
    let stopped = (s(d, "stage") == "started")
        .then(|| last_answered(questions, &answers))
        .flatten()
        .map(|q| q.label.clone());
    json!({
        "id": s(d, "_id"), "state": s(d, "stage"), "source": s(d, "source"), "device": s(d, "device"),
        "email": d.get_str("email").ok(), "verified": d.get_datetime("verifiedAt").is_ok(),
        "lead": d.get_str("lead").ok(), "leadName": d.get_str("leadName").ok(), "answers": answers,
        "startedAt": iso(d, "startedAt"), "submittedAt": iso(d, "submittedAt"), "seconds": seconds(d), "stoppedAfter": stopped,
    })
}

/// What came in through a survey's open link, newest first. Visits without an answer are only counted, not listed.
pub async fn responses(
    records: &Records,
    org: &str,
    survey: &str,
    f: &ResponseFilter,
) -> ApiResult<Value> {
    let d = surveys::survey_doc(records, org, survey).await?;
    let questions = surveys::questions_of(&d);
    let states = match f.state.as_str() {
        "" => vec!["done", "waiting", "started"],
        one @ ("done" | "waiting" | "started") => vec![one],
        _ => {
            return Err(ApiError::bad_request(
                "state must be done, waiting or started.",
            ));
        }
    };
    let mut by = doc! { "org": org, "survey": survey, "stage": { "$in": states } };
    if !f.email.trim().is_empty() {
        by.insert(
            "email",
            doc! { "$regex": regex::escape(f.email.trim()), "$options": "i" },
        );
    }
    let page = f.page.clamp(1, 10_000);
    let total = coll(records, VISITS).count_documents(by.clone()).await?;
    let rows: Vec<Document> = coll(records, VISITS)
        .find(by)
        .sort(doc! { "seenAt": -1, "_id": 1 })
        .skip((page - 1).unsigned_abs() * PAGE_SIZE.unsigned_abs())
        .limit(PAGE_SIZE)
        .await?
        .try_collect()
        .await?;
    let items: Vec<Value> = rows.iter().map(|d| response_view(d, &questions)).collect();
    Ok(json!({ "items": items, "total": total, "page": page, "pageSize": PAGE_SIZE }))
}

/// Erases one response for good (somebody asked for it, or it is spam).
pub async fn delete_response(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let r = coll(records, VISITS)
        .delete_one(doc! { "_id": id, "org": org })
        .await?;
    if r.deleted_count == 0 {
        return Err(ApiError::not_found("Response not found"));
    }
    coll(records, ENTRIES)
        .delete_one(doc! { "org": org, "visit": id })
        .await?;
    Ok(json!({ "ok": true }))
}

// ---- The public page ----

/// The survey a visitor has open, and how it asks.
struct Open {
    records: Records,
    org: String,
    survey: Document,
    questions: Vec<Question>,
}

impl Open {
    async fn of(ctx: PageCtx) -> ApiResult<Self> {
        let closed = || ApiError::not_found("This survey is closed.");
        let id = ctx.data["survey"].as_str().unwrap_or_default();
        let survey = surveys::survey_doc(&ctx.records, &ctx.org, id)
            .await
            .map_err(|_| closed())?;
        if !live(&survey) || !survey.get_bool("active").unwrap_or(true) {
            return Err(closed());
        }
        if ended(&ctx.records, &ctx.org, &survey).await? {
            return Err(closed());
        }
        Ok(Self {
            questions: surveys::questions_of(&survey),
            records: ctx.records,
            org: ctx.org,
            survey,
        })
    }

    fn asks(&self, key: &str) -> String {
        self.survey
            .get_document("share")
            .map(|x| s(x, key))
            .unwrap_or_default()
    }

    fn verified(&self) -> bool {
        self.asks("mode") == "verified"
    }

    fn title(&self) -> String {
        s(&self.survey, "title")
    }

    fn visits(&self) -> Collection<Document> {
        coll(&self.records, VISITS)
    }

    fn mine(&self, key: &str) -> Document {
        doc! { "org": &self.org, "survey": s(&self.survey, "_id"), "key": token_hash(key) }
    }

    fn view(&self) -> Value {
        let mut page = surveys::face(&self.survey, &self.questions);
        page["mode"] = json!(self.asks("mode"));
        page["thanks"] = json!(self.asks("thanks"));
        page
    }

    /// The visit a key belongs to. One that is done takes nothing more.
    async fn visit(&self, key: &str) -> ApiResult<Document> {
        let found = self.visits().find_one(self.mine(key)).await?;
        let d = found.ok_or_else(|| {
            ApiError::bad_request("This page was open for too long. Load it again.")
        })?;
        if s(&d, "stage") == "done" {
            return Err(ApiError::bad_request("You have already sent your answers."));
        }
        Ok(d)
    }

    /// A page that was opened: a new visit, or the one this browser tab has already.
    async fn begin(&self, body: &Act) -> ApiResult<Value> {
        if !body.visit.is_empty()
            && let Some(d) = self.visits().find_one(self.mine(&body.visit)).await?
        {
            let state = s(&d, "stage");
            let answers = (state != "done").then(|| answers_of(&d));
            return Ok(
                json!({ "visit": body.visit, "state": state, "answers": answers.unwrap_or_default() }),
            );
        }
        let key = portal_engine::seal::token(32);
        let device = body.device.as_str();
        self.visits()
            .insert_one(doc! {
                "_id": uuid::Uuid::new_v4().simple().to_string(), "org": &self.org, "survey": s(&self.survey, "_id"),
                "key": token_hash(&key), "stage": "seen", "mode": self.asks("mode"), "source": source_of(&body.source),
                "device": if DEVICES.contains(&device) { device } else { "" }, "seenAt": DateTime::now(), "answers": {},
            })
            .await?;
        Ok(json!({ "visit": key, "state": "seen", "answers": {} }))
    }

    /// Keeps the answers so far. A wrong or too long one is left out: the last step checks them all.
    async fn keep(&self, body: &Act) -> ApiResult<Value> {
        let d = self.visit(&body.visit).await?;
        let mut kept = Map::new();
        for q in self.questions.iter().filter(|q| q.kind != "SECTION") {
            let one = Question {
                required: false,
                ..q.clone()
            };
            if let Ok(ok) = surveys::check_answers(std::slice::from_ref(&one), &body.answers) {
                kept.extend(ok);
            }
        }
        let mut set = doc! { "answers": bson(&kept)? };
        if d.get_datetime("startedAt").is_err() && !kept.is_empty() {
            set.insert("startedAt", DateTime::now());
        }
        if s(&d, "stage") == "seen" && !kept.is_empty() {
            set.insert("stage", "started");
        }
        let mut open = self.mine(&body.visit);
        // Answers that wait for their code are sent already: typing that arrives late does not change them.
        open.insert("stage", doc! { "$in": ["seen", "started"] });
        self.visits().update_one(open, doc! { "$set": set }).await?;
        Ok(json!({ "ok": true }))
    }

    /// Sends the answers: done at once without a name, else a code goes to the address first.
    async fn finish(&self, body: &Act) -> ApiResult<Value> {
        let d = self.visit(&body.visit).await?;
        let answers = surveys::check_answers(&self.questions, &body.answers)?;
        let now = DateTime::now();
        let started = d.get_datetime("startedAt").copied().unwrap_or(now);
        let mut set = doc! { "answers": bson(&answers)?, "startedAt": started, "submittedAt": now };
        let mut open = self.mine(&body.visit);
        open.insert("stage", doc! { "$ne": "done" });
        if !self.verified() {
            set.insert("stage", "done");
            set.insert("doneAt", now);
            let r = self.visits().update_one(open, doc! { "$set": set }).await?;
            if r.matched_count == 0 {
                return Err(ApiError::bad_request("You have already sent your answers."));
            }
            answered(&self.records, &self.org, &self.title(), "anonymous", "").await;
            self.full().await;
            return Ok(json!({ "state": "done" }));
        }
        let email = rules::email_key(&body.email).ok_or_else(|| {
            ApiError::bad_request("Enter an email address like name@example.com.")
        })?;
        let same = s(&d, "email") == email;
        set.insert("stage", "waiting");
        set.insert("email", &email);
        let mut update = doc! { "$set": set };
        if !same {
            // The code of one address proves no other, also when no new one can go out.
            update.insert("$unset", doc! { "code": "", "codeUntil": "", "codeAt": "" });
        }
        self.visits().update_one(open, update).await?;
        // Going back and forth does not send a second code to the same address within its first minute.
        if !(same && self.wait(&d) > 0) {
            self.send_code(&body.visit, &email).await?;
        }
        Ok(json!({ "state": "waiting", "email": email }))
    }

    /// The answers that just came in may be the last ones the link was made for. They are in either way.
    async fn full(&self) {
        if let Err(e) = ended(&self.records, &self.org, &self.survey).await {
            tracing::warn!(error = %e.message, "closing a full survey failed");
        }
    }

    /// Seconds until another code may go out.
    fn wait(&self, d: &Document) -> i64 {
        let sent = d.get_datetime("codeAt").map_or(0, |t| t.timestamp_millis());
        ((sent + MINUTE - store::now_ms()).max(0) + 999) / 1000
    }

    async fn send_code(&self, key: &str, email: &str) -> ApiResult<()> {
        let codes = coll(&self.records, CODES);
        let hour = DateTime::from_millis(store::now_ms() - 60 * MINUTE);
        let recent = doc! { "org": &self.org, "email": email, "at": { "$gt": hour } };
        if codes.count_documents(recent).await? >= CODES_AN_HOUR {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "We sent some codes to this address already. Look in the inbox, or try again in an hour.",
            ));
        }
        let code = digits();
        codes
            .insert_one(doc! { "org": &self.org, "email": email, "at": DateTime::now() })
            .await?;
        self.visits()
            .update_one(
                self.mine(key),
                doc! { "$set": {
                    "code": token_hash(&format!("{key}{code}")), "tries": 0, "codeAt": DateTime::now(),
                    "codeUntil": DateTime::from_millis(store::now_ms() + 10 * MINUTE),
                } },
            )
            .await?;
        let title = self.title();
        let html = format!(
            "<p>Your code for <b>{}</b> is:</p><p style=\"font-size:24px;letter-spacing:4px\"><b>{code}</b></p><p>It works for 10 minutes. Your answers count when you enter it.</p><p>If you did not answer this survey, you can ignore this message.</p>",
            escape(&title)
        );
        let letter = Letter {
            kind: "code",
            to: email,
            subject: format!("Your code for {title}"),
            html,
        };
        letter.send(&self.records, &self.org, &title).await
    }

    /// Another code for answers that wait for one.
    async fn again(&self, body: &Act) -> ApiResult<Value> {
        let d = self.visit(&body.visit).await?;
        if s(&d, "stage") != "waiting" {
            return Err(ApiError::bad_request("Send your answers first."));
        }
        let wait = self.wait(&d);
        if wait > 0 {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                format!("Ask for a new code in {wait} seconds."),
            ));
        }
        self.send_code(&body.visit, &s(&d, "email")).await?;
        Ok(json!({ "state": "waiting", "email": s(&d, "email") }))
    }

    /// The code from the email: the answers count from now on.
    async fn prove(&self, body: &Act) -> ApiResult<Value> {
        self.visit(&body.visit).await?;
        let mut fresh = self.mine(&body.visit);
        fresh.extend(doc! { "stage": "waiting", "tries": { "$lt": TRIES }, "codeUntil": { "$gt": DateTime::now() } });
        // Counted before it is looked at, so many tries at once do not get more of them.
        let row = self
            .visits()
            .find_one_and_update(fresh, doc! { "$inc": { "tries": 1 } })
            .await?;
        let Some(row) = row else {
            return Err(ApiError::bad_request(
                "This code has run out. Ask for a new one.",
            ));
        };
        let digits: String = body.code.chars().filter(char::is_ascii_digit).collect();
        let given = token_hash(&format!("{}{digits}", body.visit));
        if s(&row, "code") != given {
            return Err(ApiError::bad_request("This is not the code we sent."));
        }
        let now = DateTime::now();
        let mut waiting = self.mine(&body.visit);
        waiting.extend(doc! { "stage": "waiting", "code": given });
        let won = self
            .visits()
            .update_one(
                waiting,
                doc! { "$set": { "stage": "done", "doneAt": now, "verifiedAt": now }, "$unset": { "code": "", "codeUntil": "" } },
            )
            .await?;
        if won.matched_count == 0 {
            return Err(ApiError::bad_request("You have already sent your answers."));
        }
        // The answers are in: a copy that cannot go out is said, and loses nothing.
        let copied = self.copy(&row).await.is_ok();
        self.settle(&row).await?;
        self.full().await;
        Ok(json!({ "state": "done", "copied": copied }))
    }

    /// Mails people what they sent.
    async fn copy(&self, d: &Document) -> ApiResult<()> {
        let title = self.title();
        let letter = Letter {
            kind: "copy",
            to: &s(d, "email"),
            subject: format!("Your answers to {title}"),
            html: copy_html(&title, &self.questions, &answers_of(d)),
        };
        letter.send(&self.records, &self.org, &title).await
    }

    /// Matches a proven response with the lead that has its address.
    async fn settle(&self, d: &Document) -> ApiResult<()> {
        let (id, email) = (s(d, "_id"), s(d, "email"));
        let leads = inbound::leads_with(&self.records, &self.org, &email).await?;
        let Some(lead) = leads.first() else {
            return Ok(());
        };
        let name = rules::text(&lead.values, "name").unwrap_or_default();
        self.visits()
            .update_one(
                doc! { "_id": &id },
                doc! { "$set": { "lead": &lead.id, "leadName": name } },
            )
            .await?;
        coll(&self.records, ENTRIES)
            .insert_one(doc! {
                "_id": uuid::Uuid::new_v4().simple().to_string(), "org": &self.org, "lead": &lead.id, "visit": id,
                "survey": s(&self.survey, "_id"), "surveyTitle": self.title(), "source": "OPEN", "status": "filled",
                "link": Bson::Null, "answers": bson(&answers_of(d))?, "generatedBy": "", "generatedAt": DateTime::now(),
                "submittedBy": email, "submittedAt": DateTime::now(),
            })
            .await?;
        Ok(())
    }
}

fn bson(answers: &Map<String, Value>) -> ApiResult<Bson> {
    mongodb::bson::to_bson(answers).map_err(|e| ApiError::internal(&e))
}

/// Where the visitor came from, as the link says (`?source=` or `?utm_source=`): short and in small letters.
fn source_of(raw: &str) -> String {
    let clean = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    clean.to_lowercase().chars().take(SOURCE_MAX).collect()
}

fn digits() -> String {
    let bytes = uuid::Uuid::new_v4().into_bytes();
    let n = bytes[..6].iter().fold(0_u64, |n, b| n << 8 | u64::from(*b));
    format!("{:06}", n % 1_000_000)
}

/// An answer as a person reads it.
pub fn answer_text(a: &Value) -> String {
    match a {
        Value::Array(list) => list
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        other => other.as_str().unwrap_or_default().to_owned(),
    }
}

fn copy_html(title: &str, questions: &[Question], answers: &Map<String, Value>) -> String {
    let mut out = format!(
        "<p>Thank you for answering <b>{}</b>. Here is a copy of what you sent.</p><table role=\"presentation\" cellpadding=\"4\">",
        escape(title)
    );
    for q in questions {
        if let Some(a) = answers.get(&q.qid) {
            let _ = write!(
                out,
                "<tr valign=\"top\"><td><b>{}</b></td><td>{}</td></tr>",
                escape(&q.label),
                escape(&answer_text(a)).replace('\n', "<br>")
            );
        }
    }
    out + "</table>"
}

/// One email about a survey. The record says that there was one; its text is only in the event for Communications.
struct Letter<'a> {
    /// `code` or `copy`.
    kind: &'static str,
    to: &'a str,
    subject: String,
    html: String,
}

impl Letter<'_> {
    async fn send(self, records: &Records, org: &str, survey: &str) -> ApiResult<()> {
        let now = DateTime::now();
        let subject: String = self.subject.chars().take(300).collect();
        let by = "survey";
        let raw = doc! {
            "_id": uuid::Uuid::new_v4().simple().to_string(), "orgId": org,
            "values": { "subject": &subject, "email": self.to, "kind": self.kind, "survey": survey, "status": "queued", "body": KEPT },
            "version": 1_i64, "createdAt": now, "updatedAt": now, "createdBy": by, "updatedBy": by,
            "deletedAt": Bson::Null, "source": Bson::Null,
        };
        let view = RecordView::from_doc(&raw);
        records.coll(MAILS).insert_one(raw).await?;
        if !records.events {
            return Ok(());
        }
        let mut values = view.values.clone();
        values.insert("body".into(), json!(self.html));
        values.insert("secret".into(), json!(self.kind == "code"));
        let changed: Vec<&String> = view.values.keys().collect();
        let data = json!({ "id": view.id, "title": subject, "values": values, "changed": changed, "source": null });
        let portal = &records.def.id;
        let event = Envelope::new(
            &format!("{portal}.{MAILS}.created"),
            portal,
            org,
            by,
            0,
            data,
        );
        records
            .db
            .collection::<Document>(OUTBOX)
            .insert_one(event.outbox_doc())
            .await?;
        Ok(())
    }
}

/// Tells whoever listens that a survey was answered with no proven address: without a name, or through the link sent
/// to a lead (`who` names the lead). An answer with a proven address is told by its copy. Telling is never the reason an
/// answer fails.
pub async fn answered(records: &Records, org: &str, survey: &str, kind: &str, who: &str) {
    if !records.events {
        return;
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let values = json!({ "survey": survey, "kind": kind, "who": who });
    let data =
        json!({ "id": id, "title": survey, "values": values, "changed": [], "source": null });
    let portal = &records.def.id;
    let kind = format!("{portal}.survey-answers.created");
    let event = Envelope::new(&kind, portal, org, "survey", 0, data);
    let told = records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(event.outbox_doc())
        .await;
    if told.is_ok() {
        records.outbox_ready.notify_one();
    }
}

/// What the page asks for.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Act {
    action: String,
    visit: String,
    answers: Map<String, Value>,
    source: String,
    device: String,
    email: String,
    code: String,
}

/// The page behind an open link.
pub fn public_page() -> PublicPage {
    PublicPage::new(PAGE, |ctx: PageCtx| async move {
        Ok(Open::of(ctx).await?.view())
    })
    .on_submit(|ctx: PageCtx, body: Value| async move {
        let body: Act = serde_json::from_value(body)
            .map_err(|_| ApiError::bad_request("These answers could not be read."))?;
        let most = surveys::QUESTIONS_MAX * ANSWER_MAX / 10;
        if body
            .answers
            .values()
            .map(|a| a.to_string().len())
            .sum::<usize>()
            > most
        {
            return Err(ApiError::bad_request("These answers are too long."));
        }
        let open = Open::of(ctx).await?;
        match body.action.as_str() {
            "open" => open.begin(&body).await,
            "save" => open.keep(&body).await,
            "finish" => open.finish(&body).await,
            "resend" => open.again(&body).await,
            "verify" => open.prove(&body).await,
            _ => Err(ApiError::bad_request("There is no such step.")),
        }
    })
    .limit(Limit::per_minute(60, 3000))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn small_helpers() {
        assert_eq!(source_of("  News  Letter "), "news letter");
        assert_eq!(source_of(&"x".repeat(90)).len(), SOURCE_MAX);
        assert_eq!(digits().len(), 6);
        assert_eq!(answer_text(&json!(["a", "b"])), "a, b");
        assert_eq!(answer_text(&json!(4)), "");
        let q = |qid: &str| Question {
            qid: qid.into(),
            label: format!("<{qid}>"),
            kind: "TEXT".into(),
            ..Question::default()
        };
        let mut a = Map::new();
        assert!(last_answered(&[q("a"), q("b")], &a).is_none());
        a.insert("a".into(), json!("one\ntwo"));
        let list = [q("a"), q("b")];
        assert_eq!(last_answered(&list, &a).unwrap().qid, "a");
        let html = copy_html("T&C", &list, &a);
        assert!(
            html.contains("T&amp;C") && html.contains("&lt;a&gt;") && html.contains("one<br>two")
        );
        assert!(
            !html.contains("&lt;b&gt;"),
            "no row for what was not answered"
        );
    }
}
