//! What people call from the public page of a contest: look at it, enter with an email address (confirmed with a code),
//! answer, and see how they did. Nobody is signed in, so everything is rate limited, a person is known by a token only
//! they hold, and of other people nothing is said but the name they picked or their initials.

use super::points::{self, Earned};
use super::results::{self, Place};
use super::{Contest, counted};
use crate::api_public::{client_ip, escape};
use crate::common::{business, conflict, fields};
use crate::engagement::{allowed, customer};
use crate::store::{self, Kept, Row};
use crate::util::{DAY_MS, MINUTE_MS, email_key, instant, now_ms, percent, round2};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::{Json, Router, routing::get, routing::post};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};

pub const ENTRIES: &str = "_contest_entries";
pub const WHO: &str = "contests@marketing";
/// Entering and codes; answers come faster.
const ENTER: Limit = Limit::per_minute(10, 1200);
const ANSWER: Limit = Limit::per_minute(60, 12_000);
const CODE_MS: i64 = 15 * MINUTE_MS;
/// Wrong codes before a new one is needed.
const TRIES: i64 = 5;
/// Codes one address gets for a contest in a day.
const MAILS: i64 = 6;
/// Browsers one person is in with.
const BROWSERS: usize = 5;
/// The best places shown while a contest runs.
const BEST: i64 = 10;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub pick: String,
    /// Stars by option.
    pub stars: BTreeMap<String, i64>,
    pub right: bool,
    pub points: i64,
    pub at: i64,
}

/// One person in one contest; there is one for each email address.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub contest: String,
    pub email: String,
    pub name: String,
    /// What others see: the name they picked, or their initials.
    pub shown: String,
    pub consent: String,
    /// What they agreed to with the second tick; empty when they did not.
    pub news: String,
    pub confirmed: bool,
    /// Hashes of the tokens their browsers hold.
    pub tokens: Vec<String>,
    /// The hash of the code that was sent last, when, how often it was typed wrong and how many went out that day.
    pub code: String,
    pub code_at: i64,
    pub tries: i64,
    pub mails: i64,
    pub answers: BTreeMap<String, Answer>,
    pub score: i64,
    pub started: i64,
    /// When they answered last, and how long they needed until then.
    pub last: i64,
    pub took: i64,
    pub done: bool,
    /// Why the team took them out; empty when they are in.
    pub out: String,
}

impl Kept for Entry {
    const COLL: &'static str = ENTRIES;
    const GONE: &'static str = "This entry no longer exists.";
}

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/p/{org}/contests", get(list))
        .route("/p/{org}/contests/{id}", get(look))
        .route("/p/{org}/contests/{id}/enter", post(enter))
        .route("/p/{org}/contests/{id}/confirm", post(confirm))
        .route("/p/{org}/contests/{id}/me", post(me))
        .route("/p/{org}/contests/{id}/answer", post(answer))
        .merge(super::board::public_router())
}

// ---- Small helpers ----

fn hash(what: &str) -> String {
    hex::encode(Sha256::digest(what.as_bytes()))
}

/// The id of somebody's entry: the same address always gives the same one.
fn entry_about(contest: &str, email: &str) -> String {
    format!("{contest}:{}", &hash(email)[..32])
}

/// "Asha Rao" becomes "A. R."
pub fn initials(name: &str) -> String {
    let first = |w: &str| w.chars().find(|c| c.is_alphanumeric());
    let letters: Vec<String> = name
        .split_whitespace()
        .filter_map(first)
        .take(3)
        .map(|c| format!("{}.", c.to_uppercase()))
        .collect();
    if letters.is_empty() {
        "Somebody".into()
    } else {
        letters.join(" ")
    }
}

fn six_digits() -> String {
    let b = uuid::Uuid::new_v4().into_bytes();
    let n = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    format!("{:06}", n % 1_000_000)
}

