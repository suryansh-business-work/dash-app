//! Allowances at work: what everybody has and has used, the check a call goes through before it runs, changing a
//! limit, asking for more and answering, and the emails about all of it. The rules themselves are in `limits`.

use crate::budget::{self, Budget};
use crate::calls::{CallInput, calls_in, find_feature, spent_in};
use crate::desk::{Desk, bad_field, checked, clash, limit_settings, now_iso, obj, refuse};
use crate::limits::{
    self, Allowance, LimitInput, Refusal, Rule, Scope, Settings, State, Target, Used,
    check_decision, check_extra, check_limit, check_request, check_target, period_bounds,
    period_key, refusal, resolve, stop_reason, targets_of,
};
use crate::stats::{self, Call};
use crate::util::{day_of, flag, iso, now_ms, num, same_email, text, text_or};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::tenancy;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

const NOT_YOUR_OWN: &str = "You cannot change your own AI allowance. Ask another admin.";
const PICK_SCOPE: &str = "Pick a person, a channel or an app.";
/// Admins told about one request, at most.
const ADMINS_TOLD: usize = 20;

/// Everything the allowances are computed from, for one moment.
pub struct Book {
    pub settings: Settings,
    pub period: String,
    pub starts: i64,
    pub resets: i64,
    /// The organization's budget this month.
    pub budget: Budget,
    rules: HashMap<Target, (Rule, RecordView)>,
    used: HashMap<Target, Used>,
}

pub async fn book(records: &Records, org: &str) -> ApiResult<Book> {
    let settings = limit_settings(records, org).await?;
    let today = day_of(now_ms(), settings.utc_offset_minutes);
    let period = period_key(settings.period, &today);
    let (starts, resets) = period_bounds(settings.period, &today, settings.utc_offset_minutes);
    let mut rules = HashMap::new();
    for r in records.all(org, "limits", &Map::new()).await? {
        let scope = text(&r.values, "scope").and_then(|s| Scope::parse(&s));
        if let Some((scope, target)) = scope.zip(text(&r.values, "target")) {
            rules.insert(
                Target::new(scope, &target),
                (Rule::from_values(&r.values), r),
            );
        }
    }
    let mut used: HashMap<Target, Used> = HashMap::new();
    let spent = spent_in(records, org, starts, resets).await?;
    let (month, from, until) = budget::month(now_ms(), settings.utc_offset_minutes);
    let budget = if settings.monthly_budget_usd.is_none() || (from, until) == (starts, resets) {
        Budget::of(&settings, &spent, &month, until)
    } else {
        let all = spent_in(records, org, from, until).await?;
        Budget::of(&settings, &all, &month, until)
    };
    for s in spent {
        for t in targets_of(&s.person, &s.channel, &s.app) {
            let u = used.entry(t).or_default();
            if s.skipped {
                u.blocked_calls += s.calls;
            } else {
                u.calls += s.calls;
                u.cost_usd += s.cost_usd;
                u.tokens += s.tokens;
            }
            u.last_at = u.last_at.take().max(s.last_at.clone());
        }
    }
    Ok(Book {
        settings,
        period,
        starts,
        resets,
        budget,
        rules,
        used,
    })
}

/// What to say when the plan of the organization allows no more AI this month (counted in the time zone of its limits).
async fn plan_cap(records: &Records, org: &str) -> ApiResult<Option<String>> {
    let plan = tenancy::plan(&records.db, org).await?;
    let Some((name, cap)) = plan.and_then(|p| Some((p.name, p.ai_monthly_usd?))) else {
        return Ok(None);
    };
    let offset = limit_settings(records, org).await?.utc_offset_minutes;
    let today = day_of(now_ms(), offset);
    let (starts, resets) = period_bounds(limits::Period::Month, &today, offset);
    let used: f64 = spent_in(records, org, starts, resets)
        .await?
        .iter()
        .filter(|s| !s.skipped && s.channel != limits::OWN_AI_APP)
        .map(|s| s.cost_usd)
        .sum();
    Ok((used >= cap).then(|| {
        format!(
            "The AI usage of the {name} plan ({} a month) is used up. It starts again on {}. An owner or admin can change the plan under My organizations, Plan.",
            limits::money(cap),
            &iso(resets)[0..10]
        )
    }))
}

