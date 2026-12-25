//! The phone's screens end to end against MongoDB (`TEST_MONGODB_URI`): a person reads a screen, fills its form and
//! presses its button, and what the button sends is what the server gets.

use crate::leads::support::{Crew, ORG};
use crate::leads::tab_tests::{Lead, World, world};
use axum::http::{Method, StatusCode};
use dashapp_sdui::testing::{holding, pressed, submit, words};
use mongodb::bson::doc;
use portal_engine::calendar::{add_days, day_label, shift_month};
use portal_engine::kit::{now_ms, stamp};
use portal_engine::testing::{member_event, sso};
use serde_json::{Value, json};

const INDIA_MS: i64 = 330 * 60_000;

/// Today in India, whose clock an organization without settings has.
fn today() -> String {
    stamp(now_ms() + INDIA_MS)[..10].to_owned()
}

impl Crew {
    async fn screen(&self, who: &str, route: &str) -> Value {
        self.ok(who, Method::GET, &format!("/screens/{route}"), None)
            .await
    }

    /// Types into the screen's fields, presses the button and answers what the server said.
    async fn press(
        &self,
        who: &str,
        screen: &Value,
        label: &str,
        typed: Value,
    ) -> (StatusCode, Value) {
        let (method, url, body) = submit(screen, label, &typed);
        let method: Method = method.parse().unwrap();
        self.h.call(method, &url, Some(body), Some(who)).await
    }

    async fn pressed_ok(&self, who: &str, screen: &Value, label: &str, typed: Value) -> Value {
        let (s, v) = self.press(who, screen, label, typed).await;
        assert!(s.is_success(), "{label}: {s} {v}");
        v
    }
}