/// Changes an entry whoever else changes it at the same moment; when `with` refuses, nothing is written.
async fn revise<T>(
    records: &Records,
    org: &str,
    id: &str,
    with: impl Fn(&mut Entry) -> ApiResult<T> + Send + Sync,
) -> ApiResult<(Row<Entry>, T)> {
    let mut tries = 0;
    loop {
        let mut row = store::get::<Entry>(records, org, id).await?;
        let said = with(&mut row.data)?;
        match store::put(records, &row).await {
            Err(e) if e.status == StatusCode::CONFLICT && tries < 20 => tries += 1,
            r => return Ok((r?, said)),
        }
    }
}

/// The event that asks Communications for an email.
pub const MAIL_EVENT: &str = "marketing.mails.created";

/// Sends somebody an email through Communications, which hides its text from everyone. `body` is plain text, with an
/// empty line between paragraphs.
pub async fn mail(
    records: &Records,
    org: &str,
    kind: &str,
    email: &str,
    subject: &str,
    body: &str,
) -> ApiResult<()> {
    let category = if kind == "code" {
        "authentication"
    } else {
        "transactional"
    };
    let html: String = body
        .split("\n\n")
        .map(|p| format!("<p>{}</p>", escape(p)))
        .collect();
    let values = json!({
        "status": "queued", "channel": "email", "kind": kind, "category": category, "email": email, "subject": subject,
        "body": html, "secret": true,
    });
    let id = uuid::Uuid::new_v4().simple().to_string();
    let data =
        json!({ "id": id, "title": subject, "values": values, "changed": [], "source": null });
    crate::common::tell(records, org, MAIL_EVENT, WHO, data).await
}

/// A contest the public may see.
async fn open(records: &Records, org: &str, id: &str) -> ApiResult<Row<Contest>> {
    store::seek::<Contest>(records, org, id)
        .await?
        .filter(|r| r.data.open(now_ms()))
        .ok_or_else(|| ApiError::not_found("There is no contest at this address."))
}

/// Refuses everything that would change a contest that is not live.
fn live(c: &Contest, now: i64) -> ApiResult<()> {
    match c.state(now) {
        "live" => Ok(()),
        "scheduled" => Err(conflict("It has not started yet.")),
        "paused" => Err(conflict("It is paused right now. Come back later.")),
        _ => Err(conflict("This contest is closed.")),
    }
}

// ---- What people see ----

/// How often each option of a question was picked, or how many stars it got, in the order of the questions.
pub async fn figures(records: &Records, row: &Row<Contest>) -> ApiResult<Vec<Value>> {
    let mut mine = counted(&row.id);
    mine.insert("orgId", &row.org);
    let mut steps = vec![
        doc! { "$match": mine },
        doc! { "$project": { "a": { "$objectToArray": "$data.answers" } } },
        doc! { "$unwind": "$a" },
    ];
    if row.data.kind == "rating" {
        steps.push(doc! { "$project": { "q": "$a.k", "s": { "$objectToArray": "$a.v.stars" } } });
        steps.push(doc! { "$unwind": "$s" });
        steps.push(doc! { "$group": { "_id": { "q": "$q", "o": "$s.k" }, "n": { "$sum": 1_i64 }, "stars": { "$sum": "$s.v" } } });
    } else {
        steps.push(
            doc! { "$group": { "_id": { "q": "$a.k", "o": "$a.v.pick" }, "n": { "$sum": 1_i64 } } },
        );
    }
    let coll = records.db.collection::<Document>(ENTRIES);
    let found: Vec<Document> = coll.aggregate(steps).await?.try_collect().await?;
    let mut counts: HashMap<(String, String), (i64, i64)> = HashMap::new();
    for d in &found {
        let key = d.get_document("_id").cloned().unwrap_or_default();
        let part = |k: &str| key.get_str(k).unwrap_or_default().to_owned();
        let n = |k: &str| d.get_i64(k).unwrap_or(0);
        counts.insert((part("q"), part("o")), (n("n"), n("stars")));
    }
    let of = |q: &str, o: &str| {
        let key = (q.to_owned(), o.to_owned());
        counts.get(&key).copied().unwrap_or((0, 0))
    };
    #[allow(clippy::cast_precision_loss)]
    let average = |n: i64, stars: i64| {
        if n > 0 {
            round2(stars as f64 / n as f64)
        } else {
            0.0
        }
    };
    let one = |q: &super::Question| {
        let all: Vec<(i64, i64)> = q.options.iter().map(|o| of(&q.id, &o.id)).collect();
        let total: i64 = all.iter().map(|(n, _)| n).sum();
        let options = q.options.iter().zip(&all).map(|(o, (n, stars))| {
            json!({
                "id": o.id, "text": o.text, "count": n, "percent": percent(*n, total),
                "stars": average(*n, *stars),
            })
        });
        json!({ "question": q.id, "text": q.text, "answers": total, "options": options.collect::<Vec<_>>() })
    };
    Ok(row.data.questions.iter().map(one).collect())
}