impl Book {
    pub fn allowance(&self, t: &Target) -> Allowance {
        resolve(
            t,
            &self.settings,
            self.rule(t),
            self.used.get(t).unwrap_or(&Used::default()),
            &self.period,
        )
    }

    fn rule(&self, t: &Target) -> Option<&Rule> {
        self.rules.get(t).map(|(r, _)| r)
    }

    fn row(&self, t: &Target) -> Value {
        let mut v = json!(self.allowance(t));
        if let Some((_, rec)) = self.rules.get(t) {
            v["ruleId"] = json!(rec.id);
        }
        v
    }

    fn keys(&self, scope: Scope) -> Vec<Target> {
        let known: HashSet<&Target> = self.used.keys().chain(self.rules.keys()).collect();
        let mut keys: Vec<Target> = known
            .into_iter()
            .filter(|t| t.scope == scope)
            .cloned()
            .collect();
        keys.sort_by(|a, b| a.key.cmp(&b.key));
        keys
    }

    /// The organization's budget or the first allowance that stops a call, if one does.
    fn stops(&self, person: &str, channel: &str, app: &str) -> Option<Refusal> {
        if let Some(refused) = self.budget.refusal() {
            return Some(refused);
        }
        targets_of(person, channel, app).iter().find_map(|t| {
            let a = self.allowance(t);
            stop_reason(&a).map(|why| refusal(&a, why, self.settings.period, self.resets))
        })
    }
}

/* ---------------------------------- emails -------------------------------- */

/// What an email is about, as `limit-alerts` records keep it.
const USED_UP: &str = "used-up";
const REQUEST: &str = "request";
const DECISION: &str = "decision";

pub struct Mail<'a> {
    pub about: &'a str,
    pub recipient: &'a str,
    pub scope: &'a str,
    pub target: &'a str,
    pub period: &'a str,
    pub subject: &'a str,
    pub body: &'a str,
}

/// Queues one email (`limit-alerts`, sent by the Communications portal).
pub async fn queue(records: &Records, org: &str, actor: &str, mail: Mail<'_>) -> ApiResult<()> {
    let values = obj(json!({
        "about": mail.about, "recipient": mail.recipient, "scope": mail.scope, "target": mail.target,
        "period": mail.period, "subject": mail.subject, "body": mail.body, "status": "queued",
    }));
    records
        .create(org, "limit-alerts", &values, None, &Actor::person(actor))
        .await?;
    Ok(())
}

/// The emails saying an allowance is used up: once per recipient, allowance and period, however many calls it
/// refuses.
async fn tell_used_up(
    records: &Records,
    org: &str,
    b: &Book,
    refused: &Refusal,
    actor: &str,
) -> ApiResult<()> {
    if refused.scope == Scope::Organization {
        return budget::tell(records, org, &b.settings, &b.budget, actor).await;
    }
    for alert in limits::limit_alerts(&b.settings, refused) {
        let key = obj(json!({
            "recipient": alert.recipient, "scope": refused.scope.as_str(), "target": refused.key, "period": b.period,
        }));
        let told = records.all(org, "limit-alerts", &key).await?;
        if told
            .iter()
            .any(|r| text(&r.values, "about").is_none_or(|a| a == USED_UP))
        {
            continue;
        }
        let mail = Mail {
            about: USED_UP,
            recipient: &alert.recipient,
            scope: refused.scope.as_str(),
            target: &refused.key,
            period: &b.period,
            subject: &alert.subject,
            body: &alert.body,
        };
        queue(records, org, actor, mail).await?;
    }
    Ok(())
}

