//! The screens of the riders' phone app as server-driven UI (`sdui/README.md`), in Hindi for a phone set to Hindi:
//! `GET /api/o/{org}/fleet/screens/{route}` with `home`, `jobs`, `stop/{id}` and `earnings`. The buttons call the routes under
//! `ride/`, which the app keeps and sends later when there is no connection.

use crate::jobs;
use crate::kit::{Desk, Get, find, must, refused};
use crate::ride;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, header};
use axum::routing::get;
use axum::{Json, Router};
use dashapp_sdui::ui::{
    badge, banner, button, capture, card, column, empty, key_values, kpi, row, section, select,
    submit, text, text_field,
};
use dashapp_sdui::{Action, Condition, Node, Screen, signal, tone};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::money::money;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/fleet/screens/{*route}", get(screen))
}

/// What a rider may be told instead of an answer.
const REFUSALS: [(&str, &str); 16] = [
    (
        "You are not on the list of riders.",
        "आप राइडर की सूची में नहीं हैं।",
    ),
    ("Finish your jobs first.", "पहले अपने काम पूरे करें।"),
    ("The offer was not found.", "यह काम अब नहीं मिला।"),
    ("The stop was not found.", "यह स्टॉप नहीं मिला।"),
    (
        "This job went to somebody else.",
        "यह काम किसी और को मिल गया।",
    ),
    ("This is not your job any more.", "यह काम अब आपका नहीं है।"),
    ("This job is over.", "यह काम ख़त्म हो चुका है।"),
    (
        "This stop is finished already.",
        "यह स्टॉप पहले ही पूरा हो चुका है।",
    ),
    (
        "Too many wrong codes. Ask the team to finish this stop.",
        "बहुत बार ग़लत कोड। टीम से यह स्टॉप पूरा करने को कहें।",
    ),
    ("This is not the customer's code.", "यह ग्राहक का कोड नहीं है।"),
    ("Take a photo of the delivery.", "डिलीवरी की फ़ोटो लें।"),
    ("Ask the customer to sign.", "ग्राहक से हस्ताक्षर करवाएँ।"),
    ("Say why, in up to 200 letters.", "कारण लिखें, 200 अक्षर तक।"),
    ("Choose cash, UPI or card.", "नकद, UPI या कार्ड चुनें।"),
    ("Check the highlighted fields.", "दिखाए गए खाने फिर से देखें।"),
    ("No such screen.", "ऐसा कोई पेज नहीं है।"),
];

/// The rider's language: every text is written in both.
#[derive(Clone, Copy)]
pub struct Lang {
    hindi: bool,
}

impl Lang {
    pub fn of(h: &HeaderMap) -> Self {
        let wanted = h
            .get(header::ACCEPT_LANGUAGE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        Self {
            hindi: wanted.starts_with("hi"),
        }
    }

    fn t(self, english: &'static str, hindi: &'static str) -> &'static str {
        if self.hindi { hindi } else { english }
    }

    /// A refusal in the rider's language; one that has no Hindi yet stays as it is.
    pub fn refusal(self, mut e: ApiError) -> ApiError {
        if self.hindi {
            e.message = in_hindi(&e.message);
            if let Some(("fields", Value::Object(fields))) = &mut e.extra {
                for why in fields.values_mut() {
                    *why = in_hindi(why.as_str().unwrap_or("")).into();
                }
            }
        }
        e
    }
}

fn in_hindi(english: &str) -> String {
    if let Some((_, hindi)) = REFUSALS.iter().find(|(e, _)| *e == english) {
        return (*hindi).to_owned();
    }
    let between = |before, after| english.strip_prefix(before)?.strip_suffix(after);
    if let Some(place) = between("Pick up at ", " first.") {
        return format!("पहले {place} से सामान लें।");
    }
    if let Some(amount) = between("Collect ", ".") {
        return format!("{amount} लें।");
    }
    english.to_owned()
}

struct Page<'a> {
    records: &'a Records,
    org: &'a str,
    me: RecordView,
    l: Lang,
}

async fn screen(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, route)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let l = Lang::of(&h);
    let shown = shown(&st, &h, &org, &route, l).await;
    shown
        .map_err(|e| l.refusal(e))?
        .checked()
        .map(Json)
        .map_err(|e| ApiError::internal(&e))
}