/// What the page says of a contest. Right answers are not in it, and the questions only for who is in (or at the end).
fn page(row: &Row<Contest>, with_questions: bool, now: i64) -> Value {
    let c = &row.data;
    let questions = with_questions.then(|| {
        let one = |q: &super::Question| json!({ "id": q.id, "text": q.text, "options": q.options, "points": q.points });
        c.questions.iter().map(one).collect::<Vec<_>>()
    });
    let seen = |t: &str| crate::util::parse_instant(t).map(instant);
    json!({
        "id": row.id, "name": c.name, "about": c.about, "rules": c.rules, "kind": c.kind, "state": c.state(now),
        "startsAt": seen(&c.starts_at), "endsAt": seen(&c.ends_at), "questions": questions, "asks": c.questions.len(),
        "scale": c.scale, "winner": c.winner, "winners": c.winners, "rewards": c.rewards, "results": c.results,
        "reveal": c.reveal, "consent": c.consent, "news": c.news, "checkEmail": c.check_email, "thanks": c.thanks,
    })
}

/// What somebody did so far; right or wrong only once the contest says it.
fn own(c: &Contest, e: &Entry, ended: bool) -> Value {
    let told = c.kind == "quiz" && (c.reveal == "each" || (ended && c.reveal == "end"));
    let one = |(id, a): (&String, &Answer)| {
        let mut v = json!({ "pick": a.pick, "stars": a.stars });
        if let Some(q) = c.question(id).filter(|_| told) {
            v["right"] = json!(a.right);
            v["points"] = json!(a.points);
            v["correct"] = json!(q.options.get(q.correct).map(|o| &o.id));
            v["explain"] = json!(q.explain);
        }
        (id.clone(), v)
    };
    json!({
        "shown": e.shown, "done": e.done, "out": !e.out.is_empty(),
        "answers": e.answers.iter().map(one).collect::<serde_json::Map<_, _>>(),
        "score": told.then_some(e.score), "most": c.most_points(),
    })
}

/// The whole page: the contest, the person's own part, the counts and best places as far as they may be seen, and what
/// was published.
async fn view(
    records: &Records,
    row: &Row<Contest>,
    entry: Option<&Row<Entry>>,
) -> ApiResult<Value> {
    let (c, now) = (&row.data, now_ms());
    let ended = c.state(now) == "ended";
    let mine = entry.map(|e| &e.data).filter(|e| e.confirmed);
    let over = ended && c.results != "never";
    let after = c.results == "after";
    let mut counts = Vec::new();
    if !c.questions.is_empty() && (over || (after && mine.is_some_and(|e| !e.answers.is_empty()))) {
        counts = figures(records, row).await?;
        let answered = |f: &Value| {
            mine.is_some_and(|e| {
                f["question"]
                    .as_str()
                    .is_some_and(|q| e.answers.contains_key(q))
            })
        };
        counts.retain(|f| over || answered(f));
    }
    let (mut best, mut place) = (Vec::new(), Value::Null);
    let running = after && c.reveal == "each" && mine.is_some_and(|e| e.done);
    if c.winner == "score" && (over || running) {
        best = results::best(records, row, BEST)
            .await?
            .iter()
            .map(Place::public)
            .collect();
        if let Some(e) = entry.filter(|e| e.data.last > 0 && e.data.out.is_empty()) {
            place = json!(results::place_of(records, row, e).await?);
        }
    }
    let published = results::latest(records, &row.org, &results::about(&row.id)).await?;
    Ok(json!({
        "org": business(records, &row.org).await?,
        "contest": page(row, mine.is_some() || ended, now),
        "entry": mine.map(|e| own(c, e, ended)),
        "figures": counts, "best": best, "place": place,
        "published": published.map(|p| p.data.public(p.at)),
    }))
}