/// After a call was written down: tells people when it used up an allowance, and the admins when little or nothing
/// is left of the budget.
pub async fn warn_when_used_up(records: &Records, org: &str, call: &CallInput) -> ApiResult<()> {
    let b = book(records, org).await?;
    if !b.settings.enabled || call.channel == limits::OWN_AI_APP {
        return Ok(());
    }
    if b.budget.state == State::Near {
        budget::tell(records, org, &b.settings, &b.budget, "ai@events").await?;
    }
    match b.stops(&call.person, &call.channel, &call.app) {
        Some(refused) => tell_used_up(records, org, &b, &refused, "ai@events").await,
        None => Ok(()),
    }
}

/// Who hears about a new request or the budget: the addresses in the settings, else the owners and admins.
pub async fn admins(records: &Records, org: &str, settings: &Settings) -> ApiResult<Vec<String>> {
    if !settings.email_admins {
        return Ok(Vec::new());
    }
    if !settings.alert_emails.is_empty() {
        return Ok(settings.alert_emails.clone());
    }
    Ok(tenancy::members(&records.db, org)
        .await?
        .into_iter()
        .filter(|m| m.role != "member")
        .map(|m| m.email)
        .take(ADMINS_TOLD)
        .collect())
}

/* --------------------------------- changing ------------------------------- */

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct TargetInput {
    pub scope: String,
    pub target: String,
    pub limit_usd: Option<f64>,
    pub limit_tokens: Option<f64>,
    pub unlimited: bool,
    pub blocked: bool,
    pub amount_usd: f64,
    pub note: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RequestInput {
    pub amount_usd: f64,
    pub reason: String,
    pub scope: String,
    pub target: String,
    pub app: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DecideInput {
    pub approve: bool,
    pub amount_usd: Option<f64>,
    pub mode: String,
    pub note: String,
}

fn scope_of(s: &str) -> ApiResult<Scope> {
    Scope::parse(s).ok_or_else(|| bad_field("scope", PICK_SCOPE))
}

fn with_note(mut values: Map<String, Value>, note: &str) -> Map<String, Value> {
    if !note.trim().is_empty() {
        values.insert("note".into(), note.trim().into());
    }
    values
}

impl Desk {
    pub async fn book(&self) -> ApiResult<Book> {
        book(&self.records, &self.org).await
    }

    /// The target a limit change is about, once this person may change it.
    fn target(&self, input: &TargetInput) -> ApiResult<Target> {
        let scope = scope_of(&input.scope)?;
        check_target(scope, &input.target).map_err(|m| bad_field("target", m))?;
        let t = Target::new(scope, &input.target);
        if limits::is_own(&t, &self.email) && !self.platform {
            return Err(ApiError::forbidden(NOT_YOUR_OWN));
        }
        Ok(t)
    }

    /// Write the rule of a target: the existing one changed, or a new one.
    async fn save_rule(&self, b: &Book, t: &Target, values: Map<String, Value>) -> ApiResult<()> {
        match b.rules.get(t) {
            Some((_, rec)) => self.patch("limits", rec, values).await?,
            None => {
                let mut all = obj(json!({ "scope": t.scope.as_str(), "target": t.key }));
                all.extend(values);
                self.create("limits", &all).await?
            }
        };
        Ok(())
    }

    async fn after(&self, t: &Target) -> ApiResult<Value> {
        Ok(self.book().await?.row(t))
    }

    pub async fn set_limit(&self, input: &TargetInput) -> ApiResult<Value> {
        let t = self.target(input)?;
        let li = LimitInput {
            limit_usd: input.limit_usd,
            limit_tokens: input.limit_tokens,
            unlimited: input.unlimited,
            note: input.note.trim().to_owned(),
        };
        checked(check_limit(&li))?;
        let values = obj(
            json!({ "limitUsd": li.limit_usd, "limitTokens": li.limit_tokens, "unlimited": li.unlimited, "note": li.note }),
        );
        self.save_rule(&self.book().await?, &t, values).await?;
        self.after(&t).await
    }

    pub async fn give_extra(&self, input: &TargetInput) -> ApiResult<Value> {
        let t = self.target(input)?;
        checked(check_extra(input.amount_usd, &input.note))?;
        let b = self.book().await?;
        if b.allowance(&t).limit_usd.is_none() {
            return Err(refuse(
                "This has no dollar limit, so there is nothing to add to.",
            ));
        }
        let bonus = limits::added_bonus(b.rule(&t), &b.period, input.amount_usd);
        let values = obj(json!({ "bonusUsd": bonus, "bonusPeriod": b.period }));
        self.save_rule(&b, &t, with_note(values, &input.note))
            .await?;
        self.after(&t).await
    }

    pub async fn block(&self, input: &TargetInput) -> ApiResult<Value> {
        let t = self.target(input)?;
        if input.note.chars().count() > limits::MAX_NOTE {
            let why = format!("Use {} characters at most.", limits::MAX_NOTE);
            return Err(bad_field("note", why));
        }
        let values = with_note(obj(json!({ "blocked": input.blocked })), &input.note);
        self.save_rule(&self.book().await?, &t, values).await?;
        self.after(&t).await
    }

    /// Back to the default: the custom ceiling and this period's extra go; a block stays until it is lifted.
    pub async fn reset_limit(&self, input: &TargetInput) -> ApiResult<Value> {
        let t = self.target(input)?;
        let b = self.book().await?;
        match b.rules.get(&t) {
            Some((rule, rec)) if rule.blocked => {
                let none = json!({ "limitUsd": null, "limitTokens": null, "unlimited": false, "bonusUsd": null, "bonusPeriod": null });
                self.patch("limits", rec, obj(none)).await?;
            }
            Some((_, rec)) => {
                let gone = self
                    .records
                    .set_deleted(
                        &self.org,
                        "limits",
                        &rec.id,
                        true,
                        Some(rec.version),
                        &self.actor(),
                    )
                    .await?;
                if matches!(gone, Outcome::Conflict(_)) {
                    return Err(clash(
                        "This limit was changed a moment ago. Reload it and try again.",
                    ));
                }
            }
            None => {}
        }
        self.after(&t).await
    }

    /* ------------------------------ asking ------------------------------- */

    /// Ask for more AI usage. A member asks for themselves; an admin may ask on behalf of a channel or an app. One
    /// request at a time waits for an answer.
    pub async fn request_more(&self, input: &RequestInput) -> ApiResult<RecordView> {
        checked(check_request(input.amount_usd, &input.reason))?;
        let scope = if !self.manages || input.scope.is_empty() {
            Scope::Person
        } else {
            scope_of(&input.scope)?
        };
        let target = if scope == Scope::Person {
            self.email.clone()
        } else {
            input.target.trim().to_owned()
        };
        check_target(scope, &target).map_err(|m| bad_field("target", m))?;
        let waiting = obj(json!({ "status": "pending", "requestedBy": self.email }));
        let waiting = self
            .records
            .all(&self.org, "limit-requests", &waiting)
            .await?;
        if !waiting.is_empty() {
            return Err(clash("You already have a request waiting for an answer."));
        }
        let b = self.book().await?;
        let t = Target::new(scope, &target);
        let a = b.allowance(&t);
        let app = input.app.trim();
        let values = obj(json!({
            "requestedBy": self.email,
            "scope": scope.as_str(),
            "target": target,
            "requestedUsd": input.amount_usd,
            "reason": input.reason.trim(),
            "app": (!app.is_empty()).then_some(app),
            "limitUsd": a.limit_usd,
            "usedUsd": (a.used_usd * 100.0).round() / 100.0,
            "status": "pending",
        }));
        let saved = self.create("limit-requests", &values).await?;
        let subject = format!("{} asks for more AI usage", self.email);
        let body = format!(
            "{} asks for {} more AI usage for {}.\n\nWhy: {}\n\nUsed so far: {} of {}. Answer it under Requests in the AI portal.",
            self.email,
            limits::money(input.amount_usd),
            who_text(&t),
            input.reason.trim(),
            limits::used_text(&a),
            limits::limit_text(&a),
        );
        for to in admins(&self.records, &self.org, &b.settings).await? {
            if !same_email(&to, &self.email) {
                self.tell(&b, REQUEST, &to, &t, &subject, &body).await?;
            }
        }
        Ok(saved)
    }

    async fn tell(
        &self,
        b: &Book,
        about: &str,
        to: &str,
        t: &Target,
        subject: &str,
        body: &str,
    ) -> ApiResult<()> {
        let mail = Mail {
            about,
            recipient: to,
            scope: t.scope.as_str(),
            target: &t.key,
            period: &b.period,
            subject,
            body,
        };
        queue(&self.records, &self.org, &self.email, mail).await
    }

    /// Answer the request of the address: approve it for this period or always, or decline it with a reason.
    pub async fn decide(&self, input: &DecideInput) -> ApiResult<Value> {
        let req = self.one("limit-requests", "request").await?;
        if text(&req.values, "status").as_deref() != Some("pending") {
            return Err(clash("This request was already answered."));
        }
        let asker = text_or(&req.values, "requestedBy");
        if same_email(&asker, &self.email) && !self.platform {
            return Err(ApiError::forbidden(
                "You cannot answer your own request. Ask another admin.",
            ));
        }
        checked(check_decision(input.approve, input.amount_usd, &input.note))?;
        let scope = Scope::parse(&text_or(&req.values, "scope")).unwrap_or(Scope::Person);
        let t = Target::new(scope, &text_or(&req.values, "target"));
        let amount = input
            .amount_usd
            .or_else(|| num(&req.values, "requestedUsd"))
            .unwrap_or(0.0);
        let always = input.mode == "always";
        let b = self.book().await?;
        if input.approve {
            let values = if always {
                json!({ "limitUsd": limits::raised_limit(&b.allowance(&t), amount), "unlimited": false })
            } else {
                json!({ "bonusUsd": limits::added_bonus(b.rule(&t), &b.period, amount), "bonusPeriod": b.period })
            };
            self.save_rule(&b, &t, obj(values)).await?;
        }
        let note = input.note.trim();
        let mode = if always { "always" } else { "this-period" };
        let answer = obj(json!({
            "status": if input.approve { "approved" } else { "rejected" },
            "grantedUsd": input.approve.then_some(amount),
            "grantMode": input.approve.then_some(mode),
            "decisionNote": (!note.is_empty()).then_some(note),
            "decidedBy": self.email,
            "decidedAt": now_iso(),
        }));
        let saved = self.patch("limit-requests", &req, answer).await?;
        let now = self.book().await?.allowance(&t);
        if b.settings.email_people && asker.contains('@') {
            let (subject, body) = decision_mail(input.approve, amount, always, &t, &now, note);
            self.tell(&b, DECISION, &asker, &t, &subject, &body).await?;
        }
        Ok(
            json!({ "request": saved.json(), "allowance": now, "stillStopped": stop_reason(&now).is_some() }),
        )
    }
}

/// A target in a sentence.
fn who_text(t: &Target) -> String {
    match t.scope {
        Scope::Channel => limits::channel_name(&t.key),
        _ => t.key.clone(),
    }
}

/// The email telling the person who asked what was decided: its subject and body.
fn decision_mail(
    approved: bool,
    amount: f64,
    always: bool,
    t: &Target,
    now: &Allowance,
    note: &str,
) -> (String, String) {
    let mut body = if approved {
        let how_long = if always {
            "every period"
        } else {
            "this period"
        };
        format!(
            "Your request was approved: {} more AI usage for {} {how_long}. The limit is now {}.",
            limits::money(amount),
            who_text(t),
            limits::limit_text(now),
        )
    } else {
        format!(
            "Your request for more AI usage for {} was declined.",
            who_text(t)
        )
    };
    if !note.is_empty() {
        body.push_str(&format!("\n\nNote: {note}"));
    }
    let subject = if approved {
        "You have more AI usage"
    } else {
        "Your AI usage request was declined"
    };
    (subject.to_owned(), body)
}

/* ---------------------------------- gate ---------------------------------- */

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CheckInput {
    pub person: String,
    pub channel: String,
    pub app: String,
    pub feature: String,
    pub model: String,
}

impl Desk {
    /// May this call run? A switched-off feature or a used-up allowance refuses it, and the refused call is logged as
    /// skipped so it shows in the history. Exempt features and a person's own AI apps are never stopped.
    pub async fn check(&self, input: &CheckInput) -> ApiResult<Value> {
        let features = self.every("features").await?;
        let feature = find_feature(&features, &input.feature);
        let key = feature.and_then(|f| text(&f.values, "key"));
        let skipped = |message: &str| CallInput {
            task: key.clone().unwrap_or_else(|| "limit-check".into()),
            feature: feature.map(|f| f.id.clone()).unwrap_or_default(),
            model: if input.model.trim().is_empty() {
                "none".into()
            } else {
                input.model.clone()
            },
            status: "skipped".into(),
            person: input.person.clone(),
            channel: input.channel.clone(),
            app: input.app.clone(),
            error: message.to_owned(),
            ..CallInput::default()
        };
        if let Some(f) = feature.filter(|f| !flag(&f.values, "enabled", true)) {
            let message = text(&f.values, "whenOff")
                .unwrap_or_else(|| format!("{} is switched off.", text_or(&f.values, "name")));
            self.log_call(&skipped(&message)).await?;
            return Ok(json!({ "allowed": false, "reason": "feature-off", "message": message }));
        }
        // The plan of the organization comes before its own limits: nobody inside it can lift this one.
        if input.channel != limits::OWN_AI_APP
            && let Some(message) = plan_cap(&self.records, &self.org).await?
        {
            self.log_call(&skipped(&message)).await?;
            return Ok(json!({ "allowed": false, "reason": "plan", "message": message }));
        }
        let b = self.book().await?;
        let exempt = key
            .as_ref()
            .is_some_and(|k| b.settings.exempt_features.contains(k));
        if !b.settings.enabled || exempt || input.channel == limits::OWN_AI_APP {
            return Ok(json!({ "allowed": true }));
        }
        let Some(refused) = b.stops(&input.person, &input.channel, &input.app) else {
            return Ok(json!({ "allowed": true }));
        };
        self.log_call(&skipped(&refused.message)).await?;
        tell_used_up(&self.records, &self.org, &b, &refused, &self.email).await?;
        Ok(
            json!({ "allowed": false, "reason": "limit", "message": refused.message, "refusal": refused }),
        )
    }

    /// The same check for a call this portal is about to make itself, for the person at the desk.
    pub async fn allow_own(&self, feature: &str) -> ApiResult<()> {
        let answer = self
            .check(&CheckInput {
                person: self.email.clone(),
                channel: "portal".into(),
                app: "ai".into(),
                feature: feature.to_owned(),
                model: String::new(),
            })
            .await?;
        if answer["allowed"] == json!(false) {
            let mut e = refuse(answer["message"].as_str().unwrap_or_default());
            if answer["refusal"].is_object() {
                e.extra = Some(("limit", answer["refusal"].clone()));
            }
            return Err(e);
        }
        Ok(())
    }
}

/* --------------------------------- reading -------------------------------- */

impl Desk {
    /// Every channel, app and person with where their allowance stands.
    pub async fn limits_overview(&self) -> ApiResult<Value> {
        let b = self.book().await?;
        let channels: Vec<Target> = limits::CHANNELS
            .iter()
            .map(|c| Target::new(Scope::Channel, c))
            .collect();
        let apps = b.keys(Scope::App);
        let mut people = b.keys(Scope::Person);
        let spent = |t: &Target| b.used.get(t).map_or(0.0, |u| u.cost_usd);
        people.sort_by(|x, y| spent(y).total_cmp(&spent(x)).then(x.key.cmp(&y.key)));
        let states: Vec<State> = channels
            .iter()
            .chain(&apps)
            .chain(&people)
            .map(|t| b.allowance(t).state)
            .collect();
        let count = |s: State| states.iter().filter(|x| **x == s).count();
        let pending = obj(json!({ "status": "pending" }));
        let pending = self
            .records
            .all(&self.org, "limit-requests", &pending)
            .await?
            .len();
        let calls = calls_in(&self.records, &self.org, b.starts, b.resets).await?;
        let all: Vec<&Call> = calls.iter().collect();
        let own: Vec<&Call> = calls
            .iter()
            .filter(|c| c.channel == limits::OWN_AI_APP)
            .collect();
        let rows = |of: &[Target]| of.iter().map(|t| b.row(t)).collect::<Vec<_>>();
        Ok(json!({
            "settings": b.settings,
            "budget": b.budget,
            "period": b.period,
            "periodStart": iso(b.starts),
            "resetsAt": iso(b.resets),
            "channels": rows(&channels),
            "apps": rows(&apps),
            "people": rows(&people),
            "counts": { "near": count(State::Near), "reached": count(State::Reached), "blocked": count(State::Blocked) },
            "pendingRequests": pending,
            "totals": stats::totals(&all),
            "subscriptions": stats::totals(&own),
            "unpricedModels": stats::unpriced_models(&all),
        }))
    }

    async fn requests_of(&self, email: &str) -> ApiResult<Vec<Value>> {
        let mut rows = self
            .records
            .all(
                &self.org,
                "limit-requests",
                &obj(json!({ "requestedBy": email.to_lowercase() })),
            )
            .await?;
        rows.reverse();
        Ok(rows.iter().map(RecordView::json).collect())
    }

    /// Where this person's own allowance stands, with the requests they made.
    pub async fn my_usage(&self) -> ApiResult<Value> {
        let b = self.book().await?;
        let a = b.allowance(&Target::new(Scope::Person, &self.email));
        Ok(json!({
            "allowance": a,
            "usedText": limits::used_text(&a),
            "limitText": limits::limit_text(&a),
            "period": b.period,
            "resetsAt": iso(b.resets),
            "enabled": b.settings.enabled,
            "budget": { "state": b.budget.state, "resetsAt": b.budget.resets_at },
            "requests": self.requests_of(&self.email).await?,
        }))
    }

    /// One person: their allowance, what they used AI for, their requests and their latest calls.
    pub async fn person_usage(&self, email: &str, days: Option<f64>) -> ApiResult<Value> {
        check_target(Scope::Person, email).map_err(|m| bad_field("email", m))?;
        let t = Target::new(Scope::Person, email);
        let w = self.window(days).await?;
        let b = self.book().await?;
        let calls = calls_in(&self.records, &self.org, w.since, w.now + 1).await?;
        let mine: Vec<&Call> = calls.iter().filter(|c| c.person == t.key).collect();
        let names = self.feature_names().await?;
        let latest: Vec<Value> = mine
            .iter()
            .take(10)
            .map(|c| crate::calls::row(c, &names))
            .collect();
        Ok(json!({
            "rangeDays": w.days,
            "name": self.records.staff().name_of(&t.key).await?,
            "allowance": b.row(&t),
            "usedText": limits::used_text(&b.allowance(&t)),
            "limitText": limits::limit_text(&b.allowance(&t)),
            "resetsAt": iso(b.resets),
            "totals": stats::totals(&mine),
            "daily": w.daily(&mine),
            "byFeature": crate::reports::by_feature(&mine, 10, &names),
            "byModel": stats::group_by(&mine, 10, |c| c.model.clone()),
            "byApp": stats::group_by(&mine, 10, |c| crate::reports::named_or_other(&c.app)),
            "requests": self.requests_of(&t.key).await?,
            "latest": latest,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_a_decision() {
        let t = Target::new(Scope::Channel, "web");
        let now = resolve(&t, &Settings::default(), None, &Used::default(), "2026-12");
        let (subject, body) = decision_mail(true, 2.0, false, &t, &now, "");
        assert_eq!(subject, "You have more AI usage");
        assert_eq!(
            body,
            "Your request was approved: $2.00 more AI usage for Web this period. The limit is now $5.00."
        );
        let person = Target::new(Scope::Person, "asha@acme.com");
        let (subject, body) = decision_mail(false, 2.0, true, &person, &now, "Not this month");
        assert_eq!(subject, "Your AI usage request was declined");
        assert!(body.ends_with("asha@acme.com was declined.\n\nNote: Not this month"));
        assert!(
            decision_mail(true, 2.0, true, &t, &now, "")
                .1
                .contains("every period")
        );
    }
}