async fn shown(st: &AppState, h: &HeaderMap, org: &str, route: &str, l: Lang) -> ApiResult<Screen> {
    let d = Desk::of(st, h, org).await?;
    Ok(match ride::known(&st.records, org, &d.email).await? {
        None => nobody(l),
        Some(me) => {
            let p = Page {
                records: &st.records,
                org,
                me,
                l,
            };
            match route.trim_matches('/').split_once('/') {
                None if route == "home" => p.home().await?,
                None if route == "jobs" => p.jobs().await?,
                None if route == "earnings" => p.earnings().await?,
                Some(("stop", id)) => p.stop(id).await?,
                _ => return Err(ApiError::not_found("No such screen.")),
            }
        }
    })
}

fn nobody(l: Lang) -> Screen {
    let root = empty(
        l.t("You are no rider yet", "आप अभी राइडर नहीं हैं"),
        l.t(
            "Ask your manager to add you to the riders with this email address.",
            "अपने मैनेजर से कहें कि इस ईमेल से आपको राइडर में जोड़ें।",
        ),
    );
    Screen::new("ride-home", l.t("Rides", "राइड"), root)
}

/// A place in the maps app: the point when there is one, else the address.
fn maps(stop: &RecordView) -> Action {
    let to = match stop.place() {
        Some((lat, lng)) => format!("{lat},{lng}"),
        None => stop.s("address").to_owned(),
    };
    let to: String = to
        .bytes()
        .map(|b| match b {
            b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'.' | b',' | b'-' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect();
    Action::OpenUrl {
        url: format!("https://www.google.com/maps/dir/?api=1&destination={to}"),
    }
}

const fn open(status: &str) -> bool {
    matches!(status.as_bytes(), b"waiting" | b"arrived")
}

impl Page<'_> {
    fn t(&self, english: &'static str, hindi: &'static str) -> &'static str {
        self.l.t(english, hindi)
    }

    fn money(&self, amount: f64) -> String {
        money(amount, &self.records.currency(self.org))
    }

    fn at(&self, path: &str) -> String {
        format!("/api/o/{}/fleet/ride/{path}", self.org)
    }

    async fn my_jobs(&self) -> ApiResult<Vec<(RecordView, Vec<RecordView>)>> {
        let mine = json!({ "rider": self.me.id, "status": { "$in": ["assigned", "picked-up"] } });
        let mut all = vec![];
        for job in find(self.records, self.org, "jobs", mine).await? {
            let stops = jobs::stops(self.records, self.org, &job.id).await?;
            all.push((job, stops));
        }
        Ok(all)
    }

    async fn home(&self) -> ApiResult<Screen> {
        let day = ride::mine(self.records, self.org, &self.me).await?;
        let on = self.me.s("duty") == "on";
        let duty = Action::send(
            "POST",
            self.at("duty"),
            json!({ "on": !on }),
            "duty",
            vec![Action::Reload],
        );
        let (word, colour) = if on {
            (self.t("On duty", "ड्यूटी पर"), tone::SUCCESS)
        } else {
            (self.t("Off duty", "ड्यूटी बंद"), tone::NEUTRAL)
        };
        let turn = if on {
            button(self.t("End duty", "ड्यूटी ख़त्म करें"), "secondary", vec![duty])
        } else {
            button(self.t("Start duty", "ड्यूटी शुरू करें"), "primary", vec![duty])
        };
        let mut parts = vec![
            row([text(self.me.s("name"), "title"), badge(word, colour)]),
            turn.set("busy", "duty.busy"),
            row([
                kpi(
                    self.t("Earned today", "आज की कमाई"),
                    self.money(day["today"].as_f64().unwrap_or(0.0)),
                    None,
                ),
                kpi(
                    self.t("Cash with you", "आपके पास नकद"),
                    self.money(self.me.f("cash")),
                    None,
                ),
            ]),
        ];
        let offers = day["offers"].as_array().cloned().unwrap_or_default();
        parts.extend(offers.iter().map(|o| self.offer(o)));
        let mine = self.my_jobs().await?;
        if mine.is_empty() && offers.is_empty() {
            parts.push(empty(
                self.t("No job right now", "अभी कोई काम नहीं है"),
                if on {
                    self.t(
                        "New jobs show here. Pull the page again with ↻.",
                        "नया काम यहीं दिखेगा। ↻ से पेज फिर से देखें।",
                    )
                } else {
                    self.t("Start your duty to get jobs.", "काम पाने के लिए ड्यूटी शुरू करें।")
                },
            ));
        }
        if let Some((job, stops)) = mine.first() {
            parts.push(self.job(job, stops));
        }
        Ok(
            Screen::new("ride-home", self.t("Rides", "राइड"), column(parts))
                .form("duty", &[])
                .form("offer", &[]),
        )
    }

    fn offer(&self, o: &Value) -> Node {
        let answer = |yes: bool| {
            let to = self.at(&format!("offers/{}", o["id"].as_str().unwrap_or("")));
            vec![Action::send(
                "POST",
                to,
                json!({ "yes": yes }),
                "offer",
                vec![Action::Reload],
            )]
        };
        let n = |key: &str| o[key].as_f64().unwrap_or(0.0);
        let mut facts = vec![
            (self.t("You earn", "कमाई").to_owned(), self.money(n("pay"))),
            (
                self.t("Distance", "दूरी").to_owned(),
                format!("{:.1} km", n("km")),
            ),
            (
                self.t("From you", "आपसे").to_owned(),
                format!("{:.1} km", n("away")),
            ),
        ];
        if n("cod") > 0.0 {
            facts.push((
                self.t("Cash to collect", "नकद लेना है").to_owned(),
                self.money(n("cod")),
            ));
        }
        let places = o["stops"].as_array().cloned().unwrap_or_default();
        let places = places.iter().map(|s| {
            let at = s["address"].as_str().unwrap_or("");
            text(
                format!("{}: {at}", s["name"].as_str().unwrap_or("")),
                "caption",
            )
        });
        card(Some(self.t("New job", "नया काम")), [key_values(facts)])
            .children(places)
            .child(row([
                button(self.t("Accept", "स्वीकार करें"), "primary", answer(true))
                    .set("busy", "offer.busy"),
                button(self.t("Not now", "अभी नहीं"), "text", answer(false))
                    .set("busy", "offer.busy"),
            ]))
    }

    fn job(&self, job: &RecordView, stops: &[RecordView]) -> Node {
        let next = stops.iter().find(|s| open(s.s("status")));
        let mut parts = vec![];
        if !job.s("note").is_empty() {
            parts.push(banner(job.s("note"), tone::INFO));
        }
        for s in stops {
            let (word, colour) = match s.s("status") {
                "done" => (self.t("Done", "हो गया"), tone::SUCCESS),
                "failed" => (self.t("Failed", "नहीं हुआ"), tone::ERROR),
                "arrived" => (self.t("Arrived", "पहुँच गए"), tone::INFO),
                _ if s.s("kind") == "pickup" => (self.t("Pick up", "सामान लें"), tone::WARNING),
                _ => (self.t("Deliver", "पहुँचाएँ"), tone::NEUTRAL),
            };
            parts.push(row([text(s.s("name"), "label"), badge(word, colour)]));
            parts.push(text(s.s("address"), "caption"));
        }
        if let Some(s) = next {
            let to = vec![Action::navigate(format!("stop/{}", s.id))];
            parts.push(button(
                self.t("Open the next stop", "अगला स्टॉप खोलें"),
                "primary",
                to,
            ));
        }
        card(Some(job.s("number")), parts)
    }

    async fn jobs(&self) -> ApiResult<Screen> {
        let mine = self.my_jobs().await?;
        let root = if mine.is_empty() {
            empty(
                self.t("No jobs", "कोई काम नहीं"),
                self.t(
                    "A job you accept shows here with its stops.",
                    "जो काम आप स्वीकार करेंगे वह यहाँ दिखेगा।",
                ),
            )
        } else {
            column(mine.iter().map(|(job, stops)| self.job(job, stops)))
        };
        Ok(Screen::new("ride-jobs", self.t("My jobs", "मेरे काम"), root))
    }

    async fn stop(&self, id: &str) -> ApiResult<Screen> {
        let s = must(self.records, self.org, "stops", id).await?;
        let job = must(self.records, self.org, "jobs", s.s("job")).await?;
        if job.s("rider") != self.me.id {
            return Err(refused("This is not your job any more."));
        }
        let pickup = s.s("kind") == "pickup";
        let title = if pickup {
            self.t("Pick up", "सामान लें")
        } else {
            self.t("Deliver", "पहुँचाएँ")
        };
        let mut parts = vec![
            text(s.s("name"), "title"),
            text(s.s("address"), "body"),
            row([
                button(self.t("Map", "नक्शा"), "secondary", vec![maps(&s)]),
                button(
                    self.t("Call", "कॉल करें"),
                    "secondary",
                    vec![Action::OpenUrl {
                        url: format!("tel:{}", s.s("phone")),
                    }],
                ),
            ]
            .into_iter()
            .take(if s.s("phone").is_empty() { 1 } else { 2 })),
        ];
        if !s.s("note").is_empty() {
            parts.push(banner(s.s("note"), tone::INFO));
        }
        if !open(s.s("status")) {
            parts.push(banner(
                self.t("This stop is finished.", "यह स्टॉप पूरा हो गया।"),
                tone::SUCCESS,
            ));
            return Ok(Screen::new("ride-stop", title, column(parts)));
        }
        if s.s("status") == "waiting" {
            let here = Action::send(
                "POST",
                self.at(&format!("stops/{id}/arrive")),
                json!({}),
                "stop",
                vec![Action::Reload],
            );
            parts.push(
                button(self.t("I am here", "मैं पहुँच गया"), "secondary", vec![here])
                    .set("busy", "stop.busy"),
            );
        }
        let (done, first) = self.finish(&s, pickup).await?;
        parts.push(done);
        parts.push(self.failed(id));
        Ok(Screen::new("ride-stop", title, column(parts)).form("stop", &first))
    }

    /// What closes a stop well: nothing at a pick-up; the money and the proof at a drop.
    async fn finish(
        &self,
        s: &RecordView,
        pickup: bool,
    ) -> ApiResult<(Node, Vec<(&'static str, Value)>)> {
        let mut body = json!({ "status": "done" });
        let mut parts = vec![];
        let first = vec![
            ("code", json!("")),
            ("receivedBy", json!("")),
            ("method", json!("cash")),
            ("photo", Value::Null),
            ("signature", Value::Null),
            ("why", json!("")),
        ];
        let mut ready = None;
        let has = |name: &str| {
            Some(Condition {
                signal: Some(name.to_owned()),
                op: "notEmpty".into(),
                ..Condition::default()
            })
        };
        if !pickup {
            let due = s.f("cod");
            if due > 0.0 {
                parts.push(banner(
                    format!("{} {}", self.t("Collect", "लेना है"), self.money(due)),
                    tone::WARNING,
                ));
                parts.push(select(
                    "stop.method",
                    self.t("Paid with", "भुगतान"),
                    &[
                        ("cash", self.t("Cash", "नकद")),
                        ("upi", "UPI"),
                        ("card", self.t("Card", "कार्ड")),
                    ],
                    "stop.errors",
                    "method",
                ));
                body["collected"] = json!(due);
                body["method"] = signal("stop.method");
            }
            let files =
                |field: &str| format!("/api/o/{}/files?module=stops&field={field}", self.org);
            match ride::wanted(self.records, self.org, s).await?.as_str() {
                "code" => {
                    parts.push(
                        text_field(
                            "stop.code",
                            self.t("Code from the customer", "ग्राहक का कोड"),
                            "stop.errors",
                            "code",
                        )
                        .set("inputType", "number"),
                    );
                    body["code"] = signal("stop.code");
                    ready = has("stop.code");
                }
                "photo" => {
                    parts.push(capture(
                        "photo",
                        "stop.photo",
                        self.t("Take a photo", "फ़ोटो लें"),
                        &files("photo"),
                        "stop.errors",
                        "photo",
                    ));
                    body["photo"] = signal("stop.photo");
                    ready = has("stop.photo");
                }
                "signature" => {
                    parts.push(capture(
                        "signature",
                        "stop.signature",
                        self.t("Signature of the customer", "ग्राहक के हस्ताक्षर"),
                        &files("signature"),
                        "stop.errors",
                        "signature",
                    ));
                    body["signature"] = signal("stop.signature");
                    ready = has("stop.signature");
                }
                _ => {}
            }
            parts.push(text_field(
                "stop.receivedBy",
                self.t("Who took it", "किसने लिया"),
                "stop.errors",
                "receivedBy",
            ));
            body["receivedBy"] = signal("stop.receivedBy");
        }
        let label = if pickup {
            self.t("I have the goods", "सामान ले लिया")
        } else {
            self.t("Delivered", "पहुँचा दिया")
        };
        parts.push(submit(
            label,
            "stop.busy",
            ready,
            vec![self.close(&s.id, body)],
        ));
        Ok((card(None, parts), first))
    }

    /// Closes a stop and goes back to the jobs.
    fn close(&self, id: &str, body: Value) -> Action {
        let then = vec![
            Action::toast(self.t("Saved", "सेव हो गया"), tone::SUCCESS),
            Action::navigate("jobs"),
        ];
        Action::send("POST", self.at(&format!("stops/{id}")), body, "stop", then)
    }

    fn failed(&self, id: &str) -> Node {
        let whys = [
            ("Nobody home", self.t("Nobody home", "घर पर कोई नहीं")),
            ("Refused", self.t("They refused it", "लेने से मना किया")),
            ("Wrong address", self.t("Wrong address", "पता ग़लत है")),
            (
                "No answer",
                self.t("No answer on the phone", "फ़ोन नहीं उठाया"),
            ),
            ("Not ready", self.t("Goods not ready", "सामान तैयार नहीं")),
        ];
        let body = json!({ "status": "failed", "why": signal("stop.why") });
        let ask = Action::confirm(
            self.t("Close it as failed?", "नहीं हुआ लिखें?"),
            self.t("The team sees your reason.", "टीम को आपका कारण दिखेगा।"),
            self.t("Close it", "हाँ, लिखें"),
            vec![self.close(id, body)],
        );
        section(
            self.t("It did not work?", "नहीं हो पाया?"),
            [
                select(
                    "stop.why",
                    self.t("Reason", "कारण"),
                    &whys,
                    "stop.errors",
                    "why",
                ),
                button(
                    self.t("Could not do it", "नहीं हो पाया"),
                    "danger",
                    vec![ask],
                )
                .set("busy", "stop.busy")
                .set(
                    "enabledWhen",
                    json!({ "signal": "stop.why", "op": "notEmpty" }),
                ),
            ],
        )
    }

    async fn earnings(&self) -> ApiResult<Screen> {
        let day = ride::mine(self.records, self.org, &self.me).await?;
        let mine = json!({ "rider": self.me.id });
        let mut all = find(self.records, self.org, "earnings", mine.clone()).await?;
        all.sort_by(|a, b| b.s("day").cmp(a.s("day")));
        let mut paid = find(self.records, self.org, "settlements", mine).await?;
        paid.sort_by(|a, b| b.s("until").cmp(a.s("until")));
        let n = |key: &str| self.money(day[key].as_f64().unwrap_or(0.0));
        let mut parts = vec![row([
            kpi(self.t("Today", "आज"), n("today"), None),
            kpi(self.t("To be paid", "मिलना बाक़ी"), n("open"), None),
            kpi(
                self.t("Cash with you", "आपके पास नकद"),
                self.money(self.me.f("cash")),
                None,
            ),
        ])];
        if all.is_empty() {
            parts.push(empty(
                self.t("Nothing earned yet", "अभी कोई कमाई नहीं"),
                self.t(
                    "Every job you finish shows here.",
                    "पूरा किया हर काम यहाँ दिखेगा।",
                ),
            ));
        } else {
            let lines = all.iter().take(30).map(|e| {
                let label = format!("{} · {}", e.s("day"), e.s("label"));
                (label, self.money(e.f("amount")))
            });
            parts.push(section(
                self.t("Last jobs", "पिछले काम"),
                [key_values(lines)],
            ));
        }
        if !paid.is_empty() {
            let lines = paid.iter().take(12).map(|p| {
                (
                    format!("{} – {}", p.s("from"), p.s("until")),
                    self.money(p.f("earned")),
                )
            });
            parts.push(section(self.t("Paid", "मिल गया"), [key_values(lines)]));
        }
        Ok(Screen::new(
            "ride-earnings",
            self.t("Earnings", "कमाई"),
            column(parts),
        ))
    }
}