// ---- Routes ----

type Res = ApiResult<Json<Value>>;
type One = Path<(String, String)>;

/// The contests on the organization's public list, and its public leaderboards.
async fn list(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    allowed(&st, &h, &org).await?;
    let (records, now) = (&st.records, now_ms());
    let mut rows = store::find::<Contest>(records, &org, doc! { "data.listed": true }).await?;
    rows.retain(|r| r.data.open(now));
    let items: Vec<Value> = rows.iter().take(100).map(|r| page(r, false, now)).collect();
    let boards = super::board::open_boards(records, &org).await?;
    Ok(Json(
        json!({ "org": business(records, &org).await?, "items": items, "boards": boards }),
    ))
}

async fn look(State(st): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Res {
    allowed(&st, &h, &org).await?;
    let row = open(&st.records, &org, &id).await?;
    Ok(Json(view(&st.records, &row, None).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Enter {
    email: String,
    name: String,
    /// The name others see; their initials when empty.
    shown: String,
    consent: bool,
    news: bool,
    /// Made by the organization's own app for its signed-in customer, instead of a code.
    signature: String,
    /// A field people do not see; only a machine fills it.
    website: String,
}

fn wrong(i: &Enter, email: &str) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    if !portal_engine::values::is_email(email) || email.len() > 200 {
        out.push(("email", "Give your email address"));
    }
    if !(1..=120).contains(&i.name.trim().chars().count()) {
        out.push(("name", "Give your name"));
    }
    let shown = i.shown.trim();
    let digits = shown.chars().filter(char::is_ascii_digit).count();
    if shown.chars().count() > 40 || shown.contains('@') || digits > 6 {
        out.push((
            "shown",
            "Pick a name of up to 40 characters, without an address or number",
        ));
    }
    if !i.consent {
        out.push(("consent", "Tick the box to take part"));
    }
    out
}

/// Takes somebody in. They get a code by email, or their token at once when their address needs no check.
async fn enter(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(i): Json<Enter>,
) -> Res {
    let ip = client_ip(&h);
    st.limiter
        .check("marketing-contest-enter", ip.as_deref(), &org, ENTER)?;
    let (records, now) = (&st.records, now_ms());
    let row = open(records, &org, &id).await?;
    let c = &row.data;
    live(c, now)?;
    let sent = Json(json!({ "code": true }));
    if !i.website.trim().is_empty() {
        return Ok(sent);
    }
    let mut email = email_key(&i.email);
    let problems = wrong(&i, &email);
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let signed = !i.signature.is_empty();
    if signed {
        email = customer(records, &org, &email, &i.signature).await?;
    }
    // Whoever never typed their code is forgotten after a day.
    let stale =
        doc! { "data.contest": &id, "data.confirmed": false, "at": { "$lt": now - DAY_MS } };
    store::remove(records, &org, ENTRIES, stale).await?;
    let name = i.name.trim().to_owned();
    let shown = match i.shown.trim() {
        "" => initials(&name),
        own => own.to_owned(),
    };
    let news = if i.news {
        c.news.clone()
    } else {
        String::new()
    };
    let entry = Entry {
        contest: id.clone(),
        email,
        name,
        shown,
        consent: c.consent.clone(),
        news,
        ..Entry::default()
    };
    let about = entry_about(&id, &entry.email);
    let key = store::key(&org, &about);
    let known = store::seek::<Entry>(records, &org, &key).await?;
    if known.as_ref().is_some_and(|k| k.data.confirmed) {
        if !signed && !c.check_email {
            return Err(conflict(
                "You are in already. Go on in the browser you started with.",
            ));
        }
    } else {
        room(records, &row).await?;
        if known.is_none() {
            store::once(records, &org, &about, entry.clone(), WHO).await?;
        } else {
            let with = |e: &mut Entry| {
                (e.name, e.shown, e.news) =
                    (entry.name.clone(), entry.shown.clone(), entry.news.clone());
                Ok(())
            };
            revise(records, &org, &key, with).await?;
        }
    }
    if signed || !c.check_email {
        return Ok(Json(json!({ "token": grant(records, &row, &key).await? })));
    }
    let code = six_digits();
    let secret = hash(&format!("{key}:{code}"));
    // A new code every minute at most, and a few a day: nobody's mailbox is filled from here.
    let with = |e: &mut Entry| {
        if now - e.code_at > DAY_MS {
            e.mails = 0;
        }
        let may = now - e.code_at >= MINUTE_MS && e.mails < MAILS;
        if may {
            (e.code, e.code_at, e.tries) = (secret.clone(), now, 0);
            e.mails += 1;
        }
        Ok(may)
    };
    let (kept, may) = revise(records, &org, &key, with).await?;
    if may {
        let who = business(records, &org).await?;
        let body = format!(
            "Your code for “{}” of {who} is {code}. It works for 15 minutes.\n\nIf you did not ask for it, do nothing.",
            c.name
        );
        mail(
            records,
            &org,
            "code",
            &kept.data.email,
            &format!("Your code for {}", c.name),
            &body,
        )
        .await?;
    }
    Ok(sent)
}

async fn room(records: &Records, row: &Row<Contest>) -> ApiResult<()> {
    let most = row.data.max_entries;
    if most > 0 && store::count::<Entry>(records, &row.org, counted(&row.id)).await? >= most {
        return Err(conflict("It is full: no more people can enter."));
    }
    Ok(())
}

/// Lets a person in with this browser; the answer is the token it keeps.
async fn grant(records: &Records, row: &Row<Contest>, key: &str) -> ApiResult<String> {
    let token = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()]
        .map(|u| u.simple().to_string())
        .concat();
    let held = hash(&token);
    let now = now_ms();
    let draw = row.data.questions.is_empty();
    let with = |e: &mut Entry| {
        let first = !e.confirmed;
        if first {
            (e.confirmed, e.started, e.done) = (true, now, draw);
        }
        e.code.clear();
        e.tokens.insert(0, held.clone());
        e.tokens.truncate(BROWSERS);
        Ok(first)
    };
    let (entry, first) = revise(records, &row.org, key, with).await?;
    if first && !entry.data.news.is_empty() {
        let e = &entry.data;
        let note = format!(
            "From the contest “{}”. Agreed to: {}",
            row.data.name, e.news
        );
        crate::website::contact_of(records, &row.org, [&e.name, &e.email, ""], &note).await?;
    }
    if first && draw {
        took_part(records, row, &entry).await?;
    }
    Ok(token)
}

/// Points for who is done, when the organization gives some.
async fn took_part(records: &Records, row: &Row<Contest>, entry: &Row<Entry>) -> ApiResult<()> {
    let e = &entry.data;
    let earned = Earned {
        source: "contest-entry",
        record: entry.id.clone(),
        person: e.email.clone(),
        name: e.name.clone(),
        shown: e.shown.clone(),
        label: row.data.name.clone(),
        amount: 0.0,
        at: now_ms(),
    };
    points::earn(records, &row.org, &earned).await
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Confirm {
    email: String,
    code: String,
}

/// Trades the code for a token. After five wrong ones a new code is needed.
async fn confirm(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(i): Json<Confirm>,
) -> Res {
    let ip = client_ip(&h);
    st.limiter
        .check("marketing-contest-code", ip.as_deref(), &org, ENTER)?;
    let (records, now) = (&st.records, now_ms());
    let row = open(records, &org, &id).await?;
    let key = store::key(&org, &entry_about(&id, &email_key(&i.email)));
    let secret = hash(&format!("{key}:{}", i.code.trim()));
    let no = || {
        fields(&[(
            "code",
            "This code is wrong or too old. Check it, or ask for a new one",
        )])
    };
    let Some(known) = store::seek::<Entry>(records, &org, &key).await? else {
        return Err(no());
    };
    if !known.data.confirmed {
        live(&row.data, now)?;
        room(records, &row).await?;
    }
    let with = |e: &mut Entry| {
        let good =
            !e.code.is_empty() && now - e.code_at <= CODE_MS && e.tries < TRIES && e.code == secret;
        e.tries += 1;
        Ok(good)
    };
    let (_, good) = revise(records, &org, &key, with).await?;
    if !good {
        return Err(no());
    }
    Ok(Json(json!({ "token": grant(records, &row, &key).await? })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Held {
    token: String,
}

/// Whose token it is.
async fn holder(records: &Records, org: &str, contest: &str, token: &str) -> ApiResult<Row<Entry>> {
    let filter =
        doc! { "data.contest": contest, "data.tokens": hash(token), "data.confirmed": true };
    let found = store::some::<Entry>(records, org, filter, doc! { "_id": 1 }, 0, 1).await?;
    let no = || {
        ApiError::forbidden(
            "This browser is not in the contest any more. Enter again with the same address.",
        )
    };
    found.into_iter().next().ok_or_else(no)
}

async fn me(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(i): Json<Held>,
) -> Res {
    allowed(&st, &h, &org).await?;
    let records = &st.records;
    let row = open(records, &org, &id).await?;
    let entry = holder(records, &org, &id, &i.token).await?;
    Ok(Json(view(records, &row, Some(&entry)).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Said {
    token: String,
    question: String,
    /// The id of an option, for everything but a rating.
    pick: String,
    /// Stars by the id of an option, for a rating: every option gets some.
    stars: BTreeMap<String, i64>,
}

/// What an answer counts, or why it is none.
fn judge(c: &Contest, i: &Said, now: i64) -> ApiResult<Answer> {
    let gone = || ApiError::not_found("This question is not there any more.");
    let q = c.question(&i.question).ok_or_else(gone)?;
    let mut a = Answer {
        at: now,
        ..Answer::default()
    };
    if c.kind == "rating" {
        let good = |o: &super::Choice| {
            i.stars
                .get(&o.id)
                .is_some_and(|n| (1..=c.scale).contains(n))
        };
        if !q.options.iter().all(good) || i.stars.len() != q.options.len() {
            return Err(fields(&[("stars", "Give stars to each of them")]));
        }
        a.stars.clone_from(&i.stars);
        return Ok(a);
    }
    let Some(place) = q.options.iter().position(|o| o.id == i.pick) else {
        return Err(fields(&[("pick", "Pick one of the options")]));
    };
    a.pick.clone_from(&i.pick);
    a.right = c.kind == "quiz" && place == q.correct;
    a.points = if a.right { q.points } else { 0 };
    Ok(a)
}

/// Keeps one answer for good: each question can be answered once, whatever comes at the same moment.
async fn answer(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(i): Json<Said>,
) -> Res {
    let ip = client_ip(&h);
    st.limiter
        .check("marketing-contest-answer", ip.as_deref(), &org, ANSWER)?;
    let (records, now) = (&st.records, now_ms());
    let row = open(records, &org, &id).await?;
    live(&row.data, now)?;
    let entry = holder(records, &org, &id, &i.token).await?;
    let a = judge(&row.data, &i, now)?;
    let all = row.data.questions.len();
    let with = |e: &mut Entry| {
        if !e.out.is_empty() {
            return Err(ApiError::forbidden("You are not in this contest any more."));
        }
        if e.answers.contains_key(&i.question) {
            return Err(conflict("You have answered this already."));
        }
        e.answers.insert(i.question.clone(), a.clone());
        e.score += a.points;
        (e.last, e.took) = (now, now - e.started);
        e.done = e.answers.len() >= all;
        Ok(())
    };
    let (entry, ()) = revise(records, &org, &entry.id, with).await?;
    if entry.data.done {
        took_part(records, &row, &entry).await?;
    }
    Ok(Json(view(records, &row, Some(&entry)).await?))
}
