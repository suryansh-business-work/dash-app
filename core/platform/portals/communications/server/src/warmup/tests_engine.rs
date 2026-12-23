//! The warm-up round end to end: sending, finding, filing, answering, judging, pausing and the daily domain check, with
//! fake providers and the AI answered by the test.

use super::engine::{self, Report};
use super::log;
use super::plan::Status;
use super::tests::{Box2, DAY, Pool, now, pool};
use crate::tests::ORG;
use axum::http::StatusCode;
use mongodb::bson::{DateTime, Document, doc};
use serde_json::{Value, json};

/// A moment of the next day at 23:00 UTC, when a window open all day is almost over.
fn late() -> i64 {
    (now() / DAY + 1) * DAY + 23 * 3_600_000
}

/// Noon of the next day of the week (0 is Sunday) at least a day away.
fn noon_on(weekday: i64) -> i64 {
    let today = now() / DAY;
    let now_wd = (today + 4) % 7;
    let mut ahead = (weekday - now_wd + 7) % 7;
    if ahead == 0 {
        ahead = 7;
    }
    (today + ahead) * DAY + 12 * 3_600_000
}

/// Every mailbox sends one mail a day, so a round at one moment sends once and then nothing.
async fn one_a_day(p: &Pool, boxes: &[Box2]) {
    for b in boxes {
        let (s, r) = p
            .put(
                &format!("/mailboxes/{}", b.id),
                json!({ "maxPerDay": 1, "replyRate": null }),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{r}");
    }
}

/// No mailbox sends anything: a round only judges.
async fn quiet(p: &Pool, boxes: &[Box2]) {
    for b in boxes {
        let (s, _) = p
            .put(&format!("/mailboxes/{}", b.id), json!({ "maxPerDay": 0 }))
            .await;
        assert_eq!(s, StatusCode::OK);
    }
}

async fn tag(p: &Pool) -> String {
    p.get("/plan").await.1["tag"].as_str().unwrap().to_owned()
}

async fn rows(p: &Pool, query: &str) -> Vec<Value> {
    p.logs(&format!("{query}&pageSize=100&sort=sentAt&dir=asc"))
        .await["items"]
        .as_array()
        .unwrap()
        .clone()
}

async fn version_of(p: &Pool, b: &Box2) -> i64 {
    p.w.h
        .records
        .get(ORG, "warmup-mailboxes", &b.id)
        .await
        .unwrap()
        .unwrap()
        .version
}

#[tokio::test]
async fn every_mailbox_that_is_due_sends_one_mail_with_the_tag_of_the_pool() {
    let p = pool().await;
    p.open_plan(0).await;
    let b = p.gmail(2).await;
    for m in &b {
        p.on(m).await;
    }
    let report = p.with_ai(2, p.tick(now() + 60_000)).await;
    assert_eq!((report.sent, report.failed, report.skipped), (2, 0, 0));
    let mails = p.fake.mails();
    assert_eq!(mails.len(), 2);
    let tag = tag(&p).await;
    for m in &mails {
        assert_ne!(m.from, m.to);
        assert_eq!(m.subject, "Lunch on Friday");
        let footer = m.text.rsplit("\n\n").next().unwrap();
        let (t, code) = footer.split_once(' ').unwrap();
        assert_eq!((t, code.len()), (tag.as_str(), 6), "{}", m.text);
        assert!(m.text.starts_with("Hi, shall we have lunch"));
    }
    let log = rows(&p, "").await;
    assert_eq!(log.len(), 2);
    assert!(
        log.iter()
            .all(|r| r["status"] == "sent" && r["placement"] == "pending" && r["kind"] == "send")
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_mailbox_never_sends_more_than_its_quota() {
    let p = pool().await;
    p.open_plan(0).await;
    let b = p.gmail(2).await;
    for m in &b {
        p.on(m).await;
        let (s, _) = p
            .put(&format!("/mailboxes/{}", m.id), json!({ "maxPerDay": 2 }))
            .await;
        assert_eq!(s, StatusCode::OK);
    }
    let at = late();
    for expected in [2, 2, 0, 0] {
        let n = usize::try_from(expected).unwrap();
        let report = p.with_ai(n, p.tick(at)).await;
        assert_eq!(report.sent, expected);
    }
    assert_eq!(p.fake.mails().len(), 4);
    let (_, list) = p.get("/mailboxes").await;
    assert!(
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["sent7d"] == 2)
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn nothing_is_sent_outside_the_window_or_on_a_weekend_when_weekdays_only() {
    let p = pool().await;
    let b = p.gmail(2).await;
    for m in &b {
        p.on(m).await;
    }
    // A window of one minute, a couple of hours from now.
    let at = now() + 60_000;
    let minute = (at / 60_000) % 1440;
    let (start, end) = if minute + 120 <= 1437 {
        (minute + 120, minute + 121)
    } else {
        (0, 1)
    };
    let clock = |m: i64| format!("{:02}:{:02}", m / 60, m % 60);
    let plan = json!({ "startPerDay": 2, "rampPerDay": 1, "maxPerDay": 40, "replyRate": 0, "weekdaysOnly": false,
        "windowStart": clock(start), "windowEnd": clock(end), "timezone": "UTC", "label": "Warm-up", "languages": ["english"],
        "pauseFailureRate": 3 });
    assert_eq!(p.put("/plan", plan.clone()).await.0, StatusCode::OK);
    assert_eq!(p.tick(at).await, Report::default());

    let mut weekdays = plan;
    weekdays["windowStart"] = json!("00:00");
    weekdays["windowEnd"] = json!("23:59");
    weekdays["weekdaysOnly"] = json!(true);
    assert_eq!(p.put("/plan", weekdays).await.0, StatusCode::OK);
    assert_eq!(p.tick(noon_on(6)).await, Report::default());
    assert_eq!(p.tick(noon_on(0)).await, Report::default());
    assert!(p.fake.mails().is_empty());
    let report = p.with_ai(2, p.tick(noon_on(1))).await;
    assert_eq!(report.sent, 2);
    p.w.h.drop().await;
}

#[tokio::test]
async fn the_time_zone_of_the_plan_decides_what_hour_it_is() {
    let p = pool().await;
    let b = p.gmail(2).await;
    for m in &b {
        p.on(m).await;
    }
    // 12:00 UTC is 17:30 in Kolkata: outside a window of 09:00 to 17:00 there, inside it in London or UTC.
    let at = noon_on(2);
    let plan = |zone: &str| {
        json!({ "startPerDay": 2, "rampPerDay": 1, "maxPerDay": 40, "replyRate": 0, "weekdaysOnly": false,
        "windowStart": "09:00", "windowEnd": "17:00", "timezone": zone, "label": "Warm-up", "languages": ["english"],
        "pauseFailureRate": 3 })
    };
    assert_eq!(p.put("/plan", plan("Asia/Kolkata")).await.0, StatusCode::OK);
    assert_eq!(p.tick(at).await, Report::default());
    assert_eq!(p.put("/plan", plan("UTC")).await.0, StatusCode::OK);
    let report = p.with_ai(2, p.tick(at)).await;
    assert_eq!(report.sent, 2);
    p.w.h.drop().await;
}

#[tokio::test]
async fn mail_is_found_and_filed_by_where_it_landed_and_spam_is_rescued() {
    let p = pool().await;
    p.open_plan(0).await;
    let b = p.gmail(2).await;
    one_a_day(&p, &b).await;
    for m in &b {
        p.on(m).await;
    }
    let at = late();
    assert_eq!(p.with_ai(2, p.tick(at)).await.sent, 2);
    p.fake.label("ravi@acme.com", &["INBOX"]);
    p.fake.label("meera@acme.com", &["SPAM"]);
    // A mail sent a moment ago has not arrived yet.
    assert_eq!(p.tick(at).await.found, 0);
    let report = p.tick(at + 60_000).await;
    assert_eq!((report.found, report.sent, report.rescued), (2, 0, 1));
    let filed = rows(&p, "").await;
    for (to, placement, rescued) in [
        ("ravi@acme.com", "inbox", false),
        ("meera@acme.com", "spam", true),
    ] {
        let r = filed.iter().find(|r| r["toEmail"] == to).unwrap();
        assert_eq!(r["placement"], placement, "{to}");
        assert_eq!(
            (
                r["opened"].clone(),
                r["rescued"].clone(),
                r["important"].clone()
            ),
            (json!(true), json!(rescued), json!(true))
        );
        assert!(r["checkedAt"].is_string());
    }
    // Every found mail was filed under the label of the plan.
    let filed = p.fake.filed.lock().unwrap().clone();
    assert_eq!(filed.len(), 2);
    assert!(filed.iter().all(|(_, _, label)| label == "Warm-up"));
    // Found mail is not looked for again.
    assert_eq!(p.tick(at + 120_000).await.found, 0);
    p.w.h.drop().await;
}

#[tokio::test]
async fn promotions_and_other_tabs_are_told_apart_from_the_inbox() {
    let p = pool().await;
    p.open_plan(0).await;
    let b = p.gmail(2).await;
    one_a_day(&p, &b).await;
    for m in &b {
        p.on(m).await;
    }
    let at = late();
    assert_eq!(p.with_ai(2, p.tick(at)).await.sent, 2);
    p.fake
        .label("ravi@acme.com", &["CATEGORY_PROMOTIONS", "INBOX"]);
    p.fake
        .label("meera@acme.com", &["CATEGORY_UPDATES", "INBOX"]);
    let report = p.tick(at + 60_000).await;
    assert_eq!((report.found, report.rescued), (2, 0));
    let filed = rows(&p, "").await;
    assert_eq!(
        filed
            .iter()
            .find(|r| r["toEmail"] == "ravi@acme.com")
            .unwrap()["placement"],
        "promotions"
    );
    assert_eq!(
        filed
            .iter()
            .find(|r| r["toEmail"] == "meera@acme.com")
            .unwrap()["placement"],
        "other-tab"
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn mail_that_never_arrives_is_lost_after_a_day() {
    let p = pool().await;
    p.open_plan(0).await;
    let b = p.gmail(2).await;
    one_a_day(&p, &b).await;
    for m in &b {
        p.on(m).await;
    }
    p.fake
        .lost
        .lock()
        .unwrap()
        .insert("ravi@acme.com".to_owned());
    let at = late();
    assert_eq!(p.with_ai(2, p.tick(at)).await.sent, 2);
    // Half an hour later it is still on its way.
    let report = p.tick(at + 1_800_000).await;
    assert_eq!(report.found, 1);
    let (lost, waiting): (Vec<Value>, Vec<Value>) = rows(&p, "")
        .await
        .into_iter()
        .partition(|r| r["toEmail"] == "ravi@acme.com");
    assert_eq!(
        (lost.len(), lost[0]["placement"].clone()),
        (1, json!("pending"))
    );
    assert_eq!(waiting[0]["placement"], "inbox");
    // A day later it counts as lost; the round also sends the new day's mails.
    let report = p.with_ai(2, p.tick(at + DAY + 1_800_000)).await;
    assert_eq!(report.sent, 2);
    let first = rows(&p, "")
        .await
        .into_iter()
        .find(|r| r["toEmail"] == "ravi@acme.com" && r["placement"] == "not-found");
    assert!(first.is_some());
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_receiver_answers_some_mail_in_the_same_thread() {
    let p = pool().await;
    p.open_plan(100).await;
    let b = p.gmail(2).await;
    let sender = p.join("smtp", "s1", "news@acme.com").await;
    one_a_day(&p, &b).await;
    for m in b.iter().chain([&sender]) {
        p.on(m).await;
    }
    let at = late();
    one_a_day(&p, std::slice::from_ref(&sender)).await;
    assert_eq!(p.with_ai(3, p.tick(at)).await.sent, 3);
    // The two Gmail mails are answered, the one from the sender is not: it cannot be answered where nobody looks.
    let report = p.with_ai(2, p.tick(at + 60_000)).await;
    assert_eq!((report.found, report.replies, report.failed), (3, 2, 0));
    let answers: Vec<_> = p.fake.mails().into_iter().filter(|m| m.reply).collect();
    assert_eq!(answers.len(), 2);
    for a in &answers {
        assert_eq!(a.subject, "Re: Lunch on Friday");
        assert!(a.from.ends_with("@acme.com") && a.to.ends_with("@acme.com") && a.from != a.to);
    }
    let sent = rows(&p, "kind=send").await;
    assert_eq!(sent.iter().filter(|r| r["replied"] == true).count(), 2);
    assert!(
        sent.iter()
            .any(|r| r["fromEmail"] == "news@acme.com" && r["replied"] == false)
    );
    let replies = rows(&p, "kind=reply").await;
    assert_eq!(replies.len(), 2);
    assert!(
        replies
            .iter()
            .all(|r| r["status"] == "sent" && r["placement"] == "pending")
    );
    // An answer is found where it lands but is not answered again.
    let report = p.tick(at + 120_000).await;
    assert_eq!((report.found, report.replies), (2, 0));
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_mailbox_answers_at_its_own_rate_and_the_plan_rate_is_the_default() {
    let p = pool().await;
    p.open_plan(100).await;
    let b = p.gmail(2).await;
    one_a_day(&p, &b).await;
    for m in &b {
        p.on(m).await;
    }
    // The first mailbox answers nothing, whatever the plan says.
    let (s, _) = p
        .put(
            &format!("/mailboxes/{}", b[0].id),
            json!({ "maxPerDay": 1, "replyRate": 0 }),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let at = late();
    assert_eq!(p.with_ai(2, p.tick(at)).await.sent, 2);
    let report = p.with_ai(1, p.tick(at + 60_000)).await;
    assert_eq!((report.found, report.replies), (2, 1));
    let answered = p.fake.mails().into_iter().find(|m| m.reply).unwrap();
    assert_eq!(answered.from, b[1].email);
    p.w.h.drop().await;
}

#[tokio::test]
async fn an_answer_the_ai_cannot_write_is_logged_as_skipped() {
    let p = pool().await;
    p.open_plan(100).await;
    let b = p.gmail(2).await;
    one_a_day(&p, &b).await;
    for m in &b {
        p.on(m).await;
    }
    let at = late();
    assert_eq!(p.with_ai(2, p.tick(at)).await.sent, 2);
    let fails = async {
        for _ in 0..2 {
            p.w.h.ai_reply(ORG, Err("The model is down."), 0).await;
        }
    };
    let (report, ()) = tokio::join!(p.tick(at + 60_000), fails);
    assert_eq!((report.found, report.replies, report.skipped), (2, 0, 2));
    let skipped = rows(&p, "status=skipped").await;
    assert_eq!(skipped.len(), 2);
    assert!(skipped.iter().all(|r| r["kind"] == "reply" && r["error"].as_str().unwrap().contains("model is down")), "{skipped:?}");
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_mail_the_ai_cannot_write_is_skipped_and_never_sent() {
    let p = pool().await;
    p.open_plan(0).await;
    let b = p.gmail(2).await;
    for m in &b {
        p.on(m).await;
    }
    let fails = async {
        p.w.h.ai_reply(ORG, Err("The model is down."), 0).await;
        p.w.h
            .ai_reply(ORG, Ok(r#"{"subject":" ","body":"x"}"#), 5)
            .await;
    };
    let (report, ()) = tokio::join!(p.tick(now() + 60_000), fails);
    assert_eq!((report.sent, report.skipped), (0, 2));
    assert!(p.fake.mails().is_empty());
    let skipped = rows(&p, "status=skipped").await;
    let errors: Vec<&str> = skipped
        .iter()
        .map(|r| r["error"].as_str().unwrap())
        .collect();
    assert!(
        errors.iter().any(|e| e.contains("model is down")),
        "{errors:?}"
    );
    assert!(
        errors.contains(&"The AI answer had no subject or body."),
        "{errors:?}"
    );
    assert!(
        skipped.iter().all(|r| r["placement"] == "not-found"),
        "a mail that never went is not waited for"
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_send_the_provider_refuses_is_logged_as_failed() {
    let p = pool().await;
    p.open_plan(0).await;
    let b = p.gmail(2).await;
    for m in &b {
        p.on(m).await;
    }
    *p.fake.send_fails.lock().unwrap() = Some("550 mailbox is full".to_owned());
    let report = p.with_ai(2, p.tick(now() + 60_000)).await;
    assert_eq!((report.sent, report.failed), (0, 2));
    let failed = rows(&p, "status=failed").await;
    assert!(
        failed
            .iter()
            .all(|r| r["error"] == "550 mailbox is full" && r["placement"] == "not-found")
    );
    // Still on: a refusal of one mail does not stop the mailbox.
    for m in &b {
        let mb = p.mailbox(m).await;
        assert_eq!((mb.enabled, mb.status), (true, Status::Warming));
    }
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_mailbox_that_must_sign_in_again_stops_with_a_note() {
    let p = pool().await;
    p.open_plan(0).await;
    let b = p.gmail(2).await;
    one_a_day(&p, &b).await;
    for m in &b {
        p.on(m).await;
    }
    let at = late();
    assert_eq!(p.with_ai(2, p.tick(at)).await.sent, 2);
    // Reading fails because Gmail says the sign-in is over: both stop, and say why.
    *p.fake.find_fails.lock().unwrap() =
        Some("invalid_grant: Token has been expired or revoked.".to_owned());
    p.tick(at + 60_000).await;
    for m in &b {
        let mb = p.mailbox(m).await;
        assert_eq!(mb.status, Status::Error);
        assert!(mb.last_error.contains("invalid_grant"), "{}", mb.last_error);
        assert!(!mb.last_error_at.is_empty());
        assert!(!mb.is_live());
    }
    let (_, list) = p.get("/mailboxes").await;
    assert_eq!(list["items"][0]["status"], "error");
    // Stopped mailboxes send nothing and cannot be run.
    assert_eq!(p.tick(at + DAY).await, Report::default());
    let (s, _) = p
        .post(&format!("/mailboxes/{}/run", b[0].id), json!({}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_sign_in_that_fails_while_sending_stops_the_mailbox() {
    let p = pool().await;
    p.open_plan(0).await;
    let b = p.gmail(2).await;
    for m in &b {
        p.on(m).await;
    }
    *p.fake.send_fails.lock().unwrap() =
        Some("Authorization failed. Please sign in again.".to_owned());
    let report = p.with_ai(2, p.tick(now() + 60_000)).await;
    assert_eq!(report.failed, 2);
    assert!(
        p.mailbox(&b[0]).await.status == Status::Error
            && p.mailbox(&b[1]).await.status == Status::Error
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_failed_filing_or_reading_is_noted_on_the_row() {
    let p = pool().await;
    p.open_plan(100).await;
    let b = p.gmail(2).await;
    one_a_day(&p, &b).await;
    for m in &b {
        p.on(m).await;
    }
    let at = late();
    assert_eq!(p.with_ai(2, p.tick(at)).await.sent, 2);
    *p.fake.rescue_fails.lock().unwrap() = Some("Gmail said no.".to_owned());
    *p.fake.read_fails.lock().unwrap() = Some("Cannot read it.".to_owned());
    let report = p.tick(at + 60_000).await;
    assert_eq!(
        (report.found, report.rescued, report.failed, report.replies),
        (2, 0, 2, 0)
    );
    let sent = rows(&p, "kind=send").await;
    assert!(sent.iter().all(|r| r["placement"] == "inbox" && r["error"] == "Could not file it: Gmail said no."), "{sent:?}");
    let failed = rows(&p, "kind=reply").await;
    assert!(
        failed
            .iter()
            .all(|r| r["status"] == "failed" && r["error"] == "Cannot read it."),
        "{failed:?}"
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn an_answer_the_provider_refuses_is_logged_as_failed() {
    let p = pool().await;
    p.open_plan(100).await;
    let b = p.gmail(2).await;
    one_a_day(&p, &b).await;
    for m in &b {
        p.on(m).await;
    }
    let at = late();
    assert_eq!(p.with_ai(2, p.tick(at)).await.sent, 2);
    *p.fake.reply_fails.lock().unwrap() = Some("Rate limit.".to_owned());
    let report = p.with_ai(2, p.tick(at + 60_000)).await;
    assert_eq!((report.replies, report.failed), (0, 2));
    let failed = rows(&p, "kind=reply&status=failed").await;
    assert_eq!(failed.len(), 2);
    assert!(
        rows(&p, "kind=send")
            .await
            .iter()
            .all(|r| r["replied"] == false)
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn an_smtp_sender_sends_but_is_never_written_to() {
    let p = pool().await;
    p.open_plan(0).await;
    let g = p.gmail(1).await.remove(0);
    let s = p.join("smtp", "s1", "news@acme.com").await;
    p.on(&g).await;
    p.on(&s).await;
    let report = p.with_ai(1, p.tick(now() + 60_000)).await;
    assert_eq!(report.sent, 1);
    let mails = p.fake.mails();
    assert_eq!(
        (mails[0].from.as_str(), mails[0].to.as_str()),
        ("news@acme.com", "ravi@acme.com")
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn health_and_status_follow_where_the_mail_landed() {
    let p = pool().await;
    let b = p.gmail(2).await;
    quiet(&p, &b).await;
    p.on(&b[0]).await;
    p.on(&b[1]).await;
    let t = now() + 1000;
    let at = t + 60_000;
    // Four mails are too few to say anything.
    for _ in 0..4 {
        p.row(&b[0], &b[1], "send", "sent", "inbox", t).await;
    }
    p.tick(at).await;
    let m = p.mailbox(&b[0]).await;
    assert_eq!((m.health, m.status), (None, Status::Warming));
    // Nine of ten in the inbox: 90 is not above 90, and it is day one anyway.
    for _ in 0..5 {
        p.row(&b[0], &b[1], "send", "sent", "inbox", t).await;
    }
    p.row(&b[0], &b[1], "send", "sent", "spam", t).await;
    p.tick(at).await;
    let m = p.mailbox(&b[0]).await;
    assert_eq!((m.health, m.status), (Some(90), Status::Warming));
    // Promotions and other tabs count as delivered; lost mail and spam do not.
    p.row(&b[0], &b[1], "send", "sent", "promotions", t).await;
    p.row(&b[0], &b[1], "send", "sent", "other-tab", t).await;
    p.row(&b[0], &b[1], "send", "sent", "not-found", t).await;
    p.row(&b[0], &b[1], "send", "sent", "pending", t).await;
    p.tick(at).await;
    assert_eq!(p.mailbox(&b[0]).await.health, Some(85));
    // Two weeks of good health make a mailbox ready.
    p.change(&b[1], |v| {
        v.insert("startedAt".into(), json!(crate::rules::iso(t - 20 * DAY)));
    })
    .await;
    for _ in 0..10 {
        p.row(&b[1], &b[0], "send", "sent", "inbox", t).await;
    }
    p.tick(at).await;
    let m = p.mailbox(&b[1]).await;
    assert_eq!((m.health, m.status), (Some(100), Status::Ready));
    // A third of the mail in spam needs recovery, and the mailbox sends half as much.
    for _ in 0..6 {
        p.row(&b[1], &b[0], "send", "sent", "spam", t).await;
    }
    p.tick(at).await;
    let m = p.mailbox(&b[1]).await;
    assert_eq!((m.health, m.status), (Some(63), Status::NeedsRecovery));
    let plan = super::settings::get(&p.w.h.records, ORG).await.unwrap();
    let mut free = m.clone();
    free.max_per_day = None;
    assert_eq!(
        free.quota(&plan.rules(), at),
        11,
        "half of 22, the quota of day 21"
    );
    // Mail older than a week does not count.
    let old = now() - 9 * DAY;
    for _ in 0..30 {
        p.row(&b[0], &b[1], "send", "sent", "spam", old).await;
    }
    p.tick(at).await;
    assert_eq!(p.mailbox(&b[0]).await.health, Some(85));
    // A round that changes nothing writes nothing.
    let before = version_of(&p, &b[0]).await;
    p.tick(at).await;
    assert_eq!(version_of(&p, &b[0]).await, before);
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_mailbox_whose_sends_keep_failing_is_paused() {
    let p = pool().await;
    let b = p.gmail(2).await;
    quiet(&p, &b).await;
    p.on(&b[0]).await;
    p.on(&b[1]).await;
    let t = now();
    let at = t + 60_000;
    // Four failures are too few.
    for _ in 0..4 {
        p.row(&b[0], &b[1], "send", "failed", "x", t).await;
    }
    assert_eq!(p.tick(at).await.paused, 0);
    assert!(p.mailbox(&b[0]).await.enabled);
    // Failures from before it was switched on do not count.
    for _ in 0..6 {
        p.row(
            &b[1],
            &b[0],
            "send",
            "failed",
            "x",
            t - 2 * 3_600_000 - 60_000,
        )
        .await;
    }
    assert_eq!(p.tick(at).await.paused, 0);
    assert!(p.mailbox(&b[1]).await.enabled);
    // One more and the first is over the limit.
    p.row(&b[0], &b[1], "send", "failed", "x", t).await;
    let report = p.tick(at).await;
    assert_eq!(report.paused, 1);
    let m = p.mailbox(&b[0]).await;
    assert_eq!((m.enabled, m.status), (false, Status::Paused));
    assert_eq!(
        m.last_error,
        "Paused automatically: 100% of sends failed in the last 24 hours."
    );
    assert!(!m.last_error_at.is_empty());
    // Switching it on again starts a clean count.
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    p.on(&b[0]).await;
    assert_eq!(p.tick(at).await.paused, 0);
    assert!(p.mailbox(&b[0]).await.enabled);
    p.w.h.drop().await;
}

#[tokio::test]
async fn the_failure_rate_that_pauses_is_the_plans() {
    let p = pool().await;
    let b = p.gmail(2).await;
    quiet(&p, &b).await;
    p.on(&b[0]).await;
    let t = now() + 1000;
    for _ in 0..20 {
        p.row(&b[0], &b[1], "send", "sent", "inbox", t).await;
    }
    p.row(&b[0], &b[1], "send", "failed", "x", t).await;
    let plan = |rate: i64| {
        json!({ "startPerDay": 2, "rampPerDay": 1, "maxPerDay": 40, "replyRate": 30, "weekdaysOnly": false,
        "windowStart": "09:00", "windowEnd": "19:00", "timezone": "UTC", "label": "Warm-up", "languages": ["english"],
        "pauseFailureRate": rate })
    };
    // One in twenty-one is 5 percent: under a limit of 10, over one of 3.
    assert_eq!(p.put("/plan", plan(10)).await.0, StatusCode::OK);
    assert_eq!(p.tick(t + 60_000).await.paused, 0);
    assert_eq!(p.put("/plan", plan(3)).await.0, StatusCode::OK);
    assert_eq!(p.tick(t + 60_000).await.paused, 1);
    assert!(p.mailbox(&b[0]).await.last_error.contains("5%"));
    p.w.h.drop().await;
}

#[tokio::test]
async fn run_now_sends_one_mail_whatever_the_time_and_stops_at_the_quota() {
    let p = pool().await;
    let b = p.gmail(2).await;
    p.on(&b[0]).await;
    p.on(&b[1]).await;
    // The window is shut for everybody.
    let plan = json!({ "startPerDay": 2, "rampPerDay": 1, "maxPerDay": 40, "replyRate": 0, "weekdaysOnly": true,
        "windowStart": "00:00", "windowEnd": "00:01", "timezone": "UTC", "label": "Warm-up", "languages": ["english"],
        "pauseFailureRate": 3 });
    assert_eq!(p.put("/plan", plan).await.0, StatusCode::OK);
    let run = format!("/mailboxes/{}/run", b[0].id);
    let (s, r) = p.with_ai(1, p.post(&run, json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        (r["sent"].clone(), r["failed"].clone()),
        (json!(1), json!(0))
    );
    let (_, r) = p.with_ai(1, p.post(&run, json!({}))).await;
    assert_eq!(r["sent"], 1);
    // Two is the quota of the first day.
    let (s, r) = p.post(&run, json!({})).await;
    assert_eq!((s, r["sent"].clone()), (StatusCode::OK, json!(0)));
    // Only the mailbox that was run sent.
    let log = rows(&p, "").await;
    assert_eq!(log.len(), 2);
    assert!(
        log.iter()
            .all(|r| r["fromEmail"] == "ravi@acme.com" && r["toEmail"] == "meera@acme.com")
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_round_does_nothing_while_another_runs_and_the_lock_is_let_go() {
    let p = pool().await;
    p.open_plan(0).await;
    let b = p.gmail(2).await;
    p.on(&b[0]).await;
    p.on(&b[1]).await;
    let runs = p.w.h.records.db.collection::<Document>(engine::RUNS);
    runs.insert_one(doc! { "_id": ORG, "until": DateTime::from_millis(now() + 3_600_000) })
        .await
        .unwrap();
    let stack = p.stack();
    let done = engine::round(&p.w.h.records, ORG, &stack.services(), now())
        .await
        .unwrap();
    assert_eq!(done, Report::default());
    let (s, r) = p
        .post(&format!("/mailboxes/{}/run", b[0].id), json!({}))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{r}");
    // A round that ended (or died long ago) leaves the way free again.
    runs.update_one(
        doc! { "_id": ORG },
        doc! { "$set": { "until": DateTime::from_millis(now() - 1000) } },
    )
    .await
    .unwrap();
    let done = p
        .with_ai(2, async {
            engine::round(&p.w.h.records, ORG, &stack.services(), now())
                .await
                .unwrap()
        })
        .await;
    assert_eq!(done.sent, 2);
    let left = runs.find_one(doc! { "_id": ORG }).await.unwrap().unwrap();
    assert!(left.get_datetime("until").unwrap().timestamp_millis() <= now());
    p.w.h.drop().await;
}

#[tokio::test]
async fn the_schedule_runs_a_round_for_every_organization() {
    let p = pool().await;
    let ran = p.w.h.run_schedules().await;
    assert!(
        ran.iter().any(|n| n.contains("communications.warmup")),
        "{ran:?}"
    );
    let (_, plan) = p.get("/plan").await;
    assert_eq!(plan["tag"].as_str().unwrap().len(), 6);
    let plans =
        p.w.h
            .records
            .db
            .collection::<Document>(super::settings::PLAN)
            .count_documents(doc! { "_id": ORG })
            .await
            .unwrap();
    assert_eq!(plans, 1);
    p.w.h.drop().await;
}

#[tokio::test]
async fn domains_are_checked_by_the_round_once_a_day_and_a_few_at_a_time() {
    let p = pool().await;
    let actor = portal_engine::records::Actor::person("test@acme.com");
    for n in 0..7 {
        let v = json!({ "email": format!("box@d{n}.example"), "kind": "gmail", "enabled": false, "status": "paused", "connection": format!("c{n}") });
        p.w.h
            .records
            .create(
                ORG,
                "warmup-mailboxes",
                v.as_object().unwrap(),
                None,
                &actor,
            )
            .await
            .unwrap();
    }
    for n in 0..7 {
        p.dns.healthy(&format!("d{n}.example"));
    }
    let at = now() + 60_000;
    p.tick(at).await;
    let checked = |d: &Value| {
        d["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["score"] == 100)
            .count()
    };
    let (_, d) = p.get("/domains").await;
    assert_eq!(checked(&d), 5, "five a round");
    p.tick(at).await;
    let (_, d) = p.get("/domains").await;
    assert_eq!(checked(&d), 7);
    let first = d["items"][0]["checkedAt"].clone();
    // Not again within a day, again after it.
    p.tick(at + 3_600_000).await;
    let (_, d) = p.get("/domains").await;
    assert_eq!(d["items"][0]["checkedAt"], first);
    p.tick(at + DAY + 3_600_000).await;
    let (_, d) = p.get("/domains").await;
    assert_ne!(d["items"][0]["checkedAt"], first);
    p.w.h.drop().await;
}

#[tokio::test]
async fn the_log_forgets_old_rows_by_an_index_and_keeps_the_rest() {
    let p = pool().await;
    super::ensure(&p.w.h.records).await.unwrap();
    let indexes = log::coll(&p.w.h.records).list_index_names().await.unwrap();
    assert!(
        indexes.iter().any(|n| n.starts_with("sentAt_1")),
        "{indexes:?}"
    );
    // Asking twice is fine.
    super::ensure(&p.w.h.records).await.unwrap();
    p.w.h.drop().await;
}

#[tokio::test]
async fn the_language_of_a_mail_is_told_to_the_ai_in_words() {
    let p = pool().await;
    let note = |code: &str| super::compose::language_note(&p.w.h.records, ORG, code);
    assert!(note("english").contains("simple English"));
    assert!(note("hinglish").contains("Latin script"));
    assert!(note("hindi").contains("Devanagari"));
    assert_eq!(note("klingon"), "Write in klingon.");
    p.w.h.drop().await;
}