#[tokio::test]
async fn a_lead_is_added_found_moved_and_changed_from_the_phone() {
    let w = world(false).await;
    let sam = &w.member;
    let form = w.screen(sam, "lead-new").await;
    assert_eq!(form["state"]["lead.assignee"], "sam@acme.com");
    // What is wrong comes back under the names the form's fields listen to.
    let (s, e) = w
        .press(sam, &form, "Save", json!({ "lead.name": "Blue Cafe" }))
        .await;
    assert_eq!(
        (s, &e["fields"]["category"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("Category is required")
        )
    );
    let good = json!({ "lead.name": "Blue Cafe", "lead.category": "Cafe", "lead.contactName": "Asha",
        "lead.phone": "98765 43210", "lead.email": "asha@blue.in", "lead.value": "1,20,000", "lead.nextFollowUp": today() });
    for (field, bad, at) in [
        ("lead.phone", "12", "contacts.0.phone"),
        ("lead.value", "a lot", "value"),
    ] {
        let mut wrong = good.clone();
        wrong[field] = json!(bad);
        let (s, e) = w.press(sam, &form, "Save", wrong).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
        assert!(e["fields"][at].is_string(), "{e}");
        assert!(words(&form).contains(&format!("\"field\":\"{at}\"")));
    }
    let made = w.pressed_ok(sam, &form, "Save", good).await;
    let id = made["id"].as_str().unwrap();
    assert_eq!(made["route"], format!("lead/{id}"));

    // Found by its phone number, by who it is for and by its follow-up, and not where it is not.
    for (q, n) in [
        ("q=98765", 1),
        ("q=nobody", 0),
        ("show=mine&page=0&pageSize=25", 1),
        ("show=late", 1),
        ("show=free", 0),
        ("priority=medium&stage=", 1),
        ("priority=high", 0),
    ] {
        let found = w
            .ok(sam, Method::GET, &format!("/phone/lists/leads?{q}"), None)
            .await;
        assert_eq!(found["total"], n, "{q}: {found}");
    }
    let found = w
        .ok(&w.owner, Method::GET, "/phone/lists/leads", None)
        .await;
    let row = &found["items"][0];
    assert_eq!(
        (&row["title"], &row["subtitle"]),
        (&json!("Blue Cafe"), &json!("Cafe"))
    );
    assert_eq!(row["onClick"][0]["route"], format!("lead/{id}"));
    assert!(
        row["badge"]["text"].is_string()
            && row["meta"][1].as_str().unwrap().starts_with("Follow-up")
    );
    w.screen(sam, "leads").await;

    let page = w.screen(sam, &format!("lead/{id}")).await;
    assert_eq!(pressed(&page, "Call")[0]["url"], "tel:9876543210");
    assert_eq!(
        pressed(&page, "WhatsApp")[0]["url"],
        "https://wa.me/919876543210"
    );
    assert!(words(&page).contains("₹1,20,000"));
    w.pressed_ok(sam, &page, "Move", json!({})).await;
    // The page read before is old now.
    let (s, _) = w.press(sam, &page, "Move", json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT);

    // A second contact and the details the phone does not show stay as they are.
    let v = w
        .ok(sam, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    let two = json!({ "values": { "contacts": [
        { "name": "Asha", "role": "Owner", "phone": "98765 43210", "email": "asha@blue.in" },
        { "name": "Ravi", "phone": "91234 56780" },
    ], "tags": ["tea"] }, "version": v["lead"]["version"] });
    w.ok(sam, Method::PUT, &format!("/leads/{id}/form"), Some(two))
        .await;
    let edit = w.screen(sam, &format!("lead/{id}/edit")).await;
    assert_eq!(edit["state"]["lead.value"], "120000");
    w.pressed_ok(
        sam,
        &edit,
        "Save",
        json!({ "lead.company": "Blue Foods", "lead.doNotContact": "yes", "lead.value": "" }),
    )
    .await;
    let v = w
        .ok(sam, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    assert_eq!(v["contacts"][0]["role"], "Owner");
    assert_eq!(v["contacts"][1]["name"], "Ravi");
    let values = &v["lead"]["values"];
    assert_eq!(
        (
            &values["company"],
            &values["tags"],
            &values["value"],
            &values["doNotContact"]
        ),
        (
            &json!("Blue Foods"),
            &json!(["tea"]),
            &Value::Null,
            &json!(true)
        )
    );
    // Somebody who asked not to be contacted has no buttons to reach them.
    let page = words(&w.screen(sam, &format!("lead/{id}")).await);
    assert!(page.contains("asked not to be contacted") && !page.contains("tel:"));
    let email = words(&w.screen(sam, &format!("lead/{id}/email")).await);
    assert!(email.contains("asked not to be contacted"));
}

#[tokio::test]
async fn the_organizations_own_fields_are_on_the_phones_lead_form() {
    let w = world(false).await;
    let mut keys = vec![];
    for field in [
        json!({ "label": "Seats", "kind": "number" }),
        json!({ "label": "Open late", "kind": "boolean" }),
        json!({ "label": "Vibe", "kind": "select", "multi": true, "options": [{ "value": "calm", "label": "Calm" }, { "value": "loud", "label": "Loud" }] }),
        json!({ "label": "Size", "kind": "select", "options": [{ "value": "big", "label": "Big" }], "required": true }),
        json!({ "label": "Story", "kind": "textarea" }),
        json!({ "label": "Handle", "kind": "text", "leadTypes": ["creator"] }),
    ] {
        let saved = w
            .ok(&w.owner, Method::PUT, "/settings/fields/new", Some(field))
            .await;
        keys.push(saved["field"]["key"].as_str().unwrap().to_owned());
    }
    let form = w.screen(&w.member, "lead-new").await;
    let own = |i: usize| format!("lead.own.{}", keys[i]);
    let mut typed = json!({ "lead.name": "Blue Cafe", "lead.category": "Cafe", "lead.contactName": "Asha", "lead.phone": "9876543210" });
    typed[own(0)] = json!("many");
    let (s, e) = w.press(&w.member, &form, "Save", typed.clone()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    for i in [0, 3] {
        let at = format!("custom.{}", keys[i]);
        assert!(e["fields"][&at].is_string(), "{e}");
        assert!(words(&form).contains(&format!("\"field\":\"{at}\"")));
    }
    for (i, v) in ["40", "true", "Calm, loud", "big", "A long one", "@blue"]
        .iter()
        .enumerate()
    {
        typed[own(i)] = json!(v);
    }
    let made = w.pressed_ok(&w.member, &form, "Save", typed).await;
    let id = made["id"].as_str().unwrap();
    let v = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    let has = |i: usize| v["customValues"][&keys[i]].clone();
    assert_eq!(has(0), json!(40.0));
    assert_eq!((has(1), has(2)), (json!(true), json!(["calm", "loud"])));
    assert_eq!((has(3), has(4)), (json!("big"), json!("A long one")));
    // The field of another lead type is not this lead's.
    assert_eq!(has(5), Value::Null);
    let page = words(&w.screen(&w.member, &format!("lead/{id}")).await);
    assert!(page.contains("Calm, Loud") && page.contains("Big") && page.contains("Open late"));
    let edit = w.screen(&w.member, &format!("lead/{id}/edit")).await;
    assert_eq!(edit["state"][own(2)], "calm, loud");
    let mut none = json!({});
    none[own(0)] = json!("");
    w.pressed_ok(&w.member, &edit, "Save", none).await;
    let v = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    assert_eq!(v["customValues"][&keys[0]], Value::Null);
    assert_eq!(v["customValues"][&keys[3]], "big");
}

#[tokio::test]
async fn notes_calls_and_emails_are_written_from_the_phone() {
    let w = Crew::new(false, true).await;
    let lead = w.lead(json!({})).await;
    let sam = &w.member;
    let form = w.screen(sam, &format!("lead/{lead}/note")).await;
    let (s, e) = w.press(sam, &form, "Save", json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["bodyHtml"].is_string(), "{e}");
    let note = w
        .pressed_ok(
            sam,
            &form,
            "Save",
            json!({ "note.body": "Likes <tea>\nCall on Monday" }),
        )
        .await;
    assert_eq!(
        note["bodyHtml"],
        "<p>Likes &lt;tea&gt;<br>Call on Monday</p>"
    );
    let route = format!("lead/{lead}/note/{}", note["id"].as_str().unwrap());
    // Another member reads it but does not change it.
    let page = w.screen(&w.other, &format!("lead/{lead}")).await;
    assert!(words(&page).contains("Likes <tea>") && !words(&page).contains(&route));
    let (s, _) = w
        .call(&w.other, Method::GET, &format!("/screens/{route}"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let form = w.screen(sam, &route).await;
    assert!(!words(&form).contains("formatting"));
    w.pressed_ok(sam, &form, "Save", json!({ "note.summary": "First talk" }))
        .await;
    let form = w.screen(sam, &route).await;
    assert_eq!(form["state"]["note.summary"], "First talk");
    w.pressed_ok(sam, &form, "Delete", json!({})).await;
    let page = words(&w.screen(sam, &format!("lead/{lead}")).await);
    assert!(page.contains("No note yet"));
    // One with formatting from the web says what saving it here does.
    let rich = json!({ "summary": "", "bodyHtml": "<ul><li>One</li></ul>" });
    let rich = w
        .ok(
            sam,
            Method::POST,
            &format!("/leads/{lead}/notes"),
            Some(rich),
        )
        .await;
    let id = rich["id"].as_str().or(rich["note"]["id"].as_str()).unwrap();
    let form = w.screen(sam, &format!("lead/{lead}/note/{id}")).await;
    assert!(words(&form).contains("formatting"));

    let form = w.screen(sam, &format!("lead/{lead}/call")).await;
    let (s, e) = w
        .press(sam, &form, "Save", json!({ "call.minutes": "ten" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["durationSeconds"].is_string(), "{e}");
    let typed = json!({ "call.minutes": "2.5", "call.note": "Wants a menu" });
    let call = w.pressed_ok(sam, &form, "Save", typed.clone()).await;
    assert_eq!(
        (&call["talkSeconds"], &call["contactName"]),
        (&json!(150), &json!("Asha"))
    );
    // Pressed twice, it is one call.
    let again = w.pressed_ok(sam, &form, "Save", typed).await;
    assert_eq!(again["id"], call["id"]);
    let form = w.screen(sam, &format!("lead/{lead}/call")).await;
    let missed = json!({ "call.outcome": "NO_ANSWER", "call.minutes": "9" });
    let missed = w.pressed_ok(sam, &form, "Save", missed).await;
    assert_eq!(missed["talkSeconds"], Value::Null);

    let form = w.screen(sam, &format!("lead/{lead}/email")).await;
    let (_, e) = w.press(sam, &form, "Send", json!({})).await;
    assert!(e["fields"]["subject"].is_string(), "{e}");
    let mail = json!({ "email.subject": "Our menu", "email.body": "Hello" });
    w.pressed_ok(sam, &form, "Send", mail).await;
    let page = words(&w.screen(sam, &format!("lead/{lead}")).await);
    assert!(
        page.contains("Call to Asha") && page.contains("Our menu") && page.contains("no answer")
    );

    let bare = json!({ "name": "Quiet one", "contacts": [{ "name": "Q" }] });
    let bare = w.lead(bare).await;
    for route in ["call", "email"] {
        let told = words(&w.screen(sam, &format!("lead/{bare}/{route}")).await);
        assert!(told.contains("This lead has no"), "{told}");
    }
}

#[tokio::test]
async fn reminders_keep_the_organizations_clock() {
    let w = Crew::new(false, true).await;
    let lead = w.lead(json!({ "nextFollowUp": today() })).await;
    let sam = &w.member;
    let home = w.screen(sam, "home").await;
    assert!(words(&home).contains("Follow-up · Blue Cafe"));
    let form = w.screen(sam, &format!("reminder-new/{lead}")).await;
    assert!(words(&form).contains("For Blue Cafe"));
    assert_eq!(form["state"]["reminder.assignedTo"], "sam@acme.com");
    for typed in [
        json!({ "reminder.title": "Send the menu", "reminder.day": "" }),
        json!({ "reminder.title": "Send the menu", "reminder.time": "25:00" }),
        json!({ "reminder.title": "Send the menu", "reminder.time": "soon" }),
    ] {
        let (s, e) = w.press(sam, &form, "Save", typed).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
        assert!(e["fields"]["dueAt"].is_string(), "{e}");
    }
    let day = today();
    let typed =
        json!({ "reminder.title": "Send the menu", "reminder.day": day, "reminder.time": "00:01" });
    let made = w.pressed_ok(sam, &form, "Save", typed).await;
    // One past midnight in India is still the day before in UTC.
    assert_eq!(made["dueAt"], format!("{}T18:31:00Z", add_days(&day, -1)));
    let id = made["id"].as_str().unwrap();
    let home = w.screen(sam, "home").await;
    assert!(words(&home).contains(&format!("{} · 12:01 AM · Blue Cafe", day_label(&day))));
    // It is Sam's to do, not Ravi's.
    assert!(!words(&w.screen(&w.other, "home").await).contains("Send the menu"));
    let month = w.screen(sam, "calendar").await;
    assert!(words(&month).contains(&format!("Today, {}", day_label(&day))));
    let next = shift_month(&day[..7], 1);
    let next = words(&w.screen(sam, &format!("calendar/{next}")).await);
    assert!(next.contains("Nothing this month"));
    let (s, _) = w
        .call(sam, Method::GET, "/screens/calendar/soon", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // An organization that moved to New York reads the same moment on its own clock.
    let formats =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(portal_engine::i18n::FORMATS);
    formats
        .insert_one(doc! { "_id": ORG, "timeZone": "America/New_York" })
        .await
        .unwrap();
    let form = w.screen(sam, &format!("reminder/{id}")).await;
    assert_eq!(form["state"]["reminder.day"], json!(add_days(&day, -1)));
    let there = form["state"]["reminder.time"].as_str().unwrap();
    assert!(["13:31", "14:31"].contains(&there), "{there}");
    formats.delete_one(doc! { "_id": ORG }).await.unwrap();

    let form = w.screen(sam, &format!("reminder/{id}")).await;
    let later = json!({ "reminder.day": add_days(&day, 3), "reminder.notes": "By email" });
    let changed = w.pressed_ok(sam, &form, "Save", later).await;
    assert_eq!(
        (&changed["lead"], &changed["notes"]),
        (&json!(lead), &json!("By email"))
    );
    let all = w.screen(sam, "reminders").await;
    let done = w.pressed_ok(sam, &all, "Done", json!({})).await;
    assert_eq!(done["status"], "done");
    let all = w.screen(sam, "reminders").await;
    assert_eq!(
        pressed(&all, "Change")[0]["route"],
        format!("reminder/{id}")
    );
    let form = w.screen(sam, &format!("reminder/{id}")).await;
    w.pressed_ok(sam, &form, "Delete", json!({})).await;
    let (s, _) = w
        .call(sam, Method::GET, &format!("/screens/reminder/{id}"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.screen(sam, "reminder-new").await;
}

fn meeting(lead: &str, title: &str, status: &str, at: &str) -> Value {
    json!({ "title": title, "status": status, "scheduledAt": at, "use": "sales", "owner": "sam@acme.com", "notesStatus": "none",
        "linkedPortal": "crm", "linkedModule": "leads", "linkedId": lead, "linkedLabel": "Blue Cafe" })
}

async fn soon(w: &World, lead: &str, id: &str, status: &str) {
    let at = stamp(now_ms() + 60_000);
    w.hear(
        "ai.meetings.created",
        id,
        meeting(lead, "Kickoff", status, &at),
    )
    .await;
}

#[tokio::test]
async fn meetings_of_a_lead_are_asked_for_and_their_notes_kept() {
    let w = world(true).await;
    w.h.send(member_event(
        ORG,
        "asha@acme.com",
        "member",
        &["crm", "ai"],
        4,
    ))
    .await;
    let (sam, asha) = (&w.member, sso("asha@acme.com", false));
    let lead = w.lead(json!({})).await;
    let form = w.screen(sam, &format!("meeting-new/{lead}")).await;
    let link = json!("https://meet.google.com/abc-defg-hij");
    let (s, e) = w
        .press(
            sam,
            &form,
            "Send note taker",
            json!({ "ask.meetUrl": link }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["consent"].is_string(), "{e}");
    let typed = json!({ "ask.meetUrl": link, "ask.consent": "yes", "ask.day": "2027-01-10", "ask.time": "15:30" });
    let asked = w.pressed_ok(sam, &form, "Send note taker", typed).await;
    assert_eq!(asked["scheduledAt"], "2027-01-10T10:00:00Z");
    let page = words(&w.screen(sam, &format!("lead/{lead}")).await);
    assert!(page.contains("Asking the note taker") && page.contains("Sun 10 Jan, 3:30 PM"));

    soon(&w, &lead, "m1", "scheduled").await;
    let home = w.screen(sam, "home").await;
    assert!(words(&home).contains("Next meetings"));
    assert_eq!(pressed(&home, "Open")[0]["route"], "meeting/m1");
    // The Note Taker itself opens for those who have the AI portal.
    let (hers, his) = (
        w.screen(&asha, "calendar").await,
        w.screen(sam, "calendar").await,
    );
    assert_eq!(pressed(&hers, "All meetings")[0]["route"], "notetaker");
    assert!(words(&hers).contains("Upcoming 2"));
    assert!(!words(&his).contains("\"notetaker\"") && words(&his).contains("Send note taker"));
    let one = words(&w.screen(sam, "meeting/m1").await);
    assert!(one.contains("Upcoming") && !one.contains("Open in the note taker"));

    soon(&w, &lead, "m1", "completed").await;
    w.hear(
        "ai.meetings.updated",
        "m1",
        meeting(&lead, "Kickoff", "completed", "2026-12-20T10:00:00Z"),
    )
    .await;
    assert!(words(&w.screen(sam, "meeting/m1").await).contains("once somebody has reviewed"));
    let notes = json!({
        "meetingAt": "2026-12-20T10:00:00Z", "reviewedBy": "sam@acme.com",
        "link": { "portal": "crm", "module": "leads", "id": lead, "label": "Blue Cafe" },
        "summary": "They want lunches.", "decisions": ["Start with 40 lunches"], "followUps": [], "blockers": [],
        "actionItems": [{ "text": "Send the menu", "owner": "Sam", "due": "2026-12-31" }, { "text": "Call the supplier", "owner": "", "due": "Monday" }],
    });
    w.hear("ai.meeting-notes.created", "m1", notes).await;
    let page = w.screen(&asha, "meeting/m1").await;
    assert!(
        words(&page).contains("They want lunches.")
            && words(&page).contains("• Start with 40 lunches")
    );
    assert_eq!(
        pressed(&page, "Open in the note taker")[0]["route"],
        "notetaker/meeting/m1"
    );
    let kept = w
        .pressed_ok(sam, &page, "Make it a reminder", json!({}))
        .await;
    assert_eq!(kept["tasks"][0]["text"], "Send the menu");
    // The one whose day is only said in words takes the day of the form.
    let page = w.screen(sam, "meeting/m1").await;
    assert!(words(&page).contains("In the reminders"));
    let day = json!({ "keep.day": "2027-01-04" });
    w.pressed_ok(sam, &page, "Make it a reminder", day).await;
    w.pressed_ok(sam, &page, "Save the notes on the lead", json!({}))
        .await;
    let page = words(&w.screen(sam, "meeting/m1").await);
    assert!(page.contains("Saved on the lead") && !page.contains("Make it a reminder"));
    let page = words(&w.screen(sam, &format!("lead/{lead}")).await);
    assert!(page.contains("Call the supplier") && page.contains("Mon 4 Jan"));
}

#[tokio::test]
async fn a_refused_request_is_dismissed_from_the_lead() {
    let w = world(true).await;
    let lead = w.lead(json!({})).await;
    let form = w.screen(&w.member, &format!("meeting-new/{lead}")).await;
    let typed =
        json!({ "ask.meetUrl": "https://meet.google.com/abc-defg-hij", "ask.consent": "yes" });
    w.pressed_ok(&w.member, &form, "Send note taker", typed)
        .await;
    crate::store::coll(&w.h.records.db, crate::leads::meetings::ASKED)
        .update_one(
            doc! { "lead": &lead },
            doc! { "$set": { "status": "failed", "error": "It is switched off." } },
        )
        .await
        .unwrap();
    let page = w.screen(&w.member, &format!("lead/{lead}")).await;
    assert!(words(&page).contains("It is switched off."));
    w.pressed_ok(&w.member, &page, "Dismiss", json!({})).await;
    let page = words(&w.screen(&w.member, &format!("lead/{lead}")).await);
    assert!(page.contains("No meeting yet"));
}

#[tokio::test]
async fn the_other_pages_open_and_plain_records_are_changed() {
    let w = world(false).await;
    let sam = &w.member;
    let lead = w.lead(json!({ "priority": "high" })).await;
    let more = w.screen(sam, "more").await;
    assert_eq!(pressed(&more, "Deals")[0]["route"], "records/deals");
    assert!(!words(&more).contains("Option lists") && !words(&more).contains("notetaker"));
    let mut links = vec![];
    holding(&more, "route", &mut links);
    for l in links {
        w.screen(sam, l["route"].as_str().unwrap()).await;
    }

    let form = w.screen(sam, "record-new/deals").await;
    let (s, e) = w.press(sam, &form, "Save", json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["company"].is_string(), "{e}");
    let typed = json!({ "record.name": "Lunches", "record.company": "Blue Cafe", "record.value": "50,000", "record.stage": "proposal", "record.expectedClose": "2026-12-31" });
    let deal = w.pressed_ok(sam, &form, "Save", typed).await;
    let id = deal["id"].as_str().unwrap();
    let rows = w
        .ok(
            sam,
            Method::GET,
            "/phone/lists/records/deals?q=lunch&page=0",
            None,
        )
        .await;
    assert_eq!(rows["total"], 1);
    assert_eq!(rows["items"][0]["badge"]["text"], "Proposal");
    let route = rows["items"][0]["onClick"][0]["route"].as_str().unwrap();
    let page = w.screen(sam, route).await;
    assert!(words(&page).contains("₹50,000") && words(&page).contains("Thu 31 Dec"));
    let edit = w
        .screen(sam, pressed(&page, "Edit")[0]["route"].as_str().unwrap())
        .await;
    let changed = w
        .pressed_ok(
            sam,
            &edit,
            "Save",
            json!({ "record.stage": "won", "record.notes": "Signed" }),
        )
        .await;
    assert_eq!(
        (&changed["values"]["stage"], &changed["values"]["value"]),
        (&json!("won"), &json!(50000.0))
    );
    let (s, _) = w.press(sam, &edit, "Save", json!({})).await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "the form was read before the change"
    );
    assert!(words(&w.screen(sam, &format!("record/deals/{id}")).await).contains("Signed"));
    let script = w.screen(sam, "record-new/call-scripts").await;
    let typed = json!({ "record.name": "Hello", "record.script": "Namaste, this is Acme.", "record.active": "true" });
    w.pressed_ok(sam, &script, "Save", typed).await;

    // A record that points at a lead opens it, and shows when it was due on the organization's clock.
    let check = json!({ "title": "Email check", "dueAt": "2026-12-31T10:00:00Z", "lead": lead });
    w.ok(sam, Method::POST, "/reminders", Some(check)).await;
    let call = json!({ "values": { "contact": "Asha", "phone": "9876543210", "lead": lead, "agentPhone": "9123456780", "status": "failed", "sentAt": "2026-12-20T10:00:00Z" } });
    let call = w
        .raw_ok(&w.owner, Method::POST, "/m/calls", Some(call))
        .await;
    let page = w
        .screen(
            sam,
            &format!("record/calls/{}", call["id"].as_str().unwrap()),
        )
        .await;
    assert!(words(&page).contains("Sun 20 Dec, 3:30 PM") && words(&page).contains("Blue Cafe"));
    assert_eq!(
        pressed(&page, "Open the lead")[0]["route"],
        format!("lead/{lead}")
    );

    for days in ["7", "30", "90", "all"] {
        let page = words(&w.screen(sam, &format!("dashboard/{days}")).await);
        assert!(page.contains("New leads over time") && page.contains("What you did"));
    }
    for gone in [
        "nowhere",
        "dashboard/1000",
        "records/option-lists",
        "records/nothing",
        "record/deals/none",
        "record/calls/none/edit",
        "lead/none",
        "meeting/none",
    ] {
        let (s, e) = w
            .call(sam, Method::GET, &format!("/screens/{gone}"), None)
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{gone}: {e}");
    }
    let stranger = sso("stranger@else.com", false);
    let (s, _) = w.call(&stranger, Method::GET, "/screens/home", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn empty_pages_say_what_belongs_there() {
    let w = world(false).await;
    for (route, said) in [
        ("home", "Nothing is due"),
        ("reminders", "Nothing is coming up"),
        ("dashboard", "No lead in this time"),
        ("calendar", "Nothing this month"),
    ] {
        let page = words(&w.screen(&w.owner, route).await);
        assert!(page.contains(said), "{page}");
    }
}

/// A line of the phone's lists: its title and what it opens.
fn lines(found: &Value) -> Vec<(String, Value)> {
    found["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["title"].as_str().unwrap().to_owned(),
                i["onClick"].clone(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_call_ends_with_a_note_a_stage_and_a_reminder() {
    let w = world(false).await;
    let sam = &w.member;
    let id = w.lead(json!({})).await;
    let page = w.screen(sam, &format!("lead/{id}")).await;
    let call = pressed(&page, "Call");
    assert_eq!(
        call[1],
        json!({ "type": "navigate", "route": format!("lead/{id}/call") }),
        "{call:?}"
    );
    let form = w.screen(sam, &format!("lead/{id}/call")).await;
    let mut all = vec![];
    holding(&form, "options", &mut all);
    let stages = all.iter().find(|n| n["field"] == "pipelineStage").unwrap();
    let stage = stages["options"][1]["value"].as_str().unwrap().to_owned();
    let typed = json!({ "call.note": "Wants a hall", "call.stage": stage, "call.todo": "Send the prices", "call.day": "" });
    let (status, e) = w.press(sam, &form, "Save", typed.clone()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["dueAt"].is_string(), "{e}");
    let mut good = typed;
    good["call.day"] = json!(add_days(&today(), 2));
    w.pressed_ok(sam, &form, "Save", good).await;
    let v = w
        .ok(sam, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    assert_eq!(v["lead"]["values"]["pipelineStage"], stage.as_str());
    let page = words(&w.screen(sam, &format!("lead/{id}")).await);
    assert!(page.contains("Send the prices") && page.contains("Wants a hall"));
}

#[tokio::test]
async fn one_search_and_the_dial_pad_find_people_by_name_and_number() {
    let w = world(false).await;
    let sam = &w.member;
    let id = w.lead(json!({})).await;
    w.screen(sam, "search").await;
    w.screen(sam, "dial").await;
    let get = |path: &'static str| w.ok(sam, Method::GET, path, None);
    let found = lines(&get("/phone/lists/search?q=blue").await);
    assert_eq!(found[0].0, "Blue Cafe");
    assert_eq!(found[0].1[0]["route"], format!("lead/{id}"));
    let found = lines(&get("/phone/lists/search?q=contacts").await);
    assert_eq!(found[0].1[0]["route"], "records/contacts");
    assert_eq!(
        lines(&get("/phone/lists/search?q=dial").await)[0].1[0]["route"],
        "dial"
    );
    assert_eq!(get("/phone/lists/search?q=").await["total"], 0);

    // The number is called whoever has it, and the lead it belongs to stands under it.
    let found = lines(&get("/phone/lists/dial?q=98765").await);
    assert_eq!(
        (found[0].0.as_str(), found[1].0.as_str()),
        ("Call 98765", "Blue Cafe")
    );
    assert_eq!(found[1].1[0]["url"], "tel:+919876543210");
    assert_eq!(found[1].1[1]["route"], format!("lead/{id}/call"));
    let found = lines(&get("/phone/lists/dial?q=70000%2011111").await);
    assert_eq!(found[1].1[0]["route"], "lead-new/7000011111");
    let form = w.screen(sam, "lead-new/7000011111").await;
    assert_eq!(form["state"]["lead.phone"], "7000011111");
    assert_eq!(lines(&get("/phone/lists/dial?q=blue").await).len(), 1);
    assert_eq!(get("/phone/lists/dial").await["total"], 0);
    let form = w.screen(sam, &format!("lead/{id}/call")).await;
    w.pressed_ok(sam, &form, "Save", json!({})).await;
    let last = get("/phone/lists/dial").await;
    assert!(
        last["items"][0]["subtitle"]
            .as_str()
            .unwrap()
            .starts_with("You called")
    );
    assert_eq!(
        last["items"][0]["onClick"][1]["route"],
        format!("lead/{id}/call")
    );
    assert_eq!(get("/phone/lists/dial?page=1").await["total"], 0);
}

#[tokio::test]
async fn many_leads_are_ticked_changed_and_pasted_in() {
    let w = world(false).await;
    let sam = &w.member;
    let one = w.lead(json!({})).await;
    let two = w
        .lead(
            json!({ "name": "Green Hall", "contacts": [{ "name": "Bo", "phone": "91111 22222" }] }),
        )
        .await;
    let found = w
        .pressed_ok(
            sam,
            &w.screen(sam, "leads-many").await,
            "Find",
            json!({ "find.q": "green" }),
        )
        .await;
    assert_eq!(found["route"], "leads-many/green");
    assert!(!words(&w.screen(sam, "leads-many/green").await).contains("Blue Cafe"));
    assert!(words(&w.screen(sam, "leads-many/nobody").await).contains("No lead matches"));
    let page = w.screen(sam, "leads-many").await;
    let (status, _) = w
        .press(sam, &page, "Change", json!({ "many.priority": "high" }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let tick = format!("tick.{two}");
    let (status, _) = w
        .press(sam, &page, "Change", json!({ (tick.as_str()): true }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let typed = json!({ (tick.as_str()): true, "many.priority": "high", "many.assignee": "sam@acme.com",
        "many.addTags": "hall, big", "many.score": "yes" });
    let done = w.pressed_ok(sam, &page, "Change", typed).await;
    assert_eq!(done["said"], "1 lead changed");
    let of = async |id: &str| {
        w.ok(sam, Method::GET, &format!("/leads/{id}/view"), None)
            .await["lead"]["values"]
            .clone()
    };
    let (a, b) = (of(&one).await, of(&two).await);
    assert_eq!(
        (&b["priority"], &b["assignee"], &b["tags"]),
        (
            &json!("high"),
            &json!("sam@acme.com"),
            &json!(["hall", "big"])
        )
    );
    assert_ne!(a["priority"], "high");

    let form = w.screen(sam, "leads-import").await;
    let rows =
        "Name\tPhone\tCity\nRed Hall\t92222 33333\tPune\nBlue Cafe\t98765 43210\tKanpur\n\t90000\t";
    let done = w
        .pressed_ok(sam, &form, "Import", json!({ "import.text": rows }))
        .await;
    assert_eq!(
        (&done["inserted"], &done["updated"], &done["failed"]),
        (&json!(1), &json!(1), &json!(1)),
        "{done}"
    );
    assert!(
        done["said"]
            .as_str()
            .unwrap()
            .starts_with("1 added, 1 filled in, 1 not.")
    );
    assert_eq!(of(&one).await["city"], "Kanpur");
    let (status, e) = w
        .press(
            sam,
            &form,
            "Import",
            json!({ "import.text": "Name,City\n" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{e}");

    // The list is narrowed by who, what kind, how good and how new.
    for (q, n) in [
        ("owner=sam@acme.com", 1),
        ("added=1", 3),
        ("score=none", 0),
        ("type=nothing", 0),
        ("source=referral", 0),
    ] {
        let found = w
            .ok(sam, Method::GET, &format!("/phone/lists/leads?{q}"), None)
            .await;
        assert_eq!(found["total"], n, "{q}");
    }
    let good = w
        .ok(sam, Method::GET, "/phone/lists/leads?score=49", None)
        .await["total"]
        .as_u64()
        .unwrap();
    let low = w
        .ok(sam, Method::GET, "/phone/lists/leads?score=low", None)
        .await["total"]
        .as_u64()
        .unwrap();
    assert_eq!(good + low, 3);
}

#[tokio::test]
async fn the_assistant_answers_about_a_lead_and_about_everything() {
    let w = world(true).await;
    let sam = &w.member;
    let id = w.lead(json!({})).await;
    let due = format!("{}T10:00:00+05:30", add_days(&today(), 1));
    let answer = json!({ "reply": "Call Asha tomorrow.", "actions": [
        { "type": "CREATE_REMINDER", "title": "Call Asha", "dueAt": due, "notes": "" },
        { "type": "CREATE_REMINDER", "title": "Visit them", "dueAt": due, "notes": "" },
        { "type": "EMAIL_DRAFT", "to": "", "subject": "Hello", "body": "Hi" },
    ] })
    .to_string();
    let form = w.screen(sam, &format!("lead/{id}/ask")).await;
    let ask = w.pressed_ok(sam, &form, "Ask", json!({ "ask.message": "What next?" }));
    let (_, _) = tokio::join!(ask, w.h.ai_reply(ORG, Ok(&answer), 1));
    let page = w.screen(sam, &format!("lead/{id}/ask")).await;
    assert!(
        words(&page).contains("Call Asha tomorrow.") && words(&page).contains("Email draft: Hello")
    );
    // The first proposal is done, the next one left out; a draft without an address can only be left out.
    w.pressed_ok(sam, &page, "Do it", json!({})).await;
    let (status, _) = w.press(sam, &page, "Do it", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let page = w.screen(sam, &format!("lead/{id}/ask")).await;
    w.pressed_ok(sam, &page, "No thanks", json!({})).await;
    let page = w.screen(sam, &format!("lead/{id}/ask")).await;
    assert!(words(&page).contains("Done") && words(&page).contains("Left out"));
    let all = w.ok(sam, Method::GET, "/reminders", None).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 1);
    assert_eq!(all["items"][0]["title"], "Call Asha");
    w.pressed_ok(sam, &page, "Start over", json!({})).await;

    let form = w.screen(sam, "ask").await;
    let ask = w.pressed_ok(
        sam,
        &form,
        "Ask",
        json!({ "ask.message": "Which cafe in Lucknow?" }),
    );
    let answer = json!({ "reply": "Blue Cafe." }).to_string();
    let (_, _) = tokio::join!(ask, w.h.ai_reply(ORG, Ok(&answer), 1));
    let deal = ["Deal: Hall".to_owned()];
    let told = crate::leads::desk::context(&w.h.records, ORG, "Which cafe?", &deal);
    let told = told.await.unwrap();
    assert!(
        told.contains("- Blue Cafe; type: business") && told.contains("- Deal: Hall"),
        "{told}"
    );
    assert!(
        told.contains("LEADS (1 in all)") && told.contains("- Call Asha; due"),
        "{told}"
    );
    let page = w.screen(sam, "ask").await;
    assert!(words(&page).contains("Which cafe in Lucknow?") && words(&page).contains("Blue Cafe."));
    // A conversation is its person's own.
    assert!(!words(&w.screen(&w.owner, "ask").await).contains("Which cafe"));
    w.pressed_ok(sam, &page, "Start over", json!({})).await;
    assert!(words(&w.screen(sam, "ask").await).contains("Nothing asked yet"));
    let (status, _) = w
        .press(sam, &form, "Ask", json!({ "ask.message": " " }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_other_sides_of_a_lead_open_on_the_phone() {
    let w = world(false).await;
    let sam = &w.member;
    let id = w.lead(json!({ "website": "https://bluecafe.in" })).await;
    let near = w
        .lead(
            json!({ "name": "Tea House", "contacts": [{ "name": "Jo", "phone": "93333 44444" }] }),
        )
        .await;
    let page = w.screen(sam, &format!("lead/{id}")).await;
    for (to, name) in [
        ("quality", "Lead quality"),
        ("ask", "Ask AI"),
        ("whatsapp", "WhatsApp chat"),
        ("files", "Pictures"),
        ("surveys", "Surveys"),
        ("social", "Social chats and forms"),
        ("website", "Website"),
        ("nearby", "Nearby"),
    ] {
        assert_eq!(pressed(&page, name)[0]["route"], format!("lead/{id}/{to}"));
        w.screen(sam, &format!("lead/{id}/{to}")).await;
    }
    let quality = w.screen(sam, &format!("lead/{id}/quality")).await;
    w.pressed_ok(sam, &quality, "Recalculate", json!({})).await;
    assert!(words(&w.screen(sam, &format!("lead/{id}/quality")).await).contains("points"));

    let beside = w.screen(sam, &format!("lead/{id}/nearby/10")).await;
    if words(&beside).contains("Tea House") {
        w.pressed_ok(sam, &beside, "Shortlist", json!({})).await;
        assert!(
            words(&w.screen(sam, &format!("lead/{id}/nearby")).await)
                .contains("Take off the shortlist")
        );
    } else {
        panic!("{near} is in the same city: {beside}");
    }
    let (status, _) = w
        .call(
            sam,
            Method::GET,
            &format!("/screens/lead/{id}/nearby/99"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A picture needs one to be taken first.
    let files = w.screen(sam, &format!("lead/{id}/files")).await;
    let (status, e) = w.press(sam, &files, "Add", json!({})).await;
    assert_eq!(
        (status, &e["fields"]["fileId"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("Take a picture first")
        )
    );

    let survey = json!({ "title": "How was it?", "active": true, "questions": [{ "type": "TEXT", "label": "What did you like?" }] });
    w.ok(&w.owner, Method::POST, "/surveys", Some(survey)).await;
    let page = w.screen(sam, &format!("lead/{id}/surveys")).await;
    let made = w
        .pressed_ok(sam, &page, "Send on WhatsApp", json!({}))
        .await;
    let share = made["whatsapp"].as_str().unwrap();
    assert!(
        share.starts_with("https://wa.me/919876543210?text=How+was+it"),
        "{share}"
    );
    let page = w.screen(sam, &format!("lead/{id}/surveys")).await;
    assert!(words(&page).contains("Waiting for the answer"));
    w.pressed_ok(sam, &page, "Take the link back", json!({}))
        .await;
    assert!(words(&w.screen(sam, &format!("lead/{id}/surveys")).await).contains("Taken back"));
    for gone in ["social/none", "website/none", "whatsapp/none/en"] {
        let (status, _) = w
            .call(
                sam,
                Method::GET,
                &format!("/screens/lead/{id}/{gone}"),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{gone}");
    }
}

#[tokio::test]
async fn bulk_sends_are_followed_started_and_paused() {
    let w = world(false).await;
    let sam = &w.member;
    w.lead(json!({})).await;
    assert!(words(&w.screen(sam, "sends").await).contains("No bulk send yet"));
    let values = json!({ "name": "Diwali", "channel": "whatsapp", "message": "Hello {{name}}", "audienceType": "business" });
    let url = format!("/api/o/{ORG}/m/broadcasts");
    let (status, made) =
        w.h.call(
            Method::POST,
            &url,
            Some(json!({ "values": values })),
            Some(sam),
        )
        .await;
    assert!(status.is_success(), "{made}");
    let id = made["id"].as_str().unwrap();
    let all = w.screen(sam, "sends").await;
    assert!(words(&all).contains("Not sent yet"));
    assert_eq!(pressed(&all, "Follow it")[0]["route"], format!("send/{id}"));
    let page = w.screen(sam, &format!("send/{id}")).await;
    w.pressed_ok(sam, &page, "Start sending", json!({})).await;
    let page = w.screen(sam, &format!("send/{id}")).await;
    assert!(
        words(&page).contains("Going out") && words(&page).contains("of 1 done"),
        "{page}"
    );
    w.pressed_ok(sam, &page, "Pause", json!({})).await;
    let page = w.screen(sam, &format!("send/{id}")).await;
    w.pressed_ok(sam, &page, "Go on", json!({})).await;
    let page = w.screen(sam, &format!("send/{id}")).await;
    w.pressed_ok(sam, &page, "Cancel it", json!({})).await;
    assert!(words(&w.screen(sam, &format!("send/{id}")).await).contains("Cancelled"));
    w.pressed_ok(
        sam,
        &w.screen(sam, "sends").await,
        "Pause everything",
        json!({}),
    )
    .await;
    let all = w.screen(sam, "sends").await;
    assert!(words(&all).contains("All bulk sends are paused."));
    w.pressed_ok(sam, &all, "Let them go on", json!({})).await;
}
